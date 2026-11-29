//! Автозапуск приложения вместе с Windows.
//!
//! Реализовано через штатную утилиту `reg.exe` (ключ `...\CurrentVersion\Run`
//! текущего пользователя) — без сторонних крейтов; окна консоли скрыты
//! флагом `CREATE_NO_WINDOW`.

/// Ключ автозапуска текущего пользователя.
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Имя значения реестра, под которым регистрируется приложение.
const VALUE_NAME: &str = "BackupScheduler";

/// Команда автозапуска — путь к текущему исполняемому файлу в кавычках.
#[cfg_attr(not(windows), allow(dead_code))]
fn startup_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.display()))
}

/// Выполнить `reg.exe` с скрытым окном консоли.
#[cfg(windows)]
fn reg(args: &[&str]) -> Result<std::process::Output, String> {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new("reg");
    cmd.args(args).creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.output()
        .map_err(|e| format!("reg {}: {e}", args.first().copied().unwrap_or("")))
}

/// Текст ошибки `reg.exe` (stderr, иначе stdout).
#[cfg(windows)]
fn reg_error(out: &std::process::Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !err.is_empty() {
        return err;
    }
    let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if msg.is_empty() {
        "reg.exe завершился с ошибкой".to_string()
    } else {
        msg
    }
}

/// Добавлено ли приложение в автозагрузку текущего пользователя.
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

/// Включить или выключить автозагрузку. Ошибки — человекочитаемые.
pub fn set_enabled(enable: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        if enable {
            let value = startup_command().ok_or("Не удалось определить путь к приложению")?;
            let out = reg(&["add", RUN_KEY, "/v", VALUE_NAME, "/t", "REG_SZ", "/d", &value, "/f"])?;
            if !out.status.success() {
                return Err(reg_error(&out));
            }
        } else {
            let out = reg(&["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])?;
            // Значения мог удалить сам пользователь — это не ошибка.
            if !out.status.success() && is_enabled() {
                return Err(reg_error(&out));
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = enable;
        Err("Автозагрузка поддерживается только в Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_command_is_quoted_absolute_path() {
        let cmd = startup_command().expect("путь к exe доступен в тесте");
        assert!(cmd.starts_with('"') && cmd.ends_with('"'), "команда в кавычках: {cmd}");
        assert!(cmd.contains("cargo") || cmd.contains("target") || cmd.ends_with(".exe\""), "абсолютный путь: {cmd}");
    }
}
