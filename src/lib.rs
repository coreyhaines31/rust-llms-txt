//! Checks a site's `llms.txt` (or a local file) for the usual shape: an H1 title, an
//! optional `>` summary, and `##` sections of markdown links.

pub mod cli;
pub mod http;
pub mod parse;
pub mod source;

pub use parse::{Issue, Link, MdLink, Parsed, Section, Severity, parse, parse_md_link};
pub use source::{
    LINK_MAX_BYTES, LinkCheck, MAX_FILE_BYTES, Options, Report, SourceKind, inspect_text, is_url, link_target,
    llms_url, run,
};
