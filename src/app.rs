//! Главное окно приложения (egui/eframe).

use crate::autostart;
use crate::draft::{DraftAction, TaskDraft};
use crate::models::{BusyPolicy, MissedRunPolicy, SyncAlgorithm, Task};
use crate::storage;
use crate::sync::{self, Progress};
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use eframe::egui;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Период опроса расписаний потоком-планировщиком.
const SCHEDULER_TICK: Duration = Duration::from_secs(20);

/// Формат метки последнего запуска (`Task::last_run`) — дата и время.
const STAMP_FORMAT: &str = "%d.%m.%Y %H:%M";

/// Заголовок главного окна — нужен и для показа окна из трея
/// (`show_main_window`), поэтому задан одной константой.
pub const WINDOW_TITLE: &str = "Backup Scheduler";

/// Максимум неотобранных сообщений в канале UI.
///
/// Пока окно скрыто в трей, кадры не рисуются и канал не вычитывается,
/// поэтому строки журнала приходится отбрасывать — иначе память росла бы
/// на каждом прогоне. Счётчик ведём сами: у `std::sync::mpsc::Sender` нет
/// метода `len`.
const UI_CHANNEL_LIMIT: usize = 4000;

/// Идентификаторы пунктов контекстного меню значка в трее.
const TRAY_OPEN: &str = "tray.open";
const TRAY_QUIT: &str = "tray.quit";

/// Событие из рабочего потока синхронизации, планировщика или трея.
enum UiMsg {
    /// Прогресс задания.
    Progress { task_id: Uuid, progress: Progress },
    /// Задание запущено планировщиком — UI должен отразить «выполняется».
    /// `note` — пояснение для журнала («Автозапуск по расписанию», «Повтор 1/2»),
    /// `stamp` — метка старта `%d.%m.%Y %H:%M` из потока-источника: при скрытом
    /// окне события вычитываются позже, и `Local::now()` в UI показал бы время
    /// открытия окна вместо реального старта.
    Started { task_id: Uuid, note: String, stamp: String },
    /// Выбран пункт меню значка в трее (`TRAY_OPEN` / `TRAY_QUIT`).
    TrayMenu(String),
}

/// Общая карта флагов отмены: пишет и UI (кнопка «Остановить»), и
/// поток-планировщик (автозапуск).
type CancelMap = Arc<Mutex<HashMap<Uuid, Arc<AtomicBool>>>>;

/// Запись расписания для потока-планировщика.
struct SchedEntry {
    /// Копия задания на момент расчёта — планировщик не зависит от UI-потока.
    task: Task,
    /// Абсолютный момент ближайшего запуска.
    next_due: DateTime<Local>,
    /// Это догон пропущенного запуска (`MissedRunPolicy::RunOnceOnStart`):
    /// такая запись не должна пересчитываться при правках задания.
    catchup: bool,
}

/// Снимок активных расписаний, разделяемый с потоком-планировщиком.
type SchedMap = Arc<Mutex<HashMap<Uuid, SchedEntry>>>;

/// Запланированный повтор прогона после ошибки.
struct RetryEntry {
    /// Задание на момент сбоя.
    task: Task,
    /// Номер попытки, начиная с 1.
    attempt: u8,
    /// Момент, когда выполнить повтор.
    due: DateTime<Local>,
}

/// Очередь повторов, разделяемая UI-потоком, рабочим потоком и планировщиком.
///
/// Планировщик не видит итогов прогонов (`Progress::Done` уходит в UI-канал,
/// а при скрытом окне `update()` не вызывается вообще), поэтому решение о
/// повторе принимает рабочий поток, а планировщик только исполняет очередь.
type RetryMap = Arc<Mutex<HashMap<Uuid, RetryEntry>>>;

/// Счётчик неотобранных сообщений канала UI (`Sender::len` в std отсутствует).
#[derive(Clone, Default)]
struct PendingCount(Arc<std::sync::atomic::AtomicUsize>);

impl PendingCount {
    fn queued(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    fn inc(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    /// UI вычитал канал до пустого — счётчик обнуляется.
    fn reset(&self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

/// Вкладка центрального окна: список заданий или лог копирования.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Tasks,
    Log,
}

/// Ширина колонки названия задания (текст обрезается, полный — в подсказке).
const COL_NAME: f32 = 130.0;
/// Ширина колонок путей: без ограничения таблица расползалась бы шире окна.
const COL_PATH: f32 = 170.0;
/// Ширина колонки алгоритма.
const COL_ALGO: f32 = 160.0;
/// Ширина колонки даты последнего запуска.
const COL_LAST: f32 = 110.0;
/// Минимальная ширина колонки действий — чтобы кнопки не «прыгали».
const COL_ACTIONS: f32 = 190.0;
/// Минимальная ширина колонки статуса.
const COL_STATUS: f32 = 200.0;
/// Высота строки текста в таблице (для `add_sized`).
const ROW_HEIGHT: f32 = 20.0;

/// Максимум строк, хранящихся в логе копирования.
const LOG_LIMIT: usize = 2000;

/// Состояние задания в UI.
#[derive(Clone, Debug, Default)]
pub struct TaskStatus {
    pub running: bool,
    pub message: String,
    pub last_run: Option<String>,
    pub last_summary: Option<String>,
    pub last_ok: Option<bool>,
    /// Обработано файлов в текущем (или последнем) прогоне.
    pub done: usize,
    /// Всего файлов в источнике — знаменатель прогресс-бара.
    pub total: usize,
    /// Скопировано файлов в текущем (или последнем) прогоне.
    pub copied: usize,
    /// Запрошена остановка текущего прогона (кнопка «⏹ Остановить»).
    pub stopping: bool,
    /// Последний прогон был остановлен пользователем.
    pub stopped: bool,
}

pub struct BackupApp {
    tasks: Vec<Task>,
    statuses: HashMap<Uuid, TaskStatus>,
    /// Флаги отмены выполняющихся заданий: рабочий поток проверяет их
    /// между файлами (`sync::run_sync`).
    cancels: CancelMap,
    /// Активные расписания (разделяются с потоком-планировщиком).
    schedule: SchedMap,
    /// Очередь повторов после ошибки (разделяется с планировщиком).
    retries: RetryMap,
    draft: Option<TaskDraft>,
    pending_delete: Option<Uuid>,
    tx: Sender<UiMsg>,
    rx: Receiver<UiMsg>,
    /// Сколько сообщений канала UI ещё не разобрано (защита от роста канала).
    pending: PendingCount,
    log: Vec<String>,
    save_error: Option<String>,
    tab: Tab,
    /// Значок в системном трее (`None` — не удалось создать, окно закрывается
    /// как обычно).
    tray: Option<tray_icon::TrayIcon>,
    /// Окно скрыто в трей.
    hidden: bool,
    /// Пользователь выбрал «Выйти»: закрытие окна не отменяем.
    quitting: bool,
    /// Приложение завершается — потоку трея больше не нужно выходить самому.
    exiting: Arc<AtomicBool>,
    /// Открыто окно «О программе».
    about_open: bool,
    /// Состояние автозапуска в реестре (текущий пользователь).
    autostart: bool,
    /// Ошибка включения/выключения автозапуска.
    autostart_error: Option<String>,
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

        // Колонка «Последний запуск» берётся из задания: иначе после закрытия
        // приложения она снова показывала бы «— не запускалось», хотя прогоны
        // выполнялись (в том числе планировщиком из трея).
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
            tray: build_tray(),
            hidden: false,
            quitting: false,
            exiting: exiting.clone(),
            about_open: false,
            autostart: autostart::is_enabled(),
            autostart_error: None,
        };
        app.refresh_scheduler();
        app.queue_missed_runs();
        spawn_scheduler(schedule, cancels, retries, tx.clone(), cc.egui_ctx.clone(), pending);
        spawn_tray_events(tx, cc.egui_ctx.clone(), exiting);
        app
    }

    /// Подключить системный шрифт Windows (Сегое UI) — корректная кириллица.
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

    /// Метка времени последнего запуска для колонки таблицы и `tasks.json`
    /// (в отличие от `now()` — с датой: задания могут запускаться раз в неделю).
    fn stamp_now() -> String {
        Local::now().format(STAMP_FORMAT).to_string()
    }

    /// Разобрать метку из `Task::last_run` (`None` — поле пустое или повреждено).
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
            // Сообщения планировщика и меню трея не относятся к прогрессу —
            // обрабатываются сразу.
            let UiMsg::Progress { task_id, progress } = msg else {
                match msg {
                    UiMsg::Started { task_id, note, stamp } => {
                        if let Some(name) =
                            self.tasks.iter().find(|t| t.id == task_id).map(|t| t.name.clone())
                        {
                            self.mark_started(task_id, &note, &stamp);
                            started.push(task_id);
                            lines.push(format!("▶ {note}: «{name}»"));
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
                    let summary = format!(
                        "скопировано: {}, пропущено: {}, удалено: {}, версий сохранено: {}, байт: {}",
                        stats.files_copied, stats.files_skipped, stats.files_deleted,
                        stats.files_versioned, stats.bytes_copied
                    );
                    st.running = false;
                    st.stopping = false;
                    st.stopped = false;
                    st.last_ok = Some(true);
                    st.last_summary = Some(summary.clone());
                    st.message = "Готово".to_string();
                    st.copied = stats.files_copied;
                    if st.total > 0 {
                        st.done = st.total;
                    }
                    lines.push(format!("{prefix}завершено успешно — {summary}"));
                    finished.push(task_id);
                }
                Progress::Done(Err(err)) => {
                    st.running = false;
                    st.stopping = false;
                    let handled = if st.total > 0 {
                        format!(" (обработано {} из {})", st.done, st.total)
                    } else {
                        String::new()
                    };
                    if err == sync::STOP_MESSAGE {
                        st.stopped = true;
                        st.last_ok = None;
                        st.last_summary = Some(format!("остановлено{handled}"));
                        st.message = "Остановлено".to_string();
                        lines.push(format!("{prefix}остановлено пользователем{handled}"));
                    } else {
                        st.stopped = false;
                        st.last_ok = Some(false);
                        st.last_summary = Some(err.clone());
                        st.message = format!("Ошибка: {err}");
                        lines.push(format!("{prefix}ОШИБКА: {err}"));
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
        // Итоги прогонов (и сам факт старта) записываем в задания и сохраняем
        // файл: иначе после закрытия приложения колонка «Последний запуск»
        // снова пустая.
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
        // Канал вычитан до пустого — счётчик ожидающих сбрасываем.
        self.pending.reset();
        for line in lines {
            self.push_log(line);
        }
    }

    fn run_task(&mut self, task_id: Uuid, ctx: &egui::Context) {
        let Some(task) = self.tasks.iter().find(|t| t.id == task_id).cloned() else {
            return;
        };
        // Ручной запуск отменяет запланированные повторы этого задания.
        if let Ok(mut map) = self.retries.lock() {
            map.remove(&task_id);
        }
        self.mark_started(task_id, "Запущено...", &Self::stamp_now());
        self.push_log(format!("▶ Запуск задания «{}»", task.name));
        self.persist();
        spawn_worker(task, &self.tx, ctx, &self.cancels, &self.retries, &self.pending, 0);
    }

    /// Отметить в UI старт прогона (кнопка или планировщик).
    ///
    /// Обновляет и задание (`last_run`), и состояние в таблице; прежний итог
    /// стирается, чтобы во время работы нельзя было показать результат
    /// прошлого прогона.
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

    /// Поставить в снимок расписаний догоны пропущенных запусков
    /// (`MissedRunPolicy::RunOnceOnStart`) — вызывается один раз при старте.
    ///
    /// Прогон будет ровно один, даже если пропущено несколько моментов:
    /// запись появляется только когда предыдущий запуск был раньше
    /// пропущенного слота.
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

    /// Пересчитать снимок расписаний для потока-планировщика.
    ///
    /// Вызывается после любой правки списка заданий. Сохраняется уже
    /// посчитанный момент запуска, если само расписание не менялось, — иначе
    /// правка полей задания не должна сдвигать автозапуск.
    fn refresh_scheduler(&self) {
        let Ok(mut map) = self.schedule.lock() else { return };
        let now = Local::now();
        map.retain(|id, entry| entry.task.schedule.enabled && self.tasks.iter().any(|t| t.id == *id));
        for task in self.tasks.iter().filter(|t| t.schedule.enabled) {
            // Незавершённый догон пропуска не пересчитываем: иначе правка
            // любого поля задания отменяла бы его.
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

    /// Заметки «следующий запуск» для таблицы заданий (из снимка расписаний).
    fn next_runs(&self) -> HashMap<Uuid, String> {
        let Ok(map) = self.schedule.lock() else { return HashMap::new() };
        map.iter()
            .map(|(id, e)| {
                let when = if e.catchup {
                    "сейчас".to_string()
                } else {
                    e.next_due.format("%d.%m %H:%M").to_string()
                };
                (*id, when)
            })
            .collect()
    }

    fn persist(&mut self) {
        match storage::save(&self.tasks) {
            Ok(()) => self.save_error = None,
            Err(e) => self.save_error = Some(e),
        }
        self.refresh_scheduler();
    }

    fn apply_draft(&mut self) {
        let Some(draft) = self.draft.as_ref() else { return };
        let Ok(task) = draft.build() else { return };
        match draft.id {
            Some(id) => {
                if let Some(existing) = self.tasks.iter_mut().find(|t| t.id == id) {
                    // Сведения о последнем запуске не входят в форму —
                    // переносим их из существующего задания.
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
        self.handle_window_close(ctx);
        if self.hidden {
            // Пока окно скрыто, кадры обычно не рисуются — расписанием и меню
            // трея занимаются отдельные потоки. Эта перерисовка лишь
            // подстраховка: если оболочка всё же отдаёт redraw, состояние
            // обновится быстрее.
            ctx.request_repaint_after(Duration::from_millis(500));
        }

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Backup Scheduler");
                ui.separator();
                if ui.button("➕ Добавить задание").clicked() {
                    self.draft = Some(TaskDraft::default());
                }
                if ui.button("ℹ О программе").clicked() {
                    self.about_open = true;
                }
                if let Some(err) = &self.save_error {
                    ui.colored_label(egui::Color32::from_rgb(220, 80, 80), format!("Не удалось сохранить: {err}"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(err) = &self.autostart_error {
                        ui.colored_label(egui::Color32::from_rgb(220, 80, 80), err);
                    }
                    let mut autostart_on = self.autostart;
                    let toggle = ui
                        .checkbox(&mut autostart_on, "Автозагрузка")
                        .on_hover_text("Запускать приложение при входе в Windows (текущий пользователь)");
                    if toggle.changed() {
                        self.set_autostart(autostart_on);
                    }
                    ui.separator();
                    ui.label("Резервное копирование директорий: локально / FTP / Samba");
                });
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let log_title = self.log_tab_title();
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Tasks, "📋 Задания");
                ui.selectable_value(&mut self.tab, Tab::Log, log_title);
            });
            ui.separator();

            let tab = self.tab;
            match tab {
                Tab::Tasks => {
                    if self.tasks.is_empty() {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                "Заданий пока нет.\nНажмите «➕ Добавить задание», чтобы создать первое.",
                            );
                        });
                    } else {
                        // Горизонтальное окно прокрутки нужно обязательно:
                        // длинные пути источника/назначения раскладывают
                        // таблицу шире окна, и без него кнопка «▶ Запустить»
                        // уходила бы за правый край.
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
    /// Крестик окна: прячем приложение в трей, чтобы расписание продолжало
    /// работать. Полностью приложение закрывается из меню значка («Выйти»)
    /// либо когда значок создать не удалось.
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
            format!(" Выполняющихся заданий: {running} — они продолжат работу.")
        } else {
            String::new()
        };
        self.push_log(format!(
            "Окно свёрнуто в трей. Выход — меню значка → «Выйти».{suffix}"
        ));
    }

    /// Реакция на пункты контекстного меню значка в трее.
    fn on_tray_menu(&mut self, id: &str, ctx: &egui::Context) {
        if id == TRAY_QUIT {
            self.quitting = true;
            self.exiting.store(true, Ordering::Relaxed);
            // Убираем значок до закрытия окна, чтобы он не «зависал».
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

    /// Включить/выключить автозагрузку; при ошибке откатываем переключатель.
    fn set_autostart(&mut self, enable: bool) {
        match autostart::set_enabled(enable) {
            Ok(()) => {
                self.autostart = enable;
                self.autostart_error = None;
                self.push_log(if enable {
                    "Автозагрузка при входе в Windows включена".to_string()
                } else {
                    "Автозагрузка при входе в Windows выключена".to_string()
                });
            }
            Err(e) => {
                self.autostart = !enable;
                self.autostart_error = Some(e);
            }
        }
    }

    /// Окно «О программе»: версия, авторство, расположение файла заданий.
    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let mut open = true;
        egui::Window::new("О программе")
            .id(egui::Id::new("about_window"))
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Backup Scheduler");
                    ui.label(format!("версия {}", env!("CARGO_PKG_VERSION")));
                });
                ui.separator();
                ui.label("Резервное копирование директорий: локально / FTP / Samba.");
                ui.label("Задания выполняются вручную кнопкой или по расписанию.");
                ui.add_space(6.0);
                ui.label(format!("Автор: {}", env!("CARGO_PKG_AUTHORS")));
                ui.label("Соавтор: AI-ассистент на модели Qwen 3.8 Flash Next");
                ui.label(format!("Лицензия: {}", env!("CARGO_PKG_LICENSE")));
                ui.label(
                    egui::RichText::new(
                        "Приложение распространяется бесплатно и предоставляется «как есть», \
                         без каких-либо гарантий. Автор не несёт ответственности за утрату, \
                         порчу или недоступность данных: алгоритм «Очистить и скопировать» \
                         удаляет содержимое назначения, а расписание запускает задания без \
                         вашего участия — проверяйте настройки задания.",
                    )
                    .small(),
                );
                if let Some(path) = eula_file() {
                    ui.label(
                        egui::RichText::new(format!(
                            "Пользовательское соглашение: {}",
                            path.display()
                        ))
                        .small()
                        .weak(),
                    );
                }
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Файл заданий: {}",
                        storage::tasks_file().display()
                    ))
                    .small()
                    .weak(),
                );
                ui.add_space(4.0);
                if ui.button("Скопировать e-mail автора").clicked() {
                    ctx.copy_text("arthur@osipyan.ru".to_string());
                }
            });
        self.about_open = open;
    }

    /// Таблица заданий с кнопками «Запустить», «Остановить», «Редактировать»,
    /// «Удалить».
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
                ui.strong("Название");
                ui.strong("Источник");
                ui.strong("Назначение");
                ui.strong("Алгоритм");
                ui.strong("Статус");
                ui.strong("Последний запуск");
                ui.strong("Действия");
                ui.end_row();

                for task in &self.tasks {
                    let st = self.statuses.get(&task.id).cloned().unwrap_or_default();

                    ui.add_sized([COL_NAME, ROW_HEIGHT], egui::Label::new(&task.name).truncate())
                        .on_hover_text(&task.name);
                    path_cell(ui, &task.source.display().to_string());
                    path_cell(ui, &task.destination.display().to_string());
                    ui.add_sized(
                        [COL_ALGO, ROW_HEIGHT],
                        egui::Label::new(algo_short(task.algorithm)).truncate(),
                    );

                    // Колонка статуса.
                    ui.vertical(|ui| {
                        ui.set_min_width(COL_STATUS);
                        if st.running {
                            let label = if st.stopping {
                                "⏳ Останавливается..."
                            } else {
                                "⏳ Выполняется"
                            };
                            ui.colored_label(egui::Color32::from_rgb(230, 180, 60), label);
                        } else if st.stopped {
                            ui.colored_label(egui::Color32::from_rgb(200, 140, 60), "⏹ Остановлено");
                        } else if let Some(ok) = st.last_ok {
                            if ok {
                                ui.colored_label(egui::Color32::from_rgb(80, 180, 90), "✔ Готово");
                            } else {
                                ui.colored_label(egui::Color32::from_rgb(220, 80, 80), "✖ Ошибка");
                            }
                        } else {
                            ui.colored_label(egui::Color32::GRAY, "— не запускалось");
                        }

                        // Прогресс-бар — только если он включён в настройках задания.
                        if task.show_progress_bar && st.total > 0 {
                            let fraction = (st.done.min(st.total) as f32) / (st.total as f32);
                            ui.add(
                                egui::ProgressBar::new(fraction)
                                    .text(format!("{} / {} файлов", st.done.min(st.total), st.total))
                                    .animate(st.running),
                            );
                        }

                        // Имена файлов под прогресс-баром не показываем —
                        // подробный ход копирования есть на вкладке Log.
                        if !st.running || !task.show_progress_bar {
                            if st.running {
                                ui.label(egui::RichText::new(&st.message).small());
                            } else if let Some(summary) = &st.last_summary {
                                ui.label(egui::RichText::new(summary).small());
                            }
                        }

                        // Расписание: как часто выполняется и когда следующий запуск.
                        if let Some(label) = task.schedule.short_label() {
                            let next = next_runs
                                .get(&task.id)
                                .map(|when| format!(" · след.: {when}"))
                                .unwrap_or_default();
                            ui.label(
                                egui::RichText::new(format!("⏱ {label}{next}")).small().weak(),
                            );
                        }
                    });

                    let last_run = st.last_run.clone().unwrap_or_else(|| "—".to_string());
                    ui.add_sized([COL_LAST, ROW_HEIGHT], egui::Label::new(&last_run).truncate())
                        .on_hover_text(&last_run);

                    // Кнопки действия.
                    ui.horizontal(|ui| {
                        ui.set_min_width(COL_ACTIONS);
                        if st.running {
                            let stop = ui.button("⏹ Остановить").on_hover_text(
                                "Прервать выполнение: начатый файл будет дописан, \
                                 остальные копироваться не будут",
                            );
                            if stop.clicked() && !st.stopping {
                                stop_ids.push(task.id);
                            }
                        } else if ui.button("▶ Запустить").clicked() {
                            run_ids.push(task.id);
                        }
                        if ui.button("✏").on_hover_text("Редактировать").clicked() {
                            edit_id = Some(task.id);
                        }
                        if self.pending_delete == Some(task.id) {
                            if ui.button("Удалить? Да").clicked() {
                                delete_id = Some(task.id);
                                self.pending_delete = None;
                            }
                            if ui.button("Нет").clicked() {
                                self.pending_delete = None;
                            }
                        } else {
                            if ui.button("🗑").on_hover_text("Удалить задание").clicked() {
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
            if let Some(st) = self.statuses.get_mut(id) {
                st.stopping = true;
                st.message = "Останавливается...".to_string();
            }
            let name = self.tasks.iter().find(|t| t.id == *id).map(|t| t.name.clone());
            if let Some(name) = name {
                self.push_log(format!("⏹ Запрошена остановка задания «{name}»"));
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
            // Выполняющееся задание сначала просим остановиться.
            let flag = self.cancels.lock().ok().and_then(|mut m| m.remove(&id));
            if let Some(flag) = flag {
                flag.store(true, Ordering::Relaxed);
            }
            self.tasks.retain(|t| t.id != id);
            self.statuses.remove(&id);
            if let Ok(mut map) = self.retries.lock() {
                map.remove(&id);
            }
            self.persist();
        }
    }

    /// Заголовок вкладки журнала: `Log`, а во время выполнения задания —
    /// `Log (N)`, где N — число скопированных файлов.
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

    /// Вкладка «Log»: подробный лог копирования всех заданий.
    fn log_view(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong(format!("Лог копирования — {} записей", self.log.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("🧹 Очистить").clicked() {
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

    /// Окно формы создания/редактирования задания.
    fn draft_window(&mut self, ctx: &egui::Context) {
        if self.draft.is_none() {
            return;
        }
        let mut action = None;
        let mut open = true;
        let editing = self.draft.as_ref().map(|d| d.id.is_some()).unwrap_or(false);
        let title = if editing { "Редактирование задания" } else { "Новое задание" };

        egui::Window::new(title)
            .id(egui::Id::new("draft_window"))
            .open(&mut open)
            .resizable(true)
            .default_width(640.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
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

/// Запустить рабочий поток синхронизации.
///
/// Используется и кнопкой «▶ Запустить», и потоком-планировщиком: сам прогон
/// не зависит от UI-потока, а прогресс приходит в окно через канал.
fn spawn_worker(
    task: Task,
    tx: &Sender<UiMsg>,
    ctx: &egui::Context,
    cancels: &CancelMap,
    retries: &RetryMap,
    pending: &PendingCount,
    attempt: u8,
) {
    // Флаг отмены: выставляется кнопкой «⏹ Остановить».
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
    // С включённым прогресс-баром окно перерисовывается на каждое событие
    // (живое обновление, но дороже). Без него — не чаще ~8 раз в секунду,
    // итоговое событие Done всегда обрабатывается сразу.
    let live_repaint = task.show_progress_bar;
    std::thread::spawn(move || {
        let mut last_repaint = Instant::now();
        // Итог прогона нужен для повторов: `run_sync` результат не возвращает,
        // всегда сообщая его только через `Progress::Done`.
        let mut failed = false;
        sync::run_sync(&task, &cancel, |progress| {
            if let Progress::Done(Err(err)) = &progress {
                failed = err.as_str() != sync::STOP_MESSAGE;
            }
            let urgent = matches!(progress, Progress::Done(_));
            // Пока окно скрыто в трей, кадры не рисуются и канал не
            // вычитывается — строки журнала отбрасываем, итог и шаги держим.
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
        // Убираем флаг отмены сами: при скрытом окне UI может не обработать
        // Done, а по этому флагу планировщик определяет «задание занято».
        if let Ok(mut map) = cleanup.lock() {
            map.remove(&task_id);
        }
        // Решение о повторе принимает этот поток: планировщик итогов прогона не
        // видит (Done уходит в UI-канал, а при скрытом окне он не вычитывается).
        // Исполняет повтор всё тот же поток-планировщик — по очереди `retries`.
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
                let note = format!(
                    "повтор {next_attempt} из {} через {minutes} мин",
                    task.schedule.retries
                );
                let _ = tx.send(UiMsg::Progress { task_id, progress: Progress::Info(note) });
                pending.inc();
                ctx.request_repaint();
            }
        } else if let Ok(mut map) = retry_map.lock() {
            // Успех или остановка пользователем — очередь повторов не нужна.
            map.remove(&task_id);
        }
    });
}

/// Поток-планировщик: запускает задания по расписанию без участия UI-потока,
/// поэтому автозапуск работает и со свёрнутым в трей окном.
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
        // Очередь на этот тик: (задание, номер попытки, пояснение для журнала).
        let mut due: Vec<(Task, u8, String)> = Vec::new();
        if let Ok(mut map) = schedule.lock() {
            for entry in map.values_mut() {
                if entry.next_due > now {
                    continue;
                }
                let note = if entry.catchup {
                    "Догон пропущенного запуска".to_string()
                } else {
                    "Автозапуск по расписанию".to_string()
                };
                entry.catchup = false;
                // Следующий запуск считаем от текущего момента, чтобы после
                // сна системы не было «пачки» просроченных прогонов.
                entry.next_due = entry
                    .task
                    .schedule
                    .next_run(now)
                    .unwrap_or_else(|| now + chrono::Duration::hours(24));
                due.push((entry.task.clone(), 0, note));
            }
        }
        // Повторы после ошибок, назначенные рабочими потоками.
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
                // Задание ещё выполняется — переносим повтор на минуту.
                if let Ok(mut map) = retries.lock() {
                    map.insert(
                        task_id,
                        RetryEntry { due: now + chrono::Duration::minutes(1), ..entry },
                    );
                }
                continue;
            }
            let attempt = entry.attempt;
            let note = format!("Повтор {attempt} после ошибки");
            due.push((entry.task, attempt, note));
        }
        for (task, attempt, note) in due {
            // Второй прогон того же задания не запускаем: флаг отмены живёт в
            // общей карте до события Done.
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
                    // Пропуск: `next_due` уже пересчитан на следующий слот.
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

/// Показать окно после сворачивания в трей.
///
/// Делается напрямую через Win32, а не `ViewportCommand::Visible`: пока окно
/// скрыто, eframe не рисует кадры и команду вьюпорта не обработал бы.
/// Вызывается из потока событий трея (UI-поток в это время ждёт сообщений,
/// так что перекрёстного ожидания нет).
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
        // На случай, если окно с таким заголовком принадлежит другой программе.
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

/// Поток приёма событий меню значка в трее.
///
/// Блокирующий `recv` не зависит от перерисовок окна, поэтому пункт «Выйти»
/// срабатывает и когда окно скрыто. Если UI не завершился за пару секунд —
/// выходим напрямую (данные заданий сохраняются при каждой правке).
fn spawn_tray_events(tx: Sender<UiMsg>, ctx: egui::Context, exiting: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        while let Ok(event) = tray_icon::menu::MenuEvent::receiver().recv() {
            let quit = event.id == TRAY_QUIT;
            if quit {
                let _ = tx.send(UiMsg::TrayMenu(TRAY_QUIT.to_string()));
                ctx.request_repaint();
                for _ in 0..20 {
                    if exiting.load(Ordering::Relaxed) {
                        return; // UI закрывает окно сам
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                std::process::exit(0);
            } else {
                // Сначала показываем окно (иначе UI-кадра не будет), потом
                // синхронизируем состояние приложения.
                show_main_window();
                let _ = tx.send(UiMsg::TrayMenu(TRAY_OPEN.to_string()));
                ctx.request_repaint();
            }
        }
    });
}

/// Нарисовать значок для трея: в репозитории нет `.ico`, поэтому «диск»
/// кодируется программно (RGBA 32×32).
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

/// Создать значок в трее с меню «Открыть» / «Выйти».
fn build_tray() -> Option<tray_icon::TrayIcon> {
    use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
    let menu = Menu::new();
    let open = MenuItem::with_id(TRAY_OPEN, "Открыть Backup Scheduler", true, None);
    let quit = MenuItem::with_id(TRAY_QUIT, "Выйти", true, None);
    menu.append(&open).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&quit).ok()?;
    tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Backup Scheduler — резервное копирование")
        .with_icon(tray_image()?)
        .build()
        .ok()
}

/// Путь к файлу пользовательского соглашения рядом с программой
/// (`None` — файла нет: например запуск из `cargo run` без сборки установщика).
fn eula_file() -> Option<std::path::PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join("EULA.txt");
    path.exists().then_some(path)
}

/// Ячейка с путём в таблице заданий: обрезается по `COL_PATH`, полный путь
/// показывается в подсказке. Ограничение обязательное — иначе из-за длинных
/// UNC-путей таблица расползается шире окна.
fn path_cell(ui: &mut egui::Ui, path: &str) {
    ui.add_sized([COL_PATH, ROW_HEIGHT], egui::Label::new(path).truncate())
        .on_hover_text(path);
}

/// Короткая подпись алгоритма для таблицы заданий.
fn algo_short(algo: SyncAlgorithm) -> &'static str {
    match algo {
        SyncAlgorithm::CleanThenCopy => "1. Очистить и скопировать",
        SyncAlgorithm::ReplaceAll => "2. Перезаписать",
        SyncAlgorithm::KeepVersions => "3. Дополнить с версиями",
    }
}
