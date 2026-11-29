//! The create/edit task form (the UI draft).
//!
//! This module belongs to the GUI binary (`src\main.rs`): it draws egui and opens
//! the folder-picker dialog. The validation rules shared with the console live in
//! `models::Task::validate`.

use backup_scheduler::lang::{self, t, tf};
use backup_scheduler::models::{
    BusyPolicy, Endpoint, MissedRunPolicy, Schedule, ScheduleKind, SyncAlgorithm, Task,
};
use eframe::egui;
use uuid::Uuid;

/// Captions of the end-point kind combo box. Taken from the catalog on every
/// draw: the interface language can change while the window stays open.
fn kind_labels() -> [String; 3] {
    [t("draft.kind.local"), t("draft.kind.ftp"), t("draft.kind.smb")]
}

/// Width of a network field label: the captions have different lengths, and the
/// column has to stay straight, otherwise the fields "jump" when the end-point
/// type changes.
const NET_LABEL_W: f32 = 152.0;

/// Height of a "label + field" row — one line of text plus room for the frame.
const FIELD_ROW_H: f32 = 22.0;

/// Below this width a field becomes useless: it is better to drop the
/// show-password button than to cut the value off.
const MIN_FIELD_W: f32 = 120.0;

/// Width of the "👁" button next to the password field.
const EYE_W: f32 = 32.0;

/// At this section width two network fields still fit in one row; below it they
/// are drawn one per row.
const TWO_FIELDS_MIN: f32 = 520.0;

/// An end-point draft inside the form.
#[derive(Clone)]
pub struct DraftEndpoint {
    pub kind: usize, // 0 — local, 1 — FTP, 2 — SMB
    pub path: String,
    pub host: String,
    pub port: String,
    pub user: String,
    pub password: String,
    pub share: String,
    /// Show the password in the field (form state, not saved into `Task`).
    pub show_password: bool,
}

impl Default for DraftEndpoint {
    fn default() -> Self {
        Self {
            kind: 0,
            path: String::new(),
            host: String::new(),
            port: "21".to_string(),
            user: String::new(),
            password: String::new(),
            share: String::new(),
            show_password: false,
        }
    }
}

/// A network field: label, value, a short in-field hint and a longer note under
/// the field. Built as a list so that the layout (two fields per row or a single
/// one) does not depend on the FTP/SMB set of fields.
enum Field<'a> {
    Text {
        label: String,
        value: &'a mut String,
        hint: String,
        note: String,
    },
    Password {
        label: String,
        value: &'a mut String,
        show: &'a mut bool,
        note: String,
    },
}

impl Field<'_> {
    /// Draw the field across the whole available column width.
    fn draw(&mut self, ui: &mut egui::Ui) {
        match self {
            Field::Text { label, value, hint, note } => {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [NET_LABEL_W, FIELD_ROW_H],
                        egui::Label::new(label.as_str()).truncate(),
                    );
                    let width = (ui.available_width() - ui.spacing().item_spacing.x)
                        .max(MIN_FIELD_W);
                    ui.add(
                        egui::TextEdit::singleline(*value)
                            .desired_width(width)
                            .hint_text(hint.as_str()),
                    );
                });
                note_line(ui, note);
            }
            Field::Password { label, value, show, note } => {
                // `show` is `&mut &mut bool` from the pattern: `&mut bool` comes
                // out of a simple re-borrow, no need to dereference twice.
                let show: &mut bool = show;
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [NET_LABEL_W, FIELD_ROW_H],
                        egui::Label::new(label.as_str()).truncate(),
                    );
                    let spacing = ui.spacing().item_spacing.x;
                    let available = ui.available_width() - spacing;
                    // The "👁" button does not always fit: when there is not
                    // enough room the field takes everything and the button goes
                    // away.
                    let with_eye = available - EYE_W >= MIN_FIELD_W;
                    let width = if with_eye { available - EYE_W } else { available }.max(MIN_FIELD_W);
                    ui.add(
                        egui::TextEdit::singleline(*value)
                            .password(!*show)
                            .desired_width(width),
                    );
                    if with_eye {
                        let caption = if *show { t("draft.hide_password") } else { t("draft.show_password") };
                        ui.toggle_value(show, "👁").on_hover_text(caption);
                    }
                });
                note_line(ui, note);
            }
        }
    }
}

/// The small note under a field, aligned with its left edge.
///
/// Such texts do not read in `hint_text`: they are longer than the field, and the
/// note has to stay visible at any window width and system scale.
fn note_line(ui: &mut egui::Ui, note: &str) {
    if note.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.add_space(NET_LABEL_W + ui.spacing().item_spacing.x);
        ui.label(egui::RichText::new(note).weak().small());
    });
}


impl DraftEndpoint {
    fn from_endpoint(ep: &Endpoint) -> Self {
        match ep {
            Endpoint::Local { path } => Self { path: path.clone(), ..Default::default() },
            Endpoint::Ftp { host, port, user, password, path } => Self {
                kind: 1,
                path: path.clone(),
                host: host.clone(),
                port: port.to_string(),
                user: user.clone(),
                password: password.clone(),
                share: String::new(),
                show_password: false,
            },
            Endpoint::Smb { host, share, path, user, password } => Self {
                kind: 2,
                path: path.clone(),
                host: host.clone(),
                port: String::new(),
                user: user.clone(),
                password: password.clone(),
                share: share.clone(),
                show_password: false,
            },
        }
    }

    /// Draw the end-point section. `id` is a unique prefix for widget ids.
    ///
    /// Field widths are computed from the space available instead of being
    /// hard-coded: at Windows scaling of 125–150 % and in a narrow window a fixed
    /// width cuts the value off ("192.1…", "aosip…"), and the in-field hint
    /// becomes unreadable as well.
    pub fn ui(&mut self, ui: &mut egui::Ui, id: &str) {
        let kinds = kind_labels();
        egui::ComboBox::from_id_salt(format!("{id}_kind"))
            .selected_text(kinds[self.kind.min(2)].as_str())
            .show_ui(ui, |ui| {
                for (i, label) in kinds.iter().enumerate() {
                    ui.selectable_value(&mut self.kind, i, label.as_str());
                }
            });

        ui.add_space(4.0);
        if self.kind == 0 {
            ui.horizontal(|ui| {
                // 110 px — room for the "Browse..." button including the gap.
                let width = (ui.available_width() - 110.0).max(MIN_FIELD_W);
                ui.add(
                    egui::TextEdit::singleline(&mut self.path)
                        .desired_width(width)
                        .hint_text("C:\\Users\\me\\Documents"),
                );
                if ui.button(t("draft.browse")).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        self.path = dir.display().to_string();
                    }
                }
            });
            return;
        }

        let ftp = self.kind == 1;
        let mut fields = [
            Field::Text {
                label: if ftp { t("draft.host_ftp") } else { t("draft.host_smb") },
                value: &mut self.host,
                hint: if ftp { "ftp.example.com".into() } else { "192.168.1.10".into() },
                note: if ftp {
                    t("draft.host_note_ftp")
                } else {
                    t("draft.host_note_smb")
                },
            },
            Field::Text {
                label: if ftp { t("draft.port") } else { t("draft.share") },
                value: if ftp { &mut self.port } else { &mut self.share },
                hint: if ftp { "21".into() } else { "shared".into() },
                note: String::new(),
            },
            Field::Text {
                label: t("draft.user"),
                value: &mut self.user,
                hint: String::new(),
                note: if ftp {
                    t("draft.user_note_ftp")
                } else {
                    t("draft.user_note_smb")
                },
            },
            Field::Password {
                label: t("draft.password"),
                value: &mut self.password,
                show: &mut self.show_password,
                note: if ftp {
                    String::new()
                } else {
                    t("draft.password_note_smb")
                },
            },
            Field::Text {
                label: if ftp { t("draft.path_ftp") } else { t("draft.path_smb") },
                value: &mut self.path,
                hint: if ftp { "backups/2026".into() } else { "docs/2026".into() },
                note: if ftp {
                    t("draft.path_note_ftp")
                } else {
                    t("draft.path_note_smb")
                },
            },
        ];

        // Short pairs ("host + port", "user + password") share one row in a wide
        // form; in a narrow one each field gets a row of its own.
        if ui.available_width() >= TWO_FIELDS_MIN {
            let spacing = ui.spacing().item_spacing.x;
            let half = (ui.available_width() - spacing) / 2.0;
            for row in fields.chunks_mut(2) {
                if row.len() == 2 {
                    let (first, second) = row.split_at_mut(1);
                    ui.horizontal(|ui| {
                        for field in [&mut first[0], &mut second[0]] {
                            ui.allocate_ui_with_layout(
                                egui::vec2(half, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| field.draw(ui),
                            );
                        }
                    });
                } else if let Some(only) = row.first_mut() {
                    only.draw(ui);
                }
            }
        } else {
            for field in fields.iter_mut() {
                field.draw(ui);
            }
        }
    }

    /// Build the end-point model out of the draft values.
    pub fn build(&self) -> Result<Endpoint, String> {
        let path = self.path.trim().to_string();
        match self.kind {
            0 => {
                if path.is_empty() {
                    return Err(t("err.local_path"));
                }
                Ok(Endpoint::Local { path })
            }
            1 => {
                let host = self.host.trim().to_string();
                if host.is_empty() {
                    return Err(t("err.ftp_host"));
                }
                let port_raw = self.port.trim();
                let port: u16 = match port_raw.parse() {
                    Ok(port) if port > 0 => port,
                    _ => return Err(tf("draft.ftp_port", &[("port", port_raw)])),
                };
                Ok(Endpoint::Ftp {
                    host,
                    port,
                    user: self.user.trim().to_string(),
                    password: self.password.clone(),
                    path,
                })
            }
            2 => {
                let host = self.host.trim().to_string();
                let share = self.share.trim().trim_matches('/').to_string();
                if host.is_empty() {
                    return Err(t("err.smb_host"));
                }
                if share.is_empty() {
                    return Err(t("err.smb_share"));
                }
                Ok(Endpoint::Smb {
                    host,
                    share,
                    path,
                    user: self.user.trim().to_string(),
                    password: self.password.clone(),
                })
            }
            _ => Err(t("draft.unknown_kind")),
        }
    }
}

/// The action performed in the form.
pub enum DraftAction {
    Save,
    Cancel,
}

/// The task draft shown in the form.
pub struct TaskDraft {
    pub id: Option<Uuid>,
    pub name: String,
    pub algorithm: usize,
    pub source: DraftEndpoint,
    pub destination: DraftEndpoint,
    /// See `Task::show_progress_bar`.
    pub show_progress_bar: bool,
    /// See `Task::schedule` — the automatic-run schedule.
    pub schedule_enabled: bool,
    /// Index into `ScheduleKind::ALL`.
    pub schedule_kind: usize,
    /// Time as `HH:MM` (for the daily and weekly schedules).
    pub schedule_time: String,
    /// Interval in minutes (a string — it is a form field).
    pub schedule_interval: String,
    /// Ticked weekdays: indices 0 (Mon) ... 6 (Sun).
    pub schedule_days: Vec<usize>,
    /// Index into `MissedRunPolicy::ALL` — what to do with a missed run.
    pub schedule_on_missed: usize,
    /// Index into `BusyPolicy::ALL` — what to do while a run is still going.
    pub schedule_on_busy: usize,
    /// Number of retries after an error (a string — it is a form field).
    pub schedule_retries: String,
    /// Pause before a retry, in minutes (a string — it is a form field).
    pub schedule_retry_after: String,
    pub error: Option<String>,
}

impl Default for TaskDraft {
    fn default() -> Self {
        Self {
            id: None,
            name: String::new(),
            algorithm: 1,
            source: DraftEndpoint::default(),
            destination: DraftEndpoint::default(),
            show_progress_bar: false,
            schedule_enabled: false,
            schedule_kind: 0,
            schedule_time: "03:00".to_string(),
            schedule_interval: "60".to_string(),
            schedule_days: Vec::new(),
            schedule_on_missed: 0,
            schedule_on_busy: 0,
            schedule_retries: "0".to_string(),
            schedule_retry_after: "5".to_string(),
            error: None,
        }
    }
}

impl TaskDraft {
    pub fn from_task(task: &Task) -> Self {
        let algorithm = SyncAlgorithm::ALL
            .iter()
            .position(|a| *a == task.algorithm)
            .unwrap_or(1);
        let schedule_kind = ScheduleKind::ALL
            .iter()
            .position(|k| *k == task.schedule.kind)
            .unwrap_or(0);
        let schedule_on_missed = MissedRunPolicy::ALL
            .iter()
            .position(|p| *p == task.schedule.on_missed)
            .unwrap_or(0);
        let schedule_on_busy = BusyPolicy::ALL
            .iter()
            .position(|p| *p == task.schedule.on_busy)
            .unwrap_or(0);
        Self {
            id: Some(task.id),
            name: task.name.clone(),
            algorithm,
            source: DraftEndpoint::from_endpoint(&task.source),
            destination: DraftEndpoint::from_endpoint(&task.destination),
            show_progress_bar: task.show_progress_bar,
            schedule_enabled: task.schedule.enabled,
            schedule_kind,
            schedule_time: task.schedule.time.clone(),
            schedule_interval: task.schedule.interval_minutes.to_string(),
            schedule_days: task.schedule.weekdays.iter().map(|d| *d as usize).collect(),
            schedule_on_missed,
            schedule_on_busy,
            schedule_retries: task.schedule.retries.to_string(),
            schedule_retry_after: if task.schedule.retry_after_minutes == 0 {
                "5".to_string()
            } else {
                task.schedule.retry_after_minutes.to_string()
            },
            error: None,
        }
    }

    /// Draw the form; return the action the user performed, if any.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<DraftAction> {
        ui.label(t("draft.name"));
        ui.add(
            egui::TextEdit::singleline(&mut self.name)
                .desired_width(420.0)
                .hint_text(t("draft.name_hint")),
        );

        ui.add_space(8.0);
        ui.strong(t("draft.source"));
        self.source.ui(ui, "source");

        ui.add_space(8.0);
        ui.strong(t("draft.destination"));
        self.destination.ui(ui, "dest");

        ui.add_space(8.0);
        ui.strong(t("draft.algorithm"));
        for (i, algo) in SyncAlgorithm::ALL.iter().enumerate() {
            ui.radio_value(&mut self.algorithm, i, algo.label());
        }

        ui.add_space(8.0);
        ui.strong(t("draft.extra"));
        ui.checkbox(&mut self.show_progress_bar, t("draft.progress_bar"));
        ui.label(egui::RichText::new(t("draft.progress_warning")).small().weak());

        ui.add_space(8.0);
        self.schedule_ui(ui);

        if let Some(err) = &self.error {
            ui.add_space(6.0);
            ui.colored_label(egui::Color32::from_rgb(220, 80, 80), err);
        }

        ui.add_space(10.0);
        let mut action = None;
        ui.horizontal(|ui| {
            if ui.button(t("draft.save")).clicked() {
                match self.build() {
                    Ok(_) => {
                        self.error = None;
                        action = Some(DraftAction::Save);
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            if ui.button(t("draft.cancel")).clicked() {
                action = Some(DraftAction::Cancel);
            }
        });
        action
    }

    /// The "Automatic runs" section of the form.
    fn schedule_ui(&mut self, ui: &mut egui::Ui) {
        ui.strong(t("draft.schedule"));
        ui.checkbox(&mut self.schedule_enabled, t("draft.schedule_enabled"));
        if !self.schedule_enabled {
            ui.label(egui::RichText::new(t("draft.schedule_off")).small().weak());
            return;
        }

        ui.indent("schedule_fields", |ui| {
            for (i, kind) in ScheduleKind::ALL.iter().enumerate() {
                ui.radio_value(&mut self.schedule_kind, i, kind.label());
            }
            let kind = ScheduleKind::ALL[self.schedule_kind.min(ScheduleKind::ALL.len() - 1)];

            if kind != ScheduleKind::Interval {
                ui.horizontal(|ui| {
                    ui.label(t("draft.schedule_time"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.schedule_time)
                            .desired_width(80.0)
                            .hint_text("03:30"),
                    );
                });
            }

            match kind {
                ScheduleKind::Interval => {
                    ui.horizontal(|ui| {
                        ui.label(t("draft.schedule_interval"));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.schedule_interval)
                                .desired_width(80.0)
                                .hint_text("60"),
                        );
                    });
                }
                ScheduleKind::Daily => {}
                ScheduleKind::Weekly => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("draft.schedule_days"));
                        for (i, label) in lang::weekdays().iter().enumerate() {
                            let mut on = self.schedule_days.contains(&i);
                            if ui.checkbox(&mut on, label.as_str()).changed() {
                                if on {
                                    if !self.schedule_days.contains(&i) {
                                        self.schedule_days.push(i);
                                    }
                                } else {
                                    self.schedule_days.retain(|d| *d != i);
                                }
                            }
                        }
                    });
                }
            }

            ui.label(egui::RichText::new(t("draft.schedule_note")).small().weak());

            ui.add_space(4.0);
            ui.label(t("draft.schedule_missed"));
            for (i, policy) in MissedRunPolicy::ALL.iter().enumerate() {
                ui.radio_value(&mut self.schedule_on_missed, i, policy.label());
            }

            ui.label(t("draft.schedule_busy"));
            for (i, policy) in BusyPolicy::ALL.iter().enumerate() {
                ui.radio_value(&mut self.schedule_on_busy, i, policy.label());
            }

            ui.horizontal(|ui| {
                ui.label(t("draft.schedule_retries"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.schedule_retries)
                        .desired_width(50.0)
                        .hint_text("0"),
                );
                ui.label(t("draft.schedule_pause"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.schedule_retry_after)
                        .desired_width(50.0)
                        .hint_text("5"),
                );
            });
            ui.label(
                egui::RichText::new(t("draft.schedule_retries_note")).small().weak(),
            );
        });
    }

    /// Build the schedule out of the form fields.
    fn build_schedule(&self) -> Result<Schedule, String> {
        // Retries only concern automatic runs: with the schedule switched off we
        // zero them so that "dead" settings never reach the file.
        let retries: u8 = if self.schedule_enabled {
            self.schedule_retries.trim().parse().unwrap_or(0)
        } else {
            0
        };
        let retry_after: u32 = if self.schedule_enabled {
            self.schedule_retry_after.trim().parse().unwrap_or(0)
        } else {
            0
        };
        let schedule = Schedule {
            enabled: self.schedule_enabled,
            kind: ScheduleKind::ALL[self.schedule_kind.min(ScheduleKind::ALL.len() - 1)],
            time: self.schedule_time.trim().to_string(),
            interval_minutes: self.schedule_interval.trim().parse().unwrap_or(0),
            weekdays: self.schedule_days.iter().map(|d| *d as u8).collect(),
            on_missed: MissedRunPolicy::ALL
                [self.schedule_on_missed.min(MissedRunPolicy::ALL.len() - 1)],
            on_busy: BusyPolicy::ALL[self.schedule_on_busy.min(BusyPolicy::ALL.len() - 1)],
            retries,
            retry_after_minutes: retry_after,
        };
        schedule.validate()?;
        Ok(schedule)
    }

    /// Build the finished task after checking the fields.
    pub fn build(&self) -> Result<Task, String> {
        if self.name.trim().is_empty() {
            return Err(t("err.task_name"));
        }
        let source = self.source.build()?;
        let destination = self.destination.build()?;
        if source == destination {
            return Err(t("err.same_endpoints"));
        }
        let schedule = self.build_schedule()?;
        Ok(Task {
            id: self.id.unwrap_or_else(Uuid::new_v4),
            name: self.name.trim().to_string(),
            source,
            destination,
            algorithm: SyncAlgorithm::ALL[self.algorithm.min(SyncAlgorithm::ALL.len() - 1)],
            show_progress_bar: self.show_progress_bar,
            schedule,
            // Information about the last run is not part of the form:
            // `BackupApp::apply_draft` keeps it from the existing task.
            last_run: None,
            last_ok: None,
            last_summary: None,
        })
    }
}
