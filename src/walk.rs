//! The bounded, read-only traversal.
//!
//! Each folder is listed exactly once. Windows returns every entry's size and
//! attributes with the listing, so no file is opened and no second system
//! call is made per entry. Nothing about individual files is kept in memory:
//! only the matched targets and the folders still waiting to be listed.
//!
//! A small pool of threads shares one last-in, first-out queue of folders.
//! Taking the newest folder first keeps the walk depth-first, which keeps the
//! queue short.
//!
//! A variant with one stack per worker and hand-over only to idle workers was
//! measured on a generated tree of about 60,000 entries and was not faster:
//! the time is spent inside Windows listing folders, not in this queue. The
//! simpler design stays. See `benchmarks/scale.ps1`.

use std::fs::{self, DirEntry};
use std::io::{self, ErrorKind};
use std::panic;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use crate::entry::{self, EntryKind};
use crate::rules::{self, Rule};

/// Entries are added to the shared budget counter in batches of this size.
const ENTRY_BATCH: u64 = 1024;

/// A worker never recurses, so it needs far less than the default stack.
const WORKER_STACK_BYTES: usize = 256 * 1024;

pub struct Limits {
    /// Folder levels searched below the root. The root's own entries are level 0.
    pub max_depth: u32,
    /// The walk stops soon after this many directory entries have been seen.
    pub max_entries: u64,
    pub workers: usize,
}

pub struct Target {
    pub path: PathBuf,
    pub rule: &'static Rule,
    /// Sum of the logical sizes of the files seen below `path`.
    pub logical_bytes: u64,
    pub files: u64,
    /// False when part of the target could not be read, so the size is a
    /// lower bound.
    pub complete: bool,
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
    /// Folders below the depth limit that were therefore not searched.
    pub beyond_depth: u64,
    pub access_denied: u64,
    /// Entries that vanished between being listed and being read.
    pub disappeared: u64,
    pub other_errors: u64,
    /// Folders left unread because the entry budget ran out.
    pub unvisited_directories: u64,
}

impl Tally {
    fn record(&mut self, error: &io::Error) {
        match error.kind() {
            ErrorKind::PermissionDenied => self.access_denied += 1,
            ErrorKind::NotFound => self.disappeared += 1,
            _ => self.other_errors += 1,
        }
    }

    fn absorb(&mut self, other: &Tally) {
        self.directories += other.directories;
        self.links += other.links;
        self.not_local += other.not_local;
        self.version_control += other.version_control;
        self.beyond_depth += other.beyond_depth;
        self.access_denied += other.access_denied;
        self.disappeared += other.disappeared;
        self.other_errors += other.other_errors;
        self.unvisited_directories += other.unvisited_directories;
    }
}

pub struct Outcome {
    pub targets: Vec<Target>,
    pub tally: Tally,
    pub entry_limit_reached: bool,
}

/// Walks `root`, which `scope::resolve_root` has already accepted.
pub fn scan(root: &Path, limits: &Limits) -> Outcome {
    let shared = Shared {
        limits,
        queue: Mutex::new(Queue {
            jobs: vec![Job {
                path: root.to_path_buf(),
                purpose: Purpose::Discover { depth: 0 },
            }],
            active: 0,
        }),
        wake: Condvar::new(),
        targets: Mutex::new(Vec::new()),
        entries: AtomicU64::new(0),
        stop: AtomicBool::new(false),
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
                Ok(other) => tally.absorb(&other),
                Err(payload) => panic::resume_unwind(payload),
            }
        }
        tally
    });

    tally.entries = shared.entries.load(Ordering::Relaxed);
    Outcome {
        targets: shared
            .targets
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner),
        tally,
        entry_limit_reached: shared.stop.load(Ordering::Relaxed),
    }
}

#[derive(Clone, Copy)]
enum Purpose {
    /// Look for folders whose name matches a rule.
    Discover { depth: u32 },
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

struct Shared<'a> {
    limits: &'a Limits,
    queue: Mutex<Queue>,
    wake: Condvar,
    targets: Mutex<Vec<Target>>,
    entries: AtomicU64,
    /// Set once the entry budget is spent; remaining folders are not read.
    stop: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // The guarded data is plain counters and lists that stay valid even if
    // another worker panicked while holding the lock.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared<'_> {
    fn work(&self) -> Tally {
        let mut tally = Tally::default();
        let mut found = Vec::new();
        while let Some(job) = self.take_job() {
            if self.stop.load(Ordering::Relaxed) {
                tally.unvisited_directories += 1;
                self.mark_incomplete(job.purpose);
            } else {
                self.list(&job, &mut tally, &mut found);
            }
            self.finish_job(&mut found);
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

    fn finish_job(&self, found: &mut Vec<Job>) {
        let added = found.len();
        let mut queue = lock(&self.queue);
        queue.jobs.append(found);
        queue.active -= 1;
        let all_done = queue.active == 0 && queue.jobs.is_empty();
        drop(queue);

        if all_done || added > 1 {
            self.wake.notify_all();
        } else if added == 1 {
            self.wake.notify_one();
        }
    }

    fn list(&self, job: &Job, tally: &mut Tally, found: &mut Vec<Job>) {
        let reader = match fs::read_dir(&job.path) {
            Ok(reader) => reader,
            Err(error) => {
                tally.record(&error);
                self.mark_incomplete(job.purpose);
                return;
            }
        };
        tally.directories += 1;

        let mut uncounted = 0_u64;
        let mut bytes = 0_u64;
        let mut files = 0_u64;
        let mut intact = true;

        for item in reader {
            uncounted += 1;
            if uncounted == ENTRY_BATCH {
                let over_budget = self.count_entries(uncounted);
                uncounted = 0;
                if over_budget {
                    intact = false;
                    break;
                }
            }

            let listed = item.and_then(|entry| entry.metadata().map(|metadata| (entry, metadata)));
            let (entry, metadata) = match listed {
                Ok(listed) => listed,
                Err(error) => {
                    tally.record(&error);
                    intact = false;
                    continue;
                }
            };

            match entry::classify(&metadata) {
                EntryKind::Link => tally.links += 1,
                EntryKind::NotLocal => tally.not_local += 1,
                EntryKind::File => {
                    if matches!(job.purpose, Purpose::Measure { .. }) {
                        files += 1;
                        bytes = bytes.checked_add(metadata.len()).unwrap_or_else(|| {
                            intact = false;
                            u64::MAX
                        });
                    }
                }
                EntryKind::Directory => match job.purpose {
                    Purpose::Measure { .. } => found.push(Job {
                        path: entry.path(),
                        purpose: job.purpose,
                    }),
                    Purpose::Discover { depth } => self.discover(&entry, depth, tally, found),
                },
            }
        }
        self.count_entries(uncounted);

        if let Purpose::Measure { target } = job.purpose {
            self.add_to_target(target, bytes, files, intact);
        }
    }

    /// Decides what a folder found during discovery is: protected, a target,
    /// something to search, or too deep.
    fn discover(&self, entry: &DirEntry, depth: u32, tally: &mut Tally, found: &mut Vec<Job>) {
        let file_name = entry.file_name();
        // A name that is not valid Unicode cannot equal any rule; it is
        // searched like any other folder.
        if let Some(name) = file_name.to_str() {
            if rules::is_version_control(name) {
                tally.version_control += 1;
                return;
            }
            if let Some(rule) = rules::match_directory(name) {
                let path = entry.path();
                let target = self.add_target(path.clone(), rule);
                found.push(Job {
                    path,
                    purpose: Purpose::Measure { target },
                });
                return;
            }
        }

        if depth < self.limits.max_depth {
            found.push(Job {
                path: entry.path(),
                purpose: Purpose::Discover { depth: depth + 1 },
            });
        } else {
            tally.beyond_depth += 1;
        }
    }

    /// Adds to the shared entry count. True once the budget is spent.
    fn count_entries(&self, seen: u64) -> bool {
        let total = self
            .entries
            .fetch_add(seen, Ordering::Relaxed)
            .saturating_add(seen);
        if total > self.limits.max_entries {
            self.stop.store(true, Ordering::Relaxed);
        }
        self.stop.load(Ordering::Relaxed)
    }

    fn add_target(&self, path: PathBuf, rule: &'static Rule) -> usize {
        let mut targets = lock(&self.targets);
        targets.push(Target {
            path,
            rule,
            logical_bytes: 0,
            files: 0,
            complete: true,
        });
        targets.len() - 1
    }

    fn add_to_target(&self, index: usize, bytes: u64, files: u64, intact: bool) {
        let mut targets = lock(&self.targets);
        let target = &mut targets[index];
        target.files = target.files.saturating_add(files);
        match target.logical_bytes.checked_add(bytes) {
            Some(sum) => target.logical_bytes = sum,
            None => {
                target.logical_bytes = u64::MAX;
                target.complete = false;
            }
        }
        if !intact {
            target.complete = false;
        }
    }

    fn mark_incomplete(&self, purpose: Purpose) {
        if let Purpose::Measure { target } = purpose {
            lock(&self.targets)[target].complete = false;
        }
    }
}
