//! Measures what coding agents keep in the user's profile: their session
//! records, logs, caches, databases and the working copies (worktrees) they
//! make of projects.
//!
//! Only default locations are known. The parts of a folder are named by
//! what their names suggest; an agent may use a name differently. For each
//! working copy found inside an agent's folder, its Git state is read with
//! `repos`, because a worktree can hold work that exists nowhere else.

use std::path::{Path, PathBuf};

use crate::budget::Deadline;
use crate::scope::{self, Refusal};
use crate::survey::{self, FileRow};
use crate::{repos, walk::Tally};

#[derive(Clone, Copy)]
enum Base {
    Profile,
    Roaming,
}

struct Known {
    id: &'static str,
    name: &'static str,
    folders: &'static [(Base, &'static str)],
    /// How the agent itself trims what it keeps, when that is documented.
    own_cleanup: &'static str,
}

const NONE_KNOWN: &str = "";

static KNOWN: [Known; 14] = [
    Known {
        id: "codex",
        name: "Codex",
        folders: &[(Base::Profile, ".codex")],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "claude-code",
        name: "Claude Code",
        folders: &[(Base::Profile, ".claude")],
        own_cleanup: "the cleanupPeriodDays setting in ~/.claude/settings.json sets how many days session transcripts are kept",
    },
    Known {
        id: "cursor",
        name: "Cursor",
        folders: &[(Base::Profile, ".cursor"), (Base::Roaming, "Cursor")],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "gemini-cli",
        name: "Gemini CLI",
        folders: &[(Base::Profile, ".gemini")],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "opencode",
        name: "OpenCode",
        folders: &[
            (Base::Profile, ".opencode"),
            (Base::Profile, ".local\\share\\opencode"),
            (Base::Profile, ".local\\state\\opencode"),
            (Base::Profile, ".config\\opencode"),
            (Base::Profile, ".cache\\opencode"),
        ],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "copilot-cli",
        name: "GitHub Copilot CLI",
        folders: &[(Base::Profile, ".copilot")],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "windsurf",
        name: "Windsurf and Codeium",
        folders: &[(Base::Profile, ".codeium"), (Base::Roaming, "Windsurf")],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "continue",
        name: "Continue",
        folders: &[(Base::Profile, ".continue")],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "cline",
        name: "Cline",
        folders: &[(
            Base::Roaming,
            "Code\\User\\globalStorage\\saoudrizwan.claude-dev",
        )],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "roo-code",
        name: "Roo Code",
        folders: &[
            (Base::Profile, ".roo"),
            (
                Base::Roaming,
                "Code\\User\\globalStorage\\rooveterinaryinc.roo-cline",
            ),
        ],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "qwen-code",
        name: "Qwen Code",
        folders: &[(Base::Profile, ".qwen")],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "trae",
        name: "Trae",
        folders: &[(Base::Profile, ".trae"), (Base::Roaming, "Trae")],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "kiro",
        name: "Kiro",
        folders: &[(Base::Profile, ".kiro"), (Base::Roaming, "Kiro")],
        own_cleanup: NONE_KNOWN,
    },
    Known {
        id: "augment",
        name: "Augment",
        folders: &[(Base::Profile, ".augment")],
        own_cleanup: NONE_KNOWN,
    },
];

/// How many parts and files of an agent are listed.
const MAX_PARTS: usize = 8;
const MAX_FILES: usize = 5;
/// Working copies inside an agent's folders are looked for this deep.
const WORKTREE_DEPTH: usize = 3;

pub struct Options {
    pub max_entries: u64,
    pub workers: usize,
    pub deadline: Deadline,
}

pub struct Part {
    pub path: PathBuf,
    pub kind: &'static str,
    pub bytes: u64,
    pub files: u64,
    pub newest_write: u64,
}

pub struct Agent {
    pub id: &'static str,
    pub name: &'static str,
    pub folders: Vec<PathBuf>,
    pub bytes: u64,
    pub files: u64,
    pub newest_write: u64,
    pub parts: Vec<Part>,
    pub largest_files: Vec<FileRow>,
    pub worktrees: Vec<(repos::State, u64)>,
    pub own_cleanup: &'static str,
    pub complete: bool,
}

pub struct Outcome {
    pub agents: Vec<Agent>,
    pub user_profile: Option<PathBuf>,
    pub known: usize,
    pub refused: u64,
    pub tally: Tally,
    pub entry_limit_reached: bool,
    pub time_limit_reached: bool,
}

fn base(kind: Base) -> Option<PathBuf> {
    let name = match kind {
        Base::Profile => "USERPROFILE",
        Base::Roaming => "APPDATA",
    };
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// What a part's name suggests it holds.
fn kind_of(name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["worktree"]) {
        "worktrees"
    } else if has(&[
        "session",
        "history",
        "transcript",
        "conversation",
        "thread",
        "chat",
        "projects",
        "rollout",
    ]) {
        "sessions"
    } else if has(&["log"]) {
        "logs"
    } else if has(&["cache", "tmp", "temp"]) {
        "cache"
    } else if has(&[
        "extension",
        "plugin",
        "bin",
        "node_modules",
        "package",
        "runtime",
        "server",
    ]) {
        "installed"
    } else if has(&["storage", "data", "db", "state"]) {
        "data"
    } else {
        "other"
    }
}

pub fn measure(options: &Options) -> Outcome {
    let mut outcome = Outcome {
        agents: Vec::new(),
        user_profile: base(Base::Profile),
        known: KNOWN.len(),
        refused: 0,
        tally: Tally::default(),
        entry_limit_reached: false,
        time_limit_reached: false,
    };
    let mut entries_left = options.max_entries;
    for known in &KNOWN {
        let mut agent = Agent {
            id: known.id,
            name: known.name,
            folders: Vec::new(),
            bytes: 0,
            files: 0,
            newest_write: 0,
            parts: Vec::new(),
            largest_files: Vec::new(),
            worktrees: Vec::new(),
            own_cleanup: known.own_cleanup,
            complete: true,
        };
        for (kind, relative) in known.folders {
            let Some(base) = base(*kind) else {
                continue;
            };
            let folder = match scope::resolve_known_location(&base.join(relative)) {
                Ok(folder) => folder,
                Err(Refusal::NotFound) => continue,
                Err(_) => {
                    outcome.refused += 1;
                    continue;
                }
            };
            if outcome.entry_limit_reached
                || outcome.time_limit_reached
                || options.deadline.passed()
            {
                outcome.time_limit_reached |= options.deadline.passed();
                agent.complete = false;
                agent.folders.push(folder);
                continue;
            }
            let survey = survey::run(
                &folder,
                &survey::Options {
                    max_entries: entries_left,
                    workers: options.workers,
                    deadline: options.deadline,
                    folder_depth: 1,
                    top: MAX_FILES,
                    stale_before: 0,
                    candidate_min_size: None,
                },
            );
            entries_left = entries_left.saturating_sub(survey.tally.entries);
            outcome.entry_limit_reached |= survey.entry_limit_reached;
            outcome.time_limit_reached |= survey.time_limit_reached;
            let failed = survey.tally.access_denied
                + survey.tally.disappeared
                + survey.tally.other_errors
                + survey.tally.unvisited_directories;
            agent.complete &=
                failed == 0 && !survey.entry_limit_reached && !survey.time_limit_reached;
            outcome.tally.directories += survey.tally.directories;
            outcome.tally.entries += survey.tally.entries;
            outcome.tally.absorb_counts(&survey.tally);

            let whole = &survey.folders[0];
            agent.bytes = agent.bytes.saturating_add(whole.bytes);
            agent.files = agent.files.saturating_add(whole.files);
            agent.newest_write = agent.newest_write.max(whole.newest_write);
            for part in survey.folders.iter().skip(1) {
                let name = part
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                agent.parts.push(Part {
                    path: part.path.clone(),
                    kind: kind_of(name),
                    bytes: part.bytes,
                    files: part.files,
                    newest_write: part.newest_write,
                });
            }
            agent.largest_files.extend(survey.largest);
            find_worktrees(&folder, 0, &mut agent, options.deadline);
            agent.folders.push(folder);
        }
        if agent.folders.is_empty() {
            continue;
        }
        agent.parts.sort_by(|left, right| {
            right
                .bytes
                .cmp(&left.bytes)
                .then_with(|| left.path.cmp(&right.path))
        });
        agent.parts.truncate(MAX_PARTS);
        agent.largest_files.sort_by(|left, right| {
            right
                .size
                .cmp(&left.size)
                .then_with(|| left.path.cmp(&right.path))
        });
        agent.largest_files.truncate(MAX_FILES);
        outcome.agents.push(agent);
    }
    outcome.agents.sort_by(|left, right| {
        right
            .bytes
            .cmp(&left.bytes)
            .then_with(|| left.id.cmp(right.id))
    });
    outcome
}

/// Finds working copies inside an agent's folder and reads their Git state.
fn find_worktrees(folder: &Path, depth: usize, agent: &mut Agent, deadline: Deadline) {
    if depth > WORKTREE_DEPTH || deadline.passed() {
        return;
    }
    let Ok(reader) = std::fs::read_dir(folder) else {
        return;
    };
    let mut below: Vec<PathBuf> = reader
        .flatten()
        .filter(|entry| {
            entry.metadata().is_ok_and(|metadata| {
                crate::entry::classify(&metadata) == crate::entry::EntryKind::Directory
            })
        })
        .map(|entry| entry.path())
        .collect();
    below.sort();
    for child in below {
        if repos::is_working_copy(&child) {
            let state = repos::inspect(&child, deadline);
            let (bytes, _) = size_without_git(&child);
            agent.worktrees.push((state, bytes));
        } else {
            find_worktrees(&child, depth + 1, agent, deadline);
        }
    }
}

fn size_without_git(folder: &Path) -> (u64, u64) {
    let mut bytes = 0_u64;
    let mut files = 0_u64;
    let mut pending = vec![folder.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(reader) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in reader.flatten() {
            if entry.file_name().eq_ignore_ascii_case(".git") {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            match crate::entry::classify_with(&metadata, || entry.path()) {
                crate::entry::EntryKind::File => {
                    bytes = bytes.saturating_add(metadata.len());
                    files += 1;
                }
                crate::entry::EntryKind::Directory | crate::entry::EntryKind::OsDirectory => {
                    pending.push(entry.path());
                }
                _ => {}
            }
        }
    }
    (bytes, files)
}

/// Which coding agent keeps a path, and what kind of part of it the path is.
pub struct Identity {
    pub id: &'static str,
    pub name: &'static str,
    pub own_cleanup: &'static str,
    pub location: PathBuf,
    /// What the part directly below the agent's folder holds, by its name.
    pub part: Option<&'static str>,
}

pub fn identify(path: &Path) -> Option<Identity> {
    for known in &KNOWN {
        for (kind, relative) in known.folders {
            let Some(base) = base(*kind) else {
                continue;
            };
            let location = base.join(relative);
            if !crate::scope::within(path, &location) {
                continue;
            }
            let part = path
                .strip_prefix(&location)
                .ok()
                .and_then(|rest| rest.components().next())
                .and_then(|first| first.as_os_str().to_str().map(kind_of));
            return Some(Identity {
                id: known.id,
                name: known.name,
                own_cleanup: known.own_cleanup,
                location,
                part,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::kind_of;

    #[test]
    fn parts_are_named_by_what_their_names_suggest() {
        assert_eq!(kind_of("worktrees"), "worktrees");
        assert_eq!(kind_of("sessions"), "sessions");
        assert_eq!(kind_of("archived_sessions"), "sessions");
        assert_eq!(kind_of("projects"), "sessions");
        assert_eq!(kind_of("log"), "logs");
        assert_eq!(kind_of("cache"), "cache");
        assert_eq!(kind_of("plugins"), "installed");
        assert_eq!(kind_of("globalStorage"), "data");
        assert_eq!(kind_of("visualizations"), "other");
    }
}
