# Capture + canonical bridge + normal presentation, on a private desktop.
param([string]$Exe='./target/release/QckPad.exe')
. "$PSScriptRoot/../ui/lib.ps1"
$ErrorActionPreference='Stop'
$Directory=Join-Path $env:TEMP ('QckPad-LivePerf-'+[Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $Directory | Out-Null
$Rows=[Collections.Generic.List[object]]::new()
foreach ($Units in @(1024,32768,262144,983040)) {
    foreach ($Mode in @('Source','Live')) {
        $File=Join-Path $Directory "$Units-$Mode.md"
        $Value=(('Plain text with ordinary words and no formatting. '+"`r`n")*([int]($Units/48)+2)).Substring(0,$Units)
        [IO.File]::WriteAllText($File,$Value,[Text.UTF8Encoding]::new($false))
        $env:QCKPAD_SESSION_DIR=Join-Path $Directory "$Units-$Mode-sessions"
        $Process=Start-Process (Resolve-Path $Exe) -ArgumentList "`"$File`"" -WindowStyle Hidden -PassThru
        try {
            $Main=Wait-Top $Process.Id 'QckPad' $null
            $Deadline=[DateTime]::UtcNow.AddSeconds(12)
            do { $Editor=[Q]::VisibleEdit($Main); if ($Editor -ne [IntPtr]::Zero -and (Text $Editor).Length -eq $Units) { break }; Start-Sleep -Milliseconds 20 } while ([DateTime]::UtcNow -lt $Deadline)
            if ($Editor -eq [IntPtr]::Zero) { throw 'Performance fixture did not load.' }
            if ($Mode -eq 'Live') { [void][Q]::SendMessageW($Main,0x111,[IntPtr]68,[IntPtr]::Zero); $Editor=[Q]::GetDlgItem($Main,101) }
            if ($Editor -eq [IntPtr]::Zero) { throw 'Live performance control did not open.' }
            Start-Sleep -Milliseconds 450
            [void][Q]::SendMessageW($Editor,0xB1,[IntPtr]2147483647,[IntPtr]2147483647)
            $Samples=[Collections.Generic.List[double]]::new()
            foreach ($Index in 0..23) {
                $Clock=[Diagnostics.Stopwatch]::StartNew()
                [void][Q]::SendMessageW($Editor,0x102,[IntPtr]120,[IntPtr]1)
                [void][Q]::SendMessageW($Main,0x8014,[IntPtr]::Zero,[IntPtr]::Zero)
                [void][Q]::SendMessageW($Main,0x8009,[IntPtr]::Zero,[IntPtr]::Zero)
                $Elapsed=$Clock.Elapsed.TotalMilliseconds
                if ($Index -ge 4) { $Samples.Add($Elapsed) }
            }
            if (-not (Text $Editor).EndsWith('x'*24)) { throw 'Timed input did not preserve every character.' }
            $Sorted=@($Samples | Sort-Object)
            $Row=[ordered]@{Units=$Units; Mode=$Mode; MedianMs=$Sorted[10]; P95Ms=$Sorted[18]; MaxMs=$Sorted[19]; Samples=20}
            $Rows.Add($Row); Write-Output "[QckPad:LiveUI] $($Row | ConvertTo-Json -Compress)"
        } finally { if (-not $Process.HasExited) { $Process.Kill($true); [void]$Process.WaitForExit(5000) } }
    }
}
$Rows.ToArray() | ConvertTo-Json -Depth 4 | Set-Content reports/live-input-performance.json -Encoding utf8
