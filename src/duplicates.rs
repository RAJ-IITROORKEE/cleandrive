//! Finds files that hold exactly the same bytes.
//!
//! Two files are duplicates when they have the same size and the same
//! SHA-256. Files of a size that occurs only once are never opened. The rest
//! are read in two steps: first three samples of each (its opening, its
//! middle and its end, 64 KiB apiece), which separate most files that merely
//! share a size, then the whole file for those that still match.
//!
//! This is the one place where CleanDrive reads file contents. It only
//! reads. Nothing is written, and nothing about the contents leaves the
//! program except the digest of a group.
//!
//! Two names of one file (hard links) share their storage and waste nothing,
//! so they are recognised by their file identity and counted once.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::panic;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::budget::Deadline;
use crate::sha256::{Digest, Sha256};
use crate::survey::FileRow;
use crate::volume::{self, FileIdentity};
use crate::walk::Tally;

/// The size of one sample in the first step.
const SAMPLE_BYTES: usize = 64 * 1024;
const BUFFER_BYTES: usize = 1024 * 1024;

/// Tells Windows the file will be read from start to end.
/// <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew>
const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;

pub struct Options {
    /// Whole-file reading stops before this many bytes would be exceeded.
    pub max_read_bytes: u64,
    pub workers: usize,
    /// No file is opened, and no further block is read, after this moment.
    pub deadline: Deadline,
}

pub struct Member {
    pub path: PathBuf,
    /// Last-write time as a Windows file time.
    pub written: u64,
}

pub struct Group {
    pub size: u64,
    pub digest: Digest,
    /// At least two files, in path order.
    pub members: Vec<Member>,
}

impl Group {
    /// Bytes held by every copy beyond the first.
    pub fn wasted_bytes(&self) -> u64 {
        let extra_copies = u64::try_from(self.members.len().saturating_sub(1)).unwrap_or(u64::MAX);
        self.size.saturating_mul(extra_copies)
    }
}

pub struct Outcome {
    /// Largest waste first.
    pub groups: Vec<Group>,
    pub candidate_files: u64,
    pub candidate_bytes: u64,
    /// Files read from start to end, and their bytes.
    pub hashed_files: u64,
    pub hashed_bytes: u64,
    /// Extra names of a file already counted under another name.
    pub hard_links: u64,
    /// Files that changed size between being listed and being read.
    pub changed_files: u64,
    /// Sets of files that still matched after the first step but were not
    /// read in full because the read budget ran out, and the bytes that
    /// reading them would take.
    pub unverified_sets: u64,
    pub unverified_bytes: u64,
    pub read_limit_reached: bool,
    /// Files that were not compared because the time budget ran out.
    pub out_of_time_files: u64,
    /// Counts and samples of files that could not be opened or read.
    pub tally: Tally,
}

enum Probed {
    Sampled {
        identity: Option<FileIdentity>,
        samples: Digest,
    },
    Changed,
    OutOfTime,
    Failed(io::Error),
}

enum Hashed {
    Whole(Digest),
    Changed,
    OutOfTime,
    Failed(io::Error),
}

pub fn find(mut candidates: Vec<FileRow>, options: &Options) -> Outcome {
    let mut outcome = Outcome {
        groups: Vec::new(),
        candidate_files: u64::try_from(candidates.len()).unwrap_or(u64::MAX),
        candidate_bytes: candidates
            .iter()
            .fold(0, |sum, row| sum.saturating_add(row.size)),
        hashed_files: 0,
        hashed_bytes: 0,
        hard_links: 0,
        changed_files: 0,
        unverified_sets: 0,
        unverified_bytes: 0,
        read_limit_reached: false,
        out_of_time_files: 0,
        tally: Tally::default(),
    };

    // Largest first; equal sizes side by side, in path order.
    candidates.sort_unstable_by(|left, right| {
        right
            .size
            .cmp(&left.size)
            .then_with(|| left.path.cmp(&right.path))
    });
    let same_size: Vec<&[FileRow]> = candidates
        .chunk_by(|left, right| left.size == right.size)
        .filter(|run| run.len() > 1)
        .collect();

    // Step 1: identity and samples of every file that shares its size.
    let to_probe: Vec<&FileRow> = same_size.iter().flat_map(|run| run.iter()).collect();
    let probed = in_parallel(&to_probe, options.workers, |row| {
        probe(row, options.deadline)
    });

    let mut sets: Vec<Vec<&FileRow>> = Vec::new();
    let mut results = to_probe.iter().zip(probed);
    for run in &same_size {
        let mut alike: Vec<(Option<FileIdentity>, Digest, &FileRow)> = Vec::new();
        for (row, result) in results.by_ref().take(run.len()) {
            match result {
                Probed::Sampled { identity, samples } => alike.push((identity, samples, *row)),
                Probed::Changed => outcome.changed_files += 1,
                Probed::OutOfTime => outcome.out_of_time_files += 1,
                Probed::Failed(error) => outcome.tally.record(&error, &row.path),
            }
        }
        // Keep one name per file on disk.
        alike.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.2.path.cmp(&right.2.path))
        });
        let before = alike.len();
        alike.dedup_by(|later, earlier| later.0.is_some() && later.0 == earlier.0);
        outcome.hard_links += u64::try_from(before - alike.len()).unwrap_or(u64::MAX);

        alike.sort_by(|left, right| {
            left.1
                .cmp(&right.1)
                .then_with(|| left.2.path.cmp(&right.2.path))
        });
        for matching in alike.chunk_by(|left, right| left.1 == right.1) {
            if matching.len() > 1 {
                sets.push(matching.iter().map(|(_, _, row)| *row).collect());
            }
        }
    }

    // Step 2: read whole files, the most wasteful sets first, within the budget.
    sets.sort_by(|left, right| {
        potential_waste(right)
            .cmp(&potential_waste(left))
            .then_with(|| left[0].path.cmp(&right[0].path))
    });
    // A set that no longer fits is left unverified; a smaller one after it
    // may still fit.
    let mut budget = options.max_read_bytes;
    sets.retain(|set| {
        let cost = set[0]
            .size
            .saturating_mul(u64::try_from(set.len()).unwrap_or(u64::MAX));
        let fits = cost <= budget;
        if fits {
            budget -= cost;
        } else {
            outcome.unverified_sets += 1;
            outcome.unverified_bytes = outcome.unverified_bytes.saturating_add(cost);
        }
        fits
    });
    outcome.read_limit_reached = outcome.unverified_sets > 0;

    let to_hash: Vec<&FileRow> = sets.iter().flat_map(|set| set.iter().copied()).collect();
    let hashed = in_parallel(&to_hash, options.workers, |row| {
        hash_whole(row, options.deadline)
    });

    let mut results = to_hash.iter().zip(hashed);
    for set in &sets {
        let mut identical: Vec<(Digest, &FileRow)> = Vec::new();
        for (row, result) in results.by_ref().take(set.len()) {
            match result {
                Hashed::Whole(digest) => {
                    outcome.hashed_files += 1;
                    outcome.hashed_bytes = outcome.hashed_bytes.saturating_add(row.size);
                    identical.push((digest, *row));
                }
                Hashed::Changed => outcome.changed_files += 1,
                Hashed::OutOfTime => outcome.out_of_time_files += 1,
                Hashed::Failed(error) => outcome.tally.record(&error, &row.path),
            }
        }
        identical.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.1.path.cmp(&right.1.path))
        });
        for matching in identical.chunk_by(|left, right| left.0 == right.0) {
            if matching.len() > 1 {
                outcome.groups.push(Group {
                    size: matching[0].1.size,
                    digest: matching[0].0,
                    members: matching
                        .iter()
                        .map(|(_, row)| Member {
                            path: row.path.clone(),
                            written: row.written,
                        })
                        .collect(),
                });
            }
        }
    }

    outcome.groups.sort_by(|left, right| {
        right
            .wasted_bytes()
            .cmp(&left.wasted_bytes())
            .then_with(|| left.members[0].path.cmp(&right.members[0].path))
    });
    outcome
}

fn potential_waste(set: &[&FileRow]) -> u64 {
    let extra_copies = u64::try_from(set.len().saturating_sub(1)).unwrap_or(u64::MAX);
    set[0].size.saturating_mul(extra_copies)
}

fn probe(row: &FileRow, deadline: Deadline) -> Probed {
    if deadline.passed() {
        return Probed::OutOfTime;
    }
    let mut file = match File::open(&row.path) {
        Ok(file) => file,
        Err(error) => return Probed::Failed(error),
    };
    match file.metadata() {
        Ok(metadata) if metadata.len() != row.size => return Probed::Changed,
        Ok(_) => {}
        Err(error) => return Probed::Failed(error),
    }
    let identity = volume::file_identity(&file);

    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; SAMPLE_BYTES];
    for start in sample_starts(row.size) {
        let sample = file
            .seek(SeekFrom::Start(start))
            .and_then(|_| read_sample(&mut file, &mut buffer));
        match sample {
            Ok(filled) => hasher.update(&buffer[..filled]),
            Err(error) => return Probed::Failed(error),
        }
    }
    Probed::Sampled {
        identity,
        samples: hasher.finish(),
    }
}

/// Where the samples of a file of this size start: its opening, then its
/// end, and for a file that leaves room between the two, its middle.
fn sample_starts(size: u64) -> Vec<u64> {
    let sample = SAMPLE_BYTES as u64;
    if size <= sample {
        vec![0]
    } else if size <= 3 * sample {
        vec![0, size - sample]
    } else {
        vec![0, size / 2, size - sample]
    }
}

/// Fills the buffer from the current position, or as far as the file goes.
fn read_sample(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

fn hash_whole(row: &FileRow, deadline: Deadline) -> Hashed {
    if deadline.passed() {
        return Hashed::OutOfTime;
    }
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN)
        .open(&row.path);
    let mut file = match opened {
        Ok(file) => file,
        Err(error) => return Hashed::Failed(error),
    };
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; BUFFER_BYTES];
    let mut total = 0_u64;
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                hasher.update(&buffer[..read]);
                total += read as u64;
                // A file that is already read to its end is still counted.
                if total < row.size && deadline.passed() {
                    return Hashed::OutOfTime;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Hashed::Failed(error),
        }
    }
    if total == row.size {
        Hashed::Whole(hasher.finish())
    } else {
        Hashed::Changed
    }
}

/// Runs `work` on every item across a few threads and returns the results
/// in the order of the items.
fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    workers: usize,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let mut numbered: Vec<(usize, R)> = thread::scope(|scope| {
        let threads: Vec<_> = (0..workers.clamp(1, items.len().max(1)))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else {
                            break;
                        };
                        done.push((index, work(item)));
                    }
                    done
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|thread| match thread.join() {
                Ok(done) => done,
                Err(payload) => panic::resume_unwind(payload),
            })
            .collect()
    });
    numbered.sort_unstable_by_key(|(index, _)| *index);
    numbered.into_iter().map(|(_, result)| result).collect()
}
