param([string]$Exe='./target/release/QckPad.exe')
$ErrorActionPreference='Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Clipboard acceptance requires a disposable GitHub-hosted runner. No clipboard changes were made.' }
. "$PSScriptRoot/lib.ps1"
$script:failed=$false
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class LiveClipboard {
    [DllImport("user32.dll")] static extern bool OpenClipboard(IntPtr Owner);
    [DllImport("user32.dll")] static extern bool CloseClipboard();
    [DllImport("user32.dll")] static extern bool EmptyClipboard();
    [DllImport("user32.dll")] static extern IntPtr GetClipboardData(uint Format);
    [DllImport("user32.dll")] static extern IntPtr SetClipboardData(uint Format,IntPtr Memory);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalAlloc(uint Flags,UIntPtr Bytes);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalLock(IntPtr Memory);
    [DllImport("kernel32.dll")] static extern bool GlobalUnlock(IntPtr Memory);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalFree(IntPtr Memory);
    public static IntPtr Owner;
    static void Open() { for(int Index=0;Index<30;Index++) { if(OpenClipboard(Owner))return; System.Threading.Thread.Sleep(20); } throw new Exception("Clipboard stayed busy."); }
    public static string Read() { Open(); try { var Memory=GetClipboardData(13); if(Memory==IntPtr.Zero)throw new Exception("No Unicode clipboard data."); var Pointer=GlobalLock(Memory); if(Pointer==IntPtr.Zero)throw new Exception("Could not lock clipboard data."); try{return Marshal.PtrToStringUni(Pointer);} finally {GlobalUnlock(Memory);} } finally {CloseClipboard();} }
    public static void Write(string Text) {
        var Bytes=Encoding.Unicode.GetBytes(Text+"\0"); var Memory=GlobalAlloc(2,(UIntPtr)Bytes.Length);
        if(Memory==IntPtr.Zero)throw new Exception("Clipboard allocation failed.");
        try { var Pointer=GlobalLock(Memory); if(Pointer==IntPtr.Zero)throw new Exception("Clipboard lock failed."); Marshal.Copy(Bytes,0,Pointer,Bytes.Length); GlobalUnlock(Memory);
            Open(); try { if(!EmptyClipboard() || SetClipboardData(13,Memory)==IntPtr.Zero)throw new Exception("Clipboard write failed."); Memory=IntPtr.Zero; } finally {CloseClipboard();}
        } finally { if(Memory!=IntPtr.Zero)GlobalFree(Memory); }
    }
}
'@
$Directory=Join-Path $env:TEMP ('QckPad-LiveClipboard-'+[Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $Directory | Out-Null
$env:QCKPAD_SESSION_DIR=Join-Path $Directory 'Sessions'
$File=Join-Path $Directory 'clipboard.md'
$Original="# Heading`r`n`r`nA **bold** word. 日本語 😀`r`n"
[IO.File]::WriteAllText($File,$Original,[Text.UTF8Encoding]::new($false))
$Process=Start-Process (Resolve-Path $Exe) -ArgumentList "`"$File`"" -WindowStyle Hidden -PassThru
function Command([int]$Id) { [void][Q]::SendMessageW($Main,0x111,[IntPtr]$Id,[IntPtr]::Zero) }
function Normalize([string]$Text) { $Text.Replace("`r`n","`r").Replace("`n","`r") }
try {
    $Main=Wait-Top $Process.Id 'QckPad' $null
    [LiveClipboard]::Owner=$Main
    $Deadline=[DateTime]::UtcNow.AddSeconds(8)
    do { $Source=[Q]::VisibleEdit($Main); if ($Source -ne [IntPtr]::Zero -and (Text $Source) -ceq $Original) { break }; Start-Sleep -Milliseconds 20 } while ([DateTime]::UtcNow -lt $Deadline)
    Command 68; $Live=[Q]::GetDlgItem($Main,101)
    if ($Live -eq [IntPtr]::Zero) { throw 'Live editor did not open.' }
    Start-Sleep -Milliseconds 300
    [void][Q]::SendMessageW($Live,0xB1,[IntPtr]0,[IntPtr]2147483647)
    [void][Q]::SendMessageW($Live,0x301,[IntPtr]::Zero,[IntPtr]::Zero)
    Check 'Copy includes canonical Markdown markers and exact Unicode' ([LiveClipboard]::Read()) $Original
    $At=(Normalize $Original.Substring(0,$Original.IndexOf('bold'))).Length
    [void][Q]::SendMessageW($Live,0xB1,[IntPtr]$At,[IntPtr]($At+4))
    [void][Q]::SendMessageW($Live,0x301,[IntPtr]::Zero,[IntPtr]::Zero)
    Check 'Partial copy does not invent delimiters' ([LiveClipboard]::Read()) 'bold'
    [void][Q]::SendMessageW($Live,0x300,[IntPtr]::Zero,[IntPtr]::Zero)
    Check 'Cut removes only the selected source range' ((Normalize (Text $Live)) -ceq (Normalize $Original.Replace('bold',''))) $true
    Command 16
    Check 'Cut is one undoable source edit' ((Normalize (Text $Live)) -ceq (Normalize $Original)) $true
    $Paste="Pasted 日本語 😀`r`nline`r`n"
    [LiveClipboard]::Write($Paste)
    [void][Q]::SendMessageW($Live,0xB1,[IntPtr]0,[IntPtr]0)
    [void][Q]::SendMessageW($Live,0x302,[IntPtr]::Zero,[IntPtr]::Zero)
    Command 4
    Check 'Paste is literal Unicode source with no RTF conversion' ([IO.File]::ReadAllText($File) -ceq ($Paste+$Original)) $true
    $Large=('z'*(1024*1024+100))
    [LiveClipboard]::Write($Large)
    [void][Q]::SendMessageW($Live,0xB1,[IntPtr]0,[IntPtr]0)
    [void][Q]::SendMessageW($Live,0x302,[IntPtr]::Zero,[IntPtr]::Zero)
    $Source=[Q]::VisibleEdit($Main)
    Check 'Large paste falls back to Source without truncation' ($Source -ne [IntPtr]::Zero -and (Text $Source) -ceq ($Large+$Paste+$Original)) $true
} finally { if (-not $Process.HasExited) { $Process.Kill($true); [void]$Process.WaitForExit(5000) } }
if ($script:failed) { exit 1 }
