//! The bounded, read-only traversal.
//!
//! Each folder is listed exactly once. Windows returns every entry's size,
//! attributes and last-write time with the listing, so no file is opened and
//! no second system call is made per entry. Nothing about individual files
//! is kept in memory: only the matched targets, one small record per folder
//! that holds a target, and the folders still waiting to be listed.
//!
//! While it searches, the walk also notes the evidence for the tiers: which
//! manifest files sit beside a target, whether the project is under version
//! control, and the newest write time anywhere in the project. All of it
//! comes from listings that are needed anyway.
//!
//! A small pool of threads shares one last-in, first-out queue of folders.
//! Taking the newest folder first keeps the walk depth-first, which keeps the
//! queue short.
//!
//! A variant with one stack per worker and hand-over only to idle workers was
//! measured on a generated tree of about 60,000 entries and was not faster:
//! the time is spent inside Windows listing folders, not in this queue. The
//! simpler design stays. See `benchmarks/scale.ps1`.

use std::fs::{self, ReadDir};
use std::io::{self, ErrorKind};
use std::os::windows::fs::MetadataExt;
use std::panic;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use crate::budget::Deadline;
use crate::entry::{self, EntryKind};
use crate::manifest::ManifestSet;
use crate::rules::{self, Place, Rule};

/// Entries are added to the shared budget counter in batches of this size.
const ENTRY_BATCH: u64 = 1024;

/// A worker never recurses, so it needs far less than the default stack.
const WORKER_STACK_BYTES: usize = 256 * 1024;

/// How many failed folders a report names. The counts are always complete.
pub const MAX_ERROR_SAMPLES: usize = 10;

pub struct Limits {
    /// Folder levels searched below the root. The root's own entries are level 0.
    pub max_depth: u32,
    /// The walk stops soon after this many directory entries have been seen.
    pub max_entries: u64,
    pub workers: usize,
    /// The walk stops soon after this moment.
    pub deadline: Deadline,
    /// Also keep a record for a project that holds no target, so that a
    /// report can list every project. The search itself is the same.
    pub every_project: bool,
    /// Folders a policy keeps out of the scan: counted, never entered.
    pub ignore: Vec<crate::policy::Pattern>,
}

pub struct Target {
    pub path: PathBuf,
    pub rule: &'static Rule,
    /// Index into `Outcome::projects` of the folder that holds this target.
    pub project: usize,
    /// Sum of the logical sizes of the files seen below `path`.
    pub logical_bytes: u64,
    pub files: u64,
    /// Newest last-write time of a file inside the target, as a Windows file
    /// time. Zero when the target holds no file.
    pub newest_write: u64,
    /// False when part of the target could not be read, so the size is a
    /// lower bound.
    pub complete: bool,
}

/// A folder that directly holds at least one target or, when every project
/// is wanted, a folder that holds a manifest or a version-control entry.
pub struct Project {
    pub path: PathBuf,
    /// The nearest folder above this one that also has a record.
    pub parent: Option<usize>,
    /// True when the folder itself holds a manifest or a version-control
    /// entry, which makes it a project and not a plain container of
    /// projects. Only a project takes on the activity of the projects
    /// nested inside it.
    pub is_project_root: bool,
    /// The version-control entry directly inside the folder: `.git`, `.svn`
    /// or `.hg`.
    pub repository: Option<&'static str>,
    /// Bytes and number of the files seen in the folder and below it,
    /// outside targets and outside folders that have a record of their own.
    pub own_bytes: u64,
    pub own_files: u64,
    /// Manifest files seen directly inside the folder.
    pub manifests: ManifestSet,
    /// True when the folder, or a folder above it, holds a `.git`, `.svn` or
    /// `.hg` entry.
    pub version_controlled: bool,
    /// Newest last-write time of any file seen in the folder or below it,
    /// inside targets included. Zero when no file was seen.
    pub newest_write: u64,
    /// False when part of the folder's subtree was not read (an error, the
    /// depth limit or the entry budget), so a newer file may exist unseen.
    pub evidence_complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    AccessDenied,
    Disappeared,
    Other,
}

impl Failure {
    pub fn as_str(self) -> &'static str {
        match self {
            Failure::AccessDenied => "access_denied",
            Failure::Disappeared => "disappeared",
            Failure::Other => "other",
        }
    }
}

/// A folder that could not be listed, or in which an entry could not be read.
pub struct FailedFolder {
    pub path: PathBuf,
    pub failure: Failure,
}

#[derive(Default)]
pub struct Tally {
    pub directories: u64,
    pub entries: u64,
    /// Links, junctions and other reparse points: counted, never followed.
    pub links: u64,
    /// Entries not stored on this disk: counted, never entered or sized.
    pub not_local: u64,
    /// `.git`, `.svn` and `.hg` folders: counted, never entered.
    pub version_control: u64,
    /// Windows, installed-software and tool locations, and folders marked
    /// hidden and system: counted, never entered.
    pub protected: u64,
    /// Folders below the depth limit that were therefore not searched.
    pub beyond_depth: u64,
    /// Folders a policy's `ignore` names: counted, never entered.
    pub ignored_by_policy: u64,
    pub access_denied: u64,
    /// Entries that vanished between being listed and being read.
    pub disappeared: u64,
    pub other_errors: u64,
    /// Folders left unread because the entry budget ran out.
    pub unvisited_directories: u64,
    /// The failed folders that sort first by path, at most
    /// `MAX_ERROR_SAMPLES`. Keeping the smallest paths makes the selection
    /// the same however the work was spread over threads.
    pub failed: Vec<FailedFolder>,
}

impl Tally {
    pub(crate) fn record(&mut self, error: &io::Error, folder: &Path) {
        let failure = match error.kind() {
            ErrorKind::PermissionDenied => {
                self.access_denied += 1;
                Failure::AccessDenied
            }
            ErrorKind::NotFound => {
                self.disappeared += 1;
                Failure::Disappeared
            }
            _ => {
                self.other_errors += 1;
                Failure::Other
            }
        };
        self.keep_sample(folder, failure);
    }

    pub(crate) fn keep_sample(&mut self, folder: &Path, failure: Failure) {
        let full = self.failed.len() == MAX_ERROR_SAMPLES;
        if full
            && self
                .failed
                .last()
                .is_some_and(|last| folder >= last.path.as_path())
        {
            return;
        }
        let position = self
            .failed
            .partition_point(|kept| kept.path.as_path() < folder);
        if self
            .failed
            .get(position)
            .is_some_and(|kept| kept.path == folder)
        {
            return;
        }
        self.failed.insert(
            position,
            FailedFolder {
                path: folder.to_path_buf(),
                failure,
            },
        );
        self.failed.truncate(MAX_ERROR_SAMPLES);
    }

    /// Adds the error counts and samples of another tally, leaving it in place.
    pub(crate) fn absorb_counts(&mut self, other: &Tally) {
        self.access_denied += other.access_denied;
        self.disappeared += other.disappeared;
        self.other_errors += other.other_errors;
        self.unvisited_directories += other.unvisited_directories;
        for sample in &other.failed {
            self.keep_sample(&sample.path, sample.failure);
        }
    }

    pub(crate) fn absorb(&mut self, other: Tally) {
        self.directories += other.directories;
        self.links += other.links;
        self.not_local += other.not_local;
        self.version_control += other.version_control;
        self.protected += other.protected;
        self.beyond_depth += other.beyond_depth;
        self.ignored_by_policy += other.ignored_by_policy;
        self.access_denied += other.access_denied;
        self.disappeared += other.disappeared;
        self.other_errors += other.other_errors;
        self.unvisited_directories += other.unvisited_directories;
        for sample in other.failed {
            self.keep_sample(&sample.path, sample.failure);
        }
    }
}

pub struct Outcome {
    pub targets: Vec<Target>,
    pub projects: Vec<Project>,
    pub tally: Tally,
    pub entry_limit_reached: bool,
    pub time_limit_reached: bool,
}

/// Walks `root`, which `scope::resolve_root` has already accepted.
/// `inside_repository` says whether a folder above `root` is under version
/// control.
pub fn scan(root: &Path, inside_repository: bool, limits: &Limits) -> Outcome {
    let shared = Shared {
        limits,
        queue: Mutex::new(Queue {
            jobs: vec![Job {
                path: root.to_path_buf(),
                purpose: Purpose::Discover(Search {
                    depth: 0,
                    scope: None,
                    version_controlled: inside_repository,
                }),
            }],
            active: 0,
        }),
        wake: Condvar::new(),
        found: Mutex::new(Found::default()),
        entries: AtomicU64::new(0),
        stop: AtomicBool::new(false),
        over_entries: AtomicBool::new(false),
        timed_out: AtomicBool::new(false),
    };

    let mut tally = thread::scope(|scope| {
        // A helper that cannot be started is simply missing; the calling
        // thread always works, so the scan still finishes.
        let helpers: Vec<_> = (1..limits.workers)
            .filter_map(|_| {
                thread::Builder::new()
                    .stack_size(WORKER_STACK_BYTES)
                    .spawn_scoped(scope, || shared.work())
                    .ok()
            })
            .collect();

        let mut tally = shared.work();
        for helper in helpers {
            match helper.join() {
                Ok(other) => tally.absorb(other),
                Err(payload) => panic::resume_unwind(payload),
            }
        }
        tally
    });

    tally.entries = shared.entries.load(Ordering::Relaxed);
    let Found {
        targets,
        mut projects,
    } = shared
        .found
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    settle_evidence(&targets, &mut projects);

    Outcome {
        targets,
        projects,
        tally,
        entry_limit_reached: shared.over_entries.load(Ordering::Relaxed),
        time_limit_reached: shared.timed_out.load(Ordering::Relaxed),
    }
}

/// Folds what was seen inside targets and inside nested projects into each
/// project, so a project's evidence covers its whole subtree.
///
/// A nested project counts for the folder above it only when that folder is
/// itself a project. A workspace folder that merely holds several projects
/// is not made active by one of them.
fn settle_evidence(targets: &[Target], projects: &mut [Project]) {
    for target in targets {
        let project = &mut projects[target.project];
        project.newest_write = project.newest_write.max(target.newest_write);
        project.evidence_complete &= target.complete;
    }
    // A nested project is always created after the project above it, so it
    // has the higher index. Walking backwards settles children first.
    for index in (0..projects.len()).rev() {
        let Some(parent) = projects[index].parent else {
            continue;
        };
        if !projects[parent].is_project_root {
            continue;
        }
        let newest_write = projects[index].newest_write;
        let evidence_complete = projects[index].evidence_complete;
        let above = &mut projects[parent];
        above.newest_write = above.newest_write.max(newest_write);
        above.evidence_complete &= evidence_complete;
    }
}

/// What a folder outside any target inherits from the folders above it.
#[derive(Clone, Copy)]
struct Search {
    depth: u32,
    /// The nearest project above, whose evidence this folder's files belong to.
    scope: Option<usize>,
    /// Whether a folder above holds a version-control entry.
    version_controlled: bool,
}

#[derive(Clone, Copy)]
enum Purpose {
    /// Look for folders whose name matches a rule.
    Discover(Search),
    /// Add up everything below a matched folder.
    Measure { target: usize },
}

struct Job {
    path: PathBuf,
    purpose: Purpose,
}

struct Queue {
    jobs: Vec<Job>,
    /// Workers currently listing a folder. They may still add jobs.
    active: usize,
}

#[derive(Default)]
struct Found {
    targets: Vec<Target>,
    projects: Vec<Project>,
}

struct Shared<'a> {
    limits: &'a Limits,
    queue: Mutex<Queue>,
    wake: Condvar,
    found: Mutex<Found>,
    entries: AtomicU64,
    /// Set once a budget is spent; remaining folders are not read.
    stop: AtomicBool,
    /// Which budget was spent: entries, time, or both.
    over_entries: AtomicBool,
    timed_out: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // The guarded data is plain counters and lists that stay valid even if
    // another worker panicked while holding the lock.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one listing added up before it is handed to the shared state.
#[derive(Default)]
struct Listing {
    /// Entries seen since the last report to the shared budget counter.
    uncounted: u64,
    bytes: u64,
    files: u64,
    /// Newest last-write time of a file in this folder.
    newest_write: u64,
    /// True when an entry could not be read or the budget cut the listing short.
    broken: bool,
}

impl Shared<'_> {
    fn work(&self) -> Tally {
        let mut tally = Tally::default();
        let mut next = Vec::new();
        while let Some(job) = self.take_job() {
            if self.stop.load(Ordering::Relaxed) {
                tally.unvisited_directories += 1;
                self.mark_unread(job.purpose);
            } else {
                match fs::read_dir(&job.path) {
                    Ok(reader) => {
                        tally.directories += 1;
                        match job.purpose {
                            Purpose::Discover(search) => {
                                self.discover(&job.path, reader, search, &mut tally, &mut next);
                            }
                            Purpose::Measure { target } => {
                                self.measure(&job.path, reader, target, &mut tally, &mut next);
                            }
                        }
                    }
                    Err(error) => {
                        tally.record(&error, &job.path);
                        self.mark_unread(job.purpose);
                    }
                }
            }
            self.finish_job(&mut next);
        }
        tally
    }

    /// Waits for a folder to list. Returns `None` once the queue is empty and
    /// no worker is still listing, because then no new folder can appear.
    fn take_job(&self) -> Option<Job> {
        let mut queue = lock(&self.queue);
        loop {
            if let Some(job) = queue.jobs.pop() {
                queue.active += 1;
                return Some(job);
            }
            if queue.active == 0 {
                return None;
            }
            queue = self
                .wake
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn finish_job(&self, next: &mut Vec<Job>) {
        let added = next.len();
        let mut queue = lock(&self.queue);
        queue.jobs.append(next);
        queue.active -= 1;
        let all_done = queue.active == 0 && queue.jobs.is_empty();
        drop(queue);

        if all_done || added > 1 {
            self.wake.notify_all();
        } else if added == 1 {
            self.wake.notify_one();
        }
    }

    /// Lists a folder outside any target: finds targets, notes evidence, and
    /// queues the folders to search next.
    fn discover(
        &self,
        folder: &Path,
        reader: ReadDir,
        search: Search,
        tally: &mut Tally,
        next: &mut Vec<Job>,
    ) {
        let place = Place::of(folder);
        let mut listing = Listing::default();
        let mut manifests = ManifestSet::default();
        let mut version_controlled = search.version_controlled;
        let mut repository: Option<&'static str> = None;
        let mut matched: Vec<(PathBuf, &'static Rule)> = Vec::new();
        let mut to_search: Vec<PathBuf> = Vec::new();
        let mut unsearched = false;

        for item in reader {
            if self.over_budget(&mut listing) {
                break;
            }
            let listed = item.and_then(|entry| entry.metadata().map(|metadata| (entry, metadata)));
            let (entry, metadata) = match listed {
                Ok(listed) => listed,
                Err(error) => {
                    tally.record(&error, folder);
                    listing.broken = true;
                    continue;
                }
            };

            let kind = entry::classify_with(&metadata, || entry.path());
            let file_name = entry.file_name();
            // A name that is not valid Unicode cannot equal any rule or
            // manifest; such a folder is searched like any other.
            let name = file_name.to_str();
            match kind {
                EntryKind::Link => tally.links += 1,
                EntryKind::NotLocal => tally.not_local += 1,
                EntryKind::OsDirectory => tally.protected += 1,
                EntryKind::File => {
                    listing.files += 1;
                    listing.bytes = listing.bytes.saturating_add(metadata.len());
                    listing.newest_write = listing.newest_write.max(metadata.last_write_time());
                    if let Some(name) = name {
                        manifests.note(name);
                        // A Git worktree or submodule has a `.git` file.
                        repository = repository.or(rules::version_control_kind(name));
                    }
                }
                EntryKind::Directory => {
                    if let Some(kind) = name.and_then(rules::version_control_kind) {
                        tally.version_control += 1;
                        repository = repository.or(Some(kind));
                    } else if name.is_some_and(|name| rules::is_protected_child(place, name)) {
                        tally.protected += 1;
                    } else if !self.limits.ignore.is_empty()
                        && crate::policy::matches_any(&self.limits.ignore, &entry.path())
                    {
                        tally.ignored_by_policy += 1;
                    } else if let Some(rule) = name.and_then(rules::match_directory) {
                        matched.push((entry.path(), rule));
                    } else if search.depth < self.limits.max_depth {
                        to_search.push(entry.path());
                    } else {
                        tally.beyond_depth += 1;
                        unsearched = true;
                    }
                }
            }
        }
        self.count_entries(listing.uncounted);
        version_controlled |= repository.is_some();

        let evidence_complete = !listing.broken && !unsearched;
        let is_project_root = repository.is_some() || !manifests.is_empty();
        let wants_record = !matched.is_empty() || (self.limits.every_project && is_project_root);
        let scope = if wants_record {
            let mut found = lock(&self.found);
            let project = found.projects.len();
            found.projects.push(Project {
                path: folder.to_path_buf(),
                parent: search.scope,
                is_project_root,
                repository,
                own_bytes: listing.bytes,
                own_files: listing.files,
                manifests,
                version_controlled,
                newest_write: listing.newest_write,
                evidence_complete,
            });
            for (path, rule) in matched {
                let target = found.targets.len();
                found.targets.push(Target {
                    path: path.clone(),
                    rule,
                    project,
                    logical_bytes: 0,
                    files: 0,
                    newest_write: 0,
                    complete: true,
                });
                next.push(Job {
                    path,
                    purpose: Purpose::Measure { target },
                });
            }
            Some(project)
        } else {
            self.note_evidence(search.scope, &listing, evidence_complete);
            search.scope
        };

        let below = Search {
            depth: search.depth + 1,
            scope,
            version_controlled,
        };
        next.extend(to_search.into_iter().map(|path| Job {
            path,
            purpose: Purpose::Discover(below),
        }));
    }

    /// Lists a folder inside a target: adds up its files and queues its
    /// folders. Nothing inside a target is matched again.
    fn measure(
        &self,
        folder: &Path,
        reader: ReadDir,
        target: usize,
        tally: &mut Tally,
        next: &mut Vec<Job>,
    ) {
        let mut listing = Listing::default();

        for item in reader {
            if self.over_budget(&mut listing) {
                break;
            }
            let listed = item.and_then(|entry| entry.metadata().map(|metadata| (entry, metadata)));
            let (entry, metadata) = match listed {
                Ok(listed) => listed,
                Err(error) => {
                    tally.record(&error, folder);
                    listing.broken = true;
                    continue;
                }
            };

            match entry::classify_with(&metadata, || entry.path()) {
                EntryKind::Link => tally.links += 1,
                EntryKind::NotLocal => tally.not_local += 1,
                EntryKind::OsDirectory => tally.protected += 1,
                EntryKind::File => {
                    listing.files += 1;
                    listing.newest_write = listing.newest_write.max(metadata.last_write_time());
                    listing.bytes =
                        listing
                            .bytes
                            .checked_add(metadata.len())
                            .unwrap_or_else(|| {
                                listing.broken = true;
                                u64::MAX
                            });
                }
                EntryKind::Directory => next.push(Job {
                    path: entry.path(),
                    purpose: Purpose::Measure { target },
                }),
            }
        }
        self.count_entries(listing.uncounted);

        let mut found = lock(&self.found);
        let target = &mut found.targets[target];
        target.files = target.files.saturating_add(listing.files);
        target.newest_write = target.newest_write.max(listing.newest_write);
        match target.logical_bytes.checked_add(listing.bytes) {
            Some(sum) => target.logical_bytes = sum,
            None => {
                target.logical_bytes = u64::MAX;
                target.complete = false;
            }
        }
        target.complete &= !listing.broken;
    }

    /// Counts one more entry and, once per batch, checks the entry budget.
    /// True when the listing has to stop.
    fn over_budget(&self, listing: &mut Listing) -> bool {
        listing.uncounted += 1;
        if listing.uncounted < ENTRY_BATCH {
            return false;
        }
        let spent = self.count_entries(listing.uncounted);
        listing.uncounted = 0;
        listing.broken |= spent;
        spent
    }

    /// Adds to the shared entry count and looks at the clock. True once the
    /// entry budget or the time budget is spent.
    fn count_entries(&self, seen: u64) -> bool {
        let total = self
            .entries
            .fetch_add(seen, Ordering::Relaxed)
            .saturating_add(seen);
        if total > self.limits.max_entries {
            self.over_entries.store(true, Ordering::Relaxed);
            self.stop.store(true, Ordering::Relaxed);
        }
        if self.limits.deadline.passed() {
            self.timed_out.store(true, Ordering::Relaxed);
            self.stop.store(true, Ordering::Relaxed);
        }
        self.stop.load(Ordering::Relaxed)
    }

    /// Adds what a folder without a record showed to the project above it.
    fn note_evidence(&self, scope: Option<usize>, listing: &Listing, complete: bool) {
        let Some(project) = scope else {
            return;
        };
        if listing.files == 0 && complete {
            return;
        }
        let mut found = lock(&self.found);
        let project = &mut found.projects[project];
        project.own_bytes = project.own_bytes.saturating_add(listing.bytes);
        project.own_files = project.own_files.saturating_add(listing.files);
        project.newest_write = project.newest_write.max(listing.newest_write);
        project.evidence_complete &= complete;
    }

    /// Records that a folder was never listed.
    fn mark_unread(&self, purpose: Purpose) {
        let mut found = lock(&self.found);
        match purpose {
            Purpose::Measure { target } => found.targets[target].complete = false,
            Purpose::Discover(Search {
                scope: Some(project),
                ..
            }) => found.projects[project].evidence_complete = false,
            Purpose::Discover(Search { scope: None, .. }) => {}
        }
    }
}
