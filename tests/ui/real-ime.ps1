# Real virtual-key input is permitted only on a disposable GitHub-hosted VM.
# This script deliberately refuses to run on the user's PC or a shared worker.
param([ValidateSet('ja-JP','zh-CN','ko-KR')][string]$Language, [string]$Exe, [switch]$Integrated)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Real IME acceptance requires a disposable GitHub-hosted runner. No input was sent.'
}
. "$PSScriptRoot/lib.ps1"
$ReportPath = Join-Path $PWD $(if ($Integrated) { 'reports/real-ime/editor' } else { 'reports/real-ime/workbench' })
New-Item -ItemType Directory -Force $ReportPath | Out-Null
Start-Transcript -Path (Join-Path $ReportPath 'acceptance.log') | Out-Null
$Plan = @{
    'ja-JP' = @{ Layout='00000411'; Language=0x411; Keys='NIHON'; Preedit='にほ'; Probe='A'; Toggle=0x19; Word='日本'; Commit=13; CancelKeys='KA'; Cancel=27 }
    'zh-CN' = @{ Layout='00000804'; Language=0x804; Keys='NIHAO'; Preedit='nihao'; Probe='N'; Toggle=0x10; Word='你好'; Commit=32; CancelKeys='HAO'; Cancel=27 }
    'ko-KR' = @{ Layout='00000412'; Language=0x412; Keys='GKSRMF'; Preedit='한글'; Probe='R'; Toggle=0x15; Word='한글'; Commit=39; CancelKeys='R'; Cancel=8 }
}[$Language]
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class RealIme {
    [StructLayout(LayoutKind.Sequential)] public struct Keyboard { public ushort Key, Scan; public uint Flags, Time; public IntPtr Extra; }
    [StructLayout(LayoutKind.Sequential)] public struct Mouse { public int X,Y; public uint Data,Flags,Time; public IntPtr Extra; }
    [StructLayout(LayoutKind.Explicit)] public struct Payload { [FieldOffset(0)] public Keyboard Keyboard; [FieldOffset(0)] public Mouse Mouse; }
    [StructLayout(LayoutKind.Sequential)] public struct Input { public uint Type; public Payload Payload; }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left,Top,Right,Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Gui { public uint Size,Flags; public IntPtr Active,Focus,Capture,MenuOwner,MoveSize,Caret; public Rect CaretRect; }
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr Window);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr Window,int Show);
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint From,uint To,bool Attach);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint Thread);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr LoadKeyboardLayoutW(string Id,uint Flags);
    [DllImport("user32.dll")] public static extern bool GetGUIThreadInfo(uint Thread,ref Gui Info);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr Window,out uint Process);
    [DllImport("user32.dll")] public static extern uint MapVirtualKeyW(uint Key,uint Mode);
    [DllImport("user32.dll",SetLastError=true)] static extern uint SendInput(uint Count,Input[] Inputs,int Size);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int Index);
    public static Gui State(uint Thread) { var Info=new Gui {Size=(uint)Marshal.SizeOf<Gui>()}; if(!GetGUIThreadInfo(Thread,ref Info)) throw new Exception("Could not read GUI state."); return Info; }
    public static void Key(ushort Key,IntPtr Main,IntPtr Editor,uint Thread) {
        var Info=State(Thread);
        if(GetForegroundWindow()!=Main || Info.Focus!=Editor || (Info.Flags & 0x1C)!=0) throw new Exception("IME input target lost focus or entered a menu. No key was sent.");
        var Down=new Input {Type=1,Payload=new Payload {Keyboard=new Keyboard {Key=Key,Scan=(ushort)MapVirtualKeyW(Key,0)}}};
        var Up=Down; Up.Payload.Keyboard.Flags=2;
        if(SendInput(2,new[]{Down,Up},Marshal.SizeOf<Input>())!=2) throw new Exception("SendInput did not accept both key events.");
    }
}
'@
$Observations = [Collections.Generic.List[object]]::new()
$Process = $null
$Main = [IntPtr]::Zero
$Passed = $false
$NativeTextReader = (Get-Command Text -CommandType Function).ScriptBlock
function Text($Control) {
    if ($Integrated -and $Main -ne [IntPtr]::Zero) {
        $Flags = [long][Q]::SendMessageW($Main,0x8016,[IntPtr]::Zero,[IntPtr]::Zero)
        if ($Control -eq [IntPtr](-7)) {
            if ($Flags -lt 0) { return 'Source view. Composition: false. Fault: false.' }
            return "Modified: $(($Flags -band 4) -ne 0). Composition: $((($Flags -band 1) -ne 0).ToString().ToLowerInvariant()). Fault: $(($Flags -band 2) -ne 0)."
        }
    }
    & $NativeTextReader $Control
}
$UndoCommand = if ($Integrated) { 16 } else { 4 }
$RedoCommand = if ($Integrated) { 28 } else { 5 }
function Observe([string]$Stage) {
    $Observation = [ordered]@{Stage=$Stage; Source=(Text $Source); Native=(Text $Editor); Status=(Text $Status)}
    $Observations.Add($Observation)
    Write-Output "[QckPad:IME] $Stage | $($Observation.Status) | $($Observation.Source | ConvertTo-Json -Compress)"
}
function Require([bool]$Condition,[string]$Message) { if (-not $Condition) { throw $Message }; Write-Output "[QckPad:IME] Passed: $Message" }
function Await([scriptblock]$Condition,[string]$Message,[int]$Milliseconds=7000) {
    $Deadline = [DateTime]::UtcNow.AddMilliseconds($Milliseconds)
    do { if (& $Condition) { Write-Output "[QckPad:IME] Passed: $Message"; return }; Start-Sleep -Milliseconds 50 } while ([DateTime]::UtcNow -lt $Deadline)
    Observe "Failed: $Message"
    throw "Timed out: $Message"
}
function Key([int]$Code) { [RealIme]::Key([uint16]$Code,$Main,$Editor,$Thread); Start-Sleep -Milliseconds 160 }
function Keys([string]$Text) { foreach ($Character in $Text.ToCharArray()) { Key ([int]$Character) } }
function Normalize([string]$Text) { $Text.Replace("`r`n","`r").Replace("`n","`r") }
function Snapshot([string]$Name) {
    $Bounds = [int[]]::new(4); [void][Q]::GetWindowRect($Main,$Bounds)
    $Left=[Math]::Max(0,$Bounds[0]); $Top=[Math]::Max(0,$Bounds[1])
    $Width=[Math]::Min([RealIme]::GetSystemMetrics(0),$Bounds[2])-$Left
    $Height=[Math]::Min([RealIme]::GetSystemMetrics(1),$Bounds[3])-$Top
    $Bitmap = [Drawing.Bitmap]::new($Width,$Height)
    $Graphics = [Drawing.Graphics]::FromImage($Bitmap)
    try { $Graphics.CopyFromScreen($Left,$Top,0,0,$Bitmap.Size); $Bitmap.Save((Join-Path $ReportPath "$Name.png")) } finally { $Graphics.Dispose(); $Bitmap.Dispose() }
}
try {
    if ($Integrated) {
        $Fixture = Join-Path $ReportPath 'fixture.md'
        [IO.File]::WriteAllText($Fixture,"# Native prototype`r`n`r`nSelect **markers** and edit here.`nEdit here: 日本語 😀`r`n",[Text.UTF8Encoding]::new($false))
        $Arguments = "`"$Fixture`""; $WindowClass = 'QckPad'; $SourceId = 15
    } else { $Arguments='--live-preview-prototype'; $WindowClass='QckPadLivePrototype'; $SourceId=102 }
    $Process = Start-Process (Resolve-Path $Exe) -ArgumentList $Arguments -WindowStyle Hidden -PassThru
    $Main = Wait-Top $Process.Id $WindowClass $null
    Require ($Main -ne [IntPtr]::Zero) 'Native workbench opened.'
    Await { [Q]::GetDlgItem($Main,$SourceId) -ne [IntPtr]::Zero } 'Editor controls initialized.'
    $Source = [Q]::GetDlgItem($Main,$SourceId)
    if ($Integrated) { [void][Q]::SendMessageW($Main,0x111,[IntPtr]68,[IntPtr]::Zero); $Status = [IntPtr](-7) }
    else { $Status = [Q]::GetDlgItem($Main,103) }
    $Editor = [Q]::GetDlgItem($Main,101)
    Require ($Editor -ne [IntPtr]::Zero) 'Native live control exists.'
    if ($Integrated) { Await { ([long][Q]::SendMessageW($Main,0x8016,[IntPtr]::Zero,[IntPtr]::Zero) -band 8) -ne 0 } 'The main editor applied its parsed live presentation.' }
    Await { (Text $Source).Length -gt 0 } 'Canonical example loaded.'
    $Initial = Text $Source
    $Opening = $Initial.IndexOf('**markers**')
    Require ($Opening -ge 0) 'Markdown fixture exists.'
    $Insertion = $Opening+2
    $NativeOpening = (Normalize $Initial.Substring(0,$Opening)).Length
    [void][Q]::SendMessageW($Editor,0xB1,[IntPtr]$NativeOpening,[IntPtr]($NativeOpening+2))
    if (-not $Integrated) { [void][Q]::SendMessageW($Main,0x111,[IntPtr]2,[IntPtr]::Zero) }
    [void][Q]::SendMessageW($Editor,0xB1,[IntPtr]($NativeOpening+2),[IntPtr]($NativeOpening+2))
    [void][RealIme]::ShowWindow($Main,5)
    $OwnerId = [uint32]0; $Thread = [RealIme]::GetWindowThreadProcessId($Main,[ref]$OwnerId)
    $Attached = [RealIme]::AttachThreadInput([RealIme]::GetCurrentThreadId(),$Thread,$true)
    try {
        [void][RealIme]::SetForegroundWindow($Main)
        [void][Q]::SendMessageW($Main,0x7,[IntPtr]::Zero,[IntPtr]::Zero)
    } finally { if ($Attached) { [void][RealIme]::AttachThreadInput([RealIme]::GetCurrentThreadId(),$Thread,$false) } }
    Await { [RealIme]::GetForegroundWindow() -eq $Main -and [RealIme]::State($Thread).Focus -eq $Editor } 'Only the workbench receives real keys.'
    $Layout = [RealIme]::LoadKeyboardLayoutW($Plan.Layout,1)
    Require ($Layout -ne [IntPtr]::Zero) 'Input layout is available.'
    [void][Q]::PostMessageW($Main,0x50,[IntPtr]::Zero,$Layout)
    Await { ([RealIme]::GetKeyboardLayout($Thread).ToInt64() -band 0xFFFF) -eq $Plan.Language } 'Workbench uses the requested language.'
    # Prove native mode with a real composition, then cancel it. Do not assume
    # that toggling Hangul after VK_IME_ON leaves the IME in its native mode.
    $NativeMode = $false
    foreach ($Toggle in @(0x16,$Plan.Toggle)) {
        Key $Toggle
        Start-Sleep -Milliseconds 700
        Keys $Plan.Probe
        Await { (Text $Source) -cne $Initial } 'The mode probe received a real character.' 10000
        if ((Text $Status).Contains('Composition: true')) {
            for ($Attempt=0; $Attempt -lt 3; $Attempt++) {
                Key $Plan.Cancel
                if ((Text $Source) -ceq $Initial -and (Text $Status).Contains('Composition: false')) { break }
            }
            Await { (Text $Source) -ceq $Initial -and (Text $Status).Contains('Composition: false') } 'The real mode probe cancels without changing source.'
            $NativeMode = $true; break
        }
        [void][Q]::SendMessageW($Main,0x111,[IntPtr]$UndoCommand,[IntPtr]::Zero)
        Await { (Text $Source) -ceq $Initial } 'Direct-mode probe was undone.'
    }
    Require $NativeMode 'The Microsoft IME is in native composition mode.'
    Keys $Plan.Keys
    Await { (Text $Status).Contains('Composition: true') -and (Text $Source).Replace("'",'').Replace(' ','').Contains($Plan.Preedit) } 'The real IME processed the complete preedit.' 10000
    Await { (Normalize (Text $Source)) -ceq (Normalize (Text $Editor)) } 'Canonical provisional source matches native preedit.'
    Observe 'Real preedit'
    Snapshot 'preedit'
    if ($Integrated) {
        $BeforeTheme = Text $Source
        [void][Q]::SendMessageW($Main,0x111,[IntPtr]44,[IntPtr]::Zero)
        [void][Q]::SendMessageW($Main,0x111,[IntPtr]44,[IntPtr]::Zero)
        Require ((Text $Source) -ceq $BeforeTheme -and (Text $Status).Contains('Composition: true')) 'Theme changes preserve the active real composition.'
    } else {
        [void][Q]::SendMessageW($Main,0x111,[IntPtr]2,[IntPtr]::Zero)
        Require ((Text $Status).Contains('composition')) 'Formatting is deferred during real composition.'
    }
    if ($Language -eq 'ja-JP') {
        Key 32
        Await { (Text $Editor).Contains($Plan.Word) } 'Japanese conversion produced the expected candidate.'
        Observe 'Converted candidate'; Snapshot 'candidate'
    }
    Key $Plan.Commit
    $Expected = $Initial.Insert($Insertion,$Plan.Word)
    Await { (Text $Source) -ceq $Expected -and (Text $Status).Contains('Composition: false') } 'Commit preserves exact Markdown, mixed newlines and surrounding Unicode.'
    Require ((Normalize (Text $Source)) -ceq (Normalize (Text $Editor))) 'Committed native and canonical text agree.'
    Observe 'Committed'
    Snapshot 'committed'
    $UndoCount = 0
    do {
        [void][Q]::SendMessageW($Main,0x111,[IntPtr]$UndoCommand,[IntPtr]::Zero); Start-Sleep -Milliseconds 100; $UndoCount++
    } while ((Text $Source) -cne $Initial -and $UndoCount -lt 4 -and $Language -eq 'ko-KR')
    Await { (Text $Source) -ceq $Initial } 'Source undo restores the exact original.'
    [void][Q]::SendMessageW($Editor,0xB1,[IntPtr]($NativeOpening+2),[IntPtr]($NativeOpening+2))
    Keys $Plan.CancelKeys
    Await { (Text $Status).Contains('Composition: true') } 'A second real composition started.'
    for ($Attempt=0; $Attempt -lt 3; $Attempt++) {
        Key $Plan.Cancel
        if ((Text $Source) -ceq $Initial -and (Text $Status).Contains('Composition: false')) { break }
    }
    Await { (Text $Source) -ceq $Initial -and (Text $Status).Contains('Composition: false') } 'Cancellation leaves the exact source unchanged.'
    for ($Index=0; $Index -lt $UndoCount; $Index++) { [void][Q]::SendMessageW($Main,0x111,[IntPtr]$RedoCommand,[IntPtr]::Zero); Start-Sleep -Milliseconds 100 }
    Await { (Text $Source) -ceq $Expected } 'Cancellation preserves the source redo history.'
    Observe 'Redo after cancellation'
    if ($Integrated) {
        [void][Q]::SendMessageW($Main,0x111,[IntPtr]4,[IntPtr]::Zero)
        Require ([IO.File]::ReadAllText($Fixture) -ceq $Expected) 'The integrated editor saves the real IME result exactly.'
        [void][Q]::SendMessageW($Main,0x111,[IntPtr]69,[IntPtr]::Zero)
        Require ((Text $Source) -ceq $Expected) 'Source view preserves the real IME result.'
    }
    $Passed = $true
} finally {
    if ($Process -and -not $Process.HasExited) {
        try { if ($Status -ne [IntPtr]::Zero) { Observe 'Final state'; Snapshot 'final' } } catch { Write-Output "[QckPad:IME] Final capture unavailable: $_" }
        [void][Q]::PostMessageW($Main,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
        if (-not $Process.WaitForExit(5000)) { $Process.Kill($true) }
    }
    [ordered]@{ Language=$Language; Integrated=[bool]$Integrated; Commit=(git rev-parse HEAD); Passed=$Passed; Windows=(Get-CimInstance Win32_OperatingSystem).Version; Method='Real Microsoft IME and virtual-key input on an ephemeral GitHub runner'; Observations=$Observations.ToArray() } |
        ConvertTo-Json -Depth 6 | Set-Content (Join-Path $ReportPath 'result.json') -Encoding utf8
    Stop-Transcript | Out-Null
}
