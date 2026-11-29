//! Сохранение и загрузка заданий в JSON-файл в директории пользователя:
//! `%APPDATA%\BackupScheduler\tasks.json`.
//!
//! Прежнее расположение — рядом с исполняемым файлом — поддерживается для
//! обратной совместимости: если нового файла ещё нет, а старый есть, он
//! однократно копируется в `%APPDATA%` (исходник не удаляется, чтобы
//! портативная копия оставалась рабочей). Перенос нужен потому, что при
//! установке в `Program Files` обычный пользователь не может писать в
//! директорию приложения.

use crate::models::Task;
use std::fs;
use std::path::{Path, PathBuf};

/// Имя поддиректории с данными в `%APPDATA%`.
const APP_DIR: &str = "BackupScheduler";

/// Имя файла заданий.
const FILE_NAME: &str = "tasks.json";

/// Директория исполняемого файла (`.` — если её не удаётся получить).
fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Директория с данными: `%APPDATA%\BackupScheduler`.
///
/// Если переменная `APPDATA` недоступна (редкий портативный запуск),
/// используется директория исполняемого файла.
pub fn data_dir() -> PathBuf {
    match std::env::var_os("APPDATA") {
        Some(appdata) if !appdata.is_empty() => PathBuf::from(appdata).join(APP_DIR),
        _ => exe_dir(),
    }
}

/// Путь к файлу заданий (`%APPDATA%\BackupScheduler\tasks.json`).
pub fn tasks_file() -> PathBuf {
    data_dir().join(FILE_NAME)
}

/// Устаревший путь к файлу заданий — рядом с исполняемым файлом.
fn legacy_tasks_file() -> PathBuf {
    exe_dir().join(FILE_NAME)
}

/// Разовая миграция старого `tasks.json` (рядом с exe) в новую директорию.
///
/// Срабатывает только когда нового файла ещё нет, а старый существует.
/// Возвращает `true`, если файл был скопирован. Ошибки не фатальны:
/// возвращается `false`, а [load] продолжит работу с пустым списком.
fn migrate_legacy(legacy: &Path, target: &Path) -> bool {
    if target.exists() || !legacy.exists() {
        return false;
    }
    if let Some(dir) = target.parent() {
        if fs::create_dir_all(dir).is_err() {
            return false;
        }
    }
    fs::copy(legacy, target).is_ok()
}

/// Загрузить список заданий (при необходимости предварительно выполнив
/// миграцию из директории exe). При отсутствии файла или ошибке — пустой
/// список.
pub fn load() -> Vec<Task> {
    let path = tasks_file();
    migrate_legacy(&legacy_tasks_file(), &path);
    match std::fs::read_to_string(&path) {
        Ok(text) if text.trim().is_empty() => Vec::new(),
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!("Не удалось разобрать {}: {e}", path.display());
            Vec::new()
        }),
        Err(_) => Vec::new(),
    }
}

/// Сохранить список заданий в формате JSON (pretty).
pub fn save(tasks: &[Task]) -> Result<(), String> {
    let path = tasks_file();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(tasks).map_err(|e| e.to_string())?;
    write_atomic(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Уникальная временная директория (как в `sync::tests`).
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bsched_store_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("создать временную директорию");
        dir
    }

    #[test]
    fn migrate_legacy_copies_old_file() {
        let root = temp_dir("copy");
        let legacy = root.join("old").join(FILE_NAME);
        let target = root.join("new").join(FILE_NAME);
        fs::create_dir_all(legacy.parent().unwrap()).expect("создать директорию старого файла");
        fs::write(&legacy, "[{\"id\":1}]").expect("записать старый файл");

        assert!(migrate_legacy(&legacy, &target), "миграция должна выполниться");
        assert_eq!(
            fs::read_to_string(&target).expect("новый файл читается"),
            "[{\"id\":1}]"
        );
        assert!(legacy.exists(), "старый файл должен сохраниться");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_legacy_keeps_existing_new_file() {
        let root = temp_dir("keep");
        let legacy = root.join(FILE_NAME);
        let target = root.join("new").join(FILE_NAME);
        fs::create_dir_all(target.parent().unwrap()).expect("создать директорию нового файла");
        fs::write(&legacy, "old").expect("записать старый файл");
        fs::write(&target, "new").expect("записать новый файл");

        assert!(!migrate_legacy(&legacy, &target), "миграция не нужна");
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_legacy_without_old_file_creates_nothing() {
        let root = temp_dir("empty");
        let legacy = root.join("old").join(FILE_NAME);
        let target = root.join("new").join(FILE_NAME);

        assert!(!migrate_legacy(&legacy, &target), "старого файла нет — делать нечего");
        assert!(!target.exists());
        let _ = fs::remove_dir_all(&root);
    }
}

