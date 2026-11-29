//! Allows only a single instance of the application to run.
//!
//! Why: two processes would write into the same `tasks.json` at the same time (the
//! outcome of a run, the run date), duplicate scheduled runs and get in each
//! other's way with the synchronization files.
//!
//! The implementation is a named Windows mutex (`CreateMutexW`). It was chosen
//! over a lock file because the mutex disappears together with the process, so a
//! crash or a task killed by Task Manager leaves no "garbage" blocker behind, and
//! the check is atomic (there is no race between two first launches).
//!
//! The name is `Local\`, i.e. scoped to the terminal session: two different users
//! of the same machine do not block each other.

/// The name of this application's mutex.
const MUTEX_NAME: &str = "Local\\BackupScheduler.SingleInstance";

/// The mutex holder. While the object lives, the instance slot is taken; the
/// handle is closed in `Drop` (even on a panic — the instance is not "remembered").
pub struct SingleInstance {
    #[cfg(windows)]
    handle: *mut std::ffi::c_void,
}

/// Take the instance slot. `None` if the application is already running.
pub fn acquire() -> Option<SingleInstance> {
    acquire_named(MUTEX_NAME)
}

/// Raise the window of the instance that is already running: restore it (including
/// from the tray) and bring it to the foreground. Returns `true` if the window was
/// found.
///
/// Unlike `app::show_main_window` there is no check that the window belongs to this
/// process — the window belongs to another process by definition. The risk of
/// touching someone else's window with the same title is negligible: in the worst
/// case it simply comes to the foreground.
pub fn raise_existing_window() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
        };
        let title = to_wide(crate::WINDOW_TITLE);
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if hwnd.is_null() {
            return false;
        }
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
        true
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// A short modal message saying the application is already running. Needed for
/// the case when the existing window could not be raised (for example, the first
/// window has not been created yet).
pub fn notify_already_running() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND,
        };
        // This process exits right here, so it picks the language itself: at this
        // point `main` has not called `lang::init` yet, and the text has to read in
        // the language the user chose.
        crate::lang::init();
        let text = to_wide(&crate::lang::t("single.already_running"));
        let caption = to_wide(crate::WINDOW_TITLE);
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
            );
        };
    }
    #[cfg(not(windows))]
    {}
}

#[cfg(windows)]
fn acquire_named(name: &str) -> Option<SingleInstance> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let wide = to_wide(name);
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
    if handle.is_null() {
        // The mutex was not created for an unknown reason — we have no right to
        // block the application: start without the single-instance guarantee.
        return Some(SingleInstance { handle: std::ptr::null_mut() });
    }
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already {
        unsafe { CloseHandle(handle) };
        return None;
    }
    Some(SingleInstance { handle })
}

#[cfg(not(windows))]
fn acquire_named(_name: &str) -> Option<SingleInstance> {
    Some(SingleInstance {})
}

#[cfg(windows)]
impl Drop for SingleInstance {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        if !self.handle.is_null() {
            unsafe { CloseHandle(self.handle) };
        }
    }
}

/// A UTF-16 string with a trailing nul (for the `…W` Win32 functions).
#[cfg(windows)]
fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn second_acquire_of_same_name_is_refused() {
        // Within one process the mutex is the very same one, so a repeated acquire
        // must be refused — exactly as on the second launch of the exe.
        let name = "Local\\BackupScheduler-test-held";
        let first = acquire_named(name);
        assert!(first.is_some(), "the first acquire must succeed");
        assert!(
            acquire_named(name).is_none(),
            "acquiring a held mutex again must be refused"
        );
        drop(first);
        assert!(
            acquire_named(name).is_some(),
            "after releasing, acquiring is possible again"
        );
    }

    #[test]
    fn different_names_do_not_interfere() {
        let first = acquire_named("Local\\BackupScheduler-test-a");
        let second = acquire_named("Local\\BackupScheduler-test-b");
        assert!(first.is_some() && second.is_some());
    }
}
