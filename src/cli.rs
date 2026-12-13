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
use std::time::{SystemTime, UNIX_EPOCH};

use crate::tier::Clock;
use crate::walk::Limits;
use crate::{report, scope, volume, walk};

const VERSION_LINE: &str = concat!("cleandrive ", env!("CARGO_PKG_VERSION"));

const USAGE: &str = "\
CleanDrive (read-only preview)

Usage:
  cleandrive volumes --json
  cleandrive dev scan <folder> --json [options]
  cleandrive --version
  cleandrive --help

volumes
  Lists every drive letter with its kind. Fixed drives also get their label,
  file system, total, free and available bytes, and a low-space flag.

dev scan
  Finds development leftovers (dependency folders, build output, caches) below
  <folder> by folder name and reports each one's logical size and tier.
  <folder> may be a drive root such as D:\\. Windows, Program Files,
  ProgramData, AppData and dot-folders in a user profile are never searched.

  Tier 1: regenerable by evidence, in a version-controlled project, idle,
          and fully read.
  Tier 2: needs a person's review; the report says why.
  A tier is a review priority, not proof that removing a target is safe.

  --json              Required. The report is one JSON document on stdout.
  --depth N           Folder levels searched below <folder>, 0 to 64 (default 64).
  --top N             List only the N largest targets of each tier; the rest are
                      summed in \"omitted\" and \"by_rule\". 0 lists all (default 50).
  --inactive-days N   Days without a write before a project counts as idle,
                      1 to 36500 (default 30).
  --as-of SECONDS     Measure ages from this moment, in seconds since
                      1970-01-01 UTC, instead of now. For repeatable reports.
  --max-entries N     Stop soon after N directory entries (default 5000000).
  --workers N         Scanning threads, 1 to 64 (default: one per processor, up to 8).
  --                  Treat the next argument as <folder> even if it starts with '-'.

  Links, junctions and cloud placeholders are counted and never followed.
  .git, .svn and .hg folders are never entered.

Exit status
  0  A report was written. Its \"status\" is \"complete\" or \"partial\".
  1  The report could not be written.
  2  The arguments are not valid.
  3  The folder was refused: missing, not a folder, a link, protected, or not
     on a local drive.

This preview never deletes or changes files.";

const EXIT_OK: u8 = 0;
const EXIT_OUTPUT_FAILED: u8 = 1;
const EXIT_USAGE: u8 = 2;
const EXIT_FOLDER_REFUSED: u8 = 3;

const DEFAULT_DEPTH: u32 = 64;
const MAX_DEPTH: u64 = 64;
const DEFAULT_MAX_ENTRIES: u64 = 5_000_000;
const DEFAULT_WORKER_CAP: usize = 8;
const MAX_WORKERS: u64 = 64;
const DEFAULT_INACTIVE_DAYS: u64 = 30;
const DEFAULT_TOP: u64 = 50;
const MAX_TOP: u64 = 1_000_000;
const MAX_INACTIVE_DAYS: u64 = 36_500;
/// 3000-01-01 UTC. Keeps every later calculation far from overflow.
const MAX_AS_OF_UNIX: u64 = 32_503_680_000;

enum Request {
    Version,
    Help,
    Volumes,
    DevScan(DevScan),
}

struct DevScan {
    folder: OsString,
    limits: Limits,
    inactive_days: u64,
    top: u64,
    /// `None` means the current time.
    as_of_unix: Option<u64>,
}

pub fn run(arguments: Vec<OsString>) -> ExitCode {
    match parse(&arguments) {
        Ok(Request::Version) => answer(VERSION_LINE),
        Ok(Request::Help) => answer(USAGE),
        Ok(Request::Volumes) => write_stdout(report::volumes(&volume::list()).as_bytes()),
        Ok(Request::DevScan(request)) => dev_scan(&request),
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
        [Some("volumes"), Some("--json")] => Ok(Request::Volumes),
        [Some("volumes"), ..] => {
            Err("volumes needs --json and nothing else; it is the only output format")
        }
        [Some("dev"), Some("scan"), ..] => parse_dev_scan(&arguments[2..]).map(Request::DevScan),
        _ => Err("unsupported arguments"),
    }
}

fn parse_dev_scan(arguments: &[OsString]) -> Result<DevScan, &'static str> {
    let mut folder: Option<&OsString> = None;
    let mut json = false;
    let mut depth: Option<u64> = None;
    let mut max_entries: Option<u64> = None;
    let mut workers: Option<u64> = None;
    let mut inactive_days: Option<u64> = None;
    let mut as_of_unix: Option<u64> = None;
    let mut top: Option<u64> = None;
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
            Some("--depth") => set_once(
                &mut depth,
                whole_number(&mut remaining, 0, MAX_DEPTH),
                "--depth needs a whole number from 0 to 64, once",
            )?,
            Some("--max-entries") => set_once(
                &mut max_entries,
                whole_number(&mut remaining, 1, u64::MAX),
                "--max-entries needs a whole number of at least 1, once",
            )?,
            Some("--workers") => set_once(
                &mut workers,
                whole_number(&mut remaining, 1, MAX_WORKERS),
                "--workers needs a whole number from 1 to 64, once",
            )?,
            Some("--inactive-days") => set_once(
                &mut inactive_days,
                whole_number(&mut remaining, 1, MAX_INACTIVE_DAYS),
                "--inactive-days needs a whole number from 1 to 36500, once",
            )?,
            Some("--as-of") => set_once(
                &mut as_of_unix,
                whole_number(&mut remaining, 0, MAX_AS_OF_UNIX),
                "--as-of needs whole seconds since 1970-01-01, up to the year 3000, once",
            )?,
            Some("--top") => set_once(
                &mut top,
                whole_number(&mut remaining, 0, MAX_TOP),
                "--top needs a whole number from 0 to 1000000, once",
            )?,
            Some(_) => return Err("unknown option for dev scan"),
        }
    }

    let folder = folder.ok_or("dev scan needs a folder")?;
    if !json {
        return Err("dev scan needs --json; it is the only output format in this preview");
    }

    Ok(DevScan {
        folder: folder.clone(),
        limits: Limits {
            max_depth: depth
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(DEFAULT_DEPTH),
            max_entries: max_entries.unwrap_or(DEFAULT_MAX_ENTRIES),
            workers: workers
                .and_then(|value| usize::try_from(value).ok())
                .unwrap_or_else(default_workers),
        },
        inactive_days: inactive_days.unwrap_or(DEFAULT_INACTIVE_DAYS),
        top: top.unwrap_or(DEFAULT_TOP),
        as_of_unix,
    })
}

/// Stores an option's value, refusing a missing, invalid or repeated one.
fn set_once(
    slot: &mut Option<u64>,
    value: Option<u64>,
    problem: &'static str,
) -> Result<(), &'static str> {
    match (slot.is_some(), value) {
        (false, Some(value)) => {
            *slot = Some(value);
            Ok(())
        }
        _ => Err(problem),
    }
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

fn now_unix() -> u64 {
    // A clock set before 1970 makes every file look freshly written, which
    // keeps targets out of tier 1 instead of putting them there by mistake.
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn dev_scan(request: &DevScan) -> ExitCode {
    let root = match scope::resolve_root(&request.folder) {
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

    let clock = Clock {
        as_of_unix: request.as_of_unix.unwrap_or_else(now_unix),
        inactive_days: request.inactive_days,
    };
    let inside_repository = scope::is_inside_repository(&root);
    let outcome = walk::scan(&root, inside_repository, &request.limits);
    let document = report::dev_scan(root_text, &request.limits, &clock, request.top, outcome);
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
