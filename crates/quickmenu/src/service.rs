// The menu as a part of a file manager: one thread with its fonts loaded and a helper process ready in advance.
// So the first picture waits neither for the disk nor for a process to start, and the host's window stops for nothing.
use crate::model::Action;
use crate::window::{start_later, run_windows_item, show, Helper, Options, Closed};
use crate::usage::{today, kind, Usage};
use crate::protocol::{ToHelper, WinItem};
use crate::compose::Selection;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// The commands the file manager does itself (it can undo them, show progress, open in a tab).
const HOST_DOES: [&str; 10] = ["open", "cut", "copy", "paste", "delete", "rename", "opennewtab", "opennewwindow", "opennewprocess", "pintohome"];

/// For at most this many kinds of files it remembers what the programs offered.
const REMEMBERED_KINDS: usize = 48;

pub struct Request {
    /// What is selected. It is put together only on the menu's thread, because that asks the disk.
    pub selection: Box<dyn FnOnce() -> Selection + Send>,
    pub at: (i32, i32),
    /// The host's window, which gets the keyboard back.
    pub window: isize,
    pub since: Instant,
    pub done: Box<dyn FnOnce(Answer) + Send>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// Closed without a choice.
    Nothing,
    /// The file manager is to do this.
    Host(String),
    /// The file manager is to open this place (a path or shell:Downloads).
    OpenPlace(String),
    Started,
    Failed(String),
}

/// Ready helpers. A dead one is thrown away when it is taken out.
static READY: Mutex<Vec<Helper>> = Mutex::new(Vec::new());

fn take_ready() -> Option<Helper> {
    let mut v = READY.lock().unwrap_or_else(|e| e.into_inner());
    while let Some(mut p) = v.pop() {
        if matches!(p.child.try_wait(), Ok(None)) {
            return Some(p);
        }
    }
    None
}

fn store(mut p: Helper) {
    let mut v = READY.lock().unwrap_or_else(|e| e.into_inner());
    if v.is_empty() {
        v.push(p)
    } else {
        let _ = p.child.kill();
        let _ = p.child.wait();
    }
}

/// Fills the stock when it is empty. A new helper loads the extensions at once; a menu that comes earlier waits in line behind that.
fn refill() {
    std::thread::spawn(|| {
        if !READY.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return;
        }
        if let Ok(mut p) = Helper::spawn_idle() {
            let w = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
            p.post(&ToHelper::WarmUp(vec![format!("{w}\\win.ini"), w]));
            store(p)
        }
    });
}

/// A helper goes back to the stock at once, even while it still reads extensions: the next request lines up behind the current one, and
/// the number drops the answers to the old one. A new process would read the same extensions from nothing. A stuck one is ended by the menu that waits for it in vain.
pub(crate) fn give_back(p: Option<Helper>) {
    let Some(mut p) = p else { return refill() };
    if p.post(&ToHelper::Forget) { store(p) } else { refill() }
}

/// What the programs' items are remembered under: the extension, a folder, a drive, the background.
pub fn memory_key_of(v: &Selection) -> String {
    if v.background() {
        return "background".into();
    }
    let one = |c: &String| -> String {
        if c.len() <= 3 {
            return "drive".into();
        }
        Path::new(c).extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default()
    };
    let n = if v.paths.len() > 1 { "many " } else { "" };
    if v.folders == v.paths.len() {
        return format!("{n}{}", if v.paths[0].len() <= 3 { "drive" } else { "folder" });
    }
    let a = one(&v.paths[0]);
    if v.folders == 0 && v.paths.iter().all(|c| one(c) == a) { format!("{n}{a}") } else { format!("{n}mixed") }
}

fn menu_thread(rx: std::sync::mpsc::Receiver<Request>) {
    // the user is waiting for the menu right now; on a full PC it would otherwise queue behind renders and builds
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    crate::window::preload();
    refill();
    let file = crate::data_dir().join("programs.bin");
    let mut memory: BTreeMap<String, Vec<WinItem>> = std::fs::read(&file).ok().and_then(|b| crate::protocol::memory_from(&b)).unwrap_or_default();
    while let Ok(d) = rx.recv() {
        let waited = d.since.elapsed().as_millis();
        let selection = (d.selection)();
        let mut helper_process = take_ready();
        let mut later = None;
        if let Some(p) = &mut helper_process {
            p.begin(&selection, false);
        } else {
            later = Some(start_later(selection.clone()))
        }
        let settings_now = crate::settings();
        let (usage, dr, memory_key) = (crate::data_dir().join("usage.txt"), kind(&selection.paths, selection.folders), memory_key_of(&selection));
        let frequent = if settings_now.most_used == 0 { Vec::new() } else { Usage::load(&usage).most_used(dr, settings_now.most_used) };
        let z = show(Options { selection: selection.clone(), at: d.at, settings_now, frequent, measure: false, limit_ms: None, memory: memory.get(&memory_key).cloned(), helper: helper_process, later, owner: d.window, since: d.since });
        crate::measure(&format!("{}\t{memory_key}\t{}\twaited {waited} ms", z.first_picture_ms, if memory.contains_key(&memory_key) { "from memory" } else { "first time" }));
        let Closed { selected, helper, later, programs, .. } = z;

        if let Some(p) = programs.filter(|p| memory.get(&memory_key) != Some(p)) {
            if memory.len() >= REMEMBERED_KINDS && !memory.contains_key(&memory_key) {
                memory.pop_first();
            }
            memory.insert(memory_key, p);
            let _ = crate::write_file(&file, &crate::protocol::memory_to(&memory));
        }
        let Some(p) = selected else {
            give_back(helper);
            (d.done)(Answer::Nothing);
            continue;
        };
        let _ = Usage::record_use(&usage, dr, &p.name_key, today());
        // for tests: says what would happen and runs nothing
        if std::env::var_os("QUICKMENU_DRY_RUN").is_some() {
            give_back(helper);
            (d.done)(Answer::Failed(format!("dry run: {} {:?}", p.name_key, p.action)));
            continue;
        }
        let verb = match &p.action {
            Action::Windows { verb, .. } | Action::Verb(verb) | Action::ByName { verb, .. } => verb.clone(),
            _ => String::new(),
        };
        let answer = match &p.action {
            Action::Host(s) => Some(Answer::Host(s.clone())),
            Action::OpenPlace(s) if host_place(s) => Some(Answer::OpenPlace(s.clone())),
            _ if HOST_DOES.contains(&verb.as_str()) => Some(Answer::Host(verb.clone())),
            _ if verb == "copyaspath" => Some(from_result(crate::run::to_clipboard(&crate::run::as_paths(&selection)))),
            _ => None,
        };
        if let Some(o) = answer {
            give_back(helper);
            (d.done)(o);
            continue;
        }
        let (action, at, done) = (p.action, d.at, d.done);
        if matches!(action, Action::Windows { .. } | Action::Verb(_) | Action::ByName { .. }) {
            // the helper stays with the command (the Properties window, progress), the next menu gets a new one
            std::thread::spawn(move || {
                let helper = helper.or_else(|| later.and_then(|r| r.recv_timeout(std::time::Duration::from_secs(30)).ok()));
                let ok = run_windows_item(&action, &selection, helper, at);
                done(if ok { Answer::Started } else { Answer::Failed(crate::language::t("Program príkaz odmietol.", "The program refused the command.").into()) })
            });
            refill();
        } else {
            give_back(helper);
            std::thread::spawn(move || done(from_result(crate::run::run(&action, &selection))));
        }
    }
}

fn from_result(r: Result<(), String>) -> Answer {
    r.map(|_| Answer::Started).unwrap_or_else(Answer::Failed)
}

/// The file manager opens folders itself, the rest (Windows' settings, the control panel) is for Windows.
fn host_place(s: &str) -> bool {
    match s.strip_prefix("shell:") {
        Some(z) => ["desktop", "downloads", "my pictures", "personal", "my music", "my video"].contains(&z.to_lowercase().as_str()),
        None => Path::new(s).is_dir(),
    }
}

static SERVICE: OnceLock<Sender<Request>> = OnceLock::new();

/// Gets the menu ready in advance (fonts, helper). To be called when the manager's window is up; a second call does nothing.
pub fn prepare() -> &'static Sender<Request> {
    SERVICE.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("menu".into()).spawn(move || menu_thread(rx));
        tx
    })
}

/// Opens the menu. The calling thread does not wait, the result comes through `done` from another thread.
pub fn open(d: Request) {
    if let Err(e) = prepare().send(d) {
        (e.0.done)(Answer::Failed("menu thread".into()))
    }
}

/// Ends the ready helpers (the file manager is closing).
pub fn end() {
    for mut p in READY.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
        let _ = p.child.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_keys() {
        let v = |c: &[&str], p: usize| memory_key_of(&Selection { paths: c.iter().map(|x| x.to_string()).collect(), folders: p, ..Default::default() });
        assert_eq!(v(&[], 0), "background");
        assert_eq!(v(&["C:\\a.JPG"], 0), ".jpg");
        assert_eq!(v(&["C:\\a"], 1), "folder");
        assert_eq!(v(&["C:\\"], 1), "drive");
        assert_eq!(v(&["C:\\a.txt", "C:\\b.TXT"], 0), "many .txt");
        assert_eq!(v(&["C:\\a.txt", "C:\\b"], 1), "many mixed");
        assert_eq!(v(&["C:\\bez"], 0), "");
    }

    #[test]
    fn places() {
        assert!(host_place("shell:Downloads") && host_place("C:\\Windows"));
        assert!(!host_place("shell:AppsFolder") && !host_place("shell:::{2559a1f3-21d7-11d4-bdaf-00c04f60b9f0}") && !host_place("ms-settings:"));
    }
}
