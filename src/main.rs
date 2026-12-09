use anyhow::Result;
use flate2::Compression;
use flate2::write::GzEncoder;
use log::{debug, error};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, PathBuf};
use std::sync::Arc;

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
        stream.write_all(b"HTTP/1.1 400 BAD REQUEST\r\nContent-Length: 0\r\n\r\n")?;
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
            stream.write_all(b"HTTP/1.1 400 BAD REQUEST\r\nContent-Length: 0\r\n\r\n")?;
            return Ok(());
        };

        let header = header.trim();

        if header.is_empty() {
            stream.write_all(b"HTTP/1.1 400 BAD REQUEST\r\nContent-Length: 0\r\n\r\n")?;
            return Ok(());
        }

        headers.push((header.to_ascii_lowercase(), value.trim().to_string()));
    }

    let mut content_lengths = headers
        .iter()
        .filter(|(header, _)| header == "content-length");

    const MAX_BODY_SIZE: usize = 10 * 1024 * 1024;

    let content_length = match content_lengths.next() {
        Some((_, value)) => match value.parse::<usize>() {
            Ok(length) if content_lengths.next().is_none() => length,
            _ => {
                stream.write_all(b"HTTP/1.1 400 BAD REQUEST\r\nContent-Length: 0\r\n\r\n")?;
                return Ok(());
            }
        },

        None => 0,
    };

    if content_length > MAX_BODY_SIZE {
        stream.write_all(b"HTTP/1.1 413 CONTENT TOO LARGE\r\nContent-Length: 0\r\n\r\n")?;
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

    let compression = headers
        .iter()
        .find(|(header, _)| header == "accept-encoding")
        .map(|(_, value)| value.as_str());

    match (method, path) {
        // GET /
        (Some("GET"), Some("/")) => {
            send_response(&mut stream, "", compression)?;
        }

        // GET /user-agent
        (Some("GET"), Some("/user-agent")) => {
            let message = headers
                .iter()
                .find(|(header, _)| header == "user-agent")
                .map_or("", |(_, value)| value.as_str());

            send_response(&mut stream, message, compression)?;
        }

        // GET /echo/{message}
        (Some("GET"), Some(path)) if path.starts_with("/echo/") => {
            let message = &path["/echo/".len()..];

            send_response(&mut stream, message, compression)?;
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
                stream.write_all(b"HTTP/1.1 400 BAD REQUEST\r\nContent-Length: 0\r\n\r\n")?;
                return Ok(());
            }

            // Valid file paths:
            // file.txt
            // ./file.txt
            let requested_file = file_path.join(file_name);

            match fs::File::open(&requested_file) {
                Ok(file) => {
                    let metadata = file.metadata()?;

                    // Not a regular file (maybe a directory)
                    if !metadata.is_file() {
                        stream.write_all(b"HTTP/1.1 404 NOT FOUND\r\nContent-Length: 0\r\n\r\n")?;
                        return Ok(());
                    }

                    let file_size = metadata.len();

                    stream.write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\n\
                             Content-Type: application/octet-stream\r\n\
                             Content-Length: {}\r\n\
                             \r\n",
                            file_size
                        )
                        .as_bytes(),
                    )?;
                    let mut file = file;

                    std::io::copy(&mut file, &mut stream)?;
                }

                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    stream.write_all(b"HTTP/1.1 404 NOT FOUND\r\nContent-Length: 0\r\n\r\n")?;
                }

                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    stream.write_all(b"HTTP/1.1 403 FORBIDDEN\r\nContent-Length: 0\r\n\r\n")?;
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
                stream.write_all(b"HTTP/1.1 400 BAD REQUEST\r\nContent-Length: 0\r\n\r\n")?;
                return Ok(());
            }

            let requested_file = file_path.join(file_name);

            fs::write(requested_file, request_body)?;

            stream.write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\n\r\n")?;
        }

        // Not Found
        _ => {
            stream.write_all(b"HTTP/1.1 404 NOT FOUND\r\nContent-Length: 0\r\n\r\n")?;
        }
    }

    Ok(())
}

fn send_response(stream: &mut TcpStream, message: &str, compression: Option<&str>) -> Result<()> {
    let (body, encoding) = match compression {
        Some("gzip") => {
            let mut encoder = GzEncoder::new(Vec::new(), Compression::default());

            encoder.write_all(message.as_bytes())?;

            (encoder.finish()?, Some("gzip"))
        }
        _ => (message.as_bytes().to_vec(), None),
    };

    let mut response = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/plain\r\n\
         Content-Length: {}\r\n",
        body.len()
    );

    if let Some(encoding) = encoding {
        response.push_str(&format!("Content-Encoding: {}\r\n", encoding));
    }

    response.push_str("\r\n");

    stream.write_all(response.as_bytes())?;
    stream.write_all(&body)?;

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
