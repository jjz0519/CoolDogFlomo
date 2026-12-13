use std::fs::File;
use std::path::{Path, PathBuf};

#[cfg(target_os = "windows")]
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use std::os::windows::ffi::OsStrExt;
#[cfg(target_os = "windows")]
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
#[cfg(target_os = "windows")]
use std::thread::JoinHandle;

#[cfg(target_os = "windows")]
const EVENT_MODIFY_STATE: u32 = 0x0002;
#[cfg(target_os = "windows")]
const INFINITE: u32 = 0xFFFF_FFFF;
#[cfg(target_os = "windows")]
const WAIT_OBJECT_0: u32 = 0x0000_0000;
#[cfg(target_os = "windows")]
const ASFW_ANY: u32 = 0xFFFF_FFFF;

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn CreateEventW(
        lp_event_attributes: *const c_void,
        b_manual_reset: i32,
        b_initial_state: i32,
        lp_name: *const u16,
    ) -> *mut c_void;
    fn OpenEventW(dw_desired_access: u32, b_inherit_handle: i32, lp_name: *const u16) -> *mut c_void;
    fn SetEvent(h_event: *mut c_void) -> i32;
    fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
    fn CloseHandle(h_object: *mut c_void) -> i32;
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" {
    fn AllowSetForegroundWindow(dw_process_id: u32) -> i32;
}

/// Exclusive instance lock acquired before initializing the database.
pub struct InstanceLock {
    data_dir: PathBuf,
    _lock_file: Option<File>,
}

/// Lifetime guard holding the OS-level instance lock and the Windows activation event listener.
pub struct InstanceGuard {
    _lock_file: Option<File>,
    #[cfg(target_os = "windows")]
    listener: Option<ActivationListener>,
}

impl InstanceGuard {
    pub fn shutdown(&self) {
        #[cfg(target_os = "windows")]
        if let Some(listener) = &self.listener {
            listener.shutdown();
        }
    }
}

impl InstanceLock {
    /// Convert the lock into a managed `InstanceGuard` and start listening for activation signals
    /// from subsequent launches of the executable.
    pub fn into_guard_with_activation<F>(self, on_activate: F) -> InstanceGuard
    where
        F: Fn() + Send + 'static,
    {
        #[cfg(target_os = "windows")]
        let listener = ActivationListener::start(&self.data_dir, on_activate);

        #[cfg(not(target_os = "windows"))]
        {
            let _ = (&self.data_dir, on_activate);
        }

        InstanceGuard {
            _lock_file: self._lock_file,
            #[cfg(target_os = "windows")]
            listener,
        }
    }
}

/// Acquire an OS-enforced single-instance lock file in `data_dir` on Windows so autostart +
/// manual relaunch cannot open two processes against the same SQLite database simultaneously.
pub fn try_acquire(data_dir: &Path) -> Result<InstanceLock, String> {
    let _ = std::fs::create_dir_all(data_dir);
    let lock_path = data_dir.join(".cooldog.lock");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        match std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(&lock_path)
        {
            Ok(f) => Ok(InstanceLock {
                data_dir: data_dir.to_path_buf(),
                _lock_file: Some(f),
            }),
            Err(e) => Err(format!("CoolDogFlomo 已在运行中（无法获取实例锁: {e}）")),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = lock_path;
        Ok(InstanceLock {
            data_dir: data_dir.to_path_buf(),
            _lock_file: None,
        })
    }
}

#[cfg(any(target_os = "windows", test))]
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(any(target_os = "windows", test))]
fn activation_event_name(data_dir: &Path) -> String {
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
    format!("Local\\CoolDogFlomo.Activate.{hash:016x}")
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(target_os = "windows")]
struct ActivationListener {
    stop: Arc<AtomicBool>,
    event: usize,
    join_handle: Mutex<Option<JoinHandle<()>>>,
}

#[cfg(target_os = "windows")]
impl ActivationListener {
    fn start<F>(data_dir: &Path, on_activate: F) -> Option<Self>
    where
        F: Fn() + Send + 'static,
    {
        let wide = to_wide_null(&activation_event_name(data_dir));
        // Auto-reset, initially nonsignaled named event scoped to the current user session.
        let handle = unsafe { CreateEventW(std::ptr::null(), 0, 0, wide.as_ptr()) };
        if handle.is_null() {
            eprintln!("warning: failed to create Windows single-instance activation event");
            return None;
        }
        let event_raw = handle as usize;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);

        let jh = match std::thread::Builder::new()
            .name("cooldog-instance-activate".to_string())
            .spawn(move || loop {
                let wait_res = unsafe { WaitForSingleObject(event_raw as *mut c_void, INFINITE) };
                if stop_clone.load(Ordering::Acquire) {
                    break;
                }
                if wait_res == WAIT_OBJECT_0 {
                    on_activate();
                } else {
                    break;
                }
            }) {
            Ok(jh) => jh,
            Err(e) => {
                eprintln!("warning: failed to spawn activation listener thread: {e}");
                unsafe {
                    CloseHandle(handle);
                }
                return None;
            }
        };

        Some(Self {
            stop,
            event: event_raw,
            join_handle: Mutex::new(Some(jh)),
        })
    }

    fn shutdown(&self) {
        self.stop.store(true, Ordering::Release);
        unsafe {
            SetEvent(self.event as *mut c_void);
        }
        if let Ok(mut guard) = self.join_handle.lock() {
            if let Some(jh) = guard.take() {
                let _ = jh.join();
            }
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ActivationListener {
    fn drop(&mut self) {
        self.shutdown();
        unsafe {
            CloseHandle(self.event as *mut c_void);
        }
    }
}

/// Signal the already-running instance for `data_dir` to restore and focus its main window.
/// Returns `true` if the signal was delivered.
#[cfg(target_os = "windows")]
pub fn signal_existing_instance(data_dir: &Path) -> bool {
    let wide = to_wide_null(&activation_event_name(data_dir));
    // Transfer foreground-activation permission from this newly launched process to the existing
    // instance so its restored/unhidden main window comes directly to the front.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }

    // Retry briefly in case the primary instance acquired the lock file milliseconds ago
    // and is still creating its named activation event.
    for attempt in 0..20 {
        let handle = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide.as_ptr()) };
        if !handle.is_null() {
            let ok = unsafe { SetEvent(handle) } != 0;
            unsafe {
                CloseHandle(handle);
            }
            if ok {
                // Keep this process alive briefly so the primary instance calls SetForegroundWindow
                // while foreground activation rights from launching the exe are still active.
                std::thread::sleep(std::time::Duration::from_millis(120));
                return true;
            }
            return false;
        }
        if attempt < 19 {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }
    false
}

#[cfg(not(target_os = "windows"))]
pub fn signal_existing_instance(_data_dir: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("cooldog-flomo-si-{name}-{nanos}"))
    }

    #[test]
    fn activation_event_name_is_deterministic_and_normalized() {
        let a = activation_event_name(Path::new(r"C:\Users\Alice\AppData\Roaming\com.cooldog.flomo"));
        let b = activation_event_name(Path::new(
            r"\\?\c:/users/alice/appdata/roaming/com.cooldog.flomo\",
        ));
        let c = activation_event_name(Path::new(r"C:\Users\Bob\AppData\Roaming\com.cooldog.flomo"));
        assert!(a.starts_with("Local\\CoolDogFlomo.Activate."));
        assert_eq!(a, b);
        assert_ne!(a, c);
        // Only the `Local\` namespace separator is allowed; no extra backslashes in object name.
        assert_eq!(a.matches('\\').count(), 1);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn instance_lock_excludes_second_process_and_activation_event_wakes_primary() {
        let dir = unique_temp_dir("roundtrip");
        let lock = try_acquire(&dir).expect("first lock should succeed");
        assert!(
            try_acquire(&dir).is_err(),
            "second lock on same data_dir should fail"
        );

        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let guard = lock.into_guard_with_activation(move || {
            let _ = tx.send(());
        });

        assert!(signal_existing_instance(&dir));
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .expect("primary instance should receive activation signal");

        // Second signal should also wake the auto-reset event.
        assert!(signal_existing_instance(&dir));
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .expect("primary instance should receive subsequent activation signal");

        drop(guard);
        // After dropping the guard, a new instance can acquire the lock cleanly.
        let lock2 = try_acquire(&dir).expect("lock should succeed after previous guard drops");
        drop(lock2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
