<#
.SYNOPSIS
    Выкладка подготовленного сайта (website\) на FTP-хостинг.

.DESCRIPTION
    Доступ берётся из файла .env в корне репозитория (в git не входит,
    шаблон — .env_example). Закачка идёт штатным curl.exe из состава Windows:
    внешних зависимостей нет, а пароль передаётся через `--config -` и потому
    не попадает ни в командную строку, ни в историю терминала.

    Шаги:
      1) проверить доступ (.env существует, обязательные поля заполнены,
         файл не отслеживается git);
      2) проверить готовность сайта — запуск website\build-site.ps1
         (пересобирает docs.md/docs\, проверяет все относительные ссылки и
         наличие артефактов download\). Флаг -SkipChecks пропускает шаг;
      3) загрузить файлы: сначала download\ (бинарники), затем docs\ и media\,
         в последнюю очередь index.html и llms.txt — чтобы ссылки на новую
         версию появились уже тогда, когда файлы на месте;
      4) проверить результат листингом download\ на сервере.

    Артефакты СТАРЫХ версий на сервере остаются (на них могут вести внешние
    ссылки) — удаляются только явно указанным -PruneOld.

    Пути на сервере создаются автоматически (--ftp-create-dirs).

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File deploy\deploy-site.ps1

.EXAMPLE
    .\deploy\deploy-site.ps1 -DryRun        # показать план, ничего не качать
    .\deploy\deploy-site.ps1 -Probe         # проверить доступ: листинг + пробная запись
    .\deploy\deploy-site.ps1 -SkipChecks    # не пересобирать документацию
    .\deploy\deploy-site.ps1 -PruneOld      # удалить чужие версии артефактов
#>
[CmdletBinding()]
param(
    [string]$EnvFile,
    [switch]$DryRun,
    [switch]$Probe,
    [switch]$SkipChecks,
    [switch]$PruneOld
)

$ErrorActionPreference = 'Stop'

# Любая ошибка — одной человекочитаемой строкой вместо «стены» текста PowerShell.
trap {
    Write-Host "`nОШИБКА: $($_.Exception.Message)" -ForegroundColor Red
    exit 1
}

$Root = Split-Path -Parent $PSScriptRoot
$Website = Join-Path $Root 'website'

# Файлы репозитория в каталоге сайта, которые на хостинг не выкладываются.
$Exclude = @('download/README.md', 'build-site.ps1')

function Read-EnvFile([string]$Path) {
    # Парсим KEY=VALUE сами: крейтов-загрузчиков .env в проекте нет.
    # Читаем именно UTF-8: PowerShell 5.1 без BOM принял бы файл за ANSI.
    $result = @{}
    foreach ($raw in [System.IO.File]::ReadAllLines($Path, [System.Text.UTF8Encoding]::new($false))) {
        $line = ($raw -replace '^\uFEFF', '').Trim()
        if (-not $line -or $line.StartsWith('#')) { continue }
        if ($line.StartsWith('export ')) { $line = $line.Substring(7).Trim() }
        $pos = $line.IndexOf('=')
        if ($pos -lt 1) { continue }
        $name = $line.Substring(0, $pos).Trim().Trim('"')
        $value = $line.Substring($pos + 1).Trim()
        $quoted = $value.Length -ge 2 -and (
            ($value.StartsWith('"') -and $value.EndsWith('"')) -or
            ($value.StartsWith("'") -and $value.EndsWith("'")))
        if ($quoted) {
            $value = $value.Substring(1, $value.Length - 2)
        } elseif ($value -match '\s#') {
            $value = ($value -replace '\s+#.*$', '').Trim()
        }
        if ($value) { $result[$name] = $value }
    }
    return $result
}

function Get-ProjectVersion([string]$RootPath) {
    $manifest = [System.IO.File]::ReadAllText((Join-Path $RootPath 'Cargo.toml'), [System.Text.UTF8Encoding]::new($false))
    $m = [regex]::Match($manifest, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $m.Success) { throw "Не удалось прочитать версию из $RootPath\Cargo.toml" }
    return $m.Groups[1].Value
}

function ConvertTo-CurlUserLine([string]$Login, [string]$Password) {
    # Кавычки и обратные слеши в конфиге curl экранируются (String.Replace —
    # без регулярки, чтобы пароль с $ и \ не исказился).
    $value = ('{0}:{1}' -f $Login, $Password).Replace('\', '\\').Replace('"', '\"')
    return ('user = "{0}"' -f $value)
}

function Test-RemoteName([string[]]$Listing, [string]$Name) {
    # NLST на разных серверах отдаёт и голое имя, и путь — проверяем хвост строки.
    $rx = '(^|[\\/])' + [regex]::Escape($Name) + '$'
    return [bool](@($Listing | Where-Object { $_ -match $rx }).Count)
}

function Get-RemoteListing([string]$Url, [string[]]$CurlCommon, [string[]]$CurlConfig, [string]$Hint) {
    try {
        return @(Invoke-Curl -Arguments (@('--silent', '--show-error', '--list-only') + $CurlCommon + @($Url)) -Config $CurlConfig -Hint $Hint)
    } catch {
        Write-Warning "Не удалось получить $Hint : $($_.Exception.Message)"
        return $null
    }
}

function Invoke-Curl {
    param(
        [string[]]$Arguments,
        [string[]]$Config = @(),
        [string]$Hint,
        [switch]$Capture
    )
    $errFile = [System.IO.Path]::GetTempFileName()
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $code = 0
    $message = ''
    try {
        if ($Capture) {
            if ($Config.Count) { $out = @($Config | & $script:Curl @Arguments 2>$errFile) }
            else { $out = @(& $script:Curl @Arguments 2>$errFile) }
        } else {
            if ($Config.Count) { $Config | & $script:Curl @Arguments 2>$errFile | Out-Null }
            else { & $script:Curl @Arguments 2>$errFile | Out-Null }
        }
        $code = $LASTEXITCODE
        # Читаем ДО удаления: иначе сообщение об ошибке недоступно.
        $message = ([System.IO.File]::ReadAllText($errFile)).Trim()
    } finally {
        $ErrorActionPreference = $previous
        Remove-Item -LiteralPath $errFile -Force -ErrorAction SilentlyContinue
    }
    if ($code -ne 0) {
        $text = ''
        if ($Hint) { $text = " ($Hint)" }
        # Подсказки по типичным кодам curl: без них релиз ищут получасом.
        $advice = ''
        switch ($code) {
            5 { $advice = ' Не удалось получить список каталога (MLSD/NLST) — попробуй FTP_PASSIVE=false.' }
            7 { $advice = ' Соединение отклонено: проверь FTP_SERVER/FTP_PORT и что FTP-служба запущена.' }
            9 { $advice = ' Каталог на сервере не найден: проверь FTP_PATH.' }
            22 { $advice = ' Ошибка протокола (часто — сервер требует TLS: поставь FTP_TLS=true).' }
            28 { $advice = ' Таймаут: сервер недоступен или закрыт файрволом (возможно, бан после неудачных входов).' }
            67 { $advice = ' Логин отклонён (530): проверь FTP_USER/FTP_PASSWORD в .env; если сервер требует шифрование — FTP_TLS=true.' }
        }
        # Из stderr curl оставляем только его собственную строку «curl: (NN) …»:
        # PowerShell оборачивает каждую строку чужого stderr в рамку ошибки
        # (CategoryInfo и прочее), которая только мешает чтению.
        $clean = ''
        if ($message) {
            $m = [regex]::Match($message, 'curl: \(\d+\)[^\r\n]*')
            if ($m.Success) {
                $clean = $m.Value -replace ':String\).*$', '' -replace '\s+$', ''
            } else {
                $clean = ($message -split "`r?`n" | Where-Object { $_.Trim() } | Select-Object -Last 1).Trim()
            }
        }
        if ($clean) { throw "curl$text завершился с кодом $code — $clean.$advice" }
        throw "curl$text завершился с кодом $code.$advice"
    }
    if ($Capture) { return $out }
    return @()
}

# ---------------------------------------------------------------------------
# 1. Доступ из .env
# ---------------------------------------------------------------------------
if (-not $EnvFile) { $EnvFile = Join-Path $Root '.env' }
if (-not (Test-Path -LiteralPath $EnvFile -PathType Leaf)) {
    if (-not $DryRun) {
        throw "Файл доступа не найден: $EnvFile`nСкопируйте .env_example в .env и заполните FTP_SERVER, FTP_USER, FTP_PASSWORD, FTP_PATH."
    }
    Write-Warning "Файл $EnvFile не найден — показываем план с плейсхолдерами (для проверки списка файлов)."
    $cfg = @{ FTP_SERVER = 'FTP_SERVER'; FTP_USER = 'FTP_USER'; FTP_PASSWORD = 'FTP_PASSWORD'; FTP_PATH = 'FTP_PATH' }
} else {
    $cfg = Read-EnvFile $EnvFile
    foreach ($name in 'FTP_SERVER', 'FTP_USER', 'FTP_PASSWORD', 'FTP_PATH') {
        if (-not $cfg[$name]) { throw "В файле $EnvFile не заполнен обязательный параметр $name" }
    }

    # Пароль не должен уехать в историю репозитория: если .env случайно добавлен
    # в индекс — останавливаемся.
    $git = Get-Command git -ErrorAction SilentlyContinue
    if ($git) {
        $tracked = & git -C $Root ls-files -- '.env' 2>$null
        if ($LASTEXITCODE -eq 0 -and $tracked) {
            throw '.env отслеживается git — доступ к FTP окажется в истории репозитория. Выполните: git rm --cached .env'
        }
    }
}

$CurlCmd = Get-Command curl.exe -ErrorAction SilentlyContinue
if (-not $CurlCmd) { throw 'curl.exe не найден в PATH (входит в состав Windows 10/11).' }
$script:Curl = $CurlCmd.Source

$Version = Get-ProjectVersion $Root
Write-Host "Backup Scheduler $Version — выкладка сайта" -ForegroundColor Cyan
Write-Host "Локальный каталог : $Website"
Write-Host "Файл доступа      : $EnvFile"

# --- Разбор FTP_SERVER / FTP_PORT -----------------------------------------
$server = $cfg['FTP_SERVER'].Trim() -replace '^(ftps?|https?)://', '' -replace '/.*$', ''
$port = ''
if ($server -match '^(.*):(\d+)$') {
    $server = $Matches[1]
    $port = $Matches[2]
}
if (-not $port -and $cfg['FTP_PORT']) { $port = $cfg['FTP_PORT'].Trim() }

# Путь на сервере: нормализуем слеши, убираем пустые сегменты и крайние разделители.
$remoteSegments = @((($cfg['FTP_PATH'] -replace '\\', '/') -split '/') | Where-Object { $_ -and $_ -ne '.' })
$remoteRootEscaped = ($remoteSegments | ForEach-Object { [System.Uri]::EscapeDataString($_) }) -join '/'

$tls = ($cfg['FTP_TLS'] -eq 'true')
$implicitTls = $tls -and ($port -eq '990')
$scheme = 'ftp'
if ($implicitTls) { $scheme = 'ftps' }
$BaseUrl = $scheme + '://' + ([System.Uri]::EscapeDataString($server))
if ($port) { $BaseUrl += ":$port" }
$RemoteBase = $BaseUrl
if ($remoteRootEscaped) { $RemoteBase += '/' + $remoteRootEscaped }

Write-Host "Сервер            : $BaseUrl"
Write-Host "Каталог на сервере: $RemoteBase"
if ($implicitTls) { Write-Host 'Режим             : implicit FTPS (ftps://, порт 990)' }
elseif ($tls) { Write-Host 'Режим             : явный FTPS (AUTH TLS)' }
else { Write-Host 'Режим             : FTP без TLS' }

# --- Общие аргументы curl -------------------------------------------------
$curlCommon = @('--connect-timeout', '30', '--retry', '2', '--retry-delay', '3')
if ($tls -and -not $implicitTls) { $curlCommon += @('--ssl-reqd') }
if ($tls -and ($cfg['FTP_TLS_INSECURE'] -eq 'true')) { $curlCommon += @('--insecure') }
if ($cfg['FTP_PASSIVE'] -eq 'false') { $curlCommon += @('--no-passive') }
$curlConfig = @(ConvertTo-CurlUserLine $cfg['FTP_USER'] $cfg['FTP_PASSWORD'])

# ---------------------------------------------------------------------------
# 1.5 -Probe: проверка доступа, на сервере ничего не остаётся
# ---------------------------------------------------------------------------
if ($Probe) {
    Write-Host "`nПроверка доступа (только чтение + пробный файл)…" -ForegroundColor Cyan
    $listing = @(Invoke-Curl -Arguments (@('--silent', '--show-error', '--list-only') + $curlCommon + @("$RemoteBase/")) -Config $curlConfig -Hint 'листинг FTP_PATH')
    Write-Host "FTP_PATH доступен, элементов в листинге: $($listing.Count)" -ForegroundColor Green
    foreach ($name in 'download', 'docs', 'media', 'index.html', 'llms.txt', 'docs.md') {
        if (Test-RemoteName $listing $name) { Write-Host "  есть: $name" }
        else { Write-Host "  нет : $name" -ForegroundColor Yellow }
    }
    $probeName = '.backup-scheduler-deploy-probe.tmp'
    $probeLocal = Join-Path ([System.IO.Path]::GetTempPath()) $probeName
    [System.IO.File]::WriteAllText($probeLocal, 'probe')
    try {
        Invoke-Curl -Arguments (@('--silent', '--show-error', '--upload-file', $probeLocal) + $curlCommon + @("$RemoteBase/$probeName")) -Config $curlConfig -Hint 'пробная запись' | Out-Null
        Write-Host 'Запись в FTP_PATH разрешена' -ForegroundColor Green
        Invoke-Curl -Arguments (@('--silent', '--show-error', '--quote', "DELE $probeName") + $curlCommon + @("$RemoteBase/")) -Config $curlConfig -Hint 'удаление пробного файла' | Out-Null
        Write-Host 'Пробный файл удалён — доступ готов к выкладке' -ForegroundColor Green
    } finally {
        Remove-Item -LiteralPath $probeLocal -Force -ErrorAction SilentlyContinue
    }
    exit 0
}



# ---------------------------------------------------------------------------
# 2. Проверка готовности сайта
# ---------------------------------------------------------------------------
if ($DryRun) {
    Write-Host "`n-DryRun: ничего не изменяем и не закачиваем — только план." -ForegroundColor Yellow
} elseif (-not $SkipChecks) {
    Write-Host "`nПроверка готовности сайта (website\build-site.ps1)…" -ForegroundColor Cyan
    & (Join-Path $Website 'build-site.ps1')
    if ($LASTEXITCODE -ne 0) { throw 'website\build-site.ps1 завершился с замечаниями — устраните их и повторите выкладку.' }
}

# ---------------------------------------------------------------------------
# 3. Список файлов: сначала бинарники, документы и скриншоты, затем корень
# ---------------------------------------------------------------------------
$items = @()
foreach ($file in Get-ChildItem -LiteralPath $Website -Recurse -File) {
    $rel = $file.FullName.Substring($Website.Length).TrimStart('\') -replace '\\', '/'
    if ($Exclude -contains $rel) { continue }
    $rank = 1
    if ($rel.StartsWith('download/')) { $rank = 0 }
    elseif (-not $rel.Contains('/')) {
        $rank = 2
        if ($rel -eq 'index.html' -or $rel -eq 'llms.txt') { $rank = 3 }
    }
    $items += [pscustomobject]@{ Rank = $rank; Rel = $rel; Full = $file.FullName; Size = $file.Length }
}
$items = @($items | Sort-Object Rank, Rel)
if (-not $items.Count) { throw "В $Website нет файлов для выкладки" }

$totalMb = [math]::Round((($items | Measure-Object -Property Size -Sum).Sum / 1MB), 2)
Write-Host "`nФайлов к выкладке: $($items.Count) ($totalMb МБ)" -ForegroundColor Cyan

# ---------------------------------------------------------------------------
# 4. Старые версии артефактов (удаляются только по -PruneOld)
# ---------------------------------------------------------------------------
$downloadUrl = "$RemoteBase/download/"
if ($PruneOld) {
    $listing = Get-RemoteListing $downloadUrl $curlCommon $curlConfig 'листинг download/'
    if ($null -eq $listing) {
        Write-Warning 'Пропускаем -PruneOld: каталог download/ не прочитан.'
    } else {
        # Убираем артефакты ДРУГИХ версий; текущая версия остаётся всегда.
        $stale = @()
        foreach ($line in $listing) {
            if ($line -match '(BackupScheduler-\d+\.\d+\.\d+-(?:setup\.exe|portable-x64\.zip))$') {
                $name = $Matches[1]
                if ($name -notlike "BackupScheduler-$Version-*") { $stale += $name }
            }
        }
        if (-not $stale.Count) {
            Write-Host "`nУстаревших артефактов в download/ нет"
        } elseif ($DryRun) {
            Write-Host "`n-PruneOld (dry-run), удалил бы:" -ForegroundColor Yellow
            $stale | ForEach-Object { Write-Host "  - $_" -ForegroundColor Yellow }
        } else {
            Write-Host "`nУдаляем устаревшие артефакты:" -ForegroundColor Cyan
            foreach ($name in $stale) {
                Invoke-Curl -Arguments (@('--silent', '--show-error', '--quote', "DELE $name") + $curlCommon + @($downloadUrl)) -Config $curlConfig -Hint "удаление $name" | Out-Null
                Write-Host "  удалён: $name" -ForegroundColor Yellow
            }
        }
    }
}

# ---------------------------------------------------------------------------
# 5. Загрузка
# ---------------------------------------------------------------------------
$started = Get-Date
$uploaded = 0
foreach ($item in $items) {
    $relEscaped = (@($item.Rel -split '/') | ForEach-Object { [System.Uri]::EscapeDataString($_) }) -join '/'
    $url = "$RemoteBase/$relEscaped"
    $mb = [math]::Round($item.Size / 1MB, 2)
    if ($DryRun) {
        Write-Host ("  [dry-run] {0,-50} {1,7} МБ -> {2}" -f $item.Rel, $mb, $url)
        continue
    }
    Write-Host ("  {0,-50} {1,7} МБ" -f $item.Rel, $mb) -NoNewline
    Invoke-Curl -Arguments (@('--silent', '--show-error', '--ftp-create-dirs', '--upload-file', $item.Full) + $curlCommon + @($url)) -Config $curlConfig -Hint "загрузка $($item.Rel)" | Out-Null
    $uploaded++
    Write-Host '  ok' -ForegroundColor Green
}

if ($DryRun) {
    Write-Host "`nПлан показан, изменения не выполнялись." -ForegroundColor Yellow
    exit 0
}

# ---------------------------------------------------------------------------
# 6. Проверка результата
# ---------------------------------------------------------------------------
$listing = Get-RemoteListing $downloadUrl $curlCommon $curlConfig 'проверка download/'
if ($null -eq $listing) {
    Write-Warning 'Файлы загружены, но проверить их листингом не удалось — проверь кнопки скачивания в браузере.'
} else {
    $missing = @()
    foreach ($name in "BackupScheduler-$Version-setup.exe", "BackupScheduler-$Version-portable-x64.zip") {
        if (-not (Test-RemoteName $listing $name)) { $missing += "download/$name" }
    }
    if ($missing.Count) { throw "На сервере не найдены загруженные файлы: $($missing -join ', ')" }
    Write-Host "Проверено: в download/ есть установщик и portable-архив версии $Version" -ForegroundColor Green
}
$seconds = [math]::Round(((Get-Date) - $started).TotalSeconds, 1)
Write-Host "`nЗагружено файлов: $uploaded за $seconds с" -ForegroundColor Green
Write-Host "Откройте сайт в браузере: проверьте кнопки «Скачать» и надпись «версия $Version»."
