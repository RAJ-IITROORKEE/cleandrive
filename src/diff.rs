//! Compares two saved reports of the same command about the same folder
//! or drive, and says what grew and what shrank between them.
//!
//! The reports are read as data. Nothing in them is trusted beyond their
//! shape: a file that is not a CleanDrive report, or two reports that are
//! not about the same thing, are refused.

use std::fs;
use std::path::Path;

use crate::json::{self, Value};
use crate::report::size_text;

/// A saved report is never larger than this; a bigger file is refused
/// unread.
const MAX_REPORT_BYTES: u64 = 64 * 1024 * 1024;

const SECONDS_PER_DAY: u64 = 86_400;

const NOTE: &str = "Only what both reports list can be compared. A row that appeared may \
have existed before, below the cut of the older report's list, and a row that disappeared \
may still exist, below the cut of the newer one. Save reports with the same options, and a \
larger --top, to compare more rows. Nothing was changed.";

/// One list of a report whose rows are compared by a key.
struct List {
    /// The name the comparison gives the list.
    name: &'static str,
    /// The member of the report that holds the rows.
    member: &'static str,
    /// The member of a row that identifies it. Empty when `member` is an
    /// object whose member names are the keys.
    key: &'static str,
    size: &'static str,
}

/// What can be compared in the report of one command.
struct Shape {
    command: &'static str,
    /// The member that says what was scanned.
    subject: &'static str,
    /// Names for the totals, and where each is found.
    totals: &'static [(&'static str, &'static [&'static str])],
    lists: &'static [List],
}

const fn list(
    name: &'static str,
    member: &'static str,
    key: &'static str,
    size: &'static str,
) -> List {
    List {
        name,
        member,
        key,
        size,
    }
}

static SHAPES: [Shape; 5] = [
    Shape {
        command: "usage",
        subject: "root",
        totals: &[
            ("bytes", &["totals", "bytes"]),
            ("stale_bytes", &["stale_totals", "bytes"]),
        ],
        lists: &[
            list("folders", "folders", "path", "size"),
            list("by_category", "by_category", "", "bytes"),
        ],
    },
    Shape {
        command: "dev scan",
        subject: "root",
        totals: &[
            ("leftover_bytes", &["totals", "logical_bytes"]),
            ("tier1_bytes", &["totals", "tier1_bytes"]),
        ],
        lists: &[
            list("targets", "targets", "path", "size"),
            list("by_rule", "by_rule", "", "bytes"),
        ],
    },
    Shape {
        command: "projects",
        subject: "root",
        totals: &[
            ("bytes", &["totals", "bytes"]),
            ("leftover_bytes", &["totals", "leftover_bytes"]),
        ],
        lists: &[
            list("projects", "projects", "path", "size"),
            list("project_leftovers", "projects", "path", "leftover_bytes"),
        ],
    },
    Shape {
        command: "caches",
        subject: "user_profile",
        totals: &[
            ("cache_bytes", &["totals", "cache_bytes"]),
            ("tool_folder_bytes", &["totals", "tool_folder_bytes"]),
        ],
        lists: &[
            list("caches", "caches", "id", "size"),
            list("tool_folders", "tool_folders", "id", "size"),
        ],
    },
    Shape {
        command: "duplicates",
        subject: "root",
        totals: &[("wasted_bytes", &["totals", "wasted_bytes"])],
        lists: &[list("groups", "groups", "sha256", "wasted_bytes")],
    },
];

struct Change {
    list: &'static str,
    key: String,
    before: Option<u64>,
    after: Option<u64>,
}

impl Change {
    /// How many bytes the row moved by.
    fn amount(&self) -> u64 {
        self.before.unwrap_or(0).abs_diff(self.after.unwrap_or(0))
    }

    fn direction(&self) -> &'static str {
        match (self.before, self.after) {
            (None, _) => "appeared",
            (_, None) => "disappeared",
            (Some(before), Some(after)) if after > before => "grew",
            (Some(before), Some(after)) if after < before => "shrank",
            _ => "same",
        }
    }
}

/// Compares the report in `older` with the one in `newer`. `top` is how
/// many changes are listed; zero lists all. On refusal, says why.
pub fn compare(older: &Path, newer: &Path, top: u64) -> Result<String, String> {
    let before = read(older).map_err(|reason| format!("the older report {reason}"))?;
    let after = read(newer).map_err(|reason| format!("the newer report {reason}"))?;

    let shape = SHAPES
        .iter()
        .find(|shape| text_member(&before, "command") == Some(shape.command))
        .ok_or("the older report is not a report that can be compared")?;
    if text_member(&after, "command") != Some(shape.command) {
        return Err("the two reports are not from the same command".to_string());
    }
    let (Some(subject_before), Some(subject_after)) = (
        text_member(&before, shape.subject),
        text_member(&after, shape.subject),
    ) else {
        return Err("a report does not say what it scanned".to_string());
    };
    // Windows paths do not differ by letter case.
    if subject_before.to_lowercase() != subject_after.to_lowercase() {
        return Err("the two reports are not about the same folder or drive".to_string());
    }
    let moment = |report: &Value| report.get("as_of_unix").and_then(Value::as_u64);
    let (Some(moment_before), Some(moment_after)) = (moment(&before), moment(&after)) else {
        return Err("a report does not say when it was made".to_string());
    };
    if moment_after < moment_before {
        return Err("the first report must be the older one".to_string());
    }

    let mut changes = Vec::new();
    let mut unchanged = 0_u64;
    for list in shape.lists {
        let older_rows = rows(&before, list);
        let newer_rows = rows(&after, list);
        for (key, size) in &older_rows {
            let now = newer_rows
                .iter()
                .find(|(other, _)| other == key)
                .map(|(_, size)| *size);
            if now == Some(*size) {
                unchanged += 1;
            } else {
                changes.push(Change {
                    list: list.name,
                    key: key.clone(),
                    before: Some(*size),
                    after: now,
                });
            }
        }
        for (key, size) in &newer_rows {
            if !older_rows.iter().any(|(other, _)| other == key) {
                changes.push(Change {
                    list: list.name,
                    key: key.clone(),
                    before: None,
                    after: Some(*size),
                });
            }
        }
    }
    // The largest movement first, then in a fixed order.
    changes.sort_by(|left, right| {
        right
            .amount()
            .cmp(&left.amount())
            .then_with(|| left.list.cmp(right.list))
            .then_with(|| left.key.cmp(&right.key))
    });

    let limit = match top {
        0 => usize::MAX,
        top => usize::try_from(top).unwrap_or(usize::MAX),
    };
    let complete = [&before, &after]
        .iter()
        .all(|report| text_member(report, "status") == Some("complete"));

    let mut out = String::with_capacity(8 * 1024);
    out.push_str("{\"schema\":1,\"command\":\"diff\",\"status\":");
    json::push_string(&mut out, if complete { "complete" } else { "partial" });
    out.push_str(",\n\"compared\":");
    json::push_string(&mut out, shape.command);
    out.push_str(",\"subject\":");
    json::push_string(&mut out, subject_after);
    out.push_str(",\"top\":");
    out.push_str(&top.to_string());
    for (name, report, moment) in [
        ("older", &before, moment_before),
        ("newer", &after, moment_after),
    ] {
        out.push_str(",\n\"");
        out.push_str(name);
        out.push_str("\":{\"as_of_unix\":");
        out.push_str(&moment.to_string());
        out.push_str(",\"status\":");
        json::push_string(&mut out, text_member(report, "status").unwrap_or("unknown"));
        out.push('}');
    }
    out.push_str(",\n\"days_between\":");
    out.push_str(&((moment_after - moment_before) / SECONDS_PER_DAY).to_string());

    out.push_str(",\n\"totals\":[");
    let mut first = true;
    for (name, keys) in shape.totals {
        let amount = |report: &Value| report.at(keys).and_then(Value::as_u64);
        let (Some(was), Some(is)) = (amount(&before), amount(&after)) else {
            continue;
        };
        out.push_str(if first { "\n" } else { ",\n" });
        first = false;
        out.push_str("{\"name\":");
        json::push_string(&mut out, name);
        movement(&mut out, Some(was), Some(is));
        out.push('}');
    }
    out.push_str(if first { "]" } else { "\n]" });

    out.push_str(",\n\"changes\":[");
    for (index, change) in changes.iter().take(limit).enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str("{\"list\":");
        json::push_string(&mut out, change.list);
        out.push_str(",\"key\":");
        json::push_string(&mut out, &change.key);
        movement(&mut out, change.before, change.after);
        out.push('}');
    }
    out.push_str(if changes.is_empty() { "]" } else { "\n]" });
    out.push_str(",\n\"omitted\":{\"changes\":");
    out.push_str(&changes.len().saturating_sub(limit).to_string());
    out.push_str("},\n\"unchanged\":");
    out.push_str(&unchanged.to_string());
    out.push_str(",\n\"note\":");
    json::push_string(&mut out, NOTE);
    out.push_str("}\n");
    Ok(out)
}

/// A member of a report that holds text.
fn text_member<'a>(report: &'a Value, name: &str) -> Option<&'a str> {
    report.get(name).and_then(Value::as_str)
}

/// Appends `before`, `after`, `change` and `direction`, with texts.
fn movement(out: &mut String, before: Option<u64>, after: Option<u64>) {
    let change = Change {
        list: "",
        key: String::new(),
        before,
        after,
    };
    for (name, amount) in [("before", before), ("after", after)] {
        out.push_str(",\"");
        out.push_str(name);
        out.push_str("\":");
        match amount {
            Some(bytes) => {
                out.push_str(&bytes.to_string());
                out.push_str(",\"");
                out.push_str(name);
                out.push_str("_text\":");
                json::push_string(out, &size_text(bytes));
            }
            None => {
                out.push_str("null,\"");
                out.push_str(name);
                out.push_str("_text\":null");
            }
        }
    }
    let grew = after.unwrap_or(0) >= before.unwrap_or(0);
    let sign = match change.amount() {
        0 => "",
        _ if grew => "+",
        _ => "-",
    };
    out.push_str(",\"change\":");
    out.push_str(&change.amount().to_string());
    out.push_str(",\"change_text\":");
    json::push_string(out, &format!("{sign}{}", size_text(change.amount())));
    out.push_str(",\"direction\":");
    json::push_string(out, change.direction());
}

/// The key and size of every row of one list. Rows without a usable key
/// or size are left out.
fn rows(report: &Value, list: &List) -> Vec<(String, u64)> {
    let Some(holder) = report.get(list.member) else {
        return Vec::new();
    };
    let size = |row: &Value| row.get(list.size).and_then(Value::as_u64);
    if list.key.is_empty() {
        holder
            .members()
            .unwrap_or_default()
            .iter()
            .filter_map(|(name, row)| Some((name.clone(), size(row)?)))
            .collect()
    } else {
        holder
            .as_list()
            .unwrap_or_default()
            .iter()
            .filter_map(|row| {
                let key = row.get(list.key).and_then(Value::as_str)?;
                Some((key.to_string(), size(row)?))
            })
            .collect()
    }
}

/// Reads one saved report. The reason for a refusal continues the words
/// "the older report" or "the newer report".
fn read(path: &Path) -> Result<Value, &'static str> {
    let metadata = fs::metadata(path).map_err(|_| "could not be found or read")?;
    if !metadata.is_file() {
        return Err("is not a file");
    }
    if metadata.len() > MAX_REPORT_BYTES {
        return Err("is larger than any report CleanDrive writes");
    }
    let bytes = fs::read(path).map_err(|_| "could not be found or read")?;
    let text = decode(&bytes).ok_or("is not text in UTF-8 or UTF-16")?;
    let report = json::parse(&text).map_err(|_| "is not valid JSON")?;
    if report.get("schema").and_then(Value::as_u64) != Some(1) {
        return Err("is not a CleanDrive report of schema 1");
    }
    Ok(report)
}

/// UTF-8 with or without a byte order mark, or UTF-16 little-endian with
/// one, which is what Windows PowerShell writes for `> file`.
fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        if rest.len() % 2 != 0 {
            return None;
        }
        return String::from_utf16(&units).ok();
    }
    let rest = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    String::from_utf8(rest.to_vec()).ok()
}
