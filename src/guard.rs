//! Guard: whether a drive still has the free space an agent needs before it
//! writes more, as an exit status a hook can act on.
//!
//! It reads the free space of the named drives, compares it with a
//! threshold, and adds the fill rate from the snapshot history when there
//! is one. It reads nothing else and changes nothing.

use std::fmt::Write as _;
use std::path::Path;

use crate::history;
use crate::json;
use crate::report::size_text;
use crate::volume::{DriveKind, Volume};

const GIB: u64 = 1024 * 1024 * 1024;

/// How the threshold is set.
#[derive(Clone, Copy)]
pub struct Rule {
    pub min_free_gb: Option<u64>,
    pub min_free_percent: Option<u64>,
    /// A drive expected to run low within this many days gets a warning.
    pub warn_days: u64,
}

impl Rule {
    /// The free bytes a drive of `total` bytes must keep. Without a given
    /// threshold, the point below which `volumes` reports low space.
    fn required(self, total: u64, default: u64) -> u64 {
        if self.min_free_gb.is_none() && self.min_free_percent.is_none() {
            return default;
        }
        let by_size = self.min_free_gb.map_or(0, |gb| gb.saturating_mul(GIB));
        let by_share = self.min_free_percent.map_or(0, |percent| {
            u64::try_from(u128::from(total) * u128::from(percent) / 100).unwrap_or(u64::MAX)
        });
        by_size.max(by_share)
    }
}

/// One drive as the guard sees it.
pub struct Checked {
    pub known: bool,
    pub ok: bool,
    pub warning: Option<String>,
    pub problem: Option<String>,
    row: String,
}

/// Checks each drive letter in `letters` against `rule`. `history` is the
/// snapshot folder, when there is one.
pub fn check(
    letters: &[u8],
    volumes: &[Volume],
    rule: Rule,
    history: Option<&Path>,
    as_of_unix: u64,
) -> Vec<Checked> {
    letters
        .iter()
        .map(|letter| {
            let root = format!("{}:\\", char::from(*letter));
            let volume = volumes.iter().find(|volume| volume.letter == *letter);
            let space = volume
                .filter(|volume| volume.kind == DriveKind::Fixed)
                .and_then(|volume| volume.space);
            let Some(space) = space else {
                let kind = volume.map_or("not in use", |volume| volume.kind.as_str());
                let mut row = String::from("{\"root\":");
                json::push_string(&mut row, &root);
                row.push_str(",\"kind\":");
                json::push_string(&mut row, kind);
                row.push_str(",\"ok\":null,\"reason\":");
                json::push_string(
                    &mut row,
                    "only the free space of a fixed drive is known; this one was not checked",
                );
                row.push('}');
                return Checked {
                    known: false,
                    ok: true,
                    warning: None,
                    problem: None,
                    row,
                };
            };

            let (snapshots, fit) = match history {
                Some(folder) => history::drive_fit(
                    folder,
                    90,
                    &root,
                    (as_of_unix, space.total_bytes, space.available_bytes),
                ),
                None => (0, history::drive_fit_now(space.total_bytes, space.available_bytes)),
            };
            let required = rule.required(space.total_bytes, fit.low_mark);
            let ok = space.available_bytes >= required;
            let short_by = required.saturating_sub(space.available_bytes);
            let rate = fit
                .per_day
                .filter(|per_day| *per_day < 0.0)
                .map(|per_day| history::signed_text(per_day.round() as i128));

            let problem = (!ok).then(|| {
                let mut text = format!(
                    "{root} has {} free, below the {} this guard requires",
                    size_text(space.available_bytes),
                    size_text(required)
                );
                if let Some(rate) = &rate {
                    let _ = write!(text, " and is filling at {} a day", rate.trim_start_matches('-'));
                }
                text
            });
            let warning = match (ok, fit.days_until_low) {
                (true, Some(days)) if days <= rule.warn_days && !fit.low_now => Some(format!(
                    "{root} has {} free and, at its rate of the last weeks, runs low in about {days} day{}",
                    size_text(space.available_bytes),
                    if days == 1 { "" } else { "s" }
                )),
                _ => None,
            };

            let mut row = String::with_capacity(512);
            row.push_str("{\"root\":");
            json::push_string(&mut row, &root);
            let _ = write!(
                row,
                ",\"kind\":\"fixed\",\"total_bytes\":{},\"available_bytes\":{},\"available_text\":",
                space.total_bytes, space.available_bytes
            );
            json::push_string(&mut row, &size_text(space.available_bytes));
            let _ = write!(row, ",\"required_bytes\":{required},\"required_text\":");
            json::push_string(&mut row, &size_text(required));
            let _ = write!(row, ",\"ok\":{ok},\"short_by_bytes\":{short_by},\"short_by_text\":");
            json::push_string(&mut row, &size_text(short_by));
            let _ = write!(row, ",\"snapshots_used\":{snapshots},\"per_day_text\":");
            match fit.per_day {
                Some(per_day) => {
                    json::push_string(&mut row, &history::signed_text(per_day.round() as i128));
                }
                None => row.push_str("null"),
            }
            row.push_str(",\"outlook\":");
            json::push_string(&mut row, fit.outlook);
            let number = |value: Option<u64>| value.map_or("null".to_string(), |v| v.to_string());
            let _ = write!(
                row,
                ",\"days_until_low\":{},\"days_until_full\":{}}}",
                number(fit.days_until_low),
                number(fit.days_until_full)
            );
            Checked {
                known: true,
                ok,
                warning,
                problem,
                row,
            }
        })
        .collect()
}

const ADVICE: &str = "Ask the user before writing anything large there. cleandrive caches --json \
and cleandrive dev scan <folder> --json show what could be freed; never delete anything without \
the user.";

/// The line an agent reads when a drive is short of space, or `None`.
pub fn message(checked: &[Checked]) -> Option<String> {
    let problems: Vec<&str> = checked
        .iter()
        .filter_map(|drive| drive.problem.as_deref())
        .collect();
    (!problems.is_empty()).then(|| format!("Low disk space: {}. {ADVICE}", problems.join("; ")))
}

/// The line an agent reads when a drive will soon be short, or `None`.
pub fn warning(checked: &[Checked]) -> Option<String> {
    let warnings: Vec<&str> = checked
        .iter()
        .filter_map(|drive| drive.warning.as_deref())
        .collect();
    (!warnings.is_empty()).then(|| format!("Disk space warning: {}. {ADVICE}", warnings.join("; ")))
}

/// The JSON report of a check.
pub fn report(checked: &[Checked], rule: Rule, as_of_unix: u64, history: Option<&Path>) -> String {
    let ok = checked.iter().all(|drive| drive.ok);
    let complete = checked.iter().all(|drive| drive.known);
    let mut out = String::with_capacity(2048);
    out.push_str("{\"schema\":1,\"command\":\"guard\",\"status\":");
    json::push_string(&mut out, if complete { "complete" } else { "partial" });
    let _ = write!(out, ",\"ok\":{ok},\"as_of_unix\":{as_of_unix}");
    let number = |value: Option<u64>| value.map_or("null".to_string(), |v| v.to_string());
    let _ = write!(
        out,
        ",\n\"rule\":{{\"min_free_gb\":{},\"min_free_percent\":{},\"low_space_default\":{},\"warn_days\":{}}}",
        number(rule.min_free_gb),
        number(rule.min_free_percent),
        rule.min_free_gb.is_none() && rule.min_free_percent.is_none(),
        rule.warn_days
    );
    out.push_str(",\"history\":");
    match history {
        Some(folder) => json::push_string(&mut out, &folder.to_string_lossy()),
        None => out.push_str("null"),
    }
    out.push_str(",\n\"drives\":[");
    for (index, drive) in checked.iter().enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str(&drive.row);
    }
    out.push_str("\n],\n\"message\":");
    match message(checked) {
        Some(text) => json::push_string(&mut out, &text),
        None => out.push_str("null"),
    }
    out.push_str(",\"warning\":");
    match warning(checked) {
        Some(text) => json::push_string(&mut out, &text),
        None => out.push_str("null"),
    }
    out.push_str(",\n\"note\":");
    json::push_string(
        &mut out,
        "Exit status 4 means a drive is below the threshold. The rate comes from the snapshots \
         of the last 90 days and this reading; without snapshots it is unknown. Nothing was \
         changed.",
    );
    out.push_str("}\n");
    out
}
