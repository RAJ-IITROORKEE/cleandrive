//! History: snapshots of free space and of where the space is, the trend
//! that a series of snapshots shows, and a scheduled task that takes them.
//!
//! A snapshot is a set of new files in one history folder: one with the
//! space of every fixed drive, and one `usage` report for each folder that
//! was named. Nothing in the history folder is ever replaced or removed by
//! CleanDrive; `trend` only reads it.

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::json::{self, Value};
use crate::report::{LOW_SPACE_BYTES, LOW_SPACE_FRACTION, size_text};
use crate::volume::{DriveKind, Volume};
use crate::{diff, sha256};

const SECONDS_PER_DAY: u64 = 86_400;

/// A history file is never larger than this; a bigger one is skipped unread.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// At most this many entries of the history folder are looked at.
const MAX_FOLDER_ENTRIES: usize = 100_000;
/// A drive that would take longer than this to fill is called steady.
const STEADY_DAYS: f64 = 3650.0;

/// The command name inside a volumes snapshot file.
const VOLUMES_COMMAND: &str = "snapshot volumes";
const VOLUMES_PREFIX: &str = "volumes-";
const USAGE_PREFIX: &str = "usage-";

const SNAPSHOT_NOTE: &str = "Each snapshot adds new files to the history folder and never \
replaces one. Run trend after a few snapshots, days apart, to see how fast each drive fills \
and which folders grow. Nothing else was changed.";

const TREND_NOTE: &str = "Free space moves whenever anything writes, including Windows \
Update, the page file and the Recycle Bin, so a trend over a few days or a few snapshots is \
rough. days_until_low counts to the point where volumes reports low_space; days_until_full \
counts to zero. Both assume the drive keeps filling at the fitted rate. Folder changes come \
from the oldest and newest usage report of each folder in the window, and only cover the \
folders those reports list. Nothing was changed.";

const EMPTY_NOTE: &str = "The history folder has no snapshots yet. Run cleandrive snapshot \
--json (optionally with --folder for the folders to follow), and again on later days, or let \
cleandrive schedule run it every day.";

/// `%LOCALAPPDATA%\CleanDrive\history`, when LOCALAPPDATA is set.
pub fn default_folder() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join("CleanDrive").join("history"))
}

/// The snapshot file of the fixed drives' space.
pub fn volumes_document(as_of_unix: u64, volumes: &[Volume]) -> String {
    let mut out = String::with_capacity(1024);
    out.push_str("{\"schema\":1,\"command\":");
    json::push_string(&mut out, VOLUMES_COMMAND);
    let _ = write!(out, ",\"as_of_unix\":{as_of_unix},\n\"volumes\":[");
    let measured = volumes
        .iter()
        .filter(|volume| volume.kind == DriveKind::Fixed)
        .filter_map(|volume| Some((volume, volume.space?)));
    for (index, (volume, space)) in measured.enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str("{\"root\":");
        json::push_string(&mut out, &format!("{}:\\", char::from(volume.letter)));
        out.push_str(",\"label\":");
        match &volume.label {
            Some(label) => json::push_string(&mut out, label),
            None => out.push_str("null"),
        }
        let _ = write!(
            out,
            ",\"total_bytes\":{},\"free_bytes\":{},\"available_bytes\":{}}}",
            space.total_bytes, space.free_bytes, space.available_bytes
        );
    }
    out.push_str("\n]}\n");
    out
}

/// A short, file-name-safe form of a folder path, made unique by a hash of
/// the whole path: `d-work-site-1a2b3c4d`.
pub fn slug(root: &str) -> String {
    let mut name = String::new();
    for character in root.to_lowercase().chars() {
        let character = if character.is_ascii_alphanumeric() {
            character
        } else {
            '-'
        };
        if character == '-' && (name.is_empty() || name.ends_with('-')) {
            continue;
        }
        name.push(character);
        if name.len() >= 40 {
            break;
        }
    }
    let name = name.trim_end_matches('-');
    let mut hasher = sha256::Sha256::new();
    hasher.update(root.to_lowercase().as_bytes());
    let digest = sha256::to_hex(&hasher.finish());
    format!("{name}-{}", &digest[..8])
}

/// Writes `document` to a new file `<stem>-<as_of_unix>.json` in `folder`,
/// or `<stem>-<as_of_unix>-2.json` and so on when that name is taken. An
/// existing file is never replaced.
pub fn write_new(
    folder: &Path,
    stem: &str,
    as_of_unix: u64,
    document: &str,
) -> Result<PathBuf, &'static str> {
    for attempt in 1..=100_u32 {
        let name = match attempt {
            1 => format!("{stem}-{as_of_unix}.json"),
            n => format!("{stem}-{as_of_unix}-{n}.json"),
        };
        let path = folder.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                return file
                    .write_all(document.as_bytes())
                    .and_then(|()| file.flush())
                    .map(|()| path)
                    .map_err(|_| "a snapshot file could not be written completely");
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(_) => return Err("a snapshot file could not be created"),
        }
    }
    Err("too many snapshots were taken at the same second")
}

/// One file a snapshot wrote.
pub struct Written {
    pub kind: &'static str,
    /// The folder of a usage report.
    pub root: Option<String>,
    pub file: PathBuf,
    pub status: String,
}

/// The answer of `snapshot`.
pub fn snapshot_report(
    history: &Path,
    as_of_unix: u64,
    volumes: &[Volume],
    written: &[Written],
    failed: &[(String, String)],
) -> String {
    let complete = failed.is_empty() && written.iter().all(|file| file.status == "complete");
    let mut out = String::with_capacity(4096);
    out.push_str("{\"schema\":1,\"command\":\"snapshot\",\"status\":");
    json::push_string(&mut out, if complete { "complete" } else { "partial" });
    out.push_str(",\n\"history\":");
    json::push_string(&mut out, &history.to_string_lossy());
    let _ = write!(out, ",\"as_of_unix\":{as_of_unix},\n\"written\":[");
    for (index, file) in written.iter().enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str("{\"kind\":");
        json::push_string(&mut out, file.kind);
        out.push_str(",\"root\":");
        match &file.root {
            Some(root) => json::push_string(&mut out, root),
            None => out.push_str("null"),
        }
        out.push_str(",\"file\":");
        json::push_string(&mut out, &file.file.to_string_lossy());
        out.push_str(",\"status\":");
        json::push_string(&mut out, &file.status);
        out.push('}');
    }
    out.push_str(if written.is_empty() { "]" } else { "\n]" });
    out.push_str(",\n\"failed\":[");
    for (index, (folder, reason)) in failed.iter().enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str("{\"folder\":");
        json::push_string(&mut out, folder);
        out.push_str(",\"reason\":");
        json::push_string(&mut out, reason);
        out.push('}');
    }
    out.push_str(if failed.is_empty() { "]" } else { "\n]" });
    out.push_str(",\n\"drives\":[");
    let measured = volumes
        .iter()
        .filter(|volume| volume.kind == DriveKind::Fixed)
        .filter_map(|volume| Some((volume.letter, volume.space?)));
    for (index, (letter, space)) in measured.enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str("{\"root\":");
        json::push_string(&mut out, &format!("{}:\\", char::from(letter)));
        let _ = write!(
            out,
            ",\"total_bytes\":{},\"available_bytes\":{},\"available_text\":",
            space.total_bytes, space.available_bytes
        );
        json::push_string(&mut out, &size_text(space.available_bytes));
        out.push('}');
    }
    out.push_str("\n],\n\"note\":");
    json::push_string(&mut out, SNAPSHOT_NOTE);
    out.push_str("}\n");
    out
}

/// The `root` member of a usage report.
pub fn usage_root(document: &str) -> Option<String> {
    json::parse(document)
        .ok()?
        .get("root")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The `status` member of a report.
pub fn report_status(document: &str) -> String {
    json::parse(document)
        .ok()
        .and_then(|report| {
            report
                .get("status")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "unknown".to_string())
}

// ---------------------------------------------------------------- trend

/// One drive's free space at one moment.
struct Point {
    as_of_unix: u64,
    total: u64,
    available: u64,
    label: Option<String>,
}

/// One saved usage report.
struct UsageFile {
    path: PathBuf,
    root: String,
    as_of_unix: u64,
}

/// What `trend` found in the history folder.
#[derive(Default)]
struct Found {
    volume_files: u64,
    usage_files: u64,
    files: u64,
    bytes: u64,
    unreadable: u64,
    first: Option<u64>,
    last: Option<u64>,
}

impl Found {
    fn saw(&mut self, as_of_unix: u64) {
        self.first = Some(self.first.map_or(as_of_unix, |first| first.min(as_of_unix)));
        self.last = Some(self.last.map_or(as_of_unix, |last| last.max(as_of_unix)));
    }
}

/// Everything read from a history folder: what was found, each drive's
/// points with its root, and the saved usage reports.
struct History {
    found: Found,
    points: Vec<(String, Point)>,
    usage: Vec<UsageFile>,
}

/// Reads every snapshot file in `history`: the drives' points, and unless
/// `volumes_only`, the saved usage reports.
fn read_history(history: &Path, volumes_only: bool) -> Result<History, String> {
    let mut found = Found::default();
    let mut points: Vec<(String, Point)> = Vec::new();
    let mut usage: Vec<UsageFile> = Vec::new();

    let entries = match fs::read_dir(history) {
        Ok(entries) => Some(entries),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(_) => return Err("the history folder could not be read".to_string()),
    };
    for entry in entries.into_iter().flatten().take(MAX_FOLDER_ENTRIES) {
        let Ok(entry) = entry else {
            found.unreadable += 1;
            continue;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let is_volumes = name.starts_with(VOLUMES_PREFIX);
        let is_usage = !volumes_only && name.starts_with(USAGE_PREFIX);
        if !name.ends_with(".json") || !(is_volumes || is_usage) {
            continue;
        }
        let path = entry.path();
        let Some(report) = read_report(&path, &mut found) else {
            found.unreadable += 1;
            continue;
        };
        let Some(as_of_unix) = report.get("as_of_unix").and_then(Value::as_u64) else {
            found.unreadable += 1;
            continue;
        };
        let command = report.get("command").and_then(Value::as_str);
        if is_volumes && command == Some(VOLUMES_COMMAND) {
            found.volume_files += 1;
            found.saw(as_of_unix);
            for volume in report
                .get("volumes")
                .and_then(Value::as_list)
                .unwrap_or_default()
            {
                let root = volume.get("root").and_then(Value::as_str);
                let total = volume.get("total_bytes").and_then(Value::as_u64);
                let available = volume.get("available_bytes").and_then(Value::as_u64);
                if let (Some(root), Some(total), Some(available)) = (root, total, available) {
                    points.push((
                        root.to_uppercase(),
                        Point {
                            as_of_unix,
                            total,
                            available,
                            label: volume
                                .get("label")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                        },
                    ));
                }
            }
        } else if !is_volumes && command == Some("usage") {
            let Some(root) = report.get("root").and_then(Value::as_str) else {
                found.unreadable += 1;
                continue;
            };
            found.usage_files += 1;
            found.saw(as_of_unix);
            usage.push(UsageFile {
                path,
                root: root.to_string(),
                as_of_unix,
            });
        } else {
            found.unreadable += 1;
        }
    }

    Ok(History {
        found,
        points,
        usage,
    })
}

/// Reads the history in `history` and says, per drive, how fast free space
/// falls, and per followed folder, what grew. Only snapshots taken at most
/// `days` before the newest one are used. `top` folder changes are listed
/// per folder; zero lists all.
pub fn trend(history: &Path, days: u64, top: u64) -> Result<String, String> {
    let History {
        found,
        mut points,
        mut usage,
    } = read_history(history, false)?;
    let newest = found.last.unwrap_or(0);
    let since = newest.saturating_sub(days.saturating_mul(SECONDS_PER_DAY));

    let mut out = String::with_capacity(8 * 1024);
    out.push_str("{\"schema\":1,\"command\":\"trend\",\"status\":");
    json::push_string(
        &mut out,
        if found.unreadable == 0 {
            "complete"
        } else {
            "partial"
        },
    );
    out.push_str(",\n\"history\":");
    json::push_string(&mut out, &history.to_string_lossy());
    let _ = write!(
        out,
        ",\"as_of_unix\":{},\"days\":{days},\"top\":{top},\n\"snapshots\":{{\"volume_files\":{},\
         \"usage_files\":{},\"files\":{},\"bytes\":{},\"bytes_text\":",
        json_number(found.last),
        found.volume_files,
        found.usage_files,
        found.files,
        found.bytes
    );
    json::push_string(&mut out, &size_text(found.bytes));
    let _ = write!(
        out,
        ",\"unreadable\":{},\"first_as_of_unix\":{},\"last_as_of_unix\":{}}}",
        found.unreadable,
        json_number(found.first),
        json_number(found.last)
    );

    // Drives, in letter order.
    points.retain(|(_, point)| point.as_of_unix >= since);
    points.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then(left.1.as_of_unix.cmp(&right.1.as_of_unix))
    });
    out.push_str(",\n\"drives\":[");
    let mut first_drive = true;
    let mut start = 0;
    while start < points.len() {
        let root = &points[start].0;
        let end = start
            + points[start..]
                .iter()
                .take_while(|(other, _)| other == root)
                .count();
        out.push_str(if first_drive { "\n" } else { ",\n" });
        first_drive = false;
        let series: Vec<&Point> = points[start..end].iter().map(|(_, point)| point).collect();
        drive_trend(&mut out, root, &series);
        start = end;
    }
    out.push_str(if first_drive { "]" } else { "\n]" });

    // Followed folders, by path.
    usage.retain(|file| file.as_of_unix >= since);
    usage.sort_by(|left, right| {
        left.root
            .to_lowercase()
            .cmp(&right.root.to_lowercase())
            .then(left.as_of_unix.cmp(&right.as_of_unix))
            .then(left.path.cmp(&right.path))
    });
    out.push_str(",\n\"folders\":[");
    let mut first_folder = true;
    let mut start = 0;
    while start < usage.len() {
        let key = usage[start].root.to_lowercase();
        let end = start
            + usage[start..]
                .iter()
                .take_while(|file| file.root.to_lowercase() == key)
                .count();
        out.push_str(if first_folder { "\n" } else { ",\n" });
        first_folder = false;
        folder_trend(&mut out, &usage[start..end], top);
        start = end;
    }
    out.push_str(if first_folder { "]" } else { "\n]" });

    out.push_str(",\n\"note\":");
    let empty = found.volume_files == 0 && found.usage_files == 0;
    json::push_string(&mut out, if empty { EMPTY_NOTE } else { TREND_NOTE });
    out.push_str("}\n");
    Ok(out)
}

fn json_number(value: Option<u64>) -> String {
    value.map_or_else(|| "null".to_string(), |value| value.to_string())
}

/// Reads one history file as a CleanDrive report of schema 1.
fn read_report(path: &Path, found: &mut Found) -> Option<Value> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    found.files += 1;
    found.bytes = found.bytes.saturating_add(metadata.len());
    let text = fs::read_to_string(path).ok()?;
    let report = json::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok()?;
    (report.get("schema").and_then(Value::as_u64) == Some(1)).then_some(report)
}

/// A signed byte count as people read it: `+1.2 GB`, `-300 MB`, `0 B`.
pub fn signed_text(change: i128) -> String {
    let amount = u64::try_from(change.unsigned_abs()).unwrap_or(u64::MAX);
    let sign = match change {
        0 => "",
        _ if change > 0 => "+",
        _ => "-",
    };
    format!("{sign}{}", size_text(amount))
}

/// What a series of points of one drive says about where it is heading.
pub struct Fit {
    /// Bytes of free space gained per day; negative when it falls. `None`
    /// with fewer than two points or less than a day between them.
    pub per_day: Option<f64>,
    /// Below this, `volumes` reports low space.
    pub low_mark: u64,
    pub low_now: bool,
    pub days_until_low: Option<u64>,
    pub days_until_full: Option<u64>,
    pub outlook: &'static str,
}

/// Fits free space over time by least squares. `series` is in time order.
fn fit(series: &[&Point]) -> Fit {
    let first = series[0];
    let last = series[series.len() - 1];
    let span_seconds = last.as_of_unix - first.as_of_unix;
    let slope = (series.len() >= 2 && span_seconds >= SECONDS_PER_DAY).then(|| {
        let count = series.len() as f64;
        let x = |point: &Point| (point.as_of_unix - first.as_of_unix) as f64 / 86_400.0;
        let mean_x = series.iter().map(|point| x(point)).sum::<f64>() / count;
        let mean_y = series
            .iter()
            .map(|point| point.available as f64)
            .sum::<f64>()
            / count;
        let (mut covariance, mut variance) = (0.0, 0.0);
        for point in series {
            let dx = x(point) - mean_x;
            covariance += dx * (point.available as f64 - mean_y);
            variance += dx * dx;
        }
        covariance / variance
    });

    let low_mark = LOW_SPACE_BYTES.max(last.total / LOW_SPACE_FRACTION);
    let days_until = |mark: u64| -> Option<u64> {
        let slope = slope.filter(|slope| *slope < 0.0)?;
        let room = last.available.saturating_sub(mark) as f64;
        let days = room / -slope;
        (days <= STEADY_DAYS).then(|| days.floor() as u64)
    };
    let days_until_full = days_until(0);
    let low_now = last.available < low_mark;
    let days_until_low = if low_now {
        Some(0)
    } else {
        days_until(low_mark)
    };
    let outlook = match slope {
        None => "too_little_history",
        Some(slope) if slope < 0.0 && days_until_full.is_some() => "filling",
        Some(slope) if slope > 0.0 && slope * STEADY_DAYS > last.total as f64 => "freeing",
        Some(_) => "steady",
    };
    Fit {
        per_day: slope,
        low_mark,
        low_now,
        days_until_low,
        days_until_full,
        outlook,
    }
}

/// The fit of one drive from the snapshots of the last `days` days and a
/// reading taken now, and how many points it used.
pub fn drive_fit(history: &Path, days: u64, root: &str, now: (u64, u64, u64)) -> (usize, Fit) {
    let (as_of_unix, total, available) = now;
    let since = as_of_unix.saturating_sub(days.saturating_mul(SECONDS_PER_DAY));
    let mut points: Vec<Point> = read_history(history, true)
        .map(|history| history.points)
        .unwrap_or_default()
        .into_iter()
        .filter(|(other, point)| {
            other.eq_ignore_ascii_case(root)
                && point.as_of_unix >= since
                && point.as_of_unix < as_of_unix
        })
        .map(|(_, point)| point)
        .collect();
    points.sort_by_key(|point| point.as_of_unix);
    points.push(Point {
        as_of_unix,
        total,
        available,
        label: None,
    });
    let series: Vec<&Point> = points.iter().collect();
    (series.len(), fit(&series))
}

/// The fit of a single reading: no rate, only whether it is low now.
pub fn drive_fit_now(total: u64, available: u64) -> Fit {
    let point = Point {
        as_of_unix: 0,
        total,
        available,
        label: None,
    };
    fit(&[&point])
}

/// Appends one drive's trend.
fn drive_trend(out: &mut String, root: &str, series: &[&Point]) {
    let first = series[0];
    let last = series[series.len() - 1];
    let span_seconds = last.as_of_unix - first.as_of_unix;
    let change = i128::from(last.available) - i128::from(first.available);
    let Fit {
        per_day: slope,
        low_now,
        days_until_low,
        days_until_full,
        outlook,
        ..
    } = fit(series);

    out.push_str("{\"root\":");
    json::push_string(out, root);
    out.push_str(",\"label\":");
    match &last.label {
        Some(label) => json::push_string(out, label),
        None => out.push_str("null"),
    }
    let _ = write!(
        out,
        ",\"snapshots\":{},\"first_as_of_unix\":{},\"last_as_of_unix\":{},\"days_spanned\":{},\
         \"total_bytes\":{},\"total_text\":",
        series.len(),
        first.as_of_unix,
        last.as_of_unix,
        span_seconds / SECONDS_PER_DAY,
        last.total
    );
    json::push_string(out, &size_text(last.total));
    let _ = write!(
        out,
        ",\"available_first\":{},\"available_last\":{},\"available_text\":",
        first.available, last.available
    );
    json::push_string(out, &size_text(last.available));
    let _ = write!(out, ",\"change_bytes\":{change},\"change_text\":");
    json::push_string(out, &signed_text(change));
    out.push_str(",\"per_day_bytes\":");
    match slope {
        Some(slope) => {
            let per_day = slope.round() as i128;
            out.push_str(&per_day.to_string());
            out.push_str(",\"per_day_text\":");
            json::push_string(out, &signed_text(per_day));
            out.push_str(",\"per_week_text\":");
            json::push_string(out, &signed_text((slope * 7.0).round() as i128));
        }
        None => out.push_str("null,\"per_day_text\":null,\"per_week_text\":null"),
    }
    out.push_str(",\"outlook\":");
    json::push_string(out, outlook);
    let _ = write!(
        out,
        ",\"low_space_now\":{low_now},\"days_until_low\":{},\"days_until_full\":{}}}",
        json_number(days_until_low),
        json_number(days_until_full)
    );
}

/// Appends one followed folder's growth, from its oldest and newest report.
fn folder_trend(out: &mut String, files: &[UsageFile], top: u64) {
    let older = &files[0];
    let newer = &files[files.len() - 1];
    out.push_str("{\"root\":");
    json::push_string(out, &newer.root);
    let _ = write!(
        out,
        ",\"reports\":{},\"older_as_of_unix\":{},\"newer_as_of_unix\":{},\"days_between\":{}",
        files.len(),
        older.as_of_unix,
        newer.as_of_unix,
        (newer.as_of_unix - older.as_of_unix) / SECONDS_PER_DAY
    );
    out.push_str(",\"older_file\":");
    json::push_string(out, &older.path.to_string_lossy());
    out.push_str(",\"newer_file\":");
    json::push_string(out, &newer.path.to_string_lossy());

    let compared = if files.len() < 2 {
        None
    } else {
        diff::compare(&older.path, &newer.path, 0)
            .ok()
            .and_then(|text| json::parse(&text).ok())
    };
    let Some(compared) = compared else {
        out.push_str(",\"status\":");
        json::push_string(
            out,
            if files.len() < 2 {
                "too_little_history"
            } else {
                "not_comparable"
            },
        );
        out.push_str(
            ",\"bytes_before\":null,\"bytes_before_text\":null,\"bytes_after\":null,\
             \"bytes_after_text\":null,\"change_bytes\":null,\"change_text\":null,\"changes\":[]}",
        );
        return;
    };
    out.push_str(",\"status\":");
    json::push_string(
        out,
        compared
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unknown"),
    );
    let total = compared
        .get("totals")
        .and_then(Value::as_list)
        .unwrap_or_default()
        .iter()
        .find(|row| row.get("name").and_then(Value::as_str) == Some("bytes"));
    let before = total
        .and_then(|row| row.get("before"))
        .and_then(Value::as_u64);
    let after = total
        .and_then(|row| row.get("after"))
        .and_then(Value::as_u64);
    for (name, amount) in [("bytes_before", before), ("bytes_after", after)] {
        let _ = write!(out, ",\"{name}\":{},\"{name}_text\":", json_number(amount));
        match amount {
            Some(bytes) => json::push_string(out, &size_text(bytes)),
            None => out.push_str("null"),
        }
    }
    out.push_str(",\"change_bytes\":");
    match (before, after) {
        (Some(before), Some(after)) => {
            let change = i128::from(after) - i128::from(before);
            out.push_str(&change.to_string());
            out.push_str(",\"change_text\":");
            json::push_string(out, &signed_text(change));
        }
        _ => out.push_str("null,\"change_text\":null"),
    }

    // The largest folder movements, as the comparison ordered them.
    let limit = match top {
        0 => usize::MAX,
        top => usize::try_from(top).unwrap_or(usize::MAX),
    };
    out.push_str(",\"changes\":[");
    let folders = compared
        .get("changes")
        .and_then(Value::as_list)
        .unwrap_or_default()
        .iter()
        .filter(|row| row.get("list").and_then(Value::as_str) == Some("folders"))
        .take(limit);
    for (index, row) in folders.enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("\n{\"path\":");
        json::push_string(out, row.get("key").and_then(Value::as_str).unwrap_or(""));
        for member in ["before", "after"] {
            let amount = row.get(member).and_then(Value::as_u64);
            let _ = write!(
                out,
                ",\"{member}\":{},\"{member}_text\":",
                json_number(amount)
            );
            match amount {
                Some(bytes) => json::push_string(out, &size_text(bytes)),
                None => out.push_str("null"),
            }
        }
        let before = row.get("before").and_then(Value::as_u64).unwrap_or(0);
        let after = row.get("after").and_then(Value::as_u64).unwrap_or(0);
        let change = i128::from(after) - i128::from(before);
        let _ = write!(out, ",\"change_bytes\":{change},\"change_text\":");
        json::push_string(out, &signed_text(change));
        out.push_str(",\"direction\":");
        json::push_string(
            out,
            row.get("direction")
                .and_then(Value::as_str)
                .unwrap_or("same"),
        );
        out.push('}');
    }
    out.push_str("]}");
}

// ------------------------------------------------------------- schedule

/// How often the scheduled task runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Every {
    Day,
    Week,
}

pub const DEFAULT_TASK_NAME: &str = "CleanDrive Snapshot";

/// A task's arguments are kept far below what Task Scheduler accepts.
const MAX_TASK_ARGUMENTS: usize = 8000;

const SCHEDULE_NOTE: &str = "The task runs cleandrive snapshot as the current user, only \
while that user is signed in, without elevation, through a console host that shows no \
window. A run missed while the computer was off or asleep happens when it is next on. It \
only adds snapshot files to the history folder. Remove it with cleandrive \
schedule --remove --confirm --json (and --name, if one was given).";

pub struct Schedule {
    pub name: String,
    pub every: Every,
    /// `MON` to `SUN`, for a weekly task.
    pub day: String,
    /// `HH:MM`, 24-hour.
    pub at: String,
    /// Folders to follow, each already accepted.
    pub folders: Vec<String>,
    pub history: Option<PathBuf>,
    pub remove: bool,
    pub confirm: bool,
    /// The executable the task runs.
    pub executable: PathBuf,
}

/// Quotes one argument so that the C runtime reads it back unchanged.
fn quote(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.to_string();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for character in argument.chars() {
        if character == '\\' {
            backslashes += 1;
            continue;
        }
        let repeat = if character == '"' {
            2 * backslashes + 1
        } else {
            backslashes
        };
        out.extend(std::iter::repeat_n('\\', repeat));
        out.push(character);
        backslashes = 0;
    }
    out.extend(std::iter::repeat_n('\\', 2 * backslashes));
    out.push('"');
    out
}

/// The task starts CleanDrive through a console host without a window, so
/// that no terminal opens while a snapshot runs. Task Scheduler expands the
/// variable.
const HEADLESS_HOST: &str = r"%SystemRoot%\System32\conhost.exe";

/// The arguments the task gives the console host.
fn task_arguments(schedule: &Schedule) -> String {
    let mut words = vec![
        "--headless".to_string(),
        quote(&schedule.executable.to_string_lossy()),
        "snapshot".to_string(),
        "--json".to_string(),
    ];
    if let Some(history) = &schedule.history {
        words.push("--history".to_string());
        words.push(quote(&history.to_string_lossy()));
    }
    for folder in &schedule.folders {
        words.push("--folder".to_string());
        words.push(quote(folder));
    }
    words.join(" ")
}

/// The command line the task runs, as one line.
pub fn task_command(schedule: &Schedule) -> String {
    format!("{HEADLESS_HOST} {}", task_arguments(schedule))
}

fn xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The Task Scheduler definition of the task. It runs as the signed-in
/// user without elevation, catches up after the computer was off or
/// asleep, runs on battery, at below-normal priority, never twice at once,
/// and is stopped after two hours.
fn task_xml(schedule: &Schedule) -> String {
    let trigger = match schedule.every {
        Every::Day => "<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>".to_string(),
        Every::Week => {
            let day = match schedule.day.as_str() {
                "MON" => "Monday",
                "TUE" => "Tuesday",
                "WED" => "Wednesday",
                "THU" => "Thursday",
                "FRI" => "Friday",
                "SAT" => "Saturday",
                _ => "Sunday",
            };
            format!(
                "<ScheduleByWeek><WeeksInterval>1</WeeksInterval><DaysOfWeek><{day} /></DaysOfWeek></ScheduleByWeek>"
            )
        }
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Records free space and folder usage for cleandrive trend. Only adds files to its history folder.</Description>
  </RegistrationInfo>
  <Triggers>
    <CalendarTrigger>
      <StartBoundary>2026-01-01T{at}:00</StartBoundary>
      <Enabled>true</Enabled>
      {trigger}
    </CalendarTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT2H</ExecutionTimeLimit>
    <Priority>7</Priority>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>{arguments}</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        at = schedule.at,
        command = xml_text(HEADLESS_HOST),
        arguments = xml_text(&task_arguments(schedule)),
    )
}

/// Writes the task definition to a new file in the temporary folder, as
/// UTF-16 with a byte order mark, which schtasks reads.
fn write_task_file(xml: &str) -> Result<PathBuf, String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.subsec_nanos());
    let path = std::env::temp_dir().join(format!(
        "cleandrive-task-{}-{nanos}.xml",
        std::process::id()
    ));
    let mut bytes = vec![0xff, 0xfe];
    for unit in xml.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| "the task definition could not be written".to_string())?;
    file.write_all(&bytes)
        .and_then(|()| file.flush())
        .map_err(|_| "the task definition could not be written".to_string())?;
    Ok(path)
}

fn schtasks() -> PathBuf {
    let system = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    system.join("System32").join("schtasks.exe")
}

/// Runs schtasks. Returns its exit status and output, read leniently: it
/// writes in the console's code page.
fn run_schtasks(arguments: &[String]) -> Result<(bool, String), String> {
    let output = Command::new(schtasks())
        .args(arguments)
        .output()
        .map_err(|_| "schtasks.exe could not be started".to_string())?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok((output.status.success(), text))
}

/// The command and arguments of an existing task, or `None` when there is
/// no task of that name.
fn existing_task(name: &str) -> Result<Option<(String, String)>, String> {
    let (found, xml) = run_schtasks(&[
        "/Query".to_string(),
        "/TN".to_string(),
        name.to_string(),
        "/XML".to_string(),
    ])?;
    if !found {
        return Ok(None);
    }
    let element = |tag: &str| {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        xml.find(&open)
            .and_then(|start| {
                let rest = &xml[start + open.len()..];
                rest.find(&close).map(|end| rest[..end].to_string())
            })
            .map(|text| {
                text.replace("&quot;", "\"")
                    .replace("&apos;", "'")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&")
            })
            .unwrap_or_default()
    };
    Ok(Some((element("Command"), element("Arguments"))))
}

/// Whether a task's action is a CleanDrive snapshot, started directly or
/// through the windowless console host.
fn is_snapshot_task(command: &str, arguments: &str) -> bool {
    let is_program = |path: &str, name: &str| {
        let path = path.trim_matches('"').to_lowercase();
        path == name || path.ends_with(&format!("\\{name}"))
    };
    let (program, arguments) = if is_program(command, "conhost.exe") {
        let Some(rest) = arguments.trim_start().strip_prefix("--headless ") else {
            return false;
        };
        let rest = rest.trim_start();
        // The first word is the program, quoted when it holds a space.
        let end = match rest.strip_prefix('"') {
            Some(quoted) => quoted.find('"').map(|end| end + 2),
            None => rest.find(' ').or(Some(rest.len())),
        };
        let Some(end) = end.filter(|end| *end <= rest.len()) else {
            return false;
        };
        (&rest[..end], &rest[end..])
    } else {
        (command, arguments)
    };
    is_program(program, "cleandrive.exe") && arguments.trim_start().starts_with("snapshot ")
}

/// Creates or removes the scheduled task, or only says what would happen.
pub fn schedule(request: &Schedule) -> Result<String, String> {
    let command = task_command(request);
    if !request.remove && task_arguments(request).chars().count() > MAX_TASK_ARGUMENTS {
        return Err("the task's command would be too long; follow fewer folders".to_string());
    }
    let existing = existing_task(&request.name)?;
    let ours = existing
        .as_ref()
        .is_some_and(|(program, arguments)| is_snapshot_task(program, arguments));

    let arguments: Vec<String> = if request.remove {
        if existing.is_none() {
            return Err("there is no scheduled task with that name".to_string());
        }
        if !ours {
            return Err(
                "the scheduled task with that name does not run cleandrive snapshot, so it is \
                 left alone"
                    .to_string(),
            );
        }
        ["/Delete", "/TN", &request.name, "/F"]
            .map(str::to_string)
            .to_vec()
    } else {
        if existing.is_some() {
            return Err(
                "a scheduled task with that name exists; remove it first with --remove, or \
                 choose another --name"
                    .to_string(),
            );
        }
        // The definition file is named here and written only on --confirm.
        ["/Create", "/TN", &request.name, "/XML", "<definition>"]
            .map(str::to_string)
            .to_vec()
    };

    let done = if request.confirm {
        let definition = if request.remove {
            None
        } else {
            Some(write_task_file(&task_xml(request))?)
        };
        let mut arguments = arguments.clone();
        if let Some(file) = &definition {
            arguments[4] = file.to_string_lossy().into_owned();
        }
        let outcome = run_schtasks(&arguments);
        if let Some(file) = &definition {
            // The definition is CleanDrive's own temporary file.
            let _ = fs::remove_file(file);
        }
        let (succeeded, output) = outcome?;
        if !succeeded {
            let first = output
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("no message");
            return Err(format!("schtasks refused: {first}"));
        }
        true
    } else {
        false
    };

    let mut out = String::with_capacity(2048);
    out.push_str("{\"schema\":1,\"command\":\"schedule\",\"action\":");
    json::push_string(&mut out, if request.remove { "remove" } else { "create" });
    let _ = write!(out, ",\"dry_run\":{},\"done\":{done}", !request.confirm);
    out.push_str(",\n\"name\":");
    json::push_string(&mut out, &request.name);
    out.push_str(",\"every\":");
    json::push_string(
        &mut out,
        match request.every {
            Every::Day => "day",
            Every::Week => "week",
        },
    );
    out.push_str(",\"day\":");
    if request.every == Every::Week {
        json::push_string(&mut out, &request.day);
    } else {
        out.push_str("null");
    }
    out.push_str(",\"at\":");
    json::push_string(&mut out, &request.at);
    out.push_str(",\n\"task_command\":");
    if request.remove {
        let (program, arguments) = existing.clone().unwrap_or_default();
        json::push_string(&mut out, &format!("{} {arguments}", quote(&program)));
    } else {
        json::push_string(&mut out, &command);
    }
    let _ = write!(out, ",\"existed_before\":{}", existing.is_some());
    if !request.remove {
        out.push_str(
            ",\n\"settings\":{\"runs_as\":\"the signed-in user, without elevation\",\
             \"window\":false,\"catches_up_after_a_missed_run\":true,\"runs_on_battery\":true,\
             \"priority\":\"below normal\",\"time_limit_hours\":2,\"overlapping_runs\":false}",
        );
    }
    out.push_str(",\n\"schtasks\":[");
    for (index, argument) in arguments.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        json::push_string(&mut out, argument);
    }
    out.push_str("],\n\"note\":");
    json::push_string(&mut out, SCHEDULE_NOTE);
    out.push_str("}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_arguments_as_the_c_runtime_reads_them() {
        assert_eq!(quote("plain"), "plain");
        assert_eq!(quote(r"D:\"), r"D:\");
        assert_eq!(
            quote(r"C:\Program Files\x.exe"),
            r#""C:\Program Files\x.exe""#
        );
        assert_eq!(quote(r"D:\My Files\"), r#""D:\My Files\\""#);
        assert_eq!(quote(""), r#""""#);
    }

    #[test]
    fn slugs_are_short_safe_and_distinct() {
        let first = slug(r"D:\work\site");
        assert!(first.starts_with("d-work-site-"), "{first}");
        assert_eq!(first.len(), "d-work-site-".len() + 8);
        assert_ne!(slug(r"D:\work\site"), slug(r"D:\work\site2"));
        assert_eq!(slug(r"D:\Work\Site"), slug(r"d:\work\site"));
        assert!(slug(r"D:\").starts_with("d-"));
    }

    #[test]
    fn signed_sizes_read_naturally() {
        assert_eq!(signed_text(0), "0 B");
        assert_eq!(signed_text(2048), "+2.0 KB");
        assert_eq!(signed_text(-2048), "-2.0 KB");
    }

    #[test]
    fn only_snapshot_tasks_count_as_ours() {
        assert!(is_snapshot_task(
            r#""C:\tools\cleandrive.exe""#,
            "snapshot --json"
        ));
        assert!(!is_snapshot_task(r"C:\tools\other.exe", "snapshot --json"));
        assert!(!is_snapshot_task(r"C:\tools\cleandrive.exe", "apply x"));
        assert!(is_snapshot_task(
            r"%SystemRoot%\System32\conhost.exe",
            r#"--headless "C:\my tools\cleandrive.exe" snapshot --json"#
        ));
        assert!(is_snapshot_task(
            r"C:\Windows\System32\conhost.exe",
            r"--headless C:\tools\cleandrive.exe snapshot --json --folder D:\"
        ));
        assert!(!is_snapshot_task(
            r"C:\Windows\System32\conhost.exe",
            r"--headless C:\tools\other.exe snapshot --json"
        ));
        assert!(!is_snapshot_task(
            r"C:\Windows\System32\conhost.exe",
            r"C:\tools\cleandrive.exe snapshot --json"
        ));
    }
}
