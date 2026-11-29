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

Исключение — **внешние** ресурсы, которые не зависят от площадки: репозиторий
`https://github.com/zxspectrum128k/backup-scheduler` (ссылки в навигации,
разделе «Установка», футере `index.html` и в `llms.txt`). Проверка ссылок из
`build-site.ps1` абсолютные `http(s)`-адреса не проверяет — только относительные
пути, которые обязаны вести на существующий файл.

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

## Релиз и публикация на FTP

Выкладка — это `website\` целиком (вместе с `download\`) на FTP-хостинг. Чтобы
не делать руками четыре шага (сборка → артефакты → версии в тексте → закачка),
в `deploy\` лежат два скрипта; оба используют только штатный `curl.exe` из
состава Windows 10/11, дополнительных зависимостей нет.

### Доступ (`\.env`)

Параметры соединения — в файле `.env` в корне репозитория. Он **не попадает в
git** (`.gitignore`), шаблон `.env_example` — попадает:

```powershell
Copy-Item .env_example .env   # затем заполнить своими значениями
```

Обязательные поля: `FTP_SERVER` (хост, можно `хост:порт`, без схемы `ftp://`),
`FTP_USER`, `FTP_PASSWORD`, `FTP_PATH` (каталог, куда ложится содержимое
`website\`: на сервере получится `<FTP_PATH>/index.html`,
`<FTP_PATH>/download/…`). Необязательные: `FTP_PORT`, `FTP_TLS` (явный FTPS /
AUTH TLS; при `FTP_PORT=990` — implicit FTPS), `FTP_PASSIVE`,
`FTP_TLS_INSECURE` (не проверять сертификат).

Пароль в командную строку не попадает: скрипт передаёт его в curl через
`--config -` со stdin. Перед выкладкой скрипт останавливается, если `.env`
случайно добавлен в индекс git (`git rm --cached .env`).

### Основной цикл — `deploy\release.ps1`

```powershell
.\deploy\release.ps1 -SetVersion 0.4.0        # новый релиз «под ключ»
.\deploy\release.ps1                          # выложить текущую версию
.\deploy\release.ps1 -SkipBuild               # артефакты уже собраны в dist\
.\deploy\release.ps1 -SkipUpload              # только собрать и проверить сайт
.\deploy\release.ps1 -SetVersion 0.4.0 -DryRun  # показать, что изменится
```

Шаги (порядок важен):

1. `-SetVersion` — новая версия в `Cargo.toml`: он остаётся единственным
   источником версии (из него же берёт версию `installer\build.ps1`);
2. **синхронизация упоминаний версии** по `Cargo.toml` в `README.md`,
   `EULA.txt`, `website\index.html` (ссылки `download/…`, «версия …» в шапке,
   `<code>` в разделе установки, футер) и `website\llms.txt`; затем контроль,
   что в этих файлах не осталось ссылки на другую версию;
3. `installer\build.ps1 -Zip` → `dist\BackupScheduler-<версия>-setup.exe` и
   `-portable-x64.zip` (флаг `-SkipBuild`);
4. копирование обоих артефактов в `website\download\`;
5. `deploy\deploy-site.ps1` — проверка сайта и закачка;
6. печать команды для фиксации релиза (`git commit`, `git tag v<версия>`).

Кодировки сохраняются побайтно: `EULA.txt` остаётся UTF-8 **с** BOM, файлы
сайта — UTF-8 **без** BOM. Правки версий идут регулярками с опережением
(`(?<=BackupScheduler-)…`, `(?<=версия )…`, `(?<=версии файлов: )…`,
`(?<=Backup Scheduler )…`), поэтому заменяется только сама версия, а текст
вокруг неё не трогается. Версию в `EULA.txt` скрипт обновляет, а дату редакции
— нет, её правят руками при содержательных изменениях соглашения.

### Закачка — `deploy\deploy-site.ps1`

```powershell
.\deploy\deploy-site.ps1                  # проверка + полная выкладка
.\deploy\deploy-site.ps1 -Probe           # только проверка доступа (см. ниже)
.\deploy\deploy-site.ps1 -DryRun          # план: файлы и URL, без изменений
.\deploy\deploy-site.ps1 -SkipChecks      # не пересобирать docs перед выкладкой
.\deploy\deploy-site.ps1 -PruneOld        # удалить на сервере артефакты других версий
.\deploy\deploy-site.ps1 -EnvFile D:\secrets\bs-production.env   # другой файл доступа
```

1. читает и проверяет `.env` (обязательные поля, `.env` не в git-индексе);
2. запускает `website\build-site.ps1` — он пересобирает `docs.md`, `docs\`,
   копии лицензий и проверяет ссылки и наличие артефактов `download\`;
   замечания = выход с кодом 1 = выкладка не начинается;
3. грузит файлы: сначала `download\`, затем `docs\` и `media\`, и в последнюю
   очередь `index.html` и `llms.txt` — чтобы ссылки на новую версию появились,
   когда файлы уже на месте. Каталоги на сервере создаются сами
   (`--ftp-create-dirs`);
4. не выкладывает служебное: `download\README.md` и `build-site.ps1`
   (список `$Exclude`);
5. проверяет результат листингом `download\` — если установщика или ZIP-а
   нужной версии там нет, скрипт завершается с ошибкой.

Артефакты старых версий на сервере **не удаляются** (на них могут вести
внешние ссылки) — только по `-PruneOld`, и только строго по маске
`BackupScheduler-<версия>-(setup.exe|portable-x64.zip)`.

### Проверка доступа: `-Probe`

Перед первым релизом (и после смены пароля) полезно проверить доступ, ничего
не выкладывая:

```powershell
.\deploy\deploy-site.ps1 -Probe
```

Скрипт листит `FTP_PATH`, сообщает, есть ли на сервере `download`, `docs`,
`media`, `index.html`, затем заливает `.backup-scheduler-deploy-probe.tmp`,
удаляет его и подтверждает право на запись. Код curl `67` = `530` — сервер
отклонил логин/пароль (или требует FTPS: `FTP_TLS=true`).

### Частые проблемы

| Что видно | Что это значит и что делать |
| --- | --- |
| `curl: (67) Access denied: 530` / `530 Login authentication failed` | Неверные `FTP_USER`/`FTP_PASSWORD`. Проверь регистр и раскладку; логин хостинга часто вида `user@домен` или с префиксом аккаунта. Если аккаунт создан давно — поменяй пароль в панели и обнови `.env`. |
| `530` только при `FTP_TLS=false`, а с `FTP_TLS=true` вход проходит | Сервер требует шифрование: оставь `FTP_TLS=true`, для самоподписанного сертификата добавь `FTP_TLS_INSECURE=true`. |
| `curl: (9) Remote directory not found` (или `550`) | Неверный `FTP_PATH`. Учитывай, что путь берётся от корня FTP-аккаунта, а не от корня диска. |
| Таймаут (`curl: (28)`) или «соединение сброшено» | Сервер недоступен, порт закрыт файрволом, либо временная блокировка после серии неудачных входов — подожди и повтори `-Probe`. |
| Листинг не читается (`curl: (5)`), при этом загрузка идёт | Пассивный режим не подходит: `FTP_PASSIVE=false` (активный режим требует открытых портов от клиента). |
| Ошибка handshake/сертификата при FTPS | Самоподписанный сертификат: `FTP_TLS_INSECURE=true` (или `FTP_PORT=990` для implicit FTPS). |

Быстрая самодиагностика без скрипта (пароль в командной строке не светится):

```powershell
'user = "ЛОГИН:ПАРОЛЬ"' | curl.exe --config - --silent --show-error --list-only ftp://ХОСТ:21/ПУТЬ/
```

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

### Единственный экземпляр

`src/single_instance.rs`: `acquire()` создаёт именованный мьютекс
`Local\BackupScheduler.SingleInstance` (`CreateMutexW`) и возвращает держатель;
`ERROR_ALREADY_EXISTS` → `None`. Вызов — самая первая операция `main`,
держатель обязан жить до её конца (он и удерживает мьютекс). Отказ обрабатывается
там же: `raise_existing_window()` поднимает окно работающего процесса, а если
оно ещё не создано — `notify_already_running()` (`MessageBoxW`), затем `main`
возвращает `Ok(())`, процесс завершается кодом 0.

Почему мьютекс, а не lock-файл: он исчезает вместе с процессом (падение,
завершение в диспетчере задач), поэтому блокиратор не «запоминается», и проверка
атомарна — два одновременных первых запуска не проскочат оба. Префикс `Local\`
означает пределы терминальной сессии: разные пользователи одной машины не
мешают друг другу.

`CreateMutexW` в `windows-sys` 0.61 закрыт сразу тремя фичами —
`Win32_System_Threading`, `Win32_Foundation` и `Win32_Security` (тип параметра
`SECURITY_ATTRIBUTES`); без последней функция не компилируется, и это неочевидно.

Проверка вручную: запусти `cargo run` (или установленное приложение), затем
тот же exe ещё раз — второго окна и второго значка трея не появится, а
существующее окно выйдет на передний план (в том числе спрятанное в трей).
Переключатель в шапке откатывает значение при ошибке.

## Консоль `bsctl` (v0.4)

CLI для скриптов и ИИ-агентов: `bsctl task list|add|edit|rm|run|stop|status`
(`bsctl --help` — полная справка с форматом JSON и кодами возврата; команды
принимаются и с префиксом `task`, и без него). Приложение и утилита работают с
одной директорией данных — поэтому важно, кто и как договаривается между
процессами.

**Разделение целей сборки.** `src/lib.rs` — библиотека (модель, хранилище,
движок, `runs`, `ipc`, `cli`), `src/main.rs` — GUI (`backup_scheduler.exe`,
модули `app` и `draft` объявлены там же: они тянут eframe, трей и `rfd`),
`src/bin/bsctl.rs` — консоль (`bsctl.exe`). Причина — не только вес eframe:
релизный GUI собирается с `windows_subsystem = "windows"` и печатал бы в stdout
«в пустоту», а `single_instance::acquire()` нужен только окну. `bsctl` мьютекс
единственного экземпляра **не** захватывает: окон он не поднимает, а от гонок
в файлы его берегут замки `ipc`.

**Договор между процессами.**

| Механизм | Что защищает |
|---|---|
| `ipc::acquire_tasks()` / `acquire_runs()` | «прочитали → изменили → записали» по `tasks.json` и `runs.json` (именованные мьютексы `Local\BackupScheduler.*Lock`) |
| `std::sync::Mutex` внутри `ipc::acquire` | тот же файл от гонок *потоков одного* процесса: мьютекс Windows реентабелен для потока-владельца, поэтому сам по себе он их не разделяет |
| `runs::ActiveRun` + heartbeat в `runs.json` | один прогон на задание: второй процесс видит свежую незавершённую запись и отказывает; запись убитого процесса протухает (`STALE_AFTER_SECS`) и не блокирует |
| `runs::request_stop` / `stop_requested` / `clear_stop` (каталог `stops\`) | остановка прогона из другого процесса: рабочий поток проверяет файл-маркер рядом с флагом отмены |
| `storage::ENV_DATA_DIR` = `BACKUP_SCHEDULER_DATA_DIR` | переопределение директории данных (тесты, портативный режим) |
| `app::sync_with_disk`, `DISK_POLL` = 2 с | GUI видит правки консоли и прогоны консоли; `reload_tasks` сравнивает содержимое и не затирает ввод пользователя без изменений |

**Как добавить команду.** 1) вариант в `cli::Command`; 2) разбор в `cli::parse`
(чистая функция, без побочных эффектов — поэтому покрывается тестами без запуска
процесса); 3) обработчик `cmd_*` с выводом в переданные `stdout`/`stderr` и
кодом выхода; 4) строка в `HELP_BODY`; 5) тест в `mod tests` (`cmd(&[...], stdin)`
уже умеет и JSON, и коды выхода). Секреты в аргументы не добавляй: только
`--password-*-stdin`, в выводе — `***` (`cli::redacted`).

**Проверка вручную.** При открытом GUI: `bsctl task add --file task.json` →
задание появляется в таблице в течение ~2 с; `bsctl task run --name "…"` →
в окне виден прогресс и кнопка «⏹ Остановить»; «⏹» из окна останавливает
консольный прогон (он завершается с кодом 1), и наоборот — `bsctl task stop`.
Затем `bsctl task list --json` и `bsctl task status --name "…" --follow`.

## Язык интерфейса и переводы (v0.5)

- Единственный источник пользовательских строк — `src\lang.rs`: таблицы `RU`
  (канон) и `EN`. Ключи — точечные имена по областям (`table.name`,
  `run.stopped`, `sched.err.time`), переменные части в тексте — `{имя}`.
- Как взять строку: `lang::t("ключ")` → `String` или
  `lang::tf("ключ", &[("done", &n.to_string())])` с подстановкой `{done}`.
  Каталог глобальный (`OnceLock<RwLock<Catalog>>`), поэтому язык доходит и до
  окна, и до рабочего потока синхронизации, и до консоли — передавать язык
  аргументом не нужно.
- Язык процесса выбирает `lang::init()` в `main` обоих exe. Порядок:
  `BACKUP_SCHEDULER_LANG` → `settings.json` (`Settings::lang`) →
  `lang::system_lang()` (`GetUserDefaultUILanguage`, русский при `$0419`).
  Переключатель в шапке окна — `BackupApp::set_language`: применяет язык сразу и
  пишет `settings.json` под замком `ipc::acquire_settings`.
- Внешний перевод — `%APPDATA%\BackupScheduler\langs\ru.json` и `en.json`:
  плоский `{"ключ": "строка"}`. Он перекрывает встроенную таблицу, поэтому
  правки перевода не требуют пересборки; повреждённый файл игнорируется, и
  остаются встроенные строки.
- Инварианты, которые проверяют тесты `src\lang.rs`: каждый ключ есть в `RU`,
  тот же ключ есть в `EN`, дубликатов нет. Неизвестный ключ выводится как есть —
  пропущенная строка должна быть видна, а не выглядеть пустотой.
- Не переводятся: `WINDOW_TITLE` (по нему `FindWindowW` поднимает окно второго
  запуска), заголовок вкладки `Log`, имена файлов, поля JSON и коды `EXIT_*`.
- Сравнивать тексты состояния с переводами нельзя: `sync::STOP_MESSAGE`
  остаётся внутренней константой, а признак остановленного прогона в
  `spawn_worker` передаётся отдельно от текста итога.
- `Task::last_summary` сохраняется уже переведённым: после смены языка старые
  итоги остаются на прежнем языке (известное ограничение, план — в `Planned.md`).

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

Модульные тесты в `src/cli.rs` — хелпер `cmd(&[аргументы], stdin)` прогоняет
команду через тот же `cli::run_with`, что и `bsctl.exe`, и возвращает код выхода,
stdout и stderr (реальный процесс не спавнится: разбор и исполнение — чистые
функции):

- `parse_reads_commands_in_both_spellings`, `parse_rejects_bad_arguments` —
  разбор всех команд, русских алиасов и ошибок (лишний аргумент, не-UUID,
  `--id` вместе с `--name`);
- `help_and_version_are_printable`, `bad_arguments_print_help_and_usage_code` —
  справка влезает в консоль, неверные аргументы печатают её и возвращают код 2;
- `add_then_list_hides_password`, `add_rejects_unknown_field_and_invalid_task` —
  создание задания из JSON, `"password":"***"` в выводе, отказ на неизвестное
  поле и на невалидное задание (файл при отказе не меняется);
- `payload_with_utf8_bom_is_accepted` — JSON с признаком кодировки UTF-8 (именно
  такой пишет PowerShell 5.1) принимается, а не превращается в
  «expected value at line 1 column 1»;
- `edit_merges_patch_by_keys`, `edit_refuses_other_id_and_unknown_name`,
  `rm_removes_and_reports` — правка накладкой только по ключам верхнего уровня,
  `id` изменению не подлежит, удаление и повторное удаление;
- `ambiguous_name_is_reported` — имя, подходящее нескольким заданиям, это ошибка,
  а не угадывание (сравнение названий юникодное, а не ASCII);
- `password_from_stdin_requires_file_and_is_applied` — пароль из stdin
  принимается только вместе с `--file` (без него stdin занят JSON) и не попадает
  в вывод;
- `status_and_stop_report_reality`, `run_refuses_when_run_is_active_elsewhere`,
  `unknown_task_is_usage_error_for_every_command` — состояние прогона, отказ
  запускать задание, которое уже выполняется в другом процессе, и единый текст
  ошибки для неизвестного задания.

Модульные тесты в `src/runs.rs`: раундtrip записи и чтение «неполного» JSON из
другой версии значениями по умолчанию; свежесть heartbeat решает, активен ли
прогон; история укорачивается до `MAX_HISTORY`, активный прогон сохраняется;
`request_stop` → `stop_requested` → `clear_stop` работают через файл-маркер в
`stops\`; `save`/`load` — под директорией данных из `storage`.

Модульные тесты в `src/ipc.rs`: занятый замок второму захвату не отдаётся,
освобождённый — отдаётся, а `acquire_with_retry` на занятом возвращает ошибку с
именем файла вместо тихого успеха.

Тесты, которые трогают файлы данных, идут **в один поток**
(`.cargo\config.toml` → `RUST_TEST_THREADS = "1"`): временная директория
подключается переменной окружения `BACKUP_SCHEDULER_DATA_DIR`
(`storage::tests::temp_data` держит её вместе с глобальным замком до конца
теста), а переменная окружения одна на процесс — в параллели тесты снимали бы её
друг у друга, и соседний тест работал бы то с живой `%APPDATA%`, то с чужой
временной директорией.

## Конвенции

- Комментарии и UI-строки на русском.
- `snake_case` функции, `PascalCase` типы; публичные элементы — с `///`.
- Ошибки движка — человекочитаемые `String` с контекстом операции.
- В egui 0.29 нет `TabPanel` (перенесён в `egui_dock`) — вкладки собираются
  вручную: `ui.selectable_value(&mut self.tab, Tab::X, заголовок)` и `match`.
- Долгие вычисления и ввод-вывод — вне потока UI; в поток UI только
  `mpsc`-события + `ctx.request_repaint()`.
