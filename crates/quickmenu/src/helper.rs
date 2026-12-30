// The helper process: the only place where other programs' menu extensions are loaded. When one crashes, only this process goes.
use crate::packages::{self, Commands};
use crate::font::w;
use crate::canvas::Picture;
use crate::protocol::{ToHelper, Message, WinItem, FromHelper};
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::{Interface, Result, PCSTR, PCWSTR, PSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const FIRST_ID: u32 = 1;
const LAST_ID: u32 = 0x6FFF;

struct Menu {
    cm: IContextMenu,
    menu: HMENU,
    submenus: HashMap<u32, (HMENU, u32)>,
    next_id: u32,
    packages: Commands,
}

unsafe fn pidl(path_text: &str) -> Result<*mut ITEMIDLIST> {
    let mut p = std::ptr::null_mut();
    SHParseDisplayName(PCWSTR(w(path_text).as_ptr()), None, &mut p, 0, None)?;
    Ok(p)
}

unsafe fn items_array(paths: &[String]) -> Result<IShellItemArray> {
    let v: Vec<*const ITEMIDLIST> = paths.iter().map(|c| pidl(c).map(|p| p as *const _)).collect::<Result<_>>()?;
    let a = SHCreateShellItemArrayFromIDLists(&v);
    v.iter().for_each(|p| ILFree(Some(*p)));
    a
}

unsafe fn context_menu_of(paths: &[String], background: bool, basic: bool, window: HWND) -> Result<IContextMenu> {
    let mut v = Vec::new();
    for c in paths {
        v.push(pidl(c)?);
    }
    let Some(first_one) = v.first().copied() else { return Err(windows::Win32::Foundation::E_INVALIDARG.into()) };
    let r = if background {
        let f: IShellFolder = SHBindToObject(None, first_one, None)?;
        f.CreateViewObject(window)
    } else if basic {
        // without registry keys: only Windows' own commands, no extension of another program
        let mut deti: Vec<*mut ITEMIDLIST> = Vec::new();
        let mut f: Option<IShellFolder> = None;
        for p in &v {
            let mut d = std::ptr::null_mut();
            let g: IShellFolder = SHBindToParent(*p, Some(&mut d))?;
            f.get_or_insert(g);
            deti.push(d);
        }
        let d = DEFCONTEXTMENU { hwnd: window, psf: std::mem::ManuallyDrop::new(f), cidl: deti.len() as u32, apidl: deti.as_mut_ptr(), ..Default::default() };
        SHCreateDefaultContextMenu(&d)
    } else {
        items_array(paths).and_then(|a| a.BindToHandler(None, &BHID_SFUIObject))
    };
    v.iter().for_each(|p| ILFree(Some(*p)));
    r
}

/// An item's picture: a program's 32-bit bitmap, or the extension draws it itself.
pub(crate) unsafe fn bitmap_picture(b: HBITMAP) -> Option<Picture> {
    let mut i = BITMAP::default();
    if GetObjectW(b.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut i as *mut _ as *mut c_void)) == 0 {
        return None;
    }
    let (sw, sh) = (i.bmWidth, i.bmHeight.abs());
    if sw <= 0 || sh <= 0 || sw > 256 || sh > 256 {
        return None;
    }
    let mut o = Picture::blank(sw, sh, 0);
    let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: sw, biHeight: -sh, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
    let dc = CreateCompatibleDC(None);
    let n = GetDIBits(dc, b, 0, sh as u32, Some(o.px.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
    let _ = DeleteDC(dc);
    if n == 0 {
        return None;
    }
    fix_alpha(&mut o);
    Some(o)
}

/// A bitmap without alpha is opaque; one whose colours are not multiplied by alpha gets multiplied.
fn fix_alpha(o: &mut Picture) {
    if o.px.iter().all(|p| p >> 24 == 0) {
        o.px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
    } else if o.px.iter().any(|p| {
        let a = p >> 24;
        (p >> 16 & 255) > a || (p >> 8 & 255) > a || (p & 255) > a
    }) {
        o.px.iter_mut().for_each(|p| *p = crate::canvas::Color(*p).premul());
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.menu);
        }
    }
}

impl Menu {
    unsafe fn message_out(&self, m: u32, a: WPARAM, b: LPARAM) {
        if let Ok(c) = self.cm.cast::<IContextMenu3>() {
            let _ = c.HandleMenuMsg2(m, a, b, None);
        } else if let Ok(c) = self.cm.cast::<IContextMenu2>() {
            let _ = c.HandleMenuMsg(m, a, b);
        }
    }

    unsafe fn draws_itself(&self, id: u32, data: usize) -> Option<Picture> {
        let mut m = windows::Win32::UI::Controls::MEASUREITEMSTRUCT { CtlType: windows::Win32::UI::Controls::ODT_MENU, itemID: id, itemData: data, ..Default::default() };
        self.message_out(WM_MEASUREITEM, WPARAM(0), LPARAM(&mut m as *mut _ as isize));
        let (iw, ih) = ((m.itemWidth as i32).clamp(16, 32), (m.itemHeight as i32).clamp(16, 32));
        let dc = CreateCompatibleDC(None);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: iw, biHeight: -ih, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut p = std::ptr::null_mut();
        let b = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut p, None, 0).ok()?;
        let previous = SelectObject(dc, b.into());
        let r = windows::Win32::Foundation::RECT { left: 0, top: 0, right: iw, bottom: ih };
        let mut d = windows::Win32::UI::Controls::DRAWITEMSTRUCT {
            CtlType: windows::Win32::UI::Controls::ODT_MENU,
            itemID: id,
            itemAction: windows::Win32::UI::Controls::ODA_DRAWENTIRE,
            hwndItem: HWND(self.menu.0),
            hDC: dc,
            rcItem: r,
            itemData: data,
            ..Default::default()
        };
        self.message_out(WM_DRAWITEM, WPARAM(0), LPARAM(&mut d as *mut _ as isize));
        let _ = GdiFlush();
        let px = std::slice::from_raw_parts(p as *const u32, (iw * ih) as usize).to_vec();
        SelectObject(dc, previous);
        let _ = DeleteObject(b.into());
        let _ = DeleteDC(dc);
        if px.iter().all(|x| *x == 0) {
            return None;
        }
        let mut o = Picture { w: iw, h: ih, px };
        // drawn without alpha: the black ground is transparent
        if o.px.iter().all(|x| x >> 24 == 0) {
            o.px.iter_mut().filter(|x| **x != 0).for_each(|x| *x |= 0xFF00_0000);
        }
        fix_alpha(&mut o);
        Some(o)
    }

    unsafe fn list(&mut self, menu: HMENU) -> Vec<WinItem> {
        let mut v = Vec::new();
        for i in 0..GetMenuItemCount(Some(menu)).max(0) {
            let mut t = [0u16; 512];
            let mut m = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING | MIIM_BITMAP | MIIM_DATA, dwTypeData: windows::core::PWSTR(t.as_mut_ptr()), cch: 511, ..Default::default() };
            if GetMenuItemInfoW(menu, i as u32, true, &mut m).is_err() {
                continue;
            }
            if m.fType.contains(MFT_SEPARATOR) {
                v.push(WinItem { line_item: true, ..Default::default() });
                continue;
            }
            let entire = String::from_utf16_lossy(&t[..(m.cch as usize).min(511)]);
            let (text, shortcut) = entire.split_once('\t').unwrap_or((&entire, ""));
            let id = m.wID;
            let verb = if m.hSubMenu.is_invalid() && (FIRST_ID..=LAST_ID).contains(&id) { self.verb(id - FIRST_ID) } else { String::new() };
            let icon = match m.hbmpItem.0 as isize {
                0 => None,
                -1 => self.draws_itself(id, m.dwItemData),
                1..=11 => None,
                _ => bitmap_picture(m.hbmpItem),
            };
            let submenu = (!m.hSubMenu.is_invalid()).then(|| {
                self.next_id += 1;
                self.submenus.insert(self.next_id, (m.hSubMenu, i as u32));
                self.next_id
            });
            v.push(WinItem {
                id,
                text: without_ampersands(text),
                verb,
                shortcut: shortcut.trim().into(),
                line_item: false,
                enabled: m.fState.0 & 3 == 0,
                checked: m.fState.contains(MFS_CHECKED),
                main_item: m.fState.contains(MFS_DEFAULT),
                submenu,
                icon,
            });
        }
        v
    }

    unsafe fn verb(&self, i: u32) -> String {
        let mut b = [0u16; 260];
        // the ANSI interface gets the same address, the length is in characters
        if self.cm.GetCommandString(i as usize, GCS_VERBW, None, PSTR(b.as_mut_ptr() as *mut u8), 259).is_err() {
            return String::new();
        }
        let n = b.iter().position(|c| *c == 0).unwrap_or(0);
        String::from_utf16_lossy(&b[..n])
    }

    unsafe fn submenu_of(&mut self, id: u32) -> Vec<WinItem> {
        if id >= packages::FIRST_SUBMENU {
            return self.packages.submenu_of(id);
        }
        let Some((m, i)) = self.submenus.get(&id).copied() else { return Vec::new() };
        self.message_out(WM_INITMENUPOPUP, WPARAM(m.0 as usize), LPARAM(i as isize));
        // "Open with" fills itself in the background, it gets a moment
        let mut v = self.list(m);
        for _ in 0..20 {
            if v.iter().any(|x| !x.line_item && !x.text.is_empty()) && !v.iter().all(|x| x.line_item || !x.enabled) {
                break;
            }
            pump_messages();
            std::thread::sleep(std::time::Duration::from_millis(25));
            v = self.list(m);
        }
        v
    }

    unsafe fn start(&self, id: u32, verb: &str, x: i32, y: i32, window: HWND) -> bool {
        if id >= packages::FIRST_COMMAND {
            return self.packages.start(id);
        }
        let vw = w(verb);
        let va: Vec<u8> = verb.bytes().chain([0]).collect();
        let (a, b) = if id >= FIRST_ID { (PCSTR((id - FIRST_ID) as usize as *const u8), PCWSTR((id - FIRST_ID) as usize as *const u16)) } else { (PCSTR(va.as_ptr()), PCWSTR(vw.as_ptr())) };
        let i = CMINVOKECOMMANDINFOEX { cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32, fMask: SEE_MASK_UNICODE | CMIC_MASK_PTINVOKE, hwnd: window, lpVerb: a, lpVerbW: b, nShow: SW_SHOWNORMAL.0, ptInvoke: POINT { x, y }, ..Default::default() };
        self.cm.InvokeCommand(&i as *const _ as *const CMINVOKECOMMANDINFO).is_ok()
    }
}

/// "&Open" to "Open", "R&&D" to "R&D".
pub(crate) fn without_ampersands(s: &str) -> String {
    let (mut v, mut z) = (String::new(), s.chars().peekable());
    while let Some(c) = z.next() {
        if c == '&' {
            if z.peek() == Some(&'&') {
                v.push('&');
                z.next();
            }
        } else {
            v.push(c)
        }
    }
    v
}

unsafe fn pump_messages() {
    let mut m = MSG::default();
    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
}

/// Does this process still have a visible window (properties, a question, the progress of a copy)?
unsafe fn has_window() -> bool {
    unsafe extern "system" fn f(h: HWND, l: LPARAM) -> windows::core::BOOL {
        let mut p = 0;
        GetWindowThreadProcessId(h, Some(&mut p));
        // Windows' helper windows (the language indicator) are always visible, a real window has a title bar
        if p == std::process::id() && IsWindowVisible(h).as_bool() && GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 {
            *(l.0 as *mut bool) = true
        }
        true.into()
    }
    let mut is_so = false;
    let _ = EnumWindows(Some(f), LPARAM(&mut is_so as *mut _ as isize));
    is_so
}

unsafe fn build_menu(paths: &[String], background: bool, basic: bool, window: HWND) -> Result<Menu> {
    let cm = context_menu_of(paths, background, basic, window)?;
    let menu = CreatePopupMenu()?;
    cm.QueryContextMenu(menu, 0, FIRST_ID, LAST_ID, if background { CMF_NORMAL } else { CMF_NORMAL | CMF_CANRENAME | CMF_ITEMMENU }).ok()?;
    Ok(Menu { cm, menu, submenus: HashMap::new(), next_id: 0, packages: Commands::fresh(None) })
}

/// The helper's loop. Reading is on a thread, COM and window messages on the main one.
pub fn run_loop() {
    // tests: an artificial crash and delay, to check that the menu survives them
    let test_mode = std::env::var("QUICKMENU_TEST").unwrap_or_default();
    let (tx, rx) = std::sync::mpsc::channel();
    // the message queue must exist before the reader wakes it for the first time
    unsafe {
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
    }
    let main_thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
    std::thread::spawn(move || {
        let wake = || unsafe {
            let _ = PostThreadMessageW(main_thread, WM_NULL, WPARAM(0), LPARAM(0));
        };
        let mut i = std::io::stdin().lock();
        while let Some(s) = ToHelper::receive(&mut i) {
            if tx.send(s).is_err() {
                break;
            }
            wake();
        }
        drop(tx);
        wake();
    });
    let post = |number: u32, message_out: Message| FromHelper { number, message_out }.post(&mut std::io::stdout().lock()).is_ok();
    unsafe {
        let _ = OleInitialize(None);
        let window = CreateWindowExW(WS_EX_TOOLWINDOW, windows::core::w!("Static"), windows::core::w!("quickmenu"), WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap_or_default();
        // Windows' threads (Properties, copying) keep a reference to the process until they are done
        static HOLDS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
        let holds = &HOLDS;
        let mut thread_ref: Option<windows::core::IUnknown> = None;
        let _ = SHCreateThreadRef(HOLDS.as_ptr(), &mut thread_ref);
        SHSetInstanceExplorer(thread_ref.as_ref());
        let base_holds = holds.load(std::sync::atomic::Ordering::SeqCst);
        let mut p: Option<Menu> = None;
        let mut at_now = 0;
        let mut after_command: Option<std::time::Instant> = None;
        loop {
            pump_messages();
            if let Some(t) = after_command {
                // a command can go on (copying, the Properties window); on a loaded PC its window shows up after ten seconds
                if t.elapsed().as_secs() >= 30 && !has_window() && holds.load(std::sync::atomic::Ordering::SeqCst) <= base_holds {
                    return;
                }
            }
            match rx.try_recv() {
                // an idle helper sleeps until a message comes from the menu or from Windows
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    MsgWaitForMultipleObjectsEx(None, if after_command.is_some() { 200 } else { 60_000 }, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                }
                Err(_) if after_command.is_none() => return,
                Err(_) => {
                    MsgWaitForMultipleObjectsEx(None, 200, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                }
                Ok(ToHelper::Forget) => p = None,
                Ok(ToHelper::WarmUp(paths)) => {
                    if test_mode == "crash" {
                        std::process::abort()
                    }
                    let since = std::time::Instant::now();
                    for c in &paths {
                        let _ = build_menu(std::slice::from_ref(c), false, false, window).map(|mut x| x.list(x.menu));
                        let mut b = Commands::fresh(items_array(std::slice::from_ref(c)).ok());
                        crate::measure(&format!("helper: warmed on {c}, extensions {} ms", since.elapsed().as_millis()));
                        b.list(&packages::all_entries(&crate::data_dir().join("packages.txt")), &[(c.clone(), std::path::Path::new(c).is_dir())], false);
                        crate::measure(&format!("helper: warmed on {c}, with packages {} ms", since.elapsed().as_millis()));
                    }
                    post(0, Message::Warmed);
                }
                Ok(ToHelper::Begin { number, paths, background, basic }) => {
                    at_now = number;
                    p = None;
                    let since = std::time::Instant::now();
                    let out = |s: Message| post(number, s);
                    match test_mode.as_str() {
                        "crash" if !basic => std::process::abort(),
                        "silent" if !basic => std::thread::sleep(std::time::Duration::from_secs(600)),
                        s if s.starts_with("slow") => std::thread::sleep(std::time::Duration::from_millis(s[6..].parse().unwrap_or(1500))),
                        _ => {}
                    }
                    match build_menu(&paths, background, basic, window) {
                        Ok(mut x) => {
                            let mut v = x.list(x.menu);
                            // the menu may have closed already, but the command to run is still waiting in line
                            out(Message::List { complete: false, items: v.clone() });
                            crate::measure(&format!("helper: extensions {} ms, items {}", since.elapsed().as_millis(), v.len()));
                            // Windows adds apps from packages only sometimes (if they manage to start); the missing ones are added with a second message
                            let previously = v.len();
                            if !basic {
                                x.packages = Commands::fresh(items_array(&paths).ok());
                                let c: Vec<(String, bool)> = paths.iter().map(|c| (c.clone(), std::path::Path::new(c).is_dir())).collect();
                                let fresh = x.packages.list(&packages::all_entries(&crate::data_dir().join("packages.txt")), &c, background);
                                fresh.into_iter().filter(|n| !v[..previously].iter().any(|s| s.text == n.text)).collect::<Vec<_>>().into_iter().for_each(|n| v.push(n));
                            }
                            p = Some(x);
                            out(Message::List { complete: true, items: v });
                            crate::measure(&format!("helper: all {} ms", since.elapsed().as_millis()));
                        }
                        Err(e) => {
                            crate::measure(&format!("helper: error {}", e.message()));
                            out(Message::Failed(e.message()));
                        }
                    }
                }
                Ok(ToHelper::Submenu(id)) => {
                    if let Some(p) = &mut p {
                        let v = p.submenu_of(id);
                        post(at_now, Message::Submenu(id, v));
                    }
                }
                Ok(ToHelper::Run { id, verb, x, y }) => {
                    let _ = SetWindowPos(window, None, x, y, 1, 1, SWP_NOZORDER | SWP_NOACTIVATE);
                    let ok = p.as_ref().map(|p| p.start(id, &verb, x, y, window)).unwrap_or(false);
                    post(at_now, Message::Started(ok));
                    after_command = Some(std::time::Instant::now());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ampersandy() {
        assert_eq!(without_ampersands("&Otvoriť R&&D &"), "Otvoriť R&D ");
    }

    #[test]
    fn alpha() {
        let mut o = Picture { w: 2, h: 1, px: vec![0x0011_2233, 0] };
        fix_alpha(&mut o);
        assert_eq!(o.px, [0xFF11_2233, 0xFF00_0000]);
        let mut o = Picture { w: 2, h: 1, px: vec![0x80FF_FFFF, 0xFF00_00FF] };
        fix_alpha(&mut o);
        assert_eq!(o.px, [0x8080_8080, 0xFF00_00FF]);
        let mut o = Picture { w: 1, h: 1, px: vec![0x8080_8080] };
        fix_alpha(&mut o);
        assert_eq!(o.px, [0x8080_8080]);
    }
}
