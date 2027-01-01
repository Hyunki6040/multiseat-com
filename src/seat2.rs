//! Second user desktop: a Windows child session (public WTS API) shown full screen through the inbox RDP control.
use std::{ffi::c_void, mem::zeroed, ptr::{null, null_mut}};
use windows_sys::{core::GUID, w, Win32::{
    Foundation::*,
    Security::Credentials::*,
    System::{LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW}, Memory::{PAGE_READWRITE, VirtualProtect}, RemoteDesktop::*, Threading::GetCurrentProcessId},
    UI::{HiDpi::*, Input::KeyboardAndMouse::EnableWindow, Shell::ShellExecuteW, WindowsAndMessaging::*},
}};
use super::{config, devices, lang, wide};

const IID_DISPATCH: GUID = GUID::from_u128(0x00020400_0000_0000_c000_000000000046);
const IID_EXT_SETTINGS: GUID = GUID::from_u128(0x302d8188_0052_4807_806a_362b628f9ac5);
const IID_NON_SCRIPTABLE: GUID = GUID::from_u128(0x2f079c4c_87b2_4afd_97ab_20cdb43038ae);
/// Posted to the host window by `input::Pc2`: wparam = scan code | 0x100 for E0 keys, lparam = 1 for down.
/// One message with 0x200 (E1), 0x21D, is the whole Pause key; its second half 0x45 is added here.
pub const WM_PC2_KEY: u32 = WM_APP + 1;
const RDP_CONTROL: &str = "{8B918B82-7985-4C24-89DF-C33AD2BBFBCD}";
const CRED_TARGET: &str = "multiseat-com/seat2";
const VT_I4: u16 = 3;
const VT_BSTR: u16 = 8;
const VT_DISPATCH: u16 = 9;
const VT_BOOL: u16 = 11;

/// Layout-compatible VARIANT for the four types used here.
#[repr(C)]
#[derive(Clone, Copy)]
struct Var { vt: u16, pad: [u16; 3], val: u64, hi: u64 }
impl Var {
    const EMPTY: Var = Var { vt: 0, pad: [0; 3], val: 0, hi: 0 };
    fn i4(v: i32) -> Self { Var { vt: VT_I4, val: v as u32 as u64, ..Self::EMPTY } }
    fn bool(v: bool) -> Self { Var { vt: VT_BOOL, val: if v { 0xFFFF } else { 0 }, ..Self::EMPTY } }
}
#[repr(C)]
struct Params { args: *mut Var, named: *const i32, n: u32, n_named: u32 }

/// Owned COM pointer; methods are called by vtable slot.
struct Com(*mut c_void);
impl Drop for Com { fn drop(&mut self) { unsafe { let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(self.slot(2)); f(self.0); } } }
impl Com {
    unsafe fn slot(&self, i: usize) -> *const c_void { unsafe { *(*(self.0 as *const *const *const c_void)).add(i) } }
    fn query(&self, iid: &GUID) -> Result<Com, String> {
        let mut p = null_mut();
        let hr = unsafe { let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 = std::mem::transmute(self.slot(0)); f(self.0, iid, &mut p) };
        if hr < 0 { Err(format!("QueryInterface 0x{hr:08X}")) } else { Ok(Com(p)) }
    }
    /// IDispatch::Invoke by name; flag 1 = method, 2 = get, 4 = put.
    fn call(&self, name: &str, flag: u16, arg: Option<Var>) -> Result<Var, String> {
        let (w, mut id, mut out, iid) = (wide(name), 0i32, Var::EMPTY, unsafe { zeroed::<GUID>() });
        let mut args = arg;
        let put = -3i32; // DISPID_PROPERTYPUT
        let is_put = flag == 4;
        let mut p = Params { args: args.as_mut().map_or(null_mut(), |a| a), named: if is_put { &put } else { null() }, n: arg.is_some() as u32, n_named: is_put as u32 };
        let hr = unsafe {
            let ids: unsafe extern "system" fn(*mut c_void, *const GUID, *const *const u16, u32, u32, *mut i32) -> i32 = std::mem::transmute(self.slot(5));
            let hr = ids(self.0, &iid, &w.as_ptr(), 1, 0, &mut id);
            if hr < 0 { return Err(format!("{name}: unknown member 0x{hr:08X}")); }
            let inv: unsafe extern "system" fn(*mut c_void, i32, *const GUID, u32, u16, *mut Params, *mut Var, *mut c_void, *mut u32) -> i32 = std::mem::transmute(self.slot(6));
            inv(self.0, id, &iid, 0, flag, &mut p, &mut out, null_mut(), null_mut())
        };
        if hr < 0 { Err(format!("{name}: 0x{hr:08X}")) } else { Ok(out) }
    }
    fn put(&self, name: &str, v: Var) -> Result<(), String> { self.call(name, 4, Some(v)).map(|_| ()) }
    fn put_str(&self, name: &str, s: &str) -> Result<(), String> {
        let b = unsafe { SysAllocString(wide(s).as_ptr()) };
        let r = self.put(name, Var { vt: VT_BSTR, val: b as u64, ..Var::EMPTY });
        unsafe { SysFreeString(b) };
        r
    }
}

pub fn child_session() -> Option<u32> {
    let mut id = 0;
    (unsafe { WTSGetChildSessionId(&mut id) } != 0 && id != u32::MAX).then_some(id)
}
pub fn child_sessions_enabled() -> bool {
    let mut on = 0;
    unsafe { WTSIsChildSessionsEnabled(&mut on) != 0 && on != 0 }
}
/// Other sessions `account` is still signed in to, besides PC 2 and the one at the PC. Most programs run only once per person: those that
/// are open there cannot open in PC 2, or hang.
pub fn leftovers(account: &str) -> Vec<u32> {
    let account = account.rsplit('\\').next().unwrap_or("");
    let (mut list, mut n, mut own) = (null_mut(), 0, 0);
    unsafe {
        ProcessIdToSessionId(GetCurrentProcessId(), &mut own);
        if account.is_empty() || WTSEnumerateSessionsW(null_mut(), 0, 1, &mut list, &mut n) == 0 { return vec![] }
        let ids: Vec<u32> = std::slice::from_raw_parts(list, n as usize).iter().map(|s| s.SessionId).collect();
        WTSFreeMemory(list.cast());
        let skip = [Some(own), child_session(), Some(WTSGetActiveConsoleSessionId())];
        ids.into_iter().filter(|&id| !skip.contains(&Some(id)) && user_of(id).is_some_and(|u| u.eq_ignore_ascii_case(account))).collect()
    }
}
fn user_of(session: u32) -> Option<String> {
    let (mut p, mut n) = (null_mut(), 0);
    unsafe {
        if WTSQuerySessionInformationW(null_mut(), session, WTSUserName, &mut p, &mut n) == 0 { return None }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, (n as usize / 2).saturating_sub(1)));
        WTSFreeMemory(p.cast());
        Some(s)
    }
}
/// Ends these sessions with everything open in them. Where Windows wants an administrator for that, its own prompt asks for one.
pub fn sign_out(sessions: &[u32]) -> Result<(), String> {
    for &s in sessions {
        if unsafe { WTSLogoffSession(null_mut(), s, 0) } != 0 { continue }
        let e = std::io::Error::last_os_error();
        // Values up to 32 are errors.
        let asked = e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) && unsafe { ShellExecuteW(null_mut(), w!("runas"), w!(r"C:\Windows\System32\logoff.exe"), wide(&s.to_string()).as_ptr(), null(), SW_HIDE) } as usize > 32;
        if !asked { return Err(e.to_string()) }
    }
    Ok(())
}
/// Needs administrator rights.
pub fn enable_child_sessions(on: bool) -> Result<(), String> {
    if unsafe { WTSEnableChildSessions(on as BOOL) } == 0 { Err(std::io::Error::last_os_error().to_string()) } else { Ok(()) }
}

/// Asks with the Windows credential dialog and stores the answer in Credential Manager. Ok(false) = cancelled.
pub fn ask_credentials(owner: HWND) -> Result<bool, String> {
    let (title, text) = (wide(&lang::tr("PC 2 user")), wide(&lang::tr("Enter the Windows account and password that PC 2 signs in with. A PIN does not work here.")));
    let info = CREDUI_INFOW { cbSize: size_of::<CREDUI_INFOW>() as u32, hwndParent: owner, pszMessageText: text.as_ptr(), pszCaptionText: title.as_ptr(), hbmBanner: null_mut() };
    let (mut pkg, mut blob, mut len, mut save) = (0u32, null_mut::<c_void>(), 0u32, 0);
    let rc = unsafe { CredUIPromptForWindowsCredentialsW(&info, 0, &mut pkg, null(), 0, &mut blob, &mut len, &mut save, CREDUIWIN_GENERIC) };
    if rc == ERROR_CANCELLED { return Ok(false) }
    if rc != 0 { return Err(format!("CredUIPromptForWindowsCredentials: {rc}")) }
    let (mut user, mut dom, mut pass) = ([0u16; 514], [0u16; 338], [0u16; 257]);
    let (mut un, mut dn, mut pn) = (514u32, 338u32, 257u32);
    let r = unsafe {
        let ok = CredUnPackAuthenticationBufferW(CRED_PACK_PROTECTED_CREDENTIALS, blob, len, user.as_mut_ptr(), &mut un, dom.as_mut_ptr(), &mut dn, pass.as_mut_ptr(), &mut pn);
        let r = if ok == 0 { Err(std::io::Error::last_os_error().to_string()) } else {
            let target = wide(CRED_TARGET);
            let n = pass.iter().position(|&c| c == 0).unwrap_or(0);
            let c = CREDENTIALW { Type: CRED_TYPE_GENERIC, TargetName: target.as_ptr() as _, CredentialBlobSize: n as u32 * 2, CredentialBlob: pass.as_mut_ptr().cast(),
                Persist: CRED_PERSIST_LOCAL_MACHINE, UserName: user.as_mut_ptr(), ..zeroed() };
            if CredWriteW(&c, 0) == 0 { Err(std::io::Error::last_os_error().to_string()) } else { Ok(true) }
        };
        std::ptr::write_bytes(blob as *mut u8, 0, len as usize);
        windows_sys::Win32::System::Com::CoTaskMemFree(blob);
        r
    };
    wipe(&mut pass);
    r
}
fn wipe(b: &mut [u16]) { for c in b { unsafe { std::ptr::write_volatile(c, 0) } } }

/// Stored (user, password), if any.
fn credentials() -> Option<(String, Vec<u16>)> {
    let mut p: *mut CREDENTIALW = null_mut();
    unsafe {
        if CredReadW(wide(CRED_TARGET).as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 { return None }
        let c = &*p;
        let mut n = 0; while *c.UserName.add(n) != 0 { n += 1 }
        let user = String::from_utf16_lossy(std::slice::from_raw_parts(c.UserName, n));
        let pass = std::slice::from_raw_parts(c.CredentialBlob as *const u16, c.CredentialBlobSize as usize / 2).to_vec();
        CredFree(p.cast());
        Some((user, pass))
    }
}
pub fn stored_user() -> Option<String> { credentials().map(|(u, mut p)| { wipe(&mut p); u }) }

/// One SendKeys call: (key up flags, key data). Key data is the high word of WM_KEYDOWN's lparam, where the RDP control
/// also takes 0x200 as "E1". Shift, Ctrl, Alt, Win are repeated in each call, because SendKeys drops them between calls.
fn key_data(mods: &mut Vec<i32>, code: i32, down: bool) -> (Vec<i16>, Vec<i32>) {
    mods.retain(|&c| c != code);
    let (mut up, mut codes) = (vec![0; mods.len()], mods.clone());
    for c in if code & 0x200 != 0 { vec![0x21D, 0x45] } else { vec![code] } { up.push(if down { 0 } else { -1 }); codes.push(c) }
    if down && code & 0x200 == 0 && (matches!(code & 0xFF, 0x2A | 0x36 | 0x1D | 0x38) || matches!(code, 0x15B | 0x15C)) { mods.push(code) }
    (up, codes)
}

/// What of PC 1 is shared with PC 2: the clipboard if wanted, nothing else. Sound stays as the control has it (0 = played here), `audio` relies on it.
fn sharing(adv: &Com, clipboard: bool) -> Result<(), String> {
    // On unless switched off.
    adv.put("RedirectClipboard", Var::bool(clipboard))?;
    // Off already, but a default may change with Windows.
    for name in ["RedirectDrives", "RedirectPrinters", "RedirectPorts", "RedirectSmartCards", "RedirectDevices", "RedirectPOSDevices"] { adv.put(name, Var::bool(false))? }
    Ok(())
}
/// Keeps PC 2's screen on its monitor, also when Windows moves that. While the monitor is gone Windows would push the window onto PC 1's: hidden then.
unsafe fn follow(win: HWND, monitor: &str, (w, h): (i32, i32)) {
    unsafe {
        if monitor.is_empty() { SetWindowPos(win, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); return }
        // The taskbar puts itself on top again whenever it likes. The pointer is owned by this window, so it stays above.
        match devices::monitors().into_iter().find(|m| m.id == monitor && (m.rect.2, m.rect.3) == (w, h)) {
            Some(m) => { SetWindowPos(win, HWND_TOPMOST, m.rect.0, m.rect.1, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW); ShowOwnedPopups(win, TRUE) }
            None => { ShowOwnedPopups(win, FALSE); ShowWindow(win, SW_HIDE) }
        };
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Not half a second later: until then PC 2's screen may cover PC 1's.
    if m == WM_DISPLAYCHANGE { unsafe { PostMessageW(h, WM_TIMER, 2, 0) }; }
    if m == WM_DESTROY { unsafe { PostQuitMessage(0) }; return 0 }
    unsafe { DefWindowProcW(h, m, w, l) }
}

unsafe extern "system" fn stay(_: i32, _: i32) -> BOOL { TRUE }
/// When PC 2's pointer moves, the RDP control moves the pointer of the desktop it is shown on after it. That one is PC 1's, so the
/// control's import of SetCursorPos leads to `stay`, in this process only.
unsafe fn hold_cursor(module: HMODULE) -> bool {
    unsafe {
        let b = module as *const u8;
        if b.is_null() { return false }
        let at = |rva: u32| b.add(rva as usize);
        let nt = at((b.add(0x3C) as *const u32).read_unaligned());
        // Directory 1 of the 64-bit optional header: 20 bytes per imported dll, names at 0, addresses at 16.
        let mut d = at((nt.add(24 + 112 + 8) as *const u32).read_unaligned()) as *const [u32; 5];
        while (*d)[4] != 0 {
            let (mut name, mut slot) = (at((*d)[0]) as *const u64, at((*d)[4]) as *mut usize);
            while *name != 0 {
                if *name >> 63 == 0 && std::ffi::CStr::from_ptr(at(*name as u32 + 2).cast()) == c"SetCursorPos" {
                    let mut old = 0;
                    if VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) == 0 { return false }
                    *slot = stay as *const () as usize;
                    VirtualProtect(slot.cast(), 8, old, &mut old);
                    return true;
                }
                (name, slot) = (name.add(1), slot.add(1));
            }
            d = d.add(1);
        }
        false
    }
}

/// Shows the second desktop in `rect` until it disconnects or the window closes. `on_up` runs once the session exists.
pub fn host(rect: RECT, mut on_up: impl FnMut(u32, HWND)) -> Result<(), String> {
    if !child_sessions_enabled() { return Err("Child sessions are off. Press 'Install service' first.".into()) }
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    // Empty for the small test window, which stays where it is.
    let monitor = devices::monitors().into_iter().find(|m| m.rect == (rect.left, rect.top, w, h)).map_or(String::new(), |m| m.id);
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hr = windows_sys::Win32::System::Ole::OleInitialize(null());
        if hr < 0 { return Err(format!("OleInitialize 0x{hr:08X}")) }
        // atl.dll ships with Windows and hosts an ActiveX control in a plain window.
        let atl = LoadLibraryW(wide("atl.dll").as_ptr());
        let get = |n: &[u8]| GetProcAddress(atl, n.as_ptr()).ok_or("atl.dll export missing");
        let init: unsafe extern "system" fn() -> BOOL = std::mem::transmute(get(b"AtlAxWinInit\0")?);
        let control: unsafe extern "system" fn(HWND, *mut *mut c_void) -> i32 = std::mem::transmute(get(b"AtlAxGetControl\0")?);
        if init() == 0 { return Err("AtlAxWinInit failed".into()) }
        let (inst, class) = (GetModuleHandleW(null()), wide("multiseat-comPc2"));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst, lpszClassName: class.as_ptr(), ..zeroed() });
        // TOPMOST: PC 1's taskbar and windows on this monitor must not cover it.
        // NOACTIVATE: PC 1 must never lose keyboard focus to PC 2's screen.
        let win = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST, class.as_ptr(), wide("PC 2").as_ptr(), WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN, rect.left, rect.top, w, h, null_mut(), null_mut(), inst, null());
        let ax = CreateWindowExW(0, wide("AtlAxWin").as_ptr(), wide(RDP_CONTROL).as_ptr(), WS_CHILD | WS_VISIBLE, 0, 0, w, h, win, null_mut(), inst, null());
        let mut unk = null_mut();
        if ax.is_null() || control(ax, &mut unk) < 0 || unk.is_null() { return Err("RDP control not available".into()) }
        // PC 1's pointer and keys never enter PC 2: a disabled window gets no real input, only what `input` posts to it.
        EnableWindow(win, FALSE);
        if !hold_cursor(GetModuleHandleW(wide("mstscax.dll").as_ptr())) { eprintln!("SetCursorPos not found in mstscax.dll") }
        let rdp = Com(unk).query(&IID_DISPATCH)?;
        rdp.put("DesktopWidth", Var::i4(w))?;
        rdp.put("DesktopHeight", Var::i4(h))?;
        rdp.put_str("Server", "localhost")?;
        let adv = rdp.call("AdvancedSettings9", 2, None)?;
        if adv.vt != VT_DISPATCH { return Err("AdvancedSettings9 missing".into()) }
        let adv = Com(adv.val as *mut c_void);
        adv.put("EnableCredSspSupport", Var::bool(true))?;
        sharing(&adv, config::Config::load().clipboard)?;
        // PC 1 may be typing right now.
        let _ = adv.put("GrabFocusOnConnect", Var::bool(false));
        if let Some((user, mut pass)) = credentials() {
            rdp.put_str("UserName", &user)?;
            pass.push(0);
            let b = SysAllocString(pass.as_ptr());
            let r = adv.put("ClearTextPassword", Var { vt: VT_BSTR, val: b as u64, ..Var::EMPTY });
            wipe(std::slice::from_raw_parts_mut(b as *mut u16, pass.len()));
            SysFreeString(b);
            wipe(&mut pass);
            r?;
        }
        let ext = rdp.query(&IID_EXT_SETTINGS)?;
        let (name, mut yes) = (SysAllocString(wide("ConnectToChildSession").as_ptr()), Var::bool(true));
        let put: unsafe extern "system" fn(*mut c_void, *const u16, *mut Var) -> i32 = std::mem::transmute(ext.slot(3));
        let hr = put(ext.0, name, &mut yes);
        SysFreeString(name);
        if hr < 0 { return Err(format!("ConnectToChildSession 0x{hr:08X}")) }
        rdp.call("Connect", 1, None)?;
        let keys = rdp.query(&IID_NON_SCRIPTABLE)?;
        // IMsRdpClientNonScriptable::SendKeys: needs no focus and keeps its own modifier state, unlike posted WM_KEYDOWN.
        let send: unsafe extern "system" fn(*mut c_void, i32, *const i16, *const i32) -> i32 = std::mem::transmute(keys.slot(14));
        SetTimer(win, 1, 500, None);
        let (mut msg, mut ticks, mut up): (MSG, u32, bool) = (zeroed(), 0, false);
        let mut mods: Vec<i32> = vec![];
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_TIMER && msg.hwnd == win {
                ticks += (msg.wParam == 1) as u32;
                follow(win, &monitor, (w, h));
                let state = rdp.call("Connected", 2, None)?.val as i16; // 0 = not connected, 1 = connected, 2 = connecting
                if !up && state == 1 && let Some(id) = child_session() { up = true; on_up(id, win); }
                if state == 0 && ticks > 4 {
                    let why = rdp.call("ExtendedDisconnectReason", 2, None).map_or(0, |v| v.val as i32);
                    DestroyWindow(win);
                    // 11 = disconnected, 12 = signed out: PC 2's user did that.
                    return if up && matches!(why, 11 | 12) { Ok(()) } else { Err(format!("PC 2 {} (reason code {why})", if up { "was disconnected" } else { "could not connect" })) };
                }
            }
            if msg.message == WM_PC2_KEY && msg.hwnd == win {
                let (up, codes) = key_data(&mut mods, msg.wParam as i32, msg.lParam != 0);
                let hr = send(keys.0, codes.len() as i32, up.as_ptr(), codes.as_ptr());
                if hr < 0 { eprintln!("SendKeys 0x{hr:08X} {up:?} {codes:X?}") }
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Asked to finish (WM_QUIT): leave the session properly.
        let _ = rdp.call("Disconnect", 1, None);
        DestroyWindow(win);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn nobody_is_left_over() {
        assert!(super::leftovers("").is_empty() && super::leftovers("no such user here").is_empty());
        // The session this runs in is never one of them.
        let (me, mut own) = (std::env::var("USERNAME").unwrap(), 0);
        unsafe { super::ProcessIdToSessionId(super::GetCurrentProcessId(), &mut own) };
        assert!(super::user_of(own).is_some_and(|u| u.eq_ignore_ascii_case(&me)) && !super::leftovers(&format!("PC\\{me}")).contains(&own));
    }
    /// Reads only: who PC 2's stored account is still signed in as.
    #[test]
    #[ignore]
    fn live_leftovers() { println!("{:?}", super::leftovers(&super::stored_user().unwrap())) }
    #[test]
    fn the_rdp_control_cannot_move_the_pointer() {
        unsafe {
            let m = super::LoadLibraryW(super::wide("mstscax.dll").as_ptr());
            assert!(!m.is_null() && super::hold_cursor(m) && !super::hold_cursor(std::ptr::null_mut()));
        }
    }
    /// On a control of its own that never connects.
    #[test]
    fn nothing_shared_unless_wanted() {
        use super::*;
        unsafe {
            windows_sys::Win32::System::Ole::OleInitialize(null());
            let mut p = null_mut();
            let hr = windows_sys::Win32::System::Com::CoCreateInstance(&GUID::from_u128(0x8B918B82_7985_4C24_89DF_C33AD2BBFBCD), null_mut(), 1, &IID_DISPATCH, &mut p);
            assert!(hr >= 0, "0x{hr:08X}");
            let rdp = Com(p);
            let adv = Com(rdp.call("AdvancedSettings9", 2, None).unwrap().val as *mut c_void);
            let get = |n: &str| adv.call(n, 2, None).unwrap().val as u16 != 0;
            assert!(get("RedirectClipboard"), "Windows' default changed");
            for on in [false, true] {
                sharing(&adv, on).unwrap();
                assert_eq!(get("RedirectClipboard"), on);
                for n in ["RedirectDrives", "RedirectPrinters", "RedirectPorts", "RedirectSmartCards", "RedirectDevices", "RedirectPOSDevices"] { assert!(!get(n), "{n}") }
            }
            adv.put("GrabFocusOnConnect", Var::bool(false)).unwrap();
            assert_eq!(adv.call("AudioRedirectionMode", 2, None).unwrap().val as u32, 0);
        }
    }
    #[test]
    fn sendkeys_arguments() {
        use super::key_data as keys;
        let mut m = vec![];
        assert_eq!(keys(&mut m, 0x11D, true), (vec![0], vec![0x11D]));
        assert_eq!(keys(&mut m, 0x21D, true), (vec![0, 0, 0], vec![0x11D, 0x21D, 0x45])); // Pause is not a held Ctrl
        assert_eq!(keys(&mut m, 0x21D, false), (vec![0, -1, -1], vec![0x11D, 0x21D, 0x45]));
        assert_eq!(keys(&mut m, 0x11D, false), (vec![-1], vec![0x11D]));
        assert_eq!(keys(&mut m, 0x1E, true), (vec![0], vec![0x1E]));
    }
}
