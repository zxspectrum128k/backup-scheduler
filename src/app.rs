//! The main application window (egui/eframe).

use backup_scheduler::autostart;
use backup_scheduler::lang::{self, t, tf, Lang};
use backup_scheduler::models::{BusyPolicy, MissedRunPolicy, Task, STAMP_FORMAT};
use backup_scheduler::{runs, storage, sync};
use backup_scheduler::sync::Progress;
use backup_scheduler::WINDOW_TITLE;
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use crate::draft::{DraftAction, TaskDraft};
use eframe::egui;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use uuid::Uuid;

/// How often the scheduler thread polls the schedules.
const SCHEDULER_TICK: Duration = Duration::from_secs(20);

/// How often the window compares itself with the data files: `bsctl.exe` may change
/// them (editing tasks, starting and stopping runs), and a hidden window produces no
/// frames of its own.
const DISK_POLL: Duration = Duration::from_secs(2);


/// The maximum number of undelivered messages in the UI channel.
///
/// While the window is hidden into the tray, no frames are drawn and the channel is
/// not drained, so journal lines have to be dropped — otherwise the memory would
/// grow with every run. We keep the counter ourselves: `std::sync::mpsc::Sender` has
/// no `len` method.
const UI_CHANNEL_LIMIT: usize = 4000;

/// The identifiers of the context menu items of the tray icon.
const TRAY_OPEN: &str = "tray.open";
const TRAY_QUIT: &str = "tray.quit";

/// An event from the synchronization worker thread, the scheduler or the tray.
enum UiMsg {
    /// The progress of a task.
    Progress { task_id: Uuid, progress: Progress },
    /// A task was started by the scheduler — the UI must show it as "running".
    /// `note` is an explanation for the journal ("scheduled autostart", "retry 1/2"),
    /// `stamp` is the start stamp `%d.%m.%Y %H:%M` produced by the source thread:
    /// with a hidden window the events are drained later, and `Local::now()` in the
    /// UI would show the time the window was opened instead of the real start.
    Started { task_id: Uuid, note: String, stamp: String },
    /// A menu item of the tray icon was chosen (`TRAY_OPEN` / `TRAY_QUIT`).
    TrayMenu(String),
}

/// The shared map of cancel flags: both the UI (the "Stop" button) and the scheduler
/// thread (autostart) write into it.
type CancelMap = Arc<Mutex<HashMap<Uuid, Arc<AtomicBool>>>>;

/// A schedule entry for the scheduler thread.
struct SchedEntry {
    /// A copy of the task as of the moment of calculation — the scheduler does not
    /// depend on the UI thread.
    task: Task,
    /// The absolute moment of the nearest run.
    next_due: DateTime<Local>,
    /// This is catching up a missed run (`MissedRunPolicy::RunOnceOnStart`): such an
    /// entry must not be recalculated when the task is edited.
    catchup: bool,
}

/// The snapshot of the active schedules shared with the scheduler thread.
type SchedMap = Arc<Mutex<HashMap<Uuid, SchedEntry>>>;

/// A planned retry of a run after an error.
struct RetryEntry {
    /// The task as of the moment of the failure.
    task: Task,
    /// The attempt number, starting from 1.
    attempt: u8,
    /// The moment when the retry must run.
    due: DateTime<Local>,
}

/// The retry queue shared by the UI thread, the worker thread and the scheduler.
///
/// The scheduler does not see the outcomes of runs (`Progress::Done` goes into the UI
/// channel, and with a hidden window `update()` is not called at all), so the worker
/// thread makes the decision about a retry, and the scheduler only executes the queue.
type RetryMap = Arc<Mutex<HashMap<Uuid, RetryEntry>>>;

/// The counter of undelivered messages of the UI channel (std has no `Sender::len`).
#[derive(Clone, Default)]
struct PendingCount(Arc<std::sync::atomic::AtomicUsize>);

impl PendingCount {
    fn queued(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    fn inc(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    /// The UI drained the channel to empty — the counter is zeroed.
    fn reset(&self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

/// The tab of the central window: the list of tasks or the copy log.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Tasks,
    Log,
}

/// The width of the task name column (the text is truncated, the full one is in the
/// tooltip).
const COL_NAME: f32 = 130.0;
/// The width of the path columns: without the limit the table would spread wider than
/// the window.
const COL_PATH: f32 = 170.0;
/// The width of the algorithm column.
const COL_ALGO: f32 = 160.0;
/// The width of the last run date column.
const COL_LAST: f32 = 110.0;
/// The minimum width of the actions column — so that the buttons do not "jump".
const COL_ACTIONS: f32 = 190.0;
/// The minimum width of the status column.
const COL_STATUS: f32 = 200.0;
/// The height of a line of text in the table (for `add_sized`).
const ROW_HEIGHT: f32 = 20.0;

/// The maximum number of lines kept in the copy log.
const LOG_LIMIT: usize = 2000;

/// The state of a task in the UI.
#[derive(Clone, Debug, Default)]
pub struct TaskStatus {
    pub running: bool,
    pub message: String,
    pub last_run: Option<String>,
    pub last_summary: Option<String>,
    pub last_ok: Option<bool>,
    /// Files handled in the current (or the last) run.
    pub done: usize,
    /// Total files in the source — the denominator of the progress bar.
    pub total: usize,
    /// Files copied in the current (or the last) run.
    pub copied: usize,
    /// Stopping the current run was requested (the "⏹ Stop" button).
    pub stopping: bool,
    /// The last run was stopped by the user.
    pub stopped: bool,
}

pub struct BackupApp {
    tasks: Vec<Task>,
    statuses: HashMap<Uuid, TaskStatus>,
    /// The cancel flags of the running tasks: the worker thread checks them between
    /// the files (`sync::run_sync`).
    cancels: CancelMap,
    /// The active schedules (shared with the scheduler thread).
    schedule: SchedMap,
    /// The retry queue after an error (shared with the scheduler).
    retries: RetryMap,
    draft: Option<TaskDraft>,
    pending_delete: Option<Uuid>,
    tx: Sender<UiMsg>,
    rx: Receiver<UiMsg>,
    /// How many messages of the UI channel are still unparsed (protection against the
    /// channel growing).
    pending: PendingCount,
    log: Vec<String>,
    save_error: Option<String>,
    tab: Tab,
    /// The interface language — a mirror of `lang::current()`. The switcher in the
    /// header needs it (`egui` compares the widget value with the current one), while
    /// the threads of the process are told what to say by the global `lang` catalog.
    lang: Lang,
    /// The icon in the system tray (`None` — it could not be created, the window
    /// closes as usual).
    tray: Option<tray_icon::TrayIcon>,
    /// The window is hidden into the tray.
    hidden: bool,
    /// The user chose "Exit": we do not cancel closing the window.
    quitting: bool,
    /// The application is finishing — the tray thread no longer has to exit on its
    /// own.
    exiting: Arc<AtomicBool>,
    /// The "About" window is open.
    about_open: bool,
    /// The autostart state in the registry (the current user).
    autostart: bool,
    /// The error of turning the autostart on/off.
    autostart_error: Option<String>,
    /// The time of the last write of `tasks.json` that we ourselves see: it is how
    /// the window notices the edits made from the console (`bsctl task add|edit|rm`).
    tasks_mtime: Option<SystemTime>,
    /// When the data files were last compared with (`DISK_POLL`).
    last_disk_check: Instant,
}


impl BackupApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::setup_fonts(&cc.egui_ctx);
        let tasks = storage::load();
        let (tx, rx) = channel();
        let cancels: CancelMap = Arc::new(Mutex::new(HashMap::new()));
        let schedule: SchedMap = Arc::new(Mutex::new(HashMap::new()));
        let retries: RetryMap = Arc::new(Mutex::new(HashMap::new()));
        let exiting = Arc::new(AtomicBool::new(false));
        let pending = PendingCount::default();

        // The "last run" column comes from the task: otherwise, after closing the
        // application, the column would again show "never launched" although the runs
        // did happen (including those started by the scheduler from the tray).
        let mut statuses: HashMap<Uuid, TaskStatus> = HashMap::new();
        for task in &tasks {
            if task.last_run.is_none() && task.last_ok.is_none() && task.last_summary.is_none() {
                continue;
            }
            statuses.insert(
                task.id,
                TaskStatus {
                    last_run: task.last_run.clone(),
                    last_ok: task.last_ok,
                    last_summary: task.last_summary.clone(),
                    ..Default::default()
                },
            );
        }

        let app = Self {
            tasks,
            statuses,
            cancels: cancels.clone(),
            schedule: schedule.clone(),
            retries: retries.clone(),
            draft: None,
            pending_delete: None,
            tx: tx.clone(),
            rx,
            pending: pending.clone(),
            log: Vec::new(),
            save_error: None,
            tab: Tab::Tasks,
            lang: lang::current(),
            tray: build_tray(),
            hidden: false,
            quitting: false,
            exiting: exiting.clone(),
            about_open: false,
            autostart: autostart::is_enabled(),
            autostart_error: None,
            tasks_mtime: storage::tasks_mtime(),
            last_disk_check: Instant::now(),
        };
        app.refresh_scheduler();
        app.queue_missed_runs();
        spawn_scheduler(schedule, cancels, retries, tx.clone(), cc.egui_ctx.clone(), pending);
        spawn_tray_events(tx, cc.egui_ctx.clone(), exiting);
        app
    }

    /// Load the Windows system font (Segoe UI) — correct Cyrillic.
    fn setup_fonts(ctx: &egui::Context) {
        let mut fonts = egui::FontDefinitions::default();
        for path in ["C:\\Windows\\Fonts\\segoeui.ttf", "C:\\Windows\\Fonts\\arial.ttf"] {
            if let Ok(data) = std::fs::read(path) {
                fonts.font_data.insert(
                    "system".to_owned(),
                    egui::FontData::from_owned(data),
                );
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    if let Some(list) = fonts.families.get_mut(&family) {
                        list.insert(0, "system".to_owned());
                    }
                }
                break;
            }
        }
        ctx.set_fonts(fonts);
    }

    fn now() -> String {
        Local::now().format("%H:%M:%S").to_string()
    }

    /// The timestamp of the last run for the table column and for `tasks.json`
    /// (unlike `now()` — with the date: tasks may run once a week).
    fn stamp_now() -> String {
        Local::now().format(STAMP_FORMAT).to_string()
    }

    /// Parse a stamp from `Task::last_run` (`None` — the field is empty or damaged).
    fn parse_stamp(text: &str) -> Option<DateTime<Local>> {
        NaiveDateTime::parse_from_str(text.trim(), STAMP_FORMAT)
            .ok()
            .and_then(|naive| Local.from_local_datetime(&naive).earliest())
    }

    fn push_log(&mut self, line: String) {
        self.log.push(format!("[{}] {line}", Self::now()));
        if self.log.len() > LOG_LIMIT {
            let excess = self.log.len() - LOG_LIMIT;
            self.log.drain(..excess);
        }
    }

    fn process_events(&mut self, ctx: &egui::Context) {
        let mut lines: Vec<String> = Vec::new();
        let mut finished: Vec<Uuid> = Vec::new();
        let mut started: Vec<Uuid> = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            // The messages of the scheduler and of the tray menu have nothing to do
            // with the progress — they are handled immediately.
            let UiMsg::Progress { task_id, progress } = msg else {
                match msg {
                    UiMsg::Started { task_id, note, stamp } => {
                        if let Some(name) =
                            self.tasks.iter().find(|t| t.id == task_id).map(|t| t.name.clone())
                        {
                            self.mark_started(task_id, &note, &stamp);
                            started.push(task_id);
                            lines.push(tf("log.started", &[("note", &note), ("name", &name)]));
                        }
                    }
                    UiMsg::TrayMenu(id) => self.on_tray_menu(&id, ctx),
                    UiMsg::Progress { .. } => {}
                }
                continue;
            };
            let prefix = self
                .tasks
                .iter()
                .find(|t| t.id == task_id)
                .map(|t| format!("«{}» ", t.name))
                .unwrap_or_default();
            let st = self.statuses.entry(task_id).or_default();
            match progress {
                Progress::Info(msg) => {
                    st.message = msg.clone();
                    lines.push(format!("{prefix}{msg}"));
                }
                Progress::Step { done, total, copied } => {
                    st.done = done;
                    st.total = total;
                    st.copied = copied;
                }
                Progress::Done(Ok(stats)) => {
                    let summary = sync::summary_text(&stats);
                    st.running = false;
                    st.stopping = false;
                    st.stopped = false;
                    st.last_ok = Some(true);
                    st.last_summary = Some(summary.clone());
                    st.message = t("status.ready");
                    st.copied = stats.files_copied;
                    if st.total > 0 {
                        st.done = st.total;
                    }
                    let done_note = tf("log.done_ok", &[("summary", &summary)]);
                    lines.push(format!("{prefix}{done_note}"));
                    finished.push(task_id);
                }
                Progress::Done(Err(err)) => {
                    st.running = false;
                    st.stopping = false;
                    let handled = if st.total > 0 {
                        tf("run.handled", &[("done", &st.done.to_string()), ("total", &st.total.to_string())])
                    } else {
                        String::new()
                    };
                    if err == sync::STOP_MESSAGE {
                        st.stopped = true;
                        st.last_ok = None;
                        st.last_summary = Some(tf("run.stopped_with", &[("handled", &handled)]));
                        st.message = t("status.stopped");
                        let note = tf("log.stopped_by_user", &[("handled", &handled)]);
                        lines.push(format!("{prefix}{note}"));
                    } else {
                        st.stopped = false;
                        st.last_ok = Some(false);
                        st.last_summary = Some(err.clone());
                        st.message = tf("status.error_prefix", &[("error", &err)]);
                        let note = tf("log.error", &[("error", &err)]);
                        lines.push(format!("{prefix}{note}"));
                    }
                    finished.push(task_id);
                }
            }
        }
        if let Ok(mut cancels) = self.cancels.lock() {
            for id in &finished {
                cancels.remove(id);
            }
        }
        // The outcomes of runs (and the very fact of a start) are written into the
        // tasks and saved into the file: otherwise, after closing the application, the
        // "last run" column would be empty again.
        if !finished.is_empty() || !started.is_empty() {
            for id in &finished {
                let Some(st) = self.statuses.get(id) else { continue };
                if let Some(task) = self.tasks.iter_mut().find(|t| t.id == *id) {
                    task.last_run = st.last_run.clone();
                    task.last_ok = st.last_ok;
                    task.last_summary = st.last_summary.clone();
                }
            }
            self.persist();
        }
        // The channel is drained to empty — reset the counter of the waiting ones.
        self.pending.reset();
        for line in lines {
            self.push_log(line);
        }
    }

    fn run_task(&mut self, task_id: Uuid, ctx: &egui::Context) {
        let Some(task) = self.tasks.iter().find(|t| t.id == task_id).cloned() else {
            return;
        };
        // The console may be running the task (`bsctl task run`): a second run of the
        // same task would write into the same destination in parallel with the first.
        if let Some(run) = runs::active(task_id) {
            let st = self.statuses.entry(task_id).or_default();
            st.running = true;
            st.message = run.progress_text();
            self.push_log(tf(
                "log.busy",
                &[
                    ("name", &task.name),
                    ("source", &run.source),
                    ("started", &run.started_at),
                ],
            ));
            return;
        }
        // A manual run cancels the retries planned for this task.
        if let Ok(mut map) = self.retries.lock() {
            map.remove(&task_id);
        }
        let manual = t("run.manual");
        self.mark_started(task_id, &manual, &Self::stamp_now());
        self.push_log(tf("log.run_started", &[("name", &task.name)]));
        self.persist();
        spawn_worker(task, &self.tx, ctx, &self.cancels, &self.retries, &self.pending, 0);
    }

    /// Mark the start of a run in the UI (the button or the scheduler).
    ///
    /// Updates both the task (`last_run`) and the state in the table; the previous
    /// outcome is erased so that the result of the past run cannot be shown while the
    /// current one is working.
    fn mark_started(&mut self, task_id: Uuid, message: &str, stamp: &str) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            task.last_run = Some(stamp.to_string());
            task.last_ok = None;
            task.last_summary = None;
        }
        let st = self.statuses.entry(task_id).or_default();
        st.running = true;
        st.message = message.to_string();
        st.last_run = Some(stamp.to_string());
        st.last_ok = None;
        st.last_summary = None;
        st.done = 0;
        st.total = 0;
        st.copied = 0;
        st.stopping = false;
        st.stopped = false;
    }

    /// Put the catch-ups of the missed runs (`MissedRunPolicy::RunOnceOnStart`) into
    /// the schedule snapshot — called once at the start.
    ///
    /// There will be exactly one run even if several moments were missed: the entry
    /// appears only when the previous run was earlier than the missed slot.
    fn queue_missed_runs(&self) {
        let Ok(mut map) = self.schedule.lock() else { return };
        let now = Local::now();
        for task in self.tasks.iter().filter(|t| t.schedule.enabled) {
            if task.schedule.on_missed != MissedRunPolicy::RunOnceOnStart {
                continue;
            }
            if map.get(&task.id).is_some_and(|e| e.catchup) {
                continue;
            }
            let last_run = task.last_run.as_deref().and_then(Self::parse_stamp);
            if task.schedule.missed_slot(now, last_run).is_none() {
                continue;
            }
            map.insert(task.id, SchedEntry { task: task.clone(), next_due: now, catchup: true });
        }
    }

    /// Recalculate the schedule snapshot for the scheduler thread.
    ///
    /// Called after any edit of the task list. An already calculated run moment is
    /// kept if the schedule itself did not change — otherwise editing a task field
    /// would shift the autostart.
    fn refresh_scheduler(&self) {
        let Ok(mut map) = self.schedule.lock() else { return };
        let now = Local::now();
        map.retain(|id, entry| entry.task.schedule.enabled && self.tasks.iter().any(|t| t.id == *id));
        for task in self.tasks.iter().filter(|t| t.schedule.enabled) {
            // An unfinished catch-up is not recalculated: otherwise editing any task
            // field would cancel it.
            let kept = map
                .get(&task.id)
                .filter(|e| e.task.schedule == task.schedule && (e.catchup || e.next_due > now))
                .map(|e| (e.next_due, e.catchup));
            match kept.or_else(|| task.schedule.next_run(now).map(|when| (when, false))) {
                Some((next_due, catchup)) => {
                    map.insert(task.id, SchedEntry { task: task.clone(), next_due, catchup });
                }
                None => {
                    map.remove(&task.id);
                }
            }
        }
    }

    /// The "next run" notes for the task table (from the schedule snapshot).
    fn next_runs(&self) -> HashMap<Uuid, String> {
        let Ok(map) = self.schedule.lock() else { return HashMap::new() };
        map.iter()
            .map(|(id, e)| {
                let when = if e.catchup { t("next.now") } else { e.next_due.format("%d.%m %H:%M").to_string() };
                (*id, when)
            })
            .collect()
    }

    fn persist(&mut self) {
        match storage::save(&self.tasks) {
            Ok(()) => {
                self.save_error = None;
                // Our own write must not look like "changed from the outside".
                self.tasks_mtime = storage::tasks_mtime();
            }
            Err(e) => self.save_error = Some(e),
        }
        self.refresh_scheduler();
    }

    /// Compare with the data files once per `DISK_POLL`.
    ///
    /// This is needed so that working with the console does not look like an
    /// "invisible hand": task edits made by `bsctl` appear in the table, and a run
    /// started from the console shows up in the status column just like our own one.
    fn sync_with_disk(&mut self) {
        if self.last_disk_check.elapsed() < DISK_POLL {
            return;
        }
        self.last_disk_check = Instant::now();

        // 1. Foreign runs (started by `bsctl task run`). Our own tasks are left
        //    alone: their state is driven by the `UiMsg::Progress` channel.
        for record in runs::load() {
            if record.pid == std::process::id() || !record.is_active() {
                continue;
            }
            if self.cancels.lock().map(|m| m.contains_key(&record.task_id)).unwrap_or(false) {
                continue;
            }
            let st = self.statuses.entry(record.task_id).or_default();
            st.running = true;
            st.stopping = runs::stop_requested(record.task_id);
            st.message = record.progress_text();
            st.done = record.done;
            st.total = record.total;
            st.copied = record.copied;
        }

        // 2. Edits of `tasks.json` from the outside.
        if storage::tasks_mtime() != self.tasks_mtime {
            self.reload_tasks();
        }
    }

    /// Re-read the tasks after an external edit, keeping the states of the table.
    ///
    /// Writes into the journal only when the task settings themselves changed: the
    /// updates of "last run / outcome" (done both by the console and by our worker
    /// thread) must not look to the user like an outside interference.
    fn reload_tasks(&mut self) {
        let loaded = storage::load();
        let signature = |tasks: &[Task]| -> Vec<String> {
            tasks
                .iter()
                .map(|t| {
                    format!(
                        "{}|{}|{}|{}|{:?}|{:?}",
                        t.id,
                        t.name,
                        t.source.display(),
                        t.destination.display(),
                        t.algorithm,
                        t.schedule
                    )
                })
                .collect()
        };
        let changed = signature(&loaded) != signature(&self.tasks);
        self.tasks = loaded;
        self.statuses.retain(|id, _| self.tasks.iter().any(|t| t.id == *id));
        self.tasks_mtime = storage::tasks_mtime();
        self.refresh_scheduler();
        if changed {
            self.push_log(tf(
                "log.tasks_reloaded",
                &[("count", &self.tasks.len().to_string())],
            ));
        }
    }


    fn apply_draft(&mut self) {
        let Some(draft) = self.draft.as_ref() else { return };
        let Ok(task) = draft.build() else { return };
        match draft.id {
            Some(id) => {
                if let Some(existing) = self.tasks.iter_mut().find(|t| t.id == id) {
                    // The information about the last run is not part of the form —
                    // carry it over from the existing task.
                    let last_run = existing.last_run.clone();
                    let last_ok = existing.last_ok;
                    let last_summary = existing.last_summary.clone();
                    *existing = Task { last_run, last_ok, last_summary, ..task };
                }
            }
            None => self.tasks.push(task),
        }
        self.persist();
        self.draft = None;
    }
}

impl eframe::App for BackupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_events(ctx);
        self.sync_with_disk();
        self.handle_window_close(ctx);
        if self.hidden {
            // While the window is hidden, frames are usually not drawn — the schedule
            // and the tray menu are handled by separate threads. This repaint is only
            // a safety net: if the shell does issue a redraw, the state updates
            // faster.
            ctx.request_repaint_after(Duration::from_millis(500));
        }

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Backup Scheduler");
                ui.separator();
                if ui.button(t("header.add_task")).clicked() {
                    self.draft = Some(TaskDraft::default());
                }
                if ui.button(t("header.about")).clicked() {
                    self.about_open = true;
                }
                if let Some(err) = &self.save_error {
                    let text = tf("header.save_error", &[("error", err)]);
                    ui.colored_label(egui::Color32::from_rgb(220, 80, 80), text);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(err) = &self.autostart_error {
                        ui.colored_label(egui::Color32::from_rgb(220, 80, 80), err);
                    }
                    let mut autostart_on = self.autostart;
                    let toggle = ui
                        .checkbox(&mut autostart_on, t("header.autostart"))
                        .on_hover_text(t("header.autostart_hint"));
                    if toggle.changed() {
                        self.set_autostart(autostart_on);
                    }
                    ui.separator();
                    // The language switcher: a name is always shown in the language of
                    // its own translation, so the list is understandable in any
                    // language.
                    let hint = t("header.language_hint");
                    for candidate in Lang::ALL {
                        let selected = ui
                            .selectable_value(&mut self.lang, *candidate, candidate.label())
                            .on_hover_text(hint.clone());
                        if selected.changed() {
                            self.set_language(*candidate);
                        }
                    }
                    ui.separator();
                    ui.label(t("header.tagline"));
                });
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let log_title = self.log_tab_title();
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Tasks, t("tab.tasks"));
                ui.selectable_value(&mut self.tab, Tab::Log, log_title);
            });
            ui.separator();

            let tab = self.tab;
            match tab {
                Tab::Tasks => {
                    if self.tasks.is_empty() {
                        ui.centered_and_justified(|ui| {
                            ui.label(t("tasks.empty"));
                        });
                    } else {
                        // The horizontal scroll area is a must: long
                        // source/destination paths spread the table wider than the
                        // window, and without it the "▶ Run" button would go past the
                        // right edge.
                        egui::ScrollArea::both()
                            .id_salt("tasks_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                self.tasks_table(ui);
                            });
                    }
                }
                Tab::Log => self.log_view(ui),
            }
        });

        self.draft_window(ctx);
        self.about_window(ctx);
    }
}

impl BackupApp {
    /// The window cross: hide the application into the tray so that the schedule keeps
    /// working. The application closes completely from the icon menu ("Exit") or when
    /// the icon could not be created.
    fn handle_window_close(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if self.quitting || self.tray.is_none() {
            self.exiting.store(true, Ordering::Relaxed);
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        self.hidden = true;
        let running = self.statuses.values().filter(|s| s.running).count();
        let suffix = if running > 0 {
            tf("log.hidden_running", &[("count", &running.to_string())])
        } else {
            String::new()
        };
        self.push_log(tf("log.hidden_to_tray", &[("suffix", &suffix)]));
    }

    /// The reaction to the items of the context menu of the tray icon.
    fn on_tray_menu(&mut self, id: &str, ctx: &egui::Context) {
        if id == TRAY_QUIT {
            self.quitting = true;
            self.exiting.store(true, Ordering::Relaxed);
            // Remove the icon before closing the window so that it does not "hang"
            // there.
            if let Some(tray) = self.tray.take() {
                let _ = tray.set_visible(false);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.hidden = false;
        }
    }

    /// Turn the autostart on/off; on error, roll the switcher back.
    fn set_autostart(&mut self, enable: bool) {
        match autostart::set_enabled(enable) {
            Ok(()) => {
                self.autostart = enable;
                self.autostart_error = None;
                self.push_log(if enable { t("log.autostart_on") } else { t("log.autostart_off") });
            }
            Err(e) => {
                self.autostart = !enable;
                self.autostart_error = Some(e);
            }
        }
    }

    /// Change the interface language: apply it to the whole process and remember it in
    /// `settings.json` so that the next start begins with the same language.
    fn set_language(&mut self, lang: Lang) {
        self.lang = lang;
        lang::set(lang);
        self.save_error = storage::save_settings(&storage::Settings { lang: Some(lang) }).err();
    }

    /// The "About" window: version, authorship, the location of the task file.
    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let mut open = true;
        egui::Window::new(t("about.title"))
            .id(egui::Id::new("about_window"))
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Backup Scheduler");
                    let version = tf("about.version", &[("version", env!("CARGO_PKG_VERSION"))]);
                    ui.label(version);
                });
                ui.separator();
                ui.label(t("about.tagline"));
                ui.label(t("about.by_hand"));
                ui.add_space(6.0);
                let author = tf("about.author", &[("author", env!("CARGO_PKG_AUTHORS"))]);
                ui.label(author);
                ui.label(t("about.ai"));
                let license = tf("about.license", &[("license", env!("CARGO_PKG_LICENSE"))]);
                ui.label(license);
                ui.label(egui::RichText::new(t("about.disclaimer")).small());
                if let Some(path) = eula_file() {
                    let text = tf("about.eula", &[("path", &path.display().to_string())]);
                    ui.label(egui::RichText::new(text).small().weak());
                }
                ui.add_space(6.0);
                let tasks_path = tf("about.tasks_file", &[("path", &storage::tasks_file().display().to_string())]);
                ui.label(egui::RichText::new(tasks_path).small().weak());
                ui.add_space(4.0);
                if ui.button(t("about.copy_email")).clicked() {
                    ctx.copy_text("arthur@osipyan.ru".to_string());
                }
            });
        self.about_open = open;
    }

    /// The task table with the "Run", "Stop", "Edit" and "Delete" buttons.
    fn tasks_table(&mut self, ui: &mut egui::Ui) {
        let next_runs = self.next_runs();
        let mut run_ids: Vec<Uuid> = Vec::new();
        let mut stop_ids: Vec<Uuid> = Vec::new();
        let mut edit_id: Option<Uuid> = None;
        let mut delete_id: Option<Uuid> = None;

        egui::Grid::new("tasks_grid")
            .num_columns(7)
            .spacing([12.0, 10.0])
            .striped(true)
            .show(ui, |ui| {
                ui.strong(t("table.name"));
                ui.strong(t("table.source"));
                ui.strong(t("table.destination"));
                ui.strong(t("table.algorithm"));
                ui.strong(t("table.status"));
                ui.strong(t("table.last_run"));
                ui.strong(t("table.actions"));
                ui.end_row();

                for task in &self.tasks {
                    let st = self.statuses.get(&task.id).cloned().unwrap_or_default();

                    ui.add_sized([COL_NAME, ROW_HEIGHT], egui::Label::new(&task.name).truncate())
                        .on_hover_text(&task.name);
                    path_cell(ui, &task.source.display().to_string());
                    path_cell(ui, &task.destination.display().to_string());
                    ui.add_sized(
                        [COL_ALGO, ROW_HEIGHT],
                        egui::Label::new(task.algorithm.short_label()).truncate(),
                    );

                    // The status column.
                    ui.vertical(|ui| {
                        ui.set_min_width(COL_STATUS);
                        if st.running {
                            let label =
                                if st.stopping { t("status.stopping") } else { t("status.running") };
                            ui.colored_label(egui::Color32::from_rgb(230, 180, 60), label);
                        } else if st.stopped {
                            ui.colored_label(egui::Color32::from_rgb(200, 140, 60), t("status.stopped"));
                        } else if let Some(ok) = st.last_ok {
                            if ok {
                                ui.colored_label(egui::Color32::from_rgb(80, 180, 90), t("status.done"));
                            } else {
                                ui.colored_label(egui::Color32::from_rgb(220, 80, 80), t("status.error"));
                            }
                        } else {
                            ui.colored_label(egui::Color32::GRAY, t("status.never"));
                        }

                        // The progress bar — only if it is enabled in the task settings.
                        if task.show_progress_bar && st.total > 0 {
                            let fraction = (st.done.min(st.total) as f32) / (st.total as f32);
                            let text = tf(
                                "progress.files",
                                &[
                                    ("done", &st.done.min(st.total).to_string()),
                                    ("total", &st.total.to_string()),
                                ],
                            );
                            ui.add(egui::ProgressBar::new(fraction).text(text).animate(st.running));
                        }

                        // File names are not shown under the progress bar — the
                        // detailed progress of the copy is on the Log tab.
                        if !st.running || !task.show_progress_bar {
                            if st.running {
                                ui.label(egui::RichText::new(&st.message).small());
                            } else if let Some(summary) = &st.last_summary {
                                ui.label(egui::RichText::new(summary).small());
                            }
                        }

                        // The schedule: how often it runs and when the next run is.
                        if let Some(label) = task.schedule.short_label() {
                            let next = next_runs
                                .get(&task.id)
                                .map(|when| tf("schedule.next", &[("when", when)]))
                                .unwrap_or_default();
                            ui.label(
                                egui::RichText::new(format!("⏱ {label}{next}")).small().weak(),
                            );
                        }
                    });

                    let last_run = st.last_run.clone().unwrap_or_else(|| "—".to_string());
                    ui.add_sized([COL_LAST, ROW_HEIGHT], egui::Label::new(&last_run).truncate())
                        .on_hover_text(&last_run);

                    // The action buttons.
                    ui.horizontal(|ui| {
                        ui.set_min_width(COL_ACTIONS);
                        if st.running {
                            let stop = ui.button(t("action.stop")).on_hover_text(t("action.stop_hint"));
                            if stop.clicked() && !st.stopping {
                                stop_ids.push(task.id);
                            }
                        } else if ui.button(t("action.run")).clicked() {
                            run_ids.push(task.id);
                        }
                        if ui.button("✏").on_hover_text(t("action.edit_hint")).clicked() {
                            edit_id = Some(task.id);
                        }
                        if self.pending_delete == Some(task.id) {
                            if ui.button(t("action.delete_yes")).clicked() {
                                delete_id = Some(task.id);
                                self.pending_delete = None;
                            }
                            if ui.button(t("action.delete_no")).clicked() {
                                self.pending_delete = None;
                            }
                        } else {
                            if ui.button("🗑").on_hover_text(t("action.delete_hint")).clicked() {
                                self.pending_delete = Some(task.id);
                            }
                        }
                    });

                    ui.end_row();
                }
            });

        for id in &stop_ids {
            let flag = self.cancels.lock().ok().and_then(|m| m.get(id).cloned());
            if let Some(flag) = flag {
                flag.store(true, Ordering::Relaxed);
            }
            // The owner of the run in another process (`bsctl task run`) reads the very
            // same request — otherwise the button would work only with its own runs.
            runs::request_stop(*id);
            if let Some(st) = self.statuses.get_mut(id) {
                st.stopping = true;
                st.message = t("status.stopping_short");
            }
            let name = self.tasks.iter().find(|t| t.id == *id).map(|t| t.name.clone());
            if let Some(name) = name {
                self.push_log(tf("log.stop_requested", &[("name", &name)]));
            }
        }
        for id in run_ids {
            let ctx = ui.ctx().clone();
            self.run_task(id, &ctx);
        }
        if let Some(id) = edit_id {
            if let Some(task) = self.tasks.iter().find(|t| t.id == id) {
                self.draft = Some(TaskDraft::from_task(task));
            }
        }
        if let Some(id) = delete_id {
            // A running task is first asked to stop.
            let flag = self.cancels.lock().ok().and_then(|mut m| m.remove(&id));
            if let Some(flag) = flag {
                flag.store(true, Ordering::Relaxed);
            }
            runs::clear_stop(id);
            self.tasks.retain(|t| t.id != id);
            self.statuses.remove(&id);
            if let Ok(mut map) = self.retries.lock() {
                map.remove(&id);
            }
            self.persist();
        }
    }

    /// The title of the journal tab: `Log`, and while a task is running — `Log (N)`,
    /// where N is the number of copied files.
    fn log_tab_title(&self) -> String {
        let mut running = false;
        let mut copied = 0usize;
        for task in &self.tasks {
            if let Some(st) = self.statuses.get(&task.id) {
                if st.running {
                    running = true;
                    copied += st.copied;
                }
            }
        }
        if running {
            format!("Log ({copied})")
        } else {
            "Log".to_string()
        }
    }

    /// The "Log" tab: the detailed copy log of every task.
    fn log_view(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let title = tf("log.records", &[("count", &self.log.len().to_string())]);
            ui.strong(title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t("log.clear")).clicked() {
                    self.log.clear();
                }
            });
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for line in self.log.iter() {
                    ui.label(egui::RichText::new(line).small().monospace());
                }
            });
    }

    /// The window of the create/edit task form.
    fn draft_window(&mut self, ctx: &egui::Context) {
        if self.draft.is_none() {
            return;
        }
        let mut action = None;
        let mut open = true;
        let editing = self.draft.as_ref().map(|d| d.id.is_some()).unwrap_or(false);
        let title =
            if editing { t("draft.title_edit") } else { t("draft.title_new") };

        egui::Window::new(title)
            .id(egui::Id::new("draft_window"))
            .open(&mut open)
            .resizable(true)
            // The form of the network endpoints is wide: the fields are computed from
            // the available width, and `egui` remembers the window size
            // (`.id(...)` + the eframe persistence).
            .default_width(760.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
                    if let Some(draft) = self.draft.as_mut() {
                        action = draft.ui(ui);
                    }
                });
            });

        if !open {
            self.draft = None;
        } else if let Some(action) = action {
            match action {
                DraftAction::Save => self.apply_draft(),
                DraftAction::Cancel => self.draft = None,
            }
        }
    }
}

/// Start the synchronization worker thread.
///
/// Used both by the "▶ Run" button and by the scheduler thread: the run itself does
/// not depend on the UI thread, and the progress arrives into the window through the
/// channel.
fn spawn_worker(
    task: Task,
    tx: &Sender<UiMsg>,
    ctx: &egui::Context,
    cancels: &CancelMap,
    retries: &RetryMap,
    pending: &PendingCount,
    attempt: u8,
) {
    // The cancel flag: set by the "⏹ Stop" button.
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut map) = cancels.lock() {
        map.insert(task.id, cancel.clone());
    }

    let task_id = task.id;
    let tx = tx.clone();
    let ctx = ctx.clone();
    let cleanup = cancels.clone();
    let retry_map = retries.clone();
    let pending = pending.clone();
    // With the progress bar enabled the window repaints on every event (a live
    // update, but more expensive). Without it — no often than ~8 times a second, and
    // the final Done event is always handled immediately.
    let live_repaint = task.show_progress_bar;
    std::thread::spawn(move || {
        let mut last_repaint = Instant::now();
        // The outcome of the run is needed for the retries and for the snapshot in
        // `runs.json`: `run_sync` does not return the result, it always reports it
        // only through `Progress::Done`.
        let mut failed = false;
        // The outcome: (succeeded, was the run stopped, the summary text, bytes). The
        // stop sign is kept separately — the summary is translated text, so it must
        // never be compared with a string.
        let mut outcome: Option<(bool, bool, String, u64)> = None;
        // The run snapshot: the console (`bsctl task status`) sees from it that the
        // task is occupied by the window, and can ask it to stop.
        let mut watch = match runs::ActiveRun::start(&task, "gui", &cancel) {
            Ok(watch) => Some(watch),
            Err(err) => {
                let text = tf("run.state_write_error", &[("error", &err)]);
                let _ = tx.send(UiMsg::Progress { task_id, progress: Progress::Info(text) });
                pending.inc();
                None
            }
        };
        sync::run_sync(&task, &cancel, |progress| {
            match &progress {
                Progress::Done(Ok(stats)) => {
                    outcome = Some((true, false, sync::summary_text(stats), stats.bytes_copied));
                }
                Progress::Done(Err(err)) => {
                    let stopped = err.as_str() == sync::STOP_MESSAGE;
                    failed = !stopped;
                    let summary = if stopped { t("run.stopped") } else { err.clone() };
                    outcome = Some((false, stopped, summary, 0));
                }
                Progress::Step { done, total, copied } => {
                    if let Some(watch) = watch.as_ref() {
                        watch.update(*done, *total, *copied);
                    }
                }
                Progress::Info(_) => {}
            }
            let urgent = matches!(progress, Progress::Done(_));
            // While the window is hidden into the tray, no frames are drawn and the
            // channel is not drained — drop the journal lines, keep the outcome and the
            // steps.
            let budget_ok = urgent
                || matches!(progress, Progress::Step { .. })
                || pending.queued() < UI_CHANNEL_LIMIT;
            if budget_ok {
                let _ = tx.send(UiMsg::Progress { task_id, progress });
                pending.inc();
            }
            if live_repaint || urgent {
                ctx.request_repaint();
            } else if last_repaint.elapsed() >= Duration::from_millis(125) {
                last_repaint = Instant::now();
                ctx.request_repaint();
            }
        });
        // Remove the cancel flag ourselves: with a hidden window the UI may fail to
        // handle Done, and the scheduler uses this flag to decide that "the task is
        // busy".
        if let Ok(mut map) = cleanup.lock() {
            map.remove(&task_id);
        }
        // The outcome goes into the run snapshot (the console reads it through
        // `bsctl task status`) and straight into the task: with a hidden window
        // `process_events` does not run, while the "last run" column and the console
        // must show the current result.
        if let Some((ok, stopped, summary, bytes)) = outcome.clone() {
            if let Some(watch) = watch.as_mut() {
                watch.finish(ok, &summary, bytes);
            }
            let _ = storage::edit_tasks(move |tasks| {
                if let Some(found) = tasks.iter_mut().find(|t| t.id == task_id) {
                    found.last_ok = if stopped { None } else { Some(ok) };
                    found.last_summary = Some(summary.clone());
                }
                Ok(())
            });
        } else if let Some(watch) = watch.as_mut() {
            let summary = t("run.no_outcome");
            watch.finish(false, &summary, 0);
        }
        // This thread makes the decision about a retry: the scheduler does not see the
        // outcomes of runs (Done goes into the UI channel, and with a hidden window it
        // is not drained at all). The very same scheduler thread executes the retry —
        // through the `retries` queue.
        let next_attempt = attempt.saturating_add(1);
        if failed {
            if let Some(due) = task.schedule.retry_plan(next_attempt, Local::now()) {
                let minutes = task.schedule.retry_after_minutes.max(1);
                if let Ok(mut map) = retry_map.lock() {
                    map.insert(
                        task_id,
                        RetryEntry { task: task.clone(), attempt: next_attempt, due },
                    );
                }
                let note = tf(
                    "run.retry_scheduled",
                    &[
                        ("attempt", &next_attempt.to_string()),
                        ("max", &task.schedule.retries.to_string()),
                        ("minutes", &minutes.to_string()),
                    ],
                );
                let _ = tx.send(UiMsg::Progress { task_id, progress: Progress::Info(note) });
                pending.inc();
                ctx.request_repaint();
            }
        } else if let Ok(mut map) = retry_map.lock() {
            // A success or a stop by the user — the retry queue is not needed.
            map.remove(&task_id);
        }
    });
}

/// The scheduler thread: it starts the tasks by schedule without the participation of
/// the UI thread, so the autostart works even with the window folded into the tray.
fn spawn_scheduler(
    schedule: SchedMap,
    cancels: CancelMap,
    retries: RetryMap,
    tx: Sender<UiMsg>,
    ctx: egui::Context,
    pending: PendingCount,
) {
    std::thread::spawn(move || loop {
        std::thread::sleep(SCHEDULER_TICK);
        let now = Local::now();
        // The queue for this tick: (the task, the attempt number, the note for the
        // journal).
        let mut due: Vec<(Task, u8, String)> = Vec::new();
        if let Ok(mut map) = schedule.lock() {
            for entry in map.values_mut() {
                if entry.next_due > now {
                    continue;
                }
                let note = if entry.catchup {
                    t("sched.note_catchup")
                } else {
                    t("sched.note_auto")
                };
                entry.catchup = false;
                // The next run is counted from the current moment so that after the
                // system wakes up there is no "bunch" of overdue runs.
                entry.next_due = entry
                    .task
                    .schedule
                    .next_run(now)
                    .unwrap_or_else(|| now + chrono::Duration::hours(24));
                due.push((entry.task.clone(), 0, note));
            }
        }
        // The retries after the errors scheduled by the worker threads.
        let mut ready: Vec<RetryEntry> = Vec::new();
        if let Ok(mut map) = retries.lock() {
            let keys: Vec<Uuid> =
                map.iter().filter(|(_, e)| e.due <= now).map(|(id, _)| *id).collect();
            for key in keys {
                if let Some(entry) = map.remove(&key) {
                    ready.push(entry);
                }
            }
        }
        for entry in ready {
            let task_id = entry.task.id;
            let busy = cancels.lock().map(|m| m.contains_key(&task_id)).unwrap_or(false);
            if busy {
                // The task is still running — move the retry by a minute.
                if let Ok(mut map) = retries.lock() {
                    map.insert(
                        task_id,
                        RetryEntry { due: now + chrono::Duration::minutes(1), ..entry },
                    );
                }
                continue;
            }
            let attempt = entry.attempt;
            let note = tf("sched.note_retry", &[("attempt", &attempt.to_string())]);
            due.push((entry.task, attempt, note));
        }
        for (task, attempt, note) in due {
            // We do not start a second run of the same task: the cancel flag lives in
            // the shared map until the Done event.
            let busy = cancels.lock().map(|m| m.contains_key(&task.id)).unwrap_or(false);
            if busy {
                match task.schedule.on_busy {
                    BusyPolicy::Postpone => {
                        if let Ok(mut map) = schedule.lock() {
                            if let Some(entry) = map.get_mut(&task.id) {
                                entry.next_due = now + chrono::Duration::minutes(1);
                            }
                        }
                    }
                    // A skip: `next_due` is already recalculated for the next slot.
                    BusyPolicy::Skip => {}
                }
                continue;
            }
            let _ = tx.send(UiMsg::Started {
                task_id: task.id,
                note,
                stamp: now.format(STAMP_FORMAT).to_string(),
            });
            pending.inc();
            spawn_worker(task, &tx, &ctx, &cancels, &retries, &pending, attempt);
            ctx.request_repaint();
        }
    });
}

/// Show the window after hiding it into the tray.
///
/// Done directly through Win32, not `ViewportCommand::Visible`: while the window is
/// hidden eframe draws no frames and would not process a viewport command.
/// It is called from the tray event thread (the UI thread waits for messages at that
/// moment, so there is no cross-waiting).
fn show_main_window() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GetWindowThreadProcessId, SetForegroundWindow, ShowWindow, SW_RESTORE,
        };
        let title: Vec<u16> = WINDOW_TITLE.encode_utf16().chain(std::iter::once(0)).collect();
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if hwnd.is_null() {
            return;
        }
        // In case a window with this title belongs to another program.
        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut owner) };
        if owner != std::process::id() {
            return;
        }
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
    #[cfg(not(windows))]
    {}
}

/// The thread that receives the events of the tray icon menu.
///
/// The blocking `recv` does not depend on the window repaints, so the "Exit" item
/// works even when the window is hidden. If the UI has not finished within a couple of
/// seconds — we exit directly (the task data is saved on every edit).
fn spawn_tray_events(tx: Sender<UiMsg>, ctx: egui::Context, exiting: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        while let Ok(event) = tray_icon::menu::MenuEvent::receiver().recv() {
            let quit = event.id == TRAY_QUIT;
            if quit {
                let _ = tx.send(UiMsg::TrayMenu(TRAY_QUIT.to_string()));
                ctx.request_repaint();
                for _ in 0..20 {
                    if exiting.load(Ordering::Relaxed) {
                        return; // the UI closes the window itself
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                std::process::exit(0);
            } else {
                // First show the window (otherwise there will be no UI frame), then
                // synchronize the state of the application.
                show_main_window();
                let _ = tx.send(UiMsg::TrayMenu(TRAY_OPEN.to_string()));
                ctx.request_repaint();
            }
        }
    });
}

/// Draw the icon for the tray: the repository has no `.ico`, so the "disk" is encoded
/// programmatically (RGBA 32×32).
fn tray_image() -> Option<tray_icon::Icon> {
    const SIZE: u32 = 32;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let dist = (dx * dx + dy * dy).sqrt();
            let pixel = if dist > 15.0 {
                [0, 0, 0, 0]
            } else if dist > 11.5 || dist < 4.5 {
                [240, 244, 250, 255]
            } else {
                [43, 108, 196, 255]
            };
            let i = ((y * SIZE + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&pixel);
        }
    }
    tray_icon::Icon::from_rgba(rgba, SIZE, SIZE).ok()
}

/// Create the tray icon with the "Open" / "Exit" menu.
fn build_tray() -> Option<tray_icon::TrayIcon> {
    use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
    let menu = Menu::new();
    let open = MenuItem::with_id(TRAY_OPEN, t("tray.open"), true, None);
    let quit = MenuItem::with_id(TRAY_QUIT, t("tray.quit"), true, None);
    menu.append(&open).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&quit).ok()?;
    tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(t("tray.tooltip"))
        .with_icon(tray_image()?)
        .build()
        .ok()
}

/// The path of the end-user agreement file next to the program
/// (`None` — there is no file: for example a run from `cargo run` without building the
/// installer).
fn eula_file() -> Option<std::path::PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join("EULA.txt");
    path.exists().then_some(path)
}

/// A cell with a path in the task table: it is truncated to `COL_PATH`, the full path
/// is shown in the tooltip. The restriction is mandatory — otherwise the long UNC
/// paths spread the table wider than the window.
fn path_cell(ui: &mut egui::Ui, path: &str) {
    ui.add_sized([COL_PATH, ROW_HEIGHT], egui::Label::new(path).truncate())
        .on_hover_text(path);
}
