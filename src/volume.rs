//! Facts from Windows that the Rust standard library does not expose on a
//! stable API: which drive letters exist, what kind of drive each one is,
//! how much space it has, and which file on disk an open handle refers to.
//!
//! This is the only module that calls the operating system directly. It
//! holds no policy. Every call passes either a fixed, NUL-terminated root
//! such as `C:\` or a handle borrowed from an open `File`, and reads back
//! plain integers or fixed-size buffers that live on this module's own stack.
//!
//! References:
//! - <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getfileinformationbyhandle>
//! - <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getlogicaldrives>
//! - <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdrivetypew>
//! - <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdiskfreespaceexw>
//! - <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getvolumeinformationw>

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetDiskFreeSpaceExW(
        directory: *const u16,
        available_to_caller: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    fn GetVolumeInformationW(
        root: *const u16,
        label: *mut u16,
        label_length: u32,
        serial_number: *mut u32,
        maximum_component_length: *mut u32,
        flags: *mut u32,
        file_system: *mut u16,
        file_system_length: u32,
    ) -> i32;
    fn GetFileInformationByHandle(file: *mut c_void, information: *mut [u32; 13]) -> i32;
}

// `BY_HANDLE_FILE_INFORMATION` is thirteen 32-bit fields with no padding:
// attributes, three file times of two fields each, then the fields below.
const VOLUME_SERIAL_NUMBER: usize = 7;
const FILE_INDEX_HIGH: usize = 11;
const FILE_INDEX_LOW: usize = 12;

// Return values of `GetDriveTypeW`.
const DRIVE_NO_ROOT_DIR: u32 = 1;
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

// Access right and flags of `CreateFileW`: read attributes only, allow a
// folder to be opened, and open a link itself instead of its destination.
// <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew>
const FILE_READ_ATTRIBUTES: u32 = 0x0080;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// `MAX_PATH + 1`, the buffer length the documentation asks for.
const NAME_BUFFER: usize = 261;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
    RamDisk,
    Unknown,
}

impl DriveKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DriveKind::Fixed => "fixed",
            DriveKind::Removable => "removable",
            DriveKind::Network => "network",
            DriveKind::Optical => "optical",
            DriveKind::RamDisk => "ramdisk",
            DriveKind::Unknown => "unknown",
        }
    }

    /// Whether the drive's content is stored on this machine.
    pub fn is_local(self) -> bool {
        matches!(
            self,
            DriveKind::Fixed | DriveKind::Removable | DriveKind::RamDisk
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Space {
    pub total_bytes: u64,
    /// Free bytes on the volume.
    pub free_bytes: u64,
    /// Free bytes this user may use; smaller than `free_bytes` under a quota.
    pub available_bytes: u64,
}

#[derive(Debug)]
pub struct Volume {
    /// Upper-case ASCII drive letter.
    pub letter: u8,
    pub kind: DriveKind,
    /// `None` when the volume was not asked or did not answer.
    pub space: Option<Space>,
    pub label: Option<String>,
    pub file_system: Option<String>,
}

/// Every drive letter that exists, with space and names for fixed drives.
///
/// Only fixed drives are asked for details. A network drive can stall for a
/// long time and an empty card reader has nothing to report.
pub fn list() -> Vec<Volume> {
    // SAFETY: takes no arguments and returns a bit mask by value.
    let mask = unsafe { GetLogicalDrives() };

    (0..26_u8)
        .filter(|index| mask & (1 << index) != 0)
        .filter_map(|index| {
            let letter = b'A' + index;
            let kind = drive_kind(letter)?;
            let (space, label, file_system) = if kind == DriveKind::Fixed {
                let (label, file_system) = names(letter);
                (space(letter), label, file_system)
            } else {
                (None, None, None)
            };
            Some(Volume {
                letter,
                kind,
                space,
                label,
                file_system,
            })
        })
        .collect()
}

/// The kind of drive behind a letter, or `None` if the letter is not in use.
pub fn drive_kind(letter: u8) -> Option<DriveKind> {
    let root = root_of(letter);
    // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    match kind {
        DRIVE_NO_ROOT_DIR => None,
        DRIVE_REMOVABLE => Some(DriveKind::Removable),
        DRIVE_FIXED => Some(DriveKind::Fixed),
        DRIVE_REMOTE => Some(DriveKind::Network),
        DRIVE_CDROM => Some(DriveKind::Optical),
        DRIVE_RAMDISK => Some(DriveKind::RamDisk),
        _ => Some(DriveKind::Unknown),
    }
}

fn space(letter: u8) -> Option<Space> {
    let root = root_of(letter);
    let mut available_bytes = 0_u64;
    let mut total_bytes = 0_u64;
    let mut free_bytes = 0_u64;
    // SAFETY: `root` is NUL-terminated and outlives the call. The three
    // out-pointers refer to distinct, writable `u64` locals, which is the
    // layout of the `ULARGE_INTEGER` the function writes.
    let succeeded = unsafe {
        GetDiskFreeSpaceExW(
            root.as_ptr(),
            &raw mut available_bytes,
            &raw mut total_bytes,
            &raw mut free_bytes,
        )
    };
    (succeeded != 0).then_some(Space {
        total_bytes,
        free_bytes,
        available_bytes,
    })
}

/// The volume label and file system name, each `None` when empty, unknown or
/// not valid UTF-16.
fn names(letter: u8) -> (Option<String>, Option<String>) {
    let root = root_of(letter);
    let mut label = [0_u16; NAME_BUFFER];
    let mut file_system = [0_u16; NAME_BUFFER];
    // SAFETY: `root` is NUL-terminated and outlives the call. Both buffers
    // are writable and their true lengths are passed, so the function cannot
    // write past them. The three optional out-parameters are documented to
    // accept NULL.
    let succeeded = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            NAME_BUFFER as u32,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            file_system.as_mut_ptr(),
            NAME_BUFFER as u32,
        )
    };
    if succeeded == 0 {
        return (None, None);
    }
    (text_of(&label), text_of(&file_system))
}

/// `C:\` as a NUL-terminated UTF-16 string.
fn root_of(letter: u8) -> [u16; 4] {
    [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0]
}

/// Decodes a NUL-terminated UTF-16 buffer. Empty or invalid text is `None`.
fn text_of(buffer: &[u16]) -> Option<String> {
    let length = buffer.iter().position(|unit| *unit == 0)?;
    if length == 0 {
        return None;
    }
    String::from_utf16(&buffer[..length]).ok()
}

/// Which file on disk a handle refers to. Two names with the same identity
/// are hard links to one file and share its storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileIdentity {
    pub volume_serial: u32,
    pub file_index: u64,
}

pub fn file_identity(file: &File) -> Option<FileIdentity> {
    let mut information = [0_u32; 13];
    // SAFETY: the handle is valid for the whole call because `file` is
    // borrowed, and `information` is a writable buffer of exactly the size
    // and layout of `BY_HANDLE_FILE_INFORMATION`.
    let succeeded =
        unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut information) };
    (succeeded != 0).then(|| FileIdentity {
        volume_serial: information[VOLUME_SERIAL_NUMBER],
        file_index: (u64::from(information[FILE_INDEX_HIGH]) << 32)
            | u64::from(information[FILE_INDEX_LOW]),
    })
}

/// Which folder or file on disk a path refers to right now. The path is
/// opened only to read its attributes, and a link is identified itself,
/// never its destination.
pub fn path_identity(path: &Path) -> Option<FileIdentity> {
    let opened = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    file_identity(&opened)
}
