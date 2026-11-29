<#
.SYNOPSIS
    Полный цикл релиза Backup Scheduler: версия -> сборка -> артефакты -> сайт -> FTP.

.DESCRIPTION
    Шаги (порядок важен):
      1) -SetVersion 0.4.0 — новая версия в Cargo.toml (он является источником
         версии для всего проекта);
      2) синхронизация ссылок на версию во всех файлах, где она упомянута
         (README.md, EULA.txt, website\index.html, website\llms.txt), по
        Cargo.toml + контроль, что старых версий не осталось;
      3) installer\build.ps1 -Zip — релизный exe, инсталлятор и portable-архив
         в dist\ (пропускается флагом -SkipBuild);
      4) копирование артефактов в website\download\ — туда ведут ссылки сайта;
      5) deploy\deploy-site.ps1 — проверка готовности сайта (website\build-site.ps1:
         пересборка docs, проверка ссылок и артефактов) и закачка на FTP по
         доступам из .env (пропускается флагом -SkipUpload).

    Кодировки сохраняются побайтно: EULA.txt остаётся UTF-8 с BOM, файлы сайта —
    UTF-8 без BOM.

    После успешной выкладки остаётся зафиксировать релиз в git (коммит + тег).

.EXAMPLE
    .\deploy\release.ps1 -SetVersion 0.4.0        # новый релиз «под ключ»
    .\deploy\release.ps1                          # выложить текущую версию
    .\deploy\release.ps1 -SkipBuild               # артефакты уже собраны
    .\deploy\release.ps1 -SkipUpload              # только подготовка сайта
    .\deploy\release.ps1 -SetVersion 0.4.0 -DryRun  # показать, что изменится
#>
[CmdletBinding()]
param(
    [string]$SetVersion,
    [switch]$SkipBuild,
    [switch]$SkipUpload,
    [switch]$PruneOld,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'

# Любая ошибка — одной человекочитаемой строкой вместо «стены» текста PowerShell.
trap {
    Write-Host "`nОШИБКА: $($_.Exception.Message)" -ForegroundColor Red
    exit 1
}

if (-not ($env:Path -like "*$env:USERPROFILE\.cargo\bin*")) {
    $env:Path += ";$env:USERPROFILE\.cargo\bin"
}

$Root = Split-Path -Parent $PSScriptRoot
$Dist = Join-Path $Root 'dist'
$Download = Join-Path $Root 'website\download'

# Файлы, где упомянута версия релиза. Cargo.toml — источник истины, он ниже.
$VersionFiles = @('README.md', 'EULA.txt', 'website\index.html', 'website\llms.txt')

# Anchors for the replacement: artifact names, "version X", "file versions: X", footer.
# All of them use lookbehind, so only the version itself is replaced. The website page is
# English with a Russian catalog inside (`i18n-ru` in website\index.html), so the same
# version is anchored in both languages: "version …" in the markup, "версия …" in the catalog.
$VersionPatterns = @(
    '(?<=BackupScheduler-)\d+\.\d+\.\d+',
    '(?<=версия )\d+\.\d+\.\d+',
    '(?<=version )\d+\.\d+\.\d+',
    '(?<=версии файлов: )\d+\.\d+\.\d+',
    '(?<=Backup Scheduler )\d+\.\d+\.\d+'
)

function Get-TextWithBom([string]$Path) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    $bom = ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF)
    $text = [System.Text.Encoding]::UTF8.GetString($bytes)
    if ($bom) { $text = $text.Substring(1) }
    return @{ Text = $text; Bom = $bom }
}

function Set-TextWithBom([string]$Path, [string]$Text, [bool]$Bom) {
    [System.IO.File]::WriteAllText($Path, $Text, (New-Object System.Text.UTF8Encoding($Bom)))
}

function Read-CargoVersion {
    $cargo = Get-TextWithBom (Join-Path $Root 'Cargo.toml')
    $m = [regex]::Match($cargo.Text, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $m.Success) { throw 'Не удалось прочитать версию из Cargo.toml' }
    return $m
}

function Set-CargoVersion([string]$Version, [bool]$Apply) {
    $cargo = Get-TextWithBom (Join-Path $Root 'Cargo.toml')
    $rx = [regex]::new('(?m)^(version\s*=\s*")[^"]+(")')
    $updated = $rx.Replace($cargo.Text, ('${1}' + $Version + '${2}'), 1)
    if ($updated -ne $cargo.Text -and $Apply) {
        Set-TextWithBom (Join-Path $Root 'Cargo.toml') $updated $cargo.Bom
    }
}

function Sync-VersionRefs([string]$Version, [bool]$Apply) {
    $safe = $Version.Replace('$', '$$')
    $changed = @()
    foreach ($rel in $VersionFiles) {
        $path = Join-Path $Root $rel
        $doc = Get-TextWithBom $path
        $text = $doc.Text
        foreach ($pattern in $VersionPatterns) {
            $text = [regex]::Replace($text, $pattern, $safe)
        }
        if ($text -ne $doc.Text) {
            $changed += $rel
            if ($Apply) { Set-TextWithBom $path $text $doc.Bom }
        }
    }
    # Контроль: в этих же файлах не должно остаться ссылки на другую версию.
    $problems = @()
    foreach ($rel in $VersionFiles) {
        $text = (Get-TextWithBom (Join-Path $Root $rel)).Text
        foreach ($pattern in $VersionPatterns) {
            foreach ($m in [regex]::Matches($text, $pattern)) {
                if ($m.Value -notlike "*$Version*") {
                    $problems += ('{0}: осталась ссылка на версию «{1}»' -f $rel, $m.Value)
                }
            }
        }
    }
    return @{ Changed = $changed; Problems = $problems }
}

# ---------------------------------------------------------------------------
# 1. Версия
# ---------------------------------------------------------------------------
$Version = (Read-CargoVersion).Groups[1].Value
if ($SetVersion) {
    if ($SetVersion -notmatch '^\d+\.\d+\.\d+$') {
        throw "Новая версия должна быть вида мажор.минор.патч (например 0.4.0), получено: $SetVersion"
    }
    if ($DryRun) {
        Write-Host "-DryRun: Cargo.toml $Version -> $SetVersion (файл не меняется)" -ForegroundColor Yellow
    } else {
        Set-CargoVersion $SetVersion $true
        Write-Host "Cargo.toml: версия $Version -> $SetVersion" -ForegroundColor Cyan
    }
    $Version = $SetVersion
}
Write-Host "Backup Scheduler $Version — подготовка релиза" -ForegroundColor Cyan

# ---------------------------------------------------------------------------
# 2. Ссылки на версию в README, EULA и файлах сайта
# ---------------------------------------------------------------------------
$sync = Sync-VersionRefs $Version (-not $DryRun)
if ($sync.Changed.Count) {
    $action = 'обновлено'
    if ($DryRun) { $action = 'требует обновления (dry-run)' }
    Write-Host ("Ссылки на версию {0}: {1}" -f $action, ($sync.Changed -join ', ')) -ForegroundColor Green
} else {
    Write-Host 'Ссылки на версию уже актуальны' -ForegroundColor Green
}
if ($sync.Problems.Count) {
    $sync.Problems | ForEach-Object { Write-Host "  - $_" -ForegroundColor Red }
    if (-not $DryRun) {
        throw 'Обновите версию в Cargo.toml (или передайте -SetVersion) и повторите запуск.'
    }
    Write-Host '  (dry-run) правки не применялись — после запуска файлы синхронизируются' -ForegroundColor Yellow
}

# ---------------------------------------------------------------------------
# 3. Сборка: релизный exe, инсталлятор, portable-архив
# ---------------------------------------------------------------------------
if ($DryRun) {
    if ($SkipBuild) {
        Write-Host '-DryRun -SkipBuild: сборку пропускаем' -ForegroundColor Yellow
    } else {
        Write-Host '-DryRun: выполнили бы installer\build.ps1 -Zip' -ForegroundColor Yellow
    }
} elseif (-not $SkipBuild) {
    Write-Host "`nСборка инсталлятора и portable-архива…" -ForegroundColor Cyan
    & (Join-Path $Root 'installer\build.ps1') -Zip
    if ($LASTEXITCODE -ne 0) { throw 'installer\build.ps1 завершился с ошибкой.' }
}

# ---------------------------------------------------------------------------
# 4. Артефакты в website\download — туда ведут ссылки сайта
# ---------------------------------------------------------------------------
$artifacts = @(
    "BackupScheduler-$Version-setup.exe",
    "BackupScheduler-$Version-portable-x64.zip"
)
foreach ($name in $artifacts) {
    $source = Join-Path $Dist $name
    $target = Join-Path $Download $name
    if (-not (Test-Path -LiteralPath $source)) {
        if ($DryRun) {
            Write-Host ("  [dry-run] {0} — появится после сборки" -f $name) -ForegroundColor Yellow
            continue
        }
        throw "Артефакт не найден: $source`nСоберите его: installer\build.ps1 -Zip (или уберите -SkipBuild)."
    }
    if ($DryRun) {
        Write-Host ("  [dry-run] {0} -> website\download\" -f $name)
        continue
    }
    if (-not (Test-Path -LiteralPath $Download)) {
        $null = New-Item -ItemType Directory -Path $Download | Out-Null
    }
    Copy-Item -LiteralPath $source -Destination $target -Force
    $mb = [math]::Round((Get-Item -LiteralPath $target).Length / 1MB, 2)
    Write-Host ("  в website\download\: {0} ({1} МБ)" -f $name, $mb) -ForegroundColor Green
}

# ---------------------------------------------------------------------------
# 5. Проверка сайта и выкладка на FTP
# ---------------------------------------------------------------------------
if ($SkipUpload) {
    Write-Host "`n-SkipUpload: проверяем готовность сайта (website\build-site.ps1)" -ForegroundColor Cyan
    & (Join-Path $Root 'website\build-site.ps1')
    if ($LASTEXITCODE -ne 0) { throw 'website\build-site.ps1 завершился с замечаниями.' }
} else {
    # Сплаттинг именно хештаблицей: массив аргументов PowerShell передал бы
    # '-DryRun' позиционно — в -EnvFile.
    $deployParams = @{}
    if ($DryRun) { $deployParams['DryRun'] = $true }
    if ($PruneOld) { $deployParams['PruneOld'] = $true }
    & (Join-Path $PSScriptRoot 'deploy-site.ps1') @deployParams
    if ($LASTEXITCODE -ne 0) { throw 'deploy\deploy-site.ps1 завершился с ошибкой.' }
}

# ---------------------------------------------------------------------------
# 6. Что осталось сделать руками
# ---------------------------------------------------------------------------
Write-Host "`nРелиз $Version подготовлен. Зафиксируйте его в git:" -ForegroundColor Cyan
Write-Host "  git add -A; git commit -m `"release: $Version`""
Write-Host "  git tag v$Version; git push; git push origin v$Version"
if (-not $DryRun) {
    Write-Host 'И проверьте сайт: кнопки скачивания, «версия» в шапке, docs.md.'
}

