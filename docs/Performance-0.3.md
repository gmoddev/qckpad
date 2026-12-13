# QckPad 0.3 performance comparison

Measured December 13, 2026 against QckPad 0.2 commit `51cd598ea405e3dcb1fceafc52343daa8154be06`. The [machine-readable summary](benchmarks/Performance-0.3.json) preserves the pre-squash local code revision, executable hashes and all case summaries. The application changes add no dependencies.

## Changes

1. Replacement editors receive the document once. The factory's exact text readback and native fallback remain. A replacement is shown after the document model has been initialized.
2. RichEdit paragraph boundaries are cached per native mutation generation. Coordinate and logical-line queries use binary search. Invalidation occurs around native mutation calls and before change capture, including same-length edits and reentrant queries. Rebuilding the index can still read the document; this does not replace the contiguous source shadow with an incremental text engine.
3. Text, revision and undo capture remain immediate. Status, title, bracket and scrollbar updates are coalesced, with a guarded drain before editor paint. The benchmark explicitly drains this work so moving it out of the character callback cannot appear as a free speedup.
4. Markdown caches at most 1,024 character positions and 256 line positions. Keys and layout epochs cover document/control identity, revision, viewport, scroll, font, zoom, DPI, theme and composition changes. Source text, selection and pixels are not cached. Paint owns the cache locally across native calls to avoid reentrant cache borrows.

## Local before/after results

Both executables were built on the same Windows host with Rust 1.98.0, the existing size-oriented release settings, static CRT and two Cargo jobs. Tests ran on a private desktop without switching the user's input desktop. A preliminary 36-process comparison ran the old executable in both slots to establish that the harness and fixtures worked before application changes.

The main comparison used three fresh processes per build/case with alternating build order and a warm filesystem cache. The standard fixture target is 1,048,576 UTF-16 units; ASCII files are approximately 1 MiB on disk, while the Unicode fixture occupies more UTF-8 bytes. The large plain fixture targets ten times that size. CRLF/surrogate boundaries are kept valid.

The table reports median readiness times and the median of each process's settled-edit P95. Settled edits include selection, character handling and a synchronous drain of presentation work. These are native message timings, not physical keyboard-to-display latency.

| Case | Readiness before | Readiness after | Settled-edit P95 before | Settled-edit P95 after |
| --- | ---: | ---: | ---: | ---: |
| Plain, 1 Mi units | 65.44 ms | 66.39 ms | 2.19 ms | 2.00 ms |
| Markdown, 1 Mi units | 62.16 ms | 69.49 ms | 6.13 ms | 5.17 ms |
| Plain, 10 Mi units | 116.08 ms | 114.41 ms | 4.79 ms | 4.69 ms |
| One long line, 1 Mi units | 216.75 ms | 136.83 ms | 42.89 ms | 25.77 ms |
| Long CRLF paragraphs, 1 Mi units | 271.74 ms | 136.59 ms | 89.32 ms | 44.62 ms |
| Unicode Markdown, 1 Mi units | 71.46 ms | 78.57 ms | 8.12 ms | 6.63 ms |

Long-line readiness improved by about 37%, and the CRLF case by about 50%. Settled-edit P95 improved by about 40% and 50%, respectively. Unicode Markdown's settled-edit P95 improved by about 18%; its separate repeated paint/capture median changed from 17.89 ms to 15.62 ms. Capture includes native rendering, cross-process brokerage and `GdiFlush`, not just the geometry cache. Markdown readiness was slightly slower in this run.

Ordinary-file results are variable. An earlier validation build's initial 10 Mi-unit plain case was slower, so it was repeated with seven fresh processes per build; that repeat reversed the direction. The final build was also repeated with seven processes, measuring settled-edit P95 medians of 6.85 ms before and 5.92 ms after, with substantial between-process variation. This report claims no consistent general plain-text speedup and no comparison against Microsoft Notepad. These small process samples are not a statistical tail-latency study.

All 36 primary rows produced validated native frames and exact final edited text. GDI handle growth across repeated paints was zero in every primary row. Median private memory was similar: about 10.34 to 10.28 MiB in the long-line case and 12.59 to 12.68 MiB for Unicode Markdown. The extra seven-process repeat contributes 14 additional benchmark rows. The final local package is checked against the measured executable hash.

## Regression coverage

- 221 unit tests passed, with six default-ignored tests. New tests check source/native mapping against an expanded reference, native index reuse, same-length invalidation, cache bounds and layout keys.
- The native pixel oracle compares cached rendering with fresh geometry through RichEdit and EDIT, including selection, horizontal/vertical scroll, wrap transitions, zoom, theme, font changes, resize and a changed DPI. It also checks source and modified-state preservation. This is programmatic DPI testing, not a physical multi-monitor or IME acceptance test.
- A coalescing test verifies that repeated presentation requests do not delay source/undo updates and are handled by one explicit drain.
- Release Clippy passed with warnings denied using the existing Rust 1.98.0 toolchain. No toolchain component was installed.
- Thirteen UI scripts passed locally: editing, Markdown, recovery, long lines, syntax colors, preview, scrollbars, repaint sampling, folder pane, menus, JSON behavior, smoke workflows and recent files. Legacy fixture expectations were updated for the fork's app name, menu counts and opt-in JSON formatting. Source-control lookup now distinguishes the editor from the RichEdit preview by control ID.
- Installer, pinning and network-update integration were not exercised by this performance task. No application was installed and no global input was injected. Existing recovery limits and manual accessibility/IME/RTL validation limits remain.

The Windows workflow rebuilds both the pinned before source and the candidate on its own runner, repeats checks and retains raw reports. Its absolute numbers can differ from these local private-desktop measurements.

## Reproduce

Build the before executable from commit `51cd598` using the same toolchain and flags as the candidate. Then run the comparison with an absolute or repo-relative executable path:

```powershell
cargo build --release --locked -j 2
python tests/checks/Isolated.py --cwd . --log reports/comparison.log --timeout 600 -- pwsh -NoProfile -File tests/perf/Markdown.ps1 -Baseline reports/before-QckPad.exe -Candidate target/release/QckPad.exe
```

`-OnlyCase plain-10m -Repeats 7` reproduces the supplementary case. The isolated launcher creates a private desktop without switch access and an owned process-tree job that is terminated on timeout or completion. The before and after executables must be distinct builds; using one executable in both slots is only a harness/noise check.
