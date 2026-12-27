//! The small HTTP client the checker needs: `GET` and `HEAD` with a timeout, a body limit,
//! and redirects followed by hand so the final URL is known.

use std::io::{self, Read};
use std::time::Duration;

use url::Url;

/// How many redirects a request follows before it gives up.
pub const MAX_REDIRECTS: usize = 10;

const USER_AGENT: &str = concat!("llms-txt-check/", env!("CARGO_PKG_VERSION"));

/// A request method the checker sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
}

impl Method {
    fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
        }
    }
}

/// A response after any redirects.
#[derive(Debug)]
pub struct Fetched {
    pub status: u16,
    /// The URL that answered, after redirects.
    pub url: String,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// Why a request produced no usable response.
#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    /// The server answered `status` with a body larger than the limit.
    TooLarge { status: u16 },
    /// The request failed; the text is a short, readable reason.
    Failed(String),
}

/// A client whose every request, redirect hops included one at a time, must finish within
/// one timeout.
pub struct Client {
    agent: ureq::Agent,
}

impl Client {
    pub fn new(timeout: Duration) -> Self {
        let agent = ureq::AgentBuilder::new().timeout(timeout).redirects(0).user_agent(USER_AGENT).build();
        Client { agent }
    }

    /// Sends `method` to `url`, following up to [`MAX_REDIRECTS`] redirects. Reads at most
    /// `max_bytes` of the final body; `None` skips the body.
    pub fn fetch(&self, method: Method, url: &str, max_bytes: Option<u64>) -> Result<Fetched, FetchError> {
        let mut current = Url::parse(url).map_err(|e| FetchError::Failed(format!("invalid URL: {e}")))?;
        let mut method = method;
        for hop in 0..=MAX_REDIRECTS {
            let resp = match self.agent.request_url(method.as_str(), &current).call() {
                Ok(resp) => resp,
                Err(ureq::Error::Status(_, resp)) => resp,
                Err(ureq::Error::Transport(t)) => return Err(FetchError::Failed(describe(&t))),
            };
            let status = resp.status();
            let location = resp.header("location").filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308));
            if let Some(location) = location {
                if hop == MAX_REDIRECTS {
                    return Err(FetchError::Failed(format!("more than {MAX_REDIRECTS} redirects")));
                }
                let next = current.join(location).map_err(|e| FetchError::Failed(format!("bad redirect: {e}")))?;
                if !matches!(next.scheme(), "http" | "https") {
                    return Err(FetchError::Failed(format!("bad redirect: unsupported scheme in {next}")));
                }
                if status == 303 {
                    method = if method == Method::Head { Method::Head } else { Method::Get };
                }
                current = next;
                continue;
            }
            let content_type = resp.header("content-type").unwrap_or("").to_string();
            let final_url = resp.get_url().to_string();
            let mut body = Vec::new();
            if let Some(max) = max_bytes {
                resp.into_reader()
                    .take(max + 1)
                    .read_to_end(&mut body)
                    .map_err(|e| FetchError::Failed(format!("could not read body: {e}")))?;
                if body.len() as u64 > max {
                    return Err(FetchError::TooLarge { status });
                }
            }
            return Ok(Fetched { status, url: final_url, content_type, body });
        }
        unreachable!("the last hop returns")
    }
}

/// A short, readable reason for a transport failure.
fn describe(t: &ureq::Transport) -> String {
    use ureq::ErrorKind;
    let source = std::error::Error::source(t);
    let timed_out = source
        .and_then(|s| s.downcast_ref::<io::Error>())
        .is_some_and(|e| matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock));
    if timed_out {
        return "timed out".to_string();
    }
    let detail = match (t.message(), source) {
        (Some(m), Some(s)) => format!("{m}: {s}"),
        (Some(m), None) => m.to_string(),
        (None, Some(s)) => s.to_string(),
        (None, None) => t.kind().to_string(),
    };
    match t.kind() {
        ErrorKind::InvalidUrl | ErrorKind::UnknownScheme => format!("invalid URL: {detail}"),
        ErrorKind::Dns => {
            // ureq's message repeats the host and port; the resolver's own error is enough.
            let host = t.url().and_then(Url::host_str).unwrap_or("the host");
            let why = source.map_or(detail, |s| s.to_string());
            format!("could not resolve {host}: {why}")
        }
        ErrorKind::ConnectionFailed => format!("could not connect: {detail}"),
        ErrorKind::BadStatus | ErrorKind::BadHeader => format!("malformed response: {detail}"),
        _ => format!("transport error: {detail}"),
    }
}
