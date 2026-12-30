// The language between the menu and the helper with other programs' extensions. Read with care: the helper can crash mid-message.
use crate::canvas::Picture;
use std::io::{Read, Write};

/// The largest message taken; a larger one means a broken stream.
const LIMIT: usize = 32 << 20;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct WinItem {
    pub id: u32,
    pub text: String,
    pub verb: String,
    pub shortcut: String,
    pub line_item: bool,
    pub enabled: bool,
    pub checked: bool,
    pub main_item: bool,
    /// A submenu: None is none, Some(number) can be asked for.
    pub submenu: Option<u32>,
    pub icon: Option<Picture>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToHelper {
    /// The number of the request, the paths, whether it is a folder's background, and whether only the basics without other extensions.
    Begin { number: u32, paths: Vec<String>, background: bool, basic: bool },
    Submenu(u32),
    Run { id: u32, verb: String, x: i32, y: i32 },
    /// The menu closed without a choice: let go of the files, get ready for the next one.
    Forget,
    /// Loads the extensions in advance on another path, so that the first real menu does not wait.
    WarmUp(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// The items; `complete` means that no other list follows this one.
    List { complete: bool, items: Vec<WinItem> },
    Submenu(u32, Vec<WinItem>),
    /// The command was handed to Windows (true) or refused by it.
    Started(bool),
    Failed(String),
    /// The extensions are loaded in advance.
    Warmed,
}

/// An answer carries the number of the request it answers. The helper serves several menus one after another, and a late answer
/// to an old request must not overwrite the new menu.
#[derive(Clone, Debug, PartialEq)]
pub struct FromHelper {
    pub number: u32,
    pub message_out: Message,
}

#[derive(Default)]
struct Writer(Vec<u8>);
impl Writer {
    fn c(&mut self, x: u32) -> &mut Self {
        self.0.extend(x.to_le_bytes());
        self
    }
    fn t(&mut self, s: &str) -> &mut Self {
        self.c(s.len() as u32).0.extend(s.as_bytes());
        self
    }
    fn items(&mut self, v: &[WinItem]) {
        self.c(v.len() as u32);
        for p in v {
            self.c(p.id).t(&p.text).t(&p.verb).t(&p.shortcut);
            self.c(p.line_item as u32 | (p.enabled as u32) << 1 | (p.checked as u32) << 2 | (p.main_item as u32) << 3);
            self.c(p.submenu.map(|x| x + 1).unwrap_or(0));
            match &p.icon {
                Some(o) if o.w > 0 && o.h > 0 => {
                    self.c(o.w as u32).c(o.h as u32);
                    for b in &o.px {
                        self.c(*b);
                    }
                }
                _ => {
                    self.c(0);
                }
            }
        }
    }
}

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn c(&mut self) -> Option<u32> {
        let (a, b) = self.0.split_at_checked(4)?;
        self.0 = b;
        Some(u32::from_le_bytes(a.try_into().ok()?))
    }
    fn t(&mut self) -> Option<String> {
        let n = self.c()? as usize;
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        String::from_utf8(a.to_vec()).ok()
    }
    fn items(&mut self) -> Option<Vec<WinItem>> {
        let n = self.c()?;
        let mut v = Vec::new();
        for _ in 0..n {
            let (id, text, verb, shortcut, z, submenu) = (self.c()?, self.t()?, self.t()?, self.t()?, self.c()?, self.c()?);
            let w = self.c()?;
            let icon = if w == 0 {
                None
            } else {
                let h = self.c()?;
                if w > 256 || h > 256 || h == 0 {
                    return None;
                }
                let px = (0..w * h).map(|_| self.c()).collect::<Option<Vec<u32>>>()?;
                Some(Picture { w: w as i32, h: h as i32, px })
            };
            v.push(WinItem { id, text, verb, shortcut, line_item: z & 1 != 0, enabled: z & 2 != 0, checked: z & 4 != 0, main_item: z & 8 != 0, submenu: submenu.checked_sub(1), icon });
        }
        Some(v)
    }
}

fn post(w: &mut impl Write, item_type: u8, p: Writer) -> std::io::Result<()> {
    let mut v = Vec::with_capacity(p.0.len() + 5);
    v.push(item_type);
    v.extend((p.0.len() as u32).to_le_bytes());
    v.extend(p.0);
    w.write_all(&v)?;
    w.flush()
}

fn receive(r: &mut impl Read) -> Option<(u8, Vec<u8>)> {
    let mut h = [0u8; 5];
    r.read_exact(&mut h).ok()?;
    let n = u32::from_le_bytes(h[1..5].try_into().ok()?) as usize;
    if n > LIMIT {
        return None;
    }
    let mut v = vec![0; n];
    r.read_exact(&mut v).ok()?;
    Some((h[0], v))
}

impl ToHelper {
    pub fn post(&self, w: &mut impl Write) -> std::io::Result<()> {
        let mut p = Writer::default();
        let item_type = match self {
            ToHelper::Begin { number, paths, background, basic } => {
                p.c(*number).c(*background as u32).c(*basic as u32).c(paths.len() as u32);
                for c in paths {
                    p.t(c);
                }
                1
            }
            ToHelper::Submenu(id) => {
                p.c(*id);
                2
            }
            ToHelper::Run { id, verb, x, y } => {
                p.c(*id).t(verb).c(*x as u32).c(*y as u32);
                3
            }
            ToHelper::Forget => 4,
            ToHelper::WarmUp(v) => {
                p.c(v.len() as u32);
                for c in v {
                    p.t(c);
                }
                5
            }
        };
        post(w, item_type, p)
    }
    pub fn receive(r: &mut impl Read) -> Option<ToHelper> {
        let (item_type, v) = receive(r)?;
        let mut c = Reader(&v);
        Some(match item_type {
            1 => {
                let (number, background, basic, n) = (c.c()?, c.c()? != 0, c.c()? != 0, c.c()?);
                ToHelper::Begin { number, background, basic, paths: (0..n).map(|_| c.t()).collect::<Option<_>>()? }
            }
            2 => ToHelper::Submenu(c.c()?),
            3 => ToHelper::Run { id: c.c()?, verb: c.t()?, x: c.c()? as i32, y: c.c()? as i32 },
            4 => ToHelper::Forget,
            5 => {
                let n = c.c()?;
                ToHelper::WarmUp((0..n).map(|_| c.t()).collect::<Option<_>>()?)
            }
            _ => return None,
        })
    }
}

impl FromHelper {
    pub fn post(&self, w: &mut impl Write) -> std::io::Result<()> {
        let mut p = Writer::default();
        p.c(self.number);
        let item_type = match &self.message_out {
            Message::List { complete, items } => {
                p.c(*complete as u32).items(items);
                11
            }
            Message::Submenu(id, v) => {
                p.c(*id).items(v);
                12
            }
            Message::Started(b) => {
                p.c(*b as u32);
                13
            }
            Message::Failed(s) => {
                p.t(s);
                14
            }
            Message::Warmed => 15,
        };
        post(w, item_type, p)
    }
    pub fn receive(r: &mut impl Read) -> Option<FromHelper> {
        let (item_type, v) = receive(r)?;
        let mut c = Reader(&v);
        let number = c.c()?;
        let message_out = match item_type {
            11 => Message::List { complete: c.c()? != 0, items: c.items()? },
            12 => Message::Submenu(c.c()?, c.items()?),
            13 => Message::Started(c.c()? != 0),
            14 => Message::Failed(c.t()?),
            15 => Message::Warmed,
            _ => return None,
        };
        Some(FromHelper { number, message_out })
    }
}

/// The remembered items of programs by the kind of file, as one file. Another version or a damaged file is thrown away.
const MEMORY_VERSION: u32 = 0x4D45_4E01;

pub fn memory_to(m: &std::collections::BTreeMap<String, Vec<WinItem>>) -> Vec<u8> {
    let mut p = Writer::default();
    p.c(MEMORY_VERSION).c(m.len() as u32);
    for (k, v) in m {
        p.t(k).items(v);
    }
    p.0
}

pub fn memory_from(b: &[u8]) -> Option<std::collections::BTreeMap<String, Vec<WinItem>>> {
    let mut c = Reader(b);
    if c.c()? != MEMORY_VERSION {
        return None;
    }
    let n = c.c()?;
    (0..n).map(|_| Some((c.t()?, c.items()?))).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn memory_there_and_back() {
        let Message::Submenu(_, v) = pattern().message_out else { panic!() };
        let m: std::collections::BTreeMap<_, _> = [(".jpg".to_string(), v), ("background".to_string(), vec![])].into();
        let b = memory_to(&m);
        assert_eq!(memory_from(&b), Some(m));
        (0..b.len()).for_each(|i| assert_eq!(memory_from(&b[..i]), None));
    }
    use super::*;

    fn pattern() -> FromHelper {
        FromHelper { number: 6, message_out: Message::Submenu(
            9,
            vec![
                WinItem { id: 3, text: "Otvoriť ľščť".into(), verb: "open".into(), shortcut: "Ctrl+O".into(), enabled: true, main_item: true, submenu: Some(0), icon: Some(Picture { w: 2, h: 1, px: vec![1, 0xFFFF_FFFF] }), ..Default::default() },
                WinItem { line_item: true, ..Default::default() },
            ],
        ) }
    }

    #[test]
    fn there_and_back() {
        let mut b = Vec::new();
        pattern().post(&mut b).unwrap();
        let second = FromHelper { number: 7, message_out: Message::Started(true) };
        second.post(&mut b).unwrap();
        let mut r = &b[..];
        assert_eq!(FromHelper::receive(&mut r), Some(pattern()));
        assert_eq!(FromHelper::receive(&mut r), Some(second));
        assert_eq!(FromHelper::receive(&mut r), None);
        for d in [ToHelper::Forget, ToHelper::WarmUp(vec!["C:\\ž".into()]), ToHelper::Begin { number: 3, paths: vec!["C:\\a b".into(), "D:\\ľ".into()], background: true, basic: false }, ToHelper::Submenu(4), ToHelper::Run { id: 5, verb: "cut".into(), x: -7, y: 9 }] {
            let mut b = Vec::new();
            d.post(&mut b).unwrap();
            assert_eq!(ToHelper::receive(&mut &b[..]), Some(d));
        }
    }

    /// A cut or damaged message must neither crash nor ask for too much memory.
    #[test]
    fn damaged_messages() {
        let mut b = Vec::new();
        pattern().post(&mut b).unwrap();
        for i in 0..b.len() {
            assert_eq!(FromHelper::receive(&mut &b[..i]), None);
            for x in [0, 1, 127, 255] {
                let mut c = b.clone();
                c[i] = x;
                let _ = FromHelper::receive(&mut &c[..]);
            }
        }
        assert_eq!(FromHelper::receive(&mut &[11u8, 255, 255, 255, 255][..]), None);
    }
}
