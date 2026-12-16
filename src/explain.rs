//! Explain: everything CleanDrive knows about one file or folder, in one
//! answer: what it is, who owns it, how big and how old it is, whether Git
//! tracks it, whether a policy keeps it, how it comes back if it goes, and
//! how risky removing it would be.
//!
//! It reads; it never changes anything. The risk is deliberately cautious:
//! anything CleanDrive cannot place is a reason to look closer, not to act.

use std::fmt::Write as _;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::budget::Deadline;
use crate::entry::{self, EntryKind};
use crate::json;
use crate::manifest::ManifestSet;
use crate::report::size_text;
use crate::rules::{self, Category as RuleCategory};
use crate::tier::{self, Clock};
use crate::walk::{self, Limits};
use crate::{agents, caches, policy, repos, scope, survey, toolchains, winspace};

pub struct Request {
    pub path: PathBuf,
    pub as_of_unix: u64,
    pub deadline: Deadline,
    pub workers: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Risk {
    Low,
    Medium,
    High,
}

impl Risk {
    fn as_str(self) -> &'static str {
        match self {
            Risk::Low => "low",
            Risk::Medium => "medium",
            Risk::High => "high",
        }
    }
}

/// One thing that is known about the path.
struct Fact {
    source: &'static str,
    /// The id of the known item that matched, such as `npm-cache`.
    id: String,
    /// The folder the known item is, when the path lies inside it.
    location: Option<PathBuf>,
    detail: String,
    /// How it comes back, or how its owner clears it.
    action: String,
    risk: Risk,
    suggestion: &'static str,
}

fn idle_days(file_time: u64, as_of_unix: u64) -> Option<u64> {
    tier::idle_days(file_time, as_of_unix)
}

/// The nearest folder at or above `start` that holds a manifest or a
/// version-control entry: the project it belongs to.
fn project_of(start: &Path) -> Option<(PathBuf, Vec<&'static str>, bool)> {
    for folder in start.ancestors() {
        let Ok(reader) = fs::read_dir(folder) else {
            continue;
        };
        let mut manifests = ManifestSet::default();
        let mut repository = false;
        for item in reader.flatten() {
            if let Some(name) = item.file_name().to_str() {
                manifests.note(name);
                repository |= rules::version_control_kind(name).is_some();
            }
        }
        if repository || !manifests.is_empty() {
            return Some((
                folder.to_path_buf(),
                manifests.names().collect(),
                repository,
            ));
        }
    }
    None
}

/// The repository that holds `path`: the nearest folder at or above it
/// with a `.git` entry.
fn repository_of(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|folder| folder.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Explains one path. Says why when it cannot.
pub fn run(request: &Request) -> Result<String, String> {
    let path = &request.path;
    let metadata = fs::symlink_metadata(path).map_err(|_| "the path does not exist".to_string())?;
    let kind = entry::classify_with(&metadata, || path.clone());
    let kind_text = match kind {
        EntryKind::File => "file",
        EntryKind::Directory => "folder",
        EntryKind::OsDirectory => "windows-folder",
        EntryKind::Link => "link",
        EntryKind::NotLocal => "cloud-only",
    };

    // Size and age.
    let (mut bytes, mut files, mut newest, mut complete) = (None, None, None, true);
    match kind {
        EntryKind::File | EntryKind::NotLocal => {
            bytes = Some(metadata.len());
            files = Some(1);
            newest = Some(metadata.last_write_time());
        }
        EntryKind::Directory | EntryKind::OsDirectory => {
            let options = survey::Options {
                max_entries: 5_000_000,
                workers: request.workers,
                deadline: request.deadline,
                folder_depth: 0,
                top: 0,
                stale_before: 0,
                candidate_min_size: None,
            };
            let measured = survey::run(path, &options);
            let tally = &measured.tally;
            bytes = Some(measured.folders[0].bytes);
            files = Some(measured.folders[0].files);
            newest = Some(measured.folders[0].newest_write).filter(|time| *time > 0);
            complete = tally.access_denied + tally.disappeared + tally.other_errors == 0
                && tally.unvisited_directories == 0
                && !measured.entry_limit_reached
                && !measured.time_limit_reached;
        }
        EntryKind::Link => {}
    }
    let link_target = (kind == EntryKind::Link)
        .then(|| fs::read_link(path).ok())
        .flatten();

    let mut facts: Vec<Fact> = Vec::new();

    // Windows and installed software.
    if let Some(item) = winspace::identify(path) {
        facts.push(Fact {
            id: item.id.to_string(),
            location: None,
            source: "windows",
            detail: format!("{}, kept by Windows", item.name),
            action: item.clear_with.to_string(),
            risk: if item.never_by_hand {
                Risk::High
            } else {
                Risk::Medium
            },
            suggestion: if item.never_by_hand {
                "Leave alone"
            } else {
                "Review"
            },
        });
    } else if rules::is_protected_path(path)
        && caches::identify(path).is_none()
        && agents::identify(path).is_none()
    {
        facts.push(Fact {
            id: String::new(),
            location: None,
            source: "protected",
            detail: "lies in a location that belongs to Windows, installed software or a tool's settings".to_string(),
            action: "remove it only with the program that owns it".to_string(),
            risk: Risk::High,
            suggestion: "Leave alone",
        });
    }

    // Caches, agents and toolchains.
    if let Some(cache) = caches::identify(path) {
        let is_tool_folder = cache.kind == "tool-folder";
        facts.push(Fact {
            id: cache.id.to_string(),
            location: Some(cache.location.clone()),
            source: if is_tool_folder {
                "tool-folder"
            } else {
                "cache"
            },
            detail: format!("{} ({})", cache.description, cache.id),
            action: if is_tool_folder {
                "a tool's own folder; use the tool to trim it".to_string()
            } else {
                cache.clear_with.to_string()
            },
            risk: if cache.sensitive {
                Risk::High
            } else if is_tool_folder {
                Risk::Medium
            } else {
                Risk::Low
            },
            suggestion: if cache.sensitive {
                "Leave alone"
            } else if is_tool_folder {
                "Review"
            } else {
                "Clear with its tool"
            },
        });
    }
    if let Some(agent) = agents::identify(path) {
        facts.push(Fact {
            id: agent.id.to_string(),
            location: Some(agent.location.clone()),
            source: "agent",
            detail: match agent.part {
                Some(part) => format!("kept by {}: {part}", agent.name),
                None => format!("kept by {}", agent.name),
            },
            action: if agent.own_cleanup.is_empty() {
                "the agent has no documented way to trim it; run cleandrive agents --json for its parts and worktrees".to_string()
            } else {
                agent.own_cleanup.to_string()
            },
            risk: if agent.part == Some("worktrees") { Risk::High } else { Risk::Medium },
            suggestion: "Review",
        });
    }
    if let Some(family) = toolchains::identify(path) {
        facts.push(Fact {
            id: family.id.to_string(),
            location: Some(family.location.clone()),
            source: "toolchain",
            detail: match &family.version {
                Some(version) => format!("{}: version {version}", family.name),
                None => family.name.to_string(),
            },
            action: format!(
                "{}; run cleandrive toolchains --json to see which version is in use",
                family.uninstall
            ),
            risk: Risk::Medium,
            suggestion: "Review",
        });
    }

    // Development leftovers: the path itself, or a folder above it.
    let leftover = path.ancestors().find_map(|folder| {
        let name = folder.file_name()?.to_str()?;
        rules::match_directory(name).map(|rule| (folder.to_path_buf(), rule))
    });
    let rules_settings = policy::settings(path.parent()).ok();
    let is_leftover = leftover.is_some();
    if let Some((folder, rule)) = leftover {
        let itself = folder == *path;
        let mut fact = Fact {
            id: rule.id.to_string(),
            location: Some(folder.clone()),
            source: "leftover",
            detail: if itself {
                format!("{} ({})", rule.description, rule.id)
            } else {
                format!(
                    "inside {} ({}), {}",
                    folder.display(),
                    rule.id,
                    rule.description
                )
            },
            action: rule.regenerate.to_string(),
            risk: Risk::Medium,
            suggestion: "Review",
        };
        if matches!(rule.category, RuleCategory::Review) {
            fact.suggestion = "Review";
        } else if let Some(parent) = folder.parent() {
            // Judge it exactly as dev scan does, from the folder that holds it.
            let limits = Limits {
                max_depth: 64,
                max_entries: 5_000_000,
                workers: request.workers,
                deadline: request.deadline,
                every_project: false,
                ignore: Vec::new(),
            };
            let outcome = walk::scan(parent, scope::is_inside_repository(parent), &limits);
            let clock = Clock {
                as_of_unix: request.as_of_unix,
                inactive_days: rules_settings
                    .as_ref()
                    .and_then(|settings| settings.inactive_days)
                    .unwrap_or(30),
                keeper: rules_settings
                    .as_ref()
                    .map(|settings| std::sync::Arc::new(settings.keeper())),
            };
            if let Some(target) = outcome.targets.iter().find(|target| {
                scope::within(&target.path, &folder) && scope::within(&folder, &target.path)
            }) {
                let verdict = tier::judge(target, &outcome.projects[target.project], &clock);
                if verdict.tier == 1 {
                    fact.risk = Risk::Low;
                    fact.suggestion = "Remove candidate";
                    let _ = write!(fact.detail, "; tier 1: {}", verdict.why.join(", "));
                } else {
                    let _ = write!(fact.detail, "; tier 2: {}", verdict.why.join(", "));
                }
            }
        }
        facts.push(fact);
    }

    // Git.
    let repository = repository_of(path);
    let mut git_member = String::from("null");
    if let Some(root) = &repository {
        let relative = path
            .strip_prefix(root)
            .map(|rest| rest.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let inside_git_data = relative == ".git" || relative.starts_with(".git/");
        let tracked = if inside_git_data {
            None
        } else {
            repos::tracked_files(root, &relative)
        };
        git_member = String::from("{\"repository\":");
        json::push_string(&mut git_member, &root.to_string_lossy());
        let _ = write!(
            git_member,
            ",\"inside_git_data\":{inside_git_data},\"tracked_files\":{}",
            tracked.map_or("null".to_string(), |count| count.to_string())
        );
        if inside_git_data {
            facts.push(Fact {
                id: String::new(),
                location: None,
                source: "git-data",
                detail: "part of the repository's own data: its history and branches".to_string(),
                action: "never remove it by hand; git gc and git prune trim it".to_string(),
                risk: Risk::High,
                suggestion: "Keep",
            });
        } else if relative.is_empty() || kind == EntryKind::Directory {
            let state = repos::inspect(root, request.deadline);
            let unsaved =
                state.changed_files + state.deleted_files + state.untracked_files + state.stashes
                    > 0
                    || state.remote_state != "known";
            let _ = write!(
                git_member,
                ",\"remote_state\":\"{}\",\"changed_files\":{},\"untracked_files\":{},\"stashes\":{}",
                state.remote_state, state.changed_files, state.untracked_files, state.stashes
            );
            if tracked == Some(0) && !is_leftover && !relative.is_empty() {
                facts.push(Fact {
                    id: String::new(),
                    location: None,
                    source: "git",
                    detail: "in a Git repository but not tracked by it (ignored or never added): Git holds no copy".to_string(),
                    action: "look at what is inside; nothing brings it back once it is gone".to_string(),
                    risk: Risk::Medium,
                    suggestion: "Look closer",
                });
            }
            if relative.is_empty() || tracked.unwrap_or(0) > 0 {
                facts.push(Fact {
                    id: String::new(),
                    location: None,
                    source: "git",
                    detail: format!(
                        "in a Git repository{}",
                        if unsaved {
                            " that holds work which may exist nowhere else (uncommitted, unpushed or stashed)"
                        } else {
                            " whose commits are known to its remote"
                        }
                    ),
                    action: "run cleandrive repos --json on it before deciding".to_string(),
                    risk: if unsaved { Risk::High } else { Risk::Medium },
                    suggestion: if unsaved { "Keep" } else { "Review" },
                });
            }
        } else if tracked == Some(0) && !is_leftover {
            facts.push(Fact {
                id: String::new(),
                location: None,
                source: "git",
                detail: "in a Git repository but not tracked by it (ignored or never added): Git holds no copy".to_string(),
                action: "look at what is inside; nothing brings it back once it is gone".to_string(),
                risk: Risk::Medium,
                suggestion: "Look closer",
            });
        } else if tracked.unwrap_or(0) > 0 {
            facts.push(Fact {
                id: String::new(),
                location: None,
                source: "git",
                detail: "tracked by Git: committed versions stay in the history".to_string(),
                action: "git restore brings back the committed version".to_string(),
                risk: Risk::Medium,
                suggestion: "Review",
            });
        }
        git_member.push('}');
    }

    // Policy.
    let mut kept = false;
    let mut ignored = false;
    if let Some(settings) = &rules_settings {
        kept = settings.keeper().keeps(path).is_some();
        ignored = policy::matches_any(&settings.ignore, path);
    }
    if kept {
        facts.push(Fact {
            id: String::new(),
            location: None,
            source: "policy",
            detail: "a .cleandrive.toml keeps it".to_string(),
            action: "it is never offered for removal".to_string(),
            risk: Risk::High,
            suggestion: "Keep",
        });
    }

    let project = if kind == EntryKind::Directory {
        project_of(path)
    } else {
        path.parent().and_then(project_of)
    };

    if facts.is_empty() {
        facts.push(Fact {
            id: String::new(),
            location: None,
            source: "unknown",
            detail: "CleanDrive does not recognise it".to_string(),
            action: "look at what is inside before deciding".to_string(),
            risk: Risk::Medium,
            suggestion: "Look closer",
        });
    }
    if kind == EntryKind::Link {
        facts.push(Fact {
            id: String::new(),
            location: None,
            source: "link",
            detail: "a link or junction; removing the link does not remove what it points to, and CleanDrive never follows it".to_string(),
            action: String::new(),
            risk: Risk::Medium,
            suggestion: "Review",
        });
    }
    if kind == EntryKind::NotLocal {
        facts.push(Fact {
            id: String::new(),
            location: None,
            source: "cloud-only",
            detail: "its content is not stored on this disk; it takes almost no space here"
                .to_string(),
            action: "free it in the sync app (OneDrive and the like), not here".to_string(),
            risk: Risk::Medium,
            suggestion: "Leave alone",
        });
    }
    let worst = facts
        .iter()
        .max_by_key(|fact| fact.risk)
        .expect("at least one fact");
    let (risk, suggestion) = (worst.risk, worst.suggestion);

    let mut out = String::with_capacity(4096);
    out.push_str("{\"schema\":1,\"command\":\"explain\",\"status\":");
    json::push_string(&mut out, if complete { "complete" } else { "partial" });
    out.push_str(",\n\"path\":");
    json::push_string(&mut out, &path.to_string_lossy());
    out.push_str(",\"kind\":");
    json::push_string(&mut out, kind_text);
    out.push_str(",\"link_target\":");
    match &link_target {
        Some(target) => json::push_string(&mut out, &target.to_string_lossy()),
        None => out.push_str("null"),
    }
    let number = |value: Option<u64>| value.map_or("null".to_string(), |value| value.to_string());
    let _ = write!(out, ",\n\"size\":{},\"size_text\":", number(bytes));
    match bytes {
        Some(bytes) => json::push_string(&mut out, &size_text(bytes)),
        None => out.push_str("null"),
    }
    let _ = write!(
        out,
        ",\"files\":{},\"idle_days\":{}",
        number(files),
        number(newest.and_then(|time| idle_days(time, request.as_of_unix)))
    );
    out.push_str(",\n\"facts\":[");
    for (index, fact) in facts.iter().enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str("{\"source\":");
        json::push_string(&mut out, fact.source);
        out.push_str(",\"id\":");
        if fact.id.is_empty() {
            out.push_str("null");
        } else {
            json::push_string(&mut out, &fact.id);
        }
        out.push_str(",\"location\":");
        match &fact.location {
            Some(location) => json::push_string(&mut out, &location.to_string_lossy()),
            None => out.push_str("null"),
        }
        out.push_str(",\"detail\":");
        json::push_string(&mut out, &fact.detail);
        out.push_str(",\"action\":");
        json::push_string(&mut out, &fact.action);
        out.push_str(",\"risk\":");
        json::push_string(&mut out, fact.risk.as_str());
        out.push_str(",\"suggestion\":");
        json::push_string(&mut out, fact.suggestion);
        out.push('}');
    }
    out.push_str("\n],\n\"project\":");
    match &project {
        Some((folder, manifests, repository)) => {
            out.push_str("{\"path\":");
            json::push_string(&mut out, &folder.to_string_lossy());
            out.push_str(",\"manifests\":[");
            for (index, name) in manifests.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                json::push_string(&mut out, name);
            }
            let _ = write!(out, "],\"version_control\":{repository}}}");
        }
        None => out.push_str("null"),
    }
    out.push_str(",\"git\":");
    out.push_str(&git_member);
    let _ = write!(out, ",\"policy\":{{\"kept\":{kept},\"ignored\":{ignored}}}");
    out.push_str(",\n\"verdict\":{\"risk\":");
    json::push_string(&mut out, risk.as_str());
    out.push_str(",\"suggestion\":");
    json::push_string(&mut out, suggestion);
    out.push_str("},\n\"note\":");
    json::push_string(
        &mut out,
        "The verdict is the most cautious of the facts. It is a review priority, never \
         permission to delete; only a removal plan and apply move anything. Nothing was changed.",
    );
    out.push_str("}\n");
    Ok(out)
}
