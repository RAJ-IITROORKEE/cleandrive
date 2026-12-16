//! Classifies a directory entry from the attributes Windows already returned
//! with the directory listing. Nothing is opened or read to decide; only a
//! file that is a reparse point has its tag looked up in its folder.

use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;

// File attribute constants:
// https://learn.microsoft.com/en-us/windows/win32/fileio/file-attribute-constants
const HIDDEN: u32 = 0x0000_0002;
const SYSTEM: u32 = 0x0000_0004;
const DIRECTORY: u32 = 0x0000_0010;
const REPARSE_POINT: u32 = 0x0000_0400;
const OFFLINE: u32 = 0x0000_1000;
const RECALL_ON_OPEN: u32 = 0x0004_0000;
const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

/// Data that is not held on the local disk, such as a cloud placeholder.
const NOT_LOCAL: u32 = OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS;

/// Reparse tags of files whose data stays on this disk: Windows' own file
/// compression (WOF, used by `compact /exe` and CompactOS) and Data
/// Deduplication.
const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;
const IO_REPARSE_TAG_DEDUP: u32 = 0x8000_0013;

/// Windows marks the folders it owns, such as the Recycle Bin and System
/// Volume Information, as both hidden and system.
const OS_OWNED: u32 = HIDDEN | SYSTEM;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// An ordinary file stored on this disk.
    File,
    /// An ordinary folder stored on this disk.
    Directory,
    /// A folder marked hidden and system. It belongs to Windows and is never
    /// entered. A drive's own root folder also carries these attributes.
    OsDirectory,
    /// Any reparse point: symbolic link, junction, mount point or other tag.
    /// Never followed, whatever it points to.
    Link,
    /// A file or folder whose content would have to be fetched to be read.
    /// Never entered and never counted as local disk use.
    NotLocal,
}

/// Whether Windows marks the entry as its own: hidden and system together.
/// For a file this is how `pagefile.sys` and `hiberfil.sys` are marked.
pub fn is_os_owned(metadata: &Metadata) -> bool {
    metadata.file_attributes() & OS_OWNED == OS_OWNED
}

pub fn classify(metadata: &Metadata) -> EntryKind {
    let attributes = metadata.file_attributes();
    if attributes & REPARSE_POINT != 0 {
        EntryKind::Link
    } else if attributes & NOT_LOCAL != 0 {
        EntryKind::NotLocal
    } else if attributes & DIRECTORY == 0 {
        EntryKind::File
    } else if attributes & OS_OWNED == OS_OWNED {
        EntryKind::OsDirectory
    } else {
        EntryKind::Directory
    }
}

/// Like `classify`, but a file that is a reparse point only because Windows
/// compressed or deduplicated it counts as an ordinary file: its data is on
/// this disk and reading it needs nothing fetched. Folder listings usually
/// hide those reparse points; this covers the cases where one shows. `path`
/// is asked for only for a file reparse point.
pub fn classify_with(metadata: &Metadata, path: impl FnOnce() -> PathBuf) -> EntryKind {
    let kind = classify(metadata);
    let attributes = metadata.file_attributes();
    if kind != EntryKind::Link || attributes & DIRECTORY != 0 || attributes & NOT_LOCAL != 0 {
        return kind;
    }
    match crate::system::reparse_tag(&path()) {
        Some(IO_REPARSE_TAG_WOF | IO_REPARSE_TAG_DEDUP) => EntryKind::File,
        _ => kind,
    }
}
