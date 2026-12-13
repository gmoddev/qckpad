# Recovery against real processes, isolated data and registry settings.
param([string]$Exe = (Join-Path $PSScriptRoot '../../target/release/QckPad.exe'))
. "$PSScriptRoot/lib.ps1"
$ErrorActionPreference = 'Stop'
$script:failed = $false
$Directory = Join-Path $env:TEMP ('QckPad-Recovery-Tests-' + [Guid]::NewGuid().ToString('N'))
$SessionRoot = Join-Path $Directory 'Sessions'
$env:QCKPAD_SESSION_DIR = $SessionRoot
New-Item -ItemType Directory -Force $Directory | Out-Null
$Processes = [Collections.Generic.List[object]]::new()

function Start-Editor($File) {
    $Arguments = @{ FilePath=$Exe; WindowStyle='Hidden'; PassThru=$true }
    if ($File) { $Arguments.ArgumentList = "`"$File`"" }
    $Process = Start-Process @Arguments
    $Processes.Add($Process)
    [void]$Process.WaitForInputIdle(15000)
    $Main = Wait-Top $Process.Id 'QckPad' ([NullString]::Value)
    if ($Main -eq [IntPtr]::Zero) { throw 'Recovery test window was not created' }
    @{ Process=$Process; Main=$Main }
}
function Command($App,$Id) { [void][Q]::SendMessageW($App.Main,0x111,[IntPtr]$Id,[IntPtr]::Zero) }
function Editor($App) { [Q]::VisibleEdit($App.Main) }
function Wait-Text($App,$Expected) {
    foreach ($Attempt in 1..150) {
        $Handle = Editor $App
        if ($Handle -ne [IntPtr]::Zero -and (Text $Handle) -eq $Expected) { return }
        Start-Sleep -Milliseconds 50
    }
    throw "Recovered text did not arrive. Expected [$Expected], got [$(Text (Editor $App))]"
}
function Add-Text($App,$Value) {
    $Handle = Editor $App
    $Length = (Text $Handle).Length
    [void][Q]::SendMessageW($Handle,0xB1,[IntPtr]$Length,[IntPtr]$Length)
    Type-Text $Handle $Value
}
function Stop-Editor($App) {
    if (-not $App.Process.HasExited) { Stop-Process -Id $App.Process.Id -Force; [void]$App.Process.WaitForExit(5000) }
}
function Journal-Path($App) {
    $Suffix = '-{0:x8}' -f $App.Process.Id
    $Window = Get-ChildItem -LiteralPath $env:QCKPAD_SESSION_DIR -Directory -ErrorAction SilentlyContinue | Where-Object Name -like "*$Suffix" | Select-Object -First 1
    if ($Window) { Join-Path $Window.FullName 'session.qks' }
}
function Skip-String($Reader) {
    $Length = $Reader.ReadUInt64()
    if ($Length -ne [ulong]::MaxValue) { [void]$Reader.ReadBytes([int]$Length) }
}
function Read-Journal($App) {
    $File = Journal-Path $App
    if (-not $File -or -not (Test-Path -LiteralPath $File -PathType Leaf)) { return $null }
    $Stream = [IO.File]::Open($File,[IO.FileMode]::Open,[IO.FileAccess]::Read,([IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete))
    $Reader = [IO.BinaryReader]::new($Stream)
    try {
        if ([Text.Encoding]::ASCII.GetString($Reader.ReadBytes(8)) -ne 'QCKSESS1') { return $null }
        $Generation=$Reader.ReadUInt64(); $Active=$Reader.ReadUInt64(); $Count=$Reader.ReadUInt64()
        $Texts=@(); $Modes=@(); $Selections=@()
        for ($Index=0; $Index -lt $Count; $Index++) {
            $Id=$Reader.ReadUInt64(); $Revision=$Reader.ReadUInt64(); $Units=$Reader.ReadUInt64()
            Skip-String $Reader; Skip-String $Reader
            $Encoding=$Reader.ReadUInt64(); $Mode=$Reader.ReadUInt64()
            $Zoom=$Reader.ReadUInt64(); $Start=$Reader.ReadUInt64(); $End=$Reader.ReadUInt64()
            foreach ($Field in 1..3) { [void]$Reader.ReadUInt64() } # caret, top, modified
            if ($Reader.ReadUInt64() -eq 1) { [void]$Reader.ReadUInt64(); [void]$Reader.ReadUInt64() }
            $Blob=Join-Path (Split-Path $File) ('Doc-{0:x16}-{1:x16}.qkt' -f $Id,$Revision)
            $Bytes=[IO.File]::ReadAllBytes($Blob)
            $Texts += [Text.Encoding]::Unicode.GetString($Bytes,24,[int]$Units*2)
            $Modes += $Mode
            $Selections += "$Start-$End"
        }
        @{ Generation=$Generation; Active=$Active; Texts=$Texts; Modes=$Modes; Selections=$Selections }
    } finally { $Reader.Dispose() }
}
function Wait-Checkpoint($App,$Expected,$Ready) {
    foreach ($Attempt in 1..160) {
        try {
            $Journal=Read-Journal $App
            if ($Journal -and $Journal.Texts.Count -eq @($Expected).Count -and @($Expected | Where-Object { $_ -notin $Journal.Texts }).Count -eq 0 -and (-not $Ready -or (& $Ready $Journal))) { return $Journal }
        } catch { }
        Start-Sleep -Milliseconds 50
    }
    throw 'Expected recovery checkpoint was not committed'
}

try {
    $File=Join-Path $Directory 'original.md'
    [IO.File]::WriteAllText($File,'saved text',[Text.UTF8Encoding]::new($false))
    $Draft="second tab 日本語 😀`r`nunsaved"
    $First='saved text plus unsaved changes'
    $A=Start-Editor $File; Wait-Text $A 'saved text'
    Add-Text $A ' plus unsaved changes'
    Command $A 1; Add-Text $A $Draft; Command $A 62
    [void][Q]::SendMessageW((Editor $A),0xB1,[IntPtr]2,[IntPtr]7)
    $Checkpoint=Wait-Checkpoint $A @($First,$Draft) { param($State) $State.Active -eq 1 -and $State.Modes[1] -eq 2 -and $State.Selections[1] -eq '2-7' }
    Check 'active tab is checkpointed' $Checkpoint.Active 1
    Stop-Editor $A

    $B=Start-Editor; Wait-Text $B $Draft
    Check 'selection survives process termination' (Sel (Editor $B)) '2-7'
    Check 'recovered unsaved tab stays modified' ([int][Q]::SendMessageW((Editor $B),0xB8,[IntPtr]::Zero,[IntPtr]::Zero)) 1
    Command $B 63
    Check 'plain-text language mode is restored' (Text (Editor $B)) $Draft
    Command $B 13; Wait-Text $B $First
    Check 'recovery does not save the original file' ([IO.File]::ReadAllText($File)) 'saved text'
    [void][Q]::SendMessageW((Editor $B),0xB1,[IntPtr]::Zero,[IntPtr]::Zero)
    Type-Text (Editor $B) 'X'
    Command $B 12
    [void][Q]::PostMessageW($B.Main,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
    Check 'closing preserves unsaved tabs without a save dialog' $B.Process.WaitForExit(7000) $true

    $C=Start-Editor; Wait-Text $C $Draft
    Command $C 13; Wait-Text $C ('X'+$First)
    [void](Wait-Checkpoint $C @(('X'+$First),$Draft))
    Stop-Editor $C
    [IO.File]::WriteAllText($File,'external edit',[Text.UTF8Encoding]::new($false))
    $D=Start-Editor; Wait-Text $D ('X'+$First)
    Check 'externally changed originals are preserved' ([IO.File]::ReadAllText($File)) 'external edit'
    Check 'conflicting recovery gets a recovered-copy title' (Title $D.Main).Contains('Recovered original.md') $true

    $E=Start-Editor; Wait-Text $E ''
    Check 'a second window does not steal live tabs' ([Q]::CountEdits($E.Main)) 1
    Add-Text $E 'another window'
    [void](Wait-Checkpoint $D @(('X'+$First),$Draft))
    [void](Wait-Checkpoint $E @('another window'))
    Stop-Editor $D; Stop-Editor $E
    $F=Start-Editor; Wait-Text $F 'another window'
    Check 'both terminated windows recover their tabs' ([Q]::CountEdits($F.Main)) 3
    [void](Wait-Checkpoint $F @('another window',$Draft,('X'+$First)))
    Add-Text $F ' latest'
    [void](Wait-Checkpoint $F @('another window latest',$Draft,('X'+$First)))
    $Manifest=Journal-Path $F
    Stop-Editor $F
    [IO.File]::WriteAllText($Manifest,'damaged manifest')
    $G=Start-Editor; Wait-Text $G 'another window'
    Check 'damaged current state falls back to the previous checkpoint' ([Q]::CountEdits($G.Main)) 3
    [void][Q]::SendMessageW((Editor $G),0xB9,[IntPtr]::Zero,[IntPtr]::Zero)
    Command $G 10
    [void](Wait-Checkpoint $G @($Draft,('X'+$First)))
    Stop-Editor $G
    $H=Start-Editor; Wait-Text $H $Draft
    Check 'explicitly closed tabs stay closed' ([Q]::CountEdits($H.Main)) 2
    Stop-Editor $H

    $env:QCKPAD_SESSION_DIR=Join-Path $Directory 'FailureCase'
    $J=Start-Editor; Wait-Text $J ''
    Add-Text $J 'keep this'
    [void](Wait-Checkpoint $J @('keep this'))
    $Manifest=Journal-Path $J
    [IO.File]::SetAttributes($Manifest,[IO.FileAttributes]::ReadOnly)
    Add-Text $J ' latest'
    # The close request queues the write and disables the window before returning.
    [void][Q]::SendMessageW($J.Main,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
    foreach ($Attempt in 1..140) {
        if ($J.Process.HasExited -or [Q]::IsWindowEnabled($J.Main)) { break }
        Start-Sleep -Milliseconds 50
    }
    Check 'failed checkpoint keeps the window open' $J.Process.HasExited $false
    Check 'failed checkpoint leaves editing enabled' ([Q]::IsWindowEnabled($J.Main)) $true
    Check 'failed checkpoint preserves current text' (Text (Editor $J)) 'keep this latest'
    Check 'recovery errors do not open modal dialogs' ([Q]::Top($J.Process.Id,'#32770',([NullString]::Value))) ([IntPtr]::Zero)
    [IO.File]::SetAttributes($Manifest,[IO.FileAttributes]::Normal)
    [void][Q]::PostMessageW($J.Main,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
    Check 'closing retries successfully after the write error is resolved' $J.Process.WaitForExit(7000) $true
    $K=Start-Editor; Wait-Text $K 'keep this latest'; Stop-Editor $K
} finally {
    foreach ($Process in $Processes) { if (-not $Process.HasExited) { Stop-Process -Id $Process.Id -Force; [void]$Process.WaitForExit(5000) } }
    $Resolved=[IO.Path]::GetFullPath($Directory)
    $Prefix=[IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')+'\QckPad-Recovery-Tests-'
    if ($Resolved.StartsWith($Prefix,[StringComparison]::OrdinalIgnoreCase)) {
        Get-ChildItem -LiteralPath $Resolved -File -Recurse | ForEach-Object { [IO.File]::SetAttributes($_.FullName,[IO.FileAttributes]::Normal) }
        Remove-Item -LiteralPath $Resolved -Recurse -Force
    }
    Remove-Item -LiteralPath $TestKey -Recurse -ErrorAction SilentlyContinue
}
if ($script:failed) { exit 1 }
