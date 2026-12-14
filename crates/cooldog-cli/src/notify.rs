use std::path::Path;

#[cfg(target_os = "windows")]
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use std::os::windows::ffi::OsStrExt;

#[cfg(target_os = "windows")]
const EVENT_MODIFY_STATE: u32 = 0x0002;

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn OpenEventW(dw_desired_access: u32, b_inherit_handle: i32, lp_name: *const u16) -> *mut c_void;
    fn SetEvent(h_event: *mut c_void) -> i32;
    fn CloseHandle(h_object: *mut c_void) -> i32;
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Compute the deterministic Windows Named Event name used to wake a running desktop instance
/// after external CLI writes to the shared SQLite database.
/// Matches `apps/desktop/src-tauri/src/single_instance.rs::external_write_event_name`.
pub fn external_write_event_name(data_dir: &Path) -> String {
    let raw = data_dir.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string()
    };
    let normalized = stripped
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    let hash = fnv1a_64(normalized.as_bytes());
    format!("Local\\CoolDogFlomo.ExternalWrite.{hash:016x}")
}

/// Signal a running desktop instance (if any) that the local SQLite database was updated externally.
/// Returns `true` if the signal was delivered; silently returns `false` if the desktop app is not running.
#[cfg(target_os = "windows")]
pub fn notify_desktop_external_write(data_dir: &Path) -> bool {
    let name = external_write_event_name(data_dir);
    let wide: Vec<u16> = std::ffi::OsStr::new(&name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide.as_ptr()) };
    if handle.is_null() {
        return false;
    }
    let ok = unsafe { SetEvent(handle) } != 0;
    unsafe {
        CloseHandle(handle);
    }
    ok
}

#[cfg(not(target_os = "windows"))]
pub fn notify_desktop_external_write(_data_dir: &Path) -> bool {
    false
}
