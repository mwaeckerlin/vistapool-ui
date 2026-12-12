//! The status page of the Wi-Fi module, the source that is always on. A `Source` only reads: it
//! sends the module no request that changes anything. The Modbus gateway and the Vistapool cloud,
//! which also write, implement `ControlSource` in `control` (ARCHITECTURE.md, chapter 9). The
//! failures of a read are shared by all three.

use readings::{ParseError, StatusPage, parse_status_page};
use serde::Serialize;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Every way a read of the controller can fail.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceError {
    /// No connection: name lookup, refused, unreachable, dropped.
    Unreachable { detail: String },
    Timeout { seconds: f64 },
    /// An answer with a status other than 200.
    Status { status: u16 },
    /// An answer that is no status page, or a Modbus or cloud answer that cannot be read.
    Unreadable { detail: String },
    /// The source refused the request: a Modbus exception, or a cloud answer of status 400 to 499.
    Rejected { detail: String },
    /// The cloud refused the login of its account.
    Unauthorized { detail: String },
}

impl SourceError {
    /// The reason of `vistapool_poll_errors_total` and `vistapool_source_poll_errors_total`.
    pub fn reason(&self) -> &'static str {
        match self {
            SourceError::Unreachable { .. } => "unreachable",
            SourceError::Timeout { .. } => "timeout",
            SourceError::Status { .. } => "http",
            SourceError::Unreadable { .. } => "parse",
            SourceError::Rejected { .. } => "rejected",
            SourceError::Unauthorized { .. } => "unauthorized",
        }
    }

    /// Whether the source answered at all.
    pub fn answered(&self) -> bool {
        !matches!(self, SourceError::Unreachable { .. } | SourceError::Timeout { .. })
    }
}

/// The reasons of the error counters, each exported from the start.
pub const REASONS: [&str; 6] = ["unreachable", "timeout", "http", "parse", "rejected", "unauthorized"];

pub trait Source: Send + Sync {
    /// The name the system page shows: `local_page`.
    fn kind(&self) -> &'static str;
    /// Reads the current values once.
    fn read(&self) -> BoxFuture<'_, Result<StatusPage, SourceError>>;
    /// The timeout of the following reads; the settings dialog changes it.
    fn set_timeout(&self, timeout: Duration);
}

/// The status page the Wi-Fi module serves at `/` without login: one GET per read.
pub struct LocalPage {
    url: String,
    client: reqwest::Client,
    timeout: std::sync::Mutex<Duration>,
}

fn chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut parts = vec![error.to_string()];
    let mut current = error.source();
    while let Some(e) = current {
        parts.push(e.to_string());
        current = e.source();
    }
    parts.dedup();
    parts.join(": ")
}

/// The longest page the source reads; the measured page has 450 bytes.
const MAX_PAGE: usize = 256 * 1024;

impl LocalPage {
    pub fn new(url: &str, timeout: Duration) -> Result<LocalPage, String> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(0)
            .build()
            .map_err(|e| format!("the HTTP client cannot be built: {e}"))?;
        Ok(LocalPage { url: format!("{url}/"), client, timeout: std::sync::Mutex::new(timeout) })
    }

    fn classify(error: reqwest::Error, timeout: Duration) -> SourceError {
        // the text of a request error holds its address, user information and query included
        let error = error.without_url();
        if error.is_timeout() {
            SourceError::Timeout { seconds: timeout.as_secs_f64() }
        } else {
            SourceError::Unreachable { detail: chain(&error) }
        }
    }

    async fn fetch(&self) -> Result<StatusPage, SourceError> {
        let timeout = *self.timeout.lock().expect("timeout lock");
        let response = self.client.get(&self.url).timeout(timeout).send().await.map_err(|e| LocalPage::classify(e, timeout))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(SourceError::Status { status });
        }
        let body = response.bytes().await.map_err(|e| LocalPage::classify(e, timeout))?;
        if body.len() > MAX_PAGE {
            return Err(SourceError::Unreadable { detail: format!("the page has {} bytes, more than {MAX_PAGE}", body.len()) });
        }
        let html = String::from_utf8_lossy(&body);
        parse_status_page(&html).map_err(|ParseError { detail }| SourceError::Unreadable { detail })
    }
}

impl Source for LocalPage {
    fn kind(&self) -> &'static str {
        "local_page"
    }

    fn read(&self) -> BoxFuture<'_, Result<StatusPage, SourceError>> {
        Box::pin(self.fetch())
    }

    fn set_timeout(&self, timeout: Duration) {
        *self.timeout.lock().expect("timeout lock") = timeout;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Answers one connection with `answer` and returns the request it received.
    async fn serve_once(answer: &'static str) -> (u16, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0u8; 4096];
            let n = stream.read(&mut request).await.unwrap();
            stream.write_all(answer.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&request[..n]).into_owned()
        });
        (port, task)
    }

    #[tokio::test]
    async fn one_get_of_the_root_reads_the_page() {
        let body = "<tr><td>pH</td><td>7.10</td></tr>";
        let answer: &'static str = Box::leak(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).into_boxed_str());
        let (port, task) = serve_once(answer).await;
        let page = LocalPage::new(&format!("http://127.0.0.1:{port}"), Duration::from_secs(5)).unwrap().read().await.unwrap();
        assert_eq!(page.readings["ph"].number(), Some(7.1));
        let request = task.await.unwrap();
        assert!(request.starts_with("GET / HTTP/1.1\r\n"), "{request}");
    }

    #[tokio::test]
    async fn every_failure_is_classified() {
        let (port, _task) = serve_once("HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
        let error = LocalPage::new(&format!("http://127.0.0.1:{port}"), Duration::from_secs(5)).unwrap().read().await.unwrap_err();
        assert_eq!(error, SourceError::Status { status: 500 });
        assert_eq!(error.reason(), "http");
        let (port, _task) = serve_once("HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello").await;
        let error = LocalPage::new(&format!("http://127.0.0.1:{port}"), Duration::from_secs(5)).unwrap().read().await.unwrap_err();
        assert_eq!(error.reason(), "parse");
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
        let error = LocalPage::new(&format!("http://user:SECRET@127.0.0.1:{closed}"), Duration::from_secs(5)).unwrap().read().await.unwrap_err();
        assert_eq!(error.reason(), "unreachable");
        assert!(!format!("{error:?}").contains("SECRET"), "{error:?}");
        let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = silent.local_addr().unwrap().port();
        let source = LocalPage::new(&format!("http://127.0.0.1:{port}"), Duration::from_secs(5)).unwrap();
        source.set_timeout(Duration::from_millis(300));
        let error = source.read().await.unwrap_err();
        assert_eq!(error, SourceError::Timeout { seconds: 0.3 });
        drop(silent);
    }
}
