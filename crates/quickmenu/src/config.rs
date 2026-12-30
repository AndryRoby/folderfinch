// The settings from one text file (menu.txt). A wrong line is skipped and reported, the rest holds.
use crate::language;
use std::collections::HashMap;

pub const BUILT_IN_SK: &str = include_str!("../menu.sk.txt");
pub const BUILT_IN_EN: &str = include_str!("../menu.en.txt");

pub fn built_in() -> &'static str {
    language::t(BUILT_IN_SK, BUILT_IN_EN)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Light,
    Dark,
    System,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Condition {
    File,
    Folder,
    One,
    Many,
    Extension(String),
}

/// The first word is the command, the others are arguments. Variables are put into finished arguments, so a file name never changes the command.
#[derive(Clone, PartialEq, Debug)]
pub enum Order {
    OpenPlace(String),
    Run { elevated: bool, program: String, args: Vec<String> },
    CopyText(String),
    Attribute(u32),
    Ownership,
    Host(String),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Node {
    Separator,
    Windows(Vec<String>),
    Submenu { title: String, glyph: Option<char>, when: Vec<Condition>, deti: Vec<Node> },
    Own { title: String, glyph: Option<char>, when: Vec<Condition>, order: Order },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    pub look: Look,
    pub most_used: usize,
    pub hide: Vec<String>,
    pub quickmenu: Vec<Node>,
    pub background: Vec<Node>,
    pub errors: Vec<(usize, String)>,
}

/// Lower case without accents, for comparing and searching.
pub fn plain(s: &str) -> String {
    let mut v = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        v.push(match c {
            'á' | 'ä' | 'à' | 'â' | 'ã' | 'å' | 'ą' => 'a',
            'č' | 'ç' | 'ć' => 'c',
            'ď' => 'd',
            'é' | 'ě' | 'è' | 'ê' | 'ë' | 'ę' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ĺ' | 'ľ' | 'ł' => 'l',
            'ň' | 'ñ' | 'ń' => 'n',
            'ó' | 'ô' | 'ö' | 'ò' | 'õ' | 'ő' => 'o',
            'ŕ' | 'ř' => 'r',
            'š' | 'ś' => 's',
            'ť' => 't',
            'ú' | 'ů' | 'ü' | 'ù' | 'û' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ž' | 'ź' | 'ż' => 'z',
            '\u{300}'..='\u{36f}' => continue,
            _ => c,
        });
    }
    v
}

/// Matches a pattern with a text; `*` at the start and at the end is anything.
pub fn matches_pattern(pattern: &str, text: &str) -> bool {
    let (v, t) = (plain(pattern.trim()), plain(text.trim()));
    let (za, ko) = (v.starts_with('*') && v.len() > 1, v.ends_with('*') && v.len() > 1);
    let j = v.trim_matches('*');
    match (za, ko) {
        _ if v == "*" => true,
        _ if t.is_empty() || j.is_empty() => false,
        (true, true) => t.contains(j),
        (true, false) => t.ends_with(j),
        (false, true) => t.starts_with(j),
        _ => t == j,
    }
}

/// Splits into words; quotes keep spaces together.
pub fn words(s: &str) -> Vec<String> {
    let (mut v, mut c, mut uv, mut is_so) = (Vec::new(), String::new(), false, false);
    for z in s.chars() {
        match z {
            '"' => {
                uv = !uv;
                is_so = true
            }
            ' ' | '\t' if !uv => {
                if is_so {
                    v.push(std::mem::take(&mut c));
                    is_so = false
                }
            }
            _ => {
                c.push(z);
                is_so = true
            }
        }
    }
    if is_so {
        v.push(c)
    }
    v
}

/// Environment variables in a template (%WINDIR%). An unknown one stays as it is.
pub fn environment(s: &str) -> String {
    let (mut v, mut z) = (String::new(), s);
    while let Some(i) = z.find('%') {
        v.push_str(&z[..i]);
        let k = &z[i + 1..];
        match k.find('%') {
            Some(j) if j > 0 => {
                match std::env::var(&k[..j]) {
                    Ok(h) => v.push_str(&h),
                    Err(_) => v.push_str(&z[i..i + j + 2]),
                }
                z = &k[j + 1..];
            }
            _ => {
                v.push('%');
                z = k
            }
        }
    }
    v + z
}

fn when(s: &str) -> Result<Vec<Condition>, String> {
    s.split_whitespace()
        .map(|x| match plain(x).as_str() {
            "subor" | "file" => Ok(Condition::File),
            "priecinok" | "folder" => Ok(Condition::Folder),
            "jeden" | "one" => Ok(Condition::One),
            "viac" | "many" => Ok(Condition::Many),
            p if p.starts_with('.') && p.len() > 1 => Ok(Condition::Extension(p[1..].to_string())),
            _ => Err(format!("{} „{x}“", language::t("nepoznám podmienku", "unknown condition"))),
        })
        .collect()
}

fn glyph(s: &str) -> Result<Option<char>, String> {
    if s.is_empty() {
        return Ok(None);
    }
    u32::from_str_radix(s, 16).ok().filter(|c| (0xE000..=0xF8FF).contains(c)).and_then(char::from_u32).map(Some).ok_or(format!("„{s}“ {}", language::t("nie je číslo znaku E000 až F8FF", "is not an icon number from E000 to F8FF")))
}

/// The Slovak names of the commands for the file manager; the English ones always go out.
fn host(s: &str) -> String {
    let b = plain(s);
    const M: [(&str, &str); 18] = [
        ("zmen-priponu", "change-extension"),
        ("vyber-vsetko", "select-all"),
        ("vyber-opacne", "select-invert"),
        ("vyber-nic", "select-none"),
        ("skryte-subory", "hidden-files"),
        ("pripony", "extensions"),
        ("otvor-nastavenie", "edit-menu"),
        ("obnov", "refresh"),
        ("prilep", "paste"),
        ("novy-priecinok", "new-folder"),
        ("zorad-nazov", "sort-name"),
        ("zorad-datum", "sort-modified"),
        ("zorad-typ", "sort-type"),
        ("zorad-velkost", "sort-size"),
        ("zobraz-podrobnosti", "view-details"),
        ("zobraz-zoznam", "view-list"),
        ("zobraz-ikony", "view-icons"),
        ("zobraz-dlazdice", "view-tiles"),
    ];
    M.iter().find(|m| m.0 == b).map(|m| m.1.to_string()).unwrap_or(s.to_string())
}

fn order(s: &str) -> Result<Order, String> {
    let (word, remainder) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    let remainder = remainder.trim();
    let needs = |p: Order| if remainder.is_empty() { Err(format!("„{word}“ {}", language::t("nevie, čo má urobiť", "needs to be told what to act on"))) } else { Ok(p) };
    match plain(word).as_str() {
        "otvor" | "open" => needs(Order::OpenPlace(remainder.to_string())),
        "kopiruj" | "copy" => needs(Order::CopyText(remainder.to_string())),
        "hostitel" | "host" => needs(Order::Host(host(remainder))),
        "vlastnictvo" | "ownership" => Ok(Order::Ownership),
        "priznak" | "flag" => match plain(remainder).as_str() {
            "citanie" | "readonly" => Ok(Order::Attribute(1)),
            "skryty" | "hidden" => Ok(Order::Attribute(2)),
            "systemovy" | "system" => Ok(Order::Attribute(4)),
            "archiv" | "archive" => Ok(Order::Attribute(32)),
            _ => Err(format!("{} „{remainder}“", language::t("nepoznám príznak", "unknown attribute"))),
        },
        p @ ("spusti" | "spravca" | "run" | "admin") => {
            let mut v = words(remainder);
            if v.is_empty() {
                return Err(format!("„{word}“ {}", language::t("nemá program", "has no program")));
            }
            if v[0].contains('{') {
                return Err(language::t("program nesmie byť z názvu súboru", "the program must not come from a file name").into());
            }
            let program = v.remove(0);
            let label = plain(program.rsplit(['\\', '/']).next().unwrap_or(""));
            let shell = ["cmd", "powershell", "pwsh", "wscript", "cscript", "mshta", "bash", "wsl"].contains(&label.trim_end_matches(".exe")) || label.ends_with(".bat") || label.ends_with(".cmd") || label.ends_with(".ps1");
            if shell && v.iter().any(|x| x.contains('{')) {
                // a file called "a & command.txt" would be run by the command line
                return Err(format!("{program}: {}", language::t("názov súboru sa mu nedá bezpečne odovzdať", "a file name cannot be handed to it safely")));
            }
            Ok(Order::Run { elevated: p == "spravca" || p == "admin", program, args: v })
        }
        _ => Err(format!("{} „{word}“", language::t("nepoznám príkaz", "unknown command"))),
    }
}

fn node(r: &str) -> Result<Node, String> {
    if r.len() >= 3 && r.chars().all(|c| c == '-') {
        return Ok(Node::Separator);
    }
    if let Some(z) = r.strip_prefix("windows ") {
        let v: Vec<String> = z.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        return if v.is_empty() { Err(language::t("za windows nič nie je", "nothing follows windows").into()) } else { Ok(Node::Windows(v)) };
    }
    let submenu = r.strip_prefix('>');
    let c: Vec<&str> = submenu.unwrap_or(r).split('|').map(str::trim).collect();
    let has = |i: usize| c.get(i).copied().unwrap_or("");
    if has(0).is_empty() {
        return Err(language::t("chýba názov", "the name is missing").into());
    }
    if submenu.is_some() {
        if c.len() > 3 {
            return Err(language::t("podponuka má najviac tri stĺpce", "a submenu has at most three columns").into());
        }
        return Ok(Node::Submenu { title: has(0).into(), glyph: glyph(has(1))?, when: when(has(2))?, deti: Vec::new() });
    }
    if c.len() < 3 || c.len() > 4 {
        return Err(language::t("položka má mať názov | ikona | príkaz | kedy", "an item is: name | icon | command | when").into());
    }
    Ok(Node::Own { title: has(0).into(), glyph: glyph(has(1))?, order: order(has(2))?, when: when(has(3))? })
}

/// Builds a tree from lines (indentation, node, line number).
fn tree(r: &[(usize, Node, usize)], errors: &mut Vec<(usize, String)>) -> Vec<Node> {
    let (mut v, mut i) = (Vec::new(), 0);
    while i < r.len() {
        let mut j = i + 1;
        while j < r.len() && r[j].0 > r[i].0 {
            j += 1
        }
        let mut u = r[i].1.clone();
        if j > i + 1 {
            match &mut u {
                Node::Submenu { deti, .. } => *deti = tree(&r[i + 1..j], errors),
                _ => errors.push((r[i + 1].2, language::t("odsadený riadok nie je pod podponukou", "an indented line is not under a submenu").into())),
            }
        }
        v.push(u);
        i = j;
    }
    v
}

/// A comment is # at the start of a line or after a space.
fn without_comment(r: &str) -> &str {
    let mut before = ' ';
    for (i, c) in r.char_indices() {
        if c == '#' && before.is_whitespace() {
            return &r[..i];
        }
        before = c
    }
    r
}

pub fn read_text(text: &str) -> Config {
    let mut k = Config { look: Look::System, most_used: 5, hide: Vec::new(), quickmenu: Vec::new(), background: Vec::new(), errors: Vec::new() };
    let mut parts: HashMap<bool, Vec<(usize, Node, usize)>> = HashMap::new();
    let mut part: Option<bool> = None;
    for (n, r) in text.trim_start_matches('\u{feff}').lines().enumerate().map(|(i, r)| (i + 1, without_comment(r))) {
        let t = r.trim();
        if t.is_empty() {
            continue;
        }
        let indentation: usize = r.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum();
        if indentation == 0 {
            let Some((name_key, h)) = t.split_once(':') else {
                k.errors.push((n, language::t("chýba dvojbodka", "the colon is missing").into()));
                continue;
            };
            let h = h.trim();
            part = None;
            match plain(name_key.trim()).as_str() {
                "ponuka" | "menu" => part = Some(false),
                "pozadie" | "background" => part = Some(true),
                "vzhlad" | "theme" => match plain(h).as_str() {
                    "svetly" | "light" => k.look = Look::Light,
                    "tmavy" | "dark" => k.look = Look::Dark,
                    "system" => k.look = Look::System,
                    _ => k.errors.push((n, format!("{} „{h}“", language::t("nepoznám vzhľad", "unknown theme")))),
                },
                "najcastejsie" | "frequent" => match h.parse::<usize>() {
                    Ok(x) if x <= 9 => k.most_used = x,
                    _ => k.errors.push((n, language::t("najčastejšie má byť číslo 0 až 9", "frequent must be a number from 0 to 9").into())),
                },
                "skry" | "hide" => k.hide.extend(h.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty())),
                _ => k.errors.push((n, format!("{} „{}“", language::t("nepoznám nastavenie", "unknown setting"), name_key.trim()))),
            }
            continue;
        }
        match part {
            None => k.errors.push((n, language::t("riadok nepatrí do žiadnej ponuky", "the line belongs to no menu").into())),
            Some(c) => match node(t) {
                Ok(u) => parts.entry(c).or_default().push((indentation, u, n)),
                Err(e) => k.errors.push((n, e)),
            },
        }
    }
    for (c, r) in parts {
        let v = tree(&r, &mut k.errors);
        if c {
            k.background = v
        } else {
            k.quickmenu = v
        }
    }
    k.errors.sort();
    k
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_settings_have_no_errors() {
        let k = read_text(BUILT_IN_SK);
        assert_eq!(k.errors, vec![]);
        assert!(k.quickmenu.len() > 15 && k.background.len() > 5, "{} {}", k.quickmenu.len(), k.background.len());
        assert_eq!((k.look, k.most_used), (Look::System, 5));
        let titles: Vec<&str> = k.quickmenu.iter().filter_map(|u| if let Node::Submenu { title, .. } = u { Some(title.as_str()) } else { None }).collect();
        assert_eq!(titles, ["Ďalšie možnosti", "Terminál", "File Manage", "Prejsť na"]);
    }

    /// The English settings are the same menu in the other language: the same structure, no errors.
    #[test]
    fn the_english_settings_have_the_same_structure() {
        fn shape(v: &[Node]) -> String {
            v.iter().map(|u| match u {
                Node::Separator => "-".to_string(),
                Node::Windows(_) => "w".to_string(),
                Node::Submenu { deti, glyph, .. } => format!("{glyph:?}[{}]", shape(deti)),
                Node::Own { order, glyph, when, .. } => format!("{glyph:?}{when:?}{:?}", std::mem::discriminant(order)),
            }).collect()
        }
        let (a, b) = (read_text(BUILT_IN_SK), read_text(BUILT_IN_EN));
        assert_eq!(b.errors, vec![]);
        assert_eq!(shape(&a.quickmenu), shape(&b.quickmenu));
        assert_eq!(shape(&a.background), shape(&b.background));
    }

    #[test]
    fn a_wrong_line_does_not_spoil_the_rest() {
        let k = read_text("vzhľad: fialový\nponuka:\n  Dobrá | E8C8 | otvor C:\\\n  Zlá | xx | otvor C:\\\n  Zlá | | tancuj\n  windows open\n    dieťa | | otvor x\nneznáme: 1\n  sirota | | otvor x\nnajčastejšie: 99\n");
        assert_eq!(k.quickmenu.len(), 2);
        assert_eq!(k.errors.iter().map(|c| c.0).collect::<Vec<_>>(), [1, 4, 5, 7, 8, 9, 10]);
    }

    #[test]
    fn patterns_and_words() {
        assert!(matches_pattern("7-Zip", "7-zip") && matches_pattern("*PDF*", "Convert to PDF with Example") && matches_pattern("Prehrať*", "prehrat v zariadení"));
        assert!(!matches_pattern("open", "openas") && !matches_pattern("PDF*", "Convert to PDF") && !matches_pattern("", "") && !matches_pattern("**", "x"));
        assert_eq!(words(r#"a "b c" "" d"#), ["a", "b c", "", "d"]);
        assert_eq!(environment("100%"), "100%");
        assert_eq!(environment("%NEEXISTUJE_XYZ%a"), "%NEEXISTUJE_XYZ%a");
        assert!(!environment("%WINDIR%").contains('%'));
        assert!(node("X | | spusti {path_text}").is_err());
        for p in ["cmd.exe /K type {path_text}", r"C:\Windows\System32\CMD /c {title}", "powershell -Command {path_text}", "skript.bat {path_text}"] {
            assert!(node(&format!("X | | spusti {p}")).is_err(), "{p}");
        }
        assert!(node(r#"X | | spusti "C:\Program Files\a b.exe" {path_text}"#).is_ok());
    }
}
