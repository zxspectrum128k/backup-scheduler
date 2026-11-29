//! Форма создания и редактирования задания (UI-черновик).

use crate::models::{
    BusyPolicy, Endpoint, MissedRunPolicy, Schedule, ScheduleKind, SyncAlgorithm, Task, WEEKDAYS,
};
use eframe::egui;
use uuid::Uuid;

const KIND_LABELS: [&str; 3] = [
    "Локальная директория",
    "FTP-сервер",
    "Samba-сервер (SMB)",
];

/// Черновик точки данных в форме.
#[derive(Clone)]
pub struct DraftEndpoint {
    pub kind: usize, // 0 — локально, 1 — FTP, 2 — SMB
    pub path: String,
    pub host: String,
    pub port: String,
    pub user: String,
    pub password: String,
    pub share: String,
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
        }
    }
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
            },
            Endpoint::Smb { host, share, path, user, password } => Self {
                kind: 2,
                path: path.clone(),
                host: host.clone(),
                port: String::new(),
                user: user.clone(),
                password: password.clone(),
                share: share.clone(),
            },
        }
    }

    /// Отрисовать секцию точки. `id` — уникальный префикс для id виджетов.
    pub fn ui(&mut self, ui: &mut egui::Ui, id: &str) {
        egui::ComboBox::from_id_salt(format!("{id}_kind"))
            .selected_text(KIND_LABELS[self.kind.min(2)])
            .show_ui(ui, |ui| {
                for (i, label) in KIND_LABELS.iter().enumerate() {
                    ui.selectable_value(&mut self.kind, i, *label);
                }
            });

        ui.add_space(4.0);
        match self.kind {
            0 => {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.path)
                            .desired_width(380.0)
                            .hint_text("C:\\Users\\me\\Documents"),
                    );
                    if ui.button("Обзор...").clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            self.path = dir.display().to_string();
                        }
                    }
                });
            }
            1 => {
                egui::Grid::new(format!("{id}_ftp_grid")).spacing([8.0, 6.0]).show(ui, |ui| {
                    ui.label("Хост:");
                    ui.add(egui::TextEdit::singleline(&mut self.host).desired_width(220.0).hint_text("ftp.example.com"));
                    ui.label("Порт:");
                    ui.add(egui::TextEdit::singleline(&mut self.port).desired_width(60.0));
                    ui.end_row();
                    ui.label("Пользователь:");
                    ui.add(egui::TextEdit::singleline(&mut self.user).desired_width(220.0));
                    ui.label("Пароль:");
                    ui.add(egui::TextEdit::singleline(&mut self.password).password(true).desired_width(140.0));
                    ui.end_row();
                    ui.label("Путь на сервере:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.path)
                            .desired_width(420.0)
                            .hint_text("backups/2026 (пусто — корень пользователя)"),
                    );
                    ui.end_row();
                });
            }
            _ => {
                egui::Grid::new(format!("{id}_smb_grid")).spacing([8.0, 6.0]).show(ui, |ui| {
                    ui.label("Хост / IP:");
                    ui.add(egui::TextEdit::singleline(&mut self.host).desired_width(220.0).hint_text("192.168.1.10"));
                    ui.label("Имя шары:");
                    ui.add(egui::TextEdit::singleline(&mut self.share).desired_width(160.0).hint_text("shared"));
                    ui.end_row();
                    ui.label("Пользователь:");
                    ui.add(egui::TextEdit::singleline(&mut self.user).desired_width(220.0).hint_text("пусто — текущая учётная запись"));
                    ui.label("Пароль:");
                    ui.add(egui::TextEdit::singleline(&mut self.password).password(true).desired_width(140.0));
                    ui.end_row();
                    ui.label("Путь в шаре:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.path)
                            .desired_width(420.0)
                            .hint_text("docs/2026 (пусто — корень шары)"),
                    );
                    ui.end_row();
                });
            }
        }
    }

    /// Собрать модель точки из черновика.
    pub fn build(&self) -> Result<Endpoint, String> {
        let path = self.path.trim().to_string();
        match self.kind {
            0 => {
                if path.is_empty() {
                    return Err("Укажите путь локальной директории".to_string());
                }
                Ok(Endpoint::Local { path })
            }
            1 => {
                let host = self.host.trim().to_string();
                if host.is_empty() {
                    return Err("FTP: укажите хост".to_string());
                }
                let port: u16 = self.port.trim().parse().unwrap_or(21);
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
                    return Err("SMB: укажите хост или IP-адрес".to_string());
                }
                if share.is_empty() {
                    return Err("SMB: укажите имя шары".to_string());
                }
                Ok(Endpoint::Smb {
                    host,
                    share,
                    path,
                    user: self.user.trim().to_string(),
                    password: self.password.clone(),
                })
            }
            _ => Err("Неизвестный тип точки".to_string()),
        }
    }
}

/// Действие, выполненное в форме.
pub enum DraftAction {
    Save,
    Cancel,
}

/// Черновик задания в форме.
pub struct TaskDraft {
    pub id: Option<Uuid>,
    pub name: String,
    pub algorithm: usize,
    pub source: DraftEndpoint,
    pub destination: DraftEndpoint,
    /// См. `Task::show_progress_bar`.
    pub show_progress_bar: bool,
    /// См. `Task::schedule` — расписание автозапуска.
    pub schedule_enabled: bool,
    /// Индекс в `ScheduleKind::ALL`.
    pub schedule_kind: usize,
    /// Время в формате `ЧЧ:ММ` (для ежедневного и недельного расписаний).
    pub schedule_time: String,
    /// Интервал в минутах (в виде строки — это поле формы).
    pub schedule_interval: String,
    /// Отмеченные дни недели: индексы 0 (Пн) ... 6 (Вс).
    pub schedule_days: Vec<usize>,
    /// Индекс в `MissedRunPolicy::ALL` — что делать с пропущенным запуском.
    pub schedule_on_missed: usize,
    /// Индекс в `BusyPolicy::ALL` — что делать, если прогон ещё идёт.
    pub schedule_on_busy: usize,
    /// Число повторов после ошибки (строка — это поле формы).
    pub schedule_retries: String,
    /// Пауза перед повтором, минут (строка — это поле формы).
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

    /// Отрисовать форму; вернуть действие, если пользователь его выполнил.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<DraftAction> {
        ui.label("Название задания:");
        ui.add(
            egui::TextEdit::singleline(&mut self.name)
                .desired_width(420.0)
                .hint_text("Например: Документы → FTP"),
        );

        ui.add_space(8.0);
        ui.strong("Источник");
        self.source.ui(ui, "source");

        ui.add_space(8.0);
        ui.strong("Назначение");
        self.destination.ui(ui, "dest");

        ui.add_space(8.0);
        ui.strong("Алгоритм синхронизации");
        for (i, algo) in SyncAlgorithm::ALL.iter().enumerate() {
            ui.radio_value(&mut self.algorithm, i, algo.label());
        }

        ui.add_space(8.0);
        ui.strong("Дополнительно");
        ui.checkbox(&mut self.show_progress_bar, "Показывать прогресс-бар");
        ui.label(
            egui::RichText::new(
                "Внимание: прогресс-бар обновляется на каждом файле и может \
                 замедлять процесс резервного копирования больших директорий.",
            )
            .small()
            .weak(),
        );

        ui.add_space(8.0);
        self.schedule_ui(ui);

        if let Some(err) = &self.error {
            ui.add_space(6.0);
            ui.colored_label(egui::Color32::from_rgb(220, 80, 80), err);
        }

        ui.add_space(10.0);
        let mut action = None;
        ui.horizontal(|ui| {
            if ui.button("Сохранить").clicked() {
                match self.build() {
                    Ok(_) => {
                        self.error = None;
                        action = Some(DraftAction::Save);
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            if ui.button("Отмена").clicked() {
                action = Some(DraftAction::Cancel);
            }
        });
        action
    }

    /// Секция формы «Расписание автозапуска».
    fn schedule_ui(&mut self, ui: &mut egui::Ui) {
        ui.strong("Расписание автозапуска");
        ui.checkbox(&mut self.schedule_enabled, "Выполнять автоматически");
        if !self.schedule_enabled {
            ui.label(
                egui::RichText::new("Задание будет запускаться только кнопкой «▶ Запустить».")
                    .small()
                    .weak(),
            );
            return;
        }

        ui.indent("schedule_fields", |ui| {
            for (i, kind) in ScheduleKind::ALL.iter().enumerate() {
                ui.radio_value(&mut self.schedule_kind, i, kind.label());
            }
            let kind = ScheduleKind::ALL[self.schedule_kind.min(ScheduleKind::ALL.len() - 1)];

            if kind != ScheduleKind::Interval {
                ui.horizontal(|ui| {
                    ui.label("Время (ЧЧ:ММ):");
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
                        ui.label("Интервал, минут:");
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
                        ui.label("Дни недели:");
                        for (i, label) in WEEKDAYS.iter().enumerate() {
                            let mut on = self.schedule_days.contains(&i);
                            if ui.checkbox(&mut on, *label).changed() {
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

            ui.label(
                egui::RichText::new(
                    "Автозапуск работает, пока приложение открыто (в том числе \
                     свёрнутым в трей). После закрытия окна по крестику задания \
                     продолжают выполняться по расписанию.",
                )
                .small()
                .weak(),
            );

            ui.add_space(4.0);
            ui.label("Если момент запуска прошёл (компьютер спал, приложение закрыто):");
            for (i, policy) in MissedRunPolicy::ALL.iter().enumerate() {
                ui.radio_value(&mut self.schedule_on_missed, i, policy.label());
            }

            ui.label("Если задание ещё выполняется в этот момент:");
            for (i, policy) in BusyPolicy::ALL.iter().enumerate() {
                ui.radio_value(&mut self.schedule_on_busy, i, policy.label());
            }

            ui.horizontal(|ui| {
                ui.label("Повторы после ошибки:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.schedule_retries)
                        .desired_width(50.0)
                        .hint_text("0"),
                );
                ui.label(", пауза, минут:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.schedule_retry_after)
                        .desired_width(50.0)
                        .hint_text("5"),
                );
            });
            ui.label(
                egui::RichText::new(
                    "0 повторов — после ошибки запуск только по расписанию или кнопкой. \
                     Остановленное кнопкой «⏹ Остановить» задание не повторяется.",
                )
                .small()
                .weak(),
            );
        });
    }

    /// Собрать расписание из полей формы.
    fn build_schedule(&self) -> Result<Schedule, String> {
        // Повторы относятся только к автоматическим запускам: для выключенного
        // расписания обнуляем, чтобы в файл не попадали «мёртвые» настройки.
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

    /// Собрать готовое задание, проверив поля.
    pub fn build(&self) -> Result<Task, String> {
        if self.name.trim().is_empty() {
            return Err("Укажите название задания".to_string());
        }
        let source = self.source.build()?;
        let destination = self.destination.build()?;
        if source == destination {
            return Err("Источник и назначение совпадают".to_string());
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
            // Сведения о последнем запуске — не часть формы: их сохраняет
            // `BackupApp::apply_draft` из существующего задания.
            last_run: None,
            last_ok: None,
            last_summary: None,
        })
    }
}
