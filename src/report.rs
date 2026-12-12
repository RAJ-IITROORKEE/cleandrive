//! Renders a scan as one JSON document.
//!
//! The document is written by hand to keep the program free of third-party
//! crates. Every string goes through `Json::string`, which escapes quotes,
//! backslashes and all control characters, because file names are untrusted.
//!
//! Layout: one top-level member per line and one target per line, so the
//! report stays compact for an agent and still reads well in a terminal.

use std::fmt::Write as _;

use crate::rules::{self, Rule};
use crate::walk::{Limits, Outcome, Target};

const CAUTION: &str = "Targets are matched by folder name only. A match is a candidate for \
review, not proof that removing it is safe. Sizes are logical bytes of the files seen, not a \
promise of space that would be freed. Nothing was changed.";

pub fn dev_scan(root: &str, limits: &Limits, outcome: Outcome) -> String {
    let Outcome {
        mut targets,
        tally,
        entry_limit_reached,
    } = outcome;

    // Largest first; equal sizes in path order so the report is repeatable.
    targets.sort_unstable_by(|left, right| {
        right
            .logical_bytes
            .cmp(&left.logical_bytes)
            .then_with(|| left.path.cmp(&right.path))
    });

    let mut rows = Json::with_capacity(targets.len() * 160);
    let mut reported = 0_u64;
    let mut unrepresentable = 0_u64;
    let mut total_bytes = 0_u64;
    let mut total_files = 0_u64;
    let mut all_exact = true;
    let mut used: Vec<&'static Rule> = Vec::new();

    for target in &targets {
        // A path that is not valid Unicode cannot be written exactly. It is
        // counted as an error instead of being altered silently.
        let Some(path) = target.path.to_str() else {
            unrepresentable += 1;
            continue;
        };
        if reported > 0 {
            rows.raw(",\n");
        }
        rows.target(path, target);
        reported += 1;

        total_files = total_files.saturating_add(target.files);
        total_bytes = total_bytes
            .checked_add(target.logical_bytes)
            .unwrap_or_else(|| {
                all_exact = false;
                u64::MAX
            });
        all_exact &= target.complete;
        if !used.iter().any(|rule| std::ptr::eq(*rule, target.rule)) {
            used.push(target.rule);
        }
    }

    let failures = tally.access_denied
        + tally.disappeared
        + tally.other_errors
        + tally.unvisited_directories
        + unrepresentable;
    let complete = all_exact && failures == 0 && !entry_limit_reached;

    let mut json = Json::with_capacity(rows.text.len() + 1024);
    json.raw("{\"schema\":1,\"command\":\"dev scan\",\"status\":");
    json.string(if complete { "complete" } else { "partial" });
    json.raw(",\n\"root\":");
    json.string(root);
    json.raw(",\"max_depth\":");
    json.number(u64::from(limits.max_depth));
    json.raw(",\"max_entries\":");
    json.number(limits.max_entries);
    json.raw(",\n\"totals\":{\"targets\":");
    json.number(reported);
    json.raw(",\"logical_bytes\":");
    json.number(total_bytes);
    json.raw(",\"files\":");
    json.number(total_files);
    json.raw("},\n\"targets\":[");
    if reported > 0 {
        json.raw("\n");
        json.raw(&rows.text);
        json.raw("\n");
    }
    json.raw("],\n\"rules\":{");
    let mut first_rule = true;
    for rule in rules::all().filter(|rule| used.iter().any(|seen| std::ptr::eq(*seen, *rule))) {
        json.raw(if first_rule { "\n" } else { ",\n" });
        first_rule = false;
        json.rule(rule);
    }
    if !first_rule {
        json.raw("\n");
    }
    json.raw("},\n\"visited\":{\"directories\":");
    json.number(tally.directories);
    json.raw(",\"entries\":");
    json.number(tally.entries);
    json.raw("},\n\"pruned\":{\"links\":");
    json.number(tally.links);
    json.raw(",\"not_local\":");
    json.number(tally.not_local);
    json.raw(",\"version_control\":");
    json.number(tally.version_control);
    json.raw(",\"beyond_depth\":");
    json.number(tally.beyond_depth);
    json.raw("},\n\"errors\":{\"access_denied\":");
    json.number(tally.access_denied);
    json.raw(",\"disappeared\":");
    json.number(tally.disappeared);
    json.raw(",\"other\":");
    json.number(tally.other_errors);
    json.raw(",\"unrepresentable_paths\":");
    json.number(unrepresentable);
    json.raw(",\"unvisited_directories\":");
    json.number(tally.unvisited_directories);
    json.raw("},\n\"entry_limit_reached\":");
    json.boolean(entry_limit_reached);
    json.raw(",\n\"caution\":");
    json.string(CAUTION);
    json.raw("}\n");
    json.text
}

struct Json {
    text: String,
}

impl Json {
    fn with_capacity(bytes: usize) -> Self {
        Json {
            text: String::with_capacity(bytes),
        }
    }

    /// Appends JSON syntax that is fixed in this file.
    fn raw(&mut self, syntax: &str) {
        self.text.push_str(syntax);
    }

    fn number(&mut self, value: u64) {
        // Writing to a `String` cannot fail.
        let _ = write!(self.text, "{value}");
    }

    fn boolean(&mut self, value: bool) {
        self.text.push_str(if value { "true" } else { "false" });
    }

    /// Appends any text as a JSON string.
    fn string(&mut self, value: &str) {
        self.text.push('"');
        for character in value.chars() {
            match character {
                '"' => self.text.push_str("\\\""),
                '\\' => self.text.push_str("\\\\"),
                '\n' => self.text.push_str("\\n"),
                '\r' => self.text.push_str("\\r"),
                '\t' => self.text.push_str("\\t"),
                control if control.is_control() => {
                    // Every control character is in the Basic Multilingual
                    // Plane, so one four-digit escape is always enough.
                    let _ = write!(self.text, "\\u{:04x}", u32::from(control));
                }
                other => self.text.push(other),
            }
        }
        self.text.push('"');
    }

    fn target(&mut self, path: &str, target: &Target) {
        self.raw("{\"path\":");
        self.string(path);
        self.raw(",\"size\":");
        self.number(target.logical_bytes);
        self.raw(",\"files\":");
        self.number(target.files);
        self.raw(",\"rule\":");
        self.string(target.rule.id);
        self.raw(",\"complete\":");
        self.boolean(target.complete);
        self.raw("}");
    }

    fn rule(&mut self, rule: &Rule) {
        self.string(rule.id);
        self.raw(":{\"category\":");
        self.string(rule.category.as_str());
        self.raw(",\"description\":");
        self.string(rule.description);
        self.raw(",\"regenerate\":");
        self.string(rule.regenerate);
        self.raw("}");
    }
}
