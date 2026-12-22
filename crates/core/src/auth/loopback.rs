//! Waits on this computer for the browser to come back from Microsoft's page.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use reqwest::Url;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

const GO_BACK: &str = "You can close this tab and go back to Prism Rust.";
/// Browsers and servers commonly stop at 8 KiB too.
const LONGEST_LINE: u64 = 8 * 1024;

/// Listens until it is dropped, which frees the port.
pub(super) struct Loopback {
    v4: TcpListener,
    /// `localhost` can mean `::1` to a browser. `None` when this computer has no IPv6, or when
    /// another program has the port there.
    v6: Option<TcpListener>,
    port: u16,
}

impl Loopback {
    pub async fn bind() -> io::Result<Self> {
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = v4.local_addr()?.port();
        let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await;
        if let Err(err) = &v6 {
            tracing::debug!("listening for the browser on IPv4 alone: {err}");
        }
        Ok(Self {
            v4,
            v6: v6.ok(),
            port,
        })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://localhost:{}", self.port)
    }

    /// The URL of the first `GET /`, which holds the code: never log it. Whatever else connects is
    /// turned away. Each connection has a task of its own, because a browser may open one, send
    /// nothing on it, and use another.
    pub async fn redirect(self) -> Url {
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                accepted = self.accept() => match accepted {
                    Ok(stream) => {
                        connections.spawn(serve(stream));
                    }
                    Err(err) => {
                        // Usually a browser that hung up at once. The pause is for an error that
                        // stays, such as too many open files.
                        tracing::debug!("a connection from the browser failed: {err}");
                        sleep(Duration::from_millis(100)).await;
                    }
                },
                Some(served) = connections.join_next() => {
                    if let Ok(Some(url)) = served {
                        return url;
                    }
                }
            }
        }
    }

    async fn accept(&self) -> io::Result<TcpStream> {
        let v6 = async {
            match &self.v6 {
                Some(listener) => listener.accept().await,
                None => std::future::pending().await,
            }
        };
        let (stream, _) = tokio::select! {
            accepted = self.v4.accept() => accepted?,
            accepted = v6 => accepted?,
        };
        Ok(stream)
    }
}

/// Answers one request. The URL it asked for, when that is the redirect.
async fn serve(stream: TcpStream) -> Option<Url> {
    let mut stream = BufReader::new(stream);
    let mut line = Vec::new();
    let mut start = (&mut stream).take(LONGEST_LINE);
    start.read_until(b'\n', &mut line).await.ok()?;
    if line.is_empty() {
        return None;
    }
    let url = redirect_url(&line);
    let (status, text) = match &url {
        Some(_) => ("200 OK", GO_BACK),
        None if !line.ends_with(b"\n") => ("414 URI Too Long", "This address is too long."),
        None => ("404 Not Found", "Nothing is here."),
    };
    // A socket closed with a part of the request unread is reset, and the browser then shows an
    // error in place of the answer.
    let _ = timeout(Duration::from_secs(5), skip_headers(&mut stream)).await;
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
    // A browser that has gone away has still brought the code.
    let _ = stream.write_all(answer.as_bytes()).await;
    let _ = stream.shutdown().await;
    url
}

/// The URL in `GET /?... HTTP/1.1`. `None` for any other request, a cut one included.
fn redirect_url(line: &[u8]) -> Option<Url> {
    let line = std::str::from_utf8(line).ok()?.strip_suffix('\n')?;
    let target = line.strip_prefix("GET ")?.split(' ').next()?;
    let url = Url::parse(&format!("http://localhost{target}")).ok()?;
    (url.path() == "/").then_some(url)
}

async fn skip_headers(stream: &mut BufReader<TcpStream>) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        stream
            .take(LONGEST_LINE)
            .read_until(b'\n', &mut line)
            .await?;
        if matches!(line.as_slice(), b"" | b"\n" | b"\r\n") {
            return Ok(());
        }
    }
}
