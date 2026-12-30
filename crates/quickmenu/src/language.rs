// The menu's texts in two languages. The host says which one holds; the names of Windows' items are always in Windows' language.
use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);
/// The program is in Slovak or English and Windows in another language: Windows' basic commands (Open, Copy) are said in the
/// program's language. In the other languages we have no translation of them, they stay as Windows gave them.
static OWN_VERBS: AtomicBool = AtomicBool::new(false);

/// `code` is the host's language ("sk-SK", "en", "de-DE").
pub fn set(code: &str) {
    let (sk, en) = (code.starts_with("sk"), code.starts_with("en"));
    ENGLISH.store(!sk, Ordering::Relaxed);
    let windows = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() & 0x3FF };
    OWN_VERBS.store(sk && windows != 0x1B || en && windows != 0x09, Ordering::Relaxed);
}

pub fn own_verbs() -> bool {
    OWN_VERBS.load(Ordering::Relaxed)
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

pub fn t(sk: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { sk }
}
