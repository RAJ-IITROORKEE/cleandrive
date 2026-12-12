//! Containment: decides whether a folder may be scanned at all.
//!
//! Only a real folder on a lettered drive is accepted. The folder and every
//! folder above it must not be a link. These checks run once, before the
//! walk; the walk itself then refuses every link it meets.

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{self, Component, Path, PathBuf, Prefix};

use crate::entry::{self, EntryKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    /// Network share, device namespace, `\\?\` form, drive-relative `C:name`,
    /// or a name with an alternate data stream.
    UnsupportedForm,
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
    if input.is_empty() {
        return Err(Refusal::Empty);
    }
    let given = Path::new(input);
    if has_prefix(given) && !starts_at_drive_root(given) {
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
    if !starts_at_drive_root(&absolute) {
        return Err(Refusal::UnsupportedForm);
    }
    if absolute.to_str().is_none() {
        return Err(Refusal::NotUnicode);
    }

    match inspect(&absolute)? {
        EntryKind::Directory => {}
        EntryKind::File => return Err(Refusal::NotADirectory),
        EntryKind::Link => return Err(Refusal::Link),
        EntryKind::NotLocal => return Err(Refusal::NotLocal),
    }
    for ancestor in absolute.ancestors().skip(1) {
        match inspect(ancestor)? {
            EntryKind::Directory => {}
            EntryKind::Link => return Err(Refusal::Link),
            EntryKind::NotLocal => return Err(Refusal::NotLocal),
            EntryKind::File => return Err(Refusal::NotADirectory),
        }
    }
    Ok(absolute)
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

/// True for `C:\...`: a drive letter followed by the root separator.
fn starts_at_drive_root(path: &Path) -> bool {
    let mut components = path.components();
    let on_lettered_drive = matches!(
        components.next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
    );
    on_lettered_drive && matches!(components.next(), Some(Component::RootDir))
}

/// A colon inside a name selects an alternate data stream on NTFS.
fn names_a_stream(path: &Path) -> bool {
    path.components().any(|component| match component {
        Component::Normal(name) => name.as_encoded_bytes().contains(&b':'),
        _ => false,
    })
}
