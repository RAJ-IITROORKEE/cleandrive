//! What Git knows about a working copy, read from its `.git` folder without
//! running Git and without changing anything in it.
//!
//! For each repository or worktree: the branch, whether its last commit is
//! known to its remote, files changed or deleted since Git last recorded
//! them, files Git does not track and does not ignore, stashes, and the
//! size of the `.git` folder.
//!
//! What it reads, and the limits of each:
//! - `HEAD`, loose refs, `packed-refs`, `config` and reflogs. "Known to the
//!   remote" means the commit is the remote branch's last known value or
//!   appears in its reflog here; Git's own ahead/behind count would need
//!   the commit history, which is not read.
//! - The index (versions 2 to 4). A file counts as changed when its size
//!   differs, or its write time differs and its content no longer hashes
//!   to the recorded blob (with line endings converted back when that is
//!   what makes it match).
//! - `.gitignore` files and `.git/info/exclude`, with the common pattern
//!   forms. A global excludes file and `.gitattributes` are not read.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::budget::Deadline;
use crate::entry::{self, EntryKind};
use crate::gitobject;
use crate::sha1::{self, Sha1};

/// An index larger than this is not read.
const MAX_INDEX_BYTES: u64 = 512 * 1024 * 1024;
/// A file larger than this is not hashed; it counts as changed when its
/// write time differs.
const MAX_HASHED_BYTES: u64 = 64 * 1024 * 1024;
/// Entries of the working tree looked at per repository.
const MAX_TREE_ENTRIES: u64 = 2_000_000;
const SECONDS_PER_DAY: u64 = 86_400;
const WINDOWS_EPOCH_OFFSET_SECONDS: u64 = 11_644_473_600;

#[derive(Default)]
pub struct State {
    pub path: PathBuf,
    /// The folder holding Git's data for this working copy.
    git_dir: PathBuf,
    /// Shared data: the same as `git_dir`, except for a worktree.
    common_dir: PathBuf,
    pub is_worktree: bool,
    /// For a worktree, the working copy of its main repository.
    pub main_repository: Option<PathBuf>,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub upstream: Option<String>,
    /// `same`, `known` (an earlier value of the remote branch), `not-known`,
    /// `no-upstream`, `no-remote` or `unknown`.
    pub remote_state: &'static str,
    pub changed_files: u64,
    pub deleted_files: u64,
    /// Changes between the last commit and the index: added, changed or
    /// removed files that are staged but not committed. `None` when the
    /// last commit could not be read.
    pub staged_files: Option<u64>,
    pub untracked_files: u64,
    pub untracked_bytes: u64,
    pub stashes: u64,
    pub git_bytes: u64,
    pub tracked_files: u64,
    /// Seconds since 1970 of the last change of HEAD, from its reflog.
    pub last_head_change: Option<u64>,
    /// Worktrees the repository lists, and whether each still exists.
    pub worktrees: Vec<(PathBuf, bool)>,
    /// False when part of the working copy or of `.git` could not be read.
    pub complete: bool,
    pub problem: Option<&'static str>,
}

impl State {
    /// One word for what a person most needs to know.
    pub fn summary(&self) -> &'static str {
        if self.problem.is_some() {
            "unknown"
        } else if self.changed_files
            + self.deleted_files
            + self.untracked_files
            + self.staged_files.unwrap_or(0)
            > 0
        {
            "uncommitted-work"
        } else if self.stashes > 0 {
            "stashed-work"
        } else if self.staged_files.is_none() {
            "unknown"
        } else {
            match self.remote_state {
                "no-remote" => "local-only",
                "not-known" | "no-upstream" => "unpushed",
                "unknown" => "unknown",
                _ => "clean-and-pushed",
            }
        }
    }

    pub fn idle_days(&self, as_of_unix: u64) -> Option<u64> {
        self.last_head_change
            .map(|changed| as_of_unix.saturating_sub(changed) / SECONDS_PER_DAY)
    }
}

/// Whether a folder is a working copy: it holds a `.git` folder or a
/// `.git` file that points elsewhere.
pub fn is_working_copy(folder: &Path) -> bool {
    fs::symlink_metadata(folder.join(".git")).is_ok_and(|metadata| {
        let kind = entry::classify(&metadata);
        kind == EntryKind::Directory || kind == EntryKind::OsDirectory || kind == EntryKind::File
    })
}

/// Reads what Git knows about the working copy at `path`.
pub fn inspect(path: &Path, deadline: Deadline) -> State {
    let mut state = State {
        path: path.to_path_buf(),
        remote_state: "unknown",
        complete: true,
        ..State::default()
    };
    if let Err(problem) = locate(&mut state) {
        state.problem = Some(problem);
        state.complete = false;
        return state;
    }

    let head = read_text(&state.git_dir.join("HEAD")).unwrap_or_default();
    let head = head.trim();
    let commit = if let Some(reference) = head.strip_prefix("ref: ") {
        state.branch = reference.strip_prefix("refs/heads/").map(str::to_owned);
        resolve(&state.common_dir, reference).or_else(|| resolve(&state.git_dir, reference))
    } else if is_sha(head) {
        Some(head.to_string())
    } else {
        None
    };
    state.head.clone_from(&commit);
    state.remote_state = remote_state(&mut state, commit.as_deref());
    state.stashes = read_text(&state.common_dir.join("logs").join("refs").join("stash"))
        .map_or(0, |log| {
            log.lines().filter(|line| !line.trim().is_empty()).count() as u64
        });
    state.last_head_change = read_text(&state.git_dir.join("logs").join("HEAD"))
        .and_then(|log| log.lines().rev().find_map(reflog_time));
    if !state.is_worktree {
        state.worktrees = listed_worktrees(&state.common_dir);
        let (bytes, complete) = folder_size(&state.git_dir);
        state.git_bytes = bytes;
        state.complete &= complete;
    }

    match read_index(&state.git_dir.join("index")) {
        Ok((entries, index_written)) => {
            state.staged_files = staged(&state.common_dir, commit.as_deref(), &entries);
            if state.staged_files.is_none() {
                state.complete = false;
            }
            compare_tree(&mut state, &entries, index_written, deadline);
        }
        Err(problem) => {
            state.problem = Some(problem);
            state.complete = false;
        }
    }
    state
}

/// Finds the `.git` folder of a working copy, following a `.git` file.
fn locate(state: &mut State) -> Result<(), &'static str> {
    let dot_git = state.path.join(".git");
    let metadata = fs::symlink_metadata(&dot_git).map_err(|_| "no .git was found")?;
    match entry::classify(&metadata) {
        EntryKind::Directory | EntryKind::OsDirectory => {
            state.git_dir.clone_from(&dot_git);
            state.common_dir = dot_git;
        }
        EntryKind::File => {
            let pointer = read_text(&dot_git).ok_or("the .git file could not be read")?;
            let target = pointer
                .trim()
                .strip_prefix("gitdir:")
                .map(str::trim)
                .ok_or("the .git file does not point to a Git folder")?;
            let target = PathBuf::from(target.replace('/', "\\"));
            let git_dir = if target.is_absolute() {
                target
            } else {
                state.path.join(target)
            };
            let common = read_text(&git_dir.join("commondir"))
                .map(|common| git_dir.join(common.trim().replace('/', "\\")))
                .unwrap_or_else(|| git_dir.clone());
            state.is_worktree = git_dir.join("commondir").is_file();
            let common = lexical(&common);
            if state.is_worktree {
                state.main_repository = common.parent().map(Path::to_path_buf);
            }
            state.git_dir = lexical(&git_dir);
            state.common_dir = common;
        }
        _ => return Err("the .git entry is a link or not stored on this disk"),
    }
    if !state.git_dir.join("HEAD").is_file() {
        return Err("the .git folder holds no repository");
    }
    Ok(())
}

/// A path with `.` and `..` resolved by its text alone.
fn lexical(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                result.pop();
            }
            std::path::Component::CurDir => {}
            other => result.push(other),
        }
    }
    result
}

/// Whether Git converts line endings for this repository: `core.autocrlf`
/// from the repository's config, else the user's, else the system's.
fn converts_line_endings(common: &Path) -> bool {
    let mut files = vec![common.join("config")];
    if let Some(home) = std::env::var_os("USERPROFILE") {
        files.push(PathBuf::from(home).join(".gitconfig"));
    }
    for base in ["ProgramFiles", "ProgramW6432"] {
        if let Some(folder) = std::env::var_os(base) {
            files.push(
                PathBuf::from(folder)
                    .join("Git")
                    .join("etc")
                    .join("gitconfig"),
            );
        }
    }
    for file in files {
        let Some(text) = read_text(&file) else {
            continue;
        };
        let mut in_core = false;
        let mut value = None;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_core = line.eq_ignore_ascii_case("[core]");
                continue;
            }
            if let (true, Some((key, found))) = (in_core, line.split_once('='))
                && key.trim().eq_ignore_ascii_case("autocrlf")
            {
                value = Some(found.trim().to_ascii_lowercase());
            }
        }
        if let Some(value) = value {
            return value == "true" || value == "input";
        }
    }
    false
}

fn remote_state(state: &mut State, commit: Option<&str>) -> &'static str {
    let config = read_text(&state.common_dir.join("config")).unwrap_or_default();
    if !config
        .lines()
        .any(|line| line.trim_start().starts_with("[remote "))
    {
        return "no-remote";
    }
    let (Some(branch), Some(commit)) = (state.branch.clone(), commit) else {
        return "unknown";
    };
    let section = format!("[branch \"{branch}\"]");
    let mut inside = false;
    let (mut remote, mut merge) = (None, None);
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == section;
            continue;
        }
        if !inside {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "remote" => remote = Some(value.trim().to_string()),
                "merge" => merge = Some(value.trim().to_string()),
                _ => {}
            }
        }
    }
    let (Some(remote), Some(merge)) = (remote, merge) else {
        return "no-upstream";
    };
    let Some(remote_branch) = merge.strip_prefix("refs/heads/") else {
        return "unknown";
    };
    state.upstream = Some(format!("{remote}/{remote_branch}"));
    let reference = format!("refs/remotes/{remote}/{remote_branch}");
    let Some(remote_commit) = resolve(&state.common_dir, &reference) else {
        return "not-known";
    };
    if remote_commit == commit {
        return "same";
    }
    let log_path = reference
        .split('/')
        .fold(state.common_dir.join("logs"), |path, part| path.join(part));
    let seen = read_text(&log_path).is_some_and(|log| {
        log.lines()
            .any(|line| line.split(' ').take(2).any(|sha| sha == commit))
    });
    if seen { "known" } else { "not-known" }
}

/// The commit a reference points to, from a loose file or `packed-refs`.
fn resolve(git_dir: &Path, reference: &str) -> Option<String> {
    let loose = reference
        .split('/')
        .fold(git_dir.to_path_buf(), |path, part| path.join(part));
    if let Some(text) = read_text(&loose) {
        let text = text.trim();
        if let Some(next) = text.strip_prefix("ref: ") {
            return resolve(git_dir, next);
        }
        return is_sha(text).then(|| text.to_string());
    }
    let packed = read_text(&git_dir.join("packed-refs"))?;
    packed.lines().find_map(|line| {
        let (sha, name) = line.split_once(' ')?;
        (name.trim() == reference && is_sha(sha)).then(|| sha.to_string())
    })
}

fn is_sha(text: &str) -> bool {
    (text.len() == 40 || text.len() == 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The time of a reflog line: `<old> <new> <name> <email> <seconds> <zone>\t<message>`.
fn reflog_time(line: &str) -> Option<u64> {
    let before_message = line.split('\t').next()?;
    let mut words = before_message.rsplit(' ');
    let _zone = words.next()?;
    words.next()?.parse().ok()
}

fn listed_worktrees(common: &Path) -> Vec<(PathBuf, bool)> {
    let Ok(reader) = fs::read_dir(common.join("worktrees")) else {
        return Vec::new();
    };
    let mut found: Vec<(PathBuf, bool)> = reader
        .flatten()
        .filter_map(|entry| {
            let pointer = read_text(&entry.path().join("gitdir"))?;
            let dot_git = PathBuf::from(pointer.trim().replace('/', "\\"));
            let folder = dot_git.parent()?.to_path_buf();
            let exists = dot_git.is_file();
            Some((folder, exists))
        })
        .collect();
    found.sort();
    found
}

struct IndexEntry {
    path: String,
    size: u32,
    mtime_seconds: u32,
    mtime_nanos: u32,
    sha: [u8; 20],
    /// 0 normally; 1 to 3 for the sides of a merge conflict.
    stage: u16,
    /// Submodules, and entries marked assume-unchanged or skip-worktree,
    /// are not compared.
    compare: bool,
}

/// The entries of the index, and the second its file was last written.
fn read_index(path: &Path) -> Result<(Vec<IndexEntry>, u64), &'static str> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        // A repository with no commit and nothing staged has no index.
        Err(_) => return Ok((Vec::new(), 0)),
    };
    let written =
        (metadata.last_write_time() / 10_000_000).saturating_sub(WINDOWS_EPOCH_OFFSET_SECONDS);
    if metadata.len() > MAX_INDEX_BYTES {
        return Err("the Git index is too large to read");
    }
    let bytes = fs::read(path).map_err(|_| "the Git index could not be read")?;
    parse_index(&bytes)
        .map(|entries| (entries, written))
        .ok_or("the Git index is in a form this version cannot read")
}

/// How many files differ between the last commit and the index.
fn staged(common: &Path, commit: Option<&str>, entries: &[IndexEntry]) -> Option<u64> {
    let committed = match commit {
        Some(commit) if commit.len() == 40 => {
            gitobject::commit_files(&mut gitobject::Store::open(common), commit)?
        }
        // A repository with no commit yet: everything in the index is new.
        None => std::collections::HashMap::new(),
        // A repository that names objects with SHA-256 is not read.
        Some(_) => return None,
    };
    let mut count = 0_u64;
    let mut in_index: HashSet<&str> = HashSet::with_capacity(entries.len());
    for entry in entries {
        if !in_index.insert(entry.path.as_str()) {
            continue;
        }
        if entry.stage != 0 {
            count += 1;
            continue;
        }
        match committed.get(&entry.path) {
            Some(id) if *id == entry.sha => {}
            _ => count += 1,
        }
    }
    count += committed
        .keys()
        .filter(|path| !in_index.contains(path.as_str()))
        .count() as u64;
    Some(count)
}

fn parse_index(bytes: &[u8]) -> Option<Vec<IndexEntry>> {
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    if bytes.get(0..4)? != b"DIRC" {
        return None;
    }
    let version = word(4)?;
    if !(2..=4).contains(&version) {
        return None;
    }
    let count = word(8)? as usize;
    let mut entries = Vec::with_capacity(count.min(1_000_000));
    let mut at = 12;
    let mut previous = String::new();
    for _ in 0..count {
        let start = at;
        let mtime_seconds = word(at + 8)?;
        let mtime_nanos = word(at + 12)?;
        let mode = word(at + 24)?;
        let size = word(at + 36)?;
        let sha: [u8; 20] = bytes.get(at + 40..at + 60)?.try_into().ok()?;
        let flags = u16::from_be_bytes(bytes.get(at + 60..at + 62)?.try_into().ok()?);
        at += 62;
        let mut skip = flags & 0x8000 != 0;
        if version >= 3 && flags & 0x4000 != 0 {
            let extended = u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?);
            skip |= extended & 0x4000 != 0;
            at += 2;
        }
        let path = if version == 4 {
            // How much of the previous path to drop, as a Git offset varint.
            let mut byte = *bytes.get(at)?;
            at += 1;
            let mut strip = u64::from(byte & 0x7f);
            while byte & 0x80 != 0 {
                byte = *bytes.get(at)?;
                at += 1;
                strip = ((strip + 1) << 7) | u64::from(byte & 0x7f);
            }
            let end = at + bytes.get(at..)?.iter().position(|byte| *byte == 0)?;
            let suffix = std::str::from_utf8(&bytes[at..end]).ok()?;
            at = end + 1;
            let keep = previous.len().checked_sub(usize::try_from(strip).ok()?)?;
            format!("{}{suffix}", previous.get(..keep)?)
        } else {
            let end = at + bytes.get(at..)?.iter().position(|byte| *byte == 0)?;
            let name = std::str::from_utf8(&bytes[at..end]).ok()?.to_string();
            // Entries are padded with NULs to a multiple of eight bytes.
            let length = end - start + 1;
            at = start + length.div_ceil(8) * 8;
            name
        };
        previous.clone_from(&path);
        let is_submodule = mode & 0o170000 == 0o160000;
        entries.push(IndexEntry {
            path,
            size,
            mtime_seconds,
            mtime_nanos,
            sha,
            stage: (flags >> 12) & 3,
            compare: !skip && !is_submodule,
        });
    }
    Some(entries)
}

/// Compares the index with the working tree, and looks for files that are
/// neither tracked nor ignored.
fn compare_tree(state: &mut State, entries: &[IndexEntry], index_written: u64, deadline: Deadline) {
    state.tracked_files = entries.len() as u64;
    let converts = converts_line_endings(&state.common_dir);
    let mut tracked: HashSet<String> = HashSet::with_capacity(entries.len());
    for entry in entries {
        tracked.insert(entry.path.to_lowercase());
        if !entry.compare || entry.stage != 0 {
            continue;
        }
        if deadline.passed() {
            state.complete = false;
            return;
        }
        let file = entry
            .path
            .split('/')
            .fold(state.path.clone(), |path, part| path.join(part));
        let Ok(metadata) = fs::symlink_metadata(&file) else {
            state.deleted_files += 1;
            continue;
        };
        let size_matches = metadata.len() as u32 == entry.size;
        let written = metadata.last_write_time();
        let seconds = (written / 10_000_000).saturating_sub(WINDOWS_EPOCH_OFFSET_SECONDS);
        let nanos = (written % 10_000_000) * 100;
        // A file written in the same second as the index, or later, may have
        // changed without its time showing it ("racily clean"); Git then
        // compares the content, and so does this.
        let racy = u64::from(entry.mtime_seconds) >= index_written;
        let time_matches = !racy
            && seconds == u64::from(entry.mtime_seconds)
            && (entry.mtime_nanos == 0 || nanos == u64::from(entry.mtime_nanos));
        // With line-ending conversion the sizes can differ while the
        // content Git sees is the same, so then only the hash decides.
        let changed = if size_matches && time_matches {
            false
        } else if !size_matches && entry.size != 0 && !converts {
            true
        } else {
            !same_blob(&file, metadata.len(), &entry.sha, converts)
        };
        if changed {
            state.changed_files += 1;
        }
    }

    // Untracked files, honouring ignore rules.
    let mut rules: Vec<Rules> = Vec::new();
    if let Some(exclude) = read_text(&state.common_dir.join("info").join("exclude")) {
        rules.push(Rules::parse(&exclude, ""));
    }
    let mut seen = 0_u64;
    walk_untracked(
        state,
        &state.path.clone(),
        "",
        &tracked,
        &mut rules,
        &mut seen,
        deadline,
    );
}

#[allow(clippy::too_many_arguments)]
fn walk_untracked(
    state: &mut State,
    folder: &Path,
    relative: &str,
    tracked: &HashSet<String>,
    rules: &mut Vec<Rules>,
    seen: &mut u64,
    deadline: Deadline,
) {
    let pushed = match read_text(&folder.join(".gitignore")) {
        Some(text) => {
            rules.push(Rules::parse(&text, relative));
            true
        }
        None => false,
    };
    match fs::read_dir(folder) {
        Ok(reader) => {
            for item in reader {
                *seen += 1;
                if *seen > MAX_TREE_ENTRIES || deadline.passed() {
                    state.complete = false;
                    break;
                }
                let Ok(entry) = item else {
                    state.complete = false;
                    continue;
                };
                let Ok(metadata) = entry.metadata() else {
                    state.complete = false;
                    continue;
                };
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if name.eq_ignore_ascii_case(".git") {
                    continue;
                }
                let path = if relative.is_empty() {
                    name.to_string()
                } else {
                    format!("{relative}/{name}")
                };
                match entry::classify_with(&metadata, || entry.path()) {
                    EntryKind::Directory | EntryKind::OsDirectory => {
                        if is_working_copy(&entry.path()) || ignored(rules, &path, true) {
                            continue;
                        }
                        walk_untracked(state, &entry.path(), &path, tracked, rules, seen, deadline);
                    }
                    EntryKind::File => {
                        if !tracked.contains(&path.to_lowercase()) && !ignored(rules, &path, false)
                        {
                            state.untracked_files += 1;
                            state.untracked_bytes =
                                state.untracked_bytes.saturating_add(metadata.len());
                        }
                    }
                    EntryKind::Link | EntryKind::NotLocal => {}
                }
            }
        }
        Err(_) => state.complete = false,
    }
    if pushed {
        rules.pop();
    }
}

/// Whether a file still holds the blob the index recorded.
fn same_blob(file: &Path, size: u64, expected: &[u8; 20], converts: bool) -> bool {
    if size > MAX_HASHED_BYTES {
        return false;
    }
    let mut content = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    let read = fs::File::open(file).and_then(|mut opened| opened.read_to_end(&mut content));
    if read.is_err() {
        return false;
    }
    if &blob_id(&content) == expected {
        return true;
    }
    // With line-ending conversion, Git stores LF where the file has CRLF.
    if converts && content.windows(2).any(|pair| pair == b"\r\n") {
        let mut converted = Vec::with_capacity(content.len());
        let mut index = 0;
        while index < content.len() {
            if content[index] == b'\r' && content.get(index + 1) == Some(&b'\n') {
                index += 1;
                continue;
            }
            converted.push(content[index]);
            index += 1;
        }
        return &blob_id(&converted) == expected;
    }
    false
}

fn blob_id(content: &[u8]) -> sha1::Digest {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", content.len()).as_bytes());
    hasher.update(content);
    hasher.finish()
}

/// The patterns of one ignore file, relative to the folder it is in.
struct Rules {
    base: String,
    patterns: Vec<Pattern>,
}

struct Pattern {
    glob: String,
    negated: bool,
    folders_only: bool,
    /// Matched against the path below `base`, not only the name.
    anchored: bool,
}

impl Rules {
    fn parse(text: &str, base: &str) -> Self {
        let patterns = text
            .lines()
            .filter_map(|line| {
                let line = line.trim_end();
                if line.is_empty() || line.starts_with('#') {
                    return None;
                }
                let (negated, line) = match line.strip_prefix('!') {
                    Some(rest) => (true, rest),
                    None => (false, line.strip_prefix('\\').unwrap_or(line)),
                };
                let (folders_only, line) = match line.strip_suffix('/') {
                    Some(rest) => (true, rest),
                    None => (false, line),
                };
                let anchored = line.contains('/');
                let glob = line.trim_start_matches('/').to_string();
                (!glob.is_empty()).then_some(Pattern {
                    glob,
                    negated,
                    folders_only,
                    anchored,
                })
            })
            .collect();
        Rules {
            base: base.to_string(),
            patterns,
        }
    }
}

/// Whether a path is ignored; the last matching pattern decides.
fn ignored(rules: &[Rules], path: &str, is_folder: bool) -> bool {
    let mut result = false;
    for rule in rules {
        let below = if rule.base.is_empty() {
            path
        } else {
            match path
                .strip_prefix(&rule.base)
                .and_then(|rest| rest.strip_prefix('/'))
            {
                Some(rest) => rest,
                None => continue,
            }
        };
        let name = below.rsplit('/').next().unwrap_or(below);
        for pattern in &rule.patterns {
            if pattern.folders_only && !is_folder {
                continue;
            }
            let subject = if pattern.anchored { below } else { name };
            if glob_matches(pattern.glob.as_bytes(), subject.as_bytes()) {
                result = !pattern.negated;
            }
        }
    }
    result
}

/// `*` matches within one path part, `**` across parts, `?` one character,
/// and `[...]` one character of a set. Letter case is ignored, as on Windows.
fn glob_matches(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.first() {
        None => text.is_empty(),
        Some(b'*') if pattern.get(1) == Some(&b'*') => {
            let rest = pattern[2..].strip_prefix(b"/").unwrap_or(&pattern[2..]);
            (0..=text.len()).any(|at| {
                (at == 0 || text[at - 1] == b'/' || rest.is_empty())
                    && glob_matches(rest, &text[at..])
            })
        }
        Some(b'*') => (0..=text.len())
            .take_while(|at| *at == 0 || text[at - 1] != b'/')
            .any(|at| glob_matches(&pattern[1..], &text[at..])),
        Some(b'?') => {
            !text.is_empty() && text[0] != b'/' && glob_matches(&pattern[1..], &text[1..])
        }
        Some(b'[') => {
            let Some(close) = pattern.iter().skip(1).position(|byte| *byte == b']') else {
                return text.first() == Some(&b'[') && glob_matches(&pattern[1..], &text[1..]);
            };
            let set = &pattern[1..=close];
            let Some(&first) = text.first() else {
                return false;
            };
            let (negated, set) = match set.first() {
                Some(b'!' | b'^') => (true, &set[1..]),
                _ => (false, set),
            };
            let lower = first.to_ascii_lowercase();
            let mut found = false;
            let mut index = 0;
            while index < set.len() {
                if index + 2 < set.len() && set[index + 1] == b'-' {
                    let (low, high) = (
                        set[index].to_ascii_lowercase(),
                        set[index + 2].to_ascii_lowercase(),
                    );
                    found |= (low..=high).contains(&lower);
                    index += 3;
                } else {
                    found |= set[index].to_ascii_lowercase() == lower;
                    index += 1;
                }
            }
            found != negated && first != b'/' && glob_matches(&pattern[close + 2..], &text[1..])
        }
        Some(&literal) => {
            text.first()
                .is_some_and(|byte| byte.eq_ignore_ascii_case(&literal))
                && glob_matches(&pattern[1..], &text[1..])
        }
    }
}

fn folder_size(folder: &Path) -> (u64, bool) {
    let mut bytes = 0_u64;
    let mut complete = true;
    let mut pending = vec![folder.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(reader) = fs::read_dir(&current) else {
            complete = false;
            continue;
        };
        for entry in reader.flatten() {
            let Ok(metadata) = entry.metadata() else {
                complete = false;
                continue;
            };
            match entry::classify_with(&metadata, || entry.path()) {
                EntryKind::File => bytes = bytes.saturating_add(metadata.len()),
                EntryKind::Directory | EntryKind::OsDirectory => pending.push(entry.path()),
                EntryKind::Link | EntryKind::NotLocal => {}
            }
        }
    }
    (bytes, complete)
}

fn read_text(path: &Path) -> Option<String> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > 64 * 1024 * 1024 {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// How many files at or below `relative` (a path inside the repository,
/// with `/`) the Git index of the repository at `root` tracks. `None` when
/// the index cannot be read.
pub fn tracked_files(root: &Path, relative: &str) -> Option<u64> {
    let dot_git = root.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
        // A worktree or submodule: `.git` is a file naming the real folder.
        let text = fs::read_to_string(&dot_git).ok()?;
        let named = text.strip_prefix("gitdir:")?.trim();
        let named = Path::new(named);
        if named.is_absolute() {
            named.to_path_buf()
        } else {
            root.join(named)
        }
    };
    let (entries, _) = read_index(&git_dir.join("index")).ok()?;
    let relative = relative.trim_matches('/');
    let prefix = format!("{relative}/");
    Some(
        entries
            .iter()
            .filter(|entry| {
                relative.is_empty() || entry.path == relative || entry.path.starts_with(&prefix)
            })
            .count() as u64,
    )
}

#[cfg(test)]
mod tests {
    use super::{Rules, glob_matches, ignored, parse_index};

    #[test]
    fn globs_follow_the_gitignore_rules() {
        assert!(glob_matches(b"*.log", b"debug.log"));
        assert!(!glob_matches(b"*.log", b"logs/debug.log"));
        assert!(glob_matches(b"**/build", b"a/b/build"));
        assert!(glob_matches(b"**/build", b"build"));
        assert!(glob_matches(b"docs/**", b"docs/a/b.md"));
        assert!(glob_matches(b"a/**/z", b"a/z"));
        assert!(glob_matches(b"a/**/z", b"a/b/c/z"));
        assert!(glob_matches(b"file?.txt", b"FILE1.txt"));
        assert!(glob_matches(b"[abc]x", b"bx"));
        assert!(!glob_matches(b"[!abc]x", b"bx"));
        assert!(glob_matches(b"[0-9].tmp", b"7.tmp"));
    }

    #[test]
    fn the_last_matching_pattern_decides_and_folders_only_patterns_need_a_folder() {
        let rules = vec![
            Rules::parse("*.log\n!keep.log\nnode_modules/\n/dist\n", ""),
            Rules::parse("secret.txt\n", "app"),
        ];
        assert!(ignored(&rules, "a.log", false));
        assert!(!ignored(&rules, "keep.log", false));
        assert!(ignored(&rules, "web/node_modules", true));
        assert!(!ignored(&rules, "web/node_modules", false));
        assert!(ignored(&rules, "dist", true));
        assert!(!ignored(&rules, "web/dist", true));
        assert!(ignored(&rules, "app/secret.txt", false));
        assert!(!ignored(&rules, "other/secret.txt", false));
    }

    #[test]
    fn reads_an_index_of_version_2() {
        let mut bytes = b"DIRC".to_vec();
        bytes.extend_from_slice(&2_u32.to_be_bytes());
        bytes.extend_from_slice(&1_u32.to_be_bytes());
        let start = bytes.len();
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&1_000_u32.to_be_bytes());
        bytes.extend_from_slice(&5_u32.to_be_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&0o100644_u32.to_be_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&42_u32.to_be_bytes());
        bytes.extend_from_slice(&[7; 20]);
        bytes.extend_from_slice(&5_u16.to_be_bytes());
        bytes.extend_from_slice(b"a/b.c\0");
        while !(bytes.len() - start).is_multiple_of(8) {
            bytes.push(0);
        }

        let entries = parse_index(&bytes).unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "a/b.c");
        assert_eq!(entries[0].size, 42);
        assert_eq!(entries[0].mtime_seconds, 1_000);
        assert!(entries[0].compare);
    }
}
