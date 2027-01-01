//! Delivers one user's keyboard/mouse to PC 2's screen without ever taking focus from PC 1.
use std::{mem::{size_of, zeroed}, ptr::{null, null_mut}, sync::{Arc, Mutex}};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*};
use super::wide;

/// scan = PS/2 set 1 code, e0 = with that prefix. Pause (E1 1D 45) is written as 0x45 with e0, which no real key has; buttons bit0 = left, 1 = right, 2 = middle, 3/4 = X1/X2.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ev { Key { scan: u8, e0: bool, down: bool }, Mouse { dx: i16, dy: i16, wheel: i8, buttons: u8 } }

/// Keys pressed since the input path last changed, with whether they are still down.
/// Windows silently drops a key-up sent by the agent when an elevated window has just come to the front, so a path change
/// must release all of them again, not only those believed to be down. A stuck Win key turns typing into shortcuts.
#[derive(Default)]
struct Used(Vec<(u8, bool, bool)>);
impl Used {
    fn note(&mut self, ev: Ev) {
        if let Ev::Key { scan, e0, down } = ev {
            match self.0.iter_mut().find(|k| (k.0, k.1) == (scan, e0)) { Some(k) => k.2 = down, None => self.0.push((scan, e0, down)) }
        }
    }
    /// (keys to release, held modifiers to press again on the new path)
    fn switch(&mut self) -> (Vec<(u8, bool)>, Vec<Ev>) {
        let up = self.0.iter().map(|k| (k.0, k.1)).collect();
        self.0.retain(|&(s, e, down)| down && (matches!(s, 0x1D | 0x38) || !e && matches!(s, 0x2A | 0x36) || e && matches!(s, 0x5B | 0x5C)));
        (up, self.0.iter().map(|&(scan, e0, _)| Ev::Key { scan, e0, down: true }).collect())
    }
}

/// Wires PC 2's keyboards and mice to its screen. Call on the thread that pumps messages for `top`.
pub fn start(top: HWND, rect: RECT, account: &str) -> Result<(), String> {
    let mut p = Pc2::new(top, rect, account)?;
    std::thread::spawn(move || super::usb::pump(super::usb::read_all(super::config::mark_active), |e| p.feed(e)));
    Ok(())
}

/// Top left corner of PC 2's screen, which follows its monitor when Windows moves that. None while it is hidden.
fn origin(top: HWND) -> Option<(i32, i32)> {
    let mut r: RECT = unsafe { zeroed() };
    (unsafe { IsWindowVisible(top) != 0 && GetWindowRect(top, &mut r) != 0 }).then_some((r.left, r.top))
}
/// Puts the pointer's centre on this place of PC 2's screen.
fn place(pointer: HWND, top: HWND, (x, y): (i32, i32), show: bool) {
    let (at, show) = origin(top).map_or(((0, 0), false), |o| (o, show));
    unsafe { SetWindowPos(pointer, HWND_TOPMOST, at.0 + x - 32, at.1 + y - 32, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | if show { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW }) };
}

/// Handles are kept as usize so device reader threads can own this.
pub struct Pc2 { top: usize, target: usize, pointer: usize, rect: RECT, pos: Arc<Mutex<(i32, i32)>>, buttons: u8, used: Used, link: Arc<Mutex<super::agent::Link>> }

/// (down message, up message, wparam high word) per button bit.
const BUTTONS: [(u32, u32, usize); 5] = [(WM_LBUTTONDOWN, WM_LBUTTONUP, 0), (WM_RBUTTONDOWN, WM_RBUTTONUP, 0), (WM_MBUTTONDOWN, WM_MBUTTONUP, 0), (WM_XBUTTONDOWN, WM_XBUTTONUP, 1), (WM_XBUTTONDOWN, WM_XBUTTONUP, 2)];
/// MK_* flags for a button mask.
fn mk(b: u8) -> usize { [1usize, 2, 0x10, 0x20, 0x40].iter().enumerate().filter(|(i, _)| b >> i & 1 != 0).map(|(_, f)| f).sum() }

unsafe extern "system" fn find_input(h: HWND, out: LPARAM) -> BOOL {
    let mut name = [0u16; 32];
    let n = unsafe { GetClassNameW(h, name.as_mut_ptr(), 32) } as usize;
    if String::from_utf16_lossy(&name[..n]) == "IHWindowClass" { unsafe { *(out as *mut usize) = h as usize }; return FALSE }
    TRUE
}

unsafe extern "system" fn pointer_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_SHAPE { draw(h, w); return 0 }
        DefWindowProcW(h, m, w, l)
    }
}
/// wparam = shape code of `agent`.
const WM_SHAPE: u32 = WM_APP;
/// A cursor as it came out on black and on white, as one picture with transparency (premultiplied, as Windows wants it).
/// Pixels that invert what is under them cannot be shown that way: they become black with a white edge.
fn compose(black: &[u32], white: &[u32]) -> Vec<u32> {
    let inverts = |i: usize| (0..3).any(|c| black[i].to_le_bytes()[c] > white[i].to_le_bytes()[c]);
    (0..64 * 64).map(|i| {
        if inverts(i) { return 0xFF00_0000 }
        let (b, w) = (black[i].to_le_bytes(), white[i].to_le_bytes());
        let alpha = (0..3).map(|c| 255 - (w[c] - b[c])).max().unwrap();
        let (x, y) = (i % 64, i / 64);
        let edge = || (y.max(1) - 1..=(y + 1).min(63)).any(|v| (x.max(1) - 1..=(x + 1).min(63)).any(|u| inverts(v * 64 + u)));
        if alpha == 0 && edge() { 0xFFFF_FFFF } else { black[i] & 0xFF_FFFF | (alpha as u32) << 24 }
    }).collect()
}
/// Runs `f` on a picture of 64 x 64 that holds this shape with its hot spot in the centre, so that every shape can be aligned.
fn picture<R>(shape: usize, f: impl FnOnce(HDC, &[u32]) -> R) -> Option<R> {
    unsafe {
        let cur = LoadCursorW(null_mut(), shape.checked_sub(2).and_then(|i| super::agent::CURSORS.get(i)).copied().unwrap_or(IDC_ARROW));
        let (mut ii, mut bi, mut bits): (ICONINFO, BITMAPINFO, _) = (zeroed(), zeroed(), null_mut());
        GetIconInfo(cur, &mut ii);
        DeleteObject(ii.hbmMask);
        DeleteObject(ii.hbmColor);
        bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: 64, biHeight: -64, biPlanes: 1, biBitCount: 32, ..zeroed() };
        let dc = CreateCompatibleDC(null_mut());
        let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let out = (!bmp.is_null()).then(|| {
            let old = SelectObject(dc, bmp);
            let px = std::slice::from_raw_parts_mut(bits as *mut u32, 64 * 64);
            let [black, white] = [0, 0xFF_FFFF].map(|back| {
                px.fill(back);
                DrawIconEx(dc, 32 - ii.xHotspot as i32, 32 - ii.yHotspot as i32, cur, 0, 0, 0, null_mut(), DI_NORMAL);
                GdiFlush();
                px.to_vec()
            });
            px.copy_from_slice(&compose(&black, &white));
            let r = f(dc, px);
            SelectObject(dc, old);
            r
        });
        DeleteObject(bmp);
        DeleteDC(dc);
        out
    }
}
fn draw(pointer: HWND, shape: usize) {
    let mix = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    picture(shape, |dc, _| unsafe { UpdateLayeredWindow(pointer, null_mut(), null(), &SIZE { cx: 64, cy: 64 }, dc, &POINT { x: 0, y: 0 }, 0, &mix, ULW_ALPHA) });
}

/// What `WM_PC2_KEY` wants: 0x100 = E0, 0x200 = E1.
fn rdp_code(scan: u8, e0: bool) -> WPARAM { if (scan, e0) == (0x45, true) { 0x21D } else { scan as WPARAM | (e0 as WPARAM) << 8 } }

impl Pc2 {
    /// Call on the thread that pumps messages for `top` (the pointer overlay lives there).
    pub fn new(top: HWND, rect: RECT, account: &str) -> Result<Self, String> {
        let class = wide("multiseat-comPointer");
        // Windows draws only PC 1's cursor, so PC 2 gets its own: a click-through overlay with real transparency.
        let pointer = unsafe {
            let inst = GetModuleHandleW(null());
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(pointer_proc), hInstance: inst, lpszClassName: class.as_ptr(), ..zeroed() });
            let p = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP, 0, 0, 64, 64, top, null_mut(), inst, null());
            draw(p, 1);
            p
        };
        let pos = Arc::new(Mutex::new(((rect.right - rect.left) / 2, (rect.bottom - rect.top) / 2)));
        let (px, on, at) = (pointer as usize, top as usize, pos.clone());
        let link = super::agent::listen(account, move |x, y, shape| unsafe {
            *at.lock().unwrap() = (x, y);
            place(px as HWND, on as HWND, (x, y), shape != 0);
            if SetWindowLongPtrW(px as HWND, GWLP_USERDATA, shape as isize) != shape as isize { PostMessageW(px as HWND, WM_SHAPE, shape as WPARAM, 0); }
        })?;
        let s = Self { top: top as usize, target: 0, pointer: pointer as usize, rect, pos, buttons: 0, used: Used::default(), link };
        s.show_pointer();
        Ok(s)
    }
    fn show_pointer(&self) { place(self.pointer as HWND, self.top as HWND, *self.pos.lock().unwrap(), true) }
    fn post(&mut self, m: u32, w: WPARAM, l: LPARAM) {
        unsafe {
            // The control recreates its input window when it reconnects.
            if self.target == 0 || IsWindow(self.target as HWND) == 0 {
                self.target = 0;
                EnumChildWindows(self.top as HWND, Some(find_input), &mut self.target as *mut usize as LPARAM);
            }
            if self.target != 0 { PostMessageW(self.target as HWND, m, w, l); }
        }
    }
    fn rdp_key(&self, scan: u8, e0: bool, down: bool) { unsafe { PostMessageW(self.top as HWND, super::seat2::WM_PC2_KEY, rdp_code(scan, e0), down as LPARAM) }; }
    pub fn feed(&mut self, ev: Ev) {
        let route = super::agent::send(&self.link, ev);
        if route.switched {
            let (up, again) = self.used.switch();
            for (scan, e0) in up { self.rdp_key(scan, e0, false) }
            for m in again { if route.agent { super::agent::send(&self.link, m); } else if let Ev::Key { scan, e0, .. } = m { self.rdp_key(scan, e0, true) } }
        }
        self.used.note(ev);
        if route.agent { if let Ev::Mouse { buttons, .. } = ev { self.buttons = buttons } return }
        // Sign-in, UAC and elevated windows (or no agent yet). Held modifiers do not survive mouse events here.
        match ev {
            Ev::Key { scan, e0, down } => self.rdp_key(scan, e0, down),
            Ev::Mouse { dx, dy, wheel, buttons } => {
                let at = |(x, y): (i32, i32)| ((y as u32) << 16 | (x as u32 & 0xFFFF)) as i32 as LPARAM;
                if (dx, dy) != (0, 0) {
                    let mut p = self.pos.lock().unwrap();
                    *p = super::move_cursor(*p, (dx as i32, dy as i32), (self.rect.right - self.rect.left, self.rect.bottom - self.rect.top));
                    drop(p);
                    self.show_pointer();
                    let to = at(*self.pos.lock().unwrap());
                    self.post(WM_MOUSEMOVE, mk(self.buttons), to);
                }
                let pos = *self.pos.lock().unwrap();
                for (i, &(d, u, hi)) in BUTTONS.iter().enumerate() {
                    if (self.buttons ^ buttons) >> i & 1 != 0 {
                        let down = buttons >> i & 1 != 0;
                        self.buttons ^= 1 << i;
                        self.post(if down { d } else { u }, mk(self.buttons) | hi << 16, at(pos));
                    }
                }
                if wheel != 0 {
                    let o = origin(self.top as HWND).unwrap_or((self.rect.left, self.rect.top));
                    let screen = (o.0 + pos.0, o.1 + pos.1);
                    self.post(WM_MOUSEWHEEL, mk(self.buttons) | ((wheel as i32 * 120) as u16 as usize) << 16, at(screen));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
fn path_change_releases_keys() {
        let k = |scan, e0, down| Ev::Key { scan, e0, down };
        let mut u = Used::default();
        // Win+R, both already released as far as we know; Shift still held; auto-repeat must not add twice.
        for e in [k(0x5B, true, true), k(0x13, false, true), k(0x13, false, false), k(0x5B, true, false), k(0x2A, false, true), k(0x2A, false, true), k(0x1E, false, true)] { u.note(e) }
        let (up, again) = u.switch();
        assert_eq!(up, [(0x5B, true), (0x13, false), (0x2A, false), (0x1E, false)]);
        assert_eq!(again, [k(0x2A, false, true)]);
        u.note(k(0x2A, false, false));
        assert_eq!(u.switch(), (vec![(0x2A, false)], vec![]));
    }
    #[test]
    fn pointer_colours() {
        let px = |b, w| { let (mut black, mut white) = (vec![0u32; 64 * 64], vec![0xFF_FFFFu32; 64 * 64]); (black[650], white[650]) = (b, w); compose(&black, &white) };
        // Half see-through red, and an inverting pixel with its edge.
        assert_eq!(px(0x80_0000, 0xFF_7F7F)[650], 0x8080_0000);
        let inv = px(0xFF_FFFF, 0);
        assert_eq!((inv[650], inv[651], inv[650 - 65], inv[652]), (0xFF00_0000, 0xFFFF_FFFF, 0xFFFF_FFFF, 0));
        // Windows' own shapes, for real: visible, and no colour stronger than its alpha.
        for shape in 1..super::super::agent::CURSORS.len() + 2 {
            let v = picture(shape, |_, p| p.to_vec()).unwrap();
            assert!(v.iter().any(|p| p >> 24 > 200) && v[0] == 0, "{shape}");
            assert!(v.iter().all(|p| { let [b, g, r, a] = p.to_le_bytes(); b <= a && g <= a && r <= a }), "{shape}");
            // Windows' own black is a little blue.
            if shape < 3 { assert!(v.iter().all(|p| { let [b, g, r, _] = p.to_le_bytes(); b.abs_diff(g) < 20 && r.abs_diff(g) < 20 }), "{shape} is not grey") }
        }
    }
    #[test]
    fn button_masks() {
        assert_eq!((rdp_code(0x45, true), rdp_code(0x45, false), rdp_code(0x46, true)), (0x21D, 0x45, 0x146));
        assert_eq!((mk(0b1), mk(0b110), mk(0b11000)), (1, 0x12, 0x60));
    }
}
