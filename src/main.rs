//! Backup Scheduler — Windows GUI приложение для заданий резервного
//! копирования директорий (локально / FTP / Samba).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod draft;
mod models;
mod single_instance;
mod storage;
mod sync;

use eframe::egui;

fn main() -> eframe::Result {
    // Разрешаем только один экземпляр: иначе два процесса пишут в один
    // tasks.json и дублируют прогоны по расписанию. Второй запуск не
    // поднимает дубль, а показывает окно уже работающего приложения.
    // Держатель обязан жить до конца main — он и удерживает мьютекс.
    let _single_instance = match single_instance::acquire() {
        Some(guard) => guard,
        None => {
            if !single_instance::raise_existing_window() {
                single_instance::notify_already_running();
            }
            return Ok(());
        }
    };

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
