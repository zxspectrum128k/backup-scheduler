# Куда выкладывать сборки

Сайт (`website\index.html`) ссылается на файлы в этой директории:

- `BackupScheduler-<версия>-setup.exe` — установщик из `dist\` (собирает
  `installer\build.ps1`);
- `BackupScheduler-<версия>-portable-x64.zip` — portable-архив
  (`installer\build.ps1 -Zip`).

Бинарники в git не попадают (см. `.gitignore`): их выкладывают при релизе.
Для тестов локально достаточно скопировать сюда собранные файлы и открыть
`index.html` — кнопка «Скачать» станет рабочей.
