use anyhow::Result;
use flate2::Compression;
use flate2::write::GzEncoder;
use log::{debug, error};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Component, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy)]
enum StatusCode {
    Ok,
    Created,
    BadRequest,
    Forbidden,
    NotFound,
    ContentTooLarge,
}

impl StatusCode {
    fn code(&self) -> u16 {
        match self {
            StatusCode::Ok => 200,
            StatusCode::Created => 201,
            StatusCode::BadRequest => 400,
            StatusCode::Forbidden => 403,
            StatusCode::NotFound => 404,
            StatusCode::ContentTooLarge => 413,
        }
    }

    fn reason(&self) -> &'static str {
        match self {
            StatusCode::Ok => "OK",
            StatusCode::Created => "Created",
            StatusCode::BadRequest => "Bad Request",
            StatusCode::Forbidden => "Forbidden",
            StatusCode::NotFound => "Not Found",
            StatusCode::ContentTooLarge => "Content Too Large",
        }
    }
}

fn write_response_headers(
    stream: &mut TcpStream,
    status: StatusCode,
    content_type: &str,
    content_length: u64,
    encoding: Option<&str>,
    close_connection: bool,
) -> Result<()> {
    let mut response = format!(
        "HTTP/1.1 {} {}\r\n\
         Content-Type: {}\r\n\
         Content-Length: {}\r\n",
        status.code(),
        status.reason(),
        content_type,
        content_length
    );

    if let Some(encoding) = encoding {
        response.push_str(&format!("Content-Encoding: {}\r\n", encoding));
    }

    if close_connection {
        response.push_str("Connection: close\r\n");
    }

    response.push_str("\r\n");

    stream.write_all(response.as_bytes())?;

    Ok(())
}

fn handle_connection(mut stream: TcpStream, file_path: Arc<PathBuf>) -> Result<()> {
    let mut reader = BufReader::new(&stream);

    // Request Line
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;

    if request_line.trim().is_empty() {
        error!("Empty request");
        return Ok(());
    }

    debug!("Request: {}", request_line.trim());

    let mut parts = request_line.split_whitespace();

    let method = parts.next();
    let path = parts.next();
    let version = parts.next();

    if method.is_none() || path.is_none() || version != Some("HTTP/1.1") || parts.next().is_some() {
        send_empty_response(&mut stream, StatusCode::BadRequest, false)?;
        return Ok(());
    }

    // Headers
    let mut headers: Vec<(String, String)> = Vec::new();

    loop {
        let mut line = String::new();
        let bytes_read = reader.read_line(&mut line)?;

        if bytes_read == 0 || line == "\r\n" || line == "\n" {
            break;
        }

        let Some((header, value)) = line.split_once(':') else {
            send_empty_response(&mut stream, StatusCode::BadRequest, false)?;
            return Ok(());
        };

        let header = header.trim();

        if header.is_empty() {
            send_empty_response(&mut stream, StatusCode::BadRequest, false)?;
            return Ok(());
        }

        headers.push((header.to_ascii_lowercase(), value.trim().to_string()));
    }

    // Content-Length
    let mut content_lengths = headers
        .iter()
        .filter(|(header, _)| header == "content-length");

    const MAX_BODY_SIZE: usize = 10 * 1024 * 1024;

    let content_length = match content_lengths.next() {
        Some((_, value)) => match value.parse::<usize>() {
            Ok(length) if content_lengths.next().is_none() => length,
            _ => {
                send_empty_response(&mut stream, StatusCode::BadRequest, false)?;
                return Ok(());
            }
        },

        None => 0,
    };

    if content_length > MAX_BODY_SIZE {
        send_empty_response(&mut stream, StatusCode::ContentTooLarge, false)?;
        return Ok(());
    }

    let mut request_body = vec![0u8; content_length];
    reader.read_exact(&mut request_body)?;

    debug!("Method: {:?}", method);
    debug!("Path: {:?}", path);
    debug!("Version: {:?}", version);
    debug!("Headers: {:#?}", headers);
    debug!("Request body size: {} bytes", request_body.len());
    debug!("File path: {:?}", file_path);

    // Compression
    let compression = headers
        .iter()
        .find(|(header, _)| header == "accept-encoding")
        .and_then(|(_, value)| {
            value.split(',').find_map(|encoding| {
                let encoding = encoding.trim();

                if encoding.eq_ignore_ascii_case("gzip") {
                    Some("gzip")
                } else {
                    None
                }
            })
        });

    // Connection
    let close_connection = headers
        .iter()
        .find(|(header, _)| header == "connection")
        .is_some_and(|(_, value)| {
            value
                .split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("close"))
        });

    match (method, path) {
        // GET /
        (Some("GET"), Some("/")) => {
            send_response(
                &mut stream,
                StatusCode::Ok,
                "",
                compression,
                close_connection,
            )?;
        }

        // GET /user-agent
        (Some("GET"), Some("/user-agent")) => {
            let message = headers
                .iter()
                .find(|(header, _)| header == "user-agent")
                .map_or("", |(_, value)| value.as_str());

            send_response(
                &mut stream,
                StatusCode::Ok,
                message,
                compression,
                close_connection,
            )?;
        }

        // GET /echo/{message}
        (Some("GET"), Some(path)) if path.starts_with("/echo/") => {
            let message = &path["/echo/".len()..];

            send_response(
                &mut stream,
                StatusCode::Ok,
                message,
                compression,
                close_connection,
            )?;
        }

        // GET /files/{filename}
        (Some("GET"), Some(path)) if path.starts_with("/files/") => {
            let file_name = &path["/files/".len()..];
            let file_name = PathBuf::from(file_name);

            // Allow only a single file name
            // Invalid file paths:
            // folder/file.txt
            // ../file.txt
            // ../../file.txt
            // /absolute/path/file.txt
            // .
            // ..

            let mut components = file_name.components();

            if !matches!(components.next(), Some(Component::Normal(_)))
                || components.next().is_some()
            {
                send_empty_response(&mut stream, StatusCode::BadRequest, close_connection)?;
                return Ok(());
            }

            // Valid file paths:
            // file.txt
            // ./file.txt
            let requested_file = file_path.join(file_name);

            match fs::File::open(&requested_file) {
                Ok(mut file) => {
                    let metadata = file.metadata()?;

                    // Not a regular file (maybe a directory)
                    if !metadata.is_file() {
                        send_empty_response(&mut stream, StatusCode::NotFound, close_connection)?;
                        return Ok(());
                    }

                    let file_size = metadata.len();

                    write_response_headers(
                        &mut stream,
                        StatusCode::Ok,
                        "application/octet-stream",
                        file_size,
                        None,
                        close_connection,
                    )?;

                    std::io::copy(&mut file, &mut stream)?;
                }

                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    send_empty_response(&mut stream, StatusCode::NotFound, close_connection)?;
                }

                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    send_empty_response(&mut stream, StatusCode::Forbidden, close_connection)?;
                }

                Err(e) => return Err(e.into()),
            }
        }

        // POST /files/{filename}
        (Some("POST"), Some(path)) if path.starts_with("/files/") => {
            let file_name = &path["/files/".len()..];
            let file_name = PathBuf::from(file_name);

            // Allow only a single file name
            let mut components = file_name.components();

            if !matches!(components.next(), Some(Component::Normal(_)))
                || components.next().is_some()
            {
                send_empty_response(&mut stream, StatusCode::BadRequest, close_connection)?;
                return Ok(());
            }

            let requested_file = file_path.join(file_name);

            fs::write(requested_file, request_body)?;

            send_empty_response(&mut stream, StatusCode::Created, close_connection)?;
        }

        // Not Found
        _ => {
            send_empty_response(&mut stream, StatusCode::NotFound, close_connection)?;
        }
    }

    if close_connection {
        stream.shutdown(Shutdown::Both)?;
    }

    Ok(())
}

fn send_response(
    stream: &mut TcpStream,
    status: StatusCode,
    message: &str,
    compression: Option<&str>,
    close_connection: bool,
) -> Result<()> {
    let (body, encoding) = match compression {
        Some("gzip") => {
            let mut encoder = GzEncoder::new(Vec::new(), Compression::default());

            encoder.write_all(message.as_bytes())?;

            (encoder.finish()?, Some("gzip"))
        }
        _ => (message.as_bytes().to_vec(), None),
    };

    write_response_headers(
        stream,
        status,
        "text/plain",
        body.len() as u64,
        encoding,
        close_connection,
    )?;

    stream.write_all(&body)?;

    Ok(())
}

fn send_empty_response(
    stream: &mut TcpStream,
    status: StatusCode,
    close_connection: bool,
) -> Result<()> {
    write_response_headers(stream, status, "text/plain", 0, None, close_connection)?;

    Ok(())
}

fn main() -> Result<()> {
    env_logger::init();

    let file_path = std::env::args().nth(1).unwrap_or(".".to_string());
    let file_path = Arc::new(PathBuf::from(file_path));

    // TCP Listener
    let listener = TcpListener::bind("127.0.0.1:4221")?;

    debug!("Listening on 127.0.0.1:4221");
    debug!("Serving files from: {:?}", file_path);

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                debug!("Accepted new connection");

                let file_path = Arc::clone(&file_path);

                std::thread::spawn(move || {
                    if let Err(e) = handle_connection(stream, file_path) {
                        error!("Request handling error: {}", e);
                    }
                });
            }

            Err(e) => error!("Connection error: {}", e),
        }
    }

    Ok(())
}
