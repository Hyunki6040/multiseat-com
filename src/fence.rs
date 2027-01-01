//! Keeps PC 1's pointer and windows off PC 2's monitor, which Windows still counts as part of PC 1's desktop.
//! The monitors meet at a corner only (see `devices`), so this is the second wall: that corner, programs that move the pointer, Win+Shift+arrow.
use std::{collections::HashMap, mem::{size_of, zeroed}, ptr::null, sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering::SeqCst}}, thread::JoinHandle, time::{Duration, Instant}};
use windows_sys::Win32::{Foundation::*, Graphics::{Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute}, Gdi::*}, UI::{HiDpi::*, WindowsAndMessaging::*}};
use super::devices::Rect;

fn rect((x, y, w, h): Rect) -> RECT { RECT { left: x, top: y, right: x + w, bottom: y + h } }
fn cut(a: RECT, b: RECT) -> Option<RECT> {
    let r = RECT { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) };
    (r.left < r.right && r.top < r.bottom).then_some(r)
}
fn same(a: &RECT, b: &RECT) -> bool { (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom) }
/// What the pointer's limits should be. A game's own, narrower ones stay.
fn limits(now: RECT, own: RECT) -> RECT { cut(now, own).unwrap_or(own) }
/// Too little of it on PC 1's monitors to be grabbed with the mouse, and some of it on PC 2's.
fn lost(w: RECT, own: RECT, other: RECT) -> bool { cut(w, other).is_some() && cut(w, own).is_none_or(|r| r.right - r.left < 100 || r.bottom - r.top < 30) }
/// Its new place: the same spot on `to` (monitor, work area), all of it inside. A full screen window fills the monitor again.
fn home(w: RECT, other: RECT, (full, work): (RECT, RECT)) -> RECT {
    if w.left <= other.left && w.top <= other.top && w.right >= other.right && w.bottom >= other.bottom { return full }
    let (cx, cy) = ((w.right - w.left).min(work.right - work.left), (w.bottom - w.top).min(work.bottom - work.top));
    let (x, y) = ((work.left + w.left - other.left).clamp(work.left, work.right - cx), (work.top + w.top - other.top).clamp(work.top, work.bottom - cy));
    RECT { left: x, top: y, right: x + cx, bottom: y + cy }
}

/// `own` = box around PC 1's monitors, `other` = PC 2's monitor.
#[derive(Clone, Copy, PartialEq)]
struct Area { own: Rect, other: Rect }
struct Run { area: Area, stop: Arc<AtomicBool>, thread: Option<JoinHandle<()>> }
impl Drop for Run { fn drop(&mut self) { self.stop.store(true, SeqCst); if let Some(t) = self.thread.take() { let _ = t.join(); } } }
#[derive(Default)]
pub struct Fence(Option<Run>);
/// Process id of PC 2's screen, whose windows belong there.
static HOST: AtomicU32 = AtomicU32::new(0);
impl Fence {
    /// `area` = (box around PC 1's monitors, PC 2's monitor), None = no fence.
    pub fn keep(&mut self, area: Option<(Rect, Rect)>, host: u32) {
        HOST.store(host, SeqCst);
        let area = area.map(|(own, other)| Area { own, other });
        if self.0.as_ref().map(|r| r.area) == area { return }
        self.0 = None;
        let Some(area) = area else { return };
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        self.0 = Some(Run { area, stop, thread: Some(std::thread::spawn(move || guard(area, &s))) });
    }
}
fn guard(a: Area, stop: &AtomicBool) {
    let (own, other, mut tried, mut n) = (rect(a.own), rect(a.other), HashMap::new(), 0u32);
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        while !stop.load(SeqCst) {
            // Windows drops the limits whenever another window comes to the front, so look often: two cheap calls.
            let mut now: RECT = zeroed();
            if GetClipCursor(&mut now) != 0 { let want = limits(now, own); if !same(&want, &now) { ClipCursor(&want); } }
            if n % 25 == 0 { sweep(own, other, &mut tried) }
            n = n.wrapping_add(1);
            std::thread::sleep(Duration::from_millis(10));
        }
        ClipCursor(null());
    }
}
unsafe extern "system" fn collect(h: HWND, v: LPARAM) -> BOOL { unsafe { (*(v as *mut Vec<HWND>)).push(h) }; TRUE }
/// Three tries, then a pause of ten seconds: for a window that refuses (elevated) or goes back by itself.
fn again(tries: &mut (u8, Instant), now: Instant) -> bool {
    if now - tries.1 > Duration::from_secs(10) { tries.0 = 0 }
    if tries.0 >= 3 { return false }
    *tries = (tries.0 + 1, now);
    true
}
/// Brings windows that opened on PC 2's monitor back. `tried` = how often per window, and when last.
fn sweep(own: RECT, other: RECT, tried: &mut HashMap<usize, (u8, Instant)>) {
    unsafe {
        let mut all: Vec<HWND> = vec![];
        EnumWindows(Some(collect), (&raw mut all) as LPARAM);
        tried.retain(|h, _| all.contains(&(*h as HWND)));
        for h in all {
            let (mut r, mut hidden, mut pid, mut class): (RECT, u32, u32, [u16; 64]) = (zeroed(), 0, 0, [0; 64]);
            if IsWindowVisible(h) == 0 || IsIconic(h) != 0 || GetWindowRect(h, &mut r) == 0 || !lost(r, own, other) { continue }
            // Click-through overlays and tooltips are nobody's window.
            if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE) != 0 { continue }
            DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&raw mut hidden).cast(), 4);
            GetWindowThreadProcessId(h, &mut pid);
            let n = GetClassNameW(h, class.as_mut_ptr(), 64) as usize;
            let shell = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "#32768"].contains(&String::from_utf16_lossy(&class[..n]).as_str());
            if hidden != 0 || shell || pid == HOST.load(SeqCst) || pid == std::process::id() { continue }
            let now = Instant::now();
            if !again(tried.entry(h as usize).or_insert((0, now)), now) { continue }
            let mut m: MONITORINFO = zeroed();
            m.cbSize = size_of::<MONITORINFO>() as u32;
            // The main monitor is always PC 1's.
            GetMonitorInfoW(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY), &mut m);
            bring(h, r, other, (m.rcMonitor, m.rcWork));
        }
    }
}
unsafe fn bring(h: HWND, r: RECT, other: RECT, to: (RECT, RECT)) {
    unsafe {
        if IsZoomed(h) == 0 {
            let t = home(r, other, to);
            SetWindowPos(h, std::ptr::null_mut(), t.left, t.top, t.right - t.left, t.bottom - t.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            return;
        }
        // A maximized window belongs to the monitor its normal place is on.
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..zeroed() };
        if GetWindowPlacement(h, &mut p) == 0 { return }
        p.rcNormalPosition = if cut(p.rcNormalPosition, other).is_some() { home(p.rcNormalPosition, other, (to.1, to.1)) } else { p.rcNormalPosition };
        p.flags = WPF_ASYNCWINDOWPLACEMENT;
        for show in [SW_SHOWNOACTIVATE, SW_SHOWMAXIMIZED] { p.showCmd = show as u32; SetWindowPlacement(h, &p); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const OWN: Rect = (0, 0, 1920, 1080);
    const OTHER: Rect = (-1920, 1080, 1920, 1080);
    fn t(r: RECT) -> [i32; 4] { [r.left, r.top, r.right, r.bottom] }
    #[test]
    fn decisions() {
        let (own, other) = (rect(OWN), rect(OTHER));
        assert_eq!(t(limits(rect((-1920, 0, 3840, 2160)), own)), t(own));
        assert_eq!(t(limits(rect((100, 100, 800, 600)), own)), [100, 100, 900, 700]); // a game's
        assert_eq!(t(limits(rect(OTHER), own)), t(own));
        assert!(lost(rect((-1500, 1200, 800, 600)), own, other) && lost(rect((-790, 1000, 800, 600)), own, other));
        assert!(!lost(rect((100, 100, 800, 600)), own, other) && !lost(rect((-32000, -32000, 160, 28)), own, other) && !lost(rect((-300, 700, 800, 600)), own, other));
        let (full, work) = (own, rect((0, 0, 1920, 1032)));
        assert_eq!(t(home(rect((-1820, 1180, 800, 600)), other, (full, work))), [100, 100, 900, 700]);
        assert_eq!(t(home(rect((-300, 2000, 800, 600)), other, (full, work))), [1120, 432, 1920, 1032]);
        assert_eq!(t(home(rect((-1900, 1100, 5000, 900)), other, (full, work))), [0, 20, 1920, 920]);
        assert_eq!(t(home(other, other, (full, work))), t(full));
        let (at, mut tries) = (Instant::now(), (0, Instant::now()));
        let mut go = |s| again(&mut tries, at + Duration::from_secs(s));
        assert_eq!([go(0), go(1), go(2), go(3), go(12), go(13)], [true, true, true, false, false, true]);
    }
    /// On this machine's real desktop, for a second: limits the pointer to half of the main monitor, then lifts that again.
    #[test]
    #[ignore]
    fn on_this_desktop() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let mut before = POINT { x: 0, y: 0 };
            GetCursorPos(&mut before);
            let (own, other) = ((0, 0, 960, 1080), (90000, 0, 960, 1080)); // no window is there
            let mut f = Fence::default();
            f.keep(Some((own, other)), 0);
            std::thread::sleep(Duration::from_millis(100));
            let mut p = POINT { x: 0, y: 0 };
            for to in [(1800, 500), (-500, 500), (5000, 5000)] {
                SetCursorPos(to.0, to.1);
                GetCursorPos(&mut p);
                println!("asked {to:?}, got {},{}", p.x, p.y);
                assert!(p.x < 960);
            }
            // Raw movement, as from a mouse, also after someone else lifted the limits.
            for _ in 0..3 {
                ClipCursor(null());
                std::thread::sleep(Duration::from_millis(40));
                let mut i: INPUT = zeroed();
                i.r#type = INPUT_MOUSE;
                i.Anonymous.mi = MOUSEINPUT { dx: 3000, dy: 0, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE, time: 0, dwExtraInfo: 0 };
                SendInput(1, &i, size_of::<INPUT>() as i32);
                std::thread::sleep(Duration::from_millis(20));
                GetCursorPos(&mut p);
                println!("after a push to the right: {},{}", p.x, p.y);
                assert!(p.x < 960);
            }
            f.keep(None, 0);
            let mut c: RECT = zeroed();
            GetClipCursor(&mut c);
            assert!(c.right > 960, "the limits are gone afterwards");
            SetCursorPos(before.x, before.y);
        }
    }
}
