use anyhow::Result;
use log::{debug, error};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, PathBuf};
use std::sync::Arc;

fn handle_connection(mut stream: TcpStream, file_path: Arc<PathBuf>) -> Result<()> {
    let mut reader = BufReader::new(&stream);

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

    let mut headers: HashMap<String, String> = HashMap::new();

    loop {
        let mut line = String::new();
        let bytes_read = reader.read_line(&mut line)?;

        if bytes_read == 0 || line == "\r\n" {
            break;
        }

        if let Some((header, value)) = line.split_once(':') {
            headers.insert(header.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }

    debug!("Method: {:?}", method);
    debug!("Path: {:?}", path);
    debug!("Version: {:?}", version);
    debug!("Headers: {:?}", headers);
    debug!("File path: {:?}", file_path);

    match (method, path) {
        (Some("GET"), Some("/")) => {
            send_response(&mut stream, "")?;
        }

        (Some("GET"), Some("/user-agent")) => {
            let message = headers.get("user-agent").map_or("", String::as_str);
            send_response(&mut stream, message)?;
        }

        (Some("GET"), Some(path)) if path.starts_with("/echo/") => {
            let message = &path["/echo/".len()..];
            send_response(&mut stream, message)?;
        }

        (Some("GET"), Some(path)) if path.starts_with("/files/") => {
            let file_name = &path["/files/".len()..];
            let file_name = PathBuf::from(file_name);

            // Allow only single file name
            // Invalid file paths:
            // folder/file.txt
            // ../file.txt
            // ../../file.txt
            // /absolute/path/file.txt
            // .
            // ..
            if file_name.components().count() != 1
                || !matches!(file_name.components().next(), Some(Component::Normal(_)))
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

                    let mut file_reader = BufReader::new(file);
                    std::io::copy(&mut file_reader, &mut stream)?;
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

        _ => {
            stream.write_all(b"HTTP/1.1 404 NOT FOUND\r\nContent-Length: 0\r\n\r\n")?;
        }
    }

    Ok(())
}

fn send_response(stream: &mut TcpStream, message: &str) -> Result<()> {
    let response = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/plain\r\n\
         Content-Length: {}\r\n\
         \r\n\
         {}",
        message.len(),
        message
    );

    stream.write_all(response.as_bytes())?;

    Ok(())
}

fn main() -> Result<()> {
    env_logger::init();

    let file_path = std::env::args().nth(1).unwrap_or(".".to_string());
    let file_path = Arc::new(PathBuf::from(file_path));

    let listener = TcpListener::bind("127.0.0.1:4221")?;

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
