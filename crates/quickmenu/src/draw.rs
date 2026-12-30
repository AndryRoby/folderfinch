// The measures and the drawing of one menu panel into memory. The measures were taken from a picture of a classic Windows menu.
use crate::geometry::Area;
use crate::model::{Kind, Icon, Panel, Item};
use crate::font::{self, styl, glyphs};
use crate::canvas::{Color, Picture};
use crate::theme::Theme;

/// Measures in screen pixels at a given scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measures {
    pub m: f32,
    pub row: i32,
    pub line_item: i32,
    pub border: i32,
    pub icon: i32,
    pub x_icon: i32,
    pub x_label: i32,
    pub x_arrow: i32,
    pub font: i32,
    pub searching: i32,
}

impl Measures {
    pub fn fresh(m: f32) -> Measures {
        let k = |x: f32| (x * m).round() as i32;
        Measures { m, row: k(28.0), line_item: k(9.0), border: k(4.0), icon: k(16.0), x_icon: k(13.0), x_label: k(38.0), x_arrow: k(20.0), font: k(14.0), searching: k(36.0) }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Layout {
    pub w: i32,
    /// The height of the window (the screen's at most) and of the whole content.
    pub h: i32,
    pub content: i32,
    pub header: i32,
    /// The top edge and the height of every item in the content, without scrolling.
    pub rows: Vec<(i32, i32)>,
}

impl Layout {
    pub fn fresh(p: &Panel, searching: bool, m: &Measures, max_h: i32) -> Layout {
        let k = |x: f32| (x * m.m).round() as i32;
        let s = styl(m.font, 400);
        let mut w = if searching { k(280.0) } else { k(200.0) };
        let header = if searching { m.searching } else { 0 };
        let mut y = m.border;
        let mut rows = Vec::with_capacity(p.items.len());
        for x in &p.items {
            let h = if x.kind == Kind::Separator { m.line_item } else { m.row };
            if x.kind != Kind::Separator {
                let shortcut = if x.shortcut.is_empty() { 0 } else { font::width(&x.shortcut, s) + k(24.0) };
                w = w.max(m.x_label + font::width(&x.text, s) + shortcut + if x.has_children() { m.x_arrow + k(16.0) } else { k(22.0) });
            }
            rows.push((y, h));
            y += h;
        }
        if p.items.is_empty() {
            y += m.row
        }
        let content = y + m.border;
        Layout { w: w.min(k(480.0)), h: (content + header).min(max_h.max(m.row * 3)), content, header, rows }
    }
    pub fn max_posun(&self) -> i32 {
        (self.content + self.header - self.h).max(0)
    }
    /// The item under a point of the window.
    pub fn submenu(&self, x: i32, y: i32, scroll: i32) -> Option<usize> {
        if x < 0 || x >= self.w || y < self.header || y >= self.h {
            return None;
        }
        let y = y - self.header + scroll;
        self.rows.iter().position(|r| y >= r.0 && y < r.0 + r.1)
    }
    /// The scroll position at which the whole item can be seen.
    pub fn show(&self, i: usize, scroll: i32) -> i32 {
        let Some((y, h)) = self.rows.get(i).copied() else { return scroll };
        let in_view = self.h - self.header;
        scroll.min(y - 4).max(y + h + 4 - in_view).clamp(0, self.max_posun())
    }
}

fn item(o: &mut Picture, p: &Item, r: Area, selected: bool, m: &Measures, t: &Theme) {
    let k = |x: f32| x * m.m;
    let mut pl = o.canvas();
    if p.kind == Kind::Separator {
        let y = r.t + r.h() / 2;
        pl.fill_area(Area::fresh(r.l, y, r.r, y + (m.m.round() as i32).max(1)), t.border);
        return;
    }
    if selected {
        pl.rounded(r.l as f32 + k(4.0), r.t as f32 + k(1.0), r.w() as f32 - k(8.0), r.h() as f32 - k(2.0), k(4.0), t.hover);
    }
    let f = if p.kind == Kind::Waiting { t.text2 } else if p.enabled { t.text } else { t.disabled };
    let centre = |v: i32| r.t + (r.h() - v) / 2;
    if p.checked {
        let z = glyphs(m.icon);
        font::text(&mut pl, "\u{E73E}", r.l + m.x_icon, centre(font::extent("\u{E73E}", z).1), z, f);
    } else {
        match &p.icon {
            Icon::Picture(i) => pl.picture(&i.resized(m.icon, m.icon), r.l + m.x_icon, centre(m.icon), if p.enabled { 1.0 } else { 0.4 }),
            Icon::Glyph(c) => {
                let (z, s) = (glyphs(m.icon), c.to_string());
                let v = font::extent(&s, z).1;
                font::text(&mut pl, &s, r.l + m.x_icon, centre(v), z, if p.enabled { t.accent } else { t.disabled });
            }
            Icon::Blank => {}
        }
    }
    let s = styl(m.font, 400);
    let shortcut_width = if p.shortcut.is_empty() { 0 } else { font::width(&p.shortcut, s) };
    let right_end = r.r - if p.has_children() { m.x_arrow + k(8.0) as i32 } else { k(16.0) as i32 };
    let max = right_end - r.l - m.x_label - if shortcut_width > 0 { shortcut_width + k(16.0) as i32 } else { 0 };
    let y = centre(font::extent("Hg", s).1);
    font::text(&mut pl, &font::shorten(&p.text, s, max), r.l + m.x_label, y, s, f);
    if shortcut_width > 0 {
        font::text(&mut pl, &p.shortcut, right_end - shortcut_width, y, s, t.text2);
    }
    if p.has_children() {
        let z = glyphs((k(10.0)).round() as i32);
        font::text(&mut pl, "\u{E76C}", r.r - m.x_arrow, centre(font::extent("\u{E76C}", z).1), z, t.text2);
    }
}

/// Draws a panel. `ground` may be translucent, then Windows' blurred background shows through it.
pub fn paint(p: &Panel, filter: Option<&str>, r: &Layout, m: &Measures, t: &Theme, ground: Color) -> Picture {
    let mut o = Picture::blank(r.w, r.h, ground.premul());
    let k = |x: f32| (x * m.m).round() as i32;
    let s = styl(m.font, 400);
    if p.items.is_empty() {
        let v = font::extent("Hg", s).1;
        font::text(&mut o.canvas(), crate::language::t("Nič také tu nie je", "Nothing like that here"), m.x_label, r.header + m.border + (m.row - v) / 2, s, t.text2);
    }
    for (i, x) in p.items.iter().enumerate() {
        let (y, h) = (r.rows[i].0 - p.scroll + r.header, r.rows[i].1);
        if y + h > r.header && y < r.h {
            item(&mut o, x, Area::fresh(0, y, r.w, y + h), p.selected == Some(i), m, t)
        }
    }
    let mut pl = o.canvas();
    if let Some(f) = filter {
        for y in 0..r.header {
            pl.row(y, 0, r.w).fill(ground.premul())
        }
        let z = glyphs(m.icon);
        font::text(&mut pl, "\u{E721}", m.x_icon, (r.header - font::extent("\u{E721}", z).1) / 2, z, t.text2);
        let y = (r.header - font::extent("Hg", s).1) / 2;
        let width = font::text(&mut pl, f, m.x_label, y, s, t.text);
        pl.fill_area(Area::fresh(m.x_label + width + 1, y + k(1.0), m.x_label + width + 1 + k(1.0).max(1), y + k(18.0)), t.accent);
        pl.fill_area(Area::fresh(0, r.header - k(1.0).max(1), r.w, r.header), t.border);
    }
    // arrows when the menu is taller than the screen
    let z = glyphs(k(10.0));
    for (is_so, glyph, y) in [(p.scroll > 0, "\u{E70E}", r.header), (p.scroll < r.max_posun(), "\u{E70D}", r.h - k(16.0))] {
        if is_so {
            for v in y..(y + k(16.0)).min(r.h) {
                pl.row(v, 0, r.w).fill(ground.premul())
            }
            font::text(&mut pl, glyph, (r.w - k(10.0)) / 2, y + k(3.0), z, t.text2);
        }
    }
    o
}

/// The menu's colours: light ones from a picture, dark ones from the menus of Windows 11.
pub fn colors(t: Theme) -> (Theme, Color) {
    if t.dark {
        (Theme { hover: Color(0x16FF_FFFF), ..t }, Color::rgb(0x2C_2C2C))
    } else {
        (Theme { hover: Color(0x0D00_0000), border: Color(0x1A00_0000), accent: t.accent, ..t }, Color::rgb(0xF0_EEF1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Action;

    fn panel(n: usize) -> Panel {
        let mut v: Vec<Item> = (0..n).map(|i| Item::new_item(&format!("Položka číslo {i}"), Action::Nothing)).collect();
        v[1] = Item::line_item();
        v[2].shortcut = "Ctrl+Shift+C".into();
        v[3].kind = Kind::Submenu(vec![]);
        Panel { items: v, selected: Some(2), scroll: 0 }
    }

    #[test]
    fn a_point_finds_the_item_at_every_scale() {
        for m in [1.0, 1.25, 1.5, 2.0] {
            let m = Measures::fresh(m);
            let p = panel(10);
            let r = Layout::fresh(&p, false, &m, 5000);
            assert_eq!(r.max_posun(), 0);
            for (i, (y, h)) in r.rows.iter().enumerate() {
                assert_eq!(r.submenu(5, *y, 0), Some(i));
                assert_eq!(r.submenu(5, y + h - 1, 0), Some(i));
            }
            assert_eq!((r.submenu(5, 0, 0), r.submenu(-1, 20, 0), r.submenu(r.w, 20, 0), r.submenu(5, r.h, 0)), (None, None, None, None));
            let o = paint(&p, None, &r, &m, &Theme::new_item(false, None), Color::rgb(0xF0F0F0));
            assert_eq!((o.w, o.h), (r.w, r.h));
            assert!(o.opaque());
        }
    }

    #[test]
    fn a_long_menu_scrolls_and_the_selection_is_seen() {
        let m = Measures::fresh(1.0);
        let p = panel(60);
        let r = Layout::fresh(&p, true, &m, 600);
        assert_eq!(r.h, 600);
        assert!(r.max_posun() > 900);
        for i in [0, 30, 59, 3] {
            let scroll = r.show(i, 0);
            let y = r.rows[i].0 - scroll + r.header;
            assert!(y >= r.header && y + r.rows[i].1 <= r.h, "{i} {scroll} {y}");
        }
    }

    /// The text must fit: a panel is as wide as its longest item, a longer one is shortened and does not run under the arrow.
    #[test]
    fn the_text_does_not_run_under_the_arrow() {
        let m = Measures::fresh(1.0);
        let t = Theme::new_item(false, None);
        let long_text = Item { kind: Kind::Submenu(vec![]), ..Item::new_item(&"Veľmi dlhý názov programu ".repeat(5), Action::Nothing) };
        let p = Panel { items: vec![long_text], ..Default::default() };
        let r = Layout::fresh(&p, false, &m, 600);
        assert_eq!(r.w, 480);
        let o = paint(&p, None, &r, &m, &t, Color::rgb(0xFFFFFF));
        let empty_column = |x: i32| (0..r.h).all(|y| o.at(x, y) == 0xFFFF_FFFF);
        assert!((r.w - 27..r.w - 21).all(empty_column));
    }
}
