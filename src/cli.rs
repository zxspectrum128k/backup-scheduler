//! Command-line interface for scripts and AI agents (`bsctl.exe`).
//!
//! Why it exists: listing the tasks, editing them, running and monitoring them
//! is needed not only by a human in the window — an autonomous agent (or a
//! `.ps1` script) does it too, and it has no dialogs to click. Hence the
//! interface requirements:
//!
//! * arguments, environment variables and `stdin` only — no dialogs and no
//!   waiting for input that was not requested;
//! * `--json` (or `-j`) — machine-readable output with a stable schema; without
//!   it — human-readable text;
//! * exit codes: [`EXIT_OK`] — success, [`EXIT_FAILED`] — a task or run error,
//!   [`EXIT_USAGE`] — wrong arguments or no such task;
//! * passwords are never accepted as arguments (they would stay in the shell
//!   history and in the process list): `stdin` only, and they are always hidden
//!   in the output.
//!
//! Console messages are English by design: scripts and agents parse them, so a
//! stable wording matters more than localization. The only localized pieces are
//! the engine journal lines (`sync`) and the run progress (`runs`), which the
//! process fixes to English in `bsctl.rs`'s `main`.
//! The machine-readable part never changes with language: `"schema": 1`, field
//! names and the `EXIT_*` codes.
//!
//! It works on the same files as the window: tasks via [`crate::storage`],
//! runs via [`crate::runs`]. So the console "sees" a task started from the tray
//! and vice versa: the "⏹ Stop" button also stops a console run.
//!
//! Argument parsing is intentionally hand-written, without `clap`: there is a
//! single command group, few flags, and a plain [`parse`] is easy to cover with
//! tests.

use crate::lang::t;
use crate::models::{Endpoint, Task};
use crate::{runs, storage, sync};
use chrono::Local;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use uuid::Uuid;

/// Command completed successfully.
pub const EXIT_OK: i32 = 0;
/// A task or a run finished with an error.
pub const EXIT_FAILED: i32 = 1;
/// Wrong arguments, no such task, or the task name is ambiguous.
pub const EXIT_USAGE: i32 = 2;

/// Task fields accepted in JSON. Needed so that a typo in a field name
/// (`"destinacion"`) produces an error instead of a silently ignored settings
/// block.
const TASK_FIELDS: [&str; 10] = [
    "id",
    "name",
    "source",
    "destination",
    "algorithm",
    "show_progress_bar",
    "schedule",
    "last_run",
    "last_ok",
    "last_summary",
];

/// How a task is addressed: by id (exact) or by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selector {
    Id(Uuid),
    Name(String),
}

/// A command after argument parsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    List { json: bool },
    Add {
        file: Option<String>,
        src_password_stdin: bool,
        dst_password_stdin: bool,
        json: bool,
    },
    Edit {
        selector: Selector,
        file: Option<String>,
        src_password_stdin: bool,
        dst_password_stdin: bool,
        json: bool,
    },
    Remove { selector: Selector, json: bool },
    Run { selector: Selector, json: bool },
    Stop { selector: Selector, json: bool },
    Status { selector: Option<Selector>, follow: bool, json: bool },
}

/// Parse command-line arguments (without the program name).
pub fn parse(args: &[String]) -> Result<Command, String> {
    let mut json = false;
    let mut follow = false;
    let mut file: Option<String> = None;
    let mut id: Option<Uuid> = None;
    let mut name: Option<String> = None;
    let mut src_password_stdin = false;
    let mut dst_password_stdin = false;
    let mut words: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--json" | "-j" => json = true,
            "--follow" | "-f" => follow = true,
            "--password-src-stdin" => src_password_stdin = true,
            "--password-dst-stdin" => dst_password_stdin = true,
            "--help" | "-h" => return Ok(Command::Help),
            "--version" | "-V" => return Ok(Command::Version),
            "--file" | "-F" | "--id" | "--name" => {
                i += 1;
                let value = value_of(args, i, arg)?;
                match arg {
                    "--file" | "-F" => file = Some(value),
                    "--id" => {
                        id = Some(Uuid::parse_str(&value).map_err(|_| {
                            format!("--id must be a UUID, got \"{value}\"")
                        })?)
                    }
                    _ => name = Some(value),
                }
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown parameter \"{other}\""));
            }
            other => words.push(other.to_string()),
        }
        i += 1;
    }

    if id.is_some() && name.is_some() {
        return Err("a task is addressed either by --id or by --name".to_string());
    }
    let selector = match (id, name) {
        (Some(id), _) => Some(Selector::Id(id)),
        (None, Some(value)) if value.trim().is_empty() => {
            return Err("the task name cannot be empty".to_string())
        }
        (None, Some(value)) => Some(Selector::Name(value.trim().to_string())),
        (None, None) => None,
    };

    // Both `bsctl task list` and the short `bsctl list` are accepted. Commands
    // are English-only: the console serves scripts and agents (see the module
    // docs), so no localized verb aliases are added.
    let mut words = words.into_iter();
    let first = words.next().map(|word| word.to_ascii_lowercase());
    let verb = if first.as_deref() == Some("task") {
        words.next().map(|word| word.to_ascii_lowercase())
    } else {
        first
    };
    if let Some(extra) = words.next() {
        return Err(format!("unexpected argument \"{extra}\""));
    }

    match verb.as_deref() {
        None | Some("help") | Some("?") => Ok(Command::Help),
        Some("list") | Some("ls") => Ok(Command::List { json }),
        Some("add") | Some("new") => {
            Ok(Command::Add { file, src_password_stdin, dst_password_stdin, json })
        }
        Some("edit") | Some("change") => Ok(Command::Edit {
            selector: need_selector(&selector)?,
            file,
            src_password_stdin,
            dst_password_stdin,
            json,
        }),
        Some("rm") | Some("remove") | Some("delete") => {
            Ok(Command::Remove { selector: need_selector(&selector)?, json })
        }
        Some("run") | Some("start") => {
            Ok(Command::Run { selector: need_selector(&selector)?, json })
        }
        Some("stop") => Ok(Command::Stop { selector: need_selector(&selector)?, json }),
        Some("status") | Some("state") => Ok(Command::Status { selector, follow, json }),
        Some(other) => Err(format!("unknown command \"{other}\"")),
    }
}

/// Value of a `--flag <value>` parameter.
fn value_of(args: &[String], index: usize, flag: &str) -> Result<String, String> {
    args.get(index).cloned().ok_or_else(|| format!("{flag} requires a value"))
}

/// Command error together with its exit code: "called the wrong way" differs
/// from "the task failed", and an agent needs exactly the code.
struct Fail {
    message: String,
    code: i32,
}

impl Fail {
    fn usage(message: impl Into<String>) -> Self {
        Self { message: message.into(), code: EXIT_USAGE }
    }
}

impl From<String> for Fail {
    fn from(message: String) -> Self {
        Self { message, code: EXIT_FAILED }
    }
}

impl From<&str> for Fail {
    fn from(message: &str) -> Self {
        Self { message: message.to_string(), code: EXIT_FAILED }
    }
}

/// Run a command with substituted streams — that is how parsing and output are
/// covered by tests without a real stdin and console.
pub fn run_with(
    args: &[String],
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let command = match parse(args) {
        Ok(command) => command,
        Err(e) => {
            let _ = writeln!(err, "Error: {e}\n");
            let _ = write!(err, "{}", help_text());
            return EXIT_USAGE;
        }
    };

    let result: Result<(), Fail> = match command {
        Command::Help => {
            let _ = write!(out, "{}", help_text());
            Ok(())
        }
        Command::Version => {
            let _ = writeln!(out, "bsctl {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Command::List { json } => cmd_list(json, out),
        Command::Add { file, src_password_stdin, dst_password_stdin, json } => {
            cmd_add(file, src_password_stdin, dst_password_stdin, json, stdin, out)
        }
        Command::Edit { selector, file, src_password_stdin, dst_password_stdin, json } => {
            cmd_edit(selector, file, src_password_stdin, dst_password_stdin, json, stdin, out)
        }
        Command::Remove { selector, json } => cmd_remove(selector, json, out),
        Command::Run { selector, json } => cmd_run(selector, json, out),
        Command::Stop { selector, json } => cmd_stop(selector, json, out),
        Command::Status { selector, follow, json } => cmd_status(selector, follow, json, out),
    };

    let _ = out.flush();
    let _ = err.flush();
    match result {
        Ok(()) => EXIT_OK,
        Err(fail) => {
            let _ = writeln!(err, "Error: {}", fail.message);
            fail.code
        }
    }
}

/// Entry point used by `main`.
pub fn run(args: &[String]) -> i32 {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    run_with(args, &mut stdin.lock(), &mut stdout.lock(), &mut stderr.lock())
}

/// `task list`: every task. Passwords are always hidden in the output.
fn cmd_list(json: bool, out: &mut dyn Write) -> Result<(), Fail> {
    let tasks = storage::load();
    if json {
        let list: Vec<Value> = tasks.iter().map(redacted).collect();
        let text = serde_json::to_string_pretty(&json!({ "schema": 1, "tasks": list }))
            .map_err(|e| e.to_string())?;
        let _ = writeln!(out, "{text}");
        return Ok(());
    }
    if tasks.is_empty() {
        let _ = writeln!(out, "No tasks. Add one: bsctl task add --file task.json");
        return Ok(());
    }
    for task in &tasks {
        let schedule = task
            .schedule
            .short_label()
            .map(|label| format!(" · schedule: {label}"))
            .unwrap_or_default();
        let last = match (task.last_run.as_deref(), task.last_ok) {
            (Some(when), Some(true)) => format!("succeeded {when}"),
            (Some(when), Some(false)) => format!("failed {when}"),
            (Some(when), None) => format!("no result {when}"),
            (None, _) => "never run".to_string(),
        };
        let _ = writeln!(out, "{}", task.id);
        let _ = writeln!(out, "  \"{}\" · {}{schedule}", task.name, task.algorithm.short_label());
        let _ = writeln!(out, "  {} → {}", task.source.display(), task.destination.display());
        let _ = writeln!(out, "  last run: {last}");
        if let Some(summary) = task.last_summary.as_deref() {
            let _ = writeln!(out, "  summary: {summary}");
        }
    }
    let _ = writeln!(out, "\nTotal tasks: {}", tasks.len());
    Ok(())
}

/// `task status`: run state (own and foreign runs) plus the results stored in
/// `tasks.json`.
fn cmd_status(
    selector: Option<Selector>,
    follow: bool,
    json: bool,
    out: &mut dyn Write,
) -> Result<(), Fail> {
    let tasks = storage::load();
    let chosen: Vec<Task> = match &selector {
        Some(selector) => vec![find_task(tasks.as_slice(), selector)?],
        None => tasks,
    };
    if chosen.is_empty() {
        let _ = writeln!(out, "No tasks.");
        return Ok(());
    }
    if follow {
        return status_follow(&chosen, json, out);
    }
    print_status(&chosen, json, out)
}

/// A single state snapshot; does not change the exit code — status is
/// informational.
fn print_status(tasks: &[Task], json: bool, out: &mut dyn Write) -> Result<(), Fail> {
    let records = runs::load();
    if json {
        let mut items = Vec::new();
        for task in tasks {
            let run = records.iter().find(|r| r.task_id == task.id && r.is_active());
            items.push(json!({
                "id": task.id,
                "name": task.name,
                "running": run.is_some(),
                "run": run,
                "stop_requested": runs::stop_requested(task.id),
                "last_run": task.last_run,
                "last_ok": task.last_ok,
                "last_summary": task.last_summary,
            }));
        }
        let text = serde_json::to_string_pretty(&json!({ "schema": 1, "tasks": items }))
            .map_err(|e| e.to_string())?;
        let _ = writeln!(out, "{text}");
        return Ok(());
    }
    for task in tasks {
        match records.iter().find(|r| r.task_id == task.id && r.is_active()) {
            Some(run) => {
                let _ = writeln!(
                    out,
                    "\"{}\" is running ({}, since {}, {})",
                    task.name,
                    run.source,
                    run.started_at,
                    run.progress_text()
                );
            }
            None => {
                let last = task.last_run.as_deref().unwrap_or("never run");
                let outcome = match task.last_ok {
                    Some(true) => "succeeded",
                    Some(false) => "failed",
                    None => "no result",
                };
                let _ = writeln!(
                    out,
                    "\"{}\" is not running; last run: {last} ({outcome})",
                    task.name
                );
                if let Some(summary) = task.last_summary.as_deref() {
                    let _ = writeln!(out, "  summary: {summary}");
                }
            }
        }
    }
    Ok(())
}


/// Find a task by selector. Names are matched case-insensitively; zero or
/// several matches are an error — guessing which "Documents" the caller meant
/// is harmful for an agent.
fn find_task(tasks: &[Task], selector: &Selector) -> Result<Task, Fail> {
    match selector {
        Selector::Id(id) => tasks
            .iter()
            .find(|t| t.id == *id)
            .cloned()
            .ok_or_else(|| Fail::usage(format!("no task with id {id}"))),
        Selector::Name(want) => {
            // Compare by Unicode, not ASCII: `eq_ignore_ascii_case` would treat names
            // written in Cyrillic as different in the upper and the lower case, and an
            // agent would get "no such task" instead of a match.
            let want = want.to_lowercase();
            let found: Vec<&Task> = tasks
                .iter()
                .filter(|t| t.name.to_lowercase() == want)
                .collect();
            match found.len() {
                0 => Err(Fail::usage(format!("no task named \"{want}\""))),
                1 => Ok(found[0].clone()),
                _ => {
                    let ids: Vec<String> =
                        found.iter().map(|t| format!("{} — {}", t.name, t.id)).collect();
                    Err(Fail::usage(format!(
                        "the name \"{want}\" matches several tasks; use --id: {}",
                        ids.join("; ")
                    )))
                }
            }
        }
    }
}

/// `--follow`: print a snapshot once a second while the run is active.
///
/// The window (Log tab) owns the detailed per-file journal; here there are
/// counters and the result — enough for an agent to wait for completion and
/// understand the outcome.
fn status_follow(tasks: &[Task], json: bool, out: &mut dyn Write) -> Result<(), Fail> {
    let watched: Vec<Uuid> = tasks.iter().map(|t| t.id).collect();
    loop {
        let records = runs::load();
        let active: Vec<&runs::RunRecord> =
            records.iter().filter(|r| watched.contains(&r.task_id) && r.is_active()).collect();
        if active.is_empty() {
            break;
        }
        for record in active {
            if json {
                let line = serde_json::to_string(&json!({
                    "schema": 1, "event": "progress", "id": record.task_id,
                    "name": record.task_name, "done": record.done, "total": record.total,
                    "copied": record.copied
                }))
                .map_err(|e| e.to_string())?;
                let _ = writeln!(out, "{line}");
            } else {
                let _ = writeln!(out, "\"{}\": {}", record.task_name, record.progress_text());
            }
        }
        let _ = out.flush();
        std::thread::sleep(std::time::Duration::from_secs(1));
    }

    // The result comes from the latest record of each watched task.
    let records = runs::load();
    let mut exit = EXIT_OK;
    for id in &watched {
        let Some(record) = records.iter().rev().find(|r| r.task_id == *id) else { continue };
        if record.ok == Some(false) {
            exit = EXIT_FAILED;
        }
        if json {
            let line = serde_json::to_string(&json!({
                "schema": 1, "event": "finished", "id": record.task_id,
                "name": record.task_name, "ok": record.ok, "summary": record.summary
            }))
            .map_err(|e| e.to_string())?;
            let _ = writeln!(out, "{line}");
        } else if let Some(summary) = record.summary.as_deref() {
            let _ = writeln!(out, "\"{}\": {}", record.task_name, summary);
        }
    }
    if exit == EXIT_FAILED {
        return Err("one of the runs finished with an error".into());
    }
    Ok(())
}

/// `task stop`: ask a run to stop — own or from another process.
fn cmd_stop(selector: Selector, json: bool, out: &mut dyn Write) -> Result<(), Fail> {
    let task = find_task(&storage::load(), &selector)?;
    let was_running = runs::request_stop(task.id);
    if json {
        let _ = writeln!(
            out,
            "{}",
            json!({ "schema": 1, "event": "stop", "id": task.id, "name": task.name,
                    "was_running": was_running })
        );
    } else if was_running {
        let _ = writeln!(
            out,
            "Stop requested for the run of \"{}\". A file already in progress will be finished.",
            task.name
        );
    } else {
        let _ = writeln!(out, "Task \"{}\" is not running — nothing to stop.", task.name);
    }
    Ok(())
}

/// `task rm`: delete a task. A running task is not deleted: its run would keep
/// updating a record of a task that no longer exists.
fn cmd_remove(selector: Selector, json: bool, out: &mut dyn Write) -> Result<(), Fail> {
    let task = find_task(&storage::load(), &selector)?;
    if let Some(run) = runs::active(task.id) {
        return Err(format!(
            "task \"{}\" is running (started by {} at {}); run this first: bsctl task stop --id {}",
            task.name, run.source, run.started_at, task.id
        )
        .into());
    }
    let wanted = task.id;
    let removed = storage::edit_tasks(move |tasks| {
        let before = tasks.len();
        tasks.retain(|t| t.id != wanted);
        Ok(before != tasks.len())
    })?;
    if !removed {
        return Err(Fail::usage("the task is already gone — possibly deleted by a concurrent command"));
    }
    runs::clear_stop(task.id);
    if json {
        let _ = writeln!(
            out,
            "{}",
            json!({ "schema": 1, "event": "removed", "id": task.id, "name": task.name })
        );
    } else {
        let _ = writeln!(out, "Deleted task \"{}\" ({}).", task.name, task.id);
    }
    Ok(())
}

/// JSON view of a task with passwords hidden.
fn redacted(task: &Task) -> Value {
    let mut value = serde_json::to_value(task).unwrap_or(Value::Null);
    if let Some(object) = value.as_object_mut() {
        for key in ["source", "destination"] {
            if let Some(endpoint) = object.get_mut(key).and_then(|e| e.as_object_mut()) {
                if endpoint.contains_key("password") {
                    let filled = endpoint
                        .get("password")
                        .and_then(|p| p.as_str())
                        .is_some_and(|s| !s.is_empty());
                    endpoint.insert(
                        "password".to_string(),
                        Value::String(if filled { "***".to_string() } else { String::new() }),
                    );
                }
            }
        }
    }
    value
}

/// Make sure a task was addressed: most commands work with a single one.
fn need_selector(selector: &Option<Selector>) -> Result<Selector, String> {
    selector
        .clone()
        .ok_or_else(|| "specify the task: --id <uuid> or --name \"name\"".to_string())
}

/// Read a JSON task. `--file -` or no `--file` at all means "read stdin":
/// piping an object is more natural for an agent than creating temp files.
fn read_payload(file: &Option<String>, stdin: &mut dyn Read) -> Result<Value, Fail> {
    let text = match file.as_deref() {
        Some(path) if path != "-" => {
            std::fs::read_to_string(path).map_err(|e| Fail::from(format!("{path}: {e}")))?
        }
        _ => {
            let mut buf = String::new();
            stdin.read_to_string(&mut buf).map_err(|e| Fail::from(format!("stdin: {e}")))?;
            buf
        }
    };
    // The encoding marker must be stripped: PowerShell 5.1 writes UTF-8 exactly
    // with a BOM, and `serde_json` trips over the first character — instead of a
    // clear message an agent would get "expected value at line 1 column 1".
    let text = strip_bom(text.trim());
    if text.is_empty() {
        return Err("empty input: a JSON task object is expected".into());
    }
    serde_json::from_str(text).map_err(|e| Fail::from(format!("JSON parsing: {e}")))
}

/// Remove a leading UTF-8 BOM (`FE FF`) from the text, if present.
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Validate the "password from stdin" + JSON source combination.
///
/// JSON from stdin is read to the end, so a password can no longer be taken
/// from the same stdin — and silently substituting an empty string would wipe
/// the task's password. Hence the explicit requirement: `--file`.
fn check_password_stdin(
    file: &Option<String>,
    src_stdin: bool,
    dst_stdin: bool,
) -> Result<(), Fail> {
    if (src_stdin || dst_stdin) && file.is_none() {
        return Err(Fail::usage(
            "a password from stdin requires the JSON to come from a file: \
             … --file task.json --password-dst-stdin \
             (without --file the stdin is taken by the JSON task)",
        ));
    }
    Ok(())
}

/// Build a task out of JSON.
///
/// For `add` (`existing == None`) the missing `id` and `algorithm` are filled
/// in; for `edit` the object is merged with the existing task by top-level
/// keys: `source`, `destination` and `schedule` are replaced as a whole, not
/// field by field — that makes the result of an edit easier to reason about.
fn build_task(payload: Value, existing: Option<&Task>) -> Result<Task, Fail> {
    let object = payload
        .as_object()
        .cloned()
        .ok_or_else(|| Fail::from("expected a JSON task object, e.g. {\"name\": …}"))?;

    let unknown: Vec<&str> = object
        .keys()
        .filter(|key| !TASK_FIELDS.contains(&key.as_str()))
        .map(|key| key.as_str())
        .collect();
    if !unknown.is_empty() {
        return Err(Fail::usage(format!(
            "unknown field(s) [{}]; allowed: {}",
            unknown.join(", "),
            TASK_FIELDS.join(", ")
        )));
    }

    let mut merged = match existing {
        Some(task) => {
            if let Some(given) = object.get("id") {
                let wanted = given.as_str().unwrap_or_default();
                if Uuid::parse_str(wanted) != Ok(task.id) {
                    return Err(Fail::usage(
                        "the task id cannot be changed: create a new task with `add` instead",
                    ));
                }
            }
            serde_json::to_value(task).map_err(|e| Fail::from(e.to_string()))?
        }
        None => Value::Object(serde_json::Map::new()),
    };
    let target = merged.as_object_mut().expect("the object was just created");
    for (key, value) in object {
        target.insert(key, value);
    }
    if existing.is_none() {
        target
            .entry("id")
            .or_insert_with(|| Value::String(Uuid::new_v4().to_string()));
        target
            .entry("algorithm")
            .or_insert_with(|| Value::String("ReplaceAll".to_string()));
    }

    let task: Task =
        serde_json::from_value(merged).map_err(|e| Fail::usage(format!("task from JSON: {e}")))?;
    task.validate().map_err(Fail::usage)?;
    Ok(task)
}

/// Read a single line from stdin (a password without the trailing newline).
fn read_line(stdin: &mut dyn Read) -> Result<String, Fail> {
    use std::io::BufRead;
    let mut line = String::new();
    std::io::BufReader::new(stdin)
        .read_line(&mut line)
        .map_err(|e| Fail::from(format!("stdin: {e}")))?;
    // A BOM is just as unwanted here: it would end up inside the password
    // (see `strip_bom`).
    Ok(strip_bom(line.trim_end_matches(['\r', '\n'])).to_string())
}

/// Put a password into an endpoint. A secret passed as a command-line argument
/// lands in the shell history and in the process list — hence `stdin` only.
fn with_password(endpoint: Endpoint, password: String) -> Result<Endpoint, Fail> {
    Ok(match endpoint {
        Endpoint::Ftp { host, port, user, path, .. } => {
            Endpoint::Ftp { host, port, user, password, path }
        }
        Endpoint::Smb { host, share, path, user, .. } => {
            Endpoint::Smb { host, share, path, user, password }
        }
        Endpoint::Local { .. } => {
            return Err("a password from stdin only applies to FTP or SMB".into())
        }
    })
}

fn apply_passwords(
    task: &mut Task,
    src_stdin: bool,
    dst_stdin: bool,
    stdin: &mut dyn Read,
) -> Result<(), Fail> {
    if src_stdin {
        let password = read_line(stdin)?;
        task.source = with_password(task.source.clone(), password)?;
    }
    if dst_stdin {
        let password = read_line(stdin)?;
        task.destination = with_password(task.destination.clone(), password)?;
    }
    Ok(())
}

/// `task add`: create a task from JSON.
fn cmd_add(
    file: Option<String>,
    src_password_stdin: bool,
    dst_password_stdin: bool,
    json: bool,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
) -> Result<(), Fail> {
    check_password_stdin(&file, src_password_stdin, dst_password_stdin)?;
    let payload = read_payload(&file, stdin)?;
    let mut task = build_task(payload, None)?;
    apply_passwords(&mut task, src_password_stdin, dst_password_stdin, stdin)?;
    task.validate().map_err(Fail::usage)?;

    if storage::load().iter().any(|t| t.id == task.id) {
        return Err(Fail::usage(format!("a task with this id already exists: {}", task.id)));

    }
    let created = task.clone();
    storage::edit_tasks(|tasks| {
        tasks.push(task.clone());
        Ok(())
    })?;

    if json {
        let _ = writeln!(
            out,
            "{}",
            json!({ "schema": 1, "event": "added", "id": created.id,
                    "name": created.name, "task": redacted(&created) })
        );
    } else {
        let _ = writeln!(out, "Added task \"{}\" ({}).", created.name, created.id);

    }
    Ok(())
}

/// `task edit`: change a task partially or completely.
fn cmd_edit(
    selector: Selector,
    file: Option<String>,
    src_password_stdin: bool,
    dst_password_stdin: bool,
    json: bool,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
) -> Result<(), Fail> {
    check_password_stdin(&file, src_password_stdin, dst_password_stdin)?;
    let existing = find_task(&storage::load(), &selector)?;
    let payload = read_payload(&file, stdin)?;
    let mut task = build_task(payload, Some(&existing))?;
    apply_passwords(&mut task, src_password_stdin, dst_password_stdin, stdin)?;
    task.validate().map_err(Fail::usage)?;

    let updated = task.clone();
    storage::edit_tasks(|tasks| match tasks.iter_mut().find(|t| t.id == task.id) {
        Some(slot) => {
            *slot = task.clone();
            Ok(())
        }
        None => Err(format!("task {} disappeared from the file; the edit was not applied", task.id)),

    })?;

    if json {
        let _ = writeln!(
            out,
            "{}",
            json!({ "schema": 1, "event": "edited", "id": updated.id,
                    "name": updated.name, "task": redacted(&updated) })
        );
    } else {
        let _ = writeln!(out, "Changed task \"{}\" ({}).", updated.name, updated.id);

    }
    Ok(())
}

/// `task run`: execute a task right here, right now, until it finishes.
///
/// The run happens in this process, so the output is the live journal of the
/// engine, and `bsctl task stop` from another window stops it. There is
/// deliberately no `--detach`: backgrounding is the caller's job
/// (`Start-Process bsctl -ArgumentList …`), and the state afterwards is shown
/// by `bsctl task status --follow`, which reads `runs.json`.
fn cmd_run(selector: Selector, json: bool, out: &mut dyn Write) -> Result<(), Fail> {
    let task = find_task(&storage::load(), &selector)?;
    if let Some(run) = runs::active(task.id) {
        return Err(format!(
            "task \"{}\" is already running (started by {} at {})",
            task.name, run.source, run.started_at
        )
        .into());
    }

    // Mark the start in the task before the run: if the process gets killed,
    // the window still shows the attempt — the GUI does the same
    // (`mark_started`).
    let stamp = Local::now().format(crate::models::STAMP_FORMAT).to_string();
    let started_id = task.id;
    storage::edit_tasks(move |tasks| {
        if let Some(found) = tasks.iter_mut().find(|t| t.id == started_id) {
            found.last_run = Some(stamp.clone());
            found.last_ok = None;
            found.last_summary = None;
        }
        Ok(())
    })?;

    let cancel = Arc::new(AtomicBool::new(false));
    let mut active_run = runs::ActiveRun::start(&task, "cli", &cancel)?;
    if json {
        let _ = writeln!(
            out,
            "{}",
            json!({ "schema": 1, "event": "started", "id": task.id, "name": task.name,
                    "source": task.source.display(), "destination": task.destination.display() })
        );
    } else {
        let _ = writeln!(out, "▶ {} → {}", task.source.display(), task.destination.display());
    }

    let mut finished: Option<sync::SyncStats> = None;
    let mut failure: Option<String> = None;
    let mut reported_quarter = -1i32;
    sync::run_sync(&task, &cancel, |progress| {
        match progress {
            sync::Progress::Info(text) => {
                if json {
                    let line =
                        serde_json::to_string(&json!({ "schema": 1, "event": "info", "text": text }))
                            .unwrap_or_default();
                    let _ = writeln!(out, "{line}");
                } else {
                    let _ = writeln!(out, "{text}");
                }
            }
            sync::Progress::Step { done, total, copied } => {
                active_run.update(done, total, copied);
                // A step arrives for every file; print at most once per quarter
                // of the progress, otherwise the agent's journal drowns.
                let quarter = (done * 4).checked_div(total).unwrap_or(0) as i32;
                if quarter != reported_quarter {
                    reported_quarter = quarter;
                    if json {
                        let line = serde_json::to_string(&json!({
                            "schema": 1, "event": "step", "done": done, "total": total,
                            "copied": copied
                        }))
                        .unwrap_or_default();
                        let _ = writeln!(out, "{line}");
                    } else if total > 0 {
                        let _ = writeln!(out, "  … {done} of {total}, {copied} copied");
                    }
                }
            }
            sync::Progress::Done(Ok(stats)) => finished = Some(stats),
            sync::Progress::Done(Err(err)) => failure = Some(err),
        }
    });

    // Outcome: (succeeded, was it stopped, summary text, bytes). The stop flag
    // is kept separately — the summary is localized text and must never be
    // compared with a string literal.
    let (ok, stopped, summary, bytes) = match (finished, failure) {
        (Some(stats), _) => (true, false, sync::summary_text(&stats), stats.bytes_copied),
        (None, Some(err)) if err == sync::STOP_MESSAGE => (false, true, t("run.stopped"), 0),
        (None, Some(err)) => (false, false, err, 0),
        (None, None) => (false, false, t("run.no_outcome"), 0),
    };

    // Store the outcome in the task so that the window shows it the same way it
    // shows the result of its own run.
    let done_id = task.id;
    let done_ok = if stopped { None } else { Some(ok) };
    let done_summary = summary.clone();
    storage::edit_tasks(move |tasks| {
        if let Some(found) = tasks.iter_mut().find(|t| t.id == done_id) {
            found.last_ok = done_ok;
            found.last_summary = Some(done_summary.clone());
        }
        Ok(())
    })?;
    active_run.finish(ok, &summary, bytes);

    if json {
        let _ = writeln!(
            out,
            "{}",
            json!({ "schema": 1, "event": "finished", "id": task.id, "name": task.name,
                    "ok": ok, "stopped": stopped, "summary": summary })
        );
    } else {
        let mark = if ok { "✔" } else { "✖" };
        let _ = writeln!(out, "{mark} «{}»: {summary}", task.name);
    }
    if !ok {
        return Err(summary.into());
    }
    Ok(())
}

/// Help text — it doubles as "the guide for an agent": printed by `--help` and
/// when argument parsing fails.
fn help_text() -> String {
    format!("bsctl {}{}", env!("CARGO_PKG_VERSION"), HELP_BODY)
}

/// The help text. A plain string constant rather than a format string: the JSON
/// examples need single braces, and `format!` would force doubling every one of
/// them. English-only: the console is the tooling surface for scripts and
/// agents, so its wording is part of the interface and never localized.
const HELP_BODY: &str = " \
— command-line control of Backup Scheduler tasks
(same task database as the window: %APPDATA%\\BackupScheduler\\tasks.json)

SYNOPSIS
  bsctl task <command> [options]
  bsctl <command> [options]               (short form without \"task\")

COMMANDS
  list                                   tasks: id, route, algorithm, last run
  add                                    create a task from JSON (stdin or --file)
  edit                                   change a task with a JSON patch (top-level keys)
  rm                                     delete a task (a running one — stop it first)
  run                                    execute a task and wait for it to finish
  stop                                   ask a running task to stop
  status [--follow]                      is it running, progress, last run result

OPTIONS
  --id <uuid>          address a task by identifier (exact)
  --name \"<name>\"      address a task by name (case-insensitive; ambiguity is an error)
  --json, -j           machine-readable output (list/add/edit print an object with
                       \"schema\": 1; run and status --follow print one JSON object
                       per line)
  --file <path|->      task JSON from a file; \"-\" or no --file at all means stdin
  --password-src-stdin  read the source password as one stdin line (FTP/SMB);
                        requires --file: without it the stdin is taken by the JSON task
  --password-dst-stdin  read the destination password as one stdin line (FTP/SMB);
                        requires --file (see above)
  --follow, -f         (status) refresh the state once a second until the run ends
  --help, -h           this help
  --version, -V        version

EXAMPLES
  bsctl task list --json
  bsctl task add --file task.json
  type task.json | bsctl task add
  \"password\" | bsctl task edit --name \"Photos → NAS\" --file patch.json --password-dst-stdin
  bsctl task run --id 6f1f9b2c-0000-4000-8000-000000000001 --json
  bsctl task status --name \"Photos → NAS\" --follow --json
  bsctl task stop --name \"Photos → NAS\"

JSON FORMAT (whole object for add, only the changed top-level keys for edit)
  name                 task name
  source               {\"type\":\"local\",\"path\":\"D:\\Photos\"}
  destination          {\"type\":\"ftp\",\"host\":\"ftp.example.com\",\"port\":21,
                        \"user\":\"backup\",\"password\":\"secret\",\"path\":\"backups\"}
                       or {\"type\":\"smb\",\"host\":\"192.168.1.10\",\"share\":\"photos\",
                        \"path\":\"2026\",\"user\":\"\",\"password\":\"\"}
  algorithm            CleanThenCopy | ReplaceAll | KeepVersions
  show_progress_bar    true|false — refresh progress in runs.json more often
  schedule             {\"enabled\":true,\"kind\":\"Daily\",\"time\":\"03:30\",
                        \"weekdays\":[0,4],\"on_missed\":\"RunOnceOnStart\",
                        \"on_busy\":\"Postpone\",\"retries\":2,\"retry_after_minutes\":15}
  id                   generated if omitted; cannot be changed

EXIT CODES
  0  success (for stop — including when there was nothing to stop)
  1  the run finished with an error or was stopped; an I/O error
  2  wrong arguments, no such task, the name is ambiguous,
     or the JSON does not pass task validation

SECURITY AND DETAILS
  * Passwords are never accepted as arguments: only --password-*-stdin. In the
    output (--json, list) a non-empty password is shown as \"***\".
  * Scheduled runs are performed by the application (window or tray): bsctl
    changes the schedule settings in the file but does not run tasks itself.
  * The application re-reads tasks.json, so a console edit shows up in the
    window within a couple of seconds; one task can only run in one process —
    the second attempt (window or bsctl) is refused.
  * File directory: the BACKUP_SCHEDULER_DATA_DIR variable (default
    %APPDATA%\\BackupScheduler). Console messages are always English; only
    journal lines produced by the engine follow the process language.
";





#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::SyncAlgorithm;

    /// `bsctl` fixes the catalog to English in its `main`, so console tests pin
    /// it too (localized validation texts come from the same catalog). Tests
    /// run single-threaded (`.cargo\config.toml`), and the guard restores the
    /// default language afterwards.
    struct English;

    impl English {
        fn pin() -> Self {
            crate::lang::set(crate::lang::Lang::En);
            English
        }
    }

    impl Drop for English {
        fn drop(&mut self) {
            crate::lang::set(crate::lang::Lang::Ru);
        }
    }

    fn owned(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    fn parse_ok(args: &[&str]) -> Command {
        parse(&owned(args)).unwrap_or_else(|e| panic!("{args:?}: {e}"))
    }

    fn parse_err(args: &[&str]) -> String {
        let error = parse(&owned(args)).expect_err("a parse error was expected");
        assert!(!error.is_empty());
        error
    }

    /// Run a command with substituted streams: (code, stdout, stderr).
    fn cmd(args: &[&str], stdin: &str) -> (i32, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with(&owned(args), &mut stdin.as_bytes(), &mut out, &mut err);
        (
            code,
            String::from_utf8_lossy(&out).to_string(),
            String::from_utf8_lossy(&err).to_string(),
        )
    }

    const ID: &str = "6f1f9b2c-0000-4000-8000-000000000001";

    /// A task with an FTP destination: checks both parsing and password hiding.
    const TASK_JSON: &str = r#"{
        "name": "console task",
        "source": {"type": "local", "path": "C:\\src"},
        "destination": {"type": "ftp", "host": "ftp.example.com", "port": 21,
                        "user": "backup", "password": "secret", "path": "backups"},
        "algorithm": "KeepVersions"
    }"#;

    #[test]
    fn parse_reads_commands_in_both_spellings() {
        assert_eq!(parse_ok(&["list"]), Command::List { json: false });
        assert_eq!(parse_ok(&["task", "ls", "-j"]), Command::List { json: true });
        assert_eq!(parse_ok(&[]), Command::Help);
        assert_eq!(parse_ok(&["--version"]), Command::Version);
        assert_eq!(parse_ok(&["task", "list"]), Command::List { json: false });
        assert_eq!(
            parse_ok(&["run", "--id", ID]),
            Command::Run { selector: Selector::Id(Uuid::parse_str(ID).unwrap()), json: false }
        );
        assert_eq!(
            parse_ok(&["status", "--name", "Photos", "--follow"]),
            Command::Status {
                selector: Some(Selector::Name("Photos".to_string())),
                follow: true,
                json: false
            }
        );
        assert_eq!(
            parse_ok(&["task", "add", "--file", "t.json", "--password-dst-stdin", "--json"]),
            Command::Add {
                file: Some("t.json".to_string()),
                src_password_stdin: false,
                dst_password_stdin: true,
                json: true
            }
        );
        assert_eq!(parse_ok(&["rm", "--id", ID]), parse_ok(&["task", "delete", "--id", ID]));
    }

    #[test]
    fn parse_rejects_bad_arguments() {
        assert!(parse_err(&["--nope"]).contains("unknown parameter"));
        assert!(parse_err(&["teleport"]).contains("unknown command"));
        assert!(parse_err(&["task", "list", "extra"]).contains("unexpected argument"));
        assert!(parse_err(&["--file"]).contains("requires a value"));
        assert!(parse_err(&["--id", "not-a-uuid"]).contains("UUID"));
        assert!(parse_err(&["run"]).contains("--id"));
        assert!(parse_err(&["run", "--id", ID, "--name", "Photos"]).contains("either"));
        assert!(parse_err(&["edit", "--name", "   "]).contains("empty"));
    }

    #[test]
    fn help_and_version_are_printable() {
        let _en = English::pin();
        let (code, out, _) = cmd(&["--version"], "");
        assert_eq!(code, EXIT_OK);
        assert!(out.starts_with("bsctl "), "version in output: {out}");

        let (code, out, _) = cmd(&["--help"], "");
        assert_eq!(code, EXIT_OK);
        for keyword in ["COMMANDS", "task status", "--json", "EXIT CODES", "--password-dst-stdin"] {
            assert!(out.contains(keyword), "the help has no \"{keyword}\"");
        }
    }

    #[test]
    fn bad_arguments_print_help_and_usage_code() {
        let _en = English::pin();
        let (code, _out, err) = cmd(&["task", "zzz"], "");
        assert_eq!(code, EXIT_USAGE);
        assert!(err.contains("unknown command"));
        assert!(err.contains("SYNOPSIS"), "the help is printed on error");
    }

    #[test]
    fn add_then_list_hides_password() {
        let _en = English::pin();
        let _data = crate::storage::tests::temp_data("cli_add");
        let (code, out, err) = cmd(&["task", "add", "--json"], TASK_JSON);
        assert_eq!(code, EXIT_OK, "stderr: {err}");
        let value: Value = serde_json::from_str(&out).expect("add prints JSON");
        assert_eq!(value["event"], "added");
        assert_eq!(value["task"]["algorithm"], "KeepVersions");
        assert!(value["task"]["id"].as_str().is_some(), "an id was issued");
        assert_eq!(value["task"]["destination"]["password"], "***");

        let tasks = storage::load();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].name, "console task");

        let (code, out, _) = cmd(&["task", "list", "--json"], "");
        assert_eq!(code, EXIT_OK);
        assert!(!out.contains("secret"), "the password never reaches the output");
        assert!(out.contains("***"));
        let value: Value = serde_json::from_str(&out).expect("list prints JSON");
        assert_eq!(value["schema"], 1);
        assert_eq!(value["tasks"].as_array().expect("an array of tasks").len(), 1);
    }

    #[test]
    fn add_rejects_unknown_field_and_invalid_task() {
        let _en = English::pin();
        let _data = crate::storage::tests::temp_data("cli_bad");
        let (code, _out, err) = cmd(&["task", "add"], r#"{"name":"x","destinacion":1}"#);
        assert_eq!(code, EXIT_USAGE);
        assert!(err.contains("unknown field"), "text: {err}");

        // A blank name is caught by task validation (`Task::validate`).
        let blank_name = r#"{
            "name": "   ",
            "source": {"type": "local", "path": "C:\\src"},
            "destination": {"type": "local", "path": "C:\\dst"},
            "algorithm": "ReplaceAll"
        }"#;
        let (code, _out, err) = cmd(&["task", "add"], blank_name);
        assert_eq!(code, EXIT_USAGE);
        assert!(err.contains("name"), "text: {err}");

        assert!(storage::load().is_empty(), "the file is untouched on refusal");
    }

    #[test]
    fn payload_with_utf8_bom_is_accepted() {
        // PowerShell 5.1 writes UTF-8 with a byte-order mark, so BOM-prefixed
        // input is the normal case for an agent, not an exotic one.
        let _data = crate::storage::tests::temp_data("cli_bom");
        let (code, _out, err) = cmd(&["task", "add"], &format!("\u{feff}{TASK_JSON}"));
        assert_eq!(code, EXIT_OK, "stderr: {err}");
        assert_eq!(storage::load().len(), 1);
    }

    #[test]
    fn edit_merges_patch_by_keys() {
        let _en = English::pin();
        let _data = crate::storage::tests::temp_data("cli_edit");
        assert_eq!(cmd(&["task", "add"], TASK_JSON).0, EXIT_OK);
        let id = storage::load()[0].id;

        let (code, out, err) = cmd(
            &["task", "edit", "--name", "console task", "--json"],
            r#"{"algorithm": "ReplaceAll", "schedule": {"enabled": true, "kind": "Daily", "time": "03:30"}}"#,
        );
        assert_eq!(code, EXIT_OK, "stderr: {err}");
        let value: Value = serde_json::from_str(&out).expect("edit prints JSON");
        assert_eq!(value["event"], "edited");

        let stored = storage::load();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].id, id, "the id did not change");
        assert_eq!(stored[0].algorithm, SyncAlgorithm::ReplaceAll);
        assert!(stored[0].schedule.enabled, "the schedule is enabled");
        assert_eq!(stored[0].name, "console task", "the name was not touched");
        // The endpoint password was not part of the patch — it must survive.
        match &stored[0].destination {
            Endpoint::Ftp { password, .. } => assert_eq!(password, "secret"),
            other => panic!("the destination disappeared: {other:?}"),
        }
    }

    #[test]
    fn edit_refuses_other_id_and_unknown_name() {
        let _en = English::pin();
        let _data = crate::storage::tests::temp_data("cli_edit_id");
        assert_eq!(cmd(&["task", "add"], TASK_JSON).0, EXIT_OK);

        let (code, _out, err) =
            cmd(&["task", "edit", "--name", "console task"], &format!(r#"{{"id": "{ID}"}}"#));
        assert_eq!(code, EXIT_USAGE);
        assert!(err.contains("id"), "text: {err}");

        let (code, _out, err) = cmd(&["task", "edit", "--name", "no such task"], "{}");
        assert_eq!(code, EXIT_USAGE);
        assert!(err.contains("no task"), "text: {err}");
    }

    #[test]
    fn ambiguous_name_is_reported() {
        let _en = English::pin();
        let _data = crate::storage::tests::temp_data("cli_amb");
        assert_eq!(cmd(&["task", "add"], TASK_JSON).0, EXIT_OK);
        let second = TASK_JSON.replace("console task", "Console Task");
        assert_eq!(cmd(&["task", "add"], &second).0, EXIT_OK);

        let (code, _out, err) = cmd(&["task", "run", "--name", "console task"], "");
        assert_eq!(code, EXIT_USAGE);
        assert!(err.contains("several"), "text: {err}");
    }

    #[test]
    fn rm_removes_and_reports() {
        let _en = English::pin();
        let _data = crate::storage::tests::temp_data("cli_rm");
        assert_eq!(cmd(&["task", "add"], TASK_JSON).0, EXIT_OK);
        let (code, out, err) = cmd(&["task", "rm", "--name", "console task", "--json"], "");
        assert_eq!(code, EXIT_OK, "stderr: {err}");
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["event"], "removed");
        assert!(storage::load().is_empty());

        let (code, _out, err) = cmd(&["task", "rm", "--name", "console task"], "");
        assert_eq!(code, EXIT_USAGE, "deleting twice is a refusal");
        assert!(err.contains("no task"), "text: {err}");
    }

    #[test]
    fn password_from_stdin_requires_file_and_is_applied() {
        let _en = English::pin();
        let data = crate::storage::tests::temp_data("cli_pass");
        assert_eq!(cmd(&["task", "add"], TASK_JSON).0, EXIT_OK);

        // Without --file the stdin carries the JSON, so no password can come in.
        let (code, _out, err) =
            cmd(&["task", "edit", "--name", "console task", "--password-dst-stdin"], TASK_JSON);
        assert_eq!(code, EXIT_USAGE);
        assert!(err.contains("--file"), "text: {err}");

        let file = data.path().join("task.json");
        std::fs::write(&file, r#"{"show_progress_bar": true}"#).expect("the patch file");
        let file_args = [
            "task",
            "edit",
            "--name",
            "console task",
            "--file",
            file.to_str().unwrap(),
            "--password-dst-stdin",
        ];
        let (code, out, err) = cmd(&file_args, "newpassword\n");
        assert_eq!(code, EXIT_OK, "stderr: {err}");
        assert!(!out.contains("newpassword"), "the password is not printed: {out}");

        let stored = storage::load();
        assert!(stored[0].show_progress_bar);
        match &stored[0].destination {
            Endpoint::Ftp { password, .. } => assert_eq!(password, "newpassword"),
            other => panic!("the destination disappeared: {other:?}"),
        }
    }

    #[test]
    fn status_and_stop_report_reality() {
        let _en = English::pin();
        let _data = crate::storage::tests::temp_data("cli_status");
        assert_eq!(cmd(&["task", "add"], TASK_JSON).0, EXIT_OK);
        let id = storage::load()[0].id;

        let (code, out, _) = cmd(&["task", "status", "--json"], "");
        assert_eq!(code, EXIT_OK);
        let item = serde_json::from_str::<Value>(&out).unwrap()["tasks"][0].clone();
        assert_eq!(item["running"], false);
        assert_eq!(item["stop_requested"], false);

        // Stopping a task that is not running is fine: the outcome is what counts.
        let (code, out, _) = cmd(&["task", "stop", "--id", &id.to_string(), "--json"], "");
        assert_eq!(code, EXIT_OK);
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["was_running"], false);

        let (code, _out, err) = cmd(&["task", "status", "--id", ID], "");
        assert_eq!(code, EXIT_USAGE);
        assert!(err.contains("no task"), "text: {err}");
    }

    #[test]
    fn run_refuses_when_run_is_active_elsewhere() {
        let _en = English::pin();
        let _data = crate::storage::tests::temp_data("cli_busy");
        assert_eq!(cmd(&["task", "add"], TASK_JSON).0, EXIT_OK);
        let id = storage::load()[0].id;

        // Somebody else's (say, gui) live run: fresh heartbeat, no final record.
        let now = Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        let record = runs::RunRecord {
            task_id: id,
            task_name: "console task".to_string(),
            pid: 4242,
            source: "gui".to_string(),
            started_at: now.clone(),
            heartbeat_at: now,
            finished_at: None,
            ok: None,
            summary: None,
            done: 1,
            total: 5,
            copied: 1,
            bytes: 10,
        };
        runs::save(&[record]).expect("the run snapshot is written");

        let (code, _out, err) = cmd(&["task", "run", "--id", &id.to_string()], "");
        assert_eq!(code, EXIT_FAILED);
        assert!(err.contains("already running"), "text: {err}");
        assert!(runs::active(id).is_some(), "the other run was left intact");
    }

    #[test]
    fn unknown_task_is_usage_error_for_every_command() {
        let _en = English::pin();
        let _data = crate::storage::tests::temp_data("cli_none");
        for command in ["run", "stop", "rm", "status"] {
            let (code, _out, err) = cmd(&["task", command, "--name", "nosuch"], "");
            assert_eq!(code, EXIT_USAGE, "{command}: {err}");
        }
    }
}
