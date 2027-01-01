//! Control window, the same on both desktops. Every control is a real button (keyboard and screen readers work), drawn by us.
//! It edits a draft; "Apply" saves it, and the service and the seat process act on the saved file.
use std::{cell::RefCell, collections::HashMap, mem::{size_of, zeroed}, ptr::{null, null_mut}, result::Result::Ok, time::{Duration, Instant, SystemTime}};
use windows_sys::{w, Win32::{
    Foundation::*,
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*, GdiPlus::*},
    System::{LibraryLoader::GetModuleHandleW, Memory::*, Registry::*, SystemServices::SS_OWNERDRAW},
    UI::{Controls::*, HiDpi::*, Input::{KeyboardAndMouse::*, *}, Shell::*, WindowsAndMessaging::*},
}};
use super::{audio, config::{self, Config, Mode, Side, Speaker}, devices::{self, Device, Monitor}, extras, icon::{self as logo, Look}, in_pc2, lang, seat2, service::{self, Action, State}, setup, update::{Installed, VERSION}, usb, wide};

// Their windows-sys features are not switched on for these few.
#[link(name = "user32")]
unsafe extern "system" { fn OpenClipboard(owner: HWND) -> BOOL; fn EmptyClipboard() -> BOOL; fn SetClipboardData(format: u32, data: HANDLE) -> HANDLE; fn CloseClipboard() -> BOOL; }
#[link(name = "kernel32")]
unsafe extern "system" { fn GetLocalTime(t: *mut SYSTEMTIME); }
const CF_UNICODETEXT: u32 = 13;

const MODES: [(Mode, u16, &str, &str); 3] = [
    (Mode::Clone, 0xE8C8, "Clone", "Same picture on both monitors"),
    (Mode::Extend, 0xE7F4, "Extend", "One person, both monitors"),
    (Mode::Dual, 0xE716, "Two people", "Own screen, input and account"),
];
const SIDES: [(Side, &str); 3] = [(Side::Both, "Both"), (Side::Left, "Left"), (Side::Right, "Right")];
const ACTIONS: [(Action, &str); 3] = [(Action::Start, "Start"), (Action::Stop, "Stop"), (Action::Restart, "Restart")];
const TOGGLES: [(&str, &str); 3] = [
    ("Share clipboard", "Each person can see what the other one copies."),
    ("Keep awake", "The PC does not sleep while PC 2 is in use."),
    ("Notifications", "Tells you when PC 2 or a device comes or goes."),
];
/// The numbers of the hotkeys are their places here.
const HOTKEYS: [(VIRTUAL_KEY, &str, &str); 2] = [(VK_F12, "Ctrl+Alt+Shift+F12", "Emergency recovery"), (VK_M, "Ctrl+Alt+Shift+M", "Open this window")];
/// Only in the tray menu, next to the numbers of the buttons that do the same.
const M_OPEN: usize = 1;
const M_EXIT: usize = 2;
const ID_STATUS: usize = 100;
const ID_MODE: usize = 101;
const ID_POWER: usize = 110;
const ID_ACCOUNT: usize = 111;
const ID_SETUP: usize = 112;
const ID_SPLIT: usize = 113;
const ID_APPLY: usize = 114;
const ID_CANCEL: usize = 115;
const ID_PAGE: usize = 116;
const ID_STAR: usize = 117;
const REPO: &str = "https://github.com/Hyunki6040/multiseat-com";
const ID_ACTION: usize = 120;
/// + person
const ID_SPEAKER: usize = 130;
/// + person * 3 + side
const ID_SIDE: usize = 140;
/// + person
const ID_TEST: usize = 150;
/// + person * 2 + (0 = less, 1 = more)
const ID_VOLUME: usize = 160;
const ID_TOGGLE: usize = 170;
/// + slot
const ID_SAVE: usize = 180;
const ID_LOAD: usize = 190;
const ID_PREVIOUS: usize = 200;
const ID_DIAGNOSE: usize = 201;
const ID_RECOVER: usize = 202;
const ID_STRAY: usize = 203;
/// + `Ui::slot`: one number per device or monitor for as long as the window lives, so a changing list never renames a card.
const ID_CARD: usize = 1000;
const TICK: usize = 1;
/// Seconds until a newly installed version counts: the updater takes one back that fails in its first six, which our running it would prevent.
const TRIAL: u32 = 1;
const WM_TRAY: u32 = WM_APP + 2;
/// `service::control` is finished; lparam = boxed result.
const WM_CONTROLLED: u32 = WM_APP + 4;
/// A test sound is over; lparam likewise.
const WM_TESTED: u32 = WM_APP + 5;
const ORANGE: u32 = 0xFFF5_8A1F;
/// Size of the content in 96-dpi units. The window is never any other size than this x scale, see `fit`.
const W: i32 = 920;
const H: i32 = 660;
const STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
/// Tests must never meet the window somebody is using.
const CLASS: *const u16 = if cfg!(test) { w!("multiseat-comControlTest") } else { w!("multiseat-comControl") };

struct Theme { bg: u32, panel: u32, card: u32, hover: u32, line: u32, text: u32, dim: u32, accent: u32, soft: u32 }
const LIGHT: Theme = Theme { bg: 0xFFF4F5F8, panel: 0xFFFFFFFF, card: 0xFFF6F7FA, hover: 0xFFECEEF4, line: 0xFFDDE0E8, text: 0xFF1A1D26, dim: 0xFF5C6373, accent: 0xFF3056D3, soft: 0xFFE8EDFD };
const DARK: Theme = Theme { bg: 0xFF14161B, panel: 0xFF1D2027, card: 0xFF272B34, hover: 0xFF313641, line: 0xFF383D49, text: 0xFFF1F3F7, dim: 0xFFA5ACBA, accent: 0xFF86A4FF, soft: 0xFF29345A };

/// A card with the mouse button down on it; `live` once it moved past the drag threshold. `grab` = pointer inside the card.
struct Drag { key: String, button: isize, start: POINT, grab: POINT, live: bool, over: Option<usize>, ghost: isize }

/// `base` = the settings as last read from the file, `cfg` = the draft on screen.
#[derive(Default)]
struct Ui {
    base: Config, cfg: Config, seen: Option<SystemTime>,
    devs: Vec<Device>, mons: Vec<Monitor>, speakers: Vec<Speaker>, slots: Vec<String>, who: [String; 2],
    active: HashMap<String, Instant>, raw: HashMap<usize, String>, badges: Vec<(String, Instant)>,
    hover: isize, dark: bool, scale: f32, dpi: u32, size: (i32, i32), moving: bool, ticks: u32,
    /// 0 = who has what, 1 = settings.
    page: usize,
    /// `note` = something went wrong, `info` = something went well and for how long to say so. The next click clears both.
    drag: Option<Drag>, note: String, info: Option<(String, Instant)>, shown: String, problem: String,
    /// Sessions PC 2's account is signed in to besides PC 2, see `seat2::leftovers`.
    stray: Vec<u32>,
    state: Option<State>, busy: Option<Action>, testing: Option<usize>,
    /// Since when a saved change is on its way, the settings before it, and the problem that was already there.
    applying: Option<(Instant, Config, String)>,
    /// What `extras` has: names of the profiles, and whether there are earlier settings.
    profiles: [Option<String>; 3], previous: bool,
    hotkeys: [bool; 2],
    /// What the tray icon shows, None = it is not there. `news` waits for it.
    tray: Option<(Look, String)>, news: String, watch: Watch,
    /// Menus and dialogs open right now.
    modal: u32,
    /// `waiting` = for how many seconds a newer version is installed; `restart` = start it when this window is gone, visible or not.
    installed: Option<Installed>, waiting: u32, restart: Option<bool>,
}
thread_local!(static UI: RefCell<Option<Ui>> = const { RefCell::new(None) });
fn ui<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> { UI.with(|u| u.try_borrow_mut().ok().and_then(|mut u| u.as_mut().map(f))) }

// ---- decisions ----
fn has(c: &Config, id: &str) -> bool { c.pc2.iter().any(|x| x.0 == id) }
fn differ(a: &Config, b: &Config) -> bool {
    let key = |c: &Config| { let mut c = c.clone(); c.pc2.sort(); c };
    key(a) != key(b)
}
/// Three-way: what this user changed (`base` to `mine`) on top of what the file says now.
fn merge(base: &Config, mine: &Config, new: &Config) -> Config {
    fn three<T: Clone + PartialEq>(b: &T, m: &T, n: &mut T) { if m != b { *n = m.clone() } }
    let mut c = new.clone();
    c.pc2.retain(|x| has(mine, &x.0) || !has(base, &x.0));
    for x in &mine.pc2 { if !has(base, &x.0) && !has(new, &x.0) { c.pc2.push(x.clone()) } }
    for i in 0..2 {
        let (b, m, n) = (&base.speakers[i], &mine.speakers[i], &mut c.speakers[i]);
        if m.id != b.id { (n.id, n.name) = (m.id.clone(), m.name.clone()) }
        three(&b.side, &m.side, &mut n.side);
        three(&base.volume[i], &mine.volume[i], &mut c.volume[i]);
    }
    three(&base.on, &mine.on, &mut c.on);
    three(&base.mode, &mine.mode, &mut c.mode);
    three(&base.monitor, &mine.monitor, &mut c.monitor);
    three(&base.clipboard, &mine.clipboard, &mut c.clipboard);
    three(&base.awake, &mine.awake, &mut c.awake);
    three(&base.notify, &mine.notify, &mut c.notify);
    c
}
/// Stored settings `p` as a change of `base`, without hand-overs that are not possible now, and what was left out for that.
fn adopt(base: &Config, p: &Config, devs: &[Device], mons: &[Monitor]) -> (Config, String) {
    let (mut c, mut gone) = (merge(base, p, base), vec![]);
    c.pc2.retain(|x| { let keep = has(base, &x.0) || devs.iter().any(|d| d.id == x.0 && !d.nodes.is_empty()); if !keep { gone.push(x.1.clone()) } keep });
    if c.monitor != base.monitor && !c.monitor.is_empty() && !mons.iter().any(|m| m.id == c.monitor) { c.monitor = base.monitor.clone(); gone.push("PC 2's monitor".into()) }
    (c, if gone.is_empty() { String::new() } else { format!("Left out because they are unplugged: {}", gone.join(", ")) })
}
#[derive(PartialEq, Debug)]
enum Route { Here, Seat, Direct, Nobody }
/// Who can play the test sound of `person`, asked by person `me`. Only the seat gets past the split; only the own, saved sound shows that the split works.
fn route(me: usize, person: usize, running: bool, base: &Config, draft: &Config) -> Route {
    let set = |c: &Config| (c.speakers[person].id.clone(), c.speakers[person].side);
    if running && me == person && base.on && base.mode == Mode::Dual && set(base) == set(draft) { Route::Here }
    else if running { Route::Seat } else if me == 0 { Route::Direct } else { Route::Nobody }
}
/// Decides what the tray messages tell: only what changed, never what was so when this window started.
#[derive(Default)]
struct Watch { last: Option<(bool, bool, String)>, missing: HashMap<String, u8>, said: Vec<(String, Instant)> }
impl Watch {
    /// Once a second. `live` = two people should be at work and the service runs, `up` = PC 2 is there, `devs` = PC 2's (id, name, connected).
    fn look(&mut self, live: bool, up: bool, problem: &str, devs: &[(String, String, bool)], now: Instant) -> Vec<String> {
        let mut news: Vec<String> = vec![];
        if let Some((was_live, was_up, was)) = self.last.replace((live, up, problem.into())) {
            if live && was_live && up != was_up { news.push(if up { "PC 2 has started." } else { "PC 2 has ended." }.into()) }
            if !problem.is_empty() && problem != was { news.push(problem.into()) }
        }
        self.missing.retain(|id, _| live && devs.iter().any(|d| d.0 == *id));
        for (id, name, on) in devs.iter().filter(|_| live) {
            if *on { self.missing.insert(id.clone(), 0); }
            // Counted, because a device that changes hands is away for a moment.
            else if let Some(n) = self.missing.get_mut(id) { *n += 1; if *n > 3 { self.missing.remove(id); news.push(format!("A PC 2 device was unplugged: {name}")) } }
        }
        self.said.retain(|s| now - s.1 < Duration::from_secs(10));
        news.retain(|n| !self.said.iter().any(|s| s.0 == *n));
        self.said.extend(news.iter().map(|n| (n.clone(), now)));
        news
    }
}
fn toggles(c: &mut Config) -> [&mut bool; 3] { [&mut c.clipboard, &mut c.awake, &mut c.notify] }
fn mode_name(m: Mode) -> &'static str { MODES.iter().find(|x| x.0 == m).unwrap().2 }
/// PC 1 without a keyboard or mouse would have no way to take one back.
fn keeps_input(c: &Config, devs: &[Device]) -> Result<(), String> {
    let left = |f: fn(&Device) -> bool| devs.iter().any(|d| f(d) && !d.nodes.is_empty() && !has(c, &d.id));
    if left(|d| d.keyboard) && left(|d| d.mouse) { Ok(()) } else { Err("PC 1 must keep at least one keyboard and one mouse.".into()) }
}
/// Windows starts no driver we could read a Bluetooth keyboard or mouse through (hidclass.sys leaves RawDeviceOK off).
const NOT_USB: &str = "Bluetooth devices do not work on PC 2 yet. Use a USB device or a USB receiver.";
/// May `c` replace `file`? Only new hand-overs are judged: an unplugged device of old must not block other changes.
fn check(file: &Config, c: &Config, devs: &[Device], mons: &[Monitor]) -> Result<(), String> {
    let added: Vec<_> = c.pc2.iter().filter(|x| !has(file, &x.0)).collect();
    if let Some(x) = added.iter().find(|x| !devs.iter().any(|d| d.id == x.0 && !d.nodes.is_empty())) { return Err(format!("Not saved. Unplugged device: {}", x.1)) }
    if added.iter().any(|x| devs.iter().any(|d| d.id == x.0 && !d.usb)) { return Err(NOT_USB.into()) }
    if !added.is_empty() { keeps_input(c, devs)? }
    if c.monitor != file.monitor && !c.monitor.is_empty() && !mons.iter().any(|m| m.id == c.monitor) { return Err("Not saved. The chosen monitor was unplugged.".into()) }
    Ok(())
}
/// PC 2's monitor under these settings; the same choice as `devices::pc2_monitor`, but also while the desktop is cloned.
fn pc2_monitor<'a>(mons: &'a [Monitor], want: &str) -> Option<&'a Monitor> {
    let real: Vec<&Monitor> = mons.iter().filter(|m| m.real).collect();
    if real.len() < 2 { return None }
    real.iter().find(|m| m.id == want).or(real.iter().find(|m| m.rect != real[0].rect)).or(real.get(1)).copied()
}
#[derive(PartialEq, Debug)]
enum Drop { Nothing, Refused(String), Move(Config) }
/// Device or monitor `key` let go over person `to`'s panel (None = elsewhere): the new draft, or why not.
fn drop_on(base: &Config, draft: &Config, devs: &[Device], mons: &[Monitor], key: &str, to: Option<usize>) -> Drop {
    let Some(to) = to else { return Drop::Nothing };
    let mut c = draft.clone();
    if let Some(d) = devs.iter().find(|d| d.id == key) {
        if has(draft, key) == (to == 1) { return Drop::Nothing }
        if to == 0 { c.pc2.retain(|x| x.0 != key); return Drop::Move(c) }
        if !d.usb { return Drop::Refused(NOT_USB.into()) }
        // As saved if it was there before, so that dragging back leaves nothing to apply.
        c.pc2.push(base.pc2.iter().find(|x| x.0 == key).cloned().unwrap_or((d.id.clone(), d.name.clone())));
        // Only losing a keyboard needs another keyboard to stay, likewise for a mouse.
        let left = |f: fn(&Device) -> bool| !f(d) || devs.iter().any(|x| f(x) && !x.nodes.is_empty() && !has(&c, &x.id));
        return if left(|d| d.keyboard) && left(|d| d.mouse) { Drop::Move(c) } else { Drop::Refused("PC 1 must keep at least one keyboard and one mouse.".into()) };
    }
    if !mons.iter().any(|m| m.id == key && m.real) { return Drop::Nothing }
    let Some(now) = pc2_monitor(mons, &draft.monitor) else { return if to == 1 { Drop::Refused("This is the only monitor, so it cannot be handed over.".into()) } else { Drop::Nothing } };
    if (now.id == key) == (to == 1) { return Drop::Nothing }
    // PC 2 always has exactly one: giving it one returns the other, taking it away hands over another.
    let next = if to == 1 { key } else {
        let mut others = mons.iter().filter(|m| m.real && m.id != key);
        let main = others.next();
        others.next().or(main).map_or("", |m| &m.id)
    };
    c.monitor = if pc2_monitor(mons, &base.monitor).is_some_and(|m| m.id == next) { base.monitor.clone() } else { next.into() };
    Drop::Move(c)
}
/// Window place and scale of the content: always W x H at this dpi, smaller only if the work area is, and inside it.
fn fit(work: RECT, dpi: u32, frame: (i32, i32), at: (i32, i32)) -> ([i32; 4], f32) {
    let (ww, wh) = (work.right - work.left, work.bottom - work.top);
    let scale = (dpi as f32 / 96.0).min((ww - frame.0) as f32 / W as f32).min((wh - frame.1) as f32 / H as f32).max(0.25);
    let (w, h) = ((W as f32 * scale) as i32 + frame.0, (H as f32 * scale) as i32 + frame.1);
    ([at.0.min(work.right - w).max(work.left), at.1.min(work.bottom - h).max(work.top), w, h], scale)
}

impl Ui {
    fn theme(&self) -> &'static Theme { if self.dark { &DARK } else { &LIGHT } }
    fn px(&self, v: i32) -> i32 { (v as f32 * self.scale).round() as i32 }
    fn pending(&self) -> bool { differ(&self.base, &self.cfg) }
    fn card(&self, key: &str) -> usize { ID_CARD + self.slots.iter().position(|s| s == key).unwrap_or(0) }
    fn key(&self, id: usize) -> Option<&str> { self.slots.get(id.checked_sub(ID_CARD)?).map(String::as_str) }
    /// Whose card it is in these settings (0 or 1).
    fn owner(&self, c: &Config, key: &str) -> usize {
        if self.devs.iter().any(|d| d.id == key) { has(c, key) as usize } else { pc2_monitor(&self.mons, &c.monitor).is_some_and(|m| m.id == key) as usize }
    }
    fn changed(&self, key: &str) -> bool { self.owner(&self.base, key) != self.owner(&self.cfg, key) }
    fn number(&self, m: &Monitor) -> usize { self.mons.iter().filter(|o| o.real && o.id < m.id).count() + 1 }

    /// Looks at the hardware again; true if a card changed.
    fn refresh(&mut self) -> bool {
        let mut devs = devices::list();
        // Devices with the driver for PC 2 have left the keyboard and mouse lists.
        for (_, node) in usb::taken() {
            let Some((id, name, usb)) = devices::physical(&node) else { continue };
            let i = devs.iter().position(|d| d.id == id).unwrap_or_else(|| { devs.push(Device { id, name, keyboard: false, mouse: false, usb, nodes: vec![] }); devs.len() - 1 });
            let (k, m) = devices::boot_kind(&node);
            devs[i].keyboard |= k;
            devs[i].mouse |= m;
            devs[i].nodes.push(node);
        }
        // Keep the cards of unplugged ones that are PC 2's, and of those changing hands right now.
        let old = self.applying.as_ref().map(|a| &a.1);
        for (id, name) in self.cfg.pc2.iter().chain(&self.base.pc2).chain(old.into_iter().flat_map(|c| &c.pc2)) {
            if devs.iter().any(|d| d.id == *id) { continue }
            let kind = self.devs.iter().find(|d| d.id == *id).map_or((false, false), |d| (d.keyboard, d.mouse));
            devs.push(Device { id: id.clone(), name: name.clone(), keyboard: kind.0, mouse: kind.1, usb: true, nodes: vec![] });
        }
        devs.sort_by_key(|d| (!d.keyboard, d.mouse, d.name.clone(), d.id.clone()));
        let (mons, speakers) = if in_pc2() { config::hardware() } else { (devices::monitors(), audio::speakers()) };
        let new = devs != self.devs || mons != self.mons || speakers != self.speakers;
        (self.devs, self.mons, self.speakers) = (devs, mons, speakers);
        for k in self.devs.iter().map(|d| &d.id).chain(self.mons.iter().map(|m| &m.id)) { if !self.slots.contains(k) { self.slots.push(k.clone()) } }
        let me = std::env::var("USERNAME").unwrap_or_default();
        let who = if in_pc2() { [config::console_user(), me] } else { [me, seat2::stored_user().unwrap_or_default()] };
        self.raw.clear();
        std::mem::replace(&mut self.who, who) != self.who || new
    }
    /// Looks at the stored profiles again; true if something changed.
    fn stored(&mut self) -> bool {
        let new = (extras::profiles(), extras::previous().is_some());
        let changed = (&self.profiles, self.previous) != (&new.0, new.1);
        (self.profiles, self.previous) = new;
        changed
    }
    /// PC 2's account is stored per Windows account: whoever sits here for the first time has none yet.
    fn no_account(&self) -> bool { !in_pc2() && self.cfg.mode == Mode::Dual && self.who[1].is_empty() }
    fn hush(&mut self) { self.note.clear(); self.info = None }
    fn inform(&mut self, s: &str) { self.info = Some((s.into(), Instant::now())) }
    /// Takes over what the file says now and keeps this user's pending changes. False = nothing new.
    fn reload(&mut self) -> bool {
        let (stamp, new) = (config::stamp(), Config::load());
        // Caught between truncating and writing: look again at the next tick.
        if stamp.is_some() && new == Config::default() { return false }
        self.seen = stamp;
        if !differ(&new, &self.base) { return false }
        self.cfg = merge(&self.base, &self.cfg, &new);
        self.base = new;
        true
    }
    fn apply(&mut self) -> Result<(), String> {
        self.reload();
        self.refresh();
        self.save(self.cfg.clone())
    }
    /// One change on top of the saved settings, without waiting for "Apply".
    fn at_once(&mut self, f: impl FnOnce(&mut Config)) -> Result<(), String> {
        self.reload();
        let mut c = self.base.clone();
        f(&mut c);
        self.save(c)
    }
    /// `new` becomes the saved settings; whatever else the draft changes stays pending.
    fn save(&mut self, new: Config) -> Result<(), String> {
        check(&self.base, &new, &self.devs, &self.mons)?;
        new.save()?;
        self.seen = config::stamp();
        self.cfg = merge(&self.base, &self.cfg, &new);
        let old = std::mem::replace(&mut self.base, new);
        self.state = Some(service::state());
        if matches!(self.state, Some(State::Running | State::Busy)) { self.applying = Some((Instant::now(), old, self.problem.clone())) }
        else { self.applying = None; self.note = format!("Saved. It takes effect once {}.", if self.state == Some(State::Missing) { "the service is installed" } else { "the service is started" }) }
        Ok(())
    }
    /// As far as this window can see. Sound is not visible, it only gets the time it needs.
    fn arrived(&self) -> bool {
        let c = &self.base;
        let real: Vec<&Monitor> = self.mons.iter().filter(|m| m.real).collect();
        let screens = !c.on || match c.mode {
            Mode::Clone => real.iter().all(|m| m.rect == real[0].rect),
            Mode::Extend => real.len() < 2 || real.iter().any(|m| m.rect != real[0].rect),
            Mode::Dual => pc2_monitor(&self.mons, &c.monitor).is_some_and(|m| m.rect != real[0].rect) && (in_pc2() || seat2::child_session().is_some()),
        };
        screens && usb::plan(c) == Default::default()
    }
    fn status(&self) -> (String, bool) {
        if let Some(d) = self.drag.as_ref().filter(|d| d.live) {
            return match drop_on(&self.base, &self.cfg, &self.devs, &self.mons, &d.key, d.over) {
                Drop::Refused(e) => (e, true),
                Drop::Move(_) => (format!("Drop it here to hand it to PC {}.", d.over.unwrap_or(0) + 1), false),
                Drop::Nothing => ("Drop it on the other side to hand it over. Esc: cancel".into(), false),
            };
        }
        if !self.note.is_empty() { return (self.note.clone(), true) }
        if let Some(p) = self.testing { return (format!("Testing PC {}'s sound...", p + 1), false) }
        if let Some((s, _)) = self.info.as_ref().filter(|i| i.1.elapsed().as_secs() < 5) { return (s.clone(), false) }
        if self.applying.is_some() { return ("Applying...".into(), false) }
        if self.pending() && self.waiting >= TRIAL { return ("A new version is installed. This window restarts once you apply or cancel your changes.".into(), false) }
        if self.pending() { return ("You have pending changes. Press 'Apply' to use them.".into(), true) }
        if self.no_account() { return ("No PC 2 account is stored for you yet. Enter it once under 'Set PC 2 account'.".into(), true) }
        self.saved_status()
    }
    fn trouble(&self) -> String {
        if !self.problem.is_empty() || self.stray.is_empty() { return self.problem.clone() }
        let what = "account is also signed in on another screen. Apps open there (Chrome, Steam, ...) will freeze or not open on PC 2.";
        if in_pc2() { format!("This {what} Press 'Sign out leftovers'.") } else { format!("PC 2's {what} Press 'Sign out leftovers' in the multiseatcom window on PC 2.") }
    }
    /// How the saved settings are doing, whatever is going on in this window.
    fn saved_status(&self) -> (String, bool) {
        let trouble = self.trouble();
        if !trouble.is_empty() { return (trouble, true) }
        match (self.base.on, self.state) {
            (false, _) => ("Off. Switch it on and press 'Apply' to start the chosen mode.".into(), false),
            (_, Some(State::Running)) => (format!("Running in {} mode", mode_name(self.base.mode)), false),
            (_, Some(State::Busy)) => ("The service is getting ready.".into(), false),
            _ => ("The service is not running, so the settings have no effect.".into(), true),
        }
    }
    /// The tray icon and its text.
    fn face(&self) -> (Look, String) {
        let look = if !self.trouble().is_empty() { Look::Problem } else if self.base.on && self.state == Some(State::Running) { Look::On } else { Look::Off };
        (look, if !self.base.on && self.trouble().is_empty() { "Off".into() } else { self.saved_status().0 })
    }
    /// Nobody would miss this window for a moment.
    fn idle(&self) -> bool { !self.pending() && self.drag.is_none() && !self.moving && self.busy.is_none() && self.applying.is_none() && self.testing.is_none() && self.modal == 0 }
}

fn is_dark() -> bool {
    let (mut v, mut n) = (1u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, null_mut(), &mut v as *mut u32 as _, &mut n) };
    v == 0
}

// ---- drawing ----
fn colorref(argb: u32) -> u32 { (argb & 0xFF) << 16 | argb & 0xFF00 | argb >> 16 & 0xFF }
fn fill(dc: HDC, r: &RECT, argb: u32) { unsafe { let b = CreateSolidBrush(colorref(argb)); FillRect(dc, r, b); DeleteObject(b); } }
fn round(dc: HDC, r: &RECT, radius: f32, face: u32, edge: u32, width: f32) {
    unsafe {
        let (mut g, mut p, mut b, mut pen) = (null_mut(), null_mut(), null_mut(), null_mut());
        if GdipCreateFromHDC(dc, &mut g) != 0 { return }
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipCreatePath(FillModeAlternate, &mut p);
        let (i, d) = (width / 2.0, radius * 2.0);
        let (l, t, rt, bt) = (r.left as f32 + i, r.top as f32 + i, r.right as f32 - i - 1.0, r.bottom as f32 - i - 1.0);
        for (x, y, a) in [(l, t, 180.0), (rt - d, t, 270.0), (rt - d, bt - d, 0.0), (l, bt - d, 90.0)] { GdipAddPathArc(p, x, y, d, d, a, 90.0); }
        GdipClosePathFigure(p);
        GdipCreateSolidFill(face, &mut b);
        GdipFillPath(g, b.cast(), p);
        GdipCreatePen1(edge, width, UnitPixel, &mut pen);
        GdipDrawPath(g, pen, p);
        GdipDeletePen(pen); GdipDeleteBrush(b.cast()); GdipDeletePath(p); GdipDeleteGraphics(g);
    }
}
fn label(dc: HDC, s: &str, r: RECT, px: i32, weight: i32, argb: u32, flags: u32, icon: bool) {
    unsafe {
        let (known, face) = if icon { (None, wide("Segoe Fluent Icons")) } else { (lang::find(s), wide(&lang::tr("Segoe UI"))) };
        let text = wide(known.as_deref().unwrap_or(s));
        let font = |px: i32| CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, face.as_ptr());
        let mut old = SelectObject(dc, font(px));
        // The layout is made for English: a longer translation gets smaller letters, down to 70 %.
        if known.is_some() && flags & DT_SINGLELINE != 0 {
            let (mut need, have): (RECT, i32) = (zeroed(), r.right - r.left);
            DrawTextW(dc, text.as_ptr(), -1, &mut need, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
            if need.right > have { DeleteObject(SelectObject(dc, old)); old = SelectObject(dc, font((px * have / need.right - 1).max(px * 7 / 10))) }
        }
        SetBkMode(dc, TRANSPARENT as _);
        SetTextColor(dc, colorref(argb));
        let mut r = r;
        DrawTextW(dc, text.as_ptr(), -1, &mut r, flags | DT_NOPREFIX);
        DeleteObject(SelectObject(dc, old));
    }
}
fn icon(dc: HDC, code: u16, r: RECT, px: i32, argb: u32) { label(dc, &String::from_utf16_lossy(&[code]), r, px, 400, argb, DT_CENTER | DT_VCENTER | DT_SINGLELINE, true) }
/// Draws through a bitmap so nothing flickers.
fn buffered(dc: HDC, r: RECT, f: impl FnOnce(HDC)) {
    unsafe {
        let (m, w, h) = (CreateCompatibleDC(dc), r.right - r.left, r.bottom - r.top);
        let b = CreateCompatibleBitmap(dc, w, h);
        let old = SelectObject(m, b);
        SetViewportOrgEx(m, -r.left, -r.top, null_mut());
        f(m);
        SetViewportOrgEx(m, 0, 0, null_mut());
        BitBlt(dc, r.left, r.top, w, h, m, 0, 0, SRCCOPY);
        DeleteObject(SelectObject(m, old));
        DeleteDC(m);
    }
}

// ---- layout, in 96-dpi units ----
const PANEL: [i32; 4] = [24, 184, 430, 346]; // PC 1's; PC 2's is STEP further right
const STEP: i32 = 442;
fn rect(r: [i32; 4], scale: f32) -> RECT { let p = |v: i32| (v as f32 * scale).round() as i32; RECT { left: p(r[0]), top: p(r[1]), right: p(r[0] + r[2]), bottom: p(r[1] + r[3]) } }
fn kind(d: &Device) -> &'static str { match (d.keyboard, d.mouse) { (true, true) => "Keyboard + mouse", (true, _) => "Keyboard", (_, true) => "Mouse", _ => "Input device" } }
fn speaker_name(s: &Speaker) -> &str { if s.id.is_empty() { "Default" } else { &s.name } }
/// The settings page: sound, options, profiles, help.
const SHEETS: [([i32; 4], &str); 4] = [([24, 96, 430, 172], "Volume"), ([24, 280, 430, 298], "Options"), ([466, 96, 430, 250], "Profiles"), ([466, 358, 430, 220], "When something goes wrong")];
fn percent(v: u8) -> String { if v == 0 { "Muted".into() } else { format!("{v}%") } }
struct Control { id: usize, at: [i32; 4], name: String, enabled: bool }
/// Every control in tab order, with its accessible name.
fn controls(u: &Ui) -> Vec<Control> {
    let mut v: Vec<Control> = vec![];
    let mut add = |id, at, name: String, enabled| v.push(Control { id, at, name, enabled });
    let (c, b) = (&u.cfg, &u.base);
    let mark = |changed: bool| if changed { ", pending" } else { "" };
    let sel = |on: bool, changed: bool| if on { format!(", selected{}", mark(changed)) } else { String::new() };
    let stray = in_pc2() && !u.stray.is_empty();
    add(ID_STATUS, [24, 48, if stray { 690 } else { 872 }, 34], u.status().0, true);
    if stray { add(ID_STRAY, [726, 50, 170, 30], "Sign out leftovers".into(), true) }
    add(ID_STAR, [458, 16, 152, 30], "Star multiseatcom on GitHub, opens the browser".into(), true);
    add(ID_PAGE, [620, 16, 110, 30], if u.page == 0 { "Settings" } else { "Back" }.into(), true);
    add(ID_POWER, [740, 16, 156, 30], format!("{}{}", if c.on { "On, press to switch off" } else { "Off, press to switch on" }, mark(c.on != b.on)), true);
    if u.page == 0 {
        for (i, m) in MODES.iter().enumerate() { add(ID_MODE + i, [24 + i as i32 * 294, 84, 284, 66], format!("{} mode, {}{}", m.2, m.3, sel(c.mode == m.0, c.mode != b.mode)), true) }
        for s in 0..2 {
            let (x, y) = (PANEL[0] + s as i32 * STEP + 16, PANEL[1]);
            let hint = format!("Ctrl+{} arrow: hand over to PC {}", if s == 0 { "Right" } else { "Left" }, 2 - s);
            // shortcut: at most 4 monitors and 6 devices per person are shown, add scrolling when someone owns more.
            let mons: Vec<&Monitor> = u.mons.iter().filter(|m| m.real && u.owner(c, &m.id) == s).take(4).collect();
            let w = (398 - 8 * (mons.len().max(2) as i32 - 1)) / mons.len().max(2) as i32;
            for (i, m) in mons.iter().enumerate() { add(u.card(&m.id), [x + i as i32 * (w + 8), y + 46, w, 58], format!("Monitor {}, {}, PC {}{}. Press to show the numbers on the screens. {hint}", u.number(m), m.name, s + 1, mark(u.changed(&m.id))), true) }
            for (i, d) in u.devs.iter().filter(|d| u.owner(c, &d.id) == s).take(6).enumerate() {
                let i = i as i32;
                add(u.card(&d.id), [x + i % 2 * 203, y + 112 + i / 2 * 60, 195, 54], format!("{}, {}{}, PC {}{}. {hint}", d.name, kind(d), if d.nodes.is_empty() { ", unplugged" } else { "" }, s + 1, mark(u.changed(&d.id))), true);
            }
            let (now, was) = (&c.speakers[s], &b.speakers[s]);
            add(ID_SPEAKER + s, [x, y + 296, 134, 36], format!("PC {} speaker: {}{}, press for a list", s + 1, speaker_name(now), mark(now.id != was.id)), true);
            add(ID_TEST + s, [x + 140, y + 296, 56, 36], format!("Test PC {}'s sound", s + 1), true);
            for (i, k) in SIDES.iter().enumerate() { add(ID_SIDE + s * 3 + i, [x + 202 + i as i32 * 67, y + 296, 62, 36], format!("PC {} sound: {}{}", s + 1, k.1, sel(now.side == k.0, now.side != was.side)), true) }
        }
        add(ID_SPLIT, [24, 542, 268, 36], "Split one speaker, PC 1 left, PC 2 right".into(), true);
        if !in_pc2() {
            add(ID_ACCOUNT, [302, 542, 160, 36], format!("PC 2 account, {}", if u.who[1].is_empty() { "not set" } else { &u.who[1] }), true);
            add(ID_SETUP, [472, 542, 160, 36], if u.state == Some(State::Missing) { "Install service" } else { "Reinstall service" }.into(), true);
        }
    } else {
        let at = |sheet: usize, x: i32, y: i32, w: i32, h: i32| [SHEETS[sheet].0[0] + 16 + x, SHEETS[sheet].0[1] + y, w, h];
        for s in 0..2 {
            for (i, what) in ["down", "up"].iter().enumerate() { add(ID_VOLUME + s * 2 + i, at(0, 100 + i as i32 * 258, 44 + s as i32 * 48, 40, 40), format!("PC {} volume {what}, now {}{}", s + 1, percent(c.volume[s]), mark(c.volume[s] != b.volume[s])), true) }
        }
        let (now, was) = (toggles(&mut c.clone()).map(|x| *x), toggles(&mut b.clone()).map(|x| *x));
        for (i, x) in TOGGLES.iter().enumerate() { add(ID_TOGGLE + i, at(1, 0, 46 + i as i32 * 80, 398, 72), format!("{}, {}{}. {}", x.0, if now[i] { "On" } else { "Off" }, mark(now[i] != was[i]), x.1), true) }
        for (i, p) in u.profiles.iter().enumerate() {
            let (y, name) = (46 + i as i32 * 48, p.as_deref().unwrap_or("Empty"));
            add(ID_SAVE + i, at(2, 226, y, 72, 40), format!("Save the settings shown to profile {}, {name}", i + 1), true);
            add(ID_LOAD + i, at(2, 306, y, 92, 40), format!("Load profile {}, {name}", i + 1), p.is_some());
        }
        add(ID_PREVIOUS, at(2, 0, 194, 398, 40), "Back to the previous settings".into(), u.previous);
        add(ID_RECOVER, at(3, 0, 46, 195, 40), "Emergency recovery, switch off and give every device back to PC 1".into(), true);
        add(ID_DIAGNOSE, at(3, 203, 46, 195, 40), "Copy diagnostics".into(), true);
    }
    if u.state.is_some_and(|s| s != State::Missing) {
        for (i, a) in ACTIONS.iter().enumerate() {
            let fits = u.busy.is_none() && u.state == Some(if a.0 == Action::Start { State::Stopped } else { State::Running });
            add(ID_ACTION + i, [200 + i as i32 * 92, 598, 86, 36], format!("{} service", a.1), fits);
        }
    }
    let pending = u.pending();
    add(ID_CANCEL, [636, 594, 124, 42], "Cancel, back to the saved settings".into(), pending);
    add(ID_APPLY, [772, 594, 124, 42], "Apply".into(), pending);
    v
}
/// Creates, moves and removes controls to match `controls`; focus stays where it was. Nothing moves under a drag, the end of the drag calls again.
fn sync(hwnd: HWND) {
    let Some((want, scale, dragging)) = ui(|u| { u.shown = u.status().0; (controls(u), u.scale, u.drag.is_some()) }) else { return };
    unsafe {
        let status = GetDlgItem(hwnd, ID_STATUS as i32);
        if dragging { SetWindowTextW(status, wide(&lang::tr(&want[0].name)).as_ptr()); RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN); return }
        let focus = GetFocus();
        let ours = !focus.is_null() && IsChild(hwnd, focus) != 0;
        let mut c = GetWindow(hwnd, GW_CHILD);
        while !c.is_null() { let next = GetWindow(c, GW_HWNDNEXT); if !want.iter().any(|w| w.id as i32 == GetDlgCtrlID(c)) { DestroyWindow(c); } c = next }
        let mut last = HWND_TOP;
        for w in &want {
            let (r, name) = (rect(w.at, scale), wide(&lang::tr(&w.name)));
            let mut h = GetDlgItem(hwnd, w.id as i32);
            if h.is_null() {
                let (class, style) = if w.id == ID_STATUS { (w!("STATIC"), SS_OWNERDRAW) } else { (w!("BUTTON"), WS_TABSTOP | BS_OWNERDRAW as u32) };
                h = CreateWindowExW(0, class, name.as_ptr(), WS_CHILD | WS_VISIBLE | style, 0, 0, 0, 0, hwnd, w.id as HMENU, GetModuleHandleW(null()), null());
                if w.id >= ID_CARD { SetWindowSubclass(h, Some(card_proc), 1, 0); }
            } else if text_of(h) != name { SetWindowTextW(h, name.as_ptr()); }
            // The order of the children is the tab order.
            SetWindowPos(h, last, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_NOREDRAW);
            EnableWindow(h, w.enabled as BOOL);
            last = h;
        }
        if ours && (IsChild(hwnd, focus) == 0 || IsWindowEnabled(focus) == 0) { SetFocus(GetNextDlgTabItem(hwnd, if IsChild(hwnd, focus) != 0 { focus } else { null_mut() }, FALSE)); }
        RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
}
fn text_of(h: HWND) -> Vec<u16> { unsafe { let mut b = vec![0u16; GetWindowTextLengthW(h) as usize + 1]; GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32); b } }

const ONE: u32 = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
/// (face, edge, edge width) of a person's panel; it stands out while a card held over it would be accepted, or refused.
fn panel_look(u: &Ui, s: usize) -> (u32, u32, f32) {
    let t = u.theme();
    match u.drag.as_ref().filter(|d| d.live && d.over == Some(s)).map(|d| drop_on(&u.base, &u.cfg, &u.devs, &u.mons, &d.key, d.over)) {
        Some(Drop::Move(_)) => (t.soft, t.accent, 3.0),
        Some(Drop::Refused(_)) => (t.panel, ORANGE, 3.0),
        _ => (t.panel, t.line, 1.0),
    }
}
fn paint(dc: HDC, u: &Ui, rc: RECT) {
    let (t, at) = (u.theme(), |r| rect(r, u.scale));
    fill(dc, &rc, t.bg);
    label(dc, "multiseatcom", at([24, 16, 300, 34]), u.px(24), 700, t.text, ONE, false);
    label(dc, &format!("v{VERSION}"), at([208, 21, 100, 28]), u.px(13), 400, t.dim, ONE, false);
    if u.page == 0 {
        label(dc, "Drag a card to the other side to hand it over. 'Apply' makes it real for both of you.", at([24, 154, 872, 24]), u.px(13), 400, t.dim, ONE, false);
        for s in 0..2usize {
            let (x, y) = (PANEL[0] + s as i32 * STEP, PANEL[1]);
            let (face, edge, width) = panel_look(u, s);
            round(dc, &at([x, y, PANEL[2], PANEL[3]]), 12.0 * u.scale, face, edge, width * u.scale);
            label(dc, &format!("PC {}", s + 1), at([x + 16, y + 10, 70, 30]), u.px(18), 700, t.text, ONE, false);
            label(dc, &u.who[s], at([x + 82, y + 10, 332, 30]), u.px(14), 400, t.dim, ONE, false);
            if s == 1 && pc2_monitor(&u.mons, &u.cfg.monitor).is_none() { label(dc, "Connect one more monitor and it shows up here.", at([x + 16, y + 46, 398, 58]), u.px(13), 400, t.dim, ONE, false) }
            if !u.devs.iter().any(|d| u.owner(&u.cfg, &d.id) == s) { label(dc, "Drag a keyboard or mouse here.", at([x + 16, y + 112, 398, 54]), u.px(13), 400, t.dim, ONE, false) }
        }
    } else {
        for (r, name) in SHEETS {
            round(dc, &at(r), 12.0 * u.scale, t.panel, t.line, u.scale);
            label(dc, name, at([r[0] + 16, r[1] + 10, 398, 30]), u.px(16), 700, t.text, ONE, false);
        }
        let [x, y, ..] = SHEETS[0].0;
        for s in 0..2 {
            let (v, changed, y) = (u.cfg.volume[s], u.cfg.volume[s] != u.base.volume[s], y + 44 + s as i32 * 48);
            label(dc, &format!("PC {}", s + 1), at([x + 16, y, 40, 40]), u.px(14), 600, t.text, ONE, false);
            if changed { label(dc, "Pending", at([x + 57, y, 57, 40]), u.px(12), 600, t.accent, ONE, false) }
            round(dc, &at([x + 168, y + 16, 132, 8]), 4.0 * u.scale, t.card, t.line, u.scale);
            // Too short to be drawn round below this.
            if v > 5 { round(dc, &at([x + 168, y + 16, 132 * v as i32 / 100, 8]), 4.0 * u.scale, t.accent, t.accent, u.scale) }
            label(dc, &percent(v), at([x + 306, y, 60, 40]), u.px(14), 600, if changed { t.accent } else { t.text }, ONE | DT_CENTER, false);
        }
        label(dc, "Separate for each PC. 0 is mute.", at([x + 16, y + 140, 398, 22]), u.px(12), 400, t.dim, ONE, false);
        let [x, y, ..] = SHEETS[2].0;
        for (i, p) in u.profiles.iter().enumerate() { label(dc, p.as_deref().unwrap_or("Empty"), at([x + 16, y + 46 + i as i32 * 48, 218, 40]), u.px(13), if p.is_some() { 600 } else { 400 }, if p.is_some() { t.text } else { t.dim }, ONE, false) }
        let [x, y, ..] = SHEETS[3].0;
        label(dc, "Switches off at once and gives every device back to PC 1.\nOther settings stay as they are.", at([x + 16, y + 92, 398, 40]), u.px(12), 400, t.dim, DT_WORDBREAK | DT_EDITCONTROL, false);
        for (i, k) in HOTKEYS.iter().enumerate() {
            let y = y + 142 + i as i32 * 30;
            label(dc, k.1, at([x + 16, y, 160, 26]), u.px(13), 600, t.text, ONE, false);
            label(dc, &if u.hotkeys[i] { k.2.into() } else { format!("{} · key already taken", k.2) }, at([x + 180, y, 238, 26]), u.px(12), 400, if u.hotkeys[i] { t.dim } else { ORANGE }, ONE, false);
        }
    }
    let state = match (u.busy, u.state) {
        (Some(a), _) => format!("{} requested...", ACTIONS.iter().find(|x| x.0 == a).unwrap().1),
        (_, Some(State::Running)) => "Service running".into(),
        (_, Some(State::Busy)) => "Service getting ready".into(),
        (_, Some(State::Stopped)) => "Service stopped".into(),
        _ => "Service not installed".into(),
    };
    label(dc, &state, at([24, 598, 172, 36]), u.px(14), 600, t.text, ONE, false);
}

/// Card of a device or monitor in `r`; `back` = what is behind its corners, `gone` = it is in the user's hand right now.
fn draw_card(dc: HDC, u: &Ui, key: &str, r: RECT, back: u32, (hot, focus, gone): (bool, bool, bool)) {
    let (t, p) = (u.theme(), |v| u.px(v));
    let sub = |l: i32, top: i32, b: i32| RECT { left: r.left + p(l), top: r.top + p(top), right: r.right - p(6), bottom: r.top + p(b) };
    let (dev, mon) = (u.devs.iter().find(|d| d.id == key), u.mons.iter().find(|m| m.id == key));
    let (lit, changed) = (u.active.contains_key(key) || u.badges.iter().any(|b| b.0 == key), u.changed(key));
    let (edge, width) = if focus { (t.text, 2.0) } else if lit { (ORANGE, 2.5) } else if changed { (t.accent, 2.0) } else { (t.line, 1.0) };
    fill(dc, &r, back);
    round(dc, &r, 9.0 * u.scale, if gone { back } else if hot { t.hover } else { t.card }, edge, width * u.scale);
    if gone { return }
    let (sym, head, info) = match (dev, mon) {
        (Some(d), _) => (if d.keyboard { 0xE765 } else if d.mouse { 0xE962 } else { 0xE772 }, d.name.clone(), format!("{}{}", kind(d), if d.nodes.is_empty() { " · unplugged" } else { "" })),
        (_, Some(m)) => (0xE7F4, format!("Monitor {}", u.number(m)), m.name.clone()),
        _ => return,
    };
    // Three or more monitors for one person: no room for the picture.
    let l = if r.right - r.left < p(150) { 10 } else { 50 };
    let mid = ((r.bottom - r.top) as f32 / u.scale / 2.0) as i32;
    if l == 50 { icon(dc, sym, sub(8, 0, mid * 2).narrow(p(36)), p(20), if lit { ORANGE } else if mon.is_some() || changed { t.accent } else { t.dim }) }
    label(dc, &head, sub(l, mid - 20, mid), p(13), 600, t.text, ONE, false);
    label(dc, &if changed { format!("Pending · {info}") } else { info }, sub(l, mid, mid + 19), p(12), if changed { 600 } else { 400 }, if changed { t.accent } else { t.dim }, ONE, false);
}

fn draw_control(d: &DRAWITEMSTRUCT, u: &Ui) {
    let (t, p, id, r, dc) = (u.theme(), |v| u.px(v), d.CtlID as usize, d.rcItem, d.hDC);
    let off = d.itemState & ODS_DISABLED != 0;
    let (hot, focus) = (!off && (u.hover == d.hwndItem as isize || d.itemState & ODS_SELECTED != 0), d.itemState & ODS_FOCUS != 0 && d.itemState & ODS_NOFOCUSRECT == 0);
    let sub = |l: i32, top: i32, rt: i32, b: i32| RECT { left: p(l), top: p(top), right: r.right - p(rt), bottom: p(b) };
    let card = |back: u32, face: u32, edge: u32, w: f32| { fill(dc, &r, back); round(dc, &r, 9.0 * u.scale, face, if focus { t.text } else { edge }, if focus { 2.0 * u.scale } else { w * u.scale }) };
    let plain = |back: u32, sym: u16, s: &str| {
        card(back, if hot { t.hover } else if back != t.bg { t.card } else { t.panel }, t.line, 1.0);
        let h = ((r.bottom as f32) / u.scale).round() as i32;
        if sym != 0 { icon(dc, sym, sub(10, 0, 0, h).narrow(p(24)), p(15), t.accent) }
        label(dc, s, sub(if sym != 0 { 42 } else { 4 }, 0, 6, h), p(13), 600, if off { t.dim } else { t.text }, ONE | if sym != 0 { 0 } else { DT_CENTER }, false);
    };
    let on_accent = if u.dark { 0xFF10131A } else { 0xFFFFFFFF };
    match id {
        ID_STATUS => {
            let (s, warn) = u.status(); fill(dc, &r, t.bg); if warn { icon(dc, 0xE7BA, RECT { right: p(20), ..r }, p(14), ORANGE) } // Long error texts get two smaller lines.
            let s = lang::tr(&s);
            // Korean and Japanese letters are about twice as wide.
            let long = s.chars().map(|c| 1 + (c >= '\u{1100}' && !('\u{2000}'..'\u{2E80}').contains(&c)) as usize).sum::<usize>() > 100;
            label(dc, &s, RECT { left: if warn { p(26) } else { 0 }, ..r }, p(if long { 12 } else { 14 }), if warn { 600 } else { 400 }, if warn { t.text } else { t.dim }, if long { DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS } else { ONE }, false)
        }
        ID_MODE..=103 => {
            let (m, sym, name, info) = MODES[id - ID_MODE];
            let sel = u.cfg.mode == m;
            card(t.bg, if sel { t.soft } else if hot { t.hover } else { t.panel }, if sel { t.accent } else { t.line }, if sel { 2.0 } else { 1.0 });
            icon(dc, sym, sub(12, 0, 0, 66).narrow(p(48)), p(23), if sel { t.accent } else { t.dim });
            label(dc, name, sub(66, 9, 10, 34), p(16), 700, t.text, ONE, false);
            if sel && u.cfg.mode != u.base.mode { label(dc, "Pending", sub(66, 9, 14, 34), p(12), 600, t.accent, ONE | DT_RIGHT, false) }
            label(dc, info, sub(66, 34, 10, 56), p(13), 400, t.dim, ONE, false);
        }
        ID_POWER => {
            let on = u.cfg.on;
            fill(dc, &r, t.bg);
            round(dc, &r, 14.0 * u.scale, if on { t.accent } else if hot { t.hover } else { t.card }, if focus { t.text } else if on { t.accent } else { t.line }, if focus { 2.0 * u.scale } else { 1.0 });
            let c = if on { on_accent } else { t.text };
            icon(dc, 0xE7E8, sub(14, 0, 0, 30).narrow(p(22)), p(15), c);
            label(dc, &format!("{}{}", if on { "On" } else { "Off" }, if on != u.base.on { " · pending" } else { "" }), sub(44, 0, 8, 30), p(14), 700, c, ONE, false);
        }
        ID_ACCOUNT if u.no_account() => {
            card(t.bg, if hot { t.hover } else { t.soft }, t.accent, 2.0);
            icon(dc, 0xE77B, sub(10, 0, 0, 36).narrow(p(24)), p(15), t.accent);
            label(dc, "Set PC 2 account", sub(42, 0, 6, 36), p(13), 700, t.text, ONE, false);
        }
        ID_ACCOUNT => plain(t.bg, 0xE77B, "PC 2 account"),
        ID_PAGE => plain(t.bg, if u.page == 0 { 0xE713 } else { 0xE72B }, if u.page == 0 { "Settings" } else { "Back" }),
        ID_STAR => plain(t.bg, 0xE734, "Star on GitHub"),
        ID_SETUP => plain(t.bg, 0xE896, if u.state == Some(State::Missing) { "Install service" } else { "Reinstall" }),
        ID_SPLIT => plain(t.bg, 0xE8AB, "Split one speaker left / right"),
        ID_CANCEL => plain(t.bg, 0, "Cancel"),
        ID_APPLY if off => plain(t.bg, 0, "Apply"),
        ID_APPLY => { card(t.bg, t.accent, if hot { t.text } else { t.accent }, 1.0); label(dc, "Apply", r, p(15), 700, on_accent, ONE | DT_CENTER, false) }
        ID_ACTION..=122 => plain(t.bg, 0, ACTIONS[id - ID_ACTION].1),
        ID_SPEAKER..=131 => {
            let (now, was) = (&u.cfg.speakers[id - ID_SPEAKER], &u.base.speakers[id - ID_SPEAKER]);
            let there = now.id.is_empty() || u.speakers.iter().any(|s| s.id == now.id);
            let changed = (&now.id, now.side) != (&was.id, was.side);
            plain(panel_look(u, id - ID_SPEAKER).0, 0xE767, if there && !changed { speaker_name(now) } else { "" });
            if !there || changed {
                label(dc, if there { "Pending" } else { "Unplugged" }, sub(42, 3, 6, 18), p(11), 600, if there { t.accent } else { ORANGE }, ONE, false);
                label(dc, speaker_name(now), sub(42, 17, 6, 33), p(12), 600, t.text, ONE, false);
            }
        }
        ID_TEST..=151 => plain(panel_look(u, id - ID_TEST).0, 0, "Test"),
        ID_VOLUME..=163 => { plain(t.panel, 0, ""); icon(dc, if id % 2 == 0 { 0xE738 } else { 0xE710 }, r, p(13), t.text) }
        ID_TOGGLE..=172 => {
            let i = id - ID_TOGGLE;
            let (on, was) = (*toggles(&mut u.cfg.clone())[i], *toggles(&mut u.base.clone())[i]);
            card(t.panel, if hot { t.hover } else { t.card }, if on != was { t.accent } else { t.line }, if on != was { 2.0 } else { 1.0 });
            label(dc, TOGGLES[i].0, sub(16, 12, 140, 36), p(14), 600, t.text, ONE, false);
            label(dc, TOGGLES[i].1, sub(16, 37, 70, 60), p(12), 400, t.dim, ONE, false);
            if on != was { label(dc, "Pending", sub(200, 12, 70, 36), p(12), 600, t.accent, ONE | DT_RIGHT, false) }
            let at = |x: i32, y: i32, w: i32, h: i32| RECT { left: r.right - p(x), top: p(y), right: r.right - p(x - w), bottom: p(y + h) };
            round(dc, &at(58, 24, 42, 24), 11.5 * u.scale, if on { t.accent } else { t.panel }, if on { t.accent } else { t.dim }, u.scale);
            round(dc, &at(if on { 37 } else { 54 }, 28, 17, 17), 8.0 * u.scale, if on { on_accent } else { t.dim }, if on { on_accent } else { t.dim }, 1.0);
        }
        ID_SAVE..=182 => plain(t.panel, 0, "Save"),
        ID_LOAD..=192 => plain(t.panel, 0, "Load"),
        ID_PREVIOUS => plain(t.panel, 0xE7A7, "Back to the previous settings"),
        ID_DIAGNOSE => plain(t.panel, 0xE8C8, "Copy diagnostics"),
        ID_RECOVER => plain(t.panel, 0xE7BA, "Emergency recovery"),
        ID_STRAY => plain(t.bg, 0xF3B1, "Sign out leftovers"),
        ID_SIDE..=145 => {
            let (side, name) = SIDES[(id - ID_SIDE) % 3];
            let sel = u.cfg.speakers[(id - ID_SIDE) / 3].side == side;
            card(panel_look(u, (id - ID_SIDE) / 3).0, if sel { t.soft } else if hot { t.hover } else { t.card }, if sel { t.accent } else { t.line }, if sel { 2.0 } else { 1.0 });
            label(dc, name, r, p(12), if sel { 700 } else { 400 }, t.text, ONE | DT_CENTER, false);
        }
        _ => if let Some(key) = u.key(id) { draw_card(dc, u, key, r, panel_look(u, u.owner(&u.cfg, key)).0, (hot, focus, u.drag.as_ref().is_some_and(|g| g.live && g.key == key))) },
    }
}
trait Narrow { fn narrow(self, w: i32) -> RECT; }
impl Narrow for RECT { fn narrow(self, w: i32) -> RECT { RECT { right: self.left + w, ..self } } }

// ---- monitor number overlay ----
unsafe extern "system" fn badge_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                let (mut ps, mut r): (PAINTSTRUCT, RECT) = (zeroed(), zeroed());
                let dc = BeginPaint(h, &mut ps);
                GetClientRect(h, &mut r);
                fill(dc, &r, 0xFF1A1D26);
                label(dc, &GetWindowLongPtrW(h, GWLP_USERDATA).to_string(), r, r.bottom * 7 / 10, 700, ORANGE, DT_CENTER | DT_VCENTER | DT_SINGLELINE, false);
                EndPaint(h, &ps);
                0
            }
            WM_TIMER => { DestroyWindow(h); 0 }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}
/// Shows the number on the monitor itself. Cloned monitors show the same picture, so they get the same number.
fn show_number(n: usize, (x, y, w, h): (i32, i32, i32, i32)) {
    unsafe {
        let (inst, s) = (GetModuleHandleW(null()), h / 3);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(badge_proc), hInstance: inst, lpszClassName: w!("multiseat-comBadge"), ..zeroed() });
        let b = CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED, w!("multiseat-comBadge"), null(), WS_POPUP, x + (w - s) / 2, y + (h - s) / 2, s, s, null_mut(), null_mut(), inst, null());
        SetLayeredWindowAttributes(b, 0, 235, LWA_ALPHA);
        SetWindowLongPtrW(b, GWLP_USERDATA, n as isize);
        ShowWindow(b, SW_SHOWNOACTIVATE);
        SetTimer(b, 1, 1600, None);
    }
}

// ---- drag ----
unsafe extern "system" fn ghost_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m != WM_PAINT { return DefWindowProcW(h, m, w, l) }
        let (mut ps, mut r): (PAINTSTRUCT, RECT) = (zeroed(), zeroed());
        let dc = BeginPaint(h, &mut ps);
        GetClientRect(h, &mut r);
        ui(|u| if let Some(d) = &u.drag { buffered(dc, r, |m| draw_card(m, u, &d.key, r, u.theme().soft, (true, false, false))) });
        EndPaint(h, &ps);
        0
    }
}
/// Mouse and keys of a device or monitor card. Plain mouse messages with capture, so it works through PC 2's input path too.
unsafe extern "system" fn card_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        let top = GetParent(h);
        let ctrl = || GetKeyState(VK_CONTROL as i32) < 0;
        match m {
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let grab = POINT { x: l as i16 as i32, y: (l >> 16) as i16 as i32 };
                let mut start = grab;
                ClientToScreen(h, &mut start);
                SetFocus(h);
                let id = GetDlgCtrlID(h) as usize;
                if ui(|u| { u.hush(); u.drag = u.key(id).map(|k| Drag { key: k.into(), button: h as isize, start, grab, live: false, over: None, ghost: 0 }) }).is_some() { SetCapture(h); }
                0
            }
            WM_MOUSEMOVE => {
                let mut at = POINT { x: l as i16 as i32, y: (l >> 16) as i16 as i32 };
                ClientToScreen(h, &mut at);
                drag_to(top, at);
                0
            }
            WM_LBUTTONUP => {
                let id = GetDlgCtrlID(h) as usize;
                if let Some(false) = end_drag(top, true) { click(top, id) }
                0
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => { end_drag(top, false); DefSubclassProc(h, m, w, l) }
            WM_GETDLGCODE if ctrl() => DefSubclassProc(h, m, w, l) | DLGC_WANTARROWS as LRESULT,
            WM_KEYDOWN if ctrl() && (w == VK_LEFT as usize || w == VK_RIGHT as usize) => {
                let id = GetDlgCtrlID(h) as usize;
                ui(|u| if u.drag.is_none() && let Some(k) = u.key(id).map(String::from) { let d = drop_on(&u.base, &u.cfg, &u.devs, &u.mons, &k, Some((w == VK_RIGHT as usize) as usize)); u.dropped(d) });
                sync(top);
                0
            }
            _ => DefSubclassProc(h, m, w, l),
        }
    }
}
impl Ui {
    fn dropped(&mut self, d: Drop) { self.hush(); match d { Drop::Move(c) => self.cfg = c, Drop::Refused(e) => self.note = e, Drop::Nothing => {} } }
}
fn drag_to(hwnd: HWND, at: POINT) {
    unsafe {
        let mut p = at;
        ScreenToClient(hwnd, &mut p);
        let Some(Some((x, y, w, h, ghost, over))) = ui(|u| {
            let scale = u.scale;
            let d = u.drag.as_mut()?;
            if !d.live && (at.x - d.start.x).abs() <= GetSystemMetrics(SM_CXDRAG) && (at.y - d.start.y).abs() <= GetSystemMetrics(SM_CYDRAG) { return None }
            d.live = true;
            let over = (0..2).find(|s| PtInRect(&rect([PANEL[0] + s * STEP, PANEL[1], PANEL[2], PANEL[3]], scale), p) != 0).map(|s| s as usize);
            let moved = std::mem::replace(&mut d.over, over) != over;
            let mut r: RECT = zeroed();
            GetClientRect(d.button as HWND, &mut r);
            Some((at.x - d.grab.x, at.y - d.grab.y, r.right, r.bottom, d.ghost as HWND, moved))
        }) else { return };
        if ghost.is_null() {
            let inst = GetModuleHandleW(null());
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(ghost_proc), hInstance: inst, lpszClassName: w!("multiseat-comGhost"), ..zeroed() });
            let g = CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED, w!("multiseat-comGhost"), null(), WS_POPUP, x, y, w, h, hwnd, null_mut(), inst, null());
            SetLayeredWindowAttributes(g, 0, if cfg!(test) { 0 } else { 220 }, LWA_ALPHA);
            ShowWindow(g, SW_SHOWNOACTIVATE);
            ui(|u| if let Some(d) = &mut u.drag { d.ghost = g as isize });
        } else { SetWindowPos(ghost, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE); }
        if over || ghost.is_null() { sync(hwnd) }
    }
}
/// Ends a drag, with `commit` as a drop into the draft. Some(was it more than a click), None = there was no drag.
fn end_drag(hwnd: HWND, commit: bool) -> Option<bool> {
    let d = ui(|u| u.drag.take()).flatten()?;
    if d.live && commit { ui(|u| { let r = drop_on(&u.base, &u.cfg, &u.devs, &u.mons, &d.key, d.over); u.dropped(r) }); }
    unsafe {
        if d.ghost != 0 { DestroyWindow(d.ghost as HWND); }
        if GetCapture() == d.button as HWND { ReleaseCapture(); }
    }
    sync(hwnd);
    Some(d.live)
}

// ---- behaviour ----
/// Runs something with a message loop of its own. The state must not be borrowed around it.
fn modal<R>(f: impl FnOnce() -> R) -> R { ui(|u| u.modal += 1); let r = f(); ui(|u| u.modal -= 1); r }
fn ask(hwnd: HWND, text: &str) -> bool { modal(|| unsafe { MessageBoxW(hwnd, wide(&lang::tr(text)).as_ptr(), w!("multiseatcom"), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES }) }
/// Does `f` on its own thread and posts the result as `msg`.
fn work(hwnd: HWND, msg: u32, f: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let to = hwnd as isize;
    std::thread::spawn(move || { let r = Box::into_raw(Box::new(f())); unsafe { if PostMessageW(to as HWND, msg, 0, r as LPARAM) == 0 { drop(Box::from_raw(r)) } } });
}
/// Nobody would see it in a hidden window.
fn unhide_note(hwnd: HWND) { if ui(|u| !u.note.is_empty()) == Some(true) && unsafe { IsWindowVisible(hwnd) } == 0 { show(hwnd) } }
fn control(hwnd: HWND, a: Action) { if ui(|u| u.busy.is_none() && { u.busy = Some(a); true }) == Some(true) { work(hwnd, WM_CONTROLLED, move || service::control(a)) } }
/// Everything back to PC 1, whatever the draft says.
fn recover(hwnd: HWND) {
    end_drag(hwnd, false);
    let start = ui(|u| {
        u.hush();
        if let Err(e) = u.at_once(|c| c.on = false) { u.note = e; return false }
        // Only the service can give devices back.
        let start = matches!(u.state, Some(State::Stopped | State::Busy));
        if start || u.state == Some(State::Running) { u.note.clear(); u.inform("Emergency recovery: switched off. Every device goes back to PC 1.") }
        start
    });
    if start == Some(true) { control(hwnd, Action::Start) }
    sync(hwnd);
    unhide_note(hwnd);
}
fn test_sound(hwnd: HWND, p: usize) {
    let Some(Some((way, s))) = ui(|u| {
        if u.testing.is_some() { return None }
        let way = route(in_pc2() as usize, p, u.state == Some(State::Running), &u.base, &u.cfg);
        if way == Route::Nobody { u.note = "The sound test needs the service to be running.".into(); return None }
        u.testing = Some(p);
        Some((way, u.cfg.speakers[p].clone()))
    }) else { return };
    work(hwnd, WM_TESTED, move || match way {
        Route::Here => audio::test_here(p),
        Route::Direct => audio::test_on(p, &s),
        // The seat looks twice a second and reports its own errors.
        _ => config::ask_test(p, &s).map(|_| std::thread::sleep(Duration::from_secs(2))),
    }.map_err(|e| if e.starts_with("Sound test") { e } else { format!("Sound test failed: {e}") }));
}
fn copy(hwnd: HWND, text: &str) -> Result<(), String> {
    unsafe {
        let (t, bad) = (wide(text), || format!("Could not copy: {}", std::io::Error::last_os_error()));
        if OpenClipboard(hwnd) == 0 { return Err(bad()) }
        let m = GlobalAlloc(GMEM_MOVEABLE, t.len() * 2);
        let p = GlobalLock(m) as *mut u16;
        let mut r = Err(bad());
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(t.as_ptr(), p, t.len());
            GlobalUnlock(m);
            EmptyClipboard();
            // From here on it belongs to the clipboard.
            r = if SetClipboardData(CF_UNICODETEXT, m).is_null() { let e = bad(); GlobalFree(m); Err(e) } else { Ok(()) };
        } else if !m.is_null() { GlobalFree(m); }
        CloseClipboard();
        r
    }
}
/// Name for a profile saved now.
fn profile_name(c: &Config) -> String {
    let mut t: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!("{} · {:02}-{:02} {:02}:{:02}", mode_name(c.mode), t.wMonth, t.wDay, t.wHour, t.wMinute)
}
fn pick_speaker(hwnd: HWND, s: usize) {
    unsafe {
        let Some((list, now)) = ui(|u| { if !in_pc2() { u.speakers = audio::speakers() } (u.speakers.clone(), u.cfg.speakers[s].id.clone()) }) else { return };
        let all: Vec<Speaker> = std::iter::once(Speaker::default()).chain(list).collect();
        let (menu, mut r) = (CreatePopupMenu(), zeroed());
        for (i, x) in all.iter().enumerate() { AppendMenuW(menu, MF_STRING | if x.id == now { MF_CHECKED } else { 0 }, i + 1, wide(&lang::tr(speaker_name(x)).replace('&', "&&")).as_ptr()); }
        GetWindowRect(GetDlgItem(hwnd, (ID_SPEAKER + s) as i32), &mut r);
        // Runs its own message loop, so the state must not be borrowed here.
        let n = modal(|| TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN, r.left, r.bottom, 0, hwnd, null()));
        DestroyMenu(menu);
        if let Some(x) = all.get((n as usize).wrapping_sub(1)) { ui(|u| { let k = &mut u.cfg.speakers[s]; (k.id, k.name) = (x.id.clone(), x.name.clone()) }); }
    }
}
fn click(hwnd: HWND, id: usize) {
    ui(|u| u.hush());
    match id {
        ID_MODE..=103 => { ui(|u| u.cfg.mode = MODES[id - ID_MODE].0); }
        ID_POWER => { ui(|u| u.cfg.on = !u.cfg.on); }
        ID_SPEAKER..=131 => pick_speaker(hwnd, id - ID_SPEAKER),
        ID_SIDE..=145 => { ui(|u| u.cfg.speakers[(id - ID_SIDE) / 3].side = SIDES[(id - ID_SIDE) % 3].0); }
        ID_SPLIT => { ui(|u| { let one = u.cfg.speakers[0].clone(); u.cfg.speakers = [Speaker { side: Side::Left, ..one.clone() }, Speaker { side: Side::Right, ..one }] }); }
        ID_CANCEL => { ui(|u| u.cfg = u.base.clone()); }
        ID_APPLY => { ui(|u| if u.pending() && let Err(e) = u.apply() { u.note = e }); }
        ID_ACTION..=122 => control(hwnd, ACTIONS[id - ID_ACTION].0),
        ID_STAR => if unsafe { ShellExecuteW(hwnd, null(), wide(REPO).as_ptr(), null(), null(), SW_SHOWNORMAL) } as usize <= 32 { ui(|u| u.note = format!("Could not open the browser. The address is {REPO}")); },
        ID_PAGE => { ui(|u| { u.page ^= 1; u.stored() }); }
        ID_TEST..=151 => test_sound(hwnd, id - ID_TEST),
        // To the next step of 5, whatever the file says.
        ID_VOLUME..=163 => { ui(|u| { let v = &mut u.cfg.volume[(id - ID_VOLUME) / 2]; *v = if id % 2 == 0 { v.saturating_sub(1) / 5 * 5 } else { (*v / 5 * 5 + 5).min(100) } }); }
        ID_TOGGLE..=172 => { ui(|u| { let t = &mut toggles(&mut u.cfg)[id - ID_TOGGLE]; **t = !**t }); }
        ID_SAVE..=182 => {
            let i = id - ID_SAVE;
            if ui(|u| u.profiles[i].is_some()) == Some(true) && !ask(hwnd, &format!("Replace what is saved in profile {} with the settings shown now?", i + 1)) { return }
            ui(|u| { match extras::save_profile(i, &profile_name(&u.cfg), &u.cfg) { Ok(()) => u.inform(&format!("Saved to profile {}.", i + 1)), Err(e) => u.note = e } u.stored(); });
        }
        ID_LOAD..=192 | ID_PREVIOUS => { ui(|u| {
            let Some(p) = (if id == ID_PREVIOUS { extras::previous() } else { extras::load_profile(id - ID_LOAD) }) else { u.note = "Could not read the saved settings.".into(); return };
            u.refresh();
            (u.cfg, u.note) = adopt(&u.base, &p, &u.devs, &u.mons);
            if u.note.is_empty() { u.inform(if u.pending() { "Loaded. Press 'Apply' to use it." } else { "Same as the current settings." }) }
        }); }
        ID_DIAGNOSE => { let r = copy(hwnd, &extras::diagnostics()); ui(|u| match r { Ok(()) => u.inform("Diagnostics copied. Paste them into your bug report."), Err(e) => u.note = e }); }
        ID_RECOVER => return recover(hwnd),
        ID_STRAY => {
            let s = ui(|u| u.stray.clone()).unwrap_or_default();
            if s.is_empty() || !ask(hwnd, "This ends the sign-ins this account left on other screens. The PC 2 screen you are looking at stays.\n\nEvery app open there closes, and unsaved work is lost. Continue?") { return }
            let r = seat2::sign_out(&s);
            ui(|u| match r { Ok(()) => u.inform("Signing out the leftovers. Open the app again in a moment."), Err(e) => u.note = format!("Could not sign out: {e}. Sign in to this account from the lock screen and sign out there.") });
        }
        // The dialog runs its own message loop, so the state must not be borrowed here.
        ID_ACCOUNT => { let r = modal(|| seat2::ask_credentials(hwnd)); ui(|u| { u.refresh(); u.note = r.err().unwrap_or_default() }); }
        ID_SETUP => {
            let r = match (seat2::stored_user(), std::env::current_exe()) {
                (Some(pc2), Ok(exe)) => unsafe {
                    let args = format!("setup \"{}\" \"{pc2}\"", std::env::var("USERNAME").unwrap_or_default());
                    // Values up to 32 are errors; the UAC prompt is Windows' own.
                    if modal(|| ShellExecuteW(hwnd, w!("runas"), wide(&exe.display().to_string()).as_ptr(), wide(&args).as_ptr(), null(), SW_HIDE) as usize) > 32 { String::new() } else { "Installation was cancelled.".into() }
                },
                (None, _) => "Enter the 'PC 2 account' first.".into(),
                (_, Err(e)) => e.to_string(),
            };
            ui(|u| u.note = r);
        }
        _ => {
            let show = ui(|u| {
                let m = u.key(id).and_then(|k| u.mons.iter().find(|m| m.id == k)).cloned()?;
                // PC 2's desktop is one screen: it can show a number only there.
                if in_pc2() && pc2_monitor(&u.mons, &u.base.monitor) != Some(&m) { u.note = "PC 1's monitor numbers can only be shown from PC 1.".into(); return None }
                u.badges.push((m.id.clone(), Instant::now()));
                Some((u.number(&m), if in_pc2() { unsafe { (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) } } else { m.rect }))
            }).flatten();
            if let Some((n, r)) = show { show_number(n, r) }
        }
    }
    sync(hwnd);
}

fn redraw_card(hwnd: HWND, card: usize) { unsafe { InvalidateRect(GetDlgItem(hwnd, card as i32), null(), FALSE); } }
fn on_raw(hwnd: HWND, h: HRAWINPUT) {
    unsafe {
        let (mut raw, mut n): (RAWINPUT, u32) = (zeroed(), size_of::<RAWINPUT>() as u32);
        if GetRawInputData(h, RID_INPUT, (&mut raw as *mut RAWINPUT).cast(), &mut n, size_of::<RAWINPUTHEADER>() as u32) == u32::MAX { return }
        let dev = raw.header.hDevice;
        let hit = ui(|u| {
            let id = u.raw.entry(dev as usize).or_insert_with(|| {
                let (mut b, mut n) = ([0u16; 400], 400u32);
                if GetRawInputDeviceInfoW(dev, RIDI_DEVICENAME, b.as_mut_ptr().cast(), &mut n) == u32::MAX { return String::new() }
                let inst = devices::instance_of(String::from_utf16_lossy(&b).trim_end_matches('\0'));
                u.devs.iter().find(|d| d.nodes.contains(&inst)).map(|d| d.id.clone()).unwrap_or_default()
            }).clone();
            if id.is_empty() { return None }
            if !in_pc2() { config::mark_active(&id) }
            u.active.insert(id.clone(), Instant::now()).is_none().then(|| u.card(&id))
        }).flatten();
        if let Some(c) = hit { redraw_card(hwnd, c) }
    }
}

/// After the lists may have changed.
fn update(hwnd: HWND) {
    if ui(|u| u.drag.as_ref().is_some_and(|d| !u.devs.iter().any(|x| x.id == d.key) && !u.mons.iter().any(|x| x.id == d.key))) == Some(true) { end_drag(hwnd, false); } else { sync(hwnd) }
}
fn tick(hwnd: HWND) {
    let was = ui(|u| u.applying.is_some()) == Some(true);
    let mut news = vec![];
    let changed = ui(|u| {
        u.ticks += 1;
        let (now, mut redraw) = (Instant::now(), vec![]);
        u.active.retain(|id, at| { let keep = now - *at < Duration::from_millis(500); if !keep { redraw.push(id.clone()) } keep });
        u.badges.retain(|(id, at)| { let keep = now - *at < Duration::from_millis(1600); if !keep { redraw.push(id.clone()) } keep });
        if let Some(id) = config::active() && u.active.insert(id.clone(), now).is_none() { redraw.push(id) }
        for id in redraw { redraw_card(hwnd, u.card(&id)) }
        let (mut p, mut over) = (POINT { x: 0, y: 0 }, 0isize);
        unsafe { GetCursorPos(&mut p); let w = WindowFromPoint(p); if GetParent(w) == hwnd { over = w as isize } }
        let was = std::mem::replace(&mut u.hover, over);
        if was != over { for h in [was, over] { unsafe { if h != 0 { InvalidateRect(h as HWND, null(), FALSE); } } } }
        // Settings applied by the other desktop.
        let mut dirty = config::stamp() != u.seen && u.reload();
        if dirty { u.refresh(); }
        if u.ticks % 10 == 0 {
            let (state, problem) = (Some(service::state()), config::problem().unwrap_or_default());
            dirty |= state != u.state || problem != u.problem;
            (u.state, u.problem) = (state, problem);
            u.stray = if u.base.on && u.base.mode == Mode::Dual { seat2::leftovers(&u.who[1]) } else { vec![] };
            if u.applying.is_some() || in_pc2() && (config::hardware() != (u.mons.clone(), u.speakers.clone()) || config::console_user() != u.who[0]) { dirty |= u.refresh() }
            if u.page == 1 { dirty |= u.stored() }
            if let Some((at, _, old)) = &u.applying {
                let (t, failed) = (at.elapsed().as_secs(), !u.problem.is_empty());
                // The same problem as before may just not have been looked at again yet.
                if failed && (u.problem != *old || t > 5) || t >= 2 && !failed && u.arrived() { u.applying = None; dirty = true }
                else if t > 30 { u.applying = None; u.note = "Saved, but could not confirm that it took effect.".into(); dirty = true }
            }
            let live = u.base.on && u.base.mode == Mode::Dual && u.state == Some(State::Running);
            // While a change is on its way PC 2 may restart: gone is gone only after that.
            let up = in_pc2() || seat2::child_session().is_some() || u.applying.is_some() && u.watch.last.as_ref().is_some_and(|l| l.1);
            let devs: Vec<_> = u.base.pc2.iter().map(|x| (x.0.clone(), x.1.clone(), u.devs.iter().any(|d| d.id == x.0 && !d.nodes.is_empty()))).collect();
            news = u.watch.look(live, up, &u.trouble(), &devs, Instant::now());
            if !u.base.notify { news.clear() }
            u.waiting = if u.installed.as_ref().is_some_and(Installed::replaced) { u.waiting + 1 } else { 0 };
        }
        dirty || u.status().0 != u.shown
    });
    if changed == Some(true) { update(hwnd) }
    if was && ui(|u| u.applying.is_none()) == Some(true) { place(hwnd, unsafe { GetDpiForWindow(hwnd) }, None) }
    if ui(|u| u.ticks % 10 == 0) != Some(true) { return }
    tray(hwnd);
    // Explorer lists a new icon a moment after it was added.
    if ui(|u| u.tray.is_some() && (u.ticks == 50 || u.ticks == 200)) == Some(true) { setup::promote_tray() }
    if let Some(n) = ui(|u| if u.tray.is_some() { std::mem::take(&mut u.news) } else { String::new() }).filter(|n| !n.is_empty()) { news.push(n) }
    for n in &news { shell_icon(hwnd, NIM_MODIFY, None, n); }
    unsafe {
        let visible = IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0;
        if ui(|u| { let go = u.waiting >= TRIAL && u.idle(); if go { u.restart = Some(visible) } go }) == Some(true) { DestroyWindow(hwnd); }
    }
}

/// Cut to what fits, always with a 0 at the end.
fn put(to: &mut [u16], s: &str) {
    let mut n = 0;
    for c in s.chars() { let l = c.len_utf16(); if n + l >= to.len() { break } c.encode_utf16(&mut to[n..]); n += l }
    to[n] = 0;
}
fn shell_icon(hwnd: HWND, op: u32, face: Option<&(Look, String)>, news: &str) -> bool {
    unsafe {
        let mut n = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uFlags: NIF_MESSAGE, uCallbackMessage: WM_TRAY, ..zeroed() };
        if let Some((look, text)) = face { n.uFlags |= NIF_ICON | NIF_TIP | NIF_SHOWTIP; n.hIcon = logo::load(*look, GetSystemMetrics(SM_CXSMICON)); put(&mut n.szTip, &format!("multiseatcom - {}", lang::tr(text))) }
        if !news.is_empty() { n.uFlags |= NIF_INFO; put(&mut n.szInfoTitle, "multiseatcom"); put(&mut n.szInfo, &lang::tr(news)) }
        Shell_NotifyIconW(op, &n) != 0
    }
}
/// Keeps the tray icon there and right. Explorer may not be up yet at logon, so this is tried again each second.
fn tray(hwnd: HWND) {
    let Some((want, now)) = ui(|u| (u.face(), u.tray.clone())) else { return };
    if now.as_ref() == Some(&want) { return }
    // Adding can time out and still have worked.
    let there = (now.is_none() && shell_icon(hwnd, NIM_ADD, Some(&want), "")) || shell_icon(hwnd, NIM_MODIFY, Some(&want), "");
    ui(|u| u.tray = there.then_some(want));
}
/// Sent to every window when Explorer starts: the icons of before are gone.
fn taskbar_created() -> u32 { static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }) }
fn tray_menu(u: &Ui) -> HMENU {
    unsafe {
        let (m, sub) = (CreatePopupMenu(), CreatePopupMenu());
        let add = |m: HMENU, id: usize, s: &str, on: bool| { AppendMenuW(m, MF_STRING | if on { 0 } else { MF_GRAYED }, id, wide(&lang::tr(s).replace('&', "&&")).as_ptr()); };
        let line = || { AppendMenuW(m, MF_SEPARATOR, 0, null()); };
        let status: String = u.face().1.chars().take(60).collect();
        add(m, 0, &status, false);
        line();
        add(m, M_OPEN, "Open", true);
        SetMenuDefaultItem(m, M_OPEN as u32, 0);
        line();
        for (i, x) in MODES.iter().enumerate() { add(m, ID_MODE + i, x.2, true) }
        let now = MODES.iter().position(|x| x.0 == u.base.mode).unwrap_or(0);
        CheckMenuRadioItem(m, ID_MODE as u32, ID_MODE as u32 + 2, (ID_MODE + now) as u32, MF_BYCOMMAND);
        add(m, ID_POWER, if u.base.on { "Switch off" } else { "Switch on" }, true);
        for (i, p) in u.profiles.iter().enumerate() { add(sub, ID_LOAD + i, &format!("{}. {}", i + 1, p.as_deref().unwrap_or("Empty")), p.is_some()) }
        AppendMenuW(m, MF_POPUP, sub as usize, wide(&lang::tr("Profiles")).as_ptr());
        line();
        add(m, ID_RECOVER, &format!("Emergency recovery\t{}", HOTKEYS[0].1), true);
        add(m, ID_ACTION + 2, "Restart service", u.busy.is_none() && u.state == Some(State::Running));
        line();
        add(m, M_EXIT, "Quit this window", u.busy.is_none());
        m
    }
}
/// What was chosen there. It takes effect at once, but only that: the draft in the window stays a draft.
fn chosen(hwnd: HWND, id: usize, on: bool) {
    match id {
        M_OPEN => return show(hwnd),
        M_EXIT => { if ui(|u| u.pending()) != Some(true) || ask(hwnd, "You have pending changes. Discard them and quit?") { unsafe { DestroyWindow(hwnd) }; } return }
        ID_ACTION..=122 => control(hwnd, ACTIONS[id - ID_ACTION].0),
        ID_RECOVER => recover(hwnd),
        _ => { ui(|u| {
            u.hush();
            let mut out = String::new();
            let r = match id {
                ID_MODE..=103 => u.at_once(|c| c.mode = MODES[id - ID_MODE].0),
                ID_POWER => u.at_once(|c| c.on = on),
                _ => {
                    u.reload();
                    u.refresh();
                    extras::load_profile(id - ID_LOAD).ok_or("Could not read the saved settings.".to_string()).and_then(|p| { let c; (c, out) = adopt(&u.base, &p, &u.devs, &u.mons); u.save(c) })
                }
            };
            if let Err(e) = r { u.note = e } else if !out.is_empty() { u.note = out }
        }); }
    }
    sync(hwnd);
    unhide_note(hwnd);
}
fn open_tray_menu(hwnd: HWND) {
    unsafe {
        let Some(Some((menu, on))) = ui(|u| (u.modal == 0).then(|| { u.stored(); (tray_menu(u), !u.base.on) })) else { return };
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        // Both are needed for the menu to close when somebody clicks elsewhere.
        SetForegroundWindow(hwnd);
        let n = modal(|| TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, null()));
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        if n > 0 { chosen(hwnd, n as usize, on) }
    }
}

fn theme(hwnd: HWND) {
    let dark = is_dark() as i32;
    ui(|u| u.dark = dark != 0);
    unsafe { DwmSetWindowAttribute(hwnd, 20, &dark as *const i32 as _, 4) }; // DWMWA_USE_IMMERSIVE_DARK_MODE
}
/// Gives the window its one size for this dpi and brings it into the work area. `at` = where Windows wants it, default where it is.
fn place(hwnd: HWND, dpi: u32, at: Option<(i32, i32)>) {
    unsafe {
        ui(|u| u.dpi = dpi);
        if IsIconic(hwnd) != 0 { return }
        let (mut now, mut frame, mut mi): (RECT, RECT, MONITORINFO) = (zeroed(), zeroed(), zeroed());
        GetWindowRect(hwnd, &mut now);
        let at = at.unwrap_or((now.left, now.top));
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let there = RECT { left: at.0, top: at.1, right: at.0 + now.right - now.left, bottom: at.1 + now.bottom - now.top };
        if GetMonitorInfoW(MonitorFromRect(&there, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 { return }
        // PC 2's picture covers its monitor, PC 1 could not reach the window there.
        let m = (mi.rcMonitor.left, mi.rcMonitor.top);
        let covered = ui(|u| !in_pc2() && !u.moving && u.base.on && u.base.mode == Mode::Dual && u.state == Some(State::Running) && pc2_monitor(&u.mons, &u.base.monitor).is_some_and(|p| (p.rect.0, p.rect.1) == m)) == Some(true);
        if covered && m != (0, 0) { GetMonitorInfoW(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY), &mut mi); }
        AdjustWindowRectExForDpi(&mut frame, STYLE, FALSE, WS_EX_CONTROLPARENT, dpi);
        let ([mut x, mut y, w, h], scale) = fit(mi.rcWork, dpi, (frame.right - frame.left, frame.bottom - frame.top), at);
        // In the middle of being dragged to another monitor: pulling it away from the pointer would make it jump.
        if ui(|u| { (u.scale, u.size) = (scale, (w, h)); u.moving }) == Some(true) { (x, y) = at }
        if (now.left, now.top, now.right - now.left, now.bottom - now.top) != (x, y, w, h) { SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE); }
        sync(hwnd);
    }
}
fn show(hwnd: HWND) {
    unsafe {
        ShowWindow(hwnd, SW_SHOWNORMAL);
        place(hwnd, GetDpiForWindow(hwnd), None);
        SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_INPUT => { on_raw(hwnd, lp as HRAWINPUT); return DefWindowProcW(hwnd, msg, wp, lp) }
            WM_PAINT => {
                let (mut ps, mut r): (PAINTSTRUCT, RECT) = (zeroed(), zeroed());
                let dc = BeginPaint(hwnd, &mut ps);
                GetClientRect(hwnd, &mut r);
                ui(|u| buffered(dc, r, |m| paint(m, u, r)));
                EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return 1,
            WM_DRAWITEM => { let d = &*(lp as *const DRAWITEMSTRUCT); ui(|u| buffered(d.hDC, d.rcItem, |m| draw_control(&DRAWITEMSTRUCT { hDC: m, ..*d }, u))); return 1 }
            WM_COMMAND if wp == IDCANCEL as usize => { end_drag(hwnd, false); }
            // Enter: like Space, but never on a card.
            WM_COMMAND if wp == IDOK as usize => { let f = GetFocus(); let id = GetDlgCtrlID(f) as usize; if GetParent(f) == hwnd && id < ID_CARD && IsWindowEnabled(f) != 0 { click(hwnd, id) } }
            WM_COMMAND if (wp >> 16) as u32 == BN_CLICKED && lp != 0 => click(hwnd, wp & 0xFFFF),
            // The second of two quick clicks.
            WM_COMMAND if (wp >> 16) as u32 == BN_DOUBLECLICKED && (ID_VOLUME..ID_VOLUME + 4).contains(&(wp & 0xFFFF)) => click(hwnd, wp & 0xFFFF),
            WM_CONTROLLED => {
                let r = *Box::from_raw(lp as *mut Result<(), String>);
                ui(|u| { u.busy = None; u.state = Some(service::state()); if let Err(e) = r { u.note = e } });
                sync(hwnd);
                unhide_note(hwnd);
            }
            WM_TESTED => { let r = *Box::from_raw(lp as *mut Result<(), String>); ui(|u| { u.testing = None; if let Err(e) = r { u.note = e } }); sync(hwnd) }
            WM_HOTKEY => if wp == 0 { recover(hwnd) } else { show(hwnd) },
            WM_TIMER => tick(hwnd),
            WM_DEVICECHANGE => { if ui(|u| u.refresh()) == Some(true) { update(hwnd) } }
            WM_DISPLAYCHANGE => { ui(|u| u.refresh()); update(hwnd); place(hwnd, GetDpiForWindow(hwnd), None) }
            WM_SETTINGCHANGE => { theme(hwnd); if wp == SPI_SETWORKAREA as usize { place(hwnd, GetDpiForWindow(hwnd), None) } else { sync(hwnd) } }
            // Only the suggested position counts: the suggested size grows and shrinks from the previous one.
            WM_DPICHANGED => { let r = &*(lp as *const RECT); place(hwnd, (wp & 0xFFFF) as u32, Some((r.left, r.top))) }
            // Whoever sizes it, it gets its own size. Minimizing parks it far outside.
            WM_WINDOWPOSCHANGING => {
                let p = &mut *(lp as *mut WINDOWPOS);
                if p.flags & SWP_NOSIZE == 0 && p.x > -30000 && IsIconic(hwnd) == 0 && let Some((w, h)) = ui(|u| u.size).filter(|s| s.0 > 0) { (p.cx, p.cy) = (w, h) }
            }
            // Back from the taskbar; the screen may have changed meanwhile.
            WM_SIZE if wp == SIZE_RESTORED as usize => if let Some(dpi) = ui(|u| u.dpi).filter(|d| *d > 0) { place(hwnd, dpi, None) },
            WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE => { ui(|u| u.moving = msg == WM_ENTERSIZEMOVE); }
            WM_TRAY if matches!(lp as u32, WM_LBUTTONUP | NIN_BALLOONUSERCLICK) => show(hwnd),
            WM_TRAY if lp as u32 == WM_RBUTTONUP => open_tray_menu(hwnd),
            // It stays in the tray, with the draft.
            WM_CLOSE => { end_drag(hwnd, false); ShowWindow(hwnd, SW_HIDE); }
            WM_DESTROY => { if ui(|u| u.tray.is_some()) == Some(true) { shell_icon(hwnd, NIM_DELETE, None, ""); } PostQuitMessage(0) }
            m if m == taskbar_created() => { ui(|u| u.tray = None); tray(hwnd) }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

/// Makes the window, still hidden.
fn open(u: Ui, ex: u32) -> HWND {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (mut token, input) = (0, GdiplusStartupInput { GdiplusVersion: 1, ..zeroed() });
        GdiplusStartup(&mut token, &input, null_mut());
        UI.with(|c| *c.borrow_mut() = Some(u));
        let inst = GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst, lpszClassName: CLASS, hCursor: LoadCursorW(null_mut(), IDC_ARROW), hIcon: logo::load(Look::On, GetSystemMetrics(SM_CXICON)), ..zeroed() });
        let hwnd = CreateWindowExW(WS_EX_CONTROLPARENT | ex, CLASS, wide(&format!("multiseatcom v{VERSION}")).as_ptr(), STYLE, CW_USEDEFAULT, CW_USEDEFAULT, W, H, null_mut(), null_mut(), inst, null());
        for (kind, size) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] { SendMessageW(hwnd, WM_SETICON, kind as usize, logo::load(Look::On, GetSystemMetrics(size)) as LPARAM); }
        theme(hwnd);
        place(hwnd, GetDpiForWindow(hwnd), None);
        hwnd
    }
}

/// `resident`: started at logon. PC 1 shows the choice; PC 2 waits in the tray.
pub fn run(resident: bool) { start(!(resident && in_pc2()), String::new()) }
/// After an update, for a window that was in the tray: only the tray icon, at first.
pub fn run_hidden() { start(false, if in_pc2() { String::new() } else { format!("Updated to version {VERSION}.") }) }
fn start(visible: bool, news: String) {
    unsafe {
        // One control window per desktop: a second start acts like a click on its tray icon.
        let other = FindWindowW(CLASS, null());
        if !other.is_null() { if visible { AllowSetForegroundWindow(ASFW_ANY); PostMessageW(other, WM_TRAY, 0, WM_LBUTTONUP as LPARAM); } return }
        let cfg = Config::load();
        let mut u = Ui { news: if cfg.notify { news } else { String::new() }, base: cfg.clone(), cfg, seen: config::stamp(), scale: 1.0, state: Some(service::state()), problem: config::problem().unwrap_or_default(), installed: Some(Installed::new()), ..Default::default() };
        u.refresh();
        let hwnd = open(u, 0);
        let rid = [2u16, 6].map(|usage| RAWINPUTDEVICE { usUsagePage: 1, usUsage: usage, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd });
        RegisterRawInputDevices(rid.as_ptr(), 2, size_of::<RAWINPUTDEVICE>() as u32);
        let keys = [0, 1].map(|i| RegisterHotKey(hwnd, i as i32, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, HOTKEYS[i].0 as u32) != 0);
        ui(|u| u.hotkeys = keys);
        SetTimer(hwnd, TICK, 100, None);
        tray(hwnd);
        if visible { ShowWindow(hwnd, SW_SHOWNORMAL); }
        if GetFocus() == hwnd { SetFocus(GetDlgItem(hwnd, ID_MODE as i32)); }
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 { if IsDialogMessageW(hwnd, &msg) == 0 { TranslateMessage(&msg); DispatchMessageW(&msg); } }
        // Only now: the new one must not find the old window.
        if let Some(Some(visible)) = ui(|u| u.restart) && let Err(e) = std::process::Command::new(setup::target()).args((!visible).then_some("tray")).spawn() {
            MessageBoxW(null_mut(), wide(&lang::tr(&format!("Could not start the new version's window: {e}"))).as_ptr(), w!("multiseatcom"), MB_OK | MB_ICONWARNING);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::SystemServices::MK_LBUTTON;
    #[link(name = "user32")]
    unsafe extern "system" { fn PrintWindow(hwnd: HWND, dc: HDC, flags: u32) -> BOOL; }
    fn dev(id: &str, keyboard: bool, mouse: bool) -> Device { Device { id: id.into(), name: format!("Wireless Desktop {id}"), keyboard, mouse, usb: true, nodes: vec![id.into()] } }
    fn mon(id: &str, x: i32) -> Monitor { Monitor { id: id.into(), name: format!("Monitor {id}"), rect: (x, 0, 1920, 1080), real: true } }
    fn with(pc2: &[&str]) -> Config { Config { pc2: pc2.iter().map(|i| (i.to_string(), i.to_string())).collect(), ..Default::default() } }
    fn spk(id: &str, side: Side) -> Speaker { Speaker { id: id.into(), name: id.into(), side } }

    #[test]
    fn merging() {
        let base = Config { on: true, speakers: [spk("s", Side::Both), spk("s", Side::Both)], ..with(&["a", "b"]) };
        // I: 2-person mode, a back, c over, PC 1 left. The other: off, b back, d over, other speaker for PC 1.
        let mine = Config { mode: Mode::Dual, speakers: [spk("s", Side::Left), spk("s", Side::Both)], pc2: with(&["b", "c"]).pc2, ..base.clone() };
        let new = Config { on: false, monitor: "m".into(), speakers: [spk("t", Side::Both), spk("s", Side::Both)], pc2: with(&["a", "d"]).pc2, ..base.clone() };
        let want = Config { on: false, mode: Mode::Dual, monitor: "m".into(), speakers: [spk("t", Side::Left), spk("s", Side::Both)], pc2: with(&["d", "c"]).pc2, ..Default::default() };
        assert_eq!(merge(&base, &mine, &new), want);
        assert_eq!(merge(&base, &base, &new), new);
        assert_eq!(merge(&base, &mine, &base), mine);
        assert!(!differ(&with(&["a", "b"]), &with(&["b", "a"])));
    }
    #[test]
    fn stored_settings() {
        let (devs, mons) = ([dev("k1", true, false), dev("k2", true, false), dev("m1", false, true), Device { nodes: vec![], ..dev("off", true, false) }], [mon("A", 0), mon("B", 1920)]);
        let base = Config { monitor: "B".into(), ..with(&["old"]) };
        // Gone things are left out by name, except what is PC 2's already.
        let p = Config { mode: Mode::Dual, volume: [35, 0], monitor: "C".into(), ..with(&["old", "k1", "off", "gone"]) };
        let (c, out) = adopt(&base, &p, &devs, &mons);
        assert_eq!(c, Config { mode: Mode::Dual, volume: [35, 0], monitor: "B".into(), ..with(&["old", "k1"]) });
        assert!(["off", "gone", "monitor"].iter().all(|x| out.contains(x)) && !out.contains("old") && check(&base, &c, &devs, &mons).is_ok());
        assert_eq!(adopt(&base, &base, &devs, &mons), (base.clone(), String::new()));
        // One change at once: the rest of the draft stays pending on top of it.
        let draft = Config { clipboard: true, on: false, ..base.clone() };
        let saved = Config { mode: Mode::Extend, ..base.clone() };
        assert_eq!(merge(&base, &draft, &saved), Config { clipboard: true, ..saved });
    }
    #[test]
    fn test_sound_route() {
        let c = Config { on: true, mode: Mode::Dual, speakers: [spk("s", Side::Left), spk("s", Side::Right)], ..with(&[]) };
        let other = Config { speakers: [spk("s", Side::Both), spk("s", Side::Right)], ..c.clone() };
        assert_eq!([route(0, 0, true, &c, &c), route(1, 1, true, &c, &c), route(1, 1, true, &c, &other)], [Route::Here, Route::Here, Route::Here]);
        assert_eq!([route(0, 1, true, &c, &c), route(1, 0, true, &c, &c), route(0, 0, true, &c, &other), route(0, 0, true, &Config { on: false, ..c.clone() }, &c)], [Route::Seat, Route::Seat, Route::Seat, Route::Seat]);
        assert_eq!([route(0, 1, false, &c, &c), route(1, 1, false, &c, &c)], [Route::Direct, Route::Nobody]);
    }
    #[test]
    fn news() {
        let (mut w, t) = (Watch::default(), Instant::now());
        let at = |s| t + Duration::from_secs(s);
        let d = |on| vec![("k".to_string(), "K".to_string(), on), ("x".to_string(), "X".to_string(), false)];
        // As it was at the start: nothing.
        assert!(w.look(true, true, "p", &d(true), at(0)).is_empty() && w.look(true, true, "p", &d(true), at(1)).is_empty());
        assert_eq!(w.look(true, false, "q", &d(true), at(2)).len(), 2);
        assert!(w.look(true, false, "", &d(true), at(3)).is_empty());
        // The same text again only after ten seconds.
        assert!(w.look(true, false, "q", &d(true), at(4)).is_empty() && w.look(true, false, "", &d(true), at(13)).is_empty());
        assert_eq!(w.look(true, false, "q", &d(true), at(14)), ["q"]);
        // A short absence is a change of driver.
        assert!((15..18).all(|s| w.look(true, false, "q", &d(false), at(s)).is_empty()) && w.look(true, false, "q", &d(true), at(18)).is_empty());
        let n: Vec<String> = (19..30).flat_map(|s| w.look(true, false, "q", &d(false), at(s))).collect();
        assert!(n.len() == 1 && n[0].ends_with(": K"));
        // Switched off on purpose.
        assert!(w.look(false, false, "q", &d(true), at(31)).is_empty() && w.look(true, true, "q", &d(true), at(32)).is_empty());
    }
    #[test]
    fn tray_texts() {
        let mut b = [7u16; 5];
        put(&mut b, "ab"); assert_eq!(b[..3], [97, 98, 0]);
        put(&mut b, "abcdefg"); assert_eq!(b, [97, 98, 99, 100, 0]);
        put(&mut b, "abc😀"); assert_eq!(b[..4], [97, 98, 99, 0]);
        let mut u = full();
        assert_eq!(u.face(), (Look::On, "Running in Two people mode".into()));
        // The menu shows what is saved, not the draft.
        (u.cfg.mode, u.cfg.on, u.profiles[1]) = (Mode::Clone, false, Some("A & B".into()));
        unsafe {
            let m = tray_menu(&u);
            let is = |id: usize, f: u32| GetMenuState(m, id as u32, MF_BYCOMMAND) & f != 0;
            assert!(is(ID_MODE + 2, MF_CHECKED) && !is(ID_MODE, MF_CHECKED) && is(ID_LOAD, MF_GRAYED) && !is(ID_LOAD + 1, MF_GRAYED) && !is(ID_RECOVER, MF_GRAYED));
            let mut t = [0u16; 20];
            GetMenuStringW(m, ID_POWER as u32, t.as_mut_ptr(), 20, MF_BYCOMMAND);
            assert_eq!(String::from_utf16_lossy(&t).trim_end_matches('\0'), "Switch off");
            DestroyMenu(m);
        }
        u.stray = vec![3]; assert!(u.face().0 == Look::Problem && u.face().1.contains("another screen")); u.stray.clear();
        u.base.on = false; assert_eq!(u.face(), (Look::Off, "Off".into()));
        u.problem = "x".into(); assert_eq!(u.face(), (Look::Problem, "x".into()));
        assert!(!u.idle() && { u.cfg = u.base.clone(); u.idle() });
        u.who[1].clear(); assert!(u.no_account() && { u.cfg.mode = Mode::Extend; !u.no_account() });
    }
    #[test]
    fn dropping() {
        let devs = [dev("k1", true, false), dev("k2", true, false), dev("m1", false, true), dev("m2", false, true)];
        let mons = [mon("A", 0), mon("B", 1920)];
        let go = |c: &Config, key: &str, to| drop_on(&Config::default(), c, &devs, &mons, key, to);
        let moved = |d: Drop| match d { Drop::Move(c) => (c.pc2.into_iter().map(|x| x.0).collect::<Vec<_>>().join(" "), c.monitor), x => panic!("{x:?}") };
        let none = with(&[]);
        assert_eq!([go(&none, "k1", None), go(&none, "k1", Some(0)), go(&none, "gone", Some(1)), go(&none, "B", Some(1))], [Drop::Nothing, Drop::Nothing, Drop::Nothing, Drop::Nothing]);
        assert_eq!(moved(go(&none, "k1", Some(1))), ("k1".into(), "".into()));
        assert_eq!(moved(go(&with(&["k1", "m1"]), "k1", Some(0))), ("m1".into(), "".into()));
        assert!(matches!(go(&with(&["k1"]), "k2", Some(1)), Drop::Refused(_)) && matches!(go(&with(&["m2"]), "m1", Some(1)), Drop::Refused(_)));
        // PC 1's last keyboard is gone already: that says nothing about a mouse.
        assert_eq!(moved(go(&with(&["k1", "k2"]), "m1", Some(1))).0, "k1 k2 m1");
        // Monitors swap, and swapping back leaves nothing to apply.
        assert_eq!(moved(go(&none, "A", Some(1))).1, "A");
        assert_eq!(moved(go(&none, "B", Some(0))).1, "A");
        assert_eq!(moved(go(&Config { monitor: "A".into(), ..none.clone() }, "A", Some(0))).1, "");
        assert!(matches!(drop_on(&none, &none, &devs, &mons[..1], "A", Some(1)), Drop::Refused(_)));

        let ok = |file: &[&str], c: &Config| check(&with(file), c, &devs, &mons).is_ok();
        assert!(ok(&[], &with(&["k1", "m1"])) && !ok(&["k1"], &with(&["k1", "k2"])) && !ok(&[], &with(&["gone"])) && ok(&["gone"], &with(&["gone"])));
        let bt = [devs[0].clone(), dev("k2", true, false), Device { usb: false, ..dev("m1", false, true) }, dev("m2", false, true)];
        assert!(matches!(drop_on(&none, &none, &bt, &mons, "m1", Some(1)), Drop::Refused(_)) && check(&none, &with(&["m1"]), &bt, &mons).is_err());
        assert!(!ok(&[], &Config { monitor: "gone".into(), ..none.clone() }));
    }
    #[test]
    fn fitting() {
        let work = |w, h| RECT { left: 0, top: 0, right: w, bottom: h };
        let f = (16, 39);
        assert_eq!(fit(work(1920, 1040), 96, f, (100, 50)), ([100, 50, W + 16, H + 39], 1.0));
        assert_eq!(fit(work(3840, 2080), 192, f, (100, 50)).0[2..], [2 * W + 16, 2 * H + 39]);
        // Off screen on any side comes back.
        assert_eq!(fit(work(1920, 1040), 96, f, (5000, 5000)).0[..2], [1920 - W - 16, 1040 - H - 39]);
        assert_eq!(fit(RECT { left: -1920, top: 0, right: 0, bottom: 1040 }, 96, f, (-9000, -50)).0[..2], [-1920, 0]);
        for (w, h) in [(800, 560), (1024, 728), (1366, 728), (640, 440)] {
            for dpi in [96, 120, 144, 192] { let (r, s) = fit(work(w, h), dpi, f, (700, 300)); assert!(r[0] >= 0 && r[1] >= 0 && r[0] + r[2] <= w && r[1] + r[3] <= h && s <= dpi as f32 / 96.0, "{w} {h} {dpi} {r:?}") }
        }
    }
    fn full() -> Ui {
        let devs: Vec<Device> = (0..12).map(|i| dev(&format!("d{i:02}"), i % 3 != 1, i % 3 != 0)).collect();
        let base = Config { on: true, mode: Mode::Dual, speakers: [Side::Left, Side::Right].map(|k| Speaker { name: "Speakers (Realtek High Definition Audio)".into(), ..spk("s", k) }), ..with(&["d06", "d07", "d08", "d09", "d10", "d11"]) };
        let mons = vec![mon("A", 0), mon("B", 1920), mon("C", 3840)];
        Ui { slots: devs.iter().map(|d| d.id.clone()).chain(mons.iter().map(|m| m.id.clone())).collect(), devs, mons, speakers: vec![Speaker { id: "s".into(), name: "Speakers (Realtek High Definition Audio)".into(), side: Side::Both }], who: ["First".into(), "Second".into()], cfg: base.clone(), base, scale: 1.0, state: Some(State::Running), ..Default::default() }
    }
    #[test]
    fn nothing_overlaps() {
        let mut u = full();
        for (state, page) in [(State::Running, 0), (State::Missing, 0), (State::Running, 1), (State::Missing, 1)] {
            (u.state, u.page) = (Some(state), page);
            let c = controls(&u);
            assert_eq!(c.iter().filter(|c| c.id >= ID_CARD).count(), if page == 0 { 15 } else { 0 });
            // On the settings page each control lies inside one sheet, or outside all of them.
            for c in c.iter().filter(|_| page == 1) { let [x, y, w, h] = c.at; assert!(SHEETS.iter().any(|(r, _)| x >= r[0] + 16 && y >= r[1] + 40 && x + w <= r[0] + r[2] - 16 && y + h <= r[1] + r[3] - 10) || y + h <= 84 || y >= 578, "{} {:?}", c.name, c.at) }
            for (i, a) in c.iter().enumerate() {
                assert!(a.at[0] >= 16 && a.at[1] >= 16 && a.at[0] + a.at[2] <= W - 16 && a.at[1] + a.at[3] <= H - 16, "{}", a.name);
                for b in &c[..i] { let (a, r) = (a.at, b.at); assert!(a[0] >= r[0] + r[2] || r[0] >= a[0] + a[2] || a[1] >= r[1] + r[3] || r[1] >= a[1] + a[3], "{a:?} {r:?}") }
            }
        }
    }

    /// Everything a screen reader says and everything drawn is in the files of `lang`.
    #[test]
    fn every_text_is_translated() {
        let mut u = full();
        let mut all: Vec<String> = vec![];
        for (state, page, draft) in [(State::Running, 0, false), (State::Missing, 0, true), (State::Running, 1, false), (State::Stopped, 1, true)] {
            (u.state, u.page) = (Some(state), page);
            if draft { u.cfg = Config { on: false, mode: Mode::Clone, clipboard: !u.base.clipboard, volume: [0, 50], speakers: Default::default(), ..with(&["d00", "d01"]) } } else { u.cfg = u.base.clone() }
            all.extend(controls(&u).into_iter().map(|c| c.name));
        }
        all.extend(MODES.iter().flat_map(|m| [m.2, m.3]).chain(TOGGLES.iter().flat_map(|t| [t.0, t.1])).chain(SIDES.iter().map(|s| s.1)).chain(ACTIONS.iter().map(|a| a.1)).chain(SHEETS.iter().map(|s| s.1)).chain(HOTKEYS.iter().map(|k| k.2)).map(String::from));
        for s in &all { for i in 0..lang::tests::NAMES.len() {
            let t = lang::tests::in_language(i, s).unwrap_or_else(|| panic!("{}: {s}", lang::tests::NAMES[i]));
            assert!(!["pending", "unplugged", "selected", "Keyboard", "press", "Two people"].iter().any(|w| t.contains(w)), "{s}: {t}");
        } }
    }

    fn picture(hwnd: HWND, name: &str) {
        unsafe {
            RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
            let mut r: RECT = zeroed();
            GetWindowRect(hwnd, &mut r);
            let (w, h, dc) = (r.right - r.left, r.bottom - r.top, GetDC(null_mut()));
            let (m, b) = (CreateCompatibleDC(dc), CreateCompatibleBitmap(dc, w, h));
            let old = SelectObject(m, b);
            assert_ne!(PrintWindow(hwnd, m, 2), 0);
            SelectObject(m, old);
            let mut i: BITMAPINFO = zeroed();
            i.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: h, biPlanes: 1, biBitCount: 32, ..zeroed() };
            let mut px = vec![0u8; (w * h * 4) as usize];
            GetDIBits(m, b, 0, h as u32, px.as_mut_ptr().cast(), &mut i, DIB_RGB_COLORS);
            let mut f = b"BM".to_vec();
            for v in [54 + px.len() as u32, 0, 54, 40, w as u32, h as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] { f.extend(v.to_le_bytes()) }
            f.extend(px);
            std::fs::write(std::env::temp_dir().join(format!("ms_{name}.bmp")), f).unwrap();
        }
    }
    /// The pictures of the README, with made-up people: `cargo test readme_pictures -- --ignored` writes %TEMP%\ms_readme*.bmp
    #[test]
    #[ignore]
    fn readme_pictures() {
        let d = |name: &str, k, m| Device { name: name.into(), ..dev(name, k, m) };
        let devs = vec![d("Loud Keyboard", true, false), d("Good Mouse", false, true), d("Quiet Keyboard", true, false), d("Sticky Mouse", false, true)];
        let speakers = ["Desk Speakers", "Headset"].map(|n| Speaker { id: n.into(), name: n.into(), side: Side::Both });
        let base = Config { on: true, mode: Mode::Dual, speakers: speakers.clone(), ..with(&["Quiet Keyboard", "Sticky Mouse"]) };
        let mons = [("A", "The big one", 0), ("B", "The other one", 1920)].map(|(id, name, x)| Monitor { name: name.into(), ..mon(id, x) }).to_vec();
        let u = Ui { slots: devs.iter().map(|d| d.id.clone()).chain(mons.iter().map(|m| m.id.clone())).collect(), devs, mons, speakers: speakers.into(), who: ["You".into(), "Little Brother".into()], cfg: base.clone(), base, scale: 1.0, state: Some(State::Running), ..Default::default() };
        unsafe {
            let hwnd = open(u, WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
            SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            for (i, lang) in lang::tests::NAMES.iter().enumerate() {
                lang::tests::speak(i + 1);
                sync(hwnd);
                for (dark, look) in [(false, "light"), (true, "dark")] { ui(|u| u.dark = dark); picture(hwnd, &format!("readme_{lang}_{look}")) }
                click(hwnd, ID_PAGE);
                for _ in 0..2 { picture(hwnd, &format!("check_{lang}_settings")); std::thread::sleep(std::time::Duration::from_millis(300)) }
                click(hwnd, ID_PAGE);
            }
            lang::tests::speak(0);
            sync(hwnd);
            for (dark, name) in [(false, "readme_light"), (true, "readme_dark")] { ui(|u| u.dark = dark); picture(hwnd, name) }
            click(hwnd, ID_PAGE);
            ui(|u| { u.profiles = [Some("Two people \u{b7} 12-31 23:59".into()), None, Some("Extend \u{b7} 01-02 09:05".into())]; (u.previous, u.hotkeys) = (true, [true, true]) });
            sync(hwnd);
            // The first picture after a change of page may still miss a button, so it is taken twice.
            for (dark, name) in [(false, "readme_settings_light"), (true, "readme_settings_dark")] { ui(|u| u.dark = dark); for _ in 0..2 { picture(hwnd, name); std::thread::sleep(std::time::Duration::from_millis(300)) } }
            DestroyWindow(hwnd);
        }
    }
    /// Drives an invisible window of its own with messages; no real input, nothing is saved. Pictures go to %TEMP%.
    #[test]
    #[ignore]
    fn own_window() {
        unsafe {
            let hwnd = open(full(), WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
            SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let size = || { let mut r: RECT = zeroed(); GetWindowRect(hwnd, &mut r); (r.right - r.left, r.bottom - r.top) };
            let designed = |dpi: u32| { let mut r = RECT { left: 0, top: 0, right: W * dpi as i32 / 96, bottom: H * dpi as i32 / 96 }; AdjustWindowRectExForDpi(&mut r, STYLE, FALSE, WS_EX_CONTROLPARENT, dpi); (r.right - r.left, r.bottom - r.top) };
            let dpi = GetDpiForWindow(hwnd);
            let start = size();
            println!("dpi {dpi}, window {start:?}, designed {:?}", designed(dpi));

            let card = |k: &str| GetDlgItem(hwnd, ui(|u| u.card(k)).unwrap() as i32);
            let at = |x: i32, y: i32| (y << 16 | x & 0xFFFF) as LPARAM;
            let pc2 = || ui(|u| u.cfg.pc2.iter().map(|x| x.0.clone()).collect::<Vec<_>>()).unwrap();
            let before = pc2();
            // A plain click, and a shake below the threshold: nothing moves.
            let (h, ms) = (card("d00"), MK_LBUTTON as usize);
            SendMessageW(h, WM_LBUTTONDOWN, ms, at(20, 20)); SendMessageW(h, WM_MOUSEMOVE, ms, at(22, 21)); SendMessageW(h, WM_LBUTTONUP, 0, at(22, 21));
            assert_eq!(pc2(), before);
            for dark in [false, true] { ui(|u| u.dark = dark); picture(hwnd, if dark { "dark" } else { "light" }) }
            ui(|u| u.note = "Could not hand over the input devices. ".repeat(5));
            sync(hwnd);
            picture(hwnd, "error");
            // Lost capture and Esc cancel.
            for (m, w) in [(WM_CAPTURECHANGED, 0), (WM_COMMAND, IDCANCEL as usize)] {
                SendMessageW(h, WM_LBUTTONDOWN, ms, at(20, 20)); SendMessageW(h, WM_MOUSEMOVE, ms, at(480, 20));
                assert!(ui(|u| u.drag.as_ref().is_some_and(|d| d.live && d.over == Some(1) && d.ghost != 0)).unwrap());
                SendMessageW(if m == WM_COMMAND { hwnd } else { h }, m, w, 0);
                assert!(ui(|u| u.drag.is_none()).unwrap());
                SendMessageW(h, WM_LBUTTONUP, 0, at(480, 20));
                assert_eq!(pc2(), before);
            }
            // Outside both panels: nothing. On PC 2's: the draft changes, the saved settings do not.
            SendMessageW(h, WM_LBUTTONDOWN, ms, at(20, 20)); SendMessageW(h, WM_MOUSEMOVE, ms, at(480, 900)); SendMessageW(h, WM_LBUTTONUP, 0, at(480, 900));
            assert_eq!(pc2(), before);
            SendMessageW(h, WM_LBUTTONDOWN, ms, at(20, 20)); SendMessageW(h, WM_MOUSEMOVE, ms, at(480, 20));
            let kids = IsWindow(h);
            picture(hwnd, "drag");
            SendMessageW(h, WM_LBUTTONUP, 0, at(480, 20));
            assert!(kids != 0 && has(&ui(|u| u.cfg.clone()).unwrap(), "d00") && ui(|u| u.pending() && u.base.pc2.len() == 6).unwrap());
            // The card of a device that is unplugged in the hand.
            let h = card("d01");
            SendMessageW(h, WM_LBUTTONDOWN, ms, at(20, 20)); SendMessageW(h, WM_MOUSEMOVE, ms, at(480, 20));
            ui(|u| u.devs.retain(|d| d.id != "d01"));
            update(hwnd);
            assert!(ui(|u| u.drag.is_none()).unwrap() && !pc2().contains(&"d01".into()));
            // Monitor, speaker side, mode: pending marks.
            let h = card("A");
            SendMessageW(h, WM_LBUTTONDOWN, ms, at(20, 20)); SendMessageW(h, WM_MOUSEMOVE, ms, at(480, 20)); SendMessageW(h, WM_LBUTTONUP, 0, at(480, 20));
            for id in [ID_MODE + 1, ID_POWER, ID_SIDE] { SendMessageW(GetDlgItem(hwnd, id as i32), BM_CLICK, 0, 0); }
            assert_eq!(ui(|u| (u.cfg.monitor.clone(), u.cfg.mode, u.cfg.on, u.cfg.speakers[0].side)).unwrap(), ("A".into(), Mode::Extend, false, Side::Both));
            // Enter on a card applies nothing.
            SetFocus(card("d02")); SendMessageW(hwnd, WM_COMMAND, IDOK as usize, 0);
            assert!(ui(|u| u.pending()).unwrap() && IsWindowEnabled(GetDlgItem(hwnd, ID_APPLY as i32)) != 0);
            for dark in [false, true] { ui(|u| { u.dark = dark; u.note.clear(); u.active.insert("d03".into(), Instant::now()); }); picture(hwnd, if dark { "pending_dark" } else { "pending" }) }
            click(hwnd, ID_CANCEL);
            assert!(ui(|u| !u.pending()).unwrap() && IsWindowEnabled(GetDlgItem(hwnd, ID_APPLY as i32)) == 0);

            // The settings page: draft and marks as on the first one.
            click(hwnd, ID_PAGE);
            assert!(card("d02").is_null() && !GetDlgItem(hwnd, ID_VOLUME as i32).is_null());
            ui(|u| { u.profiles = [Some("Two people · 12-31 23:59".into()), None, Some("Extend · 01-02 09:05".into())]; (u.previous, u.hotkeys) = (true, [true, false]) });
            sync(hwnd);
            for dark in [false, true] { ui(|u| u.dark = dark); picture(hwnd, if dark { "settings_dark" } else { "settings" }) }
            for id in [ID_VOLUME, ID_VOLUME, ID_VOLUME + 1, ID_VOLUME + 3, ID_TOGGLE, ID_TOGGLE + 2] { SendMessageW(GetDlgItem(hwnd, id as i32), BM_CLICK, 0, 0); }
            assert_eq!(ui(|u| (u.cfg.volume, u.cfg.clipboard, u.cfg.awake, u.cfg.notify, u.base.volume)).unwrap(), ([95, 100], true, true, false, [100, 100]));
            ui(|u| u.cfg.volume[1] = 3); click(hwnd, ID_VOLUME + 2); click(hwnd, ID_VOLUME + 2);
            assert_eq!(ui(|u| u.cfg.volume[1]).unwrap(), 0);
            for dark in [false, true] { ui(|u| u.dark = dark); picture(hwnd, if dark { "settings_pending_dark" } else { "settings_pending" }) }
            // Closing only hides, with the draft.
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            assert!(IsWindow(hwnd) != 0 && IsWindowVisible(hwnd) == 0 && ui(|u| u.pending() && u.page == 1).unwrap());
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            click(hwnd, ID_CANCEL); click(hwnd, ID_PAGE);
            assert!(ui(|u| !u.pending() && u.page == 0).unwrap() && !card("d02").is_null());
            // First time on this account; a test sound under way.
            ui(|u| { u.who[1].clear(); u.dark = false }); sync(hwnd); picture(hwnd, "account");
            ui(|u| { u.who[1] = "Second".into(); u.testing = Some(1) }); sync(hwnd); picture(hwnd, "testing");
            ui(|u| u.testing = None);

            // Size: nobody can change it, and it comes back from anywhere.
            for (w, h) in [(3000, 2000), (200, 100)] { SetWindowPos(hwnd, null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE); assert_eq!(size(), start) }
            for d in [192u32, 120, 144, 96, 192, dpi] {
                let huge = RECT { left: 50, top: 50, right: 5050, bottom: 4050 };
                SendMessageW(hwnd, WM_DPICHANGED, (d << 16 | d) as usize, &huge as *const RECT as LPARAM);
                println!("dpi {d}: {:?}, scale {:?}", size(), ui(|u| u.scale));
                let (mut mi, mut f): (MONITORINFO, RECT) = (zeroed(), zeroed());
                mi.cbSize = size_of::<MONITORINFO>() as u32;
                GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
                AdjustWindowRectExForDpi(&mut f, STYLE, FALSE, WS_EX_CONTROLPARENT, d);
                let want = fit(mi.rcWork, d, (f.right - f.left, f.bottom - f.top), (0, 0)).0;
                assert!(size() == (want[2], want[3]) && (d != 120 || size() == designed(d)));
                if d == 144 { picture(hwnd, "scaled") }
            }
            assert_eq!(size(), start);
            SetWindowPos(hwnd, null_mut(), 9000, 9000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            SendMessageW(hwnd, WM_DISPLAYCHANGE, 32, 0);
            let (mut r, mut mi): (RECT, MONITORINFO) = (zeroed(), zeroed());
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            GetWindowRect(hwnd, &mut r);
            assert_ne!(GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi), 0);
            let k = mi.rcWork;
            println!("after display change {:?} in {:?}, {} {} {}", (r.left, r.top, r.right, r.bottom), (k.left, k.top, k.right, k.bottom), size().0, size().1, ui(|u| u.devs.len()).unwrap());
            assert!(r.left >= k.left && r.top >= k.top && r.right <= k.right && r.bottom <= k.bottom);
            // Not onto PC 2's monitor while its picture covers that.
            let two = ui(|u| { (u.base.on, u.base.mode, u.state) = (true, Mode::Dual, Some(State::Running)); pc2_monitor(&u.mons, "").map(|m| m.rect) }).unwrap();
            if let Some(m) = two && (m.0, m.1) != (0, 0) {
                SetWindowPos(hwnd, null_mut(), m.0 + 300, m.1 + 200, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                place(hwnd, dpi, None);
                GetWindowRect(hwnd, &mut r);
                assert!(r.right <= m.0 || r.left >= m.0 + m.2 || r.bottom <= m.1 || r.top >= m.1 + m.3, "still on PC 2's monitor");
                println!("left PC 2's monitor");
            }
            DestroyWindow(hwnd);
        }
    }
}
