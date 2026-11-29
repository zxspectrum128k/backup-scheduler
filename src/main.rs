//! Backup Scheduler — a Windows GUI application for directory backup tasks
//! (local / FTP / Samba).
//!
//! The model, the task storage and the synchronization engine live in the library
//! (`src\lib.rs`) — the console `bsctl.exe` (`src\bin\bsctl.rs`) uses them too.
//! Only the graphical modules stay here: they pull in eframe, the tray and dialogs.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod draft;

use backup_scheduler::{single_instance, WINDOW_TITLE};
use eframe::egui;

fn main() -> eframe::Result {
    // Allow only a single instance: otherwise two processes write into the same
    // tasks.json and duplicate scheduled runs. The second launch does not spawn a
    // duplicate but shows the window of the application that is already running.
    // The guard must live until the end of main — it is what holds the mutex.
    //
    // The restriction concerns the GUI only: `bsctl.exe` deliberately runs without
    // this mutex — otherwise it would be impossible to manage a task from the
    // console while the window is open. Concurrent edits of the files are excluded
    // by the `tasks.json` lock (`ipc`), duplicate runs by the `runs.json` snapshot.
    let _single_instance = match single_instance::acquire() {
        Some(guard) => guard,
        None => {
            if !single_instance::raise_existing_window() {
                single_instance::notify_already_running();
            }
            return Ok(());
        }
    };

    // The interface language is chosen before the window is created: any module,
    // including the synchronization worker threads, takes strings through
    // `lang::t`. The window title itself is not translated — the second instance
    // finds the HWND by it.
    backup_scheduler::lang::init();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1240.0, 720.0])
            // The minimum got smaller: the task table supports horizontal
            // scrolling (`ScrollArea::both`), so a narrow window no longer cuts
            // off access to the buttons in the "Actions" column.
            .with_min_inner_size([760.0, 540.0])
            .with_title(WINDOW_TITLE),
        ..Default::default()
    };
    eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(|cc| Ok(Box::new(app::BackupApp::new(cc)))),
    )
}

