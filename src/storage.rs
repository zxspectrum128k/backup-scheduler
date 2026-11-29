//! Saving and loading tasks into a JSON file in the user directory:
//! `%APPDATA%\BackupScheduler\tasks.json`.
//!
//! The previous location — next to the executable — is kept for backward
//! compatibility: if the new file does not exist yet while the old one does, it is
//! copied into `%APPDATA%` once (the original is not deleted so that the portable
//! copy keeps working). The move was needed because a plain user cannot write into
//! the application directory when the app is installed into `Program Files`.

use crate::lang::tf;
use crate::models::Task;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// The name of the data subdirectory in `%APPDATA%`.
const APP_DIR: &str = "BackupScheduler";

/// The name of the task file.
const FILE_NAME: &str = "tasks.json";

/// The name of the application settings file.
const SETTINGS_FILE_NAME: &str = "settings.json";

/// The environment variable that sets the data directory directly.
///
/// The console utility and its tests need it: otherwise checking the
/// `bsctl task list` command would read and spoil the real tasks of the user, and
/// a portable launch could not keep its file next to the exe.
pub const ENV_DATA_DIR: &str = "BACKUP_SCHEDULER_DATA_DIR";

/// The directory of the executable (`.` if it cannot be obtained).
fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The data directory: `%APPDATA%\BackupScheduler`.
///
/// Selection order: `BACKUP_SCHEDULER_DATA_DIR` (if set and non-empty) →
/// `%APPDATA%\BackupScheduler` → the directory of the executable (the rare
/// portable launch when `APPDATA` is unavailable).
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os(ENV_DATA_DIR) {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    match std::env::var_os("APPDATA") {
        Some(appdata) if !appdata.is_empty() => PathBuf::from(appdata).join(APP_DIR),
        _ => exe_dir(),
    }
}


/// The path of the task file (`%APPDATA%\BackupScheduler\tasks.json`).
pub fn tasks_file() -> PathBuf {
    data_dir().join(FILE_NAME)
}

/// The deprecated path of the task file — next to the executable.
fn legacy_tasks_file() -> PathBuf {
    exe_dir().join(FILE_NAME)
}

/// One-time migration of the old `tasks.json` (next to the exe) into the new
/// directory.
///
/// Triggers only when the new file does not exist yet while the old one does.
/// Returns `true` if the file was copied. Errors are not fatal: `false` is
/// returned, and [load] keeps working with an empty list.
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

/// Load the task list (performing the migration out of the exe directory first if
/// needed). When the file is missing or on error — an empty list.
pub fn load() -> Vec<Task> {
    let path = tasks_file();
    migrate_legacy(&legacy_tasks_file(), &path);
    match std::fs::read_to_string(&path) {
        Ok(text) if text.trim().is_empty() => Vec::new(),
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!(
                "{}",
                tf(
                    "storage.parse_error",
                    &[("path", &path.display().to_string()), ("e", &e.to_string())]
                )
            );
            Vec::new()
        }),
        Err(_) => Vec::new(),
    }
}

/// Save the task list as JSON (pretty).
///
/// The write happens under a cross-process lock: the GUI rewrites the file on any
/// edit, and the console (`bsctl task add|edit|rm`) modifies the list it has read,
/// so without a lock the latest changes of one process would overwrite the changes
/// of the other.
pub fn save(tasks: &[Task]) -> Result<(), String> {
    let _guard = crate::ipc::acquire_tasks()?;
    save_locked(tasks)
}

/// Read, modify and save the task list under a single lock.
///
/// This is what makes console edits atomic for the second process: nobody can slip
/// its own version of the file between the read and the write. The `Ok(T)` value is
/// returned to the caller (for example the id of the edited task), `Err` means the
/// file is left unchanged.
pub fn edit_tasks<T>(
    what: impl FnOnce(&mut Vec<Task>) -> Result<T, String>,
) -> Result<T, String> {
    let _guard = crate::ipc::acquire_tasks()?;
    let mut tasks = load();
    let result = what(&mut tasks)?;
    save_locked(&tasks)?;
    Ok(result)
}

/// Save without the lock — for the calls that already hold it themselves.
fn save_locked(tasks: &[Task]) -> Result<(), String> {
    let path = tasks_file();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(tasks).map_err(|e| e.to_string())?;
    write_atomic(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

/// The time of the last write of the task file (`None` — the file does not exist
/// yet).
///
/// The window needs it to notice edits made from the console: re-reading the file
/// every frame is out of the question, while comparing the mtime is cheap.
pub fn tasks_mtime() -> Option<std::time::SystemTime> {
    fs::metadata(tasks_file()).ok().and_then(|m| m.modified().ok())
}

/// Application settings (`%APPDATA%\BackupScheduler\settings.json`).
///
/// The file appeared together with multilingual support: there were no interface
/// settings before, and the window kept everything in memory. The language is
/// stored as a code (`"ru"` / `"en"`), while `None` means "auto" — the language of
/// the Windows interface (see `lang::init`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The interface language: `None` — follow the Windows language.
    #[serde(default)]
    pub lang: Option<crate::lang::Lang>,
}

/// The path of the settings file (`%APPDATA%\BackupScheduler\settings.json`).
pub fn settings_file() -> PathBuf {
    data_dir().join(SETTINGS_FILE_NAME)
}

/// Read the settings. No file, or a broken one — the default values: a single typo
/// in the JSON must not keep the application from starting.
pub fn load_settings() -> Settings {
    std::fs::read_to_string(settings_file())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Save the settings.
///
/// The lock is mandatory: both the window and `bsctl` read the file, and an atomic
/// write on its own does not save from the "read → change → write" race.
pub fn save_settings(settings: &Settings) -> Result<(), String> {
    let _guard = crate::ipc::acquire_settings()?;
    let path = settings_file();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    write_atomic(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Write the content so that a reader never sees the file partially: first the
/// temporary file, then the replacement with a single `rename`.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    std::fs::rename(&tmp, path)
}


#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The data directory for a particular test: the environment variable sets it,
    /// while the global lock stops parallel tests from switching it under each
    /// other (it is a process-level variable, see `ENV_DATA_DIR`).
    pub(crate) struct TempData {
        dir: PathBuf,
        _guard: std::sync::MutexGuard<'static, ()>,
    }

    impl TempData {
        pub(crate) fn path(&self) -> &Path {
            &self.dir
        }
    }

    impl Drop for TempData {
        fn drop(&mut self) {
            std::env::remove_var(ENV_DATA_DIR);
        }
    }

    /// Create a temporary data directory and "attach" it through the environment.
    ///
    /// The holder returns the lock: the test must live with it until the end,
    /// otherwise a parallel test changes the directory in the middle of a check.
    pub(crate) fn temp_data(tag: &str) -> TempData {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "bsched_data_{tag}_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the data directory");
        std::env::set_var(ENV_DATA_DIR, &dir);
        TempData { dir, _guard: guard }
    }

    /// A unique temporary directory (as in `sync::tests`).
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bsched_store_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create a temporary directory");
        dir
    }

    #[test]
    fn data_dir_follows_env_override() {
        let data = temp_data("env");
        assert_eq!(data_dir(), data.path());
        assert_eq!(tasks_file(), data.path().join(FILE_NAME));
        let path = data.path().to_path_buf();
        drop(data);
        assert_ne!(
            std::env::var_os(ENV_DATA_DIR).map(PathBuf::from),
            Some(path),
            "the variable is removed after the test"
        );
    }

    #[test]
    fn edit_tasks_reads_changes_and_saves_them() {
        let data = temp_data("edit");
        let source = PathBuf::from("C:\\src");
        let task = Task {
            id: uuid::Uuid::new_v4(),
            name: "first".to_string(),
            source: crate::models::Endpoint::Local { path: source.display().to_string() },
            destination: crate::models::Endpoint::Local {
                path: "D:\\dst".to_string(),
            },
            algorithm: crate::models::SyncAlgorithm::ReplaceAll,
            show_progress_bar: false,
            schedule: crate::models::Schedule::default(),
            last_run: None,
            last_ok: None,
            last_summary: None,
        };
        save(std::slice::from_ref(&task)).expect("initial write");

        let id = task.id;
        let renamed = edit_tasks(|tasks| {
            let found = tasks.iter_mut().find(|t| t.id == id).expect("the task is read");
            found.name = "second".to_string();
            Ok(found.name.clone())
        })
        .expect("the edit runs");
        assert_eq!(renamed, "second");
        assert_eq!(load()[0].name, "second", "the change is saved");

        // An error inside the edit — the file stays exactly as it was.
        let err = edit_tasks(|_tasks| -> Result<(), String> { Err("not allowed".to_string()) })
            .unwrap_err();
        assert_eq!(err, "not allowed");
        assert_eq!(load()[0].name, "second");
        let _ = fs::remove_dir_all(data.path());
    }

    #[test]
    fn settings_roundtrip_with_fallbacks() {
        let data = temp_data("settings");
        assert_eq!(
            load_settings(),
            Settings::default(),
            "no file — the default values (`None` = the Windows language)"
        );

        save_settings(&Settings { lang: Some(crate::lang::Lang::En) }).expect("save");
        assert_eq!(load_settings().lang, Some(crate::lang::Lang::En));
        let text = fs::read_to_string(settings_file()).expect("the file is written");
        assert!(text.contains("\"en\""), "the language is stored as a code: {text}");

        fs::write(settings_file(), "{ not json").expect("write a damaged file");
        assert_eq!(load_settings(), Settings::default(), "a damaged file is harmless");
        let _ = fs::remove_dir_all(data.path());
    }

    #[test]
    fn migrate_legacy_copies_old_file() {
        let root = temp_dir("copy");
        let legacy = root.join("old").join(FILE_NAME);
        let target = root.join("new").join(FILE_NAME);
        fs::create_dir_all(legacy.parent().unwrap()).expect("create the old file directory");
        fs::write(&legacy, "[{\"id\":1}]").expect("write the old file");

        assert!(migrate_legacy(&legacy, &target), "the migration must run");
        assert_eq!(
            fs::read_to_string(&target).expect("the new file is readable"),
            "[{\"id\":1}]"
        );
        assert!(legacy.exists(), "the old file must be kept");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_legacy_keeps_existing_new_file() {
        let root = temp_dir("keep");
        let legacy = root.join(FILE_NAME);
        let target = root.join("new").join(FILE_NAME);
        fs::create_dir_all(target.parent().unwrap()).expect("create the new file directory");
        fs::write(&legacy, "old").expect("write the old file");
        fs::write(&target, "new").expect("write the new file");

        assert!(!migrate_legacy(&legacy, &target), "no migration is needed");
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_legacy_without_old_file_creates_nothing() {
        let root = temp_dir("empty");
        let legacy = root.join("old").join(FILE_NAME);
        let target = root.join("new").join(FILE_NAME);

        assert!(!migrate_legacy(&legacy, &target), "there is no old file — nothing to do");
        assert!(!target.exists());
        let _ = fs::remove_dir_all(&root);
    }
}

