use anyhow::Result;
use log::{debug, error};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

fn main() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:4221").expect("Port not free");

    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                debug!("Accepted new connection");

                let mut reader = BufReader::new(&stream);

                let mut request_line = String::new();
                reader.read_line(&mut request_line)?;

                if request_line.trim().is_empty() {
                    error!("Empty request");
                    continue;
                }

                debug!("Request: {}", request_line.trim());

                const SUCCESS_RESPONSE: &[u8] = b"HTTP/1.1 200 OK\r\n\r\n";
                const FAILURE_RESPONSE: &[u8] = b"HTTP/1.1 404 NOT FOUND\r\n\r\n";

                // GET /users HTTP/1.1
                // method path version
                let mut parts = request_line.split_whitespace();

                let method = parts.next();
                let path = parts.next();

                match (method, path) {
                    // GET / HTTP/1.1
                    (Some("GET"), Some("/")) => {
                        stream.write_all(SUCCESS_RESPONSE)?;
                    }

                    // GET /echo/abc HTTP/1.1
                    (Some("GET"), Some(path)) if path.starts_with("/echo/") => {
                        let message = &path["/echo/".len()..];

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
                    }

                    // 404 for any unmatched methods and paths
                    _ => {
                        stream.write_all(FAILURE_RESPONSE)?;
                    }
                }
            }
            Err(e) => error!("Connection error: {}", e),
        }
    }

    Ok(())
}
