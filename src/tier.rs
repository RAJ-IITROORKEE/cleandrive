//! Policy: turns what the walk observed about a target into a tier.
//!
//! Tier 1 means all four of these hold:
//! - the rule's category regenerates, and for dependencies and build output
//!   a matching manifest sits beside the target;
//! - the target's project is under version control, which is what tells a
//!   developer's project from an installed tool or an editor extension;
//! - no file in the target's project was written for the idle period;
//! - the target and everything the evidence rests on was fully read.
//!
//! Everything else is tier 2, with the reasons that kept it there. A target
//! that a policy keeps is always tier 2. A tier is a review priority. It is
//! never permission to delete.

use crate::rules::{Category, Rule};
use crate::walk::{Project, Target};

/// Windows file times count 100-nanosecond steps from 1601-01-01.
const FILETIME_PER_SECOND: u64 = 10_000_000;
const SECONDS_PER_DAY: u64 = 86_400;
/// Seconds from 1601-01-01 to 1970-01-01.
const UNIX_EPOCH_AS_FILETIME_SECONDS: u64 = 11_644_473_600;

pub struct Clock {
    /// The moment ages are measured from, in seconds since 1970-01-01 UTC.
    pub as_of_unix: u64,
    /// A project counts as idle when nothing in it was written for this long.
    pub inactive_days: u64,
    /// Keeps leftovers that a policy names out of tier 1.
    pub keeper: Option<std::sync::Arc<crate::policy::Keeper>>,
}

pub struct Verdict {
    pub tier: u8,
    /// For tier 1, what qualified it. For tier 2, what kept it out of tier 1.
    pub why: Vec<&'static str>,
    /// Whole days since the newest write seen in the project. `None` when no
    /// file was seen at all.
    pub idle_days: Option<u64>,
    /// The manifest found beside the target that shows it can be produced
    /// again. `None` when the rule needs none or none was found.
    pub manifest: Option<&'static str>,
}

pub fn judge(target: &Target, project: &Project, clock: &Clock) -> Verdict {
    let rule: &Rule = target.rule;
    let manifest = project.manifests.first_for(rule.needs);
    let idle_days = idle_days(project.newest_write, clock.as_of_unix);
    let mut blockers = Vec::new();

    match rule.category {
        Category::Review => blockers.push("review-rule"),
        Category::Cache => {}
        Category::Dependencies | Category::BuildOutput => {
            if manifest.is_none() {
                blockers.push("no-manifest");
            }
        }
    }
    if !project.version_controlled {
        blockers.push("not-version-controlled");
    }
    match idle_days {
        None => blockers.push("unknown-age"),
        Some(days) if days < clock.inactive_days => blockers.push("active"),
        Some(_) => {}
    }
    if !target.complete || !project.evidence_complete {
        blockers.push("incomplete-evidence");
    }
    if let Some(kept) = clock
        .keeper
        .as_ref()
        .and_then(|keeper| keeper.keeps(&target.path))
    {
        blockers.push(kept.code());
    }

    if blockers.is_empty() {
        Verdict {
            tier: 1,
            why: vec!["regenerable", "version-controlled", "idle"],
            idle_days,
            manifest,
        }
    } else {
        Verdict {
            tier: 2,
            why: blockers,
            idle_days,
            manifest,
        }
    }
}

/// Whole days between a Windows file time and the clock. A write that lies
/// in the future counts as zero days ago.
pub fn idle_days(newest_write: u64, as_of_unix: u64) -> Option<u64> {
    if newest_write == 0 {
        return None;
    }
    let written_unix =
        (newest_write / FILETIME_PER_SECOND).saturating_sub(UNIX_EPOCH_AS_FILETIME_SECONDS);
    Some(as_of_unix.saturating_sub(written_unix) / SECONDS_PER_DAY)
}
