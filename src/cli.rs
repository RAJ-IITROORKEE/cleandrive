//! The command line: arguments in, one answer on stdout, diagnostics on
//! stderr, and an exit status.
//!
//! Arguments are untrusted data. A refused argument is never echoed back.

use std::ffi::OsString;
use std::io::{self, ErrorKind, Write};
use std::num::NonZero;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::tier::Clock;
use crate::walk::Limits;
use crate::{duplicates, report, scope, survey, volume, walk};

const VERSION_LINE: &str = concat!("cleandrive ", env!("CARGO_PKG_VERSION"));

const USAGE: &str = "\
CleanDrive (read-only preview)

Usage:
  cleandrive volumes --json
  cleandrive usage <folder> --json [options]
  cleandrive dev scan <folder> --json [options]
  cleandrive duplicates <folder> --json [options]
  cleandrive --version
  cleandrive --help

<folder> may be a drive root such as D:\\. Every report is one JSON document
on stdout. Links, junctions and cloud placeholders are counted and never
followed.

volumes
  Lists every drive letter with its kind. Fixed drives also get their label,
  file system, total, free and available bytes, and a low-space flag.

usage
  Shows where the space is: the largest folders, the largest files, large
  files that have not been written for a long time, and totals by kind of
  file. Windows and installed-software locations are measured and flagged
  \"protected\"; their files are never listed as stale.

  --top N             Rows in each list, 1 to 1000 (default 30).
  --stale-days N      Days without a write before a file counts as stale,
                      1 to 36500 (default 180).
  --folder-depth N    Folder levels below <folder> that get their own total,
                      0 to 16 (default 3).

dev scan
  Finds development leftovers (dependency folders, build output, caches) by
  folder name and reports each one's logical size and tier. Windows, Program
  Files, ProgramData, AppData and dot-folders in a user profile are never
  searched, and .git, .svn and .hg folders are never entered.

  Tier 1: regenerable by evidence, in a version-controlled project, idle,
          and fully read.
  Tier 2: needs a person's review; the report says why.
  A tier is a review priority, not proof that removing a target is safe.

  --depth N           Folder levels searched below <folder>, 0 to 64 (default 64).
  --top N             List only the N largest targets of each tier; the rest are
                      summed in \"omitted\" and \"by_rule\". 0 lists all (default 50).
  --inactive-days N   Days without a write before a project counts as idle,
                      1 to 36500 (default 30).

duplicates
  Finds files with exactly the same bytes: the same size and the same
  SHA-256. This is the only command that reads file contents. Files in
  protected locations are left out, and two names of one file (hard links)
  count once.

  --min-size-kb N     Ignore files smaller than N KB, 1 to 1073741824
                      (default 1024, which is 1 MB).
  --top N             List only the N most wasteful groups; the rest are
                      summed in \"omitted\". 0 lists all (default 30).
  --max-read-mb N     Stop comparing before more than N MB would be read in
                      full, 1 to 16777216 (default 20480, which is 20 GB).

Options for usage, dev scan and duplicates
  --json              Required. It is the only output format.
  --as-of SECONDS     Measure ages from this moment, in seconds since
                      1970-01-01 UTC, instead of now. For repeatable reports.
  --max-entries N     Stop soon after N directory entries (default 5000000).
  --workers N         Threads, 1 to 64 (default: one per processor, up to 8).
  --                  Treat the next argument as <folder> even if it starts with '-'.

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

const DEFAULT_DEPTH: u64 = 64;
const DEFAULT_MAX_ENTRIES: u64 = 5_000_000;
const DEFAULT_WORKER_CAP: usize = 8;
const DEFAULT_INACTIVE_DAYS: u64 = 30;
const DEFAULT_TOP_TARGETS: u64 = 50;
const DEFAULT_TOP_ROWS: u64 = 30;
const DEFAULT_STALE_DAYS: u64 = 180;
const DEFAULT_FOLDER_DEPTH: u64 = 3;
const DEFAULT_MIN_SIZE_KB: u64 = 1024;
const DEFAULT_MAX_READ_MB: u64 = 20 * 1024;

const SECONDS_PER_DAY: u64 = 86_400;
/// Seconds from 1601-01-01, where Windows file times start, to 1970-01-01.
const WINDOWS_EPOCH_OFFSET_SECONDS: u64 = 11_644_473_600;
/// A Windows file time counts intervals of 100 nanoseconds.
const FILE_TIME_UNITS_PER_SECOND: u64 = 10_000_000;

/// One option that takes a whole number.
struct Flag {
    name: &'static str,
    min: u64,
    max: u64,
    /// Shown when the value is missing, out of range or given twice.
    problem: &'static str,
}

const AS_OF: Flag = Flag {
    name: "--as-of",
    min: 0,
    // 3000-01-01 UTC. Keeps every later calculation far from overflow.
    max: 32_503_680_000,
    problem: "--as-of needs whole seconds since 1970-01-01, up to the year 3000, once",
};
const MAX_ENTRIES: Flag = Flag {
    name: "--max-entries",
    min: 1,
    max: u64::MAX,
    problem: "--max-entries needs a whole number of at least 1, once",
};
const WORKERS: Flag = Flag {
    name: "--workers",
    min: 1,
    max: 64,
    problem: "--workers needs a whole number from 1 to 64, once",
};
const DEPTH: Flag = Flag {
    name: "--depth",
    min: 0,
    max: 64,
    problem: "--depth needs a whole number from 0 to 64, once",
};
const INACTIVE_DAYS: Flag = Flag {
    name: "--inactive-days",
    min: 1,
    max: 36_500,
    problem: "--inactive-days needs a whole number from 1 to 36500, once",
};
const TOP_TARGETS: Flag = Flag {
    name: "--top",
    min: 0,
    max: 1_000_000,
    problem: "--top needs a whole number from 0 to 1000000, once",
};
const TOP_ROWS: Flag = Flag {
    name: "--top",
    min: 1,
    max: 1000,
    problem: "--top needs a whole number from 1 to 1000, once",
};
const STALE_DAYS: Flag = Flag {
    name: "--stale-days",
    min: 1,
    max: 36_500,
    problem: "--stale-days needs a whole number from 1 to 36500, once",
};
const FOLDER_DEPTH: Flag = Flag {
    name: "--folder-depth",
    min: 0,
    max: 16,
    problem: "--folder-depth needs a whole number from 0 to 16, once",
};
const MIN_SIZE_KB: Flag = Flag {
    name: "--min-size-kb",
    min: 1,
    max: 1_073_741_824,
    problem: "--min-size-kb needs a whole number from 1 to 1073741824, once",
};
const MAX_READ_MB: Flag = Flag {
    name: "--max-read-mb",
    min: 1,
    max: 16_777_216,
    problem: "--max-read-mb needs a whole number from 1 to 16777216, once",
};

/// A command that takes one folder, `--json` and whole-number options.
struct Command {
    flags: &'static [&'static Flag],
    two_folders: &'static str,
    no_folder: &'static str,
    no_json: &'static str,
    unknown_option: &'static str,
}

const DEV_SCAN: Command = Command {
    flags: &[
        &DEPTH,
        &TOP_TARGETS,
        &INACTIVE_DAYS,
        &AS_OF,
        &MAX_ENTRIES,
        &WORKERS,
    ],
    two_folders: "dev scan takes exactly one folder",
    no_folder: "dev scan needs a folder",
    no_json: "dev scan needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for dev scan",
};
const USAGE_SCAN: Command = Command {
    flags: &[
        &TOP_ROWS,
        &STALE_DAYS,
        &FOLDER_DEPTH,
        &AS_OF,
        &MAX_ENTRIES,
        &WORKERS,
    ],
    two_folders: "usage takes exactly one folder",
    no_folder: "usage needs a folder",
    no_json: "usage needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for usage",
};
const DUPLICATES: Command = Command {
    flags: &[
        &MIN_SIZE_KB,
        &TOP_TARGETS,
        &MAX_READ_MB,
        &AS_OF,
        &MAX_ENTRIES,
        &WORKERS,
    ],
    two_folders: "duplicates takes exactly one folder",
    no_folder: "duplicates needs a folder",
    no_json: "duplicates needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for duplicates",
};

/// The folder and the option values one command was given.
struct Given {
    folder: OsString,
    /// One slot per flag of the command, in the same order.
    values: Vec<Option<u64>>,
    flags: &'static [&'static Flag],
}

impl Given {
    /// The value of `flag`, or `default` when it was not given.
    fn value(&self, flag: &Flag, default: u64) -> u64 {
        self.flags
            .iter()
            .position(|known| known.name == flag.name)
            .and_then(|slot| self.values[slot])
            .unwrap_or(default)
    }

    fn as_of_unix(&self) -> u64 {
        self.value(&AS_OF, now_unix())
    }

    fn max_entries(&self) -> u64 {
        self.value(&MAX_ENTRIES, DEFAULT_MAX_ENTRIES)
    }

    fn workers(&self) -> usize {
        let default = u64::try_from(default_workers()).unwrap_or(1);
        usize::try_from(self.value(&WORKERS, default)).unwrap_or(1)
    }
}

enum Request {
    Version,
    Help,
    Volumes,
    DevScan(Given),
    Usage(Given),
    Duplicates(Given),
}

pub fn run(arguments: Vec<OsString>) -> ExitCode {
    match parse(&arguments) {
        Ok(Request::Version) => answer(VERSION_LINE),
        Ok(Request::Help) => answer(USAGE),
        Ok(Request::Volumes) => write_stdout(report::volumes(&volume::list()).as_bytes()),
        Ok(Request::DevScan(given)) => dev_scan(&given),
        Ok(Request::Usage(given)) => usage(&given),
        Ok(Request::Duplicates(given)) => find_duplicates(&given),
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
        [Some("dev"), Some("scan"), ..] => {
            parse_command(&DEV_SCAN, &arguments[2..]).map(Request::DevScan)
        }
        [Some("usage"), ..] => parse_command(&USAGE_SCAN, &arguments[1..]).map(Request::Usage),
        [Some("duplicates"), ..] => {
            parse_command(&DUPLICATES, &arguments[1..]).map(Request::Duplicates)
        }
        _ => Err("unsupported arguments"),
    }
}

fn parse_command(command: &Command, arguments: &[OsString]) -> Result<Given, &'static str> {
    let mut folder: Option<&OsString> = None;
    let mut json = false;
    let mut values: Vec<Option<u64>> = vec![None; command.flags.len()];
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
                    return Err(command.two_folders);
                }
            }
            Some("--") => options_ended = true,
            Some("--json") => {
                if json {
                    return Err("--json was given twice");
                }
                json = true;
            }
            Some(name) => {
                let slot = command
                    .flags
                    .iter()
                    .position(|flag| flag.name == name)
                    .ok_or(command.unknown_option)?;
                let flag = command.flags[slot];
                let value = remaining
                    .next()
                    .and_then(|text| whole_number(text, flag.min, flag.max));
                // A missing, invalid or repeated value is refused.
                match (values[slot], value) {
                    (None, Some(value)) => values[slot] = Some(value),
                    _ => return Err(flag.problem),
                }
            }
        }
    }

    let folder = folder.ok_or(command.no_folder)?;
    if !json {
        return Err(command.no_json);
    }
    Ok(Given {
        folder: folder.clone(),
        values,
        flags: command.flags,
    })
}

/// Reads an option's value: decimal digits only, within the range.
fn whole_number(argument: &OsString, min: u64, max: u64) -> Option<u64> {
    let text = argument.to_str()?;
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

/// The Windows file time that lies `days` before `as_of_unix`. A file
/// written earlier than this is at least that many days old.
fn file_time_days_before(as_of_unix: u64, days: u64) -> u64 {
    let unix = as_of_unix.saturating_sub(days.saturating_mul(SECONDS_PER_DAY));
    unix.saturating_add(WINDOWS_EPOCH_OFFSET_SECONDS)
        .saturating_mul(FILE_TIME_UNITS_PER_SECOND)
}

/// Checks the folder and returns it with its text form, or the exit status
/// after telling the caller why it was refused.
fn accepted_root(given: &Given) -> Result<(PathBuf, String), ExitCode> {
    let refused = |reason: &str| {
        diagnose(&format!("error: folder refused: {reason}"));
        ExitCode::from(EXIT_FOLDER_REFUSED)
    };
    let root = scope::resolve_root(&given.folder).map_err(|refusal| refused(refusal.reason()))?;
    // `resolve_root` only accepts a path that is valid Unicode.
    let text = root
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| refused("the folder path is not valid Unicode"))?;
    Ok((root, text))
}

fn dev_scan(given: &Given) -> ExitCode {
    let (root, root_text) = match accepted_root(given) {
        Ok(accepted) => accepted,
        Err(status) => return status,
    };
    let limits = Limits {
        max_depth: u32::try_from(given.value(&DEPTH, DEFAULT_DEPTH)).unwrap_or(u32::MAX),
        max_entries: given.max_entries(),
        workers: given.workers(),
    };
    let clock = Clock {
        as_of_unix: given.as_of_unix(),
        inactive_days: given.value(&INACTIVE_DAYS, DEFAULT_INACTIVE_DAYS),
    };
    let top = given.value(&TOP_TARGETS, DEFAULT_TOP_TARGETS);

    let inside_repository = scope::is_inside_repository(&root);
    let outcome = walk::scan(&root, inside_repository, &limits);
    let document = report::dev_scan(&root_text, &limits, &clock, top, outcome);
    write_stdout(document.as_bytes())
}

fn usage(given: &Given) -> ExitCode {
    let (root, root_text) = match accepted_root(given) {
        Ok(accepted) => accepted,
        Err(status) => return status,
    };
    let settings = report::UsageSettings {
        stale_days: given.value(&STALE_DAYS, DEFAULT_STALE_DAYS),
        as_of_unix: given.as_of_unix(),
        top: given.value(&TOP_ROWS, DEFAULT_TOP_ROWS),
        folder_depth: u32::try_from(given.value(&FOLDER_DEPTH, DEFAULT_FOLDER_DEPTH))
            .unwrap_or(u32::MAX),
        max_entries: given.max_entries(),
    };
    let options = survey::Options {
        max_entries: settings.max_entries,
        workers: given.workers(),
        folder_depth: settings.folder_depth,
        top: usize::try_from(settings.top).unwrap_or(usize::MAX),
        stale_before: file_time_days_before(settings.as_of_unix, settings.stale_days),
        candidate_min_size: None,
    };

    let survey = survey::run(&root, &options);
    let document = report::usage(&root_text, &settings, &survey);
    write_stdout(document.as_bytes())
}

fn find_duplicates(given: &Given) -> ExitCode {
    let (root, root_text) = match accepted_root(given) {
        Ok(accepted) => accepted,
        Err(status) => return status,
    };
    let settings = report::DuplicateSettings {
        min_size: given
            .value(&MIN_SIZE_KB, DEFAULT_MIN_SIZE_KB)
            .saturating_mul(1024),
        top: given.value(&TOP_TARGETS, DEFAULT_TOP_ROWS),
        max_read_bytes: given
            .value(&MAX_READ_MB, DEFAULT_MAX_READ_MB)
            .saturating_mul(1024 * 1024),
        as_of_unix: given.as_of_unix(),
        max_entries: given.max_entries(),
    };
    let workers = given.workers();
    // Only the files worth comparing are kept; no lists and no folder totals.
    let options = survey::Options {
        max_entries: settings.max_entries,
        workers,
        folder_depth: 0,
        top: 0,
        stale_before: 0,
        candidate_min_size: Some(settings.min_size),
    };

    let mut survey = survey::run(&root, &options);
    let candidates = std::mem::take(&mut survey.candidates);
    let found = duplicates::find(
        candidates,
        &duplicates::Options {
            max_read_bytes: settings.max_read_bytes,
            workers,
        },
    );
    let document = report::duplicates(&root_text, &settings, &survey, &found);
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
