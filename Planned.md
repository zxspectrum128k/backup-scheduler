# Planned — the development plan of Backup Scheduler

The list of planned improvements. Mark completed ones with `[x]`.

- [x] **Allow only one instance of the application** — done (v0.4)
      `src\single_instance.rs`: taking a named Windows mutex (`CreateMutexW`,
      the name `Local\BackupScheduler.SingleInstance`) — the very first operation
      of `main`. A repeated start does not create a duplicate: it shows the
      window of the already running process (including one hidden in the tray),
      and if the window does not exist yet — a short `MessageBoxW` message; the
      process exits with code 0. Otherwise two processes would write to one
      `tasks.json` and double the scheduled runs. Tests: taking the name again is
      refused, after releasing it the acquisition succeeds again.

- [x] **Application autostart** — done (v0.2)
      the "Autostart" switch in the window header: `src\autostart.rs`
      writes/removes the `BackupScheduler` value in
      `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` through `reg.exe`
      (CREATE_NO_WINDOW), the state is read at startup. The installer task
      `autostart` (`installer\backup_scheduler.iss`, root `HKA`) stayed as is —
      for the "for all users" mode it writes HKLM.

- [x] **Improve the job form: a run schedule** — done (v0.2)
      the model: `Schedule` / `ScheduleKind` (`src\models.rs`) — daily at HH:MM,
      every N minutes, on the selected weekdays at HH:MM; the `Task::schedule`
      field with `#[serde(default)]` (old `tasks.json` files load unchanged). The
      form — `TaskDraft::schedule_ui` (`src\draft.rs`) with validation
      (`Schedule::validate`). Execution — a separate thread
      (`app::spawn_scheduler`, a 20 s tick) that starts the run itself, so the
      schedule works even with the window minimized to the tray; the same job is
      not started twice. The table shows the schedule caption and the time of the
      next run.

- [x] **Minimize the application to the tray** — done (v0.2)
      the `tray-icon = "0.27"` crate (works with eframe 0.29, the winit event
      loop on the main thread). The window cross cancels closing
      (`ViewportCommand::CancelClose`) and hides the window (`Visible(false)`);
      the icon menu: "Open Backup Scheduler" / "Exit". Menu events are read by a
      separate thread with a blocking `recv()` — "Exit" answers even with a
      hidden window. The icon is drawn programmatically (`tray_image`), the
      repository has no `.ico` of its own.

- [x] **The "About" section** — done (v0.2)
      the "ℹ About" button in the header → a window with the version
      (`env!("CARGO_PKG_VERSION")`), the author (`CARGO_PKG_AUTHORS`:
      arthur@osipyan.ru), the mention of the AI assistant as co-author (since
      v0.3 — the Qwen 3.8 Flash Next model), the license and the path to
      `tasks.json`. `.iss` gained `AppPublisher`, `AppPublisherURL` (mailto) and
      a license page (since v0.3 — `LicenseFile=..\EULA.txt`, a Russian text at the
      time, English since 0.4.1, with the embedded MIT). This installer version does
      not support the `AboutUrl` directive.

## Plans for v0.3

- [x] **Horizontal scrolling of the job table** — on a narrow window the run
      button was unreachable — done (v0.3)
      `tasks_table` (`src\app.rs`) drew an `egui::Grid` of 7 columns (name,
      source, destination, algorithm, status, last run, actions) inside
      `egui::ScrollArea::vertical()`: there was no horizontal scroll, and long
      source/destination paths spread the table wider than the window — the
      "Actions" column ("▶ Run" / "⏹ Stop", "✏", "🗑") went past the right edge
      and the button was unreachable. What to do:
      1) wrap the table in `egui::ScrollArea::both()` (it gives the vertical
         scroll too) with a fixed `id` so the scroll position survives between
         frames;
      2) limit the width of the text columns (truncation by `max_width` + the
         full path in `on_hover_text`), otherwise the horizontal scroll appears
         permanently;
      3) fix the width of the "Actions" column (`set_min_width`), as the status
         column already was;
      4) afterwards `with_min_inner_size` in `src\main.rs` (then 940×560) can be
         lowered to about 720 px.
      Check: shrink the window to the minimum — "▶ Run" and "🗑" must be
      reachable by horizontal scrolling; the header column must not "slide
      apart". Done: `tasks_table` is wrapped in
      `ScrollArea::both().id_salt("tasks_scroll")`, the text columns are limited
      and truncated with a tooltip, "Actions" is fixed; `with_min_inner_size` in
      `main.rs` was lowered to 760×540.

- [x] **Last run date: show the date and do not lose it on restart** — done (v0.3)
      Two sides of the same "Last run" column:
      a) the format — `TaskStatus::now()` (`src\app.rs`) returned only the time
         `%H:%M:%S`, so the table had no date at all ("14:05:32" instead of
         "28.11.2026 14:05"); for jobs scheduled "once a week" that is useless;
      b) persistence — the column was read from `BackupApp::statuses`
         (`HashMap<Uuid, TaskStatus>`), which is UI-only, in-memory state that
         never reaches `tasks.json`. After closing the application the date, the
         status ("✔ Done" / "✖ Error") and the outcome (`last_summary`) were
         lost, and the table again said "— never run" — especially annoying for
         jobs the scheduler runs in the tray.
      What to do:
      1) add to `Task` (`src\models.rs`) the fields `last_run: Option<String>`,
         `last_ok: Option<bool>`, `last_summary: Option<String>` — always with
         `#[serde(default)]` so old `tasks.json` files keep loading; store the
         full date and time in `last_run` (`%d.%m.%Y %H:%M`), for display
         `TaskStatus::now()` may stay as is, but the file must get the date;
      2) update these fields at the start (`mark_started`) and on
         `Progress::Done` in `process_events`, then call `persist()` — otherwise
         the record lives only until the next job edit;
      3) at application start (`BackupApp::new`) initialize `statuses` from these
         fields (the `running`/`done` flags stay empty — there is no run), or
         read the column straight from `Task`;
      4) important: `apply_draft` replaces the job wholesale with the result of
         `TaskDraft::build`, so the new fields must be carried over from the
         existing job (they are not part of the job form);
      5) a test of the serde roundtrip with the new fields + reading an "old"
         JSON without them.
      Check: run a job, close and reopen the application — the date, status and
      outcome are saved; the column shows the day, the month and the time.

- [x] **An end-user agreement (EULA) in Russian: "as is", free of charge, the
      author is not responsible for data safety** (the file itself has been English
      since 0.4.1 — see item 5 of the v0.5 plan)
      At the time the legal part was only `LICENSE` (MIT, English text): it
      already has "AS IS" and a disclaimer, but a user of a Russian installer saw
      an English license page, while the README ("## License") and the "About"
      window (`app::about_window`) said nothing but "MIT". For a program that
      copies and deletes files, that is little. What to do:
      1) a template text `EULA.txt` (or `Docs/EULA.md`) in Russian: the
         application is distributed **free of charge**; it is provided **"as
         is"**, without any warranty, including fitness for backup purposes; the
         author **is not liable** for loss, corruption or unavailability of the
         user's data caused by the program or its use; the user is responsible for
         choosing the source and the destination and for checking the job
         settings. List the "dangerous" places of the product separately:
         algorithm 1 ("Clean and copy") wipes the **destination**, the work goes
         over FTP/SMB (the target may turn out to be someone else's directory),
         and a job can start automatically on a schedule without the user;
      2) do not contradict MIT: it allows anyone to "copy, modify and sell"
         copies, so the wording about being free must be a statement that the
         **author** distributes the program free of charge (and that paid
         resale is not agreed with the author), not a prohibition — otherwise the
         document diverges from the license. If an actual ban on commercial use
         is needed, that is a license change: `LICENSE`, `license = "MIT"` in
         `Cargo.toml`, the README, `CARGO_PKG_LICENSE` in the "About" window —
         then change all of it at once;
      3) wire it into the installer: `LicenseFile=..\LICENSE` in
         `installer\backup_scheduler.iss` extended with the Russian text (Inno
         Setup picks up several files by a mask, for example
         `LicenseFile=..\legal\*.txt` — verify while building; if it does not
         work, glue MIT + EULA into one file). Save the `.txt` as UTF-8 **with
         BOM**, otherwise the setup wizard turns the Cyrillic into mojibake (the
         same rule as for the `.iss` in `AGENTS.md`); do not touch `AppId`;
      4) reflect it in the interface and the documentation: in the "About" window,
         instead of a bare "License: MIT" — a line like "MIT license — free, no
         warranty; the author is not liable for data safety" + the path to the
         agreement file (or a "Agreement text" button), duplicate the README
         "License" section with a short Russian retelling and a link, and with a
         site available — a separate agreement page (the `website\` folder already
         exists, then not yet in the repository);
      5) state the date/version of the agreement inside the file so it can be
         updated.
      Check: rebuild the installer (`installer\build.ps1`) and read the license
      page in the wizard — the text is readable (it was Russian until 0.4.1, when
      `EULA.txt` became English), MIT is present; verify
      that the quiet installation still works. Note: the text is an "as is"
      template, the author should read the final wording personally (this is not
      legal advice).

- [x] **An HTML site version describing the features, with a download button**
      The `website\` directory existed but held only
      `media\add_new_task.webp` and `media\main_windows.webp` — there was no page
      itself, and the folder was not tracked by git (`?? website/`).
      What to do:
      1) `website\index.html` in Russian, one file without external dependencies
         (system Segoe UI fonts, unicode icons as in the interface): a heading + a
         short positioning, a "Features" block matching the actual product — source
         and destination being a local folder / FTP / Samba(SMB), the three sync
         algorithms ("Clean and copy", "Overwrite", "Append with versions"), the
         schedule (daily / interval / weekdays) and working on a schedule with the
         window minimized to the tray, autostart at Windows sign-in, stopping a
         run, a detailed log and a progress bar, jobs stored in
         `%APPDATA%\BackupScheduler`;
      2) sections: screenshots from `media\` (both `.webp`, with `alt` texts and
         `loading="lazy"`), "How to install" (quiet and normal installation, the
         "for all" / "only for me" modes), "Safety and data" (the program copies
         and deletes files in the destination — check the settings; a link to the
         agreement from the EULA item), "FAQ", "Contacts" (`arthur@osipyan.ru`);
      3) the "Download" button — pointing at a real artifact: `dist\` is in
         `.gitignore`, so the binary has to be hosted somewhere (GitHub Releases /
         any static hosting). Make the link stable, of the form
         `.../releases/latest/download/BackupScheduler-setup.exe`, otherwise it has
         to be edited before every release; provide a second link to the portable
         archive (`-portable-x64.zip`);
      4) do not hardcode the version in the text: either update it during the build
         (`installer\build.ps1` already reads the version from `Cargo.toml` — it can
         substitute it into the page template in the same run), or write "the
         latest version" and rely on `latest`;
      5) put `website\` into the repository; the encoding is UTF-8 +
         `<meta charset="utf-8">`, `lang="ru"`, a `<title>` and `og:image` from
         `media\main_windows.webp`, responsive layout, `prefers-color-scheme`
         support;
      6) **`llms.txt` in the site root** (that is `website\llms.txt`, served at
         `https://…/llms.txt`; not a nested file and not `docs/llms.txt`): a
         Markdown file of the `llms.txt` convention, which LLM crawlers and agents
         read first to understand what the product is and where to get it. The
         structure per the convention: one `# Backup Scheduler`, then a `> ` — a
         one-line summary, then a short "what it is and what it is good for" text,
         then `## ` sections with a list of links of the form
         `- [Name](URL): explanation`. Content for our product: a Windows
         application for directory backups; what it is good for — unattended
         backups on a schedule without the user (including with the window in the
         tray and with autostart), source and destination being a local folder /
         FTP / Samba(SMB), three sync algorithms (including versioning instead of
         overwriting), stopping a run, a detailed log; distributed free under MIT,
         works offline, without an account and telemetry. Links (only **absolute**
         URLs — relative ones in raw text are resolved unreliably by bots): **the
         download page** (or the `#download` anchor on `index.html`, depending on
         the chosen structure), direct links to the installer and the portable
         archive (stable, as in item 3), `Docs\user-guide.md`/the guide, the
         agreement text (the EULA item), the releases page, the author's contacts.
         Keep it short (about ten lines): the point of the convention is to fit the
         most important into the token limit, a long wall contradicts it. The file
         is UTF-8 **without BOM** (unlike the `.iss`, where a BOM is required for
         Inno Setup), served with `charset=utf-8`. An honest caveat: `llms.txt` is
         a voluntary convention, not every crawler supports it and it does not
         affect ordinary search ranking — this is a convenience for AI agents, not a
         traffic channel; if desired, also add an `llms-full.txt` with the full
         documentation in one file.

      7) optionally — **a Markdown document for AI** (`website\docs.md` or
         `website\README.md`, linked from `llms.txt`): a more complete,
         machine-readable reference than `index.html` — the exact rules of the three
         algorithms (what is deleted and where), the version format like
         `name~1.ext`, the OS and permission requirements (HKCU for autostart,
         `%APPDATA%\BackupScheduler` for jobs), the `tasks.json` format and its
         compatibility, the schedule types, an FAQ, the license and the disclaimer.
         **Important: do not maintain a second source of truth by hand** — generate
         this file from `README.md` and `Docs\user-guide.md` (adding a step to
         `installer\build.ps1` or a separate script), otherwise the description on
         the site and in the repository will inevitably drift apart; check that the
         hosting serves `.md` as text (`text/markdown`/`text/plain`) rather than
         offering a download or rendering raw code.
      Check: open `website\index.html` by double-click — the text is readable, both
      screenshots show, the layout does not break on a narrow screen, the
      "Download" button leads to an existing file (check both with `file://` and
      after publishing); after publishing — `https://…/llms.txt` answers `200` and
      is served as text, all links in it are absolute and live (especially the
      download link), the encoding is not broken; a practical check — give any LLM
      the site URL and ask "where to download the program": the answer must match
      the link from `llms.txt`.

- [x] **Fix the AI assistant credit in "About"** — done (v0.3)
      The interface and the metadata credit the **Qwen 3.8 Flash Next** model as
      co-author (the spelling and the version are confirmed by the author). What was
      changed:
      1) `Cargo.toml` — `authors = ["Arthur Osipyan <arthur@osipyan.ru>",
         "AI assistant on the Qwen 3.8 Flash Next model"]` (the value is read by the
         "About" window through `CARGO_PKG_AUTHORS`) and a separate
         `Co-author: ...` line in `app::about_window`;
      2) documentation: `Docs\user-guide.md` (the section about the "ℹ About"
         button) and the description of this item above; `README.md` contained no
         mention;
      3) `AppPublisher` in `installer\backup_scheduler.iss` was **not** changed —
         the publisher remains the human author;
      4) git history: older commits (for example `053f20a`) contain the previous
         credit. There was no remote repository (`git remote -v` was empty), the
         history was not rewritten — a deliberate decision;
      5) the release and the installer were rebuilt, the new credit got into the
         artifacts (`cargo build --release` + `installer\build.ps1 -SkipBuild -Zip`);
         searching for `claude` across the working files finds nothing.
      Check: `cargo run` → "ℹ About" — the Qwen model is credited; `cargo test`
      (25 tests) and `cargo clippy --all-targets` without remarks.

- [x] **Extend the schedule settings of a job**
      (sub-items 1–3; run conditions and several schedules — see "Other")
      The job form already has the basic schedule (see the completed v0.2 item):
      `Schedule { enabled, kind, time, interval_minutes, weekdays }`
      (`src\models.rs:132`), the editor `TaskDraft::schedule_ui`
      (`src\draft.rs:317`) + `build_schedule()` (`src\draft.rs:390`), the caption in
      the table — `short_label()` (`src\app.rs:637`). Exactly what is not
      configurable is how the scheduler behaves in non-standard situations — that is
      what to add to the same block of the form:
      1) **a missed run** (the application was closed, the PC slept): currently
         `next_run(now)` (`src\models.rs:213`) is always computed from the current
         moment, so an overdue run simply "burns out" (`Docs\architecture.md`, the
         section about threads). Add `MissedRunPolicy { Skip, RunOnceOnStart }` — by
         default `Skip`, so the familiar behavior does not change; "catch up" means
         exactly one run at application start, not a batch for every miss;
      2) **busy (the previous run is still going)**: currently postponing `next_due`
         by a minute is hard-coded (`src\app.rs:882-886`). Extract it into
         `BusyPolicy { Postpone, Skip }` + (optionally) your own number of minutes
         of postponement;
      3) **a retry after an error**: currently `Done(Err)` is only logged, there are
         no retries. Add `retries: u8` + `retry_after_minutes: u32` (0 — off, that
         is the default value). **An important implementation limitation**:
         `spawn_scheduler` does not see the outcome of a run — `Progress::Done` goes
         to the UI channel, and with a hidden window `update()` is not called at all
         (`Docs\architecture.md`, the item about the invisible window). So the
         attempt bookkeeping and the retry decision must live in the run's worker
         thread or in a shared snapshot like `Arc<Mutex<HashMap<Uuid, RunState>>>`,
         but not in `process_events`;
      4) **run conditions** (useful for laptops, if we decide to do it): start only
         on mains power, only when the destination is reachable (a UNC/FTP check) —
         otherwise the log gets a needless `Done(Err)`;
      5) **several schedules for one job** (for example daily at 09:00 + a Sunday
         copy) — the most expensive part: `schedule: Schedule` →
         `schedules: Vec<Schedule>`, a serde migration of the old field (see the
         "do not change the `tasks.json` format without a migration" rule in
         `AGENTS.md`), the `SchedMap` snapshot (`src\app.rs:51`) holding several
         `next_due`.
      General requirements for any of these: every new field with
      `#[serde(default)]`, and the default values must reproduce the current
      behavior; validation — in `Schedule::validate` (always `Ok` for a disabled
      schedule); the draft fields follow the existing `schedule_*` ones
      (`src\draft.rs:197-205`, `from_task` `src\draft.rs:245`, `build`
      `src\draft.rs:412`); `short_label()` must stay readable in the table column
      (anything new goes into `ui.on_hover_text`); tests — in `src\models.rs` (the
      roundtrip, reading an "old" JSON without the new fields, the `next_run`
      branches the new setting touches).
      Check: create a job with a schedule and the new setting, restart the
      application — the value is saved; imitate a miss (move the clock / close the
      application overnight) and overlapping runs (an interval shorter than the run)
      — the behavior matches the chosen policy; `cargo test` green.

## Interface (UX)

- [x] **A tidy network endpoint form (FTP, and with it SMB)** — done (v0.4, except
      item 7): the fields look inconvenient — values get truncated ("192.1…",
      "aosip…"), and the hint is not visible at all.
      The cause: `DraftEndpoint::ui` (`src\draft.rs:67`) lays the FTP and SMB fields
      out in an `egui::Grid` of two per row with fixed `desired_width` (host 220,
      port 60, user 220, password 140, path 420), while the form window is an
      `egui::Window` with `default_width(640.0)` inside a vertical `ScrollArea`
      (`src\app.rs:955`): the inner width is ~595 points, the "User + Password" and
      "Path on the server" rows do not fit it, and egui shrinks `TextEdit` down to
      the remainder. At a Windows scale of 125–150 % the labels take even more room
      and the truncation gets worse; widening the window does not help either — the
      field widths are hard-coded.
      Changes only in the form layer: `Endpoint` and the `tasks.json` format do not
      change.
      1) compute the field width from the space available (`ui.available_width()`)
         instead of a constant: a wide field stretches from its label to the right
         edge, narrow ones (port) stay fixed;
      2) if a row of two fields does not have room (~<560 px) — fall back to one
         field per row with the label above it (`Grid` → a vertical list);
      3) move long hints out of `hint_text` into a small-print line under the field:
         a hint must not depend on the width (right now
         "backups/2026 (empty — the user's root)" cannot be read);
      4) a password visibility toggle (an eye icon or a "Show password" checkbox) —
         draft state (for example `show_password`), it does not reach `Task` but it
         does require changing `Default` (`src\draft.rs:27`) and `from_endpoint`
         (`src\draft.rs:42`);
      5) port validation in `DraftEndpoint::build` (`src\draft.rs:138`): right now
         `self.port.trim().parse().unwrap_or(21)` silently turns garbage into 21, and
         the user finds out only during a run — return
         `Err("FTP: the port must be a number from 1 to 65535")`;
      6) optionally — make the form window wider (`.default_width(760.0)` and/or
         remember its size) so a long source/destination path reads in full;
      7) optionally — a "Test connection" button in the FTP/SMB section (the login
         and a `list` of the endpoint root already exist in `sync.rs`): run it in a
         separate thread with an `Arc<AtomicBool>` flag and a "testing…" caption, and
         into the UI thread send only events through a channel +
         `ctx.request_repaint()` (see "A long operation that can be cancelled" in
         `Docs\development.md`) — otherwise the form hangs on a network timeout.
      Check: `cargo run`, "✏" on an FTP job — the values are in place and readable;
      shrink the application window to its minimum (760×540) and narrow the form —
      the fields are not cut, the hints sit under the fields, there is no horizontal
      scrolling; "abc" in the port — saving is refused with a clear message; the
      password can be shown and hidden, `tasks.json` still keeps it only in the job
      field; the light and dark schemes are not broken; the SMB section (the same
      layout) is tidied up in the same pass; `cargo clippy --all-targets` without
      warnings.
       **Implemented (v0.4)** — changes only in the form layer (`src\draft.rs`, the
       window width in `src\app.rs`), `Endpoint` and the `tasks.json` format were not
       touched:
       1) the field widths come from `ui.available_width()`; the layout constants are
          `NET_LABEL_W` (an even label column), `MIN_FIELD_W`, `EYE_W`,
          `TWO_FIELDS_MIN`;
       2) the fields are collected into a `enum Field { Text, Password }` list drawn
          by `DraftEndpoint::network_ui`: at a width ≥ `TWO_FIELDS_MIN` the short
          pairs ("host + port", "user + password") go two per row (`chunks_mut` +
          `split_at_mut` + `allocate_ui_with_layout`), otherwise one per row; the path
          stays full width; for a local endpoint the field and "Browse…" are also
          computed from the available width;
       3) the detailed hints are printed by `note_line` (small text under the field,
          aligned with its left edge), `hint_text` keeps only short examples such as
          `ftp.example.com`;
       4) password visibility — `DraftEndpoint::show_password` and a "👁" button
          (`toggle_value`); the button disappears when there is no room, and the
          state never reaches `Task` (`from_endpoint` always turns it off);
       5) `DraftEndpoint::build` for FTP returns
          `FTP: the port "…" must be a whole number from 1 to 65535` instead of
          `unwrap_or(21)`;
       6) the form window is `default_width(760.0)` (egui remembers a user-resized
          size, the window has an `id`).
       Item 7 ("Test connection") was not done: it needs a separate check thread with
       an event into the UI channel — the form is ready for it, the button is not
       there.

## Automation (a CLI for AI agents)

- [x] **Console commands for AI agents** — done (v0.4): creating, starting and
      controlling a job without the GUI, with structured output that an agent can
      parse comfortably. The command set (working names): `task list` — jobs with
      their id, algorithm, endpoints, schedule and last-run outcome;
      `task add` / `task edit` / `task rm` — creating, changing and deleting;
      `task run` — starting (to the end of the run, or `--detach`); `task status` —
      the state of a run and its last log lines, `--follow` — a stream of lines like
      the Log tab. `--help` and `--version` are mandatory.
      Output: `--json` (`{"schema":1,"tasks":[…]}` — `Task`/`Endpoint` are already
      serde, `serde_json` is enough), without the flag — human-readable text.
      Exit codes: 0 — success, 1 — a validation or run error, 2 — argument parsing /
      no such job. No dialogs (`rfd`) and no waiting for input: arguments,
      environment variables and stdin only.
      Decisions to take before the code:
      1) **Where the CLI lives.** Variant B (preferable): `src\lib.rs` + two
         `[[bin]]` — the GUI `backup_scheduler` (as now) and the console `bsctl`.
         It removes the `#![cfg_attr(not(debug_assertions),
         windows_subsystem = "windows")]` problem (`src\main.rs:4`: a release exe
         writes to stdout "into the void" until `AttachConsole(ATTACH_PARENT_PROCESS)`
         is called), it does not bring up eframe for every command, and it keeps
         `single_instance::acquire()` (`src\main.rs:21`) only for the GUI. The price:
         a new artifact in the installer (`installer\backup_scheduler.iss`), the
         portable ZIP, the site and PATH. Variant A — a mode flag in the current exe
         (parsing the arguments **before** taking the mutex): one artifact, but
         `AttachConsole` is needed (the `Win32_System_Console` feature of
         `windows-sys`) plus care so the window never starts.
      2) **Two writers to `tasks.json`.** `storage::save` (`src\storage.rs:84`) is
         atomic, but the lock is only inside one process, and the GUI rewrites the
         file on any change. A cross-process lock for writing + a GUI reload by
         `mtime` are needed, otherwise a CLI edit is lost under a UI snapshot.
      3) **One run per job.** The cancellation flag lives in the GUI's memory
         (`BackupApp::cancels`), so the CLI does not know "already running". For
         `run`/`status`/`stop` a run snapshot is needed —
         `%APPDATA%\BackupScheduler\runs.json` (task id, pid, start, the counters from
         `sync::SyncStats`, the outcome) with a heartbeat: `run` refuses when the
         record is fresh, `stop` writes a flag file that the worker thread polls
         alongside `cancel` (`sync::run_sync` takes an `&AtomicBool`, the wrapper
         raises it from the file itself). Otherwise two processes start the same
         synchronization.
      4) **Passwords.** Never accept them in arguments (they are visible in the
         process list and the shell history): only stdin, a file or an environment
         variable; in `--json` and in the log — redact (`"password":"***"`). See the
         secret rule in `AGENTS.md`.
      5) **Addressing.** `--id <uuid>` is the source of truth; `--name "…"` errors out
         on several matches. `task add`/`edit` take either flags or a whole JSON job
         object (agents prefer the second: the serde tags of `Endpoint` already work).
      6) **Argument parsing.** `clap` is not in the dependencies: either a mini parser
         on `std::env::args` (a pure `parse_args(&[String]) -> Result<Command, String>`
         covered by tests), or one explicit lightweight dependency — decide
         explicitly, do not add it "by default".
      7) **The data directory.** Add an override `BACKUP_SCHEDULER_DATA_DIR` to
         `storage::data_dir` (`src\storage.rs:33`), otherwise the CLI tests will
         reach into the live `%APPDATA%` (the current `storage.rs` tests work on
         temporary directories).
      A limitation that must be stated plainly in the command help: the schedule and
      retry threads (`retries`) live in the GUI process, so a CLI run does no retries
      and never starts on a schedule.
      Documentation: a section in `README.md` and `Docs\development.md` (after the
      change — run `website\build-site.ps1`), a "Frequent tasks" entry in `AGENTS.md`,
      a mention of the CLI in `website\llms.txt` (agents read it).
      Tests: `parse_args` (every command + errors + `--json`), a JSON roundtrip of a
      job with FTP and SMB endpoints, `run` refusing when a run record is fresh,
      password redaction in the output — all on a temporary directory through the data
      dir override. Manual check: in PowerShell `bsctl task list --json`,
      `bsctl task add --file task.json`, `bsctl task run --id <id>`,
      `bsctl task status --id <id> --follow`; then, with the GUI open, make an edit
      from the CLI — the job in the table updates after the reload, and the other way
      round too.

       **Implemented (v0.4).** The decisions: variant B — `src\lib.rs` + two binaries
       (`src\main.rs` — the GUI, `src\bin\bsctl.rs` — the console; the graphical `app`
       and `draft` are not part of the library); the lock is cross-process —
       `src\ipc.rs` (named mutexes `Local\BackupScheduler.TasksLock` and `.RunsLock`,
       with a plain `std::sync::Mutex` per name on top: a Windows mutex is granted
       again to its owning thread, so inside one process it protects nothing by
       itself); the run snapshot — `src\runs.rs` (`runs.json` + a heartbeat + `stops\`
       with stop-request files, "is the run alive" is decided by heartbeat freshness,
       so the record of a killed process does not block `run`); passwords — only
       `--password-src-stdin` / `--password-dst-stdin` (they require `--file`,
       otherwise stdin is taken by the JSON), the output shows `***`; addressing —
       `--id`/`--name`, name lookup is case-insensitive (Unicode), an ambiguity is
       code 2; the parser is home-grown and pure
       (`cli::parse(&[String]) -> Result<Command, String>`), covered by tests); the
       data directory is overridden by `BACKUP_SCHEDULER_DATA_DIR`
       (`storage::ENV_DATA_DIR`) — the tests run on the same mechanism.
       The GUI reconciles with the disk every `DISK_POLL` = 2 s
       (`app::sync_with_disk`): an edit from the console appears in the table, a run
       of another process shows in the status column and is stopped by the button (and
       the other way round — `bsctl stop`).
       `bsctl` deliberately does not take the single-instance mutex: it raises no
       window, and the `ipc` locks keep it from file races. The limitation is in
       `--help`: the schedule and the retries are executed by the GUI process. The
       installer and the portable ZIP put `bsctl.exe` next to the program.
       Tests: 55 (command parsing, a JSON roundtrip with FTP/SMB, password redaction,
       `run` refusing while a run is active, stopping, an ambiguous name, the locks).
       Because of the shared data-directory environment variable the tests run in a
       single thread (`.cargo\config.toml`, `RUST_TEST_THREADS = "1"`).

- [ ] **English: documentation, commits, the interface, translation files, a
      language choice in the installer** — a candidate for v0.5. At the time
      everything was Russian: the interface, `Docs\`, `README.md`, the site,
      `EULA.txt` and the commit history.
      The order: item 1 — immediately (an agreement, no code), items 3–4 — one task
      (the i18n core), item 5 — after `EULA.txt` became English (done with 0.4.1),
      item 2 — the largest
      amount of work, realistically split into several commits.
      **Progress.** Item 1 — done (the "Commits" section of `AGENTS.md`).
      Item 2 — done, and differently from the proposal below: instead of keeping
      Russian files next to `README.en.md` / `Docs\en\` mirrors, **all Markdown in the
      repository became English in place** (`README.md`, `Docs\*.md`, `AGENTS.md`,
      `Planned.md`, `website\llms.txt`, `website\download\README.md`), so
      `build-site.ps1` generates one English `docs.md` + `docs\` and needs no second
      branch; the site page is a single `index.html` with English markup plus the
      inline Russian `i18n-ru` catalog and an RU/EN switch. `EULA.txt` (the legal
      text) was translated in place with 0.4.1, so the only thing left Russian on
      purpose is the installer, whose `[Languages]` section still has one Russian
      entry (item 5) — which is why the Russian wizard shows an English license page.
      The `*.ps1` scripts also keep
      Russian comments and operator output — translating them is a separate task, new
      comments in them are written in English.
      Item 4 — done: `src\lang.rs` (`Lang`, `RU`/`EN`, `t`/`tf`, `system_lang`,
      `init`, the external `langs\<code>.json`), `Settings { lang }` + `settings.json`
      in `storage.rs` under the `ipc::acquire_settings` lock, a language switch in the
      window header, `lang::init()` in `main` of both executables,
      `BACKUP_SCHEDULER_LANG`. Difference from the plan: instead of `include_str!` —
      built-in `const` tables (the same fallback, but with coverage checked by tests),
      and instead of passing the language through arguments — a global
      `OnceLock<RwLock<Catalog>>` catalog: otherwise the translation would not reach
      the worker threads with a hidden window. The `en_table_covers_all_ru_keys` test
      requires translating every key. Item 3 — done completely: the strings live in
      `lang.rs` and in `models.rs` (captions, validation, weekdays), and in `app.rs`
      (the header, the tabs, the table, the statuses, the log, the tray, "About"), and
      in `draft.rs` (the form and its validation), `sync.rs` (engine messages),
      `cli.rs` (`HELP_BODY`), `single_instance.rs` (`MessageBoxW`), `storage.rs`,
      `runs.rs`, `ipc.rs`, `autostart.rs`. A `bsctl --lang` flag was not introduced
      instead: the console pins `Lang::En` entirely (`src\bin\bsctl.rs`) so scripts and
      agents get stable output whatever the window language is. Comparing the stop text
      no longer depends on a string: `sync::STOP_MESSAGE` is an internal sentinel, and
      the fact of a stopped run is carried separately from the outcome text. The
      comments in `src\` were translated to English as well, and the tests compare
      expectations with the catalog (`t`/`tf`) rather than with a hand-rewritten
      translation. Item 5 — not started.

      1) **Commits in English.** `AGENTS.md` had no rule about commits — add a
         "Commits" section: the same conventional style already in the history
         (`feat:`, `docs(planned):`, `chore(release):`), the text in English. Do not
         rewrite the history before v0.4.0. The rule "do not translate the interface to
         another language" holds until item 3.
      2) **All documentation in English.** The sources: `README.md`,
         `Docs\architecture.md`, `Docs\development.md`, `Docs\sync-algorithms.md`,
         `Docs\user-guide.md`; plus the texts of `website\index.html` and
         `website\llms.txt` (LLMs read the latter — English matters most there).
         Proposal at the time: do not delete the Russian files, add a `README.en.md` +
         `Docs\en\*.md` pair, extend `website\build-site.ps1` (it generates `docs.md`,
         `docs\` and the license copies) to `docs.en.md` + `docs\en\` and check the
         links on both branches; a RU/EN switch in `index.html`, both versions in
         `llms.txt`. The internal `AGENTS.md` and `Planned.md` were to stay Russian
         (they are files for working in the repository) or be mirrored separately.
         `LICENSE` (MIT) untouched; `EULA.txt` — see item 5.
         (As actually done: the whole Markdown corpus was translated to English in
         place — see the "Progress" block — so there is one documentation tree, and
         `index.html` keeps both languages as one file: English markup plus the Russian
         catalog.)
      3) **The interface in English.** Russian text then stood in roughly 350 lines of
         code (`cli.rs` 124 — mostly `HELP_BODY`, `models.rs` 59 — `label()` of
         `ScheduleKind`/`MissedRunPolicy`/`BusyPolicy`, `app.rs` 75 — tabs, table,
         tray, "About", `draft.rs` 48 — the form and validation, `sync.rs` 37 — engine
         messages, `single_instance.rs` 6 — `MessageBoxW`).
         The constraints that must not be broken:
         - the window title `WINDOW_TITLE` ("Backup Scheduler") is **not translated**:
           `single_instance::raise_existing_window` and `app.rs` look the HWND up by it
           through `FindWindowW` — translating the title would cost the application the
           ability to raise the second instance's window;
         - comparisons by text are forbidden: a stop is matched against the
           `sync::STOP_MESSAGE` constant (`app.rs`, `cli.rs`), not against its
           translation;
         - `Progress::Info` is built in a worker thread (`sync.rs`), so the language
           must either be passed into `sync::run_sync(..., lang)` or be sent as a
           key + parameters and translated in `process_events`;
         - `Task::last_summary` is stored in `tasks.json` already as a translated
           string: after a language switch old outcomes stay in the previous language.
           An honest solution is to store the numbers (files/errors) and render the
           outcome locally;
         - the tests depend on Russian strings (`label()` in `models.rs`, texts in
           `sync.rs`/`cli.rs`): either pin `Lang::Ru` in the tests or check the keys;
         - Segoe UI, loaded from `C:\Windows\Fonts`, covers both Cyrillic and Latin —
           no font work is needed.

      4) **The multi-language mechanism (a language choice + a translation file).**
         egui/eframe 0.29 has no translation, a custom `src\lang.rs` layer is needed:
         `enum Lang {Ru, En}` (+ `ALL`, `label()`), a `tr(key)` function and a
         dictionary. Keep the strings in an **external translation file**
         (`%APPDATA%\BackupScheduler\langs\ru.json`, `en.json` — a flat
         `{"key": "text"}`), with a built-in fallback in the exe (`include_str!`), so
         editing a translation needs no build and the program still starts when the
         file is missing. The default language — the Windows UI language
         (`GetUserDefaultUILanguage`: `ru` for `$0419`, otherwise `en`), then the
         user's choice. The language choice in the window — a "Язык / Language"
         setting, applied at once through `ctx.request_repaint()`: egui redraws the
         strings without a restart (a restart is acceptable only for `MessageBoxW` and
         the tray menu if they are not rebuilt on the fly). There was **no settings
         file at all** (only `tasks.json` and `runs.json`), so `Settings { lang }` +
         `settings.json` in `storage.rs` (`#[serde(default)]`) are needed, written
         under the same `ipc` lock as the jobs. `bsctl` takes the language from
         `settings.json` (overridden by `--lang` or `BACKUP_SCHEDULER_LANG`), but the
         machine-readable part never changes: `"schema": 1`, the field names and the
         `EXIT_*` codes do not depend on the language — translate only `HELP_BODY` and
         `message`/`error`. After implementing, rewrite the "do not translate the
         interface to another language" rule in `AGENTS.md` into "all interface
         strings go only through translations, the canonical one is `Lang::Ru`" and add
         a "A new interface string" entry to "Frequent tasks" (+ a test that the key is
         present in both translation files).
      5) **The installer: a language choice, the default being the Windows language.**
         Verified on the installed compiler (Inno Setup 6.7.3): `[Setup]` accepts
         `LanguageDetectionMethod=uilanguage` and `ShowLanguageDialog=auto` (the
         language is picked from the OS UI language, the picker is shown when there is
         no match), and `[Languages]` entries accept their own `LicenseFile=` — that is,
         the agreement page can exist in two languages.
         `installer\backup_scheduler.iss` currently has one entry —
         `Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"`; add
         `Name: "en"; MessagesFile: "compiler:Default.isl"` (the needed `.isl` files
         ship with Inno) and keep the first entry as the default. What to translate in
         the script besides the `.isl`: the `Description` of the `autostart` task and
         the uninstaller `MsgBox` — through `[CustomMessages]` with `ru.`/`en.`
         prefixes and `{cm:…}` / `CustomMessage('…')` (it compiles, verified). The
         agreement page needs no new translation: `EULA.txt` has been English since
         0.4.1, so the `en` entry points at it as it stands, while `ru` wants its own
         `LicenseFile=EULA.ru.txt` — the Russian original is in the git history (the
         file as it was before that translation), and reviving it is the author's
         call. Any agreement file must stay UTF-8 **with BOM**, and
         `website\build-site.ps1` must copy into `website\` every copy the page links
         to. For quiet runs
         (the check commands in `AGENTS.md` and `Docs\development.md`) set the language
         with the Inno switch (`/LANG=<name>`, verify the exact spelling in "Using
         Setup's Command Line"), otherwise `/VERYSILENT` takes the language from the OS
         detection. Do not change `AppId`, the artifact names or the portable-ZIP
         contents.
      The agreement is a legal text: coordinate any change with the "Legal review of
      `EULA.txt`" item below. Since 0.4.1 the canonical text is English (the Russian
      one lives in the git history), so a Russian page would be the translation.

## Other (outside Planned.md)

- [ ] **Job run conditions** (not done in v0.3, sub-item 4 of the schedule plan):
      start only on mains power (not on battery), only when the destination is
      reachable (an UNC/FTP check) — otherwise the log gets a needless `Done(Err)`.
- [ ] **Several schedules for one job** (sub-item 5): `schedule` → `Vec<Schedule>` + a
      serde migration of the old field, the `SchedMap` snapshot with several
      `next_due`, a form holding a list.
- [ ] **Retries that survive a restart**: the `retries` queue lives in the process's
      memory; for robustness it needs a snapshot in `tasks.json` or next to it (plus a
      reset when a job is edited).
- [x] **Publishing the site**: the hosting is chosen (an FTP host, the access is in
      `.env`), publishing is automated: `deploy\release.ps1 -SetVersion <version>`
      updates the version in every file, builds the installer and the portable ZIP,
      puts them into `website\download\`, runs `website\build-site.ps1` (which places
      `docs.md`, `docs\`, `EULA.txt`, `LICENSE` and checks the links) and uploads the
      contents of `website\` to FTP (`deploy\deploy-site.ps1`, the access check is
      `-Probe`). The domain is hardcoded nowhere — all links are relative, so the
      hosting can be anything (only the author's e-mail `arthur@osipyan.ru` stays in
      that same directory).
      Left to do by hand: the first working `-Probe`/release (the `.env` credentials
      have to be right) and checking the download buttons on the live site.
- [ ] **A legal review of `EULA.txt`** by a lawyer: the "as is" text and the liability
      disclaimer match MIT, but the wording about damage compensation is worth checking
      against applicable law.
- [ ] **The v0.3 release**: a `v0.3.0` tag, the artifacts (`setup.exe` + the portable
      ZIP) in the release, an announcement.
- [ ] A `.ico` of our own + `build.rs` (`winresource`) — the icon of the exe, the
      shortcuts and the tray instead of the programmatic one.
- [ ] Checking the "for all users" installation (an elevated terminal is needed).
- [ ] Code signing (SmartScreen) or distribution through a trusted channel.
