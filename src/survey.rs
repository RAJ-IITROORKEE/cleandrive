//! A read-only walk of a whole tree for the general picture: which folders
//! and files are large, which large files have not been written for a long
//! time, and what kinds of file take the space.
//!
//! Like the leftover scan, it lists each folder once, opens no file, follows
//! no link and touches nothing that is not stored locally. Unlike it, it also
//! measures the locations that belong to Windows and to installed software,
//! because they are often where the space went. Files there are flagged as
//! protected and are never offered as stale files or duplicate candidates.
//!
//! Memory stays bounded: one record per folder down to a chosen depth, a
//! fixed number of rows per ranked list, and, only when asked, one row per
//! file large enough to be worth comparing for duplicates.

use std::fs::{self, ReadDir};
use std::os::windows::fs::MetadataExt;
use std::panic;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use crate::budget::Deadline;
use crate::category::Category;
use crate::entry::{self, EntryKind};
use crate::rules::{self, Place};
use crate::walk::Tally;

/// Entries are added to the shared budget counter in batches of this size.
const ENTRY_BATCH: u64 = 1024;

/// A worker never recurses, so it needs far less than the default stack.
const WORKER_STACK_BYTES: usize = 256 * 1024;

/// At most this many files are remembered for a duplicate search.
const MAX_CANDIDATES: u64 = 500_000;

pub struct Options {
    /// The walk stops soon after this many directory entries have been seen.
    pub max_entries: u64,
    pub workers: usize,
    /// The walk stops soon after this moment.
    pub deadline: Deadline,
    /// Folders down to this many levels below the root get their own total.
    pub folder_depth: u32,
    /// How many rows each ranked list keeps.
    pub top: usize,
    /// Files last written before this Windows file time count as stale.
    pub stale_before: u64,
    /// When set, every unprotected file of at least this size is remembered.
    pub candidate_min_size: Option<u64>,
}

#[derive(Clone)]
pub struct FileRow {
    pub path: PathBuf,
    pub size: u64,
    /// Last-write time as a Windows file time.
    pub written: u64,
    pub category: Category,
    /// True for a file inside a protected location, and for a file Windows
    /// marks as its own, such as `pagefile.sys`.
    pub protected: bool,
}

pub struct Folder {
    pub path: PathBuf,
    parent: Option<usize>,
    /// Levels below the scanned root; the root itself is 0.
    pub depth: u32,
    pub protected: bool,
    /// Bytes of every file seen in the folder and below it.
    pub bytes: u64,
    pub files: u64,
    /// Newest last-write time of a file in the folder or below it, as a
    /// Windows file time. Zero when no file was seen.
    pub newest_write: u64,
}

#[derive(Clone, Copy, Default)]
pub struct CategoryTotal {
    pub files: u64,
    pub bytes: u64,
    /// The stale, unprotected files among them, and their bytes.
    pub stale_files: u64,
    pub stale_bytes: u64,
}

pub struct Survey {
    /// The root first, then every folder down to `folder_depth`.
    pub folders: Vec<Folder>,
    pub largest: Vec<FileRow>,
    pub stale: Vec<FileRow>,
    /// Indexed like `Category::ALL`.
    pub categories: [CategoryTotal; Category::ALL.len()],
    pub candidates: Vec<FileRow>,
    pub candidate_limit_reached: bool,
    pub tally: Tally,
    pub entry_limit_reached: bool,
    pub time_limit_reached: bool,
}

/// Walks `root`, which `scope::resolve_root` has already accepted.
pub fn run(root: &Path, options: &Options) -> Survey {
    let shared = Shared {
        options,
        queue: Mutex::new(Queue {
            jobs: vec![Job {
                path: root.to_path_buf(),
                bucket: 0,
                depth: 0,
                protected: false,
            }],
            active: 0,
        }),
        wake: Condvar::new(),
        folders: Mutex::new(vec![Folder {
            path: root.to_path_buf(),
            parent: None,
            depth: 0,
            protected: false,
            bytes: 0,
            files: 0,
            newest_write: 0,
        }]),
        entries: AtomicU64::new(0),
        candidates: AtomicU64::new(0),
        stop: AtomicBool::new(false),
        over_entries: AtomicBool::new(false),
        timed_out: AtomicBool::new(false),
        candidate_limit_reached: AtomicBool::new(false),
    };

    let mut total = thread::scope(|scope| {
        // A helper that cannot be started is simply missing; the calling
        // thread always works, so the walk still finishes.
        let helpers: Vec<_> = (1..options.workers)
            .filter_map(|_| {
                thread::Builder::new()
                    .stack_size(WORKER_STACK_BYTES)
                    .spawn_scoped(scope, || shared.work())
                    .ok()
            })
            .collect();

        let mut total = shared.work();
        for helper in helpers {
            match helper.join() {
                Ok(other) => total.absorb(other),
                Err(payload) => panic::resume_unwind(payload),
            }
        }
        total
    });

    total.tally.entries = shared.entries.load(Ordering::Relaxed);
    let mut folders = shared
        .folders
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    // A folder is always created after the folder above it, so walking
    // backwards adds every subtree to its parent before the parent is used.
    for index in (1..folders.len()).rev() {
        if let Some(parent) = folders[index].parent {
            let (bytes, files) = (folders[index].bytes, folders[index].files);
            let newest_write = folders[index].newest_write;
            folders[parent].bytes = folders[parent].bytes.saturating_add(bytes);
            folders[parent].files = folders[parent].files.saturating_add(files);
            folders[parent].newest_write = folders[parent].newest_write.max(newest_write);
        }
    }
    total
        .candidates
        .sort_unstable_by(|left, right| left.path.cmp(&right.path));

    Survey {
        folders,
        largest: total.largest.rows,
        stale: total.stale.rows,
        categories: total.categories,
        candidates: total.candidates,
        candidate_limit_reached: shared.candidate_limit_reached.load(Ordering::Relaxed),
        tally: total.tally,
        entry_limit_reached: shared.over_entries.load(Ordering::Relaxed),
        time_limit_reached: shared.timed_out.load(Ordering::Relaxed),
    }
}

/// The largest rows seen so far: biggest first, equal sizes in path order.
struct Ranked {
    limit: usize,
    rows: Vec<FileRow>,
}

impl Ranked {
    fn new(limit: usize) -> Self {
        Ranked {
            limit,
            rows: Vec::new(),
        }
    }

    /// Whether a file of this size could still enter the list. Checked
    /// first so that a path is only copied for a file that qualifies.
    fn wants(&self, size: u64) -> bool {
        self.limit > 0
            && (self.rows.len() < self.limit
                || self.rows.last().is_some_and(|row| size >= row.size))
    }

    fn insert(&mut self, row: FileRow) {
        let position = self.rows.partition_point(|kept| {
            kept.size > row.size || (kept.size == row.size && kept.path < row.path)
        });
        self.rows.insert(position, row);
        self.rows.truncate(self.limit);
    }
}

/// What one worker has gathered.
struct Gathered {
    tally: Tally,
    largest: Ranked,
    stale: Ranked,
    categories: [CategoryTotal; Category::ALL.len()],
    candidates: Vec<FileRow>,
}

impl Gathered {
    fn absorb(&mut self, other: Gathered) {
        self.tally.absorb(other.tally);
        for row in other.largest.rows {
            self.largest.insert(row);
        }
        for row in other.stale.rows {
            self.stale.insert(row);
        }
        for (total, added) in self.categories.iter_mut().zip(other.categories) {
            total.files += added.files;
            total.bytes = total.bytes.saturating_add(added.bytes);
            total.stale_files += added.stale_files;
            total.stale_bytes = total.stale_bytes.saturating_add(added.stale_bytes);
        }
        self.candidates.extend(other.candidates);
    }
}

struct Job {
    path: PathBuf,
    /// Index of the folder record that this folder's files are added to.
    bucket: usize,
    depth: u32,
    protected: bool,
}

struct Queue {
    jobs: Vec<Job>,
    /// Workers currently listing a folder. They may still add jobs.
    active: usize,
}

struct Shared<'a> {
    options: &'a Options,
    queue: Mutex<Queue>,
    wake: Condvar,
    folders: Mutex<Vec<Folder>>,
    entries: AtomicU64,
    candidates: AtomicU64,
    /// Set once a budget is spent; remaining folders are not read.
    stop: AtomicBool,
    /// Which budget was spent: entries, time, or both.
    over_entries: AtomicBool,
    timed_out: AtomicBool,
    candidate_limit_reached: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // The guarded data is plain counters and lists that stay valid even if
    // another worker panicked while holding the lock.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared<'_> {
    fn work(&self) -> Gathered {
        let mut gathered = Gathered {
            tally: Tally::default(),
            largest: Ranked::new(self.options.top),
            stale: Ranked::new(self.options.top),
            categories: [CategoryTotal::default(); Category::ALL.len()],
            candidates: Vec::new(),
        };
        let mut next = Vec::new();
        while let Some(job) = self.take_job() {
            if self.stop.load(Ordering::Relaxed) {
                gathered.tally.unvisited_directories += 1;
            } else {
                match fs::read_dir(&job.path) {
                    Ok(reader) => {
                        gathered.tally.directories += 1;
                        self.list(&job, reader, &mut gathered, &mut next);
                    }
                    Err(error) => gathered.tally.record(&error, &job.path),
                }
            }
            self.finish_job(&mut next);
        }
        gathered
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

    fn list(&self, job: &Job, reader: ReadDir, gathered: &mut Gathered, next: &mut Vec<Job>) {
        let place = Place::of(&job.path);
        let mut uncounted = 0_u64;
        let mut bytes = 0_u64;
        let mut files = 0_u64;
        let mut newest_write = 0_u64;
        let mut below: Vec<(PathBuf, bool)> = Vec::new();

        for item in reader {
            uncounted += 1;
            if uncounted == ENTRY_BATCH {
                let spent = self.count_entries(uncounted);
                uncounted = 0;
                if spent {
                    break;
                }
            }
            let listed = item.and_then(|entry| entry.metadata().map(|metadata| (entry, metadata)));
            let (entry, metadata) = match listed {
                Ok(listed) => listed,
                Err(error) => {
                    gathered.tally.record(&error, &job.path);
                    continue;
                }
            };

            let kind = entry::classify_with(&metadata, || entry.path());
            let file_name = entry.file_name();
            let name = file_name.to_str();
            match kind {
                EntryKind::Link => gathered.tally.links += 1,
                EntryKind::NotLocal => gathered.tally.not_local += 1,
                EntryKind::File => {
                    let size = metadata.len();
                    let written = metadata.last_write_time();
                    let category = name.map_or(Category::Other, Category::of);
                    let protected = job.protected || entry::is_os_owned(&metadata);
                    files += 1;
                    bytes = bytes.saturating_add(size);
                    newest_write = newest_write.max(written);
                    let total = &mut gathered.categories[category.index()];
                    total.files += 1;
                    total.bytes = total.bytes.saturating_add(size);

                    let row = || FileRow {
                        path: entry.path(),
                        size,
                        written,
                        category,
                        protected,
                    };
                    if gathered.largest.wants(size) {
                        gathered.largest.insert(row());
                    }
                    if protected {
                        continue;
                    }
                    if written != 0 && written < self.options.stale_before {
                        let total = &mut gathered.categories[category.index()];
                        total.stale_files += 1;
                        total.stale_bytes = total.stale_bytes.saturating_add(size);
                        if gathered.stale.wants(size) {
                            gathered.stale.insert(row());
                        }
                    }
                    if self
                        .options
                        .candidate_min_size
                        .is_some_and(|minimum| size >= minimum)
                    {
                        if self.candidates.fetch_add(1, Ordering::Relaxed) < MAX_CANDIDATES {
                            gathered.candidates.push(row());
                        } else {
                            self.candidate_limit_reached.store(true, Ordering::Relaxed);
                        }
                    }
                }
                EntryKind::Directory | EntryKind::OsDirectory => {
                    let named_protected =
                        name.is_some_and(|name| rules::is_protected_child(place, name));
                    let own_protection = kind == EntryKind::OsDirectory || named_protected;
                    if own_protection && !job.protected {
                        gathered.tally.protected += 1;
                    }
                    below.push((entry.path(), job.protected || own_protection));
                }
            }
        }
        self.count_entries(uncounted);

        let mut folders = lock(&self.folders);
        let own = &mut folders[job.bucket];
        own.bytes = own.bytes.saturating_add(bytes);
        own.files = own.files.saturating_add(files);
        own.newest_write = own.newest_write.max(newest_write);
        for (path, protected) in below {
            let bucket = if job.depth < self.options.folder_depth {
                folders.push(Folder {
                    path: path.clone(),
                    parent: Some(job.bucket),
                    depth: job.depth + 1,
                    protected,
                    bytes: 0,
                    files: 0,
                    newest_write: 0,
                });
                folders.len() - 1
            } else {
                job.bucket
            };
            next.push(Job {
                path,
                bucket,
                depth: job.depth + 1,
                protected,
            });
        }
    }

    /// Adds to the shared entry count and looks at the clock. True once the
    /// entry budget or the time budget is spent.
    fn count_entries(&self, seen: u64) -> bool {
        let total = self
            .entries
            .fetch_add(seen, Ordering::Relaxed)
            .saturating_add(seen);
        if total > self.options.max_entries {
            self.over_entries.store(true, Ordering::Relaxed);
            self.stop.store(true, Ordering::Relaxed);
        }
        if self.options.deadline.passed() {
            self.timed_out.store(true, Ordering::Relaxed);
            self.stop.store(true, Ordering::Relaxed);
        }
        self.stop.load(Ordering::Relaxed)
    }
}
