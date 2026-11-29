//! The Backup Scheduler library: the data model, the task storage, the
//! synchronization engine and the helper modules.
//!
//! The library module of the build targets produces two executables:
//! * `backup_scheduler.exe` (`src\main.rs`) — the GUI application (eframe/egui);
//! * `bsctl.exe` (`src\bin\bsctl.rs`) — the console interface for scripts and
//!   AI agents (`task list|add|edit|rm|run|stop|status`).
//!
//! `app.rs` and `draft.rs` are deliberately not part of the library: they pull in
//! eframe, the tray and the folder-picker dialogs, while the console utility only
//! needs to read and edit tasks and to run the engine. That is why the graphical
//! modules are declared as `mod` in `main.rs` and everything else lives here.
//!
//! The shared conventions are in `AGENTS.md` at the repository root.

pub mod autostart;
pub mod cli;
pub mod ipc;
pub mod lang;
pub mod models;
pub mod runs;
pub mod single_instance;
pub mod storage;
pub mod sync;

/// The title of the main window. Not only the GUI needs it: the second instance
/// raises the window by it (`single_instance::raise_existing_window`), and the
/// console utility says where to look for the result.
pub const WINDOW_TITLE: &str = "Backup Scheduler";
