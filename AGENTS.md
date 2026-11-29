# AGENTS.md — инструкция для AI-агентов

Этот файл помогает автономным coding-агентам быстро ориентироваться в проекте.

## Что это

Windows GUI приложение (Rust) для заданий резервного копирования директорий:
источник и назначение — локальная директория, FTP или Samba(SMB); три
алгоритма синхронизации; запуск заданий кнопкой или по расписанию; окно
сворачивается в системный трей.

## Структура

```
src/
  main.rs      — точка входа, окно eframe, регистрация модулей
  app.rs       — BackupApp: вкладки «Задания»/«Log», таблица заданий,
                 статусы с прогрессом, лог, «О программе», трей,
                 поток-планировщик (spawn_scheduler) и поток событий трея
  draft.rs     — форма создания/редактирования задания (черновик + валидация,
                 в том числе расписания)
  models.rs    — Endpoint (Local/Ftp/Smb), SyncAlgorithm,
                 Schedule/ScheduleKind + MissedRunPolicy/BusyPolicy/повторы,
                 Task (serde)
  autostart.rs — автозагрузка в Windows (reg.exe, HKCU ...\Run)
  single_instance.rs — только один экземпляр: именованный мьютекс Windows
                 (CreateMutexW), отказ второму процессу + показ окна первого
  storage.rs   — персист заданий в %APPDATA%\BackupScheduler\tasks.json
                 (атомарная запись + разовая миграция из папки exe)
  sync.rs      — движок синхронизации: локальный обход, UNC (SMB), FTP (suppaftp),
                 события Progress::{Info,Step,Done} через Reporter
Docs/          — документация (архитектура, руководство, алгоритмы, разработка)
installer/     — backup_scheduler.iss (Inno Setup 6) + build.ps1 (сборка установщика)
deploy/        — release.ps1 (цикл релиза: версия → сборка → артефакты → сайт →
                 FTP) и deploy-site.ps1 (закачка website\ по доступам из .env)
.env_example   — шаблон FTP-доступа для выкладки; заполненный .env в git не входит
dist/          — артефакты установщика (в .gitignore)
website/       — index.html (страница), llms.txt, docs.md + docs/ и копии
                 EULA.txt/LICENSE (всё это собирает website\build-site.ps1),
                 media/ (скриншоты), download/ (бинарники релиза, в .gitignore)
EULA.txt       — пользовательское соглашение на русском (UTF-8 с BOM, в разделе 6
                 — полный текст MIT). Показывается в мастере установки
LICENSE        — MIT
Planned.md     — план развития
```

## Ключевые соглашения

- **GUI**: egui/eframe 0.29; весь текст интерфейса — на русском; шрифт
  Segoe UI подгружается из `C:\Windows\Fonts` (корректная кириллица).
- **Относительные пути** внутри дерева файлов везде используют `/`; для
  Windows FS конвертирует `Path::join`.
- **Данные пользователя**: `tasks.json` лежит в `%APPDATA%\BackupScheduler`
  (`storage::data_dir`), а не рядом с exe — иначе установка в `Program Files`
  лишает приложение права на запись. `storage::migrate_legacy` однократно
  копирует старый файл из папки exe (оригинал не удалять). Если `APPDATA`
  недоступна — фолбэк на директорию exe (портативный режим).
- **SMB реализован через UNC** `\\host\share` + `std::fs`; авторизация —
  `net use` (CREATE_NO_WINDOW). Не добавляй сторонние SMB-крейты без нужды.
- **FTP**: крейт `suppaftp = "6"` (синхронный API: `FtpStream::connect`,
  `login`, `cwd`, `list`, `size`, `rm`, `rmdir`, `rename`,
  `retr_as_stream`, `put_file`). LIST парсится `parse_list_name` (Unix-формат).
- **Потоки**: прогон стартует из `spawn_worker` (общая для кнопки
  «Запустить» и планировщика); в UI — `UiMsg::{Progress, Started, TrayMenu}`
  через `std::sync::mpsc` + `ctx.request_repaint()`. Не блокируй поток UI.
  Общее между потоками состояние — `Arc<Mutex<HashMap<..>>>`: `cancels`
  (флаги отмены), `schedule` (снимок `SchedEntry { task, next_due, catchup }`)
  и `retries` (очередь повторов `RetryEntry { task, attempt, due }`).
- **Прогресс**: `Progress::Info` (строки журнала) отправляются всегда;
  `Progress::Step { done, total, copied }` — только при
  `Task::show_progress_bar` (галочка в форме), иначе переписка и
  перерисовки на каждый файл замедляют большие прогоны. Без галочки
  `request_repaint()` троттлится (~8/с), `Done` — всегда немедленно.
- **Вкладки** (`Задания` / `Log`) собраны вручную из `ui.selectable_value`:
  в egui 0.29 `TabPanel` отсутствует (перенесён в `egui_dock`).
- **Отмена выполнения**: `spawn_worker` создаёт `Arc<AtomicBool>` и кладёт в
  `BackupApp::cancels`; `sync::run_sync(task, &cancel, report)` проверяет его
  через `check_cancel()` в обходах и перед каждым файлом, возвращая
  `Err(STOP_MESSAGE)`. Любая новая петля движка обязана проверять флаг.
  В таблице заданий кнопка «⏹ Остановить».
- **Расписание автозапуска**: модель `Schedule`/`ScheduleKind` (models.rs) с
  `validate()`, `next_run(after)` (строго позже `after`) и `short_label()`;
  поле `Task::schedule` — с `#[serde(default)]`. Поток `spawn_scheduler`
  сравнивает `now` с `next_due` и **сам** запускает прогон (чтобы автозапуск
  работал и в трее), в UI только `UiMsg::Started { note }`. Снимок
  пересчитывается из `persist()`; живой прогон не дублируется (занято в
  `cancels`).
- **Политики расписания (v0.3)** — все с `#[serde(default)]`, дефолты
  повторяют поведение v0.2: `on_missed` (`Skip`/`RunOnceOnStart`, догон ставит
  `BackupApp::queue_missed_runs` при старте, запись помечена `catchup`),
  `on_busy` (`Postpone`/`Skip` — ветка в `spawn_scheduler`), `retries` +
  `retry_after_minutes`. Расчёт — чистые функции модели
  (`Schedule::missed_slot`, `Schedule::retry_plan`), они покрыты тестами.
  **Повторы планирует рабочий поток** (он видит `Progress::Done`), а
  планировщик лишь исполняет очередь `retries`: при скрытом окне `update()` и
  `process_events` не выполняются вовсе, поэтому завязывать учёт попыток на UI
  нельзя. Остановку (`STOP_MESSAGE`) не повторяем; ручной запуск и удаление
  задания очищают очередь.
- **Итоги последнего запуска**: `Task::{last_run, last_ok, last_summary}`
  (`last_run` — строка `%d.%m.%Y %H:%M`, `STAMP_FORMAT`). Пишутся в
  `mark_started` (дата старта, старый итог сбрасывается) и в `process_events`
  по `Done`, затем `persist()`. В `BackupApp::new` из них инициализируются
  `statuses`. В форме задания этих полей нет, поэтому `apply_draft` обязан
  перенести их из существующего задания (`TaskDraft::build` возвращает `None`).
- **Кодировки**: `installer\backup_scheduler.iss` и `EULA.txt` — UTF-8 **с BOM**
  (Inno Setup иначе ломает кириллицу). `website\llms.txt`, `website\docs.md` и
  `website\index.html` — UTF-8 **без BOM**. `website\docs.md`, `website\docs\*`
  и копии `website\EULA.txt` / `website\LICENSE` генерируются скриптом
  `website\build-site.ps1`, руками их не править. Сам скрипт (как и любой `.ps1`
  с кириллицей) обязан быть UTF-8 **с BOM**: PowerShell 5.1 иначе читает его как
  ANSI и ломает парсинг.
- **Трей и закрытие окна**: у `eframe::App` в 0.29 нет `on_close_event` —
  в `update()` проверять `close_requested()` и отвечать
  `ViewportCommand::CancelClose` + `Visible(false)`. События меню читает
  отдельный поток (`MenuEvent::receiver().recv()`), `exiting` согласует выход.
  **Важно**: при скрытом окне кадров нет, поэтому «Открыть» делает Win32
  `ShowWindow` (`show_main_window`), а рабочий поток сам снимает свой флаг из
  `cancels` и режет `Progress::Info` при переполнении канала. Заголовок окна —
  `app::WINDOW_TITLE`, он используется для поиска HWND.
- **Автозагрузка**: только функции `autostart::is_enabled/set_enabled`
  (`reg.exe` + CREATE_NO_WINDOW, значение `BackupScheduler` в
  `HKCU\...\CurrentVersion\Run`); реестровые крейты не добавлять.
- **Единственный экземпляр**: `single_instance::acquire()` — самая первая
  операция `main`, держатель (`_single_instance`) обязан жить до конца `main`.
  Реализация — именованный мьютекс `Local\BackupScheduler.SingleInstance`
  (`CreateMutexW`, `windows-sys`; фичи `Win32_Foundation`, `Win32_Security`,
  `Win32_System_Threading`). При отказе второй процесс показывает окно первого
  (`raise_existing_window`: `FindWindowW` по `app::WINDOW_TITLE` без проверки
  владельца — окно принадлежит другому процессу) либо `MessageBoxW`, и завершается
  с кодом 0. Lock-файлы не использовать: мьютекс исчезает вместе с процессом.
- В колонке статуса таблицы — только статус и (опционально) прогресс-бар;
  имена файлов выводятся исключительно на вкладке `Log`.
- Секундные сбои из-за `unwrap` недопустимы в путях выполнения: движок
  возвращает `Result<_, String>`.

## Команды

```powershell
cargo check --all-targets   # быстрая проверка типов
cargo test                  # модульные тесты (sync, storage, models, autostart)
cargo clippy --all-targets  # линтер (должен быть без предупреждений)
cargo build --release       # релизная сборка
powershell -ExecutionPolicy Bypass -File installer\build.ps1   # установщик в dist\
powershell -ExecutionPolicy Bypass -File website\build-site.ps1  # docs.md, docs\, лицензии, проверка ссылок
powershell -ExecutionPolicy Bypass -File deploy\release.ps1 -SetVersion 0.4.0   # релиз «под ключ» (нужен .env)
powershell -ExecutionPolicy Bypass -File deploy\deploy-site.ps1 -Probe          # только проверить FTP-доступ
```

Если `cargo` не в PATH: `$env:Path += ";$env:USERPROFILE\.cargo\bin"`.

## Частые задачи

- **Новый алгоритм**: добавь вариант в `SyncAlgorithm` (models.rs), обработай
  в `do_sync` (sync.rs), добавь подпись в `algo_short` (app.rs) и пункт
  радиокнопок формы (draft.rs подхватит `SyncAlgorithm::ALL` автоматически).
- **Новый тип точки**: расширь `Endpoint` + все `match` в sync.rs,
  `DraftEndpoint` в draft.rs, `storage` менять не нужно (serde tag).
- **Новый тип расписания**: вариант в `ScheduleKind` + обработка в
  `Schedule::validate` и `Schedule::next_run` (models.rs); радиокнопки формы и
  поток-планировщик подхватят `ScheduleKind::ALL` сами.
- **Новая настройка поведения планировщика** (как `on_missed`/`on_busy`):
  enum с `#[derive(Default)]` + константа `ALL` и `label()` в models.rs, поле
  `Schedule` с `#[serde(default)]` (дефолт = прежнее поведение), индексы
  черновика (`schedule_*` в `Default`/`from_task`/`build_schedule`) и ветка
  исполнения в `spawn_scheduler`/`queue_missed_runs` — не в `process_events`.
- **Новый пункт меню трея**: константа id + `MenuItem` в `build_tray`
  (app.rs), разбор в `spawn_tray_events` и `BackupApp::on_tray_menu`.
- **Новое поле `Task`**: обязательно `#[serde(default)]` (старые
  `tasks.json`), плюс поле в `TaskDraft` (`Default`, `from_task`, `build`).
  Если поле **не** входит в форму (как `last_run`/`last_ok`/`last_summary`),
  `build` возвращает `None`/дефолт, а `apply_draft` обязан перенести значение
  из редактируемого задания — иначе оно потеряется при первой же правке.
- **Новое событие прогресса**: вариант в `Progress` (sync.rs), отправка через
  `Reporter`, разбор в `process_events` и вывод в `tasks_table` /
  `log_view` / `log_tab_title` (app.rs).
- **Новый релиз**: `deploy\release.ps1 -SetVersion <версия>` — она обновляет
  `Cargo.toml` (источник версии) и все упоминания версии в `README.md`,
  `EULA.txt`, `website\index.html`, `website\llms.txt`, собирает инсталлятор и
  portable-ZIP, кладёт их в `website\download\` и выкладывает сайт на FTP
  (доступы — `.env`). Версии в этих файлах руками не правь и не заводи
  «стабильную» ссылку вида `latest`: имена артефактов всегда с версией.
- **Новое место на сервере / другой хостинг**: меняется только `.env`
  (`FTP_SERVER`, `FTP_PATH`); домен и пути в файлы сайта и скрипты не зашивать.

## Тестирование

Модульные тесты в `src/sync.rs`: версионирование имён, парсер LIST,
`Reporter` (шаги прогресса только при включённом прогресс-баре), сквозной
прогон `run_sync` на двух временных локальных директориях и остановка по
флагу отмены (`STOP_MESSAGE`).
Модульные тесты в `src/storage.rs`: `migrate_legacy_*` — копирование старого
`tasks.json` в новую директорию, невмешательство, если новый файл уже есть,
и отсутствие побочных эффектов без старого файла (тестируется на временных
директориях, без обращения к реальному `%APPDATA%`).
Модульные тесты в `src/models.rs`: совместимость старого `tasks.json` без
поля `schedule` и без новых полей (`schedule_v02_fields_*`,
`task_without_last_run_fields_*`), serde-раундtrip расписания и задания,
валидация времени/дней/интервала и повторов (`validate_rejects_bad_retry_settings`),
расчёт `next_run` (ежедневно, по дням недели, интервал), поиск пропущенного
момента (`missed_slot_*`) и планирование повторов (`retry_plan_*`).
В `src/autostart.rs` тестируется только формат команды автозапуска — реестр
не трогается.
Модульные тесты в `src/single_instance.rs`: повторный захват мьютекса того же
имени отказывает, после освобождения захват снова возможен, имена не мешают
друг другу (реальные прогоны двух процессов не запускаются).
UI-сценарии (трей: крестик прячет окно, «Выйти» завершает процесс;
переключатель «Автозагрузка» = значение в `HKCU\...\Run`) — вручную, через
`cargo run`. Сценарии v0.3: выполнить задание, закрыть и открыть приложение —
дата, статус и итог сохранены; сжать окно до минимума — кнопки колонки
«Действия» достаются горизонтальным скроллом; задание с `Догнать один раз`
запускается при старте; прогон с ошибками и включёнными повторами делает
ровно `retries` попыток через указанную паузу (проверить в логе), а остановка
кнопкой повторов не вызывает.
Кодировки проверяются побайтно: у `.iss` и `EULA.txt` первые байты `EF BB BF`,
у `website\llms.txt`, `website\docs.md` и `website\index.html` BOM быть не
должно (`[IO.File]::ReadAllBytes($p)[0..2]`).
FTP/SMB-интеграцию проверяй на реальном сервере; инсталлятор — тихой установкой:
`dist\...-setup.exe /CURRENTUSER /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`,
затем деинсталляция `unins000.exe /VERYSILENT` (вопросы в `[Code]` в тихом
режиме не показываются).

## Не делай

- Не переводи интерфейс на другой язык и не ломай кириллицу (тест-строки в UI).
- Не меняй формат `tasks.json` без миграции (существующие файлы у юзеров).
- Не возвращай `tasks.json` в директорию exe и не удаляй legacy-копию: в
  режиме «для всех» (Program Files) приложение не сможет писать туда, а
  удаление старого файла лишает пользователя отката.
- Не меняй `AppId` в `installer\backup_scheduler.iss` и не переводи `.iss`
  из UTF-8 с BOM в другую кодировку — сломается обновление установок и
  кириллица в интерфейсе установщика. По той же причине `EULA.txt`
  (он же `LicenseFile`) обязан оставаться UTF-8 **с BOM**.
- Не переводи sync.rs на async без крайней необходимости.
- Не правь `website\docs.md`, `website\docs\` и копии `website\EULA.txt` /
  `website\LICENSE` вручную — всё это генерирует `website\build-site.ps1` из
  `README.md`, `Docs\` и текстов в корне репозитория; правь источники и
  перезапускай скрипт.
- Не выкладывай сайт, не запустив `website\build-site.ps1`: он же проверяет, что
  каждая относительная ссылка `index.html` ведёт на существующий файл и что в
  `website\download\` есть артефакты нужной версии (иначе exits 1). Закачка —
  только `deploy\deploy-site.ps1` (он вызывает проверку сам).
- Не клади FTP-доступы ни в код, ни в примеры, ни в комментарии: единственный
  источник — `.env` (в `.gitignore`), шаблон — `.env_example`. Не печатай
  `FTP_PASSWORD` в вывод скриптов и не передавай его в командной строке
  (curl получает его через `--config -` со stdin). Пароли из `.env` не
  подставляй в сообщения, логи и примеры документации.
- Не удаляй на сервере артефакты старых версий без явной команды: на них могут
  ссылаться внешние обзоры (удаляет только `-PruneOld`).
- Не копируй лицензионный текст в несколько мест: канон — `LICENSE` (MIT) и
  `EULA.txt` (русский, с MIT в разделе 6); в README, на сайте и в окне
  «О программе» — только краткие пересказы со ссылками, а копии в `website\`
  создаёт скрипт.
