//! Profiles, the settings before the last change, event log and diagnostics.
use std::{fs::{self, File}, io::{self, Read, Seek, SeekFrom, Write}, path::{Path, PathBuf}, ptr::null_mut, sync::{Mutex, OnceLock}};
use windows_sys::{w, Win32::{System::{Registry::*, SystemInformation::GetLocalTime}, UI::Shell::IsUserAnAdmin}};
use super::{audio, config::{self, Config, Mode, Side, read}, devices, in_pc2, seat2, service, update, usb};

// ---- profiles: a line with the name, then the settings as in config.txt. Any local account can edit them. ----
fn profile(dir: &Path, slot: usize) -> PathBuf { dir.join(format!("profile{}.txt", slot + 1)) }
fn title(name: &str, slot: usize) -> String {
    let t: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    if t.trim().is_empty() { format!("Profile {}", slot + 1) } else { t.trim().into() }
}
fn names(dir: &Path) -> [Option<String>; 3] { [0, 1, 2].map(|i| read(&profile(dir, i)).map(|t| title(t.lines().next().unwrap_or(""), i))) }
fn store(dir: &Path, slot: usize, name: &str, c: &Config) -> Result<(), String> {
    fs::create_dir_all(dir).and_then(|_| config::replace(&profile(dir, slot), &format!("{}\n{}", title(name, slot), c.text()))).map_err(|e| format!("Could not save the profile: {e}"))
}
fn fetch(dir: &Path, slot: usize) -> Option<Config> { read(&profile(dir, slot)).map(|t| Config::parse(t.split_once('\n').map_or("", |x| x.1))) }

/// Names of the three stored profiles.
pub fn profiles() -> [Option<String>; 3] { names(&config::dir()) }
pub fn save_profile(slot: usize, name: &str, c: &Config) -> Result<(), String> { store(&config::dir(), slot, name, c) }
pub fn load_profile(slot: usize) -> Option<Config> { fetch(&config::dir(), slot) }
/// The settings before the last saved change.
pub fn previous() -> Option<Config> { read(&config::dir().join("config.prev.txt")).map(|t| Config::parse(&t)) }

// ---- log ----
const CAP: u64 = 200 * 1024;
/// Any user can redirect the shared folder, so what runs with administrator rights (the service, setup) logs next to the exe instead.
fn log_dir() -> PathBuf {
    static ADMIN: OnceLock<bool> = OnceLock::new();
    if *ADMIN.get_or_init(|| unsafe { IsUserAnAdmin() != 0 }) { config::program_dir() } else { config::dir() }
}
fn now() -> String { unsafe { let mut t = std::mem::zeroed(); GetLocalTime(&mut t); format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond) } }
/// The whole lines in the last `n` bytes.
fn tail(file: &Path, n: u64) -> io::Result<String> {
    let mut f = File::open(file)?;
    let (skip, mut b) = (f.metadata()?.len().saturating_sub(n), vec![]);
    f.seek(SeekFrom::Start(skip))?;
    f.take(n).read_to_end(&mut b)?;
    let t = String::from_utf8_lossy(&b);
    Ok(if skip == 0 { t.into() } else { t.split_once('\n').map_or("", |x| x.1).into() })
}
/// shortcut: a line that another process adds in the instant the older half is dropped is lost, use a named mutex if that ever matters.
fn append(file: &Path, line: &str) -> io::Result<()> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock();
    if file.metadata().is_ok_and(|m| m.len() > CAP) { config::replace(file, &tail(file, CAP / 2)?)? }
    File::options().append(true).create(true).open(file)?.write_all(format!("{}\n", line.replace(['\r', '\n'], " ")).as_bytes())
}
/// One line with date and time; never what was typed, passwords or account names.
pub fn log(text: &str) { let _ = append(&log_dir().join("log.txt"), &format!("{} {}", now(), clean(text, &accounts()))); }

// ---- diagnostics ----
/// Account names this process knows: its own, the stored one of PC 2, and everybody with a folder in C:\Users. Reads nothing in the shared folder: the service calls this.
fn accounts() -> Vec<String> {
    let folders = std::env::var_os("PUBLIC").and_then(|p| fs::read_dir(Path::new(&p).parent()?).ok()).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    folders.filter(|f| !["Public", "Default", "Default User", "All Users", "desktop.ini"].contains(&f.as_str()))
        .chain(std::env::var("USERNAME")).chain(seat2::stored_user().map(|u| u.rsplit('\\').next().unwrap_or("").into())).collect()
}
/// Blanks what tells who and which very device: folder names in C:\Users, serial numbers in USB ids, account names.
fn clean(text: &str, accounts: &[String]) -> String {
    let mut s = text.to_string();
    for mark in ["\\users\\", "/users/"] {
        let (low, mut out, mut at) = (s.to_ascii_lowercase(), String::new(), 0);
        while let Some(i) = low[at..].find(mark) {
            let from = at + i + mark.len();
            out += &s[at..from];
            out.push('*');
            at = from + s[from..].find(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\r', '\n']).unwrap_or(s.len() - from);
        }
        s = out + &s[at..];
    }
    // USB\VID_046D&PID_C52B\serial, or the same with # in a device path.
    s = s.split_inclusive(char::is_whitespace).map(|w| {
        let serial = w.to_ascii_lowercase().find("vid_").and_then(|v| Some(v + w[v..].find(['\\', '#'])? + 1));
        // A Bluetooth device often has its address in its name.
        if w.trim().len() >= 12 && w.trim().bytes().all(|b| b.is_ascii_hexdigit()) { return format!("*{}", &w[w.trim_end().len()..]) }
        serial.map_or(w.into(), |i| format!("{}*{}", &w[..i], &w[i + w[i..].find(|c: char| c.is_whitespace() || matches!(c, ':' | '#' | '"')).unwrap_or(w.len() - i)..]))
    }).collect();
    let mut accounts: Vec<&String> = accounts.iter().filter(|n| !n.is_empty()).collect();
    accounts.sort_by_key(|n| std::cmp::Reverse(n.len())); // "Kim Lee" before "Kim"
    for name in accounts {
        let (low, mut out, mut at) = (s.to_ascii_lowercase(), String::new(), 0);
        // Only whole words, but letters of other scripts may follow a name (Korean particles do).
        let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        for (i, n) in low.match_indices(&name.to_ascii_lowercase()) {
            if word(low[..i].chars().next_back()) || word(low[i + n.len()..].chars().next()) { continue }
            out = out + &s[at..i] + "(account)";
            at = i + n.len();
        }
        s = out + &s[at..];
    }
    s
}
fn windows() -> String {
    let key = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let text = |name| { let (mut b, mut n) = ([0u16; 64], 128); let rc = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, null_mut(), b.as_mut_ptr().cast(), &mut n) }; if rc == 0 { String::from_utf16_lossy(&b[..n as usize / 2]).trim_end_matches('\0').into() } else { String::from("?") } };
    let (mut patch, mut n) = (0u32, 4);
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("UBR"), RRF_RT_REG_DWORD, null_mut(), (&raw mut patch).cast(), &mut n) };
    format!("{} {} ({}.{patch})", text(w!("EditionID")), text(w!("DisplayVersion")), text(w!("CurrentBuild")))
}
/// Text for "Copy diagnostics".
pub fn diagnostics() -> String {
    let c = Config::load();
    let (monitors, speakers) = if in_pc2() { config::hardware() } else { (devices::monitors(), audio::speakers()) };
    let yes = |b: bool| if b { "yes" } else { "no" };
    let mode = match c.mode { Mode::Clone => "Clone", Mode::Extend => "Extend", Mode::Dual => "Two people" };
    let mut t = format!("multiseatcom {} · {}\nWindows {}\nWindow: PC {}, service: {:?}\nProblem: {}\n\n[Settings]\nOn: {}, mode: {mode}, PC 2 devices: {}, volume: {}% / {}%, clipboard: {}, keep awake: {}, notifications: {}\n",
        update::VERSION, now(), windows(), in_pc2() as u8 + 1, service::state(), config::problem().unwrap_or("none".into()), yes(c.on), c.pc2.len(), c.volume[0], c.volume[1], yes(c.clipboard), yes(c.awake), yes(c.notify));
    for (i, s) in c.speakers.iter().enumerate() { t += &format!("PC {} speaker: {}, {}\n", i + 1, if s.id.is_empty() { "Default" } else { &s.name }, match s.side { Side::Both => "Both", Side::Left => "Left", Side::Right => "Right" }) }
    t += "\n[Monitors]\n";
    for m in &monitors { t += &format!("{} · {:?} · real: {}{}\n", m.name, m.rect, yes(m.real), if m.id == c.monitor { " · chosen for PC 2" } else { "" }) }
    t += "\n[Input devices]\n";
    // Those that already left Windows' lists, then those that are PC 2's but not plugged in.
    let mut all: Vec<_> = devices::list().into_iter().map(|d| (d.id, d.name, d.keyboard, d.mouse, d.usb, "")).collect();
    for (_, node) in usb::taken() {
        let (Some((id, name, _)), (k, m)) = (devices::physical(&node), devices::boot_kind(&node)) else { continue };
        let i = all.iter().position(|d| d.0 == id).unwrap_or_else(|| { all.push((id, name, false, false, true, "")); all.len() - 1 });
        (all[i].2, all[i].3, all[i].5) = (all[i].2 | k, all[i].3 | m, " · handed over");
    }
    for (id, name) in &c.pc2 { if !all.iter().any(|d| d.0 == *id) { all.push((id.clone(), name.clone(), false, false, true, " · unplugged")) } }
    for (id, name, k, m, usb, state) in &all {
        let kind = match (k, m) { (true, true) => "keyboard + mouse", (true, _) => "Keyboard", (_, true) => "Mouse", _ => "unknown kind" };
        t += &format!("{name} · {kind} · {} · PC {}{state}\n", if *usb { "USB" } else { "not USB" }, c.pc2.iter().any(|p| p.0 == *id) as u8 + 1);
    }
    t += "\n[Speakers]\n";
    for s in &speakers { t += &format!("{}\n", s.name) }
    for (what, dir) in [("service", config::program_dir()), ("program", config::dir())] {
        t += &format!("\n[Log of the {what}]\n");
        let log = tail(&dir.join("log.txt"), CAP / 2).unwrap_or_default();
        let lines: Vec<&str> = log.lines().collect();
        for l in &lines[lines.len().saturating_sub(50)..] { t += &format!("{l}\n") }
    }
    clean(&t, &[accounts(), vec![config::console_user()]].concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn folder(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("ms_{name}_{}", std::process::id())); let _ = fs::remove_dir_all(&d); d }
    #[test]
    fn profiles_and_damage() {
        let d = folder("profiles");
        assert!(names(&d) == [None, None, None] && fetch(&d, 0).is_none());
        let c = Config { on: true, mode: Mode::Dual, volume: [40, 70], pc2: vec![("{A}".into(), "K".into())], ..Default::default() };
        // A name must not turn into a setting.
        store(&d, 1, " on=0\nvolume1=5 ", &c).unwrap();
        assert_eq!((names(&d), fetch(&d, 1)), ([None, Some("on=0volume1=5".into()), None], Some(c.clone())));
        store(&d, 1, "Games", &Config::default()).unwrap();
        assert_eq!((names(&d)[1].as_deref(), fetch(&d, 1)), (Some("Games"), Some(Config::default())));
        fs::write(profile(&d, 0), b"").unwrap();
        fs::write(profile(&d, 2), [b"\xFF\x07name\r\njunk\nvolume2=300\nmode=dual\n".as_slice(), &[b'x'; 100_000]].concat()).unwrap();
        assert_eq!(names(&d), [Some("Profile 1".into()), Some("Games".into()), Some("\u{FFFD}name".into())]);
        assert_eq!((fetch(&d, 0), fetch(&d, 2)), (Some(Config::default()), Some(Config { mode: Mode::Dual, ..Default::default() })));
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn log_keeps_the_newer_half() {
        let d = folder("log");
        fs::create_dir_all(&d).unwrap();
        let f = d.join("log.txt");
        append(&f, "one\r\ntwo").unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "one  two\n");
        for i in 0..5000 { append(&f, &format!("{i} {}", "€".repeat(20))).unwrap() }
        let t = fs::read_to_string(&f).unwrap();
        assert!(t.len() as u64 <= CAP + 100 && t.len() as u64 > CAP / 2);
        // Whole lines, none missing, up to the last.
        let n: Vec<usize> = t.lines().map(|l| l.split_once(' ').unwrap().0.parse().unwrap()).collect();
        assert!(n[0] > 0 && n.windows(2).all(|w| w[1] == w[0] + 1) && *n.last().unwrap() == 4999);
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn nothing_personal() {
        let who = ["", "Kim", "Ann_b", "Ann__b", "홍길동", "Kim Lee"].map(String::from);
        let c = |t: &str| clean(t, &who);
        assert_eq!(c(r"C:\Users\Kim Lee\AppData\x.txt: no, c:\users\Kim Lee: no, C:/Users/a/b"), r"C:\Users\*\AppData\x.txt: no, c:\users\*: no, C:/Users/*/b");
        assert_eq!(c("USB\\VID_046D&PID_C52B&MI_00\\7&1A2B&0&0000: open device: 5\n\\\\?\\usb#vid_046d&pid_c52b#SERIAL1#{6f1b} VID_1 x"), "USB\\VID_046D&PID_C52B&MI_00\\*: open device: 5\n\\\\?\\usb#vid_046d&pid_c52b#*#{6f1b} VID_1 x");
        assert_eq!(c("account ann_b: none, PC\\Ann__b, 홍길동의 PC, Ann_b2, kim lee"), "account (account): none, PC\\(account), (account)의 PC, Ann_b2, (account)");
        assert_eq!(c("Bluetooth LE Device d30177f3addc · Mouse\nHigh Definition"), "Bluetooth LE Device * · Mouse\nHigh Definition");
        assert_eq!(c("Could not switch the monitors (5)"), "Could not switch the monitors (5)");
    }
    #[test]
    #[ignore = "reads this PC's devices and settings"]
    fn print_diagnostics() { println!("{}", diagnostics()) }
}
