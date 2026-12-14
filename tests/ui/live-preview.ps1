# Own-window messages only. Run through Isolated.py, never change the clipboard.
param([string]$Exe = './target/release/QckPad.exe')
. "$PSScriptRoot/lib.ps1"
$ErrorActionPreference = 'Stop'
$script:failed = $false
$Directory = Join-Path $env:TEMP ('QckPad-Live-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $Directory | Out-Null
$env:QCKPAD_SESSION_DIR = Join-Path $Directory 'Sessions'
$File = Join-Path $Directory 'notes.md'
$Original = "# Heading 日本語 😀`r`n`r`nOne **bold** word and *italic*.`r`n`r`n``code`` and [link](target.md).`r`n`r`n- A list item`r`n"
[IO.File]::WriteAllText($File,$Original,[Text.UTF8Encoding]::new($false))
$Process = Start-Process (Resolve-Path $Exe) -ArgumentList "`"$File`"" -WindowStyle Hidden -PassThru
function Command([int]$Id) { [void][Q]::SendMessageW($Main,0x111,[IntPtr]$Id,[IntPtr]::Zero) }
function Await([scriptblock]$Condition,[string]$Message) {
    $Deadline=[DateTime]::UtcNow.AddSeconds(8)
    do { if (& $Condition) { Check $Message $true $true; return }; Start-Sleep -Milliseconds 30 } while ([DateTime]::UtcNow -lt $Deadline)
    throw $Message
}
function Normalize([string]$Value) { $Value.Replace("`r`n","`r").Replace("`n","`r") }
function CheckpointContains([string]$Expected) {
    foreach ($Journal in Get-ChildItem -LiteralPath $env:QCKPAD_SESSION_DIR -Filter session.qks -File -Recurse -ErrorAction SilentlyContinue) {
        $Reader=$null
        try {
            $Stream=[IO.File]::Open($Journal.FullName,'Open','Read',([IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete))
            $Reader=[IO.BinaryReader]::new($Stream)
            if ([Text.Encoding]::ASCII.GetString($Reader.ReadBytes(8)) -ne 'QCKSESS1') { continue }
            [void]$Reader.ReadUInt64(); [void]$Reader.ReadUInt64(); $Count=$Reader.ReadUInt64()
            for ($Index=0; $Index -lt $Count; $Index++) {
                $Id=$Reader.ReadUInt64(); $Revision=$Reader.ReadUInt64(); $Units=$Reader.ReadUInt64()
                foreach ($Field in 1..2) { $Length=$Reader.ReadUInt64(); if ($Length -ne [ulong]::MaxValue) { [void]$Reader.ReadBytes([int]$Length) } }
                foreach ($Field in 1..8) { [void]$Reader.ReadUInt64() }
                if ($Reader.ReadUInt64() -eq 1) { [void]$Reader.ReadUInt64(); [void]$Reader.ReadUInt64() }
                $Blob=Join-Path $Journal.DirectoryName ('Doc-{0:x16}-{1:x16}.qkt' -f $Id,$Revision)
                if ($Units -eq $Expected.Length) {
                    $Bytes=[IO.File]::ReadAllBytes($Blob)
                    if ([Text.Encoding]::Unicode.GetString($Bytes,24,[int]$Units*2) -ceq $Expected) { return $true }
                }
            }
        } catch { } finally { if ($Reader) { $Reader.Dispose() } }
    }
    return $false
}
try {
    $Main = Wait-Top $Process.Id 'QckPad' $null
    Await { [Q]::VisibleEdit($Main) -ne [IntPtr]::Zero } 'Source editor initialized'
    $Source = [Q]::VisibleEdit($Main)
    Await { (Text $Source) -ceq $Original } 'Source file loaded exactly'
    Command 68
    $Live = [Q]::GetDlgItem($Main,101)
    Check 'Live preview uses a real native control' ($Live -ne [IntPtr]::Zero) $true
    Check 'Switching views preserves all Markdown' (Normalize (Text $Live)) (Normalize $Original)
    Check 'Switching views leaves saved files unchanged' ([IO.File]::ReadAllText($File)) $Original
    Start-Sleep -Milliseconds 400
    [void][Q]::SendMessageW($Live,0xB1,[IntPtr]0,[IntPtr]0)
    [void][Q]::SendMessageW($Live,0x102,[IntPtr][int][char]'X',[IntPtr]1)
    Command 4
    Await { [IO.File]::ReadAllText($File) -ceq ('X'+$Original) } 'Live typing saves exact Markdown'
    Command 69
    $Source = [Q]::VisibleEdit($Main)
    Check 'Source view reflects the live edit' (Text $Source) ('X'+$Original)
    Command 16
    Check 'Undo from Source reverses a live edit' (Text $Source) $Original
    Command 68
    $Live = [Q]::GetDlgItem($Main,101)
    Command 28
    Check 'Redo from Live restores the same source step' (Normalize (Text $Live)) (Normalize ('X'+$Original))
    Command 16
    Check 'Undo in Live preserves source text' (Normalize (Text $Live)) (Normalize $Original)
    [void][Q]::SendMessageW($Live,0xB1,[IntPtr]3,[IntPtr]10)
    Command 63
    Command 69
    $Source = [Q]::VisibleEdit($Main)
    Check 'Markdown commands share the source controller' ((Text $Source).Contains('**')) $true
    Command 16
    Check 'Markup command is undoable across views' (Text $Source) $Original
    Command 68
    $Live = [Q]::GetDlgItem($Main,101)
    Command 44
    Command 44
    Check 'Theme changes preserve exact source' (Normalize (Text $Live)) (Normalize $Original)
    Command 40
    Command 41
    Check 'Zoom changes preserve exact source' (Normalize (Text $Live)) (Normalize $Original)
    Command 1
    Check 'New tab hides the previous live control' (([Q]::GetWindowLongPtrW($Live,-16).ToInt64() -band 0x10000000) -ne 0) $false
    Command 13
    Check 'Returning to the tab restores live preview' ([Q]::GetDlgItem($Main,101) -eq $Live) $true
    Command 54
    Check 'Reading view remains separate from live editing' ([Q]::GetDlgItem($Main,14) -ne [IntPtr]::Zero) $true
    Command 54
    Command 68
    Start-Sleep -Milliseconds 350
    Show-Ghost $Main
    $Live=[Q]::GetDlgItem($Main,101)
    $LiveBounds=New-Object int[] 4; [void][Q]::GetWindowRect($Live,$LiveBounds)
    $StatusBounds=New-Object int[] 4
    $Status=[IntPtr]::Zero
    [void][Q]::EnumChildWindows($Main,{ param($Handle,$Parameter)
        $Class=[Text.StringBuilder]::new(64); [void][Q]::GetClassNameW($Handle,$Class,64)
        if ($Class.ToString() -eq 'RENotepadStatus') { $script:LiveStatus=$Handle; return $false }; return $true
    },[IntPtr]::Zero)
    $Status=$script:LiveStatus; [void][Q]::GetWindowRect($Status,$StatusBounds)
    Check 'Live viewport ends above the status bar' ($LiveBounds[3] -le $StatusBounds[1]) $true
    Snap $Main (Join-Path $PWD 'reports/live-preview.png')
    Command 69
    Command 4
    Check 'Final save preserves the original fixture' ([IO.File]::ReadAllText($File)) $Original
    Command 68
    $Live = [Q]::GetDlgItem($Main,101)
    [void][Q]::SendMessageW($Live,0xB1,[IntPtr]0,[IntPtr]0)
    [void][Q]::SendMessageW($Live,0x102,[IntPtr][int][char]'R',[IntPtr]1)
    Await { CheckpointContains ('R'+$Original) } 'Recovery journal commits unsaved live text'
    $Process.Kill($true); [void]$Process.WaitForExit(5000)
    $Process = Start-Process (Resolve-Path $Exe) -WindowStyle Hidden -PassThru
    $Main = Wait-Top $Process.Id 'QckPad' $null
    Await { $Handle=[Q]::VisibleEdit($Main); $Handle -ne [IntPtr]::Zero -and (Text $Handle) -ceq ('R'+$Original) } 'Crash recovery restores exact live edits in Source view'
    Check 'Recovery does not overwrite the saved file' ([IO.File]::ReadAllText($File)) $Original
} finally {
    if (-not $Process.HasExited) { $Process.Kill($true); [void]$Process.WaitForExit(5000) }
}
if ($script:failed) { exit 1 }
