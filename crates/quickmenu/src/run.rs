// Running the menu's own commands. Paths are always separate arguments, never a part of a command line for cmd.
use crate::language::t;
use crate::model::Action;
use crate::font::w;
use crate::compose::Selection;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, SetFileAttributesW, FILE_FLAGS_AND_ATTRIBUTES, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_YESNO, SW_SHOWNORMAL};

/// An argument by the rules of CommandLineToArgvW (for ShellExecute, where they have to be joined into one text).
pub fn quoted(s: &str) -> String {
    if !s.is_empty() && !s.contains([' ', '\t', '"']) {
        return s.into();
    }
    let (mut v, mut backslashes) = (String::from("\""), 0);
    for c in s.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                v.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                backslashes = 0;
            }
            _ => {
                v.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
            }
        }
        if c != '\\' {
            v.push(c)
        }
    }
    v.extend(std::iter::repeat_n('\\', backslashes * 2));
    v.push('"');
    v
}

/// The full path of a program to run as administrator. A bare name means a program in System32; any other program needs its full path.
fn system_program(program: &str) -> Option<String> {
    if program.contains(['\\', '/']) {
        return std::path::Path::new(program).is_absolute().then(|| program.into());
    }
    let name = if program.contains('.') { program.to_string() } else { format!("{program}.exe") };
    let mut b = [0u16; 260];
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut b)) } as usize;
    let p = std::path::Path::new(&String::from_utf16_lossy(b.get(..n)?)).join(name);
    p.is_file().then(|| p.to_string_lossy().into_owned())
}

fn as_administrator(program: &str, args: &[String], folder: &str) -> Result<(), String> {
    let Some(program) = system_program(program) else { return Err(format!("{program}: {}", t("na spustenie ako správca treba celú cestu", "a full path is needed to run it as administrator"))) };
    let program = program.as_str();
    let a = args.iter().map(|x| quoted(x)).collect::<Vec<_>>().join(" ");
    let h = unsafe { ShellExecuteW(None, windows::core::w!("runas"), PCWSTR(w(program).as_ptr()), PCWSTR(w(&a).as_ptr()), PCWSTR(w(folder).as_ptr()), SW_SHOWNORMAL) };
    // a refused administrator prompt is not an error to report
    if h.0 as usize > 32 || h.0 as usize == 5 { Ok(()) } else { Err(format!("{program}: {}", t("nespustil sa", "did not start"))) }
}

/// A path Windows takes above 260 characters too.
pub fn long_path(c: &str) -> String {
    if c.len() < 240 || c.starts_with(r"\\?\") {
        return c.into();
    }
    match c.strip_prefix(r"\\") {
        Some(z) => format!(r"\\?\UNC\{z}"),
        None => format!(r"\\?\{c}"),
    }
}

/// Is there a file, a file from another program or a picture in the clipboard?
pub fn can_paste() -> bool {
    unsafe {
        let has = |f: u32| f != 0 && IsClipboardFormatAvailable(f).is_ok();
        has(15) || has(8) || has(RegisterClipboardFormatW(windows::core::w!("FileGroupDescriptorW"))) || has(RegisterClipboardFormatW(windows::core::w!("Shell IDList Array")))
    }
}

/// "Copy as path": each in quotes and on its own line, as File Explorer does it.
pub fn as_paths(v: &Selection) -> String {
    let c = if v.background() { std::slice::from_ref(&v.folder) } else { &v.paths[..] };
    c.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join("\r\n")
}

pub fn to_clipboard(text: &str) -> Result<(), String> {
    let v = w(text);
    unsafe {
        for i in 0..10 {
            if OpenClipboard(None::<HWND>).is_ok() {
                break;
            }
            if i == 9 {
                return Err(t("Schránku práve drží iný program.", "Another program is holding the clipboard.").into());
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let r = (|| -> windows::core::Result<()> {
            EmptyClipboard()?;
            let g = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2)?;
            let p = GlobalLock(g) as *mut u16;
            std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
            let _ = GlobalUnlock(g);
            SetClipboardData(13, Some(HANDLE(g.0)))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        r.map_err(|e| e.message())
    }
}

/// Switches an attribute for all after the first one, so that they are the same after one click. Returns how many failed.
pub fn toggle_attribute(paths: &[String], bit: u32) -> usize {
    let read_text = |c: &str| unsafe { GetFileAttributesW(PCWSTR(w(&long_path(c)).as_ptr())) };
    let turn_on = paths.first().map(|c| read_text(c) & bit == 0).unwrap_or(false);
    paths
        .iter()
        .filter(|c| {
            let a = read_text(c);
            if a == INVALID_FILE_ATTRIBUTES {
                return true;
            }
            let fresh = if turn_on { a | bit } else { a & !bit };
            unsafe { SetFileAttributesW(PCWSTR(w(&long_path(c)).as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(fresh)).is_err() }
        })
        .count()
}

/// Runs with administrator rights already: the administrators' group becomes the owner and gets full access.
pub fn take_ownership(paths: &[String]) -> i32 {
    let mut failed = 0;
    for c in paths {
        for a in [["/setowner", "*S-1-5-32-544"], ["/grant", "*S-1-5-32-544:F"]] {
            let mut p = Command::new("icacls.exe");
            p.arg(long_path(c)).args(a).args(["/c", "/l", "/q"]);
            if std::path::Path::new(c).is_dir() {
                p.arg("/t");
            }
            if !p.creation_flags(0x0800_0000).status().map(|s| s.success()).unwrap_or(false) {
                failed = 1
            }
        }
    }
    failed
}

/// A command of the menu's own. Opening goes through Explorer, so that other programs' extensions are not loaded into this process.
pub fn run(a: &Action, v: &Selection) -> Result<(), String> {
    let error_of = |p: &str, e: std::io::Error| format!("{p}: {e}");
    match a {
        Action::OpenPlace(s) => Command::new("explorer.exe").arg(s).spawn().map(drop).map_err(|e| error_of(s, e)),
        Action::Run { elevated: true, program, args } => as_administrator(program, args, &v.folder),
        Action::Run { program, args, .. } => Command::new(program).args(args).current_dir(&v.folder).creation_flags(0x10).spawn().map(drop).map_err(|e| error_of(program, e)),
        Action::CopyText(t) => to_clipboard(t),
        Action::Attribute(b) => match toggle_attribute(&v.paths, *b) {
            0 => Ok(()),
            n => Err(format!("{}: {n}", t("Súbory, pri ktorých sa vlastnosť nezmenila", "Files whose attribute did not change"))),
        },
        Action::Ownership => {
            let co = if v.paths.len() == 1 { v.paths[0].clone() } else { format!("{}: {}", t("Počet položiek", "Items"), v.paths.len()) };
            let question = format!("{}\n\n{co}\n\n{}", t("Prevziať vlastníctvo?", "Take ownership?"), t("Vlastníkom sa stanú správcovia tohto počítača a dostanú plné práva, pri priečinku aj ku všetkému v ňom. Vrátiť sa to jedným krokom nedá.", "The administrators of this PC become the owner and get full access, for a folder also to everything in it. This cannot be undone in one step."));
            if unsafe { MessageBoxW(None, PCWSTR(w(&question).as_ptr()), PCWSTR(w(t("Prevziať vlastníctvo", "Take ownership")).as_ptr()), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND) } != IDYES {
                return Ok(());
            }
            let ja = std::env::current_exe().map_err(|e| error_of("quickmenu", e))?;
            let mut a = vec![crate::ARG_OWNERSHIP.to_string()];
            a.extend(v.paths.iter().cloned());
            as_administrator(&ja.to_string_lossy(), &a, &v.folder)
        }
        Action::Nothing | Action::Windows { .. } | Action::ByName { .. } | Action::Verb(_) | Action::Host(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::CommandLineToArgvW;

    /// Anything in a name must come out the same after being joined and split by Windows.
    #[test]
    fn arguments_there_and_back() {
        let v = ["a", "", "a b", "C:\\a b\\", "x\"y", "\\\\nas\\x y\\\\", "a\\\"b c\\\\\"", "a & calc.exe", "%PATH% ^ |", "ľščť žý"];
        let t = std::iter::once("p.exe".to_string()).chain(v.iter().map(|x| quoted(x))).collect::<Vec<_>>().join(" ");
        let mut n = 0;
        unsafe {
            let p = CommandLineToArgvW(PCWSTR(w(&t).as_ptr()), &mut n);
            let out: Vec<String> = (1..n as usize).map(|i| (*p.add(i)).to_string().unwrap()).collect();
            assert_eq!(out, v);
        }
    }

    #[test]
    fn administrator_programs_have_full_paths() {
        let s = std::env::var("WINDIR").unwrap().to_lowercase() + r"\system32\";
        for p in ["cmd.exe", "regsvr32.exe", "cmd"] {
            let r = system_program(p).unwrap().to_lowercase();
            assert!(r.starts_with(&s) && std::path::Path::new(&r).is_file(), "{r}");
        }
        assert_eq!(system_program(r"C:\a b\x.exe").as_deref(), Some(r"C:\a b\x.exe"));
        assert!(system_program("no-such-program.exe").is_none() && system_program(r".\cmd.exe").is_none() && system_program(r"\cmd.exe").is_none());
    }

    #[test]
    fn attributes() {
        let d = std::env::temp_dir().join(format!("ponuka-priznak-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let c: Vec<String> = ["a & b.txt", "c.txt"].iter().map(|n| d.join(n).to_string_lossy().into_owned()).collect();
        c.iter().for_each(|x| std::fs::write(x, "x").unwrap());
        assert_eq!(toggle_attribute(&c[1..], 2), 0);
        // the first one is not hidden, so both get hidden
        assert_eq!(toggle_attribute(&c, 2), 0);
        let is_so = |x: &String| unsafe { GetFileAttributesW(PCWSTR(w(x).as_ptr())) & 2 != 0 };
        assert!(c.iter().all(is_so));
        assert_eq!(toggle_attribute(&c, 2), 0);
        assert!(!c.iter().any(is_so));
        assert_eq!(toggle_attribute(&["Z:\\nie je\\x".into()], 2), 1);
        std::fs::remove_dir_all(d).unwrap();
    }
}
