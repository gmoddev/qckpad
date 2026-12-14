# QckPad

A compact native Windows text editor with tabs, Markdown source colors and a rendered preview. Written in Rust and based on [RENotepad](https://github.com/nikkoxgonzales/RENotepad) by Nikko Gonzales.

## Editing

- Edit literal Markdown with colors for headings, emphasis, code, links, quotes, lists, tasks and tables.
- Use **Ctrl+B**, **Ctrl+I** and **Ctrl+K** to insert bold, italic and link markup as undoable edits. Inline code is available under **Edit > Markdown**.
- Choose **View > Source language > Automatic, Markdown or Plain text** for each tab. Automatic uses Markdown for unsaved tabs and `.md` / `.markdown` files.
- Use **Live preview** or **Ctrl+Shift+L** to edit formatted Markdown directly. Its colors come from the source editor; the active block reveals its Markdown markers. **Source** returns to literal text with the same undo history.
- Open the separate read-only Reading view with **Ctrl+Shift+M**.
- Keep native text selection, per-tab undo/redo, search, replace, go-to, zoom, encoding controls and printing.
- Recover open tabs and unsaved text after closing or terminating QckPad. **Settings > Restore tabs on startup** controls this behavior. Closing a tab explicitly still asks about unsaved changes.

The interface stays compact with native tabs, menus, dark/light themes, an optional folder pane and a status bar. JSON files open without automatic formatting by default.

## Install

Download the installer or portable ZIP from [Releases](https://github.com/gmoddev/qckpad/releases/latest).

Setup offers **Just for me** at `%LOCALAPPDATA%\qck\QckPad` or **All users** at `%ProgramFiles%\qck\QckPad`. It copies and verifies the executable, adds a Start menu shortcut and an installed-app entry, and registers text and Markdown files under Open with. All-users installation needs administrator approval; opening QckPad afterward uses the initiating user's account.

On the final page, **Use QckPad instead of Notepad** opens QckPad's Windows Default apps settings. Choose the file types there. Windows requires this confirmation; Setup does not silently change protected defaults or remove Microsoft Notepad. Uninstalling QckPad preserves settings and recovered work.

For the portable build, extract the ZIP and run `QckPad.exe`. It does not register file types. See [installer notes](docs/Installer.md) for validation and scope details.

## Performance approach

One worker parses Markdown after a short editing pause. Only the latest pending snapshot is retained; outdated results are discarded by document and revision. Painting uses cached visible spans, with a time and native-call budget. No browser engine or additional parser dependency was added.

Markdown colors tint glyphs Windows already rendered. This preserves native font fallback and CJK geometry. Selected text, bidirectional lines and color emoji retain native colors. High contrast and IME composition use native paint.

Coloring pauses above 8 million UTF-16 units or when parser complexity exceeds its event limit. Very long lines can remain plain. These limits affect derived colors, not the editable source. Full Windows 11 Notepad parity and comprehensive accessibility validation remain future work.

Long, unwrapped lines use a conditional native RichEdit backend. Ordinary documents keep EDIT. Source coordinates and CRLF text are mapped explicitly; LF-only and mixed-ending files keep the original editor so their line endings are preserved. No extra editor DLL is distributed: RichEdit is part of Windows.

Replacement editors receive their text once. RichEdit source-coordinate queries reuse a generation-tagged paragraph index. Text and undo capture remain immediate; status, bracket and scrollbar updates are coalesced and flushed before editor paint. Markdown reuses bounded visible geometry, with invalidation for edits, scrolling, resizing, font, zoom, theme, DPI and composition changes. These changes add no application dependencies. See the [0.3 performance comparison](docs/Performance-0.3.md) for measured gains and limits.

## Recovery

Checkpoints live in `%LOCALAPPDATA%\qck\QckPad\Sessions`. Text is stored locally, without encryption, in per-window journals. Changed text blobs are written before an atomic manifest update, and a previous checkpoint is retained. A successful window close waits for the final checkpoint; background checkpoints run every two seconds when state changes. A forced termination can lose changes since the last committed checkpoint.

Recovery restores tab order, the active tab, text, saved/modified state, selections, language mode, zoom and vertical scroll position. It opens recovered documents in source view with fresh undo history. It does not automatically save original files. If a saved original changed elsewhere, unsaved work is recovered as a separate copy. Clean tabs read the latest available disk contents.

Journals support up to 128 tabs, 16 Mi UTF-16 units per tab and 32 Mi units per window. If a checkpoint cannot be saved, QckPad keeps the window open and reports the error in its status bar. Save the files or turn off recovery before closing an oversized session.

Read [implementation notes](docs/MarkdownEditing.md) for contracts and known limits. The [Windows checks](https://github.com/gmoddev/qckpad/actions/workflows/editor.yml) build pinned QckPad 0.2 and the candidate and retain binaries, screenshots and timing reports as artifacts. Timing reports distinguish message/API measurements from physical input-to-display latency.

## Live preview

The native RichEdit live editor preserves canonical Markdown, Unicode and original
line endings separately from presentation. Formatting creates no undo steps or
modified state. Copy and paste use literal source. Live edits use the same save,
search, Markdown commands and crash recovery as Source view.

Headings, emphasis, code, links, quotes and lists receive native formatting.
Images, HTML and complex tables stay editable Markdown; Reading view provides
the fuller rendered layout. Live is bounded to 1 Mi UTF-16 units. Larger files
and pastes return to Source without truncation.

Real Japanese, Simplified Chinese and Korean IMEs passed the prototype gate
before integration. CI checks both workbench and main editor on disposable VMs.
See [implementation and acceptance](docs/NativePrototype.md) and
[measured performance](docs/LivePreviewValidation.md).

## Build

Use the Rust MSVC toolchain and Windows SDK:

```powershell
cargo test --locked -j 2 -- --test-threads=1
cargo clippy --release --locked --all-targets -j 2 -- -D warnings
cargo build --release --locked -j 2
```

The executable is `target/release/QckPad.exe`. AMD64 builds link the Visual C++ runtime statically. Packaging checks direct DLL imports so a separate VC++ runtime DLL is not required. Windows 10/11 system components remain required. UI regression checks use targeted native messages and hidden windows:

```powershell
pwsh tests/ui/editing.ps1 -Exe ./target/release/QckPad.exe
pwsh tests/ui/markdown.ps1 -Exe ./target/release/QckPad.exe
pwsh tests/ui/recovery.ps1 -Exe ./target/release/QckPad.exe
pwsh tests/ui/long-lines.ps1 -Exe ./target/release/QckPad.exe
```

Tests isolate registry settings. Run performance comparisons on a spare Windows runner. Startup update checks default to off. Manual checks use this repository's releases.

## Attribution

Forked from RENotepad 0.12.1 at `85cf2880c51974163cd2369739a2d99a320910d0`. Native editing, preview, file handling, UI and existing tests originate upstream. The [MIT license](LICENSE) and [notices](NOTICE.md) are retained. The [archived upstream README](docs/UpstreamREADME.md) describes the original application.
