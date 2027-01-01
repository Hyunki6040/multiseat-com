//! What is plugged in: physical keyboards/mice (one entry per device, not per HID collection) and monitors.
use std::{mem::zeroed, ptr::null_mut};
use windows_sys::{core::GUID, Win32::{
    Devices::{DeviceAndDriverInstallation::*, Display::*, Properties::DEVPROPKEY},
    Foundation::*,
}};
use super::{config::Mode, wide};

const CONTAINER: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c), pid: 2 };
const BUS_NAME: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x540b947e_8b40_45bc_a8a2_6a0b894cbda2), pid: 4 };
const FRIENDLY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
const COMPATIBLE: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 4 };
const KEYBOARDS: &str = "{4d36e96b-e325-11ce-bfc1-08002be10318}";
const MICE: &str = "{4d36e96f-e325-11ce-bfc1-08002be10318}";

#[derive(Clone, PartialEq, Debug)]
pub struct Device { pub id: String, pub name: String, pub keyboard: bool, pub mouse: bool, pub usb: bool, pub nodes: Vec<String> }

fn text(b: &[u16]) -> String { String::from_utf16_lossy(b.split(|&c| c == 0).next().unwrap_or(&[])) }
fn prop(node: u32, key: &DEVPROPKEY) -> Option<Vec<u16>> {
    let (mut kind, mut buf, mut n) = (0, vec![0u16; 256], 512u32);
    let rc = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, buf.as_mut_ptr().cast(), &mut n, 0) };
    (rc == CR_SUCCESS).then(|| { buf.truncate(n as usize / 2); buf })
}
pub fn node(id: &str) -> Option<u32> { let mut n = 0; (unsafe { CM_Locate_DevNodeW(&mut n, wide(id).as_ptr(), 0) } == CR_SUCCESS).then_some(n) }

/// (container id, name, on USB) of the physical device a HID node belongs to: the topmost ancestor in the same container.
pub fn physical(id: &str) -> Option<(String, String, bool)> {
    let mut n = node(id)?;
    let c = prop(n, &CONTAINER)?;
    let mut usb = false;
    loop {
        let mut up = 0;
        if unsafe { CM_Get_Parent(&mut up, n, 0) } != CR_SUCCESS || prop(up, &CONTAINER).as_ref() != Some(&c) { break }
        n = up;
        let mut b = [0u16; 256];
        if unsafe { CM_Get_Device_IDW(n, b.as_mut_ptr(), 256, 0) } == CR_SUCCESS { usb |= text(&b).starts_with("USB\\") }
    }
    let name = prop(n, &BUS_NAME).or_else(|| prop(n, &FRIENDLY)).map(|b| text(&b).trim().to_string()).filter(|s| !s.is_empty());
    let vid = id.split('\\').nth(1).unwrap_or(id).split("&MI_").next().unwrap_or(id).replace("VID_", "").replace("&PID_", ":");
    Some((c.iter().map(|w| format!("{w:04X}")).collect(), name.unwrap_or(vid), usb))
}

/// (keyboard, mouse) as a USB interface describes itself; it still does when it no longer runs the HID driver.
pub fn boot_kind(id: &str) -> (bool, bool) {
    let ids = node(id).and_then(|n| prop(n, &COMPATIBLE)).map(|b| String::from_utf16_lossy(&b).to_uppercase()).unwrap_or_default();
    (ids.contains("CLASS_03&SUBCLASS_01&PROT_01"), ids.contains("CLASS_03&SUBCLASS_01&PROT_02"))
}

fn class_ids(class: &str) -> Vec<String> {
    let (f, mut n, flags) = (wide(class), 0u32, CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT);
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut n, f.as_ptr(), flags) != CR_SUCCESS { return vec![] }
        let mut b = vec![0u16; n as usize + 256];
        if CM_Get_Device_ID_ListW(f.as_ptr(), b.as_mut_ptr(), b.len() as u32, flags) != CR_SUCCESS { return vec![] }
        b.split(|&c| c == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

pub fn list() -> Vec<Device> {
    let mut v: Vec<Device> = vec![];
    for (class, mouse) in [(KEYBOARDS, false), (MICE, true)] {
        // Only real hardware: remote-session and filter-driver virtual devices are not HID nodes.
        for id in class_ids(class).into_iter().filter(|i| i.starts_with("HID\\")) {
            let Some((cid, name, usb)) = physical(&id) else { continue };
            let i = v.iter().position(|d| d.id == cid).unwrap_or_else(|| { v.push(Device { id: cid, name, keyboard: false, mouse: false, usb, nodes: vec![] }); v.len() - 1 });
            if mouse { v[i].mouse = true } else { v[i].keyboard = true }
            v[i].nodes.push(id.to_uppercase());
        }
    }
    v
}

/// PnP instance id inside a raw input device path (`\\?\HID#A#B#{class}`).
pub fn instance_of(path: &str) -> String {
    let p = path.trim_start_matches(r"\\?\");
    p.rsplit_once("#{").map_or(p, |x| x.0).replace('#', "\\").to_uppercase()
}

/// Missing in windows-sys.
const DISPLAYCONFIG_PATH_ACTIVE: u32 = 1;
pub type Rect = (i32, i32, i32, i32);
/// `id` = monitor device path, stable across layouts and reboots.
#[derive(Clone, PartialEq, Debug)]
pub struct Monitor { pub id: String, pub name: String, pub rect: Rect, pub real: bool }

/// A connected monitor. `at` = its place on the desktop, None = switched off; `native` = its best size, turned the way it hangs.
#[derive(Clone, PartialEq, Debug)]
struct Screen { id: String, real: bool, at: Option<Rect>, native: (i32, i32) }
/// The same with what Windows needs to switch it on. `source` and `signal` = its present modes, `target` = the one for its best size.
struct Found { screen: Screen, name: String, path: DISPLAYCONFIG_PATH_INFO, source: Option<DISPLAYCONFIG_MODE_INFO>, signal: Option<DISPLAYCONFIG_MODE_INFO>, target: DISPLAYCONFIG_MODE_INFO }

fn luid(l: LUID) -> (u32, i32) { (l.LowPart, l.HighPart) }
/// `\\?\ROOT#DISPLAY#0000#{..}`: a graphics adapter on no hardware bus only pretends to have a monitor.
fn hardware(adapter: &str) -> bool { let a = adapter.trim_start_matches(r"\\?\").to_uppercase(); !["ROOT#", "SWD#"].iter().any(|b| a.starts_with(b)) }

/// Every connected monitor, and every way Windows could drive them.
fn query() -> Result<(Vec<Found>, Vec<DISPLAYCONFIG_PATH_INFO>), i32> {
    unsafe {
        let (mut p, mut m): (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>);
        loop {
            let (mut np, mut nm) = (0, 0);
            let rc = GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut np, &mut nm);
            if rc != 0 { return Err(rc as i32) }
            (p, m) = (vec![zeroed(); np as usize], vec![zeroed(); nm as usize]);
            let rc = QueryDisplayConfig(QDC_ALL_PATHS, &mut np, p.as_mut_ptr(), &mut nm, m.as_mut_ptr(), null_mut());
            // The layout changed between the two calls.
            if rc == ERROR_INSUFFICIENT_BUFFER { continue }
            if rc != 0 { return Err(rc as i32) }
            p.truncate(np as usize);
            break;
        }
        p.retain(|p| p.targetInfo.targetAvailable != 0);
        // Active ones first, so that a monitor is described by the path it is using.
        p.sort_by_key(|p| p.flags & DISPLAYCONFIG_PATH_ACTIVE == 0);
        let head = |kind, size, adapter, id| DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size as u32, adapterId: adapter, id };
        let mut v: Vec<Found> = vec![];
        for q in &p {
            let (a, id, on) = (q.targetInfo.adapterId, q.targetInfo.id, q.flags & DISPLAYCONFIG_PATH_ACTIVE != 0);
            if v.iter().any(|f| luid(f.path.targetInfo.adapterId) == luid(a) && f.path.targetInfo.id == id) { continue }
            let (mut name, mut adapter, mut best): (DISPLAYCONFIG_TARGET_DEVICE_NAME, DISPLAYCONFIG_ADAPTER_NAME, DISPLAYCONFIG_TARGET_PREFERRED_MODE) = (zeroed(), zeroed(), zeroed());
            name.header = head(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size_of_val(&name), a, id);
            adapter.header = head(DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME, size_of_val(&adapter), a, id);
            best.header = head(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE, size_of_val(&best), a, id);
            let named = DisplayConfigGetDeviceInfo(&mut name.header) == 0;
            let real = q.targetInfo.outputTechnology != DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL && DisplayConfigGetDeviceInfo(&mut adapter.header) == 0 && hardware(&text(&adapter.adapterDevicePath));
            let mode = |i: u32| m.get(i as usize).copied().filter(|_| on);
            let (source, now) = (mode(q.sourceInfo.Anonymous.modeInfoIdx), mode(q.targetInfo.Anonymous.modeInfoIdx));
            let at = source.map(|s| s.Anonymous.sourceMode).map(|s| (s.position.x, s.position.y, s.width as i32, s.height as i32));
            let mut size = (best.width, best.height);
            if DisplayConfigGetDeviceInfo(&mut best.header) == 0 { size = (best.width, best.height) }
            let signal = now.map(|n| n.Anonymous.targetMode.targetVideoSignalInfo.activeSize);
            if size.0 == 0 { size = signal.map_or((0, 0), |s| (s.cx, s.cy)) }
            // At full size already: keep that signal, the user may have picked a higher refresh rate than the monitor asks for.
            let keep = now.filter(|_| signal.is_some_and(|s| (s.cx, s.cy) == size));
            let target = keep.unwrap_or(DISPLAYCONFIG_MODE_INFO { infoType: DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, id, adapterId: a, Anonymous: DISPLAYCONFIG_MODE_INFO_0 { targetMode: best.targetMode } });
            let (w, h) = (size.0 as i32, size.1 as i32);
            let native = if matches!(q.targetInfo.rotation, DISPLAYCONFIG_ROTATION_ROTATE90 | DISPLAYCONFIG_ROTATION_ROTATE270) { (h, w) } else { (w, h) };
            let label = |t: &[u16]| if named { text(t) } else { String::new() };
            v.push(Found { screen: Screen { id: label(&name.monitorDevicePath), real, at, native }, name: label(&name.monitorFriendlyDeviceName), path: *q, source, signal: now, target });
        }
        Ok((v, p))
    }
}

/// Active monitors, main one first. In clone mode several share one rectangle.
pub fn monitors() -> Vec<Monitor> {
    let mut v: Vec<Monitor> = query().map(|q| q.0).unwrap_or_default().into_iter().filter_map(|f| Some(Monitor { rect: f.screen.at?, id: f.screen.id, name: f.name, real: f.screen.real })).collect();
    v.sort_by_key(|m| (!m.real, (m.rect.0, m.rect.1) != (0, 0), m.rect.0));
    v
}
/// The monitor PC 2 gets: the wanted one, else the first real one that is not PC 1's. None while the desktop is cloned.
pub fn pc2_monitor(want: &str) -> Option<Monitor> { pick(monitors(), want) }
/// The same among `v`, as `monitors` returned them.
pub fn pick(v: Vec<Monitor>, want: &str) -> Option<Monitor> {
    let main = v.first()?.rect;
    let mut free: Vec<Monitor> = v.into_iter().filter(|m| m.real && m.rect != main).collect();
    // Without a choice the one `layout` has put at the corner, which need not be the leftmost.
    let alone = |m: &Monitor| !free.iter().any(|o| edge(o.rect, m.rect)) && !edge(main, m.rect);
    let i = free.iter().position(|m| m.id == want).or_else(|| free.iter().position(alone)).unwrap_or(0);
    (i < free.len()).then(|| free.swap_remove(i))
}

fn overlap(a: Rect, b: Rect) -> bool { a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3 }
/// They share a piece of an edge, which is what lets the mouse pointer cross. A common corner does not.
fn edge(a: Rect, b: Rect) -> bool {
    let (x, y) = ((a.0 + a.2).min(b.0 + b.2) - a.0.max(b.0), (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1));
    x == 0 && y > 0 || y == 0 && x > 0
}
fn joined(v: &[Rect]) -> bool { v.len() < 2 || v.iter().all(|&a| v.iter().any(|&b| edge(a, b))) }
/// The real monitors' places when each shows a desktop part of its own.
fn side_by_side(s: &[Screen]) -> Option<Vec<(String, Rect)>> {
    let v: Vec<(String, Rect)> = s.iter().filter(|s| s.real).map(|s| Some((s.id.clone(), s.at?))).collect::<Option<_>>()?;
    v.iter().enumerate().all(|(i, a)| v[..i].iter().all(|b| !overlap(a.1, b.1))).then_some(v)
}
fn places(v: &[(String, Rect)]) -> Vec<Rect> { v.iter().map(|x| x.1).collect() }
/// Where every monitor belongs (None = off), or None when the present layout fits.
/// Two people: PC 2's monitor meets the others at a corner only, so PC 1's pointer has no way there.
/// Virtual monitors are off then: nobody sees what opens on them. One person's stay unless `sizes`.
/// `sizes` = a new request: resolutions count too. `before` = the last joined places, so that leaving clone or two-person mode restores them.
fn layout(mode: Mode, pc2: &str, s: &[Screen], sizes: bool, before: &[(String, Rect)]) -> Option<Vec<Option<Rect>>> {
    let real: Vec<&Screen> = s.iter().filter(|s| s.real).collect();
    let small = real.iter().map(|s| s.native).min_by_key(|n| n.0 * n.1)?;
    let (clone, dual, now) = (mode == Mode::Clone, mode == Mode::Dual && real.len() > 1, side_by_side(s));
    let old = match &now { Some(n) if dual || joined(&places(n)) || before.is_empty() => n, _ => before };
    let was = |r: &Screen| old.iter().find(|o| o.0 == r.id).map(|o| o.1);
    // Only two people need a particular main monitor; one person's choice in Windows stays.
    let barred = |r: &Screen| dual && r.id == pc2;
    let main = real.iter().find(|r| !barred(r) && was(r).is_some_and(|a| (a.0, a.1) == (0, 0))).or(real.iter().find(|r| !barred(r)))?;
    // Without a choice: the one already apart from the others, else the leftmost, as `pick` does.
    let alone = |r: &&&Screen| r.at.is_some_and(|a| !real.iter().filter_map(|o| o.at).any(|o| edge(o, a)));
    let others = || real.iter().filter(|r| r.id != main.id);
    let second = if dual { real.iter().find(|r| barred(r)).or(others().find(|r| now.is_some() && alone(r))).or(others().min_by_key(|r| was(r).map_or(i32::MAX, |a| a.0))) } else { None };
    let first: Vec<&Screen> = real.iter().filter(|r| second.is_none_or(|o| o.id != r.id)).copied().collect();
    // A game's own resolution stays when only the places are wrong.
    let size = |r: &Screen| match r.at { Some(a) if !sizes && now.is_some() => (a.2, a.3), _ => r.native };

    let stray = s.iter().filter(|s| !s.real).filter_map(|s| s.at).any(|v| dual || sizes || real.iter().filter_map(|r| r.at).any(|r| overlap(v, r)));
    let shape = if clone { real[0].at.is_some_and(|a| (a.0, a.1) == (0, 0)) && real.iter().all(|r| r.at == real[0].at) }
        else { now.is_some() && main.at.is_some_and(|a| (a.0, a.1) == (0, 0)) && joined(&first.iter().filter_map(|r| r.at).collect::<Vec<_>>())
            && second.and_then(|o| o.at).is_none_or(|o| { let b = bounds(first.iter().filter_map(|r| r.at)); o.0 >= b.0 + b.2 || o.0 + o.2 <= b.0 } && !first.iter().filter_map(|r| r.at).any(|r| edge(o, r))) };
    let sized = real.iter().all(|r| r.at.is_some_and(|a| (a.2, a.3) == if clone { small } else { r.native }));
    if shape && !stray && (sized || !sizes) { return None }
    if clone { return Some(s.iter().map(|s| s.real.then_some((0, 0, small.0, small.1))).collect()) }

    let had: Vec<Rect> = first.iter().filter_map(|r| was(r).filter(|a| (a.2, a.3) == size(r))).collect();
    let mut out: Vec<(&str, Rect)> = if had.len() == first.len() && joined(&had) {
        // The places are right, only the main monitor may differ: that is a shift of the origin.
        let o = was(main)?;
        first.iter().zip(&had).map(|(r, a)| (r.id.as_str(), (a.0 - o.0, a.1 - o.1, a.2, a.3))).collect()
    } else {
        // One row, left to right as before; new ones go to the right.
        let mut row = first.clone();
        row.sort_by_key(|r| (was(r).map_or(i32::MAX, |a| a.0), r.id != main.id));
        let left = |id: &str| row.iter().take_while(|r| r.id != id).map(|r| size(r).0).sum::<i32>();
        row.iter().map(|r| (r.id.as_str(), (left(&r.id) - left(&main.id), 0, size(r).0, size(r).1))).collect()
    };
    if let Some(o) = second {
        // Below the outermost monitor on the side it hangs on, and past it.
        let onleft = was(o).zip(was(main)).is_some_and(|(o, m)| o.0 < m.0);
        let e = out.iter().map(|x| x.1).max_by_key(|r| (if onleft { -r.0 } else { r.0 + r.2 }, r.1 + r.3))?;
        out.push((&o.id, (if onleft { e.0 - size(o).0 } else { e.0 + e.2 }, e.1 + e.3, size(o).0, size(o).1)));
    }
    Some(s.iter().map(|s| out.iter().find(|x| s.real && x.0 == s.id).map(|x| x.1)).collect())
}
/// The smallest rectangle around all of them.
pub fn bounds(v: impl Iterator<Item = Rect>) -> Rect {
    v.reduce(|a, b| { let (x, y) = (a.0.min(b.0), a.1.min(b.1)); (x, y, (a.0 + a.2).max(b.0 + b.2) - x, (a.1 + a.3).max(b.1 + b.3) - y) }).unwrap_or_default()
}

/// Turns a layout into what SetDisplayConfig takes.
fn supply(found: &[Found], all: &[DISPLAYCONFIG_PATH_INFO], want: &[Option<Rect>]) -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>), String> {
    let (mut paths, mut modes): (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>) = (vec![], vec![]);
    let mut used: Vec<((u32, i32), u32, Rect, u32)> = vec![]; // adapter, source, place, index of its mode
    for (f, r) in found.iter().zip(want).filter_map(|(f, r)| Some((f, (*r)?))) {
        let (a, t) = (luid(f.path.targetInfo.adapterId), f.path.targetInfo.id);
        // Same place = clone = the same source; otherwise one of its own, by preference the present one (`all` has active paths first).
        let twin = used.iter().find(|u| u.2 == r).copied();
        if twin.is_some_and(|u| u.0 != a) { return Err("Monitors on different graphics cards cannot be cloned.".into()) }
        let mut p = *all.iter().filter(|p| luid(p.targetInfo.adapterId) == a && p.targetInfo.id == t)
            .find(|p| match twin { Some(u) => p.sourceInfo.id == u.1, None => !used.iter().any(|u| (u.0, u.1) == (a, p.sourceInfo.id)) })
            .ok_or("The graphics card does not support this monitor layout.")?;
        let source = match twin { Some(u) => u.3, None => {
            let format = f.source.map_or(DISPLAYCONFIG_PIXELFORMAT_32BPP, |s| unsafe { s.Anonymous.sourceMode.pixelFormat });
            modes.push(DISPLAYCONFIG_MODE_INFO { infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, id: p.sourceInfo.id, adapterId: p.sourceInfo.adapterId, Anonymous: DISPLAYCONFIG_MODE_INFO_0 { sourceMode: DISPLAYCONFIG_SOURCE_MODE { width: r.2 as u32, height: r.3 as u32, pixelFormat: format, position: POINTL { x: r.0, y: r.1 } } } });
            used.push((a, p.sourceInfo.id, r, modes.len() as u32 - 1));
            modes.len() as u32 - 1
        } };
        p.sourceInfo.Anonymous.modeInfoIdx = source;
        p.targetInfo.Anonymous.modeInfoIdx = modes.len() as u32;
        let stays = f.screen.at.is_some_and(|a| (a.2, a.3) == (r.2, r.3)) && want.iter().filter(|w| **w == Some(r)).count() == 1;
        modes.push(f.signal.filter(|_| stays).unwrap_or(f.target));
        p.targetInfo.rotation = f.path.targetInfo.rotation;
        // The bigger monitor of a cloned pair keeps its own signal and scales the picture up.
        p.targetInfo.scaling = DISPLAYCONFIG_SCALING_PREFERRED;
        p.flags = DISPLAYCONFIG_PATH_ACTIVE;
        paths.push(p);
    }
    Ok((paths, modes))
}
fn set(paths: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO], how: u32) -> i32 {
    unsafe { SetDisplayConfig(paths.len() as u32, paths.as_ptr(), modes.len() as u32, modes.as_ptr(), SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | how) }
}
/// Windows remembers the new layout, unless it carries over a resolution that may be a game's and only temporary.
fn keep(now: &[Screen], want: &[Option<Rect>]) -> u32 {
    let carried = |(s, w): (&Screen, &Option<Rect>)| s.at.zip(*w).is_some_and(|(a, w)| (a.2, a.3) == (w.2, w.3) && (a.2, a.3) != s.native);
    if now.iter().zip(want).any(carried) { 0 } else { SDC_SAVE_TO_DATABASE }
}

/// What `arrange` was last asked for, the layout its last attempt led to, and the last side-by-side places.
struct Past { asked: Option<(Mode, String)>, tried: Option<Vec<Screen>>, before: Vec<(String, Rect)> }
static PAST: std::sync::Mutex<Past> = std::sync::Mutex::new(Past { asked: None, tried: None, before: vec![] });
/// Makes the monitor layout match; does nothing when it already does. `pc2` = wanted `Monitor::id` for PC 2, which never keeps the main one.
pub fn arrange(mode: Mode, pc2: &str) -> Result<(), String> {
    let failed = |rc: i32| format!("Could not switch the monitors ({rc})");
    let (found, all) = query().map_err(failed)?;
    let now: Vec<Screen> = found.iter().map(|f| f.screen.clone()).collect();
    let real = now.iter().filter(|s| s.real).count();
    if mode == Mode::Dual && real < 2 { return Err("Two people mode needs 2 monitors.".into()) }
    let mut past = PAST.lock().unwrap();
    if real > 1 && let Some(b) = side_by_side(&now) && joined(&places(&b)) { past.before = b }
    // Sizes are put right once per request: later on a game or the user may change the resolution.
    let ask = Some((mode, pc2.to_string()));
    let fresh = past.asked != ask;
    let Some(want) = layout(mode, pc2, &now, fresh, &past.before) else { past.asked = ask; return Ok(()) };
    // The last attempt led exactly here: trying again would only make the screens flicker.
    if !fresh && past.tried.as_ref() == Some(&now) { return Err("Windows does not accept this monitor layout.".into()) }
    let (paths, modes) = supply(&found, &all, &want)?;
    let rc = set(&paths, &modes, SDC_VALIDATE);
    if rc != 0 { return Err(failed(rc)) }
    let rc = set(&paths, &modes, SDC_APPLY | keep(&now, &want));
    // Refused while a UAC prompt or the lock screen is up: worth another try.
    if rc != ERROR_ACCESS_DENIED as i32 { past.asked = ask; past.tried = query().ok().map(|q| q.0.into_iter().map(|f| f.screen).collect()) }
    if rc == 0 { Ok(()) } else { Err(failed(rc)) }
}

/// Undoes the corner layout of two-person mode: whoever uses the PC alone must reach both monitors.
pub fn rejoin() -> Result<(), String> {
    let failed = |rc: i32| format!("Could not switch the monitors ({rc})");
    let (found, all) = query().map_err(failed)?;
    let now: Vec<Screen> = found.iter().map(|f| f.screen.clone()).collect();
    let mut past = PAST.lock().unwrap();
    past.asked = None;
    if side_by_side(&now).is_none_or(|n| joined(&places(&n))) { return Ok(()) }
    let Some(want) = layout(Mode::Extend, "", &now, false, &past.before) else { return Ok(()) };
    let (paths, modes) = supply(&found, &all, &want)?;
    match set(&paths, &modes, SDC_APPLY | keep(&now, &want)) { 0 => Ok(()), rc => Err(failed(rc)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_path_to_instance() {
        assert_eq!(instance_of(r"\\?\HID#VID_30FA&PID_0400#7&2cab7036&0&0000#{378de44c-56ef-11d1-bc8c-00a0c91405dd}"), r"HID\VID_30FA&PID_0400\7&2CAB7036&0&0000");
        assert!(hardware(r"\\?\PCI#VEN_1002&DEV_67DF#4&1#{5b45201d-f2f2-4f3b-85bb-30ff1f953599}") && !hardware(r"\\?\ROOT#DISPLAY#0000#{5b45201d-f2f2-4f3b-85bb-30ff1f953599}"));
    }

    const FHD: (i32, i32) = (1920, 1080);
    fn screen(id: &str, real: bool, at: Option<Rect>, native: (i32, i32)) -> Screen { Screen { id: id.into(), real, at, native } }
    #[test]
    fn layouts() {
        let l = |m, pc2, s: &[Screen]| layout(m, pc2, s, true, &[]);
        let (left, right) = (Some((0, 0, 1920, 1080)), Some((1920, 0, 1920, 1080)));
        let (below, below_left) = (Some((1920, 1080, 1920, 1080)), Some((-1920, 1080, 1920, 1080)));
        // Everything cloned at the virtual display's 800x600.
        let low = Some((0, 0, 800, 600));
        let bad = [screen("A", true, low, FHD), screen("B", true, low, FHD), screen("V", false, low, (800, 600))];
        assert_eq!(l(Mode::Clone, "", &bad), Some(vec![left, left, None]));
        assert_eq!(l(Mode::Extend, "", &bad), Some(vec![left, right, None]));
        assert_eq!(l(Mode::Dual, "", &bad), Some(vec![left, below, None]));
        assert_eq!(l(Mode::Dual, "A", &bad), Some(vec![below, left, None]));

        let after = |s: &[Screen], w: &[Option<Rect>]| -> Vec<Screen> { s.iter().zip(w).map(|(s, a)| Screen { at: *a, ..s.clone() }).collect() };
        let ext = [screen("A", true, left, FHD), screen("B", true, right, FHD), screen("V", false, None, (800, 600))];
        for p in ["", "A"] { assert_eq!(l(Mode::Extend, p, &ext), None) }
        // Two people: PC 2 at the corner, on the side its monitor hangs on. Unknown choice = none. Then it fits.
        for (p, want) in [("", vec![left, below, None]), ("B", vec![left, below, None]), ("gone", vec![left, below, None]), ("A", vec![below_left, left, None])] {
            assert_eq!(l(Mode::Dual, p, &ext), Some(want.clone()), "{p}");
            let two = after(&ext, &want);
            assert_eq!(l(Mode::Dual, p, &two), None, "{p}");
            assert_eq!(layout(Mode::Dual, p, &two, false, &[]), None);
            // One person again: the exact old places, or at least left and right as they hang.
            assert_eq!(layout(Mode::Extend, "", &two, false, &side_by_side(&ext).unwrap()), Some(vec![left, right, None]), "{p}");
            let back = l(Mode::Extend, "", &two).unwrap();
            assert!(back[0].unwrap().0 < back[1].unwrap().0 && edge(back[0].unwrap(), back[1].unwrap()));
        }
        // Swapping while in two-person mode.
        assert_eq!(l(Mode::Dual, "A", &after(&ext, &[left, below, None])), Some(vec![below_left, left, None]));

        // A virtual display: off for two people at any time, for one person only on a new request or when it covers a real one.
        let v = Some((3840, 0, 800, 600));
        let virt = after(&ext, &[left, right, v]);
        assert_eq!(layout(Mode::Extend, "", &virt, false, &[]), None);
        assert_eq!(l(Mode::Extend, "", &virt), Some(vec![left, right, None]));
        assert_eq!(layout(Mode::Dual, "", &after(&ext, &[left, below, v]), false, &[]), Some(vec![left, below, None]));
        assert_eq!(layout(Mode::Extend, "", &after(&ext, &[left, right, Some((100, 0, 800, 600))]), false, &[]), Some(vec![left, right, None]));

        // Clone uses what the smaller one can show; leaving it brings the old places back.
        let mixed = [screen("A", true, left, FHD), screen("B", true, Some((-2560, 0, 2560, 1440)), (2560, 1440))];
        assert_eq!(l(Mode::Clone, "", &mixed), Some(vec![left, left]));
        let cloned = [screen("A", true, left, FHD), screen("B", true, left, (2560, 1440))];
        assert_eq!(l(Mode::Clone, "", &cloned), None);
        assert_eq!(layout(Mode::Extend, "", &cloned, true, &side_by_side(&mixed).unwrap()), Some(vec![left, mixed[1].at]));

        // Three: PC 2 has the middle one, PC 1's two close the gap, and the box around them leaves PC 2's out.
        let three = [screen("A", true, left, FHD), screen("B", true, right, (1920, 1080)), screen("C", true, Some((3840, 0, 2560, 1440)), (2560, 1440))];
        let w = l(Mode::Dual, "B", &three).unwrap();
        assert_eq!(w, [left, Some((4480, 1440, 1920, 1080)), Some((1920, 0, 2560, 1440))]);
        assert!(!overlap(bounds([w[0].unwrap(), w[2].unwrap()].into_iter()), w[1].unwrap()));
        assert_eq!(l(Mode::Dual, "B", &after(&three, &w)), None);

        // A game's resolution is only touched on a new request; a switched off monitor always.
        let game = [screen("A", true, Some((0, 0, 1280, 720)), FHD), screen("B", true, below, FHD)];
        assert_eq!(layout(Mode::Dual, "", &game, false, &[]), None);
        assert_eq!(l(Mode::Dual, "", &game), Some(vec![left, below]));
        assert_eq!(layout(Mode::Extend, "", &[ext[0].clone(), screen("B", true, None, FHD)], false, &[]), Some(vec![left, right]));
        // Windows moved PC 2's monitor next to the game's smaller picture: only the place is put right, and not remembered.
        let slid = [game[0].clone(), screen("B", true, Some((1280, 0, 1920, 1080)), FHD)];
        let w = layout(Mode::Dual, "B", &slid, false, &[]).unwrap();
        assert_eq!(w, [game[0].at, Some((1280, 720, 1920, 1080))]);
        assert_eq!((keep(&slid, &w), keep(&ext, &[left, below, None])), (0, SDC_SAVE_TO_DATABASE));

        // PC 2's monitor became the main one: PC 1's is made that again. Different sizes, one of them upright.
        let tall = [screen("A", true, Some((0, 0, 1200, 1920)), (1200, 1920)), screen("B", true, Some((1200, 300, 2560, 1440)), (2560, 1440))];
        let w = l(Mode::Dual, "A", &tall).unwrap();
        assert_eq!(w, [Some((-1200, 1440, 1200, 1920)), Some((0, 0, 2560, 1440))]);
        assert_eq!(layout(Mode::Dual, "A", &after(&tall, &w), false, &[]), None);
        // No choice among three: the same one again and again, and the one `pick` shows PC 2 on.
        for s in [three.to_vec(), vec![three[2].clone(), three[0].clone(), three[1].clone()]] {
            let done = after(&s, &l(Mode::Dual, "", &s).unwrap());
            assert_eq!(l(Mode::Dual, "", &done), None);
            let mut m: Vec<Monitor> = done.iter().map(|s| Monitor { id: s.id.clone(), name: String::new(), rect: s.at.unwrap(), real: true }).collect();
            m.sort_by_key(|m| ((m.rect.0, m.rect.1) != (0, 0), m.rect.0));
            assert_eq!(pick(m, "").unwrap().id, "B");
        }
        // Nothing real to arrange, or one monitor only.
        assert_eq!(l(Mode::Clone, "", &bad[2..]), None);
        assert_eq!(l(Mode::Dual, "", &ext[..1]), None);
    }
    #[test]
    fn choice() {
        let m = |id: &str, x, real| Monitor { id: id.into(), name: String::new(), rect: (x, 0, 1920, 1080), real };
        let all = || vec![m("A", 0, true), m("B", 1920, true), m("C", 3840, true), m("V", 5760, false)];
        let got = |w: &str| pick(all(), w).map(|m| m.id);
        assert_eq!([got("C"), got(""), got("A"), got("V")], ["C", "B", "B", "B"].map(|s| Some(s.to_string())));
        assert_eq!(pick(vec![m("A", 0, true), m("B", 0, true)], "B"), None);
    }
    /// Asks Windows about every layout for the monitors of this machine; changes nothing.
    #[test]
    #[ignore]
    fn validate_here() {
        let t = std::time::Instant::now();
        let (found, all) = query().unwrap();
        println!("query {:?}", t.elapsed());
        let now: Vec<Screen> = found.iter().map(|f| f.screen.clone()).collect();
        for (f, s) in found.iter().zip(&now) { println!("{} tech {} {s:?}", f.name, f.path.targetInfo.outputTechnology) }
        for mode in [Mode::Clone, Mode::Extend, Mode::Dual] {
            for pc2 in std::iter::once("").chain(now.iter().filter(|s| s.real).map(|s| s.id.as_str())) {
                let Some(want) = layout(mode, pc2, &now, true, &[]) else { println!("{mode:?} {pc2}: fits"); continue };
                let (p, m) = supply(&found, &all, &want).unwrap();
                // Without SDC_ALLOW_CHANGES, so Windows may not quietly change anything.
                let rc = unsafe { SetDisplayConfig(p.len() as u32, p.as_ptr(), m.len() as u32, m.as_ptr(), SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_VALIDATE) };
                println!("{mode:?} {pc2}: {want:?} exact {rc}, allowing changes {}", set(&p, &m, SDC_VALIDATE));
                assert_eq!(set(&p, &m, SDC_VALIDATE), 0);
            }
        }
    }
}
