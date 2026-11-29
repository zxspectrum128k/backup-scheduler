# User guide

## Starting the program

Install the program with `BackupScheduler-<version>-setup.exe` (choosing either
“for all users” or “only for me”) and start “Backup Scheduler” from the
Start menu, or simply run `backup_scheduler.exe` (for example `cargo run` from
the sources). The main window has a header with the **“➕ Add job”** button, the
**“ℹ About”** button and the **“Autostart”** switch, plus **two tabs** —
**“📋 Tasks”** (the job table) and **“Log”** (the detailed copy log).

## Creating a job

1. Press **“➕ Add job”**.
2. Give it a **name** (for example “Documents → FTP”).
3. Configure the **source** and the **destination**:
   - *Local directory* — a path, or the “Browse…” button;
   - *FTP server* — host, port (21 by default), user, password, path on the
     server (empty = the user's root);
   - *Samba server (SMB)* — host/IP, share name, user and password (empty = the
     current Windows credentials), a path inside the share.
4. Choose the **sync algorithm** (see below).
5. If needed, enable **“Show progress bar”** (the “Advanced” block) — details in
   the “Progress and log” section.
6. If needed, enable **“Scheduled run”** and pick the frequency — details in the
   “Scheduled runs” section.
7. “Save” — the job appears in the table and is stored in `tasks.json`.

## Running a job

Press **“▶ Run”** in the job's row. While the job runs, the button turns into
**“⏹ Stop”**, the status column shows the current state (⏳ and, if enabled, a
progress bar), and on completion — “✔ Done”, “✖ Error” or “⏹ Stopped” with the
statistics. Copied file names are not shown in the table; the detailed progress
is on the **Log** tab.

## Scheduled runs

The job form has a **“Scheduled run”** block. Tick **“Run automatically”** and
pick the frequency:

| Type | Fields | Example |
|---|---|---|
| Daily at | time `HH:MM` | every day at 03:30 |
| Every N minutes | interval in minutes | every 60 minutes |
| On weekdays at | days (Mon…Sun) and time `HH:MM` | Mon and Fri at 20:00 |

Notes:

- the job's row gets a caption like
  `⏱ daily at 03:30 · next: 29.11 03:30` — when the job runs next;
- the schedule is checked by a separate thread (about every 20 seconds), so the
  schedule keeps working when the window is **minimized to the tray**;
- the first run after the program starts is always planned ahead: if it is
  “daily at 03:30” and the app started at 09:00, the next run is tomorrow at
  03:30, not immediately (see “Missed run” below);
- after quitting the application (tray menu → “Exit”) the schedule stops
  working: for background operation use the tray or the Windows sign-in
  autostart;
- mistakes in the schedule (for example a `25:70` time, no weekday selected or
  too many retries) prevent saving the job — the form shows an explanation.

### Missed run

The scheduled moment may have passed while the application was closed or the
computer was asleep. In the “If the scheduled moment has passed…” block, choose:

- **Skip** (default) — nothing is started, the next run follows the schedule;
- **Catch up once when the application starts** — one run happens at startup
  (not one per missed moment). It is not considered a miss if the job already
  ran after that moment, and for an interval schedule — if it has never run at
  all.

In the table such a job shows `next: now` instead of the next run time.

### If the job is still running

By default a new scheduled run is not started in parallel with a running one: it
is postponed by a minute later (and again until the job is free). The
**“Skip this run”** option means that case simply moves to the next scheduled
moment.

### Retries after an error

By default, after a failure the job waits for the next scheduled run. You can
set the **number of retries** (up to 10) and the **pause in minutes**: if a run
ended with an error, the worker thread queues a retry and the scheduler thread
performs it after that pause. The log gets lines like
`retry 1 of 2 in 5 min` and `Retry 1 after an error`.

Details:

- retries work only for jobs with the schedule enabled (manual runs are not
  retried automatically);
- a run stopped with **“⏹ Stop”** is not an error and is not retried;
- a manual run (“▶ Run”) cancels this job's scheduled retries;
- if the job is still running when a retry is due, the retry moves by a minute.

## Tray and closing the window

The window cross does **not** terminate the program: the window is hidden and an
icon stays in the system tray. This is what keeps the schedule and running jobs
alive.

- **Open the window** — right-click (or click) the icon → “Open Backup Scheduler”;
- **Quit completely** — tray menu → “Exit” (the application shuts down properly
  and removes the icon);
- the log records minimizing, plus the number of jobs that are still running;
- if the icon cannot be created for some reason (for example the shell hides the
  notification area), the window closes normally — the program never “hangs”
  without a way out.

## Start with Windows

The **“Autostart”** switch in the window header enables starting the program
when you sign in to Windows, for the current user (the `BackupScheduler` value
in the `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` registry key). The
state is read at startup, so the switch reflects reality. The same effect comes
from the installer's “Start when I sign in to Windows” task (in the “for all
users” mode it writes to `HKLM`).

## Interface language

On the first start the language comes from the Windows UI language: on a Russian
system the interface is Russian. Switch it with the `Русский` / `English`
buttons at the right of the window header — the interface rebuilds immediately
and the choice is saved in `%APPDATA%\BackupScheduler\settings.json`. The console
`bsctl.exe` reads the same file (for a one-off override use the
`BACKUP_SCHEDULER_LANG=ru|en` environment variable).

A translation can also be fixed without updating the program: create the file
`%APPDATA%\BackupScheduler\langs\en.json` (or `ru.json`) with lines like

```json
{
  "table.name": "Name",
  "header.add_task": "➕ Add job"
}
```

Such lines take precedence over the built-in ones. If a key is missing from the
file, the built-in translation is used; if that is missing too, the Russian
caption is shown.

The window title, file names and the contents of `tasks.json` are not
translated: the program and scripts locate data by them.

## Console control (`bsctl.exe`)

`bsctl.exe` is installed next to `backup_scheduler.exe` — the same set of jobs,
only without a window. It is convenient from scripts, the Windows Task
Scheduler and assistants (Claude, ChatGPT): the command list is short and is
printed by `bsctl --help`.

```powershell
# what it does and which parameters it takes
bsctl --help
# jobs: id, name, endpoint types, algorithm, last run and its outcome
bsctl task list
# run by name (letter case and extra spaces in the name do not matter)
bsctl task run --name "Documents → FTP"
# the run state in machine-readable form
bsctl task status --name "Documents → FTP" --json
# stop a run (can be called from another console window)
bsctl task stop --name "Documents → FTP"
```

Jobs can be created and edited without a window — as a JSON object (`--file` or
through a pipe); passwords are read from stdin and appear in output as `"***"`:

```powershell
bsctl task add --file task.json
bsctl task edit --name "Documents → FTP" --file patch.json
type patch.json | bsctl task edit --name "Documents → FTP"
"password" | bsctl task edit --name "Documents → FTP" --file patch.json --password-dst-stdin
```

Errors are a single `Error: ...` line on stderr. Exit code: `0` — success (for
`stop`, also when there is nothing to stop), `1` — the run ended with an error or
was stopped, or a file could not be read or written, `2` — bad parameters, no such
job, a name that matches several jobs at once, or JSON that fails job validation.

The job schedule is still executed by the application (window or tray): `bsctl`
changes the schedule settings in the file but does not start jobs by the clock
itself.

## About

The **“ℹ About”** button shows the version, the author (arthur@osipyan.ru), the
mention of the AI assistant as co-author (the Qwen 3.8 Flash Next model), the
MIT license, a short license reminder (free of charge, “as is”, the user is
responsible for the data), the full path to the `tasks.json` file and, for an
installed program, also the path to the agreement file `EULA.txt`; next to it is
a “Copy author's e-mail” button.

## License and end-user agreement

The program is distributed free of charge under the MIT license and provided
“as is”, with no warranty of any kind. The full agreement text (in Russian) is
in `EULA.txt` (the same file is shown on the installer page and stays in the
program folder). The short version:

- the “Clean and copy” algorithm **deletes** the contents of the destination;
- the schedule can start jobs **without your involvement**;
- the user is responsible for data safety and for the job settings being
  correct: first check a job with a trial run on a small set of files.

## The “Last run” column

The job table shows the date and time of the last run (`28.11.2026 14:05`), and
under the status the outcome: the statistics (“copied: …, bytes: …”), the error
text, or “stopped”. This information is stored in `tasks.json`, so it is not
lost after closing the program — which matters for jobs the scheduler runs while
the window is in the tray. Before the first run the column shows “—” and the
status says “— never run”.

When a new run starts, the previous outcome is cleared so it cannot be confused
with the current execution.

## Narrow window

The job table scrolls both vertically and horizontally, and long paths are
truncated (the full path is in the hover tooltip). That is why even in the
minimum window (760 px) the buttons of the “Actions” column remain reachable.

## Progress and log

### Progress bar (a job setting)

In the job form, below the algorithm choice, there is a **“Show progress bar”**
checkbox with a warning about a possible slowdown. When it is enabled, the job's
row draws a progress bar `files processed / total` under the status:

- the denominator is the number of files found in the source;
- the numerator is how many files are already processed (copied, skipped, or
  replaced while keeping the old version);
- while running, the bar is animated; after completion it stays filled and shows
  the outcome of the last run;
- the list of copied files is not printed under the bar (it would make the table
  hard to read) — it is on the **Log** tab.

Progress is reported for every processed file and the window is repainted for
every such event — **on large directories an enabled progress bar can slow the
backup down**. The checkbox is off by default: without it the window refreshes
at most about 8 times a second and the run proceeds at its normal pace. The
copying itself is unaffected — files are copied the same way either way.

### The Log tab

The copy log lives on its own tab:

- when no jobs run, the tab is simply labeled **`Log`**;
- while a job runs, the label becomes **`Log (N)`**, where `N` is the number of
  files copied so far (summed over all running jobs);
- the log gets timestamped lines with the job name: the start, “found N files in
  the source”, clearing the destination and the number of deleted files,
  `Copying: <path>`, `Old version kept: …`, the final statistics or the error
  text;
- scrolling automatically sticks to the last line; at most the 2000 most recent
  entries are kept; the **“🧹 Clear”** button clears the log.

The log is written regardless of the progress-bar settings — detailed records
about every file are always written.

### Stopping a job

The **“⏹ Stop”** button (shown in the row of a running job) interrupts the run:

- the status immediately becomes “⏳ Stopping…”, and once the stop completes —
  “⏹ Stopped”;
- the request is checked between files and between directories, so a file whose
  transfer already began is finished completely, and the rest are not copied;
- the log gets a line `stopped by the user (processed N of M)`, and the progress
  bar stays at the value reached;
- the job can be started again — already copied files are skipped (algorithm 3)
  or overwritten (algorithms 1–2).

Deleting a job that is still running also sends a stop request.

## Sync algorithms

| # | Name | What it does |
|---|---|---|
| 1 | Clean and copy | Completely clears the destination, then copies everything from the source (a “from scratch” mirror) |
| 2 | Overwrite | Copies all source files, overwriting same-named ones in the destination; leaves extra destination files alone |
| 3 | Append with versions | New files are added; existing ones, when **sizes differ**, are kept by renaming `file.20261128-143000.txt` and replaced by the new ones; files of identical size are skipped |

## Editing and deleting

- **“✏”** — open the job form for editing.
- **“🗑”** — mark for deletion, then confirm with “Delete? Yes”.

## The job file

Jobs are stored in `%APPDATA%\BackupScheduler\tasks.json`
(usually `C:\Users\<name>\AppData\Roaming\BackupScheduler\tasks.json`). The
file can be moved between computers by copying it into the same folder. Note:
passwords are stored in plain text — do not publish the file in public
repositories.

Details:

- **every user has their own file**: jobs created under one account are not
  visible to another — this also holds for a “for all users” installation;
- if you still have an old portable copy with a `tasks.json` next to its exe,
  that file is **copied** into `%APPDATA%` on the first start (the original is
  not deleted);
- on uninstall the program asks whether to delete the saved jobs; by default —
  no;
- when installing into `Program Files` the file deliberately does not sit next
  to the exe: an ordinary user cannot write into the application folder.

## Common errors

| Message | Cause / fix |
|---|---|
| `FTP connect ...` | The server is unreachable, wrong host/port, firewall |
| `FTP login ...` | Wrong user/password |
| `net use ... 1326/1219` | Wrong SMB credentials or a session conflict (reconnect: `net use \\host\share /delete`) |
| `Source is not available: ...` | The directory does not exist, or there are no permissions |
