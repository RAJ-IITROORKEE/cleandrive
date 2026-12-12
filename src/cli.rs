//! The command line: arguments in, one answer on stdout, diagnostics on
//! stderr, and an exit status.
//!
//! Arguments are untrusted data. A refused argument is never echoed back.

use std::ffi::OsString;
use std::io::{self, ErrorKind, Write};
use std::num::NonZero;
use std::process::ExitCode;
use std::slice;
use std::thread;

use crate::walk::Limits;
use crate::{report, scope, walk};

const VERSION_LINE: &str = concat!("cleandrive ", env!("CARGO_PKG_VERSION"));

const USAGE: &str = "\
CleanDrive (read-only preview)

Usage:
  cleandrive dev scan <folder> --json [--depth N] [--max-entries N] [--workers N]
  cleandrive --version
  cleandrive --help

dev scan
  Finds development leftovers (dependency folders, build output, caches) below
  <folder> by folder name and reports each one's logical size as JSON.
  A match is a candidate for review, not proof that removing it is safe.

  --json            Required. The report is one JSON document on stdout.
  --depth N         Folder levels searched below <folder>, 0 to 64 (default 8).
  --max-entries N   Stop soon after N directory entries (default 5000000).
  --workers N       Scanning threads, 1 to 64 (default: one per processor, up to 8).
  --                Treat the next argument as <folder> even if it starts with '-'.

  Links, junctions and cloud placeholders are counted and never followed.
  .git, .svn and .hg folders are never entered.

Exit status
  0  A report was written. Its \"status\" is \"complete\" or \"partial\".
  1  The report could not be written.
  2  The arguments are not valid.
  3  The folder was refused: missing, not a folder, a link, or not on a local drive.

This preview never deletes or changes files.";

const EXIT_OK: u8 = 0;
const EXIT_OUTPUT_FAILED: u8 = 1;
const EXIT_USAGE: u8 = 2;
const EXIT_FOLDER_REFUSED: u8 = 3;

const DEFAULT_DEPTH: u32 = 8;
const MAX_DEPTH: u64 = 64;
const DEFAULT_MAX_ENTRIES: u64 = 5_000_000;
const DEFAULT_WORKER_CAP: usize = 8;
const MAX_WORKERS: u64 = 64;

enum Request {
    Version,
    Help,
    DevScan { folder: OsString, limits: Limits },
}

pub fn run(arguments: Vec<OsString>) -> ExitCode {
    match parse(&arguments) {
        Ok(Request::Version) => answer(VERSION_LINE),
        Ok(Request::Help) => answer(USAGE),
        Ok(Request::DevScan { folder, limits }) => dev_scan(&folder, &limits),
        Err(reason) => {
            diagnose(&format!("error: {reason}\n\n{USAGE}"));
            ExitCode::from(EXIT_USAGE)
        }
    }
}

fn parse(arguments: &[OsString]) -> Result<Request, &'static str> {
    let words: Vec<Option<&str>> = arguments.iter().map(|argument| argument.to_str()).collect();
    match words.as_slice() {
        [] => Err("no arguments given"),
        [Some("--version" | "-V")] => Ok(Request::Version),
        [Some("--help" | "-h")] => Ok(Request::Help),
        [Some("dev"), Some("scan"), ..] => parse_dev_scan(&arguments[2..]),
        _ => Err("unsupported arguments"),
    }
}

fn parse_dev_scan(arguments: &[OsString]) -> Result<Request, &'static str> {
    let mut folder: Option<&OsString> = None;
    let mut json = false;
    let mut depth: Option<u64> = None;
    let mut max_entries: Option<u64> = None;
    let mut workers: Option<u64> = None;
    let mut options_ended = false;

    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        let option = match argument.to_str() {
            Some(text) if !options_ended && text.starts_with('-') => Some(text),
            _ => None,
        };
        match option {
            None => {
                if folder.replace(argument).is_some() {
                    return Err("dev scan takes exactly one folder");
                }
            }
            Some("--") => options_ended = true,
            Some("--json") => {
                if json {
                    return Err("--json was given twice");
                }
                json = true;
            }
            Some("--depth") => {
                let value = whole_number(&mut remaining, 0, MAX_DEPTH)
                    .ok_or("--depth needs a whole number from 0 to 64")?;
                if depth.replace(value).is_some() {
                    return Err("--depth was given twice");
                }
            }
            Some("--max-entries") => {
                let value = whole_number(&mut remaining, 1, u64::MAX)
                    .ok_or("--max-entries needs a whole number of at least 1")?;
                if max_entries.replace(value).is_some() {
                    return Err("--max-entries was given twice");
                }
            }
            Some("--workers") => {
                let value = whole_number(&mut remaining, 1, MAX_WORKERS)
                    .ok_or("--workers needs a whole number from 1 to 64")?;
                if workers.replace(value).is_some() {
                    return Err("--workers was given twice");
                }
            }
            Some(_) => return Err("unknown option for dev scan"),
        }
    }

    let folder = folder.ok_or("dev scan needs a folder")?;
    if !json {
        return Err("dev scan needs --json; it is the only output format in this preview");
    }

    Ok(Request::DevScan {
        folder: folder.clone(),
        limits: Limits {
            max_depth: depth.map_or(DEFAULT_DEPTH, |value| {
                u32::try_from(value).unwrap_or(DEFAULT_DEPTH)
            }),
            max_entries: max_entries.unwrap_or(DEFAULT_MAX_ENTRIES),
            workers: workers
                .map_or_else(default_workers, |value| usize::try_from(value).unwrap_or(1)),
        },
    })
}

/// Reads the value after an option: decimal digits only, within the range.
fn whole_number(remaining: &mut slice::Iter<'_, OsString>, min: u64, max: u64) -> Option<u64> {
    let text = remaining.next()?.to_str()?;
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value: u64 = text.parse().ok()?;
    (min..=max).contains(&value).then_some(value)
}

fn default_workers() -> usize {
    thread::available_parallelism()
        .map_or(1, NonZero::get)
        .min(DEFAULT_WORKER_CAP)
}

fn dev_scan(folder: &OsString, limits: &Limits) -> ExitCode {
    let root = match scope::resolve_root(folder) {
        Ok(root) => root,
        Err(refusal) => {
            diagnose(&format!("error: folder refused: {}", refusal.reason()));
            return ExitCode::from(EXIT_FOLDER_REFUSED);
        }
    };
    // `resolve_root` only accepts a path that is valid Unicode.
    let Some(root_text) = root.to_str() else {
        diagnose("error: folder refused: the folder path is not valid Unicode");
        return ExitCode::from(EXIT_FOLDER_REFUSED);
    };

    let outcome = walk::scan(&root, limits);
    let document = report::dev_scan(root_text, limits, outcome);
    write_stdout(document.as_bytes())
}

/// Writes one line of text to stdout. Nothing goes to stderr on success.
fn answer(text: &str) -> ExitCode {
    let mut line = String::with_capacity(text.len() + 1);
    line.push_str(text);
    line.push('\n');
    write_stdout(line.as_bytes())
}

fn write_stdout(bytes: &[u8]) -> ExitCode {
    let mut stdout = io::stdout().lock();
    match stdout.write_all(bytes).and_then(|()| stdout.flush()) {
        Ok(()) => ExitCode::from(EXIT_OK),
        // The reader closed the pipe on purpose, for example `| head`.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => ExitCode::from(EXIT_OK),
        Err(_) => {
            diagnose("error: the report could not be written to stdout");
            ExitCode::from(EXIT_OUTPUT_FAILED)
        }
    }
}

fn diagnose(message: &str) {
    // A failed diagnostic cannot be reported anywhere else; the exit status
    // still tells the caller what happened.
    let _ = writeln!(io::stderr().lock(), "{message}");
}
