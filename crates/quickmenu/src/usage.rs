// What the user uses with which files. One text file on this PC: the kind, the item's name, the count, the day of the last use.
use std::collections::BTreeMap;
use std::path::Path;

/// The kind of a selection. File names are not written anywhere.
pub fn kind(paths: &[String], folders: usize) -> &'static str {
    if paths.is_empty() {
        return "background";
    }
    if folders == paths.len() {
        return "folder";
    }
    let one = |c: &String| -> &'static str {
        match Path::new(c).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default().as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "avif" | "svg" | "ico" | "psd" => "picture",
            "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" | "ts" => "video",
            "mp3" | "flac" | "wav" | "m4a" | "ogg" | "opus" | "aac" => "sound",
            "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "iso" => "archive",
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "rtf" | "epub" => "document",
            "txt" | "md" | "json" | "toml" | "yaml" | "yml" | "xml" | "csv" | "log" | "ini" | "html" | "css" | "js" | "mjs" | "rs" | "py" | "kt" | "java" | "c" | "cpp" | "h" | "cs" | "sh" | "ps1" | "bat" => "text",
            "exe" | "msi" | "lnk" => "program",
            _ => "other",
        }
    };
    let a = one(&paths[0]);
    if folders == 0 && paths.iter().all(|c| one(c) == a) {
        a
    } else {
        "mixed"
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    v: BTreeMap<(String, String), (u32, u32)>,
}

/// Items that do not belong among the most used: they are on top anyway, or a slip would hurt.
const NEVER: [&str; 4] = ["open", "delete", "ownership", "waiting"];

impl Usage {
    pub fn from_text(t: &str) -> Usage {
        let mut p = Usage::default();
        for r in t.lines() {
            let s: Vec<&str> = r.split('\t').collect();
            if let [d, k, n, den] = s[..] {
                if let (Ok(n), Ok(den)) = (n.parse(), den.parse()) {
                    p.v.insert((d.into(), k.into()), (n, den));
                }
            }
        }
        p
    }
    pub fn to_text(&self) -> String {
        self.v.iter().map(|((d, k), (n, den))| format!("{d}\t{k}\t{n}\t{den}\n")).collect()
    }
    pub fn add_use(&mut self, kind: &str, name_key: &str, den: u32) {
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let e = self.v.entry((clean(kind), clean(name_key))).or_insert((0, 0));
        *e = (e.0.saturating_add(1), den);
        // old and rare ones go, the file does not grow
        if self.v.len() > 400 {
            self.v.retain(|_, (n, d)| *n > 1 || *d + 90 > den)
        }
    }
    /// The most used items for a kind, used at least twice; with the same count the more recent use decides.
    pub fn most_used(&self, kind: &str, n: usize) -> Vec<String> {
        let mut v: Vec<(&String, &(u32, u32))> = self.v.iter().filter(|((d, k), (p, _))| d == kind && *p >= 2 && !NEVER.contains(&k.as_str())).map(|((_, k), h)| (k, h)).collect();
        v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        v.into_iter().take(n).map(|x| x.0.clone()).collect()
    }
    pub fn load(path_text: &Path) -> Usage {
        std::fs::read_to_string(path_text).map(|t| Usage::from_text(&t)).unwrap_or_default()
    }
    /// Writes through a temporary file. It is read again before writing, so that two menus at once do not overwrite each other.
    pub fn record_use(path_text: &Path, kind: &str, name_key: &str, den: u32) -> std::io::Result<()> {
        let mut p = Usage::load(path_text);
        p.add_use(kind, name_key, den);
        if let Some(d) = path_text.parent() {
            std::fs::create_dir_all(d)?
        }
        let temporary = path_text.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&temporary, p.to_text())?;
        std::fs::rename(&temporary, path_text)
    }
}

pub fn today() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| (d.as_secs() / 86400) as u32).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_and_threshold() {
        let mut p = Usage::default();
        for (k, n) in [("Skicár", 3), ("raz", 1), ("Zed", 3), ("open", 50), ("delete", 50), ("copy", 9)] {
            for i in 0..n {
                p.add_use("picture", k, if k == "Zed" { 100 + i } else { 10 })
            }
        }
        assert_eq!(p.most_used("picture", 5), ["copy", "Zed", "Skicár"]);
        assert_eq!(p.most_used("picture", 1), ["copy"]);
        assert!(p.most_used("video", 5).is_empty());
        assert_eq!(Usage::from_text(&p.to_text()), p);
        assert_eq!(Usage::from_text("a\tb\nx\ty\tz\t1\n\u{0}"), Usage::default());
    }

    #[test]
    fn other_one() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(kind(&s(&["C:\\a.JPG", "b.png"]), 0), "picture");
        assert_eq!(kind(&s(&["a.jpg", "b.mp4"]), 0), "mixed");
        assert_eq!(kind(&s(&["C:\\x.y"]), 1), "folder");
        assert_eq!(kind(&s(&["bez"]), 0), "other");
        assert_eq!(kind(&[], 0), "background");
    }

    #[test]
    fn writing_to_disk() {
        let c = std::env::temp_dir().join(format!("ponuka-test-{}", std::process::id())).join("p.txt");
        for _ in 0..3 {
            Usage::record_use(&c, "text", "Zed", 5).unwrap();
        }
        assert_eq!(Usage::load(&c).most_used("text", 5), ["Zed"]);
        std::fs::remove_dir_all(c.parent().unwrap()).unwrap();
    }
}
