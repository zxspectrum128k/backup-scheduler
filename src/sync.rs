//! Движок синхронизации.
//!
//! Поддерживаются три типа точек: локальная директория, FTP-сервер и
//! Samba/SMB-сервер (через UNC-путь `\\host\share`; при заданных учётных
//! данных подключение монтируется командой `net use`).
//!
//! Относительные пути внутри дерева всегда используют разделитель `/`.

use crate::models::{Endpoint, SyncAlgorithm, Task};
use chrono::Local;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use suppaftp::FtpStream;

/// События выполнения задания, отправляемые в UI.
#[derive(Clone, Debug)]
pub enum Progress {
    /// Очередная строка журнала: что сейчас делает движок.
    Info(String),
    /// Промежуточный прогресс: обработано `done` файлов из `total`,
    /// всего скопировано `copied`. Отправляется только когда у задания
    /// включён `Task::show_progress_bar`.
    Step {
        done: usize,
        total: usize,
        copied: usize,
    },
    Done(Result<SyncStats, String>),
}

/// Текст ошибки, когда выполнение прервано кнопкой «⏹ Остановить».
/// По нему UI отличает остановку пользователем от настоящей ошибки.
pub const STOP_MESSAGE: &str = "Задание остановлено пользователем";

/// Итоговая статистика выполнения.
#[derive(Clone, Debug, Default)]
pub struct SyncStats {
    pub files_copied: usize,
    pub files_skipped: usize,
    pub files_deleted: usize,
    pub files_versioned: usize,
    pub bytes_copied: u64,
}

/// Обёртка над колбэком отчётов: знает всего файлов источника и считает
/// прогресс. Шаги прогресса (`Progress::Step`) рассылаются только при
/// включённом прогресс-баре — лишняя переписка с UI и перерисовки окна
/// заметно замедляют прогон на больших деревьях.
struct Reporter<'a> {
    report: &'a mut dyn FnMut(Progress),
    total: usize,
    done: usize,
    show_progress: bool,
}

impl Reporter<'_> {
    /// Отправить строку журнала.
    fn info(&mut self, msg: impl Into<String>) {
        (self.report)(Progress::Info(msg.into()));
    }

    /// Отметить завершение обработки одного файла (копия, пропуск или
    /// версия) и при необходимости отправить шаг прогресса.
    fn step(&mut self, stats: &SyncStats) {
        self.done += 1;
        if self.show_progress {
            (self.report)(Progress::Step {
                done: self.done,
                total: self.total,
                copied: stats.files_copied,
            });
        }
    }
}

/// Выполнить задание: прогресс передаётся через колбэк `report`, досрочная
/// остановка — по флагу `cancel` (проверяется между файлами и между
/// директориями, поэтому начатый файл будет дописан целиком).
/// Всегда завершается событием `Progress::Done`.
pub fn run_sync(task: &Task, cancel: &AtomicBool, mut report: impl FnMut(Progress) + Send) {
    let result = do_sync(task, cancel, &mut report);
    report(Progress::Done(result));
}

/// Проверить запрос на остановку: `Err(STOP_MESSAGE)`, если флаг выставлен.
fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err(STOP_MESSAGE.to_string())
    } else {
        Ok(())
    }
}

fn do_sync(
    task: &Task,
    cancel: &AtomicBool,
    report: &mut impl FnMut(Progress),
) -> Result<SyncStats, String> {
    let mut stats = SyncStats::default();
    check_cancel(cancel)?;
    report(Progress::Info(format!(
        "Начало синхронизации: {}",
        task.algorithm.label()
    )));

    // SMB: при заданных учётных данных авторизуемся через `net use`.
    for ep in [&task.source, &task.destination] {
        if let Endpoint::Smb { host, share, user, password, .. } = ep {
            smb_ensure_connection(host, share, user, password)?;
        }
    }

    // FTP-сессии открываем один раз на время всего прогона.
    let mut src_ftp: Option<FtpStream> = match &task.source {
        Endpoint::Ftp { host, port, user, password, path } => {
            let mut f = ftp_open(host, *port, user, password)?;
            let p = path.trim_matches('/');
            if !p.is_empty() {
                f.cwd(p).map_err(|e| format!("FTP: не удалось войти в «{path}»: {e}"))?;
            }
            Some(f)
        }
        _ => None,
    };
    let mut dst_ftp: Option<FtpStream> = match &task.destination {
        Endpoint::Ftp { host, port, user, password, path } => {
            let mut f = ftp_open(host, *port, user, password)?;
            let p = path.trim_matches('/');
            if !p.is_empty() {
                ftp_ensure_dir(&mut f, p)?;
                f.cwd(p).map_err(|e| format!("FTP: не удалось войти в «{path}»: {e}"))?;
            }
            Some(f)
        }
        _ => None,
    };

    let src_files = list_files(&task.source, src_ftp.as_mut(), cancel)
        .map_err(|e| format!("Источник недоступен: {e}"))?;
    // Назначение может ещё не существовать — считаем его пустым.
    let mut dst_files = list_files(&task.destination, dst_ftp.as_mut(), cancel)
        .unwrap_or_default();
    check_cancel(cancel)?;

    // Счётчик прогресса + рассылка событий в UI.
    let mut rep = Reporter {
        report,
        total: src_files.len(),
        done: 0,
        show_progress: task.show_progress_bar,
    };
    rep.info(format!("В источнике найдено файлов: {}", src_files.len()));

    match task.algorithm {
        SyncAlgorithm::CleanThenCopy => {
            rep.info("Очистка точки назначения...".to_string());
            stats.files_deleted = delete_all(&task.destination, dst_ftp.as_mut(), cancel)?;
            rep.info(format!("Удалено файлов: {}", stats.files_deleted));
            dst_files.clear();
            copy_all(
                &task.source, src_ftp.as_mut(),
                &task.destination, dst_ftp.as_mut(),
                &src_files, &mut stats, &mut rep, cancel,
            )?;
        }
        SyncAlgorithm::ReplaceAll => {
            copy_all(
                &task.source, src_ftp.as_mut(),
                &task.destination, dst_ftp.as_mut(),
                &src_files, &mut stats, &mut rep, cancel,
            )?;
        }
        SyncAlgorithm::KeepVersions => {
            for (rel, &size) in &src_files {
                check_cancel(cancel)?;
                if let Some(&dsize) = dst_files.get(rel) {
                    if dsize == size {
                        stats.files_skipped += 1;
                        rep.step(&stats);
                        continue;
                    }
                    let saved = version_destination_file(&task.destination, dst_ftp.as_mut(), rel)?;
                    stats.files_versioned += 1;
                    rep.info(format!("Старая версия сохранена: {rel} → {saved}"));
                }
                copy_one(
                    &task.source, src_ftp.as_mut(),
                    &task.destination, dst_ftp.as_mut(),
                    rel, &mut stats, &mut rep, cancel,
                )?;
            }
        }
    }

    Ok(stats)
}

// ---------------------------------------------------------------------------
// Копирование
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn copy_all(
    src: &Endpoint, mut src_ftp: Option<&mut FtpStream>,
    dst: &Endpoint, mut dst_ftp: Option<&mut FtpStream>,
    files: &BTreeMap<String, u64>,
    stats: &mut SyncStats,
    rep: &mut Reporter<'_>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    for rel in files.keys() {
        copy_one(src, src_ftp.as_deref_mut(), dst, dst_ftp.as_deref_mut(), rel, stats, rep, cancel)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn copy_one(
    src: &Endpoint, src_ftp: Option<&mut FtpStream>,
    dst: &Endpoint, dst_ftp: Option<&mut FtpStream>,
    rel: &str,
    stats: &mut SyncStats,
    rep: &mut Reporter<'_>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    check_cancel(cancel)?;
    rep.info(format!("Копирование: {rel}"));
    let data = read_file(src, src_ftp, rel)?;
    write_file(dst, dst_ftp, rel, &data)?;
    stats.files_copied += 1;
    stats.bytes_copied += data.len() as u64;
    rep.step(stats);
    Ok(())
}

// ---------------------------------------------------------------------------
// Чтение/запись/удаление файлов в произвольной точке
// ---------------------------------------------------------------------------

fn read_file(ep: &Endpoint, ftp: Option<&mut FtpStream>, rel: &str) -> Result<Vec<u8>, String> {
    match ep {
        Endpoint::Local { path } => fs::read(Path::new(path).join(rel))
            .map_err(|e| format!("Чтение {rel}: {e}")),
        Endpoint::Smb { host, share, .. } => fs::read(unc_root(host, share).join(rel))
            .map_err(|e| format!("Чтение {rel}: {e}")),
        Endpoint::Ftp { .. } => {
            let ftp = ftp.ok_or("FTP-сессия не открыта")?;
            let mut stream = ftp
                .retr_as_stream(rel)
                .map_err(|e| format!("RETR {rel}: {e}"))?;
            let mut buf = Vec::new();
            stream.read_to_end(&mut buf).map_err(|e| format!("Чтение потока {rel}: {e}"))?;
            drop(stream); // завершает передачу
            Ok(buf)
        }
    }
}

fn write_file(
    ep: &Endpoint,
    ftp: Option<&mut FtpStream>,
    rel: &str,
    data: &[u8],
) -> Result<(), String> {
    match ep {
        Endpoint::Local { path } => fs_store(Path::new(path), rel, data),
        Endpoint::Smb { host, share, .. } => fs_store(&unc_root(host, share), rel, data),
        Endpoint::Ftp { .. } => {
            let ftp = ftp.ok_or("FTP-сессия не открыта")?;
            if let Some(dir) = rel.rsplit_once('/').map(|(d, _)| d) {
                ftp_ensure_dir(ftp, dir)?;
            }
            let mut cursor = Cursor::new(data);
            ftp.put_file(rel, &mut cursor)
                .map_err(|e| format!("STOR {rel}: {e}"))?;
            Ok(())
        }
    }
}

fn fs_store(root: &Path, rel: &str, data: &[u8]) -> Result<(), String> {
    let target = root.join(rel);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Создание директории: {e}"))?;
    }
    fs::write(&target, data).map_err(|e| format!("Запись {rel}: {e}"))
}

fn delete_all(
    ep: &Endpoint,
    ftp: Option<&mut FtpStream>,
    cancel: &AtomicBool,
) -> Result<usize, String> {
    match ep {
        Endpoint::Local { path } => fs_delete_all(Path::new(path), cancel),
        Endpoint::Smb { host, share, .. } => fs_delete_all(&unc_root(host, share), cancel),
        Endpoint::Ftp { .. } => ftp_delete_all(ftp.ok_or("FTP-сессия не открыта")?, cancel),
    }
}

fn version_destination_file(
    ep: &Endpoint,
    ftp: Option<&mut FtpStream>,
    rel: &str,
) -> Result<String, String> {
    let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let new_rel = versioned_rel(rel, &stamp);
    match ep {
        Endpoint::Local { path } => fs_rename(Path::new(path), rel, &new_rel),
        Endpoint::Smb { host, share, .. } => fs_rename(&unc_root(host, share), rel, &new_rel),
        Endpoint::Ftp { .. } => {
            let ftp = ftp.ok_or("FTP-сессия не открыта")?;
            ftp.rename(rel, &new_rel).map_err(|e| format!("RNFR/RNTO {rel}: {e}"))?;
            Ok(new_rel)
        }
    }
}

/// `dir/file.txt` + `20261128-143000` → `dir/file.20261128-143000.txt`
fn versioned_rel(rel: &str, stamp: &str) -> String {
    let (dir, file) = match rel.rsplit_once('/') {
        Some((d, f)) => (Some(d), f),
        None => (None, rel),
    };
    let stamped = match file.rfind('.') {
        Some(i) if i > 0 => format!("{}.{}{}", &file[..i], stamp, &file[i..]),
        _ => format!("{file}.{stamp}"),
    };
    match dir {
        Some(d) => format!("{d}/{stamped}"),
        None => stamped,
    }
}

fn fs_rename(root: &Path, rel: &str, new_rel: &str) -> Result<String, String> {
    let from = root.join(rel);
    let to = root.join(new_rel);
    fs::rename(&from, &to).map_err(|e| format!("Переименование {rel}: {e}"))?;
    Ok(new_rel.to_string())
}

// ---------------------------------------------------------------------------
// Обход директорий (локальный / SMB через UNC)
// ---------------------------------------------------------------------------

fn unc_root(host: &str, share: &str) -> PathBuf {
    PathBuf::from(format!(r"\\{host}\{share}"))
}

fn fs_walk(
    root: &Path,
    rel: &str,
    out: &mut BTreeMap<String, u64>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    check_cancel(cancel)?;
    let entries = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().to_string();
        let child_rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        let file_type = entry.file_type().map_err(|e| format!("{name}: {e}"))?;
        if file_type.is_dir() {
            fs_walk(root, &child_rel, out, cancel)?;
        } else if file_type.is_file() {
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.insert(child_rel, len);
        }
    }
    Ok(())
}

fn fs_delete_all(root: &Path, cancel: &AtomicBool) -> Result<usize, String> {
    if !root.exists() {
        return Ok(0);
    }
    let mut files = BTreeMap::new();
    fs_walk(root, "", &mut files, cancel).ok();
    let count = files.len();
    for entry in fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))? {
        check_cancel(cancel)?;
        let path = entry.map_err(|e| format!("{}: {e}", root.display()))?.path();
        if path.is_dir() {
            fs::remove_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        } else {
            fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(count)
}

/// Список всех файлов точки: относительный путь → размер в байтах.
fn list_files(
    ep: &Endpoint,
    ftp: Option<&mut FtpStream>,
    cancel: &AtomicBool,
) -> Result<BTreeMap<String, u64>, String> {
    match ep {
        Endpoint::Local { path } => {
            let mut out = BTreeMap::new();
            fs_walk(Path::new(path), "", &mut out, cancel)?;
            Ok(out)
        }
        Endpoint::Smb { host, share, .. } => {
            let mut out = BTreeMap::new();
            fs_walk(&unc_root(host, share), "", &mut out, cancel)?;
            Ok(out)
        }
        Endpoint::Ftp { .. } => {
            let ftp = ftp.ok_or("FTP-сессия не открыта")?;
            let mut out = BTreeMap::new();
            ftp_walk(ftp, "", &mut out, cancel)?;
            Ok(out)
        }
    }
}

// ---------------------------------------------------------------------------
// FTP
// ---------------------------------------------------------------------------

fn ftp_open(host: &str, port: u16, user: &str, password: &str) -> Result<FtpStream, String> {
    let mut ftp = FtpStream::connect((host, port))
        .map_err(|e| format!("FTP {host}:{port}: {e}"))?;
    ftp.login(user, password)
        .map_err(|e| format!("FTP вход {user}@{host}: {e}"))?;
    Ok(ftp)
}

/// Создать цепочку директорий (аналог `mkdir -p`) относительно текущей директории.
fn ftp_ensure_dir(ftp: &mut FtpStream, rel: &str) -> Result<(), String> {
    let start = ftp.pwd().map_err(|e| format!("FTP PWD: {e}"))?;
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        let _ = ftp.mkdir(seg); // если уже существует — ошибка не важна
        ftp.cwd(seg).map_err(|e| format!("FTP CD {seg}: {e}"))?;
    }
    ftp.cwd(&start).map_err(|e| format!("FTP CD назад: {e}"))?;
    Ok(())
}

/// Рекурсивно собрать все файлы: относительный путь → размер в байтах.
fn ftp_walk(
    ftp: &mut FtpStream,
    rel: &str,
    out: &mut BTreeMap<String, u64>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    check_cancel(cancel)?;
    let arg = if rel.is_empty() { "." } else { rel };
    let lines = ftp.list(Some(arg)).map_err(|e| format!("FTP LIST {arg}: {e}"))?;
    for line in lines {
        if line.is_empty() || line.starts_with("total") || line.starts_with('l') {
            continue; // пропускаем заголовок и символические ссылки
        }
        let is_dir = line.starts_with('d');
        let name = match parse_list_name(&line) {
            Some(n) => n,
            None => continue,
        };
        if name == "." || name == ".." {
            continue;
        }
        let child = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        if is_dir {
            ftp_walk(ftp, &child, out, cancel)?;
        } else {
            let size = ftp.size(&child).unwrap_or(0) as u64;
            out.insert(child, size);
        }
    }
    Ok(())
}

/// Имя файла/директории из строки Unix-вывода LIST (всё после 8-го поля).
fn parse_list_name(line: &str) -> Option<String> {
    let mut parts = line.splitn(9, char::is_whitespace);
    for _ in 0..8 {
        parts.next()?;
    }
    let name = parts.next()?.trim();
    if name.is_empty() { None } else { Some(name.to_string()) }
}

fn ftp_list_dirs(
    ftp: &mut FtpStream,
    rel: &str,
    out: &mut Vec<String>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    check_cancel(cancel)?;
    let arg = if rel.is_empty() { "." } else { rel };
    let lines = ftp.list(Some(arg)).map_err(|e| format!("FTP LIST {arg}: {e}"))?;
    for line in lines {
        if !line.starts_with('d') {
            continue;
        }
        let name = match parse_list_name(&line) {
            Some(n) => n,
            None => continue,
        };
        if name == "." || name == ".." {
            continue;
        }
        let child = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        out.push(child.clone());
        ftp_list_dirs(ftp, &child, out, cancel)?;
    }
    Ok(())
}

fn ftp_delete_all(ftp: &mut FtpStream, cancel: &AtomicBool) -> Result<usize, String> {
    let mut files = BTreeMap::new();
    ftp_walk(ftp, "", &mut files, cancel).ok();
    let mut count = 0;
    for file in files.keys() {
        check_cancel(cancel)?;
        ftp.rm(file).map_err(|e| format!("FTP DELE {file}: {e}"))?;
        count += 1;
    }
    let mut dirs = Vec::new();
    ftp_list_dirs(ftp, "", &mut dirs, cancel)?;
    // Вложенные директории удаляем первыми.
    dirs.sort_by_key(|d| std::cmp::Reverse(d.split('/').count()));
    for dir in &dirs {
        let _ = ftp.rmdir(dir); // пустая или занятая — не критично
    }
    Ok(count)
}

// ---------------------------------------------------------------------------
// SMB: авторизация через `net use`
// ---------------------------------------------------------------------------

fn smb_ensure_connection(
    host: &str,
    share: &str,
    user: &str,
    password: &str,
) -> Result<(), String> {
    if user.trim().is_empty() {
        return Ok(()); // используем текущие учётные данные Windows
    }
    let unc = format!(r"\\{host}\{share}");
    let mut cmd = std::process::Command::new("net");
    cmd.args(["use", &unc, password, &format!("/user:{user}")]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| format!("net use: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let text = if msg.is_empty() { err } else { msg };
        // Уже подключено — это не ошибка.
        if text.contains("already") || text.contains("уже") || text.contains("1219") {
            return Ok(());
        }
        return Err(format!("net use {unc}: {text}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versioned_rel_with_extension() {
        assert_eq!(versioned_rel("a/b.txt", "20261128-120000"), "a/b.20261128-120000.txt");
    }

    #[test]
    fn versioned_rel_without_extension() {
        assert_eq!(versioned_rel("README", "20261128-120000"), "README.20261128-120000");
    }

    #[test]
    fn versioned_rel_hidden_file() {
        assert_eq!(versioned_rel(".gitignore", "20261128-120000"), ".gitignore.20261128-120000");
    }

    #[test]
    fn parses_unix_list_line_with_spaces_in_name() {
        let line = "-rw-r--r-- 1 user group 1234 Nov 28 12:00 my file.txt";
        assert_eq!(parse_list_name(line).as_deref(), Some("my file.txt"));
    }

    #[test]
    fn detects_directory_flag_position() {
        let line = "drwxr-xr-x 2 user group 4096 Nov 28 12:00 subdir";
        assert!(line.starts_with('d'));
        assert_eq!(parse_list_name(line).as_deref(), Some("subdir"));
    }

    #[test]
    fn reporter_sends_steps_when_progress_bar_enabled() {
        let mut events: Vec<Progress> = Vec::new();
        let stats = SyncStats { files_copied: 2, ..Default::default() };
        {
            let mut rep = Reporter {
                report: &mut |p| events.push(p),
                total: 4,
                done: 0,
                show_progress: true,
            };
            rep.info("строка журнала".to_string());
            rep.step(&stats);
            rep.step(&stats);
        }
        assert!(matches!(events[0], Progress::Info(_)));
        assert!(matches!(
            events[1],
            Progress::Step { done: 1, total: 4, copied: 2 }
        ));
        assert!(matches!(
            events[2],
            Progress::Step { done: 2, total: 4, copied: 2 }
        ));
    }

    #[test]
    fn reporter_is_silent_without_progress_bar() {
        let mut events: Vec<Progress> = Vec::new();
        let stats = SyncStats { files_copied: 1, ..Default::default() };
        {
            let mut rep = Reporter {
                report: &mut |p| events.push(p),
                total: 4,
                done: 0,
                show_progress: false,
            };
            rep.info("строка журнала".to_string());
            rep.step(&stats);
            rep.step(&stats);
        }
        // Только строки журнала, шагов прогресса нет.
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], Progress::Info(_)));
    }

    /// Локальная точка во временной директории (очищается перед тестом).
    fn temp_endpoint(tag: &str) -> (Endpoint, PathBuf) {
        let dir = std::env::temp_dir().join(format!("bsched_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("создать временную директорию");
        (
            Endpoint::Local { path: dir.display().to_string() },
            dir,
        )
    }

    #[test]
    fn run_sync_emits_steps_only_with_progress_bar() {
        let (src, src_dir) = temp_endpoint("src");
        fs::create_dir_all(src_dir.join("sub")).unwrap();
        fs::write(src_dir.join("a.txt"), b"aaa").unwrap();
        fs::write(src_dir.join("sub").join("b.bin"), b"bbbb").unwrap();
        fs::write(src_dir.join("c.txt"), b"cc").unwrap();
        let (dst, dst_dir) = temp_endpoint("dst");

        let task = Task {
            id: uuid::Uuid::new_v4(),
            name: "тест".to_string(),
            source: src,
            destination: dst,
            algorithm: SyncAlgorithm::ReplaceAll,
            show_progress_bar: true,
            schedule: Default::default(),
            last_run: None,
            last_ok: None,
            last_summary: None,
        };

        let mut steps = 0;
        let mut copied_total = 0;
        let cancel = AtomicBool::new(false);
        run_sync(&task, &cancel, |p| match p {
            Progress::Step { done, total, copied } => {
                assert!(done <= total, "done не может превышать total");
                assert_eq!(total, 3, "в источнике три файла");
                assert!(copied <= done);
                steps += 1;
                copied_total = copied;
            }
            Progress::Done(Ok(stats)) => assert_eq!(stats.files_copied, 3),
            Progress::Done(Err(e)) => panic!("ошибка синхронизации: {e}"),
            Progress::Info(_) => {}
        });
        assert_eq!(steps, 3, "по шагу на каждый файл");
        assert_eq!(copied_total, 3);
        assert_eq!(
            fs::read(dst_dir.join("sub").join("b.bin")).unwrap(),
            b"bbbb".as_slice()
        );

        // Без прогресс-бара шагов нет, но копирование работает как раньше.
        let mut task_off = task.clone();
        task_off.show_progress_bar = false;
        fs::remove_dir_all(&dst_dir).unwrap();
        let mut steps_off = 0;
        run_sync(&task_off, &cancel, |p| {
            if let Progress::Step { .. } = p {
                steps_off += 1;
            }
        });
        assert_eq!(steps_off, 0);
        assert_eq!(fs::read(dst_dir.join("a.txt")).unwrap(), b"aaa".as_slice());

        let _ = fs::remove_dir_all(&src_dir);
        let _ = fs::remove_dir_all(&dst_dir);
    }

    #[test]
    fn run_sync_stops_on_cancel_flag() {
        let (src, src_dir) = temp_endpoint("stop_src");
        for i in 0..5 {
            fs::write(src_dir.join(format!("f{i}.txt")), b"x").unwrap();
        }
        let (dst, dst_dir) = temp_endpoint("stop_dst");

        let task = Task {
            id: uuid::Uuid::new_v4(),
            name: "стоп".to_string(),
            source: src,
            destination: dst,
            algorithm: SyncAlgorithm::ReplaceAll,
            show_progress_bar: true,
            schedule: Default::default(),
            last_run: None,
            last_ok: None,
            last_summary: None,
        };

        // Флаг выставлен заранее — движок должен остановиться до первого файла.
        let cancel = AtomicBool::new(true);
        let mut result: Option<Result<SyncStats, String>> = None;
        run_sync(&task, &cancel, |p| {
            if let Progress::Done(r) = p {
                result = Some(r);
            }
        });

        match result {
            Some(Err(msg)) => assert_eq!(msg, STOP_MESSAGE),
            Some(Ok(stats)) => panic!("задание должно остановиться, а не скопировать {} файлов", stats.files_copied),
            None => panic!("не получено итоговое событие Done"),
        }
        assert!(!dst_dir.join("f0.txt").exists(), "после остановки файлы копироваться не должны");

        let _ = fs::remove_dir_all(&src_dir);
        let _ = fs::remove_dir_all(&dst_dir);
    }
}
