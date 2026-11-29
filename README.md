# Backup Scheduler

A Windows GUI application written in Rust for creating and running directory
backup jobs.

> **Ready-to-run build** — on the project site: <https://bs.osipyan.ru/>.
> There you also find the installer `BackupScheduler-0.4.0-setup.exe` and the
> portable archive `BackupScheduler-0.4.0-portable-x64.zip` (Windows 10/11,
> x64). Source code, changelog and open tasks:
> <https://github.com/zxspectrum128k/backup-scheduler>.

## Features

- **Jobs**: source → destination, persisted between runs in `tasks.json`.
- **Endpoint types** (for both source and destination):
  - a local directory (for example `D:\Documents`);
  - an FTP server + a path on it (host, port, user/password);
  - a Samba server (SMB) + a path (`\\host\share\path`, authorized via `net use`).
- **Sync algorithms**:
  1. *Clean and copy* — delete all old files in the destination, then copy
     everything from the source;
  2. *Overwrite* — overwrite all old files in the destination;
  3. *Append with versions* — add new files, keeping old versions (renamed with
     a timestamp) when file sizes differ; files of identical size are skipped.
- A **“▶ Run”** button next to every job; execution runs in a background thread
  with live progress and a **“⏹ Stop”** button.
- **Progress and log**:
  - a progress bar counting processed files — enabled by the “Show progress
    bar” checkbox in the job settings (it can slow down copying of very large
    directories);
  - a separate **Log** tab with the detailed copy log; while a job runs its
    caption changes to `Log (N)`, where `N` is the number of files copied.
- **Scheduled runs** (a job setting): daily at HH:MM, every N minutes, or on
  selected weekdays; works also when the window is minimized to the system
    tray. Behaviour in edge cases is configurable as well:
  - a missed run (the moment passed while the program was closed or the PC was
    asleep) — skip it, or catch up once when the program starts;
  - if the job is still running — postpone the start by a minute or skip it;
  - retries after an error: up to 10 attempts with a pause in minutes (a run
    stopped with “⏹ Stop” is not retried).
- The **“Last run”** column keeps the date, the result and the outcome of the
  run (`%d.%m.%Y %H:%M`) in `tasks.json` — the information survives closing
  the application.
- **Minimize to tray**: the window's cross does not terminate the program — an
  icon stays in the system tray with an “Open” / “Exit” menu.
- **Single instance**: starting the program again does not create a copy, it
  shows the existing window (including one hidden in the tray). Otherwise two
  processes would write to the same `tasks.json` and duplicate scheduled runs.
- **Start with Windows** — a switch in the window header (registry, the current
  user's `Run` key).
- **Console control** — `bsctl.exe` next to the program: list, create, edit,
  delete, run, stop and monitor jobs. Built for scripts and AI agents: `--json`
  with a `schema` field, exit codes and `--follow` streaming log lines. Details
  in the “Console control (bsctl)” section below.
- **ℹ About** — version, authorship, path to the job file and a short license
  notice (“as is”, no warranty).

## Installation

Use the ready installer — `dist\BackupScheduler-<version>-setup.exe` (or the
file from the site's download section). When launched it first shows the
**end-user license agreement** (`EULA.txt`, a page that must be accepted), then
offers to choose the installation mode:

- **“for all users”** — installs into `Program Files` (administrator rights
  required);
- **“only for me”** — installs into `%LOCALAPPDATA%\Programs` (no administrator
  rights needed).

Plus checkboxes for a desktop shortcut and “start when I sign in to Windows”.
A Start-menu shortcut is always created; removal goes through “Apps &
features”. A copy of `EULA.txt` stays in the program folder so the terms can be
re-read.

In both modes jobs are stored in the user profile
(`%APPDATA%\BackupScheduler\tasks.json`), not in the program folder, so they
work without administrator rights and survive a reinstall. If an old version
had a `tasks.json` next to its exe, it is copied to `%APPDATA%` once, on the
first start.

Build the installer:

```powershell
powershell -ExecutionPolicy Bypass -File installer\build.ps1
```

Requires [Inno Setup 6](https://jrsoftware.org/isinfo.php)
(`winget install --id JRSoftware.InnoSetup -e`). The `-Zip` flag additionally
builds the portable archive, `-SkipBuild` rebuilds only the installer.

The full release cycle — the version in every file, the build, artifacts in
`website\download\`, the documentation check and uploading the site to FTP — in
one command (`powershell -ExecutionPolicy Bypass -File deploy\release.ps1
-SetVersion <version>`, credentials in `.env`): see
[Docs/development.md](Docs/development.md).

## Build and run

Requires Rust (stable toolchain `x86_64-pc-windows-msvc`) and Visual Studio
Build Tools (the “Desktop development with C++” workload) for the MSVC linker.

```powershell
cargo run              # debug run
cargo build --release  # release exe: target\release\backup_scheduler.exe
cargo test             # unit tests
```

## Console control (bsctl)

Next to `backup_scheduler.exe` (in the installer and in the portable archive)
sits `bsctl.exe` — a console utility for scripts and AI agents. It works with
the same `tasks.json` and the same locks as the GUI, but never raises a window
and never shows a dialog.

```powershell
bsctl task list                           # id, endpoints, algorithm, last run and its outcome
bsctl task list --json                    # the same, machine-readable: {"schema":1,"tasks":[…]}
bsctl task add --file task.json           # create a job from JSON
type task.json | bsctl task add           # the same through a pipe (stdin)
bsctl task edit --name "Photos" --file patch.json   # edit via a JSON overlay (only the keys you give)
bsctl task run --name "Photos"            # run and wait for the outcome
bsctl task run --id <uuid> --json         # the run itself: one JSON object per line
bsctl task status --name "Photos" --follow  # state once a second until the run ends
bsctl task stop --name "Photos"           # stop a run, including one started from the GUI
bsctl task rm --id <uuid>
bsctl --help                              # full help, --version — the version
```

A job is addressed with `--id <uuid>` or `--name <name>` (name lookup is
case-insensitive and compares by Unicode, so a name typed in a different case is
still found); if a name matches several jobs, that is an error rather than a
guess. Secrets are never taken as arguments: `--password-src-stdin` and
`--password-dst-stdin` read the password as a line from stdin — otherwise it
would stay in the shell history and in the process list. Since the JSON also
comes from stdin, a stdin password is available only together with
`--file <path>`; in output the password is shown as `"***"`.

Exit codes: `0` — success (for `stop`, also when there is nothing to stop),
`1` — the run ended with an error or was stopped, or an I/O error, `2` — bad
arguments, no such job, an ambiguous name, or JSON that fails job validation. The
GUI reloads `tasks.json`, so a console edit shows up in the table after a couple
of seconds (and the other way round); one job can run in only one process — the
second attempt (`run` from the console while the GUI is running it) is refused.

Two limitations are worth keeping in mind: scheduled jobs are started by the
application (window or tray), `bsctl` only changes the schedule settings; the
location of the job and run files can be overridden with the
`BACKUP_SCHEDULER_DATA_DIR` variable (default `%APPDATA%\BackupScheduler`).

## Documentation

| Document | Description |
|---|---|
| [Docs/architecture.md](Docs/architecture.md) | Architecture and modules |
| [Docs/user-guide.md](Docs/user-guide.md) | User guide |
| [Docs/sync-algorithms.md](Docs/sync-algorithms.md) | Semantics of the sync algorithms |
| [Docs/development.md](Docs/development.md) | Development, tests, conventions |
| [EULA.txt](EULA.txt) | End-user license agreement (Russian), includes the MIT text |
| [website/index.html](website/index.html) | Project page (English with a switch to Russian): downloads, clickable screenshots |
| [website/llms.txt](website/llms.txt) | Index for AI assistants |
| [website/docs.md](website/docs.md) | Full documentation in one file (built by `website\build-site.ps1`) |
| [website/docs/user-guide.md](website/docs/user-guide.md) | Per-topic documentation copies (also built by `build-site.ps1`) |

## Limitations

- Files are transferred through memory (fully buffered); streaming is planned
  for very large files.
- FTP without TLS (FTPS) — planned.
- The schedule works while the application is running (including in the tray):
  the program does not create its own Windows scheduler tasks.
- Autostart is configured for the current user (HKCU).

## License and liability

MIT (see [LICENSE](LICENSE)). The application is distributed **free of charge**
and provided **“as is”**, with no warranty of any kind; the author is not
liable for loss, corruption or unavailability of data. Details are in the
[end-user license agreement EULA.txt](EULA.txt) (in Russian; it includes the
full MIT text). The installer shows it on the license page, a copy of the file
is placed in the program folder, and a short notice is in the “About” window.

What this means in practice: the “Clean and copy” algorithm deletes the contents
of the destination, and the schedule can run jobs without your involvement —
check a job's settings with a trial run and keep a separate copy of important
data.
