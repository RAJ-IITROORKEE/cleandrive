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
