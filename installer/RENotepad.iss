; RENotepad installer (Inno Setup 7). Build it with scripts\package.ps1, which
; compiles the release exe first and passes /DAppVersion.
;
; Installs for the current user by default (no admin prompt); the first page
; offers "all users" too. Registers RENotepad with Windows so it shows up in
; "Open with" and in Settings > Default apps for text files. Windows doesn't let
; an installer make itself the default, so the last page offers to open the
; Default apps page instead.

#define AppName "QckPad"
#define AppExe "QckPad.exe"
#define AppPublisher "qck"
#define AppURL "https://github.com/gmoddev/qckpad"
#ifndef ExePath
  #define ExePath AddBackslash(SourcePath) + "..\target\release\" + AppExe
#endif
#define AppSha256 GetSHA256OfFile(ExePath)
#ifndef AppVersion
  #define AppVersion GetStringFileInfo(ExePath, "ProductVersion")
#endif
; One ProgID for every text type: "Text Document" with the system text icon.
#define ProgId "qck.QckPad.txt"
; Must match APP_ID in src/jumplist.rs: the taskbar button and jump list hang off it.
#define AppUserModelId "qck.QckPad"
#define CapKey "Software\qck\QckPad.Install\Capabilities"

[Setup]
AppId={{E156CA69-729B-4C97-A581-0F0FF8C05A12}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}/issues
AppUpdatesURL={#AppURL}/releases
AppCopyright=© 2026 Nikko Gonzales and QckPad contributors. MIT licensed.
VersionInfoVersion={#AppVersion}
DefaultDirName={code:DefaultInstallDirectory}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=..\LICENSE
SetupIconFile=..\assets\RENotepad.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern dynamic
ChangesAssociations=yes
CloseApplications=yes
CloseApplicationsFilter=QckPad.exe
RestartApplications=no
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\dist
OutputBaseFilename={#AppName}-{#AppVersion}-setup

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: importpins; Description: "Bring over the files pinned to Notepad's taskbar jump list"; GroupDescription: "Notepad:"; Flags: unchecked; Check: NotepadPinsNotImported
Name: editwith; Description: "Add ""Edit with QckPad"" to the right-click menu of every file"; GroupDescription: "Shell:"; Flags: unchecked

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\NOTICE.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#AppUserModelId}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#AppUserModelId}"; Tasks: desktopicon

; Per extension: listed under "Open with", a type the app says it handles, and a
; choice on the Default apps page.
; Keys that didn't exist before are removed again on uninstall if left empty.
#define Ext(E) \
  "Root: HKA; Subkey: ""Software\Classes\." + E + """; Flags: uninsdeletekeyifempty" + NewLine + \
  "Root: HKA; Subkey: ""Software\Classes\." + E + "\OpenWithProgids""; ValueType: string; ValueName: """ + ProgId + """; ValueData: """"; Flags: uninsdeletevalue uninsdeletekeyifempty" + NewLine + \
  "Root: HKA; Subkey: ""Software\Classes\Applications\" + AppExe + "\SupportedTypes""; ValueType: string; ValueName: ""." + E + """; ValueData: """"" + NewLine + \
  "Root: HKA; Subkey: """ + CapKey + "\FileAssociations""; ValueType: string; ValueName: ""." + E + """; ValueData: """ + ProgId + """" + NewLine

[Registry]
; "renotepad" from Run (Win+R) and the command line.
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\{#AppExe}"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe}"; Flags: uninsdeletekey
; The file type RENotepad opens.
Root: HKA; Subkey: "Software\Classes\{#ProgId}"; ValueType: string; ValueName: ""; ValueData: "Text Document"; Flags: uninsdeletekey
; Files opened from Explorer join RENotepad's taskbar button and jump list.
Root: HKA; Subkey: "Software\Classes\{#ProgId}"; ValueType: string; ValueName: "AppUserModelID"; ValueData: "{#AppUserModelId}"
Root: HKA; Subkey: "Software\Classes\{#ProgId}\DefaultIcon"; ValueType: expandsz; ValueName: ""; ValueData: "%SystemRoot%\System32\imageres.dll,-102"
Root: HKA; Subkey: "Software\Classes\{#ProgId}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""
; The app itself, for "Open with" > "Choose another app".
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""
; Settings > Default apps.
Root: HKA; Subkey: "Software\qck"; Flags: uninsdeletekeyifempty
Root: HKA; Subkey: "Software\qck\QckPad.Install"; Flags: uninsdeletekey
Root: HKA; Subkey: "{#CapKey}"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#AppName}"
Root: HKA; Subkey: "{#CapKey}"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\{#AppExe},0"
Root: HKA; Subkey: "{#CapKey}"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Native text and Markdown editor. Based on RENotepad."
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#AppName}"; ValueData: "{#CapKey}"; Flags: uninsdeletevalue
{#Ext("txt")}
{#Ext("log")}
{#Ext("ini")}
{#Ext("cfg")}
{#Ext("conf")}
{#Ext("md")}
{#Ext("markdown")}
{#Ext("csv")}
{#Ext("tsv")}
{#Ext("json")}
{#Ext("jsonl")}
{#Ext("ndjson")}
{#Ext("xml")}
{#Ext("yaml")}
{#Ext("yml")}
{#Ext("toml")}
{#Ext("nfo")}
{#Ext("srt")}
; Optional "Edit with RENotepad" on every file.
Root: HKA; Subkey: "Software\Classes\*\shell\QckPad"; ValueType: string; ValueName: ""; ValueData: "Edit with {#AppName}"; Flags: uninsdeletekey; Tasks: editwith
Root: HKA; Subkey: "Software\Classes\*\shell\QckPad"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\{#AppExe},0"; Tasks: editwith
Root: HKA; Subkey: "Software\Classes\*\shell\QckPad\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""; Tasks: editwith
; Offered once, checked or not: after that the box is gone, so an upgrade (also a
; silent one, which takes the default tasks) doesn't pin what you declined or unpinned.
Root: HKCU; Subkey: "Software\qck\QckPad"; ValueType: dword; ValueName: "fNotepadPinsImported"; ValueData: 1; Check: NotepadPinsNotImported

[Run]
; Notepad's pins go to the user who ran Setup, also when it's elevated for all users.
Filename: "{app}\{#AppExe}"; Parameters: "/ImportNotepadPins"; StatusMsg: "Bringing over Notepad's pinned files..."; Flags: runhidden waituntilterminated runasoriginaluser; Tasks: importpins
Filename: "{code:DefaultAppsUri}"; Description: "Use {#AppName} instead of Notepad (choose defaults in Windows Settings)"; Flags: shellexec nowait postinstall skipifsilent runasoriginaluser
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent unchecked runasoriginaluser

[Code]
function NotepadPinsNotImported: Boolean;
begin
  // An elevated installer must not write preferences to a different admin's profile.
  Result := (not IsAdminInstallMode) and
    (not RegValueExists(HKCU, 'Software\qck\QckPad', 'fNotepadPinsImported'));
end;

function DefaultInstallDirectory(Param: String): String;
begin
  if IsAdminInstallMode then
    Result := ExpandConstant('{autopf}\qck\{#AppName}')
  else
    Result := ExpandConstant('{localappdata}\qck\{#AppName}');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    if CompareText(GetSHA256OfFile(ExpandConstant('{app}\{#AppExe}')), '{#AppSha256}') <> 0 then
      RaiseException('The installed QckPad file could not be verified. Run Setup again.');
    Log('[QckPad:Setup] Installed executable verified.');
  end;
end;

// Windows 11 opens QckPad's own page; Windows 10 opens the Default apps list.
function DefaultAppsUri(Param: String): String;
begin
  if IsAdminInstallMode then
    Result := 'ms-settings:defaultapps?registeredAppMachine={#AppName}'
  else
    Result := 'ms-settings:defaultapps?registeredAppUser={#AppName}';
end;
