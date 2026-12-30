//! This fork's right-click menu: one text file decides what is in it (crate `quickmenu`). The menu has a thread and windows of its own and
//! the programs' extensions run in a helper process, so neither a slow nor a crashing one reaches this program.
//!
//! What the file manager does better itself (delete with undo, cut, copy, paste with progress, rename in the list) comes back here
//! as a command and is run by the same functions as the keyboard's.

use std::path::{Path, PathBuf};
use std::time::Instant;

use futures::channel::oneshot;
use gpui::*;
use quickmenu::service::{self, Request, Answer};
use quickmenu::compose::Selection;
use rf_core::{Location, SortKey};
use rf_win::fileops::Transfer;

use crate::folder_view::{FolderEvent, FolderView, GridStyle, ViewMode};

/// A text of this fork alone: Slovak or English, whatever the interface's other language.
pub(crate) fn text(sk: &'static str, en: &'static str) -> &'static str {
    if slovak() { sk } else { en }
}

fn slovak() -> bool {
    crate::i18n::active().code().starts_with("sk")
}

/// Starts the menu's thread and its helper, so that the first right click finds both ready. Called when the first window is up.
pub(crate) fn prepare() {
    if let Some(dir) = crate::settings::app_dir() {
        quickmenu::set_data_dir(dir.join("menu"));
    }
    quickmenu::language::set(crate::i18n::active().code());
    service::prepare();
}

/// Whether the menu can take these: files and folders Windows itself knows by path. Items inside an archive, on an FTP server or in
/// a cloud account keep the program's own menu.
fn takes(paths: &[PathBuf]) -> bool {
    !paths.is_empty() && paths.iter().all(|p| p.is_absolute() && !rf_win::ftp::is_remote(p) && crate::archive_view::split_inside(p).is_none())
}

fn as_text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl FolderView {
    /// Opens the menu at the mouse. `false`: it cannot take these items, the caller shows the other menu.
    pub(crate) fn show_own_menu(&mut self, background: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let at = Instant::now();
        let items = if background { Vec::new() } else { self.selection_paths() };
        let Some(dir) = self.menu_dir(&items) else { return false };
        let background = background || items.is_empty();
        if !takes(if background { std::slice::from_ref(&dir) } else { &items }) {
            return false;
        }
        // (a name that is not valid Unicode cannot be handed on as text)
        if items.iter().any(|p| p.to_str().is_none()) || dir.to_str().is_none() {
            return false;
        }
        // from the listing, not the disk: a stat here could hang on an offline network path
        let folders = if background { 0 } else { self.selected_folders() };
        let (paths, here) = (items.iter().map(|p| as_text(p)).collect::<Vec<_>>(), as_text(&dir));
        let selection = Box::new(move || if background { Selection::load(Vec::new(), Some(here)) } else { Selection::from_listing(paths, folders) });
        // where the click was, not where the pointer has got to since
        let hwnd = crate::look::window::hwnd_of(window);
        let (at_px, scale) = (window.mouse_position(), window.scale_factor());
        let mut pt = windows::Win32::Foundation::POINT { x: (f32::from(at_px.x) * scale).round() as i32, y: (f32::from(at_px.y) * scale).round() as i32 };
        let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(windows::Win32::Foundation::HWND(hwnd as *mut _), &mut pt) };
        let (tx, rx) = oneshot::channel::<Answer>();
        // (a copy of the program that runs beside another has not called this at its start)
        prepare();
        self.native_menu = true;
        cx.notify();
        service::open(Request {
            selection,
            at: (pt.x, pt.y),
            window: hwnd,
            since: at,
            done: Box::new(move |o| {
                let _ = tx.send(o);
            }),
        });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let answer = rx.await.unwrap_or(Answer::Nothing);
            let _ = this.update(cx, |v, cx| {
                v.native_menu = false;
                cx.notify();
            });
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |v, cx| v.own_menu_answer(answer, items, dir, background, window, cx));
            });
        })
        .detach();
        true
    }

    fn own_menu_answer(&mut self, answer: Answer, items: Vec<PathBuf>, dir: PathBuf, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        match answer {
            Answer::Nothing => {}
            Answer::Failed(e) => crate::prompt::notice(text("Ponuka", "Menu").to_string(), e, window, cx),
            // a command of Windows or of a program changed the folder behind our back: as in `show_native_menu`
            Answer::Started => {
                cx.spawn(async move |_, cx| {
                    let t = cx.background_spawn(async move { crate::status_center::within(&[dir]) }).await;
                    let _ = cx.update(|cx| crate::workspace::reread_touched(&t, cx));
                })
                .detach();
            }
            Answer::OpenPlace(s) => {
                let place = Location::from_shell_name(&s).unwrap_or_else(|| Location::Path(PathBuf::from(s)));
                cx.emit(FolderEvent::OpenInNewTab(place));
            }
            Answer::Host(command) => {
                // The command is for what was selected when the menu opened. If the selection is another one by now (the folder was
                // read again, another item was clicked), nothing is done: a delete must never hit a file that was not under the menu.
                if !background && self.selection_paths() != items && command != "edit-menu" {
                    log::warn!("menu: the selection changed while the menu was open, {command} was not run");
                    return;
                }
                if !window.is_window_active() {
                    window.activate_window();
                }
                self.own_menu_command(&command, items, dir, background, window, cx);
            }
        }
    }

    fn own_menu_command(&mut self, command: &str, items: Vec<PathBuf>, dir: PathBuf, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        let sort = |v: &mut Self, key: SortKey, cx: &mut Context<Self>| {
            let s = v.sort.with_key(key);
            v.set_sort_spec(s, cx)
        };
        match command {
            "open" => self.open_from_menu(cx),
            "opennewtab" | "opennewprocess" => items.into_iter().for_each(|p| cx.emit(FolderEvent::OpenInNewTab(Location::Path(p)))),
            "opennewwindow" => items.into_iter().for_each(|p| cx.emit(FolderEvent::OpenInNewWindow(Location::Path(p)))),
            "pintohome" => items.into_iter().for_each(|p| self.pin(p, cx)),
            "cut" => self.copy_to_clipboard(Transfer::Move, window, cx),
            "copy" => self.copy_to_clipboard(Transfer::Copy, window, cx),
            "paste" if background => self.paste(window, cx),
            "paste" => self.paste_into_selected(window, cx),
            // (Shift held at the click deletes for good, as Shift+Del does)
            "delete" => self.delete_selected(crate::ctx_menu::shift_down(), window, cx),
            "rename" => {
                self.request_rename();
                cx.notify();
            }
            "change-extension" => {
                self.rename_extension_next = true;
                self.request_rename();
                cx.notify();
            }
            "select-all" => self.select_by(|_| true, cx),
            "select-none" => self.select_by(|_| false, cx),
            "select-invert" => self.select_by(|selected| !selected, cx),
            "hidden-files" => self.toggle_hidden(cx),
            "extensions" => {
                let v = !cx.global::<crate::settings::Settings>().show_extensions;
                crate::settings::update(cx, |s| s.show_extensions = v);
                window.refresh();
            }
            "refresh" => self.refresh(cx),
            "new-folder" => self.create_new_here(true, cx),
            "sort-name" => sort(self, SortKey::Name, cx),
            "sort-modified" => sort(self, SortKey::Modified, cx),
            "sort-type" => sort(self, SortKey::Type, cx),
            "sort-size" => sort(self, SortKey::Size, cx),
            "view-details" => self.set_layout(ViewMode::Details, GridStyle::Tiles, cx),
            "view-list" => self.set_layout(ViewMode::Grid, GridStyle::List, cx),
            "view-tiles" => self.set_layout(ViewMode::Grid, GridStyle::Cards, cx),
            "view-icons" => self.set_layout(ViewMode::Grid, GridStyle::Tiles, cx),
            "edit-menu" => {
                let r = quickmenu::settings_path().and_then(|f| std::process::Command::new("notepad.exe").arg(f).current_dir(&dir).spawn().map(drop));
                if let Err(e) = r {
                    crate::prompt::notice(text("Ponuka", "Menu").to_string(), e.to_string(), window, cx);
                }
            }
            other => crate::prompt::notice(text("Ponuka", "Menu").to_string(), format!("{}: {other}", text("Neznámy príkaz", "Unknown command")), window, cx),
        }
    }
}
