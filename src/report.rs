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

use crate::agents;
use crate::caches::{self, Location};
use crate::category::Category;
use crate::duplicates;
use crate::json;
use crate::plan::{self, Plan};
use crate::repos;
use crate::rules::{self, Rule};
use crate::sha256;
use crate::survey::{FileRow, Survey};
use crate::tier::{self, Clock, Verdict};
use crate::toolchains;
use crate::virtualdisks;
use crate::volume::Volume;
use crate::walk::{Limits, Outcome, Project, Tally, Target};

const SCAN_CAUTION: &str = "Targets are matched by folder name. A tier is a review priority \
based on the evidence listed, not proof that removing a target is safe. Sizes are logical \
bytes of the files seen, not a promise of space that would be freed. Nothing was changed.";

const TIER_1: &str = "Regenerable by evidence (a cache, or a manifest sits beside it), inside \
a version-controlled project, no file in that project written for inactive_days, and fully read.";
const TIER_2: &str = "Needs a person's review. 'why' lists what kept it out of tier 1.";

const VOLUMES_NOTE: &str = "Only fixed drives are asked for space. available_bytes is what \
this user may use. low_space is true when under 5 percent or under 5 GiB is available.";

const USAGE_CAUTION: &str = "Sizes are logical bytes of the files seen. A stale file is one \
that was not written for stale_days; it may still be read or needed. Rows marked protected \
belong to Windows or to installed software and are shown for size only. Nothing was changed.";

const DUPLICATES_CAUTION: &str = "Files in a group have the same size and the same SHA-256, so \
they hold the same bytes. That does not say which copy is the one in use, or that any copy is \
unneeded: two projects may each need their own. Nothing was changed.";

const CACHES_NOTE: &str = "Only default locations are known; a tool set up to keep its cache \
elsewhere is not found. A known cache that lies inside a tool folder is counted in both lists, \
so the two totals must not be added. A cache is cleared with the tool that owns it. A tool \
folder can hold settings, sign-in data, history and work that exists nowhere else. Nothing \
was changed.";

const PROJECTS_NOTE: &str = "A project is a folder with its own version-control entry, or \
else the outermost folder with a manifest. Its size leaves out the version-control folder \
itself and anything in a protected location. Leftovers are the folders that dev scan would \
report inside it; their tiers follow the same evidence. Idle means no file was written, not \
that the project is unused. Nothing was changed.";

const PLAN_NEXT: &str = "Nothing was removed. Show the items to the person with their numbers \
and let them decide. Only the item numbers they approve can then be moved to the Recycle Bin \
with `apply`, from this plan saved with --save; every item is checked against the plan first.";

const PLAN_CAUTION: &str = "An item is a leftover folder that is tier 1 by evidence, or one \
that the person named. Tier 1 is a review priority, not proof that removing the folder is \
safe. Sizes are logical bytes, not a promise of space that would be freed. A folder that has \
changed since this plan was made no longer matches its item.";

const REPOS_NOTE: &str = "Read from each .git folder without running Git and without changing \
it. remote_state \"known\" means the commit is the remote branch's last known value here or \
appears in its reflog; it is as fresh as the last fetch. Changed files are found by size, write \
time and content hash; untracked files honour .gitignore and .git/info/exclude but not a global \
excludes file. Nothing was changed.";

const AGENTS_NOTE: &str = "Only default locations are known, and a part's kind is what its \
name suggests. An agent's folder holds its settings, sign-in data, session history and the \
working copies it made of projects; some of it exists nowhere else. A worktree's summary comes \
from its .git as repos reads it. own_cleanup is how the agent itself trims what it keeps, when \
that is documented. Nothing was changed.";

const VIRTUAL_NOTE: &str = "A virtual disk's size is what it takes on Windows; how much of it \
the distribution or Docker still uses is not visible from Windows. allocated is the space really \
taken, less than size for a sparse disk. Docker's figures are the engine's own, as docker system \
df shows them. compact_with and clear_with name the owners' own steps; CleanDrive runs none of \
them. Nothing was changed.";

const TOOLCHAINS_NOTE: &str = "in_use is true where the tool's own settings name the version \
(rustup's default and overrides, nvm and fnm's current link, pyenv's global version, JAVA_HOME), \
false where VS Code marked an extension version obsolete, and null when nothing says. older means \
obsolete, not the one in use while another is, or not the newest when nothing says. A project can \
still pin an older version (rust-toolchain.toml, .nvmrc, a Gradle wrapper); check before \
uninstalling. uninstall_with is the owner's way; CleanDrive runs nothing. Nothing was changed.";

/// A duplicate group lists at most this many of its files.
const MAX_GROUP_FILES: usize = 20;

/// A volume is short of space below this many available bytes.
pub(crate) const LOW_SPACE_BYTES: u64 = 5 * 1024 * 1024 * 1024;
/// A volume is short of space when less than one part in this many is available.
pub(crate) const LOW_SPACE_FRACTION: u64 = 20;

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

pub fn dev_scan(
    root: &str,
    limits: &Limits,
    max_seconds: Option<u64>,
    clock: &Clock,
    top: u64,
    outcome: Outcome,
) -> String {
    let Outcome {
        targets,
        projects,
        tally,
        entry_limit_reached,
        time_limit_reached,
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
    let complete = all_exact && failures == 0 && !entry_limit_reached && !time_limit_reached;

    let mut json = Json::with_capacity(rows.text.len() + 4096);
    json.raw("{\"schema\":1,\"command\":\"dev scan\",\"status\":");
    json.string(if complete { "complete" } else { "partial" });
    json.raw(",\n\"root\":");
    json.string(root);
    json.raw(",\"max_depth\":");
    json.number(u64::from(limits.max_depth));
    json.raw(",\"max_entries\":");
    json.number(limits.max_entries);
    json.raw(",\"max_seconds\":");
    json.number_or_null(max_seconds);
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
    json.raw(",\"ignored_by_policy\":");
    json.number(tally.ignored_by_policy);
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
    json.raw(",\"time_limit_reached\":");
    json.boolean(time_limit_reached);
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

/// Options that shaped a usage report, echoed back in it.
pub struct UsageSettings {
    pub stale_days: u64,
    pub as_of_unix: u64,
    pub top: u64,
    pub folder_depth: u32,
    pub max_entries: u64,
    pub max_seconds: Option<u64>,
}

pub fn usage(root: &str, settings: &UsageSettings, survey: &Survey) -> String {
    let tally = &survey.tally;
    let total = &survey.folders[0];
    let mut unrepresentable = 0_u64;

    // Every folder below the root, largest first, then by path.
    let mut folders: Vec<_> = survey.folders.iter().skip(1).collect();
    folders.sort_unstable_by(|left, right| {
        right
            .bytes
            .cmp(&left.bytes)
            .then_with(|| left.path.cmp(&right.path))
    });
    let limit = usize::try_from(settings.top).unwrap_or(usize::MAX);

    let mut json = Json::with_capacity(16 * 1024);
    json.raw("{\"schema\":1,\"command\":\"usage\",\"status\":");
    let status_at = json.text.len();
    json.raw(",\n\"root\":");
    json.string(root);
    json.raw(",\"stale_days\":");
    json.number(settings.stale_days);
    json.raw(",\"as_of_unix\":");
    json.number(settings.as_of_unix);
    json.raw(",\"top\":");
    json.number(settings.top);
    json.raw(",\"folder_depth\":");
    json.number(u64::from(settings.folder_depth));
    json.raw(",\"max_entries\":");
    json.number(settings.max_entries);
    json.raw(",\"max_seconds\":");
    json.number_or_null(settings.max_seconds);
    json.raw(",\n\"totals\":{\"files\":");
    json.number(total.files);
    json.raw(",\"bytes\":");
    json.number(total.bytes);
    json.raw(",\"bytes_text\":");
    json.size_text(total.bytes);
    json.raw("},\n\"folders\":[");
    let mut listed = 0;
    for folder in folders.iter().take(limit) {
        let Some(path) = folder.path.to_str() else {
            unrepresentable += 1;
            continue;
        };
        json.raw(if listed == 0 { "\n" } else { ",\n" });
        listed += 1;
        json.raw("{\"path\":");
        json.string(path);
        json.raw(",\"size\":");
        json.number(folder.bytes);
        json.raw(",\"size_text\":");
        json.size_text(folder.bytes);
        json.raw(",\"files\":");
        json.number(folder.files);
        json.raw(",\"depth\":");
        json.number(u64::from(folder.depth));
        json.raw(",\"idle_days\":");
        json.number_or_null(tier::idle_days(folder.newest_write, settings.as_of_unix));
        json.raw(",\"share_percent\":");
        // Widened so that the multiplication cannot overflow.
        let share = u128::from(folder.bytes) * 100 / u128::from(total.bytes).max(1);
        json.number(u64::try_from(share).unwrap_or(100));
        json.raw(",\"protected\":");
        json.boolean(folder.protected);
        json.raw("}");
    }
    json.raw(if listed == 0 { "]" } else { "\n]" });

    json.raw(",\n\"largest_files\":[");
    unrepresentable += json.file_rows(&survey.largest, settings.as_of_unix, true);
    json.raw("],\n\"stale_files\":[");
    unrepresentable += json.file_rows(&survey.stale, settings.as_of_unix, false);
    let (stale_files, stale_bytes) =
        survey
            .categories
            .iter()
            .fold((0_u64, 0_u64), |(files, bytes), sum| {
                (
                    files + sum.stale_files,
                    bytes.saturating_add(sum.stale_bytes),
                )
            });
    json.raw("],\n\"stale_totals\":{\"files\":");
    json.number(stale_files);
    json.raw(",\"bytes\":");
    json.number(stale_bytes);
    json.raw(",\"bytes_text\":");
    json.size_text(stale_bytes);
    json.raw("},\n\"by_category\":{");
    let mut first = true;
    for category in Category::ALL {
        let sum = survey.categories[category.index()];
        if sum.files == 0 {
            continue;
        }
        json.raw(if first { "\n" } else { ",\n" });
        first = false;
        json.string(category.as_str());
        json.raw(":{\"files\":");
        json.number(sum.files);
        json.raw(",\"bytes\":");
        json.number(sum.bytes);
        json.raw(",\"bytes_text\":");
        json.size_text(sum.bytes);
        json.raw(",\"stale_files\":");
        json.number(sum.stale_files);
        json.raw(",\"stale_bytes\":");
        json.number(sum.stale_bytes);
        json.raw(",\"stale_text\":");
        json.size_text(sum.stale_bytes);
        json.raw("}");
    }
    json.raw(if first { "}" } else { "\n}" });

    json.raw(",\n\"visited\":{\"directories\":");
    json.number(tally.directories);
    json.raw(",\"entries\":");
    json.number(tally.entries);
    json.raw("},\n\"pruned\":{\"links\":");
    json.number(tally.links);
    json.raw(",\"not_local\":");
    json.number(tally.not_local);
    json.raw("},\n\"protected_locations\":");
    json.number(tally.protected);
    json.raw(",\n");
    json.errors(tally, unrepresentable);
    json.raw(",\n\"entry_limit_reached\":");
    json.boolean(survey.entry_limit_reached);
    json.raw(",\"time_limit_reached\":");
    json.boolean(survey.time_limit_reached);
    json.raw(",\n\"caution\":");
    json.string(USAGE_CAUTION);
    json.raw("}\n");

    let complete = failures(tally) + unrepresentable == 0
        && !survey.entry_limit_reached
        && !survey.time_limit_reached;
    json.text.insert_str(
        status_at,
        if complete {
            "\"complete\""
        } else {
            "\"partial\""
        },
    );
    json.text
}

/// Options that shaped a duplicates report, echoed back in it.
pub struct DuplicateSettings {
    pub min_size: u64,
    pub top: u64,
    pub max_read_bytes: u64,
    pub as_of_unix: u64,
    pub max_entries: u64,
    pub max_seconds: Option<u64>,
}

pub fn duplicates(
    root: &str,
    settings: &DuplicateSettings,
    survey: &Survey,
    found: &duplicates::Outcome,
) -> String {
    // Folder errors from the walk and file errors from reading, together.
    let mut tally = Tally::default();
    tally.absorb_counts(&survey.tally);
    tally.absorb_counts(&found.tally);

    // `--top 0` lists every group.
    let limit = match settings.top {
        0 => usize::MAX,
        top => usize::try_from(top).unwrap_or(usize::MAX),
    };
    let mut unrepresentable = 0_u64;
    let mut wasted = 0_u64;
    let mut extra_copies = 0_u64;
    let mut omitted_groups = 0_u64;
    let mut omitted_wasted = 0_u64;
    let mut rows = Json::with_capacity(8 * 1024);
    let mut listed = 0_usize;

    for group in &found.groups {
        wasted = wasted.saturating_add(group.wasted_bytes());
        extra_copies += u64::try_from(group.members.len() - 1).unwrap_or(u64::MAX);
        if listed >= limit {
            omitted_groups += 1;
            omitted_wasted = omitted_wasted.saturating_add(group.wasted_bytes());
            continue;
        }
        rows.raw(if listed == 0 { "\n" } else { ",\n" });
        listed += 1;
        rows.raw("{\"size\":");
        rows.number(group.size);
        rows.raw(",\"size_text\":");
        rows.size_text(group.size);
        rows.raw(",\"copies\":");
        rows.number(u64::try_from(group.members.len()).unwrap_or(u64::MAX));
        rows.raw(",\"wasted_bytes\":");
        rows.number(group.wasted_bytes());
        rows.raw(",\"wasted_text\":");
        rows.size_text(group.wasted_bytes());
        rows.raw(",\"sha256\":");
        rows.string(&sha256::to_hex(&group.digest));
        rows.raw(",\"files\":[");
        let mut shown = 0_usize;
        for member in group.members.iter().take(MAX_GROUP_FILES) {
            let Some(path) = member.path.to_str() else {
                unrepresentable += 1;
                continue;
            };
            rows.raw(if shown == 0 { "\n " } else { ",\n " });
            shown += 1;
            rows.raw("{\"path\":");
            rows.string(path);
            rows.raw(",\"idle_days\":");
            rows.number_or_null(tier::idle_days(member.written, settings.as_of_unix));
            rows.raw("}");
        }
        rows.raw("],\"more_files\":");
        let more = group.members.len().saturating_sub(MAX_GROUP_FILES);
        rows.number(u64::try_from(more).unwrap_or(u64::MAX));
        rows.raw("}");
    }

    let time_limit_reached = survey.time_limit_reached || found.out_of_time_files > 0;
    let limits_hit = survey.entry_limit_reached
        || survey.candidate_limit_reached
        || found.read_limit_reached
        || time_limit_reached;
    let complete = failures(&tally) + unrepresentable + found.changed_files == 0 && !limits_hit;

    let mut json = Json::with_capacity(rows.text.len() + 4096);
    json.raw("{\"schema\":1,\"command\":\"duplicates\",\"status\":");
    json.string(if complete { "complete" } else { "partial" });
    json.raw(",\n\"root\":");
    json.string(root);
    json.raw(",\"min_size\":");
    json.number(settings.min_size);
    json.raw(",\"min_size_text\":");
    json.size_text(settings.min_size);
    json.raw(",\"top\":");
    json.number(settings.top);
    json.raw(",\"max_read_bytes\":");
    json.number(settings.max_read_bytes);
    json.raw(",\"as_of_unix\":");
    json.number(settings.as_of_unix);
    json.raw(",\"max_entries\":");
    json.number(settings.max_entries);
    json.raw(",\"max_seconds\":");
    json.number_or_null(settings.max_seconds);
    json.raw(",\n\"totals\":{\"groups\":");
    json.number(u64::try_from(found.groups.len()).unwrap_or(u64::MAX));
    json.raw(",\"extra_copies\":");
    json.number(extra_copies);
    json.raw(",\"wasted_bytes\":");
    json.number(wasted);
    json.raw(",\"wasted_text\":");
    json.size_text(wasted);
    json.raw("},\n\"groups\":[");
    json.raw(&rows.text);
    json.raw(if listed == 0 { "]" } else { "\n]" });
    json.raw(",\n\"omitted\":{\"groups\":");
    json.number(omitted_groups);
    json.raw(",\"wasted_bytes\":");
    json.number(omitted_wasted);
    json.raw(",\"wasted_text\":");
    json.size_text(omitted_wasted);
    json.raw("},\n\"read\":{\"candidate_files\":");
    json.number(found.candidate_files);
    json.raw(",\"candidate_bytes\":");
    json.number(found.candidate_bytes);
    json.raw(",\"candidate_text\":");
    json.size_text(found.candidate_bytes);
    json.raw(",\"hashed_files\":");
    json.number(found.hashed_files);
    json.raw(",\"hashed_bytes\":");
    json.number(found.hashed_bytes);
    json.raw(",\"hashed_text\":");
    json.size_text(found.hashed_bytes);
    json.raw("},\n\"skipped\":{\"hard_links\":");
    json.number(found.hard_links);
    json.raw(",\"changed_files\":");
    json.number(found.changed_files);
    json.raw(",\"unverified_sets\":");
    json.number(found.unverified_sets);
    json.raw(",\"unverified_bytes\":");
    json.number(found.unverified_bytes);
    json.raw(",\"unverified_text\":");
    json.size_text(found.unverified_bytes);
    json.raw(",\"out_of_time_files\":");
    json.number(found.out_of_time_files);
    json.raw("},\n\"visited\":{\"directories\":");
    json.number(survey.tally.directories);
    json.raw(",\"entries\":");
    json.number(survey.tally.entries);
    json.raw("},\n\"pruned\":{\"links\":");
    json.number(survey.tally.links);
    json.raw(",\"not_local\":");
    json.number(survey.tally.not_local);
    json.raw(",\"protected\":");
    json.number(survey.tally.protected);
    json.raw("},\n");
    json.errors(&tally, unrepresentable);
    json.raw(",\n\"read_limit_reached\":");
    json.boolean(found.read_limit_reached);
    json.raw(",\"candidate_limit_reached\":");
    json.boolean(survey.candidate_limit_reached);
    json.raw(",\"entry_limit_reached\":");
    json.boolean(survey.entry_limit_reached);
    json.raw(",\"time_limit_reached\":");
    json.boolean(time_limit_reached);
    json.raw(",\n\"caution\":");
    json.string(DUPLICATES_CAUTION);
    json.raw("}\n");
    json.text
}

/// The locations that a list of at most `limit` rows leaves out.
fn beyond(locations: &[Location], limit: usize) -> &[Location] {
    locations.get(limit..).unwrap_or_default()
}

/// Options that shaped a caches report, echoed back in it.
pub struct CacheSettings {
    pub top: u64,
    pub as_of_unix: u64,
    pub max_entries: u64,
    pub max_seconds: Option<u64>,
}

pub fn caches(settings: &CacheSettings, outcome: &caches::Outcome) -> String {
    let limit = match settings.top {
        0 => usize::MAX,
        top => usize::try_from(top).unwrap_or(usize::MAX),
    };
    let mut unrepresentable = 0_u64;

    let mut json = Json::with_capacity(16 * 1024);
    json.raw("{\"schema\":1,\"command\":\"caches\",\"status\":");
    let status_at = json.text.len();
    json.raw(",\n\"user_profile\":");
    json.string_or_null(
        outcome
            .user_profile
            .as_deref()
            .and_then(|path| path.to_str()),
    );
    json.raw(",\"top\":");
    json.number(settings.top);
    json.raw(",\"as_of_unix\":");
    json.number(settings.as_of_unix);
    json.raw(",\"max_entries\":");
    json.number(settings.max_entries);
    json.raw(",\"max_seconds\":");
    json.number_or_null(settings.max_seconds);

    let sum = |locations: &[Location]| {
        locations.iter().fold(0_u64, |bytes, location| {
            bytes.saturating_add(location.bytes)
        })
    };
    let count = |locations: &[Location]| u64::try_from(locations.len()).unwrap_or(u64::MAX);
    json.raw(",\n\"totals\":{\"caches\":");
    json.number(count(&outcome.caches));
    json.raw(",\"cache_bytes\":");
    json.number(sum(&outcome.caches));
    json.raw(",\"cache_text\":");
    json.size_text(sum(&outcome.caches));
    json.raw(",\"tool_folders\":");
    json.number(count(&outcome.tool_folders));
    json.raw(",\"tool_folder_bytes\":");
    json.number(sum(&outcome.tool_folders));
    json.raw(",\"tool_folder_text\":");
    json.size_text(sum(&outcome.tool_folders));

    json.raw("},\n\"caches\":[");
    unrepresentable += json.locations(&outcome.caches, limit, settings.as_of_unix);
    json.raw("],\n\"tool_folders\":[");
    unrepresentable += json.locations(&outcome.tool_folders, limit, settings.as_of_unix);

    json.raw("],\n\"omitted\":{\"caches\":");
    json.number(count(beyond(&outcome.caches, limit)));
    json.raw(",\"cache_bytes\":");
    json.number(sum(beyond(&outcome.caches, limit)));
    json.raw(",\"cache_text\":");
    json.size_text(sum(beyond(&outcome.caches, limit)));
    json.raw(",\"tool_folders\":");
    json.number(count(beyond(&outcome.tool_folders, limit)));
    json.raw(",\"tool_folder_bytes\":");
    json.number(sum(beyond(&outcome.tool_folders, limit)));
    json.raw(",\"tool_folder_text\":");
    json.size_text(sum(beyond(&outcome.tool_folders, limit)));
    json.raw("},\n\"known_locations\":{\"checked\":");
    json.number(u64::try_from(caches::known_locations()).unwrap_or(u64::MAX));
    json.raw(",\"not_found\":");
    json.number(outcome.not_found);
    json.raw(",\"refused\":");
    json.number(outcome.refused);
    json.raw(",\"unmeasured\":");
    json.number(outcome.unmeasured);
    json.raw("},\n\"visited\":{\"directories\":");
    json.number(outcome.tally.directories);
    json.raw(",\"entries\":");
    json.number(outcome.tally.entries);
    json.raw("},\n\"pruned\":{\"links\":");
    json.number(outcome.tally.links);
    json.raw(",\"not_local\":");
    json.number(outcome.tally.not_local);
    json.raw("},\n");
    json.errors(&outcome.tally, unrepresentable);
    json.raw(",\n\"entry_limit_reached\":");
    json.boolean(outcome.entry_limit_reached);
    json.raw(",\"time_limit_reached\":");
    json.boolean(outcome.time_limit_reached);
    json.raw(",\n\"note\":");
    json.string(CACHES_NOTE);
    json.raw("}\n");

    let complete = failures(&outcome.tally) + unrepresentable + outcome.unmeasured == 0
        && !outcome.entry_limit_reached
        && !outcome.time_limit_reached;
    json.text.insert_str(
        status_at,
        if complete {
            "\"complete\""
        } else {
            "\"partial\""
        },
    );
    json.text
}

/// Options that shaped a projects report, echoed back in it.
pub struct ProjectSettings {
    pub top: u64,
    pub max_seconds: Option<u64>,
}

/// What is known about one project after its records are added up.
struct ProjectRow<'a> {
    root: &'a Project,
    bytes: u64,
    files: u64,
    newest_write: u64,
    complete: bool,
    leftovers: TierTotal,
    tier1: TierTotal,
}

pub fn projects(
    root: &str,
    limits: &Limits,
    settings: &ProjectSettings,
    clock: &Clock,
    outcome: &Outcome,
) -> String {
    let records = &outcome.projects;

    // Which record each record's numbers belong to: the nearest folder at
    // or above it with its own version-control entry, or else the outermost
    // folder with a manifest. `None` for a plain container.
    let row_of: Vec<Option<usize>> = (0..records.len())
        .map(|index| {
            let mut outermost = None;
            let mut at = Some(index);
            while let Some(current) = at {
                let record = &records[current];
                if record.repository.is_some() {
                    return Some(current);
                }
                if record.is_project_root {
                    outermost = Some(current);
                }
                at = record.parent;
            }
            outermost
        })
        .collect();

    let mut rows: Vec<Option<ProjectRow>> = records.iter().map(|_| None).collect();
    for (index, record) in records.iter().enumerate() {
        let Some(owner) = row_of[index] else {
            continue;
        };
        let row = rows[owner].get_or_insert_with(|| ProjectRow {
            root: &records[owner],
            bytes: 0,
            files: 0,
            newest_write: 0,
            complete: true,
            leftovers: TierTotal::default(),
            tier1: TierTotal::default(),
        });
        row.bytes = row.bytes.saturating_add(record.own_bytes);
        row.files = row.files.saturating_add(record.own_files);
        row.newest_write = row.newest_write.max(record.newest_write);
        row.complete &= record.evidence_complete;
    }

    let mut loose = TierTotal::default();
    for target in &outcome.targets {
        let Some(row) = row_of[target.project].and_then(|owner| rows[owner].as_mut()) else {
            loose.targets += 1;
            loose.bytes = loose.bytes.saturating_add(target.logical_bytes);
            continue;
        };
        row.bytes = row.bytes.saturating_add(target.logical_bytes);
        row.files = row.files.saturating_add(target.files);
        row.newest_write = row.newest_write.max(target.newest_write);
        row.complete &= target.complete;
        row.leftovers.targets += 1;
        row.leftovers.bytes = row.leftovers.bytes.saturating_add(target.logical_bytes);
        if tier::judge(target, &records[target.project], clock).tier == 1 {
            row.tier1.targets += 1;
            row.tier1.bytes = row.tier1.bytes.saturating_add(target.logical_bytes);
        }
    }

    // Most leftovers first, then the larger project, then by path.
    let mut rows: Vec<ProjectRow> = rows.into_iter().flatten().collect();
    rows.sort_unstable_by(|left, right| {
        right
            .leftovers
            .bytes
            .cmp(&left.leftovers.bytes)
            .then_with(|| right.bytes.cmp(&left.bytes))
            .then_with(|| left.root.path.cmp(&right.root.path))
    });

    let limit = match settings.top {
        0 => usize::MAX,
        top => usize::try_from(top).unwrap_or(usize::MAX),
    };
    let mut unrepresentable = 0_u64;
    let mut listed = 0_usize;
    let mut total = TierTotal::default();
    let mut total_leftovers = TierTotal::default();
    let mut total_tier1 = TierTotal::default();
    let mut omitted = TierTotal::default();
    let mut omitted_leftover_bytes = 0_u64;
    let mut all_complete = true;
    let mut lines = Json::with_capacity(8 * 1024);

    for row in &rows {
        let Some(path) = row.root.path.to_str() else {
            unrepresentable += 1;
            continue;
        };
        total.targets += 1;
        total.bytes = total.bytes.saturating_add(row.bytes);
        total_leftovers.targets += row.leftovers.targets;
        total_leftovers.bytes = total_leftovers.bytes.saturating_add(row.leftovers.bytes);
        total_tier1.targets += row.tier1.targets;
        total_tier1.bytes = total_tier1.bytes.saturating_add(row.tier1.bytes);
        all_complete &= row.complete;
        if listed >= limit {
            omitted.targets += 1;
            omitted.bytes = omitted.bytes.saturating_add(row.bytes);
            omitted_leftover_bytes = omitted_leftover_bytes.saturating_add(row.leftovers.bytes);
            continue;
        }
        lines.raw(if listed == 0 { "\n" } else { ",\n" });
        listed += 1;

        let idle_days = tier::idle_days(row.newest_write, clock.as_of_unix);
        lines.raw("{\"path\":");
        lines.string(path);
        lines.raw(",\"size\":");
        lines.number(row.bytes);
        lines.raw(",\"size_text\":");
        lines.size_text(row.bytes);
        lines.raw(",\"files\":");
        lines.number(row.files);
        lines.raw(",\"leftover_targets\":");
        lines.number(row.leftovers.targets);
        lines.raw(",\"leftover_bytes\":");
        lines.number(row.leftovers.bytes);
        lines.raw(",\"leftover_text\":");
        lines.size_text(row.leftovers.bytes);
        lines.raw(",\"leftover_percent\":");
        // Widened so that the multiplication cannot overflow.
        let share = u128::from(row.leftovers.bytes) * 100 / u128::from(row.bytes).max(1);
        lines.number(u64::try_from(share).unwrap_or(100));
        lines.raw(",\"tier1_targets\":");
        lines.number(row.tier1.targets);
        lines.raw(",\"tier1_bytes\":");
        lines.number(row.tier1.bytes);
        lines.raw(",\"tier1_text\":");
        lines.size_text(row.tier1.bytes);
        lines.raw(",\"idle_days\":");
        lines.number_or_null(idle_days);
        lines.raw(",\"state\":");
        lines.string(match idle_days {
            None => "unknown",
            Some(days) if days < clock.inactive_days => "active",
            Some(_) => "idle",
        });
        lines.raw(",\"version_control\":");
        lines.string_or_null(match row.root.repository {
            Some(kind) => Some(kind),
            None if row.root.version_controlled => Some("above"),
            None => None,
        });
        lines.raw(",\"manifests\":[");
        for (position, name) in row.root.manifests.names().enumerate() {
            if position > 0 {
                lines.raw(",");
            }
            lines.string(name);
        }
        lines.raw("],\"complete\":");
        lines.boolean(row.complete);
        lines.raw("}");
    }

    let tally = &outcome.tally;
    let complete = all_complete
        && failures(tally) + unrepresentable == 0
        && !outcome.entry_limit_reached
        && !outcome.time_limit_reached;

    let mut json = Json::with_capacity(lines.text.len() + 4096);
    json.raw("{\"schema\":1,\"command\":\"projects\",\"status\":");
    json.string(if complete { "complete" } else { "partial" });
    json.raw(",\n\"root\":");
    json.string(root);
    json.raw(",\"max_depth\":");
    json.number(u64::from(limits.max_depth));
    json.raw(",\"max_entries\":");
    json.number(limits.max_entries);
    json.raw(",\"max_seconds\":");
    json.number_or_null(settings.max_seconds);
    json.raw(",\"inactive_days\":");
    json.number(clock.inactive_days);
    json.raw(",\"as_of_unix\":");
    json.number(clock.as_of_unix);
    json.raw(",\"top\":");
    json.number(settings.top);
    json.raw(",\n\"totals\":{\"projects\":");
    json.number(total.targets);
    json.raw(",\"bytes\":");
    json.number(total.bytes);
    json.raw(",\"bytes_text\":");
    json.size_text(total.bytes);
    json.raw(",\"leftover_targets\":");
    json.number(total_leftovers.targets);
    json.raw(",\"leftover_bytes\":");
    json.number(total_leftovers.bytes);
    json.raw(",\"leftover_text\":");
    json.size_text(total_leftovers.bytes);
    json.raw(",\"tier1_targets\":");
    json.number(total_tier1.targets);
    json.raw(",\"tier1_bytes\":");
    json.number(total_tier1.bytes);
    json.raw(",\"tier1_text\":");
    json.size_text(total_tier1.bytes);
    json.raw("},\n\"projects\":[");
    json.raw(&lines.text);
    json.raw(if listed == 0 { "]" } else { "\n]" });
    json.raw(",\n\"omitted\":{\"projects\":");
    json.number(omitted.targets);
    json.raw(",\"bytes\":");
    json.number(omitted.bytes);
    json.raw(",\"bytes_text\":");
    json.size_text(omitted.bytes);
    json.raw(",\"leftover_bytes\":");
    json.number(omitted_leftover_bytes);
    json.raw(",\"leftover_text\":");
    json.size_text(omitted_leftover_bytes);
    json.raw("},\n\"outside_projects\":{\"leftover_targets\":");
    json.number(loose.targets);
    json.raw(",\"leftover_bytes\":");
    json.number(loose.bytes);
    json.raw(",\"leftover_text\":");
    json.size_text(loose.bytes);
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
    json.raw(",\"ignored_by_policy\":");
    json.number(tally.ignored_by_policy);
    json.raw("},\n");
    json.errors(tally, unrepresentable);
    json.raw(",\n\"entry_limit_reached\":");
    json.boolean(outcome.entry_limit_reached);
    json.raw(",\"time_limit_reached\":");
    json.boolean(outcome.time_limit_reached);
    json.raw(",\n\"note\":");
    json.string(PROJECTS_NOTE);
    json.raw("}\n");
    json.text
}

/// Options that shaped a plan, echoed back in it.
pub struct PlanSettings {
    pub top: u64,
    pub max_seconds: Option<u64>,
}

pub fn plan(
    root: &str,
    limits: &Limits,
    settings: &PlanSettings,
    clock: &Clock,
    outcome: &Outcome,
    plan: &Plan,
) -> String {
    let tally = &outcome.tally;
    let mut bytes = 0_u64;
    let mut files = 0_u64;
    let mut named = 0_u64;
    let mut lines = Json::with_capacity(4096);
    for (index, item) in plan.items.iter().enumerate() {
        let target = item.target;
        bytes = bytes.saturating_add(target.logical_bytes);
        files = files.saturating_add(target.files);
        named += u64::from(item.named);

        lines.raw(if index == 0 { "\n" } else { ",\n" });
        lines.raw("{\"number\":");
        lines.number(u64::try_from(index + 1).unwrap_or(u64::MAX));
        lines.raw(",\"path\":");
        lines.string(item.path);
        lines.raw(",\"kind\":\"folder\",\"rule\":");
        lines.string(target.rule.id);
        lines.raw(",\"source\":");
        lines.string(if item.named { "named" } else { "tier-1" });
        lines.raw(",\"tier\":");
        lines.number(u64::from(item.verdict.tier));
        lines.raw(",\"why\":[");
        for (position, reason) in item.verdict.why.iter().enumerate() {
            if position > 0 {
                lines.raw(",");
            }
            lines.string(reason);
        }
        lines.raw("],\"size\":");
        lines.number(target.logical_bytes);
        lines.raw(",\"size_text\":");
        lines.size_text(target.logical_bytes);
        lines.raw(",\"files\":");
        lines.number(target.files);
        lines.raw(",\"newest_write\":");
        lines.number(target.newest_write);
        lines.raw(",\"idle_days\":");
        lines.number_or_null(item.verdict.idle_days);
        lines.raw(",\"manifest\":");
        lines.string_or_null(item.verdict.manifest);
        lines.raw(",\"description\":");
        lines.string(target.rule.description);
        lines.raw(",\"regenerate\":");
        lines.string(target.rule.regenerate);
        lines.raw(",\"volume_serial\":");
        lines.number(u64::from(item.identity.volume_serial));
        // As text: larger than a reader that uses floating point can hold.
        lines.raw(",\"file_id\":");
        lines.string(&item.identity.file_index.to_string());
        lines.raw("}");
    }
    let count = u64::try_from(plan.items.len()).unwrap_or(u64::MAX);

    let complete = failures(tally) + plan.unidentified == 0
        && !outcome.entry_limit_reached
        && !outcome.time_limit_reached;
    let mut json = Json::with_capacity(lines.text.len() + 4096);
    json.raw("{\"schema\":1,\"command\":\"plan\",\"status\":");
    json.string(if complete { "complete" } else { "partial" });
    json.raw(",\n\"root\":");
    json.string(root);
    json.raw(",\"max_depth\":");
    json.number(u64::from(limits.max_depth));
    json.raw(",\"max_entries\":");
    json.number(limits.max_entries);
    json.raw(",\"max_seconds\":");
    json.number_or_null(settings.max_seconds);
    json.raw(",\"inactive_days\":");
    json.number(clock.inactive_days);
    json.raw(",\"as_of_unix\":");
    json.number(clock.as_of_unix);
    json.raw(",\"top\":");
    json.number(settings.top);
    json.raw(",\n\"plan_id\":");
    json.string(&sha256::to_hex(&plan::id(&plan.items)));
    json.raw(",\n\"totals\":{\"items\":");
    json.number(count);
    json.raw(",\"bytes\":");
    json.number(bytes);
    json.raw(",\"bytes_text\":");
    json.size_text(bytes);
    json.raw(",\"files\":");
    json.number(files);
    json.raw(",\"tier1_items\":");
    json.number(count - named);
    json.raw(",\"named_items\":");
    json.number(named);
    json.raw("},\n\"items\":[");
    json.raw(&lines.text);
    json.raw(if plan.items.is_empty() { "]" } else { "\n]" });
    json.raw(",\n\"not_planned\":{\"tier1_targets\":");
    json.number(plan.tier1_left_out.targets);
    json.raw(",\"tier1_bytes\":");
    json.number(plan.tier1_left_out.bytes);
    json.raw(",\"tier1_text\":");
    json.size_text(plan.tier1_left_out.bytes);
    json.raw(",\"tier2_targets\":");
    json.number(plan.tier2_left_out.targets);
    json.raw(",\"tier2_bytes\":");
    json.number(plan.tier2_left_out.bytes);
    json.raw(",\"tier2_text\":");
    json.size_text(plan.tier2_left_out.bytes);
    json.raw(",\"unidentified\":");
    json.number(plan.unidentified);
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
    json.raw(",\"ignored_by_policy\":");
    json.number(tally.ignored_by_policy);
    json.raw("},\n");
    json.errors(tally, 0);
    json.raw(",\n\"entry_limit_reached\":");
    json.boolean(outcome.entry_limit_reached);
    json.raw(",\"time_limit_reached\":");
    json.boolean(outcome.time_limit_reached);
    json.raw(",\n\"next\":");
    json.string(PLAN_NEXT);
    json.raw(",\n\"caution\":");
    json.string(PLAN_CAUTION);
    json.raw("}\n");
    json.text
}

/// The order in which repository states are listed: what needs a person first.
fn repo_rank(summary: &str) -> u8 {
    match summary {
        "uncommitted-work" => 0,
        "stashed-work" => 1,
        "unpushed" => 2,
        "local-only" => 3,
        "unknown" => 4,
        _ => 5,
    }
}

pub fn repos(
    root: &str,
    settings: &ProjectSettings,
    as_of_unix: u64,
    outcome: &Outcome,
    states: &mut [repos::State],
    time_limit_reached: bool,
) -> String {
    states.sort_by(|left, right| {
        repo_rank(left.summary())
            .cmp(&repo_rank(right.summary()))
            .then_with(|| left.path.cmp(&right.path))
    });
    let limit = match settings.top {
        0 => usize::MAX,
        top => usize::try_from(top).unwrap_or(usize::MAX),
    };
    let count = |summary: &str| {
        states
            .iter()
            .filter(|state| state.summary() == summary)
            .count() as u64
    };
    let stale_worktrees: u64 = states
        .iter()
        .map(|state| state.worktrees.iter().filter(|(_, exists)| !exists).count() as u64)
        .sum();
    let all_complete = states.iter().all(|state| state.complete);
    let tally = &outcome.tally;
    let complete = all_complete
        && failures(tally) == 0
        && !outcome.entry_limit_reached
        && !outcome.time_limit_reached
        && !time_limit_reached;

    let mut json = Json::with_capacity(8 * 1024);
    json.raw("{\"schema\":1,\"command\":\"repos\",\"status\":");
    json.string(if complete { "complete" } else { "partial" });
    json.raw(",\n\"root\":");
    json.string(root);
    json.raw(",\"as_of_unix\":");
    json.number(as_of_unix);
    json.raw(",\"top\":");
    json.number(settings.top);
    json.raw(",\"max_seconds\":");
    json.number_or_null(settings.max_seconds);
    json.raw(",\n\"totals\":{\"repositories\":");
    json.number(states.iter().filter(|state| !state.is_worktree).count() as u64);
    json.raw(",\"worktrees\":");
    json.number(states.iter().filter(|state| state.is_worktree).count() as u64);
    for (name, summary) in [
        ("uncommitted_work", "uncommitted-work"),
        ("stashed_work", "stashed-work"),
        ("unpushed", "unpushed"),
        ("local_only", "local-only"),
        ("unknown", "unknown"),
        ("clean_and_pushed", "clean-and-pushed"),
    ] {
        json.raw(",\"");
        json.raw(name);
        json.raw("\":");
        json.number(count(summary));
    }
    json.raw(",\"stale_worktree_entries\":");
    json.number(stale_worktrees);
    json.raw("},\n\"repositories\":[");
    for (index, state) in states.iter().take(limit).enumerate() {
        json.raw(if index == 0 { "\n" } else { ",\n" });
        json.raw("{\"path\":");
        json.string(&state.path.to_string_lossy());
        json.raw(",\"kind\":");
        json.string(if state.is_worktree {
            "worktree"
        } else {
            "repository"
        });
        json.raw(",\"main_repository\":");
        json.string_or_null(
            state
                .main_repository
                .as_deref()
                .and_then(|path| path.to_str()),
        );
        json.raw(",\"summary\":");
        json.string(state.summary());
        json.raw(",\"branch\":");
        json.string_or_null(state.branch.as_deref());
        json.raw(",\"head\":");
        json.string_or_null(
            state
                .head
                .as_deref()
                .map(|head| &head[..head.len().min(12)]),
        );
        json.raw(",\"upstream\":");
        json.string_or_null(state.upstream.as_deref());
        json.raw(",\"remote_state\":");
        json.string(state.remote_state);
        json.raw(",\"changed_files\":");
        json.number(state.changed_files);
        json.raw(",\"deleted_files\":");
        json.number(state.deleted_files);
        json.raw(",\"staged_files\":");
        json.number_or_null(state.staged_files);
        json.raw(",\"untracked_files\":");
        json.number(state.untracked_files);
        json.raw(",\"untracked_bytes\":");
        json.number(state.untracked_bytes);
        json.raw(",\"untracked_text\":");
        json.size_text(state.untracked_bytes);
        json.raw(",\"stashes\":");
        json.number(state.stashes);
        json.raw(",\"tracked_files\":");
        json.number(state.tracked_files);
        json.raw(",\"git_bytes\":");
        json.number(state.git_bytes);
        json.raw(",\"git_text\":");
        json.size_text(state.git_bytes);
        json.raw(",\"idle_days\":");
        json.number_or_null(state.idle_days(as_of_unix));
        json.raw(",\"worktrees\":[");
        for (position, (path, exists)) in state.worktrees.iter().enumerate() {
            if position > 0 {
                json.raw(",");
            }
            json.raw("{\"path\":");
            json.string(&path.to_string_lossy());
            json.raw(",\"exists\":");
            json.boolean(*exists);
            json.raw("}");
        }
        json.raw("],\"complete\":");
        json.boolean(state.complete);
        json.raw(",\"problem\":");
        json.string_or_null(state.problem);
        json.raw("}");
    }
    json.raw(if states.is_empty() || limit == 0 {
        "]"
    } else {
        "\n]"
    });
    json.raw(",\n\"omitted\":");
    json.number(states.len().saturating_sub(limit) as u64);
    json.raw(",\n\"visited\":{\"directories\":");
    json.number(tally.directories);
    json.raw(",\"entries\":");
    json.number(tally.entries);
    json.raw("},\n");
    json.errors(tally, 0);
    json.raw(",\n\"entry_limit_reached\":");
    json.boolean(outcome.entry_limit_reached);
    json.raw(",\"time_limit_reached\":");
    json.boolean(outcome.time_limit_reached || time_limit_reached);
    json.raw(",\n\"note\":");
    json.string(REPOS_NOTE);
    json.raw("}\n");
    json.text
}

pub fn agents(settings: &CacheSettings, outcome: &agents::Outcome) -> String {
    let limit = match settings.top {
        0 => usize::MAX,
        top => usize::try_from(top).unwrap_or(usize::MAX),
    };
    let total = outcome
        .agents
        .iter()
        .fold(0_u64, |sum, agent| sum.saturating_add(agent.bytes));
    let worktrees: Vec<&repos::State> = outcome
        .agents
        .iter()
        .flat_map(|agent| agent.worktrees.iter().map(|(state, _)| state))
        .collect();
    let with_work = worktrees
        .iter()
        .filter(|state| {
            matches!(
                state.summary(),
                "uncommitted-work" | "stashed-work" | "unpushed" | "local-only"
            )
        })
        .count() as u64;
    let complete = outcome.agents.iter().all(|agent| agent.complete)
        && failures(&outcome.tally) == 0
        && !outcome.entry_limit_reached
        && !outcome.time_limit_reached;

    let mut json = Json::with_capacity(16 * 1024);
    json.raw("{\"schema\":1,\"command\":\"agents\",\"status\":");
    json.string(if complete { "complete" } else { "partial" });
    json.raw(",\n\"user_profile\":");
    json.string_or_null(
        outcome
            .user_profile
            .as_deref()
            .and_then(|path| path.to_str()),
    );
    json.raw(",\"as_of_unix\":");
    json.number(settings.as_of_unix);
    json.raw(",\"top\":");
    json.number(settings.top);
    json.raw(",\"max_entries\":");
    json.number(settings.max_entries);
    json.raw(",\"max_seconds\":");
    json.number_or_null(settings.max_seconds);
    json.raw(",\n\"totals\":{\"agents\":");
    json.number(outcome.agents.len() as u64);
    json.raw(",\"bytes\":");
    json.number(total);
    json.raw(",\"bytes_text\":");
    json.size_text(total);
    json.raw(",\"worktrees\":");
    json.number(worktrees.len() as u64);
    json.raw(",\"worktrees_with_work\":");
    json.number(with_work);
    json.raw("},\n\"agents\":[");
    for (index, agent) in outcome.agents.iter().take(limit).enumerate() {
        json.raw(if index == 0 { "\n" } else { ",\n" });
        json.raw("{\"id\":");
        json.string(agent.id);
        json.raw(",\"name\":");
        json.string(agent.name);
        json.raw(",\"folders\":[");
        for (position, folder) in agent.folders.iter().enumerate() {
            if position > 0 {
                json.raw(",");
            }
            json.string(&folder.to_string_lossy());
        }
        json.raw("],\"size\":");
        json.number(agent.bytes);
        json.raw(",\"size_text\":");
        json.size_text(agent.bytes);
        json.raw(",\"files\":");
        json.number(agent.files);
        json.raw(",\"idle_days\":");
        json.number_or_null(tier::idle_days(agent.newest_write, settings.as_of_unix));
        json.raw(",\"own_cleanup\":");
        json.string_or_null((!agent.own_cleanup.is_empty()).then_some(agent.own_cleanup));
        json.raw(",\"complete\":");
        json.boolean(agent.complete);
        json.raw(",\n \"parts\":[");
        for (position, part) in agent.parts.iter().enumerate() {
            if position > 0 {
                json.raw(",");
            }
            json.raw("{\"path\":");
            json.string(&part.path.to_string_lossy());
            json.raw(",\"kind\":");
            json.string(part.kind);
            json.raw(",\"size\":");
            json.number(part.bytes);
            json.raw(",\"size_text\":");
            json.size_text(part.bytes);
            json.raw(",\"files\":");
            json.number(part.files);
            json.raw(",\"idle_days\":");
            json.number_or_null(tier::idle_days(part.newest_write, settings.as_of_unix));
            json.raw("}");
        }
        json.raw("],\n \"largest_files\":[");
        for (position, file) in agent.largest_files.iter().enumerate() {
            if position > 0 {
                json.raw(",");
            }
            json.raw("{\"path\":");
            json.string(&file.path.to_string_lossy());
            json.raw(",\"size\":");
            json.number(file.size);
            json.raw(",\"size_text\":");
            json.size_text(file.size);
            json.raw(",\"category\":");
            json.string(file.category.as_str());
            json.raw(",\"idle_days\":");
            json.number_or_null(tier::idle_days(file.written, settings.as_of_unix));
            json.raw("}");
        }
        json.raw("],\n \"worktrees\":[");
        for (position, (state, bytes)) in agent.worktrees.iter().enumerate() {
            if position > 0 {
                json.raw(",");
            }
            json.raw("{\"path\":");
            json.string(&state.path.to_string_lossy());
            json.raw(",\"summary\":");
            json.string(state.summary());
            json.raw(",\"branch\":");
            json.string_or_null(state.branch.as_deref());
            json.raw(",\"main_repository\":");
            json.string_or_null(
                state
                    .main_repository
                    .as_deref()
                    .and_then(|path| path.to_str()),
            );
            json.raw(",\"main_repository_exists\":");
            match &state.main_repository {
                Some(main) => json.boolean(main.is_dir()),
                None => json.raw("null"),
            }
            json.raw(",\"staged_files\":");
            json.number_or_null(state.staged_files);
            json.raw(",\"changed_files\":");
            json.number(state.changed_files);
            json.raw(",\"untracked_files\":");
            json.number(state.untracked_files);
            json.raw(",\"size\":");
            json.number(*bytes);
            json.raw(",\"size_text\":");
            json.size_text(*bytes);
            json.raw(",\"idle_days\":");
            json.number_or_null(state.idle_days(settings.as_of_unix));
            json.raw("}");
        }
        json.raw("]}");
    }
    json.raw(if outcome.agents.is_empty() {
        "]"
    } else {
        "\n]"
    });
    json.raw(",\n\"known_agents\":");
    json.number(outcome.known as u64);
    json.raw(",\"refused\":");
    json.number(outcome.refused);
    json.raw(",\n\"visited\":{\"directories\":");
    json.number(outcome.tally.directories);
    json.raw(",\"entries\":");
    json.number(outcome.tally.entries);
    json.raw("},\n");
    json.errors(&outcome.tally, 0);
    json.raw(",\n\"entry_limit_reached\":");
    json.boolean(outcome.entry_limit_reached);
    json.raw(",\"time_limit_reached\":");
    json.boolean(outcome.time_limit_reached);
    json.raw(",\n\"note\":");
    json.string(AGENTS_NOTE);
    json.raw("}\n");
    json.text
}

pub fn virtual_disks(as_of_unix: u64, outcome: &virtualdisks::Outcome) -> String {
    let total = outcome
        .disks
        .iter()
        .fold(0_u64, |sum, disk| sum.saturating_add(disk.size));
    let docker = &outcome.docker;
    let mut json = Json::with_capacity(4096);
    json.raw("{\"schema\":1,\"command\":\"virtual\",\"status\":");
    json.string(if docker.state == "no-answer" {
        "partial"
    } else {
        "complete"
    });
    json.raw(",\"as_of_unix\":");
    json.number(as_of_unix);
    json.raw(",\n\"totals\":{\"disks\":");
    json.number(outcome.disks.len() as u64);
    json.raw(",\"disk_bytes\":");
    json.number(total);
    json.raw(",\"disk_text\":");
    json.size_text(total);
    json.raw("},\n\"disks\":[");
    for (index, disk) in outcome.disks.iter().enumerate() {
        json.raw(if index == 0 { "\n" } else { ",\n" });
        json.raw("{\"owner\":");
        json.string(disk.owner);
        json.raw(",\"name\":");
        json.string(&disk.name);
        json.raw(",\"path\":");
        json.string(&disk.path.to_string_lossy());
        json.raw(",\"size\":");
        json.number(disk.size);
        json.raw(",\"size_text\":");
        json.size_text(disk.size);
        json.raw(",\"allocated\":");
        json.number_or_null(disk.allocated);
        json.raw(",\"allocated_text\":");
        json.size_text_or_null(disk.allocated);
        json.raw(",\"sparse\":");
        json.boolean(disk.sparse);
        json.raw(",\"wsl_version\":");
        json.number_or_null(disk.wsl_version.map(u64::from));
        json.raw(",\"idle_days\":");
        json.number_or_null(tier::idle_days(disk.newest_write, as_of_unix));
        json.raw(",\"compact_with\":");
        json.string(if disk.owner == "wsl" {
            virtualdisks::WSL_COMPACT
        } else {
            virtualdisks::DOCKER_COMPACT
        });
        json.raw("}");
    }
    json.raw(if outcome.disks.is_empty() { "]" } else { "\n]" });
    json.raw(",\n\"docker\":{\"state\":");
    json.string(docker.state);
    for (name, usage) in [
        ("images", docker.images),
        ("containers", docker.containers),
        ("volumes", docker.volumes),
        ("build_cache", docker.build_cache),
    ] {
        json.raw(",\"");
        json.raw(name);
        json.raw("\":{\"count\":");
        json.number(usage.count);
        json.raw(",\"active\":");
        json.number(usage.active);
        json.raw(",\"bytes\":");
        json.number(usage.bytes);
        json.raw(",\"bytes_text\":");
        json.size_text(usage.bytes);
        json.raw(",\"reclaimable\":");
        json.number(usage.reclaimable);
        json.raw(",\"reclaimable_text\":");
        json.size_text(usage.reclaimable);
        json.raw("}");
    }
    json.raw(",\"clear_with\":");
    json.string(virtualdisks::DOCKER_PRUNE);
    json.raw("},\n\"note\":");
    json.string(VIRTUAL_NOTE);
    json.raw("}\n");
    json.text
}

pub fn toolchains(
    as_of_unix: u64,
    max_seconds: Option<u64>,
    outcome: &toolchains::Outcome,
) -> String {
    let sum = |versions: &mut dyn Iterator<Item = &toolchains::Version>| {
        versions.fold((0_u64, 0_u64), |(count, bytes), version| {
            (count + 1, bytes.saturating_add(version.bytes))
        })
    };
    let (all, all_bytes) = sum(&mut outcome
        .families
        .iter()
        .flat_map(|family| family.versions.iter()));
    let (older, older_bytes) = sum(&mut outcome
        .families
        .iter()
        .flat_map(|family| family.versions.iter())
        .filter(|version| version.older));
    let mut json = Json::with_capacity(16 * 1024);
    json.raw("{\"schema\":1,\"command\":\"toolchains\",\"status\":");
    json.string(if outcome.time_limit_reached {
        "partial"
    } else {
        "complete"
    });
    json.raw(",\"as_of_unix\":");
    json.number(as_of_unix);
    json.raw(",\"max_seconds\":");
    json.number_or_null(max_seconds);
    json.raw(",\n\"totals\":{\"families\":");
    json.number(outcome.families.len() as u64);
    json.raw(",\"versions\":");
    json.number(all);
    json.raw(",\"bytes\":");
    json.number(all_bytes);
    json.raw(",\"bytes_text\":");
    json.size_text(all_bytes);
    json.raw(",\"older_versions\":");
    json.number(older);
    json.raw(",\"older_bytes\":");
    json.number(older_bytes);
    json.raw(",\"older_text\":");
    json.size_text(older_bytes);
    json.raw("},\n\"families\":[");
    for (index, family) in outcome.families.iter().enumerate() {
        let (count, bytes) = sum(&mut family.versions.iter());
        let (old_count, old_bytes) =
            sum(&mut family.versions.iter().filter(|version| version.older));
        json.raw(if index == 0 { "\n" } else { ",\n" });
        json.raw("{\"id\":");
        json.string(family.id);
        json.raw(",\"name\":");
        json.string(family.name);
        json.raw(",\"location\":");
        json.string(&family.location.to_string_lossy());
        json.raw(",\"versions_count\":");
        json.number(count);
        json.raw(",\"size\":");
        json.number(bytes);
        json.raw(",\"size_text\":");
        json.size_text(bytes);
        json.raw(",\"older_versions\":");
        json.number(old_count);
        json.raw(",\"older_bytes\":");
        json.number(old_bytes);
        json.raw(",\"older_text\":");
        json.size_text(old_bytes);
        json.raw(",\"uninstall_with\":");
        json.string(family.uninstall);
        json.raw(",\n \"versions\":[");
        for (position, version) in family.versions.iter().enumerate() {
            if position > 0 {
                json.raw(",");
            }
            json.raw("{\"name\":");
            json.string(&version.name);
            json.raw(",\"group\":");
            json.string(&version.group);
            json.raw(",\"path\":");
            json.string(&version.path.to_string_lossy());
            json.raw(",\"size\":");
            json.number(version.bytes);
            json.raw(",\"size_text\":");
            json.size_text(version.bytes);
            json.raw(",\"files\":");
            json.number(version.files);
            json.raw(",\"idle_days\":");
            json.number_or_null(tier::idle_days(version.newest_write, as_of_unix));
            json.raw(",\"in_use\":");
            match version.in_use {
                Some(flag) => json.boolean(flag),
                None => json.raw("null"),
            }
            json.raw(",\"older\":");
            json.boolean(version.older);
            json.raw("}");
        }
        json.raw("]}");
    }
    json.raw(if outcome.families.is_empty() {
        "]"
    } else {
        "\n]"
    });
    json.raw(",\n\"known_families\":");
    json.number(outcome.known as u64);
    json.raw(",\"time_limit_reached\":");
    json.boolean(outcome.time_limit_reached);
    json.raw(",\n\"note\":");
    json.string(TOOLCHAINS_NOTE);
    json.raw("}\n");
    json.text
}

/// Everything in a tally that makes a report partial.
fn failures(tally: &Tally) -> u64 {
    tally.access_denied + tally.disappeared + tally.other_errors + tally.unvisited_directories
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
        json::push_string(&mut self.text, value);
    }

    /// Appends ranked file rows, one per line, and returns how many were
    /// left out because their path is not valid Unicode.
    fn file_rows(&mut self, rows: &[FileRow], as_of_unix: u64, with_protected: bool) -> u64 {
        let mut skipped = 0;
        let mut listed = 0;
        for row in rows {
            let Some(path) = row.path.to_str() else {
                skipped += 1;
                continue;
            };
            self.raw(if listed == 0 { "\n" } else { ",\n" });
            listed += 1;
            self.raw("{\"path\":");
            self.string(path);
            self.raw(",\"size\":");
            self.number(row.size);
            self.raw(",\"size_text\":");
            self.size_text(row.size);
            self.raw(",\"category\":");
            self.string(row.category.as_str());
            self.raw(",\"idle_days\":");
            self.number_or_null(tier::idle_days(row.written, as_of_unix));
            if with_protected {
                self.raw(",\"protected\":");
                self.boolean(row.protected);
            }
            self.raw("}");
        }
        if listed > 0 {
            self.raw("\n");
        }
        skipped
    }

    /// Appends at most `limit` measured locations, one per line, and
    /// returns how many were left out because their path is not valid Unicode.
    fn locations(&mut self, locations: &[Location], limit: usize, as_of_unix: u64) -> u64 {
        let mut skipped = 0;
        let mut listed = 0;
        for location in locations.iter().take(limit) {
            let Some(path) = location.path.to_str() else {
                skipped += 1;
                continue;
            };
            self.raw(if listed == 0 { "\n" } else { ",\n" });
            listed += 1;
            self.raw("{\"id\":");
            self.string(&location.id);
            self.raw(",\"kind\":");
            self.string(location.kind.as_str());
            self.raw(",\"path\":");
            self.string(path);
            self.raw(",\"size\":");
            self.number(location.bytes);
            self.raw(",\"size_text\":");
            self.size_text(location.bytes);
            self.raw(",\"files\":");
            self.number(location.files);
            self.raw(",\"idle_days\":");
            self.number_or_null(tier::idle_days(location.newest_write, as_of_unix));
            self.raw(",\"complete\":");
            self.boolean(location.complete);
            self.raw(",\"description\":");
            self.string(location.description);
            if location.kind == caches::Kind::ToolFolder {
                self.raw(",\"sensitive\":");
                self.boolean(location.sensitive);
            } else {
                self.raw(",\"clear_with\":");
                self.string(location.clear_with);
            }
            self.raw(",\"largest\":[");
            for (position, part) in location.parts.iter().enumerate() {
                if position > 0 {
                    self.raw(",");
                }
                self.raw("{\"name\":");
                self.string(&part.name);
                self.raw(",\"size\":");
                self.number(part.bytes);
                self.raw(",\"size_text\":");
                self.size_text(part.bytes);
                self.raw(",\"idle_days\":");
                self.number_or_null(tier::idle_days(part.newest_write, as_of_unix));
                self.raw("}");
            }
            self.raw("]}");
        }
        if listed > 0 {
            self.raw("\n");
        }
        skipped
    }

    /// Appends the `errors` and `error_samples` members.
    fn errors(&mut self, tally: &Tally, unrepresentable: u64) {
        self.raw("\"errors\":{\"access_denied\":");
        self.number(tally.access_denied);
        self.raw(",\"disappeared\":");
        self.number(tally.disappeared);
        self.raw(",\"other\":");
        self.number(tally.other_errors);
        self.raw(",\"unrepresentable_paths\":");
        self.number(unrepresentable);
        self.raw(",\"unvisited_directories\":");
        self.number(tally.unvisited_directories);
        self.raw("},\n\"error_samples\":[");
        let mut first = true;
        for sample in &tally.failed {
            let Some(path) = sample.path.to_str() else {
                continue;
            };
            self.raw(if first { "\n" } else { ",\n" });
            first = false;
            self.raw("{\"path\":");
            self.string(path);
            self.raw(",\"error\":");
            self.string(sample.failure.as_str());
            self.raw("}");
        }
        self.raw(if first { "]" } else { "\n]" });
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
pub(crate) fn size_text(bytes: u64) -> String {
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
