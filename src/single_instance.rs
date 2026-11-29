//! Разрешает работать только одному экземпляру приложения.
//!
//! Зачем: два процесса одновременно пишут в один `tasks.json` (итог прогона,
//! дата запуска), дублируют прогоны по расписанию и мешают друг другу файлами
//! синхронизации.
//!
//! Реализация — именованный мьютекс Windows (`CreateMutexW`). Выбран именно он,
//! а не lock-файл: мьютекс исчезает вместе с процессом, поэтому после падения
//! или снятия задачи диспетчером задач не остаётся «мусорного» блокиратора,
//! а проверка атомарна (гонки двух первых запусков нет).
//!
//! Имя — `Local\`, то есть в пределах терминальной сессии: два разных
//! пользователя одной машины не блокируют друг друга.

/// Имя мьютекса этого приложения.
const MUTEX_NAME: &str = "Local\\BackupScheduler.SingleInstance";

/// Держатель мьютекса. Пока объект жив, слот экземпляра занят; handle
/// закрывается в `Drop` (даже при панике — экземпляр не «запоминается»).
pub struct SingleInstance {
    #[cfg(windows)]
    handle: *mut std::ffi::c_void,
}

/// Занять слот экземпляра. `None` — если приложение уже запущено.
pub fn acquire() -> Option<SingleInstance> {
    acquire_named(MUTEX_NAME)
}

/// Поднять окно уже работающего экземпляра: восстановить (в том числе из
/// трея) и увести на передний план. Возвращает `true`, если окно найдено.
///
/// В отличие от `app::show_main_window` здесь нет проверки принадлежности окна
/// процессу — окно принадлежит другому процессу по определению. Риск задеть
/// чужое окно с тем же заголовком пренебрежим: в худшем случае оно просто
/// выйдет на передний план.
pub fn raise_existing_window() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
        };
        let title = to_wide(crate::app::WINDOW_TITLE);
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if hwnd.is_null() {
            return false;
        }
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
        true
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Короткое модальное сообщение о том, что приложение уже запущено.
/// Нужно на случай, когда поднять окно не удалось (например, первое окно
/// ещё не успело создаться).
pub fn notify_already_running() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND,
        };
        let text = to_wide(concat!(
            "Backup Scheduler уже запущен: работает только один экземпляр.\n\n",
            "Если окно не видно, найдите значок приложения в системном трее ",
            "(область уведомлений) и выберите «Открыть»."
        ));
        let caption = to_wide(crate::app::WINDOW_TITLE);
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
            );
        };
    }
    #[cfg(not(windows))]
    {}
}

#[cfg(windows)]
fn acquire_named(name: &str) -> Option<SingleInstance> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let wide = to_wide(name);
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
    if handle.is_null() {
        // Мьютекс не создан по неизвестной причине — не имеем права блокировать
        // работу приложения: запускаемся без гарантии единственного экземпляра.
        return Some(SingleInstance { handle: std::ptr::null_mut() });
    }
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already {
        unsafe { CloseHandle(handle) };
        return None;
    }
    Some(SingleInstance { handle })
}

#[cfg(not(windows))]
fn acquire_named(_name: &str) -> Option<SingleInstance> {
    Some(SingleInstance {})
}

#[cfg(windows)]
impl Drop for SingleInstance {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        if !self.handle.is_null() {
            unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Строка в UTF-16 с завершающим нулём (для Win32-функций `…W`).
#[cfg(windows)]
fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn second_acquire_of_same_name_is_refused() {
        // В рамках одного процесса мьютекс тот же самый, поэтому повторный
        // захват обязан возвращать отказ — ровно как при втором запуске exe.
        let name = "Local\\BackupScheduler-test-held";
        let first = acquire_named(name);
        assert!(first.is_some(), "первый захват обязан удаться");
        assert!(
            acquire_named(name).is_none(),
            "повторный захват занятого мьютекса обязан отказать"
        );
        drop(first);
        assert!(
            acquire_named(name).is_some(),
            "после освобождения захват снова возможен"
        );
    }

    #[test]
    fn different_names_do_not_interfere() {
        let first = acquire_named("Local\\BackupScheduler-test-a");
        let second = acquire_named("Local\\BackupScheduler-test-b");
        assert!(first.is_some() && second.is_some());
    }
}
