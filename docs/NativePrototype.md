# Native editable Markdown preview

Live preview is now part of normal builds. The separate workbench remains behind
`live-preview-prototype` for repeatable native boundary tests. The
[original design](EditablePreviewDesign.md) records the earlier proposal.

## Editing model

The native RichEdit session owns its HWND, TOM interfaces and STA lifetime.
Canonical UTF-16 source retains exact CRLF, LF and CR spelling; SourceViewIndex
maps it to native CR paragraphs with explicit CRLF affinity and surrogate
boundaries. No generated RTF is loaded into the editor.

Source and Live share one undo history. Formatting suspends native undo and
restores the modified flag. Undo validates native results before changing history.
IME captures provisional source, defers formatting and source commands, and
commits the net change when composition ends. Cancellation preserves redo.
Korean IMEs can commit separate syllables in separate transactions.

The existing latest-snapshot worker parses immutable presentation. Document and
native revision checks reject outdated results. Parsing stays outside paint/input
callbacks. The active block reveals its markers; pointer dragging defers hide
changes. High contrast uses system colors and visible markers. Source, Live and
Reading use the same role palette.

Native input updates canonical source immediately. The hidden Source HWND is
mirrored only for source commands or view changes, avoiding a second native
layout on every key. Clipboard and markup use the existing literal source
controller. Saving and recovery use canonical text. Recovery reopens Source with
fresh history, as before.

## Scope and limits

Headings, nested emphasis, strikeout, inline/fenced code, links, quotes, lists and
tasks receive formatting. Inactive common delimiters are hidden without deleting
them. Reference links and ambiguous constructs can remain literal. Images, HTML
and complex tables stay editable Markdown rather than embedded objects. The
separate read-only Reading view remains available.

Live accepts up to 1,048,576 UTF-16 units with bounded events and styles.
Over-complex presentation pauses formatting. Oversized source pastes return to
Source before reloading native content, preserving the complete paste. Reserved
capacity permits a final native IME/codepoint transaction before returning to
Source. Verification failures stop native edits and report quietly in status.

The backend still reads/copies text and rebuilds indexes after edits. It is
bounded, not a rope or incremental layout engine. Complete Notepad parity,
comprehensive accessibility and physical multi-monitor DPI acceptance are not
established by these tests.

## Acceptance

The prototype passed real IME acceptance before integration in
[run 49207078848](https://github.com/gmoddev/qckpad/actions/runs/49207078848)
at `d4754295c59247e0135cd6bacd87573f72dda5a8`. Each language used real
Microsoft typing components on a fresh hosted Windows VM. No fabricated Unicode
result text substituted for virtual-key input.

- Japanese: NIHON preedit, Space conversion, candidate selection and Enter commit
  to 日本 without an extra newline.
- Simplified Chinese: NIHAO preedit, candidate selection and commit to 你好.
- Korean: native-mode verification, GKSRMF composition to 한글, cursor commit and
  Backspace cancellation of a subsequent syllable.
- All three: exact surrounding Markdown, mixed endings and emoji; native/source
  agreement, formatting deferral, undo, cancellation and redo.

The final Real IME acceptance workflow checks both workbench and main editor.
Integrated cases change theme during composition, save and return to Source.
Artifacts retain screenshots, observations, Windows version and commit. Missing
input services fail the gate. Setup/input scripts refuse to run on the user's
PC or shared worker. Local checks never install languages, activate windows,
send real keys or alter the clipboard.

Eight explicit native gates cover source/newline/Unicode matrices, cursor/point
mapping, hidden boundaries, native edits, undo, synthetic composition and
cancellation, rejected edits, and actual TOM colors/fonts with shared history.
Main UI tests cover editing, save, markup, cross-view undo, theme/zoom, tabs and
forced-termination recovery. Disposable-VM clipboard tests cover literal copy,
partial selections, cut/undo, Unicode paste and oversized fallback. Existing
source/Reading suites remain enabled. See [performance results](LivePreviewValidation.md).

## Reproduce

```powershell
cargo test --locked -j 2 -- --test-threads=1
cargo clippy --release --locked --all-targets --all-features -j 2 -- -D warnings
cargo build --release --locked -j 2
python tests/checks/Isolated.py --cwd . --log reports/native-gates.log --timeout 180 -- cargo test --locked -j 2 LiveRichEdit::Tests -- --ignored --nocapture --test-threads=1
python tests/checks/Isolated.py --cwd . --log reports/live-ui.log --timeout 180 -- pwsh -NoProfile -File tests/ui/live-preview.ps1
```

For the diagnostic workbench, build with `--features live-preview-prototype`
and run `QckPad.exe --live-preview-prototype`. It edits only its example.
Normal builds omit the entry point and test snapshot messages.

## Research references

These inform the method; they do not validate QckPad's results.

- Microsoft, [ITfKeystrokeMgr::KeyDown](https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itfkeystrokemgr-keydown): TSF key handling.
- Microsoft, [關於豐富編輯控制項](https://learn.microsoft.com/zh-tw/windows/win32/Controls/about-rich-edit-controls): RichEdit and TSF.
- MESCIUS, [Japanese IME conversion regression](https://support.mescius.jp/hc/ja/articles/12713437825167): sequential conversion requires real-service testing.
- Microsoft, [Microsoft 简体中文输入法](https://support.microsoft.com/zh-cn/windows/hardware/input-devices/microsoft-simplified-chinese-ime): Pinyin candidate/commit keys.
- Microsoft, [가상 키 코드](https://learn.microsoft.com/ko-kr/windows/win32/inputdev/virtual-key-codes): Korean/native input keys.
- [Stipple IME acceptance](https://github.com/KarpelesLab/stipple/blob/master/.github/scripts/ime-windows.ps1): engineering reference for disposable testing; this harness was written independently.
