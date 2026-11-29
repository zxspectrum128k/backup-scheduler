<#
.SYNOPSIS
    Готовит website\ к публикации: docs.md, docs\, тексты лицензии, проверка ссылок.

.DESCRIPTION
    Страница ссылается на файлы относительными путями (`EULA.txt`, `LICENSE`,
    `docs.md`, `download\...`), поэтому в каталоге website\ перед выкладкой
    обязаны лежать ВСЕ эти файлы. Канон текстов — в корне репозитория, держать
    их копию «на всякий случай» руками нельзя (устареет), поэтому каталог сайта
    пополняет этот скрипт:

      1) docs.md           — полная документация одним файлом: README.md +
                             Docs\user-guide.md (заголовки повышаются на уровень,
                             чтобы в документе был один H1);
      2) docs\*.md         — копии Docs\*.md: README ссылается на Docs\, на сайте
                             тот же путь живёт в docs\;
      3) EULA.txt, LICENSE — копии лицензионных текстов для страницы и llms.txt;
      4) проверка          — все относительные ссылки index.html и markdown-файлов
                             сайта, артефакты download\ и media\.

    Домен нигде не зашит: и страница, и документация, и llms.txt ссылаются на
    файлы относительными путями, поэтому каталог website\ работает при выкладке
    на любую площадку и в любой подкаталог.

    Создаваемые файлы — UTF-8 БЕЗ BOM (BOM ломает разбор Markdown и виден в
    браузере лишним символом). НЕ путать с корневыми EULA.txt и installer\*.iss:
    они обязаны оставаться UTF-8 С BOM для Inno Setup.

    Запуск (все пути скрипт находит сам):
        powershell -ExecutionPolicy Bypass -File website\build-site.ps1

.EXAMPLE
    .\website\build-site.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$Website = $PSScriptRoot
$Root = Split-Path -Parent $Website
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)

# Версия релиза берётся из Cargo.toml: ею подписаны файлы в download\.

function Read-Utf8([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { throw "Файл не найден: $Path" }
    # Читаем именно UTF-8: Windows PowerShell 5.1 по умолчанию принимает
    # UTF-8 без BOM за ANSI и превращает кириллицу в «кракозябры».
    [System.IO.File]::ReadAllText($Path, [System.Text.UTF8Encoding]::new($false))
}

function Write-Utf8NoBom([string]$Path, [string]$Text) {
    $dir = Split-Path -Parent $Path
    if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
    [System.IO.File]::WriteAllText($Path, $Text, $Utf8NoBom)
}

function Convert-SiteLinks([string]$Markdown) {
    # Пути репозитория -> пути сайта: [x](Docs/x.md) -> [x](docs/x.md),
    # [x](website/x) -> [x](x). Абсолютные http(s) и mailto не трогаются.
    $Markdown -replace '\]\(Docs/', '](docs/' -replace '\]\(website/', ']('
}

function Demote-Headings([string]$Markdown) {
    # Добавляет один уровень всем заголовкам, кроме строк внутри code-блоков.
    $inCode = $false
    $lines = $Markdown -split "`r?`n" | ForEach-Object {
        if ($_ -match '^\s*```') { $inCode = -not $inCode; $_ }
        elseif (-not $inCode -and $_ -match '^#{1,5}\s') { '#' + $_ }
        else { $_ }
    }
    $lines -join "`r`n"
}

$written = @()

# --- 1) docs.md: README + руководство пользователя -------------------------
$Version = ([regex]::Match((Read-Utf8 (Join-Path $Root 'Cargo.toml')), '(?m)^version\s*=\s*"([^"]+)"')).Groups[1].Value
if (-not $Version) { throw 'Не удалось прочитать версию из Cargo.toml' }

$readme = Convert-SiteLinks ((Read-Utf8 (Join-Path $Root 'README.md')).TrimStart([char]0xFEFF).TrimEnd())
$guide = Demote-Headings (Convert-SiteLinks ((Read-Utf8 (Join-Path $Root 'Docs\user-guide.md')).TrimStart([char]0xFEFF).TrimEnd()))

$sb = [System.Text.StringBuilder]::new()
$null = $sb.AppendLine("# Backup Scheduler $Version — полная документация")
$null = $sb.AppendLine()
$null = $sb.AppendLine("> Файл собран скриптом ``website\build-site.ps1`` из ``README.md`` и")
$null = $sb.AppendLine("> ``Docs\user-guide.md``. Не редактируйте его вручную — правьте исходники и")
$null = $sb.AppendLine("> запускайте скрипт снова. Отдельные документы — в ``docs\``, другие форматы:")
$null = $sb.AppendLine("> [главная страница](index.html), [llms.txt](llms.txt), [EULA](EULA.txt).")
$null = $sb.AppendLine()
$null = $sb.AppendLine('---')
$null = $sb.AppendLine()
$null = $sb.AppendLine($readme)
$null = $sb.AppendLine()
$null = $sb.AppendLine('---')
$null = $sb.AppendLine()
$null = $sb.AppendLine($guide)
$null = $sb.AppendLine()
$null = $sb.AppendLine('---')
$null = $sb.AppendLine()
$null = $sb.AppendLine('## Лицензия и ответственность')
$null = $sb.AppendLine()
$null = $sb.AppendLine('Backup Scheduler распространяется бесплатно под лицензией MIT и предоставляется')
$null = $sb.AppendLine('«как есть» (AS IS), без каких-либо гарантий. Автор не несёт ответственности за')
$null = $sb.AppendLine('утрату, порчу или недоступность данных, возникшие при использовании программы.')
$null = $sb.AppendLine('Обратите внимание: алгоритм «Очистить и скопировать» удаляет содержимое')
$null = $sb.AppendLine('назначения, а расписание запускает задания без участия пользователя.')
$null = $sb.AppendLine()
$null = $sb.AppendLine('- Полный текст соглашения (русский): [EULA.txt](EULA.txt)')
$null = $sb.AppendLine('- Текст лицензии MIT: [LICENSE](LICENSE)')
$null = $sb.AppendLine('- Контакты: arthur@osipyan.ru')
$null = $sb.AppendLine()

Write-Utf8NoBom (Join-Path $Website 'docs.md') $sb.ToString()
$written += 'docs.md'

# --- 2) docs\*.md: отдельные документы -------------------------------------
foreach ($file in Get-ChildItem -LiteralPath (Join-Path $Root 'Docs') -Filter '*.md' -File) {
    Write-Utf8NoBom (Join-Path $Website ("docs\{0}" -f $file.Name)) (Convert-SiteLinks ((Read-Utf8 $file.FullName).TrimEnd()))
    $written += "docs\$($file.Name)"
}

# --- 3) тексты лицензии ----------------------------------------------------
foreach ($name in 'EULA.txt', 'LICENSE') {
    Write-Utf8NoBom (Join-Path $Website $name) ((Read-Utf8 (Join-Path $Root $name)).TrimStart([char]0xFEFF))
    $written += $name
}

# --- 4) проверка: ссылки страницы и артефакты ------------------------------
$warnings = @()

$html = Read-Utf8 (Join-Path $Website 'index.html')
$refs = [regex]::Matches($html, '(?:href|src)="([^"]+)"') | ForEach-Object { $_.Groups[1].Value } |
    Where-Object { $_ -and $_ -notmatch '^(https?:|mailto:|#|\./|\{\{)' } | Sort-Object -Unique
foreach ($ref in $refs) {
    if (-not (Test-Path -LiteralPath (Join-Path $Website ($ref -replace '/', '\')))) {
        if ($ref -match '^download/') {
            $warnings += "нет файла скачивания: $ref — соберите installer\build.ps1 -Zip и скопируйте артефакты в website\download\"
        } else {
            $warnings += "битая ссылка страницы: $ref"
        }
    }
}

# Домен нигде не зашит, поэтому проверяем только «реальность» целей ссылок.
# Ссылки не ищем в code-блоках и строчных вставках: там намеренно лежат примеры
# путей репозитория (](Docs/x.md) и т.п.), которых на сайте нет.
function Get-MarkdownLinks([string]$Text) {
    $clean = [regex]::Replace($Text, '(?s)\x60\x60\x60.*?\x60\x60\x60', ' ')
    $clean = [regex]::Replace($clean, '\x60[^\x60]*\x60', ' ')
    [regex]::Matches($clean, '\]\(([^)#\s][^)]*)\)') | ForEach-Object { $_.Groups[1].Value } |
        Where-Object { $_ -notmatch '^(https?:|mailto:|//)' } | Sort-Object -Unique
}

$textFiles = @(Get-ChildItem -LiteralPath $Website -Filter '*.md' -File)
$textFiles += @(Get-ChildItem -LiteralPath (Join-Path $Website 'docs') -Filter '*.md' -File)
$textFiles += Get-Item -LiteralPath (Join-Path $Website 'llms.txt')
foreach ($doc in $textFiles) {
    foreach ($link in Get-MarkdownLinks (Read-Utf8 $doc.FullName)) {
        $target = ($link -replace '[?#].*$', '') -replace '/', '\'
        if (-not (Test-Path -LiteralPath (Join-Path $doc.DirectoryName $target))) {
            $warnings += "$($doc.Name): битая ссылка $link"
        }
    }
}

if (-not (Test-Path -LiteralPath (Join-Path $Website "download\BackupScheduler-$Version-setup.exe"))) {
    $warnings += "в download\ нет установщика версии $Version"
}

Write-Host "Сайт подготовлен: $Website" -ForegroundColor Green
Write-Host ('обновлено: ' + ($written -join ', '))
if ($warnings.Count) {
    Write-Host 'Замечания перед выкладкой:' -ForegroundColor Yellow
    $warnings | ForEach-Object { Write-Host "  - $_" -ForegroundColor Yellow }
    exit 1
}
Write-Host 'Проверка ссылок и артефактов: замечаний нет' -ForegroundColor Green

