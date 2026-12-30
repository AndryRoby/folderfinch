// Commands of Store apps and Windows 11 packages (Paint, Photos, Notepad...). File Explorer adds them by itself; another program
// does not get them from the ordinary menu, so they are read from the packages' manifests and called through IExplorerCommand.
use crate::font::w;
use crate::canvas::Picture;
use crate::helper::bitmap_picture;
use crate::protocol::WinItem;
use std::path::Path;
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

/// One command of a manifest: the item type ("*", ".jpg", "Directory"), the class and the name.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub item_type: String,
    pub clsid: String,
    pub id: String,
}

fn attribute_of<'a>(z: &'a str, label: &str) -> Option<&'a str> {
    let mut since = 0;
    while let Some(i) = z[since..].find(label).map(|i| i + since) {
        let before = z[..i].chars().next_back().map(char::is_whitespace).unwrap_or(false);
        let k = z[i + label.len()..].trim_start();
        if let (true, Some(k)) = (before, k.strip_prefix('=')) {
            let k = k.trim_start();
            let u = k.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            return k[1..].split(u).next();
        }
        since = i + label.len();
    }
    None
}

/// Takes the menu commands out of a manifest. Going through the tags in order is enough; the namespaces differ (desktop4, desktop5...).
pub fn from_manifest(xml: &str) -> Vec<Entry> {
    let mut v = Vec::new();
    if !xml.contains("fileExplorerContextMenus") {
        return v;
    }
    let mut item_type: Option<&str> = None;
    for z in xml.split('<').skip(1) {
        let zn = z.split('>').next().unwrap_or("");
        let label = zn.split(|c: char| c.is_whitespace() || c == '/').find(|x| !x.is_empty()).unwrap_or("").rsplit(':').next().unwrap_or("");
        match (zn.starts_with('/'), label) {
            (false, "ItemType") => item_type = attribute_of(zn, "Type"),
            (true, "ItemType") => item_type = None,
            (false, "Verb") => {
                if let (Some(t), Some(c), Some(i)) = (item_type, attribute_of(zn, "Clsid"), attribute_of(zn, "Id")) {
                    v.push(Entry { item_type: t.to_lowercase(), clsid: c.trim_matches(['{', '}']).to_lowercase(), id: i.into() })
                }
            }
            _ => {}
        }
    }
    v
}

/// Does the command hold for all the selected paths?
pub fn applies(item_type: &str, paths: &[(String, bool)], background: bool) -> bool {
    if background {
        return item_type == "directory\\background";
    }
    !paths.is_empty()
        && paths.iter().all(|(c, folder)| match item_type {
            "*" => !folder,
            "directory" => *folder && c.len() > 3,
            "drive" => *folder && c.len() <= 3,
            "folder" => *folder,
            t if t.starts_with('.') => !folder && c.to_lowercase().ends_with(t),
            _ => false,
        })
}

unsafe fn subkeys(k: HKEY) -> Vec<String> {
    let mut v = Vec::new();
    for i in 0.. {
        let (mut b, mut n) = ([0u16; 256], 256u32);
        if RegEnumKeyExW(k, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
            break;
        }
        v.push(String::from_utf16_lossy(&b[..n as usize]));
    }
    v
}

unsafe fn registry_text(k: HKEY, name_key: &str, label: &str) -> Option<String> {
    let (mut b, mut n) = ([0u16; 1024], 2048u32);
    RegGetValueW(k, PCWSTR(w(name_key).as_ptr()), PCWSTR(w(label).as_ptr()), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut _), Some(&mut n)).ok().ok()?;
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}

/// All commands of the installed packages. The manifests are read only after the list of packages has changed, otherwise the note in `cache` will do.
pub fn all_entries(cache: &Path) -> Vec<Entry> {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CLASSES_ROOT, windows::core::w!("PackagedCom\\Package"), None, KEY_READ, &mut k).is_err() {
            return Vec::new();
        }
        let mena = subkeys(k);
        let _ = RegCloseKey(k);
        // FNV of the package names: a name carries the version too
        let fingerprint = format!("1 {:016x}", mena.iter().flat_map(|m| m.bytes().chain([0])).fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)));
        if let Ok(t) = std::fs::read_to_string(cache) {
            let mut r = t.lines();
            if r.next() == Some(fingerprint.as_str()) {
                return r.filter_map(|x| if let [a, b, c] = x.split('\t').collect::<Vec<_>>()[..] { Some(Entry { item_type: a.into(), clsid: b.into(), id: c.into() }) } else { None }).collect();
            }
        }
        let mut v = Vec::new();
        let programs = std::env::var("ProgramFiles").unwrap_or_default();
        for m in &mena {
            let root = registry_text(HKEY_CLASSES_ROOT, &format!(r"Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages\{m}"), "PackageRootFolder");
            // a package from outside the Store has its programs elsewhere, but its manifest is always in WindowsApps as well
            let x = root.and_then(|k| std::fs::read_to_string(Path::new(&k).join("AppxManifest.xml")).ok()).or_else(|| std::fs::read_to_string(format!(r"{programs}\WindowsApps\{m}\AppxManifest.xml")).ok());
            for z in x.map(|x| from_manifest(&x)).unwrap_or_default() {
                if !v.contains(&z) {
                    v.push(z)
                }
            }
        }
        if let Some(d) = cache.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let t: String = v.iter().map(|z| format!("{}\t{}\t{}\n", z.item_type, z.clsid, z.id)).collect();
        let _ = std::fs::write(cache, format!("{fingerprint}\n{t}"));
        v
    }
}

unsafe fn text(p: windows::core::Result<PWSTR>) -> String {
    let Ok(p) = p else { return String::new() };
    if p.is_null() {
        return String::new();
    }
    let t = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const _));
    t
}

unsafe fn icon_to_picture(i: HICON) -> Option<Picture> {
    let mut f = ICONINFO::default();
    let v = GetIconInfo(i, &mut f).ok().and_then(|_| bitmap_picture(f.hbmColor));
    let _ = DeleteObject(f.hbmColor.into());
    let _ = DeleteObject(f.hbmMask.into());
    let _ = DestroyIcon(i);
    v
}

/// A picture by "path,-number" or by a picture file.
unsafe fn picture_from_location(s: &str) -> Option<Picture> {
    if s.is_empty() {
        return None;
    }
    let mut b = w(s);
    b.resize(b.len().max(1024), 0);
    let n = PathParseIconLocationW(PWSTR(b.as_mut_ptr()));
    let path_text = String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]);
    let small = path_text.to_lowercase();
    if small.ends_with(".png") || small.ends_with(".jpg") {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(w(&path_text).as_ptr()), None).ok()?;
        let h = f.GetImage(SIZE { cx: 16, cy: 16 }, SIIGBF_THUMBNAILONLY).ok()?;
        let o = bitmap_picture(h);
        let _ = DeleteObject(h.into());
        return o;
    }
    let mut i = HICON::default();
    SHDefExtractIconW(PCWSTR(w(&path_text).as_ptr()), n, 0, Some(&mut i), None, 16).ok().ok()?;
    if i.is_invalid() { None } else { icon_to_picture(i) }
}

pub struct Commands {
    items_array: Option<IShellItemArray>,
    v: Vec<IExplorerCommand>,
    submenus: Vec<usize>,
}

/// The numbers of package commands and of their submenus, so that they do not mix with the items of the ordinary menu.
pub const FIRST_COMMAND: u32 = 0x1_0000;
pub const FIRST_SUBMENU: u32 = 0x4000_0000;

impl Commands {
    pub fn fresh(items_array: Option<IShellItemArray>) -> Commands {
        Commands { items_array, v: Vec::new(), submenus: Vec::new() }
    }

    unsafe fn item(&mut self, c: IExplorerCommand, id: &str) -> Option<WinItem> {
        let a = self.items_array.as_ref();
        let state = c.GetState(a, false).or_else(|_| c.GetState(a, true)).unwrap_or(0) as u32;
        // ECS_HIDDEN 2, ECS_DISABLED 1, ECS_CHECKED 8
        if state & 2 != 0 {
            return None;
        }
        let attributes = c.GetFlags().unwrap_or(0) as u32;
        // ECF_ISSEPARATOR 8, ECF_HASSUBCOMMANDS 1
        if attributes & 8 != 0 {
            return Some(WinItem { line_item: true, ..Default::default() });
        }
        let t = text(c.GetTitle(a));
        if t.trim().is_empty() {
            return None;
        }
        let icon = picture_from_location(&text(c.GetIcon(a)));
        self.v.push(c);
        let i = self.v.len() - 1;
        let submenu = (attributes & 1 != 0).then(|| {
            self.submenus.push(i);
            FIRST_SUBMENU + self.submenus.len() as u32 - 1
        });
        Some(WinItem { id: FIRST_COMMAND + i as u32, text: crate::helper::without_ampersands(&t), verb: id.into(), enabled: state & 1 == 0, checked: state & 8 != 0, submenu, icon, ..Default::default() })
    }

    pub unsafe fn list(&mut self, entries: &[Entry], paths: &[(String, bool)], background: bool) -> Vec<WinItem> {
        let (mut v, mut seen): (Vec<WinItem>, Vec<&str>) = (Vec::new(), Vec::new());
        for z in entries.iter().filter(|z| applies(&z.item_type, paths, background)) {
            if seen.contains(&z.clsid.as_str()) {
                continue;
            }
            seen.push(&z.clsid);
            let Ok(g) = GUID::try_from(z.clsid.as_str()) else { continue };
            let c: windows::core::Result<IExplorerCommand> = CoCreateInstance(&g, None, CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER);
            if let Some(p) = c.ok().and_then(|c| self.item(c, &z.id)) {
                v.push(p)
            }
        }
        v
    }

    pub unsafe fn submenu_of(&mut self, id: u32) -> Vec<WinItem> {
        let mut v = Vec::new();
        let Some(c) = self.submenus.get((id - FIRST_SUBMENU) as usize).and_then(|i| self.v.get(*i)).cloned() else { return v };
        if let Ok(e) = c.EnumSubCommands() {
            loop {
                let mut k = [None];
                let mut n = 0;
                if e.Next(&mut k, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                if let Some(p) = k[0].take().and_then(|c| self.item(c, "")) {
                    v.push(p)
                }
            }
        }
        v
    }

    pub unsafe fn start(&self, id: u32) -> bool {
        self.v.get((id - FIRST_COMMAND) as usize).map(|c| c.Invoke(self.items_array.as_ref(), None).is_ok()).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest() {
        let x = r#"<Package><desktop4:Extension Category="windows.fileExplorerContextMenus"><desktop4:FileExplorerContextMenus>
            <desktop4:ItemType Type="*"><desktop4:Verb Id="A" Clsid="AAAA-1"/><desktop4:Verb Clsid='{BBBB-2}' Id='B' /></desktop4:ItemType>
            <desktop5:ItemType Type="Directory\Background"><desktop5:Verb Id="C" Clsid="c-3"></desktop5:Verb></desktop5:ItemType>
            </desktop4:FileExplorerContextMenus></desktop4:Extension><x:Verb Id="mimo" Clsid="d-4"/></Package>"#;
        let v = from_manifest(x);
        assert_eq!(v.iter().map(|z| (z.item_type.as_str(), z.clsid.as_str(), z.id.as_str())).collect::<Vec<_>>(), [("*", "aaaa-1", "A"), ("*", "bbbb-2", "B"), ("directory\\background", "c-3", "C")]);
        assert!(from_manifest("<a><ItemType Type=\"*\"><Verb Id=\"x\" Clsid=\"y\"/>").is_empty());
        assert!(from_manifest("fileExplorerContextMenus <<<>>< Verb Id= <ItemType Type= <Verb Id=\"").is_empty());
    }

    #[test]
    fn types() {
        let s = |v: &[(&str, bool)]| v.iter().map(|(a, b)| (a.to_string(), *b)).collect::<Vec<_>>();
        assert!(applies("*", &s(&[("C:\\a.JPG", false)]), false) && applies(".jpg", &s(&[("C:\\a.JPG", false)]), false));
        assert!(!applies(".jpg", &s(&[("C:\\a.jpg", false), ("C:\\b.png", false)]), false));
        assert!(applies("directory", &s(&[("C:\\x", true)]), false) && !applies("directory", &s(&[("C:\\", true)]), false) && applies("drive", &s(&[("C:\\", true)]), false));
        assert!(applies("directory\\background", &[], true) && !applies("*", &[], true) && !applies("*", &[], false));
    }
}
