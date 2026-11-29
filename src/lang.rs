//! Translations of the interface and console strings.
//!
//! The language is chosen once per process ([init]): the environment variable →
//! `settings.json` → the language of the Windows interface. After that any module
//! can fetch a string through [t] — so the translation is available to the window,
//! to the synchronization worker threads and to the `bsctl` console without passing
//! a dictionary through arguments.
//!
//! The dictionary is built from the built-in tables ([RU], [EN]) plus an optional
//! external translation file `langs\<code>.json` in the data directory
//! (`storage::data_dir`). The file overrides the built-in strings, so a translation
//! can be edited without rebuilding the program. The lookup order for a key: the
//! file of the chosen language → the built-in table of the chosen language → the
//! Russian table → the key itself. The interface must not have empty spots: the
//! Russian table is the canon and must contain every key (see AGENTS.md).
//!
//! The window title and the artifact names are not translated: `WINDOW_TITLE` is
//! found through `FindWindowW` (`single_instance::raise_existing_window`).

use crate::storage;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

/// The interface language. In `settings.json` and in the translation file names it
/// is stored as a short code (`"ru"` / `"en"`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    /// Russian — the canon: every key exists exactly here.
    #[default]
    Ru,
    /// English.
    En,
}

impl Lang {
    pub const ALL: &'static [Lang] = &[Lang::Ru, Lang::En];

    /// The language code (`ru` / `en`).
    pub fn code(self) -> &'static str {
        match self {
            Lang::Ru => "ru",
            Lang::En => "en",
        }
    }

    /// The language name for the switcher: always in the language of that very
    /// translation (a language picker in Windows does the same), so the choice
    /// stays understandable whatever the current language is.
    pub fn label(self) -> &'static str {
        match self {
            Lang::Ru => "Русский",
            Lang::En => "English",
        }
    }

    /// Parse a code coming from the environment variable or `settings.json`.
    pub fn from_code(value: &str) -> Option<Lang> {
        let normalized = value.trim().to_lowercase();
        Lang::ALL.iter().copied().find(|lang| lang.code() == normalized)
    }
}

/// The environment variable that sets the language directly (it outweighs
/// `settings.json`). The console and its tests need it.
pub const ENV_LANG: &str = "BACKUP_SCHEDULER_LANG";

/// The language of the Windows interface: `ru` only for a Russian shell, `en`
/// otherwise.
pub fn system_lang() -> Lang {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
        // PRIMARYLANGID is the low 10 bits of the language identifier; 0x19 is
        // Russian.
        const RUSSIAN: u16 = 0x19;
        let primary = unsafe { GetUserDefaultUILanguage() } & 0x3FF;
        if primary == RUSSIAN {
            Lang::Ru
        } else {
            Lang::En
        }
    }
    #[cfg(not(windows))]
    {
        Lang::En
    }
}

/// The language from the environment variable (`None` if it is unset or not
/// recognized).
fn env_lang() -> Option<Lang> {
    std::env::var(ENV_LANG).ok().and_then(|value| Lang::from_code(&value))
}

/// The catalog of the chosen language: the built-in table plus the overrides from
/// the file.
struct Catalog {
    lang: Lang,
    overrides: BTreeMap<String, String>,
}

impl Catalog {
    fn build(lang: Lang) -> Self {
        Self { lang, overrides: read_overrides(lang) }
    }

    fn get(&self, key: &str) -> String {
        if let Some(value) = self.overrides.get(key) {
            return value.clone();
        }
        if let Some(value) = lookup(table_for(self.lang), key) {
            return value.to_string();
        }
        // The key is missing in the chosen language — show the Russian string: the
        // interface must not have empty spots or technical holes.
        if self.lang != Lang::Ru {
            if let Some(value) = lookup(RU, key) {
                return value.to_string();
            }
        }
        key.to_string()
    }
}

static CATALOG: OnceLock<RwLock<Catalog>> = OnceLock::new();

fn catalog() -> &'static RwLock<Catalog> {
    CATALOG.get_or_init(|| RwLock::new(Catalog::build(Lang::Ru)))
}

/// Choose the language of the process: re-read the built-in table and the
/// translation file. Returns the previous language.
pub fn set(lang: Lang) -> Lang {
    let lock = catalog();
    let mut current = lock.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = current.lang;
    *current = Catalog::build(lang);
    previous
}

/// The current language of the process.
pub fn current() -> Lang {
    catalog().read().unwrap_or_else(|poisoned| poisoned.into_inner()).lang
}

/// Choose the language at the start of the process: the environment variable →
/// `settings.json` → the language of the Windows interface. Returns the language
/// that was set.
pub fn init() -> Lang {
    let lang = env_lang()
        .or_else(|| storage::load_settings().lang)
        .unwrap_or_else(system_lang);
    set(lang);
    lang
}

/// Translate a string by key.
pub fn t(key: &str) -> String {
    let lock = catalog();
    let catalog = lock.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    catalog.get(key)
}

/// Translation with substituting `{name}` from `args` (the order of pairs does not
/// matter).
pub fn tf(key: &str, args: &[(&str, &str)]) -> String {
    let mut text = t(key);
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}


/// The weekday labels: index 0 is Monday ... 6 is Sunday.
pub fn weekdays() -> [String; 7] {
    std::array::from_fn(|index| t(&format!("weekday.{index}")))
}

fn table_for(lang: Lang) -> &'static [(&'static str, &'static str)] {
    match lang {
        Lang::Ru => RU,
        Lang::En => EN,
    }
}

fn lookup(table: &'static [(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(name, _)| *name == key).map(|(_, value)| *value)
}

/// The path of the translation file of the chosen language (`langs\<code>.json` in
/// the data directory). The file is optional: the built-in tables work without it.
pub fn overrides_path(lang: Lang) -> PathBuf {
    storage::data_dir().join("langs").join(format!("{}.json", lang.code()))
}

/// Read the overrides from the translation file. A damaged file is not fatal: the
/// built-in strings stay — a typo in a user translation must not deprive the
/// program of its interface.
fn read_overrides(lang: Lang) -> BTreeMap<String, String> {
    let path = overrides_path(lang);
    let Ok(text) = std::fs::read_to_string(&path) else { return BTreeMap::new() };
    match serde_json::from_str::<BTreeMap<String, String>>(&text) {
        Ok(map) => map,
        Err(e) => {
            eprintln!("Skipping the translation file {}: {e}", path.display());
            BTreeMap::new()
        }
    }
}

/// Russian strings — the canon: every key must be present here.
pub const RU: &[(&str, &str)] = &[
    ("algo.clean_then_copy", "1. Удалить все старые файлы в назначении и скопировать источник"),
    ("algo.replace_all", "2. Заменить все старые файлы в назначении (перезапись)"),
    ("algo.keep_versions", "3. Добавить новые, сохранив старые версии (при различии размеров)"),
    ("algo.short.clean_then_copy", "1. Очистить и скопировать"),
    ("algo.short.replace_all", "2. Перезаписать"),
    ("algo.short.keep_versions", "3. Дополнить с версиями"),
    ("policy.missed.skip", "Пропустить"),
    ("policy.missed.run_once", "Догнать один раз при запуске приложения"),
    ("policy.busy.postpone", "Подождать и перенести на минуту"),
    ("policy.busy.skip", "Пропустить этот запуск"),
    ("sched.kind.daily", "Ежедневно в"),
    ("sched.kind.interval", "Каждые N минут"),
    ("sched.kind.weekly", "По дням недели в"),
    ("sched.short.interval", "каждые {n} мин"),
    ("sched.short.daily", "ежедневно в {time}"),
    ("sched.short.weekly", "{days} в {time}"),
    ("sched.err.time", "Расписание: время «{time}» должно быть в формате ЧЧ:ММ (например 03:30)"),
    ("sched.err.interval_zero", "Расписание: интервал должен быть не меньше 1 минуты"),
    ("sched.err.interval_year", "Расписание: интервал не должен превышать год"),
    ("sched.err.weekdays", "Расписание: выберите хотя бы один день недели"),
    ("sched.err.retries", "Расписание: число повторов не должно превышать {max}"),
    ("sched.err.retry_pause", "Расписание: пауза перед повтором должна быть от 1 минуты до суток"),
    ("endpoint.local", "Локально: {path}"),
    ("endpoint.ftp", "FTP: ftp://{host}:{port}/{path}"),
    ("endpoint.smb", "SMB: \\\\{host}\\{share}\\{path}"),
    ("endpoint.smb_root", "SMB: \\\\{host}\\{share}"),
    ("err.local_path", "Укажите путь локальной директории"),
    ("err.ftp_host", "FTP: укажите хост"),
    ("err.ftp_port", "FTP: порт должен быть от 1 до 65535"),
    ("err.smb_host", "SMB: укажите хост или IP-адрес"),
    ("err.smb_share", "SMB: укажите имя шары"),
    ("err.task_name", "Укажите название задания"),
    ("err.same_endpoints", "Источник и назначение совпадают"),
    ("draft.kind.local", "Локальная директория"),
    ("draft.kind.ftp", "FTP-сервер"),
    ("draft.kind.smb", "Samba-сервер (SMB)"),
    ("draft.browse", "Обзор..."),
    ("draft.show_password", "Показать пароль"),
    ("draft.hide_password", "Скрыть пароль"),
    ("draft.host_ftp", "Хост:"),
    ("draft.host_smb", "Хост / IP:"),
    ("draft.host_note_ftp", "адрес сервера, без `ftp://`"),
    ("draft.host_note_smb", "адрес или имя компьютера в сети"),
    ("draft.port", "Порт:"),
    ("draft.share", "Имя шары:"),
    ("draft.user", "Пользователь:"),
    ("draft.user_note_ftp", "пусто — вход анонимный"),
    ("draft.user_note_smb", "пусто — текущая учётная запись Windows"),
    ("draft.password", "Пароль:"),
    ("draft.password_note_smb", "нужен, если шара требует авторизации"),
    ("draft.path_ftp", "Путь на сервере:"),
    ("draft.path_smb", "Путь в шаре:"),
    ("draft.path_note_ftp", "пусто — корень домашнего каталога пользователя"),
    ("draft.path_note_smb", "пусто — корень шары"),
    ("draft.unknown_kind", "Неизвестный тип точки"),
    ("draft.ftp_port", "FTP: порт «{port}» — должно быть целое число от 1 до 65535"),
    ("draft.name", "Название задания:"),
    ("draft.name_hint", "Например: Документы → FTP"),
    ("draft.source", "Источник"),
    ("draft.destination", "Назначение"),
    ("draft.algorithm", "Алгоритм синхронизации"),
    ("draft.extra", "Дополнительно"),
    ("draft.progress_bar", "Показывать прогресс-бар"),
    (
        "draft.progress_warning",
        "Внимание: прогресс-бар обновляется на каждом файле и может замедлять процесс резервного копирования больших директорий.",
    ),
    ("draft.save", "Сохранить"),
    ("draft.cancel", "Отмена"),
    ("draft.schedule", "Расписание автозапуска"),
    ("draft.schedule_enabled", "Выполнять автоматически"),
    ("draft.schedule_off", "Задание будет запускаться только кнопкой «▶ Запустить»."),
    ("draft.schedule_time", "Время (ЧЧ:ММ):"),
    ("draft.schedule_interval", "Интервал, минут:"),
    ("draft.schedule_days", "Дни недели:"),
    (
        "draft.schedule_note",
        "Автозапуск работает, пока приложение открыто (в том числе свёрнутым в трей). После закрытия окна по крестику задания продолжают выполняться по расписанию.",
    ),
    (
        "draft.schedule_missed",
        "Если момент запуска прошёл (компьютер спал, приложение закрыто):",
    ),
    ("draft.schedule_busy", "Если задание ещё выполняется в этот момент:"),
    ("draft.schedule_retries", "Повторы после ошибки:"),
    ("draft.schedule_pause", ", пауза, минут:"),
    (
        "draft.schedule_retries_note",
        "0 повторов — после ошибки запуск только по расписанию или кнопкой. Остановленное кнопкой «⏹ Остановить» задание не повторяется.",
    ),
    ("weekday.0", "Пн"),
    ("weekday.1", "Вт"),
    ("weekday.2", "Ср"),
    ("weekday.3", "Чт"),
    ("weekday.4", "Пт"),
    ("weekday.5", "Сб"),
    ("weekday.6", "Вс"),
    ("header.add_task", "➕ Добавить задание"),
    ("header.about", "ℹ О программе"),
    ("header.save_error", "Не удалось сохранить: {error}"),
    ("header.autostart", "Автозагрузка"),
    ("header.autostart_hint", "Запускать приложение при входе в Windows (текущий пользователь)"),
    ("autostart.err.no_path", "Не удалось определить путь к приложению"),
    ("autostart.err.windows_only", "Автозагрузка поддерживается только в Windows"),
    ("autostart.err.reg_failed", "reg.exe завершился с ошибкой"),
    ("err.lock_busy", "{file}: доступ не получен — похоже, файл как раз обновляет другой процесс. Повторите через секунду."),
    ("storage.parse_error", "Не удалось разобрать {path}: {e}"),
    ("single.already_running", "Backup Scheduler уже запущен: работает только один экземпляр.\n\nЕсли окно не видно, найдите значок приложения в системном трее (область уведомлений) и выберите «Открыть»."),
    ("header.language_hint", "Язык интерфейса"),
    ("header.tagline", "Резервное копирование директорий: локально / FTP / Samba"),
    ("tab.tasks", "📋 Задания"),
    ("tasks.empty", "Заданий пока нет.\nНажмите «➕ Добавить задание», чтобы создать первое."),
    ("table.name", "Название"),
    ("table.source", "Источник"),
    ("table.destination", "Назначение"),
    ("table.algorithm", "Алгоритм"),
    ("table.status", "Статус"),
    ("table.last_run", "Последний запуск"),
    ("table.actions", "Действия"),
    ("status.stopping", "⏳ Останавливается..."),
    ("status.stopping_short", "Останавливается..."),
    ("status.running", "⏳ Выполняется"),
    ("status.stopped", "⏹ Остановлено"),
    ("status.done", "✔ Готово"),
    ("status.ready", "Готово"),
    ("status.error", "✖ Ошибка"),
    ("status.error_prefix", "Ошибка: {error}"),
    ("status.never", "— не запускалось"),
    ("progress.files", "{done} / {total} файлов"),
    ("schedule.next", " · след.: {when}"),
    ("next.now", "сейчас"),
    ("action.stop", "⏹ Остановить"),
    ("action.stop_hint", "Прервать выполнение: начатый файл будет дописан, остальные копироваться не будут"),
    ("action.run", "▶ Запустить"),
    ("action.edit_hint", "Редактировать"),
    ("action.delete_yes", "Удалить? Да"),
    ("action.delete_no", "Нет"),
    ("action.delete_hint", "Удалить задание"),
    ("run.manual", "Запущено..."),
    ("run.stopped", "остановлено"),
    ("run.stopped_with", "остановлено{handled}"),
    ("run.handled", " (обработано {done} из {total})"),
    ("run.no_outcome", "прогон завершился без итога"),
    ("run.state_write_error", "не удалось записать состояние прогона: {error}"),
    ("run.retry_scheduled", "повтор {attempt} из {max} через {minutes} мин"),
    ("log.started", "▶ {note}: «{name}»"),
    ("log.run_started", "▶ Запуск задания «{name}»"),
    ("log.busy", "✖ «{name}» уже выполняется (источник {source}, с {started}) — второй прогон не запущен"),
    ("log.done_ok", "завершено успешно — {summary}"),
    ("log.stopped_by_user", "остановлено пользователем{handled}"),
    ("log.error", "ОШИБКА: {error}"),
    ("log.stop_requested", "⏹ Запрошена остановка задания «{name}»"),
    ("log.tasks_reloaded", "Задания перечитаны из файла: {count} (изменения извне)"),
    ("log.hidden_to_tray", "Окно свёрнуто в трей. Выход — меню значка → «Выйти».{suffix}"),
    ("log.hidden_running", " Выполняющихся заданий: {count} — они продолжат работу."),
    ("log.autostart_on", "Автозагрузка при входе в Windows включена"),
    ("log.autostart_off", "Автозагрузка при входе в Windows выключена"),
    ("log.records", "Лог копирования — {count} записей"),
    ("log.clear", "🧹 Очистить"),
    ("about.title", "О программе"),
    ("about.version", "версия {version}"),
    ("about.tagline", "Резервное копирование директорий: локально / FTP / Samba."),
    ("about.by_hand", "Задания выполняются вручную кнопкой или по расписанию."),
    ("about.author", "Автор: {author}"),
    ("about.ai", "Соавтор: AI-ассистент на модели Qwen 3.8 Flash Next"),
    ("about.license", "Лицензия: {license}"),
    (
        "about.disclaimer",
        "Приложение распространяется бесплатно и предоставляется «как есть», без каких-либо \
         гарантий. Автор не несёт ответственности за утрату, порчу или недоступность данных: \
         алгоритм «Очистить и скопировать» удаляет содержимое назначения, а расписание \
         запускает задания без вашего участия — проверяйте настройки задания.",
    ),
    ("about.eula", "Пользовательское соглашение: {path}"),
    ("about.tasks_file", "Файл заданий: {path}"),
    ("about.copy_email", "Скопировать e-mail автора"),
    ("draft.title_new", "Новое задание"),
    ("draft.title_edit", "Редактирование задания"),
    ("tray.open", "Открыть Backup Scheduler"),
    ("tray.quit", "Выйти"),
    ("tray.tooltip", "Backup Scheduler — резервное копирование"),
    ("sched.note_catchup", "Догон пропущенного запуска"),
    ("sched.note_auto", "Автозапуск по расписанию"),
    ("sched.note_retry", "Повтор {attempt} после ошибки"),
    ("sync.start", "Начало синхронизации: {algo}"),
    ("sync.files_found", "В источнике найдено файлов: {count}"),
    ("sync.cleaning", "Очистка точки назначения..."),
    ("sync.deleted", "Удалено файлов: {count}"),
    ("sync.version_saved", "Старая версия сохранена: {rel} → {saved}"),
    ("sync.copying", "Копирование: {file}"),
    ("sync.summary", "скопировано: {copied}, пропущено: {skipped}, удалено: {deleted}, версий сохранено: {versioned}, байт: {bytes}"),
    ("sync.err.source_unavailable", "Источник недоступен: {error}"),
    ("sync.err.ftp_cwd", "FTP: не удалось войти в «{path}»: {error}"),
    ("sync.err.ftp_session", "FTP-сессия не открыта"),
    ("sync.err.ftp_login", "FTP вход {user}@{host}: {error}"),
    ("sync.err.ftp_cwd_back", "FTP CD назад: {error}"),
    ("sync.err.read", "Чтение {file}: {error}"),
    ("sync.err.read_stream", "Чтение потока {file}: {error}"),
    ("sync.err.mkdir", "Создание директории: {error}"),
    ("sync.err.write", "Запись {file}: {error}"),
    ("sync.err.rename", "Переименование {file}: {error}"),
    ("run.progress", "{done} из {total} файлов, скопировано {copied}"),
    ("run.progress_copied", "скопировано {copied} файлов"),
    ("run.interrupted", "прогон прервался без итога"),
    ("run.state_corrupted", "runs.json: общее состояние прогонов повреждено"),
];

/// English strings. A missing key falls back to Russian, but the goal is covering
/// every key of the Russian table (checked by the `en_table_covers_all_ru_keys` test).
pub const EN: &[(&str, &str)] = &[
    ("algo.clean_then_copy", "1. Delete all existing files at the destination, then copy the source"),
    ("algo.replace_all", "2. Replace existing files at the destination (overwrite)"),
    ("algo.keep_versions", "3. Add new files, keeping old versions (when sizes differ)"),
    ("algo.short.clean_then_copy", "1. Clean and copy"),
    ("algo.short.replace_all", "2. Overwrite"),
    ("algo.short.keep_versions", "3. Append with versions"),
    ("policy.missed.skip", "Skip"),
    ("policy.missed.run_once", "Catch up once when the app starts"),
    ("policy.busy.postpone", "Wait and retry in a minute"),
    ("policy.busy.skip", "Skip this run"),
    ("sched.kind.daily", "Daily at"),
    ("sched.kind.interval", "Every N minutes"),
    ("sched.kind.weekly", "On selected weekdays at"),
    ("sched.short.interval", "every {n} min"),
    ("sched.short.daily", "daily at {time}"),
    ("sched.short.weekly", "{days} at {time}"),
    ("sched.err.time", "Schedule: time “{time}” must be in HH:MM format (e.g. 03:30)"),
    ("sched.err.interval_zero", "Schedule: the interval must be at least 1 minute"),
    ("sched.err.interval_year", "Schedule: the interval must not exceed one year"),
    ("sched.err.weekdays", "Schedule: select at least one weekday"),
    ("sched.err.retries", "Schedule: the number of retries must not exceed {max}"),
    ("sched.err.retry_pause", "Schedule: the pause before a retry must be from 1 minute to 1 day"),
    ("endpoint.local", "Local: {path}"),
    ("endpoint.ftp", "FTP: ftp://{host}:{port}/{path}"),
    ("endpoint.smb", "SMB: \\\\{host}\\{share}\\{path}"),
    ("endpoint.smb_root", "SMB: \\\\{host}\\{share}"),
    ("err.local_path", "Specify the local directory path"),
    ("err.ftp_host", "FTP: specify the host"),
    ("err.ftp_port", "FTP: the port must be between 1 and 65535"),
    ("err.smb_host", "SMB: specify the host or IP address"),
    ("err.smb_share", "SMB: specify the share name"),
    ("err.task_name", "Specify the task name"),
    ("err.same_endpoints", "Source and destination are the same"),
    ("draft.kind.local", "Local folder"),
    ("draft.kind.ftp", "FTP server"),
    ("draft.kind.smb", "Samba server (SMB)"),
    ("draft.browse", "Browse..."),
    ("draft.show_password", "Show password"),
    ("draft.hide_password", "Hide password"),
    ("draft.host_ftp", "Host:"),
    ("draft.host_smb", "Host / IP:"),
    ("draft.host_note_ftp", "the server address, without `ftp://`"),
    ("draft.host_note_smb", "the address or the network name of the computer"),
    ("draft.port", "Port:"),
    ("draft.share", "Share name:"),
    ("draft.user", "User:"),
    ("draft.user_note_ftp", "empty — anonymous sign-in"),
    ("draft.user_note_smb", "empty — the current Windows account"),
    ("draft.password", "Password:"),
    ("draft.password_note_smb", "needed if the share requires authentication"),
    ("draft.path_ftp", "Path on the server:"),
    ("draft.path_smb", "Path inside the share:"),
    ("draft.path_note_ftp", "empty — the root of the user's home folder"),
    ("draft.path_note_smb", "empty — the root of the share"),
    ("draft.unknown_kind", "Unknown endpoint kind"),
    ("draft.ftp_port", "FTP: port “{port}” must be a whole number from 1 to 65535"),
    ("draft.name", "Task name:"),
    ("draft.name_hint", "For example: Documents → FTP"),
    ("draft.source", "Source"),
    ("draft.destination", "Destination"),
    ("draft.algorithm", "Synchronization algorithm"),
    ("draft.extra", "Additional"),
    ("draft.progress_bar", "Show a progress bar"),
    (
        "draft.progress_warning",
        "Warning: the progress bar updates on every file and can slow down backing up large folders.",
    ),
    ("draft.save", "Save"),
    ("draft.cancel", "Cancel"),
    ("draft.schedule", "Automatic runs"),
    ("draft.schedule_enabled", "Run automatically"),
    ("draft.schedule_off", "The task will only start with the “▶ Run” button."),
    ("draft.schedule_time", "Time (HH:MM):"),
    ("draft.schedule_interval", "Interval, minutes:"),
    ("draft.schedule_days", "Weekdays:"),
    (
        "draft.schedule_note",
        "Automatic runs work while the application is open (including minimized to the tray). Tasks keep running on schedule after the window is closed with the cross.",
    ),
    (
        "draft.schedule_missed",
        "If the scheduled moment has passed (the computer was asleep, the app was closed):",
    ),
    ("draft.schedule_busy", "If the task is still running at that moment:"),
    ("draft.schedule_retries", "Retries after an error:"),
    ("draft.schedule_pause", ", pause, minutes:"),
    (
        "draft.schedule_retries_note",
        "0 retries — after an error the task runs only on schedule or by the button. A task stopped with “⏹ Stop” is not retried.",
    ),
    ("weekday.0", "Mon"),
    ("weekday.1", "Tue"),
    ("weekday.2", "Wed"),
    ("weekday.3", "Thu"),
    ("weekday.4", "Fri"),
    ("weekday.5", "Sat"),
    ("weekday.6", "Sun"),
    ("header.add_task", "➕ Add task"),
    ("header.about", "ℹ About"),
    ("header.save_error", "Could not save: {error}"),
    ("header.autostart", "Start with Windows"),
    ("header.autostart_hint", "Launch the app when I sign in to Windows (current user)"),
    ("autostart.err.no_path", "Cannot determine the path to the application"),
    ("autostart.err.windows_only", "Starting with Windows is supported on Windows only"),
    ("autostart.err.reg_failed", "reg.exe finished with an error"),
    ("err.lock_busy", "{file}: cannot be accessed — another process seems to be updating it right now. Try again in a second."),
    ("storage.parse_error", "Cannot parse {path}: {e}"),
    ("single.already_running", "Backup Scheduler is already running: only one instance works at a time.\n\nIf you cannot see the window, find the application icon in the system tray (notification area) and choose “Open”."),
    ("header.language_hint", "Interface language"),
    ("header.tagline", "Directory backup: local / FTP / Samba"),
    ("tab.tasks", "📋 Tasks"),
    ("tasks.empty", "No tasks yet.\nPress «➕ Add task» to create the first one."),
    ("table.name", "Name"),
    ("table.source", "Source"),
    ("table.destination", "Destination"),
    ("table.algorithm", "Algorithm"),
    ("table.status", "Status"),
    ("table.last_run", "Last run"),
    ("table.actions", "Actions"),
    ("status.stopping", "⏳ Stopping..."),
    ("status.stopping_short", "Stopping..."),
    ("status.running", "⏳ Running"),
    ("status.stopped", "⏹ Stopped"),
    ("status.done", "✔ Done"),
    ("status.ready", "Done"),
    ("status.error", "✖ Error"),
    ("status.error_prefix", "Error: {error}"),
    ("status.never", "— never run"),
    ("progress.files", "{done} / {total} files"),
    ("schedule.next", " · next: {when}"),
    ("next.now", "now"),
    ("action.stop", "⏹ Stop"),
    ("action.stop_hint", "Interrupt the run: the current file is finished, the rest is not copied"),
    ("action.run", "▶ Run"),
    ("action.edit_hint", "Edit"),
    ("action.delete_yes", "Delete? Yes"),
    ("action.delete_no", "No"),
    ("action.delete_hint", "Delete task"),
    ("run.manual", "Started..."),
    ("run.stopped", "stopped"),
    ("run.stopped_with", "stopped{handled}"),
    ("run.handled", " ({done} of {total} processed)"),
    ("run.no_outcome", "the run finished without an outcome"),
    ("run.state_write_error", "could not save the run state: {error}"),
    ("run.retry_scheduled", "retry {attempt} of {max} in {minutes} min"),
    ("log.started", "▶ {note}: «{name}»"),
    ("log.run_started", "▶ Starting task «{name}»"),
    ("log.busy", "✖ «{name}» is already running (started by {source} at {started}) — the second run was refused"),
    ("log.done_ok", "completed successfully — {summary}"),
    ("log.stopped_by_user", "stopped by user{handled}"),
    ("log.error", "ERROR: {error}"),
    ("log.stop_requested", "⏹ Stop requested for task «{name}»"),
    ("log.tasks_reloaded", "Tasks reloaded from file: {count} (changed outside)"),
    ("log.hidden_to_tray", "The window is hidden to the tray. To exit: tray menu → «Quit».{suffix}"),
    ("log.hidden_running", " Running tasks: {count} — they will keep working."),
    ("log.autostart_on", "Starting with Windows is enabled"),
    ("log.autostart_off", "Starting with Windows is disabled"),
    ("log.records", "Copy log — {count} entries"),
    ("log.clear", "🧹 Clear"),
    ("about.title", "About"),
    ("about.version", "version {version}"),
    ("about.tagline", "Directory backup: local / FTP / Samba."),
    ("about.by_hand", "Tasks run manually by a button or on a schedule."),
    ("about.author", "Author: {author}"),
    ("about.ai", "Co-author: an AI assistant based on Qwen 3.8 Flash Next"),
    ("about.license", "License: {license}"),
    (
        "about.disclaimer",
        "The app is distributed free of charge and provided “as is”, without any warranties. \
         The author is not liable for loss, corruption or unavailability of data: the “Clean and \
         copy” algorithm deletes the destination contents, and the schedule runs tasks without \
         your involvement — check the task settings.",
    ),
    ("about.eula", "End-user licence agreement: {path}"),
    ("about.tasks_file", "Tasks file: {path}"),
    ("about.copy_email", "Copy the author's e-mail"),
    ("draft.title_new", "New task"),
    ("draft.title_edit", "Edit task"),
    ("tray.open", "Open Backup Scheduler"),
    ("tray.quit", "Quit"),
    ("tray.tooltip", "Backup Scheduler — directory backup"),
    ("sched.note_catchup", "Catching up a missed run"),
    ("sched.note_auto", "Scheduled run"),
    ("sched.note_retry", "Retry {attempt} after an error"),
    ("sync.start", "Starting sync: {algo}"),
    ("sync.files_found", "Files found in the source: {count}"),
    ("sync.cleaning", "Cleaning the destination..."),
    ("sync.deleted", "Files deleted: {count}"),
    ("sync.version_saved", "Old version kept: {rel} → {saved}"),
    ("sync.copying", "Copying: {file}"),
    ("sync.summary", "copied: {copied}, skipped: {skipped}, deleted: {deleted}, versions kept: {versioned}, bytes: {bytes}"),
    ("sync.err.source_unavailable", "Source unavailable: {error}"),
    ("sync.err.ftp_cwd", "FTP: could not enter “{path}”: {error}"),
    ("sync.err.ftp_session", "FTP session is not open"),
    ("sync.err.ftp_login", "FTP login {user}@{host}: {error}"),
    ("sync.err.ftp_cwd_back", "FTP CD back: {error}"),
    ("sync.err.read", "Reading {file}: {error}"),
    ("sync.err.read_stream", "Reading stream {file}: {error}"),
    ("sync.err.mkdir", "Creating directory: {error}"),
    ("sync.err.write", "Writing {file}: {error}"),
    ("sync.err.rename", "Renaming {file}: {error}"),
    ("run.progress", "{done} of {total} files, {copied} copied"),
    ("run.progress_copied", "{copied} files copied"),
    ("run.interrupted", "the run was interrupted without a result"),
    ("run.state_corrupted", "runs.json: the shared run state is corrupted"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The catalog is shared by the whole process, so the test returns the language
    /// to what it was.
    struct Restore(Lang);

    impl Drop for Restore {
        fn drop(&mut self) {
            set(self.0);
            std::env::remove_var(ENV_LANG);
        }
    }

    #[test]
    fn codes_roundtrip() {
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(*lang));
        }
        assert_eq!(Lang::from_code(" de "), None);
        assert_eq!(Lang::default(), Lang::Ru, "the canon is Russian");
    }

    #[test]
    fn en_table_covers_all_ru_keys() {
        // The Russian table is the canon: every one of its keys must have a
        // translation, otherwise choosing English would put Russian inserts into the
        // interface.
        for (key, _) in RU {
            assert!(
                lookup(EN, key).is_some(),
                "EN has no translation for the key {key}"
            );
        }
        for (key, _) in EN {
            assert!(lookup(RU, key).is_some(), "RU has no key {key}");
        }
    }

    #[test]
    fn no_duplicate_keys_in_tables() {
        for table in [RU, EN] {
            let mut seen = std::collections::BTreeSet::new();
            for (key, _) in table {
                assert!(seen.insert(*key), "duplicate key {key}");
            }
        }
    }

    #[test]
    fn set_switches_language() {
        let _restore = Restore(current());
        set(Lang::Ru);
        assert_eq!(t("algo.short.replace_all"), "2. Перезаписать");
        assert_eq!(weekdays()[0], "Пн");
        set(Lang::En);
        assert_eq!(t("algo.short.replace_all"), "2. Overwrite");
        assert_eq!(weekdays()[0], "Mon");
        assert_eq!(current(), Lang::En);
    }

    #[test]
    fn substitution_and_unknown_key() {
        let _restore = Restore(current());
        set(Lang::Ru);
        assert_eq!(tf("sched.short.interval", &[("n", "45")]), "каждые 45 мин");
        assert_eq!(
            tf("sched.short.weekly", &[("days", "Пн, Ср"), ("time", "07:15")]),
            "Пн, Ср в 07:15"
        );
        assert_eq!(t("test.no_such_key"), "test.no_such_key", "an unknown key is shown as is");
    }

    #[test]
    fn file_overrides_builtin_strings() {
        let _restore = Restore(current());
        let data = crate::storage::tests::temp_data("langs");
        let dir = data.path().join("langs");
        std::fs::create_dir_all(&dir).expect("create the translations directory");
        std::fs::write(
            dir.join("en.json"),
            serde_json::json!({ "algo.short.replace_all": "2. Replaced!" }).to_string(),
        )
        .expect("write the translation file");
        // A damaged file of the second language must be ignored.
        std::fs::write(dir.join("ru.json"), "{ not json").expect("write a broken file");
        set(Lang::En);
        assert_eq!(t("algo.short.replace_all"), "2. Replaced!");
        assert_eq!(t("algo.short.keep_versions"), "3. Append with versions");
        set(Lang::Ru);
        assert_eq!(t("algo.short.replace_all"), "2. Перезаписать", "a broken file does not spoil the dictionary");
        let _ = std::fs::remove_dir_all(data.path());
    }

    #[test]
    fn init_prefers_env_then_settings() {
        let _restore = Restore(current());
        let data = crate::storage::tests::temp_data("lang_init");
        std::env::set_var(ENV_LANG, "en");
        assert_eq!(init(), Lang::En, "the environment variable outweighs the settings");
        std::env::remove_var(ENV_LANG);
        storage::save_settings(&storage::Settings { lang: Some(Lang::En) }).expect("save");
        assert_eq!(init(), Lang::En, "the language is taken from settings.json");
        storage::save_settings(&storage::Settings::default()).expect("reset the setting");
        assert_eq!(init(), system_lang(), "without a setting — the Windows language");
        let _ = std::fs::remove_dir_all(data.path());
    }
}
