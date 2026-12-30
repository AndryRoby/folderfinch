// A right-click menu for file managers on Windows. The pure parts (settings, composing, state, drawing) know nothing of a window.
pub mod packages;
pub mod geometry;
pub mod language;
pub mod config;
pub mod draw;
pub mod model;
pub mod window;
pub mod font;
pub mod canvas;
pub mod helper;
pub mod usage;
pub mod protocol;
pub mod service;
pub mod theme;
pub mod run;
pub mod compose;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The program the menu is in starts itself with these arguments: the helper with the extensions, and taking ownership.
pub const ARG_HELPER: &str = "--menu-helper";
pub const ARG_OWNERSHIP: &str = "--take-ownership";
/// The name of the settings file.
pub const SETTINGS_FILE: &str = "menu.txt";

static DATA: OnceLock<PathBuf> = OnceLock::new();

/// The host says where the menu has its settings. To be called once, before the first use.
pub fn set_data_dir(p: PathBuf) {
    let _ = DATA.set(p);
}

/// The folder with the settings and the counts: the host's, else beside the program when menu.txt is there (portable), else in the profile.
/// The helper gets it in the variable QUICKMENU_DATA.
pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("QUICKMENU_DATA") {
        return p.into();
    }
    if let Some(p) = DATA.get() {
        return p.clone();
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())).filter(|d| d.join(SETTINGS_FILE).is_file()) {
        return d;
    }
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("QuickMenu")
}

/// The user's settings, else the built-in ones in the host's language.
pub fn settings() -> config::Config {
    std::fs::read(data_dir().join(SETTINGS_FILE)).map(|b| config::read_text(&String::from_utf8_lossy(&b))).unwrap_or_else(|_| config::read_text(config::built_in()))
}

/// The path of the settings file; when there is none yet it is made from the built-in one, so that there is something to edit.
pub fn settings_path() -> std::io::Result<PathBuf> {
    let p = data_dir().join(SETTINGS_FILE);
    if !p.is_file() {
        write_file(&p, config::built_in().as_bytes())?;
    }
    Ok(p)
}

/// Writes through a temporary file, so that no half of it is left after a power cut.
pub(crate) fn write_file(path_text: &Path, b: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path_text.parent() {
        std::fs::create_dir_all(d)?
    }
    let temporary = path_text.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temporary, b)?;
    std::fs::rename(&temporary, path_text)
}

/// For measuring: a line into the file named by QUICKMENU_TIMING. Does nothing without it.
pub fn measure(co: &str) {
    use std::io::Write;
    static TARGET: OnceLock<Option<PathBuf>> = OnceLock::new();
    if let Some(f) = TARGET.get_or_init(|| std::env::var_os("QUICKMENU_TIMING").map(PathBuf::from)) {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = f.write_all(format!("{co}\n").as_bytes());
        }
    }
}

/// First thing in the host's `main`: if this process is the menu's helper, it does its work and gives the code to exit with.
pub fn side_run() -> Option<i32> {
    let mut a = std::env::args().skip(1);
    match a.next()?.as_str() {
        ARG_HELPER => {
            helper::run_loop();
            Some(0)
        }
        ARG_OWNERSHIP => Some(run::take_ownership(&a.collect::<Vec<_>>())),
        _ => None,
    }
}
