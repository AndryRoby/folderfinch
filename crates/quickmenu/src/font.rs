// Text through GDI into a coverage mask: works without a window and does not load DirectWrite (little memory).
// All the state is per thread and can be thrown away (`release`), so that nothing stays in memory.
use crate::canvas::{Color, Mask, Canvas};
use crate::geometry::Area;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;

/// A font: size in screen pixels (scaled already), weight 400 or 600, family 0 text, 1 fixed width, 2 Windows' symbols (Segoe Fluent Icons).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Style {
    pub size: i32,
    pub weight: u16,
    pub family: u8,
}

pub const fn styl(size: i32, weight: u16) -> Style {
    Style { size, weight, family: 0 }
}

struct FontState {
    dc: HDC,
    fonts: HashMap<Style, HFONT>,
    dib: Option<(HBITMAP, *mut u32, i32, i32)>,
}

thread_local! {
    static STATE: RefCell<Option<FontState>> = const { RefCell::new(None) };
}

pub const fn glyphs(size: i32) -> Style {
    Style { size, weight: 400, family: 2 }
}

pub fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

impl FontState {
    fn blank() -> FontState {
        unsafe {
            let dc = CreateCompatibleDC(None);
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, windows::Win32::Foundation::COLORREF(0xFF_FFFF));
            FontState { dc, fonts: HashMap::new(), dib: None }
        }
    }

    fn font(&mut self, s: Style) {
        let dc = self.dc;
        let f = *self.fonts.entry(s).or_insert_with(|| unsafe {
            let attempt = |family: &str, weight: i32| {
                CreateFontW(-s.size, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, PCWSTR(w(family).as_ptr()))
            };
            let is_there = |f: HFONT, family: &str| {
                SelectObject(dc, f.into());
                let mut b = [0u16; 64];
                let n = GetTextFaceW(dc, Some(&mut b)).max(1) as usize - 1;
                String::from_utf16_lossy(&b[..n.min(63)]).eq_ignore_ascii_case(family)
            };
            let candidates: &[(&str, i32)] = match (s.family, s.weight >= 600) {
                (2, _) => &[("Segoe Fluent Icons", 400), ("Segoe MDL2 Assets", 400)],
                (1, _) => &[("Cascadia Mono", 400), ("Consolas", 400)],
                // "Segoe UI Variable Text" at weight 600 is only thickened artificially, the real cut is a family of its own
                (_, true) => &[("Segoe UI Variable Text Semibold", 400), ("Segoe UI Semibold", 400)],
                _ => &[("Segoe UI Variable Text", 400)],
            };
            for (r, v) in candidates {
                let f = attempt(r, *v);
                if is_there(f, r) {
                    return f;
                }
                SelectObject(dc, GetStockObject(SYSTEM_FONT));
                let _ = DeleteObject(f.into());
            }
            attempt("Segoe UI", s.weight as i32)
        });
        unsafe { SelectObject(dc, f.into()) };
    }

    fn prepare(&mut self, width: i32, height: i32) -> *mut u32 {
        if let Some((b, p, dw, dh)) = self.dib {
            if dw >= width && dh >= height {
                return p;
            }
            unsafe {
                SelectObject(self.dc, GetStockObject(BLACK_BRUSH));
                let small = CreateBitmap(1, 1, 1, 1, None);
                SelectObject(self.dc, small.into());
                let _ = DeleteObject(b.into());
            }
        }
        let (dw, dh) = ((width + 127) & !63, (height + 31) & !15);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: dw, biHeight: -dh, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut p = std::ptr::null_mut();
        unsafe {
            match CreateDIBSection(Some(self.dc), &bi, DIB_RGB_COLORS, &mut p, None, 0) {
                Ok(b) => {
                    SelectObject(self.dc, b.into());
                    self.dib = Some((b, p as *mut u32, dw, dh));
                    p as *mut u32
                }
                Err(_) => {
                    self.dib = None;
                    std::ptr::null_mut()
                }
            }
        }
    }
}

impl Drop for FontState {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            for f in self.fonts.values() {
                let _ = DeleteObject((*f).into());
            }
            if let Some((b, ..)) = self.dib {
                let _ = DeleteObject(b.into());
            }
        }
    }
}

fn with_state<T>(f: impl FnOnce(&mut FontState) -> T) -> T {
    STATE.with(|s| f(s.borrow_mut().get_or_insert_with(FontState::blank)))
}

/// Throws away the fonts and the working bitmap of this thread.
pub fn release() {
    STATE.with(|s| *s.borrow_mut() = None);
}

/// The width and height of a line of text in pixels.
pub fn extent(t: &str, s: Style) -> (i32, i32) {
    with_state(|st| {
        st.font(s);
        let v: Vec<u16> = t.encode_utf16().collect();
        let mut r = SIZE::default();
        unsafe {
            if v.is_empty() {
                let mut m = TEXTMETRICW::default();
                let _ = GetTextMetricsW(st.dc, &mut m);
                return (0, m.tmHeight);
            }
            let _ = GetTextExtentPoint32W(st.dc, &v, &mut r);
        }
        (r.cx, r.cy)
    })
}

pub fn width(t: &str, s: Style) -> i32 {
    extent(t, s).0
}

/// Shortens a text with an ellipsis so that it fits the width.
pub fn shorten(t: &str, s: Style, max: i32) -> String {
    if width(t, s) <= max {
        return t.to_string();
    }
    let zn: Vec<char> = t.chars().collect();
    let (mut a, mut b) = (0, zn.len());
    let attempt = |n: usize| zn[..n].iter().collect::<String>().trim_end().to_string() + "…";
    while a < b {
        let m = (a + b).div_ceil(2);
        if width(&attempt(m), s) <= max {
            a = m
        } else {
            b = m - 1
        }
    }
    attempt(a)
}

/// Breaks a text into lines by width (between words, existing breaks stay).
pub fn wrap(t: &str, s: Style, max: i32) -> Vec<String> {
    let mut out = Vec::new();
    for paragraph in t.split('\n') {
        let mut r = String::new();
        for word in paragraph.split(' ') {
            let k = if r.is_empty() { word.to_string() } else { format!("{r} {word}") };
            if !r.is_empty() && width(&k, s) > max {
                out.push(std::mem::replace(&mut r, word.to_string()));
            } else {
                r = k;
            }
        }
        out.push(r);
    }
    out
}

/// The mask of a text with the line's top left corner at (x, y).
pub fn mask(t: &str, x: i32, y: i32, s: Style) -> Option<Mask> {
    with_state(|st| {
        st.font(s);
        let mut v: Vec<u16> = t.encode_utf16().collect();
        if v.is_empty() {
            return None;
        }
        let mut r = SIZE::default();
        // the overhang left and right: slanted and wide characters stick out of the measured width
        let k = s.size / 4 + 2;
        unsafe {
            let _ = GetTextExtentPoint32W(st.dc, &v, &mut r);
            let (mw, mh) = (r.cx + 2 * k, r.cy + 2);
            let p = st.prepare(mw, mh);
            if p.is_null() {
                return None;
            }
            let dw = st.dib.map(|d| d.2).unwrap_or(0);
            for i in 0..mh {
                std::slice::from_raw_parts_mut(p.add((i * dw) as usize), mw as usize).fill(0);
            }
            let mut o = RECT { left: k, top: 0, right: mw, bottom: mh };
            DrawTextW(st.dc, &mut v, &mut o, DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP | DT_LEFT | DT_TOP);
            let _ = GdiFlush();
            let mut m = Mask::new_item(Area::fresh(x - k, y, x - k + mw, y + mh));
            for i in 0..mh {
                let z = std::slice::from_raw_parts(p.add((i * dw) as usize), mw as usize);
                for (c, b) in m.a[(i * mw) as usize..].iter_mut().zip(z) {
                    *c = (b >> 8) as u8;
                }
            }
            Some(m)
        }
    })
}

/// Writes a line of text, returns its width.
pub fn text(p: &mut Canvas, t: &str, x: i32, y: i32, s: Style, f: Color) -> i32 {
    let (sw, sh) = extent(t, s);
    let k = s.size / 4 + 2;
    if Area::fresh(x - k, y, x + sw + k, y + sh + 2).intersection(p.clip).is_void() {
        return sw;
    }
    if let Some(m) = mask(t, x, y, s) {
        p.mask(&m, f);
    }
    sw
}

/// A text in the middle of a rectangle.
pub fn text_centred(p: &mut Canvas, t: &str, o: Area, s: Style, f: Color) {
    let (sw, sh) = extent(t, s);
    text(p, t, o.l + (o.w() - sw) / 2, o.t + (o.h() - sh) / 2, s, f);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Picture;

    #[test]
    fn text_is_drawn_and_shortened() {
        let s = styl(16, 400);
        let mut o = Picture::blank(300, 40, 0xFF00_0000);
        let n = text(&mut o.canvas(), "Ponuka ľščťžý žlto", 10, 8, s, Color::rgb(0xFF_FFFF));
        assert!(n > 60 && n < 200, "šírka {n}");
        assert!(o.px.iter().filter(|p| **p & 255 > 128).count() > 100);
        assert!(o.opaque());
        let k = shorten("Veľmi dlhý názov okna, ktorý sa nezmestí", s, 90);
        assert!(k.ends_with('…') && width(&k, s) <= 90, "{k}");
        assert_eq!(wrap("jeden dva tri", s, 1).len(), 3);
        release();
    }
}
