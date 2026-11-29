//! Модели данных: точки (источник/назначение), алгоритмы, расписания и задания.

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Точка данных — источник или назначение задания.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Endpoint {
    /// Локальная директория (например `C:\Users\me\Documents`).
    Local { path: String },
    /// FTP-сервер и путь на нём (относительно корня пользователя).
    Ftp {
        host: String,
        port: u16,
        user: String,
        password: String,
        path: String,
    },
    /// Samba/SMB-сервер: `\\host\share` + путь внутри шары.
    Smb {
        host: String,
        share: String,
        path: String,
        user: String,
        password: String,
    },
}

impl Endpoint {
    /// Человекочитаемое описание точки.
    pub fn display(&self) -> String {
        match self {
            Endpoint::Local { path } => format!("Локально: {path}"),
            Endpoint::Ftp { host, port, path, .. } => {
                let p = path.trim_matches('/');
                if p.is_empty() {
                    format!("FTP: ftp://{host}:{port}/")
                } else {
                    format!("FTP: ftp://{host}:{port}/{p}")
                }
            }
            Endpoint::Smb { host, share, path, .. } => {
                let p = path.trim_matches('/').replace('/', "\\");
                if p.is_empty() {
                    format!("SMB: \\\\{host}\\{share}")
                } else {
                    format!("SMB: \\\\{host}\\{share}\\{p}")
                }
            }
        }
    }
}

/// Алгоритм синхронизации источника и назначения.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyncAlgorithm {
    /// 1. Удалить все файлы в назначении, затем скопировать всё из источника.
    CleanThenCopy,
    /// 2. Заменить существующие файлы в назначении (перезапись), лишние не удалять.
    ReplaceAll,
    /// 3. Добавить новые файлы, старые версии сохранить (переименованием с меткой
    ///    времени), если размер файла в источнике отличается от размера в назначении;
    ///    файлы с одинаковым размером пропускаются.
    KeepVersions,
}

impl SyncAlgorithm {
    pub const ALL: &'static [SyncAlgorithm] = &[
        SyncAlgorithm::CleanThenCopy,
        SyncAlgorithm::ReplaceAll,
        SyncAlgorithm::KeepVersions,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            SyncAlgorithm::CleanThenCopy => {
                "1. Удалить все старые файлы в назначении и скопировать источник"
            }
            SyncAlgorithm::ReplaceAll => {
                "2. Заменить все старые файлы в назначении (перезапись)"
            }
            SyncAlgorithm::KeepVersions => {
                "3. Добавить новые, сохранив старые версии (при различии размеров)"
            }
        }
    }
}

/// Что делать, если момент запуска прошёл, пока приложение было закрыто
/// (например ноутбук спал). По умолчанию запуск просто пропускается — это
/// сохраняет поведение версий до 0.3.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MissedRunPolicy {
    /// Пропустить: следующий запуск — по расписанию.
    #[default]
    Skip,
    /// Догнать: один прогон при старте приложения (не по одному за каждый
    /// пропущенный момент).
    RunOnceOnStart,
}

/// Что делать, когда момент запуска наступил, а прошлый прогон ещё выполняется.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BusyPolicy {
    /// Перенести запуск на минуту и пробовать снова (поведение до 0.3).
    #[default]
    Postpone,
    /// Пропустить этот запуск: следующий — по расписанию.
    Skip,
}

impl MissedRunPolicy {
    pub const ALL: &'static [MissedRunPolicy] =
        &[MissedRunPolicy::Skip, MissedRunPolicy::RunOnceOnStart];

    pub fn label(&self) -> &'static str {
        match self {
            MissedRunPolicy::Skip => "Пропустить",
            MissedRunPolicy::RunOnceOnStart => "Догнать один раз при запуске приложения",
        }
    }
}

impl BusyPolicy {
    pub const ALL: &'static [BusyPolicy] = &[BusyPolicy::Postpone, BusyPolicy::Skip];

    pub fn label(&self) -> &'static str {
        match self {
            BusyPolicy::Postpone => "Подождать и перенести на минуту",
            BusyPolicy::Skip => "Пропустить этот запуск",
        }
    }
}

/// Тип расписания автоматического запуска задания.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ScheduleKind {
    /// Каждый день в указанное время.
    #[default]
    Daily,
    /// Каждые N минут.
    Interval,
    /// По выбранным дням недели в указанное время.
    Weekly,
}

impl ScheduleKind {
    pub const ALL: &'static [ScheduleKind] =
        &[ScheduleKind::Daily, ScheduleKind::Interval, ScheduleKind::Weekly];

    pub fn label(&self) -> &'static str {
        match self {
            ScheduleKind::Daily => "Ежедневно в",
            ScheduleKind::Interval => "Каждые N минут",
            ScheduleKind::Weekly => "По дням недели в",
        }
    }
}

/// Подписи дней недели: индекс 0 — понедельник ... 6 — воскресенье.
pub const WEEKDAYS: [&str; 7] = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"];

fn default_time() -> String {
    "03:00".to_string()
}

fn default_interval() -> u32 {
    60
}

/// Расписание автоматического запуска задания.
///
/// По умолчанию выключено: в старых `tasks.json` этого поля нет, и
/// `#[serde(default)]` сохраняет прежнее (ручное) поведение.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Schedule {
    /// Включён ли автозапуск.
    #[serde(default)]
    pub enabled: bool,
    /// Тип расписания.
    #[serde(default)]
    pub kind: ScheduleKind,
    /// Время в формате `ЧЧ:ММ` (для `Daily` и `Weekly`).
    #[serde(default = "default_time")]
    pub time: String,
    /// Интервал в минутах (для `Interval`).
    #[serde(default = "default_interval")]
    pub interval_minutes: u32,
    /// Дни недели: 0 — понедельник ... 6 — воскресенье (для `Weekly`).
    #[serde(default)]
    pub weekdays: Vec<u8>,
    /// Пропущенный запуск: догонять или пропускать. См. `MissedRunPolicy`.
    #[serde(default)]
    pub on_missed: MissedRunPolicy,
    /// Задание ещё выполняется: переносить или пропускать. См. `BusyPolicy`.
    #[serde(default)]
    pub on_busy: BusyPolicy,
    /// Сколько раз повторить прогон после ошибки (0 — не повторять).
    #[serde(default)]
    pub retries: u8,
    /// Пауза перед повтором, минут (значимо при `retries > 0`).
    #[serde(default)]
    pub retry_after_minutes: u32,
}

/// Максимум повторов, который имеет смысл хранить в задании.
pub const MAX_RETRIES: u8 = 10;

impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: ScheduleKind::default(),
            time: default_time(),
            interval_minutes: default_interval(),
            weekdays: Vec::new(),
            on_missed: MissedRunPolicy::default(),
            on_busy: BusyPolicy::default(),
            retries: 0,
            retry_after_minutes: 0,
        }
    }
}

impl Schedule {
    /// Разобрать строку вида `ЧЧ:ММ` (пробелы допустимы).
    fn parse_time(text: &str) -> Option<(u32, u32)> {
        let (h, m) = text.trim().split_once(':')?;
        let hours: u32 = h.trim().parse().ok()?;
        let minutes: u32 = m.trim().parse().ok()?;
        if hours < 24 && minutes < 60 {
            Some((hours, minutes))
        } else {
            None
        }
    }

    /// Момент `ЧЧ:ММ` в указанную дату в локальном часовом поясе.
    fn at_time(day: NaiveDate, hours: u32, minutes: u32) -> Option<chrono::DateTime<Local>> {
        let naive = day.and_hms_opt(hours, minutes, 0)?;
        Local.from_local_datetime(&naive).earliest()
    }

    /// Проверить настройки расписания. Для выключенного всегда `Ok`.
    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if self.kind != ScheduleKind::Interval && Self::parse_time(&self.time).is_none() {
            return Err(format!(
                "Расписание: время «{}» должно быть в формате ЧЧ:ММ (например 03:30)",
                self.time.trim()
            ));
        }
        match self.kind {
            ScheduleKind::Interval => {
                if self.interval_minutes == 0 {
                    return Err("Расписание: интервал должен быть не меньше 1 минуты".to_string());
                }
                if self.interval_minutes > 60 * 24 * 366 {
                    return Err("Расписание: интервал не должен превышать год".to_string());
                }
            }
            ScheduleKind::Weekly => {
                if self.weekdays.is_empty() {
                    return Err("Расписание: выберите хотя бы один день недели".to_string());
                }
            }
            ScheduleKind::Daily => {}
        }
        if self.retries > MAX_RETRIES {
            return Err(format!(
                "Расписание: число повторов не должно превышать {MAX_RETRIES}"
            ));
        }
        if self.retries > 0 && (self.retry_after_minutes == 0 || self.retry_after_minutes > 60 * 24)
        {
            return Err(
                "Расписание: пауза перед повтором должна быть от 1 минуты до суток".to_string(),
            );
        }
        Ok(())
    }

    /// Ближайший запуск строго позже момента `after`. `None` — если
    /// расписание выключено или время не разобрано.
    pub fn next_run(&self, after: chrono::DateTime<Local>) -> Option<chrono::DateTime<Local>> {
        if !self.enabled {
            return None;
        }
        match self.kind {
            ScheduleKind::Interval => {
                let minutes = self.interval_minutes.max(1) as i64;
                Some(after + chrono::Duration::minutes(minutes))
            }
            ScheduleKind::Daily => {
                let (h, m) = Self::parse_time(&self.time)?;
                let day = after.date_naive();
                let mut next = Self::at_time(day, h, m)?;
                if next <= after {
                    next = Self::at_time(day.checked_add_signed(chrono::Duration::days(1))?, h, m)?;
                }
                Some(next)
            }
            ScheduleKind::Weekly => {
                let (h, m) = Self::parse_time(&self.time)?;
                let today = after.date_naive();
                let today_weekday = today.weekday().num_days_from_monday();
                for offset in 0..8i64 {
                    let weekday = ((today_weekday as i64 + offset) % 7) as u8;
                    if !self.weekdays.contains(&weekday) {
                        continue;
                    }
                    let Some(day) = today.checked_add_signed(chrono::Duration::days(offset)) else {
                        continue;
                    };
                    let Some(candidate) = Self::at_time(day, h, m) else { continue };
                    if candidate > after {
                        return Some(candidate);
                    }
                }
                None
            }
        }
    }

    /// Момент планового запуска, который уже наступил к моменту `now`
    /// (для догона по `MissedRunPolicy::RunOnceOnStart`).
    ///
    /// `last_run` — момент последнего выполнения задания (`None` — задание
    /// ещё ни разу не выполнялось). Возвращает `None`, если догонять нечего:
    /// расписание выключено, момент запуска ещё не наступал или его уже
    /// отработали.
    pub fn missed_slot(
        &self,
        now: chrono::DateTime<Local>,
        last_run: Option<chrono::DateTime<Local>>,
    ) -> Option<chrono::DateTime<Local>> {
        if !self.enabled {
            return None;
        }
        let slot = match self.kind {
            ScheduleKind::Interval => {
                // Догоняем, только если задание уже выполнялось и интервал
                // с тех пор истёк: иначе первый запуск придёт из `next_run`.
                let last = last_run?;
                let due = last + chrono::Duration::minutes(self.interval_minutes.max(1) as i64);
                if due > now {
                    return None;
                }
                due
            }
            ScheduleKind::Daily => {
                let (h, m) = Self::parse_time(&self.time)?;
                let candidate = Self::at_time(now.date_naive(), h, m)?;
                if candidate > now {
                    return None;
                }
                candidate
            }
            ScheduleKind::Weekly => {
                let (h, m) = Self::parse_time(&self.time)?;
                let today = now.date_naive();
                // Ищем ближайший прошлый выбранный день недели (до недели назад).
                let mut found = None;
                for offset in 0..7i64 {
                    let Some(day) = today.checked_sub_signed(chrono::Duration::days(offset)) else {
                        continue;
                    };
                    let weekday = day.weekday().num_days_from_monday();
                    if !self.weekdays.contains(&(weekday as u8)) {
                        continue;
                    }
                    let Some(candidate) = Self::at_time(day, h, m) else { continue };
                    if candidate <= now {
                        found = Some(candidate);
                        break;
                    }
                }
                found?
            }
        };
        // Если задание уже выполнялось позже этого момента — догонять не нужно.
        if last_run.is_some_and(|last| last >= slot) {
            return None;
        }
        Some(slot)
    }

    /// Когда выполнить повтор номер `attempt` (нумерация с 1). `None` — если
    /// повторы выключены или попытки исчерпаны.
    pub fn retry_plan(
        &self,
        attempt: u8,
        now: chrono::DateTime<Local>,
    ) -> Option<chrono::DateTime<Local>> {
        if !self.enabled || self.retries == 0 || attempt == 0 || attempt > self.retries {
            return None;
        }
        let minutes = self.retry_after_minutes.max(1);
        Some(now + chrono::Duration::minutes(minutes as i64))
    }

    /// Короткая подпись для таблицы заданий, например `ежедневно в 03:30`.
    pub fn short_label(&self) -> Option<String> {
        if !self.enabled {
            return None;
        }
        Some(match self.kind {
            ScheduleKind::Interval => format!("каждые {} мин", self.interval_minutes.max(1)),
            ScheduleKind::Daily => format!("ежедневно в {}", self.time.trim()),
            ScheduleKind::Weekly => {
                let days: Vec<&str> = WEEKDAYS
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| self.weekdays.contains(&(*i as u8)))
                    .map(|(_, label)| *label)
                    .collect();
                format!("{} в {}", days.join(", "), self.time.trim())
            }
        })
    }
}

/// Задание на резервное копирование.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Task {
    pub id: Uuid,
    pub name: String,
    pub source: Endpoint,
    pub destination: Endpoint,
    pub algorithm: SyncAlgorithm,
    /// Показывать прогресс-бар выполнения задания.
    ///
    /// При включении движок отправляет в UI отдельное событие на каждый
    /// обработанный файл, а окно перерисовывается чаще — на больших
    /// директориях это может замедлить резервное копирование.
    #[serde(default)]
    pub show_progress_bar: bool,
    /// Расписание автоматического запуска (по умолчанию выключено).
    #[serde(default)]
    pub schedule: Schedule,
    /// Дата и время последнего запуска, формат `%d.%m.%Y %H:%M`.
    ///
    /// Хранится в задании, а не только в состоянии UI, чтобы колонка
    /// «Последний запуск» не обнулялась после закрытия приложения — задания
    /// гоняет планировщик, и пользователю важно видеть результат.
    #[serde(default)]
    pub last_run: Option<String>,
    /// Результат последнего запуска: `true` — успешно, `false` — ошибка,
    /// `None` — запуск не завершался (или остановлен пользователем).
    #[serde(default)]
    pub last_ok: Option<bool>,
    /// Итог последнего запуска для колонки статуса: статистика, текст ошибки
    /// или «остановлено».
    #[serde(default)]
    pub last_summary: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_tasks_json_without_schedule_loads_disabled() {
        let json = r#"{
            "id": "6f1f9b2c-0000-4000-8000-000000000001",
            "name": "старое",
            "source": { "type": "local", "path": "C:\\src" },
            "destination": { "type": "local", "path": "D:\\dst" },
            "algorithm": "ReplaceAll"
        }"#;
        let task: Task = serde_json::from_str(json).expect("старый JSON должен читаться");
        assert!(!task.schedule.enabled, "без поля расписание выключено");
        assert_eq!(task.schedule, Schedule::default());
    }

    #[test]
    fn schedule_roundtrip_keeps_fields() {
        let schedule = Schedule {
            enabled: true,
            kind: ScheduleKind::Weekly,
            time: "07:15".to_string(),
            interval_minutes: 30,
            weekdays: vec![0, 4],
            on_missed: MissedRunPolicy::RunOnceOnStart,
            on_busy: BusyPolicy::Skip,
            retries: 2,
            retry_after_minutes: 15,
        };
        let text = serde_json::to_string(&schedule).unwrap();
        let back: Schedule = serde_json::from_str(&text).unwrap();
        assert_eq!(schedule, back);
    }

    #[test]
    fn schedule_v02_fields_default_to_previous_behaviour() {
        // Расписание из tasks.json версии 0.2: без новых полей.
        let json = r#"{ "enabled": true, "kind": "Daily", "time": "04:00",
                        "interval_minutes": 60, "weekdays": [] }"#;
        let schedule: Schedule = serde_json::from_str(json).expect("старое расписание читается");
        assert_eq!(schedule.on_missed, MissedRunPolicy::Skip);
        assert_eq!(schedule.on_busy, BusyPolicy::Postpone);
        assert_eq!(schedule.retries, 0);
        assert_eq!(schedule.retry_after_minutes, 0);
        assert!(schedule.validate().is_ok());
    }

    #[test]
    fn task_without_last_run_fields_loads_empty() {
        // tasks.json версии 0.2: в заданиях нет полей о последнем запуске.
        let json = r#"{
            "id": "6f1f9b2c-0000-4000-8000-000000000002",
            "name": "старое",
            "source": { "type": "local", "path": "C:\\src" },
            "destination": { "type": "local", "path": "D:\\dst" },
            "algorithm": "ReplaceAll"
        }"#;
        let task: Task = serde_json::from_str(json).expect("старое задание читается");
        assert!(task.last_run.is_none());
        assert!(task.last_ok.is_none());
        assert!(task.last_summary.is_none());

        let with_run = Task {
            last_run: Some("28.11.2026 14:05".to_string()),
            last_ok: Some(true),
            last_summary: Some("скопировано: 3".to_string()),
            ..task
        };
        let text = serde_json::to_string(&with_run).unwrap();
        let back: Task = serde_json::from_str(&text).unwrap();
        assert_eq!(back.last_run.as_deref(), Some("28.11.2026 14:05"));
        assert_eq!(back.last_ok, Some(true));
        assert_eq!(back.last_summary.as_deref(), Some("скопировано: 3"));
    }

    #[test]
    fn schedule_validates_time_and_days() {
        let off = Schedule { enabled: false, time: " nonsense".to_string(), ..Default::default() };
        assert!(off.validate().is_ok(), "выключенное расписание не проверяется");

        let bad_time = Schedule { enabled: true, time: "25:70".to_string(), ..Default::default() };
        assert!(bad_time.validate().is_err(), "времени 25:70 не бывает");

        let weekly_no_days = Schedule {
            enabled: true,
            kind: ScheduleKind::Weekly,
            time: "08:00".to_string(),
            ..Default::default()
        };
        assert!(weekly_no_days.validate().is_err(), "нужен хотя бы один день недели");

        let zero_interval = Schedule {
            enabled: true,
            kind: ScheduleKind::Interval,
            interval_minutes: 0,
            ..Default::default()
        };
        assert!(zero_interval.validate().is_err(), "нулевой интервал недопустим");
    }

    #[test]
    fn daily_next_run_is_tomorrow_when_time_passed() {
        let schedule = Schedule { enabled: true, time: "03:30".to_string(), ..Default::default() };
        let now = Local.with_ymd_and_hms(2026, 11, 28, 9, 0, 0).unwrap();

        let next = schedule.next_run(now).expect("расписание активное");
        assert_eq!(next.format("%Y-%m-%d %H:%M").to_string(), "2026-11-29 03:30");

        let before = schedule
            .next_run(Local.with_ymd_and_hms(2026, 11, 28, 2, 0, 0).unwrap())
            .unwrap();
        assert_eq!(before.format("%Y-%m-%d %H:%M").to_string(), "2026-11-28 03:30");
    }

    #[test]
    fn weekly_next_run_skips_unselected_days() {
        // 28.11.2026 — суббота (индекс 5), выбран только понедельник (индекс 0).
        let schedule = Schedule {
            enabled: true,
            kind: ScheduleKind::Weekly,
            time: "06:00".to_string(),
            weekdays: vec![0],
            ..Default::default()
        };
        let now = Local.with_ymd_and_hms(2026, 11, 28, 12, 0, 0).unwrap();
        let next = schedule.next_run(now).expect("расписание активное");
        assert_eq!(next.format("%Y-%m-%d %H:%M").to_string(), "2026-11-30 06:00");
        assert_eq!(next.weekday().num_days_from_monday(), 0);
    }

    #[test]
    fn interval_next_run_and_disabled_schedule() {
        let schedule = Schedule {
            enabled: true,
            kind: ScheduleKind::Interval,
            interval_minutes: 45,
            ..Default::default()
        };
        let now = Local.with_ymd_and_hms(2026, 11, 28, 23, 50, 0).unwrap();
        let next = schedule.next_run(now).unwrap();
        assert_eq!(next.format("%Y-%m-%d %H:%M").to_string(), "2026-11-29 00:35");
        assert_eq!(schedule.short_label().unwrap(), "каждые 45 мин");

        assert!(Schedule::default().next_run(now).is_none(), "выключенное расписание не запускается");
    }

    #[test]
    fn missed_slot_finds_past_daily_time_only_once() {
        let schedule = Schedule {
            enabled: true,
            time: "03:30".to_string(),
            on_missed: MissedRunPolicy::RunOnceOnStart,
            ..Default::default()
        };
        let now = Local.with_ymd_and_hms(2026, 11, 28, 9, 0, 0).unwrap();

        // Сегодня в 03:30 прогон не выполнялся — есть что догонять.
        assert_eq!(
            schedule.missed_slot(now, None).map(|t| t.format("%H:%M").to_string()),
            Some("03:30".to_string())
        );
        // Выполнялось позже этого момента — догонять не нужно.
        let ran = Local.with_ymd_and_hms(2026, 11, 28, 4, 0, 0).unwrap();
        assert!(schedule.missed_slot(now, Some(ran)).is_none());
        // Выполнялось вчера — сегодняшний слот всё ещё пропущен.
        let ran_yesterday = Local.with_ymd_and_hms(2026, 11, 27, 20, 0, 0).unwrap();
        assert!(schedule.missed_slot(now, Some(ran_yesterday)).is_some());
        // Если время ещё не наступило — пропуска нет.
        let early = Local.with_ymd_and_hms(2026, 11, 28, 2, 0, 0).unwrap();
        assert!(schedule.missed_slot(early, None).is_none());
        // Выключенное расписание не догоняет.
        let off = Schedule { enabled: false, ..schedule };
        assert!(off.missed_slot(now, None).is_none());
    }

    #[test]
    fn missed_slot_for_weekly_and_interval() {
        // 28.11.2026 — суббота, выбран понедельник: ближайший пропуск — 23.11.
        let weekly = Schedule {
            enabled: true,
            kind: ScheduleKind::Weekly,
            time: "06:00".to_string(),
            weekdays: vec![0],
            ..Default::default()
        };
        let now = Local.with_ymd_and_hms(2026, 11, 28, 12, 0, 0).unwrap();
        assert_eq!(
            weekly.missed_slot(now, None).map(|t| t.format("%Y-%m-%d %H:%M").to_string()),
            Some("2026-11-23 06:00".to_string())
        );

        // Интервал: догоняем только если задание уже выполнялось.
        let interval = Schedule {
            enabled: true,
            kind: ScheduleKind::Interval,
            interval_minutes: 30,
            ..Default::default()
        };
        assert!(interval.missed_slot(now, None).is_none(), "первый запуск не пропуск");
        let ran_two_hours_ago = now - chrono::Duration::hours(2);
        assert_eq!(
            interval.missed_slot(now, Some(ran_two_hours_ago)),
            Some(ran_two_hours_ago + chrono::Duration::minutes(30))
        );
        let ran_recently = now - chrono::Duration::minutes(5);
        assert!(interval.missed_slot(now, Some(ran_recently)).is_none());
    }

    #[test]
    fn retry_plan_respects_attempt_and_pause() {
        let now = Local.with_ymd_and_hms(2026, 11, 28, 12, 0, 0).unwrap();
        let off = Schedule { enabled: true, ..Default::default() };
        assert!(off.retry_plan(1, now).is_none(), "повторы выключены");

        let schedule = Schedule {
            enabled: true,
            retries: 2,
            retry_after_minutes: 10,
            ..Default::default()
        };
        assert_eq!(schedule.retry_plan(1, now), Some(now + chrono::Duration::minutes(10)));
        assert!(schedule.retry_plan(3, now).is_none(), "попытки исчерпаны");
        assert!(schedule.retry_plan(0, now).is_none(), "нумерация с единицы");
    }

    #[test]
    fn validate_rejects_bad_retry_settings() {
        let too_many = Schedule {
            enabled: true,
            retries: MAX_RETRIES + 1,
            retry_after_minutes: 5,
            ..Default::default()
        };
        assert!(too_many.validate().is_err(), "слишком много повторов");

        let no_pause = Schedule {
            enabled: true,
            retries: 2,
            retry_after_minutes: 0,
            ..Default::default()
        };
        assert!(no_pause.validate().is_err(), "для повторов нужна пауза");

        let off =
            Schedule { enabled: false, retries: 2, retry_after_minutes: 0, ..Default::default() };
        assert!(off.validate().is_ok(), "выключенное расписание не проверяется");
    }
}
