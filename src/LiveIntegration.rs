// Included in app.rs so the source controller remains the command boundary.
#[allow(non_snake_case)]
impl App {
    #[cfg(feature = "live-preview-prototype")]
    fn LiveTestFlags(&mut self) -> isize {
        self.MirrorLive(); self.docs.get(self.cur).and_then(|Doc| Doc.Live.as_ref()).map_or(-1, |Live| Live.TestFlags() as isize)
    }
    fn SetLive(&mut self, Enabled: bool) {
        if Enabled == self.doc().Live.is_some() { return; }
        if self.doc().Live.as_ref().is_some_and(|Live| Live.Composing()) { self.set_message("Finish text input before changing views."); return; }
        self.MirrorLive();
        if !Enabled {
            let Live = self.doc_mut().Live.take(); drop(Live);
            self.switch_to(self.cur); return;
        }
        if !self.IsMarkdown() { self.set_message("Choose Markdown as the source language to use live preview."); return; }
        if self.doc().shadow.len() > crate::LiveRichEdit::MaxUnits { self.set_message("This file is large. Keep using Source view for fast editing."); return; }
        self.set_preview(false);
        let Selection = self.sel();
        match unsafe { crate::LiveRichEdit::Session::Create(self.hwnd, &self.doc().shadow) } {
            Ok(Live) => {
                let _ = Live.BindHistory(self.doc().hist.clone());
                let _ = Live.BindSource(self.edit());
                let _ = Live.Select(Selection.0..Selection.1);
                theme::apply_control(Live.Window, "DarkMode_Explorer");
                unsafe { SetWindowPos(self.status.hwnd, HWND_TOP, 0,0,0,0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
                self.doc_mut().Live = Some(Live); self.doc_mut().LiveRevision = 0; self.doc_mut().LiveMirrorRevision = 0;
                self.doc_mut().RequestedRevision = None; self.doc_mut().SpanRevision = None;
                self.ConfigureLive(); self.switch_to(self.cur);
            }
            Err(Error) => self.set_message(&Error),
        }
    }
    fn ConfigureLive(&self) {
        for Doc in &self.docs {
            if let Some(Live) = &Doc.Live {
                let _ = Live.BindSource(Doc.edit);
                let _ = Live.Configure(&self.settings.face, self.settings.point_size as f32 / 10.0,
                    self.settings.weight >= 600, self.settings.italic, Doc.zoom, self.settings.wrap);
            }
        }
    }
    fn SyncLive(&mut self) {
        let mut Changed = false;
        for Index in 0..self.docs.len() {
            let Some(Live) = &self.docs[Index].Live else { continue; };
            let Selection = Live.Selection().ok();
            let Revision = Live.Revision();
            let Source = if Revision != self.docs[Index].LiveRevision { Live.Source().ok() } else { None };
            let Modified = Live.Modified();
            let Error = Live.Fault();
            let Edit = self.docs[Index].edit;
            if let Some(Source) = Source {
                if Source != self.docs[Index].shadow {
                    let Doc = &mut self.docs[Index]; Doc.shadow = Source; Doc.Revision = Doc.Revision.wrapping_add(1);
                    Doc.SpanRevision = None; Doc.RequestedRevision = None; Doc.StylePrefix = 0;
                    Changed = true;
                }
            }
            self.docs[Index].LiveRevision = Revision;
            unsafe {
                SendMessageW(Edit, EM_SETMODIFY, usize::from(Modified), 0);
                if self.docs[Index].LiveMirrorRevision == Revision {
                    if let Some(Selection) = Selection { SendMessageW(Edit, EM_SETSEL, Selection.start, Selection.end as isize); }
                }
            }
            if let Some(Error) = Error { self.set_message(&Error); }
        }
        if Changed { self.QueueMarkdown(); self.MarkSession(); }
        if self.docs.get(self.cur).is_some_and(|Doc| Doc.Live.is_some()) { self.update_title(); self.update_status(); }
    }
    /// The hidden source HWND is updated only for source commands or a view
    /// change. Replacing its whole story after every native key would re-wrap a
    /// second editor and defeat the live backend's input performance.
    fn MirrorLive(&mut self) {
        self.SyncLive();
        for Index in 0..self.docs.len() {
            let Some(Live) = &self.docs[Index].Live else { continue; };
            let Selection = Live.Selection().ok(); let Caret = Live.Caret();
            let Edit = self.docs[Index].edit;
            if self.docs[Index].LiveMirrorRevision != self.docs[Index].LiveRevision {
                SUPPRESS.with(|Flag| Flag.set(true));
                let Text: Vec<u16> = self.docs[Index].shadow.iter().copied().chain(Some(0)).collect();
                unsafe { SetWindowTextW(Edit, Text.as_ptr()); SendMessageW(Edit, EM_EMPTYUNDOBUFFER, 0, 0); }
                SUPPRESS.with(|Flag| Flag.set(false));
                self.docs[Index].LiveMirrorRevision = self.docs[Index].LiveRevision;
            }
            unsafe {
                SendMessageW(Edit, EM_SETMODIFY, usize::from(self.docs[Index].hist.Modified()), 0);
                if let Some(Selection) = Selection {
                    let (Start,End) = if Caret == Selection.start { (Selection.end,Selection.start) } else { (Selection.start,Selection.end) };
                    SendMessageW(Edit, EM_SETSEL, Start, End as isize);
                }
            }
        }
    }
    fn ReflectLive(&mut self) {
        let Some(Live) = &self.doc().Live else { return; };
        if self.doc().shadow.len() > crate::LiveRichEdit::MaxUnits {
            let Live = self.doc_mut().Live.take(); drop(Live); self.switch_to(self.cur);
            self.set_message("This file is large. Source view keeps editing responsive."); return;
        }
        let (mut Start, mut End) = (0u32,0u32);
        unsafe { SendMessageW(self.edit(), EM_GETSEL, &mut Start as *mut _ as usize, &mut End as *mut _ as isize); }
        if let Err(Error) = Live.SyncSource(&self.doc().shadow, Start as usize..End as usize) {
            if !Live.Composing() { let Live = self.doc_mut().Live.take(); drop(Live); self.switch_to(self.cur); }
            self.set_message(&Error);
        } else {
            let Revision = self.doc().Live.as_ref().map_or(0, |Live| Live.Revision());
            self.doc_mut().LiveRevision = Revision; self.doc_mut().LiveMirrorRevision = Revision;
        }
    }
    fn command(&mut self, Id: u16) {
        self.SyncLive();
        let SourceCommand = matches!(Id, IDM_UNDO | IDM_REDO | IDM_DUPLICATE | IDM_FORMAT_JSON | IDM_CUT | IDM_COPY | IDM_PASTE | IDM_DELETE | IDM_FIND | IDM_FIND_NEXT | IDM_FIND_PREV | IDM_REPLACE | IDM_GOTO | IDM_SELECT_ALL | IDM_TIME_DATE | IDM_MARKDOWN_BOLD | IDM_MARKDOWN_ITALIC | IDM_MARKDOWN_LINK | IDM_MARKDOWN_CODE);
        if self.doc().Live.as_ref().is_some_and(|Live| Live.Composing()) && (SourceCommand || matches!(Id, IDM_NEW | IDM_OPEN | IDM_CLOSE_TAB | IDM_SAVE | IDM_SAVE_AS | IDM_SAVE_ALL | IDM_LIVE | IDM_SOURCE_VIEW | IDM_PREVIEW)) {
            self.set_message("Finish text input before using this command."); return;
        }
        self.MirrorLive();
        if SourceCommand && self.doc().Live.is_some() && !self.focus_in_tree() {
            let Document = self.doc().DocumentId;
            let Live = self.doc_mut().Live.take().expect("live command checked");
            self.CommandCore(Id);
            if let Some(Index) = self.docs.iter().position(|Doc| Doc.DocumentId == Document) {
                self.docs[Index].Live = Some(Live);
                if Index == self.cur {
                    self.ReflectLive();
                    if self.doc().Live.is_some() { unsafe { ShowWindow(self.edit(), SW_HIDE); if GetForegroundWindow() == self.hwnd { SetFocus(self.view()); } } }
                }
            }
            self.QueueMarkdown(); self.update_title(); self.update_status();
        } else {
            self.CommandCore(Id);
            if self.docs.get(self.cur).is_some_and(|Doc| Doc.Live.is_some()) { self.ReflectLive(); }
        }
        self.ConfigureLive();
    }
    fn FinishLiveInput(&mut self) {
        if self.doc().Live.as_ref().is_some_and(|Live| !Live.Composing()) && self.doc().shadow.len() > crate::LiveRichEdit::MaxUnits
            && char::decode_utf16(self.doc().shadow.iter().copied()).all(|Unit| Unit.is_ok()) {
            self.SetLive(false); self.set_message("This file is large. Source view keeps editing responsive.");
        }
    }
}
