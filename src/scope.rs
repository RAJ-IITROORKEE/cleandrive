//! Containment: decides whether a folder may be scanned at all.
//!
//! Only a real folder on a local, lettered drive is accepted. The folder and
//! every folder above it must not be a link, and it must not lie inside a
//! location that belongs to Windows or to installed software. These checks
//! run once, before the walk; the walk itself then refuses every link and
//! protected folder it meets.

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{self, Component, Path, PathBuf, Prefix};

use crate::entry::{self, EntryKind};
use crate::{rules, volume};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    /// Network share, device namespace, `\\?\` form, drive-relative `C:name`,
    /// or a name with an alternate data stream.
    UnsupportedForm,
    /// The drive letter is a network or optical drive, or is not in use.
    NotLocalDrive,
    /// The folder is, or lies inside, a Windows or installed-software location.
    Protected,
    NotFound,
    NotADirectory,
    /// The folder, or a folder above it, is a link or junction.
    Link,
    /// The folder, or a folder above it, is not stored on this disk.
    NotLocal,
    Unreadable,
    /// The path cannot be written exactly in a JSON report.
    NotUnicode,
}

impl Refusal {
    pub fn reason(self) -> &'static str {
        match self {
            Refusal::Empty => "the folder name is empty",
            Refusal::UnsupportedForm => {
                "only a folder on a lettered local drive is accepted \
                 (no network, device or drive-relative paths)"
            }
            Refusal::NotLocalDrive => {
                "the drive is a network or optical drive, or the letter is not in use"
            }
            Refusal::Protected => {
                "the folder belongs to Windows, to installed software or to a tool \
                 (Windows, Program Files, ProgramData, AppData, or a dot-folder \
                 in a user profile such as .vscode)"
            }
            Refusal::NotFound => "the folder does not exist",
            Refusal::NotADirectory => "the path is not a folder",
            Refusal::Link => "the folder or a folder above it is a link or junction",
            Refusal::NotLocal => "the folder or a folder above it is not stored on this disk",
            Refusal::Unreadable => "the folder or a folder above it could not be inspected",
            Refusal::NotUnicode => "the folder path is not valid Unicode",
        }
    }
}

/// Turns the user's folder argument into an absolute path that is safe to
/// start a walk from, or says why it is refused.
pub fn resolve_root(input: &OsStr) -> Result<PathBuf, Refusal> {
    resolve(input, false)
}

/// Like `resolve_root` for a location that CleanDrive itself knows, such as
/// a cache folder inside `AppData`. Such a folder is only measured, so it
/// may lie inside a protected location. Every other check still applies.
pub fn resolve_known_location(location: &Path) -> Result<PathBuf, Refusal> {
    resolve(location.as_os_str(), true)
}

fn resolve(input: &OsStr, may_be_protected: bool) -> Result<PathBuf, Refusal> {
    if input.is_empty() {
        return Err(Refusal::Empty);
    }
    let given = Path::new(input);
    if has_prefix(given) && drive_letter(given).is_none() {
        return Err(Refusal::UnsupportedForm);
    }
    if names_a_stream(given) {
        return Err(Refusal::UnsupportedForm);
    }

    // `absolute` only rewrites the text; it does not touch the disk or
    // follow links. Collecting the components drops a trailing separator.
    let absolute: PathBuf = path::absolute(given)
        .map_err(|_| Refusal::UnsupportedForm)?
        .components()
        .collect();
    let letter = drive_letter(&absolute).ok_or(Refusal::UnsupportedForm)?;
    if absolute.to_str().is_none() {
        return Err(Refusal::NotUnicode);
    }
    if !may_be_protected && rules::is_protected_path(&absolute) {
        return Err(Refusal::Protected);
    }
    if !volume::drive_kind(letter).is_some_and(volume::DriveKind::is_local) {
        return Err(Refusal::NotLocalDrive);
    }

    for (level, folder) in absolute.ancestors().enumerate() {
        let is_drive_root = folder.parent().is_none();
        match inspect(folder)? {
            EntryKind::Directory => {}
            // A drive's own root folder is marked hidden and system.
            EntryKind::OsDirectory if is_drive_root => {}
            EntryKind::OsDirectory => return Err(Refusal::Protected),
            EntryKind::Link => return Err(Refusal::Link),
            EntryKind::NotLocal => return Err(Refusal::NotLocal),
            EntryKind::File if level == 0 => return Err(Refusal::NotADirectory),
            EntryKind::File => return Err(Refusal::Unreadable),
        }
    }
    Ok(absolute)
}

/// Whether a folder above `root` holds a `.git`, `.svn` or `.hg` entry, which
/// puts `root` inside a version-controlled project. `root` itself is not
/// checked here; the walk sees its entries when it lists it.
pub fn is_inside_repository(root: &Path) -> bool {
    root.ancestors().skip(1).any(|folder| {
        [".git", ".svn", ".hg"]
            .iter()
            .any(|name| fs::symlink_metadata(folder.join(name)).is_ok())
    })
}

/// Reads the attributes of the path itself, never of a link's destination.
fn inspect(path: &Path) -> Result<EntryKind, Refusal> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(entry::classify(&metadata)),
        Err(error) if error.kind() == ErrorKind::NotFound => Err(Refusal::NotFound),
        Err(_) => Err(Refusal::Unreadable),
    }
}

fn has_prefix(path: &Path) -> bool {
    matches!(path.components().next(), Some(Component::Prefix(_)))
}

/// The upper-case drive letter of a path that starts at a drive root, such
/// as `C:\...`. `None` for every other form.
fn drive_letter(path: &Path) -> Option<u8> {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return None;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return None;
    };
    matches!(components.next(), Some(Component::RootDir)).then_some(letter.to_ascii_uppercase())
}

/// A colon inside a name selects an alternate data stream on NTFS.
fn names_a_stream(path: &Path) -> bool {
    path.components().any(|component| match component {
        Component::Normal(name) => name.as_encoded_bytes().contains(&b':'),
        _ => false,
    })
}

/// Whether `path` is `folder` or lies inside it, comparing as Windows does:
/// without regard to letter case, whole names only.
pub fn within(path: &Path, folder: &Path) -> bool {
    let path = path.to_string_lossy().to_lowercase();
    let folder = folder.to_string_lossy().to_lowercase();
    let folder = folder.trim_end_matches('\\');
    path == folder || (path.starts_with(folder) && path[folder.len()..].starts_with('\\'))
}
