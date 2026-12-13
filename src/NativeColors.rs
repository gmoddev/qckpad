//! Tint the glyphs Windows already shaped and painted. No font reimplementation.

use windows_sys::Win32::Foundation::{COLORREF, RECT};
use windows_sys::Win32::Graphics::Gdi::*;

fn Rgb(Color: COLORREF) -> u32 {
    ((Color & 255) << 16) | (Color & 0xFF00) | ((Color >> 16) & 255)
}

/// Preserve the native glyph's per-channel coverage, including ClearType edges.
fn Tint(Pixel: u32, Background: u32, Foreground: u32, Color: u32) -> u32 {
    if Pixel & 0xFF_FFFF == Background { return Pixel; }
    if Pixel & 0xFF_FFFF == Foreground { return (Pixel & 0xFF00_0000) | Color; }
    let mut Output = Pixel & 0xFF00_0000;
    for Shift in [0, 8, 16] {
        let (Value, Back, Front, Target) = (
            ((Pixel >> Shift) & 255) as i32, ((Background >> Shift) & 255) as i32,
            ((Foreground >> Shift) & 255) as i32, ((Color >> Shift) & 255) as i32,
        );
        let Coverage = if Front == Back { 0 } else { ((Value - Back) * 255 / (Front - Back)).clamp(0, 255) };
        let Channel = (Back + (Target - Back) * Coverage / 255).clamp(0, 255) as u32;
        Output |= Channel << Shift;
    }
    Output
}

pub struct Painter {
    Dc: HDC,
    Bitmap: HBITMAP,
    Previous: HGDIOBJ,
    Pixels: *mut u32,
    Width: i32,
    Height: i32,
}

impl Default for Painter {
    fn default() -> Self {
        Self { Dc: std::ptr::null_mut(), Bitmap: std::ptr::null_mut(), Previous: std::ptr::null_mut(),
            Pixels: std::ptr::null_mut(), Width: 0, Height: 0 }
    }
}

impl Painter {
    fn Ensure(&mut self, Source: HDC, Width: i32, Height: i32) -> bool {
        if !self.Dc.is_null() && Width <= self.Width && Height <= self.Height { return true; }
        self.Release();
        // A viewport row, never a document-sized bitmap.
        if Width <= 0 || Height <= 0 || Width > 32768 || Height > 4096 || Width as i64 * Height as i64 > 8 * 1024 * 1024 { return false; }
        unsafe {
            self.Dc = CreateCompatibleDC(Source);
            if self.Dc.is_null() { return false; }
            let mut Info: BITMAPINFO = std::mem::zeroed();
            Info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            Info.bmiHeader.biWidth = Width;
            Info.bmiHeader.biHeight = -Height;
            Info.bmiHeader.biPlanes = 1;
            Info.bmiHeader.biBitCount = 32;
            Info.bmiHeader.biCompression = BI_RGB;
            let mut Pixels = std::ptr::null_mut();
            self.Bitmap = CreateDIBSection(Source, &Info, DIB_RGB_COLORS, &mut Pixels, std::ptr::null_mut(), 0);
            if self.Bitmap.is_null() { self.Release(); return false; }
            self.Previous = SelectObject(self.Dc, self.Bitmap);
            if self.Previous.is_null() || self.Previous as isize == -1 {
                self.Previous = std::ptr::null_mut();
                self.Release();
                return false;
            }
            self.Pixels = Pixels.cast();
            self.Width = Width;
            self.Height = Height;
            true
        }
    }

    pub fn Paint(&mut self, Destination: HDC, Rect: RECT, Background: COLORREF, Foreground: COLORREF, Color: COLORREF) {
        let (Width, Height) = (Rect.right - Rect.left, Rect.bottom - Rect.top);
        if !self.Ensure(Destination, Width, Height) { return; }
        unsafe {
            if BitBlt(self.Dc, 0, 0, Width, Height, Destination, Rect.left, Rect.top, SRCCOPY) == 0 { return; }
            GdiFlush(); // DIB memory is accessed only after pending GDI writes complete.
            let Pixels = std::slice::from_raw_parts_mut(self.Pixels, self.Width as usize * self.Height as usize);
            let (Background, Foreground, Color) = (Rgb(Background), Rgb(Foreground), Rgb(Color));
            for Y in 0..Height as usize {
                for Pixel in &mut Pixels[Y * self.Width as usize..Y * self.Width as usize + Width as usize] {
                    *Pixel = Tint(*Pixel, Background, Foreground, Color);
                }
            }
            BitBlt(Destination, Rect.left, Rect.top, Width, Height, self.Dc, 0, 0, SRCCOPY);
        }
    }

    fn Release(&mut self) {
        unsafe {
            if !self.Dc.is_null() {
                if !self.Previous.is_null() { SelectObject(self.Dc, self.Previous); }
                DeleteDC(self.Dc);
            }
            if !self.Bitmap.is_null() { DeleteObject(self.Bitmap); }
        }
        self.Dc = std::ptr::null_mut();
        self.Bitmap = std::ptr::null_mut();
        self.Previous = std::ptr::null_mut();
        self.Pixels = std::ptr::null_mut();
        self.Width = 0;
        self.Height = 0;
    }
}

impl Drop for Painter {
    fn drop(&mut self) { self.Release(); }
}

#[cfg(test)]
mod Tests {
    use super::*;

    #[test]
    fn BackgroundIsUnchangedAndSolidGlyphsGetTheRequestedColor() {
        for (Back, Front, Target) in [(0xFFFFFF, 0x000000, 0x116329), (0x111111, 0xEEEEEE, 0x7EE787)] {
            assert_eq!(Tint(Back, Back, Front, Target), Back);
            assert_eq!(Tint(Front, Back, Front, Target), Target);
        }
    }

    #[test]
    fn NativeAntialiasCoverageAndPixelAlphaArePreserved() {
        assert_eq!(Tint(0xAA808080, 0, 0xFFFFFF, 0x00FF00), 0xAA008000);
        assert_eq!(Rgb(0x0087E77E), 0x007EE787);
    }
}
