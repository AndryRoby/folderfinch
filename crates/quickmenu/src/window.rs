// The menu's windows and the link with the helper. model.rs decides; here events and pictures are only passed on.
use crate::geometry::Area;
use crate::config::{Config, Look};
use crate::draw::{colors, paint, Measures, Layout};
use crate::model::{Action, Key, Item, Menu, Outcome};
use crate::font::w;
use crate::canvas::{Color, Picture};
use crate::protocol::{ToHelper, Message, WinItem, FromHelper};
use crate::theme::Theme;
use crate::compose::{compose, WindowsState, Selection};
use std::cell::RefCell;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_HELPER: u32 = WM_APP + 1;
const TIMER_OPEN: usize = 1;
const TIMER_GUARD: usize = 2;
/// How long the programs are waited for before the menu opens without them, and when the waiting is given up.
pub const FIRST_PICTURE_WAIT_MS: u64 = 8;
/// On a fully loaded PC reading all the extensions takes seconds, so the wait is long; the menu works meanwhile.
const PROGRAMS_WAIT_MS: u64 = 15_000;

/// The process with other programs' extensions. It serves several menus one after another, so every request has a number.
pub struct Helper {
    pub child: Child,
    rx: Receiver<Option<FromHelper>>,
    window: Arc<AtomicIsize>,
    number: u32,
}

impl Helper {
    pub fn start(v: &Selection, basic: bool) -> std::io::Result<Helper> {
        let mut p = Helper::spawn_idle()?;
        p.begin(v, basic);
        Ok(p)
    }
    /// Starts a process that has nothing to do yet.
    pub fn spawn_idle() -> std::io::Result<Helper> {
        let mut child = Command::new(std::env::current_exe()?).arg(crate::ARG_HELPER).env("QUICKMENU_DATA", crate::data_dir()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn()?;
        let mut out = child.stdout.take().expect("pipe");
        let (tx, rx) = channel();
        let window = Arc::new(AtomicIsize::new(0));
        let o = window.clone();
        std::thread::spawn(move || loop {
            let s = FromHelper::receive(&mut out);
            let end = s.is_none();
            if tx.send(s).is_err() {
                return;
            }
            let h = o.load(Ordering::SeqCst);
            if h != 0 {
                unsafe {
                    let _ = PostMessageW(Some(HWND(h as *mut _)), WM_HELPER, WPARAM(0), LPARAM(0));
                }
            }
            if end {
                return;
            }
        });
        Ok(Helper { child, rx, window, number: 0 })
    }
    pub fn begin(&mut self, v: &Selection, basic: bool) -> bool {
        self.number += 1;
        let paths = if v.background() { vec![v.folder.clone()] } else { v.paths.clone() };
        self.post(&ToHelper::Begin { number: self.number, paths, background: v.background(), basic })
    }
    /// The next answer to the last request. `Ok(None)` means that the helper has ended, `Err` that nothing came within `ms`.
    /// Late answers to earlier requests are dropped.
    pub fn wait_for(&self, ms: u64) -> Result<Option<Message>, ()> {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            match self.rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Some(z)) if z.number == self.number => return Ok(Some(z.message_out)),
                Ok(Some(_)) => {}
                Ok(None) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
                Err(_) => return Err(()),
            }
        }
    }
    pub fn post(&mut self, s: &ToHelper) -> bool {
        self.child.stdin.as_mut().map(|i| s.post(i).and_then(|_| i.flush()).is_ok()).unwrap_or(false)
    }
}

fn registry_number(name_key: &str, label: &str) -> Option<u32> {
    let (mut d, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(w(name_key).as_ptr()), PCWSTR(w(label).as_ptr()), RRF_RT_REG_DWORD, None, Some(&mut d as *mut _ as *mut _), Some(&mut n)) }.is_ok().then_some(d)
}

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

pub fn theme(v: Look) -> (Theme, Color) {
    let dark = match v {
        Look::Light => false,
        Look::Dark => true,
        Look::System => registry_number(PERSONALIZE, "AppsUseLightTheme") == Some(0),
    };
    let accent = registry_number(r"Software\Microsoft\Windows\DWM", "AccentColor").map(|c| Color::rgb((c & 255) << 16 | c & 0xFF00 | c >> 16 & 255));
    colors(Theme::new_item(dark, accent))
}

fn work_area(b: (i32, i32)) -> (Area, f32) {
    unsafe {
        let h = MonitorFromPoint(POINT { x: b.0, y: b.1 }, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(h, &mut i);
        let (mut x, mut y) = (96, 96);
        let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(h, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let r: RECT = i.rcWork;
        (Area::fresh(r.left, r.top, r.right, r.bottom), x as f32 / 96.0)
    }
}

struct PanelWindow {
    h: HWND,
    layout: Layout,
    picture: Picture,
    place_for: Area,
    /// The item of the parent panel this one was opened from.
    z: usize,
}

/// Where the panels go on the screen: the first at the point, the others beside their item, always whole on the screen.
pub fn place_for(work: Area, at: (i32, i32), w: i32, h: i32, parent_panel: Option<(Area, i32)>, border: i32) -> Area {
    match parent_panel {
        None => {
            // as Windows does it: when it does not fit to the right or down, it opens to the other side of the pointer
            let x = if at.0 + w > work.r && at.0 - w >= work.l { at.0 - w } else { at.0 };
            let y = if at.1 + h > work.b && at.1 - h >= work.t { at.1 - h } else { at.1 };
            Area::fresh(x, y, x + w, y + h).moved_inside(work)
        }
        Some((r, y)) => {
            let x = if r.r + w - border <= work.r { r.r - border } else if r.l - w + border >= work.l { r.l - w + border } else { work.r - w };
            Area::fresh(x, y - border, x + w, y - border + h).moved_inside(work)
        }
    }
}

struct Ui {
    p: Menu,
    windows_open: Vec<PanelWindow>,
    m: Measures,
    theme: Theme,
    ground: Color,
    work: Area,
    at: (i32, i32),
    settings_now: Config,
    selection: Selection,
    state: WindowsState,
    frequent: Vec<String>,
    helper_process: Option<Helper>,
    later: Option<Receiver<Helper>>,
    /// The first helper crashed and the second is starting; there will be no third.
    second_try: bool,
    /// The programs' list is complete. Until then the items may be from memory (the last opening on the same kind of file).
    complete: bool,
    from_memory: bool,
    /// The user is on a program's submenu whose number from memory is no longer valid; it opens when the new list is in.
    wants_submenu: bool,
    began: Instant,
    end: Option<Option<Item>>,
    measure: bool,
    last_pointer: (i32, i32),
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

fn with_ui<T: Default>(f: impl FnOnce(&mut Ui) -> T) -> T {
    // a message came during other work with windows (DestroyWindow inside a handler): skip it, the state is newer already
    UI.with(|u| u.try_borrow_mut().ok().and_then(|mut u| u.as_mut().map(f)).unwrap_or_default())
}

unsafe extern "system" fn window_proc(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    let xy = || ((b.0 & 0xFFFF) as i16 as i32, (b.0 >> 16 & 0xFFFF) as i16 as i32);
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            with_ui(|u| {
                if let Some(o) = u.windows_open.iter().find(|o| o.h == h) {
                    blit(dc, &o.picture)
                }
            });
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            with_ui(|u| u.pointer(h, xy()));
            LRESULT(0)
        }
        WM_MOUSELEAVE => LRESULT(0),
        WM_LBUTTONUP | WM_RBUTTONUP => {
            with_ui(|u| u.click(h, xy()));
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let d = (a.0 >> 16 & 0xFFFF) as i16 as i32;
            with_ui(|u| u.wheel(d));
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let k = match VIRTUAL_KEY(a.0 as u16) {
                VK_UP => Key::Up,
                VK_DOWN | VK_TAB => Key::Down,
                VK_LEFT => Key::Left,
                VK_RIGHT => Key::Right,
                VK_RETURN => Key::Enter,
                VK_ESCAPE => Key::Esc,
                VK_BACK => Key::Back,
                VK_HOME => Key::Home,
                VK_END => Key::End,
                VK_MENU | VK_LWIN | VK_RWIN | VK_F10 => {
                    with_ui(|u| u.end = Some(None));
                    return LRESULT(0);
                }
                _ => return LRESULT(0),
            };
            with_ui(|u| {
                let v = u.p.key(k);
                u.handle(v)
            });
            LRESULT(0)
        }
        WM_CHAR => {
            // Enter, Esc and Backspace came through WM_KEYDOWN already; characters outside the basic plane of Unicode are not used for searching
            if let Some(c) = char::from_u32(a.0 as u32).filter(|c| !c.is_control()) {
                with_ui(|u| {
                    let v = u.p.key(Key::Glyph(c));
                    u.handle(v)
                });
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            crate::measure(&format!("active {}", a.0 & 0xFFFF));
            if a.0 & 0xFFFF != WA_INACTIVE as usize {
                let _ = SetFocus(Some(h));
            }
            if a.0 & 0xFFFF == WA_INACTIVE as usize {
                with_ui(|u| {
                    if !u.windows_open.iter().any(|o| o.h.0 as isize == b.0) {
                        u.end = Some(None)
                    }
                });
            }
            LRESULT(0)
        }
        WM_TIMER => {
            with_ui(|u| u.timer_fired(h, a.0));
            LRESULT(0)
        }
        WM_HELPER => {
            with_ui(|u| u.from_the_helper());
            LRESULT(0)
        }
        WM_CLOSE => {
            with_ui(|u| u.end = Some(None));
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, a, b),
    }
}

/// The picture with its transparency onto the window (BitBlt carries all four channels).
unsafe fn blit(dc: HDC, o: &Picture) {
    let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: o.w, biHeight: -o.h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
    let mut p = std::ptr::null_mut();
    let m = CreateCompatibleDC(Some(dc));
    if let Ok(b) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut p, None, 0) {
        std::ptr::copy_nonoverlapping(o.px.as_ptr(), p as *mut u32, o.px.len());
        let s = SelectObject(m, b.into());
        let _ = BitBlt(dc, 0, 0, o.w, o.h, Some(m), 0, 0, SRCCOPY);
        SelectObject(m, s);
        let _ = DeleteObject(b.into());
    }
    let _ = DeleteDC(m);
}

unsafe fn new_window(o: Area, first_ones: bool, dark: bool, translucent: bool) -> Option<HWND> {
    let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | if first_ones { WINDOW_EX_STYLE(0) } else { WS_EX_NOACTIVATE };
    let since = Instant::now();
    let h = CreateWindowExW(ex, windows::core::w!("QuickMenu"), windows::core::w!("QuickMenu"), WS_POPUP, o.l, o.t, o.w(), o.h(), None, None, Some(GetModuleHandleW(None).ok()?.into()), None).ok()?;
    let set = |a: DWMWINDOWATTRIBUTE, v: i32| {
        let _ = DwmSetWindowAttribute(h, a, &v as *const _ as *const _, 4);
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, dark as i32);
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
    if translucent {
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 });
        set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0);
    }
    crate::measure(&format!("window made {} ms", since.elapsed().as_millis()));
    Some(h)
}

impl Ui {
    fn at_now(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }
    fn panel(&self, h: HWND) -> Option<usize> {
        self.windows_open.iter().position(|o| o.h == h)
    }

    /// Draws the windows' content again without changing their number.
    fn repaint(&mut self) {
        for (i, o) in self.windows_open.iter_mut().enumerate() {
            let Some(p) = self.p.panels.get(i) else { continue };
            let f = (i == 0 && !self.p.filter.is_empty()).then_some(self.p.filter.as_str());
            let fresh = paint(p, f, &o.layout, &self.m, &self.theme, self.ground);
            if fresh != o.picture {
                o.picture = fresh;
                unsafe {
                    let _ = InvalidateRect(Some(o.h), None, false);
                }
            }
        }
    }

    /// Fits the windows to the panels: sizes, places, new ones and gone ones.
    fn panels(&mut self) {
        let translucent = self.ground.alpha() < 255;
        while self.windows_open.len() > self.p.panels.len() {
            let o = self.windows_open.pop().expect("okno");
            unsafe {
                let _ = DestroyWindow(o.h);
            }
        }
        for i in 0..self.p.panels.len() {
            let searching = i == 0 && !self.p.filter.is_empty();
            let layout = Layout::fresh(&self.p.panels[i], searching, &self.m, self.work.h() - 8);
            self.p.panels[i].scroll = self.p.panels[i].scroll.clamp(0, layout.max_posun());
            let parent_panel = (i > 0).then(|| {
                let (r, o) = (&self.p.panels[i - 1], &self.windows_open[i - 1]);
                let z = r.selected.unwrap_or(0);
                (o.place_for, o.place_for.t + o.layout.header + o.layout.rows.get(z).map(|x| x.0).unwrap_or(0) - r.scroll, z)
            });
            let mut o = place_for(self.work, self.at, layout.w, layout.h, parent_panel.map(|r| (r.0, r.1)), self.m.border);
            // while narrowing down the first window keeps its place, it does not jump to the other side of the pointer
            if let (0, Some(s)) = (i, self.windows_open.first()) {
                o = Area::fresh(s.place_for.l, s.place_for.t, s.place_for.l + layout.w, s.place_for.t + layout.h).moved_inside(self.work)
            }
            let z = parent_panel.map(|r| r.2).unwrap_or(0);
            if let Some(s) = self.windows_open.get_mut(i) {
                if s.place_for != o {
                    unsafe {
                        let _ = SetWindowPos(s.h, None, o.l, o.t, o.w(), o.h(), SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                }
                (s.layout, s.place_for, s.z) = (layout, o, z);
                s.picture = Picture::default();
            } else {
                let Some(h) = (unsafe { new_window(o, i == 0, self.theme.dark, translucent) }) else { return };
                self.windows_open.push(PanelWindow { h, layout, picture: Picture::default(), place_for: o, z });
            }
        }
        let since = Instant::now();
        self.repaint();
        let drawn = since.elapsed().as_millis();
        for (i, o) in self.windows_open.iter().enumerate() {
            unsafe {
                if !IsWindowVisible(o.h).as_bool() {
                    // the picture first, the keyboard after it: taking the foreground can take a while when a program is busy
                    let _ = ShowWindow(o.h, SW_SHOWNA);
                    let _ = UpdateWindow(o.h);
                    crate::measure(&format!("window {i}: drawn {drawn} ms, shown {} ms", since.elapsed().as_millis()));
                }
            }
        }
    }

    fn handle(&mut self, v: Outcome) {
        match v {
            Outcome::Nothing => {}
            Outcome::Repaint => {
                let i = self.p.panels.len() - 1;
                if let (Some(v), Some(o)) = (self.p.panels[i].selected, self.windows_open.get(i)) {
                    self.p.panels[i].scroll = o.layout.show(v, self.p.panels[i].scroll)
                }
                self.repaint()
            }
            Outcome::Panels => self.panels(),
            Outcome::Load(_) if self.from_memory => {
                self.wants_submenu = true;
                self.panels()
            }
            Outcome::Load(id) => {
                if let Some(p) = &mut self.helper_process {
                    p.post(&ToHelper::Submenu(id));
                }
                self.panels()
            }
            Outcome::Close => self.end = Some(None),
            Outcome::Selection(p) => self.end = Some(Some(p)),
        }
    }

    fn pointer(&mut self, h: HWND, (x, y): (i32, i32)) {
        let Some(i) = self.panel(h) else { return };
        let o = &self.windows_open[i];
        // the window moved under a resting pointer (narrowed down, programs came in): that is not a movement
        let spot = (o.place_for.l + x, o.place_for.t + y);
        if spot == self.last_pointer {
            return;
        }
        self.last_pointer = spot;
        let (z, co) = (o.z, o.layout.submenu(x, y, self.p.panels[i].scroll));
        if i > 0 && self.p.panels[i - 1].selected != Some(z) {
            // on the way to the submenu the pointer crossed the neighbours; the item it was opened from holds
            self.p.panels[i - 1].selected = Some(z);
            self.repaint()
        }
        if self.p.hover(i, co) != Outcome::Nothing {
            self.repaint()
        }
        unsafe { SetTimer(Some(self.windows_open[0].h), TIMER_OPEN, 180, None) };
    }

    fn click(&mut self, h: HWND, (x, y): (i32, i32)) {
        let Some(i) = self.panel(h) else { return };
        if let Some(k) = self.windows_open[i].layout.submenu(x, y, self.p.panels[i].scroll) {
            let t = self.at_now();
            let v = self.p.click(i, k, t);
            self.handle(v)
        }
    }

    fn wheel(&mut self, d: i32) {
        let i = self.p.panels.iter().enumerate().rev().find(|(i, _)| self.windows_open.get(*i).map(|o| o.place_for.holds_point(self.last_pointer.0, self.last_pointer.1)).unwrap_or(false)).map(|x| x.0).unwrap_or(0);
        let max = self.windows_open[i].layout.max_posun();
        self.p.panels[i].scroll = (self.p.panels[i].scroll - d * self.m.row * 3 / 120).clamp(0, max);
        self.repaint()
    }

    fn timer_fired(&mut self, h: HWND, id: usize) {
        if id == TIMER_OPEN {
            unsafe {
                let _ = KillTimer(Some(h), TIMER_OPEN);
            }
            // the panel the pointer really is over
            if let Some(i) = self.windows_open.iter().rposition(|o| o.place_for.holds_point(self.last_pointer.0, self.last_pointer.1)) {
                let v = self.p.open(i);
                self.handle(v)
            }
            return;
        }
        if let Some(p) = self.later.as_ref().and_then(|r| r.try_recv().ok()) {
            p.window.store(h.0 as isize, Ordering::SeqCst);
            (self.helper_process, self.later) = (Some(p), None);
            self.from_the_helper();
        }
        // the guard: the programs do not answer, or a click outside the menu when Windows did not let it come to the front
        if !self.complete && !self.state.failed_load && self.at_now() > PROGRAMS_WAIT_MS {
            if let Some(p) = &mut self.helper_process {
                let _ = p.child.kill();
            }
            self.load_failed()
        }
        unsafe {
            let mut b = POINT::default();
            let out = |b: POINT| !self.windows_open.iter().any(|o| o.place_for.holds_point(b.x, b.y));
            if GetForegroundWindow() != self.windows_open[0].h && (GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0) && GetCursorPos(&mut b).is_ok() && out(b) {
                self.end = Some(None)
            }
        }
    }

    fn load_failed(&mut self) {
        // the items' numbers belonged to the helper that has ended; the basic commands stay, a replacement runs those by name
        self.state = WindowsState { failed_load: true, ..Default::default() };
        (self.helper_process, self.from_memory) = (None, false);
        self.rebuild()
    }

    /// Puts the menu together again from what is known.
    fn rebuild(&mut self) {
        let v = compose(&self.settings_now, &self.selection, &self.state, &self.frequent);
        let t = self.at_now();
        self.p.swap(v, t);
        self.panels()
    }

    fn from_the_helper(&mut self) {
        while let Some(s) = self.helper_process.as_ref().and_then(|p| p.wait_for(0).ok()) {
            self.receive(s)
        }
    }

    fn receive(&mut self, s: Option<Message>) {
        match s {
            // the memory is more complete than the first part of the list; swapping would take items away for a moment
            Some(Message::List { complete: false, .. }) if self.from_memory => {}
            Some(Message::List { complete, items }) => {
                (self.complete, self.from_memory, self.state.loaded) = (complete, false, true);
                self.state.items = items;
                if self.measure {
                    println!("programs {} ms", since_start());
                }
                if !self.windows_open.is_empty() {
                    self.rebuild();
                    if std::mem::take(&mut self.wants_submenu) {
                        let i = self.p.panels.len() - 1;
                        let v = self.p.open(i);
                        self.handle(v)
                    }
                }
            }
            Some(Message::Submenu(id, v)) => {
                self.state.submenus.insert(id, v);
                let i = self.p.panels.len() - 1;
                self.rebuild();
                // it opens only if the selection still stands on it
                let waits = self.p.panels.get(i).and_then(|p| p.selected.and_then(|x| p.items.get(x))).map(|x| x.has_children()).unwrap_or(false);
                if waits {
                    let v = self.p.open(i);
                    self.handle(v)
                }
            }
            Some(Message::Started(_) | Message::Warmed) => {}
            None if !self.second_try && !self.complete => {
                (self.second_try, self.helper_process) = (true, None);
                self.later = Some(start_later(self.selection.clone()))
            }
            Some(Message::Failed(_)) | None => {
                if self.windows_open.is_empty() {
                    (self.state.failed_load, self.helper_process) = (true, None)
                } else {
                    self.load_failed()
                }
            }
        }
    }
}

/// Milliseconds since this process was made.
pub fn since_start() -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut a, mut b, mut c, mut d) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut c, &mut d) };
    let born = (a.dwHighDateTime as u64) << 32 | a.dwLowDateTime as u64;
    let at_now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64 / 100).unwrap_or(0) + 116_444_736_000_000_000;
    at_now.saturating_sub(born) / 10_000
}

pub struct Options {
    pub selection: Selection,
    pub at: (i32, i32),
    pub settings_now: Config,
    pub frequent: Vec<String>,
    pub measure: bool,
    /// For how many ms the menu is to be open (tests only), then it closes by itself.
    pub limit_ms: Option<u64>,
    /// The programs' items from the last opening on the same kind of file.
    pub memory: Option<Vec<WinItem>>,
    /// A ready helper that already has the request for this selection.
    pub helper: Option<Helper>,
    /// When none is ready: it comes from here once it has started. The menu does not wait for it.
    pub later: Option<Receiver<Helper>>,
    /// The host's window, which gets the keyboard back after closing; 0 for none.
    pub owner: isize,
    /// When the user clicked.
    pub since: Instant,
}

/// Starts a helper off the calling thread (starting a process takes up to a second on a loaded PC).
pub fn start_later(v: Selection) -> Receiver<Helper> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        if let Ok(p) = Helper::start(&v, false) {
            // the menu has closed meanwhile: the helper will serve the next one
            if let Err(e) = tx.send(p) {
                crate::service::give_back(Some(e.0))
            }
        }
    });
    rx
}

/// Loads the menu's fonts, so that the first opening does not wait for them to be found.
pub fn preload() {
    let m = Measures::fresh(work_area((0, 0)).1);
    let mut p = Item::new_item("Hgž", Action::Nothing);
    p.icon = crate::model::Icon::Glyph('\u{E8C8}');
    let q = crate::model::Panel { items: vec![p], ..Default::default() };
    let (t, ground) = theme(Look::System);
    paint(&q, None, &Layout::fresh(&q, false, &m, 400), &m, &t, ground);
}

/// What is left after the menu has closed.
#[derive(Default)]
pub struct Closed {
    pub selected: Option<Item>,
    pub helper: Option<Helper>,
    /// The helper is still starting; who needs it for a command waits for it here.
    pub later: Option<Receiver<Helper>>,
    /// The complete list of programs, if it made it in time; good for the memory of the next opening.
    pub programs: Option<Vec<WinItem>>,
    /// From the start to the drawn window.
    pub first_picture_ms: u64,
}

/// Shows the menu and returns the chosen item with the helper that can run it.
pub fn show(v: Options) -> Closed {
    unsafe {
        let t = WNDCLASSW { style: CS_DROPSHADOW, lpfnWndProc: Some(window_proc), hInstance: GetModuleHandleW(None).map(|h| h.into()).unwrap_or_default(), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: windows::core::w!("QuickMenu"), ..Default::default() };
        RegisterClassW(&t);
        let began = v.since;
        let (helper_process, later) = match (v.helper, v.later) {
            (None, None) => (Helper::start(&v.selection, false).ok(), None),
            x => x,
        };
        let from_memory = v.memory.is_some();
        let (work, scale) = work_area(v.at);
        let (theme, full) = theme(v.settings_now.look);
        let translucent = registry_number(PERSONALIZE, "EnableTransparency") != Some(0);
        let ground = if translucent { full.scaled(if theme.dark { 0.72 } else { 0.80 }) } else { full };
        let mut u = Ui {
            p: Menu::new_item(Vec::new()),
            windows_open: Vec::new(),
            m: Measures::fresh(scale),
            theme,
            ground,
            work,
            at: v.at,
            state: WindowsState { failed_load: helper_process.is_none() && later.is_none(), loaded: from_memory, items: v.memory.unwrap_or_default(), ..Default::default() },
            later,
            second_try: false,
            complete: false,
            from_memory,
            wants_submenu: false,
            settings_now: v.settings_now,
            selection: v.selection,
            frequent: v.frequent,
            helper_process,
            began,
            end: None,
            measure: v.measure,
            last_pointer: (i32::MIN, i32::MIN),
        };
        // fast programs make it into the first picture, slow ones are not waited for
        let first_one = u.helper_process.as_ref().filter(|_| !from_memory).and_then(|p| p.wait_for(FIRST_PICTURE_WAIT_MS).ok());
        if let Some(s) = first_one {
            u.receive(s)
        }
        let before = began.elapsed().as_millis();
        u.p = Menu::new_item(compose(&u.settings_now, &u.selection, &u.state, &u.frequent));
        u.panels();
        crate::measure(&format!("menu: before composing {before} ms, windows {} ms", began.elapsed().as_millis()));
        let Some(h) = u.windows_open.first().map(|o| o.h) else { return Closed { helper: u.helper_process, ..Default::default() } };
        if let Some(p) = &u.helper_process {
            p.window.store(h.0 as isize, Ordering::SeqCst)
        }
        // what came between the first picture and the window being noted
        u.from_the_helper();
        let mut b = POINT::default();
        if GetCursorPos(&mut b).is_ok() {
            u.last_pointer = (b.x, b.y)
        }
        UI.with(|x| *x.borrow_mut() = Some(u));
        // when it was shown the window painted itself still without a state
        let _ = InvalidateRect(Some(h), None, false);
        let _ = UpdateWindow(h);
        let _ = GdiFlush();
        let first_picture_ms = began.elapsed().as_millis() as u64;
        // another thread asks for the foreground: Windows sometimes waits there for the window that had it (2 s seen), and meanwhile the menu
        // would not answer the mouse
        let window = h.0 as isize;
        std::thread::spawn(move || {
            let _ = SetForegroundWindow(HWND(window as *mut _));
            crate::measure(&format!("foreground {} ms", began.elapsed().as_millis()));
        });
        SetTimer(Some(h), TIMER_GUARD, 40, None);
        crate::measure(&format!("picture {first_picture_ms} ms"));
        if v.measure {
            println!("first picture {} ms", since_start());
        }
        let mut m = MSG::default();
        while with_ui(|u| u.end.is_none()) {
            if v.limit_ms.map(|s| began.elapsed().as_millis() as u64 > s).unwrap_or(false) {
                break;
            }
            if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                break;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        let mut u = UI.with(|x| x.borrow_mut().take()).expect("state");
        // while the menu is in front it may hand the keyboard over; after its window is gone Windows would give it to any program
        if v.owner != 0 && u.windows_open.iter().any(|o| o.h == GetForegroundWindow()) {
            let _ = SetForegroundWindow(HWND(v.owner as *mut _));
        }
        for o in u.windows_open.drain(..).rev() {
            let _ = DestroyWindow(o.h);
        }
        if let Some(p) = &u.helper_process {
            p.window.store(0, Ordering::SeqCst)
        }
        let mut selected = u.end.flatten();
        if let (true, Some(p)) = (u.from_memory, &mut selected) {
            // the number from memory belongs to an earlier menu; in today's the item is found by name
            if let Action::Windows { verb, .. } = &p.action {
                p.action = Action::ByName { verb: verb.clone(), text: p.text.rsplit(" › ").next().unwrap_or(&p.text).to_string() }
            }
        }
        Closed { selected, programs: (u.complete && !u.state.failed_load).then_some(u.state.items), helper: u.helper_process, later: u.later, first_picture_ms }
    }
}

/// Finds an item in the list by name and text, then by text, at last only by its internal name.
fn by_name(v: &[WinItem], verb: &str, text: &str) -> Option<u32> {
    let da = || v.iter().filter(|x| !x.line_item && x.enabled && x.submenu.is_none());
    let label = |x: &&WinItem| !verb.is_empty() && x.verb == verb;
    da().find(|x| label(x) && x.text == text).or_else(|| da().find(|x| x.text == text)).or_else(|| da().find(label)).map(|x| x.id)
}

/// Runs the chosen item of Windows. If the helper crashed meanwhile, a second one does it, without other programs' extensions.
pub fn run_windows_item(a: &Action, v: &Selection, helper_process: Option<Helper>, at: (i32, i32)) -> bool {
    let (id, verb) = match a {
        Action::Windows { id, verb } => (*id, verb.clone()),
        Action::Verb(v) => (0, v.clone()),
        Action::ByName { verb, text } => {
            let Some(p) = helper_process else { return false };
            let end = Instant::now() + Duration::from_millis(2 * PROGRAMS_WAIT_MS);
            loop {
                match p.wait_for(end.saturating_duration_since(Instant::now()).as_millis() as u64) {
                    // the numbers in the first part and in the complete list are the same, no need to wait for the rest
                    Ok(Some(Message::List { complete, items })) => match by_name(&items, verb, text) {
                        Some(id) => return run_windows_item(&Action::Windows { id, verb: verb.clone() }, v, Some(p), at),
                        None if complete => return false,
                        None => {}
                    },
                    Ok(Some(_)) => {}
                    _ => return false,
                }
            }
        }
        _ => return false,
    };
    let attempt = |mut p: Helper, id: u32| -> Option<bool> {
        unsafe {
            let _ = AllowSetForegroundWindow(p.child.id());
        }
        if !p.post(&ToHelper::Run { id, verb: verb.clone(), x: at.0, y: at.1 }) {
            return None;
        }
        // on a loaded PC the helper is still reading extensions; leaving early would throw the command away
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            match p.wait_for(until.saturating_duration_since(Instant::now()).as_millis() as u64) {
                Ok(Some(Message::Started(b))) => return Some(b),
                Ok(Some(_)) => {}
                Ok(None) => return None,
                Err(_) => return Some(true),
            }
        }
    };
    if id > 0 {
        if let Some(b) = helper_process.and_then(|p| attempt(p, id)) {
            return b;
        }
    }
    if verb.is_empty() {
        return false;
    }
    Helper::start(v, true).ok().and_then(|p| attempt(p, 0)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_are_always_on_the_screen() {
        let p = Area::fresh(-1440, -1261, 0, 1299);
        for at in [(-1440, -1261), (-1, 1298), (-700, 0), (-1, -1261), (-1440, 1298)] {
            let r = place_for(p, at, 356, 860, None, 4);
            assert_eq!((r.w(), r.h()), (356, 860));
            assert_eq!(r.intersection(p), r, "{at:?}");
            for y in [r.t, r.b - 28] {
                let d = place_for(p, at, 300, 700, Some((r, y)), 4);
                assert_eq!(d.intersection(p), d);
                assert!(d.l >= r.r - 4 || d.r <= r.l + 4, "podponuka prekrýva rodiča {d:?} {r:?}");
            }
        }
        // a screen narrower than two menus: it stays on the screen even if it covers its parent
        let u = Area::fresh(0, 0, 500, 400);
        let r = place_for(u, (100, 10), 356, 300, None, 4);
        assert_eq!(place_for(u, (0, 0), 300, 200, Some((r, 50)), 4).intersection(u).w(), 300);
    }
}
