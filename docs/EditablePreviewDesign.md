# Editable Markdown preview

Design and research, December 13, 2026. Based on QckPad release source
`8080932b434c090f266e0b769d96396b6b14cc54`. This document proposes behavior and
implementation gates. It does not claim an implemented or benchmarked live editor.
The [interactive mockup](design/LivePreview.html) illustrates the interaction;
its small browser renderer is not the proposed application implementation.

## Recommendation

Add **Live preview** as a source-backed editing view. It uses the editor's colors,
font setting, zoom and native selection. Most Markdown markers disappear outside
the active block. Clicking formatted text places a real text caret; editing that
block exposes its source syntax. Other blocks stay formatted. Changes immediately
belong to the same document, undo history and recovery journal as Source view.

Keep **Reading view** for the existing complete GitHub-style rendering, including
complex tables, images and HTML. Give it the same base palette and typography.
Rich live editing should grow toward that coverage without pretending that every
construct is already editable as a rendered object.

Start with a Windows RichEdit feasibility spike, not a new rendering framework.
If native hidden ranges cannot meet source, selection and IME invariants, do not
ship that path. Re-evaluate block-local editing before considering a web engine.

## What the current code does

| Boundary | Current implementation | Consequence |
| --- | --- | --- |
| Source colors | `theme::syntax_colors()` | Dark background is `#272727`, text `#E6E6E6`; light uses Windows colors. |
| Preview colors | Private `preview::colors()` | Independent dark background `#0D1117`, text `#F0F6FC`, plus its own links and surfaces. |
| Typography | Source uses configured font; preview RTF uses Segoe UI and Consolas with fixed base sizes | Changing modes changes the document's appearance. |
| Preview editing | `preview::create()` sets `ES_READONLY`; `load_rtf()` replaces its entire RTF story | Removing read-only is insufficient to preserve Markdown edits. |
| Markdown conversion | `markdown::to_rtf()` consumes semantic parser events and builds synthetic table boxes/spacer paragraphs | Rendered positions are not Markdown positions. Quote/code boxes are not source tables. |
| Source parser | `MarkdownSource` returns revision-tagged UTF-16 color spans | Reusable worker boundary, but color spans alone do not describe hidden delimiters or structural edits. |
| Source state | `Doc.shadow`, `undo::History`, source selections and recovery | These remain the authoritative document contracts. |
| RichEdit source adapter | `LongLineEdit` supports canonical CRLF coordinates and avoids incompatible EOL inputs | It cannot be reused unchanged for arbitrary LF or mixed-ending live documents. |

The present RTF conversion also substitutes entities and other rendered text and
creates layout-only content. A conversion from edited RTF back into Markdown
would have to invent lost punctuation, spacing and source structure. That is a
different document model from QckPad's exact source preservation.

## The interface

Use the existing compact top-right view control with a small dropdown:

| View | Text input | Presentation |
| --- | --- | --- |
| Source | Editable | Exact Markdown with current source colors. |
| Live preview | Editable | Formatted inactive content; syntax visible in the block being edited. |
| Reading | Read-only | Full document rendering, with the shared editor palette. |

The primary control switches Source and Live preview. Reading remains reachable
in its dropdown and the View menu. Keep `Ctrl+Shift+M` for Source/Live preview;
do not allocate another shortcut without checking existing commands. Persist the
chosen view per tab in recovery metadata, with old sessions defaulting to Source.

No second large header, permanent formatting ribbon or extra source pane is
required. Existing Ctrl+B, Ctrl+I and Ctrl+K work in Live preview and modify
Markdown. The status bar retains source line/column and adds a short view label.
Switching views preserves the source selection, preferred caret edge and a scroll
anchor consisting of source offset plus viewport-relative Y.

Use one Markdown-mode predicate for view eligibility, including unsaved Markdown
tabs. Explicit Plain text mode stays plain. Reconcile the existing Reading-view
extensions `.mdown` and `.mkd` with Source-mode detection in a tested compatibility
change rather than letting the two controls disagree.

### Editing behavior

- Clicking ordinary text, a heading or formatted inline text places the caret at
  the corresponding source position. The active logical block reveals markers.
  A paragraph or list item is a block; an entire enclosing list need not expand.
- Heading size and paragraph metrics stay stable when markers are revealed.
  Reveal markers without temporarily turning a heading into body text.
- Arrow, word and Home/End navigation operate predictably at hidden boundaries.
  Selection crossing blocks reveals syntax for every intersected block. Dragging
  selection must not repeatedly reflow the document under the pointer.
- Backspace/Delete at a hidden boundary first reveal the affected delimiters and
  apply the ordinary source edit. Never silently delete an enclosing formatted
  region as if it were a single character.
- Ctrl+click follows links. A plain click edits them. Search and replace operate
  on Markdown; a match in a hidden URL or marker reveals that range.
- Enter continues a simple list; Enter on an empty item exits it. Backspace on an
  empty list item removes its marker. These are explicit grouped source commands.
  Plain paragraph input and paste remain literal source edits.
- Copy copies the canonical source range, including hidden markers inside that
  range. A partial selection does not invent surrounding delimiters. Add a
  separate Copy rendered text command for presentation-only copying. Paste is
  plain text by default; HTML/RTF conversion requires a separate future command.
- IME composition owns the active range until commit/cancel. Do not hide syntax,
  apply new styles to that range or rebuild its text during composition. Keep
  source transactions recoverable; defer presentation updates, not user data.
- Undo/redo crosses view changes. Changing view, color, font or theme creates no
  text undo step and does not mark a clean file as modified.
- A task checkbox changes only its source marker as one undoable edit. Its keyboard
  action and accessible state must match its pointer action.

## One shared appearance model

Introduce `DocumentAppearance` in the app's theme boundary. The source painter,
Live formatter and Reading RTF writer consume the same immutable snapshot.
NativeAppKit remains the shell/style guide; the existing app's user-visible
palette is the compatibility baseline. Do not replace it with another dark theme.

| Role | Dark value inherited from source | Use in all views |
| --- | --- | --- |
| Background | `#272727` | Document surface, with no blue-black preview replacement. |
| Body | `#E6E6E6` | Ordinary text. |
| Heading/table heading | `#7EE787` | Current `KEY` role, plus heading weight/size. |
| Emphasis/strong/strike | `#FFA657` | Current `VARIABLE` role, with actual italic/bold/strike in formatted views. |
| Inline/fenced code | `#A5D6FF` | Current `STRING` role; a subtle derived code background. |
| Link/image label | `#D2A8FF` | Current `ENTITY` role. |
| Quote/HTML | `#9198A1` | Current `COMMENT` role. |
| List/task/rule marker | `#79C0FF` | Current `CONSTANT` role. |

Light mode inherits the corresponding source roles and Windows window colors.
High contrast uses paired system colors and native selection. Color alone must
not communicate heading, emphasis or checkbox state. Nested styles follow the
same parser precedence as source coloring; use one tested role-to-color mapping.
Fenced code's language-specific token colors should use shared semantic roles
where available, with a documented fallback for tokens absent from Source mode.

The body font, point size, DPI scaling, zoom and 16 logical-pixel text inset come
from the same settings. Suggested heading multipliers are 1.4, 1.25 and 1.1 for
H1, H2 and H3, then body size with weight for H4-H6. These are design choices for
review, not measured ergonomic results. Code may keep an explicitly configured
monospace face when the user chooses a proportional body font. Reading should not
silently substitute 12pt Segoe UI for the user's font.

## Implementation options

| Approach | Source preservation | Fit and decision |
| --- | --- | --- |
| Make current RTF writable and serialize it back | No built-in exact mapping; generated layout and normalized syntax are ambiguous | Reject as the default architecture. |
| Source-backed native RichEdit with styled/hidden ranges | Keeps Markdown characters; needs verified source/native EOL mapping and input behavior | Preferred feasibility path. No new runtime engine. |
| Read-only rendering with a source editor over the active block | Preserves local source; needs block hit testing, placeholders, height/scroll management and cross-block selection | Fallback candidate if hidden-range input fails. More than placing a text box over a picture. |
| CodeMirror/ProseMirror in WebView2 | Mature editing facilities, different model/runtime, dependency and startup costs | Reference architectures, not the initial native implementation. Benchmark only if native gates fail. |
| Entirely custom DirectWrite editor | Full control, but QckPad would own shaping, TSF/IME, bidi, accessibility and selection | Disproportionate first implementation. |

### Native live view

Use a separate `LiveRich` backend, not the Reading RTF control with its read-only
flag removed. It contains source characters, with derived range and paragraph
formatting. Hidden markers are retained in the native text story. Native text
extraction must include them; never use `GT_NOHIDDENTEXT` for source capture.
Do not insert native tables, generated list numbers or image-object characters
into this source story merely to improve its appearance.

Microsoft documents hidden text and RichEdit text extraction, but that does not
prove caret, deletion, clipboard or IME behavior for this design. Test the actual
Windows Msftedit implementation. Reject zero-font-size or foreground-equals-
background tricks as substitutes for hidden ranges.

`Doc.shadow` is authoritative. Build a `SourceViewIndex` for source UTF-16 offsets,
native paragraph offsets and selection affinity at collapsed boundaries. Preserve
the original CRLF, LF and mixed line endings in unchanged source ranges. For an
inserted newline, follow the document's existing newline policy; do not infer the
whole source by expanding every native CR to CRLF. Surrogate pairs and grapheme
boundaries need independent tests. The old CRLF-only adapter is not sufficient.

Keep one active native input backend per tab. During a view transition, construct
the replacement from canonical source, verify its complete readback through the
mapping, then switch handles and release the old input control. On failure retain
the original editor and its history. Do not keep two independently editable copies
of a document synchronized through competing EN_CHANGE handlers.

Proposed boundaries, with owned PascalCase identifiers:

| Module/type | Responsibility |
| --- | --- |
| `DocumentAppearance` | Shared palette, typography, DPI, zoom and appearance generation. |
| `MarkdownLayout` | Worker result with block ranges, exact delimiter ranges, styles and unsupported regions. |
| `SourceViewIndex` | Canonical/native range conversion and boundary affinity. |
| `LiveEditSession` | Native input, composition state, active block and checked source transactions. |
| `FormattingScope` | Suppress decoration notifications, retain native selection/modified state and isolate native formatting undo. |
| `ViewAnchor` | Source selection plus scroll anchor shared across view changes. |

Extend the existing parser worker instead of parsing again inside paint. Existing
color spans cover semantic source regions, not exact opening/closing markers.
The layout result must identify markers correctly for escapes, nested emphasis,
backtick runs, link titles, reference links, entities, front matter and fences.
Do not identify them with whole-document replacement regexes. CommonMark parser
event offsets are useful input, not a complete visible-character/source map.

Publish immutable results tagged with document ID, revision and appearance/layout
generation. Ignore stale work. Apply a bounded set of changed styles to the native
control on the UI thread; callbacks can reenter, so hold no mutable cache borrow
across native messages. Formatting creates no canonical edit. Preserve source
history and the saved fingerprint, and verify that decoration notifications cannot
feed back into source capture. TOM's undo facilities are candidates to probe, not
a substitute for QckPad's single source history.

Existing Vec-backed source capture and undo diffs may still copy text. Do not claim
constant-time edits or add a rope before profiling this path. A shared appearance
snapshot and worker result do not solve input costs by themselves.

## Coverage and delivery gates

| Stage | Deliverable | Required exit evidence |
| --- | --- | --- |
| 1 | Shared colors/font for current Reading view | Matching role values, native pixels, light/dark/high-contrast, zoom and DPI. No content changes. |
| 2 | Native LiveRich spike | Hidden-range input, exact source/EOL readback, IME, selection, undo and decoration-only behavior all pass. |
| 3 | Paragraphs, headings, inline emphasis/code, links, quotes and simple lists | Direct editing, cross-block operations, search, recovery and benchmark gates pass. |
| 4 | Tasks, fenced code and complex document structures | Checked source transactions and explicit handling for every rendered object. |

For the first live version, pipe tables, raw HTML, footnotes, front matter and
complex nested blocks remain source-editable in place rather than being silently
rewritten. Images retain editable Markdown/alt text in Live view; full image
rendering remains available in Reading. Their eventual rendered widgets need
explicit source boundaries, keyboard access, caret stops and copy behavior.
Do not advertise complete editable Reading-view parity at stage 3.

### Feasibility tests before product integration

1. Keep source exactly equal after 100 Source/Live/Reading switches. Cover CRLF,
   LF, mixed endings, trailing blank lines, escaped markup, reference links,
   entities, combining marks, surrogate pairs, CJK, emoji and bidi paragraphs.
2. Put the caret on both sides of each hidden delimiter. Exercise mouse hit
   testing, arrows, Ctrl+arrows, Backspace/Delete, Home/End, drag selection,
   multi-block cut/paste and undo. Verify resulting source and caret affinity.
3. Verify full text reads retain hidden characters, clipboard choices are explicit,
   and formatting alone changes neither source revision, undo steps nor dirty state.
4. Test Japanese conversion in the middle of a paragraph, Chinese composition,
   Korean input, dead keys and cancelled composition on actual input methods.
   Synthetic composition messages do not constitute manual IME validation.
5. Verify source-coordinate search in a hidden URL, source undo after a mode
   switch, replacement during worker publication, and crash recovery in Live view.
6. Use native pixel comparisons for shared role colors and styled text. Exclude
   only the actual caret rectangle; wait for bounded settled frames rather than
   assuming a fixed number of paints completes under load.

Benchmark the release baseline before changing code. Use the existing six
performance fixtures plus nested lists, large tables and marker-heavy paragraphs.
Measure readiness, mode switch, settled-edit P95/P99, style application, private
memory and GDI handles separately. Include all queued formatting/presentation work
inside settled-edit timings, and keep physical input latency as a separate measure.

Initial engineering targets, not achieved results: no more than a repeatable 10%
ordinary Source-mode regression; aim for under 16 ms settled-edit P95 on the
agreed ordinary-document fixture and named test machine. Report long-line results
separately. Use relative baseline and distributions, not a universal CPS-style
speed claim. Large or complex documents must remain editable with reduced styling.
Reuse the existing 8 Mi-unit coloring ceiling initially; set stricter live limits
only from measured initialization, input and mapping costs. Keep queues bounded
and defer derived formatting before delaying native input.

## Research across language ecosystems

Research covered English-language editor/API documentation, Chinese instant-
rendering implementations, Japanese IME/editor engineering, and Russian/Yandex
dual-mode editor architecture. Native-language query families included
`即时渲染 源码映射 光标`, `Markdown ライブプレビュー IME カーソル`, and
`Markdown визуальный редактор исходный текст синхронизация`.

| Source and original title | Evidence and translated finding | Applicability |
| --- | --- | --- |
| [Obsidian: Views and editing mode](https://obsidian.md/help/edit-and-read) and [Live Preview update](https://obsidian.md/blog/live-preview-update/) | Official product behavior: live editing reveals nearby syntax while keeping formatted content. | Strong interaction precedent; no evidence about native RichEdit performance. |
| [CodeMirror Decoration Example](https://codemirror.net/examples/decoration/) | Official engineering documentation: decorations change presentation; atomic ranges influence cursor motion; layout-changing decorations require special scheduling. | Guides hidden-marker navigation and layout separation. Does not justify replacing the native engine. Search text was accessible; direct page opening failed during verification. |
| [Vditor](https://github.com/Vanessa219/vditor), [Lute](https://github.com/88250/lute) | Chinese open-source ecosystem distinguishes WYSIWYG, instant rendering and split preview. | Confirms these are distinct product and document-model choices. |
| [Vditor 实现 Markdown 所见即所得](https://88250.github.io/articles/2019/12/26/1577370404903.html) | Maintainer's historical account identifies source mapping and caret restoration as difficult, especially inside inline content. | Useful architectural warning. Its historical parser limitations are not a claim about current pulldown-cmark. |
| [CodeMirrorのIME入力中にMarkdownプレビューがずれる問題を解決した](https://qiita.com/takekenkou/items/64b4109b2e8bcde17fb6) | Japanese developer report: preview composition appended at the end while native editing occurred mid-text; mapping the actual insertion position mattered. | Anecdotal reproduction motivating tests, not a native Windows fix or benchmark. Do not copy its browser-specific event algorithm. |
| [t-shoot/md-live-preview-editor](https://github.com/t-shoot/md-live-preview-editor) | Japanese implementation documents source-based search even inside hidden syntax, which becomes visible for a match. | Useful search/selection contract. README behavior was inspected; its tests were not independently run. |
| [Сергей Махнаткин: MarkdownEditor: следующий шаг в работе с текстом](https://holyjs.ru/archive/2025%20Spring/talks/20007167-markdowneditor-the-next-step-in-working-with-text/) and [gravity-ui/markdown-editor](https://github.com/gravity-ui/markdown-editor) | Russian conference architecture and open-source product combine ProseMirror visual editing with CodeMirror markup editing. The package documents substantial React/editor dependencies. | Demonstrates the scope of a full dual-engine solution. Borrow transaction principles; do not infer that its dependency footprint fits QckPad. The conference abstract, not a complete video transcript, was reviewed. |
| [ITextFont::SetHidden](https://learn.microsoft.com/en-us/windows/win32/api/tom/nf-tom-itextfont-sethidden) | Microsoft documents a hidden-character property in the Windows RichEdit implementation. | Confirms API availability; selection/IME usability still requires a spike. |
| [GETTEXTEX](https://learn.microsoft.com/en-us/windows/win32/api/richedit/ns-richedit-gettextex) | Microsoft distinguishes hidden-text inclusion, native CRs, CRLF expansion and structural characters in raw text. | Directly constrains canonical source extraction and EOL mapping. |
| [ITextDocument::Undo](https://learn.microsoft.com/en-us/windows/win32/api/tom/nf-tom-itextdocument-undo) | Microsoft documents undo-processing controls. | A formatting-isolation mechanism to validate, not proof of shared undo correctness. |

Cross-check: the independent product behavior and implementation discussions all
point to explicit source positions and transactions. Microsoft confirms useful
native mechanisms, but none of these sources validates this proposed QckPad
implementation. No native live-preview prototype or comparative library benchmark
was executed in this research/design task.

## Design artifact checks

The standalone mockup passed JavaScript syntax checks and pure helper checks for
Unicode block ranges, replacement without changing neighboring source, following-
block mapping after inserting a paragraph, HTML escaping and heading styles.
It loads no external assets. The browser tool refused its local `file:` URL, so
rendered visual and browser-interaction review was not performed. These checks
do not validate native RichEdit input, clipboard behavior, undo or IME.
