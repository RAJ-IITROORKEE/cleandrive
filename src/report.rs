//! Renders results as one JSON document.
//!
//! The documents are written by hand to keep the program free of third-party
//! crates. Every string goes through `Json::string`, which escapes quotes,
//! backslashes and all control characters, because file names and volume
//! labels are untrusted.
//!
//! Layout: one top-level member per line and one target or volume per line,
//! so a report stays compact for an agent and still reads well in a terminal.

use std::fmt::Write as _;

use crate::rules::{self, Rule};
use crate::tier::{self, Clock, Verdict};
use crate::volume::Volume;
use crate::walk::{Limits, Outcome, Target};

const SCAN_CAUTION: &str = "Targets are matched by folder name. A tier is a review priority \
based on the evidence listed, not proof that removing a target is safe. Sizes are logical \
bytes of the files seen, not a promise of space that would be freed. Nothing was changed.";

const TIER_1: &str = "Regenerable by evidence (a cache, or a manifest sits beside it), no file \
in its project written for inactive_days, and fully read.";
const TIER_2: &str = "Needs a person's review. 'why' lists what kept it out of tier 1.";

const VOLUMES_NOTE: &str = "Only fixed drives are asked for space. available_bytes is what \
this user may use. low_space is true when under 5 percent or under 5 GiB is available.";

/// A volume is short of space below this many available bytes.
const LOW_SPACE_BYTES: u64 = 5 * 1024 * 1024 * 1024;
/// A volume is short of space when less than one part in this many is available.
const LOW_SPACE_FRACTION: u64 = 20;

#[derive(Default)]
struct TierTotal {
    targets: u64,
    bytes: u64,
}

pub fn dev_scan(root: &str, limits: &Limits, clock: &Clock, outcome: Outcome) -> String {
    let Outcome {
        mut targets,
        projects,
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

    let mut rows = Json::with_capacity(targets.len() * 220);
    let mut reported = 0_u64;
    let mut unrepresentable = 0_u64;
    let mut total_bytes = 0_u64;
    let mut total_files = 0_u64;
    let mut tiers = [TierTotal::default(), TierTotal::default()];
    let mut all_exact = true;
    let mut used: Vec<&'static Rule> = Vec::new();

    for target in &targets {
        // A path that is not valid Unicode cannot be written exactly. It is
        // counted as an error instead of being altered silently.
        let Some(path) = target.path.to_str() else {
            unrepresentable += 1;
            continue;
        };
        let verdict = tier::judge(target, &projects[target.project], clock);
        if reported > 0 {
            rows.raw(",\n");
        }
        rows.target(path, target, &verdict);
        reported += 1;

        let tier_total = &mut tiers[usize::from(verdict.tier != 1)];
        tier_total.targets += 1;
        tier_total.bytes = tier_total.bytes.saturating_add(target.logical_bytes);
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

    let mut json = Json::with_capacity(rows.text.len() + 2048);
    json.raw("{\"schema\":1,\"command\":\"dev scan\",\"status\":");
    json.string(if complete { "complete" } else { "partial" });
    json.raw(",\n\"root\":");
    json.string(root);
    json.raw(",\"max_depth\":");
    json.number(u64::from(limits.max_depth));
    json.raw(",\"max_entries\":");
    json.number(limits.max_entries);
    json.raw(",\"inactive_days\":");
    json.number(clock.inactive_days);
    json.raw(",\"as_of_unix\":");
    json.number(clock.as_of_unix);
    json.raw(",\n\"totals\":{\"targets\":");
    json.number(reported);
    json.raw(",\"logical_bytes\":");
    json.number(total_bytes);
    json.raw(",\"files\":");
    json.number(total_files);
    json.raw(",\"tier1_targets\":");
    json.number(tiers[0].targets);
    json.raw(",\"tier1_bytes\":");
    json.number(tiers[0].bytes);
    json.raw(",\"tier2_targets\":");
    json.number(tiers[1].targets);
    json.raw(",\"tier2_bytes\":");
    json.number(tiers[1].bytes);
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
    json.raw("},\n\"tiers\":{\"1\":");
    json.string(TIER_1);
    json.raw(",\"2\":");
    json.string(TIER_2);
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
    json.raw(",\"protected\":");
    json.number(tally.protected);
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
    json.string(SCAN_CAUTION);
    json.raw("}\n");
    json.text
}

pub fn volumes(volumes: &[Volume]) -> String {
    let unreadable = volumes
        .iter()
        .filter(|volume| volume.kind == crate::volume::DriveKind::Fixed && volume.space.is_none())
        .count();

    let mut json = Json::with_capacity(volumes.len() * 200 + 512);
    json.raw("{\"schema\":1,\"command\":\"volumes\",\"status\":");
    json.string(if unreadable == 0 {
        "complete"
    } else {
        "partial"
    });
    json.raw(",\n\"volumes\":[");
    for (index, volume) in volumes.iter().enumerate() {
        json.raw(if index == 0 { "\n" } else { ",\n" });
        json.volume(volume);
    }
    if !volumes.is_empty() {
        json.raw("\n");
    }
    json.raw("],\n\"unreadable_volumes\":");
    json.number(u64::try_from(unreadable).unwrap_or(u64::MAX));
    json.raw(",\n\"note\":");
    json.string(VOLUMES_NOTE);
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

    fn number_or_null(&mut self, value: Option<u64>) {
        match value {
            Some(value) => self.number(value),
            None => self.raw("null"),
        }
    }

    fn string_or_null(&mut self, value: Option<&str>) {
        match value {
            Some(value) => self.string(value),
            None => self.raw("null"),
        }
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

    fn target(&mut self, path: &str, target: &Target, verdict: &Verdict) {
        self.raw("{\"path\":");
        self.string(path);
        self.raw(",\"size\":");
        self.number(target.logical_bytes);
        self.raw(",\"files\":");
        self.number(target.files);
        self.raw(",\"rule\":");
        self.string(target.rule.id);
        self.raw(",\"tier\":");
        self.number(u64::from(verdict.tier));
        self.raw(",\"why\":[");
        for (index, reason) in verdict.why.iter().enumerate() {
            if index > 0 {
                self.raw(",");
            }
            self.string(reason);
        }
        self.raw("],\"idle_days\":");
        self.number_or_null(verdict.idle_days);
        self.raw(",\"manifest\":");
        self.string_or_null(verdict.manifest);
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

    fn volume(&mut self, volume: &Volume) {
        let root = [char::from(volume.letter), ':', '\\'];
        self.raw("{\"root\":");
        self.string(&String::from_iter(root));
        self.raw(",\"kind\":");
        self.string(volume.kind.as_str());
        if volume.kind != crate::volume::DriveKind::Fixed {
            self.raw("}");
            return;
        }

        self.raw(",\"label\":");
        self.string_or_null(volume.label.as_deref());
        self.raw(",\"file_system\":");
        self.string_or_null(volume.file_system.as_deref());
        let space = volume.space;
        self.raw(",\"total_bytes\":");
        self.number_or_null(space.map(|space| space.total_bytes));
        self.raw(",\"free_bytes\":");
        self.number_or_null(space.map(|space| space.free_bytes));
        self.raw(",\"available_bytes\":");
        self.number_or_null(space.map(|space| space.available_bytes));
        self.raw(",\"used_percent\":");
        self.number_or_null(space.and_then(|space| {
            let used = space.total_bytes.checked_sub(space.free_bytes)?;
            // Widened so that the multiplication cannot overflow.
            let percent = u128::from(used) * 100 / u128::from(space.total_bytes).max(1);
            u64::try_from(percent).ok()
        }));
        self.raw(",\"low_space\":");
        match space {
            Some(space) => self.boolean(
                space.available_bytes < LOW_SPACE_BYTES
                    || space.available_bytes < space.total_bytes / LOW_SPACE_FRACTION,
            ),
            None => self.raw("null"),
        }
        self.raw("}");
    }
}
