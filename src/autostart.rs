//! Starting the application together with Windows.
//!
//! Implemented through the standard `reg.exe` utility (the `...\CurrentVersion\Run`
//! key of the current user) — no third-party crates; the console window is hidden
//! with the `CREATE_NO_WINDOW` flag.

use crate::lang::t;

/// The autostart key of the current user.
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// The name of the registry value the application registers itself under.
const VALUE_NAME: &str = "BackupScheduler";

/// The autostart command — the path to the current executable, quoted.
#[cfg_attr(not(windows), allow(dead_code))]
fn startup_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.display()))
}

/// Run `reg.exe` with the console window hidden.
#[cfg(windows)]
fn reg(args: &[&str]) -> Result<std::process::Output, String> {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new("reg");
    cmd.args(args).creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.output()
        .map_err(|e| format!("reg {}: {e}", args.first().copied().unwrap_or("")))
}

/// The error text of `reg.exe` (stderr, otherwise stdout).
#[cfg(windows)]
fn reg_error(out: &std::process::Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !err.is_empty() {
        return err;
    }
    let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if msg.is_empty() {
        t("autostart.err.reg_failed")
    } else {
        msg
    }
}

/// Whether the application is registered in the autostart of the current user.
pub fn is_enabled() -> bool {
    #[cfg(windows)]
    {
        matches!(reg(&["query", RUN_KEY, "/v", VALUE_NAME]), Ok(out) if out.status.success())
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Turn the autostart on or off. The errors are human-readable.
pub fn set_enabled(enable: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        if enable {
            let value = startup_command().ok_or_else(|| t("autostart.err.no_path"))?;
            let out = reg(&["add", RUN_KEY, "/v", VALUE_NAME, "/t", "REG_SZ", "/d", &value, "/f"])?;
            if !out.status.success() {
                return Err(reg_error(&out));
            }
        } else {
            let out = reg(&["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])?;
            // The user may have deleted the value themselves — that is not an error.
            if !out.status.success() && is_enabled() {
                return Err(reg_error(&out));
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = enable;
        Err(t("autostart.err.windows_only"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_command_is_quoted_absolute_path() {
        let cmd = startup_command().expect("the exe path is available in the test");
        assert!(cmd.starts_with('"') && cmd.ends_with('"'), "the command is quoted: {cmd}");
        assert!(cmd.contains("cargo") || cmd.contains("target") || cmd.ends_with(".exe\""), "an absolute path: {cmd}");
    }
}
