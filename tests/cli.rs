//! Runs the built `llms-txt-check` binary and checks its output and exit status.

mod common;

use std::process::{Command, Output};

use common::Site;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_llms-txt-check"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("the binary runs")
}

fn stdout(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).unwrap()
}

#[test]
fn a_valid_file_passes_with_exit_status_0() {
    let out = run(&["fixtures/valid.txt"]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout(&out);
    assert!(text.starts_with("llms.txt check: fixtures/valid.txt\n  Title:    Acme Widgets\n"), "{text}");
    assert!(text.ends_with("\nNo problems found.\n\nResult: PASS (0 errors, 0 warnings)\n"), "{text}");
    assert!(out.stderr.is_empty());
}

#[test]
fn the_text_report_matches_the_readme_example() {
    let out = run(&["fixtures/bad_links.txt"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        stdout(&out),
        r#"llms.txt check: fixtures/bad_links.txt
  Title:    Acme Widgets
  Summary:  Widgets.
  Sections: Docs (2), Empty (0)
  Links:    2 links (not fetched; pass --check-links)

Problems:
  error    line 8    not_markdown_link: List item is not a markdown link: "https://acme.test/docs/api.md". Wrap the URL as [name](url).
  error    line 9    not_markdown_link: List item is not a markdown link: "The changelog lives somewhere".
  error    line 10   empty_link_url: The link "No URL" has no URL.
  error    line 11   not_markdown_link: Section text has a bare URL; list it as "- [name](url)".
  warning  line 13   empty_section: Section "Empty" has no links.

Result: FAIL (4 errors, 1 warning)
"#
    );
}

#[test]
fn json_output_is_one_object() {
    let out = run(&["--json", "fixtures/valid.txt"]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout(&out);
    assert_eq!(text.lines().count(), 1);
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["kind"], "file");
    assert_eq!(v["links"].as_array().unwrap().len(), 4);

    let out = run(&["--json", "fixtures/no_title.txt"]);
    assert_eq!(out.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["issues"][1]["code"], "missing_title");
    assert_eq!(v["issues"][1]["line"], 0);
}

#[test]
fn strict_turns_warnings_into_a_failure() {
    let lenient = run(&["fixtures/bad_links.txt"]);
    assert_eq!(lenient.status.code(), Some(1));
    let clean = run(&["--strict", "fixtures/valid.txt"]);
    assert_eq!(clean.status.code(), Some(0));
    let site = Site::start();
    let json_url = format!("{}/json/", site.origin);
    assert_eq!(run(&[&json_url]).status.code(), Some(0));
    let strict = run(&["--strict", &json_url]);
    assert_eq!(strict.status.code(), Some(1));
    assert!(stdout(&strict).ends_with("Result: FAIL (0 errors, 1 warning)\n"));
}

#[test]
fn a_site_with_broken_links_reports_them_and_exits_1() {
    let site = Site::start();
    let target = format!("{}/broken/", site.origin);
    let out = run(&["--check-links", "--timeout", "5", &target]);
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(text.contains(&format!("  URL:      {}/broken/llms.txt\n", site.origin)), "{text}");
    assert!(text.contains("  Response: HTTP 200, text/markdown; charset=utf-8\n"), "{text}");
    assert!(text.contains("  Links:    4 links, 4 checked, 3 failed\n"), "{text}");
    assert!(text.contains("  error    line 6    broken_link: Link "), "{text}");
    assert!(text.ends_with("Result: FAIL (3 errors, 0 warnings)\n"), "{text}");

    let good = run(&["--check-links", "--json", &format!("{}/good/", site.origin)]);
    assert_eq!(good.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_str(&stdout(&good)).unwrap();
    assert_eq!(v["links_checked"], true);
    assert_eq!(v["link_checks"].as_array().unwrap().len(), 6);
}

#[test]
fn a_missing_site_file_exits_1() {
    let site = Site::start();
    let out = run(&[&format!("{}/missing/", site.origin)]);
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(text.contains("  Response: HTTP 404, text/plain\n"), "{text}");
    assert!(text.contains("missing_file: No llms.txt at "), "{text}");
}

#[test]
fn help_version_and_usage_errors() {
    let help = run(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(stdout(&help).starts_with("Usage: llms-txt-check [options] <site-url | file>\n"));
    let version = run(&["--version"]);
    assert_eq!(version.status.code(), Some(0));
    assert_eq!(stdout(&version), format!("llms-txt-check {}\n", env!("CARGO_PKG_VERSION")));
    for args in [&[][..], &["--nope", "x"], &["a", "b"], &["--timeout", "0", "x"], &["x", "--timeout"]] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.starts_with("llms-txt-check: ") && err.contains("\nUsage: "), "{args:?}: {err}");
    }
}
