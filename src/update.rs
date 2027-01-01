//! Installs a newer version by itself: `package.cmd` puts it into the `update` folder, the service takes it from there.
//! That folder lies in Program Files and only the installing account and administrators can write to it. Whoever can, decides what runs as SYSTEM.
use std::{cell::Cell, fs::{self, File}, io::Read, os::windows::{fs::{MetadataExt, OpenOptionsExt}, process::CommandExt}, path::{Path, PathBuf}, process::Command, time::{Duration, Instant, SystemTime}};
use windows_sys::Win32::Storage::FileSystem::*;
use super::{config, extras, service::{self, Action, State}, setup};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Lets `version_of` read an exe's version without running it.
#[used]
static MARK: &str = concat!("multiseat-com", "-version=", env!("CARGO_PKG_VERSION"), ";");
pub fn folder() -> PathBuf { config::program_dir().join("update") }

/// What the service took from there, checked, for the updater.
pub fn new_exe() -> PathBuf { config::program_dir().join("multiseat-com.new.exe") }

/// None without a mark, and when there are several that disagree.
pub fn version_of(exe: &[u8]) -> Option<String> {
    // Put together here, so that this search text is not itself found.
    let key = ["multiseat-com", "-version="].concat();
    let mut all = exe.windows(key.len()).enumerate().filter(|(_, w)| *w == key.as_bytes()).filter_map(|(i, _)| {
        let v = exe[i + key.len()..].split(|&c| c == b';').next().filter(|v| v.len() < 20 && i + key.len() + v.len() < exe.len())?;
        parts(std::str::from_utf8(v).ok()?)
    });
    let v = all.next()?;
    all.all(|o| o == v).then(|| v.map(|n| n.to_string()).join("."))
}
fn parts(v: &str) -> Option<[u32; 3]> { let p: Vec<u32> = v.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?; p.try_into().ok() }
fn newer(new: &str, old: &str) -> bool { parts(new).zip(parts(old)).is_some_and(|(n, o)| n > o) }

/// A file that stood still since the last look, and is complete because nobody may write while it is open here.
fn fetch(path: &Path, seen: &mut Option<SystemTime>) -> Option<Vec<u8>> {
    let mut f = File::options().read(true).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path).ok()?;
    let m = f.metadata().ok()?;
    if !m.is_file() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || m.len() > 64 << 20 { return None }
    let at = m.modified().ok();
    if *seen != at { *seen = at; return None }
    let mut b = vec![];
    f.read_to_end(&mut b).ok()?;
    Some(b)
}
/// Old exes that were still running when they were replaced. One that still is stays until the next start of the service.
fn sweep(dir: &Path) {
    for f in fs::read_dir(dir).into_iter().flatten().flatten() { if f.file_name().to_str().is_some_and(|n| n.starts_with("multiseat-com.") && n.ends_with("old")) { let _ = fs::remove_file(f.path()); } }
}
/// The service's part, once a second. The updater it starts stops this service in a moment.
#[derive(Default)]
pub struct Watch { since: Option<Instant>, swept: bool, seen: Option<SystemTime>, done: Option<SystemTime> }
impl Watch {
    pub fn look(&mut self) -> Result<(), String> {
        // The updater has used it up before it starts the service again.
        if self.since.is_none() && fs::remove_file(new_exe()).is_ok() { self.since = Some(Instant::now()); return Err("The update was interrupted, so the previous version stays. Please publish the new version again.".into()) }
        // An updater may still have this version on trial, and may need the old one back.
        let up = self.since.get_or_insert_with(Instant::now).elapsed();
        if up < Duration::from_secs(15) { return Ok(()) }
        if !self.swept { self.swept = true; sweep(&config::program_dir()) }
        let from = folder().join("multiseat-com.exe");
        let now = from.symlink_metadata().and_then(|m| m.modified()).ok();
        if now.is_none() || now == self.done || folder().symlink_metadata().is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0) { return Ok(()) }
        let Some(exe) = fetch(&from, &mut self.seen) else { return Ok(()) };
        self.done = now;
        let Some(v) = version_of(&exe).filter(|v| newer(v, VERSION)) else {
            extras::log(&format!("The file in the update folder is not newer than the installed version {VERSION}, so it is left alone ({}).", version_of(&exe).unwrap_or("unknown version".into())));
            return Ok(())
        };
        // Gone first: one that turns out not to work must not be tried again and again. Published once more, it is.
        self.done = None;
        fs::remove_file(&from).map_err(|e| format!("Update failed: {e}"))?;
        // From here on only this copy counts, in a folder where nobody but administrators can touch it.
        setup::write_through(&new_exe(), &exe).and_then(|_| {
            extras::log(&format!("Updating to version {v}."));
            // This version does it, not the new one: that may be broken. It outlives the service, Windows ends no children with it.
            Command::new(setup::target()).arg("update").creation_flags(0x0800_0000).spawn().map(|_| ()).map_err(|e| e.to_string())
        }).map_err(|e| { let _ = fs::remove_file(new_exe()); format!("Update failed: {e}") })
    }
}

/// `multiseat-com update`, started as SYSTEM: puts the new exe in the installed one's place, and the old one back if the service does not stay up.
/// Cut off halfway there is still a whole exe, old or new, and Windows starts the service with it at the next start.
/// shortcut: a new version that is broken stays if the power fails within its 6 seconds of trial, let the service count its starts if that ever happens.
pub fn run() -> Result<(), String> {
    let (exe, new) = (setup::target(), new_exe());
    if std::env::current_exe().map_err(|e| e.to_string())? != exe || !new.exists() { return Err("Only the multiseat-com service runs this command.".into()) }
    let version = fs::read(&new).ok().and_then(|b| version_of(&b)).unwrap_or_default();
    let mut old = None;
    let r = (|| {
        service::control(Action::Stop)?;
        old = Some(setup::swap(&new, &exe)?);
        service::control(Action::Start)?;
        let t = Instant::now();
        // Windows restarts a crashed one only after 5 seconds, so none is missed.
        while t.elapsed() < Duration::from_secs(6) { if service::state() != State::Running { return Err("the new version's service ended".to_string()) } std::thread::sleep(Duration::from_millis(200)) }
        Ok(())
    })();
    let Err(e) = r else { config::report("update", ""); extras::log(&format!("Updated to version {version}")); return Ok(()) };
    let back = old.map_or(Ok(()), |o| setup::swap(&o, &exe).map(|_| ()));
    let _ = fs::remove_file(&new);
    // One that does not stop when asked.
    if service::control(Action::Stop).is_err() { let _ = setup::tool("taskkill", &["/f", "/fi", "SERVICES eq multiseat-com"]); }
    let back = back.and(service::control(Action::Start));
    config::report("update", &match back { Ok(()) => format!("The update to version {version} failed, so the previous version stays: {e}"), Err(b) => format!("The update to version {version} failed and the previous version did not start either: {e}; {b}") });
    Err(e)
}

/// The control window's part: true once another version was installed over the one this window runs.
pub struct Installed(Option<SystemTime>, Cell<Option<Instant>>);
impl Installed {
    fn stamp() -> Option<SystemTime> { setup::target().metadata().and_then(|m| m.modified()).ok() }
    /// Only the installed copy follows; one started from elsewhere stays what it is.
    pub fn new() -> Self { Self(if std::env::current_exe().is_ok_and(|e| e.parent() == Some(&config::program_dir())) { Self::stamp() } else { None }, Cell::new(None)) }
    /// Only after the updater's trial of 6 seconds: a version that is taken back must not take the windows with it.
    pub fn replaced(&self) -> bool {
        let there = self.0.is_some() && Self::stamp().is_some_and(|s| Some(s) != self.0) && service::state() == State::Running;
        self.1.set(there.then(|| self.1.get().unwrap_or_else(Instant::now)));
        self.1.get().is_some_and(|t| t.elapsed() > Duration::from_secs(9))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(newer("0.2.1", "0.2.0") && newer("0.10.0", "0.9.9") && newer("1.0.0", "0.99.99"));
        assert!(!newer("0.2.0", "0.2.0") && !newer("0.1.9", "0.2.0") && !newer("x", "0.2.0") && !newer("0.2", "0.1.0") && !newer("1.0.0-rc1", "0.1.0"));
        let exe = fs::read(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(version_of(&exe).as_deref(), Some(VERSION));
        assert!(MARK.contains(VERSION));
        assert_eq!(version_of(b"MZ nothing here"), None);
        // Written with # so that this exe does not carry them as marks of its own.
        let of = |t: &str| version_of(t.replace('#', "multiseat-com-").replace('@', "version=").as_bytes());
        assert_eq!(of("#@junk; #@3.4.5; #@ 1").as_deref(), Some("3.4.5"));
        assert_eq!(of("#@3.4.5;#@3.4.5;").as_deref(), Some("3.4.5"));
        assert_eq!((of("#@3.4.5;#@9.0.0;"), of("#@9.0.0;#@3.4.5;"), of("#@3.4.5"), of("#@3.4;")), (None, None, None, None));
    }
    #[test]
    fn only_a_finished_file() {
        let p = std::env::temp_dir().join(format!("ms_update_{}.bin", std::process::id()));
        let mut seen = None;
        assert_eq!(fetch(&p, &mut seen), None);
        fs::write(&p, b"abc").unwrap();
        assert_eq!((fetch(&p, &mut seen), fetch(&p, &mut seen)), (None, Some(b"abc".to_vec())));
        // Still being written: open for writing, or changed since the last look.
        let w = File::options().write(true).open(&p).unwrap();
        assert_eq!(fetch(&p, &mut seen), None);
        drop(w);
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&p, b"abcd").unwrap();
        assert_eq!((fetch(&p, &mut seen), fetch(&p, &mut seen)), (None, Some(b"abcd".to_vec())));
        fs::remove_file(&p).unwrap();
        assert!(run().is_err()); // not from anywhere else
    }
    #[test]
    fn sweeps_only_old_ones() {
        let d = std::env::temp_dir().join(format!("ms_sweep_{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        for f in ["multiseat-com.exe", "multiseat-com.old", "multiseat-com.0.old", "multiseat-com.new.exe", "log.old", "status-update.txt"] { fs::write(d.join(f), "").unwrap() }
        sweep(&d);
        let mut left: Vec<_> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["log.old", "multiseat-com.exe", "multiseat-com.new.exe", "status-update.txt"]);
        fs::remove_dir_all(&d).unwrap();
    }
}
