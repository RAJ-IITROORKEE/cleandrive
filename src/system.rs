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

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindFirstFileW(name: *const u16, data: *mut FindData) -> *mut c_void;
    fn FindClose(find: *mut c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn DeviceIoControl(
        device: *mut c_void,
        code: u32,
        input: *const c_void,
        input_size: u32,
        output: *mut c_void,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn FileTimeToLocalFileTime(utc: *const u64, local: *mut u64) -> i32;
    fn GetFileTime(file: *mut c_void, creation: *mut u64, access: *mut u64, write: *mut u64)
    -> i32;
    fn SetFileTime(
        file: *mut c_void,
        creation: *const u64,
        access: *const u64,
        write: *const u64,
    ) -> i32;
}

#[link(name = "cabinet")]
unsafe extern "system" {
    fn CreateCompressor(algorithm: u32, routines: *const c_void, handle: *mut isize) -> i32;
    fn Compress(
        handle: isize,
        data: *const u8,
        data_size: usize,
        buffer: *mut u8,
        buffer_size: usize,
        compressed_size: *mut usize,
    ) -> i32;
    fn CloseCompressor(handle: isize) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHQueryRecycleBinW(root: *const u16, info: *mut RecycleBinInfo) -> i32;
    fn SHFileOperationW(operation: *mut FileOperation) -> i32;
}

/// `SHFILEOPSTRUCTW`.
#[repr(C)]
struct FileOperation {
    window: *mut c_void,
    function: u32,
    from: *const u16,
    to: *const u16,
    flags: u16,
    aborted: i32,
    name_mappings: *mut c_void,
    progress_title: *const u16,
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

/// `WIN32_FIND_DATAW`. For a reparse point, `reserved0` holds its tag.
#[repr(C)]
struct FindData {
    attributes: u32,
    times: [u32; 6],
    size_high: u32,
    size_low: u32,
    reserved0: u32,
    reserved1: u32,
    name: [u16; 260],
    alternate_name: [u16; 14],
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

/// The reparse tag of a file or folder that is a reparse point, as its
/// folder listing reports it. `None` when it cannot be read.
pub fn reparse_tag(path: &Path) -> Option<u32> {
    let name = wide(path.to_str()?);
    // SAFETY: an all-zero `WIN32_FIND_DATAW` is a valid value to write into.
    let mut data: FindData = unsafe { std::mem::zeroed() };
    // SAFETY: `name` is NUL-terminated and `data` is writable; the search
    // handle is closed below.
    let find = unsafe { FindFirstFileW(name.as_ptr(), &raw mut data) };
    if find.is_null() || find as isize == -1 {
        return None;
    }
    // SAFETY: a valid search handle from the call above.
    unsafe { FindClose(find) };
    Some(data.reserved0)
}

/// An in-memory compressor of the Windows Compression API, used to estimate
/// how well data compresses without writing anything.
pub struct Compressor {
    handle: isize,
    buffer: Vec<u8>,
}

/// `COMPRESS_ALGORITHM_XPRESS_HUFF`: close to what Windows' file compression
/// achieves, and a little worse than its LZX, so estimates err low.
const COMPRESS_ALGORITHM_XPRESS_HUFF: u32 = 4;

impl Compressor {
    pub fn new() -> Option<Self> {
        let mut handle: isize = 0;
        // SAFETY: `handle` is writable; no custom allocation routines.
        let created = unsafe {
            CreateCompressor(COMPRESS_ALGORITHM_XPRESS_HUFF, ptr::null(), &raw mut handle)
        };
        (created != 0).then(|| Compressor {
            handle,
            buffer: vec![0; 128 * 1024],
        })
    }

    /// The compressed size of `data`, or its own size when it does not
    /// compress.
    pub fn compressed_size(&mut self, data: &[u8]) -> usize {
        if self.buffer.len() < data.len() + 4096 {
            self.buffer.resize(data.len() + 4096, 0);
        }
        let mut size = 0_usize;
        // SAFETY: the input and output buffers are valid for the sizes given.
        let done = unsafe {
            Compress(
                self.handle,
                data.as_ptr(),
                data.len(),
                self.buffer.as_mut_ptr(),
                self.buffer.len(),
                &raw mut size,
            )
        };
        if done == 0 {
            data.len()
        } else {
            size.min(data.len())
        }
    }
}

impl Drop for Compressor {
    fn drop(&mut self) {
        // SAFETY: created in `new` and closed only here.
        unsafe { CloseCompressor(self.handle) };
    }
}

/// The algorithms of Windows' file compression (WOF), as `compact /exe`
/// names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WofAlgorithm {
    Xpress4k,
    Lzx,
    Xpress8k,
    Xpress16k,
}

impl WofAlgorithm {
    fn code(self) -> u32 {
        match self {
            WofAlgorithm::Xpress4k => 0,
            WofAlgorithm::Lzx => 1,
            WofAlgorithm::Xpress8k => 2,
            WofAlgorithm::Xpress16k => 3,
        }
    }
}

/// Why a file was not compressed or decompressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WofRefusal {
    /// Another program has the file open for writing.
    InUse,
    /// Compressing would not save space.
    NotBeneficial,
    AccessDenied,
    /// Not enough free space to hold the decompressed file.
    DiskFull,
    /// The file is not compressed by Windows' file compression.
    NotCompressed,
    Other(u32),
}

const GENERIC_READ: u32 = 0x8000_0000;
const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const OPEN_EXISTING: u32 = 3;
/// Opens the reparse point itself instead of what it points to.
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FSCTL_SET_EXTERNAL_BACKING: u32 = 0x0009_030C;
const FSCTL_DELETE_EXTERNAL_BACKING: u32 = 0x0009_0314;
const WOF_CURRENT_VERSION: u32 = 1;
const WOF_PROVIDER_FILE: u32 = 2;
const FILE_PROVIDER_CURRENT_VERSION: u32 = 1;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_SHARING_VIOLATION: u32 = 32;
const ERROR_LOCK_VIOLATION: u32 = 33;
const ERROR_DISK_FULL: u32 = 112;
const ERROR_COMPRESSION_NOT_BENEFICIAL: u32 = 344;
const ERROR_OBJECT_NOT_EXTERNALLY_BACKED: u32 = 342;

fn wof_refusal(code: u32) -> WofRefusal {
    match code {
        ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION => WofRefusal::InUse,
        ERROR_COMPRESSION_NOT_BENEFICIAL => WofRefusal::NotBeneficial,
        ERROR_ACCESS_DENIED => WofRefusal::AccessDenied,
        ERROR_DISK_FULL => WofRefusal::DiskFull,
        ERROR_OBJECT_NOT_EXTERNALLY_BACKED => WofRefusal::NotCompressed,
        other => WofRefusal::Other(other),
    }
}

/// Runs one WOF control on a file, keeping its three file times as they
/// were. The file is opened for reading only, and fails to open while
/// another program has it open for writing.
fn wof_control(path: &Path, code: u32, input: &[u32]) -> Result<(), WofRefusal> {
    let name = wide(path.to_str().ok_or(WofRefusal::Other(0))?);
    // SAFETY: `name` is NUL-terminated; the handle is closed below.
    let file = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ | FILE_WRITE_ATTRIBUTES,
            FILE_SHARE_READ,
            ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT,
            ptr::null_mut(),
        )
    };
    if file.is_null() || file as isize == -1 {
        // SAFETY: reads the error of the call just made.
        return Err(wof_refusal(unsafe { GetLastError() }));
    }
    let (mut created, mut accessed, mut written) = (0_u64, 0_u64, 0_u64);
    // SAFETY: a valid handle and writable times.
    let have_times =
        unsafe { GetFileTime(file, &raw mut created, &raw mut accessed, &raw mut written) } != 0;
    let mut returned = 0_u32;
    let (input_pointer, input_size) = if input.is_empty() {
        (ptr::null(), 0)
    } else {
        (
            input.as_ptr().cast::<c_void>(),
            u32::try_from(std::mem::size_of_val(input)).unwrap_or(0),
        )
    };
    // SAFETY: a valid handle; the input buffer is valid for its size and no
    // output is asked for.
    let done = unsafe {
        DeviceIoControl(
            file,
            code,
            input_pointer,
            input_size,
            ptr::null_mut(),
            0,
            &raw mut returned,
            ptr::null_mut(),
        )
    };
    // SAFETY: reads the error of the call just made.
    let error = if done == 0 {
        unsafe { GetLastError() }
    } else {
        0
    };
    if have_times {
        // SAFETY: a valid handle opened with FILE_WRITE_ATTRIBUTES.
        unsafe {
            SetFileTime(
                file,
                &raw const created,
                &raw const accessed,
                &raw const written,
            )
        };
    }
    // SAFETY: opened above.
    unsafe { CloseHandle(file) };
    if done == 0 {
        return Err(wof_refusal(error));
    }
    Ok(())
}

/// Compresses a file with Windows' file compression, as `compact /exe`
/// does. The file stays readable as before; writing to it undoes it.
pub fn wof_compress(path: &Path, algorithm: WofAlgorithm) -> Result<(), WofRefusal> {
    let input = [
        WOF_CURRENT_VERSION,
        WOF_PROVIDER_FILE,
        FILE_PROVIDER_CURRENT_VERSION,
        algorithm.code(),
        0,
    ];
    wof_control(path, FSCTL_SET_EXTERNAL_BACKING, &input)
}

/// Decompresses a file that Windows' file compression compressed.
pub fn wof_decompress(path: &Path) -> Result<(), WofRefusal> {
    wof_control(path, FSCTL_DELETE_EXTERNAL_BACKING, &[])
}

/// Moves a file or folder into the Recycle Bin the way Explorer does, so
/// that it can be restored from there. Asks nothing and shows nothing.
pub fn move_to_recycle_bin(path: &Path) -> Result<(), ()> {
    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;
    // The list of paths ends with two NULs.
    let mut from: Vec<u16> = path.to_str().ok_or(())?.encode_utf16().collect();
    from.extend([0, 0]);
    let mut operation = FileOperation {
        window: ptr::null_mut(),
        function: FO_DELETE,
        from: from.as_ptr(),
        to: ptr::null(),
        flags: FOF_SILENT | FOF_NOCONFIRMATION | FOF_ALLOWUNDO | FOF_NOERRORUI,
        aborted: 0,
        name_mappings: ptr::null_mut(),
        progress_title: ptr::null(),
    };
    // SAFETY: `operation` is a valid `SHFILEOPSTRUCTW` whose `from` list
    // outlives the call.
    let status = unsafe { SHFileOperationW(&raw mut operation) };
    if status == 0 && operation.aborted == 0 {
        Ok(())
    } else {
        Err(())
    }
}

/// A Windows file time in UTC turned into local time, as Windows does it
/// for the current time zone. The time itself when Windows cannot say.
pub fn local_file_time(utc: u64) -> u64 {
    let mut local = 0_u64;
    // SAFETY: both pointers are valid for one 64-bit file time.
    if unsafe { FileTimeToLocalFileTime(&raw const utc, &raw mut local) } == 0 {
        return utc;
    }
    local
}
