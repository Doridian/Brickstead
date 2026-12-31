//! `/metrics` over plain HTTP: a request a connection, read only as far as
//! need be. It may be open to anybody by mistake, so there's a limit to how
//! much one sends, how long it takes, and how many there are at once.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

use super::Metrics;

/// Longest request, in bytes, with all its headers.
const LONGEST: usize = 8 << 10;
/// How long somebody has to ask and to take the answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// Connections at once; more are hung up on.
const AT_ONCE: usize = 16;

/// Answer whoever comes, for good.
pub async fn run(listener: TcpListener, metrics: Arc<Metrics>) {
    let room = Arc::new(Semaphore::new(AT_ONCE));
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            // They're gone already, or there are too many files open.
            Err(err) => {
                log::debug!("metrics: {err}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let Ok(turn) = room.clone().try_acquire_owned() else {
            continue;
        };
        let metrics = metrics.clone();
        tokio::spawn(async move {
            // (Whether they got it is their business.)
            let _ = tokio::time::timeout(PATIENCE, answer(stream, &metrics)).await;
            drop(turn);
        });
    }
}

async fn answer(mut stream: TcpStream, metrics: &Metrics) -> std::io::Result<()> {
    let mut asked = Vec::new();
    let whole = loop {
        if asked.windows(4).any(|w| w == b"\r\n\r\n") {
            break true;
        }
        if asked.len() >= LONGEST {
            break false;
        }
        let mut some = [0; 1024];
        match stream.read(&mut some).await? {
            0 => return Ok(()),
            n => asked.extend(&some[..n]),
        }
    };
    let line = asked.split(|&b| b == b'\r').next().unwrap_or_default();
    let line = String::from_utf8_lossy(line);
    let mut words = line.split(' ');
    let (method, target) = (words.next(), words.next().unwrap_or_default());
    let path = target.split('?').next().unwrap_or_default();
    let (status, body) = match (method, path) {
        _ if !whole => ("431 Request Header Fields Too Large", "too long\n".into()),
        (Some("GET" | "HEAD"), "/metrics") => ("200 OK", metrics.text()),
        (Some("GET" | "HEAD"), _) => ("404 Not Found", "there's only /metrics here\n".into()),
        _ => ("405 Method Not Allowed", "only GET\n".into()),
    };
    let allow = match status.starts_with("405") {
        true => "Allow: GET, HEAD\r\n",
        false => "",
    };
    // (Prometheus's text format, which `version` is of.)
    let mut said = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\n\
         Content-Length: {}\r\n{allow}Connection: close\r\n\r\n",
        body.len()
    );
    if method != Some("HEAD") {
        said += &body;
    }
    stream.write_all(said.as_bytes()).await?;
    stream.shutdown().await
}
