// The menu's state without a window: panels, selection, keys, typing to narrow it down. An event in, a decision out.
use crate::config::plain;
use crate::canvas::Picture;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    Blank,
    Glyph(char),
    Picture(Rc<Picture>),
}

/// What is to happen after a choice. Every one holds a finished value, nothing is put together only when it is run.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Nothing,
    /// An item of Windows by its number in the helper; the verb is for counting and for a replacement when the helper crashes.
    Windows { id: u32, verb: String },
    /// An item from memory: its number is found once today's list is in.
    ByName { verb: String, text: String },
    /// A basic command of Windows by name (open, cut...), until the helper has a list or when it has none.
    Verb(String),
    OpenPlace(String),
    Run { elevated: bool, program: String, args: Vec<String> },
    CopyText(String),
    Attribute(u32),
    Ownership,
    Host(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Vec,
    Separator,
    Submenu(Vec<Item>),
    /// A program's submenu whose content is not here yet.
    PendingSubmenu(u32),
    /// The line shown until the programs answer; it cannot be chosen.
    Waiting,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// A lasting name for counting use (the verb or the path of names), independent of the order.
    pub name_key: String,
    pub text: String,
    pub shortcut: String,
    pub icon: Icon,
    pub kind: Kind,
    pub enabled: bool,
    pub checked: bool,
    pub main_item: bool,
    pub action: Action,
}

impl Item {
    pub fn new_item(text: &str, action: Action) -> Item {
        Item { name_key: text.into(), text: text.into(), shortcut: String::new(), icon: Icon::Blank, kind: Kind::Vec, enabled: true, checked: false, main_item: false, action }
    }
    pub fn line_item() -> Item {
        Item { kind: Kind::Separator, enabled: false, ..Item::new_item("", Action::Nothing) }
    }
    pub fn selectable(&self) -> bool {
        self.enabled && !matches!(self.kind, Kind::Separator | Kind::Waiting)
    }
    pub fn has_children(&self) -> bool {
        matches!(self.kind, Kind::Submenu(_) | Kind::PendingSubmenu(_))
    }
}

/// Tidies a list: separators at the ends and double ones go, and so do empty submenus.
pub fn tidy(v: Vec<Item>) -> Vec<Item> {
    let mut o: Vec<Item> = Vec::with_capacity(v.len());
    for mut p in v {
        if let Kind::Submenu(d) = p.kind {
            let d = tidy(d);
            if d.is_empty() {
                continue;
            }
            p.kind = Kind::Submenu(d);
        }
        if p.kind == Kind::Separator && o.last().map(|x| x.kind == Kind::Separator).unwrap_or(true) {
            continue;
        }
        o.push(p);
    }
    while o.last().map(|x| x.kind == Kind::Separator).unwrap_or(false) {
        o.pop();
    }
    o
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Back,
    Home,
    End,
    Glyph(char),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Outcome {
    Nothing,
    Repaint,
    /// The number or the content of the panels has changed, the windows have to be measured again.
    Panels,
    /// The content of a program's submenu is needed.
    Load(u32),
    Close,
    Selection(Item),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Panel {
    pub items: Vec<Item>,
    pub selected: Option<usize>,
    /// How many pixels the list is scrolled (a menu longer than the screen).
    pub scroll: i32,
}

/// For how many ms after a change of the list a click does not count: the item under the finger has just been replaced.
pub const PROTECTION_MS: u64 = 350;

pub struct Menu {
    root: Vec<Item>,
    pub panels: Vec<Panel>,
    pub filter: String,
    changed_ms: Option<u64>,
}

impl Menu {
    pub fn new_item(root: Vec<Item>) -> Menu {
        Menu { panels: vec![Panel { items: root.clone(), ..Default::default() }], root, filter: String::new(), changed_ms: None }
    }

    /// New content (the programs are in). The selection and the open submenus are kept by name, not by position.
    pub fn swap(&mut self, root: Vec<Item>, now_ms: u64) {
        let old_ones: Vec<(Option<String>, i32)> = self.panels.iter().map(|p| (p.selected.and_then(|i| p.items.get(i)).map(|x| x.name_key.clone()), p.scroll)).collect();
        let before: Vec<String> = self.panels[0].items.iter().map(|x| x.name_key.clone()).collect();
        self.root = root;
        if !self.filter.is_empty() {
            let k = old_ones[0].0.clone();
            self.narrow();
            if let Some(i) = k.and_then(|k| self.panels[0].items.iter().position(|x| x.name_key == k)) {
                self.panels[0].selected = Some(i)
            }
        } else {
            let mut v = vec![Panel { items: self.root.clone(), ..Default::default() }];
            for (i, (k, scroll)) in old_ones.iter().enumerate() {
                v[i].scroll = *scroll;
                v[i].selected = k.as_ref().and_then(|k| v[i].items.iter().position(|x| x.name_key == *k && x.selectable()));
                if i + 1 == old_ones.len() {
                    break;
                }
                match v[i].selected.map(|j| v[i].items[j].kind.clone()) {
                    Some(Kind::Submenu(d)) => v.push(Panel { items: d, ..Default::default() }),
                    _ => break,
                }
            }
            self.panels = v;
        }
        if before != self.panels[0].items.iter().map(|x| x.name_key.clone()).collect::<Vec<_>>() {
            self.changed_ms = Some(now_ms)
        }
    }

    fn narrow(&mut self) {
        let f = plain(&self.filter);
        let items = if f.trim().is_empty() { self.root.clone() } else { search(&self.root, &f) };
        let selected = if f.trim().is_empty() { None } else { items.iter().position(Item::selectable) };
        self.panels = vec![Panel { items, selected, scroll: 0 }];
    }

    /// The pointer over an item of a panel. The window opens a submenu only after a while, through `open`.
    pub fn hover(&mut self, panel: usize, i: Option<usize>) -> Outcome {
        if panel >= self.panels.len() {
            return Outcome::Nothing;
        }
        let i = i.filter(|i| self.panels[panel].items.get(*i).map(Item::selectable).unwrap_or(false));
        // the pointer on its way to a submenu: the empty room of the parent panel does not clear the selection
        if i.is_none() && panel + 1 < self.panels.len() {
            return Outcome::Nothing;
        }
        if self.panels[panel].selected == i {
            return Outcome::Nothing;
        }
        self.panels[panel].selected = i;
        Outcome::Repaint
    }

    /// Brings the open panels in line with the selection in a panel (after the pointer's delay).
    pub fn open(&mut self, panel: usize) -> Outcome {
        let Some(p) = self.panels.get(panel) else { return Outcome::Nothing };
        let kind = p.selected.and_then(|i| p.items.get(i)).map(|x| x.kind.clone());
        let had = self.panels.len() > panel + 1;
        match kind {
            Some(Kind::Submenu(d)) => {
                if had && self.panels[panel + 1].items == d {
                    return Outcome::Nothing;
                }
                self.panels.truncate(panel + 1);
                self.panels.push(Panel { items: d, ..Default::default() });
                Outcome::Panels
            }
            Some(Kind::PendingSubmenu(id)) => {
                self.panels.truncate(panel + 1);
                Outcome::Load(id)
            }
            _ if had => {
                self.panels.truncate(panel + 1);
                Outcome::Panels
            }
            _ => Outcome::Nothing,
        }
    }

    pub fn click(&mut self, panel: usize, i: usize, now_ms: u64) -> Outcome {
        if self.changed_ms.map(|z| now_ms.saturating_sub(z) < PROTECTION_MS).unwrap_or(false) {
            return Outcome::Nothing;
        }
        self.selection(panel, i)
    }

    fn selection(&mut self, panel: usize, i: usize) -> Outcome {
        let Some(p) = self.panels.get(panel).and_then(|p| p.items.get(i)).cloned() else { return Outcome::Nothing };
        if !p.selectable() {
            return Outcome::Nothing;
        }
        self.panels[panel].selected = Some(i);
        if p.has_children() {
            return self.open(panel);
        }
        Outcome::Selection(p)
    }

    fn step(&mut self, lower: bool) -> Outcome {
        let p = self.panels.last_mut().expect("panel");
        let n = p.items.len();
        if n == 0 {
            return Outcome::Nothing;
        }
        let mut i = p.selected.unwrap_or(if lower { n - 1 } else { 0 });
        for _ in 0..n {
            i = if lower { (i + 1) % n } else { (i + n - 1) % n };
            if p.items[i].selectable() {
                p.selected = Some(i);
                return Outcome::Repaint;
            }
        }
        Outcome::Nothing
    }

    pub fn key(&mut self, k: Key) -> Outcome {
        let top = self.panels.len() - 1;
        match k {
            Key::Down => self.step(true),
            Key::Up => self.step(false),
            Key::Home | Key::End => {
                self.panels[top].selected = None;
                self.step(k == Key::Home)
            }
            Key::Right | Key::Enter => {
                let Some(i) = self.panels[top].selected else { return Outcome::Nothing };
                let deti = self.panels[top].items[i].has_children();
                if k == Key::Right && !deti {
                    return Outcome::Nothing;
                }
                let v = self.selection(top, i);
                if v == Outcome::Panels {
                    self.step(true);
                }
                v
            }
            Key::Left if top > 0 => {
                self.panels.pop();
                Outcome::Panels
            }
            Key::Left => Outcome::Nothing,
            Key::Esc if !self.filter.is_empty() => {
                self.filter.clear();
                self.narrow();
                Outcome::Panels
            }
            Key::Esc if top > 0 => {
                self.panels.pop();
                Outcome::Panels
            }
            Key::Esc => Outcome::Close,
            Key::Back => {
                if self.filter.pop().is_none() {
                    return Outcome::Nothing;
                }
                self.narrow();
                Outcome::Panels
            }
            Key::Glyph(c) if !c.is_control() && !(c == ' ' && self.filter.is_empty()) && self.filter.chars().count() < 40 => {
                self.filter.push(c);
                self.narrow();
                Outcome::Panels
            }
            Key::Glyph(_) => Outcome::Nothing,
        }
    }
}

/// How well a text fits what is searched: 0 at its start, 1 at the start of a word, 2 inside, 3 the letters in order; nothing when it does not.
fn fits(text: &str, f: &str) -> Option<u8> {
    let t = plain(text);
    if t.starts_with(f) {
        return Some(0);
    }
    if let Some(i) = t.find(f) {
        let word = t.match_indices(f).any(|(i, _)| t[..i].chars().next_back().map(|c| !c.is_alphanumeric()).unwrap_or(true));
        let _ = i;
        return Some(if word { 1 } else { 2 });
    }
    if f.chars().count() < 2 {
        return None;
    }
    let mut z = t.chars();
    f.chars().filter(|c| *c != ' ').all(|c| z.any(|x| x == c)).then_some(3)
}

/// Searches all levels, the best on top; an item of a submenu carries the submenu's name before it.
fn search(root: &[Item], f: &str) -> Vec<Item> {
    fn gather(v: &[Item], path_text: &str, f: &str, depth: u8, o: &mut Vec<(u8, u8, Item)>) {
        for p in v {
            let full = if path_text.is_empty() { p.text.clone() } else { format!("{path_text} › {}", p.text) };
            if p.selectable() {
                // the most used items on top also carry the submenu's name in their text; only the own name is searched
                if let Some(k) = fits(p.text.rsplit(" › ").next().unwrap_or(&p.text), f) {
                    if !o.iter().any(|x| x.2.name_key == p.name_key && x.2.action == p.action && !p.has_children()) {
                        o.push((k, depth, Item { text: full.clone(), ..p.clone() }));
                    }
                }
            }
            if let Kind::Submenu(d) = &p.kind {
                gather(d, &full, f, depth + 1, o);
            }
        }
    }
    let mut o = Vec::new();
    gather(root, "", f, 0, &mut o);
    // letters "in order" only when there is nothing better, or narrowing down would not narrow
    if o.iter().any(|x| x.0 < 3) {
        o.retain(|x| x.0 < 3)
    }
    // with the same fit the shorter name: "properties" is Properties rather than File properties
    o.sort_by_key(|x| (x.0, x.1, x.2.text.chars().count()));
    o.into_iter().map(|x| x.2).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(t: &str) -> Item {
        Item::new_item(t, Action::OpenPlace(t.into()))
    }
    fn submenu(t: &str, d: Vec<Item>) -> Item {
        Item { kind: Kind::Submenu(d), action: Action::Nothing, ..Item::new_item(t, Action::Nothing) }
    }
    fn pattern() -> Vec<Item> {
        vec![p("Otvoriť"), Item::line_item(), submenu("Terminál", vec![p("Príkazový riadok"), p("PowerShell")]), p("Kopírovať"), Item { enabled: false, ..p("Prilepiť") }, p("Vlastnosti")]
    }

    #[test]
    fn tidying() {
        let c = Item::line_item;
        let v = tidy(vec![c(), p("a"), c(), submenu("prázdna", vec![c()]), c(), p("b"), c()]);
        assert_eq!(v.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["a", "", "b"]);
    }

    #[test]
    fn keys_skip_a_separator_and_a_disabled_item() {
        let mut m = Menu::new_item(pattern());
        let mut visited = vec![];
        for _ in 0..5 {
            m.key(Key::Down);
            visited.push(m.panels[0].selected.unwrap())
        }
        assert_eq!(visited, [0, 2, 3, 5, 0]);
        m.key(Key::Up);
        assert_eq!(m.panels[0].selected, Some(5));
        m.key(Key::Home);
        m.key(Key::Down);
        assert_eq!(m.key(Key::Right), Outcome::Panels);
        assert_eq!((m.panels.len(), m.panels[1].selected), (2, Some(0)));
        assert_eq!(m.key(Key::Esc), Outcome::Panels);
        assert_eq!(m.key(Key::Esc), Outcome::Close);
    }

    #[test]
    fn typing_narrows_submenus_too_and_esc_takes_it_back() {
        let mut m = Menu::new_item(pattern());
        for c in "pow".chars() {
            m.key(Key::Glyph(c));
        }
        assert_eq!(m.panels[0].items.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["Terminál › PowerShell"]);
        assert!(matches!(m.key(Key::Enter), Outcome::Selection(x) if x.name_key == "PowerShell"));
        m.key(Key::Esc);
        assert_eq!(m.panels[0].items.len(), 6);
        for c in "kopir".chars() {
            m.key(Key::Glyph(c));
        }
        assert_eq!(m.panels[0].items[0].text, "Kopírovať");
        m.key(Key::Glyph('x'));
        assert!(m.panels[0].items.is_empty());
        assert_eq!(m.key(Key::Enter), Outcome::Nothing);
        assert_eq!(m.key(Key::Down), Outcome::Nothing);
        m.key(Key::Back);
        assert_eq!(m.panels[0].items.len(), 1);
    }

    /// "vlastnosti" and Enter open Properties even when an often used item of the submenu "Vlastnosti súboru" is on top.
    #[test]
    fn the_most_used_do_not_overtake_the_exact_name() {
        let mut m = Menu::new_item(vec![p("Vlastnosti súboru › Skrytý"), Item::line_item(), submenu("Vlastnosti súboru", vec![p("Skrytý")]), p("Vlastnosti")]);
        for c in "vlastnosti".chars() {
            m.key(Key::Glyph(c));
        }
        assert_eq!(m.panels[0].items.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["Vlastnosti", "Vlastnosti súboru"]);
        assert!(matches!(m.key(Key::Enter), Outcome::Selection(x) if x.text == "Vlastnosti"));
    }

    #[test]
    fn a_disabled_item_is_neither_found_nor_clicked() {
        let mut m = Menu::new_item(pattern());
        assert_eq!(m.click(0, 4, 0), Outcome::Nothing);
        assert_eq!(m.click(0, 1, 0), Outcome::Nothing);
        assert_eq!(m.click(0, 99, 0), Outcome::Nothing);
        for c in "prilep".chars() {
            m.key(Key::Glyph(c));
        }
        assert!(m.panels[0].items.is_empty());
    }

    /// Programs coming in move the items: the selection stays on the same one and a hasty click does nothing.
    #[test]
    fn late_items_keep_the_selection_and_guard_the_click() {
        let mut m = Menu::new_item(pattern());
        m.hover(0, Some(3));
        let mut v = pattern();
        v.insert(1, p("Nová od programu"));
        m.swap(v.clone(), 1000);
        assert_eq!(m.panels[0].items[m.panels[0].selected.unwrap()].text, "Kopírovať");
        assert_eq!(m.click(0, 1, 1000 + PROTECTION_MS - 1), Outcome::Nothing);
        assert!(matches!(m.click(0, 1, 1000 + PROTECTION_MS), Outcome::Selection(_)));
        // the same list does not start the protection again
        m.swap(v, 5000);
        assert!(matches!(m.click(0, 1, 5001), Outcome::Selection(_)));
    }

    #[test]
    fn an_open_submenu_survives_a_swap_and_goes_with_its_parent() {
        let mut m = Menu::new_item(pattern());
        m.hover(0, Some(2));
        assert_eq!(m.open(0), Outcome::Panels);
        m.hover(1, Some(1));
        let mut v = pattern();
        v.insert(0, p("prvá"));
        m.swap(v, 1);
        assert_eq!((m.panels.len(), m.panels[1].selected), (2, Some(1)));
        m.swap(vec![p("iba toto")], 2);
        assert_eq!((m.panels.len(), m.panels[0].selected), (1, None));
        assert_eq!(m.key(Key::Enter), Outcome::Nothing);
    }

    #[test]
    fn a_pending_submenu_asks_for_its_content() {
        let mut m = Menu::new_item(vec![Item { kind: Kind::PendingSubmenu(7), ..p("7-Zip") }]);
        m.hover(0, Some(0));
        assert_eq!(m.open(0), Outcome::Load(7));
        assert_eq!(m.click(0, 0, 0), Outcome::Load(7));
    }

    /// Random events: the selection always points at an item that can be chosen, and there are no more panels than levels.
    #[test]
    fn random_events() {
        let mut s = 7u64;
        let mut n = |m: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % m
        };
        let mut m = Menu::new_item(pattern());
        for i in 0..200_000u64 {
            match n(12) {
                0 => drop(m.key(Key::Up)),
                1 => drop(m.key(Key::Down)),
                2 => drop(m.key(Key::Left)),
                3 => drop(m.key(Key::Right)),
                4 => drop(m.key(Key::Enter)),
                5 => drop(m.key(Key::Esc)),
                6 => drop(m.key(Key::Back)),
                7 => drop(m.key(Key::Glyph(['p', 'o', 'ť', ' ', 'z'][n(5) as usize]))),
                8 => {
                    let (a, b) = (n(3) as usize, n(8) as usize);
                    m.hover(a, Some(b));
                }
                9 => drop(m.open(n(3) as usize)),
                10 => drop(m.click(n(3) as usize, n(8) as usize, i)),
                _ => {
                    let mut v = pattern();
                    for _ in 0..n(5) {
                        let k = n(v.len() as u64) as usize;
                        if n(2) == 0 { v.insert(k, p("nová")) } else { v.remove(k); }
                    }
                    m.swap(tidy(v), i)
                }
            }
            assert!(!m.panels.is_empty() && m.panels.len() <= 2);
            for q in &m.panels {
                if let Some(v) = q.selected {
                    assert!(q.items[v].selectable())
                }
            }
        }
    }
}
