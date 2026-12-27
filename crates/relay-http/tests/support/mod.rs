//! A minimal HTTP/1.1 server for the executor tests: enough protocol to
//! exercise the client, nothing more.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub struct TestServer {
    pub addr: SocketAddr,
    /// TCP connections accepted so far.
    pub connections: Arc<AtomicUsize>,
}

impl TestServer {
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }
}

pub struct Received {
    pub method: String,
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Received {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub async fn start() -> TestServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let connections = Arc::new(AtomicUsize::new(0));
    let counter = connections.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { break };
            counter.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(serve(stream));
        }
    });
    TestServer { addr, connections }
}

async fn read_request(stream: &mut TcpStream, buffer: &mut Vec<u8>) -> Option<Received> {
    let header_end = loop {
        if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        let mut chunk = [0u8; 8192];
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next()?.split(' ');
    let method = request_line.next()?.to_string();
    let target = request_line.next()?.to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| {
            l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    let length: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    while buffer.len() < header_end + length {
        let mut chunk = [0u8; 8192];
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let body = buffer[header_end..header_end + length].to_vec();
    buffer.drain(..header_end + length);
    Some(Received { method, target, headers, body })
}

fn json_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r")
}

async fn respond(stream: &mut TcpStream, status: &str, headers: &[(&str, String)], body: &[u8]) {
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n", body.len());
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.flush().await;
}

/// gzip with a single stored (uncompressed) deflate block.
fn gzip_stored(data: &[u8]) -> Vec<u8> {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    crc = !crc;
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    out.push(1);
    let length = data.len() as u16;
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&(!length).to_le_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

async fn serve(mut stream: TcpStream) {
    let mut buffer = Vec::new();
    while let Some(request) = read_request(&mut stream, &mut buffer).await {
        let (path, query) = request.target.split_once('?').unwrap_or((&request.target, ""));
        let json = [("Content-Type", "application/json".to_string())];
        match path {
            "/json" => {
                respond(&mut stream, "200 OK", &json, br#"{"ok":true,"items":[1,2,3]}"#).await
            }
            "/echo" => {
                let headers: Vec<String> = request
                    .headers
                    .iter()
                    .map(|(k, v)| format!("\"{}\":\"{}\"", k.to_ascii_lowercase(), json_escape(v)))
                    .collect();
                let body = format!(
                    "{{\"method\":\"{}\",\"target\":\"{}\",\"headers\":{{{}}},\"body\":\"{}\"}}",
                    request.method,
                    json_escape(&request.target),
                    headers.join(","),
                    json_escape(&String::from_utf8_lossy(&request.body)),
                );
                respond(&mut stream, "200 OK", &json, body.as_bytes()).await
            }
            "/status" => {
                let status =
                    if query.is_empty() { "200 OK".to_string() } else { format!("{query} Status") };
                respond(&mut stream, &status, &[], b"").await
            }
            "/redirect" => {
                let remaining: u32 = query.parse().unwrap_or(0);
                let location = if remaining <= 1 {
                    "/echo".to_string()
                } else {
                    format!("/redirect?{}", remaining - 1)
                };
                respond(&mut stream, "302 Found", &[("Location", location)], b"").await
            }
            "/redirect307" => {
                respond(&mut stream, "307 Temporary Redirect", &[("Location", "/echo".into())], b"")
                    .await
            }
            "/redirect-away" => {
                respond(&mut stream, "302 Found", &[("Location", query.to_string())], b"").await
            }
            "/slow" => {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                respond(&mut stream, "200 OK", &[], b"late").await
            }
            "/slow-body" => {
                let head = "HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n";
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&[b'x'; 10]).await;
                let _ = stream.flush().await;
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            }
            "/big" => {
                let size: usize = query.parse().unwrap_or(0);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nContent-Type: application/octet-stream\r\n\r\n"
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let chunk = vec![b'a'; 64 * 1024];
                let mut sent = 0;
                while sent < size {
                    let n = chunk.len().min(size - sent);
                    if stream.write_all(&chunk[..n]).await.is_err() {
                        return;
                    }
                    sent += n;
                }
                let _ = stream.flush().await;
            }
            "/cookies/set" => {
                respond(
                    &mut stream,
                    "200 OK",
                    &[("Set-Cookie", "session=abc123; Path=/; HttpOnly".into())],
                    b"set",
                )
                .await
            }
            "/gzip" => {
                let body = gzip_stored(br#"{"compressed":true}"#);
                respond(
                    &mut stream,
                    "200 OK",
                    &[
                        ("Content-Type", "application/json".into()),
                        ("Content-Encoding", "gzip".into()),
                    ],
                    &body,
                )
                .await
            }
            "/drop" => return,
            _ => respond(&mut stream, "404 Not Found", &[], b"not found").await,
        }
        if request.header("connection").is_some_and(|v| v.eq_ignore_ascii_case("close")) {
            return;
        }
    }
}
