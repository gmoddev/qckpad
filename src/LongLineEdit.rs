//! RichEdit adapter for canonical CRLF source coordinates. No RTF in source.
use crate::wide;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, GetWindowSubclass, SetWindowSubclass, RemoveWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
thread_local! { #[allow(non_upper_case_globals)] static Coloring: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
pub fn UpdatingPalette() -> bool { Coloring.with(|State| State.get()) }

#[repr(C)]
struct CharFormat {
    Size: u32, Mask: u32, Effects: u32, Height: i32, Offset: i32, Color: COLORREF,
    Charset: u8, Pitch: u8, Face: [u16; 32],
}
pub unsafe fn Colors(Window: HWND) {
    let Previous = Coloring.with(|State| State.replace(true));
    let Modified = SendMessageW(Window, EM_GETMODIFY, 0, 0);
    let (Background, Palette) = crate::theme::syntax_colors();
    let Format = CharFormat { Size: std::mem::size_of::<CharFormat>() as u32, Mask: 0x4000_0000,
        Effects: 0, Height: 0, Offset: 0, Color: Palette[0], Charset: 0, Pitch: 0, Face: [0; 32] };
    SendMessageW(Window, WM_USER + 67, 0, Background as isize);
    SendMessageW(Window, WM_USER + 68, 4, &Format as *const _ as isize);
    SendMessageW(Window, EM_SETMODIFY, Modified as usize, 0);
    Coloring.with(|State| State.set(Previous));
}

const EX_GET_SEL: u32 = WM_USER + 52;
const EX_LIMIT: u32 = WM_USER + 53;
const GET_TEXT: u32 = WM_USER + 94;
const GET_LENGTH: u32 = WM_USER + 95;
const SET_MODE: u32 = WM_USER + 89;
const SET_TARGET: u32 = WM_USER + 72;

#[repr(C)]
struct Range { Start: i32, End: i32 }
#[repr(C)]
struct TextRequest { Bytes: u32, Flags: u32, CodePage: u32, Default: *const u8, Used: *mut i32 }
#[repr(C)]
struct LengthRequest { Flags: u32, CodePage: u32 }
#[repr(C)]
struct TextRange { Selection: Range, Buffer: *mut u16 }

/// Native paragraphs contain one CR; the public source contains CRLF.
#[derive(Default)]
struct Coordinates { Length: usize, Breaks: Vec<usize> }
impl Coordinates {
    fn New(Text: &[u16]) -> Self {
        Self { Length: Text.len(), Breaks: Text.iter().enumerate().filter_map(|(Index, &Unit)| (Unit == 13).then_some(Index)).collect() }
    }
    fn SourceLength(&self) -> usize { self.Length + self.Breaks.len() }
    fn Source(&self, Native: usize) -> usize {
        let Native = Native.min(self.Length);
        Native + self.Breaks.partition_point(|&Position| Position < Native)
    }
    fn Native(&self, Source: usize) -> usize {
        let Source = Source.min(self.SourceLength());
        let (mut Low, mut High) = (0, self.Breaks.len());
        while Low < High {
            let Middle = Low + (High - Low) / 2;
            if self.Breaks[Middle] + Middle + 2 <= Source { Low = Middle + 1; } else { High = Middle; }
        }
        (Source - Low).min(self.Length)
    }
    fn Line(&self, Source: usize) -> usize {
        let Native = self.Native(Source);
        self.Breaks.partition_point(|&Position| Position < Native)
    }
    fn LineStart(&self, Line: usize) -> Option<usize> {
        if Line == 0 { Some(0) } else { self.Breaks.get(Line - 1).map(|&Position| Position + Line + 1) }
    }
}

#[derive(Default)]
struct State {
    Epoch: Cell<u64>, Cached: RefCell<Option<Arc<Coordinates>>>,
    #[cfg(test)]
    Builds: Cell<usize>,
}

unsafe fn ReadState<R>(Window: HWND, Read: impl FnOnce(&State) -> R) -> Option<R> {
    let mut Data = 0;
    if GetWindowSubclass(Window, Some(Adapter), 97, &mut Data) == 0 || Data == 0 { return None; }
    Some(Read(&*(Data as *const State)))
}

pub unsafe fn Invalidate(Window: HWND) {
    ReadState(Window, |State| {
        State.Epoch.set(State.Epoch.get().wrapping_add(1));
        State.Cached.borrow_mut().take();
    });
}

unsafe fn Index(Window: HWND) -> Arc<Coordinates> {
    let (Epoch, Cached) = ReadState(Window, |State| (State.Epoch.get(), State.Cached.borrow().clone())).unwrap_or_default();
    if let Some(Cached) = Cached { return Cached; }
    // Do not retain a state borrow across native messages or their callbacks.
    let NativeLength = Length(Window, false);
    let Built = Arc::new(if Length(Window, true) == NativeLength {
        Coordinates { Length: NativeLength, Breaks: Vec::new() }
    } else { Coordinates::New(&NativeText(Window, NativeLength)) });
    ReadState(Window, |State| {
        if State.Epoch.get() == Epoch {
            *State.Cached.borrow_mut() = Some(Built.clone());
            #[cfg(test)]
            State.Builds.set(State.Builds.get() + 1);
        }
    });
    Built
}

/// Only files whose line endings survive RichEdit's paragraph representation.
pub fn Eligible(Text: &[u16]) -> bool {
    let (mut Run, mut Long) = (0usize, false);
    let mut Index = 0;
    while Index < Text.len() {
        match Text[Index] {
            13 if Text.get(Index + 1) == Some(&10) => { Run = 0; Index += 2; }
            0..=8 | 10..=31 | 0x85 | 0x2028 | 0x2029 => return false,
            _ => { Run += 1; Long |= Run >= 65_536; Index += 1; }
        }
    }
    Long && char::decode_utf16(Text.iter().copied()).all(|Character| Character.is_ok())
}

pub fn IsRich(Window: HWND) -> bool {
    let mut Class = [0u16; 32];
    unsafe { GetClassNameW(Window, Class.as_mut_ptr(), Class.len() as i32); }
    Class.starts_with(&[82, 73, 67, 72, 69, 68, 73, 84, 53, 48, 87, 0])
}

pub unsafe fn Backspace(Window: HWND) {
    if IsRich(Window) {
        SendMessageW(Window, WM_KEYDOWN, windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_BACK as usize, 1);
    } else { SendMessageW(Window, WM_CHAR, 8, 1); }
}

/// Validate a known one-character native insertion without copying the document.
pub fn Typed(Window: HWND, Hint: (usize, usize, usize, u16), Shadow: &[u16]) -> Option<crate::undo::Change> {
    let (Start, End, OldLength, Character) = Hint;
    if !IsRich(Window) || OldLength != Shadow.len() || Start > End || End > OldLength { return None; }
    unsafe {
        let NewLength = Length(Window, false);
        if Length(Window, true) != NewLength { return None; }
        if Character == 8 {
            let From = if Start < End { Start } else if Start > 0 && matches!(Shadow[Start - 1], 9 | 32..=126) { Start - 1 } else { return None; };
            if NewLength != OldLength - (End - From) { return None; }
            if From < NewLength {
                let mut Next = [0u16; 2];
                let Probe = TextRange { Selection: Range { Start: From as i32, End: From as i32 + 1 }, Buffer: Next.as_mut_ptr() };
                if SendMessageW(Window, WM_USER + 75, 0, &Probe as *const _ as isize) != 1 || Some(&Next[0]) != Shadow.get(End) { return None; }
            }
            return Some(crate::undo::Change { pos: From, removed: Shadow[From..End].to_vec(), inserted: vec![] });
        }
        if NewLength != OldLength - (End - Start) + 1 { return None; }
        let mut Unit = [0u16; 2];
        let Request = TextRange { Selection: Range { Start: Start as i32, End: Start as i32 + 1 }, Buffer: Unit.as_mut_ptr() };
        if SendMessageW(Window, WM_USER + 75, 0, &Request as *const _ as isize) != 1 || Unit[0] != Character { return None; }
        Some(crate::undo::Change { pos: Start, removed: Shadow[Start..End].to_vec(), inserted: vec![Character] })
    }
}

#[allow(clippy::too_many_arguments)]
#[allow(non_upper_case_globals)]
pub unsafe fn Create(Parent: HWND, Style: u32, X: i32, Y: i32, Width: i32, Height: i32, Id: usize, Instance: HINSTANCE) -> HWND {
    static Loaded: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*Loaded.get_or_init(|| !LoadLibraryExW(wide("msftedit.dll").as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32).is_null()) {
        return std::ptr::null_mut();
    }
    let Window = CreateWindowExW(0, wide("RICHEDIT50W").as_ptr(), std::ptr::null(), Style | ES_AUTOHSCROLL as u32,
        X, Y, Width, Height, Parent, Id as HMENU, Instance, std::ptr::null());
    if Window.is_null() { return Window; }
    SendMessageW(Window, SET_MODE, 1 | 4 | 32, 0); // plain text, one-level undo, Unicode
    SendMessageW(Window, EX_LIMIT, 0, 0x7FFF_FFFE);
    SendMessageW(Window, SET_TARGET, 0, 1); // NULL target + 1 disables window wrapping
    SendMessageW(Window, WM_USER + 69, 0, 1 | 2 | 4); // change, update, scroll notifications
    let Data = Box::into_raw(Box::<State>::default());
    if SetWindowSubclass(Window, Some(Adapter), 97, Data as usize) == 0 {
        drop(Box::from_raw(Data)); DestroyWindow(Window); return std::ptr::null_mut();
    }
    Colors(Window);
    Window
}

unsafe fn Length(Window: HWND, CrLf: bool) -> usize {
    let Request = LengthRequest { Flags: 2 | 8 | u32::from(CrLf), CodePage: 1200 };
    SendMessageW(Window, GET_LENGTH, &Request as *const _ as usize, 0).max(0) as usize
}

unsafe fn NativeText(Window: HWND, End: usize) -> Vec<u16> {
    let End = End.min(Length(Window, false));
    let mut Text = vec![0; End + 1];
    let Request = TextRange { Selection: Range { Start: 0, End: End as i32 }, Buffer: Text.as_mut_ptr() };
    let Read = SendMessageW(Window, WM_USER + 75, 0, &Request as *const _ as isize).max(0) as usize;
    Text.truncate(Read.min(End));
    Text
}

unsafe fn NativeToSource(Window: HWND, Position: usize) -> usize {
    Index(Window).Source(Position)
}

unsafe fn SourceToNative(Window: HWND, Position: usize) -> usize {
    Index(Window).Native(Position)
}

unsafe extern "system" fn Adapter(Window: HWND, Message: u32, WParam: WPARAM, LParam: LPARAM, _: usize, Data: usize) -> LRESULT {
    if Message == WM_NCDESTROY {
        RemoveWindowSubclass(Window, Some(Adapter), 97);
        let Result = DefSubclassProc(Window, Message, WParam, LParam);
        drop(Box::from_raw(Data as *mut State));
        return Result;
    }
    let Mutates = matches!(Message, WM_CHAR | WM_PASTE | WM_CUT | WM_CLEAR | WM_SETTEXT | EM_REPLACESEL | WM_UNDO | 0x00C7 | 0x010D..=0x010F | 0x0286)
        || (Message == WM_KEYDOWN && matches!(WParam, 8 | 46))
        || matches!(Message, 1097 | 1108 | 1121); // stream in, redo, set text ex
    if Mutates {
        Invalidate(Window);
        let Result = DefSubclassProc(Window, Message, WParam, LParam);
        // A callback may have queried halfway through the mutation. Such a
        // snapshot must not survive the completion of the native operation.
        Invalidate(Window);
        return Result;
    }
    match Message {
        WM_GETTEXTLENGTH => Index(Window).SourceLength() as isize,
        WM_GETTEXT => {
            let Request = TextRequest { Bytes: WParam.saturating_mul(2).min(u32::MAX as usize) as u32,
                Flags: 1, CodePage: 1200, Default: std::ptr::null(), Used: std::ptr::null_mut() };
            SendMessageW(Window, GET_TEXT, &Request as *const _ as usize, LParam)
        }
        EM_GETHANDLE => 0,
        EM_SETLIMITTEXT => SendMessageW(Window, EX_LIMIT, 0, if WParam == 0 { 0x7FFF_FFFE } else { WParam as isize }),
        EM_GETSEL => {
            let mut Selection = Range { Start: 0, End: 0 };
            SendMessageW(Window, EX_GET_SEL, 0, &mut Selection as *mut _ as isize);
            let (Start, End) = (NativeToSource(Window, Selection.Start.max(0) as usize), NativeToSource(Window, Selection.End.max(0) as usize));
            if WParam != 0 { *(WParam as *mut u32) = Start as u32; }
            if LParam != 0 { *(LParam as *mut u32) = End as u32; }
            if Start > 65535 || End > 65535 { -1 } else { ((End << 16) | Start) as isize }
        }
        EM_SETSEL => DefSubclassProc(Window, Message,
            if WParam as isize == -1 { WParam } else { SourceToNative(Window, WParam) },
            if LParam < 0 { LParam } else { SourceToNative(Window, LParam as usize) as isize }),
        0x1512 => { // EM_GETCARETINDEX
            let mut Point: POINT = std::mem::zeroed();
            if windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() == Window && GetCaretPos(&mut Point) != 0 {
                let Index = DefSubclassProc(Window, EM_CHARFROMPOS, 0, &Point as *const _ as isize);
                NativeToSource(Window, Index.max(0) as usize) as isize
            } else {
                let mut Selection = Range { Start: 0, End: 0 };
                SendMessageW(Window, EX_GET_SEL, 0, &mut Selection as *mut _ as isize);
                NativeToSource(Window, Selection.End.max(0) as usize) as isize
            }
        }
        0x1513 => Index(Window).Line(WParam) as isize,
        0x1514 => Index(Window).LineStart(WParam).map_or(-1, |Position| Position as isize),
        0x1517 => (Index(Window).Breaks.len() + 1) as isize,
        0x150D => 1, // canonical CRLF exposed by WM_GETTEXT
        0x150A | 0x150C => 0,
        EM_LINEFROMCHAR => DefSubclassProc(Window, Message, if WParam as isize == -1 { WParam } else { SourceToNative(Window, WParam) }, LParam),
        EM_LINEINDEX => {
            let Value = DefSubclassProc(Window, Message, WParam, LParam);
            if Value < 0 { Value } else { NativeToSource(Window, Value as usize) as isize }
        }
        EM_POSFROMCHAR => {
            let mut Point: POINT = std::mem::zeroed();
            DefSubclassProc(Window, Message, &mut Point as *mut _ as usize, SourceToNative(Window, WParam) as isize);
            ((Point.x as u16 as usize) | ((Point.y as u16 as usize) << 16)) as isize
        }
        EM_CHARFROMPOS => {
            let Point = POINT { x: LParam as u16 as i16 as i32, y: (LParam >> 16) as u16 as i16 as i32 };
            let Native = DefSubclassProc(Window, Message, 0, &Point as *const _ as isize).max(0) as usize;
            let Line = DefSubclassProc(Window, EM_LINEFROMCHAR, Native, 0).max(0) as usize;
            ((NativeToSource(Window, Native) & 65535) | ((Line & 65535) << 16)) as isize
        }
        WM_THEMECHANGED => { let Result = DefSubclassProc(Window, Message, WParam, LParam); Colors(Window); Result }
        _ => DefSubclassProc(Window, Message, WParam, LParam),
    }
}

#[cfg(test)]
mod Tests {
    use super::*;
    #[test]
    fn EligibilityPreservesNonWindowsLineEndings() {
        let Long = vec![65; 70_000];
        assert!(Eligible(&Long));
        assert!(!Eligible(&[Long.clone(), vec![10, 66]].concat()));
        assert!(Eligible(&[Long, vec![13, 10, 66]].concat()));
        assert!(!Eligible(&[65; 100]));
    }

    #[test]
    fn CoordinatesMatchAnExpandedReferenceForEveryOffset() {
        let mut Seed = 53u64;
        for Length in 0..300 {
            let Text: Vec<u16> = (0..Length).map(|_| {
                Seed = Seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                if Seed >> 60 < 4 { 13 } else { 65 + (Seed % 26) as u16 }
            }).collect();
            let Index = Coordinates::New(&Text);
            let mut Expanded = Vec::new();
            for (Native, &Unit) in Text.iter().enumerate() {
                assert_eq!(Index.Source(Native), Expanded.len());
                Expanded.push(Unit);
                if Unit == 13 { Expanded.push(10); }
            }
            assert_eq!(Index.SourceLength(), Expanded.len());
            for Source in 0..=Expanded.len() + 2 {
                let Target = Source.min(Expanded.len());
                let (mut Offset, mut Native) = (0, 0);
                while Native < Text.len() && Offset < Target {
                    Offset += if Text[Native] == 13 { 2 } else { 1 };
                    Native += 1;
                }
                assert_eq!(Index.Native(Source), Native);
                assert_eq!(Index.Line(Source), Text[..Native].iter().filter(|&&Unit| Unit == 13).count());
            }
            assert_eq!(Index.LineStart(0), Some(0));
            assert_eq!(Index.LineStart(Index.Breaks.len() + 1), None);
        }
    }

    #[test]
    fn NativeQueriesReuseTheIndexAndSameLengthEditsInvalidateIt() {
        unsafe {
            let Window = Create(std::ptr::null_mut(), WS_POPUP | ES_MULTILINE as u32, 0, 0, 800, 600, 0, std::ptr::null_mut());
            assert!(!Window.is_null());
            SendMessageW(Window, WM_SETTEXT, 0, wide("aa\r\nbb").as_ptr() as isize);
            assert_eq!(SendMessageW(Window, WM_GETTEXTLENGTH, 0, 0), 6);
            let Before = ReadState(Window, |State| State.Builds.get()).unwrap();
            for _ in 0..100 {
                assert_eq!(SendMessageW(Window, WM_GETTEXTLENGTH, 0, 0), 6);
                assert_eq!(SendMessageW(Window, 0x1513, 2, 0), 0);
                assert_eq!(SendMessageW(Window, 0x1514, 1, 0), 4);
            }
            assert_eq!(ReadState(Window, |State| State.Builds.get()), Some(Before));
            SendMessageW(Window, WM_SETTEXT, 0, wide("a\r\nbbb").as_ptr() as isize);
            assert_eq!(SendMessageW(Window, WM_GETTEXTLENGTH, 0, 0), 6);
            assert_eq!(SendMessageW(Window, 0x1513, 2, 0), 1);
            assert_eq!(SendMessageW(Window, 0x1514, 1, 0), 3);
            assert!(ReadState(Window, |State| State.Builds.get()).unwrap() > Before);
            SendMessageW(Window, EM_SETSEL, 0, 1);
            SendMessageW(Window, EM_REPLACESEL, 1, wide("xx\r\ny").as_ptr() as isize);
            assert_eq!(SendMessageW(Window, 0x1517, 0, 0), 3);
            DestroyWindow(Window);
        }
    }
}
