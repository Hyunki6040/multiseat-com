//! What is shown, in the language of Windows. Code, files, logs and diagnostics stay English; only what is about to be shown passes through here,
//! so each person reads even the service's errors in their own language. A line of `lang/*.txt` is `English=translation`; {1}, {2}... = whatever stands there.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

#[link(name = "kernel32")]
unsafe extern "system" { fn GetUserDefaultUILanguage() -> u16; }
/// (primary language id of Windows, short name, texts)
const TEXTS: [(u16, &str, &str); 4] = [(0x12, "ko", include_str!("lang/ko.txt")), (0x11, "ja", include_str!("lang/ja.txt")), (0x19, "ru", include_str!("lang/ru.txt")), (0x0A, "es", include_str!("lang/es.txt"))];
/// Place in `TEXTS` + 1, 0 = English, MAX = not asked yet.
static NOW: AtomicUsize = AtomicUsize::new(if cfg!(test) { 0 } else { usize::MAX });

/// The translation, None = show it as it is.
pub fn find(s: &str) -> Option<String> {
    if NOW.load(Relaxed) == usize::MAX { let id = unsafe { GetUserDefaultUILanguage() } & 0x3FF; NOW.store(TEXTS.iter().position(|t| t.0 == id).map_or(0, |i| i + 1), Relaxed) }
    find_in(TEXTS[NOW.load(Relaxed).checked_sub(1)?].2, &s.replace('\n', "\\n").replace('\t', "\\t")).map(|t| t.replace("\\n", "\n").replace("\\t", "\t"))
}
pub fn tr(s: &str) -> String { find(s).unwrap_or_else(|| s.into()) }

fn find_in(texts: &str, s: &str) -> Option<String> {
    let lines = || texts.lines().filter_map(|l| l.split_once('='));
    if let Some(l) = lines().find(|l| l.0 == s) { return Some(l.1.into()) }
    // The first line that fits, so the order in the files matters.
    lines().find_map(|(from, to)| Some((holes(from, s)?, to))).map(|(h, to)| h.iter().enumerate().fold(to.to_string(), |t, (i, h)| t.replace(&format!("{{{}}}", i + 1), &find_in(texts, h).unwrap_or_else(|| h.to_string()))))
}
/// What stands in the holes of `pattern`, if `s` fits it.
fn holes<'a>(pattern: &str, s: &'a str) -> Option<Vec<&'a str>> {
    let fixed: Vec<&str> = pattern.split(['{', '}']).step_by(2).collect();
    let (mut s, mut out) = (s.strip_prefix(fixed[0])?, vec![]);
    for (i, f) in fixed.iter().enumerate().skip(1) {
        let at = if i + 1 == fixed.len() { s.strip_suffix(f)?.len() } else { s.find(f)? };
        if at == 0 { return None }
        out.push(&s[..at]);
        s = &s[at + f.len()..];
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    pub const NAMES: [&str; 4] = [TEXTS[0].1, TEXTS[1].1, TEXTS[2].1, TEXTS[3].1];
    /// `s` in language `i` of `NAMES`, whatever Windows speaks.
    pub fn in_language(i: usize, s: &str) -> Option<String> { find_in(TEXTS[i].2, s) }
    /// For pictures only: changes it for the whole process.
    pub fn speak(i: usize) { NOW.store(i, Relaxed) }

    #[test]
    fn fills_holes() {
        let t = "Left=L\n{1}, pending={1} (p)\nPC {1} sound: {2}=[{2}] of {1}";
        assert_eq!(find_in(t, "PC 2 sound: Left, pending").as_deref(), Some("[L] of 2 (p)"));
        assert_eq!(find_in(t, "PC 2 sound: Left").as_deref(), Some("[L] of 2"));
        assert_eq!(find_in(t, "PC  sound: "), None);
        assert_eq!(find_in(t, "left"), None);
    }
    /// Every file has the same lines in the same order, every hole is used, and the code still contains the text.
    #[test]
    fn files_match_each_other_and_the_code() {
        let code: String = std::fs::read_dir("src").unwrap().filter_map(|f| std::fs::read_to_string(f.unwrap().path()).ok()).collect();
        let keys = |i: usize| TEXTS[i].2.lines().map(|l| l.split_once('=').unwrap_or_else(|| panic!("{}: no = in {l}", TEXTS[i].1))).collect::<Vec<_>>();
        for i in 0..TEXTS.len() {
            assert_eq!(keys(i).iter().map(|k| k.0).collect::<Vec<_>>(), keys(0).iter().map(|k| k.0).collect::<Vec<_>>(), "{}", TEXTS[i].1);
            for (from, to) in keys(i) { for n in 1..=9 { let h = format!("{{{n}}}"); assert_eq!(from.contains(&h), to.contains(&h), "{}: {to}", TEXTS[i].1) } }
        }
        for (k, _) in keys(0) { for word in k.split(['{', '}']).step_by(2).flat_map(|f| f.split([' ', ',', '.', ':', '"'])) { assert!(code.contains(word.trim_matches('\'')), "{k}: {word} is not in the code") } }
    }
}
