# HTTP Server in Rust

A simple HTTP/1.1 server built from scratch in Rust using `TcpListener` and `TcpStream`

## Features

- TCP-based HTTP/1.1 server
- Request line and header parsing
- GET and POST request handling
- `Content-Length` parsing and request body handling
- Gzip response compression using `flate2`
- `Connection: close` header support
- File upload and download
- Basic path traversal protection
- HTTP status code handling through an enum
- Concurrent connection handling using threads
- Request and error logging

## Routes

| Method | Route | Description |
|------|---------------------|-----------------------------------|
| GET  | `/`                 | Returns an empty response         |
| GET  | `/user-agent`       | Returns the client's User-Agent   |
| GET  | `/echo/{message}`   | Returns the provided message      |
| GET  | `/files/{filename}` | Reads and returns a file          |
| POST | `/files/{filename}` | Writes the request body to a file |

## Requirements

- Rust
- Cargo

## Getting Started

Clone the repository:

```bash
git clone https://github.com/tams3d/http-rs.git
cd http-rs
```

Install dependencies:

```bash
cargo build
```

Run the server:

```bash
cargo run -- .
```

The server listens on:

```text
127.0.0.1:4221
```

## License

Licensed under the Apache License, Version 2.0.
