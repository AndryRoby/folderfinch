// quickmenu.exe [--at x,y] [--host] [--background folder | path...]
// The chosen command for a file manager (rename, select all...) is written out as "host: <command>".
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use quickmenu::config::{Config, Look};
use quickmenu::draw::{paint, Measures, Layout};
use quickmenu::model::{Action, Key, Menu, Outcome};
use quickmenu::window::{place_for, run_windows_item, theme, show, Helper, Options};
use quickmenu::canvas::Picture;
use quickmenu::usage::{today, kind, Usage};
use quickmenu::protocol::{ToHelper, Message};
use quickmenu::compose::{compose, WindowsState, Selection};
use std::time::Duration;

/// PNG without compression (only for pictures from tests).
fn png(o: &Picture) -> Vec<u8> {
    let crc = |b: &[u8]| {
        !b.iter().fold(!0u32, |mut c, x| {
            c ^= *x as u32;
            (0..8).for_each(|_| c = if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 });
            c
        })
    };
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut kus = |t: &[u8], d: &[u8]| {
        v.extend((d.len() as u32).to_be_bytes());
        let z = [t, d].concat();
        v.extend(&z);
        v.extend(crc(&z).to_be_bytes());
    };
    kus(b"IHDR", &[&(o.w as u32).to_be_bytes()[..], &(o.h as u32).to_be_bytes(), &[8, 6, 0, 0, 0]].concat());
    let mut s = Vec::new();
    for r in o.px.chunks(o.w.max(1) as usize) {
        s.push(0);
        for p in r {
            let a = p >> 24;
            let c = |i: u32| if a == 0 { 0 } else { ((p >> i & 255) * 255 / a).min(255) as u8 };
            s.extend([c(16), c(8), c(0), a as u8]);
        }
    }
    let (mut a, mut b) = (1u32, 0u32);
    s.iter().for_each(|x| {
        a = (a + *x as u32) % 65521;
        b = (b + a) % 65521;
    });
    let mut z = vec![0x78, 1];
    let n = s.chunks(65535).count();
    for (i, k) in s.chunks(65535).enumerate() {
        z.push((i + 1 == n) as u8);
        z.extend((k.len() as u16).to_le_bytes());
        z.extend((!(k.len() as u16)).to_le_bytes());
        z.extend(k);
    }
    z.extend((b << 16 | a).to_be_bytes());
    kus(b"IDAT", &z);
    kus(b"IEND", &[]);
    v
}

/// The real menu into a file, without a single window. `keys` for example "down,down,right" or "=pdf".
fn snapshot(out: &str, keys: &str, settings_now: Config, v: Selection, frequent: Vec<String>, listing: bool) -> Result<(), String> {
    let mut helper_process = Helper::start(&v, false).map_err(|e| e.to_string())?;
    let mut state = WindowsState::default();
    let wait_for = |helper_process: &Helper, state: &mut WindowsState, whole: bool| loop {
        match helper_process.wait_for(30_000) {
            Ok(Some(Message::List { complete, items })) => {
                (state.items, state.loaded) = (items, true);
                if complete && whole {
                    return;
                }
            }
            Ok(Some(Message::Submenu(id, p))) => {
                state.submenus.insert(id, p);
                return;
            }
            x => {
                println!("helper: {x:?}");
                state.failed_load = true;
                return;
            }
        }
    };
    wait_for(&helper_process, &mut state, true);
    if listing {
        state.items.iter().for_each(|x| println!("{} | {:?} | {} | submenu {:?} | {} | icon {}", x.id, x.text, x.verb, x.submenu, if x.line_item { "separator" } else { "" }, x.icon.is_some()));
    }
    let mut p = Menu::new_item(compose(&settings_now, &v, &state, &frequent));
    for k in keys.split(',').filter(|k| !k.is_empty()) {
        let ks: Vec<Key> = match k {
            "down" => vec![Key::Down],
            "up" => vec![Key::Up],
            "right" => vec![Key::Right],
            _ if k.starts_with('=') => k[1..].chars().map(Key::Glyph).collect(),
            _ => {
                // an item's name: puts the selection right on it
                let i = p.panels.len() - 1;
                let x = p.panels[i].items.iter().position(|x| x.text == k).ok_or(format!("{k}: not in the menu"))?;
                p.hover(i, Some(x));
                continue;
            }
        };
        for k in ks {
            if let Outcome::Load(id) = p.key(k) {
                helper_process.post(&ToHelper::Submenu(id));
                wait_for(&helper_process, &mut state, false);
                let i = p.panels.len() - 1;
                p.swap(compose(&settings_now, &v, &state, &frequent), 0);
                p.open(i);
            }
        }
    }
    let _ = helper_process.child.kill();
    let m = Measures::fresh(1.0);
    let (t, ground) = theme(settings_now.look);
    let work = quickmenu::geometry::Area::fresh(0, 0, 1600, 1400);
    let mut o = Picture::blank(1600, 1400, 0);
    let (mut parent_panel, mut r) = (None, (0, 0));
    for (i, q) in p.panels.iter().enumerate() {
        let f = (i == 0 && !p.filter.is_empty()).then_some(p.filter.as_str());
        let layout = Layout::fresh(q, f.is_some(), &m, 1392);
        let place = place_for(work, (0, 0), layout.w, layout.h, parent_panel, m.border);
        let drawing = paint(q, f, &layout, &m, &t, ground);
        // in a window Windows draws the round corners and the thin edge, in the picture we do
        o.canvas().rounded(place.l as f32, place.t as f32, place.w() as f32, place.h() as f32, 8.0, t.disabled);
        o.canvas().rounded_picture(&drawing.crop(quickmenu::geometry::Area::fresh(1, 1, layout.w - 1, layout.h - 1)), place.l + 1, place.t + 1, 7.0, 1.0);
        parent_panel = Some((place, place.t + layout.header + q.selected.and_then(|v| layout.rows.get(v)).map(|x| x.0).unwrap_or(0)));
        r = (r.0.max(place.r), r.1.max(place.b));
        println!("panel {i}: {}x{} v {},{}", layout.w, layout.h, place.l, place.t);
        for x in &q.items {
            println!("  {:?} | {} | {}", x.text, x.name_key, x.shortcut);
        }
    }
    let o = o.crop(quickmenu::geometry::Area::fresh(0, 0, r.0, r.1));
    std::fs::write(out, png(&o)).map_err(|e| e.to_string())
}

fn main() {
    if let Some(k) = quickmenu::side_run() {
        std::process::exit(k)
    }
    let since = std::time::Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut paths, mut at, mut background, mut host) = (Vec::new(), None, None, false);
    let (mut out, mut keys, mut look, mut measure, mut limit) = (None, String::new(), None, false, None);
    let mut service = None;
    let mut i = args.into_iter();
    while let Some(a) = i.next() {
        match a.as_str() {
            "--en" => quickmenu::language::set("en"),
            "--at" => at = i.next().and_then(|s| s.split_once(',').and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)))),
            "--background" => background = i.next(),
            "--host" => host = true,
            "--picture" => out = i.next(),
            "--keys" => keys = i.next().unwrap_or_default(),
            "--theme" => look = i.next(),
            "--timing" => measure = true,
            "--service" => service = i.next().and_then(|s| s.parse::<usize>().ok()),
            "--limit" => limit = i.next().and_then(|s| s.parse().ok()),
            "--settings" => {
                println!("{}", quickmenu::config::built_in());
                return;
            }
            _ => paths.push(a),
        }
    }
    if paths.is_empty() && background.is_none() {
        eprintln!("quickmenu.exe [--at x,y] [--host] [--background folder | path...]");
        std::process::exit(2);
    }
    // for tests: the same way as in a file manager, the menu opens this many times in a row (on each path of the list in turn)
    if let Some(n) = service {
        quickmenu::service::prepare();
        std::thread::sleep(Duration::from_millis(500));
        for i in 0..n {
            let (tx, rx) = std::sync::mpsc::channel();
            let c = paths.get(i % paths.len().max(1)).cloned();
            let background = background.clone();
            let selection = move || Selection::load(c.into_iter().collect(), background);
            quickmenu::service::open(quickmenu::service::Request { selection: Box::new(selection), at: at.unwrap_or((200, 150)), window: 0, since: std::time::Instant::now(), done: Box::new(move |o| drop(tx.send(o))) });
            println!("{i}: {:?}", rx.recv());
        }
        return;
    }
    let selection = Selection::load(paths, background);
    let mut settings_now = quickmenu::settings();
    match look.as_deref() {
        Some("light") => settings_now.look = Look::Light,
        Some("dark") => settings_now.look = Look::Dark,
        _ => {}
    }
    let file = quickmenu::data_dir().join("usage.txt");
    let d = kind(&selection.paths, selection.folders);
    let frequent = if settings_now.most_used == 0 { Vec::new() } else { Usage::load(&file).most_used(d, settings_now.most_used) };
    if let Some(out) = out {
        if let Err(e) = snapshot(&out, &keys, settings_now, selection, frequent, measure) {
            println!("{e}");
            std::process::exit(1)
        }
        return;
    }
    let at = at.unwrap_or_else(|| {
        let mut b = windows::Win32::Foundation::POINT::default();
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut b) };
        (b.x, b.y)
    });
    let z = show(Options { selection: selection.clone(), at, settings_now, frequent, measure, limit_ms: limit, memory: None, helper: None, later: None, owner: 0, since });
    let (p, helper_process) = (z.selected, z.helper);
    let Some(p) = p else {
        if let Some(mut p) = helper_process {
            let _ = p.child.kill();
        }
        return;
    };
    let _ = Usage::record_use(&file, d, &p.name_key, today());
    // for tests: says what would happen and runs nothing
    if std::env::var_os("QUICKMENU_DRY_RUN").is_some() {
        println!("dry run: {} {:?}", p.name_key, p.action);
        if let Some(mut p) = helper_process {
            let _ = p.child.kill();
        }
        return;
    }
    let ok = match &p.action {
        Action::Host(s) => {
            println!("host: {s}");
            true
        }
        Action::Windows { verb, .. } | Action::Verb(verb) if verb == "rename" || host && ["cut", "copy", "paste", "delete", "open"].contains(&verb.as_str()) => {
            println!("host: {verb}");
            true
        }
        a @ (Action::Windows { .. } | Action::Verb(_)) => run_windows_item(a, &selection, helper_process, at),
        a => {
            if let Some(mut p) = helper_process {
                let _ = p.child.kill();
            }
            match quickmenu::run::run(a, &selection) {
                Ok(()) => true,
                Err(e) => {
                    println!("error: {e}");
                    false
                }
            }
        }
    };
    std::process::exit(if ok { 0 } else { 1 })
}
