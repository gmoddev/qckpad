# Changes are confined to an ephemeral, GitHub-hosted Windows VM.
param([ValidateSet('ja-JP','zh-CN','ko-KR')][string]$Language)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Real IME setup requires a disposable GitHub-hosted runner. No setup was performed.'
}
Write-Output "[QckPad:IME] Preparing $Language on $((Get-CimInstance Win32_OperatingSystem).Caption)."
$CapabilityName = "Language.Basic~~~$Language~0.0.1.0"
$Capability = Get-WindowsCapability -Online -Name $CapabilityName
if ($Capability.State -ne 'Installed') {
    $UpdateService = Get-Service wuauserv
    if ($UpdateService.StartType -eq 'Disabled') { Set-Service wuauserv -StartupType Manual }
    Start-Service wuauserv
    $Install = Add-WindowsCapability -Online -Name $CapabilityName
    if ($Install.RestartNeeded) { throw 'The typing feature requires a reboot. Real IME acceptance is blocked.' }
}
if ((Get-WindowsCapability -Online -Name $CapabilityName).State -ne 'Installed') { throw 'The typing feature was not installed.' }
$Languages = Get-WinUserLanguageList
if (-not ($Languages | Where-Object LanguageTag -eq $Language)) { $Languages.Add($Language) }
Set-WinUserLanguageList $Languages -Force
Get-WinUserLanguageList | ForEach-Object { Write-Output "[QckPad:IME] $($_.LanguageTag): $($_.InputMethodTips -join ', ')" }
