# Development

## Environment

- Windows 10/11 x64.
- Rust stable, the `x86_64-pc-windows-msvc` toolchain.
- Linking: Visual Studio Build Tools (“Desktop development with C++”) or another
  kit that provides `link.exe` and the SDK libraries.
- Checking the environment:

```powershell
cargo --version
cargo check
```

If `cargo` is not found:

```powershell
$env:Path += ";$env:USERPROFILE\.cargo\bin"
```

## Dependencies

| Crate | Purpose |
|---|---|
| `eframe` 0.29 | the window + immediate mode GUI (egui) |
| `serde`, `serde_json` | models and `tasks.json` |
| `chrono` | timestamps for versions and the log |
| `uuid` | job identifiers |
| `suppaftp` 6 | the FTP client (synchronous) |
| `rfd` | the system folder picker dialog |
| `tray-icon` 0.27 | the system tray icon and its menu (`muda` — the menu) |
| `windows-sys` 0.61 | only `ShowWindow`/`SetForegroundWindow`, to bring the window back from the tray |

Updating eframe/egui requires checking the `run_native`, `Frame` and font APIs.

## Build, tests, lint

```powershell
cargo check --all-targets
cargo test
cargo clippy --all-targets
cargo build --release
```

The release binary: `target\release\backup_scheduler.exe`
(in release the console is hidden by the `windows_subsystem` flag).

## Building the installer

Requires [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
winget install --id JRSoftware.InnoSetup -e    # in an elevated terminal without admin rights
powershell -ExecutionPolicy Bypass -File installer\build.ps1
```

The `installer\build.ps1` script runs `cargo build --release`, reads the version
from `Cargo.toml` and passes it to `iscc.exe /DMyAppVersion=…`, putting the
result in `dist\BackupScheduler-<version>-setup.exe`. The `-SkipBuild` flag
builds only the installer, `-Zip` additionally builds the portable archive.

Notes on `installer\backup_scheduler.iss`:

- **UTF-8 with BOM encoding** — without the BOM the Cyrillic in task
  descriptions and in the output name gets corrupted;
- `PrivilegesRequired=admin` + `PrivilegesRequiredOverridesAllowed=dialog` — the
  user picks the “for all users” / “only for me” mode; the `{autopf}`,
  `{autoprograms}`, `{autodesktop}` macros and the `HKA` registry root resolve
  according to the chosen mode (HKLM or HKCU). The value `Root: HK` is invalid —
  only `HKA` is used;
- `AppId` — a stable GUID, **it must not be changed** (Windows uses it to find
  the installation when updating and uninstalling);
- `AppPublisher` / `AppPublisherURL` (`mailto:arthur@osipyan.ru`) — the contact
  in “Apps & features”; `LicenseFile=..\EULA.txt` — the end-user agreement page
  in the setup wizard (section 6 of that file contains the full MIT text, so a
  separate `LICENSE` page is not needed). The application version comes from
  `Cargo.toml`, which also holds `authors` for the “About” window;
- `EULA.txt` is copied to `{app}` — the “About” window shows the path to it. The
  file itself **must be UTF-8 with BOM** (like the `.iss`): without a BOM Inno
  Setup treats it as ANSI and the Cyrillic on the agreement page turns into
  mojibake. BOM check: `[IO.File]::ReadAllBytes('EULA.txt')[0..2]` → `EF BB BF`;
- `[Code]` asks, on uninstall, about deleting `%APPDATA%\BackupScheduler` — the
  default is “No”, because in the “for all users” mode the uninstaller runs as
  the administrator and may be looking at the administrator's profile rather
  than the user whose jobs matter.

Silent installation for testing:
`Setup.exe /CURRENTUSER /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`
(the “for all users” mode — `/ALLUSERS`).

## The project website (`website/`)

A static page with no build step and no external dependencies: `index.html`
(description, screenshots, download buttons, the license section), `llms.txt`
(the index for AI assistants, the [llmstxt.org](https://llmstxt.org) format) and
the generated documentation files. The page references its files **relatively**
(`EULA.txt`, `LICENSE`, `docs.md`, `docs/...`, `download/...`), so all of them
must live in `website\` — otherwise the links are broken.

The page is bilingual yet **a single file** (a second copy is not allowed — the
markup, the links and the buttons would drift apart): the `index.html` markup is
English (`lang="en"` — what a crawler and a visitor without JavaScript see), and
the Russian text lives in the inline `<script type="application/json"
id="i18n-ru">` block that is applied on the fly. The scheme is the same the
application uses in `src\lang.rs`: a key plus two tables, only here the canonical
language is English. The language is chosen by `?lang=ru|en` → `localStorage`
(`backup-scheduler-lang`) → the browser language; the switch is `#lang-switch` in
the header. The markup marks strings with attributes: `data-i18n` (text),
`data-i18n-html` (a value containing inline `<b>`/`<code>`/`<a>`), `data-i18n-alt`,
`-aria`, `-content`, `-title` (attributes). Quotes inside the catalog's HTML
inserts are single ones, otherwise the link check would not see them.

Documentation is English: `README.md` and `Docs\*.md` are its source, and the
generated `docs.md` / `docs\` are English too. `EULA.txt` is English as well, so
no link on the page needs a language hint (the tag-parity check in
`build-site.ps1` still tolerates a `<span class="rus">…</span>` marker should one
ever be needed).

```powershell
powershell -ExecutionPolicy Bypass -File website\build-site.ps1
```

What the script does:

1. builds `docs.md` — the full documentation in one file from `README.md` and
   `Docs\user-guide.md` (the `user-guide` headings are demoted one level so the
   document has a single H1); relative links are rewritten for the site along
   the way: `](Docs/x.md)` → `](docs/x.md)`, `](website/x)` → `](x)`;
2. copies `Docs\*.md` into `website\docs\` (the same documents per topic);
3. copies `EULA.txt` and `LICENSE` into `website\` — the page's license section
   and `llms.txt` reference them;
4. checks the preparation: every relative link of `index.html` and of all the
   site's markdown files (so that nothing 404s), plus the presence of the
   `download\BackupScheduler-<version>-…` artifacts. Remarks are printed and the
   script exits with code 1;
5. guards the page translation: the `i18n-ru` catalog must parse as JSON, cover
   every `data-i18n*` key of the markup, contain no extra keys, match the
   English fragments tag-for-tag (`<code>`, `<a>`), and the markup itself must
   contain no Cyrillic outside the catalog (the switch label is excluded: it is
   named in the language it switches to). This is the site counterpart of the
   `en_table_covers_all_ru_keys` test.

The domain is deliberately never baked into the files: the page, the
documentation and `llms.txt` reference files by relative paths, so the
`website\` directory can be published to any host and any subdirectory without
edits. If an absolute URL is needed (canonical, `og:url`), the hosting or the
web server adds it.

The exception is **external** resources that do not depend on the host: the
repository `https://github.com/zxspectrum128k/backup-scheduler` (links in the
navigation, the “Installation” section, the `index.html` footer and in
`llms.txt`). The link check in `build-site.ps1` does not validate absolute
`http(s)` addresses — only relative paths, which must lead to an existing file.

There are two scripts on the page, both inline blocks at the end of
`index.html`. The first switches it to Russian (reads the `#i18n-ru` catalog,
picks the language by `?lang=` → `localStorage` → the browser language, updates
the `lang` attribute of `<html>` and the switch label) — without it the English
version remains. The second attaches a lightbox to the screenshots (clicking
`.shot-zoom` opens `<dialog id="lightbox">`, Esc and the cross close it). Both
are progressive enhancements: the links themselves point at files in `media\`, so
without JavaScript and without external libraries a screenshot still opens (in a
new tab), and there is simply no language switch. The paths come from the link's
`href` — the site address does not need to be added to the script.

`docs.md`, `docs\`, `website\EULA.txt`, `website\LICENSE` are build artifacts:
they must not be edited by hand (they would drift from the sources), only
regenerated by rerunning the script.

Before publishing:

1. the artifacts in `download\` named `BackupScheduler-<version>-setup.exe` and
   `BackupScheduler-<version>-portable-x64.zip` (built by
   `installer\build.ps1 -Zip`); binaries do not go into git (`.gitignore`);
2. screenshots live in `website\media\` (`main_windows.webp` — the main window,
   `add_new_task.webp` — the job form); when the interface changes they should
   be refreshed while keeping the names used in `index.html`;
3. make sure the hosting serves `.md` as text (`text/markdown`/`text/plain`)
   rather than offering it for download.

Encodings: the `.iss`, the root `EULA.txt` and **any `.ps1` containing Cyrillic**
— UTF-8 **with** BOM (PowerShell 5.1 reads a BOM-less file as ANSI and breaks
parsing); `llms.txt`, `docs.md`, `docs\*`, `index.html` and the license copies in
`website\` — UTF-8 **without** BOM.

## Release and FTP publication

Publishing means uploading the whole `website\` (together with `download\`) to
FTP hosting. So that the four steps (build → artifacts → versions in the text →
upload) are not done by hand, `deploy\` holds two scripts; both use only the
stock `curl.exe` shipped with Windows 10/11, no extra dependencies.

### Access (`.env`)

The connection parameters live in the `.env` file in the repository root. It
**does not go into git** (`.gitignore`), the `.env_example` template does:

```powershell
Copy-Item .env_example .env   # then fill in your own values
```

Required fields: `FTP_SERVER` (host, may be `host:port`, without the `ftp://`
scheme), `FTP_USER`, `FTP_PASSWORD`, `FTP_PATH` (the directory that receives the
contents of `website\`: the server ends up with `<FTP_PATH>/index.html`,
`<FTP_PATH>/download/…`). Optional: `FTP_PORT`, `FTP_TLS` (explicit FTPS /
AUTH TLS; with `FTP_PORT=990` — implicit FTPS), `FTP_PASSIVE`,
`FTP_TLS_INSECURE` (do not verify the certificate).

The password never reaches the command line: the script hands it to curl through
`--config -` from stdin. Before uploading, the script stops if `.env` was
accidentally added to the git index (`git rm --cached .env`).

### The main cycle — `deploy\release.ps1`

```powershell
.\deploy\release.ps1 -SetVersion 0.4.0        # a new release end to end
.\deploy\release.ps1                          # publish the current version
.\deploy\release.ps1 -SkipBuild               # artifacts are already built in dist\
.\deploy\release.ps1 -SkipUpload              # just build and check the site
.\deploy\release.ps1 -SetVersion 0.4.0 -DryRun  # show what would change
```

Steps (the order matters):

1. `-SetVersion` — the new version in `Cargo.toml`: it stays the single source of
   the version (`installer\build.ps1` takes the version from it too);
2. **synchronizing the version mentions** against `Cargo.toml` in `README.md`,
   `EULA.txt`, `website\index.html` (the `download/…` links, “version …” in the
   English markup and “версия …” in the Russian catalog, the `<code>` in the
   installation section, the footer in both languages) and `website\llms.txt`;
   then a control check that these files contain no reference to another
   version;
3. `installer\build.ps1 -Zip` → `dist\BackupScheduler-<version>-setup.exe` and
   `-portable-x64.zip` (the `-SkipBuild` flag);
4. copying both artifacts into `website\download\`;
5. `deploy\deploy-site.ps1` — the site check and the upload;
6. printing the commands for committing the release (`git commit`,
   `git tag v<version>`).

Encodings are preserved byte for byte: `EULA.txt` stays UTF-8 **with** BOM, the
site files stay UTF-8 **without** BOM. The version edits are regexes with a
lookbehind (`(?<=BackupScheduler-)…`, `(?<=version )…`, `(?<=версия )…`,
`(?<=file versions: )…`, `(?<=Backup Scheduler )…`), so only the version itself
is replaced and the text around it is untouched. The script updates the version
in `EULA.txt` but not the revision date — that is edited by hand when the
agreement's substance changes.

### Upload — `deploy\deploy-site.ps1`

```powershell
.\deploy\deploy-site.ps1                  # check + full upload
.\deploy\deploy-site.ps1 -Probe           # only check access (see below)
.\deploy\deploy-site.ps1 -DryRun          # the plan: files and URLs, no changes
.\deploy\deploy-site.ps1 -SkipChecks      # do not rebuild docs before uploading
.\deploy\deploy-site.ps1 -PruneOld        # remove artifacts of other versions on the server
.\deploy\deploy-site.ps1 -EnvFile D:\secrets\bs-production.env   # another access file
```

1. reads and validates `.env` (required fields, `.env` not in the git index);
2. runs `website\build-site.ps1` — it rebuilds `docs.md`, `docs\`, the license
   copies and checks the links and the presence of the `download\` artifacts;
   remarks = exit code 1 = the upload does not start;
3. uploads the files: first `download\`, then `docs\` and `media\`, and `index.html`
   and `llms.txt` last — so that the links to the new version appear when the
   files are already in place. Directories on the server are created by
   themselves (`--ftp-create-dirs`);
4. does not upload internal files: `download\README.md` and `build-site.ps1`
   (the `$Exclude` list);
5. verifies the result by listing `download\` — if the installer or the ZIP of
   the required version is not there, the script fails.

Artifacts of old versions on the server are **not deleted** (external links may
point at them) — only with `-PruneOld`, and only strictly by the
`BackupScheduler-<version>-(setup.exe|portable-x64.zip)` mask.

### Access check: `-Probe`

Before the first release (and after a password change) it is useful to check the
access without uploading anything:

```powershell
.\deploy\deploy-site.ps1 -Probe
```

The script lists `FTP_PATH`, reports whether `download`, `docs`, `media` and
`index.html` exist on the server, then uploads `.backup-scheduler-deploy-probe.tmp`,
deletes it and confirms the write permission. curl code `67` = `530` — the server
rejected the login/password (or it requires FTPS: `FTP_TLS=true`).

### Common problems

| What you see | What it means and what to do |
| --- | --- |
| `curl: (67) Access denied: 530` / `530 Login authentication failed` | Wrong `FTP_USER`/`FTP_PASSWORD`. Check the case and the keyboard layout; a hosting login is often of the form `user@domain` or has an account prefix. If the account is old — change the password in the control panel and update `.env`. |
| `530` only with `FTP_TLS=false`, while `FTP_TLS=true` logs in | The server requires encryption: keep `FTP_TLS=true`, and for a self-signed certificate add `FTP_TLS_INSECURE=true`. |
| `curl: (9) Remote directory not found` (or `550`) | Wrong `FTP_PATH`. Remember that the path is taken from the root of the FTP account, not from the root of the disk. |
| A timeout (`curl: (28)`) or “connection reset” | The server is unavailable, the port is blocked by a firewall, or there is a temporary block after a series of failed logins — wait and repeat `-Probe`. |
| The listing cannot be read (`curl: (5)`) while uploads work | Passive mode does not fit: `FTP_PASSIVE=false` (active mode requires open ports on the client side). |
| A handshake/certificate error over FTPS | A self-signed certificate: `FTP_TLS_INSECURE=true` (or `FTP_PORT=990` for implicit FTPS). |

Quick self-diagnosis without the script (the password does not appear on the
command line):

```powershell
'user = "LOGIN:PASSWORD"' | curl.exe --config - --silent --show-error --list-only ftp://HOST:21/PATH/
```

## How to add

### A sync algorithm
1. `models.rs`: a new `SyncAlgorithm` variant + a caption in `label()`.
2. `sync.rs`: a branch in `match task.algorithm` inside `do_sync`.
3. `app.rs`: a short caption in `algo_short`.
The form (`draft.rs`) uses `SyncAlgorithm::ALL` — the radio buttons appear on
their own.

### An endpoint type (for example SFTP)
1. `models.rs`: a new `Endpoint` variant (serde tag).
2. `sync.rs`: handle it in every `match` (list/read/write/delete/version).
3. `draft.rs`: a `DraftEndpoint.kind` variant, the form fields, `build()`,
   `from_endpoint`.

### A progress event / a display setting
1. `sync.rs`: a new variant in `enum Progress` (or a field of `Progress::Step`);
   send it through `Reporter` (`info()` / `step()`) so the centralized
   `done/total` bookkeeping is not lost.
2. `app.rs`: handle the event in `process_events`, update `TaskStatus` (`done` /
   `total` / `copied`) and the output (`tasks_table`, `log_view`,
   `log_tab_title`).
3. If the event is expensive — gate its sending on a job setting and throttle
   `ctx.request_repaint()` in `run_task`.
4. A new job setting: a field in `Task` always with `#[serde(default)]`
   (compatibility with old `tasks.json`) + a field/checkbox in `TaskDraft`
   (`Default`, `from_task`, `build`).

### A long operation with cancellation
The `Arc<AtomicBool>` flag is created in `run_task`, stored in
`BackupApp::cancels` and passed to `sync::run_sync(task, &cancel, report)`. Every
new worker loop in the engine must call `check_cancel(cancel)?` (on each file
processing iteration and on each directory of the walk); on cancellation it must
return `Err(STOP_MESSAGE.to_string())` so the UI shows “⏹ Stopped” rather than
“✖ Error”. The button in the table raises the flag (`Ordering::Relaxed`) and sets
`TaskStatus::stopping`.

### Scheduled runs (implemented)

- The model: `Schedule` + `ScheduleKind` in `models.rs` (`validate()` — a `HH:MM`
  time, a non-zero interval, a non-empty weekday list; `next_run(after)` — the
  nearest start strictly after `after`; `short_label()` — the row caption). The
  whole `Task::schedule` field is `#[serde(default)]`.
- The form: `TaskDraft::schedule_ui` + `build_schedule()`; the draft fields are
  `schedule_*` (the kind index, time/interval strings, a `Vec<usize>` of days).
- Execution: the `spawn_scheduler` thread (`app.rs`) ticking `SCHEDULER_TICK`; it
  starts a run **itself** via `spawn_worker` and sends `UiMsg::Started` to the UI.
  A new schedule type = a `ScheduleKind` variant + a branch in `next_run()` — the
  thread and the UI need no changes.
- The schedule snapshot (`SchedMap`) is refreshed from `persist()`; any new path
  that changes `self.tasks` must call `persist()` or `refresh_scheduler()`,
  otherwise the scheduler works with stale data.

### Tray, closing the window, exiting the application

- eframe 0.29 has **no** `App::on_close_event`; closing is cancelled in
  `update()`: `close_requested()` → `ViewportCommand::CancelClose`
  (+ `Visible(false)`). Bringing the window back is `Visible(true)` + `Focus`.
- In `tray-icon`, `MenuEvent`/`TrayIconEvent` are global channels: read either
  `try_recv()` in `update()`, or `recv()` in a separate thread. The second option
  was chosen so that “Exit” works with a hidden window. Both receivers must not
  be drained by two threads at once.
- The icon is created on the UI thread (`build_tray()` in `BackupApp::new`) —
  Windows needs a running window event loop; `Icon::from_rgba` takes its
  arguments in the order `(rgba, width, height)`.
- **With a hidden window there are no frames** (verified): `update()` is not
  called while the window is hidden, so `ViewportCommand::Visible` from the tray
  does not work — the window is shown through Win32
  `ShowWindow`/`SetForegroundWindow` (`show_main_window`, the `windows-sys`
  dependency). The window title must not be edited — that is how the window is
  found (`app::WINDOW_TITLE`).
- While the window is hidden the UI channel is not drained: the worker thread
  drops `Progress::Info` once its length exceeds `UI_CHANNEL_LIMIT` and always
  sends `Done`/`Step`. The cancellation flag is removed from `cancels` by **the
  worker thread itself** — otherwise the scheduler would consider the job busy
  until someone opens the window.
- The `exiting` flag (`Arc<AtomicBool>`) coordinates the exit: the UI sets it and
  closes the window; if the process has not finished within 2 s (hidden window,
  no frames), the tray thread calls `std::process::exit(0)` — job data is saved
  by that moment.
- If `build_tray()` returned `None` (a shell without a notification area),
  closing the window works as usual — the application must not stay alive
  without a way out.

### Autostart (registry)

`src/autostart.rs`: `is_enabled()` / `set_enabled(bool)` through `reg.exe`
(`query|add|delete HKCU\...\CurrentVersion\Run /v BackupScheduler`), the console
window hidden with `CREATE_NO_WINDOW`. Do not add registry crates.

### Single instance

`src/single_instance.rs`: `acquire()` creates the named mutex
`Local\BackupScheduler.SingleInstance` (`CreateMutexW`) and returns the holder;
`ERROR_ALREADY_EXISTS` → `None`. The call is the very first operation of `main`,
and the holder must live until its end (it is what keeps the mutex). The refusal
is handled in the same place: `raise_existing_window()` raises the window of the
running process, and if it does not exist yet — `notify_already_running()`
(`MessageBoxW`), after which `main` returns `Ok(())` and the process exits with
code 0.

Why a mutex rather than a lock file: it disappears with the process (a crash, a
kill from Task Manager), so a blocker is never “remembered”, and the check is
atomic — two simultaneous first starts cannot both pass. The `Local\` prefix
means terminal-session scope: different users of one machine do not interfere.

In `windows-sys` 0.61 `CreateMutexW` is gated by three features —
`Win32_System_Threading`, `Win32_Foundation` and `Win32_Security` (the parameter
type `SECURITY_ATTRIBUTES`); without the last one the function does not compile,
which is not obvious.

Manual check: run `cargo run` (or the installed application), then the same exe
again — no second window and no second tray icon appear, and the existing window
comes to the foreground (including one hidden in the tray).

## The `bsctl` console (v0.4)

A CLI for scripts and AI agents: `bsctl task list|add|edit|rm|run|stop|status`
(`bsctl --help` — the full help with the JSON format and the exit codes; commands
are accepted both with and without the `task` prefix). The application and the
utility work with one data directory — which is why who communicates with whom,
between processes, matters.

**Build target separation.** `src/lib.rs` is the library (model, storage,
engine, `runs`, `ipc`, `cli`), `src/main.rs` is the GUI (`backup_scheduler.exe`,
the `app` and `draft` modules are declared there too: they pull in eframe, the
tray and `rfd`), `src/bin/bsctl.rs` is the console (`bsctl.exe`). The reason is
not only the weight of eframe: the release GUI is built with
`windows_subsystem = "windows"` and would print to stdout “into the void”, and
`single_instance::acquire()` is needed only by the window. `bsctl` does **not**
take the single-instance mutex: it raises no windows, and the `ipc` locks protect
it from file races.

**The contract between processes.**

| Mechanism | What it protects |
|---|---|
| `ipc::acquire_tasks()` / `acquire_runs()` | the “read → modify → write” window over `tasks.json` and `runs.json` (named mutexes `Local\BackupScheduler.*Lock`) |
| `std::sync::Mutex` inside `ipc::acquire` | the same file against races between *threads of one* process: a Windows mutex is reentrant for its owning thread, so on its own it does not separate them |
| `runs::ActiveRun` + the heartbeat in `runs.json` | one run per job: the second process sees a fresh unfinished record and refuses; a killed process's record goes stale (`STALE_AFTER_SECS`) and does not block |
| `runs::request_stop` / `stop_requested` / `clear_stop` (the `stops\` directory) | stopping a run from another process: the worker thread checks the marker file alongside the cancellation flag |
| `storage::ENV_DATA_DIR` = `BACKUP_SCHEDULER_DATA_DIR` | overriding the data directory (tests, portable mode) |
| `app::sync_with_disk`, `DISK_POLL` = 2 s | the GUI sees console edits and console runs; `reload_tasks` compares contents and does not overwrite user input without changes |

**How to add a command.** 1) a `cli::Command` variant; 2) parsing in `cli::parse`
(a pure function, no side effects — which is why it is testable without starting a
process); 3) a `cmd_*` handler printing to the given `stdout`/`stderr` and
returning an exit code; 4) a line in `HELP_BODY`; 5) a test in `mod tests`
(`cmd(&[...], stdin)` already handles both JSON and exit codes). Do not add
secrets as arguments: only `--password-*-stdin`, and `***` in output
(`cli::redacted`).

**Manual check.** With the GUI open: `bsctl task add --file task.json` → the job
appears in the table within ~2 s; `bsctl task run --name "…"` → the window shows
the progress and a “⏹ Stop” button; “⏹” from the window stops the console run
(which exits with code 1), and vice versa — `bsctl task stop`. Then
`bsctl task list --json` and `bsctl task status --name "…" --follow`.

## Interface language and translations (v0.5)

- The single source of user-facing strings is `src\lang.rs`: the `RU` (canonical)
  and `EN` tables. Keys are dotted names by area (`table.name`, `run.stopped`,
  `sched.err.time`), variable parts of a text are `{name}`.
- How to get a string: `lang::t("key")` → `String`, or
  `lang::tf("key", &[("done", &n.to_string())]))` with a `{done}` substitution.
  The catalog is global (`OnceLock<RwLock<Catalog>>`), so the language reaches the
  window, the synchronization worker thread and the console alike — the language
  does not have to be passed as an argument.
- The process language is chosen by `lang::init()` in `main` of both executables.
  Order: `BACKUP_SCHEDULER_LANG` → `settings.json` (`Settings::lang`) →
  `lang::system_lang()` (`GetUserDefaultUILanguage`, Russian for `$0419`). The
  switch in the window header is `BackupApp::set_language`: it applies the
  language immediately and writes `settings.json` under the `ipc::acquire_settings`
  lock.
- External translations — `%APPDATA%\BackupScheduler\langs\ru.json` and `en.json`:
  a flat `{"key": "string"}`. They override the built-in table, so fixing a
  translation needs no rebuild; a corrupted file is ignored and the built-in
  strings remain.
- The invariants checked by the `src\lang.rs` tests: every key exists in `RU`, the
  same key exists in `EN`, there are no duplicates. An unknown key is printed as
  is — a missing string must be visible, not look like an empty space.
- Not translated: `WINDOW_TITLE` (`FindWindowW` raises the window of a second
  start by it), the `Log` tab title, file names, JSON fields and the `EXIT_*`
  codes.
- The console always prints in English: `src\bin\bsctl.rs` calls
  `lang::set(Lang::En)` right away, and the language is not switched back — the
  `Help` text and JSON errors are read by scripts and agents, which need a stable
  picture regardless of the window's language. There is deliberately no `--lang`
  flag.
- The site page is translated by its own catalog (`i18n-ru` in
  `website\index.html`); `src\lang.rs` does not reach the browser — see the “The
  project website” section.
- State texts must not be compared with translations: `sync::STOP_MESSAGE` stays
  an internal constant, and the “this run was stopped” signal in `spawn_worker` is
  passed separately from the outcome text.
- `Task::last_summary` is stored already translated: after a language switch old
  outcomes remain in the previous language (a known limitation, the plan is in
  `Planned.md`).

## Debugging

- The engine's log lines are visible on the **Log** tab; in a debug build the
  console is active (`windows_subsystem` only in release) — `eprintln!` goes
  there.
- FTP is convenient to test against `vsftpd`/FileZilla Server on localhost.
- SMB: `New-SmbShare` in PowerShell for a test share.

## Tests

```powershell
cargo test
```

Unit tests in `src/sync.rs`:
- `versioned_rel_*` — building old-version file names;
- `parses_unix_list_line_*`, `detects_directory_flag_position` — the FTP LIST
  parser;
- `reporter_sends_steps_when_progress_bar_enabled`,
  `reporter_is_silent_without_progress_bar` — `Reporter` sends `Progress::Step`
  only when the progress bar is enabled;
- `run_sync_emits_steps_only_with_progress_bar` — an end-to-end run over two
  temporary local directories: three progress steps with a correct `total`, zero
  steps with the progress bar off, the files actually copied;
- `run_sync_stops_on_cancel_flag` — with the cancellation flag raised the run
  ends with `Err(STOP_MESSAGE)` and no file is copied.

Unit tests in `src/storage.rs` (also on temporary directories):

- `migrate_legacy_copies_old_file` — the old `tasks.json` is copied into the new
  directory, the original is kept;
- `migrate_legacy_keeps_existing_new_file` — if the new file already exists, the
  migration does not overwrite it;
- `migrate_legacy_without_old_file_creates_nothing` — without an old file nothing
  is created.

Unit tests in `src/models.rs` (the schedule and `tasks.json` compatibility):

- `old_tasks_json_without_schedule_loads_disabled` — a file without the `schedule`
  field loads, the schedule is disabled;
- `schedule_v02_fields_default_to_previous_behaviour` — a schedule from a 0.2 file
  (no `on_missed`, `on_busy`, retries) gets defaults matching 0.2 behaviour;
- `task_without_last_run_fields_loads_empty` — a job without `last_run`,
  `last_ok`, `last_summary` loads (the fields are `None`) and passes a serde
  roundtrip with them filled;
- `schedule_roundtrip_keeps_fields` — a serde roundtrip of every field, including
  the new policies;
- `schedule_validates_time_and_days` — a `25:70` time, an empty weekday list and a
  zero interval are rejected, a disabled schedule is not validated;
- `validate_rejects_bad_retry_settings` — more than `MAX_RETRIES` retries and a
  pause of 0 (or more than a day) are rejected;
- `daily_next_run_is_tomorrow_when_time_passed`,
  `weekly_next_run_skips_unselected_days`,
  `interval_next_run_and_disabled_schedule` — computing the nearest start (the
  reference date 28.11.2026 is a Saturday);
- `missed_slot_finds_past_daily_time_only_once`,
  `missed_slot_for_weekly_and_interval` — finding a missed moment: “catch up” only
  if the job did not run after the slot, an interval catches up only after its
  first run;
- `retry_plan_respects_attempt_and_pause` — a retry only for an enabled schedule,
  attempts numbered from 1, an attempt greater than `retries` is rejected.

The test in `src/autostart.rs` checks only the autostart command format (quotes
and the absolute path): the registry is not modified from tests.

Manual check of the tray and autostart (`cargo run`): the cross hides the window,
the icon stays; “Open” brings the window back, “Exit” terminates the process
(`Get-Process backup_scheduler` is empty); the “Autostart” switch matches
`reg query HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v BackupScheduler`.

The real `%APPDATA%` is never touched by tests: the pure function
`migrate_legacy(legacy, target)` is what is verified.

Unit tests in `src/cli.rs` — the `cmd(&[arguments], stdin)` helper runs a command
through the same `cli::run_with` as `bsctl.exe` and returns the exit code, stdout
and stderr (no real process is spawned: parsing and execution are pure functions):

- `parse_reads_commands_in_both_spellings`, `parse_rejects_bad_arguments` —
  parsing all commands and errors (an extra argument, a non-UUID, `--id` together
  with `--name`);
- `help_and_version_are_printable`, `bad_arguments_print_help_and_usage_code` —
  the help fits into a console, bad arguments print it and return code 2;
- `add_then_list_hides_password`, `add_rejects_unknown_field_and_invalid_task` —
  creating a job from JSON, `"password":"***"` in the output, refusal on an
  unknown field and on an invalid job (the file is unchanged after a refusal);
- `payload_with_utf8_bom_is_accepted` — JSON with a UTF-8 byte-order mark (exactly
  what PowerShell 5.1 writes) is accepted rather than turned into
  “expected value at line 1 column 1”;
- `edit_merges_patch_by_keys`, `edit_refuses_other_id_and_unknown_name`,
  `rm_removes_and_reports` — editing by an overlay of top-level keys only, `id`
  cannot be changed, deletion and deleting twice;
- `ambiguous_name_is_reported` — a name matching several jobs is an error, not a
  guess (name comparison is Unicode, not ASCII);
- `password_from_stdin_requires_file_and_is_applied` — a stdin password is
  accepted only together with `--file` (otherwise stdin is busy with the JSON) and
  does not leak into the output;
- `status_and_stop_report_reality`, `run_refuses_when_run_is_active_elsewhere`,
  `unknown_task_is_usage_error_for_every_command` — the run state, refusing to
  start a job already running in another process, and one error text for an
  unknown job.

Unit tests in `src/runs.rs`: a record roundtrip and reading a “partial” JSON from
another version with defaults; heartbeat freshness decides whether a run is
active; the history is trimmed to `MAX_HISTORY` while an active run is kept;
`request_stop` → `stop_requested` → `clear_stop` work through the marker file in
`stops\`; `save`/`load` live under the data directory from `storage`.

Unit tests in `src/ipc.rs`: a held lock is not granted to a second acquirer, a
released one is, and `acquire_with_retry` on a held one returns an error naming
the file instead of a silent success.

Tests that touch the data files run **in a single thread**
(`.cargo\config.toml` → `RUST_TEST_THREADS = "1"`): the temporary directory is
attached through the `BACKUP_SCHEDULER_DATA_DIR` environment variable
(`storage::tests::temp_data` keeps it together with the global lock until the end
of the test), and an environment variable is shared by the whole process — in
parallel the tests would take it from each other, and a neighbouring test would
work sometimes with the live `%APPDATA%`, sometimes with someone else's temporary
directory.

## Conventions

- Code comments are in English (their reader is the person editing the code);
  interface strings go only through the `src\lang.rs` catalog (the canonical `RU`,
  the translation `EN`), and documentation in `*.md` is English too — see the
  “Languages in the repository” section of `AGENTS.md`. The user-facing text of
  the installer remains Russian; `EULA.txt`, which that installer shows, has been
  English since 0.4.1.
- `snake_case` functions, `PascalCase` types; public items carry `///`.
- Engine errors are human-readable `String`s with the operation's context.
- egui 0.29 has no `TabPanel` (it moved to `egui_dock`) — the tabs are assembled
  by hand: `ui.selectable_value(&mut self.tab, Tab::X, caption)` and a `match`.
- Long computations and I/O stay off the UI thread; into the UI thread only
  `mpsc` events + `ctx.request_repaint()`.
