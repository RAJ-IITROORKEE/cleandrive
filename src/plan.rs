//! Policy: which leftover folders go into a removal plan.
//!
//! A plan is a list of exact items for a person to look at. Making one
//! removes nothing; this program has no command that removes. Each item
//! carries what is needed to recognise the same folder again later: its
//! path, its size, its number of files, its newest write, and which folder
//! on disk the path referred to when the plan was made.
//!
//! Only two kinds of folder can be an item: a tier 1 leftover, and a
//! leftover that the person named themselves. Nothing else gets in.

use std::path::{Path, PathBuf};

use crate::sha256::{Digest, Sha256};
use crate::tier::{self, Clock, Verdict};
use crate::volume::{self, FileIdentity};
use crate::walk::{Outcome, Target};

pub struct Item<'a> {
    pub target: &'a Target,
    /// Checked to be valid Unicode.
    pub path: &'a str,
    pub verdict: Verdict,
    /// True when the person named the folder with `--include`.
    pub named: bool,
    pub identity: FileIdentity,
}

/// What a group of targets adds up to.
#[derive(Clone, Copy, Default)]
pub struct Sum {
    pub targets: u64,
    pub bytes: u64,
}

impl Sum {
    fn add(&mut self, target: &Target) {
        self.targets += 1;
        self.bytes = self.bytes.saturating_add(target.logical_bytes);
    }
}

pub struct Plan<'a> {
    /// Largest first, equal sizes in path order. An item's number is its
    /// position here, counted from 1.
    pub items: Vec<Item<'a>>,
    /// Tier 1 leftovers that `top` left out.
    pub tier1_left_out: Sum,
    /// Tier 2 leftovers that were not named.
    pub tier2_left_out: Sum,
    /// Tier 1 leftovers whose folder could not be identified on disk, or
    /// whose path is not valid Unicode. They cannot be recognised again, so
    /// they are not planned.
    pub unidentified: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A named path is not a leftover folder that the scan found.
    NotALeftover,
    /// A named leftover could not be read completely, so its size is unknown.
    Incomplete,
    /// A named leftover could not be identified on disk.
    Unidentified,
    /// A named leftover is kept by a policy.
    Kept,
}

impl Refusal {
    pub fn reason(self) -> &'static str {
        match self {
            Refusal::NotALeftover => {
                "a folder named with --include is not a leftover folder that this scan found"
            }
            Refusal::Incomplete => {
                "a folder named with --include could not be read completely, so it cannot be planned"
            }
            Refusal::Unidentified => {
                "a folder named with --include could not be identified on disk"
            }
            Refusal::Kept => {
                "a folder named with --include is kept by a policy file (.cleandrive.toml), \
                 so it cannot be planned"
            }
        }
    }
}

/// Chooses the items. `named` holds absolute paths; `top` limits the tier 1
/// items to the largest ones, and zero means no limit.
pub fn build<'a>(
    outcome: &'a Outcome,
    clock: &Clock,
    named: &[PathBuf],
    top: u64,
) -> Result<Plan<'a>, Refusal> {
    // Every name must be a leftover of this scan. Windows paths do not
    // differ by letter case.
    let is_named = |target: &Target| named.iter().any(|path| same_path(path, &target.path));
    if named.iter().any(|path| {
        !outcome
            .targets
            .iter()
            .any(|target| same_path(path, &target.path))
    }) {
        return Err(Refusal::NotALeftover);
    }

    let mut plan = Plan {
        items: Vec::new(),
        tier1_left_out: Sum::default(),
        tier2_left_out: Sum::default(),
        unidentified: 0,
    };
    let mut candidates: Vec<(&Target, Verdict, bool)> = Vec::new();
    for target in &outcome.targets {
        let verdict = tier::judge(target, &outcome.projects[target.project], clock);
        let named = is_named(target);
        if named && !target.complete {
            return Err(Refusal::Incomplete);
        }
        if named
            && verdict
                .why
                .iter()
                .any(|why| matches!(*why, "kept-by-policy" | "policy-unreadable"))
        {
            return Err(Refusal::Kept);
        }
        if named || verdict.tier == 1 {
            candidates.push((target, verdict, named));
        } else {
            plan.tier2_left_out.add(target);
        }
    }
    candidates.sort_by(|(left, _, _), (right, _, _)| {
        right
            .logical_bytes
            .cmp(&left.logical_bytes)
            .then_with(|| left.path.cmp(&right.path))
    });

    let mut tier1_listed = 0_u64;
    for (target, verdict, named) in candidates {
        if !named && top != 0 && tier1_listed == top {
            plan.tier1_left_out.add(target);
            continue;
        }
        let known = target
            .path
            .to_str()
            .zip(volume::path_identity(&target.path));
        let Some((path, identity)) = known else {
            if named {
                return Err(Refusal::Unidentified);
            }
            plan.unidentified += 1;
            continue;
        };
        tier1_listed += u64::from(!named);
        plan.items.push(Item {
            target,
            path,
            verdict,
            named,
            identity,
        });
    }
    Ok(plan)
}

fn same_path(left: &Path, right: &Path) -> bool {
    match (left.to_str(), right.to_str()) {
        (Some(left), Some(right)) => left.to_lowercase() == right.to_lowercase(),
        _ => left == right,
    }
}

/// A digest over everything that identifies the items, in order. Two plans
/// with the same id list the same folders in the same state.
pub fn id(items: &[Item]) -> Digest {
    let mut hasher = Sha256::new();
    for (index, item) in items.iter().enumerate() {
        let line = format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            index + 1,
            item.path,
            item.target.logical_bytes,
            item.target.files,
            item.target.newest_write,
            item.identity.volume_serial,
            item.identity.file_index,
        );
        hasher.update(line.as_bytes());
    }
    hasher.finish()
}
