//! State of the runs that are in progress, visible from another process.
//!
//! Why this exists: cancel flags and progress live in the memory of the process
//! that started the task (`BackupApp::cancels` in the GUI, the `bsctl task run`
//! thread). While that was the only place to look, the console could neither
//! refuse a second run of the same task, nor report a status, nor stop a run it
//! does not own.
//!
//! So every run creates a record in `%APPDATA%\BackupScheduler\runs.json` and
//! keeps updating it (its "heartbeat"). Heartbeat freshness is the only sign of
//! life: if the process is killed, the record simply stops being updated and
//! after [`STALE_AFTER_SECS`] seconds counts as dead. Lock files would not do
//! here — they would have to be cleaned up after a crash.
//!
//! Stopping works the other way round: the `bsctl task stop` command (or the
//! "⏹ Stop" button) creates a request file, and the thread that owns the run
//! polls it in its heartbeat cycle and raises its own `AtomicBool`. This way a
//! run can be stopped from any process, and the engine needs no knowledge of
//! inter-process communication.

use crate::lang::{t, tf};
use crate::models::Task;
use crate::storage;
use chrono::{DateTime, Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Name of the file with the run state snapshot.
const RUNS_FILE: &str = "runs.json";

/// Directory of stop requests (next to `runs.json`).
const STOP_DIR: &str = "stops";

/// How often the heartbeat thread polls the stop-request file.
pub const TICK: Duration = Duration::from_millis(500);

/// How often the heartbeat thread re-saves `runs.json`.
const HEARTBEAT_SAVE: Duration = Duration::from_secs(2);

/// A record with no updates for longer than this is dead: the process that
/// started the run died (or the machine went to sleep).
pub const STALE_AFTER_SECS: i64 = 20;

/// How many finished records to keep for history.
const MAX_HISTORY: usize = 64;

/// A record of one run of a task.
///
/// Every field carries `#[serde(default)]` (through `Default` +
/// `#[serde(default)]` on the fields): the file is also read after being edited
/// by hand, so a missing field must not break reading.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct RunRecord {
    pub task_id: Uuid,
    pub task_name: String,
    /// The process that owns the run (needed so that the GUI does not treat
    /// somebody else's run as its own).
    pub pid: u32,
    /// What started the run: `gui` or `cli`.
    pub source: String,
    /// Start moment, RFC 3339 with the local offset.
    #[serde(default)]
    pub started_at: String,
    /// Moment of the last write — the sign of life of the run.
    #[serde(default)]
    pub heartbeat_at: String,
    #[serde(default)]
    pub finished_at: Option<String>,
    /// `true` — succeeded, `false` — an error or a stop, `None` — still running.
    #[serde(default)]
    pub ok: Option<bool>,
    /// Human-readable outcome: statistics, an error text or "stopped".
    #[serde(default)]
    pub summary: Option<String>,
    /// Files processed so far.
    #[serde(default)]
    pub done: usize,
    /// All files in the source (`0` — not known yet).
    #[serde(default)]
    pub total: usize,
    /// Files copied.
    #[serde(default)]
    pub copied: usize,
    /// Bytes copied (known once the run is over).
    #[serde(default)]
    pub bytes: u64,
}

impl RunRecord {
    /// Is the run active at the moment `now`.
    pub fn is_active_at(&self, now: DateTime<Local>) -> bool {
        if self.finished_at.is_some() {
            return false;
        }
        match parse_time(&self.heartbeat_at) {
            Some(beat) => (now - beat).num_seconds() < STALE_AFTER_SECS,
            None => false,
        }
    }

    /// Is the run active right now.
    pub fn is_active(&self) -> bool {
        self.is_active_at(Local::now())
    }

    /// Short progress caption for the status output and the task table.
    pub fn progress_text(&self) -> String {
        let copied = self.copied.to_string();
        if self.total > 0 {
            tf(
                "run.progress",
                &[
                    ("done", &self.done.to_string()),
                    ("total", &self.total.to_string()),
                    ("copied", &copied),
                ],
            )
        } else {
            tf("run.progress_copied", &[("copied", &copied)])
        }
    }
}

/// A moment in the RFC 3339 format both halves of the program understand.
fn now_stamp() -> String {
    Local::now().to_rfc3339_opts(SecondsFormat::Secs, false)
}

fn parse_time(text: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|at| at.with_timezone(&Local))
}

/// Path to the run file (`%APPDATA%\BackupScheduler\runs.json`).
pub fn runs_file() -> PathBuf {
    storage::data_dir().join(RUNS_FILE)
}

/// Directory of stop-request files (`%APPDATA%\BackupScheduler\stops`).
///
/// A separate directory rather than a field in `runs.json`: the request must
/// reach the owner of the run even if that one has not written its record yet,
/// and must not be lost because of a concurrent rewrite of the snapshot.
fn stop_dir() -> PathBuf {
    storage::data_dir().join(STOP_DIR)
}

/// Stop-request file for the run of a task.
fn stop_file(task_id: Uuid) -> PathBuf {
    stop_dir().join(format!("{task_id}.stop"))
}

/// Read all records. An error or a broken file means an empty list: status is
/// informational, and a command must not fall over because of it.
pub fn load() -> Vec<RunRecord> {
    match std::fs::read_to_string(runs_file()) {
        Ok(text) if text.trim().is_empty() => Vec::new(),
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Save the records (under the run-file lock).
pub fn save(records: &[RunRecord]) -> Result<(), String> {
    let _guard = crate::ipc::acquire_runs()?;
    save_locked(records)
}

fn save_locked(records: &[RunRecord]) -> Result<(), String> {
    let path = runs_file();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(records).map_err(|e| e.to_string())?;
    storage::write_atomic(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Replace the record of this task (or add a new one) and save.
fn upsert(record: &RunRecord) -> Result<(), String> {
    let _guard = crate::ipc::acquire_runs()?;
    let mut records = load();
    records.retain(|r| r.task_id != record.task_id);
    records.push(record.clone());
    save_locked(&prune(records))
}

/// The active run of a task, if there is one (including in another process).
pub fn active(task_id: Uuid) -> Option<RunRecord> {
    let now = Local::now();
    load().into_iter().find(|r| r.task_id == task_id && r.is_active_at(now))
}

/// Keep every active record and the last [`MAX_HISTORY`] finished ones.
fn prune(records: Vec<RunRecord>) -> Vec<RunRecord> {
    let now = Local::now();
    let mut kept: Vec<RunRecord> =
        records.iter().filter(|r| r.is_active_at(now)).cloned().collect();
    let mut finished: Vec<RunRecord> =
        records.into_iter().filter(|r| !r.is_active_at(now)).collect();
    finished.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    finished.truncate(MAX_HISTORY);
    kept.extend(finished);
    kept
}

/// Ask the process that owns the run to stop.
///
/// Returns `true` if an active run was found — that is, the request definitely
/// addresses somebody. The file is created either way: otherwise a request
/// issued between "the run has not written its record yet" and the start of the
/// heartbeat thread would be lost, and a new run would immediately inherit
/// somebody else's stop — its own file is cleared at start ([`ActiveRun::start`]).
pub fn request_stop(task_id: Uuid) -> bool {
    let running = active(task_id).is_some();
    let path = stop_file(task_id);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, now_stamp());
    running
}

/// Is there a stop request.
pub fn stop_requested(task_id: Uuid) -> bool {
    stop_file(task_id).exists()
}

/// Remove the stop request (the run handled it, or a new one is starting).
pub fn clear_stop(task_id: Uuid) {
    let _ = std::fs::remove_file(stop_file(task_id));
}

/// A started run that the second process knows about.
///
/// It creates the record before the work begins, starts the heartbeat thread
/// (which also watches the stop request) and must close the record in
/// [`ActiveRun::finish`] — otherwise `Drop` marks the run as interrupted so that
/// it does not "stay active" after the thread panics.
pub struct ActiveRun {
    record: Arc<Mutex<RunRecord>>,
    quit: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    finished: bool,
}

impl ActiveRun {
    /// Register the run. Error — if the record could not be saved.
    ///
    /// The "the task is already busy" check is the caller's job: the GUI and the
    /// console need different texts (one wants a journal line, the other an exit
    /// code).
    pub fn start(task: &Task, source: &str, cancel: &Arc<AtomicBool>) -> Result<Self, String> {
        clear_stop(task.id);
        let stamp = now_stamp();
        let record = RunRecord {
            task_id: task.id,
            task_name: task.name.clone(),
            pid: std::process::id(),
            source: source.to_string(),
            started_at: stamp.clone(),
            heartbeat_at: stamp,
            ..Default::default()
        };
        let record = Arc::new(Mutex::new(record));
        {
            let current = record
                .lock()
                .map_err(|_| t("run.state_corrupted"))?;
            upsert(&current)?;
        }

        let quit = Arc::new(AtomicBool::new(false));
        let thread = {
            let record = record.clone();
            let quit = quit.clone();
            let cancel = cancel.clone();
            let task_id = task.id;
            std::thread::spawn(move || {
                let mut last_save = Instant::now();
                while !quit.load(Ordering::Relaxed) {
                    std::thread::sleep(TICK);
                    if stop_requested(task_id) {
                        // The owner of the run checks the flag between files
                        // (`sync::check_cancel`) and ends the run with
                        // `sync::STOP_MESSAGE`.
                        cancel.store(true, Ordering::Relaxed);
                        clear_stop(task_id);
                    }
                    if last_save.elapsed() < HEARTBEAT_SAVE {
                        continue;
                    }
                    last_save = Instant::now();
                    if let Ok(mut current) = record.lock() {
                        current.heartbeat_at = now_stamp();
                        let _ = upsert(&current);
                    }
                }
            })
        };

        Ok(Self { record, quit, thread: Some(thread), finished: false })
    }

    /// Update the progress counters (from the engine's events).
    pub fn update(&self, done: usize, total: usize, copied: usize) {
        if let Ok(mut current) = self.record.lock() {
            current.done = done;
            current.total = total;
            current.copied = copied;
        }
    }

    /// Write the outcome and stop the heartbeat.
    pub fn finish(&mut self, ok: bool, summary: &str, bytes: u64) {
        self.quit.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if self.finished {
            return;
        }
        self.finished = true;
        clear_stop(self.task_id());
        if let Ok(mut current) = self.record.lock() {
            current.finished_at = Some(now_stamp());
            current.heartbeat_at = now_stamp();
            current.ok = Some(ok);
            current.summary = Some(summary.to_string());
            current.bytes = bytes;
            let _ = upsert(&current);
        }
    }

    pub fn task_id(&self) -> Uuid {
        self.record.lock().map(|r| r.task_id).unwrap_or_default()
    }
}

impl Drop for ActiveRun {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // The thread died before `finish` (a panic, an early `return`): the run
        // must not be considered active forever by the second process.
        self.quit.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.finished = true;
        if let Ok(mut current) = self.record.lock() {
            current.finished_at = Some(now_stamp());
            current.heartbeat_at = now_stamp();
            current.ok = Some(false);
            current.summary = Some(t("run.interrupted"));
            let _ = upsert(&current);
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;
    use std::fs;

    /// The catalog language is process-wide, so a test pins it and puts the
    /// previous value back. Tests run single-threaded (`.cargo\config.toml`).
    struct Catalog(Lang);

    impl Catalog {
        fn pin(lang: Lang) -> Self {
            let previous = crate::lang::current();
            crate::lang::set(lang);
            Catalog(previous)
        }
    }

    impl Drop for Catalog {
        fn drop(&mut self) {
            crate::lang::set(self.0);
        }
    }

    fn record(started: &str, heartbeat: &str, finished: Option<&str>) -> RunRecord {
        RunRecord {
            task_id: Uuid::new_v4(),
            task_name: "test".to_string(),
            pid: 4242,
            source: "cli".to_string(),
            started_at: started.to_string(),
            heartbeat_at: heartbeat.to_string(),
            finished_at: finished.map(|s| s.to_string()),
            ok: finished.map(|_| true),
            summary: None,
            done: 3,
            total: 10,
            copied: 2,
            bytes: 2048,
        }
    }

    #[test]
    fn record_roundtrip_keeps_fields() {
        let one = record("2026-11-29T10:00:00+03:00", "2026-11-29T10:00:02+03:00", None);
        let text = serde_json::to_string(&one).unwrap();
        let back: RunRecord = serde_json::from_str(&text).unwrap();
        assert_eq!(one, back);
    }

    #[test]
    fn partial_json_from_other_version_reads_with_defaults() {
        // A file written by another version (or edited by hand): missing fields
        // must not break reading the status.
        let json = r#"{ "task_id": "6f1f9b2c-0000-4000-8000-000000000001",
                        "task_name": "short", "pid": 1, "source": "cli" }"#;
        let rec: RunRecord = serde_json::from_str(json).expect("reads with defaults");
        assert_eq!(rec.task_name, "short");
        assert_eq!(rec.done, 0);
        assert!(rec.ok.is_none());
    }

    #[test]
    fn freshness_decides_activity() {
        let now = Local::now();
        let stamp = now.to_rfc3339_opts(SecondsFormat::Secs, false);
        let fresh = record(&stamp, &stamp, None);
        assert!(fresh.is_active_at(now), "a fresh unfinished record means a live run");

        let stale_heartbeat = RunRecord {
            heartbeat_at: (now - chrono::Duration::seconds(STALE_AFTER_SECS + 5))
                .to_rfc3339_opts(SecondsFormat::Secs, false),
            ..fresh.clone()
        };
        assert!(!stale_heartbeat.is_active_at(now), "a stale heartbeat means a dead process");

        let done = RunRecord { finished_at: Some(stamp.clone()), ..fresh.clone() };
        assert!(!done.is_active_at(now), "a finished run is not active");

        let broken = RunRecord { heartbeat_at: "not a date".to_string(), ..fresh };
        assert!(!broken.is_active_at(now), "a broken stamp is not a sign of life");
    }

    #[test]
    fn prune_keeps_active_and_limits_history() {
        let now = Local::now();
        let stamp = now.to_rfc3339_opts(SecondsFormat::Secs, false);
        let mut records: Vec<RunRecord> = (0..(MAX_HISTORY + 20))
            .map(|i| record(&format!("2026-01-01T00:00:0{}+03:00", i % 10), &stamp, Some(&stamp)))
            .collect();
        let running = record(&stamp, &stamp, None);
        let running_id = running.task_id;
        records.push(running);

        let kept = prune(records);
        assert_eq!(kept.len(), MAX_HISTORY + 1, "extra finished records are dropped");
        assert_eq!(kept.iter().filter(|r| r.is_active_at(now)).count(), 1);
        assert!(kept.iter().any(|r| r.task_id == running_id), "the active run is kept");
    }

    #[test]
    fn progress_text_covers_unknown_total_and_language() {
        let mut rec = record("x", "x", None);
        rec.total = 0;
        rec.copied = 7;
        let _ru = Catalog::pin(Lang::Ru);
        // Every language is checked through the keys of its own table, so a reworded
        // translation never breaks the test.
        assert_eq!(
            rec.progress_text(),
            crate::lang::tf("run.progress_copied", &[("copied", "7")])
        );
        {
            let _en = Catalog::pin(Lang::En);
            assert_eq!(rec.progress_text(), "7 files copied");
        }
        rec.total = 10;
        rec.done = 4;
        assert_eq!(
            rec.progress_text(),
            crate::lang::tf(
                "run.progress",
                &[("done", "4"), ("total", "10"), ("copied", "7")]
            )
        );
        {
            let _en = Catalog::pin(Lang::En);
            assert_eq!(rec.progress_text(), "4 of 10 files, 7 copied");
        }
    }

    #[test]
    fn stop_request_is_visible_and_clearable() {
        let data = storage::tests::temp_data("runs_stop");
        let id = Uuid::new_v4();
        assert!(!stop_requested(id), "there is no request at first");
        // There is no run in the test itself: the request still has to reach the
        // file (one issued between "the record is not written yet" and the first
        // heartbeat would otherwise be lost), while the absence of an active run
        // is only information: `request_stop` returns `false`. This is how the
        // CLI stops a run started by the GUI.
        assert!(!request_stop(id), "there is no active run");
        assert!(stop_requested(id), "the request is visible to the run's owner");
        clear_stop(id);
        assert!(!stop_requested(id), "the request file is removed once handled");
        let _ = fs::remove_dir_all(data.path());
    }

    #[test]
    fn save_and_load_roundtrip_under_data_dir() {
        let data = storage::tests::temp_data("runs_io");
        let one = record("2026-11-29T10:00:00+03:00", "2026-11-29T10:00:00+03:00", None);
        save(std::slice::from_ref(&one)).expect("the run record is saved");
        let read = load();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].task_id, one.task_id);
        let _ = fs::remove_dir_all(data.path());
    }
}

