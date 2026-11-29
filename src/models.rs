//! Data models: end-points (source/destination), algorithms, schedules and tasks.

use crate::lang::{self, t, tf};
use chrono::{Datelike, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A data end-point — the source or the destination of a task.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Endpoint {
    /// A local directory (for example `C:\Users\me\Documents`).
    Local { path: String },
    /// An FTP server and a path on it (relative to the user's root).
    Ftp {
        host: String,
        port: u16,
        user: String,
        password: String,
        path: String,
    },
    /// A Samba/SMB server: `\\host\share` plus a path inside the share.
    Smb {
        host: String,
        share: String,
        path: String,
        user: String,
        password: String,
    },
}

impl Endpoint {
    /// A human-readable description of the end-point.
    pub fn display(&self) -> String {
        match self {
            Endpoint::Local { path } => tf("endpoint.local", &[("path", path)]),
            Endpoint::Ftp { host, port, path, .. } => {
                let p = path.trim_matches('/');
                tf(
                    "endpoint.ftp",
                    &[("host", host), ("port", &port.to_string()), ("path", p)],
                )
            }
            Endpoint::Smb { host, share, path, .. } => {
                let p = path.trim_matches('/').replace('/', "\\");
                if p.is_empty() {
                    tf("endpoint.smb_root", &[("host", host), ("share", share)])
                } else {
                    tf("endpoint.smb", &[("host", host), ("share", share), ("path", &p)])
                }
            }
        }
    }

    /// Check that the end-point is usable. The very requirements the task form
    /// (`draft.rs`) has: console input has to satisfy them as well.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Endpoint::Local { path } => {
                if path.trim().is_empty() {
                    return Err(t("err.local_path"));
                }
                Ok(())
            }
            Endpoint::Ftp { host, port, .. } => {
                if host.trim().is_empty() {
                    return Err(t("err.ftp_host"));
                }
                if *port == 0 {
                    return Err(t("err.ftp_port"));
                }
                Ok(())
            }
            Endpoint::Smb { host, share, .. } => {
                if host.trim().is_empty() {
                    return Err(t("err.smb_host"));
                }
                if share.trim().is_empty() {
                    return Err(t("err.smb_share"));
                }
                Ok(())
            }
        }
    }
}


/// The synchronization algorithm between the source and the destination.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyncAlgorithm {
    /// 1. Delete every file in the destination, then copy everything from the source.
    CleanThenCopy,
    /// 2. Replace the existing files in the destination (overwrite), keep the extras.
    ReplaceAll,
    /// 3. Add new files and keep the old versions (renaming them with a time stamp)
    ///    whenever the source file size differs from the destination one;
    ///    files of equal size are skipped.
    KeepVersions,
}

impl SyncAlgorithm {
    pub const ALL: &'static [SyncAlgorithm] = &[
        SyncAlgorithm::CleanThenCopy,
        SyncAlgorithm::ReplaceAll,
        SyncAlgorithm::KeepVersions,
    ];

    pub fn label(&self) -> String {
        match self {
            SyncAlgorithm::CleanThenCopy => t("algo.clean_then_copy"),
            SyncAlgorithm::ReplaceAll => t("algo.replace_all"),
            SyncAlgorithm::KeepVersions => t("algo.keep_versions"),
        }
    }

    /// Short caption: the status column of the task table and `bsctl task list` output.
    pub fn short_label(&self) -> String {
        match self {
            SyncAlgorithm::CleanThenCopy => t("algo.short.clean_then_copy"),
            SyncAlgorithm::ReplaceAll => t("algo.short.replace_all"),
            SyncAlgorithm::KeepVersions => t("algo.short.keep_versions"),
        }
    }
}

/// What to do when the scheduled moment passed while the application was closed
/// (for example the laptop was asleep). By default the run is simply skipped —
/// that keeps the pre-0.3 behaviour.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MissedRunPolicy {
    /// Skip: the next run happens on schedule.
    #[default]
    Skip,
    /// Catch up: a single run when the application starts (not one per every
    /// missed moment).
    RunOnceOnStart,
}

/// What to do when the scheduled moment arrives while the previous run is still
/// going.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BusyPolicy {
    /// Move the run a minute later and try again (the pre-0.3 behaviour).
    #[default]
    Postpone,
    /// Skip this run: the next one happens on schedule.
    Skip,
}

impl MissedRunPolicy {
    pub const ALL: &'static [MissedRunPolicy] =
        &[MissedRunPolicy::Skip, MissedRunPolicy::RunOnceOnStart];

    pub fn label(&self) -> String {
        match self {
            MissedRunPolicy::Skip => t("policy.missed.skip"),
            MissedRunPolicy::RunOnceOnStart => t("policy.missed.run_once"),
        }
    }
}

impl BusyPolicy {
    pub const ALL: &'static [BusyPolicy] = &[BusyPolicy::Postpone, BusyPolicy::Skip];

    pub fn label(&self) -> String {
        match self {
            BusyPolicy::Postpone => t("policy.busy.postpone"),
            BusyPolicy::Skip => t("policy.busy.skip"),
        }
    }
}

/// The kind of the automatic-run schedule of a task.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ScheduleKind {
    /// Every day at the given time.
    #[default]
    Daily,
    /// Every N minutes.
    Interval,
    /// On the chosen weekdays at the given time.
    Weekly,
}

impl ScheduleKind {
    pub const ALL: &'static [ScheduleKind] =
        &[ScheduleKind::Daily, ScheduleKind::Interval, ScheduleKind::Weekly];

    pub fn label(&self) -> String {
        match self {
            ScheduleKind::Daily => t("sched.kind.daily"),
            ScheduleKind::Interval => t("sched.kind.interval"),
            ScheduleKind::Weekly => t("sched.kind.weekly"),
        }
    }
}

// Weekday captions live in `lang::weekdays()` (index 0 — Monday ... 6 — Sunday):
// they show up both in the task form and in the schedule column, so they belong
// to the translation catalog rather than here.

fn default_time() -> String {
    "03:00".to_string()
}

fn default_interval() -> u32 {
    60
}

/// The schedule of automatic runs of a task.
///
/// Off by default: old `tasks.json` files do not have this field, and
/// `#[serde(default)]` keeps the previous (manual-only) behaviour.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Schedule {
    /// Whether the automatic runs are enabled.
    #[serde(default)]
    pub enabled: bool,
    /// The kind of the schedule.
    #[serde(default)]
    pub kind: ScheduleKind,
    /// Time as `HH:MM` (used by `Daily` and `Weekly`).
    #[serde(default = "default_time")]
    pub time: String,
    /// Interval in minutes (used by `Interval`).
    #[serde(default = "default_interval")]
    pub interval_minutes: u32,
    /// Weekdays: 0 — Monday ... 6 — Sunday (used by `Weekly`).
    #[serde(default)]
    pub weekdays: Vec<u8>,
    /// A missed run: catch it up or skip it. See `MissedRunPolicy`.
    #[serde(default)]
    pub on_missed: MissedRunPolicy,
    /// The task is still running: postpone or skip. See `BusyPolicy`.
    #[serde(default)]
    pub on_busy: BusyPolicy,
    /// How many times to repeat a run after an error (0 — never retry).
    #[serde(default)]
    pub retries: u8,
    /// Pause before a retry, in minutes (only matters when `retries > 0`).
    #[serde(default)]
    pub retry_after_minutes: u32,
}

/// The largest number of retries it makes sense to store in a task.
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
    /// Parse a `HH:MM` string (surrounding spaces allowed).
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

    /// The `HH:MM` moment on the given day in the local time zone.
    fn at_time(day: NaiveDate, hours: u32, minutes: u32) -> Option<chrono::DateTime<Local>> {
        let naive = day.and_hms_opt(hours, minutes, 0)?;
        Local.from_local_datetime(&naive).earliest()
    }

    /// Check the schedule settings. Always `Ok` for a disabled schedule.
    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if self.kind != ScheduleKind::Interval && Self::parse_time(&self.time).is_none() {
            return Err(tf("sched.err.time", &[("time", self.time.trim())]));
        }
        match self.kind {
            ScheduleKind::Interval => {
                if self.interval_minutes == 0 {
                    return Err(t("sched.err.interval_zero"));
                }
                if self.interval_minutes > 60 * 24 * 366 {
                    return Err(t("sched.err.interval_year"));
                }
            }
            ScheduleKind::Weekly => {
                if self.weekdays.is_empty() {
                    return Err(t("sched.err.weekdays"));
                }
            }
            ScheduleKind::Daily => {}
        }
        if self.retries > MAX_RETRIES {
            return Err(tf("sched.err.retries", &[("max", &MAX_RETRIES.to_string())]));
        }
        if self.retries > 0 && (self.retry_after_minutes == 0 || self.retry_after_minutes > 60 * 24)
        {
            return Err(t("sched.err.retry_pause"));
        }
        Ok(())
    }

    /// The nearest run strictly later than `after`. `None` if the schedule is
    /// disabled or the time cannot be parsed.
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

    /// The scheduled moment that has already arrived by `now`
    /// (for catching up according to `MissedRunPolicy::RunOnceOnStart`).
    ///
    /// `last_run` is the moment the task last ran (`None` — the task has never
    /// run). Returns `None` when there is nothing to catch up: the schedule is
    /// disabled, the moment has not arrived yet, or it has already been handled.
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
                // We only catch up if the task already ran and the interval has
                // passed since then: otherwise the first run comes from `next_run`.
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
                // Look for the nearest past weekday that is selected (up to a week back).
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
        // If the task already ran after that moment, there is nothing to catch up.
        if last_run.is_some_and(|last| last >= slot) {
            return None;
        }
        Some(slot)
    }

    /// When to perform retry number `attempt` (numbering starts at 1). `None` if
    /// retries are disabled or the attempts are used up.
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

    /// Short caption for the task table, for example `daily at 03:30`.
    pub fn short_label(&self) -> Option<String> {
        if !self.enabled {
            return None;
        }
        Some(match self.kind {
            ScheduleKind::Interval => {
                let minutes = self.interval_minutes.max(1).to_string();
                tf("sched.short.interval", &[("n", &minutes)])
            }
            ScheduleKind::Daily => tf("sched.short.daily", &[("time", self.time.trim())]),
            ScheduleKind::Weekly => {
                let days: Vec<String> = lang::weekdays()
                    .into_iter()
                    .enumerate()
                    .filter(|(i, _)| self.weekdays.contains(&(*i as u8)))
                    .map(|(_, label)| label)
                    .collect();
                let joined = days.join(", ");
                tf("sched.short.weekly", &[("days", &joined), ("time", self.time.trim())])
            }
        })
    }
}

/// A backup task.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Task {
    pub id: Uuid,
    pub name: String,
    pub source: Endpoint,
    pub destination: Endpoint,
    pub algorithm: SyncAlgorithm,
    /// Show a progress bar while the task runs.
    ///
    /// When enabled the engine sends a separate UI event for every file it
    /// handles and the window repaints more often — on large directories that
    /// can slow the backup down.
    #[serde(default)]
    pub show_progress_bar: bool,
    /// The schedule of automatic runs (disabled by default).
    #[serde(default)]
    pub schedule: Schedule,
    /// Date and time of the last run, format `%d.%m.%Y %H:%M`.
    ///
    /// Stored in the task rather than only in the UI state so that the "Last
    /// run" column does not reset after the application closes — the scheduler
    /// runs tasks on its own and the user needs to see the result.
    #[serde(default)]
    pub last_run: Option<String>,
    /// The result of the last run: `true` — success, `false` — an error,
    /// `None` — the run did not finish (or the user stopped it).
    #[serde(default)]
    pub last_ok: Option<bool>,
    /// The outcome of the last run for the status column: statistics, the error
    /// text or "stopped".
    #[serde(default)]
    pub last_summary: Option<String>,
}

/// The format of the `Task::last_run` stamp. Shared: the window, the console and
/// the scheduler all use it, and the scheduler tells by it whether the task ran
/// after a missed slot.
pub const STAMP_FORMAT: &str = "%d.%m.%Y %H:%M";

impl Task {
    /// Validate the whole task — the same checks the form makes before saving.
    ///
    /// The console commands `bsctl task add|edit` need this: JSON coming from a
    /// file or stdin is unverified, and a broken task would land in `tasks.json`
    /// and only show up during a run.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(t("err.task_name"));
        }
        self.source.validate()?;
        self.destination.validate()?;
        if self.source == self.destination {
            return Err(t("err.same_endpoints"));
        }
        self.schedule.validate()?;
        Ok(())
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;

    /// The catalog language is process-wide, so a test that checks localized
    /// captions pins the language and restores the previous value on drop.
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

    #[test]
    fn old_tasks_json_without_schedule_loads_disabled() {
        let json = r#"{
            "id": "6f1f9b2c-0000-4000-8000-000000000001",
            "name": "old",
            "source": { "type": "local", "path": "C:\\src" },
            "destination": { "type": "local", "path": "D:\\dst" },
            "algorithm": "ReplaceAll"
        }"#;
        let task: Task = serde_json::from_str(json).expect("old JSON must load");
        assert!(!task.schedule.enabled, "without the field the schedule is off");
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
        // A schedule from a version 0.2 tasks.json: without the new fields.
        let json = r#"{ "enabled": true, "kind": "Daily", "time": "04:00",
                        "interval_minutes": 60, "weekdays": [] }"#;
        let schedule: Schedule = serde_json::from_str(json).expect("old schedule loads");
        assert_eq!(schedule.on_missed, MissedRunPolicy::Skip);
        assert_eq!(schedule.on_busy, BusyPolicy::Postpone);
        assert_eq!(schedule.retries, 0);
        assert_eq!(schedule.retry_after_minutes, 0);
        assert!(schedule.validate().is_ok());
    }

    #[test]
    fn task_without_last_run_fields_loads_empty() {
        // tasks.json of version 0.2: tasks have no last-run fields.
        let json = r#"{
            "id": "6f1f9b2c-0000-4000-8000-000000000002",
            "name": "old",
            "source": { "type": "local", "path": "C:\\src" },
            "destination": { "type": "local", "path": "D:\\dst" },
            "algorithm": "ReplaceAll"
        }"#;
        let task: Task = serde_json::from_str(json).expect("old task loads");
        assert!(task.last_run.is_none());
        assert!(task.last_ok.is_none());
        assert!(task.last_summary.is_none());

        let with_run = Task {
            last_run: Some("28.11.2026 14:05".to_string()),
            last_ok: Some(true),
            last_summary: Some("copied: 3".to_string()),
            ..task
        };
        let text = serde_json::to_string(&with_run).unwrap();
        let back: Task = serde_json::from_str(&text).unwrap();
        assert_eq!(back.last_run.as_deref(), Some("28.11.2026 14:05"));
        assert_eq!(back.last_ok, Some(true));
        assert_eq!(back.last_summary.as_deref(), Some("copied: 3"));
    }

    #[test]
    fn schedule_validates_time_and_days() {
        let off = Schedule { enabled: false, time: " nonsense".to_string(), ..Default::default() };
        assert!(off.validate().is_ok(), "a disabled schedule is not validated");

        let bad_time = Schedule { enabled: true, time: "25:70".to_string(), ..Default::default() };
        assert!(bad_time.validate().is_err(), "25:70 is not a time");

        let weekly_no_days = Schedule {
            enabled: true,
            kind: ScheduleKind::Weekly,
            time: "08:00".to_string(),
            ..Default::default()
        };
        assert!(weekly_no_days.validate().is_err(), "at least one weekday is required");

        let zero_interval = Schedule {
            enabled: true,
            kind: ScheduleKind::Interval,
            interval_minutes: 0,
            ..Default::default()
        };
        assert!(zero_interval.validate().is_err(), "a zero interval is not allowed");
    }

    #[test]
    fn daily_next_run_is_tomorrow_when_time_passed() {
        let schedule = Schedule { enabled: true, time: "03:30".to_string(), ..Default::default() };
        let now = Local.with_ymd_and_hms(2026, 11, 28, 9, 0, 0).unwrap();

        let next = schedule.next_run(now).expect("the schedule is active");
        assert_eq!(next.format("%Y-%m-%d %H:%M").to_string(), "2026-11-29 03:30");

        let before = schedule
            .next_run(Local.with_ymd_and_hms(2026, 11, 28, 2, 0, 0).unwrap())
            .unwrap();
        assert_eq!(before.format("%Y-%m-%d %H:%M").to_string(), "2026-11-28 03:30");
    }

    #[test]
    fn weekly_next_run_skips_unselected_days() {
        // 28.11.2026 is Saturday (index 5), only Monday (index 0) is selected.
        let schedule = Schedule {
            enabled: true,
            kind: ScheduleKind::Weekly,
            time: "06:00".to_string(),
            weekdays: vec![0],
            ..Default::default()
        };
        let now = Local.with_ymd_and_hms(2026, 11, 28, 12, 0, 0).unwrap();
        let next = schedule.next_run(now).expect("the schedule is active");
        assert_eq!(next.format("%Y-%m-%d %H:%M").to_string(), "2026-11-30 06:00");
        assert_eq!(next.weekday().num_days_from_monday(), 0);
    }

    #[test]
    fn interval_next_run_and_disabled_schedule() {
        let _ru = Catalog::pin(Lang::Ru);
        let schedule = Schedule {
            enabled: true,
            kind: ScheduleKind::Interval,
            interval_minutes: 45,
            ..Default::default()
        };
        let now = Local.with_ymd_and_hms(2026, 11, 28, 23, 50, 0).unwrap();
        let next = schedule.next_run(now).unwrap();
        assert_eq!(next.format("%Y-%m-%d %H:%M").to_string(), "2026-11-29 00:35");
        // The Russian rendering is verified through the key, not through a hard-coded
        // string: the wording itself belongs to the translation table.
        assert_eq!(
            schedule.short_label().unwrap(),
            tf("sched.short.interval", &[("n", "45")])
        );

        assert!(
            Schedule::default().next_run(now).is_none(),
            "a disabled schedule never runs"
        );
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

        // Nothing ran at 03:30 today — there is something to catch up.
        assert_eq!(
            schedule.missed_slot(now, None).map(|t| t.format("%H:%M").to_string()),
            Some("03:30".to_string())
        );
        // It ran after that moment — nothing to catch up.
        let ran = Local.with_ymd_and_hms(2026, 11, 28, 4, 0, 0).unwrap();
        assert!(schedule.missed_slot(now, Some(ran)).is_none());
        // It ran yesterday — today's slot is still missed.
        let ran_yesterday = Local.with_ymd_and_hms(2026, 11, 27, 20, 0, 0).unwrap();
        assert!(schedule.missed_slot(now, Some(ran_yesterday)).is_some());
        // If the time has not come yet, there is no miss.
        let early = Local.with_ymd_and_hms(2026, 11, 28, 2, 0, 0).unwrap();
        assert!(schedule.missed_slot(early, None).is_none());
        // A disabled schedule never catches up.
        let off = Schedule { enabled: false, ..schedule };
        assert!(off.missed_slot(now, None).is_none());
    }

    #[test]
    fn missed_slot_for_weekly_and_interval() {
        // 28.11.2026 is Saturday, Monday is selected: the nearest miss is 23.11.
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

        // Interval: we only catch up when the task has already run.
        let interval = Schedule {
            enabled: true,
            kind: ScheduleKind::Interval,
            interval_minutes: 30,
            ..Default::default()
        };
        assert!(interval.missed_slot(now, None).is_none(), "the first run is not a miss");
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
        assert!(off.retry_plan(1, now).is_none(), "retries are off");

        let schedule = Schedule {
            enabled: true,
            retries: 2,
            retry_after_minutes: 10,
            ..Default::default()
        };
        assert_eq!(schedule.retry_plan(1, now), Some(now + chrono::Duration::minutes(10)));
        assert!(schedule.retry_plan(3, now).is_none(), "the attempts are used up");
        assert!(schedule.retry_plan(0, now).is_none(), "numbering starts at one");
    }

    #[test]
    fn validate_rejects_bad_retry_settings() {
        let too_many = Schedule {
            enabled: true,
            retries: MAX_RETRIES + 1,
            retry_after_minutes: 5,
            ..Default::default()
        };
        assert!(too_many.validate().is_err(), "too many retries");

        let no_pause = Schedule {
            enabled: true,
            retries: 2,
            retry_after_minutes: 0,
            ..Default::default()
        };
        assert!(no_pause.validate().is_err(), "retries need a pause");

        let off =
            Schedule { enabled: false, retries: 2, retry_after_minutes: 0, ..Default::default() };
        assert!(off.validate().is_ok(), "a disabled schedule is not validated");
    }

    #[test]
    fn task_validate_covers_endpoints_and_name() {
        let local = || Endpoint::Local { path: "C:\\src".to_string() };
        let task = Task {
            id: Uuid::new_v4(),
            name: "documents".to_string(),
            source: local(),
            destination: Endpoint::Local { path: "D:\\dst".to_string() },
            algorithm: SyncAlgorithm::ReplaceAll,
            show_progress_bar: false,
            schedule: Schedule::default(),
            last_run: None,
            last_ok: None,
            last_summary: None,
        };
        assert!(task.validate().is_ok(), "a correct task passes");

        let no_name = Task { name: "  ".to_string(), ..task.clone() };
        assert!(no_name.validate().is_err(), "an empty name");

        let same = Task { destination: local(), ..task.clone() };
        assert!(same.validate().is_err(), "source and destination are the same");

        let no_host = Task {
            destination: Endpoint::Ftp {
                host: " ".to_string(),
                port: 21,
                user: "u".to_string(),
                password: String::new(),
                path: String::new(),
            },
            ..task.clone()
        };
        assert!(no_host.validate().is_err(), "an FTP without a host makes no sense");

        let zero_port = Task {
            destination: Endpoint::Ftp {
                host: "ftp.example.com".to_string(),
                port: 0,
                user: "u".to_string(),
                password: String::new(),
                path: String::new(),
            },
            ..task.clone()
        };
        assert!(zero_port.validate().is_err(), "a zero port is not allowed");

        let no_share = Task {
            destination: Endpoint::Smb {
                host: "192.168.1.10".to_string(),
                share: String::new(),
                path: String::new(),
                user: String::new(),
                password: String::new(),
            },
            ..task
        };
        assert!(no_share.validate().is_err(), "an SMB without a share is not valid");
    }
}


