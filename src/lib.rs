//! Checks a site's `llms.txt` (or a local file) for the usual shape: an H1 title, an
//! optional `>` summary, and `##` sections of markdown links.

pub mod parse;

pub use parse::{Issue, Link, MdLink, Parsed, Section, Severity, parse, parse_md_link};
