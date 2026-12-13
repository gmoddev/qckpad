# Real install/reinstall/uninstall checks, restricted to disposable GitHub runners.
param(
    [Parameter(Mandatory)][string]$Setup,
    [string]$Exe = './target/release/QckPad.exe',
    [switch]$DisposableRunner
)
$ErrorActionPreference = 'Stop'
if (-not $DisposableRunner -or $env:GITHUB_ACTIONS -ne 'true' -or $env:CI -ne 'true') {
    throw 'Installer tests require an explicitly selected disposable GitHub runner.'
}
$Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
if (-not $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'The disposable runner must already be administrative. Tests never request UAC.'
}
. "$PSScriptRoot/lib.ps1"
$Setup = (Resolve-Path $Setup).Path
$ExpectedHash = (Get-FileHash (Resolve-Path $Exe) -Algorithm SHA256).Hash
$env:QCKPAD_SESSION_DIR = 'off'
New-Item -ItemType Directory -Force reports | Out-Null
$Extensions = 'txt','log','ini','cfg','conf','md','markdown','csv','tsv','json','jsonl','ndjson','xml','yaml','yml','toml','nfo','srt'
function Assert($Condition, [string]$Message) {
    if (-not $Condition) { throw "[QckPad:SetupTest] $Message" }
    Write-Output "[QckPad:SetupTest] $Message"
}
function DefaultsSnapshot {
    @($Extensions | ForEach-Object {
        $Key = "HKCU:/Software/Microsoft/Windows/CurrentVersion/Explorer/FileExts/.$_/UserChoice"
        if (Test-Path $Key) {
            $Value = Get-ItemProperty $Key
            "$_=$($Value.ProgId):$($Value.Hash)"
        } else { "$_=<absent>" }
    }) -join ';'
}
function RunSetup([string]$Image, [string[]]$Options, [string]$LogName) {
    $LogPath = Join-Path (Resolve-Path reports).Path $LogName
    $Arguments = @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/SP-',
        ('/LOG=' + [char]34 + $LogPath + [char]34)) + $Options
    $Process = Start-Process $Image -ArgumentList $Arguments -WindowStyle Hidden -PassThru
    if (-not $Process.WaitForExit(60000)) {
        $Process.Kill($true)
        throw "[QckPad:SetupTest] Timed out; see $LogPath"
    }
    Assert ($Process.ExitCode -eq 0) "Setup exit code is zero ($LogName)"
}
$DefaultsBefore = DefaultsSnapshot
$NotepadPath = Join-Path $env:WINDIR 'System32/notepad.exe'
$NotepadBefore = if (Test-Path $NotepadPath) { (Get-FileHash $NotepadPath -Algorithm SHA256).Hash } else { '<absent>' }
$AppKey = 'HKCU:/Software/qck/QckPad'
$UserInstall = Join-Path $env:LOCALAPPDATA 'qck/QckPad'
$MachineInstall = Join-Path $env:ProgramFiles 'qck/QckPad'
$UninstallKey = 'Software/Microsoft/Windows/CurrentVersion/Uninstall/{E156CA69-729B-4C97-A581-0F0FF8C05A12}_is1'
Assert (-not (Test-Path $AppKey)) 'Runner has no existing QckPad settings'
foreach ($Directory in @($UserInstall,$MachineInstall)) {
    Assert (-not (Test-Path $Directory)) "Runner has no existing installation at $Directory"
}
foreach ($Scope in @('User','Machine')) {
    $Machine = $Scope -eq 'Machine'
    $Root = if ($Machine) { 'HKLM:' } else { 'HKCU:' }
    $Directory = if ($Machine) { $MachineInstall } else { $UserInstall }
    $Mode = if ($Machine) { '/ALLUSERS' } else { '/CURRENTUSER' }
    $InstalledExe = Join-Path $Directory 'QckPad.exe'
    $ShortcutRoot = if ($Machine) { $env:ProgramData } else { $env:APPDATA }
    $Shortcut = Join-Path $ShortcutRoot 'Microsoft/Windows/Start Menu/Programs/QckPad.lnk'
    $SentinelDirectory = Join-Path $UserInstall 'Sessions'
    $Sentinel = Join-Path $SentinelDirectory 'InstallerTest.txt'
    $InstalledProcess = $null
    try {
        RunSetup $Setup @($Mode) "installer-$Scope-install.log"
        Assert (Test-Path $InstalledExe) "$Scope executable is in the expected installation directory"
        Assert ((Get-FileHash $InstalledExe -Algorithm SHA256).Hash -eq $ExpectedHash) "$Scope installed executable matches the package"
        Assert (Test-Path (Join-Path $Directory 'LICENSE.txt')) "$Scope license is installed"
        Assert (Test-Path (Join-Path $Directory 'NOTICE.md')) "$Scope upstream notice is installed"
        $Registered = Get-ItemProperty "$Root/Software/RegisteredApplications"
        Assert ($Registered.QckPad -eq 'Software\qck\QckPad.Install\Capabilities') "$Scope Default apps registration uses the correct hive"
        foreach ($Extension in $Extensions) {
            $OpenWith = Get-ItemProperty "$Root/Software/Classes/.$Extension/OpenWithProgids"
            Assert ($null -ne $OpenWith.PSObject.Properties['qck.QckPad.txt']) "$Scope registers .$Extension for Open with"
        }
        $Command = (Get-Item "$Root/Software/Classes/qck.QckPad.txt/shell/open/command").GetValue('')
        Assert ($Command -eq ('"' + $InstalledExe + '" "%1"')) "$Scope file command quotes the installed path and argument"
        Assert ((Get-Item "$Root/Software/Microsoft/Windows/CurrentVersion/App Paths/QckPad.exe").GetValue('') -eq $InstalledExe) "$Scope App Paths points at the installed file"
        $Registration = Get-ItemProperty "$Root/$UninstallKey"
        Assert ($Registration.DisplayVersion -eq '0.3.0') "$Scope uninstall entry has version 0.3.0"
        Assert (Test-Path $Shortcut) "$Scope Start menu shortcut exists"
        $Shell = New-Object -ComObject WScript.Shell
        Assert ($Shell.CreateShortcut($Shortcut).TargetPath -eq $InstalledExe) "$Scope shortcut points at the installed executable"
        $InstallLog = Get-Content "reports/installer-$Scope-install.log" -Raw
        Assert ($InstallLog.Contains('[QckPad:Setup] Installed executable verified.')) "$Scope setup verifies the installed image before completion"
        New-Item -ItemType Directory -Force $SentinelDirectory | Out-Null
        Set-Content -LiteralPath $Sentinel -Value 'Keep recovered work.'
        New-Item -Path $AppKey -Force | Out-Null
        Set-ItemProperty $AppKey -Name InstallerTestValue -Value 'Keep settings.'
        RunSetup $Setup @($Mode) "installer-$Scope-reinstall.log"
        Assert ((Get-Content $Sentinel -Raw).Trim() -eq 'Keep recovered work.') "$Scope reinstall retains recovery data"
        Assert ((Get-ItemProperty $AppKey).InstallerTestValue -eq 'Keep settings.') "$Scope reinstall retains settings"
        $InstalledProcess = Start-Process $InstalledExe -WindowStyle Hidden -PassThru
        $Main = Wait-Top $InstalledProcess.Id 'QckPad' $null
        Assert ($Main -ne [IntPtr]::Zero) "$Scope installed application starts"
        Assert ($InstalledProcess.MainModule.FileName -eq $InstalledExe) "$Scope application runs from the installation directory"
        [void][Q]::SendMessageW($Main, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        Assert ($InstalledProcess.WaitForExit(10000)) "$Scope installed application closes normally"
    } finally {
        if ($InstalledProcess -and -not $InstalledProcess.HasExited) { $InstalledProcess.Kill($true) }
        $Uninstaller = Join-Path $Directory 'unins000.exe'
        if (Test-Path $Uninstaller) { RunSetup $Uninstaller @() "installer-$Scope-uninstall.log" }
    }
    Assert (-not (Test-Path $InstalledExe)) "$Scope uninstall removes the executable"
    Assert (-not (Test-Path $Shortcut)) "$Scope uninstall removes its shortcut"
    Assert (-not (Test-Path "$Root/$UninstallKey")) "$Scope uninstall removes its installed-app entry"
    foreach ($Key in @('Software/Classes/qck.QckPad.txt','Software/Classes/Applications/QckPad.exe',
        'Software/qck/QckPad.Install','Software/Microsoft/Windows/CurrentVersion/App Paths/QckPad.exe')) {
        Assert (-not (Test-Path "$Root/$Key")) "$Scope uninstall removes $Key"
    }
    Assert ((Get-Content $Sentinel -Raw).Trim() -eq 'Keep recovered work.') "$Scope uninstall preserves recovery data"
    Assert ((Get-ItemProperty $AppKey).InstallerTestValue -eq 'Keep settings.') "$Scope uninstall preserves settings"
    Assert ((DefaultsSnapshot) -eq $DefaultsBefore) "$Scope does not overwrite Windows default-app choices"
    Remove-Item -LiteralPath $Sentinel
    if (@(Get-ChildItem -LiteralPath $SentinelDirectory -Force).Count -eq 0) { Remove-Item -LiteralPath $SentinelDirectory }
    if (@(Get-ChildItem -LiteralPath $UserInstall -Force).Count -eq 0) { Remove-Item -LiteralPath $UserInstall }
    Remove-Item -LiteralPath $AppKey -Recurse -Force
}
$NotepadAfter = if (Test-Path $NotepadPath) { (Get-FileHash $NotepadPath -Algorithm SHA256).Hash } else { '<absent>' }
Assert ($NotepadAfter -eq $NotepadBefore) 'Windows Notepad is unchanged'
Write-Output '[QckPad:SetupTest] Both installation scopes passed.'
