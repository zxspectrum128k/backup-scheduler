<#
.SYNOPSIS
    Сборка релизного exe и установщика Backup Scheduler (Inno Setup 6).

.DESCRIPTION
    1) cargo build --release (если не указан -SkipBuild);
    2) версия читается из Cargo.toml и передаётся в скрипт инсталлятора;
    3) ISCC.exe собирает dist\BackupScheduler-<версия>-setup.exe;
    4) при -Zip дополнительно создаётся portable-архив.

.EXAMPLE
    .\installer\build.ps1              # полная сборка + инсталлятор
    .\installer\build.ps1 -SkipBuild   # только инсталлятор из готового exe
    .\installer\build.ps1 -Zip         # + portable ZIP
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$Zip
)

$ErrorActionPreference = 'Stop'

if (-not ($env:Path -like "*$env:USERPROFILE\.cargo\bin*")) {
    $env:Path += ";$env:USERPROFILE\.cargo\bin"
}

$Root = Split-Path -Parent $PSScriptRoot
$Iss = Join-Path $PSScriptRoot 'backup_scheduler.iss'
$DistDir = Join-Path $Root 'dist'

# Версия из Cargo.toml (первая строка version = "...")
$Manifest = Get-Content -LiteralPath (Join-Path $Root 'Cargo.toml') -Raw
$Match = [regex]::Match($Manifest, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $Match.Success) { throw 'Не удалось найти версию в Cargo.toml' }
$Version = $Match.Groups[1].Value
Write-Host "Backup Scheduler $Version" -ForegroundColor Cyan

if (-not $SkipBuild) {
    Push-Location $Root
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "cargo build --release завершился с кодом $LASTEXITCODE" }
    }
    finally {
        Pop-Location
    }
}

$Exe = Join-Path $Root 'target\release\backup_scheduler.exe'
if (-not (Test-Path -LiteralPath $Exe)) { throw "Собранный exe не найден: $Exe" }

# Консольная утилита для скриптов и AI-агентов ставится вместе с программой.
$Bsctl = Join-Path $Root 'target\release\bsctl.exe'
if (-not (Test-Path -LiteralPath $Bsctl)) {
    throw "Собранный bsctl.exe не найден: $Bsctl (нужен cargo build --release без -SkipBuild)"
}

# Ищем компилятор Inno Setup 6
$Candidates = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
)
$Iscc = $Candidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $Iscc) {
    throw 'Inno Setup 6 не найден. Установка: winget install --id JRSoftware.InnoSetup -e (в возвышенном терминале), затем повторить запуск.'
}

if (-not (Test-Path -LiteralPath $DistDir)) {
    $null = New-Item -ItemType Directory -Path $DistDir | Out-Null
}

& $Iscc "/DMyAppVersion=$Version" $Iss
if ($LASTEXITCODE -ne 0) { throw "ISCC завершился с кодом $LASTEXITCODE" }

$Setup = Join-Path $DistDir "BackupScheduler-$Version-setup.exe"
if (-not (Test-Path -LiteralPath $Setup)) { throw "Инсталлятор не создан: $Setup" }
$Mb = [math]::Round((Get-Item -LiteralPath $Setup).Length / 1MB, 2)
Write-Host "Инсталлятор: $Setup ($Mb МБ)" -ForegroundColor Green

if ($Zip) {
    $ZipPath = Join-Path $DistDir "BackupScheduler-$Version-portable-x64.zip"
    if (Test-Path -LiteralPath $ZipPath) { Remove-Item -LiteralPath $ZipPath -Force }
    Compress-Archive -LiteralPath @($Exe, $Bsctl) -DestinationPath $ZipPath

    Write-Host "Portable-архив: $ZipPath" -ForegroundColor Green
}
