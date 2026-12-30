//! Installing and removing this fork: the program is its own installer. One file whose name has "setup" in it, opened with a double
//! click, copies itself to the user's programs folder and starts there; the entry in Windows' list of apps (and the shortcut beside
//! the program's own in the Start menu) takes it away again. No administrator rights, nothing for other users.
//!
//! WHAT IT DOES NOT DO. Explorer stays what opens folders until the user says otherwise in Settings, and that choice is undone here
//! before the program goes. An existing settings file is never written over: installing again is how a newer version is put in.
//!
//! The installed copy is a portable one (`rf_win::portable`): `<root>\.portable`, the program in `<root>\current`, everything it
//! keeps in `<root>\data`. It shares no settings, no window and no taskbar button with an installed rustyfiles.

use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_SETFOREGROUND, MB_YESNO, MESSAGEBOX_STYLE, MessageBoxW};
use windows::core::{HSTRING, Interface};

pub(crate) const NAME: &str = "FolderFinch";
const EXE: &str = "FolderFinch.exe";
const INSTALL_ARG: &str = "--install";
const UNINSTALL_ARG: &str = "--uninstall";
/// The second half of an uninstall, run from a copy in the temporary folder: a running program cannot delete its own file.
const REMOVE_ARG: &str = "--uninstall-from";
/// Tests (and people who want it elsewhere): another folder, and then nothing is written to the registry or the Start menu.
const ROOT_ENV: &str = "FOLDERFINCH_ROOT";

/// Every library in the program with its licence text, made from Cargo.lock (the same file as THIRD-PARTY-LICENSES.txt in the source).
const LICENCES: &str = include_str!("../assets/third-party-licenses.txt");

/// Settings › About: the list as a text file in Notepad.
pub(crate) fn show_licences() -> std::io::Result<()> {
    let file = std::env::temp_dir().join("FolderFinch-third-party-licenses.txt");
    std::fs::write(&file, LICENCES)?;
    Command::new("notepad.exe").arg(&file).spawn().map(drop)
}

/// File Explorer's look and order, as a new copy starts with it.
const PRESET: &str = include_str!("../assets/explorer-preset.toml");

fn root() -> Option<(PathBuf, bool)> {
    if let Some(r) = std::env::var_os(ROOT_ENV).filter(|r| !r.is_empty()) {
        return Some((PathBuf::from(r), true));
    }
    dirs::data_local_dir().map(|d| (d.join("Programs").join(NAME), false))
}

/// Whether a start with this name and this first argument is an install: "FolderFinch-Setup.exe" opened by hand, or asked for.
fn is_setup(exe: &Path, first_arg: Option<&str>) -> bool {
    match first_arg {
        Some(a) => a == INSTALL_ARG,
        None => exe.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().contains("setup")),
    }
}

/// Early in `main`: runs an install or an uninstall and gives the exit code, or `None` for an ordinary start.
pub(crate) fn run() -> Option<i32> {
    let me = std::env::current_exe().ok()?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(String::as_str);
    let slovak = system_is_slovak();
    let done = match first {
        Some(UNINSTALL_ARG) => ask_and_leave(&me, args.iter().any(|a| a == "--quiet"), slovak),
        Some(REMOVE_ARG) => remove(Path::new(args.get(1)?)),
        _ if !is_setup(&me, first) => {
            // what an update could not delete while it ran
            if own_root(&me).is_some() {
                let _ = std::fs::remove_file(me.with_extension("old"));
            }
            return None;
        }
        _ => install(&me, args.iter().any(|a| a == "--no-start")),
    };
    match done {
        Ok(()) => Some(0),
        Err(e) => {
            log::warn!("setup: {e:#}");
            if std::env::var_os(ROOT_ENV).is_none() {
                say(&format!("{}\n\n{e:#}", if slovak { "Nepodarilo sa." } else { "That did not work." }), MB_OK | MB_ICONERROR);
            } else {
                eprintln!("{e:#}");
            }
            Some(1)
        }
    }
}

fn system_is_slovak() -> bool {
    // (the settings are not read yet, or are about to be deleted: Windows' own display language)
    unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() & 0x3FF == 0x1B }
}

fn say(text: &str, style: MESSAGEBOX_STYLE) -> bool {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(NAME), style | MB_SETFOREGROUND) == IDYES }
}

fn install(me: &Path, no_start: bool) -> anyhow::Result<()> {
    let (root, scratch) = root().ok_or_else(|| anyhow::anyhow!("no programs folder"))?;
    let (current, data) = (root.join("current"), root.join("data"));
    std::fs::create_dir_all(&current)?;
    std::fs::create_dir_all(&data)?;
    std::fs::write(root.join(".portable"), "")?;
    let exe = current.join(EXE);
    if me != exe {
        put(me, &exe)?;
    }
    let settings = data.join("settings.toml");
    if !settings.exists() {
        let pins = quick_access().unwrap_or_default();
        let new = settings.with_extension("toml.new");
        std::fs::write(&new, first_settings(PRESET, &pins, explorer_shows())?)?;
        std::fs::rename(&new, &settings)?;
    }
    if !scratch {
        let menu = start_menu()?;
        shortcut(&menu.join(format!("{NAME}.lnk")), &exe, "")?;
        list_in_apps(&root, &exe)?;
    }
    if !no_start {
        Command::new(&exe).current_dir(&root).spawn()?;
    }
    Ok(())
}

/// Puts `from` in the place of `to`. The program may be running: Windows does not let its file be written over, but it can be renamed.
fn put(from: &Path, to: &Path) -> anyhow::Result<()> {
    let new = to.with_extension("new");
    std::fs::copy(from, &new)?;
    // (a file from the internet carries a mark that makes Windows ask about it at every start; this copy was just started by the user)
    let _ = std::fs::remove_file(format!("{}:Zone.Identifier", new.display()));
    if to.exists() {
        let old = to.with_extension("old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(to, &old)?;
        if let Err(e) = std::fs::rename(&new, to) {
            // the program that was there comes back
            let _ = std::fs::rename(&old, to);
            return Err(e.into());
        }
        let _ = std::fs::remove_file(&old);
        return Ok(());
    }
    std::fs::rename(&new, to)?;
    Ok(())
}

/// What File Explorer shows on this PC: hidden items, protected system files, extensions.
fn explorer_shows() -> (bool, bool, bool) {
    let k = windows_registry::CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced");
    let v = |name: &str| k.as_ref().ok().and_then(|k| k.get_u32(name).ok());
    (v("Hidden") == Some(1), v("ShowSuperHidden") == Some(1), v("HideFileExt") == Some(0))
}

/// The preset with the user's pinned folders in it, and hidden items and extensions shown as Explorer shows them.
fn first_settings(preset: &str, pins: &[PathBuf], shows: (bool, bool, bool)) -> anyhow::Result<String> {
    let mut t: toml::Table = preset.parse()?;
    for (key, on) in [("show_hidden", shows.0), ("show_system_files", shows.0 && shows.1), ("show_extensions", shows.2)] {
        t.insert(key.into(), toml::Value::Boolean(on));
    }
    if !pins.is_empty() {
        t.insert("pinned".into(), toml::Value::Array(pins.iter().map(|p| toml::Value::String(p.to_string_lossy().into_owned())).collect()));
    }
    Ok(toml::to_string(&t)?)
}

/// The folders pinned to Explorer's Quick access, in its order.
fn quick_access() -> windows::core::Result<Vec<PathBuf>> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::UI::Shell::{BHID_EnumItems, IEnumShellItems, IShellItem, IShellItem2, SHCreateItemFromParsingName, SIGDN_FILESYSPATH};
    /// System.Home.IsPinned
    const PINNED: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0x30c8eef4_a832_41e2_ab32_e3c3ca28fd29), pid: 4 };
    rf_win::shell::ensure_com();
    let mut out = Vec::new();
    unsafe {
        let home: IShellItem = SHCreateItemFromParsingName(&HSTRING::from("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"), None)?;
        let all: IEnumShellItems = home.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut one = [None];
            if all.Next(&mut one, None).is_err() {
                break;
            }
            let Some(item) = one[0].take() else { break };
            if !item.cast::<IShellItem2>().and_then(|i| i.GetBool(&PINNED)).is_ok_and(|b| b.as_bool()) {
                continue;
            }
            if let Ok(p) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                // (the same folder of Windows also lists the favourite files; they are no places)
                if let Some(dir) = p.to_string().ok().map(PathBuf::from).filter(|p| p.is_dir()) {
                    out.push(dir);
                }
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
            }
        }
    }
    Ok(out)
}

fn start_menu() -> anyhow::Result<PathBuf> {
    dirs::config_dir().map(|d| d.join(r"Microsoft\Windows\Start Menu\Programs")).filter(|d| d.is_dir()).ok_or_else(|| anyhow::anyhow!("no Start menu folder"))
}

fn shortcut(link: &Path, exe: &Path, args: &str) -> anyhow::Result<()> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    rf_win::shell::ensure_com();
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe.as_os_str()))?;
        l.SetArguments(&HSTRING::from(args))?;
        l.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0)?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(link.as_os_str()), true)?;
    }
    Ok(())
}

const APPS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\FolderFinch";

fn list_in_apps(root: &Path, exe: &Path) -> anyhow::Result<()> {
    let k = windows_registry::CURRENT_USER.create(APPS_KEY)?;
    k.set_string("DisplayName", NAME)?;
    k.set_string("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    k.set_string("DisplayIcon", format!("{},0", exe.display()))?;
    k.set_string("InstallLocation", root.display().to_string())?;
    k.set_string("UninstallString", format!("\"{}\" {UNINSTALL_ARG}", exe.display()))?;
    k.set_string("QuietUninstallString", format!("\"{}\" {UNINSTALL_ARG} --quiet", exe.display()))?;
    k.set_u32("NoModify", 1)?;
    k.set_u32("NoRepair", 1)?;
    Ok(())
}

/// The root an installed copy is in: only a folder of this installer's making is ever removed.
fn own_root(exe: &Path) -> Option<PathBuf> {
    let current = exe.parent()?;
    let root = current.parent()?;
    (current.file_name()? == "current" && exe.file_name()? == EXE && root.join(".portable").is_file() && root.join("data").is_dir()).then(|| root.to_path_buf())
}

fn ask_and_leave(me: &Path, quiet: bool, slovak: bool) -> anyhow::Result<()> {
    let root = own_root(me).ok_or_else(|| anyhow::anyhow!("{} is not an installed copy", me.display()))?;
    let scratch = std::env::var_os(ROOT_ENV).is_some();
    let question = if slovak {
        "Odinštalovať FolderFinch?\n\nPriečinky bude znova otvárať Prieskumník Windows. Tvojich súborov sa to netýka."
    } else {
        "Uninstall FolderFinch?\n\nWindows File Explorer opens your folders again. Your files are not touched."
    };
    if !quiet && !say(question, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) {
        return Ok(());
    }
    if !scratch {
        // what the user turned on in Settings goes back first, while the program that knows how is still here
        let classes = rf_win::default_fm::CLASSES;
        if rf_win::default_fm::is_enabled(classes) {
            rf_win::default_fm::disable(classes)?;
        }
        if rf_win::dialogs::starts_with_windows() {
            rf_win::dialogs::set_start_with_windows(me, false)?;
        }
        if let Ok(menu) = start_menu() {
            let _ = std::fs::remove_file(menu.join(format!("{NAME}.lnk")));
        }
        let _ = windows_registry::CURRENT_USER.remove_tree(APPS_KEY);
    }
    let helper = std::env::temp_dir().join(format!("folderfinch-uninstall-{}.exe", std::process::id()));
    std::fs::copy(me, &helper)?;
    Command::new(&helper).arg(REMOVE_ARG).arg(&root).current_dir(std::env::temp_dir()).spawn()?;
    Ok(())
}

/// Ends the copies that run from `root` and deletes it: the program, its settings and what it kept. Runs from the temporary folder.
fn remove(root: &Path) -> anyhow::Result<()> {
    let exe = root.join("current").join(EXE);
    if own_root(&exe).as_deref() != Some(root) {
        anyhow::bail!("{} is not a folder of {NAME}", root.display());
    }
    let mut last = None;
    for _ in 0..40 {
        end_processes(&root.join("current"));
        match remove_known(root) {
            Ok(()) => {
                last = None;
                break;
            }
            Err(e) => last = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    // this copy goes too, once it has ended (Windows deletes it at the next start)
    if let Ok(me) = std::env::current_exe() {
        unsafe {
            let _ = windows::Win32::Storage::FileSystem::MoveFileExW(&HSTRING::from(me.as_os_str()), None, windows::Win32::Storage::FileSystem::MOVEFILE_DELAY_UNTIL_REBOOT);
        }
    }
    last.map_or(Ok(()), |e| Err(e.into()))
}

/// Deletes what the installer and the program put into `root`, and the folder itself only when nothing else is in it.
fn remove_known(root: &Path) -> std::io::Result<()> {
    for d in ["current", "data"] {
        let p = root.join(d);
        // (a link or a junction put there by hand is taken away, never what it leads to)
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => std::fs::remove_dir(&p)?,
            Ok(_) => std::fs::remove_dir_all(&p)?,
            Err(_) => {}
        }
    }
    match std::fs::remove_file(root.join(".portable")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let _ = std::fs::remove_dir(root);
    Ok(())
}

/// Ends every process whose program file is in `folder` (the window kept in the background, the menu's helper, a copy that was
/// running when a newer one took its name).
fn end_processes(folder: &Path) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess};
    let want = format!("{}\\", folder.to_string_lossy().to_lowercase());
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            if e.th32ProcessID != std::process::id()
                && let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, e.th32ProcessID)
            {
                let mut b = [0u16; 1024];
                let mut n = b.len() as u32;
                if QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n).is_ok() && String::from_utf16_lossy(&b[..n as usize]).to_lowercase().starts_with(&want) {
                    let _ = TerminateProcess(p, 0);
                }
                let _ = CloseHandle(p);
            }
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ff-install-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn only_a_setup_file_or_the_argument_installs() {
        let p = Path::new;
        assert!(is_setup(p(r"C:\d\FolderFinch-Setup.exe"), None) && is_setup(p(r"C:\d\FolderFinch.exe"), Some("--install")));
        assert!(!is_setup(p(r"C:\d\FolderFinch.exe"), None));
        // a folder dropped on the setup file is not an install
        assert!(!is_setup(p(r"C:\d\FolderFinch-Setup.exe"), Some(r"C:\x")));
    }

    #[test]
    fn the_preset_is_read_whole_and_takes_the_pins() {
        let t = first_settings(PRESET, &[PathBuf::from(r"D:\a b\'x'"), PathBuf::from(r"\\nas\y")], (true, false, true)).unwrap();
        let s = crate::settings::Settings::parse_lenient_pub(&t).unwrap();
        assert!(s.show_hidden && s.show_extensions && !s.show_system_files);
        assert!(s.windows_file_explorer_theme && s.sidebar_explorer && s.menu.own_menu && !s.auto_update);
        let back: toml::Table = t.parse().unwrap();
        assert_eq!(back["pinned"].as_array().unwrap()[0].as_str(), Some(r"D:\a b\'x'"));
        // every key of the preset is one the program knows
        let known = toml::to_string(&crate::settings::Settings::default()).unwrap().parse::<toml::Table>().unwrap();
        // (these two are left out of the file while they are the default)
        let quiet = ["explorer_sidebar_width", "toolbar_look"];
        let skipped: Vec<String> = PRESET.parse::<toml::Table>().unwrap().keys().filter(|k| !known.contains_key(k.as_str()) && !quiet.contains(&k.as_str())).cloned().collect();
        assert!(skipped.is_empty(), "{skipped:?}");
    }

    #[test]
    fn a_newer_program_takes_the_place_of_the_older() {
        let d = folder("put");
        std::fs::write(d.join("setup.exe"), "2").unwrap();
        std::fs::write(d.join("a.exe"), "1").unwrap();
        put(&d.join("setup.exe"), &d.join("a.exe")).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("a.exe")).unwrap(), "2");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2, "nothing is left beside it");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_a_folder_of_ours_is_removed_and_nothing_else_in_it() {
        let d = folder("remove");
        let exe = d.join("current").join(EXE);
        assert!(remove(&d).is_err(), "not ours yet");
        std::fs::create_dir_all(d.join("current")).unwrap();
        std::fs::create_dir_all(d.join("data")).unwrap();
        std::fs::write(&exe, "x").unwrap();
        std::fs::write(d.join(".portable"), "").unwrap();
        std::fs::write(d.join("mine.txt"), "keep").unwrap();
        assert_eq!(own_root(&exe).as_deref(), Some(d.as_path()));
        remove_known(&d).unwrap();
        assert!(!d.join("current").exists() && !d.join("data").exists() && d.join("mine.txt").exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
