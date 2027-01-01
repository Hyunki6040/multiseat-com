//! Windows service "multiseat-com": switches device drivers and keeps the seat process running on the desktop of whoever is signed in at the PC.
//! It runs as SYSTEM, so it starts nothing but the installed exe, as the user it is for (as SYSTEM only `update`), and only ever reads in the shared folder.
use std::{ffi::c_void, fs::File, io::{ErrorKind, Write}, mem::{size_of, zeroed}, os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle}, path::Path, ptr::{null, null_mut},
    sync::{Condvar, Mutex, atomic::{AtomicPtr, AtomicU32, Ordering::SeqCst}}, time::{Duration, Instant, SystemTime}};
use windows_sys::{s, w, Win32::{
    Foundation::*,
    Security::{Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW}, DACL_SECURITY_INFORMATION, GetTokenInformation, LookupAccountNameW, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SidTypeUser, TOKEN_USER, TokenUser},
    Storage::FileSystem::*,
    System::{Environment::*, LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW}, Pipes::*, RemoteDesktop::*, Services::*, SystemServices::SECURITY_DESCRIPTOR_REVISION, Threading::*},
}};
use super::{audio, config::{self, Config}, setup, update, usb, wide};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State { Missing, Stopped, Busy, Running }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action { Start, Stop, Restart }

const NAME: &str = "multiseat-com";
fn last() -> String { std::io::Error::last_os_error().to_string() }

// ---- control, by any user ----
struct Sc(SC_HANDLE);
impl Drop for Sc { fn drop(&mut self) { unsafe { CloseServiceHandle(self.0) }; } }
fn open(rights: u32) -> Result<Sc, u32> {
    unsafe {
        let m = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if m.is_null() { return Err(GetLastError()) }
        let m = Sc(m);
        let s = OpenServiceW(m.0, wide(NAME).as_ptr(), rights);
        if s.is_null() { Err(GetLastError()) } else { Ok(Sc(s)) }
    }
}
fn query(s: &Sc) -> Result<State, u32> {
    let mut st: SERVICE_STATUS = unsafe { zeroed() };
    if unsafe { QueryServiceStatus(s.0, &mut st) } == 0 { return Err(unsafe { GetLastError() }) }
    Ok(match st.dwCurrentState { SERVICE_RUNNING => State::Running, SERVICE_STOPPED => State::Stopped, _ => State::Busy })
}
fn explain(code: u32) -> String {
    match code {
        ERROR_SERVICE_DOES_NOT_EXIST => "The service is not installed. Press 'Install service' first.".into(),
        ERROR_ACCESS_DENIED => "This account may not control the service.".into(),
        c => format!("Service error: {}", std::io::Error::from_raw_os_error(c as i32)),
    }
}
pub fn state() -> State { open(SERVICE_QUERY_STATUS).and_then(|s| query(&s)).unwrap_or(State::Missing) }
/// Blocks until the service got there (up to 30 s), so call it off the window thread. Works for every user without a prompt.
pub fn control(a: Action) -> Result<(), String> {
    let s = open(SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_STOP).map_err(explain)?;
    let until = Instant::now() + Duration::from_secs(30);
    let settled = || loop {
        match query(&s).map_err(explain)? {
            State::Busy if Instant::now() > until => return Err("The service did not answer within 30 seconds.".to_string()),
            State::Busy => std::thread::sleep(Duration::from_millis(100)),
            st => return Ok(st),
        }
    };
    let done = |ok: BOOL, already: u32| match unsafe { GetLastError() } { _ if ok != 0 => Ok(()), e if e == already => Ok(()), e => Err(explain(e)) };
    if a != Action::Start && settled()? == State::Running {
        done(unsafe { ControlService(s.0, SERVICE_CONTROL_STOP, &mut zeroed()) }, ERROR_SERVICE_NOT_ACTIVE)?;
        if settled()? != State::Stopped { return Err("The service did not stop.".into()) }
    }
    if a != Action::Stop && settled()? == State::Stopped {
        done(unsafe { StartServiceW(s.0, 0, null()) }, ERROR_SERVICE_ALREADY_RUNNING)?;
        if settled()? != State::Running { return Err("The service did not start.".into()) }
    }
    Ok(())
}
/// Starts the service and has it open the control windows, which an upgrade had to end. Only it can do that on both desktops.
pub fn start_with_windows() -> Result<(), String> {
    let (s, tray) = (open(SERVICE_START).map_err(explain)?, wide("tray"));
    if unsafe { StartServiceW(s.0, 1, [tray.as_ptr()].as_ptr()) } == 0 { return Err(explain(unsafe { GetLastError() })) }
    control(Action::Start)
}

// ---- installation, elevated ----
pub struct Descriptor(pub PSECURITY_DESCRIPTOR);
impl Drop for Descriptor { fn drop(&mut self) { unsafe { LocalFree(self.0) }; } }
pub fn descriptor(sddl: &str) -> Result<Descriptor, String> {
    let mut sd = null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(wide(sddl).as_ptr(), SECURITY_DESCRIPTOR_REVISION, &mut sd, null_mut()) } == 0 { Err(last()) } else { Ok(Descriptor(sd)) }
}
unsafe fn sid_text(sid: PSID) -> Option<String> {
    unsafe {
        let mut s = null_mut();
        if ConvertSidToStringSidW(sid, &mut s) == 0 { return None }
        let n = (0..).take_while(|&i| *s.add(i) != 0).count();
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(s, n));
        LocalFree(s.cast());
        Some(out)
    }
}
pub fn account_sid(account: &str) -> Result<String, String> {
    let (mut sid, mut n, mut dom, mut dn, mut kind) = ([0u64; 9], 72u32, [0u16; 256], 256u32, 0);
    let name = wide(account.trim_start_matches(".\\"));
    if unsafe { LookupAccountNameW(null(), name.as_ptr(), sid.as_mut_ptr().cast(), &mut n, dom.as_mut_ptr(), &mut dn, &mut kind) } == 0 { return Err(format!("Account {account}: {}", last())) }
    if kind != SidTypeUser { return Err(format!("{account}: not a user account")) }
    unsafe { sid_text(sid.as_mut_ptr().cast()) }.ok_or_else(last)
}
/// Whoever sits at a desktop of this PC (IU) may look, start and stop. Changing what runs (DC, WD, WO) stays with administrators: it would hand out SYSTEM.
const RIGHTS: &str = "D:P(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWRPWPLORC;;;IU)";

/// Creates or updates the service.
pub fn install(exe: &Path) -> Result<(), String> {
    let (name, bin, system) = (wide(NAME), wide(&format!("\"{}\" service", exe.display())), wide("LocalSystem"));
    let ok = |r: BOOL| if r == 0 { Err(format!("Service setup: {}", last())) } else { Ok(()) };
    unsafe {
        let m = Sc(OpenSCManagerW(null(), null(), SC_MANAGER_ALL_ACCESS));
        if m.0.is_null() { return ok(0) }
        let mut s = CreateServiceW(m.0, name.as_ptr(), name.as_ptr(), SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, bin.as_ptr(), null(), null_mut(), null(), system.as_ptr(), null());
        if s.is_null() && GetLastError() == ERROR_SERVICE_EXISTS {
            s = OpenServiceW(m.0, name.as_ptr(), SERVICE_ALL_ACCESS);
            if !s.is_null() && ChangeServiceConfigW(s, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, bin.as_ptr(), null(), null_mut(), null(), system.as_ptr(), null(), name.as_ptr()) == 0 { let e = ok(0); CloseServiceHandle(s); return e }
        }
        if s.is_null() { return ok(0) }
        let s = Sc(s);
        let mut text = wide("Lets two people share one PC. Stopping it gives every device back to PC 1.");
        ok(ChangeServiceConfig2W(s.0, SERVICE_CONFIG_DESCRIPTION, (&SERVICE_DESCRIPTIONW { lpDescription: text.as_mut_ptr() } as *const SERVICE_DESCRIPTIONW).cast()))?;
        let mut again = [5_000, 5_000, 60_000].map(|ms| SC_ACTION { Type: SC_ACTION_RESTART, Delay: ms });
        let crash = SERVICE_FAILURE_ACTIONSW { dwResetPeriod: 3600, lpRebootMsg: null_mut(), lpCommand: null_mut(), cActions: 3, lpsaActions: again.as_mut_ptr() };
        ok(ChangeServiceConfig2W(s.0, SERVICE_CONFIG_FAILURE_ACTIONS, (&crash as *const SERVICE_FAILURE_ACTIONSW).cast()))?;
        ok(SetServiceObjectSecurity(s.0, DACL_SECURITY_INFORMATION, descriptor(RIGHTS)?.0))
    }
}
pub fn uninstall() -> Result<(), String> {
    match open(DELETE) {
        Ok(s) => if unsafe { DeleteService(s.0) } == 0 { Err(last()) } else { Ok(()) },
        Err(ERROR_SERVICE_DOES_NOT_EXIST) => Ok(()),
        Err(e) => Err(explain(e)),
    }
}

// ---- shared with the seat process ----
/// Spaces out restarts: 1 s (PC 1 may have no sound meanwhile), then 10 s doubling to 5 minutes, from the start again after a good minute.
/// Not faster, because every new screen for PC 2 is a sign-in, and Windows locks an account after 10 wrong ones in 10 minutes.
#[derive(Default)]
pub struct Backoff { fails: u32, next: Option<Instant> }
impl Backoff {
    pub fn ready(&self, now: Instant) -> bool { self.next.is_none_or(|n| now >= n) }
    pub fn ended(&mut self, lived: Duration, now: Instant) {
        if lived >= Duration::from_secs(60) { self.fails = 0 }
        self.next = Some(now + Duration::from_secs(if self.fails == 0 { 1 } else { (5 << self.fails.min(6)).min(300) }));
        self.fails += 1;
    }
}
/// Tells when the settings file changed and then stood still for one look, so a half written one is not read.
pub struct Watch { seen: Option<SystemTime>, fresh: bool }
impl Watch {
    pub fn new() -> Self { Self { seen: None, fresh: true } }
    pub fn settled(&mut self, stamp: Option<SystemTime>) -> bool {
        if stamp != self.seen { *self = Self { seen: stamp, fresh: true }; return false }
        std::mem::take(&mut self.fresh)
    }
}
/// A started process's end of its pipe to the service. The pipe closing means "finish", also when the service crashed.
pub struct Line(File);
impl Line {
    pub fn open() -> Result<Self, String> {
        let name = std::env::args().find(|a| a.starts_with(PIPE)).ok_or("Only the multiseat-com service runs this command.")?;
        File::options().read(true).write(true).open(name).map(Self).map_err(|e| format!("Service link: {e}"))
    }
    pub fn alive(&self) -> bool { unsafe { PeekNamedPipe(self.0.as_raw_handle(), null_mut(), 0, null_mut(), null_mut(), null_mut()) != 0 } }
    /// The seat tells the id of PC 2's session (0 = none): only a process in the parent session can ask Windows for it.
    pub fn say(&mut self, session: u32) { let _ = self.0.write_all(&session.to_le_bytes()); }
}

// ---- who belongs to whom ----
/// The session that shows `session` as its child, u32::MAX = the own one. Only the way down is in the public API, and only for the caller's own session.
pub fn parent(session: u32) -> Option<u32> {
    let mut up = u32::MAX;
    unsafe {
        let f: unsafe extern "system" fn(u32, *mut u32) -> BOOLEAN = std::mem::transmute(GetProcAddress(LoadLibraryExW(w!("winsta.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32), s!("WinStationGetParentSessionId"))?);
        (f(session, &mut up) != 0 && up != u32::MAX).then_some(up)
    }
}
/// Whether this pipe was made in the parent session. Any account can make one with a known name first, and send keystrokes through it.
pub fn from_parent(pipe: &File) -> bool { let mut s = 0; unsafe { GetNamedPipeServerSessionId(pipe.as_raw_handle(), &mut s) != 0 && parent(u32::MAX) == Some(s) } }

// ---- the processes it runs ----
const PIPE: &str = r"\\.\pipe\multiseat-com-service-";
struct Handle(HANDLE);
impl Drop for Handle { fn drop(&mut self) { unsafe { CloseHandle(self.0) }; } }
struct Proc { process: Handle, pipe: Handle, session: u32, since: Instant, said: u32 }
impl Proc {
    fn exit_code(&self) -> Option<u32> {
        let mut code = 0;
        unsafe { (WaitForSingleObject(self.process.0, 0) == WAIT_OBJECT_0 && GetExitCodeProcess(self.process.0, &mut code) != 0).then_some(code) }
    }
    /// The last session id it said.
    fn said(&mut self) -> u32 {
        let (mut b, mut n) = ([0u8; 4], 0);
        unsafe { for _ in 0..64 { if PeekNamedPipe(self.pipe.0, null_mut(), 0, null_mut(), &mut n, null_mut()) == 0 || n < 4 || ReadFile(self.pipe.0, b.as_mut_ptr(), 4, &mut n, null_mut()) == 0 { break } self.said = u32::from_le_bytes(b) } }
        self.said
    }
    /// Asks it to finish; ends it only when it does not within `grace`.
    fn stop(self, grace: Duration) {
        drop(self.pipe);
        unsafe { if WaitForSingleObject(self.process.0, grace.as_millis() as u32) != WAIT_OBJECT_0 { TerminateProcess(self.process.0, 1); WaitForSingleObject(self.process.0, 2000); } }
    }
}
fn token_user(token: HANDLE) -> Option<String> {
    let (mut buf, mut n) = ([0u64; 16], 0);
    unsafe { if GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), 128, &mut n) == 0 { None } else { sid_text((*(buf.as_ptr() as *const TOKEN_USER)).User.Sid) } }
}
/// `exe what pipe` with this token on its visible desktop, with a pipe only that user can open.
fn spawn(token: &Handle, session: u32, exe: &Path, what: &str) -> Result<Proc, String> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let name = format!("{PIPE}{}-{}", std::process::id(), COUNT.fetch_add(1, SeqCst));
    let sd = descriptor(&format!("D:P(A;;GA;;;SY)(A;;GRGW;;;{})", token_user(token.0).ok_or_else(last)?))?;
    unsafe {
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: 0 };
        let p = CreateNamedPipeW(wide(&name).as_ptr(), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_REJECT_REMOTE_CLIENTS, 1, 256, 256, 0, &sa);
        if p == INVALID_HANDLE_VALUE { return Err(last()) }
        let pipe = Handle(p);
        let mut env = null_mut();
        if CreateEnvironmentBlock(&mut env, token.0, 0) == 0 { return Err(last()) }
        let (mut line, mut desktop) = (wide(&format!("\"{}\" {what} {name}", exe.display())), wide("winsta0\\default"));
        let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: desktop.as_mut_ptr(), ..zeroed() };
        let (mut pi, dir): (PROCESS_INFORMATION, _) = (zeroed(), wide(&exe.parent().unwrap_or(exe).display().to_string()));
        let ok = CreateProcessAsUserW(token.0, wide(&exe.display().to_string()).as_ptr(), line.as_mut_ptr(), null(), null(), 0, CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW, env, dir.as_ptr(), &si, &mut pi);
        let r = if ok == 0 { Err(last()) } else { CloseHandle(pi.hThread); Ok(Proc { process: Handle(pi.hProcess), pipe, session, since: Instant::now(), said: 0 }) };
        DestroyEnvironmentBlock(env);
        r
    }
}
/// Runs as whoever is signed in there, never as anybody else. None = nobody yet.
fn launch(session: u32, what: &str) -> Result<Option<Proc>, String> {
    let mut t = null_mut();
    if unsafe { WTSQueryUserToken(session, &mut t) } == 0 {
        return match unsafe { GetLastError() } { ERROR_NO_TOKEN | ERROR_FILE_NOT_FOUND | ERROR_CTX_WINSTATION_NOT_FOUND => Ok(None), _ => Err(last()) }
    }
    let t = Handle(t);
    spawn(&t, session, &setup::target(), what).map(Some)
}

#[derive(Default)]
struct Slot { proc: Option<Proc>, session: u32, wait: Backoff, error: String }
impl Slot {
    /// Looked at once a second: one process in `session`, none when that is None.
    fn keep(&mut self, what: &str, session: Option<u32>, end: impl Fn(Proc)) {
        if let Some(p) = &self.proc {
            if let Some(code) = p.exit_code() {
                self.error = format!("The {what} process ended and is being restarted (code {code:#X}).");
                self.wait.ended(p.since.elapsed(), Instant::now());
                if let Some(p) = self.proc.take() { end(p) }
            } else if p.since.elapsed() > Duration::from_secs(10) { self.error.clear() }
        }
        if let Some(p) = self.proc.take_if(|p| Some(p.session) != session) { end(p) }
        let Some(session) = session else { self.error.clear(); return };
        // What went wrong for one person must not keep the next one waiting.
        if session != self.session { (self.session, self.wait) = (session, Backoff::default()) }
        if self.proc.is_some() || !self.wait.ready(Instant::now()) { return }
        match launch(session, what) {
            Ok(None) => self.error.clear(),
            Ok(p) => self.proc = p,
            Err(e) => { self.error = format!("Could not start {what}: {e}"); self.wait.ended(Duration::ZERO, Instant::now()) }
        }
    }
}

/// Ends the seat and makes sure the normal speaker is back: until then PC 1 is silent. The seat does that itself unless it crashed or hung.
/// The restore runs as that person too, never here: its file lies in the shared folder.
fn end_seat(p: Option<Proc>, console: Option<u32>) {
    let session = p.as_ref().map(|p| p.session).or(console);
    if let Some(p) = p { p.stop(Duration::from_secs(10)) }
    if audio::restore_pending() && let Some(s) = session && let Ok(Some(r)) = launch(s, "restore") {
        unsafe { WaitForSingleObject(r.process.0, 8000) };
        r.stop(Duration::ZERO);
    }
}

// ---- the service itself ----
type Plan = (Vec<String>, Vec<String>);
/// Whether to carry out `plan` now. Every device is asked for once, so neither a failing nor an ineffective switch can loop, even while
/// its restarting parts come and go; a minute after that, a moment without any request (unplugged, or all done) makes it new again.
fn due(asked: &mut Option<(Plan, Instant)>, plan: &Plan, now: Instant) -> bool {
    if *plan == Plan::default() { asked.take_if(|a| now - a.1 > Duration::from_secs(60)); return false }
    let (old, at) = asked.get_or_insert_with(|| (Plan::default(), now));
    let mut new = false;
    for (known, ids) in [(&mut old.0, &plan.0), (&mut old.1, &plan.1)] { for id in ids { if !known.contains(id) { known.push(id.clone()); new = true } } }
    if new { *at = now }
    new
}
/// Any user can replace this file, so no links, no surprises in size, and nobody may swap or grow it while it is read.
fn settings() -> Result<Config, String> {
    match File::options().read(true).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).security_qos_flags(SECURITY_IDENTIFICATION).open(config::dir().join("config.txt")) {
        Ok(f) if f.metadata().is_ok_and(|m| m.is_file() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 && m.len() <= 65536) => Ok(Config::load()),
        Ok(_) => Err("The settings file is not valid.".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(format!("Could not read the settings: {e}")),
    }
}

static STOP: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
static STATUS: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
/// Shutdown is not asked for: switching drivers then would only delay it, and the seat undoes its part when its user is signed out.
fn set_status(state: u32) {
    let st = SERVICE_STATUS { dwServiceType: SERVICE_WIN32_OWN_PROCESS, dwCurrentState: state, dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP } else { 0 },
        dwWaitHint: if state == SERVICE_STOP_PENDING { 60_000 } else { 0 }, ..unsafe { zeroed() } };
    unsafe { SetServiceStatus(STATUS.load(SeqCst), &st) };
}
unsafe extern "system" fn on_control(code: u32, _: u32, _: *mut c_void, _: *mut c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP => { set_status(SERVICE_STOP_PENDING); *STOP.0.lock().unwrap() = true; STOP.1.notify_all(); NO_ERROR }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}
/// A panic in here aborts the process, which is what makes Windows restart the service. Its one argument comes from `start_with_windows`.
unsafe extern "system" fn service_main(args: u32, _: *mut *mut u16) {
    let h = unsafe { RegisterServiceCtrlHandlerExW(wide(NAME).as_ptr(), Some(on_control), null()) };
    if h.is_null() { return }
    STATUS.store(h, SeqCst);
    set_status(SERVICE_RUNNING);
    work(args > 1);
    set_status(SERVICE_STOPPED);
}

fn work(windows: bool) {
    let (mut seat, mut agent) = (Slot::default(), Slot::default());
    let end_agent = |p: Proc| p.stop(Duration::from_millis(500));
    let (mut watch, mut cfg, mut asked, mut bad, mut drivers) = (Watch::new(), None, None, String::new(), String::new());
    let (mut hold, mut updates, mut stale, mut show) = (Instant::now(), update::Watch::default(), String::new(), [windows; 2]);
    let (begin, mut sure) = (Instant::now(), Instant::now());
    // shortcut: looks once a second (about 1 ms of work) instead of subscribing to device, session and file events.
    loop {
        if watch.settled(config::stamp()) {
            match settings() { Ok(c) => { cfg = Some(c); asked = None; hold = Instant::now() + Duration::from_secs(2); bad.clear() } Err(e) => { bad = e; watch.fresh = true } }
        }
        // After a change the seat first closes PC 2's screen: a device it still reads cannot change its driver.
        if let Some(c) = cfg.as_ref().filter(|_| Instant::now() >= hold) {
            let plan = usb::plan(c);
            if due(&mut asked, &plan, Instant::now()) { drivers = usb::sync(c).err().map_or(String::new(), |e| format!("Could not hand over the input devices: {e}")) }
            else if asked.as_ref().is_some_and(|a| a.1.elapsed().as_secs() < 15) {} // devices still restarting
            else if plan == Plan::default() { drivers.clear() }
            else if drivers.is_empty() { drivers = "The input devices were not handed over. Unplug them and plug them in again after a minute.".into() }
        }
        if let Err(e) = updates.look() { stale = e }
        // No console session for a moment while Windows switches users: change nothing then.
        let console = match unsafe { WTSGetActiveConsoleSessionId() } { u32::MAX => seat.proc.as_ref().map(|p| p.session), s => Some(s) };
        // Another account at the console: the old seat ends and has undone its work before this starts the next one.
        seat.keep("seat", console, |p| end_seat(Some(p), None));
        // The agent takes keystrokes from the seat's side, and the seat's user decides what it says: never believe it about somebody else's session.
        let said = seat.proc.as_mut().map(Proc::said).filter(|&s| s != 0);
        let child = said.filter(|&s| console.is_some() && parent(s) == console);
        agent.keep("agent", child, end_agent);
        // A session that just ended has no parent either.
        if said == child { sure = Instant::now() }
        let odd = if sure.elapsed().as_secs() > 5 { "Could not verify PC 2's session." } else { "" }.to_string();
        // Later the logon entry does it, and a second start would open the window.
        if begin.elapsed().as_secs() > 60 { show = [false; 2] }
        for (todo, s) in show.iter_mut().zip([console, child]) { if *todo && let Some(s) = s { *todo = matches!(launch(s, "tray"), Ok(None)) } }
        config::report("service", [&bad, &drivers, &seat.error, &agent.error, &odd, &stale].into_iter().find(|s| !s.is_empty()).map_or("", |s| s));
        let g = STOP.1.wait_timeout_while(STOP.0.lock().unwrap(), Duration::from_secs(1), |s| !*s).unwrap().0;
        if *g { break }
    }
    // First the seat: once PC 2's screen is gone, the agent has released every key it held.
    end_seat(seat.proc, Some(unsafe { WTSGetActiveConsoleSessionId() }));
    if let Some(p) = agent.proc { end_agent(p) }
    config::report("service", &usb::sync(&Config::default()).err().map_or(String::new(), |e| format!("Could not give the devices back to PC 1: {e}")));
}

/// Entry point when started by the service manager (`multiseat-com service`; version 0.1.0 had registered it with a SID behind that).
pub fn run() -> Result<(), String> {
    let mut name = wide(NAME);
    let table = [SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(service_main) }, unsafe { zeroed() }];
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 { Err(format!("Only the service manager can start this: {}", last())) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::{ACCESS_ALLOWED_ACE, GetAce, GetSecurityDescriptorDacl, TOKEN_ALL_ACCESS};
    #[test]
    fn users_cannot_reconfigure() {
        let sd = descriptor(RIGHTS).unwrap();
        let (mut has, mut acl, mut dflt) = (0, null_mut(), 0);
        let aces: Vec<(String, u32)> = unsafe {
            assert!(GetSecurityDescriptorDacl(sd.0, &mut has, &mut acl, &mut dflt) != 0 && has != 0);
            (0..(*acl).AceCount as u32).map(|i| { let mut a = null_mut(); GetAce(acl, i, &mut a); let a = a as *mut ACCESS_ALLOWED_ACE; (sid_text((&raw mut (*a).SidStart).cast()).unwrap(), (*a).Mask) }).collect()
        };
        let user = SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS | SERVICE_ENUMERATE_DEPENDENTS | SERVICE_START | SERVICE_STOP | SERVICE_INTERROGATE | READ_CONTROL;
        assert_eq!(aces, [("S-1-5-18".into(), SERVICE_ALL_ACCESS), ("S-1-5-32-544".into(), SERVICE_ALL_ACCESS), ("S-1-5-4".into(), user)]);
        assert_eq!(user & (SERVICE_CHANGE_CONFIG | WRITE_DAC | WRITE_OWNER | DELETE), 0);
    }
    #[test]
    fn restarts_slow_down() {
        let (t, mut b, s) = (Instant::now(), Backoff::default(), Duration::from_secs);
        assert!(b.ready(t));
        // Fails at once every time: when is each next try, and never 10 within 10 minutes.
        let (mut at, mut tries) = (0, vec![]);
        for _ in 0..12 { tries.push(at); b.ended(s(0), t + s(at)); at = (at..).find(|&x| b.ready(t + s(x))).unwrap(); }
        assert_eq!(tries[..8], [0, 1, 11, 31, 71, 151, 311, 611]);
        assert!(tries.windows(10).all(|w| w[9] - w[0] > 600));
        b.ended(s(61), t);
        assert!(b.ready(t + s(1)));
    }
    #[test]
    fn same_request_once() {
        let (t, s) = (Instant::now(), Duration::from_secs);
        let (a, b, none): (Plan, Plan, Plan) = ((vec!["A".into()], vec![]), (vec![], vec!["B".into()]), Plan::default());
        let mut asked = None;
        assert!(!due(&mut asked, &none, t) && due(&mut asked, &a, t) && !due(&mut asked, &a, t + s(500)));
        assert!(due(&mut asked, &b, t + s(501)));
        // Parts of it, or gone for a moment while the device restarts: still the same request. Gone a minute later: a new one.
        assert!(!due(&mut asked, &a, t + s(502)));
        assert!(!due(&mut asked, &none, t + s(505)) && !due(&mut asked, &b, t + s(506)));
        assert!(!due(&mut asked, &none, t + s(570)) && due(&mut asked, &b, t + s(571)));
        let mut w = Watch::new();
        let now = Some(SystemTime::now());
        assert_eq!([w.settled(now), w.settled(now), w.settled(now), w.settled(None), w.settled(None)], [false, true, false, false, true]);
    }
    #[test]
    fn missing_service_and_accounts() {
        if state() == State::Missing { assert!(control(Action::Restart).unwrap_err().contains("Install")); }
        assert!(run().is_err());
        let me = std::env::var("USERNAME").unwrap();
        let sid = account_sid(&me).unwrap();
        assert!(sid.starts_with("S-1-5-21-") && account_sid(&format!(".\\{me}")).unwrap() == sid);
        assert!(account_sid("no such user here").is_err());
    }
    #[test]
    fn nobody_is_the_child_of_a_normal_session() {
        // Asked for real: the function is not in the public API. The test may itself run in PC 2.
        assert!(super::super::in_pc2() || parent(u32::MAX).is_none());
        assert_eq!(parent(0xFFF0), None);
    }
    /// The other end of `child_process`; does nothing in a normal test run.
    #[test]
    fn child_end() {
        let Ok(mut l) = Line::open() else { return };
        l.say(7);
        l.say(42);
        while l.alive() { std::thread::sleep(Duration::from_millis(20)) }
        std::process::exit(33);
    }
    #[test]
    fn child_process() {
        let mut t = null_mut();
        assert!(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut t) } != 0);
        let mut p = spawn(&Handle(t), 1, &std::env::current_exe().unwrap(), "service::tests::child_end").unwrap();
        let t0 = Instant::now();
        while p.said() != 42 && t0.elapsed().as_secs() < 10 { std::thread::sleep(Duration::from_millis(20)) }
        assert_eq!((p.said(), p.exit_code()), (42, None));
        // Closing the pipe is enough; it leaves by itself.
        drop(std::mem::replace(&mut p.pipe, Handle(null_mut())));
        unsafe { WaitForSingleObject(p.process.0, 5000) };
        assert_eq!(p.exit_code(), Some(33));
    }
}
