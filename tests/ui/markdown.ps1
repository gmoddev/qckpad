# Message-driven Markdown integration checks. No real input or activation.
param([string]$Exe = (Join-Path $PSScriptRoot '../../target/release/QckPad.exe'))
. "$PSScriptRoot/lib.ps1"
$ErrorActionPreference = 'Stop'
$script:failed = $false
$Directory = Join-Path $env:TEMP ('QckPad-Markdown-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $Directory | Out-Null
$File = Join-Path $Directory 'source.md'
$Original = @'
# Heading 日本語 😀

A **bold** word and `code`.

## Project notes

Write the outline, keep related notes together, and review the final draft.

- [x] Create an outline
- [ ] Review the changes
- [ ] Share the finished notes

Use *emphasis* or add a [reference](https://example.com).

```rust
fn main() {
    println!("Hello, notes!");
}
```

> Keep the original wording when reviewing a draft.
'@
$Original = ($Original -replace '\r?\n', "`r`n") + "`r`n"
[IO.File]::WriteAllText($File, $Original, [Text.UTF8Encoding]::new($false))
$Process = Start-Process $Exe -ArgumentList "`"$File`"" -WindowStyle Hidden -PassThru
function Command($Id) { [void][Q]::SendMessageW($Main, 0x111, [IntPtr]$Id, [IntPtr]::Zero) }
function Select-Range($Start, $End) { [void][Q]::SendMessageW($Editor, 0xB1, [IntPtr]$Start, [IntPtr]$End) }
function Modified { [int][Q]::SendMessageW($Editor, 0xB8, [IntPtr]::Zero, [IntPtr]::Zero) }
function Clear-Modified { [void][Q]::SendMessageW($Editor, 0xB9, [IntPtr]::Zero, [IntPtr]::Zero) }
function Count-HeadingPixels($Image) {
    $StartPosition = [long][Q]::SendMessageW($Editor, 0xD6, [IntPtr]10, [IntPtr]::Zero)
    $EndPosition = [long][Q]::SendMessageW($Editor, 0xD6, [IntPtr]13, [IntPtr]::Zero)
    $Left = [int]($StartPosition -band 0xFFFF)
    $Top = [int](($StartPosition -shr 16) -band 0xFFFF)
    $Right = [int]($EndPosition -band 0xFFFF)
    $Bitmap = [Drawing.Bitmap]::FromFile($Image)
    $Colored = 0
    try {
        foreach ($Y in $Top..([Math]::Min($Top + 22, $Bitmap.Height - 1))) {
            foreach ($X in $Left..([Math]::Min($Right - 1, $Bitmap.Width - 1))) {
                $Pixel = $Bitmap.GetPixel($X,$Y)
                if ($Pixel.G -gt $Pixel.R + 20 -and $Pixel.G -gt $Pixel.B + 20) { $Colored++ }
            }
        }
    } finally { $Bitmap.Dispose() }
    $Colored
}
try {
    [void]$Process.WaitForInputIdle(15000)
    $Main = Wait-Top $Process.Id 'QckPad' ([NullString]::Value)
    if ($Main -eq [IntPtr]::Zero) { throw 'Editor window was not created' }
    $Editor = [IntPtr]::Zero
    foreach ($Attempt in 1..100) {
        $Editor = [Q]::VisibleEdit($Main)
        if ($Editor -ne [IntPtr]::Zero -and (Text $Editor) -eq $Original) { break }
        Start-Sleep -Milliseconds 50
    }
    if ($Editor -eq [IntPtr]::Zero) { throw 'Native editor was not created' }
    Select-Range 2 9
    Start-Sleep -Milliseconds 800
    Check 'source remains exact after background parsing' (Text $Editor) $Original
    Check 'parsing preserves selection' (Sel $Editor) '2-9'
    Check 'parsing does not mark the file modified' (Modified) 0

    Command 63 # Bold
    Check 'bold inserts literal Markdown' (Text $Editor).StartsWith('# **Heading**') $true
    Command 16 # Undo
    Check 'one undo restores the source' (Text $Editor) $Original
    Check 'undo returns to the saved state' (Modified) 0
    Command 28 # Redo
    Check 'redo restores Markdown markup' (Text $Editor).StartsWith('# **Heading**') $true
    Command 16

    Command 62 # Plain text
    Select-Range 2 9
    Command 63
    Check 'Markdown commands are inactive in plain text mode' (Text $Editor) $Original
    Command 61 # Markdown
    Command 64 # Italic
    Check 'explicit Markdown mode enables source commands' (Text $Editor).StartsWith('# *Heading*') $true
    Command 16

    # Switching tabs while parsing cannot apply another document's offsets.
    Command 1
    $Other = [Q]::VisibleEdit($Main)
    Type-Text $Other '# Other document'
    Command 13 # previous tab
    $Editor = [Q]::VisibleEdit($Main)
    Start-Sleep -Milliseconds 800
    Check 'tab switch preserves the original document' (Text $Editor) $Original
    Check 'tab switch preserves saved state' (Modified) 0
    Command 59 # colors off
    Command 59 # colors on
    Start-Sleep -Milliseconds 500
    Check 'color toggles never add an undo step' ([int][Q]::SendMessageW($Editor, 0xC6, [IntPtr]::Zero, [IntPtr]::Zero)) 0
    Command 16
    Check 'color toggles preserve the application undo history' (Text $Editor) $Original
    Command 4 # Save
    Check 'saving preserves UTF-8 and CRLF bytes' ([Convert]::ToBase64String([IO.File]::ReadAllBytes($File))) ([Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($Original)))

    # A real native paint, with a cursor-free screenshot retained as evidence.
    Select-Range $Original.Length $Original.Length
    Show-Ghost $Main 980 650
    Start-Sleep -Milliseconds 400
    $ReportDirectory = Join-Path $PSScriptRoot '../../reports'
    New-Item -ItemType Directory -Force $ReportDirectory | Out-Null
    Snap $Main (Join-Path $ReportDirectory 'markdown-source.png')
    $EditorImage = Join-Path $ReportDirectory 'markdown-editor.png'
    Snap $Editor $EditorImage
    Check 'native CJK glyphs receive heading colors' ((Count-HeadingPixels $EditorImage) -gt 10) $true
    [void][Q]::SendMessageW($Editor, 0x102, [IntPtr]120, [IntPtr]1)
    $TypingImage = Join-Path $ReportDirectory 'markdown-typing.png'
    Snap $Editor $TypingImage
    Check 'typing preserves colors before the changed line' ((Count-HeadingPixels $TypingImage) -gt 10) $true
    Command 16
    Check 'undo after a colored paint preserves source' (Text $Editor) $Original
    Command 54 # existing Markdown preview
    Start-Sleep -Milliseconds 500
    Check 'preview leaves source unchanged' (Text $Editor) $Original
    Snap $Main (Join-Path $ReportDirectory 'markdown-preview.png')
    Command 54
    Command 10 # close saved original
    $Editor = [Q]::VisibleEdit($Main)
    Clear-Modified
} finally {
    if ($Editor -and $Editor -ne [IntPtr]::Zero) { Clear-Modified }
    if (-not $Process.HasExited) {
        [void][Q]::PostMessageW($Main, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $Process.WaitForExit(5000)) { Stop-Process -Id $Process.Id -Force }
    }
    Remove-Item -LiteralPath $Directory -Recurse -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $TestKey -Recurse -ErrorAction SilentlyContinue
}
if ($script:failed) { exit 1 }
