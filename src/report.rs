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

const TIER_1: &str = "Regenerable by evidence (a cache, or a manifest sits beside it), inside \
a version-controlled project, no file in that project written for inactive_days, and fully read.";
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

#[derive(Default)]
struct RuleTotal {
    targets: u64,
    bytes: u64,
    tier1_targets: u64,
    tier1_bytes: u64,
}

pub fn dev_scan(root: &str, limits: &Limits, clock: &Clock, top: u64, outcome: Outcome) -> String {
    let Outcome {
        targets,
        projects,
        tally,
        entry_limit_reached,
    } = outcome;

    // Judge every target, then order them: tier 1 first, largest first, and
    // equal sizes in path order so the report is repeatable.
    let mut judged: Vec<(&Target, Verdict)> = targets
        .iter()
        .map(|target| {
            (
                target,
                tier::judge(target, &projects[target.project], clock),
            )
        })
        .collect();
    judged.sort_unstable_by(|(left, left_verdict), (right, right_verdict)| {
        left_verdict
            .tier
            .cmp(&right_verdict.tier)
            .then_with(|| right.logical_bytes.cmp(&left.logical_bytes))
            .then_with(|| left.path.cmp(&right.path))
    });

    let mut rows = Json::with_capacity(4096);
    let mut listed = 0_u64;
    let mut unrepresentable = 0_u64;
    let mut total_bytes = 0_u64;
    let mut total_files = 0_u64;
    let mut tiers = [TierTotal::default(), TierTotal::default()];
    let mut omitted = [TierTotal::default(), TierTotal::default()];
    let mut all_exact = true;
    let mut by_rule: Vec<(&'static Rule, RuleTotal)> = Vec::new();

    for (target, verdict) in &judged {
        // A path that is not valid Unicode cannot be written exactly. It is
        // counted as an error instead of being altered silently.
        let Some(path) = target.path.to_str() else {
            unrepresentable += 1;
            continue;
        };
        let tier_index = usize::from(verdict.tier != 1);
        let tier_total = &mut tiers[tier_index];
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

        let position = by_rule
            .iter()
            .position(|(rule, _)| std::ptr::eq(*rule, target.rule))
            .unwrap_or_else(|| {
                by_rule.push((target.rule, RuleTotal::default()));
                by_rule.len() - 1
            });
        let rule_total = &mut by_rule[position].1;
        rule_total.targets += 1;
        rule_total.bytes = rule_total.bytes.saturating_add(target.logical_bytes);
        if verdict.tier == 1 {
            rule_total.tier1_targets += 1;
            rule_total.tier1_bytes = rule_total.tier1_bytes.saturating_add(target.logical_bytes);
        }

        // `top` limits each tier separately; zero means no limit.
        if top != 0 && tier_total.targets > top {
            let left_out = &mut omitted[tier_index];
            left_out.targets += 1;
            left_out.bytes = left_out.bytes.saturating_add(target.logical_bytes);
            continue;
        }
        if listed > 0 {
            rows.raw(",\n");
        }
        rows.target(path, target, verdict);
        listed += 1;
    }

    let failures = tally.access_denied
        + tally.disappeared
        + tally.other_errors
        + tally.unvisited_directories
        + unrepresentable;
    let complete = all_exact && failures == 0 && !entry_limit_reached;

    let mut json = Json::with_capacity(rows.text.len() + 4096);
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
    json.raw(",\"top\":");
    json.number(top);
    json.raw(",\n\"totals\":{\"targets\":");
    json.number(tiers[0].targets + tiers[1].targets);
    json.raw(",\"logical_bytes\":");
    json.number(total_bytes);
    json.raw(",\"logical_text\":");
    json.size_text(total_bytes);
    json.raw(",\"files\":");
    json.number(total_files);
    json.raw(",\"tier1_targets\":");
    json.number(tiers[0].targets);
    json.raw(",\"tier1_bytes\":");
    json.number(tiers[0].bytes);
    json.raw(",\"tier1_text\":");
    json.size_text(tiers[0].bytes);
    json.raw(",\"tier2_targets\":");
    json.number(tiers[1].targets);
    json.raw(",\"tier2_bytes\":");
    json.number(tiers[1].bytes);
    json.raw(",\"tier2_text\":");
    json.size_text(tiers[1].bytes);
    json.raw("},\n\"targets\":[");
    if listed > 0 {
        json.raw("\n");
        json.raw(&rows.text);
        json.raw("\n");
    }
    json.raw("],\n\"omitted\":{\"tier1_targets\":");
    json.number(omitted[0].targets);
    json.raw(",\"tier1_bytes\":");
    json.number(omitted[0].bytes);
    json.raw(",\"tier1_text\":");
    json.size_text(omitted[0].bytes);
    json.raw(",\"tier2_targets\":");
    json.number(omitted[1].targets);
    json.raw(",\"tier2_bytes\":");
    json.number(omitted[1].bytes);
    json.raw(",\"tier2_text\":");
    json.size_text(omitted[1].bytes);
    json.raw("},\n\"by_rule\":{");
    // Every rule that matched, in the fixed order of the rule table, with
    // its description once. This also covers the targets that `top` left out.
    let mut first_rule = true;
    for rule in rules::all() {
        let Some((_, total)) = by_rule.iter().find(|(seen, _)| std::ptr::eq(*seen, rule)) else {
            continue;
        };
        json.raw(if first_rule { "\n" } else { ",\n" });
        first_rule = false;
        json.rule(rule, total);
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
    json.raw("},\n\"error_samples\":[");
    let mut first_sample = true;
    for sample in &tally.failed {
        // A sample whose path cannot be written exactly is left out; the
        // counts above still include it.
        let Some(path) = sample.path.to_str() else {
            continue;
        };
        json.raw(if first_sample { "\n" } else { ",\n" });
        first_sample = false;
        json.raw("{\"path\":");
        json.string(path);
        json.raw(",\"error\":");
        json.string(sample.failure.as_str());
        json.raw("}");
    }
    if !first_sample {
        json.raw("\n");
    }
    json.raw("],\n\"entry_limit_reached\":");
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

    /// Appends a size as a ready-made string such as `"1.2 GB"`, so that a
    /// reader can copy it instead of dividing bytes.
    fn size_text(&mut self, bytes: u64) {
        let text = size_text(bytes);
        self.string(&text);
    }

    fn size_text_or_null(&mut self, bytes: Option<u64>) {
        match bytes {
            Some(bytes) => self.size_text(bytes),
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
        self.raw(",\"size_text\":");
        self.size_text(target.logical_bytes);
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

    fn rule(&mut self, rule: &Rule, total: &RuleTotal) {
        self.string(rule.id);
        self.raw(":{\"targets\":");
        self.number(total.targets);
        self.raw(",\"bytes\":");
        self.number(total.bytes);
        self.raw(",\"bytes_text\":");
        self.size_text(total.bytes);
        self.raw(",\"tier1_targets\":");
        self.number(total.tier1_targets);
        self.raw(",\"tier1_bytes\":");
        self.number(total.tier1_bytes);
        self.raw(",\"tier1_text\":");
        self.size_text(total.tier1_bytes);
        self.raw(",\"category\":");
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
        self.raw(",\"total_text\":");
        self.size_text_or_null(space.map(|space| space.total_bytes));
        self.raw(",\"free_bytes\":");
        self.number_or_null(space.map(|space| space.free_bytes));
        self.raw(",\"available_bytes\":");
        self.number_or_null(space.map(|space| space.available_bytes));
        self.raw(",\"available_text\":");
        self.size_text_or_null(space.map(|space| space.available_bytes));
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

/// A size as people read it: one decimal, in the 1024-based units that
/// Windows Explorer shows as KB, MB and GB.
fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];

    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut unit = 0;
    let mut unit_bytes: u128 = 1024;
    loop {
        // Tenths of the unit, rounded to the nearest. Widened so that the
        // multiplication cannot overflow.
        let tenths = (u128::from(bytes) * 10 + unit_bytes / 2) / unit_bytes;
        if tenths < 10_240 || unit == UNITS.len() - 1 {
            return format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit]);
        }
        unit += 1;
        unit_bytes *= 1024;
    }
}

#[cfg(test)]
mod tests {
    use super::size_text;

    #[test]
    fn sizes_read_as_windows_explorer_shows_them() {
        let cases: [(u64, &str); 12] = [
            (0, "0 B"),
            (1, "1 B"),
            (1023, "1023 B"),
            (1024, "1.0 KB"),
            (1536, "1.5 KB"),
            (9745, "9.5 KB"),
            // Rounds up into the next unit instead of printing "1024.0 KB".
            (1_048_575, "1.0 MB"),
            (1_048_576, "1.0 MB"),
            (382_188_662, "364.5 MB"),
            (10_274_209_429, "9.6 GB"),
            (1_000_169_226_240, "931.5 GB"),
            (u64::MAX, "16384.0 PB"),
        ];
        for (bytes, expected) in cases {
            assert_eq!(size_text(bytes), expected, "{bytes} bytes");
        }
    }
}
