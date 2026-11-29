; Backup Scheduler — скрипт инсталлятора (Inno Setup 6).
;
; Кодировка файла: UTF-8 с BOM (иначе кириллица в описаниях заданий исказится).
; Версию передаёт installer\build.ps1:
;   iscc.exe /DMyAppVersion=0.2.0 installer\backup_scheduler.iss
; Без параметра берётся MyAppVersion ниже.

#define MyAppName "Backup Scheduler"
#define MyAppExeName "backup_scheduler.exe"

#ifndef MyAppVersion
  #define MyAppVersion "0.3.0"
#endif

[Setup]
; AppId менять НЕЛЬЗЯ: по нему Windows находит программу при обновлении и
; удалении (иначе появятся «дубли» в списке приложений).
AppId={{C4E9A5F1-2D7B-4E38-9C6A-5B1F0D8E7A23}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher="Arthur Osipyan"
AppPublisherURL=mailto:arthur@osipyan.ru
; Страница «Лицензионное соглашение»: русский текст «как есть» + бесплатно +
; снятие ответственности за сохранность данных (файл EULA.txt, раздел 6
; содержит полный текст MIT, поэтому отдельный LICENSE на этой странице не
; нужен). ВАЖНО: EULA.txt должен оставаться UTF-8 с BOM, иначе кириллица на
; странице установщика исказится.
LicenseFile=..\EULA.txt
DefaultGroupName={#MyAppName}
DefaultDirName={autopf}\BackupScheduler
DisableProgramGroupPage=yes
UninstallDisplayName={#MyAppName}
UninstallDisplayIcon={app}\{#MyAppExeName}
; По умолчанию просим права администратора, но пользователь сам выбирает
; режим: «для всех» (Program Files) или «только для меня» (LocalAppData).
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=6.1sp1
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
DisableWelcomePage=no
OutputDir=..\dist
OutputBaseFilename=BackupScheduler-{#MyAppVersion}-setup

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Запускать при входе в Windows"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\backup_scheduler.exe"; DestDir: "{app}"; Flags: ignoreversion
; Консольная утилита для скриптов и AI-агентов (Planned.md: «Интерфейс для AI»):
; тот же tasks.json, те же блокировки, окон не создаёт.
Source: "..\target\release\bsctl.exe"; DestDir: "{app}"; Flags: ignoreversion
; Текст соглашения остаётся в папке программы: окно «О программе» показывает
; путь к нему, чтобы пользователь мог перечитать условия после установки.
Source: "..\EULA.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
; Корень HKA разрешается в HKLM (режим «для всех») или HKCU («только для меня»).
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "BackupScheduler"; ValueData: """{app}\{#MyAppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
// Задания хранятся в %APPDATA%\BackupScheduler, то есть вне директории
// приложения и автоматически не удаляются. Спрашиваем пользователя;
// ответ по умолчанию — «Нет», чтобы данные не терялись.
// Примечание: в режиме «для всех» деинсталлятор работает от имени
// администратора, поэтому может быть показан профиль администратора.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: string;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    // В тихом режиме (/VERYSILENT) вопросы не задаём: данные остаются на месте,
    // а установщик не блокируется невидимым диалогом.
    if WizardSilent then Exit;
    DataDir := ExpandConstant('{userappdata}\BackupScheduler');
    if FileExists(DataDir + '\tasks.json') then
      if MsgBox(
        'Удалить сохранённые задания и настройки пользователя?' + #13#10 +
        DataDir, mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(DataDir, True, True, True);
  end;
end;
