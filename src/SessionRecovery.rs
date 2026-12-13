//! Per-window recovery journals. Immutable text blobs precede atomic manifests.
//! Original documents are never written by this module.
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, ReplaceFileW, MOVEFILE_WRITE_THROUGH};

const MAX_TABS: usize = 128;
const MAX_TAB_UNITS: usize = 16 * 1024 * 1024;
const MAX_TOTAL_UNITS: usize = 32 * 1024 * 1024;
const MAX_MANIFEST: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fingerprint { pub Bytes: u64, pub Hash: u64 }
impl Fingerprint {
    pub fn Of(Bytes: &[u8]) -> Self { Self { Bytes: Bytes.len() as u64, Hash: Checksum(Bytes) } }
}

fn Checksum(Bytes: &[u8]) -> u64 {
    Bytes.iter().fold(0xCBF29CE484222325, |Hash, Byte| (Hash ^ *Byte as u64).wrapping_mul(0x100000001B3))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub Id: u64,
    pub Revision: u64,
    pub Units: usize,
    pub Path: Option<String>,
    pub Label: Option<String>,
    pub Encoding: u8,
    pub Mode: u8,
    pub Zoom: i32,
    pub Selection: (usize, usize),
    pub Caret: usize,
    pub TopLine: usize,
    pub Modified: bool,
    pub Saved: Option<Fingerprint>,
}

pub struct Change { pub Id: u64, pub Revision: u64, pub Text: Vec<u16> }
pub struct Snapshot {
    pub Generation: u64,
    pub Active: usize,
    pub Tabs: Vec<Tab>,
    pub Changes: Vec<Change>,
    pub Closing: bool,
}
pub struct RestoredTab { pub Meta: Tab, pub Text: Vec<u16> }
pub struct Restoration { pub Tabs: Vec<RestoredTab>, pub Active: usize, pub Warnings: usize }
pub struct Completion {
    pub Generation: u64,
    pub Revisions: Vec<(u64, u64)>,
    pub Closing: bool,
    pub Result: Result<(), String>,
}

pub fn WithinLimits(Units: impl Iterator<Item = usize>) -> bool {
    let (mut Count, mut Total) = (0, 0usize);
    for Units in Units {
        Count += 1;
        Total = Total.saturating_add(Units);
        if Count > MAX_TABS || Units > MAX_TAB_UNITS || Total > MAX_TOTAL_UNITS { return false; }
    }
    true
}

pub fn Root() -> Option<PathBuf> {
    if let Some(Value) = std::env::var_os("QCKPAD_SESSION_DIR") {
        return (Value != "off").then(|| PathBuf::from(Value));
    }
    // Existing UI tests must not restore or write real user recovery data.
    if std::env::var_os("RENOTEPAD_KEY").is_some() { return None; }
    std::env::var_os("LOCALAPPDATA").map(|Base| PathBuf::from(Base).join("qck/QckPad/Sessions"))
}

fn Invalid() -> io::Error { io::Error::new(io::ErrorKind::InvalidData, "Invalid recovery data") }
fn Nonce() -> u128 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() }
fn Blob(Tab: &Tab) -> String { format!("Doc-{:016x}-{:016x}.qkt", Tab.Id, Tab.Revision) }
fn ReadBounded(Path: &Path, Limit: usize) -> io::Result<Vec<u8>> {
    let File = File::open(Path)?;
    if File.metadata()?.len() > Limit as u64 { return Err(Invalid()); }
    let mut Bytes = Vec::new();
    File.take(Limit as u64 + 1).read_to_end(&mut Bytes)?;
    if Bytes.len() > Limit { return Err(Invalid()); }
    Ok(Bytes)
}

fn U64(Bytes: &mut Vec<u8>, Value: u64) { Bytes.extend_from_slice(&Value.to_le_bytes()); }
fn StringField(Bytes: &mut Vec<u8>, Text: &Option<String>) -> io::Result<()> {
    match Text {
        Some(Text) if Text.len() <= 131_072 && !Text.contains('\0') => {
            U64(Bytes, Text.len() as u64); Bytes.extend_from_slice(Text.as_bytes());
        }
        None => U64(Bytes, u64::MAX),
        _ => return Err(Invalid()),
    }
    Ok(())
}

fn Encode(Generation: u64, Active: usize, Tabs: &[Tab]) -> io::Result<Vec<u8>> {
    if Tabs.len() > MAX_TABS || (Tabs.is_empty() && Active != 0) || (!Tabs.is_empty() && Active >= Tabs.len()) { return Err(Invalid()); }
    let mut Bytes = b"QCKSESS1".to_vec();
    U64(&mut Bytes, Generation); U64(&mut Bytes, Active as u64); U64(&mut Bytes, Tabs.len() as u64);
    let (mut Total, mut Ids) = (0usize, HashSet::new());
    for Tab in Tabs {
        Total = Total.checked_add(Tab.Units).ok_or_else(Invalid)?;
        if !Ids.insert(Tab.Id) || Tab.Units > MAX_TAB_UNITS || Total > MAX_TOTAL_UNITS
            || Tab.Encoding > 4 || Tab.Mode > 2 || !(10..=500).contains(&Tab.Zoom) { return Err(Invalid()); }
        for Value in [Tab.Id, Tab.Revision, Tab.Units as u64] { U64(&mut Bytes, Value); }
        StringField(&mut Bytes, &Tab.Path)?; StringField(&mut Bytes, &Tab.Label)?;
        for Value in [Tab.Encoding as u64, Tab.Mode as u64, Tab.Zoom as u64, Tab.Selection.0 as u64,
            Tab.Selection.1 as u64, Tab.Caret as u64, Tab.TopLine as u64, Tab.Modified as u64] { U64(&mut Bytes, Value); }
        U64(&mut Bytes, Tab.Saved.is_some() as u64);
        if let Some(Saved) = Tab.Saved { U64(&mut Bytes, Saved.Bytes); U64(&mut Bytes, Saved.Hash); }
    }
    let Hash = Checksum(&Bytes); U64(&mut Bytes, Hash);
    if Bytes.len() > MAX_MANIFEST { return Err(Invalid()); }
    Ok(Bytes)
}

struct Reader<'a> { Bytes: &'a [u8], Offset: usize }
impl Reader<'_> {
    fn Number(&mut self) -> io::Result<u64> {
        let End = self.Offset.checked_add(8).ok_or_else(Invalid)?;
        let Value = u64::from_le_bytes(self.Bytes.get(self.Offset..End).ok_or_else(Invalid)?.try_into().map_err(|_| Invalid())?);
        self.Offset = End; Ok(Value)
    }
    fn Text(&mut self) -> io::Result<Option<String>> {
        let Count = self.Number()?;
        if Count == u64::MAX { return Ok(None); }
        if Count > 131_072 { return Err(Invalid()); }
        let End = self.Offset.checked_add(Count as usize).ok_or_else(Invalid)?;
        let Text = std::str::from_utf8(self.Bytes.get(self.Offset..End).ok_or_else(Invalid)?).map_err(|_| Invalid())?;
        if Text.contains('\0') { return Err(Invalid()); }
        self.Offset = End; Ok(Some(Text.to_owned()))
    }
}

fn Decode(Bytes: &[u8]) -> io::Result<(u64, usize, Vec<Tab>)> {
    if Bytes.len() < 40 || Bytes.len() > MAX_MANIFEST || !Bytes.starts_with(b"QCKSESS1") { return Err(Invalid()); }
    let End = Bytes.len() - 8;
    if Checksum(&Bytes[..End]) != u64::from_le_bytes(Bytes[End..].try_into().map_err(|_| Invalid())?) { return Err(Invalid()); }
    let mut Reader = Reader { Bytes: &Bytes[..End], Offset: 8 };
    let Generation = Reader.Number()?;
    let Active = usize::try_from(Reader.Number()?).map_err(|_| Invalid())?;
    let Count = Reader.Number()?;
    if Count > MAX_TABS as u64 { return Err(Invalid()); }
    let mut Tabs = Vec::new();
    for _ in 0..Count {
        let (Id, Revision, Units) = (Reader.Number()?, Reader.Number()?, Reader.Number()?);
        if Units > MAX_TAB_UNITS as u64 { return Err(Invalid()); }
        let (Path, Label) = (Reader.Text()?, Reader.Text()?);
        let (Encoding, Mode, Zoom) = (Reader.Number()?, Reader.Number()?, Reader.Number()?);
        if Encoding > 4 || Mode > 2 || !(10..=500).contains(&Zoom) { return Err(Invalid()); }
        let (Start, End, Caret, TopLine, Modified, HasSaved) = (Reader.Number()?, Reader.Number()?, Reader.Number()?, Reader.Number()?, Reader.Number()?, Reader.Number()?);
        if Modified > 1 || HasSaved > 1 { return Err(Invalid()); }
        let Saved = if HasSaved == 1 { Some(Fingerprint { Bytes: Reader.Number()?, Hash: Reader.Number()? }) } else { None };
        Tabs.push(Tab { Id, Revision, Units: Units as usize, Path, Label, Encoding: Encoding as u8, Mode: Mode as u8,
            Zoom: Zoom as i32, Selection: (Start.min(Units) as usize, End.min(Units) as usize), Caret: Caret.min(Units) as usize,
            TopLine: TopLine.min(i32::MAX as u64) as usize, Modified: Modified == 1, Saved });
    }
    if Reader.Offset != Reader.Bytes.len() { return Err(Invalid()); }
    // Reuse encoding's aggregate limits and identity validation.
    Encode(Generation, Active, &Tabs)?;
    Ok((Generation, Active, Tabs))
}

fn Atomic(Path: &Path, Bytes: &[u8]) -> io::Result<()> {
    let Stage = Path.parent().ok_or_else(Invalid)?.join(format!("Stage-{:032x}.tmp", Nonce()));
    let Result = (|| {
        let mut File = OpenOptions::new().create_new(true).write(true).open(&Stage)?;
        File.write_all(Bytes)?; File.sync_all()?; drop(File);
        let (Target, Source) = (crate::wide(&Path.to_string_lossy()), crate::wide(&Stage.to_string_lossy()));
        let Replaced = unsafe {
            if Path.exists() { ReplaceFileW(Target.as_ptr(), Source.as_ptr(), std::ptr::null(), 0, std::ptr::null(), std::ptr::null()) }
            else { MoveFileExW(Source.as_ptr(), Target.as_ptr(), MOVEFILE_WRITE_THROUGH) }
        };
        if Replaced == 0 { return Err(io::Error::last_os_error()); }
        Ok(())
    })();
    if Result.is_err() { let _ = std::fs::remove_file(Stage); }
    Result
}

struct Store { Directory: PathBuf, Lock: File, Written: HashSet<String> }
impl Store {
    fn New(Root: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(Root)?;
        let Directory = Root.join(format!("Window-{:032x}-{:08x}", Nonce(), std::process::id()));
        std::fs::create_dir(&Directory)?;
        Self::Claim(Directory)
    }
    fn Claim(Directory: PathBuf) -> io::Result<Self> {
        let Lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(Directory.join("window.lock"))?;
        Ok(Self { Directory, Lock, Written: HashSet::new() })
    }
    fn Text(&self, Tab: &Tab) -> io::Result<Vec<u16>> {
        let Bytes = ReadBounded(&self.Directory.join(Blob(Tab)), MAX_TAB_UNITS * 2 + 24)?;
        if Bytes.len() < 24 || !Bytes.starts_with(b"QCKTEXT1") { return Err(Invalid()); }
        let Units = u64::from_le_bytes(Bytes[8..16].try_into().map_err(|_| Invalid())?);
        let Hash = u64::from_le_bytes(Bytes[16..24].try_into().map_err(|_| Invalid())?);
        if Units != Tab.Units as u64 || Bytes.len() != 24 + Tab.Units * 2 || Checksum(&Bytes[24..]) != Hash { return Err(Invalid()); }
        Ok(Bytes[24..].as_chunks::<2>().0.iter().map(|Pair| u16::from_le_bytes(*Pair)).collect())
    }
    fn Read(&self) -> io::Result<(usize, Vec<RestoredTab>)> {
        for Name in ["session.qks", "session.prev"] {
            let Attempt = (|| {
                let (_, Active, Tabs) = Decode(&ReadBounded(&self.Directory.join(Name), MAX_MANIFEST)?)?;
                let mut Restored = Vec::new();
                for Tab in Tabs { let Text = self.Text(&Tab)?; Restored.push(RestoredTab { Meta: Tab, Text }); }
                Ok((Active, Restored))
            })();
            if Attempt.is_ok() { return Attempt; }
        }
        Err(Invalid())
    }
    fn Save(&mut self, Snapshot: &Snapshot) -> io::Result<()> {
        let Bytes = Encode(Snapshot.Generation, Snapshot.Active, &Snapshot.Tabs)?;
        for Change in &Snapshot.Changes {
            let Meta = Snapshot.Tabs.iter().find(|Tab| Tab.Id == Change.Id && Tab.Revision == Change.Revision).ok_or_else(Invalid)?;
            if Change.Text.len() != Meta.Units { return Err(Invalid()); }
            let mut Data = Vec::with_capacity(24 + Change.Text.len() * 2);
            Data.extend_from_slice(b"QCKTEXT1"); U64(&mut Data, Meta.Units as u64); U64(&mut Data, 0);
            for Unit in &Change.Text { Data.extend_from_slice(&Unit.to_le_bytes()); }
            let Hash = Checksum(&Data[24..]); Data[16..24].copy_from_slice(&Hash.to_le_bytes());
            let Name = Blob(Meta);
            Atomic(&self.Directory.join(&Name), &Data)?;
            self.Written.insert(Name);
        }
        for Tab in &Snapshot.Tabs { if !self.Directory.join(Blob(Tab)).is_file() { return Err(Invalid()); } }
        let Current = self.Directory.join("session.qks");
        let Previous = ReadBounded(&Current, MAX_MANIFEST).ok().and_then(|Bytes| Decode(&Bytes).ok().map(|(_, _, Tabs)| (Bytes, Tabs)));
        if let Some((Bytes, _)) = &Previous { Atomic(&self.Directory.join("session.prev"), Bytes)?; }
        Atomic(&Current, &Bytes)?;
        let mut Keep: HashSet<_> = Snapshot.Tabs.iter().map(Blob).collect();
        if let Some((_, Tabs)) = Previous { Keep.extend(Tabs.iter().map(Blob)); }
        self.Written.retain(|Name| Keep.contains(Name) || std::fs::remove_file(self.Directory.join(Name)).is_err());
        Ok(())
    }
    fn Consume(self) {
        // This directory was claimed through its exclusive lock. Remove only
        // known journal names; preserve unknown files and never recurse.
        if let Ok(Entries) = std::fs::read_dir(&self.Directory) {
            for Entry in Entries.flatten() {
                if !Entry.file_type().is_ok_and(|Kind| Kind.is_file()) { continue; }
                let Name = Entry.file_name().to_string_lossy().into_owned();
                let BlobName = Name.strip_prefix("Doc-").and_then(|Name| Name.strip_suffix(".qkt"))
                    .is_some_and(|Name| Name.len() == 33 && Name.bytes().all(|Byte| Byte.is_ascii_hexdigit() || Byte == b'-'));
                if BlobName || Name == "session.qks" || Name == "session.prev" {
                    let _ = std::fs::remove_file(Entry.path());
                }
            }
        }
        drop(self.Lock);
        let _ = std::fs::remove_file(self.Directory.join("window.lock"));
        let _ = std::fs::remove_dir(self.Directory);
    }
}

fn Reconcile(Tab: &mut RestoredTab) -> bool {
    let Some(Path) = Tab.Meta.Path.clone() else { return false; };
    let Disk = ReadBounded(std::path::Path::new(&Path), MAX_TAB_UNITS * 4);
    if let Ok(Bytes) = Disk {
        let Current = Fingerprint::Of(&Bytes);
        if Tab.Meta.Saved == Some(Current) { return false; }
        if Tab.Meta.Modified {
            if let Some(Encoding) = crate::encoding::Encoding::from_index(Tab.Meta.Encoding as u32) {
                if crate::encoding::encode(&Tab.Text, Encoding, false).is_ok_and(|Saved| Saved == Bytes) {
                    Tab.Meta.Modified = false; Tab.Meta.Saved = Some(Current); return false;
                }
            }
        }
        if !Tab.Meta.Modified {
            let Encoding = crate::encoding::detect(&Bytes);
            if let Ok(Text) = crate::encoding::DecodeForEditing(&Bytes, Encoding) {
                if Text.len() <= MAX_TAB_UNITS {
                    Tab.Text = Text; Tab.Meta.Units = Tab.Text.len(); Tab.Meta.Encoding = Encoding.to_index() as u8;
                    Tab.Meta.Saved = Some(Current); return false;
                }
            }
        }
    }
    if Tab.Meta.Mode == 0 {
        Tab.Meta.Mode = if crate::MarkdownSource::Mode::Automatic.IsMarkdown(Some(&Path)) { 1 } else { 2 };
    }
    let Name = std::path::Path::new(&Path).file_name().unwrap_or_default().to_string_lossy();
    Tab.Meta.Label = Some(format!("Recovered {Name}"));
    Tab.Meta.Path = None; Tab.Meta.Saved = None; Tab.Meta.Modified = true;
    true
}

#[derive(Default)]
struct Queue {
    Pending: Option<Snapshot>,
    Restored: Option<Result<Restoration, String>>,
    Completed: Option<Completion>,
    Stop: bool,
}
pub struct Worker { Shared: Arc<(Mutex<Queue>, Condvar)> }
impl Worker {
    pub fn Start(Root: PathBuf, Restore: bool, Notify: impl Fn() + Send + 'static) -> io::Result<Self> {
        let Shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let ThreadShared = Shared.clone();
        std::thread::Builder::new().name("QckPad.Recovery".into()).spawn(move || {
            let mut Store = match Store::New(&Root) {
                Ok(Store) => Store,
                Err(Error) => {
                    ThreadShared.0.lock().unwrap_or_else(|Error| Error.into_inner()).Restored = Some(Err(Error.to_string()));
                    Notify(); return;
                }
            };
            let (mut Claimed, mut Tabs, mut Active, mut Warnings, mut Total) = (Vec::new(), Vec::new(), 0, 0, 0usize);
            if Restore {
                if let Ok(Entries) = std::fs::read_dir(&Root) {
                    let mut Entries: Vec<_> = Entries.flatten().collect(); Entries.sort_by_key(|Entry| Entry.file_name());
                    for Entry in Entries {
                        let Name = Entry.file_name().to_string_lossy().into_owned();
                        if Entry.path() == Store.Directory || Name.len() != 48 || !Name.starts_with("Window-")
                            || !Name[7..].bytes().all(|Byte| Byte.is_ascii_hexdigit() || Byte == b'-')
                            || !Entry.file_type().is_ok_and(|Kind| Kind.is_dir()) { continue; }
                        let Ok(Source) = Store::Claim(Entry.path()) else { continue; }; // live window owns it
                        match Source.Read() {
                            Ok((Selected, mut SourceTabs)) => {
                                let Size: usize = SourceTabs.iter().map(|Tab| Tab.Text.len()).sum();
                                if Tabs.len() + SourceTabs.len() > MAX_TABS || Total.saturating_add(Size) > MAX_TOTAL_UNITS { Warnings += 1; continue; }
                                for Tab in &mut SourceTabs { Warnings += Reconcile(Tab) as usize; }
                                Active = Tabs.len() + Selected;
                                let Size: usize = SourceTabs.iter().map(|Tab| Tab.Text.len()).sum();
                                if Total.saturating_add(Size) > MAX_TOTAL_UNITS { Warnings += 1; continue; }
                                Total += Size; Tabs.extend(SourceTabs); Claimed.push(Source);
                            }
                            Err(_) => Warnings += 1, // corrupt data is preserved, not consumed
                        }
                    }
                }
            }
            ThreadShared.0.lock().unwrap_or_else(|Error| Error.into_inner()).Restored = Some(Ok(Restoration { Tabs, Active, Warnings }));
            Notify();
            loop {
                let Snapshot = {
                    let (Lock, Wake) = &*ThreadShared;
                    let mut Queue = Lock.lock().unwrap_or_else(|Error| Error.into_inner());
                    while Queue.Pending.is_none() && !Queue.Stop { Queue = Wake.wait(Queue).unwrap_or_else(|Error| Error.into_inner()); }
                    if Queue.Stop { break; }
                    Queue.Pending.take().expect("pending checkpoint checked")
                };
                let Result = Store.Save(&Snapshot).map_err(|Error| Error.to_string());
                if Result.is_ok() { for Source in Claimed.drain(..) { Source.Consume(); } }
                let Completed = Completion { Generation: Snapshot.Generation, Revisions: Snapshot.Tabs.iter().map(|Tab| (Tab.Id, Tab.Revision)).collect(),
                    Closing: Snapshot.Closing, Result };
                let mut Queue = ThreadShared.0.lock().unwrap_or_else(|Error| Error.into_inner());
                Queue.Completed = Some(Completed);
                ThreadShared.1.notify_all(); drop(Queue); Notify();
            }
        })?;
        Ok(Self { Shared })
    }
    pub fn Schedule(&self, Snapshot: Snapshot) {
        let mut Queue = self.Shared.0.lock().unwrap_or_else(|Error| Error.into_inner());
        Queue.Pending = Some(Snapshot); self.Shared.1.notify_one();
    }
    pub fn TakeRestore(&self) -> Option<Result<Restoration, String>> {
        self.Shared.0.lock().unwrap_or_else(|Error| Error.into_inner()).Restored.take()
    }
    pub fn TakeCompletion(&self) -> Option<Completion> {
        self.Shared.0.lock().unwrap_or_else(|Error| Error.into_inner()).Completed.take()
    }
    pub fn Flush(&self, Snapshot: Snapshot, Timeout: Duration) -> bool {
        let Generation = Snapshot.Generation;
        self.Schedule(Snapshot);
        let Deadline = Instant::now() + Timeout;
        let mut Queue = self.Shared.0.lock().unwrap_or_else(|Error| Error.into_inner());
        loop {
            if let Some(Completed) = &Queue.Completed {
                if Completed.Generation >= Generation { return Completed.Result.is_ok(); }
            }
            let Remaining = Deadline.saturating_duration_since(Instant::now());
            if Remaining.is_zero() { return false; }
            Queue = self.Shared.1.wait_timeout(Queue, Remaining).unwrap_or_else(|Error| Error.into_inner()).0;
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let mut Queue = self.Shared.0.lock().unwrap_or_else(|Error| Error.into_inner());
        Queue.Stop = true; Queue.Pending = None; self.Shared.1.notify_all();
    }
}

#[cfg(test)]
mod Tests {
    use super::*;
    fn Directory() -> PathBuf {
        let Path = std::env::temp_dir().join(format!("QckPad-Recovery-{:032x}", Nonce()));
        std::fs::create_dir_all(&Path).unwrap(); Path
    }
    fn Tab(Text: &str) -> (Tab, Change) {
        let Text: Vec<u16> = Text.encode_utf16().collect();
        (Tab { Id: 1, Revision: 1, Units: Text.len(), Path: None, Label: None, Encoding: 3, Mode: 1, Zoom: 100,
            Selection: (0, Text.len()), Caret: 0, TopLine: 0, Modified: true, Saved: None }, Change { Id: 1, Revision: 1, Text })
    }
    fn Save(Store: &mut Store, Text: &str, Revision: u64) {
        let (mut Tab, mut Change) = Tab(Text); Tab.Revision = Revision; Change.Revision = Revision;
        Store.Save(&Snapshot { Generation: Revision, Active: 0, Tabs: vec![Tab], Changes: vec![Change], Closing: false }).unwrap();
    }
    #[test]
    fn ManifestRoundtripAndDamageDetection() {
        let (mut Tab, _) = Tab("日本語 😀\r\nnotes");
        Tab.Path = Some("C:\\notes\\日本語.md".into());
        Tab.Saved = Some(Fingerprint::Of(b"original"));
        let Bytes = Encode(9, 0, &[Tab.clone()]).unwrap();
        assert_eq!(Decode(&Bytes).unwrap(), (9, 0, vec![Tab]));
        for Length in 0..Bytes.len() { assert!(Decode(&Bytes[..Length]).is_err()); }
        let mut Corrupt = Bytes; Corrupt[20] ^= 4;
        assert!(Decode(&Corrupt).is_err());
        assert!(Encode(0, 2, &[]).is_err());
    }
    #[test]
    fn BlobContentsAreExactAndPreviousCheckpointSurvivesDamage() {
        let Root = Directory(); let mut Store = Store::New(&Root).unwrap();
        Save(&mut Store, "first 日本語 😀\r\n", 1);
        Save(&mut Store, "second change", 2);
        std::fs::write(Store.Directory.join("session.qks"), b"truncated").unwrap();
        let (_, Tabs) = Store.Read().unwrap();
        assert_eq!(String::from_utf16(&Tabs[0].Text).unwrap(), "first 日本語 😀\r\n");
        Store.Consume(); let _ = std::fs::remove_dir(Root);
    }
    #[test]
    fn MissingNewBlobFallsBackAndOldBlobsAreRetainedForOneGeneration() {
        let Root = Directory(); let mut Store = Store::New(&Root).unwrap();
        Save(&mut Store, "one", 1); Save(&mut Store, "two", 2); Save(&mut Store, "three", 3);
        assert!(!Store.Directory.join("Doc-0000000000000001-0000000000000001.qkt").exists());
        std::fs::remove_file(Store.Directory.join("Doc-0000000000000001-0000000000000003.qkt")).unwrap();
        assert_eq!(String::from_utf16(&Store.Read().unwrap().1[0].Text).unwrap(), "two");
        Store.Consume(); let _ = std::fs::remove_dir(Root);
    }
    #[test]
    fn ActiveWindowsCannotBeClaimedByAnotherReader() {
        let Root = Directory(); let Store = Store::New(&Root).unwrap();
        assert!(Store::Claim(Store.Directory.clone()).is_err());
        Store.Consume(); let _ = std::fs::remove_dir(Root);
    }
    #[test]
    fn ExternalChangesKeepDirtyWorkAsACopyAndNeverOverwriteTheFile() {
        let Root = Directory(); let Original = Root.join("notes.md");
        std::fs::write(&Original, b"changed elsewhere").unwrap();
        let (mut Meta, Change) = Tab("unsaved draft");
        Meta.Path = Some(Original.to_string_lossy().into_owned()); Meta.Saved = Some(Fingerprint::Of(b"old disk text"));
        let mut Tab = RestoredTab { Meta, Text: Change.Text };
        assert!(Reconcile(&mut Tab)); assert!(Tab.Meta.Path.is_none()); assert!(Tab.Meta.Modified);
        assert_eq!(String::from_utf16(&Tab.Text).unwrap(), "unsaved draft");
        assert_eq!(std::fs::read(&Original).unwrap(), b"changed elsewhere");
        std::fs::remove_file(Original).unwrap(); std::fs::remove_dir(Root).unwrap();
    }
    #[test]
    fn CleanTabsReadUpdatedDiskContents() {
        let Root = Directory(); let Original = Root.join("notes.md");
        std::fs::write(&Original, b"latest on disk").unwrap();
        let (mut Meta, Change) = Tab("old disk text");
        Meta.Path = Some(Original.to_string_lossy().into_owned()); Meta.Saved = Some(Fingerprint::Of(b"old disk text")); Meta.Modified = false;
        let mut Tab = RestoredTab { Meta, Text: Change.Text };
        assert!(!Reconcile(&mut Tab)); assert!(!Tab.Meta.Modified);
        assert_eq!(String::from_utf16(&Tab.Text).unwrap(), "latest on disk");
        std::fs::remove_file(Original).unwrap(); std::fs::remove_dir(Root).unwrap();
    }
    #[test]
    fn MetadataOnlyCheckpointReusesTheTextBlob() {
        let Root = Directory(); let mut Store = Store::New(&Root).unwrap();
        Save(&mut Store, "draft", 1);
        let (mut Meta, _) = Tab("draft"); Meta.Selection = (2, 2);
        Store.Save(&Snapshot { Generation: 2, Active: 0, Tabs: vec![Meta], Changes: vec![], Closing: true }).unwrap();
        let (_, Tabs) = Store.Read().unwrap(); assert_eq!(Tabs[0].Meta.Selection, (2, 2));
        assert_eq!(Store.Written.len(), 1);
        Store.Consume(); let _ = std::fs::remove_dir(Root);
    }
}
