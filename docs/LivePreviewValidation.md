# Live preview performance and validation

These are local Windows release-build samples on the same machine. They measure
native API/messages, not physical input-to-display latency or superiority over
other editors. CI retains fresh logs and measurements.

## Formatting bottleneck

Individual TOM font setters initially triggered excessive layout. RAII
ITextDocument::Freeze / Unfreeze reduced the measured full-format cost:

| UTF-16 units | Styles | Hidden ranges | Before | With Freeze |
| ---: | ---: | ---: | ---: | ---: |
| 840 | 60 | 100 | 10.82 ms | 0.93 ms |
| 8,400 | 600 | 1,000 | 87.58 ms | 5.07 ms |
| 29,400 | 2,100 | 3,500 | 679.32 ms | 19.75 ms |

These are individual fixture runs, not confidence intervals. A final run including
the outer freeze across styling and hidden-range reconciliation measured 1.27,
4.47 and 18.85 ms respectively. Reproduce:

```powershell
python tests/checks/Isolated.py --cwd . --log reports/live-format-performance.log --timeout 180 -- cargo test --release --locked -j 2 LiveRichEdit::Bench -- --ignored --nocapture --test-threads=1
```

The contract is documented by Microsoft in
[ITextDocument::Freeze](https://learn.microsoft.com/en-us/windows/win32/api/tom/nf-tom-itextdocument-freeze),
the Japanese [ITextDocument reference](https://docs.hsp.moe/Win32API/iface/Windows.Win32.UI.Controls.RichEdit/ITextDocument.html)
and Chinese [RichEdit overview](https://learn.microsoft.com/zh-cn/windows/win32/controls/about-rich-edit-controls).
Cross-language agreement establishes the API contract; the local fixture measures
its benefit here. Detached-font batching was considered but unnecessary once
freezing resolved the observed bottleneck.

## Integrated input

Identical Source/Live files receive 20 timed character messages after four
warmups. Each sample flushes canonical-source bridging and normal presentation
polling, and verifies every character survives.

| Starting UTF-16 units | Source median | Live median | Live p95 |
| ---: | ---: | ---: | ---: |
| 1,024 | 0.206 ms | 0.265 ms | 0.328 ms |
| 32,768 | 0.145 ms | 0.436 ms | 0.619 ms |
| 262,144 | 0.133 ms | 1.371 ms | 2.432 ms |
| 983,040 | 0.173 ms | 3.492 ms | 4.011 ms |

Live incurs extra copying, indexing and formatting cost on large documents. These
samples exclude the next asynchronous publication, physical display and IME
candidate rendering. Source remains available above Live's one-Mi-unit limit.

```powershell
python tests/checks/Isolated.py --cwd . --log reports/live-input-performance.log --timeout 180 -- pwsh -NoProfile -File tests/perf/Live.ps1
```

## Correctness gates

Local checks passed 228 ordinary tests and eight explicit native gates, release
Clippy with all features and warnings denied, plus exact live saves, cross-view
undo, markup, theme/zoom, tabs and crash recovery. Real Japanese, Chinese and
Korean IMEs passed the prototype before integration. Final CI checks both modes
and clipboard acceptance on disposable VMs. Inspect the exact commit/job results
rather than treating this document as a CI receipt.

Broader acceptance still includes physical mixed-DPI displays and comprehensive
accessibility. Images, HTML and complex tables remain editable source in Live;
the separate Reading view supplies fuller rendered layout.
