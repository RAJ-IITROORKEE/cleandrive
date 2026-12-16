//! Archive: packs a project into a ZIP file without its regenerable
//! leftovers (dependency folders, build output, caches), checks the archive
//! by reading every entry back, and only then, when asked, moves the
//! original folder into the Recycle Bin, where it can be restored.
//!
//! The project's `.git` folder is packed too: its history is often the part
//! that exists nowhere else.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use crate::budget::Deadline;
use crate::category::Category;
use crate::compress::{extension_of, worth_compressing};
use crate::entry::{self, EntryKind};
use crate::json;
use crate::policy;
use crate::removal;
use crate::report::size_text;
use crate::repos;
use crate::rules::Category as RuleCategory;
use crate::walk::{self, Limits};
use crate::zip;

pub struct Request {
    pub project: PathBuf,
    pub project_text: String,
    /// The folder the archive is written into.
    pub to: PathBuf,
    pub include_leftovers: bool,
    pub confirm: bool,
    pub move_original: bool,
    pub log: PathBuf,
    pub as_of_unix: u64,
    pub deadline: Deadline,
    pub max_seconds: Option<u64>,
    pub workers: usize,
    /// Free bytes this user may use on the drive the archive goes to.
    pub available: Option<u64>,
}

/// A file or empty folder to pack.
struct Item {
    path: PathBuf,
    /// Inside the archive, with `/`.
    name: String,
    size: u64,
    times: [u64; 3],
    attributes: u32,
    folder: bool,
}

#[derive(Default)]
struct Listed {
    items: Vec<Item>,
    files: u64,
    bytes: u64,
    links: u64,
    not_local: u64,
    protected: u64,
    unreadable: u64,
}

fn times(metadata: &fs::Metadata) -> [u64; 3] {
    [
        metadata.last_write_time(),
        metadata.last_access_time(),
        metadata.creation_time(),
    ]
}

/// Lists what goes into the archive. `excluded` folders are not entered.
fn list(
    project: &Path,
    top: &str,
    excluded: &[PathBuf],
    deadline: Deadline,
) -> Result<Listed, String> {
    let mut listed = Listed::default();
    let mut pending = vec![(project.to_path_buf(), top.to_string())];
    while let Some((folder, name)) = pending.pop() {
        if deadline.passed() {
            return Err("out of time while listing the project".to_string());
        }
        let Ok(reader) = fs::read_dir(&folder) else {
            listed.unreadable += 1;
            continue;
        };
        let mut holds_anything = false;
        for item in reader {
            let Ok(item) = item else {
                listed.unreadable += 1;
                continue;
            };
            let Ok(metadata) = item.metadata() else {
                listed.unreadable += 1;
                continue;
            };
            holds_anything = true;
            let path = item.path();
            let Some(child) = item.file_name().to_str().map(str::to_owned) else {
                listed.unreadable += 1;
                continue;
            };
            let child_name = format!("{name}/{child}");
            match entry::classify_with(&metadata, || path.clone()) {
                EntryKind::Link => listed.links += 1,
                EntryKind::NotLocal => listed.not_local += 1,
                EntryKind::OsDirectory => listed.protected += 1,
                EntryKind::Directory => {
                    let lower = path.to_string_lossy().to_lowercase();
                    if excluded
                        .iter()
                        .any(|skip| skip.to_string_lossy().to_lowercase() == lower)
                    {
                        continue;
                    }
                    pending.push((path, child_name));
                }
                EntryKind::File => {
                    listed.files += 1;
                    listed.bytes = listed.bytes.saturating_add(metadata.len());
                    listed.items.push(Item {
                        path,
                        name: child_name,
                        size: metadata.len(),
                        times: times(&metadata),
                        attributes: metadata.file_attributes() & 0x27,
                        folder: false,
                    });
                }
            }
        }
        if !holds_anything && let Ok(metadata) = fs::metadata(&folder) {
            listed.items.push(Item {
                path: folder,
                name,
                size: 0,
                times: times(&metadata),
                attributes: 0,
                folder: true,
            });
        }
    }
    listed
        .items
        .sort_by(|left, right| left.name.cmp(&right.name));
    Ok(listed)
}

/// Whether DEFLATE is worth trying on a file of this name.
fn deflate_worth(name: &str) -> bool {
    let extension = extension_of(name);
    matches!(Category::of(name), Category::Database) || worth_compressing(name, &extension)
}

/// A file name that does not exist yet in `folder`.
fn free_name(folder: &Path, stem: &str) -> PathBuf {
    for attempt in 1..1000 {
        let name = match attempt {
            1 => format!("{stem}.zip"),
            n => format!("{stem}-{n}.zip"),
        };
        let path = folder.join(name);
        let partial = path.with_extension("zip.partial");
        if !path.exists() && !partial.exists() {
            return path;
        }
    }
    folder.join(format!("{stem}-{}.zip", std::process::id()))
}

/// Writes the archive to `<name>.zip.partial`, checks it, and renames it.
/// The partial file is CleanDrive's own and is removed if anything fails.
fn write(request: &Request, listed: &Listed, target: &Path) -> Result<(u64, u64), String> {
    let partial = target.with_extension("zip.partial");
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)
        .map_err(|_| "the archive could not be created".to_string())?;
    let result = (|| -> Result<(u64, u64), String> {
        let mut writer = zip::Writer::create(file);
        let deadline = || request.deadline.passed();
        let items = &listed.items;
        // Files up to this size are read and compressed by worker threads,
        // ahead of the writer; larger ones are streamed by the writer.
        const IN_MEMORY: u64 = 16 * 1024 * 1024;
        let lookahead = request.workers.max(1) * 3;
        let next = AtomicUsize::new(0);
        let written = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let (sender, receiver) = mpsc::channel::<(usize, Result<zip::Prepared, String>)>();
        let unchanged = |item: &Item, read: u64| -> Result<(), String> {
            let now = fs::metadata(&item.path).map_err(|_| format!("{} disappeared", item.name))?;
            if read != item.size || now.len() != item.size || now.last_write_time() != item.times[0]
            {
                return Err(format!("{} changed while it was packed", item.name));
            }
            Ok(())
        };
        thread::scope(|scope| -> Result<(), String> {
            for _ in 0..request.workers.max(1) {
                let sender = sender.clone();
                let (next, written, stop) = (&next, &written, &stop);
                scope.spawn(move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else {
                            break;
                        };
                        if item.folder || item.size > IN_MEMORY {
                            continue;
                        }
                        while index > written.load(Ordering::Acquire) + lookahead {
                            if stop.load(Ordering::Relaxed) {
                                return;
                            }
                            thread::sleep(std::time::Duration::from_millis(1));
                        }
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        let prepared = File::open(&item.path)
                            .and_then(|mut source| {
                                zip::prepare(&mut source, deflate_worth(&item.name))
                            })
                            .map_err(|_| format!("{} could not be read", item.name));
                        if sender.send((index, prepared)).is_err() {
                            return;
                        }
                    }
                });
            }
            drop(sender);
            let mut ready: BTreeMap<usize, Result<zip::Prepared, String>> = BTreeMap::new();
            let outcome = (|| -> Result<(), String> {
                for (index, item) in items.iter().enumerate() {
                    if deadline() {
                        return Err("out of time while writing the archive".to_string());
                    }
                    if item.folder {
                        writer
                            .add_directory(&item.name, item.times, item.attributes)
                            .map_err(|_| "the archive could not be written".to_string())?;
                    } else if item.size > IN_MEMORY {
                        let mut source = File::open(&item.path)
                            .map_err(|_| format!("{} could not be opened", item.name))?;
                        let (_, read) = writer
                            .add_file(&entry_of(item), &mut source, &deadline)
                            .map_err(|error| {
                                if error.to_string() == "out of time" {
                                    "out of time while writing the archive".to_string()
                                } else {
                                    format!("{} could not be packed: {error}", item.name)
                                }
                            })?;
                        unchanged(item, read)?;
                    } else {
                        let prepared = loop {
                            if let Some(prepared) = ready.remove(&index) {
                                break prepared;
                            }
                            match receiver.recv() {
                                Ok((done, prepared)) => {
                                    ready.insert(done, prepared);
                                }
                                Err(_) => return Err(format!("{} was not read", item.name)),
                            }
                        }?;
                        unchanged(item, prepared.size)?;
                        writer
                            .add_prepared(&entry_of(item), &prepared)
                            .map_err(|_| "the archive could not be written".to_string())?;
                    }
                    written.store(index + 1, Ordering::Release);
                }
                Ok(())
            })();
            stop.store(true, Ordering::Relaxed);
            // Let the workers see the stop, then drain what they still send.
            while receiver
                .recv_timeout(std::time::Duration::from_millis(50))
                .is_ok()
            {}
            outcome
        })?;
        let (entries, size) = writer
            .finish()
            .map_err(|_| "the archive could not be finished".to_string())?;
        let checked = zip::verify(&partial, &deadline)?;
        if checked.len() != entries.len()
            || checked.iter().zip(&entries).any(|(found, written)| {
                found.name != written.name || found.crc != written.crc || found.size != written.size
            })
        {
            return Err("reading the archive back did not give what was written".to_string());
        }
        Ok((size, checked.len() as u64))
    })();
    match result {
        Ok(done) => {
            fs::rename(&partial, target).map_err(|_| {
                let _ = fs::remove_file(&partial);
                "the finished archive could not be renamed".to_string()
            })?;
            Ok(done)
        }
        Err(reason) => {
            let _ = fs::remove_file(&partial);
            Err(reason)
        }
    }
}

/// Plans, and when confirmed writes, the archive. Returns the report, or
/// why nothing was done.
pub fn run(request: &Request) -> Result<String, String> {
    let project_lower = request.project.to_string_lossy().to_lowercase();
    let to_lower = request.to.to_string_lossy().to_lowercase();
    if to_lower == project_lower || Path::new(&to_lower).starts_with(&project_lower) {
        return Err("the archive cannot be written inside the project it packs".to_string());
    }
    let top = request
        .project
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or("a drive root cannot be archived")?;

    // The leftovers, found as dev scan finds them.
    let limits = Limits {
        max_depth: 64,
        max_entries: 5_000_000,
        workers: request.workers,
        deadline: request.deadline,
        every_project: false,
        ignore: Vec::new(),
    };
    let outcome = walk::scan(
        &request.project,
        crate::scope::is_inside_repository(&request.project),
        &limits,
    );
    let mut leftovers: Vec<(&walk::Target, bool)> = outcome
        .targets
        .iter()
        .map(|target| {
            let regenerable = !matches!(target.rule.category, RuleCategory::Review);
            (target, regenerable && !request.include_leftovers)
        })
        .collect();
    leftovers.sort_by_key(|leftover| std::cmp::Reverse(leftover.0.logical_bytes));
    let excluded: Vec<PathBuf> = leftovers
        .iter()
        .filter(|(_, excluded)| *excluded)
        .map(|(target, _)| target.path.clone())
        .collect();
    let excluded_bytes: u64 = leftovers
        .iter()
        .filter(|(_, excluded)| *excluded)
        .map(|(target, _)| target.logical_bytes)
        .sum();

    let listed = list(&request.project, &top, &excluded, request.deadline)?;
    // The date in the name is the local one, as the person sees it.
    let local = crate::system::local_file_time((request.as_of_unix + 11_644_473_600) * 10_000_000);
    let (year, month, day) = zip::civil_date((local / 10_000_000).saturating_sub(11_644_473_600));
    let target = free_name(&request.to, &format!("{top}-{year:04}-{month:02}-{day:02}"));
    let repository = request
        .project
        .join(".git")
        .exists()
        .then(|| repos::inspect(&request.project, request.deadline));
    let complete_copy = listed.links == 0
        && listed.not_local == 0
        && listed.unreadable == 0
        && listed.protected == 0;
    let kept_by_policy = policy::settings(Some(&request.project))
        .map(|settings| settings.keeper().keeps(&request.project).is_some())
        .unwrap_or(true);

    // The archive is at most about the size of what it packs.
    if request.confirm
        && request
            .available
            .is_some_and(|available| available < listed.bytes + (64 << 20))
    {
        return Err(format!(
            "the drive the archive goes to has less free space than the {} it may need",
            size_text(listed.bytes)
        ));
    }

    // The original is recorded before the archive is written, so that it
    // is moved only if it is still exactly what was packed.
    let snapshot = if request.confirm && request.move_original {
        Some(removal::snapshot_folder(&request.project)?)
    } else {
        None
    };
    let written = if request.confirm {
        Some(write(request, &listed, &target)?)
    } else {
        None
    };

    let mut original = String::from("{\"move_requested\":");
    original.push_str(if request.move_original {
        "true"
    } else {
        "false"
    });
    let refusal = if !request.move_original {
        None
    } else if !complete_copy {
        Some(
            "the archive lacks some of the project (links, cloud-only or unreadable files), so the original stays",
        )
    } else if kept_by_policy {
        Some("a policy file keeps this project, so the original stays")
    } else {
        None
    };
    match (&snapshot, refusal, written.is_some()) {
        (_, Some(reason), _) => {
            original.push_str(",\"moved\":false,\"reason\":");
            json::push_string(&mut original, reason);
        }
        (Some(snapshot), None, true) => {
            let label = format!("archive:{}", target.to_string_lossy());
            match removal::move_snapshot(snapshot, true, request.log.clone(), &label) {
                Ok((moved_to, entry)) => {
                    original.push_str(",\"moved\":true,\"moved_to\":");
                    match moved_to {
                        Some(path) => json::push_string(&mut original, &path.to_string_lossy()),
                        None => original.push_str("null"),
                    }
                    let _ = write!(
                        original,
                        ",\"log_entry\":{}",
                        entry.map_or("null".to_string(), |entry| entry.to_string())
                    );
                }
                Err(reason) => {
                    original.push_str(",\"moved\":false,\"reason\":");
                    json::push_string(
                        &mut original,
                        &format!("the archive is kept; the original was not moved: {reason}"),
                    );
                }
            }
        }
        _ => original.push_str(",\"moved\":false,\"reason\":null"),
    }
    original.push('}');

    let mut out = String::with_capacity(8 * 1024);
    out.push_str("{\"schema\":1,\"command\":\"archive\",\"status\":");
    json::push_string(&mut out, if complete_copy { "complete" } else { "partial" });
    let _ = write!(out, ",\"dry_run\":{}", !request.confirm);
    out.push_str(",\n\"project\":");
    json::push_string(&mut out, &request.project_text);
    out.push_str(",\"archive\":");
    json::push_string(&mut out, &target.to_string_lossy());
    let empty_folders = listed.items.iter().filter(|item| item.folder).count();
    let _ = write!(
        out,
        ",\n\"packs\":{{\"files\":{},\"empty_folders\":{empty_folders},\"bytes\":{},\"bytes_text\":",
        listed.files, listed.bytes
    );
    json::push_string(&mut out, &size_text(listed.bytes));
    out.push('}');
    let _ = write!(
        out,
        ",\n\"left_out\":{{\"leftovers\":{},\"bytes\":{excluded_bytes},\"bytes_text\":",
        excluded.len()
    );
    json::push_string(&mut out, &size_text(excluded_bytes));
    out.push_str(",\"folders\":[");
    for (index, (target, _)) in leftovers
        .iter()
        .filter(|(_, excluded)| *excluded)
        .take(20)
        .enumerate()
    {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str("{\"path\":");
        json::push_string(&mut out, &target.path.to_string_lossy());
        out.push_str(",\"rule\":");
        json::push_string(&mut out, target.rule.id);
        let _ = write!(out, ",\"size\":{},\"size_text\":", target.logical_bytes);
        json::push_string(&mut out, &size_text(target.logical_bytes));
        out.push('}');
    }
    out.push_str(if excluded.is_empty() { "]}" } else { "\n]}" });
    let _ = write!(
        out,
        ",\n\"not_packed\":{{\"links\":{},\"not_local\":{},\"protected\":{},\"unreadable\":{}}}",
        listed.links, listed.not_local, listed.protected, listed.unreadable
    );
    out.push_str(",\n\"repository\":");
    match &repository {
        Some(state) => {
            out.push_str("{\"branch\":");
            match &state.branch {
                Some(branch) => json::push_string(&mut out, branch),
                None => out.push_str("null"),
            }
            out.push_str(",\"remote_state\":");
            json::push_string(&mut out, state.remote_state);
            let _ = write!(
                out,
                ",\"changed_files\":{},\"untracked_files\":{},\"stashes\":{}}}",
                state.changed_files, state.untracked_files, state.stashes
            );
        }
        None => out.push_str("null"),
    }
    out.push_str(",\n\"result\":");
    match written {
        Some((size, verified)) => {
            let _ = write!(
                out,
                "{{\"written\":true,\"archive_bytes\":{size},\"archive_text\":"
            );
            json::push_string(&mut out, &size_text(size));
            let _ = write!(
                out,
                ",\"remaining_percent\":{},\"verified\":true,\"verified_entries\":{verified}}}",
                if listed.bytes == 0 {
                    100
                } else {
                    size * 100 / listed.bytes.max(1)
                }
            );
        }
        None => out.push_str("{\"written\":false}"),
    }
    out.push_str(",\n\"original\":");
    out.push_str(&original);
    let _ = write!(
        out,
        ",\"max_seconds\":{}",
        request
            .max_seconds
            .map_or("null".to_string(), |seconds| seconds.to_string())
    );
    out.push_str(",\n\"note\":");
    json::push_string(
        &mut out,
        if request.confirm {
            "The archive was read back entry by entry and every checksum matched before anything \
             else happened. Explorer opens it; the left-out leftovers come back with the \
             project's own install or build command. An original moved to the Recycle Bin comes \
             back with cleandrive restore --entry N or from Explorer."
        } else {
            "Nothing was written. Add --confirm to write and check the archive, and \
             --move-original as well to move the project into the Recycle Bin once the archive \
             is checked."
        },
    );
    out.push_str("}\n");
    Ok(out)
}

/// How an item is recorded in the archive.
fn entry_of(item: &Item) -> zip::NewFile<'_> {
    zip::NewFile {
        name: &item.name,
        expected: item.size,
        compress: deflate_worth(&item.name),
        times: item.times,
        attributes: item.attributes,
    }
}
