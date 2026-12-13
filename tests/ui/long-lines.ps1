# Source-coordinate, file and undo checks for the conditional long-line engine.
param([string]$Exe = (Join-Path $PSScriptRoot '../../target/release/QckPad.exe'))
. "$PSScriptRoot/lib.ps1"
$ErrorActionPreference='Stop'
$script:failed=$false
$Directory=Join-Path $env:TEMP ('QckPad-LongLine-Tests-'+[Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $Directory | Out-Null
$File=Join-Path $Directory 'long.txt'
$Original=('0123456789abcdef'*65536)
[IO.File]::WriteAllText($File,$Original,[Text.UTF8Encoding]::new($false))
$Process=Start-Process $Exe -ArgumentList "`"$File`"" -WindowStyle Hidden -PassThru
$Watchdog=Start-Job -ArgumentList $Process.Id,$Process.StartTime.Ticks -ScriptBlock {
    param($Id,$Started)
    Start-Sleep -Seconds 90
    $Owned=Get-Process -Id $Id -ErrorAction SilentlyContinue
    if ($Owned -and $Owned.StartTime.Ticks -eq $Started) { Stop-Process -Id $Id -Force }
}
function Check($Name,$Got,$Want) {
    if ("$Got" -eq "$Want") { "PASS $Name"; return }
    $Actual=[string]$Got; $Expected=[string]$Want
    if ($Actual.Length -gt 160) { $Actual="length $($Actual.Length), prefix [$($Actual.Substring(0,80))]" }
    if ($Expected.Length -gt 160) { $Expected="length $($Expected.Length), prefix [$($Expected.Substring(0,80))]" }
    throw "FAIL $Name : got [$Actual] want [$Expected]"
}
function Command($Id) { "[QckPad:Test] Command $Id"; [void][Q]::SendMessageW($Main,0x111,[IntPtr]$Id,[IntPtr]::Zero) }
function Select-Text($Start,$End) { [void][Q]::SendMessageW($Editor,0xB1,[IntPtr]$Start,[IntPtr]$End) }
try {
    [void]$Process.WaitForInputIdle(15000)
    $Main=Wait-Top $Process.Id 'QckPad' ([NullString]::Value)
    foreach ($Attempt in 1..100) {
        $Editor=[Q]::VisibleEdit($Main)
        if ($Editor -ne [IntPtr]::Zero -and (Text $Editor).Length -eq $Original.Length) { break }
        Start-Sleep -Milliseconds 50
    }
    $Class=[Text.StringBuilder]::new(40); [void][Q]::GetClassNameW($Editor,$Class,40)
    Check 'a long unwrapped line uses the conditional native backend' $Class.ToString() 'RICHEDIT50W'
    Check 'opening a long line preserves all text' (Text $Editor) $Original
    Select-Text 300000 400000
    Check 'large source selections do not truncate at 16 bits' (Sel $Editor) '300000-400000'
    Select-Text 500000 500000
    [void][Q]::SendMessageW($Editor,0x102,[IntPtr]90,[IntPtr]1)
    $Changed=$Original.Insert(500000,'Z')
    Check 'typing uses the correct source offset' (Text $Editor) $Changed
    Command 16
    Check 'undo restores the entire long line' (Text $Editor) $Original
    Command 28
    Check 'redo restores the edit' (Text $Editor) $Changed
    [void][Q]::SendMessageW($Editor,0x100,[IntPtr]8,[IntPtr]1)
    Check 'backspace removes the correct long-line character' (Text $Editor) $Original
    Command 16
    Check 'undo restores a fast backspace' (Text $Editor) $Changed
    Select-Text 500001 500001
    Type-Text $Editor "`r`n日本語 😀`r`nend"
    $Changed=$Changed.Insert(500001,"`r`n日本語 😀`r`nend")
    Check 'multiline Unicode insertion keeps source CRLF coordinates' (Text $Editor) $Changed
    Select-Text 500003 500009
    Check 'selection after a paragraph maps back to source offsets' (Sel $Editor) '500003-500009'
    Command 4
    Check 'saving keeps the exact UTF-8 bytes' ([Convert]::ToBase64String([IO.File]::ReadAllBytes($File))) ([Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($Changed)))
    Command 44; Command 44
    Check 'theme changes do not modify the document' ([int][Q]::SendMessageW($Editor,0xB8,[IntPtr]::Zero,[IntPtr]::Zero)) 0
    Command 32
    $Editor=[Q]::VisibleEdit($Main)
    Check 'switching to wrapped view preserves source text' (Text $Editor) $Changed
    Command 32
    $Editor=[Q]::VisibleEdit($Main)
    Check 'switching back preserves source text' (Text $Editor) $Changed
} finally {
    if ($Editor -and $Editor -ne [IntPtr]::Zero) { [void][Q]::SendMessageW($Editor,0xB9,[IntPtr]::Zero,[IntPtr]::Zero) }
    if (-not $Process.HasExited) {
        [void][Q]::PostMessageW($Main,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
        if (-not $Process.WaitForExit(5000)) { Stop-Process -Id $Process.Id -Force; [void]$Process.WaitForExit(5000) }
    }
    Stop-Job $Watchdog; Remove-Job $Watchdog
    $Resolved=[IO.Path]::GetFullPath($Directory)
    $Prefix=[IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')+'\QckPad-LongLine-Tests-'
    if ($Resolved.StartsWith($Prefix,[StringComparison]::OrdinalIgnoreCase)) { Remove-Item -LiteralPath $Resolved -Recurse -Force }
    Remove-Item -LiteralPath $TestKey -Recurse -ErrorAction SilentlyContinue
}
if ($script:failed) { exit 1 }
