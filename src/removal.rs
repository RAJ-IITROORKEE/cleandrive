//! Moving approved folders out of the way, and putting them back.
//!
//! This is the only module that changes anything on disk besides a saved
//! report. It acts on a plan that `plan` wrote and a person approved, item
//! by item, and on nothing else:
//!
//! - The plan file must be a CleanDrive plan whose `plan_id` still matches
//!   its items, and the caller must name that id, so an edited or a
//!   different plan is refused.
//! - Only the item numbers named are touched.
//! - Without `confirm` nothing moves; the answer says what would happen.
//! - Just before each move the folder is checked again: the same folder on
//!   disk, the same size, number of files and newest write as in the plan,
//!   not protected, not a link, fully readable, and no program holding one
//!   of its files open. Anything that differs is skipped.
//! - A folder is never deleted. It is renamed into the Recycle Bin of its
//!   own volume, in the layout Windows uses so that Explorer can restore it
//!   too, or into a holding folder the person chose. A rename either
//!   happens whole or not at all, and never copies.
//! - Every move is appended to a log, which `restore` reads to put a
//!   folder back where it was.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::entry::{self, EntryKind};
use crate::json::{self, Value};
use crate::report::size_text;
use crate::sha256::{self, Sha256};
use crate::{rules, scope, system, volume};

/// A plan file is never larger than this.
const MAX_PLAN_BYTES: u64 = 64 * 1024 * 1024;
/// A log is never read past this size.
const MAX_LOG_BYTES: u64 = 256 * 1024 * 1024;
/// Folders with more files than this are not checked for programs that
/// hold them open, and so are not moved.
const MAX_CHECKED_FILES: usize = 250_000;
/// Seconds from 1601-01-01, where Windows file times start, to 1970-01-01.
const WINDOWS_EPOCH_OFFSET_SECONDS: u64 = 11_644_473_600;

/// One item of a plan file, as far as removal needs it.
#[derive(Clone)]
struct PlanItem {
    number: u64,
    path: PathBuf,
    size: u64,
    files: u64,
    newest_write: u64,
    volume_serial: u32,
    file_id: u64,
}

/// A plan file that was read and checked.
pub struct Plan {
    pub id: String,
    items: Vec<PlanItem>,
}

/// Where approved folders go.
pub enum Destination {
    /// The Recycle Bin of the folder's own volume.
    RecycleBin,
    /// A folder on the same volume, chosen by the person.
    Holding(PathBuf),
}

pub struct Request<'a> {
    pub plan: &'a Plan,
    pub numbers: &'a [u64],
    pub confirm: bool,
    pub destination: Destination,
    pub log: PathBuf,
    /// When not empty, every item must lie inside one of these folders.
    pub within: &'a [PathBuf],
}

/// Reads a plan file and checks that it is unchanged since `plan` wrote it.
pub fn read_plan(path: &Path) -> Result<Plan, &'static str> {
    let metadata = fs::metadata(path).map_err(|_| "the plan file could not be found or read")?;
    if !metadata.is_file() || metadata.len() > MAX_PLAN_BYTES {
        return Err("the plan file is not a plan that CleanDrive wrote");
    }
    let bytes = fs::read(path).map_err(|_| "the plan file could not be found or read")?;
    let text = decode(&bytes).ok_or("the plan file is not text in UTF-8 or UTF-16")?;
    let document = json::parse(&text).map_err(|_| "the plan file is not valid JSON")?;
    let is_plan = document.get("schema").and_then(Value::as_u64) == Some(1)
        && document.get("command").and_then(Value::as_str) == Some("plan");
    if !is_plan {
        return Err("the plan file is not a plan that CleanDrive wrote");
    }
    let id = document
        .get("plan_id")
        .and_then(Value::as_str)
        .ok_or("the plan file has no plan id")?
        .to_string();
    let listed = document
        .get("items")
        .and_then(Value::as_list)
        .ok_or("the plan file has no items")?;

    let mut items = Vec::with_capacity(listed.len());
    let mut hasher = Sha256::new();
    for (index, item) in listed.iter().enumerate() {
        let whole = |name: &str| item.get(name).and_then(Value::as_u64);
        let read = (|| {
            Some(PlanItem {
                number: whole("number")?,
                path: PathBuf::from(item.get("path")?.as_str()?),
                size: whole("size")?,
                files: whole("files")?,
                newest_write: whole("newest_write")?,
                volume_serial: u32::try_from(whole("volume_serial")?).ok()?,
                file_id: item.get("file_id")?.as_str()?.parse().ok()?,
            })
        })();
        let item = read.ok_or("an item of the plan file is incomplete")?;
        if item.number != u64::try_from(index + 1).unwrap_or(0) {
            return Err("the items of the plan file are not numbered 1, 2, 3 and so on");
        }
        // The same text the plan id was made from; see `plan::id`.
        let line = format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            item.number,
            item.path.to_str().unwrap_or_default(),
            item.size,
            item.files,
            item.newest_write,
            item.volume_serial,
            item.file_id,
        );
        hasher.update(line.as_bytes());
        items.push(item);
    }
    if sha256::to_hex(&hasher.finish()) != id {
        return Err(
            "the plan file was changed after it was made: its items no longer match its plan id",
        );
    }
    Ok(Plan { id, items })
}

/// Why an item was not moved.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Skip {
    Outside,
    Refused,
    NotFound,
    Replaced,
    Changed,
    Incomplete,
    InUse,
    InUseUnchecked,
    NoRecycleBin,
    MoveFailed,
}

impl Skip {
    fn code(self) -> &'static str {
        match self {
            Skip::Outside => "outside-allowed",
            Skip::Refused => "refused",
            Skip::NotFound => "not-found",
            Skip::Replaced => "replaced",
            Skip::Changed => "changed",
            Skip::Incomplete => "incomplete",
            Skip::InUse => "in-use",
            Skip::InUseUnchecked => "in-use-unchecked",
            Skip::NoRecycleBin => "no-recycle-bin",
            Skip::MoveFailed => "move-failed",
        }
    }
}

/// Size, number of files and newest write of a folder.
type Measured = (u64, u64, u64);

/// What the check just before a move found.
struct Checked {
    /// Files that are inside, for the in-use check.
    files: Vec<PathBuf>,
    links: u64,
    not_local: u64,
    protected: u64,
}

struct Outcome {
    skip: Option<(Skip, String)>,
    holders: Vec<system::Holder>,
    moved_to: Option<PathBuf>,
    recycle_info: Option<PathBuf>,
    log_entry: Option<u64>,
    log_error: bool,
    inside: Option<(u64, u64, u64)>,
}

/// Runs `apply`. Returns the JSON answer.
pub fn apply(request: &Request) -> Result<String, &'static str> {
    let mut chosen: Vec<&PlanItem> = Vec::new();
    for number in request.numbers {
        let item = request
            .plan
            .items
            .iter()
            .find(|item| item.number == *number)
            .ok_or("an item number that was named is not in the plan")?;
        if !chosen.iter().any(|seen| seen.number == item.number) {
            chosen.push(item);
        }
    }
    chosen.sort_by_key(|item| item.number);

    let sid = match request.destination {
        Destination::RecycleBin => system::current_user_sid(),
        Destination::Holding(_) => None,
    };
    let mut rows = String::new();
    let (mut moved, mut skipped, mut bytes) = (0_u64, 0_u64, 0_u64);
    for (index, item) in chosen.iter().enumerate() {
        let outcome = handle(item, request, sid.as_deref());
        if outcome.skip.is_none() {
            moved += 1;
            bytes = bytes.saturating_add(item.size);
        } else {
            skipped += 1;
        }
        rows.push_str(if index == 0 { "\n" } else { ",\n" });
        item_row(&mut rows, item, &outcome, request.confirm);
    }

    let mode = match (&request.destination, request.confirm) {
        (_, false) => "dry-run",
        (Destination::RecycleBin, true) => "recycle-bin",
        (Destination::Holding(_), true) => "holding",
    };
    let mut out = String::with_capacity(rows.len() + 2048);
    out.push_str("{\"schema\":1,\"command\":\"apply\",\"status\":");
    json::push_string(&mut out, if skipped == 0 { "complete" } else { "partial" });
    out.push_str(",\"mode\":");
    json::push_string(&mut out, mode);
    out.push_str(",\"confirmed\":");
    out.push_str(if request.confirm { "true" } else { "false" });
    out.push_str(",\n\"plan_id\":");
    json::push_string(&mut out, &request.plan.id);
    out.push_str(",\"destination\":");
    match &request.destination {
        Destination::RecycleBin => out.push_str("\"recycle-bin\""),
        Destination::Holding(folder) => json::push_string(&mut out, &text(folder)),
    }
    out.push_str(",\"log\":");
    if request.confirm {
        json::push_string(&mut out, &text(&request.log));
    } else {
        out.push_str("null");
    }
    out.push_str(",\n\"totals\":{\"selected\":");
    out.push_str(&chosen.len().to_string());
    out.push_str(if request.confirm {
        ",\"moved\":"
    } else {
        ",\"would_move\":"
    });
    out.push_str(&moved.to_string());
    out.push_str(",\"skipped\":");
    out.push_str(&skipped.to_string());
    out.push_str(",\"bytes\":");
    out.push_str(&bytes.to_string());
    out.push_str(",\"bytes_text\":");
    json::push_string(&mut out, &size_text(bytes));
    out.push_str("},\n\"items\":[");
    out.push_str(&rows);
    out.push_str(if chosen.is_empty() { "]" } else { "\n]" });
    out.push_str(",\n\"next\":");
    json::push_string(
        &mut out,
        if request.confirm {
            "Moved folders can be put back with `cleandrive restore --entry N`, using the log \
             entry of each item, or from the Recycle Bin in Explorer. Nothing was deleted."
        } else {
            "Nothing was moved: this was a dry run. Show the items to the person; run again \
             with --confirm only for the item numbers they approve."
        },
    );
    out.push_str("}\n");
    Ok(out)
}

fn handle(item: &PlanItem, request: &Request, sid: Option<&str>) -> Outcome {
    let mut outcome = Outcome {
        skip: None,
        holders: Vec::new(),
        moved_to: None,
        recycle_info: None,
        log_entry: None,
        log_error: false,
        inside: None,
    };
    let checked = match check(item, request) {
        Ok(checked) => checked,
        Err(skip) => {
            outcome.skip = Some(skip);
            return outcome;
        }
    };
    outcome.inside = Some((checked.links, checked.not_local, checked.protected));

    if checked.files.len() > MAX_CHECKED_FILES {
        outcome.skip = Some((
            Skip::InUseUnchecked,
            "the folder holds too many files to check whether a program is using them".into(),
        ));
        return outcome;
    }
    let paths: Vec<&Path> = checked.files.iter().map(PathBuf::as_path).collect();
    match system::programs_using(&paths) {
        Ok(holders) if holders.is_empty() => {}
        Ok(holders) => {
            outcome.holders = holders;
            outcome.skip = Some((Skip::InUse, "a running program has files in it open".into()));
            return outcome;
        }
        Err(()) => {
            outcome.skip = Some((
                Skip::InUseUnchecked,
                "Windows could not say whether a program is using its files".into(),
            ));
            return outcome;
        }
    }

    // Where it would go.
    let target = match &request.destination {
        Destination::Holding(folder) => Ok((holding_target(folder, item), None)),
        Destination::RecycleBin => recycle_target(&item.path, sid),
    };
    let (target, info) = match target {
        Ok(found) => found,
        Err(skip) => {
            outcome.skip = Some(skip);
            return outcome;
        }
    };
    if !request.confirm {
        return outcome;
    }

    if let Some(info) = &info
        && let Err(reason) = write_recycle_info(info, &item.path, item.size)
    {
        outcome.skip = Some((Skip::MoveFailed, reason.into()));
        return outcome;
    }
    if let Err(error) = fs::rename(&item.path, &target) {
        if let Some(info) = &info {
            // Only the record written a moment ago, for a move that did not happen.
            let _ = fs::remove_file(info);
        }
        let reason = match error.kind() {
            ErrorKind::PermissionDenied => {
                "Windows refused the move; a program may be using the folder"
            }
            _ => "Windows could not move the folder",
        };
        outcome.skip = Some((Skip::MoveFailed, reason.into()));
        return outcome;
    }
    outcome.moved_to = Some(target.clone());
    outcome.recycle_info.clone_from(&info);
    match append_log(
        &request.log,
        &move_entry(request, item, &target, info.as_deref()),
    ) {
        Ok(entry) => outcome.log_entry = Some(entry),
        Err(()) => outcome.log_error = true,
    }
    outcome
}

/// Everything that is checked again just before a move.
fn check(item: &PlanItem, request: &Request) -> Result<Checked, (Skip, String)> {
    let path_text = text(&item.path).to_lowercase();
    if !request.within.is_empty()
        && !request
            .within
            .iter()
            .any(|folder| Path::new(&path_text).starts_with(text(folder).to_lowercase()))
    {
        return Err((
            Skip::Outside,
            "the folder is not inside the folders this run may touch".into(),
        ));
    }
    if rules::is_protected_path(&item.path) {
        return Err((
            Skip::Refused,
            "the folder lies in a protected location".into(),
        ));
    }
    // A policy written after the plan still counts.
    let rules = crate::policy::settings(item.path.parent()).map_err(|reason| {
        (
            Skip::Refused,
            format!("a policy file cannot be read, so the folder is kept: {reason}"),
        )
    })?;
    if let Some(kept) = rules.keeper().keeps(&item.path) {
        return Err((
            Skip::Refused,
            match kept {
                crate::policy::Kept::ByPolicy => {
                    "a policy file (.cleandrive.toml) keeps this folder".into()
                }
                crate::policy::Kept::PolicyUnreadable => {
                    "a policy file above this folder cannot be read, so it is kept".into()
                }
            },
        ));
    }
    let resolved = match scope::resolve_root(item.path.as_os_str()) {
        Ok(resolved) => resolved,
        Err(scope::Refusal::NotFound) => {
            return Err((Skip::NotFound, "the folder no longer exists".into()));
        }
        Err(refusal) => return Err((Skip::Refused, refusal.reason().into())),
    };
    if text(&resolved).to_lowercase() != path_text {
        return Err((
            Skip::Refused,
            "the folder path is not written in its plain form".into(),
        ));
    }
    match volume::path_identity(&item.path) {
        Some(identity)
            if identity.volume_serial == item.volume_serial
                && identity.file_index == item.file_id => {}
        Some(_) => {
            return Err((
                Skip::Replaced,
                "another folder now has this path; the planned one was moved or made anew".into(),
            ));
        }
        None => return Err((Skip::NotFound, "the folder could not be identified".into())),
    }
    let measured = measure(&item.path)?;
    let (size, files, newest) = measured.0;
    if (size, files, newest) != (item.size, item.files, item.newest_write) {
        return Err((
            Skip::Changed,
            format!(
                "the folder changed since the plan was made: now {} in {} files",
                size_text(size),
                files
            ),
        ));
    }
    Ok(measured.1)
}

/// Size, number of files and newest write of a folder, counted exactly as
/// `dev scan` counts a target, and the files it holds.
fn measure(root: &Path) -> Result<(Measured, Checked), (Skip, String)> {
    let mut checked = Checked {
        files: Vec::new(),
        links: 0,
        not_local: 0,
        protected: 0,
    };
    let (mut bytes, mut count, mut newest) = (0_u64, 0_u64, 0_u64);
    let mut pending = vec![root.to_path_buf()];
    let incomplete = || {
        (
            Skip::Incomplete,
            "part of the folder could not be read".to_string(),
        )
    };
    while let Some(folder) = pending.pop() {
        let reader = fs::read_dir(&folder).map_err(|_| incomplete())?;
        for item in reader {
            let entry = item.map_err(|_| incomplete())?;
            let metadata = entry.metadata().map_err(|_| incomplete())?;
            match entry::classify_with(&metadata, || entry.path()) {
                EntryKind::Link => checked.links += 1,
                EntryKind::NotLocal => checked.not_local += 1,
                EntryKind::OsDirectory => checked.protected += 1,
                EntryKind::Directory => pending.push(entry.path()),
                EntryKind::File => {
                    count += 1;
                    bytes = bytes.saturating_add(metadata.len());
                    newest = newest.max(metadata.last_write_time());
                    if checked.files.len() <= MAX_CHECKED_FILES {
                        checked.files.push(entry.path());
                    }
                }
            }
        }
    }
    Ok(((bytes, count, newest), checked))
}

fn holding_target(folder: &Path, item: &PlanItem) -> PathBuf {
    let name = item
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("folder");
    let mut target = folder.join(format!("{}-{}", item.number, name));
    let mut attempt = 2;
    while fs::symlink_metadata(&target).is_ok() {
        target = folder.join(format!("{}-{}-{attempt}", item.number, name));
        attempt += 1;
    }
    target
}

/// The `$R` name the folder takes in its volume's Recycle Bin, and the `$I`
/// file that tells Explorer where it came from.
fn recycle_target(
    path: &Path,
    sid: Option<&str>,
) -> Result<(PathBuf, Option<PathBuf>), (Skip, String)> {
    let no_bin = |reason: &str| (Skip::NoRecycleBin, reason.to_string());
    let sid = sid.ok_or_else(|| no_bin("Windows did not say who the current user is"))?;
    let root = path
        .ancestors()
        .last()
        .ok_or_else(|| no_bin("the folder is not on a lettered drive"))?;
    let bin = root.join("$Recycle.Bin").join(sid);
    let usable = fs::symlink_metadata(&bin)
        .is_ok_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink());
    if !usable {
        return Err(no_bin(
            "this volume has no Recycle Bin for the current user yet; delete any file there \
             once in Explorer, or use --holding",
        ));
    }
    for attempt in 0..32_u32 {
        let suffix = random_suffix(path, attempt);
        let data = bin.join(format!("$R{suffix}"));
        let info = bin.join(format!("$I{suffix}"));
        if fs::symlink_metadata(&data).is_err() && fs::symlink_metadata(&info).is_err() {
            return Ok((data, Some(info)));
        }
    }
    Err(no_bin("no free name could be found in the Recycle Bin"))
}

/// Six characters from `A-Z0-9`, as Explorer uses them.
fn random_suffix(path: &Path, attempt: u32) -> String {
    const ALPHABET: &[u8; 36] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let mut hasher = Sha256::new();
    hasher.update(format!("{nanos}\t{}\t{attempt}\t{}", std::process::id(), text(path)).as_bytes());
    hasher
        .finish()
        .iter()
        .take(6)
        .map(|byte| char::from(ALPHABET[usize::from(*byte) % ALPHABET.len()]))
        .collect()
}

/// Writes a `$I` file in the second version of the format Windows 10 and
/// 11 use: version, size, deletion time, then the original path.
pub(crate) fn recycle_info_bytes(original: &Path, size: u64, deleted_file_time: u64) -> Vec<u8> {
    let units: Vec<u16> = text(original).encode_utf16().chain([0]).collect();
    let mut bytes = Vec::with_capacity(28 + units.len() * 2);
    bytes.extend_from_slice(&2_u64.to_le_bytes());
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(&deleted_file_time.to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(units.len()).unwrap_or(0).to_le_bytes());
    for unit in units {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn write_recycle_info(info: &Path, original: &Path, size: u64) -> Result<(), &'static str> {
    let now = now_unix()
        .saturating_add(WINDOWS_EPOCH_OFFSET_SECONDS)
        .saturating_mul(10_000_000);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(info)
        .map_err(|_| "the Recycle Bin record could not be written")?;
    file.write_all(&recycle_info_bytes(original, size, now))
        .and_then(|()| file.flush())
        .map_err(|_| "the Recycle Bin record could not be written")
}

fn move_entry(request: &Request, item: &PlanItem, target: &Path, info: Option<&Path>) -> String {
    let mut line = String::from("{\"action\":\"moved\",\"time_unix\":");
    line.push_str(&now_unix().to_string());
    line.push_str(",\"plan_id\":");
    json::push_string(&mut line, &request.plan.id);
    line.push_str(",\"number\":");
    line.push_str(&item.number.to_string());
    line.push_str(",\"path\":");
    json::push_string(&mut line, &text(&item.path));
    line.push_str(",\"size\":");
    line.push_str(&item.size.to_string());
    line.push_str(",\"files\":");
    line.push_str(&item.files.to_string());
    line.push_str(",\"moved_to\":");
    json::push_string(&mut line, &text(target));
    line.push_str(",\"recycle_info\":");
    match info {
        Some(info) => json::push_string(&mut line, &text(info)),
        None => line.push_str("null"),
    }
    line.push('}');
    line
}

/// Appends one line to the log and returns its entry number, counted from 1.
fn append_log(log: &Path, line: &str) -> Result<u64, ()> {
    if let Some(folder) = log.parent() {
        fs::create_dir_all(folder).map_err(|_| ())?;
    }
    let existing = match fs::read(log) {
        Ok(bytes) => bytes.iter().filter(|byte| **byte == b'\n').count(),
        Err(error) if error.kind() == ErrorKind::NotFound => 0,
        Err(_) => return Err(()),
    };
    let mut file = OpenOptions::new()
        .append(true)
        .create(true)
        .open(log)
        .map_err(|_| ())?;
    file.write_all(format!("{line}\n").as_bytes())
        .and_then(|()| file.flush())
        .map_err(|_| ())?;
    Ok(u64::try_from(existing + 1).unwrap_or(u64::MAX))
}

fn item_row(out: &mut String, item: &PlanItem, outcome: &Outcome, confirm: bool) {
    out.push_str("{\"number\":");
    out.push_str(&item.number.to_string());
    out.push_str(",\"path\":");
    json::push_string(out, &text(&item.path));
    out.push_str(",\"size\":");
    out.push_str(&item.size.to_string());
    out.push_str(",\"size_text\":");
    json::push_string(out, &size_text(item.size));
    out.push_str(",\"result\":");
    let result = match (&outcome.skip, confirm) {
        (Some(_), _) => "skipped",
        (None, true) => "moved",
        (None, false) => "would-move",
    };
    json::push_string(out, result);
    out.push_str(",\"reason\":");
    match &outcome.skip {
        Some((skip, _)) => json::push_string(out, skip.code()),
        None => out.push_str("null"),
    }
    out.push_str(",\"detail\":");
    match &outcome.skip {
        Some((_, detail)) => json::push_string(out, detail),
        None => out.push_str("null"),
    }
    out.push_str(",\"in_use_by\":[");
    for (index, holder) in outcome.holders.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"process_id\":");
        out.push_str(&holder.process_id.to_string());
        out.push_str(",\"name\":");
        json::push_string(out, &holder.name);
        out.push('}');
    }
    out.push_str("],\"inside\":");
    match outcome.inside {
        Some((links, not_local, protected)) => out.push_str(&format!(
            "{{\"links\":{links},\"not_local\":{not_local},\"protected\":{protected}}}"
        )),
        None => out.push_str("null"),
    }
    out.push_str(",\"moved_to\":");
    match &outcome.moved_to {
        Some(target) => json::push_string(out, &text(target)),
        None => out.push_str("null"),
    }
    out.push_str(",\"log_entry\":");
    match outcome.log_entry {
        Some(entry) => out.push_str(&entry.to_string()),
        None => out.push_str("null"),
    }
    out.push_str(",\"log_error\":");
    out.push_str(if outcome.log_error { "true" } else { "false" });
    out.push('}');
}

/// Puts back the folder that log entry `entry` moved. Returns the JSON
/// answer, or why it is refused.
pub fn restore(log: &Path, entry: u64, confirm: bool) -> Result<String, &'static str> {
    let metadata = fs::metadata(log).map_err(|_| "the log could not be found or read")?;
    if metadata.len() > MAX_LOG_BYTES {
        return Err("the log is too large to read");
    }
    let text_of_log = fs::read_to_string(log).map_err(|_| "the log could not be found or read")?;
    let lines: Vec<&str> = text_of_log.lines().collect();
    let index = usize::try_from(entry)
        .ok()
        .and_then(|entry| entry.checked_sub(1));
    let line = index
        .and_then(|index| lines.get(index))
        .ok_or("the log has no entry with that number")?;
    let record = json::parse(line).map_err(|_| "that log entry is not readable")?;
    if record.get("action").and_then(Value::as_str) != Some("moved") {
        return Err("that log entry is not a move");
    }
    let already = lines
        .iter()
        .filter_map(|line| json::parse(line).ok())
        .any(|later| {
            later.get("action").and_then(Value::as_str) == Some("restored")
                && later.get("entry").and_then(Value::as_u64) == Some(entry)
        });
    if already {
        return Err("that entry was already restored");
    }
    let field = |name: &str| record.get(name).and_then(Value::as_str).map(PathBuf::from);
    let original = field("path").ok_or("that log entry is not readable")?;
    let moved_to = field("moved_to").ok_or("that log entry is not readable")?;
    let info = field("recycle_info");

    let problem = if fs::symlink_metadata(&moved_to).is_err() {
        Some(
            "the moved folder is no longer where it was put; it may have been restored or emptied from the Recycle Bin",
        )
    } else if fs::symlink_metadata(&original).is_ok() {
        Some("something already exists at the original path")
    } else if original.parent().is_none_or(|parent| !parent.is_dir()) {
        Some("the folder above the original path no longer exists")
    } else {
        None
    };

    let mut restored = false;
    let mut log_entry = None;
    if problem.is_none() && confirm {
        fs::rename(&moved_to, &original).map_err(|_| "Windows could not move the folder back")?;
        if let Some(info) = &info {
            // The Recycle Bin record of the folder that was just put back.
            let _ = fs::remove_file(info);
        }
        restored = true;
        let mut line = String::from("{\"action\":\"restored\",\"time_unix\":");
        line.push_str(&now_unix().to_string());
        line.push_str(",\"entry\":");
        line.push_str(&entry.to_string());
        line.push_str(",\"path\":");
        json::push_string(&mut line, &text(&original));
        line.push('}');
        log_entry = append_log(log, &line).ok();
    }

    let mut out = String::from("{\"schema\":1,\"command\":\"restore\",\"status\":");
    json::push_string(
        &mut out,
        if problem.is_none() {
            "complete"
        } else {
            "partial"
        },
    );
    out.push_str(",\"confirmed\":");
    out.push_str(if confirm { "true" } else { "false" });
    out.push_str(",\"entry\":");
    out.push_str(&entry.to_string());
    out.push_str(",\n\"path\":");
    json::push_string(&mut out, &text(&original));
    out.push_str(",\"from\":");
    json::push_string(&mut out, &text(&moved_to));
    out.push_str(",\"result\":");
    json::push_string(
        &mut out,
        match (problem, restored) {
            (Some(_), _) => "skipped",
            (None, true) => "restored",
            (None, false) => "would-restore",
        },
    );
    out.push_str(",\"detail\":");
    match problem {
        Some(problem) => json::push_string(&mut out, problem),
        None => out.push_str("null"),
    }
    out.push_str(",\"log_entry\":");
    match log_entry {
        Some(entry) => out.push_str(&entry.to_string()),
        None => out.push_str("null"),
    }
    out.push_str("}\n");
    Ok(out)
}

/// The default log: `%LOCALAPPDATA%\CleanDrive\removals.jsonl`.
pub fn default_log() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join("CleanDrive").join("removals.jsonl"))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        if rest.len() % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16(&units).ok();
    }
    let rest = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    String::from_utf8(rest.to_vec()).ok()
}

/// A folder as it is now, recorded the way a plan item records it, so that
/// it is moved later only if it is still exactly the same folder.
pub struct Snapshot(PlanItem);

/// Records a folder's size, number of files, newest write and identity on
/// disk. Refuses a folder that cannot be read completely.
pub fn snapshot_folder(path: &Path) -> Result<Snapshot, String> {
    let ((size, files, newest_write), _) = measure(path).map_err(|(_, reason)| reason)?;
    let identity = volume::path_identity(path)
        .ok_or_else(|| "the folder could not be identified on disk".to_string())?;
    Ok(Snapshot(PlanItem {
        number: 1,
        path: path.to_path_buf(),
        size,
        files,
        newest_write,
        volume_serial: identity.volume_serial,
        file_id: identity.file_index,
    }))
}

/// Moves the folder of a snapshot into the Recycle Bin of its volume, after
/// the same checks `apply` makes: the same folder, the same size, files and
/// newest write, and no program holding a file open. It is logged under
/// `label`, so `restore` can put it back. Returns where it went and the
/// number of its log entry; without `confirm`, only checks.
pub fn move_snapshot(
    snapshot: &Snapshot,
    confirm: bool,
    log: PathBuf,
    label: &str,
) -> Result<(Option<PathBuf>, Option<u64>), String> {
    let plan = Plan {
        id: label.to_string(),
        items: vec![snapshot.0.clone()],
    };
    let request = Request {
        plan: &plan,
        numbers: &[1],
        confirm,
        destination: Destination::RecycleBin,
        log,
        within: &[],
    };
    let sid = system::current_user_sid();
    let outcome = handle(&snapshot.0, &request, sid.as_deref());
    match outcome.skip {
        Some((_, reason)) => Err(reason),
        None => Ok((outcome.moved_to, outcome.log_entry)),
    }
}

#[cfg(test)]
mod tests {
    use super::recycle_info_bytes;
    use std::path::Path;

    #[test]
    fn a_recycle_bin_record_has_the_windows_layout() {
        let bytes = recycle_info_bytes(Path::new("C:\\a"), 1234, 0x0102_0304_0506_0708);

        assert_eq!(&bytes[0..8], &2_u64.to_le_bytes());
        assert_eq!(&bytes[8..16], &1234_u64.to_le_bytes());
        assert_eq!(&bytes[16..24], &0x0102_0304_0506_0708_u64.to_le_bytes());
        // Five characters with the closing NUL.
        assert_eq!(&bytes[24..28], &5_u32.to_le_bytes());
        let units: Vec<u16> = bytes[28..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        assert_eq!(String::from_utf16(&units).unwrap(), "C:\\a\0");
    }
}
