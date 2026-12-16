//! The command line: arguments in, one answer on stdout, diagnostics on
//! stderr, and an exit status.
//!
//! Arguments are untrusted data. A refused argument is never echoed back.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::num::NonZero;
use std::path::{self, Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::budget::Deadline;
use crate::tier::Clock;
use crate::walk::Limits;
use crate::{
    agents, archive, caches, compress, diff, duplicates, explain, guard, history, mcp, plan,
    policy, removal, report, repos, scope, setup, survey, toolchains, virtualdisks, volume, walk,
    winspace,
};

const VERSION_LINE: &str = concat!("cleandrive ", env!("CARGO_PKG_VERSION"));

const USAGE: &str = "\
CleanDrive (read-only preview)

Usage:
  cleandrive volumes --json
  cleandrive explain <path> --json [--max-seconds N]
  cleandrive usage <folder> --json [options]
  cleandrive dev scan <folder> --json [options]
  cleandrive projects <folder> --json [options]
  cleandrive repos <folder> --json [options]
  cleandrive plan <folder> --json [options]
  cleandrive caches --json [options]
  cleandrive agents --json [options]
  cleandrive virtual --json [--max-seconds N]
  cleandrive toolchains --json [--max-seconds N]
  cleandrive windows --json [--max-seconds N]
  cleandrive duplicates <folder> --json [options]
  cleandrive compress <folder> --json [--apply|--undo] [--confirm] [options]
  cleandrive archive <project> --json [--to FOLDER] [--confirm] [--move-original]
  cleandrive diff <older report> <newer report> --json [--top N]
  cleandrive apply <plan file> --plan-id ID --items LIST --json [options]
  cleandrive restore --entry N --json [--confirm] [--log FILE]
  cleandrive snapshot --json [--folder FOLDER]... [--history FOLDER] [--max-seconds N]
  cleandrive trend --json [--history FOLDER] [--days N] [--top N]
  cleandrive schedule --json [options]
  cleandrive guard --json [--drive D]... [--min-free-gb N] [--min-free-percent P]
  cleandrive guard --hook warn|block [options]
  cleandrive policy --json [<folder>] [--check-budgets] [--max-seconds N]
  cleandrive mcp [--allow FOLDER]... [--allow-removal]
  cleandrive setup <claude|codex|opencode|all>... --json [options]
  cleandrive --version
  cleandrive --help

<folder> may be a drive root such as D:\\. Every report is one JSON document
on stdout. Links, junctions and cloud placeholders are counted and never
followed.

volumes
  Lists every drive letter with its kind. Fixed drives also get their label,
  file system, total, free and available bytes, and a low-space flag.

explain
  Everything CleanDrive knows about one file or folder: what it is (a
  development leftover with its tier, a cache, an agent's or a tool's
  folder, a toolchain version, something Windows keeps), how big and old it
  is, whether Git tracks it or it sits in a repository with unsaved work,
  whether a policy keeps it, how it comes back, and a cautious risk: low,
  medium or high. Reads only. Takes a file or a folder, protected or not.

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

projects
  One row per project below <folder>: its size, how much of it is leftovers
  as dev scan finds them, how long it has been idle, and its version control.
  Takes --depth, --top (default 50) and --inactive-days like dev scan.

repos
  Every Git repository and worktree below <folder>: branch, whether its last
  commit is known to its remote, files changed, deleted or untracked, stashes,
  and the size of .git. Read from .git directly; Git is not needed and
  nothing in the repository changes. Takes --depth and --top (default 50).

plan
  Lists the exact folders that could be removed, for a person to decide on:
  every tier 1 leftover that dev scan finds below <folder>, numbered, with
  its size and what identifies it on disk. It removes nothing, and this
  version has no command that does. Takes --depth and --inactive-days like
  dev scan.

  --top N             Plan only the N largest tier 1 leftovers. 0 plans all
                      (default 50).
  --include FOLDER    Also plan this tier 2 leftover, because the person named
                      it. It must be a leftover that the scan finds. May be
                      given more than once.

caches
  Measures the default cache locations of package managers, browsers and
  editors for the current user, and every dot-folder in the user profile.
  Says how each cache is cleared with the tool that owns it. Takes no folder.

  --top N             List only the N largest rows of each list. 0 lists all
                      (default 30).

agents
  What coding agents keep in the user profile (Codex, Claude Code, Cursor,
  Gemini CLI, OpenCode and others): size, largest parts by kind, largest
  files, and the Git state of every worktree they made. Takes no folder.
  --top N lists the N largest agents (default 30, 0 for all).

virtual
  Virtual disks of WSL distributions and Docker Desktop, with their size on
  Windows, whether they are sparse, and how their owner compacts them; and
  what the Docker engine says its images, containers, volumes and build cache
  take. Takes no folder. Runs no wsl or docker command.

toolchains
  Installed versions of Rust toolchains, Node.js, Python, JDKs, Go, Gradle,
  Android SDK parts, .NET SDKs and editor extensions: size, age, whether the
  tool's settings say a version is in use, and which are older. Takes no
  folder.

windows
  What Windows keeps on the system drive: the Recycle Bin of each drive, a
  previous installation (Windows.old), the hibernation, page and swap files,
  Windows Update downloads, memory dumps, error reports, temporary files,
  the thumbnail cache and the installer cache, each with the Windows tool
  that clears it. Sizes that need administrator rights are marked unknown.
  Takes no folder.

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

compress
  Estimates how much Windows' own file compression (as compact /exe uses it)
  would save in <folder>, from samples compressed in memory. Files stay
  where they are and readable as before. Media, archives, installers, disk
  images, databases and files of 4 KB or less are left alone.

  --apply             Compress the files. Without --confirm, only says what
                      it would do. Files that a program has open for writing
                      are skipped. File times are kept.
  --undo              Decompress every compressed file below <folder>, after
                      checking there is room. Needs --confirm to act.
  --confirm           Really compress or decompress.
  --algorithm A       lzx (default, smallest), xpress16k, xpress8k or
                      xpress4k (fastest to read).
  --min-size-kb N     Leave files smaller than N KB alone, 5 to 1048576
                      (default 8).
  --sample-mb N       Read at most N MB for the estimate, 1 to 4096 (default 64).
  --log FILE          Append to this log instead of
                      %LOCALAPPDATA%\\CleanDrive\\compressions.jsonl.
  Also --max-seconds, --max-entries and --workers.

archive
  Packs a project into a ZIP file next to it (or into --to), without its
  regenerable leftovers (dependency folders, build output, caches); its
  .git folder is packed. Without --confirm it only says what it would pack.
  With --confirm the archive is written, then read back entry by entry and
  every checksum compared, before it gets its final name.

  --to FOLDER         Write the archive into this folder.
  --include-leftovers Pack the leftovers too.
  --confirm           Write and check the archive.
  --move-original     After the archive is checked, move the project into the
                      Recycle Bin, with the same checks and log as apply, so
                      restore can put it back. Refused when the archive lacks
                      part of the project or a policy keeps it.
  --log FILE          The removal log, as for apply.
  Also --max-seconds and --workers.

diff
  Compares two reports that were saved with --save by the same command about
  the same folder or drive, and lists what grew and what shrank.

  --top N             List only the N largest changes. 0 lists all (default 30).

apply
  Moves approved folders of a saved plan out of the way. Without --confirm
  it is a dry run that only says what would happen. Each folder is checked
  again first: the same folder on disk, the same size, number of files and
  newest write as in the plan, and no running program holding one of its
  files open. A folder is never deleted: it is moved into the Recycle Bin of
  its own volume, where Explorer can restore it, or into --holding.

  --plan-id ID        Required. The plan id the person saw (at least its first
                      12 characters).
  --items LIST        Required. The approved item numbers, such as 1,3,5-7.
  --confirm           Really move them. Without it nothing changes.
  --holding FOLDER    Move them into this folder on the same drive instead of
                      the Recycle Bin.
  --log FILE          Append to this log instead of
                      %LOCALAPPDATA%\\CleanDrive\\removals.jsonl.
  --within FOLDER     Refuse items outside this folder. May be repeated.

restore
  Puts back a folder that apply moved, by the number of its log entry.
  Without --confirm it only says whether it can.

snapshot
  Records the free space of every fixed drive, and a usage report of each
  folder named with --folder, as new files in the history folder, for trend.
  An existing file is never replaced.

  --folder FOLDER     Also record where the space in this folder or drive is.
                      May be given up to 16 times.
  --history FOLDER    Write to this folder instead of
                      %LOCALAPPDATA%\\CleanDrive\\history.
  --as-of SECONDS     Record this moment instead of now.
  --max-seconds N     Time budget for all the usage reports together.

trend
  Reads the history folder and says, for each drive, how fast its free space
  falls and in how many days it would run low and run out at that rate; and
  for each followed folder, what grew between its oldest and newest report.

  --history FOLDER    Read this folder instead of the default one.
  --days N            Use only snapshots from the N days before the newest one,
                      1 to 36500 (default 90).
  --top N             Folder changes listed per followed folder, 0 for all
                      (default 10).

schedule
  Creates a Windows scheduled task that runs snapshot, as the current user,
  without elevation. Without --confirm it only says what it would create.

  --every day|week    How often (default day).
  --day MON..SUN      The day of a weekly task (default SUN).
  --at HH:MM          The time of day, 24-hour (default 12:00).
  --folder FOLDER     A folder for each snapshot to follow. May be repeated.
  --history FOLDER    The history folder the task writes to.
  --name NAME         The task's name (default \"CleanDrive Snapshot\").
  --remove            Remove the task instead. Only a task that runs
                      cleandrive snapshot is removed.
  --confirm           Really create or remove it.

guard
  Checks that drives still have the free space an agent needs, for a hook
  that runs before an agent writes. Reads free space only, and the snapshot
  history for the rate at which each drive fills.

  --drive D           A drive letter (C, C: or C:\\) or any path on the drive.
                      May be repeated (default: the drive of the current
                      folder).
  --min-free-gb N     Require N GB free, 0 to 1000000.
  --min-free-percent P
                      Require P percent of the drive free, 0 to 99. With both,
                      the larger applies. With neither, the point below which
                      volumes reports low space: 5 GB or a twentieth of the
                      drive.
  --warn-days N       Warn when the history says a drive runs low within N
                      days, 0 to 3650 (default 7).
  --history FOLDER    Read snapshots from this folder.
  --hook warn         Instead of the report: print one line on stdout when a
                      drive is low or about to be, and nothing otherwise; exit 0.
                      For hooks whose output an agent reads, such as
                      SessionStart and UserPromptSubmit.
  --hook block        Instead of the report: when a drive is low, print the
                      reason on stderr and exit 2, which makes Claude Code and
                      Codex refuse the tool call; otherwise print nothing and
                      exit 0. For PreToolUse hooks. In hook mode an argument
                      error exits 1, so a mistake never blocks the agent.

policy
  Shows the policy in force for <folder> (default: the current folder): the
  user's %USERPROFILE%\\.cleandrive.toml and the nearest .cleandrive.toml at
  or above the folder. With --check-budgets, also measures every folder that
  has a size budget and exits 4 when one is over.

  A policy file may set inactive_days, stale_days, keep = [folders],
  ignore = [folders] and a [budgets] table. Scans use its periods unless an
  option is given; a folder it keeps is never tier 1 and never planned; a
  folder it ignores is not searched by dev scan, projects, plan and repos.
  A policy file that cannot be read stops those scans with the file and line.

setup
  Connects CleanDrive to Claude Code, Codex or OpenCode: adds the MCP
  server, installs the Agent Skill, and adds the free-space guard as hooks
  (Claude Code and Codex). Without --confirm it only shows the changes.
  Each changed file is first copied next to itself as a backup; a file that
  is not plain JSON is left alone and the lines to add are shown instead.

  --project FOLDER    Set up this project instead of your user settings.
  --allow FOLDER      Limit the MCP server to this folder. May be repeated.
  --allow-removal     Also give the server the apply, restore and
                      compress_apply tools.
  --no-mcp, --no-skill, --no-hooks
                      Leave that part out.
  --min-free-gb N     The guard hook blocks shell commands below N GB free,
                      0 to 1000000 (default 2).
  --remove            Take the changes out again; the skill folder goes to
                      the Recycle Bin.
  --confirm           Really write.

mcp
  Serves the commands above as tools of a Model Context Protocol server on
  stdin and stdout, for agents that call tools instead of a shell.

  --allow FOLDER      Limit the server to this folder or drive: every path a
                      tool is given must lie inside it. May be given more than
                      once. Without it, any folder the commands accept can be
                      scanned.
  --allow-removal     Also offer the apply and restore tools. Without it the
                      server has no tool that moves anything.

Options for usage, dev scan, projects, plan, caches and duplicates
  --json              Required. It is the only output format.
  --save FILE         Also write the report to FILE, for a later diff. FILE must
                      not exist; a saved report is never overwritten.
  --as-of SECONDS     Measure ages from this moment, in seconds since
                      1970-01-01 UTC, instead of now. For repeatable reports.
  --max-entries N     Stop soon after N directory entries (default 5000000).
  --max-seconds N     Stop soon after N seconds and report what was seen so far,
                      0 to 86400 (default: no limit). Set it below the time
                      limit of whatever started the command.
  --workers N         Threads, 1 to 64 (default: one per processor, up to 8).
  --                  Treat the next argument as <folder> even if it starts with '-'.

Exit status
  0  A report was written. Its \"status\" is \"complete\" or \"partial\".
  1  The report could not be written or saved.
  2  The arguments are not valid.
  3  The folder was refused: missing, not a folder, a link, protected, or not
     on a local drive. For diff: a report could not be read or compared.
     For plan: a folder named with --include is not a leftover of the scan.
  4  guard: a drive has less free space than required. policy: a folder is
     over its budget. The report is still written.

Apart from a report named with --save and the files snapshot adds to its
history folder, only apply, restore and schedule change anything, and only
with --confirm: apply and restore move folders into the Recycle Bin or a
holding folder and back, and append to their log; schedule creates or
removes its own scheduled task. Nothing is ever deleted.";

const EXIT_OK: u8 = 0;
const EXIT_OUTPUT_FAILED: u8 = 1;
const EXIT_USAGE: u8 = 2;
const EXIT_FOLDER_REFUSED: u8 = 3;
const EXIT_LOW_SPACE: u8 = 4;
/// What a hook returns to make Claude Code or Codex refuse a tool call.
const EXIT_HOOK_BLOCK: u8 = 2;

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
const MAX_SECONDS: Flag = Flag {
    name: "--max-seconds",
    min: 0,
    max: 86_400,
    problem: "--max-seconds needs a whole number from 0 to 86400, once",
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
    /// How many folders or files the command takes.
    places: usize,
    /// Whether the report can also be written to a file with `--save`.
    saves: bool,
    /// Whether folders can be named with `--include`.
    includes: bool,
    too_many_places: &'static str,
    too_few_places: &'static str,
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
        &MAX_SECONDS,
        &WORKERS,
    ],
    places: 1,
    saves: true,
    includes: false,
    too_many_places: "dev scan takes exactly one folder",
    too_few_places: "dev scan needs a folder",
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
        &MAX_SECONDS,
        &WORKERS,
    ],
    places: 1,
    saves: true,
    includes: false,
    too_many_places: "usage takes exactly one folder",
    too_few_places: "usage needs a folder",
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
        &MAX_SECONDS,
        &WORKERS,
    ],
    places: 1,
    saves: true,
    includes: false,
    too_many_places: "duplicates takes exactly one folder",
    too_few_places: "duplicates needs a folder",
    no_json: "duplicates needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for duplicates",
};

const PROJECTS: Command = Command {
    flags: &[
        &DEPTH,
        &TOP_TARGETS,
        &INACTIVE_DAYS,
        &AS_OF,
        &MAX_ENTRIES,
        &MAX_SECONDS,
        &WORKERS,
    ],
    places: 1,
    saves: true,
    includes: false,
    too_many_places: "projects takes exactly one folder",
    too_few_places: "projects needs a folder",
    no_json: "projects needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for projects",
};
const PLAN: Command = Command {
    flags: &[
        &DEPTH,
        &TOP_TARGETS,
        &INACTIVE_DAYS,
        &AS_OF,
        &MAX_ENTRIES,
        &MAX_SECONDS,
        &WORKERS,
    ],
    places: 1,
    saves: true,
    includes: true,
    too_many_places: "plan takes exactly one folder",
    too_few_places: "plan needs a folder",
    no_json: "plan needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for plan",
};
const REPOS: Command = Command {
    flags: &[
        &DEPTH,
        &TOP_TARGETS,
        &AS_OF,
        &MAX_ENTRIES,
        &MAX_SECONDS,
        &WORKERS,
    ],
    places: 1,
    saves: true,
    includes: false,
    too_many_places: "repos takes exactly one folder",
    too_few_places: "repos needs a folder",
    no_json: "repos needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for repos",
};
const CACHES: Command = Command {
    flags: &[&TOP_TARGETS, &AS_OF, &MAX_ENTRIES, &MAX_SECONDS, &WORKERS],
    places: 0,
    saves: true,
    includes: false,
    too_many_places: "caches takes no folder; it looks at the known locations of the current user",
    too_few_places: "",
    no_json: "caches needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for caches",
};

const AGENTS: Command = Command {
    flags: &[&TOP_TARGETS, &AS_OF, &MAX_ENTRIES, &MAX_SECONDS, &WORKERS],
    places: 0,
    saves: true,
    includes: false,
    too_many_places: "agents takes no folder; it looks at the known locations of the current user",
    too_few_places: "",
    no_json: "agents needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for agents",
};
const VIRTUAL: Command = Command {
    flags: &[&AS_OF, &MAX_SECONDS],
    places: 0,
    saves: true,
    includes: false,
    too_many_places: "virtual takes no folder",
    too_few_places: "",
    no_json: "virtual needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for virtual",
};
const WINDOWS: Command = Command {
    flags: &[&AS_OF, &MAX_ENTRIES, &MAX_SECONDS, &WORKERS],
    places: 0,
    saves: true,
    includes: false,
    too_many_places: "windows takes no folder; it looks at the system drive",
    too_few_places: "",
    no_json: "windows needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for windows",
};
const TOOLCHAINS: Command = Command {
    flags: &[&AS_OF, &MAX_SECONDS],
    places: 0,
    saves: true,
    includes: false,
    too_many_places: "toolchains takes no folder",
    too_few_places: "",
    no_json: "toolchains needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for toolchains",
};
const DIFF: Command = Command {
    flags: &[&TOP_TARGETS],
    places: 2,
    saves: false,
    includes: false,
    too_many_places: "diff takes exactly two saved reports",
    too_few_places: "diff needs two saved reports: the older one, then the newer one",
    no_json: "diff needs --json; it is the only output format in this preview",
    unknown_option: "unknown option for diff",
};

/// The folders or files and the option values one command was given.
struct Given {
    /// As many as the command takes.
    places: Vec<OsString>,
    /// The file named with `--save`.
    save: Option<OsString>,
    /// The folders named with `--include`.
    includes: Vec<OsString>,
    /// One slot per flag of the command, in the same order.
    values: Vec<Option<u64>>,
    flags: &'static [&'static Flag],
    /// When the command was started; the time budget runs from here.
    started: Instant,
}

impl Given {
    /// The value of `flag`, when it was given.
    fn given(&self, flag: &Flag) -> Option<u64> {
        self.flags
            .iter()
            .position(|known| known.name == flag.name)
            .and_then(|slot| self.values[slot])
    }

    /// The value of `flag`, or `default` when it was not given.
    fn value(&self, flag: &Flag, default: u64) -> u64 {
        self.given(flag).unwrap_or(default)
    }

    fn max_seconds(&self) -> Option<u64> {
        self.given(&MAX_SECONDS)
    }

    fn deadline(&self) -> Deadline {
        self.max_seconds().map_or_else(Deadline::none, |seconds| {
            Deadline::after(self.started, seconds)
        })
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
    Projects(Given),
    Plan(Given),
    Repos(Given),
    Caches(Given),
    Agents(Given),
    Virtual(Given),
    Toolchains(Given),
    Windows(Given),
    Diff(Given),
    Apply(ApplyArguments),
    Restore(RestoreArguments),
    Snapshot(SnapshotArguments),
    Trend(TrendArguments),
    Schedule(ScheduleArguments),
    Guard(GuardArguments),
    Policy(PolicyArguments),
    Compress(CompressArguments),
    Setup(SetupArguments),
    Archive(ArchiveArguments),
    Explain(OsString, Option<u64>),
}

/// The arguments of `apply`, which take text as well as numbers.
struct ApplyArguments {
    plan_file: OsString,
    plan_id: String,
    numbers: Vec<u64>,
    confirm: bool,
    holding: Option<OsString>,
    log: Option<OsString>,
    within: Vec<OsString>,
}

struct RestoreArguments {
    entry: u64,
    confirm: bool,
    log: Option<OsString>,
}

struct SnapshotArguments {
    folders: Vec<OsString>,
    history: Option<OsString>,
    as_of: Option<u64>,
    max_seconds: Option<u64>,
}

struct TrendArguments {
    history: Option<OsString>,
    days: u64,
    top: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HookMode {
    Warn,
    Block,
}

struct GuardArguments {
    drives: Vec<OsString>,
    rule: guard::Rule,
    history: Option<OsString>,
    hook: Option<HookMode>,
}

struct ArchiveArguments {
    project: OsString,
    to: Option<OsString>,
    include_leftovers: bool,
    confirm: bool,
    move_original: bool,
    log: Option<OsString>,
    max_seconds: Option<u64>,
    workers: Option<usize>,
}

struct SetupArguments {
    agents: Vec<setup::Agent>,
    project: Option<OsString>,
    allow: Vec<OsString>,
    allow_removal: bool,
    mcp: bool,
    skill: bool,
    hooks: bool,
    min_free_gb: u64,
    remove: bool,
    confirm: bool,
}

struct CompressArguments {
    folder: OsString,
    mode: compress::Mode,
    confirm: bool,
    algorithm: crate::system::WofAlgorithm,
    min_size_kb: u64,
    sample_mb: u64,
    max_seconds: Option<u64>,
    max_entries: u64,
    workers: Option<usize>,
    log: Option<OsString>,
}

struct PolicyArguments {
    folder: Option<OsString>,
    check_budgets: bool,
    max_seconds: Option<u64>,
}

struct ScheduleArguments {
    every: history::Every,
    day: String,
    at: String,
    folders: Vec<OsString>,
    history: Option<OsString>,
    name: String,
    remove: bool,
    confirm: bool,
}

/// What one command produced.
pub struct Answer {
    pub status: u8,
    /// The report or the answer line. Empty when the command failed, except
    /// for `guard`, which reports low space with status 4.
    pub stdout: String,
    /// The diagnostic, or the reason a guard hook blocks.
    pub stderr: String,
}

impl Answer {
    fn report(document: String) -> Self {
        Answer {
            status: EXIT_OK,
            stdout: document,
            stderr: String::new(),
        }
    }

    fn failure(status: u8, message: String) -> Self {
        Answer {
            status,
            stdout: String::new(),
            stderr: message,
        }
    }
}

pub fn run(arguments: Vec<OsString>) -> ExitCode {
    if let [first, rest @ ..] = arguments.as_slice()
        && first == "mcp"
    {
        return match mcp::Allowed::parse(rest) {
            Ok(allowed) => mcp::serve(&allowed),
            Err(reason) => {
                diagnose(&format!("error: {reason}\n\n{USAGE}"));
                ExitCode::from(EXIT_USAGE)
            }
        };
    }
    let answer = execute(&arguments);
    if !answer.stderr.is_empty() {
        diagnose(&answer.stderr);
    }
    if answer.stdout.is_empty() {
        return ExitCode::from(answer.status);
    }
    match write_stdout(answer.stdout.as_bytes()) {
        // `guard` writes its report and still exits 4 when space is low.
        Ok(()) => ExitCode::from(answer.status),
        Err(()) => ExitCode::from(EXIT_OUTPUT_FAILED),
    }
}

/// Runs one command and returns what it would print, without printing it.
pub fn execute(arguments: &[OsString]) -> Answer {
    let started = Instant::now();
    match parse(arguments, started) {
        Ok(Request::Version) => Answer::report(format!("{VERSION_LINE}\n")),
        Ok(Request::Help) => Answer::report(format!("{USAGE}\n")),
        Ok(Request::Volumes) => Answer::report(report::volumes(&volume::list())),
        Ok(Request::DevScan(given)) => dev_scan(&given),
        Ok(Request::Usage(given)) => usage(&given),
        Ok(Request::Duplicates(given)) => find_duplicates(&given),
        Ok(Request::Projects(given)) => projects(&given),
        Ok(Request::Plan(given)) => make_plan(&given),
        Ok(Request::Repos(given)) => list_repos(&given),
        Ok(Request::Caches(given)) => measure_caches(&given),
        Ok(Request::Agents(given)) => measure_agents(&given),
        Ok(Request::Virtual(given)) => measure_virtual(&given),
        Ok(Request::Toolchains(given)) => measure_toolchains(&given),
        Ok(Request::Windows(given)) => measure_windows(&given),
        Ok(Request::Diff(given)) => compare_reports(&given),
        Ok(Request::Apply(arguments)) => apply(&arguments),
        Ok(Request::Restore(arguments)) => restore(&arguments),
        Ok(Request::Snapshot(arguments)) => snapshot(&arguments, started),
        Ok(Request::Trend(arguments)) => trend(&arguments),
        Ok(Request::Schedule(arguments)) => schedule(&arguments),
        Ok(Request::Guard(arguments)) => run_guard(&arguments),
        Ok(Request::Policy(arguments)) => show_policy(&arguments, started),
        Ok(Request::Compress(arguments)) => run_compress(&arguments, started),
        Ok(Request::Setup(arguments)) => run_setup(&arguments),
        Ok(Request::Archive(arguments)) => run_archive(&arguments, started),
        Ok(Request::Explain(path, max_seconds)) => run_explain(&path, max_seconds, started),
        // A mistake in a hook's command must not block the agent's tools.
        Err(reason) if is_hook(arguments) => {
            Answer::failure(EXIT_OUTPUT_FAILED, format!("cleandrive guard: {reason}"))
        }
        Err(reason) => Answer::failure(EXIT_USAGE, format!("error: {reason}\n\n{USAGE}")),
    }
}

fn parse(arguments: &[OsString], started: Instant) -> Result<Request, &'static str> {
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
            parse_command(&DEV_SCAN, &arguments[2..], started).map(Request::DevScan)
        }
        [Some("usage"), ..] => {
            parse_command(&USAGE_SCAN, &arguments[1..], started).map(Request::Usage)
        }
        [Some("duplicates"), ..] => {
            parse_command(&DUPLICATES, &arguments[1..], started).map(Request::Duplicates)
        }
        [Some("projects"), ..] => {
            parse_command(&PROJECTS, &arguments[1..], started).map(Request::Projects)
        }
        [Some("repos"), ..] => parse_command(&REPOS, &arguments[1..], started).map(Request::Repos),
        [Some("plan"), ..] => parse_command(&PLAN, &arguments[1..], started).map(Request::Plan),
        [Some("caches"), ..] => {
            parse_command(&CACHES, &arguments[1..], started).map(Request::Caches)
        }
        [Some("agents"), ..] => {
            parse_command(&AGENTS, &arguments[1..], started).map(Request::Agents)
        }
        [Some("virtual"), ..] => {
            parse_command(&VIRTUAL, &arguments[1..], started).map(Request::Virtual)
        }
        [Some("toolchains"), ..] => {
            parse_command(&TOOLCHAINS, &arguments[1..], started).map(Request::Toolchains)
        }
        [Some("windows"), ..] => {
            parse_command(&WINDOWS, &arguments[1..], started).map(Request::Windows)
        }
        [Some("diff"), ..] => parse_command(&DIFF, &arguments[1..], started).map(Request::Diff),
        [Some("apply"), ..] => parse_apply(&arguments[1..]).map(Request::Apply),
        [Some("restore"), ..] => parse_restore(&arguments[1..]).map(Request::Restore),
        [Some("snapshot"), ..] => parse_snapshot(&arguments[1..]).map(Request::Snapshot),
        [Some("trend"), ..] => parse_trend(&arguments[1..]).map(Request::Trend),
        [Some("schedule"), ..] => parse_schedule(&arguments[1..]).map(Request::Schedule),
        [Some("guard"), ..] => parse_guard(&arguments[1..]).map(Request::Guard),
        [Some("policy"), ..] => parse_policy(&arguments[1..]).map(Request::Policy),
        [Some("compress"), ..] => parse_compress(&arguments[1..]).map(Request::Compress),
        [Some("setup"), ..] => parse_setup(&arguments[1..]).map(Request::Setup),
        [Some("archive"), ..] => parse_archive(&arguments[1..]).map(Request::Archive),
        [Some("explain"), ..] => parse_explain(&arguments[1..]),
        _ => Err("unsupported arguments"),
    }
}

fn parse_command(
    command: &Command,
    arguments: &[OsString],
    started: Instant,
) -> Result<Given, &'static str> {
    let mut places: Vec<OsString> = Vec::new();
    let mut save: Option<OsString> = None;
    let mut includes: Vec<OsString> = Vec::new();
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
                if places.len() == command.places {
                    return Err(command.too_many_places);
                }
                places.push(argument.clone());
            }
            Some("--") => options_ended = true,
            Some("--json") => {
                if json {
                    return Err("--json was given twice");
                }
                json = true;
            }
            Some("--save") if command.saves => {
                let file = remaining.next().filter(|file| !file.is_empty());
                match (&save, file) {
                    (None, Some(file)) => save = Some(file.clone()),
                    _ => return Err("--save needs a file name, once"),
                }
            }
            Some("--include") if command.includes => {
                match remaining.next().filter(|folder| !folder.is_empty()) {
                    Some(folder) => includes.push(folder.clone()),
                    None => return Err("--include needs a folder"),
                }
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

    if places.len() < command.places {
        return Err(command.too_few_places);
    }
    if !json {
        return Err(command.no_json);
    }
    Ok(Given {
        places,
        save,
        includes,
        values,
        flags: command.flags,
        started,
    })
}

fn parse_apply(arguments: &[OsString]) -> Result<ApplyArguments, &'static str> {
    let mut plan_file: Option<OsString> = None;
    let mut plan_id: Option<String> = None;
    let mut numbers: Option<Vec<u64>> = None;
    let (mut json, mut confirm) = (false, false);
    let mut holding: Option<OsString> = None;
    let mut log: Option<OsString> = None;
    let mut within: Vec<OsString> = Vec::new();

    let mut options_ended = false;
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        if options_ended {
            if plan_file.replace(argument.clone()).is_some() {
                return Err("apply takes exactly one plan file");
            }
            continue;
        }
        let mut value = |problem: &'static str| {
            remaining
                .next()
                .filter(|value| !value.is_empty())
                .cloned()
                .ok_or(problem)
        };
        match argument.to_str() {
            Some("--") => options_ended = true,
            Some("--json") if !json => json = true,
            Some("--confirm") if !confirm => confirm = true,
            Some("--plan-id") if plan_id.is_none() => {
                let text = value("--plan-id needs the plan id")?;
                let text = text.to_str().unwrap_or_default().to_ascii_lowercase();
                if text.len() < 12
                    || text.len() > 64
                    || !text.bytes().all(|byte| byte.is_ascii_hexdigit())
                {
                    return Err("--plan-id needs at least the first 12 characters of the plan id");
                }
                plan_id = Some(text);
            }
            Some("--items") if numbers.is_none() => {
                let text = value("--items needs item numbers such as 1,3,5-7")?;
                numbers = Some(
                    item_numbers(text.to_str().unwrap_or_default())
                        .ok_or("--items needs item numbers such as 1,3,5-7")?,
                );
            }
            Some("--holding") if holding.is_none() => {
                holding = Some(value("--holding needs a folder")?)
            }
            Some("--log") if log.is_none() => log = Some(value("--log needs a file")?),
            Some("--within") => within.push(value("--within needs a folder")?),
            Some(option) if option.starts_with('-') => {
                return Err("unknown or repeated option for apply");
            }
            _ => {
                if plan_file.replace(argument.clone()).is_some() {
                    return Err("apply takes exactly one plan file");
                }
            }
        }
    }
    let plan_file = plan_file.ok_or("apply needs the plan file that plan saved")?;
    let plan_id = plan_id.ok_or("apply needs --plan-id: the plan id the person saw")?;
    let numbers = numbers.ok_or("apply needs --items: the item numbers the person approved")?;
    if !json {
        return Err("apply needs --json; it is the only output format in this preview");
    }
    Ok(ApplyArguments {
        plan_file,
        plan_id,
        numbers,
        confirm,
        holding,
        log,
        within,
    })
}

/// Reads `1,3,5-7`. At most 10000 numbers, each from 1.
fn item_numbers(text: &str) -> Option<Vec<u64>> {
    let mut numbers = Vec::new();
    for part in text.split(',') {
        let number = |digits: &str| {
            (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| digits.parse::<u64>().ok())
                .flatten()
                .filter(|number| *number >= 1)
        };
        match part.split_once('-') {
            Some((first, last)) => {
                let (first, last) = (number(first)?, number(last)?);
                if last < first || last - first >= 10_000 {
                    return None;
                }
                numbers.extend(first..=last);
            }
            None => numbers.push(number(part)?),
        }
        if numbers.len() > 10_000 {
            return None;
        }
    }
    Some(numbers)
}

fn parse_restore(arguments: &[OsString]) -> Result<RestoreArguments, &'static str> {
    let mut entry: Option<u64> = None;
    let (mut json, mut confirm) = (false, false);
    let mut log: Option<OsString> = None;
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        match argument.to_str() {
            Some("--json") if !json => json = true,
            Some("--confirm") if !confirm => confirm = true,
            Some("--entry") if entry.is_none() => {
                entry = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, 1, u64::MAX))
                        .ok_or("--entry needs the number of a log entry")?,
                );
            }
            Some("--log") if log.is_none() => {
                log = Some(
                    remaining
                        .next()
                        .filter(|value| !value.is_empty())
                        .cloned()
                        .ok_or("--log needs a file")?,
                );
            }
            _ => {
                return Err(
                    "restore takes --entry N --json, and optionally --confirm and --log FILE",
                );
            }
        }
    }
    let entry = entry.ok_or("restore needs --entry: the number of the log entry")?;
    if !json {
        return Err("restore needs --json; it is the only output format in this preview");
    }
    Ok(RestoreArguments {
        entry,
        confirm,
        log,
    })
}

/// Up to this many folders are followed by one snapshot.
const MAX_SNAPSHOT_FOLDERS: usize = 16;

/// The next argument, as the value of an option that takes text.
fn text_value(
    remaining: &mut std::slice::Iter<'_, OsString>,
    problem: &'static str,
) -> Result<OsString, &'static str> {
    remaining
        .next()
        .filter(|value| !value.is_empty())
        .cloned()
        .ok_or(problem)
}

fn parse_snapshot(arguments: &[OsString]) -> Result<SnapshotArguments, &'static str> {
    let mut parsed = SnapshotArguments {
        folders: Vec::new(),
        history: None,
        as_of: None,
        max_seconds: None,
    };
    let mut json = false;
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        match argument.to_str() {
            Some("--json") if !json => json = true,
            Some("--folder") if parsed.folders.len() < MAX_SNAPSHOT_FOLDERS => {
                parsed
                    .folders
                    .push(text_value(&mut remaining, "--folder needs a folder")?);
            }
            Some("--history") if parsed.history.is_none() => {
                parsed.history = Some(text_value(&mut remaining, "--history needs a folder")?);
            }
            Some("--as-of") if parsed.as_of.is_none() => {
                parsed.as_of = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, AS_OF.min, AS_OF.max))
                        .ok_or(AS_OF.problem)?,
                );
            }
            Some("--max-seconds") if parsed.max_seconds.is_none() => {
                parsed.max_seconds = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, MAX_SECONDS.min, MAX_SECONDS.max))
                        .ok_or(MAX_SECONDS.problem)?,
                );
            }
            _ => {
                return Err(
                    "snapshot takes --json, up to 16 --folder FOLDER, and optionally \
                            --history FOLDER, --as-of SECONDS and --max-seconds N, each once",
                );
            }
        }
    }
    if !json {
        return Err("snapshot needs --json; it is the only output format in this preview");
    }
    Ok(parsed)
}

fn parse_trend(arguments: &[OsString]) -> Result<TrendArguments, &'static str> {
    let mut history: Option<OsString> = None;
    let (mut days, mut top): (Option<u64>, Option<u64>) = (None, None);
    let mut json = false;
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        match argument.to_str() {
            Some("--json") if !json => json = true,
            Some("--history") if history.is_none() => {
                history = Some(text_value(&mut remaining, "--history needs a folder")?);
            }
            Some("--days") if days.is_none() => {
                days = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, 1, 36_500))
                        .ok_or("--days needs a whole number from 1 to 36500, once")?,
                );
            }
            Some("--top") if top.is_none() => {
                top = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, 0, 1000))
                        .ok_or("--top needs a whole number from 0 to 1000, once")?,
                );
            }
            _ => {
                return Err(
                    "trend takes --json, and optionally --history FOLDER, --days N and --top N",
                );
            }
        }
    }
    if !json {
        return Err("trend needs --json; it is the only output format in this preview");
    }
    Ok(TrendArguments {
        history,
        days: days.unwrap_or(DEFAULT_TREND_DAYS),
        top: top.unwrap_or(DEFAULT_TREND_TOP),
    })
}

const DEFAULT_TREND_DAYS: u64 = 90;
const DEFAULT_TREND_TOP: u64 = 10;

/// A time of day as `HH:MM`, 24-hour.
fn time_of_day(text: &str) -> Option<String> {
    let (hours, minutes) = text.split_once(':')?;
    let number = |digits: &str, max: u32| {
        (digits.len() == 2 && digits.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| digits.parse::<u32>().ok())
            .flatten()
            .filter(|number| *number <= max)
    };
    Some(format!(
        "{:02}:{:02}",
        number(hours, 23)?,
        number(minutes, 59)?
    ))
}

/// A task name: letters, digits, spaces, `-`, `_` and `.`, up to 100
/// characters, and no task folder.
fn task_name(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let usable = !trimmed.is_empty()
        && trimmed.chars().count() <= 100
        && trimmed
            .chars()
            .all(|character| character.is_alphanumeric() || " -_.".contains(character));
    usable.then(|| trimmed.to_string())
}

fn parse_schedule(arguments: &[OsString]) -> Result<ScheduleArguments, &'static str> {
    let mut parsed = ScheduleArguments {
        every: history::Every::Day,
        day: "SUN".to_string(),
        at: "12:00".to_string(),
        folders: Vec::new(),
        history: None,
        name: history::DEFAULT_TASK_NAME.to_string(),
        remove: false,
        confirm: false,
    };
    let (mut json, mut every, mut day, mut at, mut name) = (false, false, false, false, false);
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        match argument.to_str() {
            Some("--json") if !json => json = true,
            Some("--confirm") if !parsed.confirm => parsed.confirm = true,
            Some("--remove") if !parsed.remove => parsed.remove = true,
            Some("--every") if !every => {
                every = true;
                let problem = "--every needs day or week";
                parsed.every = match text_value(&mut remaining, problem)?.to_str() {
                    Some("day") => history::Every::Day,
                    Some("week") => history::Every::Week,
                    _ => return Err(problem),
                };
            }
            Some("--day") if !day => {
                day = true;
                let problem = "--day needs MON, TUE, WED, THU, FRI, SAT or SUN";
                let text = text_value(&mut remaining, problem)?;
                let text = text.to_str().unwrap_or_default().to_ascii_uppercase();
                if !["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"].contains(&text.as_str()) {
                    return Err(problem);
                }
                parsed.day = text;
            }
            Some("--at") if !at => {
                at = true;
                let problem = "--at needs a time of day such as 09:30";
                let text = text_value(&mut remaining, problem)?;
                parsed.at = time_of_day(text.to_str().unwrap_or_default()).ok_or(problem)?;
            }
            Some("--folder") if parsed.folders.len() < MAX_SNAPSHOT_FOLDERS => {
                parsed
                    .folders
                    .push(text_value(&mut remaining, "--folder needs a folder")?);
            }
            Some("--history") if parsed.history.is_none() => {
                parsed.history = Some(text_value(&mut remaining, "--history needs a folder")?);
            }
            Some("--name") if !name => {
                name = true;
                let problem = "--name needs a task name of letters, digits, spaces, -, _ and .";
                let text = text_value(&mut remaining, problem)?;
                parsed.name = task_name(text.to_str().unwrap_or_default()).ok_or(problem)?;
            }
            _ => return Err("unknown or repeated option for schedule"),
        }
    }
    if !json {
        return Err("schedule needs --json; it is the only output format in this preview");
    }
    if parsed.remove && (every || day || at || !parsed.folders.is_empty()) {
        return Err("schedule --remove takes only --name, --confirm and --json");
    }
    if day && parsed.every != history::Every::Week {
        return Err("--day is only for --every week");
    }
    Ok(parsed)
}

/// Whether the arguments are those of `guard` in hook mode.
fn is_hook(arguments: &[OsString]) -> bool {
    arguments.first().is_some_and(|first| first == "guard")
        && arguments.iter().any(|argument| argument == "--hook")
}

fn parse_guard(arguments: &[OsString]) -> Result<GuardArguments, &'static str> {
    let mut parsed = GuardArguments {
        drives: Vec::new(),
        rule: guard::Rule {
            min_free_gb: None,
            min_free_percent: None,
            warn_days: 7,
        },
        history: None,
        hook: None,
    };
    let (mut json, mut warn_days) = (false, false);
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        match argument.to_str() {
            Some("--json") if !json => json = true,
            Some("--drive") if parsed.drives.len() < 26 => {
                parsed.drives.push(text_value(
                    &mut remaining,
                    "--drive needs a drive letter or a path",
                )?);
            }
            Some("--min-free-gb") if parsed.rule.min_free_gb.is_none() => {
                parsed.rule.min_free_gb = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, 0, 1_000_000))
                        .ok_or("--min-free-gb needs a whole number from 0 to 1000000, once")?,
                );
            }
            Some("--min-free-percent") if parsed.rule.min_free_percent.is_none() => {
                parsed.rule.min_free_percent = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, 0, 99))
                        .ok_or("--min-free-percent needs a whole number from 0 to 99, once")?,
                );
            }
            Some("--warn-days") if !warn_days => {
                warn_days = true;
                parsed.rule.warn_days = remaining
                    .next()
                    .and_then(|text| whole_number(text, 0, 3650))
                    .ok_or("--warn-days needs a whole number from 0 to 3650, once")?;
            }
            Some("--history") if parsed.history.is_none() => {
                parsed.history = Some(text_value(&mut remaining, "--history needs a folder")?);
            }
            Some("--hook") if parsed.hook.is_none() => {
                let problem = "--hook needs warn or block";
                parsed.hook = match text_value(&mut remaining, problem)?.to_str() {
                    Some("warn") => Some(HookMode::Warn),
                    Some("block") => Some(HookMode::Block),
                    _ => return Err(problem),
                };
            }
            _ => return Err("unknown or repeated option for guard"),
        }
    }
    match (json, parsed.hook) {
        (true, Some(_)) => Err("guard takes either --json or --hook, not both"),
        (false, None) => Err("guard needs --json, or --hook warn or --hook block"),
        _ => Ok(parsed),
    }
}

/// The drive letter of a drive argument: `C`, `C:`, `C:\` or any path.
fn drive_letter(argument: &OsString) -> Option<u8> {
    let text = argument.to_str()?;
    let bytes = text.as_bytes();
    let letter = match bytes {
        [letter] | [letter, b':'] => *letter,
        _ => {
            let absolute = path::absolute(text).ok()?;
            match absolute.components().next()? {
                path::Component::Prefix(prefix) => match prefix.kind() {
                    path::Prefix::Disk(letter) | path::Prefix::VerbatimDisk(letter) => letter,
                    _ => return None,
                },
                _ => return None,
            }
        }
    };
    letter
        .is_ascii_alphabetic()
        .then(|| letter.to_ascii_uppercase())
}

fn parse_policy(arguments: &[OsString]) -> Result<PolicyArguments, &'static str> {
    let mut parsed = PolicyArguments {
        folder: None,
        check_budgets: false,
        max_seconds: None,
    };
    let (mut json, mut options_ended) = (false, false);
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        let option = argument
            .to_str()
            .filter(|text| !options_ended && text.starts_with('-'));
        match option {
            None => {
                if parsed.folder.replace(argument.clone()).is_some() {
                    return Err("policy takes at most one folder");
                }
            }
            Some("--") => options_ended = true,
            Some("--json") if !json => json = true,
            Some("--check-budgets") if !parsed.check_budgets => parsed.check_budgets = true,
            Some("--max-seconds") if parsed.max_seconds.is_none() => {
                parsed.max_seconds = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, MAX_SECONDS.min, MAX_SECONDS.max))
                        .ok_or(MAX_SECONDS.problem)?,
                );
            }
            Some(_) => return Err("unknown or repeated option for policy"),
        }
    }
    if !json {
        return Err("policy needs --json; it is the only output format in this preview");
    }
    Ok(parsed)
}

fn parse_compress(arguments: &[OsString]) -> Result<CompressArguments, &'static str> {
    let mut folder: Option<OsString> = None;
    let mut parsed = CompressArguments {
        folder: OsString::new(),
        mode: compress::Mode::Estimate,
        confirm: false,
        algorithm: crate::system::WofAlgorithm::Lzx,
        min_size_kb: 8,
        sample_mb: 64,
        max_seconds: None,
        max_entries: DEFAULT_MAX_ENTRIES,
        workers: None,
        log: None,
    };
    let (mut json, mut options_ended) = (false, false);
    let mut seen: Vec<&str> = Vec::new();
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        let option = argument
            .to_str()
            .filter(|text| !options_ended && text.starts_with('-'));
        let Some(option) = option else {
            if folder.replace(argument.clone()).is_some() {
                return Err("compress takes exactly one folder");
            }
            continue;
        };
        if option != "--" && seen.contains(&option) {
            return Err("an option of compress was given twice");
        }
        seen.push(option);
        let mut number = |min: u64, max: u64, problem: &'static str| {
            remaining
                .next()
                .and_then(|text| whole_number(text, min, max))
                .ok_or(problem)
        };
        match option {
            "--" => options_ended = true,
            "--json" => json = true,
            "--confirm" => parsed.confirm = true,
            "--apply" | "--undo" => {
                if parsed.mode != compress::Mode::Estimate {
                    return Err("compress takes either --apply or --undo, not both");
                }
                parsed.mode = if option == "--apply" {
                    compress::Mode::Apply
                } else {
                    compress::Mode::Undo
                };
            }
            "--algorithm" => {
                let problem = "--algorithm needs lzx, xpress16k, xpress8k or xpress4k";
                parsed.algorithm = match text_value(&mut remaining, problem)?.to_str() {
                    Some("lzx") => crate::system::WofAlgorithm::Lzx,
                    Some("xpress16k") => crate::system::WofAlgorithm::Xpress16k,
                    Some("xpress8k") => crate::system::WofAlgorithm::Xpress8k,
                    Some("xpress4k") => crate::system::WofAlgorithm::Xpress4k,
                    _ => return Err(problem),
                };
            }
            "--min-size-kb" => {
                parsed.min_size_kb = number(
                    5,
                    1_048_576,
                    "--min-size-kb needs a whole number from 5 to 1048576",
                )?;
            }
            "--sample-mb" => {
                parsed.sample_mb =
                    number(1, 4096, "--sample-mb needs a whole number from 1 to 4096")?;
            }
            "--max-seconds" => {
                parsed.max_seconds = Some(number(
                    MAX_SECONDS.min,
                    MAX_SECONDS.max,
                    MAX_SECONDS.problem,
                )?);
            }
            "--max-entries" => {
                parsed.max_entries = number(MAX_ENTRIES.min, MAX_ENTRIES.max, MAX_ENTRIES.problem)?;
            }
            "--workers" => {
                parsed.workers = Some(
                    usize::try_from(number(WORKERS.min, WORKERS.max, WORKERS.problem)?)
                        .unwrap_or(1),
                );
            }
            "--log" => parsed.log = Some(text_value(&mut remaining, "--log needs a file")?),
            _ => return Err("unknown option for compress"),
        }
    }
    parsed.folder = folder.ok_or("compress needs a folder")?;
    if !json {
        return Err("compress needs --json; it is the only output format in this preview");
    }
    if parsed.confirm && parsed.mode == compress::Mode::Estimate {
        return Err("--confirm goes with --apply or --undo");
    }
    Ok(parsed)
}

fn parse_setup(arguments: &[OsString]) -> Result<SetupArguments, &'static str> {
    let mut parsed = SetupArguments {
        agents: Vec::new(),
        project: None,
        allow: Vec::new(),
        allow_removal: false,
        mcp: true,
        skill: true,
        hooks: true,
        min_free_gb: 2,
        remove: false,
        confirm: false,
    };
    let mut json = false;
    let mut seen: Vec<String> = Vec::new();
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        let Some(word) = argument.to_str() else {
            return Err("setup takes agent names and options");
        };
        if word.starts_with("--") && word != "--allow" {
            if seen.iter().any(|known| known == word) {
                return Err("an option of setup was given twice");
            }
            seen.push(word.to_string());
        }
        let mut add = |agent: setup::Agent| {
            if !parsed.agents.contains(&agent) {
                parsed.agents.push(agent);
            }
        };
        match word {
            "claude" => add(setup::Agent::Claude),
            "codex" => add(setup::Agent::Codex),
            "opencode" => add(setup::Agent::OpenCode),
            "all" => {
                add(setup::Agent::Claude);
                add(setup::Agent::Codex);
                add(setup::Agent::OpenCode);
            }
            "--json" => json = true,
            "--confirm" => parsed.confirm = true,
            "--remove" => parsed.remove = true,
            "--allow-removal" => parsed.allow_removal = true,
            "--no-mcp" => parsed.mcp = false,
            "--no-skill" => parsed.skill = false,
            "--no-hooks" => parsed.hooks = false,
            "--project" => {
                parsed.project = Some(text_value(&mut remaining, "--project needs a folder")?)
            }
            "--allow" => parsed
                .allow
                .push(text_value(&mut remaining, "--allow needs a folder")?),
            "--min-free-gb" => {
                parsed.min_free_gb = remaining
                    .next()
                    .and_then(|text| whole_number(text, 0, 1_000_000))
                    .ok_or("--min-free-gb needs a whole number from 0 to 1000000")?;
            }
            _ => return Err("setup takes claude, codex, opencode or all, and its options"),
        }
    }
    if parsed.agents.is_empty() {
        return Err("setup needs an agent: claude, codex, opencode or all");
    }
    if !json {
        return Err("setup needs --json; it is the only output format in this preview");
    }
    if !(parsed.mcp || parsed.skill || parsed.hooks) {
        return Err(
            "setup has nothing to do when --no-mcp, --no-skill and --no-hooks are all given",
        );
    }
    if parsed.remove && (!parsed.allow.is_empty() || parsed.allow_removal) {
        return Err("setup --remove takes no --allow or --allow-removal");
    }
    Ok(parsed)
}

fn parse_archive(arguments: &[OsString]) -> Result<ArchiveArguments, &'static str> {
    let mut project: Option<OsString> = None;
    let mut parsed = ArchiveArguments {
        project: OsString::new(),
        to: None,
        include_leftovers: false,
        confirm: false,
        move_original: false,
        log: None,
        max_seconds: None,
        workers: None,
    };
    let (mut json, mut options_ended) = (false, false);
    let mut seen: Vec<&str> = Vec::new();
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        let option = argument
            .to_str()
            .filter(|text| !options_ended && text.starts_with('-'));
        let Some(option) = option else {
            if project.replace(argument.clone()).is_some() {
                return Err("archive takes exactly one project folder");
            }
            continue;
        };
        if option != "--" && seen.contains(&option) {
            return Err("an option of archive was given twice");
        }
        seen.push(option);
        match option {
            "--" => options_ended = true,
            "--json" => json = true,
            "--confirm" => parsed.confirm = true,
            "--move-original" => parsed.move_original = true,
            "--include-leftovers" => parsed.include_leftovers = true,
            "--to" => parsed.to = Some(text_value(&mut remaining, "--to needs a folder")?),
            "--log" => parsed.log = Some(text_value(&mut remaining, "--log needs a file")?),
            "--max-seconds" => {
                parsed.max_seconds = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, MAX_SECONDS.min, MAX_SECONDS.max))
                        .ok_or(MAX_SECONDS.problem)?,
                );
            }
            "--workers" => {
                parsed.workers = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, WORKERS.min, WORKERS.max))
                        .and_then(|workers| usize::try_from(workers).ok())
                        .ok_or(WORKERS.problem)?,
                );
            }
            _ => return Err("unknown option for archive"),
        }
    }
    parsed.project = project.ok_or("archive needs a project folder")?;
    if !json {
        return Err("archive needs --json; it is the only output format in this preview");
    }
    if parsed.move_original && !parsed.confirm {
        return Err(
            "--move-original needs --confirm: the original is moved only after a checked archive exists",
        );
    }
    Ok(parsed)
}

fn parse_explain(arguments: &[OsString]) -> Result<Request, &'static str> {
    let (mut path, mut max_seconds, mut json, mut options_ended) = (None, None, false, false);
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        match argument
            .to_str()
            .filter(|text| !options_ended && text.starts_with('-'))
        {
            Some("--") => options_ended = true,
            Some("--json") if !json => json = true,
            Some("--max-seconds") if max_seconds.is_none() => {
                max_seconds = Some(
                    remaining
                        .next()
                        .and_then(|text| whole_number(text, MAX_SECONDS.min, MAX_SECONDS.max))
                        .ok_or(MAX_SECONDS.problem)?,
                );
            }
            Some(_) => return Err("explain takes a path, --json and optionally --max-seconds N"),
            None => {
                if path.replace(argument.clone()).is_some() {
                    return Err("explain takes exactly one path");
                }
            }
        }
    }
    let path = path.ok_or("explain needs a file or folder")?;
    if !json {
        return Err("explain needs --json; it is the only output format in this preview");
    }
    Ok(Request::Explain(path, max_seconds))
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

/// Checks the folder and returns it with its text form, or the answer that
/// tells the caller why it was refused.
fn accepted_root(given: &Given) -> Result<(PathBuf, String), Answer> {
    let refused = |reason: &str| {
        Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: folder refused: {reason}"),
        )
    };
    let root =
        scope::resolve_root(&given.places[0]).map_err(|refusal| refused(refusal.reason()))?;
    // `resolve_root` only accepts a path that is valid Unicode.
    let text = root
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| refused("the folder path is not valid Unicode"))?;
    Ok((root, text))
}

/// The policy for a scan of `root`, or the answer that says why its files
/// cannot be used.
fn policy_for(root: &Path) -> Result<policy::Settings, Answer> {
    policy::settings(Some(root)).map_err(|reason| {
        Answer::failure(
            EXIT_USAGE,
            format!("error: a policy file cannot be used: {reason}"),
        )
    })
}

fn dev_scan(given: &Given) -> Answer {
    let (root, root_text) = match accepted_root(given) {
        Ok(accepted) => accepted,
        Err(refusal) => return refusal,
    };
    let rules = match policy_for(&root) {
        Ok(rules) => rules,
        Err(answer) => return answer,
    };
    let keeper = std::sync::Arc::new(rules.keeper());
    let limits = Limits {
        max_depth: u32::try_from(given.value(&DEPTH, DEFAULT_DEPTH)).unwrap_or(u32::MAX),
        max_entries: given.max_entries(),
        workers: given.workers(),
        deadline: given.deadline(),
        every_project: false,
        ignore: rules.ignore.clone(),
    };
    let clock = Clock {
        as_of_unix: given.as_of_unix(),
        inactive_days: given.value(
            &INACTIVE_DAYS,
            rules.inactive_days.unwrap_or(DEFAULT_INACTIVE_DAYS),
        ),
        keeper: Some(keeper.clone()),
    };
    let top = given.value(&TOP_TARGETS, DEFAULT_TOP_TARGETS);

    let inside_repository = scope::is_inside_repository(&root);
    let outcome = walk::scan(&root, inside_repository, &limits);
    let document = report::dev_scan(
        &root_text,
        &limits,
        given.max_seconds(),
        &clock,
        top,
        outcome,
    );
    finish(given, policy::annotate(document, &rules, Some(&keeper)))
}

fn projects(given: &Given) -> Answer {
    let (root, root_text) = match accepted_root(given) {
        Ok(accepted) => accepted,
        Err(refusal) => return refusal,
    };
    let rules = match policy_for(&root) {
        Ok(rules) => rules,
        Err(answer) => return answer,
    };
    let keeper = std::sync::Arc::new(rules.keeper());
    let limits = Limits {
        max_depth: u32::try_from(given.value(&DEPTH, DEFAULT_DEPTH)).unwrap_or(u32::MAX),
        max_entries: given.max_entries(),
        workers: given.workers(),
        deadline: given.deadline(),
        every_project: true,
        ignore: rules.ignore.clone(),
    };
    let clock = Clock {
        as_of_unix: given.as_of_unix(),
        inactive_days: given.value(
            &INACTIVE_DAYS,
            rules.inactive_days.unwrap_or(DEFAULT_INACTIVE_DAYS),
        ),
        keeper: Some(keeper.clone()),
    };
    let settings = report::ProjectSettings {
        top: given.value(&TOP_TARGETS, DEFAULT_TOP_TARGETS),
        max_seconds: given.max_seconds(),
    };

    let inside_repository = scope::is_inside_repository(&root);
    let outcome = walk::scan(&root, inside_repository, &limits);
    let document = report::projects(&root_text, &limits, &settings, &clock, &outcome);
    finish(given, policy::annotate(document, &rules, Some(&keeper)))
}

fn make_plan(given: &Given) -> Answer {
    let (root, root_text) = match accepted_root(given) {
        Ok(accepted) => accepted,
        Err(refusal) => return refusal,
    };
    let rules = match policy_for(&root) {
        Ok(rules) => rules,
        Err(answer) => return answer,
    };
    let keeper = std::sync::Arc::new(rules.keeper());
    let limits = Limits {
        max_depth: u32::try_from(given.value(&DEPTH, DEFAULT_DEPTH)).unwrap_or(u32::MAX),
        max_entries: given.max_entries(),
        workers: given.workers(),
        deadline: given.deadline(),
        every_project: false,
        ignore: rules.ignore.clone(),
    };
    let clock = Clock {
        as_of_unix: given.as_of_unix(),
        inactive_days: given.value(
            &INACTIVE_DAYS,
            rules.inactive_days.unwrap_or(DEFAULT_INACTIVE_DAYS),
        ),
        keeper: Some(keeper.clone()),
    };
    let settings = report::PlanSettings {
        top: given.value(&TOP_TARGETS, DEFAULT_TOP_TARGETS),
        max_seconds: given.max_seconds(),
    };
    // Only the text of a named path is used; it is compared with the
    // leftovers the scan finds and never opened by its own name.
    let named: Vec<PathBuf> = given
        .includes
        .iter()
        .filter_map(|folder| path::absolute(folder).ok())
        .map(|folder| folder.components().collect())
        .collect();
    let refused = |reason: &str| {
        Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: the plan was not made: {reason}"),
        )
    };
    if named.len() != given.includes.len() {
        return refused(plan::Refusal::NotALeftover.reason());
    }

    let inside_repository = scope::is_inside_repository(&root);
    let outcome = walk::scan(&root, inside_repository, &limits);
    match plan::build(&outcome, &clock, &named, settings.top) {
        Ok(items) => {
            let document = report::plan(&root_text, &limits, &settings, &clock, &outcome, &items);
            finish(given, policy::annotate(document, &rules, Some(&keeper)))
        }
        Err(refusal) => refused(refusal.reason()),
    }
}

fn list_repos(given: &Given) -> Answer {
    let (root, root_text) = match accepted_root(given) {
        Ok(accepted) => accepted,
        Err(refusal) => return refusal,
    };
    let rules = match policy_for(&root) {
        Ok(rules) => rules,
        Err(answer) => return answer,
    };
    let deadline = given.deadline();
    let limits = Limits {
        max_depth: u32::try_from(given.value(&DEPTH, DEFAULT_DEPTH)).unwrap_or(u32::MAX),
        max_entries: given.max_entries(),
        workers: given.workers(),
        deadline,
        every_project: true,
        ignore: rules.ignore.clone(),
    };
    let settings = report::ProjectSettings {
        top: given.value(&TOP_TARGETS, DEFAULT_TOP_TARGETS),
        max_seconds: given.max_seconds(),
    };
    let outcome = walk::scan(&root, false, &limits);
    let mut states = Vec::new();
    let mut out_of_time = false;
    for project in outcome
        .projects
        .iter()
        .filter(|project| project.repository.is_some())
    {
        if deadline.passed() {
            out_of_time = true;
            break;
        }
        states.push(repos::inspect(&project.path, deadline));
    }
    let document = report::repos(
        &root_text,
        &settings,
        given.as_of_unix(),
        &outcome,
        &mut states,
        out_of_time,
    );
    finish(given, policy::annotate(document, &rules, None))
}

fn measure_caches(given: &Given) -> Answer {
    let settings = report::CacheSettings {
        top: given.value(&TOP_TARGETS, DEFAULT_TOP_ROWS),
        as_of_unix: given.as_of_unix(),
        max_entries: given.max_entries(),
        max_seconds: given.max_seconds(),
    };
    let outcome = caches::measure(&caches::Options {
        max_entries: settings.max_entries,
        workers: given.workers(),
        deadline: given.deadline(),
    });
    finish(given, report::caches(&settings, &outcome))
}

fn measure_agents(given: &Given) -> Answer {
    let settings = report::CacheSettings {
        top: given.value(&TOP_TARGETS, DEFAULT_TOP_ROWS),
        as_of_unix: given.as_of_unix(),
        max_entries: given.max_entries(),
        max_seconds: given.max_seconds(),
    };
    let outcome = agents::measure(&agents::Options {
        max_entries: settings.max_entries,
        workers: given.workers(),
        deadline: given.deadline(),
    });
    finish(given, report::agents(&settings, &outcome))
}

fn measure_virtual(given: &Given) -> Answer {
    // The Docker engine is given at most this long to answer.
    let wait = std::time::Duration::from_secs(given.max_seconds().unwrap_or(30).clamp(1, 120));
    let outcome = virtualdisks::measure(wait);
    finish(given, report::virtual_disks(given.as_of_unix(), &outcome))
}

fn measure_toolchains(given: &Given) -> Answer {
    let outcome = toolchains::measure(given.deadline());
    finish(
        given,
        report::toolchains(given.as_of_unix(), given.max_seconds(), &outcome),
    )
}

fn measure_windows(given: &Given) -> Answer {
    let options = winspace::Options {
        as_of_unix: given.as_of_unix(),
        workers: given.workers(),
        deadline: given.deadline(),
        max_entries: given.max_entries(),
    };
    finish(given, winspace::report(&volume::list(), &options))
}

fn usage(given: &Given) -> Answer {
    let (root, root_text) = match accepted_root(given) {
        Ok(accepted) => accepted,
        Err(refusal) => return refusal,
    };
    let rules = match policy_for(&root) {
        Ok(rules) => rules,
        Err(answer) => return answer,
    };
    let settings = report::UsageSettings {
        stale_days: given.value(&STALE_DAYS, rules.stale_days.unwrap_or(DEFAULT_STALE_DAYS)),
        as_of_unix: given.as_of_unix(),
        top: given.value(&TOP_ROWS, DEFAULT_TOP_ROWS),
        folder_depth: u32::try_from(given.value(&FOLDER_DEPTH, DEFAULT_FOLDER_DEPTH))
            .unwrap_or(u32::MAX),
        max_entries: given.max_entries(),
        max_seconds: given.max_seconds(),
    };
    let options = survey::Options {
        max_entries: settings.max_entries,
        workers: given.workers(),
        deadline: given.deadline(),
        folder_depth: settings.folder_depth,
        top: usize::try_from(settings.top).unwrap_or(usize::MAX),
        stale_before: file_time_days_before(settings.as_of_unix, settings.stale_days),
        candidate_min_size: None,
    };

    let survey = survey::run(&root, &options);
    let document = report::usage(&root_text, &settings, &survey);
    finish(given, policy::annotate(document, &rules, None))
}

fn find_duplicates(given: &Given) -> Answer {
    let (root, root_text) = match accepted_root(given) {
        Ok(accepted) => accepted,
        Err(refusal) => return refusal,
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
        max_seconds: given.max_seconds(),
    };
    let workers = given.workers();
    // Only the files worth comparing are kept; no lists and no folder totals.
    let options = survey::Options {
        max_entries: settings.max_entries,
        workers,
        deadline: given.deadline(),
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
            deadline: given.deadline(),
        },
    );
    finish(
        given,
        report::duplicates(&root_text, &settings, &survey, &found),
    )
}

fn compare_reports(given: &Given) -> Answer {
    let top = given.value(&TOP_TARGETS, DEFAULT_TOP_ROWS);
    match diff::compare(
        Path::new(&given.places[0]),
        Path::new(&given.places[1]),
        top,
    ) {
        Ok(document) => Answer::report(document),
        Err(reason) => Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: the reports cannot be compared: {reason}"),
        ),
    }
}

fn log_file(given: Option<&OsString>) -> Result<PathBuf, Answer> {
    match given {
        Some(file) => path::absolute(file).map_err(|_| {
            Answer::failure(
                EXIT_USAGE,
                "error: --log needs a usable file name".to_string(),
            )
        }),
        None => removal::default_log().ok_or_else(|| {
            Answer::failure(
                EXIT_USAGE,
                "error: LOCALAPPDATA is not set; name a log with --log".to_string(),
            )
        }),
    }
}

fn apply(arguments: &ApplyArguments) -> Answer {
    let refused = |reason: &str| {
        Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: nothing was moved: {reason}"),
        )
    };
    let plan = match removal::read_plan(Path::new(&arguments.plan_file)) {
        Ok(plan) => plan,
        Err(reason) => return refused(reason),
    };
    if !plan.id.starts_with(&arguments.plan_id) {
        return refused(
            "--plan-id does not match the plan file; the person approved a different plan",
        );
    }
    let destination = match &arguments.holding {
        None => removal::Destination::RecycleBin,
        Some(folder) => match scope::resolve_root(folder) {
            Ok(folder) => removal::Destination::Holding(folder),
            Err(refusal) => {
                return refused(&format!(
                    "the holding folder was refused: {}",
                    refusal.reason()
                ));
            }
        },
    };
    let log = match log_file(arguments.log.as_ref()) {
        Ok(log) => log,
        Err(answer) => return answer,
    };
    let within: Vec<PathBuf> = arguments
        .within
        .iter()
        .filter_map(|folder| path::absolute(folder).ok())
        .map(|folder| folder.components().collect())
        .collect();
    if within.len() != arguments.within.len() {
        return refused("a folder given with --within cannot be used");
    }
    let request = removal::Request {
        plan: &plan,
        numbers: &arguments.numbers,
        confirm: arguments.confirm,
        destination,
        log,
        within: &within,
    };
    match removal::apply(&request) {
        Ok(document) => Answer::report(document),
        Err(reason) => refused(reason),
    }
}

fn restore(arguments: &RestoreArguments) -> Answer {
    let log = match log_file(arguments.log.as_ref()) {
        Ok(log) => log,
        Err(answer) => return answer,
    };
    match removal::restore(&log, arguments.entry, arguments.confirm) {
        Ok(document) => Answer::report(document),
        Err(reason) => Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: nothing was restored: {reason}"),
        ),
    }
}

/// The history folder: the one given, or the default one.
fn history_folder(given: Option<&OsString>) -> Result<PathBuf, Answer> {
    match given {
        Some(folder) => path::absolute(folder)
            .ok()
            .filter(|folder| {
                // Characters that no Windows file name may contain.
                folder.to_str().is_some_and(|text| {
                    !text
                        .chars()
                        .any(|character| character.is_control() || "\"<>|?*".contains(character))
                        && !text.get(2..).unwrap_or_default().contains(':')
                })
            })
            .map(|folder| folder.components().collect())
            .ok_or_else(|| {
                Answer::failure(
                    EXIT_USAGE,
                    "error: --history needs a usable folder name".to_string(),
                )
            }),
        None => history::default_folder().ok_or_else(|| {
            Answer::failure(
                EXIT_USAGE,
                "error: LOCALAPPDATA is not set; name a folder with --history".to_string(),
            )
        }),
    }
}

/// Usage reports in a snapshot list this many rows, with folder totals
/// this many levels deep, so that trend can see which folders grew.
const SNAPSHOT_TOP: &str = "100";
const SNAPSHOT_FOLDER_DEPTH: &str = "2";

fn snapshot(arguments: &SnapshotArguments, started: Instant) -> Answer {
    let history = match history_folder(arguments.history.as_ref()) {
        Ok(folder) => folder,
        Err(answer) => return answer,
    };
    let failed_to_write = |reason: &str| {
        Answer::failure(
            EXIT_OUTPUT_FAILED,
            format!("error: the snapshot could not be written: {reason}"),
        )
    };
    if fs::create_dir_all(&history).is_err() {
        return failed_to_write("the history folder could not be created");
    }
    let as_of = arguments.as_of.unwrap_or_else(now_unix);
    let volumes = volume::list();
    let mut written = Vec::new();
    let document = history::volumes_document(as_of, &volumes);
    match history::write_new(&history, "volumes", as_of, &document) {
        Ok(file) => written.push(history::Written {
            kind: "volumes",
            root: None,
            file,
            status: "complete".to_string(),
        }),
        Err(reason) => return failed_to_write(reason),
    }

    let mut failed = Vec::new();
    for folder in &arguments.folders {
        let mut words: Vec<OsString> = [
            "usage",
            "--json",
            "--top",
            SNAPSHOT_TOP,
            "--folder-depth",
            SNAPSHOT_FOLDER_DEPTH,
        ]
        .iter()
        .map(OsString::from)
        .collect();
        words.push(OsString::from("--as-of"));
        words.push(OsString::from(as_of.to_string()));
        if let Some(limit) = arguments.max_seconds {
            let left = limit.saturating_sub(started.elapsed().as_secs());
            words.push(OsString::from("--max-seconds"));
            words.push(OsString::from(left.to_string()));
        }
        words.push(OsString::from("--"));
        words.push(folder.clone());
        let answer = execute(&words);
        let folder_text = folder.to_string_lossy().into_owned();
        if answer.status != EXIT_OK {
            let reason = answer
                .stderr
                .lines()
                .next()
                .unwrap_or("the folder could not be measured")
                .trim_start_matches("error: ")
                .to_string();
            failed.push((folder_text, reason));
            continue;
        }
        let root = history::usage_root(&answer.stdout).unwrap_or(folder_text);
        let stem = format!("usage-{}", history::slug(&root));
        match history::write_new(&history, &stem, as_of, &answer.stdout) {
            Ok(file) => written.push(history::Written {
                kind: "usage",
                status: history::report_status(&answer.stdout),
                root: Some(root),
                file,
            }),
            Err(reason) => return failed_to_write(reason),
        }
    }
    Answer::report(history::snapshot_report(
        &history, as_of, &volumes, &written, &failed,
    ))
}

fn trend(arguments: &TrendArguments) -> Answer {
    let history = match history_folder(arguments.history.as_ref()) {
        Ok(folder) => folder,
        Err(answer) => return answer,
    };
    match history::trend(&history, arguments.days, arguments.top) {
        Ok(document) => Answer::report(document),
        Err(reason) => Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: the trend could not be read: {reason}"),
        ),
    }
}

fn schedule(arguments: &ScheduleArguments) -> Answer {
    let refused = |reason: &str| {
        Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: the task was not changed: {reason}"),
        )
    };
    let mut folders = Vec::new();
    for folder in &arguments.folders {
        match scope::resolve_root(folder) {
            Ok(root) => folders.push(root.to_string_lossy().into_owned()),
            Err(refusal) => {
                return refused(&format!("a folder was refused: {}", refusal.reason()));
            }
        }
    }
    let history = match &arguments.history {
        Some(_) => match history_folder(arguments.history.as_ref()) {
            Ok(folder) => Some(folder),
            Err(answer) => return answer,
        },
        None => None,
    };
    let Ok(executable) = std::env::current_exe() else {
        return refused("the path of this program is not known");
    };
    let request = history::Schedule {
        name: arguments.name.clone(),
        every: arguments.every,
        day: arguments.day.clone(),
        at: arguments.at.clone(),
        folders,
        history,
        remove: arguments.remove,
        confirm: arguments.confirm,
        executable,
    };
    match history::schedule(&request) {
        Ok(document) => Answer::report(document),
        Err(reason) => refused(&reason),
    }
}

fn run_guard(arguments: &GuardArguments) -> Answer {
    let refused = |reason: &str| match arguments.hook {
        Some(_) => Answer::failure(EXIT_OUTPUT_FAILED, format!("cleandrive guard: {reason}")),
        None => Answer::failure(EXIT_USAGE, format!("error: {reason}")),
    };
    let mut letters: Vec<u8> = Vec::new();
    if arguments.drives.is_empty() {
        let current = std::env::current_dir().ok().map(OsString::from);
        match current.as_ref().and_then(drive_letter) {
            Some(letter) => letters.push(letter),
            None => {
                return refused(
                    "the current folder is not on a lettered drive; name one with --drive",
                );
            }
        }
    }
    for drive in &arguments.drives {
        match drive_letter(drive) {
            Some(letter) if !letters.contains(&letter) => letters.push(letter),
            Some(_) => {}
            None => {
                return refused(
                    "--drive needs a drive letter such as C, or a path on a lettered drive",
                );
            }
        }
    }
    let history = match &arguments.history {
        Some(_) => match history_folder(arguments.history.as_ref()) {
            Ok(folder) => Some(folder),
            Err(_) => return refused("--history needs a usable folder name"),
        },
        None => history::default_folder(),
    };
    let as_of = now_unix();
    let volumes = volume::list();
    let checked = guard::check(
        &letters,
        &volumes,
        arguments.rule,
        history.as_deref(),
        as_of,
    );
    let low = checked.iter().any(|drive| !drive.ok);
    match arguments.hook {
        None => {
            let document = guard::report(&checked, arguments.rule, as_of, history.as_deref());
            Answer {
                status: if low { EXIT_LOW_SPACE } else { EXIT_OK },
                stdout: document,
                stderr: String::new(),
            }
        }
        Some(HookMode::Warn) => {
            let line = guard::message(&checked).or_else(|| guard::warning(&checked));
            Answer::report(line.map(|line| line + "\n").unwrap_or_default())
        }
        Some(HookMode::Block) => match guard::message(&checked) {
            Some(line) => Answer::failure(EXIT_HOOK_BLOCK, line),
            None => Answer::report(String::new()),
        },
    }
}

fn show_policy(arguments: &PolicyArguments, started: Instant) -> Answer {
    let folder = match &arguments.folder {
        Some(folder) => match scope::resolve_root(folder) {
            Ok(folder) => folder,
            Err(refusal) => {
                return Answer::failure(
                    EXIT_FOLDER_REFUSED,
                    format!("error: folder refused: {}", refusal.reason()),
                );
            }
        },
        None => match std::env::current_dir() {
            Ok(folder) => folder,
            Err(_) => {
                return Answer::failure(
                    EXIT_USAGE,
                    "error: the current folder is not known; name one".to_string(),
                );
            }
        },
    };
    let rules = match policy::settings(Some(&folder)) {
        Ok(rules) => rules,
        Err(reason) => {
            return Answer {
                status: EXIT_FOLDER_REFUSED,
                stdout: policy::invalid_report(&folder, &reason),
                stderr: String::new(),
            };
        }
    };
    let deadline = arguments
        .max_seconds
        .map_or_else(Deadline::none, |seconds| Deadline::after(started, seconds));
    let checks: Vec<policy::BudgetCheck> = rules
        .budgets
        .iter()
        .map(|budget| {
            if !arguments.check_budgets {
                return None;
            }
            Some(match scope::resolve_root(budget.folder.as_os_str()) {
                Err(refusal) => Err(refusal.reason().to_string()),
                Ok(root) => {
                    let options = survey::Options {
                        max_entries: DEFAULT_MAX_ENTRIES,
                        workers: default_workers(),
                        deadline,
                        folder_depth: 0,
                        top: 0,
                        stale_before: 0,
                        candidate_min_size: None,
                    };
                    let measured = survey::run(&root, &options);
                    let tally = &measured.tally;
                    Ok(policy::Measured {
                        bytes: measured.folders[0].bytes,
                        complete: tally.access_denied + tally.disappeared + tally.other_errors == 0
                            && tally.unvisited_directories == 0
                            && !measured.entry_limit_reached
                            && !measured.time_limit_reached,
                    })
                }
            })
        })
        .collect();
    let over = checks.iter().zip(&rules.budgets).any(
        |(check, budget)| matches!(check, Some(Ok(measured)) if measured.bytes > budget.bytes),
    );
    Answer {
        status: if over { EXIT_LOW_SPACE } else { EXIT_OK },
        stdout: policy::report(
            &folder,
            &rules,
            &checks,
            (DEFAULT_INACTIVE_DAYS, DEFAULT_STALE_DAYS),
        ),
        stderr: String::new(),
    }
}

fn run_compress(arguments: &CompressArguments, started: Instant) -> Answer {
    let refused = |reason: &str| {
        Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: nothing was compressed: {reason}"),
        )
    };
    let root = match scope::resolve_root(&arguments.folder) {
        Ok(root) => root,
        Err(refusal) => return refused(&format!("folder refused: {}", refusal.reason())),
    };
    let root_text = root.to_string_lossy().into_owned();
    let rules = match policy_for(&root) {
        Ok(rules) => rules,
        Err(answer) => return answer,
    };
    let log = match &arguments.log {
        Some(file) => match path::absolute(file) {
            Ok(file) => file,
            Err(_) => return refused("--log needs a usable file name"),
        },
        None => match compress::default_log() {
            Some(file) => file,
            None => return refused("LOCALAPPDATA is not set; name a log with --log"),
        },
    };
    let letter = root_text.as_bytes()[0].to_ascii_uppercase();
    let volume = volume::list()
        .into_iter()
        .find(|volume| volume.letter == letter);
    let request = compress::Request {
        root,
        root_text,
        mode: arguments.mode,
        confirm: arguments.confirm,
        algorithm: arguments.algorithm,
        min_size: arguments.min_size_kb.saturating_mul(1024),
        sample_bytes: arguments.sample_mb.saturating_mul(1024 * 1024),
        max_entries: arguments.max_entries,
        workers: arguments.workers.unwrap_or_else(default_workers),
        deadline: arguments
            .max_seconds
            .map_or_else(Deadline::none, |seconds| Deadline::after(started, seconds)),
        max_seconds: arguments.max_seconds,
        log,
        as_of_unix: now_unix(),
        ignore: rules.ignore.clone(),
        file_system: volume
            .as_ref()
            .and_then(|volume| volume.file_system.clone()),
        available: volume
            .as_ref()
            .and_then(|volume| volume.space)
            .map(|space| space.available_bytes),
    };
    match compress::run(&request) {
        Ok(document) => Answer::report(document),
        Err(reason) => refused(&reason),
    }
}

fn run_setup(arguments: &SetupArguments) -> Answer {
    let refused = |reason: &str| {
        Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: nothing was set up: {reason}"),
        )
    };
    let Some(home) = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
    else {
        return refused("USERPROFILE is not set");
    };
    let project = match &arguments.project {
        Some(folder) => match scope::resolve_root(folder) {
            Ok(folder) => Some(folder),
            Err(refusal) => {
                return refused(&format!("the project was refused: {}", refusal.reason()));
            }
        },
        None => None,
    };
    let mut allow = Vec::new();
    for folder in &arguments.allow {
        match path::absolute(folder) {
            Ok(folder) if folder.is_dir() => {
                let folder: PathBuf = folder.components().collect();
                allow.push(folder.to_string_lossy().into_owned());
            }
            _ => return refused("a folder given with --allow does not exist"),
        }
    }
    let Ok(executable) = std::env::current_exe() else {
        return refused("the path of this program is not known");
    };
    let environment_folder = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|folder| folder.is_absolute())
    };
    let options = setup::Options {
        agents: arguments.agents.clone(),
        project,
        allow,
        allow_removal: arguments.allow_removal,
        mcp: arguments.mcp,
        skill: arguments.skill,
        hooks: arguments.hooks,
        min_free_gb: arguments.min_free_gb,
        remove: arguments.remove,
        confirm: arguments.confirm,
        executable,
        codex_home: environment_folder("CODEX_HOME").unwrap_or_else(|| home.join(".codex")),
        config_home: environment_folder("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")),
        home,
        as_of_unix: now_unix(),
    };
    Answer::report(setup::run(&options))
}

fn run_archive(arguments: &ArchiveArguments, started: Instant) -> Answer {
    let refused = |reason: &str| {
        Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: nothing was archived: {reason}"),
        )
    };
    let project = match scope::resolve_root(&arguments.project) {
        Ok(project) => project,
        Err(refusal) => return refused(&format!("the project was refused: {}", refusal.reason())),
    };
    let to = match &arguments.to {
        Some(folder) => match scope::resolve_root(folder) {
            Ok(folder) => folder,
            Err(refusal) => {
                return refused(&format!(
                    "the --to folder was refused: {}",
                    refusal.reason()
                ));
            }
        },
        None => match project.parent() {
            Some(parent) => parent.to_path_buf(),
            None => return refused("a drive root cannot be archived"),
        },
    };
    let log = match log_file(arguments.log.as_ref()) {
        Ok(log) => log,
        Err(answer) => return answer,
    };
    let letter = to.to_string_lossy().as_bytes()[0].to_ascii_uppercase();
    let available = volume::list()
        .into_iter()
        .find(|volume| volume.letter == letter)
        .and_then(|volume| volume.space)
        .map(|space| space.available_bytes);
    let request = archive::Request {
        project_text: project.to_string_lossy().into_owned(),
        project,
        to,
        include_leftovers: arguments.include_leftovers,
        confirm: arguments.confirm,
        move_original: arguments.move_original,
        log,
        as_of_unix: now_unix(),
        deadline: arguments
            .max_seconds
            .map_or_else(Deadline::none, |seconds| Deadline::after(started, seconds)),
        max_seconds: arguments.max_seconds,
        workers: arguments.workers.unwrap_or_else(default_workers),
        available,
    };
    match archive::run(&request) {
        Ok(document) => Answer::report(document),
        Err(reason) => refused(&reason),
    }
}

fn run_explain(path: &OsString, max_seconds: Option<u64>, started: Instant) -> Answer {
    let refused = |reason: &str| {
        Answer::failure(
            EXIT_FOLDER_REFUSED,
            format!("error: the path cannot be explained: {reason}"),
        )
    };
    let Ok(absolute) = path::absolute(path) else {
        return refused("the path cannot be used");
    };
    let absolute: PathBuf = absolute.components().collect();
    let local = absolute
        .to_str()
        .and_then(|text| text.as_bytes().first().copied())
        .filter(u8::is_ascii_alphabetic)
        .and_then(|letter| volume::drive_kind(letter.to_ascii_uppercase()))
        .is_some_and(volume::DriveKind::is_local);
    if !local
        || absolute
            .to_str()
            .is_none_or(|text| text.get(1..2) != Some(":"))
    {
        return refused("only a path on a lettered local drive is explained");
    }
    let request = explain::Request {
        path: absolute,
        as_of_unix: now_unix(),
        deadline: Deadline::after(started, max_seconds.unwrap_or(60)),
        workers: default_workers(),
    };
    match explain::run(&request) {
        Ok(document) => Answer::report(document),
        Err(reason) => refused(&reason),
    }
}

/// The answer for a finished report, after saving it when `--save` asked.
fn finish(given: &Given, document: String) -> Answer {
    if let Some(file) = &given.save
        && let Err(reason) = save(file, &document)
    {
        return Answer::failure(
            EXIT_OUTPUT_FAILED,
            format!("error: the report could not be saved: {reason}"),
        );
    }
    Answer::report(document)
}

/// Writes a report to a new file. An existing file is never replaced.
fn save(file: &OsString, document: &str) -> Result<(), &'static str> {
    let path = path::absolute(file).map_err(|_| "the file name cannot be used")?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|_| "its folder could not be created")?;
    }
    let mut created = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|error| match error.kind() {
            ErrorKind::AlreadyExists => {
                "a file with that name exists, and a saved report is never overwritten"
            }
            _ => "the file could not be created",
        })?;
    created
        .write_all(document.as_bytes())
        .and_then(|()| created.flush())
        .map_err(|_| "the file could not be written completely")
}

fn write_stdout(bytes: &[u8]) -> Result<(), ()> {
    let mut stdout = io::stdout().lock();
    match stdout.write_all(bytes).and_then(|()| stdout.flush()) {
        Ok(()) => Ok(()),
        // The reader closed the pipe on purpose, for example `| head`.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        Err(_) => {
            diagnose("error: the report could not be written to stdout");
            Err(())
        }
    }
}

fn diagnose(message: &str) {
    // A failed diagnostic cannot be reported anywhere else; the exit status
    // still tells the caller what happened.
    let _ = writeln!(io::stderr().lock(), "{message}");
}
