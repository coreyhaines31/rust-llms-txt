//! `llms-txt-check`: checks a site's /llms.txt or a local llms.txt file.

use std::io::Write;
use std::process::ExitCode;

use llms_txt::cli::{Command, USAGE, VERSION, parse_args, render_json, render_text};

fn main() -> ExitCode {
    let mut stdout = std::io::stdout().lock();
    match parse_args(std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned())) {
        Command::Help => {
            let _ = stdout.write_all(USAGE.as_bytes());
            ExitCode::SUCCESS
        }
        Command::Version => {
            let _ = writeln!(stdout, "llms-txt-check {VERSION}");
            ExitCode::SUCCESS
        }
        Command::Usage(message) => {
            eprintln!("llms-txt-check: {message}\n{USAGE}");
            ExitCode::from(2)
        }
        Command::Check(opts) => {
            let rep = llms_txt::run(&opts);
            let text = if opts.json { render_json(&rep) } else { render_text(&rep) };
            let _ = stdout.write_all(text.as_bytes());
            ExitCode::from(rep.exit_code())
        }
    }
}
