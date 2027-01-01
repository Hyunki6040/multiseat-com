//! Takes a USB keyboard/mouse away from Windows by switching its HID interfaces to the inbox WinUSB driver, and reads it for PC 2.
use std::{collections::{HashMap, HashSet}, ffi::c_void, mem::{size_of, zeroed}, os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle}, ptr::{null, null_mut}, sync::{Arc, Mutex, atomic::{AtomicU8, Ordering::Relaxed}, mpsc::{Receiver, RecvTimeoutError, Sender, channel}}, time::{Duration, Instant}};
use windows_sys::{core::GUID, w, Win32::{
    Devices::{DeviceAndDriverInstallation::*, Properties::*, Usb::*},
    Foundation::*,
    Storage::FileSystem::*,
    System::{IO::OVERLAPPED, Registry::*, Threading::*},
}};
use super::{config::{self, Config, Mode}, devices::{self, node, physical}, hid::Parser, input::Ev, wide};

/// Ours alone: only interfaces this program switched carry it.
const GUID_TEXT: &str = "{6F1B1D5E-3C0B-4B0C-9A57-52E1C2A0D7B4}";
const GUID_OURS: GUID = GUID::from_u128(0x6F1B1D5E_3C0B_4B0C_9A57_52E1C2A0D7B4);
const CLASS_USB_DEVICE: GUID = GUID::from_u128(0x88BAE032_5A81_49f0_BC3D_A4FF138216D6);

/// (interface path, instance id) of every present interface that currently belongs to PC 2.
pub fn taken() -> Vec<(String, String)> {
    unsafe {
        let mut n = 0;
        if CM_Get_Device_Interface_List_SizeW(&mut n, &GUID_OURS, null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS || n < 2 { return vec![] }
        let mut b = vec![0u16; n as usize + 512];
        if CM_Get_Device_Interface_ListW(&GUID_OURS, null(), b.as_mut_ptr(), b.len() as u32, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS { return vec![] }
        b.split(|&c| c == 0).take_while(|s| !s.is_empty()).map(|s| { let p = String::from_utf16_lossy(s); let i = devices::instance_of(&p); (p, i) }).collect()
    }
}

/// Property as upper-case text; the strings of a list are separated by NULs.
fn prop(node: u32, key: &DEVPROPKEY) -> String {
    let (mut kind, mut b, mut n) = (0, [0u16; 2048], 4096u32);
    if unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, b.as_mut_ptr().cast(), &mut n, 0) } != CR_SUCCESS { return String::new() }
    String::from_utf16_lossy(&b[..n as usize / 2]).trim_end_matches('\0').to_uppercase()
}
/// Present devices listed by one bus driver ("USB", "HID").
fn present(bus: &str) -> Vec<(String, u32)> {
    let (f, mut n, flags) = (wide(bus), 0u32, CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT);
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut n, f.as_ptr(), flags) != CR_SUCCESS { return vec![] }
        let mut b = vec![0u16; n as usize + 1024];
        if CM_Get_Device_ID_ListW(f.as_ptr(), b.as_mut_ptr(), b.len() as u32, flags) != CR_SUCCESS { return vec![] }
        b.split(|&c| c == 0).take_while(|s| !s.is_empty()).filter_map(|s| { let id = String::from_utf16_lossy(s).to_uppercase(); let n = node(&id)?; Some((id, n)) }).collect()
    }
}
fn needs_restart(node: u32) -> bool {
    let (mut status, mut problem) = (0, 0);
    unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) == CR_SUCCESS && status & DN_NEED_RESTART != 0 }
}
/// Input devices still running the driver they had before a switch, because somebody kept them open. They serve neither user until restarted.
fn stuck() -> Vec<String> {
    present("USB").into_iter().filter(|(_, n)| needs_restart(*n) && half_switched(&prop(*n, &DEVPKEY_Device_CompatibleIds), &prop(*n, &DEVPKEY_Device_Stack), &prop(*n, &DEVPKEY_Device_Service))).map(|x| x.0).collect()
}
/// `service` = the driver on record, `stack` = the running ones.
fn half_switched(compatible: &str, stack: &str, service: &str) -> bool { compatible.contains("CLASS_03") && stack.split('\0').any(|d| d == "\\DRIVER\\WINUSB") != (service == "WINUSB") }

/// Container ids of the devices that should be PC 2's.
fn wanted(c: &Config) -> HashSet<String> { if c.on && c.mode == Mode::Dual { c.pc2.iter().map(|x| x.0.clone()).collect() } else { HashSet::new() } }
/// USB interface nodes to hand over and to give back so that the machine matches the settings. Both empty = done.
pub fn plan(c: &Config) -> (Vec<String>, Vec<String>) {
    let (mut want, devs, held) = (wanted(c), devices::list(), taken());
    // The other user can edit the settings: only keyboards and mice count, not say a headset with media keys.
    want.retain(|w| devs.iter().any(|d| d.id == *w) || held.iter().any(|h| physical(&h.1).is_some_and(|p| p.0 == *w)));
    let ours = |id: &str| physical(id).is_some_and(|p| want.contains(&p.0));
    // Media keys often have an interface of their own, which is in neither the keyboard nor the mouse list.
    let media = present("HID").into_iter().filter(|(id, n)| !want.is_empty() && prop(*n, &DEVPKEY_Device_HardwareIds).contains("HID_DEVICE_UP:000C_U:0001") && ours(id)).map(|x| x.0);
    let mut take: Vec<String> = devs.iter().filter(|d| d.usb && want.contains(&d.id)).flat_map(|d| d.nodes.iter().cloned()).chain(media).filter_map(|n| usb_parent(&n)).collect();
    let mut give: Vec<String> = held.iter().map(|x| x.1.clone()).filter(|i| !ours(i)).collect();
    for id in stuck() { if ours(&id) { take.push(id) } else { give.push(id) } }
    for v in [&mut take, &mut give] { v.sort(); v.dedup() }
    // Nor may they ever take PC 1's last keyboard or mouse.
    let left = |f: fn(&devices::Device) -> bool| devs.iter().any(|d| f(d) && !(d.usb && want.contains(&d.id)));
    if !left(|d| d.keyboard) || !left(|d| d.mouse) { take.clear() }
    (take, give)
}
fn usb_parent(hid: &str) -> Option<String> {
    let mut up = 0;
    let mut b = [0u16; 256];
    unsafe { if CM_Get_Parent(&mut up, node(hid)?, 0) != CR_SUCCESS || CM_Get_Device_IDW(up, b.as_mut_ptr(), 256, 0) != CR_SUCCESS { return None } }
    Some(String::from_utf16_lossy(&b).trim_end_matches('\0').to_uppercase()).filter(|s| s.starts_with("USB\\"))
}

fn last(what: &str) -> String { format!("{what}: {}", std::io::Error::last_os_error()) }
/// Switches one node. `take` = WinUSB, otherwise back to the driver Windows itself ranks best (HID). Needs administrator rights.
fn switch(id: &str, take: bool) -> Result<(), String> {
    unsafe {
        let set = SetupDiCreateDeviceInfoList(null(), null_mut());
        let mut d = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..zeroed() };
        let r = (|| {
            if SetupDiOpenDeviceInfoW(set, wide(id).as_ptr(), null_mut(), 0, &mut d) == 0 { return Err(last("open device")) }
            let key = SetupDiCreateDevRegKeyW(set, &d, DICS_FLAG_GLOBAL, 0, DIREG_DEV, null(), null());
            if key == INVALID_HANDLE_VALUE { return Err(last("device key")) }
            let (name, mut v) = (w!("DeviceInterfaceGUIDs"), wide(GUID_TEXT));
            v.push(0);
            let rc = if take { RegSetValueExW(key, name, 0, REG_MULTI_SZ, v.as_ptr().cast(), v.len() as u32 * 2) } else { RegDeleteValueW(key, name); 0 };
            RegCloseKey(key);
            if rc != 0 { return Err(format!("device key: {rc}")) }
            let mut reboot = 0;
            if !take { return if DiInstallDevice(null_mut(), set, &d, null(), 0, &mut reboot) == 0 { Err(last("restore driver")) } else { restart(set, &mut d, reboot) } }
            // Driver lists are filtered by the device's setup class, and WinUSB lives in another one.
            let (old, class) = (d.ClassGuid, wide(&guid_text(&CLASS_USB_DEVICE)));
            let set_class = |d: &mut SP_DEVINFO_DATA, c: &[u16]| SetupDiSetDeviceRegistryPropertyW(set, d, SPDRP_CLASSGUID, c.as_ptr().cast(), c.len() as u32 * 2) != 0;
            if !set_class(&mut d, &class) { return Err(last("device class")) }
            let done = (|| {
                let mut p = SP_DEVINSTALL_PARAMS_W { cbSize: size_of::<SP_DEVINSTALL_PARAMS_W>() as u32, ..zeroed() };
                if SetupDiGetDeviceInstallParamsW(set, &d, &mut p) == 0 { return Err(last("install params")) }
                p.Flags |= DI_ENUMSINGLEINF;
                p.FlagsEx |= DI_FLAGSEX_ALLOWEXCLUDEDDRVS;
                let inf = format!("{}\\INF\\winusb.inf", std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()));
                for (a, b) in p.DriverPath.iter_mut().zip(wide(&inf)) { *a = b }
                if SetupDiSetDeviceInstallParamsW(set, &d, &p) == 0 || SetupDiBuildDriverInfoList(set, &mut d, SPDIT_CLASSDRIVER) == 0 { return Err(last("driver list")) }
                let mut v = SP_DRVINFO_DATA_V2_W { cbSize: size_of::<SP_DRVINFO_DATA_V2_W>() as u32, ..zeroed() };
                let mut i = 0;
                loop {
                    if SetupDiEnumDriverInfoW(set, &d, SPDIT_CLASSDRIVER, i, &mut v) == 0 { return Err("winusb.inf driver not found".into()) }
                    if section(set, &d, &v).eq_ignore_ascii_case("WINUSB") { break }
                    i += 1;
                }
                if SetupDiSetSelectedDriverW(set, &mut d, &mut v) == 0 || DiInstallDevice(null_mut(), set, &d, &v, 0, &mut reboot) == 0 { return Err(last("install driver")) }
                Ok(())
            })();
            if done.is_err() { set_class(&mut d, &wide(&guid_text(&old))); }
            done.and_then(|_| restart(set, &mut d, reboot))
        })();
        SetupDiDestroyDeviceInfoList(set);
        r
    }
}
/// Windows only notes the new driver when it could not stop the device, or when an earlier switch ended that way: stop and start it once more.
unsafe fn restart(set: HDEVINFO, d: &mut SP_DEVINFO_DATA, reboot: BOOL) -> Result<(), String> {
    if reboot == 0 && !needs_restart(d.DevInst) { return Ok(()) }
    if unsafe { SetupDiRestartDevices(set, d) } == 0 { return Err(last("restart device")) }
    if needs_restart(d.DevInst) { Err("Another program is using the device, so its driver could not be changed. Unplug it and plug it in again".into()) } else { Ok(()) }
}
/// INF section name: the description is localized, this is not.
unsafe fn section(set: HDEVINFO, d: &SP_DEVINFO_DATA, v: &SP_DRVINFO_DATA_V2_W) -> String {
    let mut buf = [0u64; 600];
    let det = buf.as_mut_ptr() as *mut SP_DRVINFO_DETAIL_DATA_W;
    unsafe {
        (*det).cbSize = size_of::<SP_DRVINFO_DETAIL_DATA_W>() as u32;
        SetupDiGetDriverInfoDetailW(set, d, v, det, 4800, null_mut());
        let s = (*det).SectionName;
        String::from_utf16_lossy(&s).split('\0').next().unwrap_or("").into()
    }
}
fn guid_text(g: &GUID) -> String { format!("{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{}}}", g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2..].iter().map(|b| format!("{b:02X}")).collect::<String>()) }

/// Elevated: carries out `plan`. One failing interface does not stop the others.
pub fn sync(c: &Config) -> Result<(), String> {
    let (take, give) = plan(c);
    let mut errors = vec![];
    for (id, t) in give.iter().map(|i| (i, false)).chain(take.iter().map(|i| (i, true))) {
        match switch(id, t) {
            Ok(()) => println!("{} {id}", if t { "PC 2 <-" } else { "PC 1 <-" }),
            Err(e) => { if t { let _ = switch(id, false); } errors.push(format!("{id}: {e}")) }
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n")) }
}

// ---- reading ----
/// PC 2's lock keys as the agent reports them: bit 0 Num, 1 Caps, 2 Scroll; 0xFF = not known yet.
pub static LOCKS: AtomicU8 = AtomicU8::new(0xFF);

fn event() -> OwnedHandle { unsafe { OwnedHandle::from_raw_handle(CreateEventW(null(), 1, 0, null())) } }
/// Windows wants to stop the device, usually to change its driver. An open handle would veto that, so it must be closed before this returns.
unsafe extern "system" fn let_go(_: HCMNOTIFICATION, events: *const c_void, action: CM_NOTIFY_ACTION, _: *const CM_NOTIFY_EVENT_DATA, _: u32) -> u32 {
    if action == CM_NOTIFY_ACTION_DEVICEQUERYREMOVE { unsafe { let &(stop, closed) = &*(events as *const (HANDLE, HANDLE)); SetEvent(stop); WaitForSingleObject(closed, 5000); } }
    ERROR_SUCCESS
}
unsafe fn control(h: *mut c_void, kind: u8, request: u8, value: u16, index: u16, b: &mut [u8]) -> Option<usize> {
    let (mut n, p) = (0, WINUSB_SETUP_PACKET { RequestType: kind, Request: request, Value: value, Index: index, Length: b.len() as u16 });
    (unsafe { WinUsb_ControlTransfer(h, p, b.as_mut_ptr(), b.len() as u32, &mut n, null()) } != 0).then_some(n as usize)
}
/// Reads one interface until it fails (unplugged) or `stop` is set, which is Ok. Everything held goes up at the end.
fn read(path: &str, stop: HANDLE, out: &Sender<Ev>, seen: &dyn Fn()) -> Result<(), String> {
    let (closed, arrived) = (event(), event());
    let events = (stop, closed.as_raw_handle());
    unsafe {
        let f = CreateFileW(wide(path).as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED, null_mut());
        if f == INVALID_HANDLE_VALUE { return Err(last("open")) }
        let (mut h, mut note): (*mut c_void, HCMNOTIFICATION) = (null_mut(), zeroed());
        let r = (|| {
            let mut filter = CM_NOTIFY_FILTER { cbSize: size_of::<CM_NOTIFY_FILTER>() as u32, FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE, ..zeroed() };
            filter.u.DeviceHandle.hTarget = f;
            let rc = CM_Register_Notification(&filter, (&raw const events).cast(), Some(let_go), &mut note);
            if rc != CR_SUCCESS { return Err(format!("CM_Register_Notification: {rc}")) }
            if WinUsb_Initialize(f, &mut h as *mut _ as _) == 0 { return Err(last("WinUsb_Initialize")) }
            let mut i: USB_INTERFACE_DESCRIPTOR = zeroed();
            if WinUsb_QueryInterfaceSettings(h as _, 0, &mut i) == 0 { return Err(last("interface")) }
            let n = i.bInterfaceNumber as u16;
            let mut hd = [0u8; 9];
            let len = control(h, 0x81, 6, 0x2100, n, &mut hd).filter(|&l| l == 9).map_or(1024, |_| u16::from_le_bytes([hd[7], hd[8]]) as usize);
            let mut desc = vec![0u8; len];
            let got = control(h, 0x81, 6, 0x2200, n, &mut desc).ok_or_else(|| last("report descriptor"))?;
            let mut p = Parser::new(&desc[..got]);
            if i.bInterfaceSubClass == 1 { control(h, 0x21, 0x0B, 1, n, &mut []); } // report protocol, as the descriptor describes
            control(h, 0x21, 0x0A, 0, n, &mut []); // report only on change
            let pipe = (0..i.bNumEndpoints).find_map(|k| { let mut q: WINUSB_PIPE_INFORMATION = zeroed(); (WinUsb_QueryPipe(h as _, 0, k, &mut q) != 0 && q.PipeType == UsbdPipeTypeInterrupt && q.PipeId & 0x80 != 0).then_some(q) }).ok_or("no input pipe")?;
            // Exactly one packet: into a bigger buffer WinUSB puts the start of the next one too, and from then on every report is shifted.
            let mut b = vec![0u8; pipe.MaximumPacketSize.max(1) as usize];
            // shortcut: looks at the lock keys ten times a second, wake the readers when that delay is noticed.
            let (mut lit, tick) = (0xFF, if p.leds(0).is_empty() { INFINITE } else { 100 });
            let end = loop {
                let mut ov = OVERLAPPED { hEvent: arrived.as_raw_handle(), ..zeroed() };
                if WinUsb_ReadPipe(h as _, pipe.PipeId, b.as_mut_ptr(), b.len() as u32, null_mut(), &mut ov) == 0 && GetLastError() != ERROR_IO_PENDING { break Err(last("read")) }
                let stopped = loop {
                    let on = LOCKS.load(Relaxed);
                    if on != lit { lit = on; for (id, mut r) in p.leds(on) { control(h, 0x21, 9, 0x200 | id as u16, n, &mut r); } }
                    match WaitForMultipleObjects(2, [stop, ov.hEvent].as_ptr(), 0, tick) { WAIT_TIMEOUT => {} w => break w == WAIT_OBJECT_0 }
                };
                if stopped { WinUsb_AbortPipe(h as _, pipe.PipeId); }
                // Waits: until the transfer has ended Windows may write to `b` and `ov`.
                let mut got = 0;
                let ok = WinUsb_GetOverlappedResult(h as _, &ov, &mut got, 1) != 0;
                if stopped { break Ok(()) }
                if !ok { break Err(last("read")) }
                let evs = p.packet(&b[..got as usize], b.len());
                if !evs.is_empty() { seen() }
                for ev in evs { let _ = out.send(ev); }
            };
            for ev in p.release() { let _ = out.send(ev); }
            end
        })();
        if !h.is_null() { WinUsb_Free(h as _); }
        CloseHandle(f);
        SetEvent(events.1);
        CM_Unregister_Notification(note); // waits for `let_go`, so not before `closed` is set
        r
    }
}
/// Reads every interface that belongs to PC 2, including ones plugged in later. `seen` gets the container id of a device in use.
pub fn read_all(seen: impl Fn(&str) + Send + Sync + 'static) -> Receiver<Ev> {
    let (tx, rx) = channel();
    // Per interface: the event that stops its reader, and once stopped how long to stay away from it.
    let (open, seen) = (Arc::new(Mutex::new(HashMap::<String, (Arc<OwnedHandle>, Option<Instant>)>::new())), Arc::new(seen));
    std::thread::spawn(move || {
        let mut want = HashSet::new();
        loop {
            let c = Config::load();
            // Empty while somebody is writing it: keep what was known.
            if c != Config::default() || config::stamp().is_none() { want = wanted(&c) }
            open.lock().unwrap().retain(|_, s| s.1.is_none_or(|t| t > Instant::now()));
            for (path, id) in taken() {
                let dev = physical(&id).map(|p| p.0).unwrap_or_default();
                let mut all = open.lock().unwrap();
                // On its way back to PC 1: an open handle would be in the way.
                if !want.contains(&dev) { if let Some(s) = all.get(&path) { unsafe { SetEvent(s.0.as_raw_handle()) }; } continue }
                if all.contains_key(&path) { continue }
                let stop = Arc::new(event());
                all.insert(path.clone(), (stop.clone(), None));
                let (tx, open, seen) = (tx.clone(), open.clone(), seen.clone());
                std::thread::spawn(move || {
                    let r = read(&path, stop.as_raw_handle(), &tx, &|| seen(&dev));
                    let mut all = open.lock().unwrap();
                    match r { Ok(()) => { all.insert(path, (stop, Some(Instant::now() + Duration::from_secs(5)))); } Err(e) => { eprintln!("{id}: {e}"); all.remove(&path); } }
                });
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    rx
}
/// Not Pause, Break and the media keys: a second play/pause undoes the first. Volume up and down do repeat.
fn repeats(scan: u8, e0: bool) -> bool { !(e0 && matches!(scan, 0x45 | 0x46 | 0x10 | 0x19 | 0x20 | 0x21 | 0x22 | 0x24 | 0x32 | 0x65..=0x6D)) }
/// Hands events on and adds key repeat, which the Windows keyboard driver would otherwise do.
pub fn pump(rx: Receiver<Ev>, mut feed: impl FnMut(Ev)) {
    let mut held: Option<Ev> = None;
    let mut due = std::time::Instant::now();
    loop {
        let r = if held.is_some() { rx.recv_timeout(due.saturating_duration_since(std::time::Instant::now())) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        match r {
            Ok(e) => {
                if let Ev::Key { scan, e0, down } = e {
                    if down { held = repeats(scan, e0).then_some(e); due = std::time::Instant::now() + Duration::from_millis(500) }
                    else if held == Some(Ev::Key { scan, e0, down: true }) { held = None }
                }
                feed(e)
            }
            Err(RecvTimeoutError::Timeout) => { if let Some(e) = held { feed(e) } due = std::time::Instant::now() + Duration::from_millis(33) }
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeat_until_release() {
        let (tx, rx) = channel();
        let k = |down| Ev::Key { scan: 0x1E, e0: false, down };
        let t = std::thread::spawn(move || { tx.send(k(true)).unwrap(); std::thread::sleep(Duration::from_millis(700)); tx.send(k(false)).unwrap(); std::thread::sleep(Duration::from_millis(100)) });
        let mut v = vec![];
        pump(rx, |e| v.push(e));
        t.join().unwrap();
        assert!(v.len() > 3 && v[..v.len() - 1].iter().all(|e| *e == k(true)) && v[v.len() - 1] == k(false), "{v:?}");
        assert_eq!(guid_text(&GUID_OURS), GUID_TEXT);
    }
    #[test]
    fn one_shot_keys() {
        let (tx, rx) = channel();
        let all: Vec<Ev> = [(0x1E, false), (0x22, true), (0x45, true)].map(|(scan, e0)| Ev::Key { scan, e0, down: true }).into();
        let sent = all.clone();
        let t = std::thread::spawn(move || { for e in sent { tx.send(e).unwrap() } std::thread::sleep(Duration::from_millis(600)) });
        let mut v = vec![];
        pump(rx, |e| v.push(e));
        t.join().unwrap();
        assert_eq!(v, all); // nor does the letter held before go on
        assert!(repeats(0x30, true) && repeats(0x2E, true) && repeats(0x45, false) && repeats(0x32, false));
    }
    #[test]
    fn stuck_nodes() {
        let hid = "USB\\CLASS_03&SUBCLASS_01&PROT_01\0USB\\CLASS_03";
        let (winusb, normal) = ("\\DRIVER\\WINUSB\0\\DRIVER\\USBCCGP", "\\DRIVER\\HIDUSB\0\\DRIVER\\USBCCGP");
        assert!(half_switched(hid, winusb, "HIDUSB") && half_switched(hid, normal, "WINUSB"));
        assert!(!half_switched(hid, winusb, "WINUSB") && !half_switched(hid, normal, "HIDUSB") && !half_switched("USB\\CLASS_FF", winusb, "X"));
    }
}
