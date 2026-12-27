//! Loads llms.txt from a site or a local file, checks that it is text, and checks its links.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::http::{Client, FetchError, Method};
use crate::parse::{Issue, Link, Section, parse};

/// Largest llms.txt the checker reads.
pub const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;

/// Largest linked page body the link check's `GET` fallback reads.
pub const LINK_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// What the checker was given and how to fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub target: String,
    pub check_links: bool,
    pub strict: bool,
    pub json: bool,
    pub timeout_ms: u64,
}

impl Options {
    /// Options for `target` with every flag off and the default 10 second timeout.
    pub fn new(target: impl Into<String>) -> Self {
        Options { target: target.into(), check_links: false, strict: false, json: false, timeout_ms: 10_000 }
    }
}

/// Whether the checked file came from a site or a local path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Url,
    File,
}

/// The result of checking one linked URL.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkCheck {
    pub url: String,
    pub line: u64,
    pub status: u16,
    pub ok: bool,
    pub error: String,
}

/// Everything the checker found, as printed by the text report and `--json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub source: String,
    pub kind: SourceKind,
    pub url: String,
    pub status: u16,
    pub content_type: String,
    pub ok: bool,
    pub errors: u64,
    pub warnings: u64,
    pub title: String,
    pub summary: String,
    pub sections: Vec<Section>,
    pub links: Vec<Link>,
    pub links_checked: bool,
    pub link_checks: Vec<LinkCheck>,
    pub issues: Vec<Issue>,
}

impl Report {
    /// The exit status for a finished report: 0 when it passes, 1 otherwise.
    pub fn exit_code(&self) -> u8 {
        if self.ok { 0 } else { 1 }
    }
}

/// Whether `target` names a site rather than a local file.
pub fn is_url(target: &str) -> bool {
    target.starts_with("http://") || target.starts_with("https://")
}

/// The llms.txt URL for a site URL: a URL whose path ends in `.txt` is used as is, otherwise
/// `llms.txt` is added to its path, so `https://x.test` and `https://x.test/docs/` both work.
/// The query and fragment are dropped.
pub fn llms_url(site: &str) -> Result<String, url::ParseError> {
    let mut u = Url::parse(site)?;
    if !u.has_host() {
        return Err(url::ParseError::EmptyHost);
    }
    u.set_query(None);
    u.set_fragment(None);
    if !u.path().ends_with(".txt") {
        let mut path = u.path().to_string();
        if !path.ends_with('/') {
            path.push('/');
        }
        path.push_str("llms.txt");
        u.set_path(&path);
    }
    Ok(u.into())
}

/// Whether the text looks like an HTML page rather than markdown.
fn looks_like_html(text: &str) -> bool {
    let head = text.trim_start();
    let mut end = head.len().min(64);
    while !head.is_char_boundary(end) {
        end -= 1;
    }
    let start = head[..end].to_ascii_lowercase();
    ["<!doctype html", "<html", "<head", "<body"].iter().any(|p| start.starts_with(p))
}

/// Checks that `body` is UTF-8 text and not an HTML page, and that a site served it with a
/// text content type. Answers the text, or `None` when the body is not usable text.
pub fn inspect_text(body: Vec<u8>, content_type: &str, from_site: bool, issues: &mut Vec<Issue>) -> Option<String> {
    if body.contains(&0) {
        issues.push(Issue::error("not_text", 0, "The file holds binary data (a NUL byte), not text."));
        return None;
    }
    let Ok(mut text) = String::from_utf8(body) else {
        issues.push(Issue::error("not_text", 0, "The file is not valid UTF-8 text."));
        return None;
    };
    if text.starts_with('\u{feff}') {
        text.drain(..'\u{feff}'.len_utf8());
    }
    let ct = content_type.trim();
    let base = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if base == "text/html" || looks_like_html(&text) {
        issues.push(Issue::error(
            "html_not_markdown",
            0,
            "The content is an HTML page, not a markdown llms.txt (often a site's fallback page).",
        ));
        return None;
    }
    if from_site {
        if base.is_empty() {
            issues.push(Issue::warning(
                "no_content_type",
                0,
                "The server sent no Content-Type; use text/plain or text/markdown.",
            ));
        } else if !matches!(base.as_str(), "text/plain" | "text/markdown" | "text/x-markdown") {
            issues.push(Issue::warning(
                "content_type",
                0,
                format!("The server sent Content-Type \"{ct}\"; use text/plain or text/markdown."),
            ));
        }
    }
    Some(text)
}

/// Fetches the llms.txt for `opts.target` into `rep`. Answers the text when there is some
/// to parse.
fn load_url(client: &Client, target: &str, rep: &mut Report) -> Option<String> {
    let Ok(url) = llms_url(target) else {
        rep.issues.push(Issue::error("bad_url", 0, format!("\"{target}\" is not a valid URL.")));
        return None;
    };
    rep.url = url.clone();
    let resp = match client.fetch(Method::Get, &url, Some(MAX_FILE_BYTES)) {
        Ok(resp) => resp,
        Err(FetchError::TooLarge { status }) => {
            rep.status = status;
            rep.issues.push(Issue::error("too_large", 0, format!("The file is larger than {MAX_FILE_BYTES} bytes.")));
            return None;
        }
        Err(FetchError::Failed(why)) => {
            rep.issues.push(Issue::error("fetch_failed", 0, format!("Could not fetch {url}: {why}.")));
            return None;
        }
    };
    rep.status = resp.status;
    rep.url = resp.url;
    rep.content_type = resp.content_type;
    if matches!(resp.status, 404 | 410) {
        rep.issues.push(Issue::error("missing_file", 0, format!("No llms.txt at {} (HTTP {}).", rep.url, resp.status)));
        return None;
    }
    if !is_success(resp.status) {
        rep.issues.push(Issue::error("http_status", 0, format!("Fetching {} returned HTTP {}.", rep.url, resp.status)));
        return None;
    }
    inspect_text(resp.body, &rep.content_type, true, &mut rep.issues)
}

/// Reads a local llms.txt into `rep`. Answers the text when there is some to parse.
fn load_file(path: &str, rep: &mut Report) -> Option<String> {
    if !Path::new(path).exists() {
        rep.issues.push(Issue::error("missing_file", 0, format!("No file at {path}.")));
        return None;
    }
    let mut body = Vec::new();
    if let Err(e) = File::open(path).and_then(|f| f.take(MAX_FILE_BYTES + 1).read_to_end(&mut body)) {
        rep.issues.push(Issue::error("read_failed", 0, format!("Could not read {path}: {e}.")));
        return None;
    }
    if body.len() as u64 > MAX_FILE_BYTES {
        rep.issues.push(Issue::error("too_large", 0, format!("The file is larger than {MAX_FILE_BYTES} bytes.")));
        return None;
    }
    inspect_text(body, "", false, &mut rep.issues)
}

/// The absolute URL a link points at, or `None` when it cannot be fetched (such as
/// `mailto:`, or a relative link in a local file).
pub fn link_target(base: &str, url: &str) -> Option<String> {
    if is_url(url) {
        return Some(url.to_string());
    }
    if base.is_empty() || url.starts_with('#') || url.contains(':') && !url.starts_with('/') {
        return None;
    }
    let joined = Url::parse(base).ok()?.join(url).ok()?;
    matches!(joined.scheme(), "http" | "https").then(|| joined.into())
}

/// Whether `status` is a success.
fn is_success(status: u16) -> bool {
    (200..=299).contains(&status)
}

/// Checks one linked URL, following redirects: `HEAD` first, then `GET` when `HEAD` does not
/// succeed, since some servers refuse or mishandle `HEAD`.
fn probe(client: &Client, url: &str) -> LinkCheck {
    let mut check = LinkCheck { url: url.to_string(), line: 0, status: 0, ok: false, error: String::new() };
    if let Ok(head) = client.fetch(Method::Head, url, None) {
        if is_success(head.status) {
            check.status = head.status;
            check.ok = true;
            return check;
        }
    }
    match client.fetch(Method::Get, url, Some(LINK_MAX_BYTES)) {
        // A body over the limit still came with a status, which is all a link check needs.
        Ok(crate::http::Fetched { status, .. }) | Err(FetchError::TooLarge { status }) => {
            check.status = status;
            check.ok = is_success(status);
        }
        Err(FetchError::Failed(why)) => check.error = why,
    }
    check
}

/// Fetches each distinct link once and records which fail.
fn check_links(client: &Client, rep: &mut Report) {
    let mut seen = HashSet::new();
    for link in &rep.links {
        if link.url.is_empty() {
            // Already reported as `empty_link_url`.
            continue;
        }
        let Some(target) = link_target(&rep.url, &link.url) else {
            if rep.kind == SourceKind::File && !link.url.contains(':') {
                rep.issues.push(Issue::warning(
                    "link_not_checked",
                    link.line,
                    format!("Relative link {} was not checked; it needs a site URL to resolve against.", link.url),
                ));
            }
            continue;
        };
        if !seen.insert(target.clone()) {
            continue;
        }
        let mut check = probe(client, &target);
        check.line = link.line;
        if !check.ok {
            let why = if check.error.is_empty() { format!("HTTP {}", check.status) } else { check.error.clone() };
            rep.issues.push(Issue::error("broken_link", link.line, format!("Link {target} failed: {why}.")));
        }
        rep.link_checks.push(check);
    }
}

/// Runs every check for `opts` and answers the report.
pub fn run(opts: &Options) -> Report {
    let site = is_url(&opts.target);
    let mut rep = Report {
        source: opts.target.clone(),
        kind: if site { SourceKind::Url } else { SourceKind::File },
        url: String::new(),
        status: 0,
        content_type: String::new(),
        ok: false,
        errors: 0,
        warnings: 0,
        title: String::new(),
        summary: String::new(),
        sections: Vec::new(),
        links: Vec::new(),
        links_checked: false,
        link_checks: Vec::new(),
        issues: Vec::new(),
    };
    let client = Client::new(Duration::from_millis(opts.timeout_ms));
    let text = if site { load_url(&client, &opts.target, &mut rep) } else { load_file(&opts.target, &mut rep) };
    if let Some(text) = text {
        let parsed = parse(&text);
        rep.title = parsed.title;
        rep.summary = parsed.summary;
        rep.sections = parsed.sections;
        rep.links = parsed.links;
        rep.issues.extend(parsed.issues);
        if opts.check_links {
            rep.links_checked = true;
            check_links(&client, &mut rep);
        }
    }
    rep.errors = rep.issues.iter().filter(|i| i.is_error()).count() as u64;
    rep.warnings = rep.issues.len() as u64 - rep.errors;
    rep.ok = rep.errors == 0 && (!opts.strict || rep.warnings == 0);
    rep
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn check_file(name: &str) -> Report {
        run(&Options::new(fixture(name)))
    }

    fn codes(issues: &[Issue]) -> Vec<&str> {
        issues.iter().map(|i| i.code.as_str()).collect()
    }

    /// A file in a fresh temporary directory that is removed when dropped.
    struct TempFile(std::path::PathBuf);

    impl TempFile {
        fn new(name: &str, contents: &[u8]) -> Self {
            let dir = std::env::temp_dir().join(format!("llms-txt-check-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("llms.txt");
            std::fs::write(&path, contents).unwrap();
            TempFile(path)
        }

        fn path(&self) -> String {
            self.0.to_string_lossy().into_owned()
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
        }
    }

    #[test]
    fn a_well_formed_file_has_a_title_summary_sections_and_links() {
        let rep = check_file("valid.txt");
        assert!(rep.ok);
        assert!(rep.issues.is_empty());
        assert_eq!(rep.title, "Acme Widgets");
        assert!(rep.summary.starts_with("Acme Widgets makes small, fast widgets."));
        assert_eq!(rep.sections.len(), 3);
        assert_eq!((rep.sections[0].name.as_str(), rep.sections[0].links), ("Docs", 2));
        assert_eq!((rep.sections[2].name.as_str(), rep.sections[2].links), ("Optional", 1));
        assert_eq!(rep.links.len(), 4);
        assert_eq!(rep.links[0].notes, "Install and run your first widget");
        assert_eq!((rep.links[1].section.as_str(), rep.links[1].line), ("Docs", 10));
        assert_eq!(rep.exit_code(), 0);
    }

    #[test]
    fn a_file_without_a_title_fails() {
        let rep = check_file("no_title.txt");
        assert!(!rep.ok);
        assert_eq!(rep.exit_code(), 1);
        assert_eq!(codes(&rep.issues), ["summary_before_title", "missing_title"]);
    }

    #[test]
    fn list_items_and_text_that_are_not_markdown_links_are_reported_with_their_lines() {
        let rep = check_file("bad_links.txt");
        assert!(!rep.ok);
        assert_eq!(
            codes(&rep.issues),
            ["not_markdown_link", "not_markdown_link", "empty_link_url", "not_markdown_link", "empty_section"]
        );
        assert_eq!(rep.issues[0].line, 8);
        assert!(rep.issues[0].message.contains("[name](url)"));
        assert_eq!(rep.issues[1].line, 9);
        assert!(!rep.issues[1].message.contains("[name](url)"));
        assert_eq!(rep.issues[3].line, 11);
        assert_eq!((rep.errors, rep.warnings), (4, 1));
    }

    #[test]
    fn missing_empty_binary_and_html_files_fail() {
        for (name, code) in [
            ("does_not_exist.txt", "missing_file"),
            ("empty.txt", "empty_file"),
            ("binary.txt", "not_text"),
            ("html.txt", "html_not_markdown"),
        ] {
            let rep = check_file(name);
            assert_eq!(codes(&rep.issues), [code], "{name}");
            assert_eq!(rep.exit_code(), 1, "{name}");
        }
        // A directory exists but cannot be read as a file.
        let rep = run(&Options::new(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures")));
        assert_eq!(codes(&rep.issues), ["read_failed"]);
    }

    #[test]
    fn invalid_utf8_and_oversized_files_fail() {
        let latin1 = TempFile::new("latin1", b"# Caf\xe9\n");
        assert_eq!(codes(&run(&Options::new(latin1.path())).issues), ["not_text"]);
        let big = TempFile::new("big", &vec![b'a'; MAX_FILE_BYTES as usize + 1]);
        assert_eq!(codes(&run(&Options::new(big.path())).issues), ["too_large"]);
    }

    #[test]
    fn a_sites_served_content_type_is_checked() {
        let body = || b"# T\n".to_vec();
        for ct in ["text/plain", "text/plain; charset=utf-8", "text/markdown", "TEXT/PLAIN", "text/x-markdown"] {
            let mut issues = Vec::new();
            assert!(inspect_text(body(), ct, true, &mut issues).is_some());
            assert!(issues.is_empty(), "{ct}");
        }
        let mut html = Vec::new();
        assert!(inspect_text(body(), "text/html", true, &mut html).is_none());
        assert_eq!(codes(&html), ["html_not_markdown"]);
        let mut unnamed = Vec::new();
        let _ = inspect_text(body(), "", true, &mut unnamed);
        assert_eq!(codes(&unnamed), ["no_content_type"]);
        let mut json = Vec::new();
        let _ = inspect_text(body(), "application/json", true, &mut json);
        assert_eq!(codes(&json), ["content_type"]);
        // A local file has no content type to check.
        let mut local = Vec::new();
        let _ = inspect_text(body(), "", false, &mut local);
        assert!(local.is_empty());
    }

    #[test]
    fn site_urls_map_to_their_llms_txt() {
        assert_eq!(llms_url("https://x.test").unwrap(), "https://x.test/llms.txt");
        assert_eq!(llms_url("https://x.test/").unwrap(), "https://x.test/llms.txt");
        assert_eq!(llms_url("https://x.test/docs").unwrap(), "https://x.test/docs/llms.txt");
        assert_eq!(llms_url("https://x.test/docs/?a=1#top").unwrap(), "https://x.test/docs/llms.txt");
        assert_eq!(llms_url("https://x.test/llms-full.txt").unwrap(), "https://x.test/llms-full.txt");
        assert_eq!(llms_url("http://127.0.0.1:8080").unwrap(), "http://127.0.0.1:8080/llms.txt");
        assert!(llms_url("https://").is_err());
        assert!(llms_url("http://exa mple.test").is_err());
    }

    #[test]
    fn a_bad_site_url_is_reported() {
        let rep = run(&Options::new("https://"));
        assert_eq!(rep.kind, SourceKind::Url);
        assert_eq!(codes(&rep.issues), ["bad_url"]);
        assert!(!rep.ok);
    }

    #[test]
    fn link_targets_resolve_against_the_llms_txt_url() {
        let docs = "https://x.test/docs/llms.txt";
        assert_eq!(link_target(docs, "https://y.test/a").as_deref(), Some("https://y.test/a"));
        assert_eq!(link_target(docs, "guide.md").as_deref(), Some("https://x.test/docs/guide.md"));
        assert_eq!(link_target(docs, "/top.md").as_deref(), Some("https://x.test/top.md"));
        assert_eq!(link_target(docs, "../up.md").as_deref(), Some("https://x.test/up.md"));
        assert_eq!(link_target("https://x.test/llms.txt", "mailto:a@x.test"), None);
        assert_eq!(link_target("https://x.test/llms.txt", "#top"), None);
        assert_eq!(link_target("", "guide.md"), None);
    }

    #[test]
    fn relative_links_in_a_local_file_are_noted_not_fetched() {
        let file = TempFile::new("relative", b"# T\n## Docs\n- [a](guide.md)\n- [b](mailto:a@x.test)\n");
        let rep = run(&Options { check_links: true, ..Options::new(file.path()) });
        assert!(rep.ok);
        assert!(rep.links_checked);
        assert_eq!(codes(&rep.issues), ["link_not_checked"]);
        assert_eq!(rep.issues[0].line, 3);
        assert!(rep.link_checks.is_empty());
    }

    #[test]
    fn strict_mode_fails_on_warnings() {
        let file = TempFile::new("strict", b"# T\n\nNo sections here.\n");
        assert!(run(&Options::new(file.path())).ok);
        let strict = run(&Options { strict: true, ..Options::new(file.path()) });
        assert!(!strict.ok);
        assert_eq!(strict.exit_code(), 1);
        assert_eq!((strict.errors, strict.warnings), (0, 1));
    }

    #[test]
    fn a_utf8_byte_order_mark_is_dropped() {
        let mut issues = Vec::new();
        let text =
            inspect_text("\u{feff}# T\n## Docs\n- [a](https://x.test/a)\n".into(), "", false, &mut issues).unwrap();
        assert_eq!(parse(&text).title, "T");
        assert!(issues.is_empty());
    }
}
