//! Test helpers: a local HTTP server that replays canned responses.
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::time::timeout;

type Requests = Arc<Mutex<Vec<String>>>;

#[derive(Clone)]
enum Reply {
    Chunked(usize),
    Capture(Requests),
}

/// One request per connection. The adapters send a fixed-length body or no body.
async fn read_request(socket: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let mut reader = BufReader::new(socket);
    let mut head = String::new();
    let mut length = 0;
    loop {
        let start = head.len();
        if reader.read_line(&mut head).await? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let line = &head[start..];
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| io::ErrorKind::InvalidData)?;
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                return Err(io::ErrorKind::Unsupported.into());
            }
        }
    }
    let mut raw = head.into_bytes();
    if reader.take(length).read_to_end(&mut raw).await? as u64 != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(raw)
}

async fn respond(
    mut socket: impl AsyncRead + AsyncWrite + Unpin,
    status: &str,
    body: &[u8],
    reply: Reply,
) -> io::Result<()> {
    let raw = read_request(&mut socket).await?;
    match reply {
        Reply::Chunked(split) => {
            let head = format!("HTTP/1.1 {status}\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n");
            socket.write_all(head.as_bytes()).await?;
            let (a, b) = body.split_at(split.min(body.len()));
            for part in [a, b] {
                if !part.is_empty() {
                    socket
                        .write_all(format!("{:x}\r\n", part.len()).as_bytes())
                        .await?;
                    socket.write_all(part).await?;
                    socket.write_all(b"\r\n").await?;
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
            socket.write_all(b"0\r\n\r\n").await?;
        }
        Reply::Capture(log) => {
            log.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&raw).into_owned());
            let head = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
            socket.write_all(head.as_bytes()).await?;
            socket.write_all(body).await?;
        }
    }
    // Send FIN first. Let the peer consume the response before dropping the socket.
    socket.shutdown().await?;
    let _ = timeout(Duration::from_secs(2), socket.read(&mut [0])).await;
    Ok(())
}

async fn listen(status: &'static str, body: Vec<u8>, reply: Reply) -> String {
    // Prefer IPv6 because IPv4 loopback produced connection resets on Windows.
    // Both addresses are local, including the fallback on IPv4-only runners.
    let addresses: [SocketAddr; 2] = [
        (Ipv6Addr::LOCALHOST, 0).into(),
        (Ipv4Addr::LOCALHOST, 0).into(),
    ];
    let listener = TcpListener::bind(&addresses[..]).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let (body, reply) = (body.clone(), reply.clone());
            tokio::spawn(async move {
                // A cancelled client can disconnect during either read or write.
                let _ = respond(socket, status, &body, reply).await;
            });
        }
    });
    format!("http://{addr}")
}

pub async fn serve(status: &'static str, body: Vec<u8>, split: usize) -> String {
    listen(status, body, Reply::Chunked(split)).await
}

pub async fn serve_capture(status: &'static str, body: Vec<u8>) -> (String, Requests) {
    let seen = Requests::default();
    let base = listen(status, body, Reply::Capture(seen.clone())).await;
    (base, seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn waits_for_the_entire_request_before_returning_an_empty_error() {
        let (mut socket, server) = tokio::io::duplex(16384);
        socket
            .write_all(b"POST / HTTP/1.1\r\nContent-Length: 8193\r\n\r\nx")
            .await
            .unwrap();
        let response = respond(server, "418 I'm a teapot", &[], Reply::Chunked(0));
        tokio::pin!(response);
        assert!(futures_util::poll!(&mut response).is_pending());
        // The server must not even begin the response until the last request byte arrives.
        let mut first = [0; 1];
        assert!(futures_util::poll!(std::pin::pin!(socket.read(&mut first))).is_pending());
        socket.write_all(&[b'x'; 8192]).await.unwrap();
        socket.shutdown().await.unwrap();
        response.await.unwrap();
        let mut raw = String::new();
        socket.read_to_string(&mut raw).await.unwrap();
        assert!(raw.starts_with("HTTP/1.1 418 "));
        assert!(raw.ends_with("\r\n\r\n0\r\n\r\n"));
    }

    #[tokio::test]
    async fn capture_does_not_log_or_answer_a_truncated_request() {
        let (mut socket, server) = tokio::io::duplex(1024);
        let seen = Requests::default();
        socket
            .write_all(b"POST / HTTP/1.1\r\nContent-Length: 4\r\n\r\nx")
            .await
            .unwrap();
        socket.shutdown().await.unwrap();
        let result = respond(server, "200 OK", &[], Reply::Capture(seen.clone())).await;
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        let mut response = Vec::new();
        socket.read_to_end(&mut response).await.unwrap();
        assert!(seen.lock().unwrap().is_empty());
        assert!(response.is_empty());
    }

    #[tokio::test]
    async fn concurrent_responses_reach_the_client_without_transport_errors() {
        let chunked = serve("401 Unauthorized", vec![], 0).await;
        let (fixed, seen) = serve_capture("401 Unauthorized", vec![]).await;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let mut requests = tokio::task::JoinSet::new();
        for url in [chunked, fixed] {
            for _ in 0..16 {
                let request = client.post(&url).body("synthetic");
                requests.spawn(async move {
                    let response = request.send().await.unwrap();
                    assert_eq!(response.status(), 401);
                    assert!(response.bytes().await.unwrap().is_empty());
                });
            }
        }
        while let Some(result) = requests.join_next().await {
            result.unwrap();
        }
        assert_eq!(seen.lock().unwrap().len(), 16);
    }
}
