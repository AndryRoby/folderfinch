// Putting the menu together: settings + Windows' items + the most used. A pure function, the same input gives the same menu.
use crate::language::t;
use crate::config::{environment, matches_pattern, Config, Condition, Order, Node};
use crate::model::{tidy, Action, Kind, Icon, Item};
use crate::protocol::WinItem;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

/// What is selected. An empty selection means the folder's background.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub paths: Vec<String>,
    pub folders: usize,
    pub folder: String,
    pub attributes: u32,
    /// Created, modified, accessed (local time), only for a single item.
    pub times: [String; 3],
    /// There is something in the clipboard that can be pasted as a file.
    pub pasteable: bool,
}

/// A file's time as Explorer writes it: 26.12.2026 11:51.
pub fn time_text(t: u64) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToSystemTime(f: *const FILETIME, s: *mut SYSTEMTIME) -> i32;
        fn SystemTimeToTzSpecificLocalTime(z: *const core::ffi::c_void, u: *const SYSTEMTIME, l: *mut SYSTEMTIME) -> i32;
    }
    let (f, mut u, mut s) = (FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, SYSTEMTIME::default(), SYSTEMTIME::default());
    // summer time by the file's date, not by today's
    if t == 0 || unsafe { FileTimeToSystemTime(&f, &mut u) == 0 || SystemTimeToTzSpecificLocalTime(core::ptr::null(), &u, &mut s) == 0 } {
        return String::new();
    }
    format!("{}.{}.{} {}:{:02}", s.wDay, s.wMonth, s.wYear, s.wHour, s.wMinute)
}

impl Selection {
    pub fn load(paths: Vec<String>, background: Option<String>) -> Selection {
        if let Some(p) = background {
            return Selection { folder: p, pasteable: crate::run::can_paste(), ..Default::default() };
        }
        let folders = paths.iter().filter(|c| Path::new(c).is_dir()).count();
        Selection::from_listing(paths, folders)
    }
    /// A selection of which the file manager already knows how many folders are in it. The disk is asked only about the first item and for at
    /// most 40 ms: a network drive that is off must not hold the menu up.
    pub fn from_listing(paths: Vec<String>, folders: usize) -> Selection {
        use std::os::windows::fs::MetadataExt;
        let first_path = paths.first().cloned().unwrap_or_default();
        let folder = if paths.len() == 1 && folders == 1 { first_path.clone() } else { Path::new(&first_path).parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or(first_path.clone()) };
        let (tx, rx) = std::sync::mpsc::channel();
        let c = first_path.clone();
        std::thread::spawn(move || tx.send(std::fs::symlink_metadata(crate::run::long_path(&c)).ok()));
        let m = rx.recv_timeout(std::time::Duration::from_millis(40)).ok().flatten();
        let attributes = m.as_ref().map(|m| m.file_attributes()).unwrap_or(0);
        let times = m.filter(|_| paths.len() == 1).map(|m| [m.creation_time(), m.last_write_time(), m.last_access_time()].map(time_text)).unwrap_or_default();
        Selection { paths, folders, folder, attributes, times, pasteable: false }
    }
    pub fn background(&self) -> bool {
        self.paths.is_empty()
    }
    fn applies(&self, k: &[Condition]) -> bool {
        let extension_of = self.paths.first().and_then(|c| Path::new(c).extension()).map(|e| e.to_string_lossy().to_lowercase());
        let (mut extensions, mut fits) = (false, false);
        let rest_of = k.iter().all(|p| match p {
            Condition::File => !self.background() && self.folders == 0,
            Condition::Folder => self.folders == self.paths.len(),
            Condition::One => self.paths.len() == 1,
            Condition::Many => self.paths.len() > 1,
            Condition::Extension(p) => {
                extensions = true;
                fits |= extension_of.as_deref() == Some(p.as_str()) && self.paths.len() == 1;
                true
            }
        });
        rest_of && (!extensions || fits)
    }
    fn value(&self, label: &str) -> Option<String> {
        let first_path = self.paths.first().cloned().unwrap_or_else(|| self.folder.clone());
        let c = Path::new(&first_path);
        let t = |x: Option<&std::ffi::OsStr>| x.map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        Some(match label {
            "cesta" | "path" => first_path.clone(),
            "cesty" | "paths" => self.paths.join("\r\n"),
            "priecinok" | "folder" => c.parent().map(|x| x.to_string_lossy().into_owned()).filter(|_| !self.background()).unwrap_or_else(|| self.folder.clone()),
            "nazov" | "name" => t(c.file_name()),
            "meno" | "stem" => t(c.file_stem()),
            "pripona" | "ext" => c.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default(),
            "pocet" | "count" => self.paths.len().to_string(),
            "vytvorene" | "created" => self.times[0].clone(),
            "zmenene" | "modified" => self.times[1].clone(),
            "otvorene" | "accessed" => self.times[2].clone(),
            _ => return None,
        })
    }
    /// Puts variables in in a single pass: text from a file is not searched again.
    pub fn fill_in(&self, s: &str) -> String {
        let (mut v, mut z) = (String::new(), s);
        while let Some(i) = z.find('{') {
            v.push_str(&z[..i]);
            let k = &z[i + 1..];
            match k.find('}').and_then(|j| self.value(&k[..j]).map(|h| (j, h))) {
                Some((j, h)) => {
                    v.push_str(&h);
                    z = &k[j + 1..]
                }
                None => {
                    v.push('{');
                    z = k
                }
            }
        }
        v + z
    }
}

/// Windows' items as they come from the helper.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowsState {
    pub items: Vec<WinItem>,
    pub submenus: HashMap<u32, Vec<WinItem>>,
    /// The list has come. Until then a waiting line is shown.
    pub loaded: bool,
    /// The helper crashed or did not answer.
    pub failed_load: bool,
}

fn glyph_for(verb: &str) -> Icon {
    let c = match verb {
        "cut" => '\u{E8C6}',
        "copy" => '\u{E8C8}',
        "paste" | "pastelink" => '\u{E77F}',
        "delete" => '\u{E74D}',
        "rename" => '\u{E8AC}',
        "properties" => '\u{E90F}',
        "openas" | "Otvoriť v programe" => '\u{E7AC}',
        "print" => '\u{E749}',
        "link" => '\u{E71B}',
        "copyaspath" => '\u{E8C8}',
        "sendto" | "Odoslať kam" => '\u{E724}',
        "Windows.ModernShare" => '\u{E72D}',
        "pintohomefile" => '\u{E734}',
        "pintohome" => '\u{E840}',
        "setdesktopwallpaper" => '\u{EB9F}',
        "rotate90" => '\u{E7AD}',
        "rotate270" => '\u{E7A7}',
        _ => return Icon::Blank,
    };
    Icon::Glyph(c)
}

/// The names of the basic commands until the list from Windows is in.
fn basic(verb: &str) -> Option<&'static str> {
    Some(match verb {
        "open" => t("Otvoriť", "Open"),
        "cut" => t("Vystrihnúť", "Cut"),
        "copy" => t("Kopírovať", "Copy"),
        "copyaspath" => t("Kopírovať ako cestu", "Copy as path"),
        "delete" => t("Odstrániť", "Delete"),
        "rename" => t("Premenovať", "Rename"),
        "properties" => t("Vlastnosti", "Properties"),
        "paste" => t("Prilepiť", "Paste"),
        "openas" => t("Otvoriť v programe", "Open with"),
        "print" => t("Tlačiť", "Print"),
        "link" => t("Vytvoriť odkaz", "Create shortcut"),
        "sendto" => t("Odoslať", "Send to"),
        "edit" => t("Upraviť", "Edit"),
        _ => return None,
    })
}

/// Apps from packages get a GUID as their name from Windows, another at every opening; it is no good for counting.
fn is_random(verb: &str) -> bool {
    let v = verb.trim_matches(['{', '}']);
    v.len() == 36 && v.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
}

fn fits(pattern: &str, w: &WinItem) -> bool {
    !w.line_item && (w.verb.eq_ignore_ascii_case(pattern) && !pattern.is_empty() || matches_pattern(pattern, &w.text))
}

struct Composer<'a> {
    k: &'a Config,
    v: &'a Selection,
    w: &'a WindowsState,
    used: Vec<bool>,
}

impl Composer<'_> {
    fn from_windows(&self, w: &WinItem) -> Item {
        let name_key = if w.verb.is_empty() || is_random(&w.verb) { w.text.clone() } else { w.verb.clone() };
        Item {
            name_key,
            text: Some(&w.verb).filter(|_| crate::language::own_verbs()).and_then(|v| basic(v)).map(str::to_string).unwrap_or_else(|| w.text.clone()),
            shortcut: w.shortcut.clone(),
            icon: match &w.icon {
                Some(o) => Icon::Picture(Rc::new(o.clone())),
                None => glyph_for(if w.verb.is_empty() { &w.text } else { &w.verb }),
            },
            kind: match w.submenu {
                Some(p) => match self.w.submenus.get(&p) {
                    Some(d) => Kind::Submenu(tidy(d.iter().map(|x| if x.line_item { Item::line_item() } else { self.from_windows(x) }).collect())),
                    None => Kind::PendingSubmenu(p),
                },
                None => Kind::Vec,
            },
            enabled: w.enabled,
            checked: w.checked,
            main_item: w.main_item,
            action: if w.submenu.is_some() { Action::Nothing } else { Action::Windows { id: w.id, verb: w.verb.clone() } },
        }
    }

    fn action(&self, p: &Order) -> Action {
        let v = self.v;
        match p {
            Order::OpenPlace(s) => Action::OpenPlace(v.fill_in(&environment(s))),
            Order::CopyText(s) => Action::CopyText(v.fill_in(s)),
            Order::Attribute(b) => Action::Attribute(*b),
            Order::Ownership => Action::Ownership,
            Order::Host(s) => Action::Host(s.clone()),
            Order::Run { elevated, program, args } => {
                let mut a = Vec::new();
                for x in args {
                    if x == "{cesty}" {
                        a.extend(v.paths.iter().cloned())
                    } else {
                        a.push(v.fill_in(&environment(x)))
                    }
                }
                Action::Run { elevated: *elevated, program: environment(program), args: a }
            }
        }
    }

    fn nodes(&mut self, u: &[Node], path_text: &str) -> Vec<Item> {
        let mut o = Vec::new();
        for x in u {
            match x {
                Node::Separator => o.push(Item::line_item()),
                Node::Windows(patterns) => {
                    for vz in patterns {
                        if vz == "*" {
                            o.push(Item { name_key: "*".into(), ..Item::new_item("", Action::Nothing) });
                            continue;
                        }
                        let n = o.len();
                        for i in 0..self.w.items.len() {
                            if !self.used[i] && fits(vz, &self.w.items[i]) {
                                self.used[i] = true;
                                o.push(self.from_windows(&self.w.items[i]))
                            }
                        }
                        if o.len() == n && (!self.w.loaded || self.w.failed_load) && !self.v.background() {
                            // (submenus and pasting only from Windows: without its list they would have nothing to show)
                            if let Some(t) = basic(vz).filter(|_| ["open", "cut", "copy", "copyaspath", "delete", "rename", "properties"].contains(&vz.as_str())) {
                                o.push(Item { name_key: vz.clone(), icon: glyph_for(vz), main_item: vz == "open", ..Item::new_item(t, Action::Verb(vz.clone())) })
                            }
                        }
                    }
                }
                Node::Submenu { title, glyph, when, deti } if self.v.applies(when) => {
                    let c = format!("{path_text}{title}/");
                    let d = self.nodes(deti, &c);
                    o.push(Item { name_key: c, icon: glyph.map(Icon::Glyph).unwrap_or(Icon::Blank), kind: Kind::Submenu(d), ..Item::new_item(title, Action::Nothing) })
                }
                Node::Own { title, glyph, when, order } if self.v.applies(when) => {
                    let action = self.action(order);
                    let checked = matches!(order, Order::Attribute(b) if self.v.attributes & b != 0);
                    // a text like {path} is different for every file, the template is counted
                    o.push(Item { name_key: format!("{path_text}{title}"), icon: glyph.map(Icon::Glyph).unwrap_or(Icon::Blank), checked, enabled: self.v.pasteable || !matches!(order, Order::Host(h) if h == "paste"), ..Item::new_item(&self.v.fill_in(title), action) })
                }
                _ => {}
            }
        }
        o
    }

    /// The placeholder `*` is replaced by everything that has no place of its own, in Windows' order and with its groups.
    fn insert_rest(&self, v: Vec<Item>) -> Vec<Item> {
        let mut o = Vec::new();
        for mut p in v {
            if p.name_key == "*" && p.text.is_empty() {
                if !self.w.loaded && !self.w.failed_load {
                    o.push(Item { name_key: "waiting".into(), kind: Kind::Waiting, enabled: false, ..Item::new_item(t("Programy sa načítavajú…", "Loading programs…"), Action::Nothing) });
                    continue;
                }
                for (i, w) in self.w.items.iter().enumerate() {
                    if w.line_item {
                        continue;
                    }
                    if !self.used[i] && !self.k.hide.iter().any(|s| fits(s, w)) && !w.text.trim().is_empty() {
                        o.push(self.from_windows(w))
                    }
                }
                if self.w.failed_load {
                    o.push(Item { name_key: "waiting".into(), kind: Kind::Waiting, enabled: false, ..Item::new_item(t("Položky programov sa nepodarilo načítať", "Items from programs could not be loaded"), Action::Nothing) });
                }
                continue;
            }
            if let Kind::Submenu(d) = p.kind {
                p.kind = Kind::Submenu(self.insert_rest(d))
            }
            o.push(p)
        }
        o
    }
}

/// The same thing twice (two programs add it alike): the first stays.
fn without_doubles(v: Vec<Item>) -> Vec<Item> {
    let mut texts: Vec<String> = Vec::new();
    v.into_iter()
        .filter(|p| {
            let own = p.name_key.ends_with('/') || !(matches!(p.action, Action::Windows { .. }) || p.has_children());
            if own || p.text.is_empty() {
                return true;
            }
            let t = crate::config::plain(&p.text);
            let fresh = !texts.contains(&t);
            if fresh {
                texts.push(t)
            }
            fresh
        })
        .collect()
}

fn find_item(v: &[Item], name_key: &str, path_text: &str) -> Option<Item> {
    for p in v {
        if p.name_key == name_key && p.selectable() && !p.has_children() {
            let text = if path_text.is_empty() { p.text.clone() } else { format!("{path_text} › {}", p.text) };
            return Some(Item { text, ..p.clone() });
        }
        if let Kind::Submenu(d) = &p.kind {
            if let Some(x) = find_item(d, name_key, &p.text) {
                return Some(x);
            }
        }
    }
    None
}

pub fn compose(k: &Config, v: &Selection, w: &WindowsState, frequent: &[String]) -> Vec<Item> {
    let mut s = Composer { k, v, w, used: vec![false; w.items.len()] };
    let o = s.nodes(if v.background() { &k.background } else { &k.quickmenu }, "");
    let mut o = tidy(without_doubles(s.insert_rest(o)));
    let upper: Vec<Item> = frequent.iter().filter_map(|n| find_item(&o, n, "")).take(k.most_used).collect();
    if !upper.is_empty() {
        o = tidy(upper.into_iter().chain([Item::line_item()]).chain(o).collect())
    }
    if let Some((n, e)) = k.errors.first() {
        let others = if k.errors.len() > 1 { format!(" ({}: {})", t("a ďalšie", "and more"), k.errors.len() - 1) } else { String::new() };
        o.push(Item::line_item());
        o.push(Item { name_key: "error".into(), icon: Icon::Glyph('\u{E7BA}'), ..Item::new_item(&format!("{}, {} {n}: {e}{others}", crate::SETTINGS_FILE, t("riadok", "line")), Action::Host("edit-menu".into())) })
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{read_text, BUILT_IN_SK};

    fn w(id: u32, text: &str, verb: &str) -> WinItem {
        WinItem { id, text: text.into(), verb: verb.into(), enabled: true, ..Default::default() }
    }
    fn bitmap_picture() -> Selection {
        Selection { paths: vec!["D:\\a & b\\kura {cesta} %TEMP%.jpeg".into()], folder: "D:\\a & b".into(), ..Default::default() }
    }
    fn windows() -> WindowsState {
        let c = || WinItem { line_item: true, ..Default::default() };
        WindowsState {
            loaded: true,
            items: vec![
                w(1, "Otvoriť", "open"),
                w(2, "Upraviť v Skicári", ""),
                w(3, "Prehrať v zariadení", "PlayTo"),
                WinItem { submenu: Some(70), ..w(4, "7-Zip", "") },
                c(),
                WinItem { submenu: Some(71), ..w(5, "Otvoriť v programe", "openas") },
                w(6, "Convert to PDF with Example", ""),
                w(7, "Send with Example...", ""),
                w(8, "Send with Example...", ""),
                WinItem { submenu: Some(72), ..w(16, "7-zip", "druhý raz to isté") },
                c(),
                w(9, "Vystrihnúť", "cut"),
                w(10, "Kopírovať", "copy"),
                w(11, "Odstrániť", "delete"),
                w(12, "Premenovať", "rename"),
                w(13, "Vlastnosti", "properties"),
            ],
            submenus: [(70, vec![w(20, "Pridať do archívu", "")])].into(),
            failed_load: false,
        }
    }
    fn texts(v: &[Item]) -> Vec<&str> {
        v.iter().map(|p| if p.kind == Kind::Separator { "-" } else { p.text.as_str() }).collect()
    }

    #[test]
    fn the_order_of_a_full_menu() {
        let k = read_text(BUILT_IN_SK);
        let v = compose(&k, &bitmap_picture(), &windows(), &[]);
        assert_eq!(
            texts(&v),
            ["Otvoriť", "Upraviť v Skicári", "Send with Example...", "-", "Terminál", "File Manage", "-", "Prejsť na", "-", "7-Zip", "Otvoriť v programe", "-", "Convert to PDF with Example", "-", "Vystrihnúť", "Kopírovať", "-", "Odstrániť", "Premenovať", "-", "Vlastnosti"]
        );
        assert!(matches!(&v[9].kind, Kind::Submenu(d) if d.len() == 1));
        assert_eq!(v[10].kind, Kind::PendingSubmenu(71));
        let g = compose(&k, &bitmap_picture(), &WindowsState { loaded: true, items: vec![w(1, "Kreslič", "{AA19E113-013C-134C-B0A1-1AC1BCEB38FE}"), w(2, "Čítač", "8c51285f-e46e-4066-b1f6-99a0b594cedb")], ..Default::default() }, &[]);
        assert_eq!((g[0].name_key.as_str(), g[1].name_key.as_str()), ("Kreslič", "Čítač"));
    }

    /// While the helper is silent the basic commands are here; when it crashes they stay and it is said.
    #[test]
    fn without_the_helper() {
        let k = read_text(BUILT_IN_SK);
        let v = compose(&k, &bitmap_picture(), &WindowsState::default(), &[]);
        assert_eq!(&texts(&v)[..3], ["Otvoriť", "Programy sa načítavajú…", "-"]);
        assert!(texts(&v).contains(&"Odstrániť") && texts(&v).contains(&"Vlastnosti"));
        assert_eq!(v[0].action, Action::Verb("open".into()));
        let v = compose(&k, &bitmap_picture(), &WindowsState { failed_load: true, ..Default::default() }, &[]);
        assert!(texts(&v).contains(&"Položky programov sa nepodarilo načítať") && texts(&v).contains(&"Premenovať"));
        assert!(v.iter().filter(|p| p.kind == Kind::Waiting).all(|p| !p.selectable()));
    }

    #[test]
    fn the_most_used_are_on_top_and_the_originals_stay() {
        let k = read_text(BUILT_IN_SK);
        let frequent = ["copy".to_string(), "Terminál/Windows PowerShell".into(), "zmizlo".into()];
        let v = compose(&k, &bitmap_picture(), &windows(), &frequent);
        assert_eq!(&texts(&v)[..4], ["Kopírovať", "Terminál › Windows PowerShell", "-", "Otvoriť"]);
        assert_eq!(texts(&v).iter().filter(|t| **t == "Kopírovať").count(), 2);
    }

    /// A file name is data: it is not searched again, not split, and does not get into a command line.
    #[test]
    fn a_file_name_does_not_change_the_command() {
        let v = bitmap_picture();
        assert_eq!(v.fill_in("{nazov}"), "kura {cesta} %TEMP%.jpeg");
        assert_eq!(v.fill_in("{x} {cesta} {"), format!("{{x}} {} {{", v.paths[0]));
        let k = read_text("ponuka:\n  A | | spusti prog.exe -a {cesta} {cesty}\n");
        let p = compose(&k, &v, &WindowsState::default(), &[]);
        assert_eq!(p[0].action, Action::Run { elevated: false, program: "prog.exe".into(), args: vec!["-a".into(), v.paths[0].clone(), v.paths[0].clone()] });
    }

    /// The content of File manage: the order, the text of the path right in the menu, the times.
    #[test]
    fn file_manage_submenu() {
        let k = read_text(BUILT_IN_SK);
        let deti = |v: &[Item], m: &str| v.iter().find(|p| p.text == m).and_then(|p| if let Kind::Submenu(d) = &p.kind { Some(d.clone()) } else { None }).unwrap_or_default();
        let mut s = windows();
        s.items.push(w(30, "Kopírovať ako cestu", "copyaspath"));
        s.items.push(w(31, "Otvoriť umiestnenie súboru", "openfilelocation"));
        let v = Selection { paths: vec!["D:\\x y\\kura.tar.jpg".into()], folder: "D:\\x y".into(), times: ["1.2.2026 3:04".into(), "a".into(), "b".into()], attributes: 2, ..Default::default() };
        let f = deti(&compose(&k, &v, &s, &[]), "File Manage");
        assert_eq!(texts(&f), ["Kopírovať cestu", "Kopírovať ako cestu", "-", "Zmeniť príponu", "Vybrať", "Prevziať vlastníctvo", "-", "Zobraziť alebo skryť", "Vlastnosti súboru", "Možnosti priečinka"]);
        assert_eq!(texts(&deti(&f, "Kopírovať cestu")), ["D:\\x y\\kura.tar.jpg", "Otvoriť umiestnenie súboru", "-", "D:\\x y", "-", "kura.tar.jpg", "kura.tar", ".jpg"]);
        let a = deti(&f, "Vlastnosti súboru");
        assert_eq!(texts(&a), ["Skrytý", "Systémový", "Iba na čítanie", "Archívny", "-", "Vytvorené 1.2.2026 3:04", "Zmenené a", "Otvorené b"]);
        assert!(a[0].checked && !a[1].checked);
        let two = Selection { paths: vec!["D:\\a.txt".into(), "D:\\b".into()], folders: 1, folder: "D:\\".into(), ..Default::default() };
        let c = deti(&deti(&compose(&k, &two, &WindowsState::default(), &[]), "File Manage"), "Kopírovať cestu");
        assert_eq!(texts(&c), ["Kopírovať (2) položiek", "-", "D:\\"]);
        assert_eq!(c[0].action, Action::CopyText("D:\\a.txt\r\nD:\\b".into()));
    }

    #[test]
    fn time_of_a_file() {
        assert_eq!(time_text(0), "");
        let t = time_text(133_800_000_000_000_000);
        assert!(t.contains(".2024 ") || t.contains(".2025 "), "{t}");
    }

    #[test]
    fn conditions() {
        let k = read_text("ponuka:\n  jeden | | kopíruj a | jeden\n  viac | | kopíruj a | viac\n  dll | | kopíruj a | .dll .jpeg\n  priečinok | | kopíruj a | priečinok\n  súbor | | kopíruj a | súbor\n");
        assert_eq!(texts(&compose(&k, &bitmap_picture(), &WindowsState::default(), &[])), ["jeden", "dll", "súbor"]);
        let two = Selection { paths: vec!["C:\\x".into(), "C:\\y".into()], folders: 2, ..Default::default() };
        assert_eq!(texts(&compose(&k, &two, &WindowsState::default(), &[])), ["viac", "priečinok"]);
    }

    #[test]
    fn an_error_in_the_settings_is_shown() {
        let k = read_text("ponuka:\n  A | | kopíruj a\n  zle\n  zle2\n");
        let v = compose(&k, &bitmap_picture(), &WindowsState::default(), &[]);
        assert!(texts(&v)[2].starts_with("menu.txt, riadok 3") && texts(&v)[2].ends_with("(a ďalšie: 1)"), "{:?}", texts(&v));
    }

    #[test]
    fn the_background_has_its_own_menu() {
        let k = read_text(BUILT_IN_SK);
        let v = Selection { folder: "D:\\x".into(), ..Default::default() };
        let s = WindowsState { loaded: true, items: vec![w(3, "Vlastnosti", "properties")], ..Default::default() };
        assert_eq!(texts(&compose(&k, &v, &s, &[])), ["Zobraziť", "Zoradiť podľa", "Obnoviť", "-", "Terminál", "File Manage", "Prejsť na", "-", "Prilepiť", "-", "Nový priečinok", "-", "Vlastnosti"]);
    }
}
