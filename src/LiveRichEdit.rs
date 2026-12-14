//! Source-preserving native live editor, with an optional diagnostic workbench.
#![allow(dead_code, non_upper_case_globals)]
use crate::{undo, wide};
use crate::DocumentAppearance::DocumentAppearance;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use windows::core::{Interface, IUnknown};
use windows::Win32::UI::Controls::RichEdit::{ITextDocument, tomSuspend, tomResume};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

type Result<T> = std::result::Result<T, String>;
const SubclassId: usize = 104;
pub const Changed: u32 = WM_APP + 20;
pub const MaxUnits: usize = 1024 * 1024;

#[cfg(test)]
#[path = "RealImeTests.rs"]
mod RealImeTests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affinity { Before, After }

/// Native CRs replace all source newline forms. Only CRLF collapses a code unit.
#[derive(Clone, Debug)]
pub struct SourceViewIndex {
    pub Native: Vec<u16>,
    Collapsed: Vec<(usize, usize)>,
    SourceLength: usize,
    Newline: Vec<u16>,
    Breaks: Vec<usize>,
}
impl SourceViewIndex {
    pub fn New(Source: &[u16]) -> Result<Self> {
        if Source.len() > MaxUnits * 2 || Source.contains(&0) { return Err("Native source exceeds its limit or contains NUL.".into()); }
        let mut Result = Self { Native: Vec::with_capacity(Source.len()), Collapsed: Vec::new(), SourceLength: Source.len(), Newline: Vec::new(), Breaks: Vec::new() };
        let mut At = 0;
        while At < Source.len() {
            let Unit = Source[At];
            if Unit == 13 || Unit == 10 {
                let Width = if Unit == 13 && Source.get(At + 1) == Some(&10) { 2 } else { 1 };
                if Result.Newline.is_empty() { Result.Newline.extend_from_slice(&Source[At..At + Width]); }
                if Width == 2 { Result.Collapsed.push((At, Result.Native.len())); }
                Result.Breaks.push(Result.Native.len()); Result.Native.push(13); At += Width;
            } else { Result.Native.push(Unit); At += 1; }
        }
        if Result.Newline.is_empty() { Result.Newline = vec![13, 10]; }
        Ok(Result)
    }
    pub fn ToSource(&self, Native: usize) -> usize {
        let Position = Native.min(self.Native.len());
        Position + self.Collapsed.partition_point(|&(_, At)| At < Position)
    }
    pub fn ToNative(&self, Source: usize, Edge: Affinity) -> usize {
        let Position = Source.min(self.SourceLength);
        let Before = self.Collapsed.partition_point(|&(At, _)| At + 1 < Position);
        if let Some(&(At, Native)) = self.Collapsed.get(Before) {
            if At + 1 == Position { return Native + usize::from(Edge == Affinity::After); }
        }
        Position - Before
    }
    fn InsertedSource(&self, Native: &[u16]) -> Vec<u16> {
        let mut Source = Vec::with_capacity(Native.len());
        for &Unit in Native { if Unit == 13 { Source.extend_from_slice(&self.Newline); } else { Source.push(Unit); } }
        Source
    }
}

struct Model { Source: Vec<u16>, Index: SourceViewIndex, History: undo::SharedHistory }
struct State {
    Document: ITextDocument,
    Model: RefCell<Model>,
    Formatting: Cell<bool>,
    Replaying: Cell<bool>,
    Composing: Cell<bool>,
    CompositionBefore: RefCell<Option<Vec<u16>>>,
    CompositionStarts: Cell<u32>,
    CompositionEnds: Cell<u32>,
    Hidden: RefCell<Vec<Range<usize>>>,
    Error: RefCell<Option<String>>,
    Font: HFONT,
    Revision: Cell<u64>,
    Frame: RefCell<Option<(u64, std::sync::Arc<crate::LiveMarkdown::Presentation>)>>,
    Face: RefCell<String>,
    Points: Cell<f32>,
    BaseBold: Cell<bool>,
    BaseItalic: Cell<bool>,
    Appearance: Cell<Option<DocumentAppearance>>,
    SourceProxy: Cell<HWND>,
    Dragging: Cell<bool>,
    ViewSettings: Cell<Option<(i32,bool)>>,
    FormatInputPending: Cell<bool>,
    StyleRevision: Cell<Option<u64>>,
}
impl Drop for State { fn drop(&mut self) { unsafe { DeleteObject(self.Font); } } }

struct Apartment { _Owned: () }
impl Apartment {
    unsafe fn New() -> Result<Self> {
        use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let Result = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        if Result < 0 { return Err(format!("A native editing session requires a UI COM apartment ({Result:#x}).")); }
        Ok(Self { _Owned: () })
    }
}
impl Drop for Apartment { fn drop(&mut self) { unsafe { windows_sys::Win32::System::Com::CoUninitialize(); } } }
pub struct Session { pub Window: HWND, Cookie: usize, _Apartment: Apartment, _Thread: std::marker::PhantomData<Rc<()>> }
impl Drop for Session {
    fn drop(&mut self) { unsafe {
        let mut Data = 0;
        if self.Cookie == 0 || GetWindowSubclass(self.Window, Some(Callback), SubclassId, &mut Data) != 0 && Data == self.Cookie {
            DestroyWindow(self.Window);
        }
    } }
}

#[repr(C)] struct NativeRange { Start: i32, End: i32 }
#[repr(C)] struct TextRequest { Bytes: u32, Flags: u32, CodePage: u32, Default: *const u8, Used: *mut i32 }
#[repr(C)] struct LengthRequest { Flags: u32, CodePage: u32 }

unsafe fn Read(Window: HWND) -> Vec<u16> {
    let Request = LengthRequest { Flags: 2 | 8, CodePage: 1200 };
    let Length = SendMessageW(Window, WM_USER + 95, &Request as *const _ as usize, 0).max(0) as usize;
    let mut Text = vec![0; Length + 1];
    let Request = TextRequest { Bytes: (Text.len() * 2) as u32, Flags: 4, CodePage: 1200, Default: std::ptr::null(), Used: std::ptr::null_mut() };
    let Count = SendMessageW(Window, WM_USER + 94, &Request as *const _ as usize, Text.as_mut_ptr() as isize).max(0) as usize;
    Text.truncate(Count.min(Length)); Text
}
unsafe fn State(Window: HWND) -> Result<Rc<State>> {
    let mut Data = 0;
    if GetWindowSubclass(Window, Some(Callback), SubclassId, &mut Data) == 0 { return Err("The live editor is unavailable.".into()); }
    let Pointer = Data as *const State;
    Rc::increment_strong_count(Pointer); Ok(Rc::from_raw(Pointer))
}
fn Failure(Error: windows::core::Error) -> String { format!("Native formatting failed: {Error}") }

struct FormattingScope { State: Rc<State>, Window: HWND, Modified: LRESULT }
struct DisplayFreeze(Rc<State>);
impl DisplayFreeze {
    unsafe fn New(State: Rc<State>) -> Result<Self> { State.Document.Freeze().map_err(Failure)?; Ok(Self(State)) }
}
impl Drop for DisplayFreeze { fn drop(&mut self) { unsafe { if let Err(Error) = self.0.Document.Unfreeze() { *self.0.Error.borrow_mut() = Some(Failure(Error)); } } } }
impl FormattingScope {
    unsafe fn New(Window: HWND, State: Rc<State>) -> Result<Self> {
        if State.Composing.get() { return Err("Formatting is deferred until composition ends.".into()); }
        if State.Formatting.replace(true) { return Err("Formatting is already in progress.".into()); }
        if let Err(Error) = State.Document.Undo(tomSuspend.0) { State.Formatting.set(false); return Err(Failure(Error)); }
        if let Err(Error) = State.Document.Freeze() { let _ = State.Document.Undo(tomResume.0); State.Formatting.set(false); return Err(Failure(Error)); }
        Ok(Self { State, Window, Modified: SendMessageW(Window, EM_GETMODIFY, 0, 0) })
    }
}
impl Drop for FormattingScope {
    fn drop(&mut self) { unsafe {
        if let Err(Error) = self.State.Document.Unfreeze() { *self.State.Error.borrow_mut() = Some(Failure(Error)); }
        if let Err(Error) = self.State.Document.Undo(tomResume.0) { *self.State.Error.borrow_mut() = Some(Failure(Error)); }
        SendMessageW(self.Window, EM_SETMODIFY, self.Modified as usize, 0);
        self.State.Formatting.set(false);
        if self.State.FormatInputPending.replace(false) {
            if let Err(Error) = Capture(self.Window, &self.State) {
                *self.State.Error.borrow_mut() = Some(Error); SendMessageW(self.Window, 0x00CF, 1, 0);
            }
            PostMessageW(GetParent(self.Window), Changed, self.Window as usize, 0);
        }
    } }
}

impl Session {
    pub unsafe fn Create(Parent: HWND, Source: &[u16]) -> Result<Self> {
        if Source.len() > MaxUnits { return Err("This file is large. Use Source view for fast editing.".into()); }
        let Index = SourceViewIndex::New(Source)?;
        let ComApartment = Apartment::New()?;
        static Loaded: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*Loaded.get_or_init(|| !LoadLibraryExW(wide("msftedit.dll").as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32).is_null()) {
            return Err("Windows RichEdit is unavailable.".into());
        }
        let Window = CreateWindowExW(0, wide("RICHEDIT50W").as_ptr(), std::ptr::null(),
            WS_CHILD | WS_CLIPSIBLINGS | WS_VSCROLL | WS_HSCROLL | ES_MULTILINE as u32 | ES_WANTRETURN as u32 | ES_NOHIDESEL as u32,
            8, 44, 760, 240, Parent, 101usize as HMENU, GetModuleHandleW(std::ptr::null()), std::ptr::null());
        if Window.is_null() { return Err("Could not create the live editor.".into()); }
        let mut Owner = Self { Window, Cookie: 0, _Apartment: ComApartment, _Thread: std::marker::PhantomData };
        SendMessageW(Window, WM_USER + 82, 0, 0); // QckPad owns text undo, never RichEdit formatting undo.
        SendMessageW(Window, WM_USER + 53, 0, (MaxUnits * 2) as isize);
        SendMessageW(Window, WM_SETREDRAW, 0, 0);
        let Text: Vec<u16> = Index.Native.iter().copied().chain(Some(0)).collect();
        SendMessageW(Window, WM_SETTEXT, 0, Text.as_ptr() as isize);
        if Read(Window) != Index.Native { return Err("The live editor could not verify its text. Your source was retained.".into()); }
        let mut Ole: *mut core::ffi::c_void = std::ptr::null_mut();
        SendMessageW(Window, WM_USER + 60, 0, &mut Ole as *mut *mut core::ffi::c_void as isize);
        if Ole.is_null() { return Err("RichEdit text services are unavailable.".into()); }
        let Unknown = IUnknown::from_raw(Ole);
        let Document: ITextDocument = Unknown.cast().map_err(Failure)?;
        let Font = crate::theme::font("Consolas", 15, windows_sys::Win32::UI::HiDpi::GetDpiForWindow(Window).max(96));
        SendMessageW(Window, WM_SETFONT, Font as usize, 0);
        let mut History = undo::History::default(); History.reset();
        let State = Rc::new(State { Document, Model: RefCell::new(Model { Source: Source.to_vec(), Index, History: History.into() }),
            Formatting: Cell::new(false), Replaying: Cell::new(false), Composing: Cell::new(false),
            CompositionBefore: RefCell::new(None), CompositionStarts: Cell::new(0), CompositionEnds: Cell::new(0), Hidden: RefCell::new(Vec::new()), Error: RefCell::new(None), Font, Revision: Cell::new(0),
            Frame: RefCell::new(None), Face: RefCell::new("Consolas".into()), Points: Cell::new(11.25), BaseBold: Cell::new(false), BaseItalic: Cell::new(false), Appearance: Cell::new(None), SourceProxy: Cell::new(std::ptr::null_mut()), Dragging: Cell::new(false), ViewSettings: Cell::new(None), FormatInputPending: Cell::new(false), StyleRevision: Cell::new(None) });
        let Pointer = Rc::into_raw(State);
        if SetWindowSubclass(Window, Some(Callback), SubclassId, Pointer as usize) == 0 {
            DestroyWindow(Window); Owner.Window = std::ptr::null_mut(); drop(Rc::from_raw(Pointer));
            return Err("Could not attach native input tracking.".into());
        }
        Owner.Cookie = Pointer as usize;
        Owner.ApplyAppearance()?;
        SendMessageW(Window, EM_SETMODIFY, 0, 0);
        SendMessageW(Window, WM_SETREDRAW, 1, 0);
        ShowWindow(Window, SW_HIDE);
        Ok(Owner)
    }
    pub fn Source(&self) -> Result<Vec<u16>> { unsafe { Ok(State(self.Window)?.Model.borrow().Source.clone()) } }
    pub fn Revision(&self) -> u64 { unsafe { State(self.Window).map_or(0, |State| State.Revision.get()) } }
    pub fn HasPresentation(&self) -> bool { unsafe { State(self.Window).is_ok_and(|State| State.Frame.borrow().as_ref().is_some_and(|(Revision, _)| *Revision == State.Revision.get())) } }
    #[cfg(feature = "live-preview-prototype")]
    pub fn TestFlags(&self) -> usize { unsafe {
        State(self.Window).map_or(2, |State| usize::from(State.Composing.get()) | (usize::from(State.Error.borrow().is_some()) << 1)
            | (usize::from(self.Modified()) << 2) | (usize::from(self.HasPresentation() && State.StyleRevision.get() == Some(State.Revision.get())) << 3))
    } }
    pub fn Caret(&self) -> usize { unsafe {
        let Ok(State) = State(self.Window) else { return 0; };
        let Selection = SourceSelection(self.Window, &State);
        if State.Document.GetSelection().and_then(|Selection| Selection.GetFlags()).unwrap_or(0) & 1 != 0 { Selection.start } else { Selection.end }
    } }
    pub fn Statistics(&self) -> (usize,usize,usize,usize) { unsafe {
        let Ok(State) = State(self.Window) else { return (1,1,0,0); };
        let mut Native = NativeRange { Start: 0, End: 0 }; SendMessageW(self.Window, WM_USER + 52, 0, &mut Native as *mut _ as isize);
        let AtStart = State.Document.GetSelection().and_then(|Selection| Selection.GetFlags()).unwrap_or(0) & 1 != 0;
        let Model = State.Model.borrow();
        let Start = (Native.Start.max(0) as usize).min(Model.Index.Native.len()); let End = (Native.End.max(0) as usize).min(Model.Index.Native.len());
        let Caret = if AtStart { Start } else { End };
        let Line = Model.Index.Breaks.partition_point(|&At| At < Caret);
        let Begin = Line.checked_sub(1).map_or(0, |Line| Model.Index.Breaks[Line] + 1);
        (Line+1, Caret-Begin+1, End.saturating_sub(Start), Model.Index.Native.len())
    } }
    pub fn BindHistory(&self, History: undo::SharedHistory) -> Result<()> { unsafe { State(self.Window)?.Model.borrow_mut().History = History; Ok(()) } }
    pub fn BindSource(&self, Source: HWND) -> Result<()> { unsafe { State(self.Window)?.SourceProxy.set(Source); Ok(()) } }
    pub fn Configure(&self, Face: &str, Points: f32, Bold: bool, Italic: bool, Zoom: i32, Wrap: bool) -> Result<()> { unsafe {
        let State = State(self.Window)?;
        let NeedsAppearance = *State.Face.borrow() != Face || State.Points.get() != Points || State.BaseBold.get() != Bold || State.BaseItalic.get() != Italic || State.Appearance.get() != Some(DocumentAppearance::Current())
            || (self.HasPresentation() && State.StyleRevision.get() != Some(State.Revision.get()));
        if State.Composing.get() { return Ok(()); }
        *State.Face.borrow_mut() = Face.into(); State.Points.set(Points); State.BaseBold.set(Bold); State.BaseItalic.set(Italic);
        if State.ViewSettings.get() != Some((Zoom,Wrap)) {
            SendMessageW(self.Window, WM_USER + 225, Zoom as usize, 100);
            SendMessageW(self.Window, WM_USER + 72, 0, isize::from(!Wrap));
            State.ViewSettings.set(Some((Zoom,Wrap)));
        }
        if NeedsAppearance { PaintFrame(self.Window, &State)?; }
        Ok(())
    } }
    pub fn Present(&self, Revision: u64, Frame: crate::LiveMarkdown::Presentation) -> Result<()> { unsafe {
        let State = State(self.Window)?;
        if State.Revision.get() != Revision { return Ok(()); }
        *State.Frame.borrow_mut() = Some((Revision, std::sync::Arc::new(Frame)));
        State.StyleRevision.set(None);
        if !State.Composing.get() { PaintFrame(self.Window, &State)?; }
        Ok(())
    } }
    pub fn PauseFormatting(&self) -> Result<()> { unsafe {
        let State = State(self.Window)?; *State.Frame.borrow_mut() = None;
        if !State.Composing.get() { PaintFrame(self.Window, &State)?; } Ok(())
    } }
    /// Reflect an already-recorded source command without adding a second undo step.
    pub fn SyncSource(&self, Source: &[u16], Selection: Range<usize>) -> Result<()> { unsafe {
        let State = State(self.Window)?;
        if State.Composing.get() { return Err("Finish text input before changing the source.".into()); }
        let Before = State.Model.borrow().Source.clone();
        if let Some(Change) = undo::diff(&Before, Source) { Apply(self.Window, &State, &Change)?; }
        self.Select(Selection)
    } }
    pub fn Fault(&self) -> Option<String> { unsafe { State(self.Window).ok().and_then(|State| State.Error.borrow().clone()) } }
    pub fn Composing(&self) -> bool { unsafe { State(self.Window).is_ok_and(|State| State.Composing.get()) } }
    pub fn Modified(&self) -> bool { unsafe { State(self.Window).is_ok_and(|State| {
        let Model = State.Model.borrow();
        Model.History.Modified() || State.CompositionBefore.borrow().as_ref().is_some_and(|Before| *Before != Model.Source)
    }) } }
    pub fn Selection(&self) -> Result<Range<usize>> { unsafe {
        let State = State(self.Window)?;
        let mut Native = NativeRange { Start: 0, End: 0 };
        SendMessageW(self.Window, WM_USER + 52, 0, &mut Native as *mut _ as isize);
        let Model = State.Model.borrow();
        Ok(Model.Index.ToSource(Native.Start.max(0) as usize)..Model.Index.ToSource(Native.End.max(0) as usize))
    } }
    pub fn Select(&self, Selection: Range<usize>) -> Result<()> { unsafe {
        let State = State(self.Window)?;
        let (Start, End) = { let Model = State.Model.borrow();
            if Selection.start > Selection.end || Selection.end > Model.Source.len() { return Err("Selection is outside the source.".into()); }
            let SplitsSurrogate = |At: usize| At > 0 && At < Model.Source.len() && matches!(Model.Source[At - 1], 0xD800..=0xDBFF) && matches!(Model.Source[At], 0xDC00..=0xDFFF);
            if SplitsSurrogate(Selection.start) || SplitsSurrogate(Selection.end) { return Err("Selection would split a Unicode surrogate pair.".into()); }
            (Model.Index.ToNative(Selection.start, Affinity::Before), Model.Index.ToNative(Selection.end, if Selection.start == Selection.end { Affinity::Before } else { Affinity::After })) };
        let Native = NativeRange { Start: Start as i32, End: End as i32 };
        SendMessageW(self.Window, WM_USER + 55, 0, &Native as *const _ as isize);
        UpdateHidden(self.Window, &State)
    } }
    pub fn ApplyAppearance(&self) -> Result<()> { unsafe {
        let State = State(self.Window)?;
        let Appearance = DocumentAppearance::Current();
        let Length = State.Model.borrow().Index.Native.len();
        let _Scope = FormattingScope::New(self.Window, State.clone())?;
        SendMessageW(self.Window, WM_USER + 67, 0, Appearance.Background as isize);
        State.Document.Range(0, Length as i32).and_then(|Range| Range.GetFont()).and_then(|Font| Font.SetForeColor(Appearance.Roles[0] as i32)).map_err(Failure)
    } }
    pub fn Hide(&self, Source: Range<usize>) -> Result<()> { unsafe {
        let State = State(self.Window)?;
        if State.Composing.get() { return Err("Formatting is deferred until composition ends.".into()); }
        if DocumentAppearance::Current().HighContrast { return Err("Hidden syntax is disabled in high contrast.".into()); }
        let (Start, End) = { let Model = State.Model.borrow();
            if Source.start >= Source.end || Source.end > Model.Source.len() { return Err("Select a source range to hide.".into()); }
            (Model.Index.ToNative(Source.start, Affinity::Before), Model.Index.ToNative(Source.end, Affinity::After)) };
        let _Scope = FormattingScope::New(self.Window, State.clone())?;
        State.Document.Range(Start as i32, End as i32).and_then(|Range| Range.GetFont()).and_then(|Font| Font.SetHidden(-1)).map_err(Failure)?;
        State.Hidden.borrow_mut().push(Source); Ok(())
    } }
    pub fn Reveal(&self) -> Result<()> { unsafe { Reveal(self.Window, State(self.Window)?) } }
    pub fn Replace(&self, Selection: Range<usize>, Text: &[u16]) -> Result<()> { unsafe {
        let State = State(self.Window)?;
        if State.Composing.get() { return Err("Source commands wait until composition ends.".into()); }
        let Source = State.Model.borrow().Source.clone();
        if Selection.start > Selection.end || Selection.end > Source.len() { return Err("Edit is outside the source.".into()); }
        let SplitsSurrogate = |At: usize| At > 0 && At < Source.len() && matches!(Source[At - 1], 0xD800..=0xDBFF) && matches!(Source[At], 0xDC00..=0xDFFF);
        if SplitsSurrogate(Selection.start) || SplitsSurrogate(Selection.end) { return Err("Edit would split a Unicode surrogate pair.".into()); }
        if Source[Selection.clone()] == *Text { return Ok(()); }
        let Change = undo::Change { pos: Selection.start, removed: Source[Selection].to_vec(), inserted: Text.to_vec() };
        Apply(self.Window, &State, &Change)?;
        State.Model.borrow_mut().History.Record(Change); Ok(())
    } }
    pub fn Undo(&self, Redo: bool) -> Result<()> { unsafe {
        Undo(self.Window, &State(self.Window)?, Redo)
    } }
}

unsafe fn Undo(Window: HWND, State: &Rc<State>, Redo: bool) -> Result<()> {
    if State.Composing.get() { return Err("Undo waits until composition ends.".into()); }
    let mut History = State.Model.borrow().History.Snapshot();
    let Change = if Redo { History.pop_redo() } else { History.pop_undo() };
    if let Some(Change) = Change {
        let Inverse = undo::Change { pos: Change.pos, removed: Change.inserted, inserted: Change.removed };
        Apply(Window, State, &Inverse)?;
        if Redo { History.redone(Inverse); } else { History.undone(Inverse); }
        State.Model.borrow_mut().History.Restore(History);
    }
    Ok(())
}

unsafe fn Reveal(Window: HWND, State: Rc<State>) -> Result<()> {
    if State.Hidden.borrow().is_empty() { return Ok(()); }
    let Length = State.Model.borrow().Index.Native.len();
    let _Scope = FormattingScope::New(Window, State.clone())?;
    State.Document.Range(0, Length as i32).and_then(|Range| Range.GetFont()).and_then(|Font| Font.SetHidden(0)).map_err(Failure)?;
    State.Hidden.borrow_mut().clear(); Ok(())
}
// Keep inactive blocks stable while typing. Only the selected source lines need
// visible delimiters before an ordinary native edit or a new IME composition.
unsafe fn RevealInput(Window: HWND, State: &Rc<State>) -> Result<()> {
    if State.Hidden.borrow().is_empty() { return Ok(()); }
    let Selection = SourceSelection(Window, State);
    let (LineStart, LineEnd, Changes) = {
        let Model = State.Model.borrow();
        let Start = Model.Source[..Selection.start].iter().rposition(|&Unit| matches!(Unit,10|13)).map_or(0, |At| At+1);
        let End = Selection.end + Model.Source[Selection.end..].iter().position(|&Unit| matches!(Unit,10|13)).unwrap_or(Model.Source.len()-Selection.end);
        let Changes = State.Hidden.borrow().iter().filter(|Range| Range.start <= End && Range.end >= Start)
            .map(|Range| (Model.Index.ToNative(Range.start, Affinity::Before),Model.Index.ToNative(Range.end, Affinity::After))).collect::<Vec<_>>();
        (Start, End, Changes)
    };
    if Changes.is_empty() { return Ok(()); }
    let _Scope = FormattingScope::New(Window, State.clone())?;
    for (Start,End) in Changes { State.Document.Range(Start as i32,End as i32).and_then(|Range| Range.GetFont()).and_then(|Font| Font.SetHidden(0)).map_err(Failure)?; }
    State.Hidden.borrow_mut().retain(|Range| Range.start > LineEnd || Range.end < LineStart);
    Ok(())
}
unsafe fn Apply(Window: HWND, State: &Rc<State>, Change: &undo::Change) -> Result<()> {
    Reveal(Window, State.clone())?;
    let mut Source = State.Model.borrow().Source.clone();
    undo::apply(&mut Source, Change);
    let Index = SourceViewIndex::New(&Source)?;
    let Before = Read(Window);
    if let Some(Diff) = undo::diff(&Before, &Index.Native) {
        let (mut Start, mut End, mut NewEnd) = (Diff.pos, Diff.pos + Diff.removed.len(), Diff.pos + Diff.inserted.len());
        let SplitsPair = |Text: &[u16], At: usize| At > 0 && At < Text.len() && matches!(Text[At - 1], 0xD800..=0xDBFF) && matches!(Text[At], 0xDC00..=0xDFFF);
        while SplitsPair(&Before, Start) || SplitsPair(&Index.Native, Start) { Start -= 1; }
        while SplitsPair(&Before, End) || SplitsPair(&Index.Native, NewEnd) { End += 1; NewEnd += 1; }
        State.Replaying.set(true);
        let Selection = NativeRange { Start: Start as i32, End: End as i32 };
        SendMessageW(Window, WM_USER + 55, 0, &Selection as *const _ as isize);
        let Text: Vec<u16> = Index.Native[Start..NewEnd].iter().copied().chain(Some(0)).collect();
        SendMessageW(Window, EM_REPLACESEL, 0, Text.as_ptr() as isize);
        State.Replaying.set(false);
    }
    if Read(Window) != Index.Native {
        let Error = "The live edit could not be verified. Further edits are paused to protect your source.".to_string();
        *State.Error.borrow_mut() = Some(Error.clone()); SendMessageW(Window, 0x00CF, 1, 0); return Err(Error);
    }
    { let mut Model = State.Model.borrow_mut(); Model.Source = Source; Model.Index = Index; }
    State.Revision.set(State.Revision.get().wrapping_add(1));
    PostMessageW(GetParent(Window), Changed, Window as usize, 0); Ok(())
}
unsafe fn Capture(Window: HWND, State: &Rc<State>) -> Result<()> {
    if State.Formatting.get() || State.Replaying.get() { return Ok(()); }
    let Native = Read(Window);
    let Prepared = {
        let Model = State.Model.borrow();
        undo::diff(&Model.Index.Native, &Native).map(|Diff| {
        let Start = Model.Index.ToSource(Diff.pos);
        let End = Model.Index.ToSource(Diff.pos + Diff.removed.len());
        let Change = undo::Change { pos: Start, removed: Model.Source[Start..End].to_vec(), inserted: Model.Index.InsertedSource(&Diff.inserted) };
        let mut Source = Model.Source.clone(); undo::apply(&mut Source, &Change);
        (Change, Source)
        })
    };
    if let Some((Change, Source)) = Prepared {
        let Index = SourceViewIndex::New(&Source)?;
        if Index.Native != Native {
            if State.Composing.get() { return Err("Composition crossed an ambiguous newline boundary. Source snapshot retained.".into()); }
            Apply(Window, State, &Change)?;
        } else {
            // RichEdit moves surviving font ranges with the text. Keep their
            // canonical anchors current until the next parsed frame arrives.
            let End = Change.pos + Change.removed.len();
            State.Hidden.borrow_mut().retain_mut(|Range| {
                if Range.end <= Change.pos { return true; }
                if Range.start < End { return false; }
                Range.start = Range.start - Change.removed.len() + Change.inserted.len();
                Range.end = Range.end - Change.removed.len() + Change.inserted.len(); true
            });
            let mut Model = State.Model.borrow_mut(); Model.Source = Source; Model.Index = Index;
            State.Revision.set(State.Revision.get().wrapping_add(1));
        }
        if !State.Composing.get() { State.Model.borrow_mut().History.Record(Change); }
    }
    Ok(())
}

unsafe fn SourceSelection(Window: HWND, State: &Rc<State>) -> Range<usize> {
    let mut Native = NativeRange { Start: 0, End: 0 };
    SendMessageW(Window, WM_USER + 52, 0, &mut Native as *mut _ as isize);
    let Model = State.Model.borrow();
    Model.Index.ToSource(Native.Start.max(0) as usize)..Model.Index.ToSource(Native.End.max(0) as usize)
}
unsafe fn PaintFrame(Window: HWND, State: &Rc<State>) -> Result<()> {
    if State.Composing.get() || State.Dragging.get() { return Ok(()); }
    let Frame = State.Frame.borrow().as_ref().filter(|(Revision, _)| *Revision == State.Revision.get()).map(|(_, Frame)| Frame.clone());
    let TargetRevision = State.Revision.get();
    let (Length, Styles) = {
        let Model = State.Model.borrow();
        let Styles = Frame.as_ref().map_or_else(Vec::new, |Frame| Frame.Styles.iter().map(|(Range, Style)|
            ((Model.Index.ToNative(Range.start, Affinity::Before), Model.Index.ToNative(Range.end, Affinity::After)), *Style)).collect());
        (Model.Index.Native.len(), Styles)
    };
    let Appearance = DocumentAppearance::Current();
    let Face = windows::core::BSTR::from(State.Face.borrow().as_str());
    let CodeFace = windows::core::BSTR::from("Consolas");
    let _Display = DisplayFreeze::New(State.clone())?;
    let _Scope = FormattingScope::New(Window, State.clone())?;
    let Visible = GetWindowLongW(Window, GWL_STYLE) as u32 & WS_VISIBLE != 0;
    SendMessageW(Window, WM_SETREDRAW, 0, 0);
    let Painted = (|| -> windows::core::Result<()> {
        macro_rules! Set { ($Call:expr) => {{ if State.Composing.get() || State.FormatInputPending.get() { return Ok(()); } $Call?; }}; }
        let Font = State.Document.Range(0, Length as i32 + 1)?.GetFont()?;
        Set!(Font.SetHidden(0)); State.Hidden.borrow_mut().clear();
        Set!(Font.SetName(&Face)); Set!(Font.SetSize(State.Points.get()));
        Set!(Font.SetBold(if State.BaseBold.get() { -1 } else { 0 }));
        Set!(Font.SetItalic(if State.BaseItalic.get() { -1 } else { 0 }));
        Set!(Font.SetStrikeThrough(0)); Set!(Font.SetUnderline(0));
        Set!(Font.SetForeColor(Appearance.Roles[0] as i32)); Set!(Font.SetBackColor(Appearance.Background as i32));
        for ((Start, End), Style) in Styles {
            if State.Composing.get() { break; }
            let Font = State.Document.Range(Start as i32, End as i32)?.GetFont()?;
            Set!(Font.SetBold(if Style.Bold || State.BaseBold.get() { -1 } else { 0 }));
            Set!(Font.SetItalic(if Style.Italic || State.BaseItalic.get() { -1 } else { 0 }));
            Set!(Font.SetStrikeThrough(if Style.Strike { -1 } else { 0 }));
            Set!(Font.SetUnderline(i32::from(Style.Link)));
            Set!(Font.SetForeColor(Appearance.Roles[Style.Role as usize] as i32));
            if Style.Heading > 0 {
                let Scale = match Style.Heading { 1 => 1.4, 2 => 1.25, 3 => 1.1, _ => 1.0 };
                Set!(Font.SetSize(State.Points.get() * Scale));
            }
            if Style.Code { Set!(Font.SetName(&CodeFace)); Set!(Font.SetBackColor(Appearance.Reading().code_bg as i32)); }
        }
        Ok(())
    })();
    SendMessageW(Window, WM_USER + 67, 0, Appearance.Background as isize);
    SendMessageW(Window, WM_SETREDRAW, 1, 0);
    if !Visible { ShowWindow(Window, SW_HIDE); }
    InvalidateRect(Window, std::ptr::null(), 0);
    Painted.map_err(Failure)?;
    State.Appearance.set(Some(Appearance));
    let Interrupted = State.FormatInputPending.get() || State.Composing.get();
    drop(_Scope);
    if !Interrupted && State.Revision.get() == TargetRevision { State.StyleRevision.set(Some(TargetRevision)); }
    UpdateHidden(Window, State)?;
    PostMessageW(GetParent(Window), Changed, Window as usize, 0);
    Ok(())
}
unsafe fn UpdateHidden(Window: HWND, State: &Rc<State>) -> Result<()> {
    if State.Composing.get() || State.Dragging.get() || State.Formatting.get() || State.Replaying.get() { return Ok(()); }
    let Frame = State.Frame.borrow().as_ref().filter(|(Revision, _)| *Revision == State.Revision.get()).map(|(_, Frame)| Frame.clone());
    let Some(Frame) = Frame else { return Ok(()); };
    let Selection = SourceSelection(Window, State);
    let mut Active = Selection.clone();
    for Block in &Frame.Blocks {
        if Block.start <= Selection.end && Selection.start <= Block.end { Active.start = Active.start.min(Block.start); Active.end = Active.end.max(Block.end); }
    }
    let mut Hidden: Vec<Range<usize>> = if DocumentAppearance::Current().HighContrast { Vec::new() } else {
        Frame.Hidden.iter().filter(|Range| Range.end <= Active.start || Range.start >= Active.end).cloned().collect()
    };
    fn Normalize(mut Ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
        Ranges.sort_by_key(|Range| (Range.start, Range.end));
        let mut Merged: Vec<Range<usize>> = Vec::new();
        for Range in Ranges { if let Some(Last) = Merged.last_mut().filter(|Last| Last.end >= Range.start) { Last.end = Last.end.max(Range.end); } else { Merged.push(Range); } }
        Merged
    }
    Hidden = Normalize(Hidden);
    let Before = Normalize(State.Hidden.borrow().clone());
    if Before == Hidden { return Ok(()); }
    let Changes = {
        let Model = State.Model.borrow();
        Before.iter().filter(|Range| Hidden.binary_search_by_key(&(Range.start,Range.end), |Range| (Range.start,Range.end)).is_err()).map(|Range| (Range, 0))
            .chain(Hidden.iter().filter(|Range| Before.binary_search_by_key(&(Range.start,Range.end), |Range| (Range.start,Range.end)).is_err()).map(|Range| (Range, -1)))
            .map(|(Range, Value)| (Model.Index.ToNative(Range.start, Affinity::Before), Model.Index.ToNative(Range.end, Affinity::After), Value)).collect::<Vec<_>>()
    };
    let _Scope = FormattingScope::New(Window, State.clone())?;
    for (Start, End, Value) in Changes { State.Document.Range(Start as i32, End as i32).and_then(|Range| Range.GetFont()).and_then(|Font| Font.SetHidden(Value)).map_err(Failure)?; }
    *State.Hidden.borrow_mut() = Hidden; Ok(())
}
unsafe fn Handle(Window: HWND, Message: u32, WParam: WPARAM, LParam: LPARAM, State: &Rc<State>) -> Result<LRESULT> {
    if State.Replaying.get() { return Ok(DefSubclassProc(Window, Message, WParam, LParam)); }
    if State.Formatting.get() {
        if matches!(Message, 0x010D..=0x010F | 0x0286) { State.FormatInputPending.set(true); }
        else { return Ok(DefSubclassProc(Window, Message, WParam, LParam)); }
    }
    if Message == WM_LBUTTONDOWN { State.Dragging.set(true); }
    if matches!(Message, WM_LBUTTONUP | WM_CAPTURECHANGED) { State.Dragging.set(false); }
    if !State.SourceProxy.get().is_null() && matches!(Message, WM_COPY | WM_CUT | WM_PASTE | WM_CLEAR) {
        let Command = match Message { WM_COPY => 18, WM_CUT => 17, WM_PASTE => 19, _ => 20 };
        SendMessageW(GetParent(Window), WM_COMMAND, Command, 0); return Ok(0);
    }
    if Message == WM_UNDO && State.Composing.get() { return Ok(0); }
    if Message == WM_UNDO { Undo(Window, State, false)?; return Ok(0); }
    if Message == WM_KEYDOWN && windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) < 0 && matches!(WParam, 0x5A | 0x59) {
        if State.Composing.get() { return Ok(0); }
        Undo(Window, State, WParam == 0x59)?; return Ok(0);
    }
    if Message == WM_KEYDOWN && windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) < 0 && matches!(WParam, 0x56 | 0x58) {
        return Ok(SendMessageW(Window, if WParam == 0x56 { WM_PASTE } else { WM_CUT }, 0, 0));
    }
    if Message == WM_SETTEXT || matches!(Message, 1097 | 1108 | 1121) {
        return Err("This operation must use the source editor's checked commands.".into());
    }
    if Message == 0x010D && !State.Composing.get() { // WM_IME_STARTCOMPOSITION
        State.CompositionStarts.set(State.CompositionStarts.get().saturating_add(1));
        if !State.Formatting.get() { RevealInput(Window, State)?; }
        *State.CompositionBefore.borrow_mut() = Some(State.Model.borrow().Source.clone());
        State.Model.borrow_mut().History.Seal(); State.Composing.set(true);
    }
    let Mutates = matches!(Message, WM_CHAR | WM_PASTE | WM_CUT | WM_CLEAR | EM_REPLACESEL | 0x010E | 0x010F | 0x0286)
        || Message == WM_KEYDOWN && matches!(WParam, 8 | 9 | 13 | 46);
    if Mutates && !State.Composing.get() { RevealInput(Window, State)?; }
    let Result = if Message == WM_PASTE { SendMessageW(Window, WM_USER + 64, 13, 0) } else { DefSubclassProc(Window, Message, WParam, LParam) };
    if Mutates { Capture(Window, State)?; }
    if Message == 0x010E {
        State.CompositionEnds.set(State.CompositionEnds.get().saturating_add(1));
        State.Composing.set(false);
        if let Some(Before) = State.CompositionBefore.borrow_mut().take() {
            let Change = undo::diff(&Before, &State.Model.borrow().Source);
            if let Some(Change) = Change { State.Model.borrow_mut().History.Record(Change); }
        }
    }
    if Mutates || matches!(Message, 0x010D | WM_KEYUP | WM_LBUTTONUP) { PostMessageW(GetParent(Window), Changed, Window as usize, 0); }
    if matches!(Message, WM_KEYUP | WM_LBUTTONUP) { let Caret = SourceSelection(Window, State).start; State.Model.borrow_mut().History.CaretMoved(Caret); }
    if Message == WM_LBUTTONUP && !State.SourceProxy.get().is_null() && windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) < 0 {
        let Point = POINT { x: (LParam as u32 & 0xFFFF) as i16 as i32, y: ((LParam as u32 >> 16) & 0xFFFF) as i16 as i32 };
        let Native = SendMessageW(Window, EM_CHARFROMPOS, 0, &Point as *const _ as isize);
        if Native >= 0 {
            let Source = State.Model.borrow().Index.ToSource(Native as usize);
            let Link = State.Frame.borrow().as_ref().filter(|(Revision, _)| *Revision == State.Revision.get())
                .and_then(|(_, Frame)| Frame.Links.iter().find(|(Range, _)| Range.contains(&Source)).map(|(_, Url)| Url.clone()));
            if let Some(Link) = Link { PostMessageW(GetParent(Window), WM_APP+3, 0, Box::into_raw(Box::new(Link)) as isize); }
        }
    }
    if matches!(Message, WM_KEYUP | WM_LBUTTONUP | WM_CAPTURECHANGED) { UpdateHidden(Window, State)?; }
    Ok(Result)
}
unsafe extern "system" fn Callback(Window: HWND, Message: u32, WParam: WPARAM, LParam: LPARAM, _: usize, Data: usize) -> LRESULT {
    let Pointer = Data as *const State;
    Rc::increment_strong_count(Pointer); let State = Rc::from_raw(Pointer);
    if Message == WM_NCDESTROY {
        RemoveWindowSubclass(Window, Some(Callback), SubclassId);
        let Result = DefSubclassProc(Window, Message, WParam, LParam);
        drop(Rc::from_raw(Pointer)); return Result;
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Handle(Window, Message, WParam, LParam, &State))) {
        Ok(Ok(Result)) => Result,
        Result => {
            *State.Error.borrow_mut() = Some(match Result { Ok(Err(Error)) => Error, _ => "The live editor encountered an error. Further edits are paused to protect your source.".into() });
            SendMessageW(Window, 0x00CF, 1, 0); // Stop native edits after a failed source check.
            PostMessageW(GetParent(Window), Changed, 0, 0); 0
        }
    }
}

#[cfg(feature = "live-preview-prototype")]
pub fn Run() { unsafe { RunWindow(); } }

#[cfg(feature = "live-preview-prototype")]
struct ProbeUi { Session: Session, Source: HWND, Status: HWND, Font: HFONT }
#[cfg(feature = "live-preview-prototype")]
impl Drop for ProbeUi { fn drop(&mut self) { unsafe { DeleteObject(self.Font); } } }

#[cfg(feature = "live-preview-prototype")]
unsafe fn RunWindow() {
    use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    crate::theme::set_app_dark(true);
    let Class = wide("QckPadLivePrototype");
    let Wc = WNDCLASSW { lpfnWndProc: Some(ProbeCallback), lpszClassName: Class.as_ptr(),
        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW), hInstance: GetModuleHandleW(std::ptr::null()), ..std::mem::zeroed() };
    RegisterClassW(&Wc);
    let Parent = CreateWindowExW(0, Class.as_ptr(), wide("QckPad Live Preview Prototype").as_ptr(), WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT, CW_USEDEFAULT, 900, 680, std::ptr::null_mut(), std::ptr::null_mut(), Wc.hInstance, std::ptr::null());
    if Parent.is_null() { CoUninitialize(); return; }
    crate::theme::apply_window(Parent);
    let Sample: Vec<u16> = "# Native prototype\r\n\r\nSelect **markers** and choose Hide selection.\nEdit here: 日本語 😀\r\n".encode_utf16().collect();
    match Session::Create(Parent, &Sample) {
        Ok(Session) => {
            ShowWindow(Session.Window, SW_SHOWNA);
            for (Id, Label) in [(2, "Hide selection"), (3, "Reveal all"), (4, "Undo"), (5, "Redo")] {
                CreateWindowExW(0, wide("BUTTON").as_ptr(), wide(Label).as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                    8 + (Id - 2) * 135, 6, 125, 30, Parent, Id as HMENU, Wc.hInstance, std::ptr::null());
            }
            let Source = CreateWindowExW(0, wide("EDIT").as_ptr(), std::ptr::null(), WS_CHILD | WS_VISIBLE | WS_VSCROLL | ES_MULTILINE as u32 | ES_READONLY as u32,
                8, 326, 860, 230, Parent, 102usize as HMENU, Wc.hInstance, std::ptr::null());
            SendMessageW(Source, 0x150A, 3, 3); // Preserve and display all existing source newline forms.
            SendMessageW(Source, 0x150C, 0, 0);
            crate::theme::apply_control(Source, "DarkMode_Explorer");
            let Status = CreateWindowExW(0, wide("STATIC").as_ptr(), std::ptr::null(), WS_CHILD | WS_VISIBLE,
                8, 566, 860, 45, Parent, 103usize as HMENU, Wc.hInstance, std::ptr::null());
            let Font = crate::theme::font("Consolas", 15, windows_sys::Win32::UI::HiDpi::GetDpiForWindow(Parent).max(96));
            let Ui = Box::new(ProbeUi { Session, Source, Status, Font });
            SendMessageW(Source, WM_SETFONT, Font as usize, 0);
            SetWindowLongPtrW(Parent, GWLP_USERDATA, Box::into_raw(Ui) as isize);
            SendMessageW(Parent, Changed, 0, 0);
            ShowWindow(Parent, SW_SHOWDEFAULT);
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(GetDlgItem(Parent, 101));
            let mut Message: MSG = std::mem::zeroed();
            while GetMessageW(&mut Message, std::ptr::null_mut(), 0, 0) > 0 { TranslateMessage(&Message); DispatchMessageW(&Message); }
        }
        Err(Error) => { SetWindowTextW(Parent, wide(&format!("QckPad prototype: {Error}")).as_ptr()); DestroyWindow(Parent); }
    }
    CoUninitialize();
}

#[cfg(feature = "live-preview-prototype")]
unsafe extern "system" fn ProbeCallback(Window: HWND, Message: u32, WParam: WPARAM, LParam: LPARAM) -> LRESULT {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ProbeMessage(Window, Message, WParam, LParam))).unwrap_or_else(|_| {
        PostQuitMessage(1); 0
    })
}

#[cfg(feature = "live-preview-prototype")]
unsafe fn ProbeMessage(Window: HWND, Message: u32, WParam: WPARAM, LParam: LPARAM) -> LRESULT {
    if matches!(Message, WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN) {
        if GetDlgCtrlID(LParam as HWND) == 102 {
            let Appearance = DocumentAppearance::Current();
            SetBkColor(WParam as HDC, Appearance.Background); SetTextColor(WParam as HDC, Appearance.Roles[0]);
            SetDCBrushColor(WParam as HDC, Appearance.Background); return GetStockObject(DC_BRUSH) as isize;
        }
        if let Some(Brush) = crate::theme::dialog_ctlcolor(Message, WParam as HDC) { return Brush; }
    }
    if Message == WM_ERASEBKGND {
        let mut Rect: RECT = std::mem::zeroed(); GetClientRect(Window, &mut Rect);
        crate::theme::fill(WParam as HDC, &Rect, DocumentAppearance::Current().Background); return 1;
    }
    if Message == WM_DESTROY { PostQuitMessage(0); }
    if Message == WM_NCDESTROY {
        let Pointer = SetWindowLongPtrW(Window, GWLP_USERDATA, 0) as *mut ProbeUi;
        if !Pointer.is_null() { drop(Box::from_raw(Pointer)); }
        return DefWindowProcW(Window, Message, WParam, LParam);
    }
    let Pointer = GetWindowLongPtrW(Window, GWLP_USERDATA) as *const ProbeUi;
    if !Pointer.is_null() {
        let Ui = &*Pointer;
        if Message == WM_SETFOCUS {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(Ui.Session.Window); return 0;
        }
        if Message == WM_SIZE {
            let mut Rect: RECT = std::mem::zeroed(); GetClientRect(Window, &mut Rect);
            let Width = (Rect.right - 16).max(100); let Height = ((Rect.bottom - 120) / 2).max(50);
            MoveWindow(Ui.Session.Window, 8, 44, Width, Height, 1);
            MoveWindow(Ui.Source, 8, Height + 58, Width, Height, 1);
            MoveWindow(Ui.Status, 8, Height * 2 + 68, Width, 45, 1);
        }
        if Message == WM_COMMAND && (WParam >> 16) & 0xFFFF == 0 && matches!(WParam & 0xFFFF, 2..=5) {
            let Result = match WParam & 0xFFFF {
                2 => Ui.Session.Selection().and_then(|Range| Ui.Session.Hide(Range)),
                3 => Ui.Session.Reveal(), 4 => Ui.Session.Undo(false), 5 => Ui.Session.Undo(true), _ => Ok(()),
            };
            if let Err(Error) = Result { SetWindowTextW(Ui.Status, wide(&Error).as_ptr()); return 0; }
            PostMessageW(Window, Changed, 0, 0);
        }
        if Message == Changed {
            if let Ok(Source) = Ui.Session.Source() { SetWindowTextW(Ui.Source, wide(&String::from_utf16_lossy(&Source)).as_ptr()); }
            let Status = Ui.Session.Fault().unwrap_or_else(|| {
                let State = State(Ui.Session.Window).ok();
                format!("Modified: {}. Composition: {}. Starts: {}. Ends: {}. No files are opened or saved.", Ui.Session.Modified(), Ui.Session.Composing(), State.as_ref().map_or(0, |State| State.CompositionStarts.get()), State.as_ref().map_or(0, |State| State.CompositionEnds.get()))
            });
            SetWindowTextW(Ui.Status, wide(&Status).as_ptr()); return 0;
        }
    }
    DefWindowProcW(Window, Message, WParam, LParam)
}


#[cfg(test)]
mod Tests {
    use super::*;
    fn Text(Value: &str) -> Vec<u16> { Value.encode_utf16().collect() }
    #[test]
    fn IndexPreservesEveryNativeBoundaryAndCrLfAffinity() {
        for Size in 0..300 {
            let Source = Text(&"a\r\n日本語\n😀\rcombining e\u{301}\r\n".repeat(20))[..Size].to_vec();
            let Index = SourceViewIndex::New(&Source).unwrap();
            for At in 0..=Index.Native.len() {
                let Canonical = Index.ToSource(At);
                assert_eq!(Index.ToNative(Canonical, Affinity::Before), At);
                assert_eq!(Index.ToNative(Canonical, Affinity::After), At);
            }
            for &(Source, Native) in &Index.Collapsed {
                assert_eq!(Index.ToNative(Source + 1, Affinity::Before), Native);
                assert_eq!(Index.ToNative(Source + 1, Affinity::After), Native + 1);
            }
        }
    }
    pub(super) struct Fixture { pub(super) Session: Session, Parent: HWND }
    impl Fixture {
        pub(super) unsafe fn New(Source: &str) -> Self {
            let Parent = CreateWindowExW(0, wide("STATIC").as_ptr(), std::ptr::null(), WS_POPUP, 0, 0, 800, 600,
                std::ptr::null_mut(), std::ptr::null_mut(), GetModuleHandleW(std::ptr::null()), std::ptr::null());
            let Session = Session::Create(Parent, &Text(Source)).unwrap(); Self { Session, Parent }
        }
    }
    impl Drop for Fixture { fn drop(&mut self) { unsafe { DestroyWindow(self.Parent); } } }
    #[test]
    #[ignore = "isolated native prototype gate"]
    fn NativeSourceAndFormattingMatrix() { unsafe {
        for Source in ["", "**bold**", "# Heading\r\nA **bold** word\r\n", "one\ntwo\n", "one\r\ntwo\nthree\rfour\r\n", "日本語 😀 e\u{301} אבג\r\n", "last\n\n\n"] {
            let Fixture = Fixture::New(Source); let Session = &Fixture.Session;
            let (mut ApartmentType, mut Qualifier) = (0, 0);
            assert_eq!(windows_sys::Win32::System::Com::CoGetApartmentType(&mut ApartmentType, &mut Qualifier), 0);
            assert!(matches!(ApartmentType, windows_sys::Win32::System::Com::APTTYPE_STA | windows_sys::Win32::System::Com::APTTYPE_MAINSTA));
            let Expected = Text(Source);
            if !Expected.is_empty() { Session.Select(0..1).unwrap(); }
            let Selection = Session.Selection().unwrap();
            if Expected.len() >= 2 { Session.Hide(0..1).unwrap(); }
            assert_eq!(Read(Session.Window), SourceViewIndex::New(&Expected).unwrap().Native);
            assert_eq!(Session.Source().unwrap(), Expected);
            assert!(!Session.Modified());
            assert_eq!(Session.Selection().unwrap(), Selection);
            assert_eq!(SendMessageW(Session.Window, EM_GETMODIFY, 0, 0), 0);
            for _ in 0..100 { Session.ApplyAppearance().unwrap(); Session.Reveal().unwrap(); }
            assert_eq!(Session.Source().unwrap(), Expected);
            assert!(!State(Session.Window).unwrap().Model.borrow().History.CanUndo());
            assert_eq!(Session.Fault(), None);
        }
    } }
    #[test]
    #[ignore = "isolated native prototype gate"]
    fn NativeCursorAndGeometryMatrix() { unsafe {
        println!("[QckPad:NativeGate] ASCII geometry round trips");
        let Fixture = Fixture::New("ab **word** cd\r\n日本語 😀\nlast"); let Session = &Fixture.Session;
        for At in 0..=13 {
            Session.Select(At..At).unwrap(); assert_eq!(Session.Selection().unwrap(), At..At);
            let State = State(Session.Window).unwrap();
            let Native = State.Model.borrow().Index.ToNative(At, Affinity::Before);
            let mut Point: POINT = std::mem::zeroed();
            SendMessageW(Session.Window, EM_POSFROMCHAR, &mut Point as *mut _ as usize, Native as isize);
            let Hit = SendMessageW(Session.Window, EM_CHARFROMPOS, 0, &Point as *const _ as isize) as usize;
            assert_eq!(Hit, Native, "point/character round trip at {At}");
        }
        println!("[QckPad:NativeGate] Hidden layout and boundary selections");
        Session.Hide(3..5).unwrap(); Session.Hide(9..11).unwrap();
        let mut Opening: POINT = std::mem::zeroed(); let mut Content: POINT = std::mem::zeroed();
        SendMessageW(Session.Window, EM_POSFROMCHAR, &mut Opening as *mut _ as usize, 3);
        SendMessageW(Session.Window, EM_POSFROMCHAR, &mut Content as *mut _ as usize, 5);
        assert_eq!((Opening.x, Opening.y), (Content.x, Content.y), "hidden syntax must occupy no layout width");
        for At in [3, 5, 9, 11] { Session.Select(At..At).unwrap(); assert_eq!(Session.Selection().unwrap(), At..At); }
        println!("[QckPad:NativeGate] Native input beside hidden delimiters");
        Session.Select(5..5).unwrap(); SendMessageW(Session.Window, WM_CHAR, 'X' as usize, 1);
        assert_eq!(Session.Source().unwrap(), Text("ab **Xword** cd\r\n日本語 😀\nlast"));
        assert!(State(Session.Window).unwrap().Hidden.borrow().is_empty());
        assert_eq!(Session.Fault(), None);
        println!("[QckPad:NativeGate] Unicode selections");
        let Source = Session.Source().unwrap();
        for At in 0..=Source.len() {
            let InsideCrLf = At > 0 && Source.get(At - 1) == Some(&13) && Source.get(At) == Some(&10);
            let InsideSurrogate = At > 0 && Source.get(At - 1).is_some_and(|Unit| matches!(Unit, 0xD800..=0xDBFF))
                && Source.get(At).is_some_and(|Unit| matches!(Unit, 0xDC00..=0xDFFF));
            if InsideSurrogate { assert!(Session.Select(At..At).is_err()); }
            else if !InsideCrLf { Session.Select(At..At).unwrap(); assert_eq!(Session.Selection().unwrap(), At..At); }
        }
        println!("[QckPad:NativeGate] Emoji deletion and undo");
        let Unicode = Fixture::New("A\r\n😀B\n");
        println!("[QckPad:NativeGate] Emoji fixture initialized");
        assert!(Unicode.Session.Select(4..4).is_err());
        assert!(Unicode.Session.Replace(4..5, &Text("bad")).is_err());
        println!("[QckPad:NativeGate] Splitting surrogate selections rejected");
        Unicode.Session.Select(5..5).unwrap(); SendMessageW(Unicode.Session.Window, WM_KEYDOWN, 8, 1);
        println!("[QckPad:NativeGate] Native emoji backspace completed");
        assert_eq!(Unicode.Session.Source().unwrap(), Text("A\r\nB\n"));
        Unicode.Session.Undo(false).unwrap(); assert_eq!(Unicode.Session.Source().unwrap(), Text("A\r\n😀B\n"));
        println!("[QckPad:NativeGate] Native emoji undo completed");
    } }
    #[test]
    #[ignore = "isolated native prototype gate"]
    fn NativeUndoAndExactNewlines() { unsafe {
        let Fixture = Fixture::New("a\r\nb\nc\rd\r\n"); let Session = &Fixture.Session;
        let Before = Session.Source().unwrap();
        Session.Replace(3..4, &Text("日本\nnew")).unwrap();
        let After = Text("a\r\n日本\nnew\nc\rd\r\n");
        assert_eq!(Session.Source().unwrap(), After);
        Session.Hide(0..1).unwrap(); Session.ApplyAppearance().unwrap();
        Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), Before); assert!(!Session.Modified());
        Session.Undo(true).unwrap(); assert_eq!(Session.Source().unwrap(), After);
        Session.Select(1..1).unwrap(); SendMessageW(Session.Window, WM_KEYDOWN, 13, 1);
        assert!(Session.Source().unwrap().starts_with(&Text("a\r\n\r\n")), "{:?}; {:?}", Session.Source(), Session.Fault());
        Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), After);
        assert_eq!(Session.Fault(), None);
    } }
    #[test]
    #[ignore = "isolated native prototype gate; synthetic composition notifications"]
    fn CompositionBoundariesAndCancelAreSourceTransactions() { unsafe {
        let Fixture = Fixture::New("before **middle** after\n次"); let Session = &Fixture.Session;
        let Before = Session.Source().unwrap(); Session.Hide(7..9).unwrap(); Session.Select(9..9).unwrap();
        SendMessageW(Session.Window, 0x010D, 0, 0);
        assert!(Session.Composing()); assert!(Session.Hide(0..1).is_err()); assert!(Session.Undo(false).is_err());
        assert!(Session.Hide(0..0).unwrap_err().contains("composition"));
        // This injects result text at the native API boundary, not through a real IME.
        SendMessageW(Session.Window, EM_REPLACESEL, 0, wide("日本語").as_ptr() as isize);
        assert!(!State(Session.Window).unwrap().Model.borrow().History.Modified());
        assert!(Session.Modified());
        assert_eq!(Session.Source().unwrap(), Text("before **日本語middle** after\n次"));
        SendMessageW(Session.Window, 0x010E, 0, 0);
        assert!(!Session.Composing()); Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), Before);
        SendMessageW(Session.Window, 0x010D, 0, 0);
        Session.Select(0..0).unwrap(); SendMessageW(Session.Window, EM_REPLACESEL, 0, wide("字").as_ptr() as isize);
        Session.Select(0..1).unwrap(); SendMessageW(Session.Window, EM_REPLACESEL, 0, wide("").as_ptr() as isize);
        SendMessageW(Session.Window, 0x010E, 0, 0);
        assert_eq!(Session.Source().unwrap(), Before); assert!(!Session.Modified()); assert_eq!(Session.Fault(), None);
    } }
    #[test]
    #[ignore = "isolated native prototype gate"]
    fn RejectedSourceEditsPreserveUndoAndText() { unsafe {
        let Fixture = Fixture::New("original\r\n"); let Session = &Fixture.Session;
        let Before = Session.Source().unwrap();
        assert!(Session.Replace(0..1, &[0]).is_err());
        assert!(Session.Replace(999..1000, &Text("bad")).is_err());
        assert_eq!(Session.Source().unwrap(), Before);
        assert_eq!(Read(Session.Window), SourceViewIndex::New(&Before).unwrap().Native);
        assert!(!Session.Modified());
        assert!(!State(Session.Window).unwrap().Model.borrow().History.CanUndo());
        Session.Replace(0..1, &Text("o")).unwrap(); assert!(!Session.Modified());
    } }

    #[test]
    #[ignore = "isolated native prototype gate"]
    fn HiddenBoundariesDoNotDeleteWholeFormattedRegions() { unsafe {
        let Fixture = Fixture::New("ab **word** cd"); let Session = &Fixture.Session;
        let Original = Session.Source().unwrap();
        Session.Hide(3..5).unwrap(); Session.Hide(9..11).unwrap(); Session.Select(5..5).unwrap();
        SendMessageW(Session.Window, WM_KEYDOWN, 8, 1);
        assert_eq!(Session.Source().unwrap(), Text("ab *word** cd"));
        Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), Original);
        Session.Hide(3..5).unwrap(); Session.Hide(9..11).unwrap(); Session.Select(9..9).unwrap();
        SendMessageW(Session.Window, WM_KEYDOWN, 46, 1);
        assert_eq!(Session.Source().unwrap(), Text("ab **word* cd"));
        Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), Original);
        assert_eq!(Session.Fault(), None);
    } }

    #[test]
    #[ignore = "isolated native prototype gate"]
    fn NewlineAdjacencyAndEmojiReplacementRemainExact() { unsafe {
        let Fixture = Fixture::New("\rX\n😀"); let Session = &Fixture.Session;
        let Original = Session.Source().unwrap();
        Session.Select(1..2).unwrap(); SendMessageW(Session.Window, WM_KEYDOWN, 46, 1);
        assert_eq!(Session.Source().unwrap(), Text("\r\n😀"));
        assert_eq!(Read(Session.Window), Text("\r😀"));
        Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), Original);
        Session.Replace(3..5, &Text("😁")).unwrap();
        assert_eq!(Session.Source().unwrap(), Text("\rX\n😁"));
        Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), Original);
        Session.Replace(0..1, &Text("\r\n")).unwrap();
        assert_eq!(Session.Source().unwrap(), Text("\r\nX\n😀"));
        assert_eq!(Read(Session.Window), SourceViewIndex::New(&Original).unwrap().Native);
        Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), Original);
        assert_eq!(Session.Fault(), None);
    } }

    #[test]
    #[ignore = "isolated native live formatting gate"]
    fn LivePresentationPreservesSourceAndSharedHistory() { unsafe {
        let Source = "# Heading 日本語 😀\r\n\r\nSome **bold** and *italic* and `code`.\r\n\r\nplain";
        let Original = Text(Source);
        let Fixture = Fixture::New(Source); let Session = &Fixture.Session;
        let mut History = undo::History::default(); History.reset();
        let mut Shared: undo::SharedHistory = History.into(); Session.BindHistory(Shared.clone()).unwrap();
        Session.Select(Original.len()..Original.len()).unwrap();
        Session.Present(Session.Revision(), crate::LiveMarkdown::Parse(&Original, || false).unwrap()).unwrap();
        let State = State(Session.Window).unwrap();
        let FontAt = |Needle: &str| {
            let Start = Source[..Source.find(Needle).unwrap()].encode_utf16().count();
            let Native = State.Model.borrow().Index.ToNative(Start, Affinity::Before) as i32;
            State.Document.Range(Native,Native+1).unwrap().GetFont().unwrap()
        };
        assert_eq!(FontAt("bold").GetBold().unwrap(), -1);
        assert_eq!(FontAt("italic").GetItalic().unwrap(), -1);
        assert_eq!(FontAt("bold").GetForeColor().unwrap() as u32, DocumentAppearance::Current().Roles[crate::syntax::VARIABLE as usize]);
        assert!(FontAt("Heading").GetSize().unwrap() > FontAt("plain").GetSize().unwrap());
        assert_eq!(State.Document.Range(0,1).unwrap().GetFont().unwrap().GetHidden().unwrap(), -1);
        Session.Select(0..0).unwrap();
        assert_eq!(State.Document.Range(0,1).unwrap().GetFont().unwrap().GetHidden().unwrap(), 0);
        assert_eq!(Session.Source().unwrap(), Original); assert!(!Session.Modified()); assert!(!Shared.CanUndo());
        assert_eq!(SendMessageW(Session.Window, EM_GETMODIFY,0,0), 0);
        Session.Replace(0..0, &Text("X")).unwrap(); assert!(Shared.CanUndo());
        Shared.MarkSaved(); assert!(!Session.Modified());
        Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), Original); assert!(Shared.Modified());
        assert_eq!(Session.Fault(), None);
        Session.Select(Original.len()..Original.len()).unwrap();
        Session.Present(Session.Revision(), crate::LiveMarkdown::Parse(&Original, || false).unwrap()).unwrap();
        for _ in 0..3 { SendMessageW(Session.Window, WM_CHAR,b'x' as usize,1); }
        assert_eq!(State.Document.Range(0,1).unwrap().GetFont().unwrap().GetHidden().unwrap(), -1, "typing must not reveal unrelated blocks while the parser is pending");
        assert_eq!(Session.Source().unwrap(), Text(&format!("{Source}xxx")));
        Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), Original);
        assert_eq!(Session.Fault(), None);
        Session.Present(Session.Revision(), crate::LiveMarkdown::Parse(&Original, || false).unwrap()).unwrap();
        Session.Select(0..0).unwrap();
        for _ in 0..3 { SendMessageW(Session.Window, WM_CHAR,b'x' as usize,1); }
        let Current = Session.Source().unwrap();
        for Range in State.Hidden.borrow().iter() {
            let Marker = String::from_utf16_lossy(&Current[Range.clone()]);
            assert!(matches!(Marker.as_str(), "**" | "*" | "`"), "hidden anchors must follow edits before later blocks: {Marker:?}");
        }
        Session.Undo(false).unwrap(); assert_eq!(Session.Source().unwrap(), Original);
        assert_eq!(Session.Fault(), None);
    } }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod Bench {
    use super::*;
    #[test]
    #[ignore = "isolated native formatting and input timing report"]
    fn NativeLiveTimingReport() { unsafe {
        for Repeats in [20,200,700] {
            let Source = "# Heading\r\n\r\nSome **bold** and `code`.\r\n\r\n".repeat(Repeats);
            let Fixture = Tests::Fixture::New(&Source); let Session = &Fixture.Session;
            let Units: Vec<u16> = Source.encode_utf16().collect();
            Session.Select(Units.len()..Units.len()).unwrap();
            let Frame = crate::LiveMarkdown::Parse(&Units, || false).unwrap();
            let Styles = Frame.Styles.len(); let Hidden = Frame.Hidden.len();
            let Clock = std::time::Instant::now(); Session.Present(Session.Revision(), Frame).unwrap();
            let FormatMs = Clock.elapsed().as_secs_f64()*1000.0;
            let Clock = std::time::Instant::now();
            for Position in [0,Units.len()/2,Units.len(),0] { Session.Select(Position..Position).unwrap(); }
            let NavigationMs = Clock.elapsed().as_secs_f64()*250.0;
            Session.Select(Units.len()..Units.len()).unwrap();
            let mut Input = Vec::new();
            for _ in 0..24 {
                let Clock = std::time::Instant::now(); SendMessageW(Session.Window, WM_CHAR, b'x' as usize,1);
                Input.push(Clock.elapsed().as_secs_f64()*1000.0);
            }
            Input.sort_by(f64::total_cmp);
            println!("[QckPad:LivePerf] {{\"Units\":{},\"Styles\":{Styles},\"Hidden\":{Hidden},\"FormatMs\":{FormatMs},\"NavigationMeanMs\":{NavigationMs},\"InputMedianMs\":{},\"InputP95Ms\":{}}}", Units.len(), Input[12],Input[22]);
            assert_eq!(Session.Source().unwrap().len(), Units.len()+24); assert_eq!(Session.Fault(), None);
        }
    } }
}
