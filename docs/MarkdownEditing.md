# Markdown editing implementation

QckPad extends the pinned RENotepad 0.12.1 Win32 application. Ordinary source documents keep EDIT; eligible long unwrapped lines use a plain-text RichEdit adapter. Rendered preview keeps its existing RichEdit control. The earlier native-control experiments did not justify replacing every editor: local edit speed must be weighed against loading, memory and source preservation. There is no claim that this fork is faster than Microsoft Notepad.

## Data flow

1. Native edits update upstream's undo history and UTF-16 shadow text. A document revision changes. Cached colors before the changed line remain provisional; the changed line and following text wait for a fresh parse. A bounded lookback computes that prefix without copying or rebasing the span list per key. Reference-definition changes can affect earlier semantic colors; the next complete parse resolves those too.
2. A 120 ms idle timer snapshots the active Markdown document. Plain-text typing does not allocate an empty color cache per key.
3. One worker parses with the existing pulldown-cmark dependency. One pending job and one result bound queue growth. New jobs cancel obsolete work between parser events; document/revision checks reject stale results.
4. Nested Markdown byte ranges are resolved into sorted, disjoint spans and mapped to UTF-16 in a sweep over disjoint source slices. A dense byte-to-character map is not allocated.
5. The UI publishes immutable cached spans and invalidates the native editor. The worker never owns a window, GDI handle or COM object.
6. Paint uses native character positions and recolors Windows' already-rendered glyph pixels. A reusable row-sized DIB preserves native shaping, fallback fonts and antialias coverage. No parser runs during paint.

Formatting commands operate on literal text. Each is one undo step and restores a meaningful selection. Switching source language, parsing, preview and colors must not mark a file modified or add formatting-only undo steps.

## Limits and preservation

- Markdown source coloring accepts up to 8 Mi UTF-16 units and 500,000 parser events. Exceeding either retains editing and reports paused colors in the status bar.
- Painting stops after a 6 ms budget check or 128 native position calls. A native call or a single rectangle can exceed that check interval; this is not a hard real-time guarantee. Reduced colors are preferable to a blocked editor.
- Selected text, RTL/bidirectional lines and surrogate-based color emoji keep native colors. This version improves CJK, Greek, Cyrillic and combining-mark coloring but does not claim complete script-run coloring.
- Very long and expensive wrapped lines retain native paint. IME composition and Windows high contrast also retain native paint.
- JSON formatting on open defaults off. Unsupported NUL-containing text, incomplete UTF-16 and malformed forced UTF-8 are refused before they can be silently rewritten in the native editor.
- Valid supported file handling otherwise remains upstream. General byte-preserving binary editing, power-loss guarantees and all failure cases of the existing save fallback are not claimed.
- Source-language choice belongs to the open tab and is included in recovery checkpoints.

## Validation

The `Editor checks` workflow builds pinned QckPad 0.2 (`51cd598`) and this branch on one Windows runner with two Cargo jobs and reusable dependency/build caches. It runs locked unit tests, strict Clippy, editing/UI regressions, Markdown and recovery integration scripts, parser timings and same-runner application comparisons. Earlier 0.1/0.2 receipts used the pinned upstream baseline and remain historical comparisons.

`tests/ui/markdown.ps1` verifies exact source, selection, saved state, a single formatting undo/redo, language changes, tab isolation, native CJK color pixels, UTF-8/CRLF saves and preview preservation. It captures cursor-free screenshots through native window painting. It uses hidden/ghost windows and targeted messages, never global input injection.

`tests/perf/Markdown.ps1` compares three fresh processes per build/case, alternating build order, for 1 MiB plain text, 1 MiB Markdown, 10 MiB plain text, a 1 MiB single line, long CRLF paragraphs and Unicode Markdown. It records hidden startup-to-input-idle, then uses a fixed 980x650 ghost window without activation. Selection and character messages are timed separately; a synchronous presentation drain is included in `SettledEdit`, so deferred status/layout work is not counted as free. Exact final text is checked. Cross-process `PrintWindow` plus `GdiFlush` is measured separately, and the frame is checked for actual paint and Markdown heading colors. This includes capture brokerage, not just drawing. A raw cross-process `WM_PRINTCLIENT` cannot safely pass the caller's private GDI DC. Private memory is recorded after settling and painting. The filesystem cache is warm. These are not physical typing latency, fully styled readiness or actual display frame measurements. Local comparisons use a private desktop; CI uses its isolated runner desktop. Earlier hidden `PrintWindow` samples returned implausibly short calls and are not valid rendering benchmarks; use the frame-validated results.

The ignored release test `MarkdownSource::Tests::TimingReport` measures complete parses separately, including span normalization and offset conversion. Do not combine its time with an edit-message measurement or report the background parse as free work.

Results are produced in `reports/application-performance.json`, parser output in `reports/parser-performance.txt`, and screenshots in `reports/`. Review those artifacts for the exact candidate revision before stating a comparison. Full screen-reader, IME and RTL interaction still needs manual validation on representative systems.

## Fork identity

App name: QckPad. Settings: `HKCU\Software\qck\QckPad`. AppUserModelID: `qck.QckPad`. Updates: `gmoddev/qckpad`. Installer identity, file associations and uninstall registration are distinct from upstream. Nothing is installed or registered merely by building or testing this branch.

## Recovery and long lines

`SessionRecovery.rs` stores per-window locked journals. Immutable UTF-16 text blobs are updated only for changed document revisions; small manifests reference those blobs. Manifest and blob checksums detect accidental damage and are not authentication. Staged writes are flushed before atomic publication; the previous manifest and its referenced blobs remain available. A restored window claims abandoned journals and consumes them only after its new checkpoint commits. Live windows keep exclusive locks and cannot be claimed by another instance. Unreadable journals remain on disk.

Original-file fingerprints distinguish unsaved drafts from external file changes. Dirty conflicts become recovered copies; clean tabs use newly read disk contents. No recovery routine writes an original document. Background I/O runs on one worker with a bounded pending snapshot. The UI clones only text whose revision is not yet acknowledged. Normal close is asynchronous and completes only after a successful final checkpoint. Windows shutdown uses a bounded final flush. Process-termination coverage does not imply a tested power-loss guarantee.

Recovery currently rebuilds native controls in source view and starts new undo histories. Vertical view position, caret/selection, language and zoom are recorded. Global appearance preferences retain the existing settings behavior. `tests/ui/recovery.ps1` checks process termination, normal close, multi-window isolation, external edits, damaged manifests, explicit tab closure and a read-only journal write failure.

Profiling separated EDIT's own cost from status and undo callbacks. Removing those callbacks did not eliminate long-line cost, and forcing wrapping made the tested case slower. `LongLineEdit.rs` therefore selects Windows RichEdit for unwrapped files containing a line of at least 65,536 UTF-16 units, provided their line endings are canonical CRLF or absent. The adapter exposes canonical UTF-16 source positions, expands RichEdit paragraph breaks for text retrieval and maps selection/geometry queries. It remains plain text. Normal files, LF-only and mixed-ending files keep EDIT. Validated single-line typing and backspace read the changed character range instead of copying the entire native document.

The long-line integration script checks large selections, Unicode/CRLF edits, exact saves, undo/redo, theme changes and wrap transitions. The ignored `LongLineProfile` compares native EDIT, callbacks disabled, wrapping, automatic horizontal scrolling and RichEdit in the same process. Source text, file encoding and undo correctness take precedence over a timing improvement.

RichEdit can defer change notifications in hidden or redraw-suppressed controls. After a mutating message, a revision check captures the change if a synchronous notification did not already do so. Ordinary typing and backspace retain their validated range hints; other edits use the complete text comparison. Suppressed undo/load operations keep their existing explicit capture routes. The timing profile verifies that each measured edit reaches the document model.

The adapter uses precise `EM_GETTEXTLENGTHEX` lengths with and without `GTL_USECRLF` to distinguish source paragraph breaks from RichEdit's internal display lines. Display-line counts are not source newline counts. Logical file-line queries and source offsets count native paragraph characters, while geometry queries retain native display-line behavior. Loading checks exact text retrieval and falls back to EDIT if the adapter changes source units. Controls and Unicode paragraph separators that require additional normalization are ineligible. See Microsoft's [EM_GETTEXTLENGTHEX reference](https://learn.microsoft.com/en-us/windows/win32/controls/em-gettextlengthex) and [EM_SETTARGETDEVICE reference](https://learn.microsoft.com/en-us/windows/win32/controls/em-settargetdevice).

In 0.3 the paragraph positions are cached per control generation. Source/native and logical-line queries use binary searches over this compact index. Known mutation messages invalidate before and after the native call, and change notifications invalidate before capture. This prevents same-length edits or queries made during reentrant callbacks from preserving a stale index. No cached state borrow survives a native message. The source shadow remains contiguous; this is not a new text-buffer engine.

`WM_APP + 9` drains coalesced presentation requests. Text, revision, history and recovery-dirty updates stay synchronous. A guarded flush runs status, title, bracket and scrollbar work once for pending requests; source paint also flushes first. Nested layout notifications may queue a later pass. Native caret behavior is retained.

`VisibleGeometry.rs` caches at most 1,024 character positions and 256 line positions. Keys include control/document identity, revision, layout epoch, viewport, font, zoom, DPI and scroll state. Selection and colors remain live, and no source text or rendered pixels are stored in this cache. Paint temporarily owns the cache so reentrant callbacks cannot borrow it. Changed identity/epoch prevents publication of outdated geometry. Pixel tests compare warm-cache renders with fresh geometry through both editor backends, including resize, selection, scrolling, wrap, zoom, theme, font and DPI changes.

For a NULL target device, the adapter uses the established `EM_SETTARGETDEVICE(NULL, 1)` no-wrap convention. The zero-width case wraps to the control in practice; the general WYSIWYG documentation alone is insufficient to infer this behavior. The difference is also recorded in the [WinForms RichEdit investigation](https://github.com/dotnet/winforms/issues/14830), the [Microsoft Q&A reproduction](https://learn.microsoft.com/en-us/answers/questions/5959045/bug-report-richedit-does-not-update-its-line-infor) and the [Wine implementation](https://doxygen.reactos.org/dd/d60/editor_8h.html). Those reports are engineering references; this branch's own source-preservation and timing tests validate the chosen behavior on its Windows runner.
