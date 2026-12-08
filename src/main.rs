use anyhow::Result;
use log::{debug, error};
use std::io::Write;
use std::net::TcpListener;

fn main() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:4221").expect("Port not free");

    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                debug!("Accepted new connections");
                const RESPONSE: &[u8] = b"HTTP/1.1 200 OK \r\n\r\n";
                stream
                    .write_all(RESPONSE)
                    .expect("Failed to write response");
            }
            Err(e) => error!("Error: {}", e),
        }
    }
    Ok(())
}
