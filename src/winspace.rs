//! What Windows itself keeps on the system drive: the Recycle Bin, a
//! previous installation, the hibernation and page files, the update and
//! delivery caches, memory dumps, error reports, temporary files, the
//! thumbnail cache and the installer cache.
//!
//! Every one of them belongs to Windows, and each is cleared with Windows'
//! own tools. This module only measures what an unelevated user can read,
//! and says where a size stays unknown.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use crate::budget::Deadline;
use crate::entry::{self, EntryKind};
use crate::json;
use crate::report::size_text;
use crate::survey;
use crate::system::{self, RegistryValue};
use crate::volume::{DriveKind, Volume};

/// Files older than this in a temporary folder are counted separately.
const OLD_TEMP_DAYS: u64 = 7;
const SECONDS_PER_DAY: u64 = 86_400;
const WINDOWS_EPOCH_OFFSET_SECONDS: u64 = 11_644_473_600;
const FILE_TIME_UNITS_PER_SECOND: u64 = 10_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Measurement {
    Complete,
    /// Part of it could not be read, so the size is a lower bound.
    Partial,
    /// It could not be read at all, or Windows did not say.
    Unknown,
    /// Measuring it would mislead (see the row's note).
    NotMeasured,
}

impl Measurement {
    fn as_str(self) -> &'static str {
        match self {
            Measurement::Complete => "complete",
            Measurement::Partial => "partial",
            Measurement::Unknown => "unknown",
            Measurement::NotMeasured => "not_measured",
        }
    }
}

/// One thing Windows keeps.
struct Row {
    id: &'static str,
    name: &'static str,
    path: String,
    present: Option<bool>,
    bytes: Option<u64>,
    files: Option<u64>,
    /// Bytes in files older than a week, for temporary folders.
    old_bytes: Option<u64>,
    measured: Measurement,
    clear_with: &'static str,
    never_by_hand: bool,
    note: &'static str,
}

impl Row {
    fn new(id: &'static str, name: &'static str, path: String) -> Self {
        Row {
            id,
            name,
            path,
            present: None,
            bytes: None,
            files: None,
            old_bytes: None,
            measured: Measurement::Unknown,
            clear_with: "",
            never_by_hand: true,
            note: "",
        }
    }
}

pub struct Options {
    pub as_of_unix: u64,
    pub workers: usize,
    pub deadline: Deadline,
    pub max_entries: u64,
}

/// Measures a folder that Windows owns, without following a link at its
/// top. Returns whether it exists (`None` when that cannot be known), and
/// its size when it could be read.
fn measure_folder(
    path: &Path,
    options: &Options,
    old_days: Option<u64>,
) -> (Option<bool>, Measurement, u64, u64, u64) {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (Some(false), Measurement::Complete, 0, 0, 0);
        }
        // A folder above it cannot be read: whether it exists is unknown.
        Err(_) => return (None, Measurement::Unknown, 0, 0, 0),
    };
    match entry::classify(&metadata) {
        EntryKind::Directory | EntryKind::OsDirectory => {}
        _ => return (Some(true), Measurement::Unknown, 0, 0, 0),
    }
    let stale_before = old_days.map_or(0, |days| {
        options
            .as_of_unix
            .saturating_sub(days * SECONDS_PER_DAY)
            .saturating_add(WINDOWS_EPOCH_OFFSET_SECONDS)
            .saturating_mul(FILE_TIME_UNITS_PER_SECOND)
    });
    let survey_options = survey::Options {
        max_entries: options.max_entries,
        workers: options.workers,
        deadline: options.deadline,
        folder_depth: 0,
        top: 0,
        stale_before,
        candidate_min_size: None,
    };
    let survey = survey::run(path, &survey_options);
    let tally = &survey.tally;
    let failures = tally.access_denied + tally.disappeared + tally.other_errors;
    let bytes = survey.folders[0].bytes;
    let files = survey.folders[0].files;
    let old: u64 = survey
        .categories
        .iter()
        .map(|category| category.stale_bytes)
        .sum();
    let measured = if tally.directories == 0 {
        Measurement::Unknown
    } else if failures == 0
        && tally.unvisited_directories == 0
        && !survey.entry_limit_reached
        && !survey.time_limit_reached
    {
        Measurement::Complete
    } else {
        Measurement::Partial
    };
    (Some(true), measured, bytes, files, old)
}

/// The length of a file that Windows keeps open, such as the page file.
fn file_size(path: &Path) -> (bool, Option<u64>) {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => (true, Some(metadata.len())),
        Ok(_) => (true, None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (false, Some(0)),
        // A file the system holds open may refuse even its attributes; its
        // name still shows in the listing of its folder.
        Err(_) => {
            let name = path.file_name();
            let listed = path
                .parent()
                .and_then(|folder| fs::read_dir(folder).ok())
                .and_then(|entries| {
                    entries
                        .flatten()
                        .find(|entry| Some(entry.file_name().as_os_str()) == name)
                        .and_then(|entry| entry.metadata().ok())
                });
            match listed {
                Some(metadata) => (true, Some(metadata.len())),
                None => (true, None),
            }
        }
    }
}

fn folder_row(
    id: &'static str,
    name: &'static str,
    path: PathBuf,
    options: &Options,
    old_days: Option<u64>,
) -> Row {
    let (present, measured, bytes, files, old) = measure_folder(&path, options, old_days);
    let mut row = Row::new(id, name, path.to_string_lossy().into_owned());
    row.present = present;
    row.measured = measured;
    if measured != Measurement::Unknown {
        row.bytes = Some(bytes);
        row.files = Some(files);
        row.old_bytes = old_days.map(|_| old);
    }
    row
}

fn file_row(id: &'static str, name: &'static str, path: PathBuf) -> Row {
    let (present, size) = file_size(&path);
    let mut row = Row::new(id, name, path.to_string_lossy().into_owned());
    row.present = Some(present);
    row.bytes = size;
    row.files = size.map(|_| u64::from(present));
    row.measured = if size.is_some() {
        Measurement::Complete
    } else {
        Measurement::Unknown
    };
    row
}

fn environment_folder(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
}

/// Measures everything this module knows, and returns the report.
pub fn report(volumes: &[Volume], options: &Options) -> String {
    let system_drive = std::env::var("SystemDrive")
        .ok()
        .filter(|drive| drive.len() == 2 && drive.ends_with(':'))
        .unwrap_or_else(|| "C:".to_string());
    let system_root = environment_folder("SystemRoot")
        .unwrap_or_else(|| PathBuf::from(format!("{system_drive}\\Windows")));
    let drive_root = PathBuf::from(format!("{system_drive}\\"));
    let local = environment_folder("LOCALAPPDATA");
    let program_data = environment_folder("ProgramData")
        .unwrap_or_else(|| PathBuf::from(format!("{system_drive}\\ProgramData")));

    let mut rows: Vec<Row> = Vec::new();

    for volume in volumes
        .iter()
        .filter(|volume| volume.kind == DriveKind::Fixed)
    {
        let root = format!("{}:\\", char::from(volume.letter));
        let mut row = Row::new("recycle_bin", "Recycle Bin", root.clone());
        match system::recycle_bin(&root) {
            Some((bytes, items)) => {
                row.present = Some(true);
                row.bytes = Some(bytes);
                row.files = Some(items);
                row.measured = Measurement::Complete;
            }
            None => row.measured = Measurement::Unknown,
        }
        row.clear_with = "Open the Recycle Bin, look at what is in it, and empty it; Storage Sense \
                          can empty items older than a number of days.";
        row.never_by_hand = false;
        row.note = "Yours, counted for the current user as Explorer counts it. Emptying it is \
                    permanent.";
        rows.push(row);
    }

    let mut row = folder_row(
        "windows_old",
        "Previous Windows installation",
        drive_root.join("Windows.old"),
        options,
        None,
    );
    row.clear_with = "Settings > System > Storage > Temporary files > Previous Windows \
                      installation(s).";
    row.note = "Needed to go back to the previous version of Windows. Windows removes it by \
                itself some days after an upgrade. Without administrator rights much of it \
                cannot be read, so its size is a lower bound.";
    rows.push(row);

    let mut row = file_row(
        "hibernation_file",
        "Hibernation file",
        drive_root.join("hiberfil.sys"),
    );
    row.clear_with = "powercfg /hibernate off in an administrator terminal removes it, and turns \
                      off hibernation and Fast Startup; powercfg /h /type reduced makes it smaller.";
    row.note = "Holds memory while the computer hibernates. Its size follows the installed memory.";
    rows.push(row);

    let mut row = file_row("page_file", "Page file", drive_root.join("pagefile.sys"));
    row.clear_with = "Windows manages it. Its size is set in System Properties > Advanced > \
                      Performance > Virtual memory.";
    row.note = "Virtual memory. Removing or shrinking it can make programs fail when memory runs \
                short.";
    rows.push(row);

    let mut row = file_row("swap_file", "Swap file", drive_root.join("swapfile.sys"));
    row.clear_with = "Windows manages it together with the page file.";
    row.note = "Used by Store apps; usually small.";
    rows.push(row);

    let mut row = folder_row(
        "update_cache",
        "Windows Update downloads",
        system_root.join("SoftwareDistribution").join("Download"),
        options,
        None,
    );
    row.clear_with = "Settings > System > Storage > Temporary files > Windows Update Cleanup, or \
                      Disk Cleanup > Clean up system files.";
    row.note = "Downloaded updates. Windows deletes them once installed, but not always.";
    rows.push(row);

    let mut row = folder_row(
        "delivery_optimization",
        "Delivery Optimization cache",
        system_root
            .join("ServiceProfiles")
            .join("NetworkService")
            .join("AppData")
            .join("Local")
            .join("Microsoft")
            .join("Windows")
            .join("DeliveryOptimization")
            .join("Cache"),
        options,
        None,
    );
    row.clear_with = "Settings > System > Storage > Temporary files > Delivery Optimization Files.";
    row.note = "Update pieces shared with other computers. Usually unreadable without \
                administrator rights.";
    rows.push(row);

    let mut row = file_row(
        "memory_dump",
        "Full memory dump",
        system_root.join("MEMORY.DMP"),
    );
    row.clear_with = "Settings > System > Storage > Temporary files > System error memory dump \
                      files, once nobody needs it to diagnose a crash.";
    row.note = "Written when Windows stopped with an error.";
    rows.push(row);

    let mut row = folder_row(
        "minidumps",
        "Small memory dumps",
        system_root.join("Minidump"),
        options,
        None,
    );
    row.clear_with = "Settings > System > Storage > Temporary files > System error minidump files.";
    row.note = "One small file per system crash.";
    rows.push(row);

    if let Some(local) = &local {
        let mut row = folder_row(
            "crash_dumps",
            "Program crash dumps",
            local.join("CrashDumps"),
            options,
            None,
        );
        row.clear_with = "Delete them in Explorer once nobody needs them to diagnose a crash; \
                          they are yours.";
        row.never_by_hand = false;
        row.note = "Written when a program crashed. Some can be large.";
        rows.push(row);
    }

    let mut row = folder_row(
        "error_reports",
        "Windows error reports",
        program_data.join("Microsoft").join("Windows").join("WER"),
        options,
        None,
    );
    row.clear_with = "Settings > System > Storage > Temporary files > Windows error reports and \
                      feedback diagnostics.";
    row.note = "Reports kept for, or sent to, Microsoft.";
    rows.push(row);

    if let Some(temp) = environment_folder("TEMP") {
        let mut row = folder_row(
            "user_temp",
            "Your temporary files",
            temp,
            options,
            Some(OLD_TEMP_DAYS),
        );
        row.clear_with = "Settings > System > Storage > Temporary files > Temporary files, or \
                          Storage Sense. Running programs may still use the newest ones.";
        row.note = "old_bytes counts files not written for a week.";
        rows.push(row);
    }

    let mut row = folder_row(
        "windows_temp",
        "Windows temporary files",
        system_root.join("Temp"),
        options,
        Some(OLD_TEMP_DAYS),
    );
    row.clear_with = "Disk Cleanup > Clean up system files > Temporary files.";
    row.note = "Mostly unreadable without administrator rights.";
    rows.push(row);

    if let Some(local) = &local {
        let mut row = folder_row(
            "thumbnail_cache",
            "Thumbnail and icon cache",
            local.join("Microsoft").join("Windows").join("Explorer"),
            options,
            None,
        );
        row.clear_with = "Disk Cleanup > Thumbnails. Explorer makes them again when needed.";
        row.note = "Pictures of files that Explorer shows.";
        rows.push(row);
    }

    let mut row = folder_row(
        "installer_cache",
        "Windows Installer cache",
        system_root.join("Installer"),
        options,
        None,
    );
    row.clear_with = "Nothing. Uninstall programs you no longer use instead.";
    row.note = "Copies of installers that Windows needs to repair, update and uninstall \
                programs. Removing files from it by hand breaks those programs.";
    rows.push(row);

    let mut row = Row::new(
        "component_store",
        "Component store (WinSxS)",
        system_root.join("WinSxS").to_string_lossy().into_owned(),
    );
    row.present = Some(system_root.join("WinSxS").is_dir());
    row.measured = Measurement::NotMeasured;
    row.clear_with = "Dism /Online /Cleanup-Image /AnalyzeComponentStore in an administrator \
                      terminal shows its real size and whether a cleanup is recommended; \
                      Dism /Online /Cleanup-Image /StartComponentCleanup does it.";
    row.note = "Most of its files are also part of Windows itself (hard links), so adding up its \
                files would show far more than it really takes.";
    rows.push(row);

    let mut row = Row::new(
        "restore_points",
        "System Restore points (shadow copies)",
        format!("{system_drive}\\System Volume Information"),
    );
    row.measured = Measurement::NotMeasured;
    row.clear_with = "vssadmin list shadowstorage in an administrator terminal shows what they use \
                      and may use; System Properties > System Protection > Configure sets the \
                      limit or deletes them.";
    row.note = "Not visible without administrator rights.";
    rows.push(row);

    let storage_sense = system::user_registry_value(
        r"Software\Microsoft\Windows\CurrentVersion\StorageSense\Parameters\StoragePolicy",
        "01",
    );
    let storage_sense = match storage_sense {
        Some(RegistryValue::Number(value)) => Some(value == 1),
        _ => None,
    };

    write(&rows, storage_sense, &system_drive, options.as_of_unix)
}

fn write(rows: &[Row], storage_sense: Option<bool>, system_drive: &str, as_of_unix: u64) -> String {
    let complete = rows.iter().all(|row| {
        matches!(
            row.measured,
            Measurement::Complete | Measurement::NotMeasured
        )
    });
    let measured: u64 = rows.iter().filter_map(|row| row.bytes).sum();
    let yours: u64 = rows
        .iter()
        .filter(|row| !row.never_by_hand)
        .filter_map(|row| row.bytes)
        .sum();

    let mut out = String::with_capacity(8 * 1024);
    out.push_str("{\"schema\":1,\"command\":\"windows\",\"status\":");
    json::push_string(&mut out, if complete { "complete" } else { "partial" });
    let _ = write!(out, ",\"as_of_unix\":{as_of_unix},\"system_drive\":");
    json::push_string(&mut out, &format!("{system_drive}\\"));
    out.push_str(",\n\"items\":[");
    for (index, row) in rows.iter().enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str("{\"id\":");
        json::push_string(&mut out, row.id);
        out.push_str(",\"name\":");
        json::push_string(&mut out, row.name);
        out.push_str(",\"path\":");
        json::push_string(&mut out, &row.path);
        out.push_str(",\"present\":");
        out.push_str(match row.present {
            Some(true) => "true",
            Some(false) => "false",
            None => "null",
        });
        let number =
            |value: Option<u64>| value.map_or("null".to_string(), |value| value.to_string());
        let _ = write!(out, ",\"bytes\":{},\"bytes_text\":", number(row.bytes));
        match row.bytes {
            Some(bytes) => json::push_string(&mut out, &size_text(bytes)),
            None => out.push_str("null"),
        }
        let _ = write!(out, ",\"files\":{}", number(row.files));
        if row.old_bytes.is_some() || matches!(row.id, "user_temp" | "windows_temp") {
            let _ = write!(
                out,
                ",\"old_bytes\":{},\"old_text\":",
                number(row.old_bytes)
            );
            match row.old_bytes {
                Some(bytes) => json::push_string(&mut out, &size_text(bytes)),
                None => out.push_str("null"),
            }
        }
        out.push_str(",\"measured\":");
        json::push_string(&mut out, row.measured.as_str());
        let _ = write!(out, ",\"never_by_hand\":{}", row.never_by_hand);
        out.push_str(",\"clear_with\":");
        json::push_string(&mut out, row.clear_with);
        out.push_str(",\"note\":");
        json::push_string(&mut out, row.note);
        out.push('}');
    }
    out.push_str("\n],\n\"storage_sense\":{\"enabled\":");
    out.push_str(match storage_sense {
        Some(true) => "true",
        Some(false) => "false",
        None => "null",
    });
    out.push_str(",\"settings\":\"Settings > System > Storage > Storage Sense\"}");
    let _ = write!(
        out,
        ",\n\"totals\":{{\"measured_bytes\":{measured},\"measured_text\":"
    );
    json::push_string(&mut out, &size_text(measured));
    let _ = write!(out, ",\"yours_bytes\":{yours},\"yours_text\":");
    json::push_string(&mut out, &size_text(yours));
    out.push_str("},\n\"note\":");
    json::push_string(
        &mut out,
        "Everything here except the Recycle Bin and program crash dumps belongs to Windows: clear \
         it with the tool in clear_with, never by deleting its files. Sizes marked partial are \
         lower bounds, and unknown or not_measured ones need administrator rights or Windows' \
         own tools. totals.yours_bytes counts only the Recycle Bin and crash dumps. Nothing was \
         changed.",
    );
    out.push_str("}\n");
    out
}

/// What a path is among the things Windows keeps: its id, the tool that
/// clears it, and whether it may ever be cleared by hand.
pub struct Identity {
    pub id: &'static str,
    pub name: &'static str,
    pub clear_with: &'static str,
    pub never_by_hand: bool,
}

pub fn identify(path: &Path) -> Option<Identity> {
    let system_drive = std::env::var("SystemDrive")
        .ok()
        .filter(|drive| drive.len() == 2 && drive.ends_with(':'))
        .unwrap_or_else(|| "C:".to_string());
    let system_root = environment_folder("SystemRoot")
        .unwrap_or_else(|| PathBuf::from(format!("{system_drive}\\Windows")));
    let drive_root = PathBuf::from(format!("{system_drive}\\"));
    let mut places: Vec<(PathBuf, Identity)> = vec![
        (
            drive_root.join("Windows.old"),
            Identity {
                id: "windows_old",
                name: "Previous Windows installation",
                clear_with: "Settings > System > Storage > Temporary files > Previous Windows installation(s)",
                never_by_hand: true,
            },
        ),
        (
            drive_root.join("hiberfil.sys"),
            Identity {
                id: "hibernation_file",
                name: "Hibernation file",
                clear_with: "powercfg /hibernate off in an administrator terminal",
                never_by_hand: true,
            },
        ),
        (
            drive_root.join("pagefile.sys"),
            Identity {
                id: "page_file",
                name: "Page file",
                clear_with: "Windows manages it (Virtual memory settings)",
                never_by_hand: true,
            },
        ),
        (
            drive_root.join("swapfile.sys"),
            Identity {
                id: "swap_file",
                name: "Swap file",
                clear_with: "Windows manages it",
                never_by_hand: true,
            },
        ),
        (
            system_root.join("SoftwareDistribution").join("Download"),
            Identity {
                id: "update_cache",
                name: "Windows Update downloads",
                clear_with: "Settings > System > Storage > Temporary files > Windows Update Cleanup",
                never_by_hand: true,
            },
        ),
        (
            system_root.join("Installer"),
            Identity {
                id: "installer_cache",
                name: "Windows Installer cache",
                clear_with: "nothing: uninstall programs instead",
                never_by_hand: true,
            },
        ),
        (
            system_root.join("WinSxS"),
            Identity {
                id: "component_store",
                name: "Component store (WinSxS)",
                clear_with: "Dism /Online /Cleanup-Image /StartComponentCleanup (administrator)",
                never_by_hand: true,
            },
        ),
        (
            system_root.join("Minidump"),
            Identity {
                id: "minidumps",
                name: "Small memory dumps",
                clear_with: "Settings > System > Storage > Temporary files",
                never_by_hand: true,
            },
        ),
        (
            system_root.join("MEMORY.DMP"),
            Identity {
                id: "memory_dump",
                name: "Full memory dump",
                clear_with: "Settings > System > Storage > Temporary files",
                never_by_hand: true,
            },
        ),
        (
            system_root.join("Temp"),
            Identity {
                id: "windows_temp",
                name: "Windows temporary files",
                clear_with: "Disk Cleanup > Clean up system files",
                never_by_hand: true,
            },
        ),
    ];
    if let Some(temp) = environment_folder("TEMP") {
        places.push((
            temp,
            Identity {
                id: "user_temp",
                name: "Temporary files",
                clear_with: "Settings > System > Storage > Temporary files, or Storage Sense",
                never_by_hand: true,
            },
        ));
    }
    if let Some(local) = environment_folder("LOCALAPPDATA") {
        places.push((
            local.join("CrashDumps"),
            Identity {
                id: "crash_dumps",
                name: "Program crash dumps",
                clear_with: "delete them in Explorer once nobody needs them",
                never_by_hand: false,
            },
        ));
    }
    if path
        .components()
        .nth(1)
        .is_some_and(|second| second.as_os_str().eq_ignore_ascii_case("$Recycle.Bin"))
    {
        return Some(Identity {
            id: "recycle_bin",
            name: "Recycle Bin",
            clear_with: "Explorer: restore or empty the Recycle Bin",
            never_by_hand: false,
        });
    }
    places
        .into_iter()
        .find(|(place, _)| crate::scope::within(path, place))
        .map(|(_, identity)| identity)
}
