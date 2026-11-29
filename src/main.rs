//! Backup Scheduler — Windows GUI приложение для заданий резервного
//! копирования директорий (локально / FTP / Samba).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod draft;
mod models;
mod storage;
mod sync;

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1240.0, 720.0])
            // Минимум стал меньше: таблица заданий умеет горизонтальную
            // прокрутку (`ScrollArea::both`), поэтому узкое окно больше не
            // лишает доступа к кнопкам в колонке «Действия».
            .with_min_inner_size([760.0, 540.0])
            .with_title("Backup Scheduler"),
        ..Default::default()
    };
    eframe::run_native(
        app::WINDOW_TITLE,
        options,
        Box::new(|cc| Ok(Box::new(app::BackupApp::new(cc)))),
    )
}
