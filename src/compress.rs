//! Compress: how much Windows' own file compression (WOF, as `compact /exe`
//! uses it) would save in a folder, and, when the person confirms, doing it
//! or undoing it.
//!
//! Compression keeps every file where it is and readable as before; a
//! program that writes to a compressed file simply gets it back
//! uncompressed. Nothing is moved or deleted. Files that would not shrink
//! (media, archives, installers, disk images) and files that are written to
//! all the time (databases) are left alone.

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use crate::budget::Deadline;
use crate::category::Category;
use crate::entry::{self, EntryKind};
use crate::json;
use crate::policy;
use crate::report::size_text;
use crate::system::{self, WofAlgorithm, WofRefusal};

/// NTFS's usual cluster. A file takes whole clusters, so a file of one
/// cluster or less cannot shrink.
const CLUSTER: u64 = 4096;
/// Windows' file compression works on chunks of this size for LZX.
const CHUNK: usize = 32 * 1024;
/// At most this much of one file is read for the estimate.
const SAMPLE_PER_FILE: usize = 256 * 1024;
/// At most this much is sampled for one extension.
const SAMPLE_PER_EXTENSION: u64 = 4 * 1024 * 1024;

const FILE_ATTRIBUTE_SPARSE: u32 = 0x0200;
const FILE_ATTRIBUTE_COMPRESSED: u32 = 0x0800;
const FILE_ATTRIBUTE_ENCRYPTED: u32 = 0x4000;

/// Extensions of files that are compressed already, beyond the categories
/// that are left out as a whole.
const COMPRESSED_EXTENSIONS: &[&str] = &[
    "jar",
    "whl",
    "nupkg",
    "pack",
    "woff",
    "woff2",
    "docx",
    "xlsx",
    "pptx",
    "odt",
    "ods",
    "crx",
    "vsix",
    "br",
    "lz4",
    "avif",
    "jxl",
    "pdf",
    "epub",
    "unitypackage",
];
/// Images that are stored uncompressed.
const UNCOMPRESSED_IMAGES: &[&str] = &["bmp", "tif", "tiff", "psd", "svg", "raw", "ico"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Estimate,
    Apply,
    Undo,
}

pub struct Request {
    pub root: PathBuf,
    pub root_text: String,
    pub mode: Mode,
    pub confirm: bool,
    pub algorithm: WofAlgorithm,
    pub min_size: u64,
    pub sample_bytes: u64,
    pub max_entries: u64,
    pub workers: usize,
    pub deadline: Deadline,
    pub max_seconds: Option<u64>,
    pub log: PathBuf,
    pub as_of_unix: u64,
    pub ignore: Vec<policy::Pattern>,
    /// The file system of the folder's volume, such as `NTFS`.
    pub file_system: Option<String>,
    /// Free bytes this user may use on the folder's volume.
    pub available: Option<u64>,
}

pub fn algorithm_name(algorithm: WofAlgorithm) -> &'static str {
    match algorithm {
        WofAlgorithm::Xpress4k => "xpress4k",
        WofAlgorithm::Xpress8k => "xpress8k",
        WofAlgorithm::Xpress16k => "xpress16k",
        WofAlgorithm::Lzx => "lzx",
    }
}

/// One file that compression could shrink.
struct Candidate {
    path: PathBuf,
    size: u64,
    /// Lower-case extension, or empty.
    extension: String,
    /// The folder directly below the root that holds it; `None` for a file
    /// in the root itself.
    child: Option<usize>,
}

#[derive(Default)]
struct Walked {
    candidates: Vec<Candidate>,
    /// Files compressed by Windows already: count, logical and real size.
    compressed: Vec<(PathBuf, u64, u64)>,
    children: Vec<String>,
    files: u64,
    bytes: u64,
    small_files: u64,
    small_bytes: u64,
    typed_files: u64,
    typed_bytes: u64,
    attribute_files: u64,
    attribute_bytes: u64,
    links: u64,
    not_local: u64,
    protected: u64,
    ignored: u64,
    errors: u64,
    out_of_budget: bool,
    newest_write: u64,
}

pub fn extension_of(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, extension)) if !extension.is_empty() && extension.len() <= 16 => {
            extension.to_ascii_lowercase()
        }
        _ => String::new(),
    }
}

/// Whether a file of this name is worth compressing at all.
pub fn worth_compressing(name: &str, extension: &str) -> bool {
    match Category::of(name) {
        Category::Video
        | Category::Audio
        | Category::Archive
        | Category::Installer
        | Category::DiskImage
        | Category::Database => false,
        Category::Image => UNCOMPRESSED_IMAGES.contains(&extension),
        _ => !COMPRESSED_EXTENSIONS.contains(&extension),
    }
}

/// Lists every file below the root once, without following links.
fn walk(request: &Request) -> Walked {
    let mut walked = Walked::default();
    let mut pending: Vec<(PathBuf, Option<usize>)> = vec![(request.root.clone(), None)];
    let mut entries = 0_u64;
    while let Some((folder, child)) = pending.pop() {
        if request.deadline.passed() || entries >= request.max_entries {
            walked.out_of_budget = true;
            break;
        }
        let Ok(reader) = fs::read_dir(&folder) else {
            walked.errors += 1;
            continue;
        };
        for item in reader {
            entries += 1;
            let Ok(item) = item else {
                walked.errors += 1;
                continue;
            };
            let Ok(metadata) = item.metadata() else {
                walked.errors += 1;
                continue;
            };
            let path = item.path();
            match entry::classify_with(&metadata, || path.clone()) {
                EntryKind::Link => walked.links += 1,
                EntryKind::NotLocal => walked.not_local += 1,
                EntryKind::OsDirectory => walked.protected += 1,
                EntryKind::Directory => {
                    if policy::matches_any(&request.ignore, &path) {
                        walked.ignored += 1;
                        continue;
                    }
                    let child = child.or_else(|| {
                        walked
                            .children
                            .push(item.file_name().to_string_lossy().into_owned());
                        Some(walked.children.len() - 1)
                    });
                    pending.push((path, child));
                }
                EntryKind::File => {
                    let size = metadata.len();
                    walked.files += 1;
                    walked.bytes = walked.bytes.saturating_add(size);
                    walked.newest_write = walked.newest_write.max(metadata.last_write_time());
                    let attributes = metadata.file_attributes();
                    // Windows hides the reparse point of a file it compressed;
                    // what gives it away is that it takes less than its length.
                    if size > CLUSTER
                        && attributes & (FILE_ATTRIBUTE_SPARSE | FILE_ATTRIBUTE_COMPRESSED) == 0
                        && let Some(real) =
                            system::allocated_size(&path).filter(|real| *real < size)
                    {
                        walked.compressed.push((path, size, real));
                        continue;
                    }
                    if attributes
                        & (FILE_ATTRIBUTE_SPARSE
                            | FILE_ATTRIBUTE_COMPRESSED
                            | FILE_ATTRIBUTE_ENCRYPTED)
                        != 0
                    {
                        walked.attribute_files += 1;
                        walked.attribute_bytes = walked.attribute_bytes.saturating_add(size);
                        continue;
                    }
                    if size < request.min_size {
                        walked.small_files += 1;
                        walked.small_bytes = walked.small_bytes.saturating_add(size);
                        continue;
                    }
                    let name = item.file_name().to_string_lossy().into_owned();
                    let extension = extension_of(&name);
                    if !worth_compressing(&name, &extension) {
                        walked.typed_files += 1;
                        walked.typed_bytes = walked.typed_bytes.saturating_add(size);
                        continue;
                    }
                    walked.candidates.push(Candidate {
                        path,
                        size,
                        extension,
                        child,
                    });
                }
            }
        }
    }
    walked.out_of_budget |= !pending.is_empty();
    walked
}

fn clusters(bytes: u64) -> u64 {
    bytes.div_ceil(CLUSTER) * CLUSTER
}

/// How well each extension compresses, from samples of its files: the
/// share of the original size that would remain, in parts per thousand.
struct Estimate {
    ratios: Vec<(String, u64, u64)>,
    overall: (u64, u64),
}

impl Estimate {
    /// Remaining bytes per original byte, as a fraction.
    fn ratio(&self, extension: &str) -> f64 {
        let (sampled, kept) = self
            .ratios
            .iter()
            .find(|(known, _, _)| known == extension)
            .map(|(_, sampled, kept)| (*sampled, *kept))
            .filter(|(sampled, _)| *sampled > 0)
            .unwrap_or(self.overall);
        if sampled == 0 {
            return 0.5;
        }
        (kept as f64 / sampled as f64).clamp(0.02, 1.0)
    }

    /// The clusters a file would take once compressed.
    fn after(&self, candidate: &Candidate) -> u64 {
        let kept = (candidate.size as f64 * self.ratio(&candidate.extension)).ceil() as u64;
        clusters(kept).min(clusters(candidate.size))
    }
}

/// Samples files in a fixed, spread-out order until the budget is spent.
fn sample(candidates: &[Candidate], budget: u64, deadline: Deadline) -> Estimate {
    let mut estimate = Estimate {
        ratios: Vec::new(),
        overall: (0, 0),
    };
    let Some(mut compressor) = system::Compressor::new() else {
        return estimate;
    };
    // A fixed order that spreads samples over folders and sizes.
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    order.sort_by_key(|index| {
        let mut hasher = crate::sha256::Sha256::new();
        hasher.update(candidates[*index].path.as_os_str().as_encoded_bytes());
        let digest = hasher.finish();
        u64::from_le_bytes([
            digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
        ])
    });
    let mut spent = 0_u64;
    let mut buffer = vec![0_u8; SAMPLE_PER_FILE];
    for index in order {
        if spent >= budget || deadline.passed() {
            break;
        }
        let candidate = &candidates[index];
        let slot = match estimate
            .ratios
            .iter()
            .position(|(known, _, _)| *known == candidate.extension)
        {
            Some(slot) => slot,
            None => {
                estimate.ratios.push((candidate.extension.clone(), 0, 0));
                estimate.ratios.len() - 1
            }
        };
        if estimate.ratios[slot].1 >= SAMPLE_PER_EXTENSION {
            continue;
        }
        let Ok(mut file) = fs::File::open(&candidate.path) else {
            continue;
        };
        let mut filled = 0;
        while filled < buffer.len() {
            match file.read(&mut buffer[filled..]) {
                Ok(0) | Err(_) => break,
                Ok(read) => filled += read,
            }
        }
        for chunk in buffer[..filled].chunks(CHUNK) {
            let kept = compressor.compressed_size(chunk) as u64;
            estimate.ratios[slot].1 += chunk.len() as u64;
            estimate.ratios[slot].2 += kept;
            estimate.overall.0 += chunk.len() as u64;
            estimate.overall.1 += kept;
        }
        spent += filled as u64;
    }
    estimate
}

/// The outcome of compressing or decompressing a set of files.
#[derive(Default)]
struct Done {
    files: u64,
    before: u64,
    after: u64,
    in_use: u64,
    not_beneficial: u64,
    denied: u64,
    disk_full: u64,
    failed: u64,
    not_reached: u64,
}

/// Runs `work` on every path with several threads, until the deadline.
fn run_all(
    paths: &[(PathBuf, u64)],
    workers: usize,
    deadline: Deadline,
    work: impl Fn(&Path) -> Result<(), WofRefusal> + Sync,
) -> Done {
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let done = Mutex::new(Done::default());
    thread::scope(|scope| {
        for _ in 0..workers.max(1) {
            scope.spawn(|| {
                let mut mine = Done::default();
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some((path, size)) = paths.get(index) else {
                        break;
                    };
                    if stop.load(Ordering::Relaxed) || deadline.passed() {
                        stop.store(true, Ordering::Relaxed);
                        mine.not_reached += 1;
                        continue;
                    }
                    let before = system::allocated_size(path).unwrap_or(*size);
                    match work(path) {
                        Ok(()) => {
                            mine.files += 1;
                            mine.before += clusters(before);
                            mine.after += clusters(system::allocated_size(path).unwrap_or(before));
                        }
                        Err(WofRefusal::InUse) => mine.in_use += 1,
                        Err(WofRefusal::NotBeneficial | WofRefusal::NotCompressed) => {
                            mine.not_beneficial += 1;
                        }
                        Err(WofRefusal::AccessDenied) => mine.denied += 1,
                        Err(WofRefusal::DiskFull) => {
                            mine.disk_full += 1;
                            stop.store(true, Ordering::Relaxed);
                        }
                        Err(WofRefusal::Other(_)) => mine.failed += 1,
                    }
                }
                let mut total = done
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                total.files += mine.files;
                total.before += mine.before;
                total.after += mine.after;
                total.in_use += mine.in_use;
                total.not_beneficial += mine.not_beneficial;
                total.denied += mine.denied;
                total.disk_full += mine.disk_full;
                total.failed += mine.failed;
                total.not_reached += mine.not_reached;
            });
        }
    });
    done.into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Appends one line to the compression log.
fn log_run(request: &Request, action: &str, done: &Done) -> Result<(), &'static str> {
    if let Some(folder) = request.log.parent() {
        fs::create_dir_all(folder).map_err(|_| "the log folder could not be created")?;
    }
    let mut line = String::from("{\"time_unix\":");
    line.push_str(&request.as_of_unix.to_string());
    line.push_str(",\"action\":");
    json::push_string(&mut line, action);
    line.push_str(",\"root\":");
    json::push_string(&mut line, &request.root_text);
    line.push_str(",\"algorithm\":");
    json::push_string(&mut line, algorithm_name(request.algorithm));
    let _ = writeln!(
        line,
        ",\"files\":{},\"bytes_before\":{},\"bytes_after\":{},\"skipped\":{}}}",
        done.files,
        done.before,
        done.after,
        done.in_use
            + done.not_beneficial
            + done.denied
            + done.disk_full
            + done.failed
            + done.not_reached
    );
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&request.log)
        .map_err(|_| "the log could not be opened")?;
    file.write_all(line.as_bytes())
        .map_err(|_| "the log could not be written")
}

pub fn default_log() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join("CleanDrive").join("compressions.jsonl"))
}

/// Estimates, compresses or decompresses, and returns the report. A refusal
/// says why nothing was changed.
pub fn run(request: &Request) -> Result<String, String> {
    let writes = request.mode != Mode::Estimate && request.confirm;
    if request.mode != Mode::Estimate && request.file_system.as_deref() != Some("NTFS") {
        return Err(
            "Windows' file compression works only on NTFS, and this folder's drive is not NTFS"
                .to_string(),
        );
    }
    let walked = walk(request);
    let compressed_logical: u64 = walked.compressed.iter().map(|(_, size, _)| size).sum();
    let compressed_real: u64 = walked
        .compressed
        .iter()
        .map(|(_, _, real)| clusters(*real))
        .sum();

    let mut out = String::with_capacity(8 * 1024);
    out.push_str("{\"schema\":1,\"command\":\"compress\",\"mode\":");
    json::push_string(
        &mut out,
        match request.mode {
            Mode::Estimate => "estimate",
            Mode::Apply => "apply",
            Mode::Undo => "undo",
        },
    );
    let status_at = out.len();
    out.push_str(",\n\"root\":");
    json::push_string(&mut out, &request.root_text);
    out.push_str(",\"algorithm\":");
    json::push_string(&mut out, algorithm_name(request.algorithm));
    out.push_str(",\"file_system\":");
    match &request.file_system {
        Some(name) => json::push_string(&mut out, name),
        None => out.push_str("null"),
    }
    let idle_days = (walked.newest_write > 0).then(|| {
        let written = (walked.newest_write / 10_000_000).saturating_sub(11_644_473_600);
        request.as_of_unix.saturating_sub(written) / 86_400
    });
    let _ = write!(
        out,
        ",\"dry_run\":{},\"min_size\":{},\"max_seconds\":{},\"idle_days\":{}",
        request.mode != Mode::Estimate && !request.confirm,
        request.min_size,
        request
            .max_seconds
            .map_or("null".to_string(), |s| s.to_string()),
        idle_days.map_or("null".to_string(), |d| d.to_string())
    );
    let _ = write!(
        out,
        ",\n\"files\":{{\"all\":{},\"candidates\":{},\"already_compressed\":{},\"too_small\":{},\"compressed_formats\":{},\"sparse_encrypted_or_ntfs_compressed\":{}}}",
        walked.files,
        walked.candidates.len(),
        walked.compressed.len(),
        walked.small_files,
        walked.typed_files,
        walked.attribute_files
    );
    let candidate_bytes: u64 = walked
        .candidates
        .iter()
        .map(|candidate| candidate.size)
        .sum();
    let size = |out: &mut String, name: &str, bytes: u64| {
        let _ = write!(out, ",\"{name}\":{bytes},\"{name}_text\":");
        json::push_string(out, &size_text(bytes));
    };
    out.push_str(",\n\"bytes\":{\"all\":");
    out.push_str(&walked.bytes.to_string());
    out.push_str(",\"all_text\":");
    json::push_string(&mut out, &size_text(walked.bytes));
    size(&mut out, "candidates", candidate_bytes);
    size(&mut out, "already_compressed", compressed_logical);
    size(&mut out, "already_compressed_takes", compressed_real);
    size(&mut out, "too_small", walked.small_bytes);
    size(&mut out, "compressed_formats", walked.typed_bytes);
    out.push('}');

    let mut complete = !walked.out_of_budget && walked.errors == 0;
    match request.mode {
        Mode::Estimate | Mode::Apply => {
            let estimate = sample(&walked.candidates, request.sample_bytes, request.deadline);
            let now: u64 = walked.candidates.iter().map(|c| clusters(c.size)).sum();
            let after: u64 = walked.candidates.iter().map(|c| estimate.after(c)).sum();
            out.push_str(",\n\"estimate\":{\"takes_now\":");
            out.push_str(&now.to_string());
            out.push_str(",\"takes_now_text\":");
            json::push_string(&mut out, &size_text(now));
            size(&mut out, "would_take", after);
            size(&mut out, "saving", now.saturating_sub(after));
            let _ = write!(
                out,
                ",\"sampled_bytes\":{},\"sampled_text\":",
                estimate.overall.0
            );
            json::push_string(&mut out, &size_text(estimate.overall.0));
            out.push('}');

            // By extension and by folder, largest saving first.
            let mut extensions: Vec<(String, u64, u64, u64)> = Vec::new();
            let mut folders: Vec<(u64, u64, u64)> = vec![(0, 0, 0); walked.children.len() + 1];
            for candidate in &walked.candidates {
                let (now, then) = (clusters(candidate.size), estimate.after(candidate));
                match extensions
                    .iter_mut()
                    .find(|row| row.0 == candidate.extension)
                {
                    Some(row) => {
                        row.1 += 1;
                        row.2 += now;
                        row.3 += then;
                    }
                    None => extensions.push((candidate.extension.clone(), 1, now, then)),
                }
                let slot = candidate.child.map_or(walked.children.len(), |child| child);
                folders[slot].0 += 1;
                folders[slot].1 += now;
                folders[slot].2 += then;
            }
            extensions.sort_by(|a, b| (b.2 - b.3).cmp(&(a.2 - a.3)).then(a.0.cmp(&b.0)));
            out.push_str(",\n\"by_extension\":[");
            for (index, (extension, files, now, then)) in extensions.iter().take(15).enumerate() {
                out.push_str(if index == 0 { "\n" } else { ",\n" });
                out.push_str("{\"extension\":");
                json::push_string(&mut out, extension);
                let _ = write!(out, ",\"files\":{files},\"takes_now\":{now}");
                size(&mut out, "saving", now - then);
                let _ = write!(
                    out,
                    ",\"remaining_percent\":{}}}",
                    if *now == 0 { 100 } else { then * 100 / now }
                );
            }
            out.push_str(if extensions.is_empty() { "]" } else { "\n]" });
            let mut order: Vec<usize> = (0..folders.len()).filter(|i| folders[*i].0 > 0).collect();
            order.sort_by(|a, b| {
                let saving = |i: &usize| folders[*i].1 - folders[*i].2;
                saving(b).cmp(&saving(a)).then(a.cmp(b))
            });
            out.push_str(",\n\"folders\":[");
            for (index, slot) in order.iter().take(20).enumerate() {
                out.push_str(if index == 0 { "\n" } else { ",\n" });
                let path = match walked.children.get(*slot) {
                    Some(name) => request.root.join(name),
                    None => request.root.clone(),
                };
                out.push_str("{\"path\":");
                json::push_string(&mut out, &path.to_string_lossy());
                let (files, now, then) = folders[*slot];
                let _ = write!(
                    out,
                    ",\"own_files_only\":{},\"files\":{files}",
                    *slot == walked.children.len()
                );
                size(&mut out, "saving", now - then);
                out.push('}');
            }
            out.push_str(if order.is_empty() { "]" } else { "\n]" });

            if request.mode == Mode::Apply {
                let paths: Vec<(PathBuf, u64)> = walked
                    .candidates
                    .iter()
                    .map(|candidate| (candidate.path.clone(), candidate.size))
                    .collect();
                let done = if writes {
                    let algorithm = request.algorithm;
                    run_all(&paths, request.workers, request.deadline, |path| {
                        system::wof_compress(path, algorithm)
                    })
                } else {
                    Done::default()
                };
                complete &= done.not_reached == 0;
                write_done(&mut out, &done, writes, paths.len());
                if writes {
                    log_run(request, "compress", &done).map_err(str::to_string)?;
                }
            }
        }
        Mode::Undo => {
            let paths: Vec<(PathBuf, u64)> = walked
                .compressed
                .iter()
                .map(|(path, size, _)| (path.clone(), *size))
                .collect();
            let needed = compressed_logical
                .saturating_sub(compressed_real)
                .saturating_add(1024 * 1024 * 1024);
            let _ = write!(out, ",\n\"space_needed\":{needed},\"space_needed_text\":");
            json::push_string(&mut out, &size_text(needed));
            if writes
                && request
                    .available
                    .is_some_and(|available| available < needed)
            {
                return Err(format!(
                    "decompressing would need {} free, with a margin of 1 GB, and the drive has less",
                    size_text(needed)
                ));
            }
            let done = if writes {
                run_all(
                    &paths,
                    request.workers,
                    request.deadline,
                    system::wof_decompress,
                )
            } else {
                Done::default()
            };
            complete &= done.not_reached == 0 && done.disk_full == 0;
            write_done(&mut out, &done, writes, paths.len());
            if writes {
                log_run(request, "decompress", &done).map_err(str::to_string)?;
            }
        }
    }

    let _ = write!(
        out,
        ",\n\"skipped\":{{\"links\":{},\"not_local\":{},\"protected\":{},\"ignored_by_policy\":{},\"unreadable\":{},\"out_of_budget\":{}}}",
        walked.links,
        walked.not_local,
        walked.protected,
        walked.ignored,
        walked.errors,
        walked.out_of_budget
    );
    out.push_str(",\"log\":");
    if writes {
        json::push_string(&mut out, &request.log.to_string_lossy());
    } else {
        out.push_str("null");
    }
    out.push_str(",\n\"note\":");
    json::push_string(
        &mut out,
        match request.mode {
            Mode::Estimate => {
                "An estimate from samples compressed in memory; Windows' LZX usually does a \
                 little better. Files stay where they are and readable as before; a program \
                 that writes to one gets it back uncompressed. Files of one cluster (4 KB) or \
                 less cannot shrink, so folders of many tiny files, such as node_modules, \
                 gain less than their size suggests. Nothing was changed."
            }
            Mode::Apply => {
                "Compressed files stay where they are and readable as before; reading them \
                 costs a little processor time. cleandrive compress <folder> --undo --confirm \
                 --json decompresses them again. Nothing was moved or deleted."
            }
            Mode::Undo => {
                "Decompressing needs the space the files take uncompressed. Nothing was moved \
                 or deleted."
            }
        },
    );
    out.push_str("}\n");
    let mut status = String::from(",\"status\":");
    json::push_string(&mut status, if complete { "complete" } else { "partial" });
    out.insert_str(status_at, &status);
    Ok(out)
}

fn write_done(out: &mut String, done: &Done, writes: bool, planned: usize) {
    let _ = write!(
        out,
        ",\n\"result\":{{\"done\":{writes},\"planned_files\":{planned},\"files\":{},\"takes_before\":{},\"takes_after\":{}",
        done.files, done.before, done.after
    );
    out.push_str(",\"saved_text\":");
    let saved = done.before.saturating_sub(done.after);
    let grew = done.after.saturating_sub(done.before);
    json::push_string(
        out,
        &if grew > 0 {
            format!("-{}", size_text(grew))
        } else {
            size_text(saved)
        },
    );
    let _ = write!(
        out,
        ",\"in_use\":{},\"not_beneficial\":{},\"access_denied\":{},\"disk_full\":{},\"failed\":{},\"not_reached\":{}}}",
        done.in_use,
        done.not_beneficial,
        done.denied,
        done.disk_full,
        done.failed,
        done.not_reached
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn already_compressed_formats_are_left_alone() {
        assert!(!worth_compressing("movie.mp4", "mp4"));
        assert!(!worth_compressing("lib.jar", "jar"));
        assert!(!worth_compressing("photo.JPG", "jpg"));
        assert!(!worth_compressing("app.sqlite", "sqlite"));
        assert!(worth_compressing("scan.bmp", "bmp"));
        assert!(worth_compressing("index.js", "js"));
        assert!(worth_compressing("app.exe", "exe"));
        assert!(worth_compressing("README", ""));
    }

    #[test]
    fn sizes_round_to_whole_clusters() {
        assert_eq!(clusters(0), 0);
        assert_eq!(clusters(1), 4096);
        assert_eq!(clusters(4096), 4096);
        assert_eq!(clusters(4097), 8192);
    }
}
