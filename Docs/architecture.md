# Architecture

## Overview

A single-process Windows GUI application in Rust (eframe/egui). The UI thread
draws the job list; every running job works in its own OS thread and sends
progress over an mpsc channel.

```

│ main.rs            eframe window, viewport, starts App  │
│ app.rs    BackupApp:                                    │
│           • tabs "Tasks" / "Log" (tab bar built from    │
│             selectable_value — TabPanel is absent in egui 0.29)│
│           • job table (Grid inside ScrollArea::both)    │
│             + action buttons; long paths are truncated  │
│           • statuses: running, done/total/copied,       │
│             stopping, stopped, outcome, error; the initial│
│             state comes from the saved Task::last_*     │
│           • copy log (Vec<String>, buffer 2000)         │
│           • cancels / schedule / retries —              │
│             Arc<Mutex<...>> shared with the background threads│
│           • tray (tray-icon), "About" window,           │
│             autostart (HKCU\...\Run)                    │
│           • UiMsg channel: progress, scheduled start,   │
│             tray menu                                   │

│ draft.rs  TaskDraft / DraftEndpoint — the form,         │
│           validation (including schedules), models      │

│ autostart.rs  reg.exe query/add/delete of the Run value │

│ single_instance.rs — the single-instance mutex          │

│ models.rs Endpoint {Local,Ftp,Smb}, SyncAlgorithm,      │
│           Schedule/ScheduleKind + MissedRunPolicy /     │
│           BusyPolicy / retries, Task (serde tag)        │

│ storage.rs  tasks.json in %APPDATA%\BackupScheduler     │
│             (+ migration from the exe folder), atomic write│

│ sync.rs   the engine: walking source/destination,       │
│           read/write/delete/versioning                  │
│           Progress::{Info, Step, Done} events           │
│           through Reporter (the file counter)           │
│           ├── local FS: std::fs                         │
│           ├── SMB: UNC \\host\share + std::fs,          │
│           │        authorization via `net use`          │
│           └── FTP: suppaftp 6 (LIST/RETR/STOR/DELE)     │

│ lib.rs    the core for both executables: models,        │
│           storage, sync, runs, ipc, cli, autostart,     │
│           single_instance (GUI modules are not included)│
│ runs.rs   runs.json: active runs (heartbeat,            │
│           progress, outcomes) + stops\<uuid>.stop       │
│ ipc.rs    named task/run mutexes + a local std::Mutex   │
│           for every name                                │
│ cli.rs    bsctl commands: parsing, JSON, exit codes     │
│ bin/bsctl.rs — the console entry point                  │

```

## Job execution flow

1. The “▶ Run” button → `BackupApp::run_task` clones the `Task`, creates a
   cancellation flag `Arc<AtomicBool>` (stores it in `cancels`), spawns a thread
   and calls `sync::run_sync(task, &cancel, report)`.
2. `run_sync` opens the sessions it needs (SMB authorization, FTP login + cwd)
   and builds the source and destination file maps `BTreeMap<rel_path, size>`.
3. According to the algorithm (`CleanThenCopy` / `ReplaceAll` / `KeepVersions`)
   it deletes / copies / versions files; events go through `Reporter` (a wrapper
   around the callback that knows `total` and `done`):
   - `Progress::Info(String)` — a log line (always written);
   - `Progress::Step { done, total, copied }` — a progress step; sent **only**
     when `Task::show_progress_bar` is set, to avoid extra chatter and repaints.
4. The finale is `Progress::Done(Result<SyncStats, String>)`.
5. The UI thread drains the channel in `process_events`: `Info` goes to the log
   of the `Log` tab (prefixed with the job name) and into the status caption,
   `Step` updates `done/total/copied` (the row's progress bar plus the counter
   in the tab title), `Done` writes the outcome.
6. Repaint frequency (`ctx.request_repaint()` from the worker thread): with the
   progress bar on — on every event (live, but more expensive); without it — no
   more often than once per 125 ms; `Done` is always handled immediately.

## Run progress

- The source of progress is the source file map: `total = src_files.len()`,
  `done` increases for every processed file (a copy, a skip, or a versioned
  replacement). `copied` is the current `stats.files_copied`.
- Display: a progress bar in the status column of the job's row
  (`egui::ProgressBar`, animated while `running`) and the `Log (N)` tab title
  during work.
- The `Task::show_progress_bar` setting (`#[serde(default)]`, so old `tasks.json`
  files load without migration) is enabled by a checkbox in the job form.

## Cancelling a run

- The “⏹ Stop” button in the row of a running job raises the flag from
  `BackupApp::cancels` (`Ordering::Relaxed`) and marks `TaskStatus::stopping`
  (the “⏳ Stopping…” status). The worker thread holds its own `Arc`, so the flag
  outlives the UI.
- The engine checks the flag through `check_cancel()`: at the start of the run,
  in the tree walks (`fs_walk`, `ftp_walk`, `ftp_list_dirs`), in the deletion
  loops (`fs_delete_all`, `ftp_delete_all`) and before every file (`copy_one`,
  the `KeepVersions` loop). A file that has been started is always finished —
  the engine never breaks an FTP/SMB transfer mid-file.
- A stop is returned as `Err(sync::STOP_MESSAGE)`; the UI distinguishes a stop
  from a real error by that text: `last_ok` stays `None`, the status is
  “⏹ Stopped”, the log says “stopped by the user (processed N of M)”, and the
  progress bar keeps the value reached.
- `Progress::Done` is sent in any case, so the `cancels` entry is removed in
  `process_events`. Deleting a job that has not finished also raises the flag
  and drops it from the map.

## Schedule, tray and background threads

Besides the UI thread and the synchronization threads, the application has three
service threads (all are `std::thread` and stop together with the process):

| Thread | Created by | What it does |
|---|---|---|
| scheduler | `spawn_scheduler` in `BackupApp::new` | sleeps `SCHEDULER_TICK` (20 s), compares `now` with `next_due` of the `SchedMap` snapshot and **itself** starts a run via `spawn_worker` |
| tray events | `spawn_tray_events` | blocking `MenuEvent::receiver().recv()` → `UiMsg::TrayMenu` + `request_repaint()` |
| synchronization | `spawn_worker` (one per run) | `sync::run_sync` with a cancellation flag |

Shared state is three `Arc<Mutex<HashMap<..>>>`: `cancels` (cancellation flags),
`schedule` (the schedule snapshots `SchedEntry { task, next_due, catchup }`) and
`retries` (the retry queue `RetryEntry { task, attempt, due }`).
The UI refreshes the snapshot in `refresh_scheduler()` from `persist()`, i.e.
after any change to the job list; if the schedule is unchanged the already
computed `next_due` is kept, and an unfinished catch-up (`catchup`) is always
preserved.

Why the scheduler starts jobs itself instead of asking the UI: with a hidden
window repaints are rare and `update()` cannot be relied on — the schedule must
fire from the tray too. The UI only receives `UiMsg::Started` to show “running”
and write a log line.

Protection against overlapping runs: if a job still has a live cancellation
flag in `cancels` (the run has not finished), the scheduler moves `next_due` by
a minute and does not start a second run. The reference point is always “from
the current moment”, so waking the system does not produce a pile of overdue
runs.

**Closing the window and the tray** (eframe 0.29): the `App` trait has no
`on_close_event` hook, so the documented 0.29 approach is used — in `update()`
check `ctx.input(|i| i.viewport().close_requested())` and answer with
`ViewportCommand::CancelClose` + `Visible(false)` (`BackupApp::handle_window_close`).
Opening back is `Visible(true)` + `Focus`. `quitting` distinguishes “really
exit” from minimizing, and `exiting` tells the tray thread that the UI is
already handling the exit (otherwise, after 2 s, it ends the process itself —
without that “Exit” would not work with a hidden window). The icon and its menu
are created on the UI thread (a tray-icon requirement: it needs a window event
loop); the repository has no `.ico` — the 32×32 image is generated in
`tray_image()`.

**Verified experimentally**: while the window is hidden (`Visible(false)`), winit
does not emit `RedrawRequested` (Windows does not send `WM_PAINT` for an
invisible window), i.e. `update()` is not called at all. Two consequences, both
accounted for in the code:

1. viewport commands (`Visible(true)`, `Focus`) issued from a hidden window are
   not applied — that is why “Open” in the tray menu calls Win32
   `ShowWindow(SW_RESTORE)` + `SetForegroundWindow` (`show_main_window`, the
   window is found by its title and checked for process ownership). Without
   that, bringing the window back would be impossible;
2. the worker thread must release `cancels` itself: `Done` is drained only in
   `process_events`, and while the window is hidden the “job is busy” flag would
   stay forever — the scheduler would stop starting that job. The cleanup is at
   the end of the worker thread.

The UI channel is additionally protected from growing: while the window is
hidden, `Progress::Info` lines are dropped once the channel is longer than
`UI_CHANNEL_LIMIT` (`Done` outcomes and `Step` events are kept). The log and the
table statuses catch up after the window returns — nothing is lost, messages
just sit in the channel.

**Autostart**: `src/autostart.rs` calls `reg.exe` (CREATE_NO_WINDOW) for
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\BackupScheduler`; there are
no third-party registry crates. The installer task `autostart` writes the same
value under `HKA` (HKLM in the “for all users” mode).

**Single instance**: `src/single_instance.rs` takes the named mutex
`Local\BackupScheduler.SingleInstance` (`CreateMutexW`) at the very start of
`main`. If it is already held, the second process creates neither a window nor a
tray icon: it raises the window of the running process (`FindWindowW` by
`app::WINDOW_TITLE` + `ShowWindow(SW_RESTORE)` + `SetForegroundWindow`), and if
the window has not appeared yet it shows a `MessageBoxW` and exits with code 0.
Without this limit two processes would write to one `tasks.json` (run outcomes,
run dates) and duplicate scheduled runs. A mutex was chosen over a lock file
because it disappears with the process: neither a crash nor “End task” leaves a
blocker behind, and the check is atomic.

## Run outcomes and schedule policies (v0.3)

**Saving outcomes.** `Task` has three `#[serde(default)]` fields: `last_run`
(a `%d.%m.%Y %H:%M` string), `last_ok` (`Option<bool>`) and `last_summary`
(the statistics, the error text, or “stopped”). They are written:

- in `mark_started` — the start date, and the previous `last_ok`/`last_summary`
  are reset so an old outcome is never shown as the current one;
- in `process_events` on `Progress::Done` — the result and the outcome.

`persist()` is called afterwards, so the “Last run” column survives closing the
application. On load (`BackupApp::new`) these fields initialize `statuses` (the
`running`/`done` flags stay empty — there is no run). The job form has no such
fields, so `apply_draft` carries them over from the existing job when replacing
it wholesale (`TaskDraft::build` returns `None`).

**Policies in `Schedule`** (all with `#[serde(default)]`, old files load without
migration and the default values reproduce v0.2 behaviour):

| Field | Values | Where it is enforced |
|---|---|---|
| `on_missed` | `Skip` / `RunOnceOnStart` | `BackupApp::queue_missed_runs()` at startup: if `Schedule::missed_slot(now, last_run)` returned a moment, `SchedMap` gets an entry with `next_due = now` and `catchup = true` (`refresh_scheduler` must not recompute it, otherwise editing the job would cancel the catch-up) |
| `on_busy` | `Postpone` / `Skip` | the scheduler thread: `Postpone` shifts `next_due` by a minute, `Skip` keeps the already recomputed `next_run(now)` |
| `retries`, `retry_after_minutes` | 0..`MAX_RETRIES` (10), pause 1 minute..1 day | the worker thread decides whether a retry is needed, the scheduler thread executes it |

`Schedule::missed_slot` and `Schedule::retry_plan` are pure functions (the
model) and are covered by tests; the scheduler thread only calls them.

**The retry queue `RetryMap`** (`Arc<Mutex<HashMap<Uuid, RetryEntry>>>`,
`RetryEntry { task, attempt, due }`). The reason the worker thread maintains it:
`run_sync` returns the outcome only in `Progress::Done`, and `process_events` is
not called at all while the window is hidden (see above) — the scheduler would
never learn about the failure. So the worker:

1. remembers `failed` from `Progress::Done(Err(..))`, telling a stop apart by
   `sync::STOP_MESSAGE` (a stop is not retried);
2. via `schedule.retry_plan(attempt + 1, now)` puts an entry into `RetryMap`, or
   removes it on success.

On every tick the scheduler thread takes entries with `due <= now` (if the job is
busy it moves the entry by a minute) and calls `spawn_worker(..., attempt)`. A
manual run (`run_task`) and deleting a job clear the queue. Attempt numbers and
the pause are written to the log (`UiMsg::Progress::Info` and
`UiMsg::Started { note }`).

**Limitation**: retry bookkeeping deliberately lives in process memory. Closing
the application loses an unfinished queue; retries that survive a restart need a
separate state structure (see Planned.md).

## The `bsctl` console and cross-process cooperation (v0.4)

The program and the console utility are two executables over one core
(`src/lib.rs`): `backup_scheduler.exe` (window, tray, scheduler) and
`bsctl.exe` (commands for scripts and AI agents). The split is not only about
the weight of eframe: the release GUI is built with `windows_subsystem = "windows"`
and would print to stdout “into the void”, and `single_instance::acquire()` is
needed only by the window — `bsctl` does not take it.

A job run is possible in only one process, so the state lives in files in the
data directory:

| File / mechanism | Purpose |
|---|---|
| `tasks.json` | jobs; modified through `storage::edit_tasks` (lock + atomic write) |
| `runs.json` | run snapshot: `pid`, source (`gui`/`cli`), start time, heartbeat, progress, outcome |
| `runs\stops\<uuid>.stop` | a stop request for a run owned by another process |
| `Local\BackupScheduler.TasksLock` / `.RunsLock` | cross-process mutexes for the “read → modify → write” window |
| `std::sync::Mutex` in `ipc.rs` | the same for threads of one process: a named Windows mutex is reentrant for its owner, so on its own it does not separate threads |

The owner of a run creates `runs::ActiveRun::start(task, source, cancel)`: it
writes the record, spawns the heartbeat thread, and turns an appearing stop file
into the `cancel` flag — that is how “⏹ Stop” in the window stops a console run
and vice versa (`sync::check_cancel` only reads the flag). A record counts as
active while its heartbeat is fresher than `STALE_AFTER_SECS`, so a process
killed in Task Manager does not leave a job “busy” forever.

The GUI reconciles with disk every `DISK_POLL` (2 s) (`sync_with_disk`): console
edits appear in the table, and a console run is visible in the status column.
The schedule and the retry queue stay in the GUI process: `bsctl` changes the
schedule settings in the file but does not start jobs by the clock itself.

## Key decisions

- **SMB without third-party crates**: Windows proxies UNC paths through its
  redirector, so `std::fs` works with `\\host\share` directly; authorization is
  the standard `net use` command with CREATE_NO_WINDOW.
- **One FTP session per run**: `Option<&mut FtpStream>` is threaded through the
  operations; the current directory is the endpoint root, all relative paths use
  `/`.
- **Versioning (algorithm 3)**: the old file in the destination is renamed to
  `name.YYYYMMDD-HHMMSS.ext`, then the new version is written.
- **Atomic `tasks.json` saving** (write to `.tmp` + rename) protects against an
  interrupted write.
- **Two executables over one library**: the GUI and the console reuse the model,
  the storage and the engine without duplication and differ only in their entry
  points — otherwise the console commands would have to be maintained
  separately.
- **“Is the run alive” is decided by the heartbeat, not by process liveness**:
  the `runs.json` record is refreshed by the heartbeat thread and goes stale
  after `STALE_AFTER_SECS`, so a killed process does not block a job (a
  per-process lock file would require checking the PID and permissions on it).
- **Tabs without new dependencies**: in egui 0.29 `TabPanel` was moved into the
  third-party `egui_dock`, so the tab bar is built by hand from
  `ui.selectable_value` + a `match` on the content.
- **Progress is off by default**: extra events and repaints for every file
  noticeably slow down work on large trees, so progress steps are sent only on
  the user's request (see “Run progress”).

## Extension points

- cron expressions in `Schedule` (today there are three fixed types: daily,
  interval, weekdays) — a new `ScheduleKind` variant plus a branch in
  `next_run()` is enough.
- Separate Windows scheduler tasks (`schtasks`) to work without the application
  running.
- FTPS/TLS: `suppaftp` supports `into_secure` (the native-tls feature).
- Streaming large files: `retr_as_stream`/`put_with_stream` instead of a buffer.
- Byte-based progress (more accurate for files of different sizes): the byte
  counts are already in the source map → extend `Progress::Step` with
  `bytes_done` / `bytes_total`.
- Clearing progress in `CleanThenCopy`: today the deletion is a single step and
  is not counted in `done`.
