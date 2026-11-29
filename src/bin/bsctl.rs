//! `bsctl.exe` — the console interface for managing tasks, meant for scripts and
//! AI agents. All the logic lives in `backup_scheduler::cli`, this is only the
//! entry point: UTF-8 in the Windows console and the exit code.

use std::io::Write;

fn main() {
    #[cfg(windows)]
    set_console_utf8();

    // The console works in English only: scripts and autonomous agents read it,
    // and a stable output language matters to them more than localization. The
    // interface language from `settings.json` is deliberately ignored here — the
    // window is the one that needs it. The localizable engine strings (`sync`,
    // `runs`) come from the catalog precisely because the process pins English
    // before the first message.
    backup_scheduler::lang::set(backup_scheduler::lang::Lang::En);

    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = backup_scheduler::cli::run(&args);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    std::process::exit(code);
}

/// By default Windows keeps an OEM code page (rus/866) in the console and
/// Cyrillic in the output turns into "?". Ask for UTF-8 — both for the output and
/// for stdin (passwords and JSON piped in are UTF-8 as well).
///
/// An error does not matter: when the output is redirected to a file, the
/// redirection decides the encoding, not the console.
#[cfg(windows)]
fn set_console_utf8() {
    // `CP_UTF8` in windows-sys lives in the Win32_Globalization section, which
    // would pull in extra code; the constant from Windef.h is stable.
    const CP_UTF8: u32 = 65001;
    use windows_sys::Win32::System::Console::{SetConsoleCP, SetConsoleOutputCP};
    unsafe {
        SetConsoleOutputCP(CP_UTF8);
        SetConsoleCP(CP_UTF8);
    }
}
