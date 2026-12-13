//! Bounded derived geometry. Text, selection and pixels are never cached here.
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub Window: usize,
    pub Document: u64,
    pub Revision: u64,
    pub Epoch: u64,
    pub Font: usize,
    pub Dpi: u32,
    pub Zoom: i32,
    pub View: (i32, i32, i32, i32),
    pub FirstLine: usize,
    pub ScrollX: i32,
}

#[derive(Default)]
pub struct Cache {
    Key: Option<Key>,
    Points: HashMap<usize, Option<(i32, i32)>>,
    Lines: HashMap<usize, Option<usize>>,
    #[cfg(test)]
    Queries: usize,
}

impl Cache {
    pub fn Begin(&mut self, Key: Key) {
        if self.Key != Some(Key) {
            self.Points.clear(); self.Lines.clear(); self.Key = Some(Key);
        }
    }
    pub fn Point(&mut self, Index: usize, Fetch: impl FnOnce() -> Option<(i32, i32)>) -> Option<(i32, i32)> {
        if let Some(&Point) = self.Points.get(&Index) { return Point; }
        #[cfg(test)]
        { self.Queries += 1; }
        let Point = Fetch();
        if self.Points.len() < 1024 { self.Points.insert(Index, Point); }
        Point
    }
    pub fn Line(&mut self, Index: usize, Fetch: impl FnOnce() -> Option<usize>) -> Option<usize> {
        if let Some(&Line) = self.Lines.get(&Index) { return Line; }
        #[cfg(test)]
        { self.Queries += 1; }
        let Line = Fetch();
        if self.Lines.len() < 256 { self.Lines.insert(Index, Line); }
        Line
    }
    #[cfg(test)]
    pub fn Queries(&self) -> usize { self.Queries }
}

#[cfg(test)]
mod Tests {
    use super::*;
    fn Key() -> Key {
        Key { Window: 1, Document: 2, Revision: 3, Epoch: 4, Font: 5, Dpi: 96, Zoom: 100,
            View: (16, 16, 800, 600), FirstLine: 0, ScrollX: 0 }
    }
    #[test]
    fn UnchangedGeometryReusesBothValidAndMissingResults() {
        let mut Cache = Cache::default(); Cache.Begin(Key());
        assert_eq!(Cache.Point(10, || Some((80, 16))), Some((80, 16)));
        assert_eq!(Cache.Point(11, || None), None);
        assert_eq!(Cache.Line(0, || Some(0)), Some(0));
        Cache.Begin(Key());
        assert_eq!(Cache.Point(10, || panic!("cached point queried again")), Some((80, 16)));
        assert_eq!(Cache.Point(11, || panic!("cached missing point queried again")), None);
        assert_eq!(Cache.Line(0, || panic!("cached line queried again")), Some(0));
    }
    #[test]
    fn EveryLayoutIdentityChangeInvalidatesGeometry() {
        let Original = Key();
        for Changed in [Key { Window: 9, ..Original }, Key { Document: 9, ..Original },
            Key { Revision: 9, ..Original }, Key { Epoch: 9, ..Original }, Key { Font: 9, ..Original },
            Key { Dpi: 144, ..Original }, Key { Zoom: 150, ..Original },
            Key { View: (16, 16, 900, 600), ..Original }, Key { FirstLine: 9, ..Original }, Key { ScrollX: 9, ..Original }] {
            let mut Cache = Cache::default(); Cache.Begin(Original);
            Cache.Point(1, || Some((1, 1))); Cache.Begin(Changed);
            assert_eq!(Cache.Point(1, || Some((2, 2))), Some((2, 2)));
        }
    }
    #[test]
    fn CacheStorageIsBoundedEvenForComplexVisibleText() {
        let mut Cache = Cache::default(); Cache.Begin(Key());
        for Index in 0..5000 { Cache.Point(Index, || None); Cache.Line(Index, || None); }
        assert_eq!(Cache.Points.len(), 1024); assert_eq!(Cache.Lines.len(), 256);
    }
}
