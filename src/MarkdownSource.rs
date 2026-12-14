//! Derived Markdown colors. Parsing never owns a window or changes editor text.

use crate::{lines, syntax};
use pulldown_cmark::{Event, Options, Parser, Tag};
use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};

/// Keep snapshots and parser work bounded. Oversized documents remain editable.
pub const MAX_UNITS: usize = 8 * 1024 * 1024;
const MAX_EVENTS: usize = 500_000;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Automatic,
    Markdown,
    PlainText,
}

impl Mode {
    pub fn IsMarkdown(self, Path: Option<&str>) -> bool {
        match self {
            Self::Markdown => true,
            Self::PlainText => false,
            Self::Automatic => Path.is_none_or(|Path| {
                std::path::Path::new(Path).extension().is_some_and(|Extension| {
                    let Extension = Extension.to_string_lossy();
                    Extension.eq_ignore_ascii_case("md") || Extension.eq_ignore_ascii_case("markdown")
                })
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    TooLarge,
    TooComplex,
    Cancelled,
}

#[derive(Clone, Copy)]
struct RawSpan {
    Start: usize,
    End: usize,
    Role: u8,
    Priority: u8,
}

/// Sorted, disjoint UTF-16 spans, with inline styles overriding block styles.
#[cfg(test)]
pub fn Parse(Text: &[u16]) -> Result<Vec<syntax::Span>, ParseError> {
    ParseWithCancellation(Text, || false)
}

fn ParseWithCancellation(Text: &[u16], Cancelled: impl Fn() -> bool) -> Result<Vec<syntax::Span>, ParseError> {
    if Text.len() > MAX_UNITS {
        return Err(ParseError::TooLarge);
    }
    let Source = String::from_utf16_lossy(Text);
    let Options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS | Options::ENABLE_GFM;
    let mut Raw = Vec::new();
    for (Index, (Event, Range)) in Parser::new_ext(&Source, Options).into_offset_iter().enumerate() {
        if Index >= MAX_EVENTS {
            return Err(ParseError::TooComplex);
        }
        if Index % 256 == 0 && Cancelled() {
            return Err(ParseError::Cancelled);
        }
        let Style = match Event {
            Event::Start(Tag::Heading { .. }) => Some((syntax::KEY, 1)),
            Event::Start(Tag::TableHead) => Some((syntax::KEY, 1)),
            Event::Start(Tag::BlockQuote(_)) => Some((syntax::COMMENT, 1)),
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) => Some((syntax::VARIABLE, 2)),
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => Some((syntax::ENTITY, 3)),
            Event::Start(Tag::CodeBlock(_)) | Event::Code(_) => Some((syntax::STRING, 4)),
            Event::Html(_) | Event::InlineHtml(_) => Some((syntax::COMMENT, 4)),
            Event::Rule | Event::TaskListMarker(_) | Event::FootnoteReference(_) => Some((syntax::CONSTANT, 3)),
            Event::Start(Tag::Item) => {
                let Bytes = Source.as_bytes();
                let mut End = Range.start;
                while End < Range.end && (Bytes[End].is_ascii_digit() || matches!(Bytes[End], b'-' | b'+' | b'*' | b'.' | b')')) {
                    End += 1;
                }
                if End > Range.start {
                    Raw.push(RawSpan { Start: Range.start, End, Role: syntax::CONSTANT, Priority: 3 });
                }
                None
            }
            _ => None,
        };
        if let Some((Role, Priority)) = Style {
            if Range.start < Range.end {
                Raw.push(RawSpan { Start: Range.start, End: Range.end, Role, Priority });
            }
        }
    }
    if Cancelled() {
        return Err(ParseError::Cancelled);
    }
    // A sweep resolves nested parser ranges without a byte-sized role array or
    // a dense byte-to-UTF16 map. Counting disjoint slices visits each byte once.
    let mut Boundaries = Vec::with_capacity(Raw.len() * 2);
    for (Index, Span) in Raw.iter().enumerate() {
        Boundaries.push((Span.Start, true, Index));
        Boundaries.push((Span.End, false, Index));
    }
    Boundaries.sort_unstable();
    let mut Active: BTreeSet<(u8, usize)> = BTreeSet::new();
    let (mut PreviousByte, mut Unit) = (0, 0);
    let mut Spans: Vec<syntax::Span> = Vec::new();
    for (Index, (Byte, Start, Token)) in Boundaries.into_iter().enumerate() {
        if Index % 256 == 0 && Cancelled() {
            return Err(ParseError::Cancelled);
        }
        let End = Unit + Source[PreviousByte..Byte].encode_utf16().count();
        if let Some(&(_, Top)) = Active.last() {
            let Role = Raw[Top].Role;
            if End > Unit {
                match Spans.last_mut() {
                    Some(Last) if Last.1 == Unit && Last.2 == Role => Last.1 = End,
                    _ => Spans.push((Unit, End, Role)),
                }
            }
        }
        (PreviousByte, Unit) = (Byte, End);
        let Key = (Raw[Token].Priority, Token);
        if Start { Active.insert(Key); } else { Active.remove(&Key); }
    }
    Ok(Spans)
}

pub struct Job {
    pub Document: u64,
    pub Revision: u64,
    pub Text: Vec<u16>,
    pub LiveRevision: Option<u64>,
}

pub struct ResultSet {
    pub Document: u64,
    pub Revision: u64,
    pub Spans: Result<Vec<syntax::Span>, ParseError>,
    pub Live: Option<(u64, Result<crate::LiveMarkdown::Presentation, ParseError>)>,
}

#[derive(Default)]
struct Queue {
    Pending: Option<(u64, Job)>,
    Complete: Option<ResultSet>,
    Stop: bool,
}

/// One parser thread, one pending snapshot, one latest result for this app.
pub struct Worker {
    Shared: Arc<(Mutex<Queue>, Condvar)>,
    Generation: Arc<AtomicU64>,
}

impl Worker {
    pub fn Start(Notify: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let Shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let Generation = Arc::new(AtomicU64::new(0));
        let (ThreadShared, ThreadGeneration) = (Shared.clone(), Generation.clone());
        std::thread::Builder::new().name("QckPad.Markdown".into()).spawn(move || {
            loop {
                let (Serial, Job) = {
                    let (Lock, Wake) = &*ThreadShared;
                    let mut Queue = Lock.lock().unwrap_or_else(|Error| Error.into_inner());
                    while Queue.Pending.is_none() && !Queue.Stop {
                        Queue = Wake.wait(Queue).unwrap_or_else(|Error| Error.into_inner());
                    }
                    if Queue.Stop { break; }
                    Queue.Pending.take().expect("pending job checked")
                };
                let Spans = ParseWithCancellation(&Job.Text, || ThreadGeneration.load(Ordering::Relaxed) != Serial);
                let Live = Job.LiveRevision.map(|Revision| (Revision, crate::LiveMarkdown::Parse(&Job.Text, || ThreadGeneration.load(Ordering::Relaxed) != Serial)));
                if ThreadGeneration.load(Ordering::Relaxed) == Serial {
                    let mut Queue = ThreadShared.0.lock().unwrap_or_else(|Error| Error.into_inner());
                    if !Queue.Stop {
                        Queue.Complete = Some(ResultSet { Document: Job.Document, Revision: Job.Revision, Spans, Live });
                        drop(Queue);
                        Notify();
                    }
                }
            }
        })?;
        Ok(Self { Shared, Generation })
    }

    pub fn Schedule(&self, Job: Job) {
        let Serial = self.Generation.fetch_add(1, Ordering::Relaxed) + 1;
        let mut Queue = self.Shared.0.lock().unwrap_or_else(|Error| Error.into_inner());
        Queue.Pending = Some((Serial, Job));
        Queue.Complete = None;
        self.Shared.1.notify_one();
    }

    pub fn Take(&self) -> Option<ResultSet> {
        self.Shared.0.lock().unwrap_or_else(|Error| Error.into_inner()).Complete.take()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.Generation.fetch_add(1, Ordering::Relaxed);
        let mut Queue = self.Shared.0.lock().unwrap_or_else(|Error| Error.into_inner());
        Queue.Stop = true;
        Queue.Pending = None;
        self.Shared.1.notify_one();
        // Never block the UI waiting for a parser or its allocations to finish.
    }
}

/// Wrap a literal selection as one source edit, or unwrap matching markers.
pub fn Wrap(Text: &[u16], Selection: (usize, usize), Prefix: &str, Suffix: &str, Placeholder: &str) -> lines::Edit {
    let (Start, End) = Selection;
    let (Before, After): (Vec<_>, Vec<_>) = (Prefix.encode_utf16().collect(), Suffix.encode_utf16().collect());
    if Start >= Before.len() && End + After.len() <= Text.len()
        && Text[Start - Before.len()..Start] == Before && Text[End..End + After.len()] == After {
        return lines::Edit { start: Start - Before.len(), end: End + After.len(), with: Text[Start..End].to_vec(),
            sel: (Start - Before.len(), End - Before.len()) };
    }
    let Middle: Vec<u16> = if Start == End { Placeholder.encode_utf16().collect() } else { Text[Start..End].to_vec() };
    let mut With = Before;
    let SelectionStart = Start + With.len();
    With.extend_from_slice(&Middle);
    let SelectionEnd = Start + With.len();
    With.extend_from_slice(&After);
    lines::Edit { start: Start, end: End, with: With, sel: (SelectionStart, SelectionEnd) }
}

#[cfg(test)]
mod Tests {
    use super::*;

    fn Text(Source: &str) -> Vec<u16> { Source.encode_utf16().collect() }
    fn RoleAt(Source: &str, Needle: &str) -> u8 {
        let Position = Source[..Source.find(Needle).unwrap()].encode_utf16().count();
        Parse(&Text(Source)).unwrap().iter().find(|Span| Span.0 <= Position && Position < Span.1).unwrap().2
    }

    #[test]
    fn UnicodeOffsetsAndNestedStyles() {
        let Source = "# 日本語 😀 **bold**\r\n\r\nA [link](target.md) and `code`.";
        assert_eq!(RoleAt(Source, "日本語"), syntax::KEY);
        assert_eq!(RoleAt(Source, "bold"), syntax::VARIABLE);
        assert_eq!(RoleAt(Source, "link"), syntax::ENTITY);
        assert_eq!(RoleAt(Source, "code"), syntax::STRING);
        let Units = Text(Source);
        let Original = Units.clone();
        let Spans = Parse(&Units).unwrap();
        assert_eq!(Units, Original);
        assert!(Spans.windows(2).all(|Pair| Pair[0].1 <= Pair[1].0));
        assert!(Spans.iter().all(|Span| Span.0 < Span.1 && Span.1 <= Units.len()));
    }

    #[test]
    fn FencesKeepTheirContextBeyondTwoHundredLines() {
        let Source = format!("```text\r\n{}# still code\r\n```\r\n# heading", "line\r\n".repeat(500));
        assert_eq!(RoleAt(&Source, "# still code"), syntax::STRING);
        assert_eq!(RoleAt(&Source, "# heading"), syntax::KEY);
    }

    #[test]
    fn ListsTasksAndTableHeadersHaveSourceColors() {
        assert_eq!(RoleAt("- item\r\n", "-"), syntax::CONSTANT);
        assert_eq!(RoleAt("- [x] done\r\n", "[x]"), syntax::CONSTANT);
        assert_eq!(RoleAt("| Name | Value |\r\n| --- | --- |\r\n| key | text |\r\n", "Name"), syntax::KEY);
    }

    #[test]
    fn EscapedAndIncompleteMarkdownRemainsLiteral() {
        assert!(Parse(&Text("\\*literal\\* and [unfinished")).unwrap().is_empty());
        assert!(Parse(&[0xD800, 32, 35, 32, 0xDC00]).is_ok());
    }

    #[test]
    fn CancellationAndSourceLimits() {
        assert_eq!(ParseWithCancellation(&Text("# title"), || true), Err(ParseError::Cancelled));
        assert_eq!(Parse(&vec![32; MAX_UNITS + 1]), Err(ParseError::TooLarge));
    }

    #[test]
    fn SourceModeUsesTheExtensionAndSupportsUnsavedTabs() {
        assert!(Mode::Automatic.IsMarkdown(None));
        assert!(Mode::Automatic.IsMarkdown(Some("README.MARKDOWN")));
        assert!(!Mode::Automatic.IsMarkdown(Some("note.txt")));
        assert!(Mode::Markdown.IsMarkdown(Some("note.txt")));
        assert!(!Mode::PlainText.IsMarkdown(Some("README.md")));
    }

    #[test]
    fn WrapAndUnwrapPreserveUnicodeAndLineEndings() {
        let Original = Text("日本語 😀\r\nnext");
        let Edit = Wrap(&Original, (0, 6), "**", "**", "text");
        let mut Changed = Original.clone();
        Changed.splice(Edit.start..Edit.end, Edit.with);
        let Back = Wrap(&Changed, Edit.sel, "**", "**", "text");
        Changed.splice(Back.start..Back.end, Back.with);
        assert_eq!(Changed, Original);
        let Empty = Wrap(&[], (0, 0), "`", "`", "code");
        assert_eq!(Empty.with, Text("`code`"));
        assert_eq!(Empty.sel, (1, 5));
    }

    #[test]
    fn WorkerPublishesTheLatestDocumentRevision() {
        let (Sender, Receiver) = std::sync::mpsc::channel();
        let Worker = Worker::Start(move || { let _ = Sender.send(()); }).unwrap();
        for Revision in 0..20 {
            Worker.Schedule(Job { Document: 7, Revision, Text: Text("# latest"), LiveRevision: None });
        }
        let Deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            Receiver.recv_timeout(Deadline.saturating_duration_since(std::time::Instant::now())).unwrap();
            if let Some(Result) = Worker.Take() {
                if Result.Revision == 19 {
                    assert_eq!(Result.Document, 7);
                    assert!(!Result.Spans.unwrap().is_empty());
                    break;
                }
            }
        }
    }

    #[test]
    #[ignore = "release-mode parser benchmark"]
    fn TimingReport() {
        let Pattern = "# Heading\r\n\r\nA **bold** word with `code` and [link](x.md).\r\n- item\r\n\r\n";
        for Size in [1024, 128 * 1024, 1024 * 1024] {
            let Source = Pattern.repeat(Size / Pattern.len() + 1);
            let Input: Vec<u16> = Source[..Size].encode_utf16().collect();
            let mut Times = Vec::new();
            let mut Count = 0;
            for _ in 0..5 {
                let Start = std::time::Instant::now();
                let Spans = Parse(std::hint::black_box(&Input)).unwrap();
                Times.push(Start.elapsed().as_secs_f64() * 1000.0);
                Count = Spans.len();
                std::hint::black_box(Spans);
            }
            Times.sort_by(f64::total_cmp);
            println!("[QckPad:Perf] {{\"InputUnits\":{Size},\"SpanCount\":{Count},\"MedianMs\":{},\"MaxMs\":{},\"Samples\":5}}", Times[2], Times[4]);
        }
    }
}
