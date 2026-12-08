use anyhow::Result;
use log::{debug, error};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

fn handle_connection(mut stream: TcpStream) -> Result<()> {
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
        reader.read_line(&mut line)?;

        if line == "\r\n" || line.is_empty() {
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

    let listener = TcpListener::bind("127.0.0.1:4221").expect("Port not free");

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                debug!("Accepted new connection");
                handle_connection(stream)?;
            }
            Err(e) => error!("Connection error: {}", e),
        }
    }

    Ok(())
}
