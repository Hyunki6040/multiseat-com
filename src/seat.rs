//! Runs on the desktop of whoever is signed in at the PC (PC 1) while the service runs: monitor layout, PC 2's screen process, sound.
use std::{io::{BufRead, BufReader}, mem::zeroed, os::windows::process::CommandExt, process::{Child, Command, Stdio}, ptr::{null, null_mut}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::SeqCst}}, thread::{self, JoinHandle}, time::{Duration, Instant}};
use windows_sys::{w, Win32::{Foundation::*, System::{LibraryLoader::GetModuleHandleW, Threading::{CreateMutexW, WaitForSingleObject}}, UI::WindowsAndMessaging::*}};
use super::{audio::{self, Audio}, config::{self, Config, Mode}, devices::{self, Monitor, Rect}, fence::Fence, seat2, service::{Backoff, Line, Watch}};

/// What a running host was started for; it follows its monitor by itself when only the place changes.
#[derive(Clone, PartialEq, Debug)]
struct Screen { monitor: String, size: (i32, i32), clipboard: bool }
struct Running { child: Child, screen: Screen, since: Instant, reader: JoinHandle<()>, error: Arc<Mutex<String>> }
/// PC 2's screen: the `multiseat-com host` child process. It must be a direct child: `Audio` tells PC 2's sound by that.
#[derive(Default)]
struct Host { run: Option<Running>, wait: Backoff, why: String }
impl Host {
    /// Looked at twice a second: one host for `screen`, none when that is None.
    fn keep(&mut self, screen: Option<Screen>) {
        if let Some(r) = &mut self.run {
            if let Ok(Some(status)) = r.child.try_wait() {
                let r = self.run.take().unwrap();
                let _ = r.reader.join(); // its last words are complete now
                self.why = ended(&r.error.lock().unwrap(), status.success(), &status.to_string());
                self.wait.ended(r.since.elapsed(), Instant::now());
            } else {
                // An older reason stays readable until the new screen has lasted a little.
                let now = r.error.lock().unwrap().clone();
                if !now.is_empty() || r.since.elapsed().as_secs() > 10 { self.why = now }
            }
        }
        if self.run.as_ref().is_some_and(|r| Some(&r.screen) != screen.as_ref()) { self.stop() }
        let Some(screen) = screen else { self.why.clear(); return };
        if self.run.is_none() && self.wait.ready(Instant::now()) && let Err(e) = self.start(screen) {
            self.why = format!("Could not start PC 2: {e}");
            self.wait.ended(Duration::ZERO, Instant::now());
        }
    }
    fn start(&mut self, screen: Screen) -> std::io::Result<()> {
        let mut child = Command::new(std::env::current_exe()?).arg("host").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).creation_flags(0x0800_0000).spawn()?;
        let (err, error) = (child.stderr.take().unwrap(), Arc::new(Mutex::new(String::new())));
        let to = error.clone();
        let reader = thread::spawn(move || for l in BufReader::new(err).lines().map_while(Result::ok) { if let Some(e) = l.strip_prefix("error: ") { *to.lock().unwrap() = e.into() } });
        self.run = Some(Running { child, screen, since: Instant::now(), reader, error });
        Ok(())
    }
    /// Closing its input asks it to leave the session properly.
    fn stop(&mut self) {
        let Some(mut r) = self.run.take() else { return };
        drop(r.child.stdin.take());
        let until = Instant::now() + Duration::from_secs(3);
        while matches!(r.child.try_wait(), Ok(None)) && Instant::now() < until { thread::sleep(Duration::from_millis(20)) }
        let _ = r.child.kill();
        let _ = r.child.wait();
    }
}
fn ended(error: &str, ok: bool, status: &str) -> String {
    match (error, ok) {
        ("", true) => "PC 2's screen lost its connection, trying to reconnect.".into(),
        ("", false) => format!("PC 2's screen crashed and is being restarted ({status})."),
        (e, _) => e.into(),
    }
}
/// The monitor for PC 2 as things are now. The chosen one or none: while it still is the main one, another would be PC 1's.
fn target(mons: &[Monitor], want: &str) -> Option<Monitor> {
    devices::pick(mons.to_vec(), want).filter(|m| m.id == want || !mons.iter().any(|m| m.id == want))
}
fn connected(mons: &[Monitor], id: &str) -> bool { mons.iter().any(|m| m.id == id) }
/// Whether PC 2's screen is no longer what the settings say, although its monitor is fine.
fn outdated(run: &Screen, c: &Config, mons: &[Monitor]) -> bool { run.clipboard != c.clipboard || run.monitor != c.monitor && connected(mons, &c.monitor) }
/// The two differ, but in nothing that PC 2's screen could have failed for. Saved again without a change counts as "try again".
fn minor(old: &Config, new: &Config) -> bool { old != new && *old == Config { volume: old.volume, awake: old.awake, notify: old.notify, ..new.clone() } }
/// Monitors vanish for a moment when they sleep, wake or change their input.
const PATIENCE: Duration = Duration::from_secs(10);
/// PC 2's monitor is gone, perhaps only for that moment: no new layout yet.
fn away(run: &Screen, mons: &[Monitor], gone: Option<Instant>, now: Instant) -> bool {
    !mons.iter().any(|m| m.real) || !connected(mons, &run.monitor) && gone.is_none_or(|g| now - g < PATIENCE)
}
/// The screen to keep: the wanted one, but a running one whose monitor is lost gets some patience, and any time while all monitors sleep.
fn decide(run: Option<&Screen>, want: Option<Screen>, mons: &[Monitor], gone: &mut Option<Instant>, now: Instant) -> Option<Screen> {
    let Some(run) = run else { *gone = None; return want };
    if !mons.iter().any(|m| m.real) { *gone = None; return Some(run.clone()) }
    if want.is_some() && connected(mons, &run.monitor) { *gone = None; return want }
    if now - *gone.get_or_insert(now) < PATIENCE { Some(run.clone()) } else { want }
}
/// (box around PC 1's monitors, PC 2's monitor), if both have one.
fn fenced(mons: &[Monitor], pc2: &str) -> Option<(Rect, Rect)> {
    let other = mons.iter().find(|m| m.id == pc2)?.rect;
    let mut own = mons.iter().filter(|m| m.real && m.rect != other).map(|m| m.rect).peekable();
    own.peek()?;
    ((other.0, other.1) != (0, 0)).then(|| (devices::bounds(own), other))
}

// windows-sys has it behind a feature this project does not use.
#[link(name = "kernel32")]
unsafe extern "system" { fn SetThreadExecutionState(flags: u32) -> u32; }
/// Neither the PC nor its monitors go to sleep by themselves while `on`. Belongs to the calling thread and ends with it.
fn keep_awake(on: bool) -> bool { unsafe { SetThreadExecutionState(0x8000_0000 | if on { 1 | 2 } else { 0 }) != 0 } } // CONTINUOUS, SYSTEM, DISPLAY

/// What two-person mode still lacks.
fn missing(child_sessions: bool, account: bool) -> Option<&'static str> {
    if !child_sessions { Some("Two people mode needs 'Install service' first.") } else if !account { Some("Two people mode needs a 'PC 2 account' first.") } else { None }
}

/// PC 1 signs out: undone inside the message, because Windows ends the process right after it.
static LEAVING: AtomicBool = AtomicBool::new(false);
static UNDONE: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_ENDSESSION && w != 0 {
        LEAVING.store(true, SeqCst);
        for _ in 0..90 { if UNDONE.load(SeqCst) { break } thread::sleep(Duration::from_millis(50)) }
        return 0;
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}
fn watch_sign_out() {
    thread::spawn(|| unsafe {
        let (inst, class) = (GetModuleHandleW(null()), w!("multiseat-comSeat"));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst, lpszClassName: class, ..zeroed() });
        // Never shown, but a real window: message-only ones are not told.
        CreateWindowExW(0, class, null(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), inst, null());
        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
    });
}

/// `multiseat-com restore`: the undo of a seat that could not do it itself.
pub fn restore() -> Result<(), String> { Audio::default().apply(None, [100; 2], None) }

/// `multiseat-com seat`: applies the shared settings until the service stops, then undoes what must not outlive it.
pub fn run() -> Result<(), String> {
    let mut line = Line::open()?;
    if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 { return Ok(()) }
    // One at a time: after a crash of the service the previous one may still be undoing its work.
    if unsafe { WaitForSingleObject(CreateMutexW(null(), 0, w!(r"Local\multiseat-comSeat")), 20_000) } == WAIT_TIMEOUT { return Err("Another seat process has not ended.".into()) }
    watch_sign_out();
    if let Ok(me) = std::env::var("USERNAME") { config::set_console_user(&me) }
    let (mut watch, mut cfg, mut host, mut audio, mut fence) = (Watch::new(), None::<Config>, Host::default(), Audio::default(), Fence::default());
    // The monitors as they were when the layout last matched, and the pause after a failure.
    let (mut placed, mut layout, mut layout_error) = (None, Backoff::default(), String::new());
    // The real monitors then, when Windows was last made to move them, and since when PC 2's is missing.
    let (mut known, mut moved, mut gone, mut awake) = (vec![], Instant::now(), None::<Instant>, false);
    let (mut child, mut hardware) = (0, None::<(Instant, Vec<devices::Monitor>)>);
    // Whatever a crash left behind first: it may have left PC 1 on the silent speaker.
    let _ = audio.apply(None, [100; 2], None);
    let _ = config::take_test();
    let test_error: Arc<Mutex<Option<(Instant, String)>>> = Default::default();
    while line.alive() && !LEAVING.load(SeqCst) {
        if watch.settled(config::stamp()) {
            let new = Config::load();
            // Somebody changed something, perhaps the cause: try again at once. Not for a volume: every try signs in, see `Backoff`.
            if !cfg.as_ref().is_some_and(|old| minor(old, &new)) { (placed, layout, host.wait) = (None, Backoff::default(), Backoff::default()) }
            cfg = Some(new);
        }
        let id = seat2::child_session().unwrap_or(0);
        if id != child { child = id; line.say(id) }
        let mut mons = devices::monitors();
        let mut real: Vec<String> = mons.iter().filter(|m| m.real).map(|m| m.id.clone()).collect();
        real.sort();
        // Another monitor is there, perhaps the missing one.
        if real != known { known = real; layout = Backoff::default() }
        // On a thread of its own: it takes a second.
        if let Some((who, s)) = config::take_test() { let e = test_error.clone(); thread::spawn(move || *e.lock().unwrap() = audio::test_on(who, &s).err().map(|m| (Instant::now(), format!("Sound test failed: {m}")))); }
        if let Some(c) = &cfg {
            let dual = c.on && c.mode == Mode::Dual;
            let lacks = if dual && host.run.is_none() { missing(seat2::child_sessions_enabled(), seat2::stored_user().is_some()) } else { None };
            // Before the layout: a screen no longer wanted must not hold on to the devices.
            if !dual || lacks.is_some() { host.keep(None) }
            // Also when it only moves to another monitor: that one is about to become part of PC 1's desktop.
            else if host.run.as_ref().is_some_and(|r| outdated(&r.screen, c, &mons)) { host.stop() }
            let new = placed.as_ref() != Some(&mons) && layout.ready(Instant::now());
            if new && !host.run.as_ref().is_some_and(|r| away(&r.screen, &mons, gone, Instant::now())) {
                match if !c.on || lacks.is_some() { devices::rejoin() } else { devices::arrange(c.mode, &c.monitor) } {
                    Ok(()) => {
                        let was = std::mem::replace(&mut mons, devices::monitors());
                        // Slower every time when something else keeps changing it back, or the screens would never stop flickering.
                        if was != mons { layout.ended(moved.elapsed(), Instant::now()); moved = Instant::now() }
                        placed = Some(mons.clone());
                        layout_error.clear()
                    }
                    // None: the same monitors coming back must clear the error.
                    Err(e) => { (layout_error, placed) = (e, None); layout.ended(Duration::ZERO, Instant::now()) }
                }
            }
            let want = if dual && lacks.is_none() { target(&mons, &c.monitor).map(|m| Screen { monitor: m.id, size: (m.rect.2, m.rect.3), clipboard: c.clipboard }) } else { None };
            let screen = decide(host.run.as_ref().map(|r| &r.screen), want, &mons, &mut gone, Instant::now());
            // Monitors move in steps after a change: wait for the last one, so the screen starts once.
            if !mons.is_empty() && hardware.as_ref().is_some_and(|h| h.1 == mons) { host.keep(screen.clone()) }
            // Not before the screen is there: whoever is alone may need that monitor.
            fence.keep(host.run.as_ref().and_then(|r| fenced(&mons, &r.screen.monitor)), host.run.as_ref().map_or(0, |r| r.child.id()));
            let busy = c.awake && host.run.is_some();
            if busy != awake && keep_awake(busy) { awake = busy }
            // One person alone hears everything normally.
            let sound = audio.apply(dual.then_some(&c.speakers), c.volume, host.run.as_ref().map(|r| r.child.id())).err().unwrap_or_default();
            let no_screen = if dual && lacks.is_none() && screen.is_none() { "The second monitor is not extended." } else { "" };
            let test = test_error.lock().unwrap().as_ref().filter(|e| e.0.elapsed().as_secs() < 8).map_or(String::new(), |e| e.1.clone());
            config::report("seat", [&test, lacks.unwrap_or(""), &layout_error, no_screen, &host.why, &sound].into_iter().find(|s| !s.is_empty()).unwrap_or(""));
        }
        if hardware.as_ref().is_none_or(|(at, m)| at.elapsed().as_secs() >= 3 || *m != mons) {
            config::save_hardware(&mons, &audio::speakers());
            hardware = Some((Instant::now(), mons));
        }
        thread::sleep(Duration::from_millis(500));
    }
    // Sound first: it is what must not be missed when Windows gives little time.
    let r = audio.apply(None, [100; 2], None);
    UNDONE.store(true, SeqCst);
    host.stop();
    fence.keep(None, 0);
    if !LEAVING.load(SeqCst) { let _ = devices::rejoin(); }
    config::report("seat", r.as_ref().err().map_or("", |e| e));
    // Signing out ends this process; the service must not start the next one into it.
    if LEAVING.load(SeqCst) { thread::sleep(Duration::from_secs(10)) }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn messages() {
        assert_eq!(ended("PC 2 could not connect (reason code 3)", false, "exit code: 1"), "PC 2 could not connect (reason code 3)");
        assert!(ended("", false, "exit code: 0xc0000005").contains("0xc0000005") && ended("", true, "exit code: 0").contains("reconnect"));
        assert!(missing(false, true).unwrap().contains("Install") && missing(true, false).unwrap().contains("account") && missing(true, true).is_none());
    }
    #[test]
    fn which_monitor_and_when() {
        let m = |id: &str, x, y, real| Monitor { id: id.into(), name: String::new(), rect: (x, y, 1920, 1080), real };
        let s = |id: &str| Screen { monitor: id.into(), size: (1920, 1080), clipboard: false };
        let id = |mons: &[Monitor], w: &str| target(mons, w).map(|m| m.id);
        let both = [m("A", 0, 0, true), m("B", 1920, 1080, true)];
        assert_eq!((id(&both, "B").as_deref(), id(&both, "").as_deref(), id(&both, "gone").as_deref()), (Some("B"), Some("B"), Some("B")));
        assert_eq!(id(&both, "A"), None); // still the main one: B is PC 1's then, not PC 2's

        // Swapped, or another clipboard setting: at once. A volume, a choice that names the same one, or one not connected: no.
        let c = |monitor: &str, clipboard| Config { monitor: monitor.into(), clipboard, volume: [3, 4], ..Config::default() };
        assert_eq!([c("A", false), c("B", true), c("B", false), c("", false), c("gone", false)].map(|c| outdated(&s("B"), &c, &both)), [true, true, false, false, false]);

        let (old, quiet) = (c("B", false), Config { volume: [100; 2], ..c("B", false) });
        assert!(minor(&old, &quiet) && !minor(&old, &old) && !minor(&old, &c("B", true)) && !minor(&old, &Config { on: true, ..quiet }));

        let (t, sec, mut gone) = (Instant::now(), Duration::from_secs, None);
        let run = s("B");
        assert_eq!(decide(None, Some(s("B")), &both, &mut gone, t), Some(s("B")));
        // Gone for a blink: stays, and the next blink has its full time again. Gone for good: ends.
        assert!(away(&run, &both[..1], gone, t) && !away(&run, &both, gone, t));
        for at in [0, 9] { assert_eq!(decide(Some(&run), None, &both[..1], &mut gone, t + sec(at)), Some(s("B"))) }
        assert_eq!(decide(Some(&run), Some(s("B")), &both, &mut gone, t + sec(9)), Some(s("B")));
        assert_eq!(decide(Some(&run), None, &both[..1], &mut gone, t + sec(11)), Some(s("B")));
        assert_eq!(decide(Some(&run), None, &both[..1], &mut gone, t + sec(21)), None);
        assert!(!away(&run, &both[..1], gone, t + sec(21)));
        // All asleep: as long as it takes. Only something virtual left counts as that.
        for mons in [vec![], vec![m("V", 0, 0, false)]] { gone = None; for at in [0, 9000] { assert!(away(&run, &mons, gone, t + sec(at)) && decide(Some(&run), None, &mons, &mut gone, t + sec(at)) == Some(s("B"))) } }
        // Another one takes over after the same time; another resolution counts at once.
        let three = [m("A", 0, 0, true), m("C", 1920, 1080, true)];
        assert_eq!([0, 11].map(|at| decide(Some(&run), Some(s("C")), &three, &mut gone, t + sec(at)).unwrap().monitor), ["B", "C"]);
        let small = Screen { size: (1280, 720), ..s("B") };
        assert_eq!(decide(Some(&run), Some(small.clone()), &both, &mut gone, t), Some(small));

        // PC 1's box leaves out virtual ones; no limits while PC 2's is the main or the only one.
        assert_eq!(fenced(&[both[0].clone(), both[1].clone(), m("V", 5000, 0, false)], "B"), Some((both[0].rect, both[1].rect)));
        assert!(fenced(&both, "A").is_none() && fenced(&both[1..], "B").is_none() && fenced(&both, "gone").is_none());
    }
    /// Asks for it and takes it back at once.
    #[test]
    fn stays_awake() { assert!(keep_awake(true) && keep_awake(false)); }
    /// Stands in for `multiseat-com host` in `host_process`; does nothing in a normal test run.
    #[test]
    fn host_end() {
        use std::io::{Read, Write};
        if !std::env::args().any(|a| a == "host") { return }
        std::io::stderr().write_all("noise\nerror: because\n".as_bytes()).unwrap(); // not eprintln: tests capture that
        std::io::stdin().read_to_end(&mut vec![]).unwrap();
        std::process::exit(0);
    }
    #[test]
    fn host_process() {
        let s = |id: &str, clipboard| Screen { monitor: id.into(), size: (1, 1), clipboard };
        let (mut h, a, b, c) = (Host::default(), s("A", false), s("B", false), s("B", true));
        let t = Instant::now();
        while h.why != "because" { assert!(t.elapsed().as_secs() < 10); h.keep(Some(a.clone())); thread::sleep(Duration::from_millis(20)) }
        let pid = h.run.as_ref().unwrap().child.id();
        h.keep(Some(a));
        assert_eq!(h.run.as_ref().unwrap().child.id(), pid);
        for new in [&b, &c] { // other monitor, other clipboard setting: a new one at once
            let pid = h.run.as_ref().unwrap().child.id();
            h.keep(Some(new.clone()));
            assert_ne!(h.run.as_ref().unwrap().child.id(), pid);
        }
        // Ends without being asked: the reason stays and the next start waits.
        let _ = h.run.as_mut().unwrap().child.kill();
        while h.run.is_some() { h.keep(Some(c.clone())); thread::sleep(Duration::from_millis(5)) }
        assert!(!h.why.is_empty() && !h.wait.ready(Instant::now()));
        h.wait = Backoff::default();
        h.keep(Some(c));
        let t = Instant::now();
        h.keep(None);
        assert!(h.run.is_none() && h.why.is_empty() && t.elapsed().as_millis() < 2000);
    }
}
