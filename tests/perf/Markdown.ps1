# Compare both release builds on the same runner. Hidden native messages only.
param([Parameter(Mandatory)][string]$Baseline, [Parameter(Mandatory)][string]$Candidate,
    [string]$BaselineRevision='51cd598ea405e3dcb1fceafc52343daa8154be06',
    [string[]]$OnlyCase=@(), [ValidateRange(1,10)][int]$Repeats=3)
. "$PSScriptRoot/../ui/lib.ps1"
$ErrorActionPreference = 'Stop'
Add-Type @'
using System.Runtime.InteropServices;
public static class NativePerf {
    [DllImport("gdi32.dll")] public static extern bool GdiFlush();
    [DllImport("user32.dll")] public static extern uint GetGuiResources(System.IntPtr process, uint flags);
}
'@
$Directory = Join-Path $env:TEMP ('QckPad-Perf-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $Directory | Out-Null
$Rows = @()
function Distribution($Values) {
    $Sorted = @($Values | Sort-Object)
    @{ MedianMs=$Sorted[[int][Math]::Floor($Sorted.Count/2)]; P95Ms=$Sorted[[Math]::Min($Sorted.Count-1,[int][Math]::Floor($Sorted.Count*.95))]; MaxMs=$Sorted[-1]; Samples=$Sorted.Count }
}
try {
    foreach ($Case in @(
        @{Name='plain-1m'; Size=1MB; Pattern="A plain line with several words 0123456789.`r`n"; Ext='txt'},
        @{Name='markdown-1m'; Size=1MB; Pattern="# Heading`r`n`r`nA **bold** word with ``code`` and [link](x.md).`r`n- item`r`n`r`n"; Ext='md'},
        @{Name='plain-10m'; Size=10MB; Pattern="A plain line with several words 0123456789.`r`n"; Ext='txt'},
        @{Name='long-line-1m'; Size=1MB; Pattern='abcdef0123456789'; Ext='txt'},
        @{Name='long-crlf-1m'; Size=1MB; Pattern=(('L'*65536)+"`r`nTail paragraph`r`n"); Ext='txt'},
        @{Name='markdown-unicode-1m'; Size=1MB; Pattern="# Heading`r`n`r`n日本語 é **bold** 😀 [link](x.md).`r`n- item`r`n`r`n"; Ext='md'}
    )) {
        if ($OnlyCase.Count -gt 0 -and $Case.Name -notin $OnlyCase) { continue }
        $InputFile = Join-Path $Directory ($Case.Name + '.' + $Case.Ext)
        $Content = ($Case.Pattern * [int][Math]::Ceiling($Case.Size / $Case.Pattern.Length)).Substring(0,$Case.Size)
        if ([char]::IsHighSurrogate($Content[-1])) { $Content += [char]0xDC00 }
        if ($Content.EndsWith("`r")) { $Content += "`n" }
        [IO.File]::WriteAllText($InputFile,$Content,[Text.UTF8Encoding]::new($false))
        foreach ($Repeat in 1..$Repeats) {
            $Builds = @(@{Name='before'; Exe=$Baseline; Class='QckPad'},@{Name='after'; Exe=$Candidate; Class='QckPad'})
            if ($Repeat % 2 -eq 0) { [array]::Reverse($Builds) }
            foreach ($Build in $Builds) {
                Remove-Item -LiteralPath $TestKey -Recurse -ErrorAction SilentlyContinue
                New-Item -Path $TestKey -Force | Out-Null
                New-ItemProperty -Path $TestKey -Name fCheckUpdates -Value 0 -PropertyType DWord -Force | Out-Null
                $Clock = [Diagnostics.Stopwatch]::StartNew()
                $Process = Start-Process $Build.Exe -ArgumentList "`"$InputFile`"" -WindowStyle Hidden -PassThru
                $Main = [IntPtr]::Zero
                try {
                    if (-not $Process.WaitForInputIdle(15000)) { throw 'Editor startup timed out' }
                    $StartMs = $Clock.Elapsed.TotalMilliseconds
                    foreach ($Attempt in 1..100) {
                        $Main = [Q]::Top($Process.Id,$Build.Class,([NullString]::Value))
                        if ($Main -ne [IntPtr]::Zero) { break }
                        Start-Sleep -Milliseconds 50
                    }
                    if ($Main -eq [IntPtr]::Zero) { throw 'Editor window not found' }
                    $Editor = [IntPtr]::Zero
                    foreach ($Attempt in 1..100) {
                        $Editor = [Q]::VisibleEdit($Main)
                        if ($Editor -ne [IntPtr]::Zero -and [int][Q]::SendMessageW($Editor,0x0E,[IntPtr]::Zero,[IntPtr]::Zero) -eq $Content.Length) { break }
                        Start-Sleep -Milliseconds 50
                    }
                    if ($Editor -eq [IntPtr]::Zero) { throw 'Native editor was not created' }
                    if ([int][Q]::SendMessageW($Editor,0x0E,[IntPtr]::Zero,[IntPtr]::Zero) -ne $Content.Length) { throw 'Document did not finish loading' }
                    $DocumentReadyMs = $Clock.Elapsed.TotalMilliseconds
                    Show-Ghost $Main 980 650 # fixed layout, no activation; includes a 700 ms settling delay
                    $Rect = New-Object int[] 4
                    [void][Q]::GetClientRect($Editor,$Rect)
                    $Bitmap = [Drawing.Bitmap]::new([Math]::Max(1,$Rect[2]),[Math]::Max(1,$Rect[3]))
                    $Graphics = [Drawing.Graphics]::FromImage($Bitmap)
                    $Graphics.Clear([Drawing.Color]::Magenta)
                    $Dc = $Graphics.GetHdc()
                    $PaintTimes = @()
                    $WarmGdi = 0
                    try {
                        foreach ($Index in 0..23) {
                            $Clock.Restart()
                            # PrintWindow brokers the DC across processes. A raw
                            # WM_PRINTCLIENT cannot use this process's HDC there.
                            if (-not [Q]::PrintWindow($Editor,$Dc,2)) { throw 'Native frame capture failed' }
                            [void][NativePerf]::GdiFlush()
                            if ($Index -ge 4) { $PaintTimes += $Clock.Elapsed.TotalMilliseconds }
                            if ($Index -eq 3) { $WarmGdi = [NativePerf]::GetGuiResources($Process.Handle,0) }
                        }
                    } finally { $Graphics.ReleaseHdc($Dc); $Graphics.Dispose() }
                    $Ink = 0
                    $HeadingInk = 0
                    try {
                        foreach ($Y in 16..60) {
                            foreach ($X in 16..180) {
                                $Pixel = $Bitmap.GetPixel($X,$Y)
                                if ($Pixel.R -ne 255 -or $Pixel.G -ne 0 -or $Pixel.B -ne 255) { $Ink++ }
                                if ($Pixel.G -gt $Pixel.R + 20 -and $Pixel.G -gt $Pixel.B + 20) { $HeadingInk++ }
                            }
                        }
                    } finally { $Bitmap.Dispose() }
                    if ($Ink -lt 20) { throw 'Native paint did not produce a frame; timing would be invalid' }
                    if ($Case.Ext -eq 'md' -and $HeadingInk -lt 10) { throw 'Markdown frame had no heading colors; styling was not ready' }
                    $FinalGdi = [NativePerf]::GetGuiResources($Process.Handle,0)
                    if ($WarmGdi -gt 0 -and $FinalGdi -gt $WarmGdi + 2) { throw 'GDI handles grew across repeated unchanged paints' }
                    $Process.Refresh()
                    $BeforePrivate = $Process.PrivateMemorySize64
                    $Position = if ($Case.Name -eq 'long-crlf-1m') { 32768 } else { [int]($Content.Length / 2) }
                    if ([char]::IsLowSurrogate($Content[$Position])) { $Position++ }
                    if ($Content[$Position] -eq "`n" -and $Content[$Position-1] -eq "`r") { $Position++ }
                    $StartPosition = $Position
                    $Times = @()
                    $SelectionTimes = @()
                    $CharacterTimes = @()
                    $PresentationTimes = @()
                    $SettledTimes = @()
                    foreach ($Index in 0..67) {
                        $Clock.Restart()
                        [void][Q]::SendMessageW($Editor,0xB1,[IntPtr]$Position,[IntPtr]$Position)
                        $SelectionTime = $Clock.Elapsed.TotalMilliseconds
                        $Clock.Restart()
                        [void][Q]::SendMessageW($Editor,0x102,[IntPtr]120,[IntPtr]1)
                        $CharacterTime = $Clock.Elapsed.TotalMilliseconds
                        $Clock.Restart()
                        # Candidate drains coalesced presentation work here. The
                        # baseline performs it synchronously and ignores this message.
                        [void][Q]::SendMessageW($Main,0x8009,[IntPtr]::Zero,[IntPtr]::Zero)
                        $PresentationTime = $Clock.Elapsed.TotalMilliseconds
                        if ($Index -ge 4) {
                            $Times += $SelectionTime + $CharacterTime
                            $SelectionTimes += $SelectionTime
                            $CharacterTimes += $CharacterTime
                            $PresentationTimes += $PresentationTime
                            $SettledTimes += $SelectionTime + $CharacterTime + $PresentationTime
                        }
                        $Position++
                    }
                    if ((Text $Editor) -cne $Content.Insert($StartPosition,('x'*68))) { throw 'Timed edits did not preserve the expected document' }
                    $Rows += @{ Build=$Build.Name; Case=$Case.Name; Repeat=$Repeat; StartInputIdleMs=$StartMs; DocumentReadyMs=$DocumentReadyMs;
                        EditMessage=Distribution $Times; SelectionMessage=Distribution $SelectionTimes;
                        PresentationMessage=Distribution $PresentationTimes; SettledEdit=Distribution $SettledTimes;
                        CharacterMessage=Distribution $CharacterTimes; PaintCall=Distribution $PaintTimes;
                        NativeFrameValidated=$true; GdiHandlesAfterWarmup=$WarmGdi; GdiHandlesAfterPaint=$FinalGdi; PrivateBytesBeforeEdits=$BeforePrivate }
                    Write-Output "[QckPad:Perf] $($Build.Name) $($Case.Name) repeat $Repeat completed."
                } finally {
                    if ($Main -ne [IntPtr]::Zero) {
                        $Editor = [Q]::VisibleEdit($Main)
                        [void][Q]::SendMessageW($Editor,0xB9,[IntPtr]::Zero,[IntPtr]::Zero)
                        [void][Q]::PostMessageW($Main,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
                    }
                    if (-not $Process.WaitForExit(5000)) { Stop-Process -Id $Process.Id -Force }
                }
            }
        }
    }
    $ReportDirectory = Join-Path $PSScriptRoot '../../reports'
    New-Item -ItemType Directory -Force $ReportDirectory | Out-Null
    @{ Method='Hidden startup to WaitForInputIdle and complete native document text, then a fixed 980x650 ghost window without activation. EM_SETSEL, WM_CHAR and a synchronous presentation drain are measured separately; SettledEdit includes all three. PrintWindow plus GdiFlush is measured separately with frame and GDI-handle validation. Exact timed text is checked. Warm filesystem cache and alternating build order; Repeats specifies processes per build/case. Excludes physical input/display latency. Local runs use a private desktop; CI uses the runner desktop.';
       Repeats=$Repeats;
       Host=$env:COMPUTERNAME; BaselineRevision=$BaselineRevision;
       CandidateRevision=(git rev-parse HEAD); Rows=$Rows } | ConvertTo-Json -Depth 8 | Set-Content (Join-Path $ReportDirectory 'application-performance.json')
} finally {
    Remove-Item -LiteralPath $Directory -Recurse -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $TestKey -Recurse -ErrorAction SilentlyContinue
}
