//! Immutable, source-coordinate presentation. No rewritten text or generated RTF.
use std::ops::Range;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
use crate::{MarkdownSource::ParseError, syntax};

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Style {
    pub Role: u8,
    pub Bold: bool,
    pub Italic: bool,
    pub Strike: bool,
    pub Code: bool,
    pub Heading: u8,
    pub Link: bool,
}
pub struct Presentation {
    pub Styles: Vec<(Range<usize>, Style)>,
    pub Hidden: Vec<Range<usize>>,
    pub Blocks: Vec<Range<usize>>,
    pub Links: Vec<(Range<usize>, String)>,
}

pub fn Parse(Source: &[u16], Cancelled: impl Fn() -> bool) -> Result<Presentation, ParseError> {
    if Source.len() > crate::LiveRichEdit::MaxUnits { return Err(ParseError::TooLarge); }
    let Text = String::from_utf16_lossy(Source);
    // Only non-ASCII boundaries need storage. UTF-8 bytes otherwise equal UTF-16
    // units. u32 is sufficient under the native workbench's explicit size cap.
    let mut Difference = 0;
    let mut Multibyte = Vec::new();
    for (At, Character) in Text.char_indices() {
        if Character.len_utf8() > Character.len_utf16() {
            Difference += Character.len_utf8() - Character.len_utf16();
            Multibyte.push(((At + Character.len_utf8()) as u32, Difference as u32));
        }
    }
    let Offset = |Byte: usize| {
        let Count = Multibyte.partition_point(|&(End, _)| End as usize <= Byte);
        Byte - Count.checked_sub(1).map_or(0, |Index| Multibyte[Index].1 as usize)
    };
    let Span = |Range: Range<usize>| Offset(Range.start)..Offset(Range.end);
    let mut Result = Presentation { Styles: Vec::new(), Hidden: Vec::new(), Blocks: Vec::new(), Links: Vec::new() };
    let mut Stack = Vec::new();
    let mut Current = Style::default();
    let Options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES;
    for (Count, (Event, Range)) in Parser::new_ext(&Text, Options).into_offset_iter().enumerate() {
        if Count % 128 == 0 && Cancelled() { return Err(ParseError::Cancelled); }
        if Count > 100_000 || Result.Styles.len() > 4096 || Result.Hidden.len() > 4096 { return Err(ParseError::TooComplex); }
        let Raw = &Text[Range.clone()];
        match Event {
            Event::Start(Tag) => {
                Stack.push(Current);
                let mut Marker = None;
                let mut Block = false;
                match Tag {
                    Tag::Heading { level, .. } => {
                        Current.Heading = level as u8; Current.Bold = true; Current.Role = syntax::KEY;
                        Block = true;
                        let Prefix = Raw.bytes().take_while(|Byte| *Byte == b'#').count();
                        if Prefix > 0 && Raw.as_bytes().get(Prefix).is_some_and(u8::is_ascii_whitespace) {
                            Result.Hidden.push(Span(Range.start..Range.start + Prefix + 1));
                        }
                    }
                    Tag::Strong => { Current.Bold = true; Current.Role = syntax::VARIABLE; Marker = Some(2); }
                    Tag::Emphasis => { Current.Italic = true; Current.Role = syntax::VARIABLE; Marker = Some(1); }
                    Tag::Strikethrough => { Current.Strike = true; Current.Role = syntax::VARIABLE; Marker = Some(2); }
                    Tag::CodeBlock(Kind) => {
                        Current.Code = true; Current.Role = syntax::STRING; Block = true;
                        if matches!(Kind, CodeBlockKind::Fenced(_)) {
                            let Opening = Raw.find(['\r','\n']).unwrap_or(Raw.len());
                            Result.Hidden.push(Span(Range.start..Range.start + Opening));
                            let Trimmed = Raw.trim_end_matches(['\r','\n']);
                            if let Some(Line) = Trimmed.rfind(['\r','\n']) {
                                let Closing = &Trimmed[Line + 1..];
                                if Closing.trim_start().starts_with("```") || Closing.trim_start().starts_with("~~~") {
                                    Result.Hidden.push(Span(Range.start + Line + 1..Range.start + Trimmed.len()));
                                }
                            }
                        }
                    }
                    Tag::BlockQuote(_) => {
                        Current.Role = syntax::COMMENT;
                        let mut LineStart = Range.start;
                        for Line in Raw.split_inclusive('\n') {
                            let Leading = Line.bytes().take_while(|Byte| *Byte == b' ').count();
                            if Leading <= 3 && Line.as_bytes().get(Leading) == Some(&b'>') {
                                let Width = Leading + 1 + usize::from(Line.as_bytes().get(Leading+1) == Some(&b' '));
                                Result.Hidden.push(Span(LineStart..LineStart+Width));
                            }
                            LineStart += Line.len();
                        }
                    }
                    Tag::HtmlBlock => { Current.Role = syntax::COMMENT; Block = true; }
                    Tag::Image { .. } => { Current.Role = syntax::ENTITY; }
                    Tag::Paragraph | Tag::Item | Tag::Table(_) => { Block = true; }
                    Tag::Link { dest_url, .. } => {
                        Current.Role = syntax::ENTITY; Current.Link = true;
                        Result.Links.push((Span(Range.clone()), dest_url.into_string()));
                        // Nested labels remain literal where a delimiter cannot be
                        // identified unambiguously. The parser still supplies styling.
                        if Raw.starts_with('[') {
                            if let Some(Close) = InlineLabelEnd(Raw) {
                                Result.Hidden.push(Span(Range.start..Range.start + 1));
                                Result.Hidden.push(Span(Range.start + Close..Range.end));
                            }
                        } else if Raw.starts_with('<') && Raw.ends_with('>') {
                            Result.Hidden.push(Span(Range.start..Range.start + 1));
                            Result.Hidden.push(Span(Range.end - 1..Range.end));
                        }
                    }
                    _ => {}
                }
                if let Some(Width) = Marker {
                    if Raw.len() >= Width * 2 {
                        Result.Hidden.push(Span(Range.start..Range.start + Width));
                        Result.Hidden.push(Span(Range.end - Width..Range.end));
                    }
                }
                if Block {
                    let Start = Text[..Range.start].rfind(['\r','\n']).map_or(0, |At| At + 1);
                    Result.Blocks.push(Span(Start..Range.end));
                }
                if Current != Style::default() { Result.Styles.push((Span(Range.clone()), Current)); }
                if Raw.starts_with(['-','+','*']) && Raw.as_bytes().get(1).is_some_and(u8::is_ascii_whitespace) && Block {
                    Result.Styles.push((Span(Range.start..Range.start+1), Style { Role: syntax::CONSTANT, ..Current }));
                }
            }
            Event::End(_) => { Current = Stack.pop().unwrap_or_default(); }
            Event::Code(_) => {
                let Width = Raw.bytes().take_while(|Byte| *Byte == b'`').count();
                if Width > 0 && Raw.len() >= Width * 2 {
                    Result.Hidden.push(Span(Range.start..Range.start + Width));
                    Result.Hidden.push(Span(Range.end - Width..Range.end));
                }
                Result.Styles.push((Span(Range), Style { Code: true, Role: syntax::STRING, ..Current }));
            }
            Event::TaskListMarker(_) => { Result.Styles.push((Span(Range), Style { Role: syntax::CONSTANT, ..Current })); }
            Event::Html(_) | Event::InlineHtml(_) => { Result.Styles.push((Span(Range), Style { Role: syntax::COMMENT, ..Current })); }
            _ => {}
        }
    }
    Ok(Result)
}

// Find the parser-confirmed inline link's outer label delimiter. Escapes and
// nested brackets must not let a destination containing "](" hide label text.
fn InlineLabelEnd(Raw: &str) -> Option<usize> {
    let mut Depth = 0usize;
    let mut Escaped = false;
    let mut CodeWidth = 0usize;
    let Bytes = Raw.as_bytes();
    let mut At = 0;
    while At < Bytes.len() {
        let Byte = Bytes[At];
        if Escaped { Escaped = false; At += 1; continue; }
        if Byte == b'\\' && CodeWidth == 0 { Escaped = true; At += 1; continue; }
        if Byte == b'`' {
            let Width = Bytes[At..].iter().take_while(|&&Byte| Byte == b'`').count();
            if CodeWidth == 0 { CodeWidth = Width; } else if CodeWidth == Width { CodeWidth = 0; }
            At += Width; continue;
        }
        if CodeWidth == 0 {
            if Byte == b'[' { Depth += 1; }
            if Byte == b']' {
                Depth = Depth.checked_sub(1)?;
                if Depth == 0 { return (Bytes.get(At + 1) == Some(&b'(')).then_some(At); }
            }
        }
        At += 1;
    }
    None
}

#[cfg(test)]
mod Tests {
    use super::*;
    #[test]
    fn SourceOffsetsSurviveUnicodeAndMixedNewlines() {
        let Source: Vec<u16> = "日本語 😀\r\n\n# Heading\n**太字** and `code`\r\n[link](file.md)".encode_utf16().collect();
        let Before = Source.clone();
        let View = Parse(&Source, || false).unwrap();
        assert_eq!(Source, Before);
        let Hidden: Vec<String> = View.Hidden.iter().map(|Range| String::from_utf16_lossy(&Source[Range.clone()])).collect();
        assert!(Hidden.contains(&"# ".to_string()));
        assert_eq!(Hidden.iter().filter(|Text| *Text == "**").count(), 2);
        assert!(Hidden.contains(&"](file.md)".to_string()));
        assert!(View.Styles.iter().any(|(Range, Style)| Style.Bold && String::from_utf16_lossy(&Source[Range.clone()]).contains("太字")));
    }
    #[test]
    fn IncompleteAndEscapedMarkersStayLiteral() {
        let Source: Vec<u16> = "\\*literal\\* [unfinished and `pending".encode_utf16().collect();
        assert!(Parse(&Source, || false).unwrap().Hidden.is_empty());
    }
    #[test]
    fn LinkDelimiterHandlesEscapesNestedLabelsAndDestinations() {
        assert_eq!(InlineLabelEnd("[a [nested] label](target)"), Some(17));
        assert_eq!(InlineLabelEnd(r"[a \] label](target)"), Some(11));
        assert_eq!(InlineLabelEnd("[label](<a](b>)"), Some(6));
        assert_eq!(InlineLabelEnd("[`a]b`](target)"), Some(6));
        assert_eq!(InlineLabelEnd("[label][reference]"), None);
    }
}
