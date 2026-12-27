//! End-to-end checks against a real HTTP server on a loopback port, serving `fixtures/site`.

mod common;

use common::Site;
use llms_txt::{Options, Report, run};

fn codes(rep: &Report) -> Vec<&str> {
    rep.issues.iter().map(|i| i.code.as_str()).collect()
}

fn check(target: String, check_links: bool) -> Report {
    run(&Options { check_links, timeout_ms: 5_000, ..Options::new(target) })
}

#[test]
fn a_good_file_with_every_link_reachable_passes() {
    let site = Site::start();
    let origin = &site.origin;
    let good = check(format!("{origin}/good/"), true);
    assert!(good.ok, "{:?}", good.issues);
    assert_eq!(good.status, 200);
    assert_eq!(good.url, format!("{origin}/good/llms.txt"));
    assert_eq!(good.content_type, "text/plain; charset=utf-8");
    assert_eq!(good.title, "Acme Widgets");
    assert_eq!(good.summary, "Small, fast widgets.");
    assert_eq!(good.links.len(), 7);
    assert!(good.links_checked);
    // The repeated quick start link is fetched once.
    assert_eq!(good.link_checks.len(), 6);
    assert!(good.link_checks.iter().all(|c| c.ok && c.error.is_empty()), "{:?}", good.link_checks);
    // A redirect is followed, and a relative link resolves against the llms.txt URL.
    assert!(good.link_checks[2].url.ends_with("/old/start.md") && good.link_checks[2].status == 200);
    assert_eq!(good.link_checks[3].url, format!("{origin}/good/docs/guide.md"));
    // The large page is fine on HEAD; the picky server is fine on GET.
    assert!(good.link_checks[4].url.ends_with("/docs/manual.md") && good.link_checks[4].status == 200);
    assert!(good.link_checks[5].url.ends_with("/docs/no-head.md") && good.link_checks[5].status == 200);
    assert_eq!(good.link_checks[5].line, 12);
    assert!(good.issues.is_empty());
}

#[test]
fn a_404_a_500_and_a_refused_connection_are_each_a_broken_link() {
    let site = Site::start();
    let broken = check(format!("{}/broken/llms.txt", site.origin), true);
    assert!(!broken.ok);
    assert_eq!(codes(&broken), ["broken_link", "broken_link", "broken_link"]);
    assert_eq!(broken.link_checks.len(), 4);
    assert!(broken.link_checks[0].ok);
    assert_eq!(broken.link_checks[1].status, 404);
    assert_eq!(broken.link_checks[2].status, 500);
    assert_eq!(broken.link_checks[3].status, 0);
    assert!(broken.link_checks[3].error.starts_with("could not connect"), "{}", broken.link_checks[3].error);
    assert_eq!(broken.issues[0].line, 6);
    assert!(broken.issues[0].message.ends_with("/docs/gone.md failed: HTTP 404."));
    assert!(broken.issues[2].message.contains(&format!("{}/nothing.md failed: could not connect", site.closed)));
}

#[test]
fn shape_type_and_status_problems_on_a_served_file() {
    let site = Site::start();
    let at = |path: &str| check(format!("{}{path}", site.origin), false);
    assert_eq!(codes(&at("/notitle")), ["summary_before_title", "missing_title"]);
    assert_eq!(
        codes(&at("/badlinks/")),
        ["not_markdown_link", "not_markdown_link", "empty_link_url", "not_markdown_link", "empty_section"]
    );
    assert_eq!(codes(&at("/html/")), ["html_not_markdown"]);
    // The right shape with the wrong or no content type passes with a warning.
    let json = at("/json/");
    assert!(json.ok);
    assert_eq!(codes(&json), ["content_type"]);
    let untyped = at("/untyped/");
    assert!(untyped.ok);
    assert_eq!(codes(&untyped), ["no_content_type"]);
    let error = at("/error/");
    assert_eq!(codes(&error), ["http_status"]);
    assert_eq!(error.status, 500);
    let missing = at("/missing/");
    assert_eq!(codes(&missing), ["missing_file"]);
    assert!(!missing.ok);
    assert_eq!(codes(&at("/gone/")), ["missing_file"]);
    let huge = at("/huge/");
    assert_eq!(codes(&huge), ["too_large"]);
    assert_eq!(huge.status, 200);
}

#[test]
fn redirects_are_followed_up_to_a_limit() {
    let site = Site::start();
    let moved = check(format!("{}/moved/", site.origin), false);
    assert!(moved.ok);
    assert_eq!(moved.url, format!("{}/good/llms.txt", site.origin));
    assert_eq!(moved.status, 200);
    let looped = check(format!("{}/loop/", site.origin), false);
    assert_eq!(codes(&looped), ["fetch_failed"]);
    assert!(looped.issues[0].message.contains("more than 10 redirects"), "{}", looped.issues[0].message);
}

#[test]
fn an_unreachable_site_is_reported_as_a_fetch_failure() {
    let site = Site::start();
    let rep = check(format!("{}/", site.closed), false);
    assert!(!rep.ok);
    assert_eq!(codes(&rep), ["fetch_failed"]);
    assert_eq!(rep.exit_code(), 1);
}

#[test]
fn a_slow_site_times_out() {
    let site = Site::start();
    let rep = run(&Options { timeout_ms: 1_000, ..Options::new(format!("{}/slow/", site.origin)) });
    assert_eq!(codes(&rep), ["fetch_failed"]);
    assert!(rep.issues[0].message.ends_with(": timed out."), "{}", rep.issues[0].message);
}
