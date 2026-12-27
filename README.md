# rust-llms-txt

`llms-txt-check` checks a site's [llms.txt](https://llmstxt.org) file. Give it a site URL or a local file, and it tells you whether the file exists, is text, and follows the usual llms.txt shape. With `--check-links`, it also fetches every linked URL and reports the ones that fail. It is one native binary written in Rust.

This is the Rust version of [blood-llms-txt](https://github.com/coreyhaines31/blood-llms-txt), with the same checks, flags, report formats and exit codes. There is also a Go version, [`go-llms-txt`](https://github.com/coreyhaines31/go-llms-txt).

## What it checks

An llms.txt file is markdown with an H1 title, an optional `>` summary, optional free text, and `##` sections that list links:

```markdown
# Acme Widgets

> Acme Widgets makes small, fast widgets.

## Docs

- [Quick start](https://acme.test/docs/start.md): Install and run your first widget
- [API reference](https://acme.test/docs/api.md)

## Optional

- [Changelog](https://acme.test/changelog.md)
```

Errors make the checker exit with status 1:

| Code | Meaning |
|---|---|
| `missing_file` | No file at the path, or the site answered 404 or 410 |
| `bad_url`, `read_failed` | The site URL cannot be parsed, or the local path cannot be read (such as a directory) |
| `fetch_failed` | The site could not be reached (DNS, connection, TLS, timeout or more than 10 redirects) |
| `http_status` | The site answered with another non-2xx status |
| `not_text` | The file holds binary data or is not valid UTF-8 |
| `html_not_markdown` | The file is an HTML page, often a site's fallback page |
| `empty_file`, `too_large` | The file is empty, or larger than 5 MiB |
| `missing_title`, `empty_title` | There is no `# Title` line, or it has no text |
| `not_markdown_link` | A section list item, or a bare URL in a section, is not a `[name](url)` link |
| `empty_link_url` | A link has no URL |
| `broken_link` | With `--check-links`, a linked URL failed or answered outside 200 to 299 |

Warnings are reported but only fail the run with `--strict`: `title_not_first`, `extra_h1`, `summary_before_title`, `no_sections`, `empty_section`, `empty_section_name`, `empty_link_name`, `text_in_section`, `unclosed_code_fence`, `content_type` (a site served something other than `text/plain` or `text/markdown`), `no_content_type`, and `link_not_checked` (a relative link in a local file, which has no URL to resolve against).

## Build

You need Rust 1.85 or newer and a C compiler (for the `ring` crate behind TLS) on Linux, macOS or Windows.

```sh
git clone https://github.com/coreyhaines31/rust-llms-txt && cd rust-llms-txt
cargo test
cargo build --release
./target/release/llms-txt-check --version
```

Or install it into `~/.cargo/bin`:

```sh
cargo install --path .
```

### Dependencies

`Cargo.lock` is committed, so builds use the exact versions that were tested.

| Crate | Why |
|---|---|
| [`ureq`](https://crates.io/crates/ureq) 2, with its `tls` feature | Blocking HTTP client; TLS through [`rustls`](https://crates.io/crates/rustls) with the bundled Mozilla root certificates from `webpki-roots` |
| [`url`](https://crates.io/crates/url) | Parses site URLs and resolves relative links and redirects |
| [`serde`](https://crates.io/crates/serde), [`serde_json`](https://crates.io/crates/serde_json) | The `--json` report |

Argument parsing, the markdown parser and the reports use only the standard library.

## Run

```sh
llms-txt-check https://example.com            # fetches https://example.com/llms.txt
llms-txt-check https://example.com/docs/      # fetches https://example.com/docs/llms.txt
llms-txt-check https://example.com/llms-full.txt
llms-txt-check ./public/llms.txt              # checks a local file
llms-txt-check --check-links --json https://example.com
llms-txt-check --strict --timeout 30 https://staging.example.com
```

A site URL whose path ends in `.txt` is fetched as is; any other URL gets `llms.txt` added to its path, and its query and fragment are dropped.

| Option | Effect |
|---|---|
| `--check-links` | Fetch every distinct linked URL and report the ones that fail |
| `--json` | Print the report as one JSON object instead of text |
| `--strict` | Exit non-zero on warnings too |
| `--timeout <secs>` | Per-request timeout, 1 to 600 seconds (default 10); `--timeout=<secs>` also works |
| `-h`, `--help` | Show the help |
| `--version` | Show the version |

The exit status is 0 when the file passes, 1 when it is missing or has problems, and 2 for a usage error (printed to stderr with the help), so it fits in CI or a pre-deploy script:

```sh
llms-txt-check --check-links https://staging.example.com || exit 1
```

A text report looks like this:

```text
llms.txt check: fixtures/bad_links.txt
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
```

For a site, the report also shows the final URL after redirects and the response:

```text
llms.txt check: https://llmstxt.org
  URL:      https://llmstxt.org/llms.txt
  Response: HTTP 200, text/plain; charset=utf-8
  Title:    llms.txt
  ...
```

The JSON report is one line with `source`, `kind` (`url` or `file`), `url`, `status`, `content_type`, `ok`, `errors`, `warnings`, `title`, `summary`, `sections` (`name`, `line`, `links`), `links` (`section`, `name`, `url`, `notes`, `line`), `links_checked`, `link_checks` (`url`, `line`, `status`, `ok`, `error`) and `issues`, where each issue has `severity` (`error` or `warning`), `code`, `line` (0 for the whole file) and `message`.

The crate is also a library (`llms_txt`): `llms_txt::run(&Options::new(target))` returns the same `Report`, and `llms_txt::parse(text)` checks llms.txt text without any I/O.

## Tests

`cargo test` runs 33 tests: unit tests for the parser, loader and command line, plus integration tests that start an HTTP server on a random loopback port (`127.0.0.1:0`) serving `fixtures/site/` and run both the library and the built binary against it. The tests never touch the public internet. The server covers a good file, redirects and a redirect loop, relative links, a page that refuses `HEAD`, a page larger than the link check reads, broken links (404, 500 and a refused connection), an HTML fallback page, wrong and missing content types, a file over 5 MiB, a slow server that times out, a server error and a missing file.

## Limits of v1

- It checks structure, not content quality: it does not judge whether the summary is useful or whether the linked pages are markdown.
- The markdown parsing is line-based. It handles headings, blockquotes, list items, code fences and CRLF line endings, but not nested lists, reference-style links or HTML blocks.
- Link checks run one at a time. Each tries `HEAD`, falls back to `GET` when `HEAD` does not succeed, and follows up to 10 redirects. A `GET` reads at most 8 MiB of a page; a larger page is judged by its status.
- It sends no custom headers or cookies, only a `llms-txt-check/<version>` user agent, so it cannot check pages behind a login, and some bot protection may block it.
- It does not use a proxy from `HTTP_PROXY` or similar variables.
- It allows `http://` and private or loopback addresses so you can check local and staging sites. Do not run it as a service on untrusted input.
- It reads one file per run; it does not crawl a site or discover `llms-full.txt` by itself.
- No accounts, hosted service or analytics: it only makes the requests you ask for.

## Related

[Marketing Skills](https://marketing-skills.com) by Corey Haines is an open-source library of marketing skills for AI agents, including SEO and AI search. [Magister](https://magistermarketing.com/) is a marketing agent platform.

## Other Rust primitives

Other small open-source tools in the same set of Rust primitives:

- [rust-analytics](https://github.com/coreyhaines31/rust-analytics): a small self-hosted collector for pageviews and custom events
- [rust-seo-crawler](https://github.com/coreyhaines31/rust-seo-crawler): crawls a site and reports SEO problems
- [rust-forms](https://github.com/coreyhaines31/rust-forms): a single-binary endpoint that stores HTML form submissions
- [rust-links](https://github.com/coreyhaines31/rust-links): a short-link and UTM redirector with click reports
- [rust-email-verifier](https://github.com/coreyhaines31/rust-email-verifier): checks whether an email address can receive mail
- [rust-sitemap](https://github.com/coreyhaines31/rust-sitemap): checks sitemaps and robots.txt, and generates sitemaps
- [rust-structured-data](https://github.com/coreyhaines31/rust-structured-data): checks a page's JSON-LD structured data
- [rust-og-image](https://github.com/coreyhaines31/rust-og-image): writes 1200x630 Open Graph PNG images
- [rust-link-preview](https://github.com/coreyhaines31/rust-link-preview): reads a page's title, description, and Open Graph and Twitter tags
- [rust-uptime](https://github.com/coreyhaines31/rust-uptime): checks a site's status, response time, and TLS certificate expiry
- [rust-webhooks](https://github.com/coreyhaines31/rust-webhooks): stores incoming webhooks and forwards them with retries
- [rust-invoice](https://github.com/coreyhaines31/rust-invoice): renders an invoice PDF from JSON
- [rust-email-auth](https://github.com/coreyhaines31/rust-email-auth): checks a domain's SPF, DMARC, and DKIM records

## License

MIT. See [LICENSE](LICENSE).
