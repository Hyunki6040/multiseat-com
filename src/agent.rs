//! Link into PC 2: `multiseat-com agent` runs inside that session, replays input with SendInput and reports its pointer back.
//! SendInput cannot reach the secure desktop, or elevated windows from a normal agent; the agent says so and the host uses the RDP control instead.
use std::{fs::File, io::{Read, Write}, mem::{size_of, zeroed}, os::windows::{fs::OpenOptionsExt, io::FromRawHandle}, ptr::{null, null_mut}, sync::{Arc, Mutex, atomic::Ordering::Relaxed}, time::Duration};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW}, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, LookupAccountNameW, PSID, SECURITY_ATTRIBUTES, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER, TokenIntegrityLevel, TokenUser},
    Storage::FileSystem::SECURITY_IDENTIFICATION,
    System::{Pipes::*, StationsAndDesktops::{CloseDesktop, OpenInputDesktop}, SystemServices::SECURITY_DESCRIPTOR_REVISION, Threading::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use super::{extras, input::Ev, service, wide};

const EVENTS: &str = r"\\.\pipe\multiseat-com-pc2-events";
const CURSOR: &str = r"\\.\pipe\multiseat-com-pc2-cursor";
const PIPE_OUT: u32 = 2; // PIPE_ACCESS_OUTBOUND
const PIPE_IN: u32 = 1; // PIPE_ACCESS_INBOUND
const FIRST_INSTANCE: u32 = 0x0008_0000; // fail instead of joining a pipe somebody else created under this name

/// None on the wire = release everything held.
fn encode(e: Option<Ev>) -> [u8; 8] {
    match e {
        None => [3, 0, 0, 0, 0, 0, 0, 0],
        Some(Ev::Key { scan, e0, down }) => [1, scan, e0 as u8, down as u8, 0, 0, 0, 0],
        Some(Ev::Mouse { dx, dy, wheel, buttons }) => { let (x, y) = (dx.to_le_bytes(), dy.to_le_bytes()); [2, x[0], x[1], y[0], y[1], wheel as u8, buttons, 0] }
    }
}
fn decode(b: [u8; 8]) -> Option<Ev> {
    match b[0] {
        1 => Some(Ev::Key { scan: b[1], e0: b[2] != 0, down: b[3] != 0 }),
        2 => Some(Ev::Mouse { dx: i16::from_le_bytes([b[1], b[2]]), dy: i16::from_le_bytes([b[3], b[4]]), wheel: b[5] as i8, buttons: b[6] }),
        _ => None,
    }
}

fn sid_of(account: &str) -> Result<String, String> {
    let (mut sid, mut n, mut dom, mut dn, mut kind) = ([0u64; 9], 72u32, [0u16; 256], 256u32, 0);
    let ok = unsafe { LookupAccountNameW(null(), wide(account).as_ptr(), sid.as_mut_ptr().cast(), &mut n, dom.as_mut_ptr(), &mut dn, &mut kind) } != 0;
    ok.then(|| unsafe { sid_text(sid.as_mut_ptr().cast()) }).flatten().ok_or_else(|| format!("Account {account}: {}", std::io::Error::last_os_error()))
}
unsafe fn sid_text(sid: PSID) -> Option<String> {
    unsafe {
        let mut s = null_mut();
        if ConvertSidToStringSidW(sid, &mut s) == 0 { return None }
        let len = (0..).take_while(|&i| *s.add(i) != 0).count();
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(s, len));
        LocalFree(s.cast());
        Some(out)
    }
}
/// The account this process runs as.
pub fn my_sid() -> Option<String> {
    let (mut t, mut buf, mut n) = (null_mut(), [0u64; 16], 0u32);
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t) == 0 { return None }
        let ok = GetTokenInformation(t, TokenUser, buf.as_mut_ptr().cast(), 128, &mut n);
        CloseHandle(t);
        if ok == 0 { None } else { sid_text((*(buf.as_ptr() as *const TOKEN_USER)).User.Sid) }
    }
}

/// Blocks until PC 2 connects. Only this account and PC 2's may open the pipe: it carries keystrokes.
fn serve(name: &str, dir: u32, sddl: &str) -> Result<File, String> {
    unsafe {
        let mut sd = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(wide(sddl).as_ptr(), SECURITY_DESCRIPTOR_REVISION, &mut sd, null_mut()) == 0 { return Err(std::io::Error::last_os_error().to_string()) }
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 };
        let h = CreateNamedPipeW(wide(name).as_ptr(), dir | FIRST_INSTANCE, PIPE_REJECT_REMOTE_CLIENTS, 1, 4096, 4096, 0, &sa);
        LocalFree(sd);
        if h == INVALID_HANDLE_VALUE { return Err(format!("{name}: {}", std::io::Error::last_os_error())) }
        let f = File::from_raw_handle(h);
        if ConnectNamedPipe(h, null_mut()) == 0 && GetLastError() != ERROR_PIPE_CONNECTED { return Err(std::io::Error::last_os_error().to_string()) }
        Ok(f)
    }
}

/// The events pipe while an agent is connected, and whether SendInput currently reaches PC 2's foreground.
#[derive(Default)]
pub struct Link { pipe: Option<File>, reach: bool, was_agent: bool }

/// Host side. `on_cursor(x, y, shape)` runs for every pointer report.
pub fn listen(account: &str, on_cursor: impl Fn(i32, i32, u8) + Send + 'static) -> Result<Arc<Mutex<Link>>, String> {
    let sddl = format!("D:P(A;;GA;;;{})(A;;GRGW;;;{})", my_sid().ok_or_else(|| std::io::Error::last_os_error().to_string())?, sid_of(account)?);
    let link: Arc<Mutex<Link>> = Default::default();
    let out = link.clone();
    std::thread::spawn(move || loop {
        match serve(EVENTS, PIPE_OUT, &sddl).and_then(|ev| Ok((ev, serve(CURSOR, PIPE_IN, &sddl)?))) {
            Ok((ev, mut cur)) => {
                out.lock().unwrap().pipe = Some(ev);
                let mut b = [0u8; 11];
                while cur.read_exact(&mut b).is_ok() {
                    out.lock().unwrap().reach = b[9] != 0;
                    super::usb::LOCKS.store(b[10] & 7, Relaxed);
                    on_cursor(i32::from_le_bytes([b[0], b[1], b[2], b[3]]), i32::from_le_bytes([b[4], b[5], b[6], b[7]]), b[8]);
                }
                *out.lock().unwrap() = Link::default();
            }
            Err(e) => eprintln!("agent link: {e}"),
        }
        std::thread::sleep(Duration::from_millis(300));
    });
    Ok(link)
}

/// Where an event went. `Switched` = first event on the RDP path after the agent path, or the other way round.
pub struct Route { pub agent: bool, pub switched: bool }
pub fn send(link: &Mutex<Link>, e: Ev) -> Route {
    let mut l = link.lock().unwrap();
    let agent = l.reach && l.pipe.as_mut().is_some_and(|f| f.write_all(&encode(Some(e))).is_ok());
    let switched = agent != l.was_agent;
    if switched && !agent && let Some(f) = l.pipe.as_mut() { let _ = f.write_all(&encode(None)); }
    l.was_agent = agent;
    Route { agent, switched }
}

fn key(scan: u8, e0: bool, down: bool) -> INPUT {
    let mut i: INPUT = unsafe { zeroed() };
    i.r#type = INPUT_KEYBOARD;
    // Windows knows no E1 flag, so Pause goes in by its virtual key.
    let (vk, by_scan) = if (scan, e0) == (0x45, true) { (VK_PAUSE, 0) } else { (0, KEYEVENTF_SCANCODE | if e0 { KEYEVENTF_EXTENDEDKEY } else { 0 }) };
    i.Anonymous.ki = KEYBDINPUT { wVk: vk, wScan: scan as u16, dwFlags: by_scan | if down { 0 } else { KEYEVENTF_KEYUP }, time: 0, dwExtraInfo: 0 };
    i
}
fn mouse(dx: i32, dy: i32, data: i32, flags: u32) -> INPUT {
    let mut i: INPUT = unsafe { zeroed() };
    i.r#type = INPUT_MOUSE;
    i.Anonymous.mi = MOUSEINPUT { dx, dy, mouseData: data as _, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    i
}
/// (down flag, up flag, mouseData) per button bit.
const BUTTONS: [(u32, u32, i32); 5] = [(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0), (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0), (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0), (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1), (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2)];

/// Turns events into SendInput records and remembers what is held, so a lost link never leaves a key stuck.
#[derive(Default)]
struct Replay { held: Vec<(u8, bool)>, buttons: u8 }
impl Replay {
    fn inputs(&mut self, e: Ev) -> Vec<INPUT> {
        match e {
            Ev::Key { scan, e0, down } => {
                self.held.retain(|k| *k != (scan, e0));
                if down { self.held.push((scan, e0)) }
                vec![key(scan, e0, down)]
            }
            Ev::Mouse { dx, dy, wheel, buttons } => {
                let mut v = vec![];
                if (dx, dy) != (0, 0) { v.push(mouse(dx as i32, dy as i32, 0, MOUSEEVENTF_MOVE)) }
                for (i, &(d, u, data)) in BUTTONS.iter().enumerate() {
                    if (self.buttons ^ buttons) >> i & 1 != 0 { v.push(mouse(0, 0, data, if buttons >> i & 1 != 0 { d } else { u })) }
                }
                self.buttons = buttons;
                if wheel != 0 { v.push(mouse(0, 0, wheel as i32 * 120, MOUSEEVENTF_WHEEL)) }
                v
            }
        }
    }
    fn release_all(&mut self) -> Vec<INPUT> {
        let mut v: Vec<INPUT> = self.held.drain(..).map(|(s, e)| key(s, e, false)).collect();
        v.extend(self.inputs(Ev::Mouse { dx: 0, dy: 0, wheel: 0, buttons: 0 }));
        v
    }
}
fn inject(v: &[INPUT]) { if !v.is_empty() { unsafe { SendInput(v.len() as u32, v.as_ptr(), size_of::<INPUT>() as i32) }; } }

/// Integrity level of a process (0x2000 = medium, 0x3000 = high); None if it may not be asked.
fn integrity(process: HANDLE) -> Option<u32> {
    unsafe {
        let (mut t, mut buf, mut n) = (null_mut(), [0u64; 16], 0u32);
        if OpenProcessToken(process, TOKEN_QUERY, &mut t) == 0 { return None }
        let ok = GetTokenInformation(t, TokenIntegrityLevel, buf.as_mut_ptr().cast(), 128, &mut n);
        CloseHandle(t);
        if ok == 0 { return None }
        let sid = (*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL)).Label.Sid;
        Some(*GetSidSubAuthority(sid, *GetSidSubAuthorityCount(sid) as u32 - 1))
    }
}

/// false on the secure desktop, and while a window of higher integrity is in front: Windows drops SendInput there without an error.
fn reachable() -> bool {
    unsafe {
        let d = OpenInputDesktop(0, 0, 0x0100); // DESKTOP_SWITCHDESKTOP: refused for the secure desktop
        if d.is_null() { return false }
        CloseDesktop(d);
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        if pid == 0 { return true }
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() { return false }
        let front = integrity(p);
        CloseHandle(p);
        front.is_some_and(|f| Some(f) <= integrity(GetCurrentProcess()))
    }
}

/// Shape codes: 0 = hidden, 1 = arrow (or a custom cursor), 2.. = CURSORS[n - 2].
pub const CURSORS: [windows_sys::core::PCWSTR; 12] = [IDC_IBEAM, IDC_HAND, IDC_SIZEWE, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZENESW, IDC_SIZEALL, IDC_WAIT, IDC_APPSTARTING, IDC_NO, IDC_CROSS, IDC_HELP];
/// Num, Caps and Scroll Lock in bits 0 to 2.
fn locks() -> u8 {
    // Looking at the message queue is what brings this thread's key state up to date.
    unsafe { PeekMessageW(&mut zeroed(), null_mut(), 0, 0, PM_NOREMOVE) };
    [VK_NUMLOCK, VK_CAPITAL, VK_SCROLL].iter().enumerate().fold(0, |v, (i, &k)| v | (unsafe { GetKeyState(k as i32) } as u8 & 1) << i)
}
fn report() -> [u8; 11] {
    let mut c = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..unsafe { zeroed() } };
    let known = unsafe { GetCursorInfo(&mut c) } != 0;
    let shape = if !known { 1 } else if c.flags & CURSOR_SHOWING == 0 { 0 } else { CURSORS.iter().position(|&id| unsafe { LoadCursorW(null_mut(), id) } == c.hCursor).map_or(1, |i| i as u8 + 2) };
    let (x, y) = (c.ptScreenPos.x.to_le_bytes(), c.ptScreenPos.y.to_le_bytes());
    [x[0], x[1], x[2], x[3], y[0], y[1], y[2], y[3], shape, (known && reachable()) as u8, locks()]
}

/// Runs inside PC 2 for as long as the session lives; does nothing on the console.
pub fn run() {
    if !super::in_pc2() { return }
    unsafe { windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let (mut told, open) = (false, |name: &str, write: bool| File::options().read(!write).write(write).security_qos_flags(SECURITY_IDENTIFICATION).open(name));
    loop {
        if let Ok(mut ev) = open(EVENTS, false) && {
            // Only the desktop PC 2 belongs to may type here, not whoever made a pipe of this name first.
            let ours = service::from_parent(&ev);
            if !ours && !std::mem::replace(&mut told, true) { extras::log("Could not verify the other end of PC 2's input link, so it is not used.") }
            ours
        } {
            // The cursor pipe is created just after the first connect.
            let cur = (0..20).find_map(|_| open(CURSOR, true).ok().or_else(|| { std::thread::sleep(Duration::from_millis(50)); None }));
            if let Some(mut cur) = cur {
                // Shape and position also change without input from us (apps warp or hide the cursor), so poll.
                std::thread::spawn(move || { let mut last = [0xFFu8; 11]; loop {
                    let now = report();
                    if now != last && cur.write_all(&now).is_err() { break }
                    last = now;
                    std::thread::sleep(Duration::from_millis(5));
                } });
                let (mut b, mut r) = ([0u8; 8], Replay::default());
                while ev.read_exact(&mut b).is_ok() { inject(&match decode(b) { Some(e) => r.inputs(e), None => r.release_all() }) }
                inject(&r.release_all());
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn own_account() { assert_eq!(my_sid(), sid_of(&std::env::var("USERNAME").unwrap()).ok()); }
    #[test]
    fn wire_and_release() {
        for e in [Ev::Key { scan: 0x4B, e0: true, down: false }, Ev::Mouse { dx: -300, dy: 299, wheel: -2, buttons: 0b10001 }] { assert_eq!(decode(encode(Some(e))), Some(e)) }
        assert_eq!(decode(encode(None)), None);
        let flags = |s, e0| unsafe { let k = key(s, e0, true).Anonymous.ki; (k.wVk, k.wScan, k.dwFlags) };
        assert_eq!((flags(0x45, true), flags(0x45, false), flags(0x22, true)), ((VK_PAUSE, 0x45, 0), (0, 0x45, KEYEVENTF_SCANCODE), (0, 0x22, KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY)));
        let mut r = Replay::default();
        r.inputs(Ev::Key { scan: 0x2A, e0: false, down: true });
        r.inputs(Ev::Key { scan: 0x2A, e0: false, down: true }); // auto-repeat must not be remembered twice
        assert_eq!(r.inputs(Ev::Mouse { dx: 3, dy: 0, wheel: 1, buttons: 1 }).len(), 3);
        assert_eq!(r.release_all().len(), 2);
        assert_eq!(r.release_all().len(), 0);
    }
}
