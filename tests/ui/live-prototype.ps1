# Opt-in harness smoke test, always run on a private desktop. No global input or files.
param([string]$Exe = './reports/QckPad-LivePrototype.exe')
. "$PSScriptRoot/lib.ps1"
$ErrorActionPreference = 'Stop'
$script:failed = $false
function AwaitSource([IntPtr]$Control, [string]$Expected) {
    $Deadline = [DateTime]::UtcNow.AddSeconds(4)
    do {
        $Actual = Text $Control
        if ($Actual -eq $Expected) { return $Actual }
        Start-Sleep -Milliseconds 20
    } while ([DateTime]::UtcNow -lt $Deadline)
    return $Actual
}
$Process = Start-Process (Resolve-Path $Exe) -ArgumentList '--live-preview-prototype' -WindowStyle Hidden -PassThru
try {
    $Main = Wait-Top $Process.Id 'QckPadLivePrototype' $null
    Check 'native prototype window exists' ($Main -ne [IntPtr]::Zero) $true
    $Ready = [DateTime]::UtcNow.AddSeconds(5)
    do {
        $Editor = [Q]::GetDlgItem($Main,101)
        $Source = [Q]::GetDlgItem($Main,102)
        if ($Editor -ne [IntPtr]::Zero -and $Source -ne [IntPtr]::Zero -and (Text $Source).Length -gt 0) { break }
        Start-Sleep -Milliseconds 20
    } while ([DateTime]::UtcNow -lt $Ready -and -not $Process.HasExited)
    if ($Source -eq [IntPtr]::Zero) { throw 'Prototype initialization did not complete.' }
    $Initial = Text $Source
    Check 'canonical source includes mixed newlines and Unicode' ($Initial.Contains('日本語 😀') -and $Initial.Contains("`r`n") -and $Initial.Contains("here: 日本語 😀`r`n")) $true
    $Opening = $Initial.IndexOf('**markers**')
    Check 'example marker range is present' ($Opening -ge 0) $true
    if ($Opening -lt 0) { throw 'Prototype fixture was not loaded.' }
    $NativeOpening = $Initial.Substring(0,$Opening).Replace("`r`n","`r").Replace("`n","`r").Length
    [void][Q]::SendMessageW($Editor,0xB1,[IntPtr]$NativeOpening,[IntPtr]($NativeOpening+2))
    [void][Q]::SendMessageW($Main,0x111,[IntPtr]2,[IntPtr]::Zero)
    Check 'hiding syntax retains exact canonical source' (AwaitSource $Source $Initial) $Initial
    [void][Q]::SendMessageW($Editor,0xB1,[IntPtr]($NativeOpening+2),[IntPtr]($NativeOpening+2))
    [void][Q]::SendMessageW($Editor,0x102,[IntPtr][int][char]'X',[IntPtr]1)
    $Edited = $Initial.Insert($Opening+2,'X')
    Check 'native typing changes canonical Markdown' (AwaitSource $Source $Edited) $Edited
    [void][Q]::SendMessageW($Main,0x111,[IntPtr]4,[IntPtr]::Zero)
    Check 'source undo restores exact mixed endings' (AwaitSource $Source $Initial) $Initial
    [void][Q]::SendMessageW($Main,0x111,[IntPtr]5,[IntPtr]::Zero)
    Check 'source redo restores the native edit' (AwaitSource $Source $Edited) $Edited
    [void][Q]::SendMessageW($Editor,0xB1,[IntPtr]::Zero,[IntPtr]::Zero)
    [void][Q]::SendMessageW($Editor,0x100,[IntPtr]13,[IntPtr]1)
    Check 'Enter is captured from native key-down' (AwaitSource $Source ("`r`n"+$Edited)) ("`r`n"+$Edited)
    [void][Q]::SendMessageW($Main,0x111,[IntPtr]4,[IntPtr]::Zero)
    Check 'Enter is undoable as source text' (AwaitSource $Source $Edited) $Edited
    Show-Ghost $Main
    Snap $Main (Join-Path $PWD 'reports/live-prototype.png')
} finally {
    if (-not $Process.HasExited) {
        [void][Q]::PostMessageW($Main,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
        if (-not $Process.WaitForExit(5000)) { $Process.Kill($true) }
    }
}
Check 'prototype exits normally' $Process.ExitCode 0
if ($script:failed) { exit 1 }
