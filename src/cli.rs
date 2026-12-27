//! The `llms-txt-check` command line: argument parsing and the text report.

use std::fmt::Write;

use crate::parse::Severity;
use crate::source::{Options, Report, SourceKind};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const USAGE: &str = "\
Usage: llms-txt-check [options] <site-url | file>

Checks a site's /llms.txt (or a local llms.txt file) for the usual shape:
an H1 title, an optional > summary, and ## sections of markdown links.

Options:
  --check-links     Fetch every linked URL and report the ones that fail
  --json            Print the report as JSON
  --strict          Exit non-zero on warnings too
  --timeout <secs>  Per-request timeout in seconds (default 10)
  -h, --help        Show this help
  --version         Show the version

Exit status: 0 when the file passes, 1 when it is missing or has problems,
2 for a usage error.
";

/// What the command line asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Check(Options),
    Help,
    Version,
    Usage(String),
}

/// Parses command-line arguments (without the program name).
pub fn parse_args<I, S>(args: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut opts = Options::new("");
    let mut args = args.into_iter().map(Into::into);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => return Command::Help,
            "--version" => return Command::Version,
            "--json" => opts.json = true,
            "--check-links" => opts.check_links = true,
            "--strict" => opts.strict = true,
            _ if a == "--timeout" || a.starts_with("--timeout=") => {
                let value = match a.strip_prefix("--timeout=") {
                    Some(v) => v.to_string(),
                    None => match args.next() {
                        Some(v) => v,
                        None => return Command::Usage("--timeout needs a number of seconds".into()),
                    },
                };
                let range = || Command::Usage("--timeout must be between 1 and 600 seconds".into());
                let secs = match value.parse::<u64>() {
                    Ok(secs) => secs,
                    Err(e) if *e.kind() == std::num::IntErrorKind::PosOverflow => return range(),
                    Err(_) => return Command::Usage(format!("--timeout needs a number of seconds, got \"{value}\"")),
                };
                if !(1..=600).contains(&secs) {
                    return range();
                }
                opts.timeout_ms = secs * 1000;
            }
            _ if a.starts_with('-') => return Command::Usage(format!("unknown option {a}")),
            _ if !opts.target.is_empty() => return Command::Usage("give one site URL or file, not several".into()),
            _ => opts.target = a,
        }
    }
    if opts.target.is_empty() {
        return Command::Usage("missing a site URL or file".into());
    }
    Command::Check(opts)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// The human-readable report.
pub fn render_text(rep: &Report) -> String {
    // Writing to a String cannot fail.
    let mut out = format!("llms.txt check: {}\n", rep.source);
    if rep.kind == SourceKind::Url && !rep.url.is_empty() {
        let _ = writeln!(out, "  URL:      {}", rep.url);
        if rep.status != 0 {
            let ct = if rep.content_type.is_empty() { "no content type" } else { &rep.content_type };
            let _ = writeln!(out, "  Response: HTTP {}, {ct}", rep.status);
        }
    }
    if !rep.title.is_empty() {
        let _ = writeln!(out, "  Title:    {}", rep.title);
    }
    if !rep.summary.is_empty() {
        let _ = writeln!(out, "  Summary:  {}", rep.summary);
    }
    if !rep.sections.is_empty() {
        let parts: Vec<String> = rep.sections.iter().map(|s| format!("{} ({})", s.name, s.links)).collect();
        let _ = writeln!(out, "  Sections: {}", parts.join(", "));
    }
    if rep.status != 0 || rep.kind == SourceKind::File && !rep.title.is_empty() || !rep.links.is_empty() {
        let links = plural(rep.links.len(), "link", "links");
        if rep.links_checked {
            let failed = rep.link_checks.iter().filter(|c| !c.ok).count();
            let _ = writeln!(out, "  Links:    {links}, {} checked, {failed} failed", rep.link_checks.len());
        } else {
            let _ = writeln!(out, "  Links:    {links} (not fetched; pass --check-links)");
        }
    }
    if rep.issues.is_empty() {
        out.push_str("\nNo problems found.\n");
    } else {
        out.push_str("\nProblems:\n");
        for i in &rep.issues {
            let at = if i.line > 0 { format!("line {}", i.line) } else { "file".to_string() };
            let sev = match i.severity {
                Severity::Error => "error  ",
                Severity::Warning => "warning",
            };
            let _ = writeln!(out, "  {sev}  {at:<9} {}: {}", i.code, i.message);
        }
    }
    let verdict = if rep.ok { "PASS" } else { "FAIL" };
    let _ = writeln!(
        out,
        "\nResult: {verdict} ({}, {})",
        plural(rep.errors as usize, "error", "errors"),
        plural(rep.warnings as usize, "warning", "warnings")
    );
    out
}

/// The JSON report: one object on one line.
pub fn render_json(rep: &Report) -> String {
    let mut out = serde_json::to_string(rep).expect("a report always serializes");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::run;

    fn check_file(name: &str) -> Report {
        run(&Options::new(format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))))
    }

    #[test]
    fn command_line_arguments() {
        let Command::Check(opts) = parse_args(["--json", "--check-links", "--timeout", "3", "https://x.test"]) else {
            panic!("expected a check");
        };
        assert!(opts.json && opts.check_links && !opts.strict);
        assert_eq!(opts.timeout_ms, 3000);
        assert_eq!(opts.target, "https://x.test");
        let Command::Check(o2) = parse_args(["--timeout=20", "--strict", "llms.txt"]) else {
            panic!("expected a check");
        };
        assert_eq!(o2.timeout_ms, 20_000);
        assert!(o2.strict && !o2.json);
        assert_eq!(parse_args(["llms.txt"]), Command::Check(Options::new("llms.txt")));
        assert_eq!(parse_args(["-h"]), Command::Help);
        assert_eq!(parse_args(["a", "--help"]), Command::Help);
        assert_eq!(parse_args(["--version"]), Command::Version);
        let usage = |args: &[&str]| match parse_args(args.iter().copied()) {
            Command::Usage(m) => m,
            other => panic!("expected a usage error for {args:?}, got {other:?}"),
        };
        assert_eq!(usage(&[]), "missing a site URL or file");
        assert_eq!(usage(&["a", "b"]), "give one site URL or file, not several");
        assert_eq!(usage(&["--nope", "a"]), "unknown option --nope");
        assert_eq!(usage(&["--timeout", "x", "a"]), "--timeout needs a number of seconds, got \"x\"");
        assert_eq!(usage(&["--timeout", "0", "a"]), "--timeout must be between 1 and 600 seconds");
        assert_eq!(usage(&["--timeout=601", "a"]), "--timeout must be between 1 and 600 seconds");
        assert_eq!(usage(&["--timeout=99999999999999999999", "a"]), "--timeout must be between 1 and 600 seconds");
        assert_eq!(usage(&["a", "--timeout"]), "--timeout needs a number of seconds");
    }

    #[test]
    fn the_text_report_lists_problems_and_the_verdict() {
        let pass = render_text(&check_file("valid.txt"));
        assert!(pass.contains("Title:    Acme Widgets\n"));
        assert!(pass.contains("Sections: Docs (2), Examples (1), Optional (1)\n"));
        assert!(pass.contains("4 links (not fetched; pass --check-links)"));
        assert!(pass.contains("No problems found."));
        assert!(pass.ends_with("Result: PASS (0 errors, 0 warnings)\n"));
        let fail = render_text(&check_file("bad_links.txt"));
        assert!(fail.contains("  error    line 8    not_markdown_link: "));
        assert!(fail.contains("  warning  line 13   empty_section: "));
        assert!(fail.ends_with("Result: FAIL (4 errors, 1 warning)\n"));
        let missing = render_text(&check_file("nope.txt"));
        assert!(missing.contains("  error    file      missing_file: No file at "));
        assert!(!missing.contains("Links:"));
        assert!(missing.ends_with("Result: FAIL (1 error, 0 warnings)\n"));
    }

    #[test]
    fn the_json_report_carries_the_verdict_and_issues() {
        let json = render_json(&check_file("no_title.txt"));
        assert!(json.ends_with("}\n") && !json.trim_end().contains('\n'));
        let back: Report = serde_json::from_str(&json).unwrap();
        assert!(!back.ok);
        assert_eq!((back.errors, back.warnings), (1, 1));
        assert_eq!(back.issues[1].code, "missing_title");
        assert_eq!(back.issues[1].severity, Severity::Error);
        assert!(json.contains("\"kind\":\"file\""));
        assert!(json.contains("\"severity\":\"warning\""));
        let keys: Vec<String> = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&json)
            .unwrap()
            .keys()
            .cloned()
            .collect();
        let mut expected = [
            "source",
            "kind",
            "url",
            "status",
            "content_type",
            "ok",
            "errors",
            "warnings",
            "title",
            "summary",
            "sections",
            "links",
            "links_checked",
            "link_checks",
            "issues",
        ];
        expected.sort();
        assert_eq!(keys, expected);
    }
}
