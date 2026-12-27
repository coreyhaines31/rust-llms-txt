//! Parses llms.txt text and reports where it departs from the usual shape:
//! an H1 title, an optional `>` summary, then `##` sections of markdown link lists.

use serde::{Deserialize, Serialize};

/// How serious an [`Issue`] is. Errors make the checker exit non-zero; warnings only do
/// with `--strict`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// One problem found in the file, its fetch, or its links. `line` is 1-based, `0` for the
/// whole file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    pub code: String,
    pub line: u64,
    pub message: String,
}

impl Issue {
    /// Builds an error issue.
    pub fn error(code: &str, line: u64, message: impl Into<String>) -> Self {
        Issue { severity: Severity::Error, code: code.to_string(), line, message: message.into() }
    }

    /// Builds a warning issue.
    pub fn warning(code: &str, line: u64, message: impl Into<String>) -> Self {
        Issue { severity: Severity::Warning, code: code.to_string(), line, message: message.into() }
    }

    /// Whether this issue is an error.
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// One `- [name](url): notes` entry from a section.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub section: String,
    pub name: String,
    pub url: String,
    pub notes: String,
    pub line: u64,
}

/// One `##` section and how many links it holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub name: String,
    pub line: u64,
    pub links: u64,
}

/// What a parse found: the shape of the file and every issue in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub title: String,
    pub summary: String,
    pub sections: Vec<Section>,
    pub links: Vec<Link>,
    pub issues: Vec<Issue>,
}

/// A markdown link split out of a list item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MdLink {
    pub name: String,
    pub url: String,
    pub notes: String,
}

/// The text after a heading marker such as `# ` or `## `, or `None` when `line` is not
/// that heading.
fn heading_text<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    if line == marker.trim() {
        return Some("");
    }
    line.strip_prefix(marker).map(str::trim)
}

/// The body of a list item (`- `, `* `, `+ `), or `None` when `line` is not one.
fn list_item(line: &str) -> Option<&str> {
    if matches!(line, "-" | "*" | "+") {
        return Some("");
    }
    ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m)).map(str::trim)
}

/// Splits `[name](url)` and an optional `: notes` tail off the start of `item`.
/// Answers `None` when `item` does not start with a complete markdown link.
pub fn parse_md_link(item: &str) -> Option<MdLink> {
    let bytes = item.as_bytes();
    if bytes.first() != Some(&b'[') {
        return None;
    }
    // Find the `]` that closes the link text, allowing nested brackets.
    let mut depth = 0usize;
    let close = bytes.iter().position(|&b| {
        match b {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                return depth == 0;
            }
            _ => {}
        }
        false
    })?;
    if bytes.get(close + 1) != Some(&b'(') {
        return None;
    }
    // Find the `)` that closes the URL, allowing balanced parentheses inside it.
    let mut parens = 0usize;
    let end = close
        + 1
        + bytes[close + 1..].iter().position(|&b| {
            match b {
                b'(' => parens += 1,
                b')' => {
                    parens -= 1;
                    return parens == 0;
                }
                _ => {}
            }
            false
        })?;
    // Every split point is an ASCII byte, so these slices fall on char boundaries.
    let name = item[1..close].trim();
    let mut url = item[close + 2..end].trim();
    if let Some(rest) = url.strip_prefix('<') {
        // An angle-bracket destination may hold spaces: [x](<a b.md> "title").
        if let Some(gt) = rest.find('>') {
            url = &rest[..gt];
        }
    } else if let Some(sp) = url.find(' ') {
        // Drop an optional link title: [x](url "title").
        url = &url[..sp];
    }
    let rest = item[end + 1..].trim();
    let notes = rest.strip_prefix(':').map(str::trim).unwrap_or(rest);
    Some(MdLink { name: name.to_string(), url: url.to_string(), notes: notes.to_string() })
}

/// Whether `s` holds a bare `http://` or `https://` URL.
fn has_bare_url(s: &str) -> bool {
    s.contains("http://") || s.contains("https://")
}

/// Parses llms.txt `text` and checks its shape.
pub fn parse(text: &str) -> Parsed {
    let mut out = Parsed::default();
    if text.trim().is_empty() {
        out.issues.push(Issue::error("empty_file", 0, "The file is empty."));
        return out;
    }
    let mut title_line = 0u64;
    let mut first_content = 0u64;
    let mut in_fence = false;
    let mut seen_summary = false;
    // The index of the section being read, once the first `##` heading appears.
    let mut current: Option<usize> = None;

    for (idx, raw) in text.lines().enumerate() {
        let n = idx as u64 + 1;
        let t = raw.strip_suffix('\r').unwrap_or(raw).trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
            if first_content == 0 {
                first_content = n;
            }
            continue;
        }
        if in_fence || t.is_empty() {
            continue;
        }
        if first_content == 0 {
            first_content = n;
        }

        if let Some(h1) = heading_text(t, "# ") {
            if title_line == 0 {
                title_line = n;
                out.title = h1.to_string();
                if h1.is_empty() {
                    out.issues.push(Issue::error("empty_title", n, "The H1 title has no text."));
                }
                if first_content != n {
                    out.issues.push(Issue::warning(
                        "title_not_first",
                        n,
                        "The H1 title should be the first line of the file.",
                    ));
                }
            } else {
                out.issues.push(Issue::warning(
                    "extra_h1",
                    n,
                    "Only one H1 title is expected; this one is treated as text.",
                ));
            }
            continue;
        }
        if let Some(h2) = heading_text(t, "## ") {
            if h2.is_empty() {
                out.issues.push(Issue::warning("empty_section_name", n, "This section heading has no text."));
            }
            out.sections.push(Section { name: h2.to_string(), line: n, links: 0 });
            current = Some(out.sections.len() - 1);
            continue;
        }
        if let Some(quote) = t.strip_prefix('>') {
            let quote = quote.trim();
            if current.is_none() && !seen_summary && title_line != 0 {
                seen_summary = true;
                out.summary = quote.to_string();
            } else if current.is_none() && seen_summary {
                // A blockquote that runs over several lines continues the summary.
                out.summary.push(' ');
                out.summary.push_str(quote);
            } else if title_line == 0 {
                out.issues.push(Issue::warning(
                    "summary_before_title",
                    n,
                    "The summary blockquote should come after the H1 title.",
                ));
            }
            continue;
        }
        // Free text and lists before the first section are allowed details.
        let Some(cur) = current else { continue };
        if t.starts_with('#') {
            // Deeper headings inside a section are fine.
            continue;
        }
        let section_name = out.sections[cur].name.clone();
        if let Some(item) = list_item(t) {
            match parse_md_link(item) {
                Some(md) => {
                    if md.url.is_empty() {
                        out.issues.push(Issue::error(
                            "empty_link_url",
                            n,
                            format!("The link \"{}\" has no URL.", md.name),
                        ));
                    } else if md.name.is_empty() {
                        out.issues.push(Issue::warning(
                            "empty_link_name",
                            n,
                            format!("The link to {} has no name.", md.url),
                        ));
                    }
                    out.sections[cur].links += 1;
                    out.links.push(Link {
                        section: section_name,
                        name: md.name,
                        url: md.url,
                        notes: md.notes,
                        line: n,
                    });
                }
                None => {
                    let hint = if has_bare_url(item) { " Wrap the URL as [name](url)." } else { "" };
                    out.issues.push(Issue::error(
                        "not_markdown_link",
                        n,
                        format!("List item is not a markdown link: \"{item}\".{hint}"),
                    ));
                }
            }
            continue;
        }
        if has_bare_url(t) {
            out.issues.push(Issue::error(
                "not_markdown_link",
                n,
                "Section text has a bare URL; list it as \"- [name](url)\".",
            ));
        } else {
            out.issues.push(Issue::warning(
                "text_in_section",
                n,
                format!("Section \"{section_name}\" has text that is not a link list item."),
            ));
        }
    }

    if in_fence {
        out.issues.push(Issue::warning(
            "unclosed_code_fence",
            0,
            "A code fence is never closed, so the rest of the file was skipped.",
        ));
    }
    if title_line == 0 {
        out.issues.push(Issue::error(
            "missing_title",
            0,
            "The file has no H1 title (a first line like \"# Project name\").",
        ));
    }
    if out.sections.is_empty() {
        out.issues.push(Issue::warning("no_sections", 0, "The file has no \"## \" sections of links."));
    }
    for s in &out.sections {
        if s.links == 0 {
            out.issues.push(Issue::warning("empty_section", s.line, format!("Section \"{}\" has no links.", s.name)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(issues: &[Issue]) -> Vec<&str> {
        issues.iter().map(|i| i.code.as_str()).collect()
    }

    #[test]
    fn a_markdown_link_splits_into_name_url_and_notes() {
        let md = parse_md_link("[Guide](https://x.test/a.md): How to start").unwrap();
        assert_eq!(md.name, "Guide");
        assert_eq!(md.url, "https://x.test/a.md");
        assert_eq!(md.notes, "How to start");
    }

    #[test]
    fn link_text_and_urls_may_hold_brackets_parentheses_and_a_title() {
        let a = parse_md_link("[The [beta] API](https://x.test/wiki/A_(b)) trailing").unwrap();
        assert_eq!(a.name, "The [beta] API");
        assert_eq!(a.url, "https://x.test/wiki/A_(b)");
        assert_eq!(a.notes, "trailing");
        let b = parse_md_link("[Doc](<https://x.test/a b.md> \"Title\")").unwrap();
        assert_eq!(b.url, "https://x.test/a b.md");
        let c = parse_md_link("[Doc](https://x.test/a.md \"Title\")").unwrap();
        assert_eq!(c.url, "https://x.test/a.md");
        // Multi-byte text around the ASCII delimiters is kept intact.
        let d = parse_md_link("[Café ☕](https://x.test/é.md): Grüße").unwrap();
        assert_eq!((d.name.as_str(), d.url.as_str(), d.notes.as_str()), ("Café ☕", "https://x.test/é.md", "Grüße"));
    }

    #[test]
    fn text_that_is_not_a_whole_markdown_link_is_refused() {
        assert!(parse_md_link("https://x.test/a.md").is_none());
        assert!(parse_md_link("[Guide] https://x.test/a.md").is_none());
        assert!(parse_md_link("[Guide](https://x.test/a.md").is_none());
        assert!(parse_md_link("Guide [x](y)").is_none());
        assert!(parse_md_link("[Guide").is_none());
        assert!(parse_md_link("[Guide]").is_none());
    }

    #[test]
    fn shape_rules_title_position_extra_h1_code_fences_and_crlf() {
        let late = parse("Intro line\n# Title\n\n## Docs\n- [a](https://x.test/a)\n");
        assert_eq!(codes(&late.issues), ["title_not_first"]);
        let extra = parse("# One\n# Two\n## Docs\n- [a](https://x.test/a)\n");
        assert_eq!(codes(&extra.issues), ["extra_h1"]);
        // Lines inside a code fence are not sections or links.
        let fenced = parse("# T\n## Docs\n- [a](https://x.test/a)\n```\n## Not a section\n- not a link\n```\n");
        assert!(fenced.issues.is_empty());
        assert_eq!(fenced.sections.len(), 1);
        let crlf = parse("# T\r\n\r\n> Sum\r\n\r\n## Docs\r\n- [a](https://x.test/a): n\r\n");
        assert!(crlf.issues.is_empty());
        assert_eq!((crlf.title.as_str(), crlf.summary.as_str()), ("T", "Sum"));
        assert_eq!(crlf.links[0].notes, "n");
        let none = parse("# T\n\nJust prose.\n");
        assert_eq!(codes(&none.issues), ["no_sections"]);
    }

    #[test]
    fn warnings_for_empty_names_text_in_sections_and_open_fences() {
        let p = parse("# T\n> One\n> two\n## \n- [](https://x.test/a)\nSome prose\n### Sub\n## Docs\n```\n- [a](b)\n");
        assert_eq!(p.summary, "One two");
        assert_eq!(
            codes(&p.issues),
            ["empty_section_name", "empty_link_name", "text_in_section", "unclosed_code_fence", "empty_section"]
        );
        assert_eq!(p.issues[2].line, 6);
        assert_eq!(p.issues[4].line, 8);
        assert_eq!(codes(&parse("#\n## D\n- [a](b)\n").issues), ["empty_title"]);
        assert_eq!(codes(&parse(" \n\t\n").issues), ["empty_file"]);
    }
}
