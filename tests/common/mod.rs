//! A tiny HTTP/1.1 server on a loopback port that serves `fixtures/site`, so the tests never
//! touch the public internet.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use llms_txt::LINK_MAX_BYTES;

/// One canned reply from the test site.
struct Page {
    path: &'static str,
    status: u16,
    /// Empty sends no `Content-Type` header.
    content_type: &'static str,
    body: Arc<String>,
    location: String,
}

/// A running fixture site. The server thread lives until the test process exits.
pub struct Site {
    pub origin: String,
    /// A loopback URL that refuses connections.
    pub closed: String,
}

/// Reads a fixture and points its placeholders at the test server.
pub fn fixture(name: &str, origin: &str, closed: &str) -> String {
    let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .replace("{{origin}}", origin)
        .replace("{{closed}}", closed)
}

/// A loopback origin with nothing listening on it.
fn closed_origin() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port())
}

fn pages(origin: &str, closed: &str) -> Vec<Page> {
    let md = "text/markdown; charset=utf-8";
    let text = |s: &str| Arc::new(s.to_string());
    let start = Arc::new(fixture("site/start.md", origin, closed));
    let mut manual = String::new();
    while manual.len() as u64 <= LINK_MAX_BYTES {
        manual.push_str(&start);
    }
    let manual = Arc::new(manual);
    let huge = Arc::new(format!("# Huge\n{}", "a".repeat(6 * 1024 * 1024)));
    let page = |path, status, content_type, body: &Arc<String>| Page {
        path,
        status,
        content_type,
        body: Arc::clone(body),
        location: String::new(),
    };
    let redirect =
        |path, status, location: String| Page { path, status, content_type: "text/plain", body: text(""), location };
    let f = |name: &str| Arc::new(fixture(name, origin, closed));
    vec![
        page("/good/llms.txt", 200, "text/plain; charset=utf-8", &f("site/good.txt")),
        page("/broken/llms.txt", 200, md, &f("site/broken.txt")),
        page("/notitle/llms.txt", 200, md, &f("no_title.txt")),
        page("/badlinks/llms.txt", 200, md, &f("bad_links.txt")),
        page("/html/llms.txt", 200, "text/html; charset=utf-8", &f("html.txt")),
        page("/json/llms.txt", 200, "application/json", &f("valid.txt")),
        page("/untyped/llms.txt", 200, "", &f("valid.txt")),
        page("/huge/llms.txt", 200, "text/plain", &huge),
        page("/error/llms.txt", 500, "text/plain", &text("boom\n")),
        page("/gone/llms.txt", 410, "text/plain", &text("gone\n")),
        redirect("/moved/llms.txt", 301, format!("{origin}/good/llms.txt")),
        redirect("/loop/llms.txt", 302, "/loop/llms.txt".to_string()),
        page("/docs/start.md", 200, md, &start),
        page("/docs/api.md", 200, md, &start),
        page("/docs/no-head.md", 200, md, &start),
        page("/docs/manual.md", 200, md, &manual),
        page("/good/docs/guide.md", 200, md, &start),
        redirect("/old/start.md", 302, "/docs/start.md".to_string()),
        page("/docs/error.md", 500, "text/plain", &text("boom\n")),
    ]
}

impl Site {
    /// Starts the site on `127.0.0.1:0`.
    pub fn start() -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let closed = closed_origin();
        let pages = Arc::new(pages(&origin, &closed));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let pages = Arc::clone(&pages);
                thread::spawn(move || {
                    let _ = serve(stream, &pages);
                });
            }
        });
        Site { origin, closed }
    }
}

/// Answers one request from the fixed list of pages, else 404, and closes the connection.
fn serve(stream: TcpStream, pages: &[Page]) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header == "\r\n" || header == "\n" {
            break;
        }
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let head = method == "HEAD";

    if path == "/slow/llms.txt" {
        // Longer than the client's timeout in the tests that use it.
        thread::sleep(Duration::from_secs(3));
    }
    let not_found = Page {
        path: "",
        status: 404,
        content_type: "text/plain",
        body: Arc::new("not found\n".into()),
        location: String::new(),
    };
    let refused = Page {
        path: "",
        status: 405,
        content_type: "text/plain",
        body: Arc::new(String::new()),
        location: String::new(),
    };
    let page = if path == "/docs/no-head.md" && head {
        &refused
    } else {
        pages.iter().find(|p| p.path == path).unwrap_or(&not_found)
    };

    let mut out = stream;
    let mut headers = format!(
        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        page.status,
        reason(page.status),
        page.body.len()
    );
    if !page.content_type.is_empty() {
        headers.push_str(&format!("Content-Type: {}\r\n", page.content_type));
    }
    if !page.location.is_empty() {
        headers.push_str(&format!("Location: {}\r\n", page.location));
    }
    headers.push_str("\r\n");
    out.write_all(headers.as_bytes())?;
    if !head {
        out.write_all(page.body.as_bytes())?;
    }
    out.flush()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        301 => "Moved Permanently",
        302 => "Found",
        404 => "Not Found",
        405 => "Method Not Allowed",
        410 => "Gone",
        500 => "Internal Server Error",
        _ => "",
    }
}
