# AGENTS.md — instructions for AI agents

This file helps autonomous coding agents orient themselves in the project.

## What this is

A Windows GUI application (Rust) for directory backup jobs: source and
destination are a local directory, FTP or Samba (SMB); three sync algorithms;
jobs start from a button or on a schedule; the window minimizes to the system
tray.

## Structure

```
src/
  main.rs      — entry point, the eframe window, module registration
  app.rs       — BackupApp: the "Tasks" / "Log" tabs, the job table,
                 statuses with progress, the log, "About", the tray,
                 the scheduler thread (spawn_scheduler) and the tray
                 event thread
  draft.rs     — the create/edit job form (draft + validation,
                 including schedules)
  models.rs    — Endpoint (Local/Ftp/Smb), SyncAlgorithm,
                 Schedule/ScheduleKind + MissedRunPolicy/BusyPolicy/
                 retries, Task (serde)
  autostart.rs — Windows autostart (reg.exe, HKCU ...\Run)
  single_instance.rs — only one instance: a named Windows mutex
                 (CreateMutexW), the second process is refused + the
                 first one's window is raised
  storage.rs   — job persistence in %APPDATA%\BackupScheduler\tasks.json
                 (atomic write + a one-off migration from the exe folder)
                 and the application settings settings.json (UI language)
  lang.rs      — UI language: string tables (RU is canonical, EN the
                 translation), language selection (env → settings.json →
                 Windows UI language) and external translation files
                 langs\<code>.json
  sync.rs      — the sync engine: local walk, UNC (SMB), FTP (suppaftp),
                 Progress::{Info,Step,Done} events through a Reporter
  lib.rs       — the core (models/storage/sync/runs/ipc/cli/autostart/
                 single_instance); the GUI modules (app, draft, main) are
                 NOT part of the library
  bin/bsctl.rs — the console entry point (the single-instance flag is off)
  cli.rs       — bsctl commands: argument parsing, job selection
                 (--id/--name), JSON input/output ("schema":1, password →
                 "***"), exit codes 0/1/2
  ipc.rs       — cross-process named Windows mutexes (CreateMutexW) +
                 a mandatory local std Mutex per name (see "Key
                 conventions")
  runs.rs      — runs.json: the run snapshot (heartbeat, progress,
                 outcomes) and the stop marker files in runs\stops\
Docs/          — documentation in English (architecture, guide, algorithms,
                 development)
installer/     — backup_scheduler.iss (Inno Setup 6) + build.ps1 (building
                 the installer)
deploy/        — release.ps1 (the release cycle: version → build →
                 artifacts → site → FTP) and deploy-site.ps1 (uploading
                 website\ over FTP)
.env_example   — the FTP access template for publishing; a filled .env does
                 not go into git
dist/          — installer artifacts (in .gitignore)
website/       — index.html (the page: English markup + the Russian
                 `i18n-ru` catalog and an RU/EN switch), llms.txt, docs.md +
                 docs/ and copies of EULA.txt/LICENSE (all of that is built
                 by website\build-site.ps1), media/ (screenshots), download/
                 (release binaries, in .gitignore)
EULA.txt       — the end-user agreement in English (UTF-8 with BOM, section
                 6 holds the full MIT text); shown in the setup wizard
LICENSE        — MIT
Planned.md     — the development plan
```


## Key conventions

- **GUI**: egui/eframe 0.29; captions only through `lang::t`/`lang::tf`
  (Russian and English); the Segoe UI font is loaded from `C:\Windows\Fonts`
  (correct Cyrillic).
- **UI language (v0.5)**: all user-facing strings live in `src/lang.rs`: `RU`
  is the canonical table (a key must exist there), `EN` the translation; the
  `en_table_covers_all_ru_keys` test stops the tables from drifting apart and
  `no_duplicate_keys_in_tables` from duplicating keys. A string is fetched by
  key through `lang::t("key")` or
  `lang::tf("key", &[("name", &value)])` (a `{name}` substitution), so the
  translation is available to the window, the synchronization worker threads and
  the console alike — the catalog is never passed through arguments. The process
  language order (`lang::init`, called in `main` of both executables):
  `BACKUP_SCHEDULER_LANG` → `settings.json` (`Settings::lang`) →
  `lang::system_lang()` (the Windows UI language). The switch is in the window
  header (`BackupApp::set_language`): it applies the language immediately and
  writes `settings.json`. An external translation —
  `%APPDATA%\BackupScheduler\langs\<code>.json` (a flat
  `{ "key": "string" }`): it overrides the built-in table and can be edited
  without a build. Not translated: `WINDOW_TITLE` (`FindWindowW` raises the
  window by it), the `Log` tab title, file names and JSON column names, exit
  codes. The `Task::last_summary` label is stored as is — in the language of the
  run that wrote it.
- **Languages in the repository**: all `*.md` documentation (`README.md`,
  `Docs/`, `Planned.md`, this file) and `EULA.txt` (the legal text the setup
  wizard shows) are English, and so are code comments and commit messages —
  their reader is either the person maintaining the code or the user of the
  published text. Interface strings go only through `lang.rs` (the Russian
  canonical table plus the English translation). What stays Russian because a
  user reads it there: the installer, whose `[Languages]` section still has a
  single Russian entry — until it grows an `en` entry, the Russian wizard shows
  an English license page. The `*.ps1` scripts (`installer`, `website`,
  `deploy`) still carry Russian comments and operator output: translating them
  is a separate task, while new comments in them are written in English like the
  rest of the code.
- **Comments in the code** are in English (their reader is the person editing
  the code), and user-facing strings are only `lang.rs` keys. The exception is
  `STOP_MESSAGE` (`sync.rs`): it is a service sentinel compared by `app.rs` and
  `cli.rs` (the run label text and `last_summary` are not translated on screen).
  In the UI and the console a stop is shown by the `run.stopped` / `log.stopped`
  keys, so changing the sentinel's English text is safe. For the same reason the
  substring `"уже"` in `sync::connect_smb_share` stays: it is matched against
  the output of `net use`, not against our string.
- **The language of the site page** (`website/index.html`, v0.5): ONE file for
  two languages — the markup is English (`lang="en"`; that is what a crawler and
  a visitor without JavaScript see), the Russian text lives in the inline block
  `<script type="application/json" id="i18n-ru">` and is applied on the fly. The
  key goes into an attribute: `data-i18n` (text), `data-i18n-html` (a value with
  inline `<b>`/`<code>`/`<a>` — such values are written only by a human in this
  file, there is no user data here), `data-i18n-alt` / `-aria` / `-content` /
  `-title` (attributes). The language order is the application's: `?lang=ru|en` →
  `localStorage` (`backup-scheduler-lang`) → the browser language; the switch is
  `#lang-switch` in the header and its label is always named in the language it
  switches to (that is not a translation string). Do not create a second copy of
  the page (`index.ru.html` etc.): the markup, the links and the download buttons
  must live in one place. `website\build-site.ps1` watches the key coverage — the
  site counterpart of the `en_table_covers_all_ru_keys` test. Everything the page
  links to is English (`EULA.txt` included since 0.4.1), so no link carries a
  language hint; the tag-parity check still tolerates a
  `<span class="rus">…</span>` marker should one be needed again.
- **Relative paths** inside a file tree always use `/`; for the Windows FS
  `Path::join` does the conversion.
- **User data**: `tasks.json` lives in `%APPDATA%\BackupScheduler`
  (`storage::data_dir`), not next to the exe — otherwise an installation into
  `Program Files` loses write permission. `storage::migrate_legacy` copies the
  old file from the exe folder once (do not delete the original). If `APPDATA`
  is unavailable — the fallback is the exe directory (portable mode).
- **SMB is implemented over UNC** `\\host\share` + `std::fs`; authorization —
  `net use` (CREATE_NO_WINDOW). Do not add third-party SMB crates without need.
- **FTP**: the `suppaftp = "6"` crate (synchronous API: `FtpStream::connect`,
  `login`, `cwd`, `list`, `size`, `rm`, `rmdir`, `rename`, `retr_as_stream`,
  `put_file`). LIST is parsed by `parse_list_name` (Unix format).
- **Threads**: a run starts from `spawn_worker` (shared by the "Run" button and
  the scheduler); in the UI — `UiMsg::{Progress, Started, TrayMenu}` through
  `std::sync::mpsc` + `ctx.request_repaint()`. Do not block the UI thread. State
  shared between threads is `Arc<Mutex<HashMap<..>>>`: `cancels` (cancellation
  flags), `schedule` (the `SchedEntry { task, next_due, catchup }` snapshot) and
  `retries` (the retry queue `RetryEntry { task, attempt, due }`).

- **Progress**: `Progress::Info` (log lines) is always sent;
  `Progress::Step { done, total, copied }` only when `Task::show_progress_bar` is
  set (a checkbox in the form), otherwise the traffic and repaints per file slow
  down large runs. Without the checkbox `request_repaint()` is throttled (~8/s),
  `Done` is always immediate.
- **Tabs** ("Tasks" / "Log") are assembled by hand from `ui.selectable_value`:
  egui 0.29 has no `TabPanel` (it moved to `egui_dock`).
- **Cancelling a run**: `spawn_worker` creates an `Arc<AtomicBool>` and stores it
  in `BackupApp::cancels`; `sync::run_sync(task, &cancel, report)` checks it
  through `check_cancel()` in the walks and before every file, returning
  `Err(STOP_MESSAGE)`. Every new loop in the engine must check the flag. The job
  table has a "⏹ Stop" button.
- **Schedule plumbing**: the `Schedule`/`ScheduleKind` model (models.rs) with
  `validate()`, `next_run(after)` (strictly later than `after`) and
  `short_label()`; the `Task::schedule` field has `#[serde(default)]`. The
  `spawn_scheduler` thread compares `now` with `next_due` and **itself** starts
  the run (so the schedule works from the tray too), the UI only receives
  `UiMsg::Started { note }`. The snapshot is recomputed from `persist()`; a live
  run is not duplicated (the job is busy in `cancels`).
- **Schedule policies (v0.3)** — all with `#[serde(default)]`, the defaults
  repeat v0.2 behaviour: `on_missed` (`Skip`/`RunOnceOnStart`; a catch-up is
  queued by `BackupApp::queue_missed_runs` at startup and the record is marked
  `catchup`), `on_busy` (`Postpone`/`Skip` — a branch in `spawn_scheduler`),
  `retries` + `retry_after_minutes`. The computations are pure model functions
  (`Schedule::missed_slot`, `Schedule::retry_plan`) covered by tests. **Retries
  are planned by the worker thread** (it sees `Progress::Done`), and the
  scheduler only executes the `retries` queue: with a hidden window `update()`
  and `process_events` never run, so retry bookkeeping must not depend on the
  UI. A stop (`STOP_MESSAGE`) is not retried; a manual run and deleting a job
  clear the queue.
- **Last run outcomes**: `Task::{last_run, last_ok, last_summary}` (`last_run` is
  a `%d.%m.%Y %H:%M` string, `STAMP_FORMAT`). They are written in `mark_started`
  (the start date, the old outcome is reset) and in `process_events` on `Done`,
  then `persist()`. `BackupApp::new` initializes `statuses` from them. The job
  form does not have these fields, so `apply_draft` must carry them over from the
  existing job (`TaskDraft::build` returns `None`).
- **Encodings**: `installer\backup_scheduler.iss` and `EULA.txt` are UTF-8 **with
  BOM** (Inno Setup otherwise breaks Cyrillic). `website\llms.txt`,
  `website\docs.md` and `website\index.html` are UTF-8 **without BOM**.
  `website\docs.md`, `website\docs\*` and the copies of `website\EULA.txt` /
  `website\LICENSE` are generated by `website\build-site.ps1` — do not edit them
  by hand. The script itself (like any `.ps1` containing Cyrillic) must stay
  UTF-8 **with BOM**: PowerShell 5.1 otherwise reads it as ANSI and breaks
  parsing.

- **Tray and closing the window**: eframe 0.29's `App` has no `on_close_event` —
  in `update()` check `close_requested()` and answer
  `ViewportCommand::CancelClose` + `Visible(false)`. Menu events are read by a
  separate thread (`MenuEvent::receiver().recv()`), `exiting` coordinates the
  exit. **Important**: with a hidden window there are no frames, so "Open" calls
  Win32 `ShowWindow` (`show_main_window`), and a worker thread removes its own
  flag from `cancels` and trims `Progress::Info` when the channel overflows. The
  window title is `app::WINDOW_TITLE`, which is used to find the HWND.
- **Autostart**: only the `autostart::is_enabled/set_enabled` functions
  (`reg.exe` + CREATE_NO_WINDOW, the `BackupScheduler` value in
  `HKCU\...\CurrentVersion\Run`); do not add registry crates.
- **Single instance**: `single_instance::acquire()` — the very first operation of
  `main`, and the holder (`_single_instance`) must live until `main` ends. The
  implementation is a named mutex `Local\BackupScheduler.SingleInstance`
  (`CreateMutexW`, `windows-sys`; features `Win32_Foundation`, `Win32_Security`,
  `Win32_System_Threading`). On refusal the second process raises the first
  window (`raise_existing_window`: `FindWindowW` by `app::WINDOW_TITLE`, without
  an owner check — the window belongs to another process) or shows a
  `MessageBoxW`, and exits with code 0. Do not use lock files: a mutex disappears
  with the process.
- The job status column shows only the status and (optionally) a progress bar;
  file names are shown only on the `Log` tab.
- Second-long crashes from `unwrap` are unacceptable in execution paths: the
  engine returns `Result<_, String>`.
- **Shared work of the GUI and `bsctl` (v0.4)**: the files in the data directory
  (`tasks.json`, `runs.json`, `runs\stops\<uuid>.stop`) are read and written by
  both processes. Rules: any edit of `tasks.json` goes only through
  `storage::edit_tasks` (it takes the `BackupScheduler.Tasks` lock and writes
  atomically); an active run is registered by `runs::ActiveRun::start` (the GUI
  uses source `"gui"`, the console `"cli"`) and updated through `update`/`finish`;
  the heartbeat thread writes the record every `HEARTBEAT_SAVE` and turns a stop
  file into the owner's `cancel` flag (checked by `sync::check_cancel`). A record
  counts as active while its heartbeat is fresher than `STALE_AFTER_SECS` — so a
  killed or hung process does not block a job forever. Restarting a busy job is
  forbidden for both processes (`runs::active`). A named Windows mutex **is
  granted again to the same thread** (it is reentrant within the process), so in
  `ipc.rs` a `std::sync::Mutex` on the same name (`lock_local`) is taken before
  the cross-process lock — otherwise two threads of one process "do not
  interfere" and write over each other. `bsctl` does not take the single-instance
  mutex.
- **Console and `bsctl` exit codes**: parsing and execution are separated
  (`cli::parse` → `cli::run_with(args, stdin, out, err)` — tests call it
  directly), the codes are `EXIT_OK` / `EXIT_FAILED` / `EXIT_USAGE` (see
  `--help`). Help, JSON errors and `list` are printed in English: the console
  always pins `Lang::En` (`src\bin\bsctl.rs`) so scripts and agents get stable
  output regardless of the window's language, while engine strings
  (`sync`/`runs`) still go through the same `lang`. Output must fit in ~100
  console columns. Never add passwords to arguments — only
  `--password-src-stdin`/`--password-dst-stdin` (they require `--file`, because
  JSON is also read from stdin); a non-empty password in output is `***`
  (`cli::redacted`). Input JSON tolerates a BOM (PowerShell writes one).

## Commits

- The commit message is in English: so the history reads well for the people who
  read the code (code comments are in English too; the site page follows the same
  rule — English markup with a Russian catalog).
- The first line is imperative and at most 72 characters:
  `i18n: add English UI strings and a language switch`,
  `sync: stop comparing run summaries with localized text`.
- The prefix before the colon is the area: `sync`, `cli`, `storage`, `i18n`,
  `installer`, `website`, `deploy`, `docs`, `release`. If the change touches
  release versions, the first line is `release: v0.4.0` and the tag is the same.
- What and why go into the body; references to `Planned.md` items are welcome.
- `git tag -a` messages are in English as well.

## Commands

```powershell
cargo check --all-targets   # a quick type check
cargo test                  # unit tests (sync, storage, models, autostart)
cargo clippy --all-targets  # the linter (must stay warning-free)
cargo build --release       # the release build
cargo build --bin bsctl     # only the console (target\debug\bsctl.exe)
target\debug\bsctl.exe task list --json    # a quick console check
powershell -ExecutionPolicy Bypass -File installer\build.ps1   # installer into dist\
powershell -ExecutionPolicy Bypass -File website\build-site.ps1  # docs.md, docs\, licenses, link check
powershell -ExecutionPolicy Bypass -File deploy\release.ps1 -SetVersion 0.4.0   # release end to end (needs .env)
powershell -ExecutionPolicy Bypass -File deploy\deploy-site.ps1 -Probe          # only check FTP access
```

If `cargo` is not in PATH: `$env:Path += ";$env:USERPROFILE\.cargo\bin"`.

## Frequent tasks

- **A new interface string**: add the key to `RU` and `EN` (`src/lang.rs`) and
  reference it through `lang::t("key")` /
  `lang::tf("key", &[("name", &value)])`. The Russian table is canonical:
  without a translation in `EN` the `en_table_covers_all_ru_keys` test fails. A
  phrase is never glued together from pieces in one language — that would make
  the word order of the other language impossible; use `{name}` for variable
  parts.
- **A new string on the site**: edit `website\index.html` — the English text
  right in the markup, the Russian one for the same element as a key in the
  `#i18n-ru` dictionary (`data-i18n="key"`, for text with `<code>`/`<a>` —
  `data-i18n-html`, for `alt`/`aria-label`/`title`/`content` —
  `data-i18n-alt|-aria|-title|-content`). The keys must match in both directions,
  otherwise `website\build-site.ps1` exits with code 1. Write a link inside a
  Russian HTML insert in single quotes (`href='EULA.txt'`) — otherwise the link
  check does not see it. Do not insert the version into the page text by hand:
  `deploy\release.ps1` keeps it in sync (the anchors "version …" and "версия …").
- **A new algorithm**: add a variant to `SyncAlgorithm` (models.rs), handle it in
  `do_sync` (sync.rs), add a caption to `algo_short` (app.rs) and to the form's
  radio buttons (draft.rs picks up `SyncAlgorithm::ALL` automatically).
- **A new endpoint type**: extend `Endpoint` + every `match` in sync.rs,
  `DraftEndpoint` in draft.rs; `storage` needs no change (serde tag).
- **A new schedule type**: a `ScheduleKind` variant + handling in
  `Schedule::validate` and `Schedule::next_run` (models.rs); the form's radio
  buttons and the scheduler thread pick up `ScheduleKind::ALL` themselves.
- **A new scheduler behaviour setting** (like `on_missed`/`on_busy`): an enum
  with `#[derive(Default)]` + an `ALL` constant and `label()` in models.rs, a
  `Schedule` field with `#[serde(default)]` (the default = the previous
  behaviour), the draft indexes (`schedule_*` in `Default`/`from_task`/
  `build_schedule`) and the execution branch in `spawn_scheduler`/
  `queue_missed_runs` — not in `process_events`.
- **A new tray menu item**: an id constant + a `MenuItem` in `build_tray`
  (app.rs), handling in `spawn_tray_events` and `BackupApp::on_tray_menu`.
- **A new `Task` field**: always `#[serde(default)]` (old `tasks.json` files
  exist), plus a field in `TaskDraft` (`Default`, `from_task`, `build`). If the
  field is **not** part of the form (like `last_run`/`last_ok`/`last_summary`),
  `build` returns `None`/a default and `apply_draft` must carry the value over
  from the edited job — otherwise it is lost on the first edit.
- **A new progress event**: a variant in `Progress` (sync.rs), sending through
  `Reporter`, handling in `process_events` and output in `tasks_table` /
  `log_view` / `log_tab_title` (app.rs).
- **A new `bsctl` command**: a `Command` variant (cli.rs) + its parsing in
  `cli::parse` (a command is accepted with and without the `task` prefix), the
  execution in a `cmd_*` function, the text in `HELP_BODY` (with the example and
  the exit code there). Codes only from the `EXIT_*` constants; machine-readable
  output must carry `"schema"`. The detailed walkthrough is the "The `bsctl`
  console (v0.4)" section of `Docs\development.md`.
- **A new release**: `deploy\release.ps1 -SetVersion <version>` — it updates
  `Cargo.toml` (the source of the version) and every version mention in
  `README.md`, `EULA.txt`, `website\index.html`, `website\llms.txt`, builds the
  installer and the portable ZIP, puts them into `website\download\` and uploads
  the site to FTP (credentials in `.env`). Do not edit the versions in those
  files by hand and do not create a "stable" link like `latest`: artifact names
  always carry the version.
- **A new location on the server / a different host**: only `.env` changes
  (`FTP_SERVER`, `FTP_PATH`); do not bake the domain or paths into the site files
  or the scripts.

## Testing

Unit tests in `src/sync.rs`: versioned names, the LIST parser, `Reporter`
(progress steps only when the progress bar is enabled), an end-to-end `run_sync`
over two temporary local directories, and stopping on the cancellation flag
(`STOP_MESSAGE`).
Unit tests in `src/storage.rs`: `migrate_legacy_*` — copying the old `tasks.json`
into the new directory, not interfering when the new file already exists, and no
side effects without an old file (tested on temporary directories, without
touching the real `%APPDATA%`).
Unit tests in `src/models.rs`: compatibility of an old `tasks.json` without the
`schedule` field and without the new fields (`schedule_v02_fields_*`,
`task_without_last_run_fields_*`), a serde roundtrip of a schedule and a job,
validation of the time/days/interval and the retries
(`validate_rejects_bad_retry_settings`), computing `next_run` (daily, by weekdays,
interval), finding a missed moment (`missed_slot_*`) and planning retries
(`retry_plan_*`).
In `src/autostart.rs` only the autostart command format is tested — the registry
is not touched.
Unit tests in `src/lang.rs`: the language codes, coverage of every Russian key by
the English table, no duplicate keys, switching the language, the `{name}`
substitution, overriding strings by a `langs\<code>.json` file (and ignoring a
corrupted one), the priority of `BACKUP_SCHEDULER_LANG` over `settings.json`. The
language catalog is global process state, so the tests restore the language in
`Drop`.
Unit tests in `src/single_instance.rs`: taking a mutex of the same name twice
fails, after releasing it the acquisition succeeds again, names do not interfere
(real runs of two processes are not started).
UI scenarios (the tray: the cross hides the window, "Exit" terminates the
process; the "Autostart" switch = the value in `HKCU\...\Run`) — manually, via
`cargo run`. v0.3 scenarios: run a job, close and reopen the application — the
date, status and outcome are saved; shrink the window to the minimum — the
"Actions" column buttons are reachable by horizontal scrolling; a job with "Catch
up once" runs at startup; a run with errors and retries enabled makes exactly
`retries` attempts with the chosen pause (check the log), and stopping it does
not trigger retries.
Encodings are checked byte-wise: the first bytes of the `.iss` and `EULA.txt` are
`EF BB BF`, and `website\llms.txt`, `website\docs.md` and `website\index.html`
must have no BOM (`[IO.File]::ReadAllBytes($p)[0..2]`).
FTP/SMB integration is checked on a real server; the installer — through a quiet
installation:
`dist\...-setup.exe /CURRENTUSER /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`,
then the uninstallation `unins000.exe /VERYSILENT` (the `[Code]` prompts are not
shown in quiet mode).

## Do not

- Do not break the Cyrillic in the interface and do not add user-facing strings
  outside `lang.rs`: text without a key and a translation makes no sense when the
  language is English.
- Do not change the `tasks.json` format without a migration (users have existing
  files).
- Do not move `tasks.json` back next to the exe and do not delete the legacy
  copy: in the "for all users" mode (Program Files) the application cannot write
  there, and deleting the old file leaves the user no way back.
- Do not change `AppId` in `installer\backup_scheduler.iss` and do not move the
  `.iss` from UTF-8 with BOM to another encoding — that breaks updating existing
  installations and the Cyrillic in the installer UI. For the same reason
  `EULA.txt` (it is the `LicenseFile`) must stay UTF-8 **with BOM**: without it
  Inno Setup reads the license page as ANSI (the text itself has been English
  since 0.4.1).
- Do not rewrite sync.rs to async unless it is really necessary.
- Do not edit `website\docs.md`, `website\docs\` and the copies of
  `website\EULA.txt` / `website\LICENSE` by hand — `website\build-site.ps1`
  generates all of them from `README.md`, `Docs\` and the root texts; edit the
  sources and rerun the script.
- Do not publish the site without running `website\build-site.ps1`: it also
  checks that every relative `index.html` link leads to an existing file and that
  `website\download\` holds the artifacts of the required version (otherwise exit
  1). Uploading is done only by `deploy\deploy-site.ps1` (it runs the check
  itself).
- Do not put FTP credentials into code, examples or comments: the only source is
  `.env` (in `.gitignore`), the template is `.env_example`. Do not print
  `FTP_PASSWORD` in script output or pass it on a command line (curl gets it
  through `--config -` from stdin). Do not put `.env` passwords into messages,
  logs or documentation examples.
- Do not delete artifacts of old versions on the server without an explicit
  instruction: external reviews may link to them (only `-PruneOld` removes them).
- Do not copy the license text into several places: the canonical texts are
  `LICENSE` (MIT) and `EULA.txt` (English since 0.4.1, with MIT in section 6); the
  README, the site and the "About" window carry only short retellings with links,
  and the copies in `website\` are created by the script.
