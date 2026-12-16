//! Windows facts that removal needs and the standard library does not
//! give: who the current user is, and which programs have a file open.
//!
//! Like `volume`, this module holds no policy, and it is one of the two
//! modules allowed to call the operating system directly. Every buffer is
//! owned here, sized by the documented structure, and freed before return.
//!
//! References:
//! - <https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-gettokeninformation>
//! - <https://learn.microsoft.com/en-us/windows/win32/api/sddl/nf-sddl-convertsidtostringsidw>
//! - <https://learn.microsoft.com/en-us/windows/win32/rstmgr/using-restart-manager-to-detect-files-in-use>

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::Path;
use std::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    fn GetTokenInformation(
        token: *mut c_void,
        class: u32,
        information: *mut c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: *mut c_void, text: *mut *mut u16) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegOpenKeyExW(
        key: isize,
        sub_key: *const u16,
        options: u32,
        access: u32,
        result: *mut isize,
    ) -> i32;
    fn RegEnumKeyExW(
        key: isize,
        index: u32,
        name: *mut u16,
        name_length: *mut u32,
        reserved: *mut u32,
        class: *mut u16,
        class_length: *mut u32,
        written: *mut u64,
    ) -> i32;
    fn RegQueryValueExW(
        key: isize,
        value: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        length: *mut u32,
    ) -> i32;
    fn RegCloseKey(key: isize) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCompressedFileSizeW(path: *const u16, high: *mut u32) -> u32;
    fn GetLastError() -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHQueryRecycleBinW(root: *const u16, info: *mut RecycleBinInfo) -> i32;
}

#[link(name = "rstrtmgr")]
unsafe extern "system" {
    fn RmStartSession(session: *mut u32, flags: u32, key: *mut u16) -> u32;
    fn RmRegisterResources(
        session: u32,
        file_count: u32,
        files: *const *const u16,
        application_count: u32,
        applications: *const c_void,
        service_count: u32,
        services: *const *const u16,
    ) -> u32;
    fn RmGetList(
        session: u32,
        needed: *mut u32,
        count: *mut u32,
        information: *mut ProcessInfo,
        reboot_reasons: *mut u32,
    ) -> u32;
    fn RmEndSession(session: u32) -> u32;
}

const TOKEN_QUERY: u32 = 0x0008;
/// `HKEY_CURRENT_USER`, as the predefined handle value.
const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
const KEY_READ: u32 = 0x0002_0019;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_DWORD: u32 = 4;
const INVALID_FILE_SIZE: u32 = u32::MAX;
const TOKEN_USER: u32 = 1;
const ERROR_SUCCESS: u32 = 0;
const ERROR_MORE_DATA: u32 = 234;
/// `CCH_RM_SESSION_KEY + 1`.
const SESSION_KEY_LENGTH: usize = 33;
/// Paths registered with the Restart Manager per call.
const REGISTER_CHUNK: usize = 1000;

/// `RM_PROCESS_INFO`: a 12-byte `RM_UNIQUE_PROCESS`, two fixed-length
/// names, and four 32-bit fields. 668 bytes, 4-byte aligned.
#[repr(C)]
#[derive(Clone, Copy)]
struct ProcessInfo {
    process_id: u32,
    start_time: [u32; 2],
    application_name: [u16; 256],
    service_name: [u16; 64],
    application_type: u32,
    application_status: u32,
    session_id: u32,
    restartable: i32,
}

/// `SHQUERYRBINFO`: a 32-bit size field, then two 64-bit counts. 24 bytes
/// with the padding the 64-bit layout puts after the first field.
#[repr(C)]
struct RecycleBinInfo {
    size_of_struct: u32,
    bytes: i64,
    items: i64,
}

/// A program that has one of the files open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub process_id: u32,
    pub name: String,
}

/// The security identifier of the user running this program, as text such
/// as `S-1-5-21-...`. `None` when Windows does not say.
pub fn current_user_sid() -> Option<String> {
    let mut token = ptr::null_mut();
    // SAFETY: the pseudo handle of the current process needs no closing;
    // `token` receives a handle that is closed below on every path.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
        return None;
    }
    // TOKEN_USER is a SID pointer and attributes followed by the SID itself;
    // 256 bytes hold the largest possible SID with room to spare. u64 gives
    // the pointer alignment.
    let mut buffer = [0_u64; 32];
    let mut returned = 0_u32;
    // SAFETY: the buffer is writable for the length passed.
    let read = unsafe {
        GetTokenInformation(
            token,
            TOKEN_USER,
            buffer.as_mut_ptr().cast(),
            u32::try_from(size_of_val(&buffer)).unwrap_or(0),
            &raw mut returned,
        )
    };
    // SAFETY: `token` is the handle opened above.
    unsafe { CloseHandle(token) };
    if read == 0 {
        return None;
    }
    // SAFETY: the first member of TOKEN_USER is the pointer to the SID,
    // which lies inside `buffer`; the buffer is aligned for a pointer.
    let sid = unsafe { *buffer.as_ptr().cast::<*mut c_void>() };
    let mut text: *mut u16 = ptr::null_mut();
    // SAFETY: `sid` points into `buffer`, which is alive; Windows allocates
    // `text`, which is freed with LocalFree below.
    if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 || text.is_null() {
        return None;
    }
    let mut length = 0;
    // SAFETY: `text` is a NUL-terminated string from Windows.
    while unsafe { *text.add(length) } != 0 {
        length += 1;
    }
    // SAFETY: `length` units were just read from it.
    let units = unsafe { std::slice::from_raw_parts(text, length) };
    let sid = String::from_utf16(units).ok();
    // SAFETY: allocated by ConvertSidToStringSidW.
    unsafe { LocalFree(text.cast()) };
    sid
}

/// The programs that have any of these files open, as the Restart Manager
/// sees them. `Err` when the check could not be made.
pub fn programs_using(files: &[&Path]) -> Result<Vec<Holder>, ()> {
    let mut session = 0_u32;
    let mut key = [0_u16; SESSION_KEY_LENGTH];
    // SAFETY: both out-parameters are writable and of the documented size.
    if unsafe { RmStartSession(&raw mut session, 0, key.as_mut_ptr()) } != ERROR_SUCCESS {
        return Err(());
    }
    let result = registered_and_listed(session, files);
    // SAFETY: the session was started above.
    unsafe { RmEndSession(session) };
    result
}

fn registered_and_listed(session: u32, files: &[&Path]) -> Result<Vec<Holder>, ()> {
    for chunk in files.chunks(REGISTER_CHUNK) {
        let wide: Vec<Vec<u16>> = chunk
            .iter()
            .map(|path| {
                path.as_os_str()
                    .to_str()
                    .unwrap_or_default()
                    .encode_utf16()
                    .chain([0])
                    .collect()
            })
            .collect();
        let pointers: Vec<*const u16> = wide.iter().map(|name| name.as_ptr()).collect();
        // SAFETY: every pointer refers to a NUL-terminated string in `wide`,
        // which outlives the call.
        let registered = unsafe {
            RmRegisterResources(
                session,
                u32::try_from(pointers.len()).map_err(|_| ())?,
                pointers.as_ptr(),
                0,
                ptr::null(),
                0,
                ptr::null(),
            )
        };
        if registered != ERROR_SUCCESS {
            return Err(());
        }
    }

    let mut capacity = 8_usize;
    for _ in 0..4 {
        let empty = ProcessInfo {
            process_id: 0,
            start_time: [0; 2],
            application_name: [0; 256],
            service_name: [0; 64],
            application_type: 0,
            application_status: 0,
            session_id: 0,
            restartable: 0,
        };
        let mut found = vec![empty; capacity];
        let mut needed = 0_u32;
        let mut count = u32::try_from(capacity).map_err(|_| ())?;
        let mut reasons = 0_u32;
        // SAFETY: `found` has room for `count` entries.
        let listed = unsafe {
            RmGetList(
                session,
                &raw mut needed,
                &raw mut count,
                found.as_mut_ptr(),
                &raw mut reasons,
            )
        };
        match listed {
            ERROR_SUCCESS => {
                let used = usize::try_from(count).map_err(|_| ())?.min(found.len());
                let mut holders: Vec<Holder> = found[..used]
                    .iter()
                    .map(|info| {
                        let length = info
                            .application_name
                            .iter()
                            .position(|unit| *unit == 0)
                            .unwrap_or(info.application_name.len());
                        Holder {
                            process_id: info.process_id,
                            name: String::from_utf16_lossy(&info.application_name[..length]),
                        }
                    })
                    .collect();
                holders.sort_by_key(|holder| holder.process_id);
                holders.dedup();
                return Ok(holders);
            }
            ERROR_MORE_DATA => {
                capacity = usize::try_from(needed).map_err(|_| ())?.saturating_add(4);
            }
            _ => return Err(()),
        }
    }
    Err(())
}

/// One value read from the registry.
#[derive(Debug, PartialEq, Eq)]
pub enum RegistryValue {
    Text(String),
    Number(u32),
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The names of the subkeys of a key under `HKEY_CURRENT_USER`, and the
/// values asked for in each. Missing keys give an empty list.
pub fn registry_subkeys(path: &str, values: &[&str]) -> Vec<(String, Vec<Option<RegistryValue>>)> {
    let mut key: isize = 0;
    let name = wide(path);
    // SAFETY: `name` is NUL-terminated; `key` receives a handle closed below.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, KEY_READ, &raw mut key) } != 0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    for index in 0..1024 {
        let mut buffer = [0_u16; 256];
        let mut length = 256_u32;
        // SAFETY: the buffer holds `length` units.
        let status = unsafe {
            RegEnumKeyExW(
                key,
                index,
                buffer.as_mut_ptr(),
                &raw mut length,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if status != 0 {
            break;
        }
        let sub = String::from_utf16_lossy(&buffer[..length as usize]);
        let mut sub_key: isize = 0;
        let sub_name = wide(&sub);
        // SAFETY: as above; the handle is closed below.
        if unsafe { RegOpenKeyExW(key, sub_name.as_ptr(), 0, KEY_READ, &raw mut sub_key) } != 0 {
            continue;
        }
        let read: Vec<Option<RegistryValue>> = values
            .iter()
            .map(|value| read_value(sub_key, value))
            .collect();
        // SAFETY: opened above.
        unsafe { RegCloseKey(sub_key) };
        found.push((sub, read));
    }
    // SAFETY: opened above.
    unsafe { RegCloseKey(key) };
    found
}

fn read_value(key: isize, value: &str) -> Option<RegistryValue> {
    let name = wide(value);
    let mut kind = 0_u32;
    let mut data = [0_u8; 2048];
    let mut length = data.len() as u32;
    // SAFETY: the buffer holds `length` bytes.
    let status = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            ptr::null_mut(),
            &raw mut kind,
            data.as_mut_ptr(),
            &raw mut length,
        )
    };
    if status != 0 {
        return None;
    }
    let bytes = &data[..(length as usize).min(data.len())];
    match kind {
        REG_SZ | REG_EXPAND_SZ => {
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .take_while(|unit| *unit != 0)
                .collect();
            Some(RegistryValue::Text(String::from_utf16_lossy(&units)))
        }
        REG_DWORD if bytes.len() >= 4 => Some(RegistryValue::Number(u32::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3],
        ]))),
        _ => None,
    }
}

/// The bytes a file really takes on disk, which is less than its length
/// when it is sparse or compressed.
pub fn allocated_size(path: &Path) -> Option<u64> {
    let name = wide(path.to_str()?);
    let mut high = 0_u32;
    // SAFETY: `name` is NUL-terminated and `high` is writable.
    let low = unsafe { GetCompressedFileSizeW(name.as_ptr(), &raw mut high) };
    // SAFETY: reads the error of the call just made.
    if low == INVALID_FILE_SIZE && unsafe { GetLastError() } != 0 {
        return None;
    }
    Some((u64::from(high) << 32) | u64::from(low))
}

/// The bytes and items in the Recycle Bin of a drive, for the current user,
/// as Explorer counts them. `root` is like `C:\`.
pub fn recycle_bin(root: &str) -> Option<(u64, u64)> {
    let name = wide(root);
    let mut info = RecycleBinInfo {
        size_of_struct: u32::try_from(std::mem::size_of::<RecycleBinInfo>()).ok()?,
        bytes: 0,
        items: 0,
    };
    // SAFETY: `name` is NUL-terminated and `info` is a writable
    // `SHQUERYRBINFO` whose size field is set.
    let status = unsafe { SHQueryRecycleBinW(name.as_ptr(), &raw mut info) };
    if status != 0 {
        return None;
    }
    Some((
        u64::try_from(info.bytes).ok()?,
        u64::try_from(info.items).ok()?,
    ))
}

/// One value of a key under `HKEY_CURRENT_USER`, or `None` when the key
/// or the value is missing or cannot be read.
pub fn user_registry_value(path: &str, value: &str) -> Option<RegistryValue> {
    let mut key: isize = 0;
    let name = wide(path);
    // SAFETY: `name` is NUL-terminated; `key` receives a handle closed below.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, KEY_READ, &raw mut key) } != 0 {
        return None;
    }
    let read = read_value(key, value);
    // SAFETY: opened above.
    unsafe { RegCloseKey(key) };
    read
}
