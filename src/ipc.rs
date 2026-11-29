//! Cross-process primitives for Windows.
//!
//! Why: the GUI application and the console utility (`bsctl.exe`) work with the
//! same files in `%APPDATA%\BackupScheduler` — `tasks.json` with the task list and
//! `runs.json` with the snapshot state of the runs. The atomic write
//! (`storage::write_atomic`) protects the file from "half a line", but not from
//! the "read → modify → write" race: two processes can read the same version and
//! overwrite each other.
//!
//! The implementation is a named Windows mutex: unlike a lock file it disappears
//! together with the process (including on a crash), and trying to take a held
//! mutex is blocked by the kernel instead of spinning on the file system.

use crate::lang::tf;
use std::time::Duration;

/// The name of the task-file lock mutex.
pub const TASKS_LOCK: &str = "Local\\BackupScheduler.TasksLock";

/// The name of the run-state file lock mutex.
pub const RUNS_LOCK: &str = "Local\\BackupScheduler.RunsLock";

/// The name of the settings file (`settings.json`) lock mutex.
pub const SETTINGS_LOCK: &str = "Local\\BackupScheduler.SettingsLock";

/// How many times to wait for the lock to be released before giving up.
///
/// The total wait is around three seconds: enough for a neighbouring process to
/// re-save the file, and too short for the user to think the program hung.
const ACQUIRE_ATTEMPTS: u32 = 10;

/// The pause between the attempts to take the lock.
const ACQUIRE_RETRY: Duration = Duration::from_millis(100);

/// How many milliseconds a single `WaitForSingleObject` call waits.
const WAIT_SLICE_MS: u32 = 250;

/// A holder of a named mutex. While the object lives, the lock is held;
/// released in `Drop` — including when the thread panics.
#[derive(Debug)]
pub struct NamedMutex {
    #[cfg(windows)]
    handle: *mut std::ffi::c_void,
    /// The process-level lock (see `local_for`) — lives exactly as long as the
    /// cross-process one.
    _local: std::sync::MutexGuard<'static, ()>,
}

/// The local locks: one per every name in this module.
///
/// A named Windows mutex is reentrant: a thread that already holds it gets it
/// again, so it does not separate two threads of the **same** process. A plain
/// `std::sync::Mutex` is taken first (it protects the record from in-process
/// thread races), the cross-process lock goes on top of it.
static TASKS_LOCAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
static RUNS_LOCAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
static SETTINGS_LOCAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
static OTHER_LOCAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn local_for(name: &str) -> &'static std::sync::Mutex<()> {
    if name == TASKS_LOCK {
        &TASKS_LOCAL
    } else if name == RUNS_LOCK {
        &RUNS_LOCAL
    } else if name == SETTINGS_LOCK {
        &SETTINGS_LOCAL
    } else {
        &OTHER_LOCAL
    }
}

/// Take the local lock, waiting no longer than `timeout`.
///
/// `std::sync::Mutex` has no timed waiting, so this is a short `try_lock` in a
/// loop: blocking the thread forever is not an option — the caller must return a
/// human-readable error rather than hang.
fn lock_local(local: &'static std::sync::Mutex<()>, timeout: Duration) -> Option<std::sync::MutexGuard<'static, ()>> {
    let started = std::time::Instant::now();
    loop {
        match local.try_lock() {
            Ok(guard) => return Some(guard),
            Err(std::sync::TryLockError::WouldBlock) => {
                if started.elapsed() >= timeout {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            // A panic of another thread under the lock does not corrupt the file
            // (the write is atomic), so a poisoned lock is accepted as usable.
            Err(std::sync::TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
        }
    }
}

/// Take the lock `name`, waiting for its release no longer than `timeout`.
///
/// `None` if the lock was not handed over within `timeout` or Windows refused.
/// Refusal is not fatal: the caller must leave the file alone and return a clear
/// error (losing changes "into silence" is not allowed).
pub fn acquire(name: &str, timeout: Duration) -> Option<NamedMutex> {
    let local = lock_local(local_for(name), timeout)?;
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{
            CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
        };
        use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};

        let wide = to_wide(name);
        // No `SECURITY_ATTRIBUTES` needed: the lock is for processes of the same
        // user, and the `Local\` prefix already scopes it to the terminal session.
        let handle: HANDLE = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
        // `CreateMutexW` returns `NULL` on failure; `INVALID_HANDLE_VALUE`
        // (`(HANDLE)-1`) cannot appear here, but the check stays.
        if handle.is_null() || handle == (-1isize) as HANDLE {
            return None;
        }
        let mut left = timeout.as_millis().min(u32::MAX as u128) as u32;
        loop {
            let wait = left.min(WAIT_SLICE_MS);
            match unsafe { WaitForSingleObject(handle, wait) } {
                // The lock is ours (WAIT_ABANDONED — the previous owner died; taking it is fine).
                WAIT_OBJECT_0 | WAIT_ABANDONED => return Some(NamedMutex { handle, _local: local }),
                _ => {}
            }
            if left <= WAIT_SLICE_MS {
                unsafe { CloseHandle(handle) };
                return None;
            }
            left -= WAIT_SLICE_MS;
        }
    }
    #[cfg(not(windows))]
    {
        Some(NamedMutex { _local: local })
    }
}

/// Take the lock of the task file, waiting for its release.
///
/// The error is the text for the user: it shows which file the message is about.
pub fn acquire_tasks() -> Result<NamedMutex, String> {
    acquire_with_retry(TASKS_LOCK, "tasks.json")
}

/// Take the lock of the run-state file, waiting for its release.
pub fn acquire_runs() -> Result<NamedMutex, String> {
    acquire_with_retry(RUNS_LOCK, "runs.json")
}

/// Take the lock of the settings file, waiting for its release.
pub fn acquire_settings() -> Result<NamedMutex, String> {
    acquire_with_retry(SETTINGS_LOCK, "settings.json")
}

fn acquire_with_retry(name: &str, what: &str) -> Result<NamedMutex, String> {
    for _ in 0..ACQUIRE_ATTEMPTS {
        if let Some(guard) = acquire(name, Duration::from_millis(WAIT_SLICE_MS as u64)) {
            return Ok(guard);
        }
        std::thread::sleep(ACQUIRE_RETRY);
    }
    Err(tf("err.lock_busy", &[("file", what)]))
}

#[cfg(windows)]
impl Drop for NamedMutex {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::ReleaseMutex;
        if !self.handle.is_null() {
            unsafe {
                ReleaseMutex(self.handle);
                CloseHandle(self.handle);
            }
        }
    }
}

/// A UTF-16 string with a trailing nul (for the `…W` Win32 functions).
pub fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn mutex_can_be_reacquired_after_release() {
        let name = "Local\\BackupScheduler-test-lock-cycle";
        {
            let held = acquire(name, Duration::from_millis(50));
            assert!(held.is_some(), "a free lock must be handed over");
            assert!(
                acquire(name, Duration::from_millis(50)).is_none(),
                "a held lock must not be given out"
            );
        }
        assert!(acquire(name, Duration::from_millis(50)).is_some());
    }

    #[test]
    #[cfg(windows)]
    fn acquire_helper_reports_occupied_lock() {
        // The same lock `acquire_runs` takes cannot be held twice from this very
        // thread — the helper must report that with a human-readable error.
        let guard = acquire(RUNS_LOCK, Duration::from_millis(50)).expect("the first acquire");
        let error = acquire_with_retry(RUNS_LOCK, "runs.json")
            .expect_err("a held lock is an error, not a silent success");
        assert!(error.contains("runs.json"), "the file name is in the text: {error}");
        drop(guard);
        assert!(acquire_with_retry(RUNS_LOCK, "runs.json").is_ok());
    }

    #[test]
    fn to_wide_appends_nul() {
        let wide = to_wide("abc");
        assert_eq!(wide.len(), 4);
        assert_eq!(wide[3], 0);
    }
}
