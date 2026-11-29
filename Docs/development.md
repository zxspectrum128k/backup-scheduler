# Разработка

## Окружение

- Windows 10/11 x64.
- Rust stable, тулчейн `x86_64-pc-windows-msvc`.
- Линковка: Visual Studio Build Tools («Desktop development with C++») либо
  другой комплект, дающий `link.exe` и SDK-библиотеки.
- Проверка окружения:

```powershell
cargo --version
cargo check
```

Если `cargo` не найден:

```powershell
$env:Path += ";$env:USERPROFILE\.cargo\bin"
```

## Зависимости

| Крейт | Назначение |
|---|---|
| `eframe` 0.29 | окно + immediate mode GUI (egui) |
| `serde`, `serde_json` | модели и `tasks.json` |
| `chrono` | временные метки версий и журнала |
| `uuid` | идентификаторы заданий |
| `suppaftp` 6 | FTP-клиент (синхронный) |
| `rfd` | системный диалог выбора папки |
| `tray-icon` 0.27 | значок в системном трее и его меню (`muda` — меню) |
| `windows-sys` 0.61 | только `ShowWindow`/`SetForegroundWindow` для возврата окна из трея |

Обновление eframe/egui — с проверкой API `run_native`, `Frame`, шрифтов.

## Сборка, тесты, lint

```powershell
cargo check --all-targets
cargo test
cargo clippy --all-targets
cargo build --release
```

Релизный binary: `target\release\backup_scheduler.exe`
(в release консоль скрыта флагом `windows_subsystem`).

## Сборка установщика

Нужен [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
winget install --id JRSoftware.InnoSetup -e    # при отсутствии прав — в возвышенном терминале
powershell -ExecutionPolicy Bypass -File installer\build.ps1
```

Скрипт `installer\build.ps1` делает `cargo build --release`, вычитывает
версию из `Cargo.toml` и передаёт её в `iscc.exe /DMyAppVersion=…`, кладёт
результат в `dist\BackupScheduler-<версия>-setup.exe`. Флаг `-SkipBuild` —
только инсталлятор, `-Zip` — дополнительно portable-архив.

Особенности `installer\backup_scheduler.iss`:

- **кодировка UTF-8 с BOM** — без BOM кириллица в описаниях заданий и в
  имени вывода портится;
- `PrivilegesRequired=admin` + `PrivilegesRequiredOverridesAllowed=dialog` —
  пользователь выбирает режим «для всех» / «только для меня»; макросы
  `{autopf}`, `{autoprograms}`, `{autodesktop}` и корень реестра `HKA`
  разрешаются по выбранному режиму (HKLM или HKCU). Значение `Root: HK`
  невалидно — используется только `HKA`;
- `AppId` — стабильный GUID, **менять нельзя** (по нему Windows находит
  установку при обновлении и удалении);
- `AppPublisher` / `AppPublisherURL` (`mailto:arthur@osipyan.ru`) — контакт в
  «Программы и компоненты»; `LicenseFile=..\EULA.txt` — страница
  пользовательского соглашения в мастере установки (в разделе 6 файла есть
  полный текст MIT, поэтому отдельный `LICENSE` на странице не нужен). Версия
  приложения берётся из `Cargo.toml`, там же `authors` для окна «О программе»;
- `EULA.txt` копируется в `{app}` — окно «О программе» показывает путь к нему.
  Сам файл **обязан быть UTF-8 с BOM** (как и `.iss`): без BOM Inno Setup
  считает его ANSI, и кириллица на странице соглашения превратится в
  «кракозябры». Проверка BOM:
  `[IO.File]::ReadAllBytes('EULA.txt')[0..2]` → `EF BB BF`;
- `[Code]` при деинсталляции спрашивает про удаление
  `%APPDATA%\BackupScheduler` — по умолчанию «Нет», потому что в режиме «для
  всех» деинсталлятор работает от имени администратора и может показывать
  профиль администратора, а не того пользователя, чьи задания нужны.

Тихая установка для проверки:
`Setup.exe /CURRENTUSER /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`
(режим «для всех» — `/ALLUSERS`).

## Сайт проекта (`website/`)

Статичная страница без сборки и внешних зависимостей: `index.html` (описание,
скриншоты, кнопки скачивания, раздел лицензии), `llms.txt` (индекс для
AI-ассистентов, формат [llmstxt.org](https://llmstxt.org)) и сгенерированные
файлы документации. Страница ссылается на файлы **относительно**
(`EULA.txt`, `LICENSE`, `docs.md`, `docs/...`, `download/...`), поэтому все они
обязаны лежать в `website\` — иначе ссылки битые.

```powershell
powershell -ExecutionPolicy Bypass -File website\build-site.ps1
```

Что делает скрипт:

1. собирает `docs.md` — полная документация одним файлом из `README.md` и
   `Docs\user-guide.md` (заголовки `user-guide` повышаются на уровень, чтобы в
   документе был один H1); относительные ссылки при этом переписываются под сайт:
   `](Docs/x.md)` → `](docs/x.md)`, `](website/x)` → `](x)`;
2. копирует `Docs\*.md` в `website\docs\` (те же документы по темам);
3. копирует `EULA.txt` и `LICENSE` в `website\` — на них ссылается раздел
   лицензии страницы и `llms.txt`;
4. проверяет подготовку: каждую относительную ссылку `index.html` и всех
   markdown-файлов сайта (чтобы нигде не было 404), а также наличие артефактов
   `download\BackupScheduler-<версия>-…`. Замечания печатает и завершается с
   кодом 1.

Домен в файлы не зашивается намеренно: страница, документация и `llms.txt`
ссылаются на файлы относительными путями, поэтому каталог `website\` можно
выложить на любую площадку и в любой подкаталог без правок. Нужен абсолютный
URL (canonical, `og:url`) — его добавляет хостинг или веб-сервер.

Скриптов на странице нет кроме одного инлайн-блока в конце `index.html`:
он навешивает лайтбокс на скриншоты (клик по `.shot-zoom` открывает
`<dialog id="lightbox">`, Esc и крестик закрывают). Это прогрессивное
улучшение: сами ссылки ведут на файлы из `media\`, поэтому без JavaScript и
без внешних библиотек скриншот по-прежнему открывается (в новой вкладке).
Пути берутся из `href` ссылки — добавлять адрес сайта в скрипт не нужно.

`docs.md`, `docs\`, `website\EULA.txt`, `website\LICENSE` — артефакты сборки:
править их руками нельзя (разойдутся с источниками), только перезапуск скрипта.

Перед публикацией:

1. артефакты в `download\` с именами `BackupScheduler-<версия>-setup.exe` и
   `BackupScheduler-<версия>-portable-x64.zip` (их собирает
   `installer\build.ps1 -Zip`); бинарники в git не попадают (`.gitignore`);
2. скриншоты лежат в `website\media\` (`main_windows.webp` — главное окно,
   `add_new_task.webp` — форма задания); при изменении интерфейса их стоит
   обновить, имена в `index.html` при этом сохраняются;
3. проверить, что хостинг отдаёт `.md` текстом (`text/markdown`/`text/plain`),
   а не предлагает скачать.

Кодировки: `.iss`, корневой `EULA.txt` и **любой `.ps1` с кириллицей** — UTF-8
**с** BOM (PowerShell 5.1 без BOM читает файл как ANSI и ломает парсинг);
`llms.txt`, `docs.md`, `docs\*`, `index.html` и копии лицензий в `website\` —
UTF-8 **без** BOM.

## Как добавить

### Алгоритм синхронизации
1. `models.rs`: новый вариант `SyncAlgorithm` + подпись в `label()`.
2. `sync.rs`: ветка в `match task.algorithm` внутри `do_sync`.
3. `app.rs`: короткая подпись в `algo_short`.
Форма (`draft.rs`) использует `SyncAlgorithm::ALL` — радиокнопки появятся сами.

### Тип точки (например SFTP)
1. `models.rs`: новый вариант `Endpoint` (serde tag).
2. `sync.rs`: обработать во всех `match` (list/read/write/delete/version).
3. `draft.rs`: вариант в `DraftEndpoint.kind`, поля формы, `build()`,
   `from_endpoint`.

### Событие прогресса / настройка отображения
1. `sync.rs`: новый вариант в `enum Progress` (или поле у `Progress::Step`);
   отправка — через `Reporter` (`info()` / `step()`), чтобы не терять
   централизованный учёт `done/total`.
2. `app.rs`: разобрать событие в `process_events`, обновить `TaskStatus`
   (`done` / `total` / `copied`) и вывод (`tasks_table`, `log_view`,
   `log_tab_title`).
3. Если событие дорогое — гейтить его отправку настройкой задания и
   троттлить `ctx.request_repaint()` в `run_task`.
4. Новая настройка задания: поле в `Task` обязательно с `#[serde(default)]`
   (совместимость со старыми `tasks.json`) + поле/чекбокс в `TaskDraft`
   (`Default`, `from_task`, `build`).

### Долгая операция с возможностью отмены
Флаг `Arc<AtomicBool>` создаётся в `run_task`, кладётся в `BackupApp::cancels`
и передаётся в `sync::run_sync(task, &cancel, report)`. Любой новый рабочий
цикл движка обязан вызывать `check_cancel(cancel)?` (на каждой итерации
обработки файлов и на каждой директории обхода); при отмене — возвращать
`Err(STOP_MESSAGE.to_string())`, чтобы UI показал «⏹ Остановлено», а не
«✖ Ошибка». Кнопка в таблице выставляет флаг (`Ordering::Relaxed`) и
`TaskStatus::stopping`.

### Расписание автозапуска (реализовано)

- Модель: `Schedule` + `ScheduleKind` в `models.rs` (`validate()` — время
  `ЧЧ:ММ`, ненулевой интервал, непустой список дней; `next_run(after)` —
  ближайший запуск строго позже `after`; `short_label()` — подпись строки).
  Всё поле `Task::schedule` — `#[serde(default)]`.
- Форма: `TaskDraft::schedule_ui` + `build_schedule()`; поля черновика —
  `schedule_*` (индекс типа, строки времени/интервала, `Vec<usize>` дней).
- Исполнение: поток `spawn_scheduler` (`app.rs`) с тиком `SCHEDULER_TICK`;
  запускает прогон **сам** через `spawn_worker` и шлёт в UI `UiMsg::Started`.
  Новый тип расписания = вариант `ScheduleKind` + ветка в `next_run()` —
  поток и UI менять не нужно.
- Снимок расписаний (`SchedMap`) обновляется из `persist()`; любой новый
  путь изменения `self.tasks` обязан вызвать `persist()` или
  `refresh_scheduler()`, иначе планировщик будет работать старыми данными.

### Трей, закрытие окна, выход из приложения

- В eframe 0.29 **нет** `App::on_close_event`; закрытие отменяется в `update()`:
  `close_requested()` → `ViewportCommand::CancelClose` (+ `Visible(false)`).
  Возврат окна — `Visible(true)` + `Focus`.
- `MenuEvent`/`TrayIconEvent` в `tray-icon` — глобальные каналы: читай либо
  `try_recv()` в `update()`, либо `recv()` в отдельном потоке. Выбран второй
  вариант, чтобы «Выйти» работал при скрытом окне. Оба ресивера сразу двумя
  потоками ловить нельзя.
- Значок создаётся на UI-потоке (`build_tray()` в `BackupApp::new`) — на
  Windows нужен работающий событийный цикл окна; `Icon::from_rgba` принимает
  аргументы в порядке `(rgba, width, height)`.
- **При скрытом окне кадров нет** (проверено): `update()` не вызывается, пока
  окно скрыто, поэтому `ViewportCommand::Visible` из трея не работает — окно
  показывают через Win32 `ShowWindow`/`SetForegroundWindow` (`show_main_window`,
  зависимость `windows-sys`). Заголовком окна править нельзя — по нему оно и
  находится (`app::WINDOW_TITLE`).
- Пока окно скрыто, канал UI не вычитывается: рабочий поток отбрасывает
  `Progress::Info` при длине больше `UI_CHANNEL_LIMIT`, а `Done`/`Step` шлёт
  всегда. Флаг отмены из `cancels` удаляет **сам рабочий поток** — иначе
  планировщик считал бы задание занятым, пока окно не откроют.
- Флаг `exiting` (`Arc<AtomicBool>`) согласует выход: UI ставит его и закрывает
  окно; если за 2 с процесс не завершился (окно скрыто, кадров нет), поток трея
  вызывает `std::process::exit(0)` — данные заданий к этому моменту сохранены.
- Если `build_tray()` вернул `None` (оболочка без области уведомлений),
  закрытие окна работает как обычно — приложение не должно оставаться без
  возможности выхода.

### Автозагрузка (реестр)

`src/autostart.rs`: `is_enabled()` / `set_enabled(bool)` через `reg.exe`
(`query|add|delete HKCU\...\CurrentVersion\Run /v BackupScheduler`), окно
консоли скрыто `CREATE_NO_WINDOW`. Крейтов для реестра не добавляй.
Переключатель в шапке откатывает значение при ошибке.

## Отладка

- Логи движка видны на вкладке **Log**; в debug-сборке консоль активна
  (`windows_subsystem` только в release) — туда идут `eprintln!`.
- FTP удобно проверять на `vsftpd`/FileZilla Server в localhost.
- SMB: `New-SmbShare` в PowerShell для тестовой шары.

## Тесты

```powershell
cargo test
```

Модульные тесты в `src/sync.rs`:
- `versioned_rel_*` — формирование имён старых версий;
- `parses_unix_list_line_*`, `detects_directory_flag_position` — парсер FTP LIST;
- `reporter_sends_steps_when_progress_bar_enabled`,
  `reporter_is_silent_without_progress_bar` — `Reporter` шлёт `Progress::Step`
  только при включённом прогресс-баре;
- `run_sync_emits_steps_only_with_progress_bar` — сквозной прогон на двух
  временных локальных директориях: три шага прогресса с корректным `total`,
  ноль шагов при выключенном прогресс-баре, файлы реально скопированы;
- `run_sync_stops_on_cancel_flag` — при выставленном флаге отмены прогон
  завершается `Err(STOP_MESSAGE)` и ни один файл не копируется.

Модульные тесты в `src/storage.rs` (тоже на временных директориях):

- `migrate_legacy_copies_old_file` — старый `tasks.json` копируется в новую
  директорию, оригинал сохраняется;
- `migrate_legacy_keeps_existing_new_file` — если новый файл уже есть,
  миграция не перезаписывает его;
- `migrate_legacy_without_old_file_creates_nothing` — без старого файла
  ничего не создаётся.

Модульные тесты в `src/models.rs` (расписание и совместимость `tasks.json`):

- `old_tasks_json_without_schedule_loads_disabled` — файл без поля `schedule`
  читается, расписание выключено;
- `schedule_v02_fields_default_to_previous_behaviour` — расписание из файла
  версии 0.2 (без `on_missed`, `on_busy`, повторов) получает значения по
  умолчанию, совпадающие с поведением 0.2;
- `task_without_last_run_fields_loads_empty` — задание без `last_run`,
  `last_ok`, `last_summary` читается (поля `None`) и корректно проходит
  serde-раундtrip с заполненными полями;
- `schedule_roundtrip_keeps_fields` — serde-раундtrip всех полей, включая
  новые политики;
- `schedule_validates_time_and_days` — время `25:70`, пустой список дней и
  нулевой интервал отклоняются, выключенное расписание не проверяется;
- `validate_rejects_bad_retry_settings` — больше `MAX_RETRIES` повторов и
  пауза 0 (или больше суток) отклоняются;
- `daily_next_run_is_tomorrow_when_time_passed`,
  `weekly_next_run_skips_unselected_days`,
  `interval_next_run_and_disabled_schedule` — расчёт ближайшего запуска
  (опорная дата 28.11.2026 — суббота);
- `missed_slot_finds_past_daily_time_only_once`,
  `missed_slot_for_weekly_and_interval` — поиск пропущенного момента:
  «догонять» только если задание не выполнялось позже слота, интервал
  догоняется лишь после первого запуска;
- `retry_plan_respects_attempt_and_pause` — повтор только для включённого
  расписания, нумерация попыток с 1, попытка больше `retries` отклоняется.

Тест в `src/autostart.rs` проверяет только формат команды автозапуска (кавычки
и абсолютный путь): реестр из тестов не изменяется.

Ручная проверка трея и автозапуска (`cargo run`): крестик прячет окно, значок
остаётся; «Открыть» возвращает окно, «Выйти» завершает процесс
(`Get-Process backup_scheduler` пустой); переключатель «Автозагрузка»
соответствует `reg query HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v BackupScheduler`.

Реальный `%APPDATA%` тестами не трогается: проверяется чистая функция
`migrate_legacy(legacy, target)`.

## Конвенции

- Комментарии и UI-строки на русском.
- `snake_case` функции, `PascalCase` типы; публичные элементы — с `///`.
- Ошибки движка — человекочитаемые `String` с контекстом операции.
- В egui 0.29 нет `TabPanel` (перенесён в `egui_dock`) — вкладки собираются
  вручную: `ui.selectable_value(&mut self.tab, Tab::X, заголовок)` и `match`.
- Долгие вычисления и ввод-вывод — вне потока UI; в поток UI только
  `mpsc`-события + `ctx.request_repaint()`.
