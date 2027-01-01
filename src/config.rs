//! Settings shared by both users: one text file in ProgramData. Either desktop edits it, PC 1's resident window applies it.
use std::{fs::{self, File}, io::{self, Read, Write}, path::{Path, PathBuf}, time::{Duration, Instant, SystemTime}};
use super::{devices::Monitor, extras};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mode { #[default] Clone, Extend, Dual }

/// Which half of a stereo speaker somebody gets. Left/Right = everything they play, mixed to mono, on that side only.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Side { #[default] Both, Left, Right }
/// `id` = MMDevice endpoint id, empty = the Windows default speaker.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Speaker { pub id: String, pub name: String, pub side: Side }

/// `pc2` = (container id, name) of every device handed to PC 2. The name is kept because such a device leaves the keyboard/mouse lists.
/// `volume` = percent for PC 1, PC 2. `clipboard` = text and files can be copied between them. `awake` = no sleep while PC 2 is on. `notify` = tray messages.
/// `monitor` = `devices::Monitor::id` of PC 2's monitor, empty = the first real one that is not the main one. `speakers` = PC 1's, PC 2's.
#[derive(Clone, PartialEq, Debug)]
pub struct Config { pub on: bool, pub mode: Mode, pub pc2: Vec<(String, String)>, pub monitor: String, pub speakers: [Speaker; 2], pub volume: [u8; 2], pub clipboard: bool, pub awake: bool, pub notify: bool }
impl Default for Config {
    fn default() -> Self { Self { on: false, mode: Mode::Clone, pc2: vec![], monitor: String::new(), speakers: Default::default(), volume: [100; 2], clipboard: false, awake: true, notify: true } }
}

pub fn dir() -> PathBuf { PathBuf::from(std::env::var_os("ProgramData").unwrap_or("C:\\ProgramData".into())).join("multiseat-com") }
fn file() -> PathBuf { dir().join("config.txt") }
/// Puts a new file in the old one's place in one step: nobody reads half of it, and a full disk leaves the old one as it was.
/// Made in the same folder, it inherits the same rights, whoever saves. The reader must not keep the old one open for long.
pub(crate) fn replace(file: &Path, text: &str) -> io::Result<()> {
    let new = file.with_extension(format!("{}.tmp", std::process::id()));
    // Left over from a crash, or planted: it would bring its own rights along.
    let _ = fs::remove_file(&new);
    let r = File::create_new(&new).and_then(|mut f| { f.write_all(text.as_bytes())?; f.sync_all() }).and_then(|_| {
        let t = Instant::now();
        // Refused while the service reads the old one.
        loop { match fs::rename(&new, file) { Err(_) if t.elapsed() < Duration::from_secs(1) => std::thread::sleep(Duration::from_millis(20)), r => return r } }
    });
    if r.is_err() { let _ = fs::remove_file(&new); }
    r
}
/// Any account can write what is read here, so damaged text and any size are fine.
pub(crate) fn read(file: &Path) -> Option<String> { let mut b = vec![]; File::open(file).ok()?.take(65536).read_to_end(&mut b).ok()?; Some(String::from_utf8_lossy(&b).into()) }
pub fn stamp() -> Option<SystemTime> { file().metadata().and_then(|m| m.modified()).ok() }

fn active_file() -> PathBuf { dir().join("active.txt") }
/// Says which device is being used (never what was typed), so either desktop can light its card.
pub fn mark_active(device: &str) {
    static LAST: std::sync::Mutex<Option<(std::time::Instant, String)>> = std::sync::Mutex::new(None);
    let mut l = LAST.lock().unwrap();
    if l.as_ref().is_some_and(|(at, d)| d == device && at.elapsed().as_millis() < 250) { return }
    let _ = std::fs::write(active_file(), device);
    *l = Some((std::time::Instant::now(), device.into()));
}
/// The device marked within the last half second.
pub fn active() -> Option<String> {
    let at = active_file().metadata().and_then(|m| m.modified()).ok()?;
    if at.elapsed().is_ok_and(|e| e.as_millis() > 500) { return None }
    std::fs::read_to_string(active_file()).ok()
}

/// Folder of the installed exe. Only administrators can write here, so the service (SYSTEM) must never write to `dir()`, which both users can redirect.
pub fn program_dir() -> PathBuf { PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or("C:\\Program Files".into())).join("multiseat-com") }
fn status_file(part: &str) -> PathBuf { if part != "seat" { program_dir() } else { dir() }.join(format!("status-{part}.txt")) }
/// Current problem of a background part ("service", "seat" or "update") for the control windows; empty = fine. A new one also goes to the log.
pub fn report(part: &str, text: &str) {
    // Logged only if it could be stored, or the same one would be new again every second.
    if fs::read_to_string(status_file(part)).unwrap_or_default() != text && fs::write(status_file(part), text).is_ok() && !text.is_empty() { extras::log(&format!("{part}: {text}")) }
}
pub fn problem() -> Option<String> { ["service", "seat", "update"].iter().filter_map(|p| std::fs::read_to_string(status_file(p)).ok()).find(|s| !s.is_empty()) }

fn percent(v: &str) -> u8 { v.parse().map_or(100, |n: u8| n.min(100)) }
fn side(v: &str) -> Side { match v { "left" => Side::Left, "right" => Side::Right, _ => Side::Both } }
fn speaker_line(key: &str, s: &Speaker) -> String {
    let side = match s.side { Side::Both => "both", Side::Left => "left", Side::Right => "right" };
    format!("{key}={side}|{}|{}\n", s.id, s.name.replace(['\n', '\r'], " "))
}
fn speaker(v: &str) -> Option<Speaker> { let mut p = v.splitn(3, '|'); Some(Speaker { side: side(p.next()?), id: p.next()?.into(), name: p.next()?.into() }) }

fn console_file() -> PathBuf { dir().join("console.txt") }
/// Who is signed in at the PC itself, for PC 2's control window. Written by the seat process.
pub fn set_console_user(name: &str) { if console_user() != name { let _ = std::fs::write(console_file(), name); } }
pub fn console_user() -> String { std::fs::read_to_string(console_file()).unwrap_or_default() }
fn hardware_file() -> PathBuf { dir().join("hardware.txt") }
/// PC 1's monitors and speakers, which PC 2 cannot enumerate itself. Written by the seat process, read by PC 2's control window.
pub fn save_hardware(mons: &[Monitor], speakers: &[Speaker]) {
    let t = mons.iter().map(|m| format!("monitor={},{},{},{}|{}|{}|{}\n", m.rect.0, m.rect.1, m.rect.2, m.rect.3, m.real as u8, m.id, m.name.replace(['\n', '\r'], " ")))
        .chain(speakers.iter().map(|s| speaker_line("speaker", s))).collect::<String>();
    if std::fs::read_to_string(hardware_file()).unwrap_or_default() != t { let _ = std::fs::write(hardware_file(), t); }
}
pub fn hardware() -> (Vec<Monitor>, Vec<Speaker>) { parse_hardware(&std::fs::read_to_string(hardware_file()).unwrap_or_default()) }
fn parse_hardware(t: &str) -> (Vec<Monitor>, Vec<Speaker>) {
    let monitor = |v: &str| {
        let mut p = v.splitn(4, '|');
        let r: Vec<i32> = p.next()?.split(',').filter_map(|n| n.parse().ok()).collect();
        let real = p.next()? == "1";
        Some(Monitor { rect: (*r.first()?, *r.get(1)?, *r.get(2)?, *r.get(3)?), real, id: p.next()?.into(), name: p.next()?.into() })
    };
    let get = |k: &'static str| t.lines().filter_map(move |l| l.split_once('=').filter(|x| x.0 == k).map(|x| x.1));
    (get("monitor").filter_map(monitor).collect(), get("speaker").filter_map(speaker).collect())
}

fn test_file() -> PathBuf { dir().join("test.txt") }
/// Asks the seat process to play the test sound of person 0 or 1 on this speaker and side: only it reaches the speaker past the split.
pub fn ask_test(person: usize, s: &Speaker) -> Result<(), String> { std::fs::write(test_file(), speaker_line(if person == 0 { "1" } else { "2" }, s)).map_err(|e| format!("Sound test: {e}")) }
pub fn take_test() -> Option<(usize, Speaker)> {
    let t = std::fs::read_to_string(test_file()).ok().filter(|t| t.ends_with('\n'))?;
    let _ = std::fs::remove_file(test_file());
    parse_test(&t)
}
fn parse_test(t: &str) -> Option<(usize, Speaker)> { let (who, s) = t.lines().next()?.split_once('=')?; Some((match who { "1" => 0, "2" => 1, _ => return None }, speaker(s)?)) }

impl Config {
    /// Unknown or damaged lines are ignored: the other user's account can write this file too.
    pub(crate) fn parse(text: &str) -> Self {
        let mut c = Self::default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            match (k, v) {
                ("on", v) => c.on = v == "1",
                ("mode", "clone") => c.mode = Mode::Clone,
                ("mode", "extend") => c.mode = Mode::Extend,
                ("mode", "dual") => c.mode = Mode::Dual,
                ("monitor", v) => c.monitor = v.into(),
                ("speaker1", v) => c.speakers[0] = speaker(v).unwrap_or_default(),
                ("speaker2", v) => c.speakers[1] = speaker(v).unwrap_or_default(),
                ("volume1", v) => c.volume[0] = percent(v),
                ("volume2", v) => c.volume[1] = percent(v),
                ("clipboard", v) => c.clipboard = v == "1",
                ("awake", v) => c.awake = v == "1",
                ("notify", v) => c.notify = v == "1",
                ("pc2", v) => if let Some((id, name)) = v.split_once('|') { c.pc2.push((id.into(), name.into())) },
                _ => {}
            }
        }
        c
    }
    pub(crate) fn text(&self) -> String {
        let mode = match self.mode { Mode::Clone => "clone", Mode::Extend => "extend", Mode::Dual => "dual" };
        self.pc2.iter().fold(format!("on={}\nmode={mode}\nmonitor={}\n{}{}volume1={}\nvolume2={}\nclipboard={}\nawake={}\nnotify={}\n", self.on as u8, self.monitor, speaker_line("speaker1", &self.speakers[0]), speaker_line("speaker2", &self.speakers[1]), self.volume[0], self.volume[1], self.clipboard as u8, self.awake as u8, self.notify as u8), |s, (id, n)| s + &format!("pc2={id}|{}\n", n.replace(['\n', '\r'], " ")))
    }
    pub fn load() -> Self { read(&file()).map(|t| Self::parse(&t)).unwrap_or_default() }
    pub fn save(&self) -> Result<(), String> { self.save_in(&dir()) }
    fn save_in(&self, dir: &Path) -> Result<(), String> {
        let (file, text) = (dir.join("config.txt"), self.text());
        let old = read(&file);
        fs::create_dir_all(dir).and_then(|_| replace(&file, &text)).map_err(|e| format!("Could not save the settings: {e}"))?;
        // For `extras::previous`. The settings themselves are saved, so this may fail.
        if let Some(old) = old.filter(|o| Self::parse(o).text() != text) { let _ = replace(&dir.join("config.prev.txt"), &old); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let c = Config { on: true, mode: Mode::Dual, pc2: vec![("{A}".into(), "K=1 | x".into())], monitor: r"\\?\DISPLAY#IPS2400#5&1".into(), speakers: [Speaker { id: "{0.0.0}.{A}".into(), name: "a | b".into(), side: Side::Left }, Speaker::default()], volume: [35, 0], clipboard: true, awake: false, notify: false };
        assert_eq!(Config::parse(&c.text()), c);
        assert_eq!(Config::parse("junk\nmode=evil\npc2=no-separator\n"), Config::default());
        assert_eq!(parse_test(&speaker_line("2", &c.speakers[0])), Some((1, c.speakers[0].clone())));
        assert!(parse_test("3=left||\n").is_none() && parse_test("").is_none());
        let m = Monitor { id: r"\\?\DISPLAY#X".into(), name: "A | B".into(), rect: (-1920, 0, 1920, 1080), real: true };
        let t = format!("monitor=-1920,0,1920,1080|1|{}|{}\n{}junk\nmonitor=1|2\n", m.id, m.name, speaker_line("speaker", &c.speakers[0]));
        assert_eq!(parse_hardware(&t), (vec![m], vec![c.speakers[0].clone()]));
    }
    fn folder(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("ms_{name}_{}", std::process::id())); let _ = fs::remove_dir_all(&d); d }
    #[test]
    fn save_and_previous() {
        let d = folder("save");
        let (file, prev) = (d.join("config.txt"), d.join("config.prev.txt"));
        let c = |n| Config { volume: [n, 100], ..Default::default() };
        c(1).save_in(&d).unwrap();
        c(1).save_in(&d).unwrap();
        assert!(!prev.exists());
        c(2).save_in(&d).unwrap();
        c(2).save_in(&d).unwrap();
        assert_eq!((fs::read_to_string(&file).unwrap(), fs::read_to_string(&prev).unwrap()), (c(2).text(), c(1).text()));
        // The service holds the file while it reads: the save waits, and gives up without a trace.
        use std::os::windows::fs::OpenOptionsExt;
        let hold = || File::options().read(true).share_mode(1).open(&file).unwrap();
        let h = hold();
        let t = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(200)); drop(h) });
        c(3).save_in(&d).unwrap();
        t.join().unwrap();
        let h = hold();
        assert!(c(4).save_in(&d).is_err());
        drop(h);
        assert_eq!((fs::read_to_string(&file).unwrap(), fs::read_to_string(&prev).unwrap()), (c(3).text(), c(2).text()));
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2);
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn readers_never_see_half() {
        let d = folder("half");
        let c = |n| Config { volume: [n, n], pc2: vec![("{A}".into(), "x".repeat(20_000)); 3], ..Default::default() };
        c(0).save_in(&d).unwrap();
        let (file, stop) = (d.join("config.txt"), std::sync::atomic::AtomicBool::new(false));
        std::thread::scope(|s| {
            let r = s.spawn(|| { let mut n = 0; while !stop.load(std::sync::atomic::Ordering::Relaxed) { let v = Config::parse(&fs::read_to_string(&file).expect("always there")); assert_eq!(v, c(v.volume[1])); assert!(file.metadata().is_ok()); n += 1 } n });
            for i in 1..=60 { c(i).save_in(&d).unwrap() }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(r.join().unwrap() > 10);
        });
        fs::remove_dir_all(&d).unwrap();
    }
    /// Another account must be able to write the file that replaced the old one, exactly as one written in place.
    #[test]
    fn a_replaced_file_inherits_the_rights() {
        let d = folder("rights");
        fs::create_dir_all(&d).unwrap();
        let icacls = |a: &[&str]| { let o = std::process::Command::new("icacls").args(a).output().unwrap(); assert!(o.status.success()); o.stdout };
        icacls(&[d.to_str().unwrap(), "/grant", "*S-1-5-32-545:(OI)(CI)M"]);
        let rights = |f: &str| { let p = d.join(f); let t = icacls(&[p.to_str().unwrap()]); String::from_utf8_lossy(&t[p.to_str().unwrap().len()..]).split_whitespace().map(String::from).collect::<Vec<_>>() };
        fs::write(d.join("inplace.txt"), "").unwrap();
        for _ in 0..2 { Config::default().save_in(&d).unwrap() }
        Config { on: true, ..Default::default() }.save_in(&d).unwrap();
        assert!(rights("config.txt").iter().any(|r| r.ends_with(":(I)(M)")), "{:?}", rights("config.txt"));
        assert_eq!((rights("config.txt"), rights("config.prev.txt")), (rights("inplace.txt"), rights("inplace.txt")));
        fs::remove_dir_all(&d).unwrap();
    }
}
