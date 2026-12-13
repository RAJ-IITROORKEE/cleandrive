//! Classifies a directory entry from the attributes Windows already returned
//! with the directory listing. Nothing is opened or read to decide.

use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;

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
