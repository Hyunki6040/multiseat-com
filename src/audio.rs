//! Who hears what: PC 2's sound arrives in PC 1's session as the audio of the `multiseat-com host` process.
//! Unless both people simply share one whole speaker, every program plays into a silent virtual speaker (made the Windows default),
//! and one thread per person copies that person's processes from there to their speaker or half of it. No program's volume is touched.
use std::{ffi::c_void, mem::{transmute, zeroed}, path::PathBuf, ptr::{null, null_mut}, sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering::SeqCst}, mpsc}, thread::JoinHandle, time::{Duration, Instant}};
use windows_sys::{core::GUID, Win32::{Foundation::*, Media::Audio::*, System::{Com::{*, StructuredStorage::{PROPVARIANT, PropVariantClear}}, RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId}, Threading::*}}};
use super::{config::{self, Side, Speaker}, wide};

/// shortcut: the only silent speaker known here is the one Steam installs; without it separate sound is refused. Add names of other virtual speakers when needed.
const SINK: &str = "Steam Streaming Speakers";
const VIRTUAL: &str = "Steam Streaming";
const RATE: u32 = 48000;
/// Frames kept waiting in the speaker's buffer (30 ms).
const FILL: usize = 1440;

const ENUMERATOR: GUID = GUID::from_u128(0xBCDE0395_E52F_467C_8E3D_C4579291692E);
const IID_ENUMERATOR: GUID = GUID::from_u128(0xA95664D2_9614_4F35_A746_DE8DB63617E6);
const IID_CLIENT: GUID = GUID::from_u128(0x1CB9AD4C_DBFA_4C32_B178_C2F568A703B2);
const IID_RENDER: GUID = GUID::from_u128(0xF294ACFC_3146_4483_A7BF_ADDCA7C260E2);
const IID_CAPTURE: GUID = GUID::from_u128(0xC8ADBD64_E71E_48A0_A4DE_185C395CD317);
const IID_VOLUME: GUID = GUID::from_u128(0x5CDF2C82_841E_4546_9722_0CF74078229A);
const IID_HANDLER: GUID = GUID::from_u128(0x41D949AB_9862_444A_80F6_C261334DA5EB);
const IID_AGILE: GUID = GUID::from_u128(0x94EA2B94_E9CC_49E0_C0FF_EE64CA8F5B90);
const IID_UNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
// Undocumented but unchanged since Windows 7: the only way to change the default speaker.
const POLICY: GUID = GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);
const IID_POLICY: GUID = GUID::from_u128(0xF8679F50_850A_41CF_9C72_430F290290C8);

/// Owned COM pointer; methods are called by vtable slot.
struct Com(*mut c_void);
impl Drop for Com { fn drop(&mut self) { unsafe { let f: unsafe extern "system" fn(*mut c_void) -> u32 = transmute(self.slot(2)); f(self.0); } } }
impl Com { unsafe fn slot(&self, i: usize) -> *const c_void { unsafe { *(*(self.0 as *const *const *const c_void)).add(i) } } }
/// com!(object, slot, "name for errors", argument => type, ..) -> Result<HRESULT, String>
macro_rules! com { ($o:expr, $slot:expr, $what:expr $(, $a:expr => $t:ty)*) => {{
    let o: &Com = &$o;
    #[allow(unused_unsafe)]
    let hr = unsafe { let f: unsafe extern "system" fn(*mut c_void $(, $t)*) -> i32 = transmute(o.slot($slot)); f(o.0 $(, $a)*) };
    check($what, hr)
}} }
fn check(what: &str, hr: i32) -> Result<i32, String> { if hr < 0 { Err(format!("{what} 0x{hr:08X}")) } else { Ok(hr) } }
fn create(class: &GUID, iid: &GUID) -> Result<Com, String> { let mut p = null_mut(); check("CoCreateInstance", unsafe { CoCreateInstance(class, null_mut(), CLSCTX_ALL, iid, &mut p) })?; Ok(Com(p)) }
fn init_com() { unsafe { CoInitializeEx(null(), COINIT_MULTITHREADED as u32) }; }
unsafe fn text(p: *const u16) -> String { unsafe { if p.is_null() { return String::new() } let n = (0..).take_while(|&i| *p.add(i) != 0).count(); String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) } }

fn device(id: &str) -> Result<Com, String> { let mut p = null_mut(); com!(create(&ENUMERATOR, &IID_ENUMERATOR)?, 5, "GetDevice", wide(id).as_ptr() => *const u16, &mut p => *mut *mut c_void)?; Ok(Com(p)) }
fn device_id(d: &Com) -> Result<String, String> { let mut p = null_mut(); com!(d, 5, "GetId", &mut p => *mut *mut u16)?; unsafe { let s = text(p); CoTaskMemFree(p.cast()); Ok(s) } }
fn activate(d: &Com, iid: &GUID) -> Result<Com, String> { let mut p = null_mut(); com!(d, 3, "Activate", iid => *const GUID, CLSCTX_ALL => u32, null() => *const c_void, &mut p => *mut *mut c_void)?; Ok(Com(p)) }
/// Every active playback endpoint, virtual ones too.
fn endpoints() -> Result<Vec<Speaker>, String> {
    let (mut p, mut n) = (null_mut(), 0u32);
    com!(create(&ENUMERATOR, &IID_ENUMERATOR)?, 3, "EnumAudioEndpoints", 0 => i32, DEVICE_STATE_ACTIVE => u32, &mut p => *mut *mut c_void)?;
    let all = Com(p);
    com!(all, 3, "GetCount", &mut n => *mut u32)?;
    let one = |i: u32| -> Result<Speaker, String> {
        let mut p = null_mut();
        com!(all, 4, "Item", i => u32, &mut p => *mut *mut c_void)?;
        let d = Com(p);
        com!(d, 4, "OpenPropertyStore", 0 => u32, &mut p => *mut *mut c_void)?;
        let (props, key, mut v) = (Com(p), (GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0), 14u32), unsafe { zeroed::<PROPVARIANT>() }); // PKEY_Device_FriendlyName
        com!(props, 5, "GetValue", (&raw const key).cast() => *const c_void, &mut v => *mut PROPVARIANT)?;
        let name = unsafe { let s = if v.Anonymous.Anonymous.vt == 31 { text(v.Anonymous.Anonymous.Anonymous.pwszVal) } else { String::new() }; PropVariantClear(&mut v); s };
        Ok(Speaker { id: device_id(&d)?, name, side: Side::Both })
    };
    Ok((0..n).filter_map(|i| one(i).ok()).collect()) // one may vanish while listing
}
/// Real playback endpoints, `side` always Both. On its own thread, so the caller's COM mode stays its own choice.
pub fn speakers() -> Vec<Speaker> {
    let all = std::thread::spawn(|| { init_com(); endpoints() }).join();
    all.ok().and_then(Result::ok).unwrap_or_default().into_iter().filter(|s| !s.name.contains(VIRTUAL)).collect()
}

/// Role 0 = console, 1 = multimedia, 2 = communications.
fn default_speaker(role: i32) -> Result<String, String> { let mut p = null_mut(); com!(create(&ENUMERATOR, &IID_ENUMERATOR)?, 4, "GetDefaultAudioEndpoint", 0 => i32, role => i32, &mut p => *mut *mut c_void)?; device_id(&Com(p)) }
fn set_default_speaker(id: &str, role: i32) -> Result<(), String> { com!(create(&POLICY, &IID_POLICY)?, 13, "SetDefaultEndpoint", wide(id).as_ptr() => *const u16, role => i32).map(|_| ()) }

const RESTORE: &str = "audio-restore";
/// Some account's default speaker may still have to be put back, see `Saved`. For the service, which then runs `multiseat-com restore`.
pub fn restore_pending() -> bool { std::fs::read_dir(config::dir()).is_ok_and(|d| d.flatten().any(|f| is_restore(&f.file_name().to_string_lossy()))) }
fn is_restore(name: &str) -> bool { name.starts_with(RESTORE) && name.ends_with(".txt") }
/// The default speakers before we changed them: on disk first, so a crash or power cut cannot leave the PC on the silent speaker.
#[derive(Clone, PartialEq, Debug, Default)]
struct Saved { ours: String, before: [String; 3] }
impl Saved {
    /// One per account, because each has its own default speaker and the next one to sign in must not take this one's for its own.
    fn file() -> PathBuf { config::dir().join(format!("{RESTORE}-{}.txt", super::agent::my_sid().unwrap_or_default())) }
    fn load() -> Self {
        let read = |p| std::fs::read_to_string(p).ok().map(|t| Self::parse(&t));
        if let Some(s) = read(Self::file()) { return s }
        // From before there was one per account: taken over by whoever it still applies to, left alone by the others.
        let old = config::dir().join(format!("{RESTORE}.txt"));
        let Some(s) = read(old.clone()).filter(|s| defaults().is_ok_and(|now| s.applies(&now))) else { return Self::default() };
        if std::fs::write(Self::file(), s.text()).is_ok() { let _ = std::fs::remove_file(old); }
        s
    }
    fn applies(&self, now: &[String; 3]) -> bool { !self.ours.is_empty() && now.contains(&self.ours) }
    fn parse(t: &str) -> Self { let mut l = t.lines().map(String::from); let mut next = || l.next().unwrap_or_default(); Saved { ours: next(), before: [next(), next(), next()] } }
    fn text(&self) -> String { format!("{}\n{}\n", self.ours, self.before.join("\n")) }
    /// What to remember when `now` are the current defaults and all three become `target`: a default that is not ours is the user's choice.
    fn switch(&self, now: &[String; 3], target: &str) -> Self { Saved { ours: target.into(), before: std::array::from_fn(|r| if !self.ours.is_empty() && now[r] == self.ours { self.before[r].clone() } else { now[r].clone() }) } }
}

/// `default` = what must be the Windows default speaker, None = leave it alone. `out` = where each person's sound is copied to, None = no copying needed.
#[derive(PartialEq, Debug)]
struct Plan { default: Option<String>, out: Option<[String; 2]> }
/// The real speaker meant by a choice; `original` = the user's default one.
fn speaker_for(w: &Speaker, original: &str, all: &[Speaker]) -> Result<String, String> {
    let real = |id: &str| all.iter().any(|s| s.id == id && !s.name.contains(VIRTUAL));
    if !w.id.is_empty() { return if real(&w.id) { Ok(w.id.clone()) } else { Err(format!("Speaker not found: {}", w.name)) } }
    if real(original) { return Ok(original.into()) }
    all.iter().find(|s| real(&s.id)).map(|s| s.id.clone()).ok_or("no usable speaker".into())
}
/// `mixed` = somebody's volume needs a copy to be applied to, even when both share one whole speaker.
fn plan(want: &[Speaker; 2], mixed: bool, original: &str, all: &[Speaker]) -> Result<Plan, String> {
    let out = [speaker_for(&want[0], original, all)?, speaker_for(&want[1], original, all)?];
    if !mixed && out[0] == out[1] && want.iter().all(|w| w.side == Side::Both) { return Ok(Plan { default: (out[0] != original).then(|| out[0].clone()), out: None }) }
    let sink = all.iter().find(|s| s.name.contains(SINK)).ok_or(format!("Separating the sound needs the virtual speaker \"{SINK}\" (it comes with Steam)"))?;
    Ok(Plan { default: Some(sink.id.clone()), out: Some(out) })
}

/// Each person's volume in percent. Read by the running copies, so that a change needs no restart.
static VOLUME: [AtomicU32; 2] = [AtomicU32::new(100), AtomicU32::new(100)];
/// Squared, which is close to how Windows' own slider sounds: 50 = -12 dB. 100 is exactly 1.
fn loud(percent: u32) -> f32 { (percent.min(100) as f32 / 100.0).powi(2) }

/// What to add to a speaker buffer that still holds `fill` frames. The two devices have different clocks: a frame more or less now and then keeps the delay constant.
fn mix(input: &[f32], side: Side, gain: f32, fill: usize) -> Vec<f32> {
    if fill > FILL * 4 { return vec![] }
    let mut out = if fill == 0 { vec![0.0; FILL * 2] } else { vec![] };
    for f in input.chunks_exact(2) {
        let (l, r) = (f[0] * gain, f[1] * gain);
        out.extend(match side { Side::Both => [l, r], Side::Left => [(l + r) / 2.0, 0.0], Side::Right => [0.0, (l + r) / 2.0] });
    }
    let n = out.len();
    if fill > FILL * 3 / 2 && n >= 2 { out.truncate(n - 2) } else if fill > 0 && fill < FILL / 2 && n >= 2 { out.extend_from_within(n - 2..) }
    out
}

#[repr(C)]
struct Handler { table: *const [*const c_void; 4], refs: AtomicU32, event: HANDLE }
struct Table([*const c_void; 4]);
unsafe impl Sync for Table {}
static HANDLER: Table = Table([h_query as *const c_void, h_add as *const c_void, h_release as *const c_void, h_done as *const c_void]);
unsafe extern "system" fn h_query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> i32 { unsafe {
    let i = &*iid;
    let known = [IID_UNKNOWN, IID_AGILE, IID_HANDLER].iter().any(|g| (g.data1, g.data2, g.data3, g.data4) == (i.data1, i.data2, i.data3, i.data4));
    *out = if known { h_add(this); this } else { null_mut() };
    if known { S_OK } else { E_NOINTERFACE }
} }
unsafe extern "system" fn h_add(this: *mut c_void) -> u32 { unsafe { (*(this as *mut Handler)).refs.fetch_add(1, SeqCst) + 1 } }
unsafe extern "system" fn h_release(this: *mut c_void) -> u32 { unsafe {
    let h = this as *mut Handler;
    let n = (*h).refs.fetch_sub(1, SeqCst) - 1;
    if n == 0 { CloseHandle((*h).event); drop(Box::from_raw(h)) }
    n
} }
unsafe extern "system" fn h_done(this: *mut c_void, _: *mut c_void) -> i32 { unsafe { SetEvent((*(this as *mut Handler)).event) }; S_OK }

/// Whose sound: process `pid` with its children, or everybody else's.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Source { pid: u32, others: bool }
/// Audio client that records what `src` plays, on whichever speaker (Windows process loopback).
fn recorder(src: Source) -> Result<Com, String> { unsafe {
    let event = CreateEventW(null(), 0, 0, null());
    let done = Com(Box::into_raw(Box::new(Handler { table: &HANDLER.0, refs: AtomicU32::new(1), event })).cast());
    let mut a = AUDIOCLIENT_ACTIVATION_PARAMS { ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 { ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
        TargetProcessId: src.pid, ProcessLoopbackMode: if src.others { PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE } else { PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE } } } };
    let mut v: PROPVARIANT = zeroed();
    v.Anonymous.Anonymous.vt = 65; // VT_BLOB
    v.Anonymous.Anonymous.Anonymous.blob = BLOB { cbSize: size_of_val(&a) as u32, pBlobData: (&raw mut a).cast() };
    let mut op = null_mut();
    check("ActivateAudioInterfaceAsync", ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IID_CLIENT, &v, done.0, &mut op))?;
    let op = Com(op);
    if WaitForSingleObject(event, 3000) != WAIT_OBJECT_0 { return Err("process loopback: no answer".into()) }
    let (mut hr, mut p) = (0, null_mut());
    com!(op, 3, "GetActivateResult", &mut hr => *mut i32, &mut p => *mut *mut c_void)?;
    check("process loopback", hr)?;
    Ok(Com(p))
} }
/// Starts a shared 48 kHz stereo float stream; returns its render or capture service.
fn start(client: &Com, record: bool) -> Result<Com, String> {
    let f = WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
    // NOPERSIST: a volume set for our own copy in the mixer is not remembered by Windows.
    let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | if record { AUDCLNT_STREAMFLAGS_LOOPBACK } else { AUDCLNT_STREAMFLAGS_NOPERSIST };
    com!(client, 3, "Initialize", AUDCLNT_SHAREMODE_SHARED => i32, flags => u32, 2_000_000 => i64, 0 => i64, &f => *const WAVEFORMATEX, null() => *const GUID)?;
    let mut p = null_mut();
    com!(client, 14, "GetService", if record { &IID_CAPTURE } else { &IID_RENDER } => *const GUID, &mut p => *mut *mut c_void)?;
    let service = Com(p);
    com!(client, 10, "Start")?;
    Ok(service)
}
fn read(capture: &Com, mut f: impl FnMut(&[f32]) -> Result<(), String>) -> Result<(), String> {
    loop {
        let (mut p, mut n, mut flags) = (null_mut::<f32>(), 0u32, 0u32);
        if com!(capture, 3, "GetBuffer", &mut p => *mut *mut f32, &mut n => *mut u32, &mut flags => *mut u32, null_mut() => *mut u64, null_mut() => *mut u64)? != S_OK { return Ok(()) }
        let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT as u32 != 0;
        let r = if silent { f(&vec![0.0; n as usize * 2]) } else { f(unsafe { std::slice::from_raw_parts(p, n as usize * 2) }) };
        com!(capture, 4, "ReleaseBuffer", n => u32)?;
        r?
    }
}
/// Test sound: one beep for PC 1, two higher ones for PC 2, as stereo samples on `side`.
fn beeps(person: usize, side: Side) -> Vec<f32> {
    let (hz, n) = ([660.0, 880.0][person], RATE as usize / 4);
    let one = (0..n * 3 / 2).flat_map(|i| {
        // Faded at both ends, so that it does not click.
        let v = if i < n { (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * 0.25 * (i.min(n - i) as f32 / 500.0).min(1.0) } else { 0.0 };
        [if side == Side::Right { 0.0 } else { v }, if side == Side::Left { 0.0 } else { v }]
    });
    one.collect::<Vec<_>>().repeat(person + 1)
}
fn play(id: &str, data: &[f32]) -> Result<(), String> {
    init_com();
    let speaker = activate(&device(id)?, &IID_CLIENT)?;
    let render = start(&speaker, false)?;
    for part in data.chunks(FILL * 2) { while padding(&speaker)? > FILL * 4 { std::thread::sleep(Duration::from_millis(5)) } write(&render, part)? }
    let until = Instant::now() + Duration::from_secs(1);
    while padding(&speaker)? > 0 && Instant::now() < until { std::thread::sleep(Duration::from_millis(10)) }
    std::thread::sleep(Duration::from_millis(60)); // still inside the device
    Ok(())
}
/// The test sound the way every program's sound goes: to this desktop's default speaker, through the split if there is one. Blocks while it plays.
pub fn test_here(person: usize) -> Result<(), String> { init_com(); play(&default_speaker(1)?, &beeps(person, Side::Both)) }
/// The test sound straight to a speaker and side. Only for a process whose own sound is not copied: the seat, or any while there is no split.
pub fn test_on(person: usize, s: &Speaker) -> Result<(), String> {
    init_com();
    let original = Saved::load().switch(&defaults()?, "").before[1].clone();
    let g = loud(VOLUME[person].load(SeqCst));
    play(&speaker_for(s, &original, &endpoints()?)?, &beeps(person, s.side).iter().map(|v| v * g).collect::<Vec<_>>())
}
fn padding(client: &Com) -> Result<usize, String> { let mut n = 0u32; com!(client, 6, "GetCurrentPadding", &mut n => *mut u32)?; Ok(n as usize) }
fn write(render: &Com, data: &[f32]) -> Result<(), String> {
    let (n, mut p) = (data.len() as u32 / 2, null_mut::<f32>());
    if n == 0 { return Ok(()) }
    com!(render, 3, "GetBuffer", n => u32, &mut p => *mut *mut f32)?;
    unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len()) };
    com!(render, 4, "ReleaseBuffer", n => u32, 0 => u32).map(|_| ())
}
/// Volume keys move the default speaker, which is the silent one: its level is the factor for PC 1's sound.
fn level(volume: &Com) -> Result<f32, String> {
    let (mut db, mut mute) = (0f32, 0i32);
    com!(volume, 8, "GetMasterVolumeLevel", &mut db => *mut f32)?;
    com!(volume, 15, "GetMute", &mut mute => *mut i32)?;
    Ok(if mute != 0 { 0.0 } else { 10f32.powf(db.min(0.0) / 20.0) })
}

/// `knob` = endpoint whose volume and mute apply to this copy, empty = none.
#[derive(Clone, PartialEq, Debug)]
struct Route { person: usize, src: Source, out: String, side: Side, knob: String }
/// One running copy; dropping it stops it.
struct Lane { route: Route, stop: Arc<AtomicBool>, thread: Option<JoinHandle<Result<(), String>>> }
impl Drop for Lane { fn drop(&mut self) { self.stop.store(true, SeqCst) } }
impl Lane {
    /// Returns once sound flows.
    fn start(route: Route) -> Result<Self, String> {
        let (stop, (ready, up), r) = (Arc::new(AtomicBool::new(false)), mpsc::channel(), route.clone());
        let s = stop.clone();
        let mut lane = Lane { route, stop, thread: Some(std::thread::spawn(move || copy(&r, &s, ready))) };
        match up.recv_timeout(Duration::from_secs(5)) {
            Ok(()) => Ok(lane),
            Err(mpsc::RecvTimeoutError::Timeout) => Err("no answer".into()),
            Err(_) => Err(lane.failure().unwrap_or_default()),
        }
    }
    fn failure(&mut self) -> Option<String> { self.thread.take()?.join().unwrap_or(Err("aborted".into())).err() }
    fn dead(&self) -> bool { self.thread.as_ref().is_none_or(|t| t.is_finished()) }
}
fn copy(r: &Route, stop: &AtomicBool, ready: mpsc::Sender<()>) -> Result<(), String> {
    init_com();
    unsafe { AvSetMmThreadCharacteristicsW(wide("Audio").as_ptr(), &mut 0) };
    let speaker = activate(&device(&r.out)?, &IID_CLIENT)?;
    let mut f = null_mut::<WAVEFORMATEX>();
    com!(speaker, 8, "GetMixFormat", &mut f => *mut *mut WAVEFORMATEX)?;
    let channels = unsafe { let n = (*f).nChannels; CoTaskMemFree(f.cast()); n };
    if channels < 2 && r.side != Side::Both { return Err("not a stereo speaker, so it cannot be split into left and right".into()) }
    let knob = if r.knob.is_empty() { None } else { Some(activate(&device(&r.knob)?, &IID_VOLUME)?) };
    let gain = || knob.as_ref().map_or(Ok(1.0), level);
    let recorder = recorder(r.src)?;
    let (render, capture) = (start(&speaker, false)?, start(&recorder, true)?);
    let _ = ready.send(());
    while !stop.load(SeqCst) {
        let g = gain()? * loud(VOLUME[r.person].load(SeqCst));
        read(&capture, |x| write(&render, &mix(x, r.side, g, padding(&speaker)?)))?;
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Windows mutes a desktop that is switched away, and the default speaker belongs to the whole PC: then it must not be ours.
fn on_console() -> bool { let mut s = 0; unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut s) != 0 && s == WTSGetActiveConsoleSessionId() } }

/// State of the routing. Lives on one thread, which must have COM initialised by `Audio` itself.
#[derive(Default)]
pub struct Audio { ready: bool, saved: Saved, lanes: [Option<Lane>; 2], split: Option<[Speaker; 2]>, failed: Option<(Instant, [Speaker; 2], String)> }
impl Audio {
    /// Called about twice a second; makes the sound match. `None` = undo everything ever changed. `host` = process id of `multiseat-com host`,
    /// which must be a child of this process: PC 1's sound is "everything not played by this process and its children".
    pub fn apply(&mut self, want: Option<&[Speaker; 2]>, volume: [u8; 2], host: Option<u32>) -> Result<(), String> {
        if !self.ready { init_com(); self.saved = Saved::load(); self.ready = true }
        for (v, p) in VOLUME.iter().zip(volume) { v.store(if want.is_some() { p as u32 } else { 100 }, SeqCst) }
        let Some(want) = want.filter(|_| on_console()) else { self.failed = None; return self.undo() };
        if let Some((at, w, e)) = &self.failed && w == want && at.elapsed().as_secs() < 5 { return Err(e.clone()) }
        self.failed = None;
        self.route(want, volume != [100; 2], host).map_err(|e| {
            // Better everybody on the normal speaker than somebody without sound.
            let e = self.undo().err().map_or(e.clone(), |u| format!("{e}; {u}"));
            self.failed = Some((Instant::now(), want.clone(), e.clone()));
            e
        })
    }
    fn route(&mut self, want: &[Speaker; 2], quiet: bool, host: Option<u32>) -> Result<(), String> {
        let now = defaults()?;
        let original = self.saved.switch(&now, "").before;
        // A split made for a volume stays when that is back at 100, so that moving it over the end makes no gap.
        let p = plan(want, quiet || self.split.as_ref() == Some(want), &original[1], &endpoints()?)?;
        let me = unsafe { GetCurrentProcessId() };
        for i in 0..2 {
            let src = if i == 0 { Some(Source { pid: me, others: true }) } else { host.map(|pid| Source { pid, others: false }) };
            let route = p.out.as_ref().zip(src).map(|(o, src)| Route { person: i, src, out: o[i].clone(), side: want[i].side, knob: if i == 0 { p.default.clone().unwrap_or_default() } else { String::new() } });
            let fail = |e: String| format!("Cannot send PC {}'s sound to the speaker ({e})", i + 1);
            if let Some(l) = &mut self.lanes[i] {
                if l.dead() { return Err(fail(l.failure().unwrap_or_default())) }
                if Some(&l.route) == route.as_ref() { continue }
            }
            self.lanes[i] = None;
            if let Some(r) = route { self.lanes[i] = Some(Lane::start(r).map_err(fail)?) }
        }
        self.split = p.out.map(|_| want.clone());
        match p.default { Some(d) => self.switch(&now, &d), None => self.restore() }
    }
    fn switch(&mut self, now: &[String; 3], target: &str) -> Result<(), String> {
        if now.iter().all(|n| n == target) && self.saved.ours == target { return Ok(()) }
        let s = self.saved.switch(now, target);
        std::fs::write(Saved::file(), s.text()).map_err(|e| format!("Cannot remember the default speaker: {e}"))?;
        self.saved = s;
        for r in (0..3).filter(|&r| now[r] != target) { set_default_speaker(target, r as i32).map_err(|e| format!("Cannot change the default speaker ({e})"))? }
        Ok(())
    }
    /// Puts back every default that is still ours; one the user changed meanwhile stays.
    fn restore(&mut self) -> Result<(), String> {
        if self.saved.ours.is_empty() { return Ok(()) }
        let all = endpoints()?;
        let real = |id: &str| all.iter().any(|s| s.id == id);
        for (r, _) in defaults()?.iter().enumerate().filter(|(_, n)| **n == self.saved.ours) {
            let old = &self.saved.before[r];
            // None at all for now (they went to sleep with the monitors): the file stays for the next try.
            let to = if real(old) { old } else { &all.iter().find(|s| !s.name.contains(VIRTUAL)).ok_or("The speaker to go back to is not connected.")?.id };
            set_default_speaker(to, r as i32).map_err(|e| format!("Cannot restore the default speaker ({e})"))?
        }
        match std::fs::remove_file(Saved::file()) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", Saved::file().display())), _ => {} }
        self.saved = Saved::default();
        Ok(())
    }
    fn undo(&mut self) -> Result<(), String> { let r = self.restore(); (self.lanes, self.split) = ([None, None], None); r }
}
impl Drop for Audio { fn drop(&mut self) { if self.ready { let _ = self.undo(); } } }
fn defaults() -> Result<[String; 3], String> { Ok([default_speaker(0)?, default_speaker(1)?, default_speaker(2)?]) }

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};

    #[test]
    fn who_goes_where() {
        let s = |id: &str, name: &str, side| Speaker { id: id.into(), name: name.into(), side };
        let all = [s("v", "Speakers (Steam Streaming Speakers)", Side::Both), s("a", "A", Side::Both), s("b", "B", Side::Both)];
        let go = |x: (&str, Side), y: (&str, Side), all: &[Speaker]| plan(&[s(x.0, "", x.1), s(y.0, "", y.1)], false, "a", all);
        let split = |x: &str, y: &str| Ok(Plan { default: Some("v".into()), out: Some([x.into(), y.into()]) });
        assert_eq!(go(("", Side::Both), ("", Side::Both), &all), Ok(Plan { default: None, out: None }));
        assert_eq!(go(("b", Side::Both), ("b", Side::Both), &all[1..]), Ok(Plan { default: Some("b".into()), out: None }));
        assert_eq!(go(("", Side::Left), ("a", Side::Right), &all), split("a", "a"));
        assert_eq!(go(("b", Side::Both), ("", Side::Both), &all), split("b", "a"));
        assert!(go(("", Side::Left), ("", Side::Right), &all[1..]).is_err()); // no silent speaker
        assert!(go(("gone", Side::Both), ("", Side::Both), &all).is_err());
        assert!(go(("v", Side::Both), ("", Side::Both), &all).is_err());
        // The same speaker for both, but not at the same volume.
        let both = [s("", "", Side::Both), s("", "", Side::Both)];
        assert_eq!(plan(&both, true, "a", &all), split("a", "a"));
        assert!(plan(&both, true, "a", &all[1..]).is_err());
        assert!(plan(&both, false, "v", &all).is_ok_and(|p| p.default == Some("a".into()))); // restore file lost
    }
    #[test]
    fn remembers_the_users_default() {
        let a = |x: [&str; 3]| x.map(String::from);
        let one = Saved::default().switch(&a(["a", "a", "c"]), "v");
        assert_eq!(one, Saved { ours: "v".into(), before: a(["a", "a", "c"]) });
        assert_eq!(Saved::parse(&one.text()), one);
        assert_eq!(one.switch(&a(["v", "b", "v"]), "v").before, a(["a", "b", "c"])); // the user picked b meanwhile
        assert_eq!(Saved::parse(""), Saved::default());
        assert!(one.applies(&a(["b", "v", "b"])) && !one.applies(&a(["b", "b", "b"])) && !Saved::default().applies(&a(["", "", ""])));
        let mine = Saved::file().file_name().unwrap().to_string_lossy().into_owned();
        assert!(mine.contains("-S-1-5-") && is_restore(&mine) && is_restore("audio-restore.txt") && !is_restore("config.txt"));
    }
    #[test]
    fn test_sound() {
        let peak = |v: &[f32], ch: usize| v.iter().skip(ch).step_by(2).fold(0f32, |a, x| a.max(x.abs()));
        let (l, r, b) = (beeps(0, Side::Left), beeps(1, Side::Right), beeps(0, Side::Both));
        assert_eq!((l.len() * 2, l.len()), (r.len(), b.len()));
        assert!(peak(&l, 0) > 0.2 && peak(&l, 1) == 0.0 && peak(&r, 0) == 0.0 && peak(&r, 1) > 0.2 && peak(&b, 0) == peak(&b, 1) && l[0] == 0.0);
    }
    #[test]
    fn mixing() {
        let x = [0.4, 0.0, 0.0, 0.2];
        assert_eq!(mix(&x, Side::Both, 1.0, FILL), x);
        assert_eq!(mix(&x, Side::Left, 1.0, FILL), [0.2, 0.0, 0.1, 0.0]);
        assert_eq!(mix(&x, Side::Right, 0.5, FILL), [0.0, 0.1, 0.0, 0.05]);
        assert_eq!(mix(&x, Side::Both, 1.0, FILL * 2).len(), 2); // speaker slower: one frame less
        assert_eq!(mix(&x, Side::Both, 1.0, FILL / 4).len(), 6); // faster: one more
        assert_eq!(mix(&x, Side::Both, 1.0, 0).len(), FILL * 2 + 4); // ran dry: refill
        assert!(mix(&x, Side::Both, 1.0, FILL * 5).is_empty());
        assert_eq!([loud(100), loud(50), loud(0), loud(255)], [1.0, 0.25, 0.0, 1.0]);
        let fine = [0.1f32, -0.333_333_34, 1.0, f32::MIN_POSITIVE];
        assert_eq!(mix(&fine, Side::Both, loud(100), FILL).iter().map(|v| v.to_bits()).collect::<Vec<_>>(), fine.map(f32::to_bits)); // bit for bit
        assert!(mix(&fine, Side::Left, loud(0), FILL).iter().all(|v| *v == 0.0));
    }

    fn sleep(ms: u64) { std::thread::sleep(Duration::from_millis(ms)) }
    fn child(role: &str, args: &[String]) -> Child {
        Command::new(std::env::current_exe().unwrap()).args(["--exact", "audio::tests::stand_in", "--ignored", "--nocapture"]).env("MS_ROLE", role).env("MS_ARGS", args.join(" ")).stdout(Stdio::null()).spawn().unwrap()
    }
    fn tone(sink: &str, hz: u32, begin: u128, parts: &str, ch: usize) -> Child { child("tone", &[sink.into(), hz.to_string(), begin.to_string(), parts.into(), ch.to_string()]) }
    fn clock() -> u128 { std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() }

    /// Child processes of `sides`, does nothing when run by hand. "tone" = a program playing on one channel only; "seat" = the real copying code.
    /// It records just the two stand-ins, so nobody's real sound is read; "everybody but me" (PC 1 in real use) is therefore not covered.
    #[test] #[ignore]
    fn stand_in() {
        let (Ok(role), args) = (std::env::var("MS_ROLE"), std::env::var("MS_ARGS").unwrap_or_default()) else { return };
        let a: Vec<&str> = args.split(' ').collect();
        init_com();
        if role == "tone" {
            let c = activate(&device(a[0]).unwrap(), &IID_CLIENT).unwrap();
            let r = start(&c, false).unwrap();
            let (hz, begin): (f64, u128) = (a[1].parse().unwrap(), a[2].parse().unwrap());
            let parts: Vec<(f64, f64)> = a[3].split(',').map(|p| { let (s, e) = p.split_once('-').unwrap(); (s.parse().unwrap(), e.parse().unwrap()) }).collect();
            // -24 dBFS on one channel becomes -30 dBFS after the mono mix; 100 ms fades.
            let at = |ms: f64| parts.iter().map(|(s, e)| ((ms - s).min(e - ms) / 100.0).clamp(0.0, 1.0)).fold(0.0, f64::max) * 0.0632 * (ms / 1000.0 * hz * std::f64::consts::TAU).sin();
            let mut t = clock() as f64 - begin as f64;
            while t < parts.last().unwrap().1 + 500.0 {
                let n = 4800 - padding(&c).unwrap().min(4800);
                let v: Vec<f32> = (0..n).flat_map(|i| { let s = at(t + i as f64 / 48.0) as f32; if a[4] == "0" { [s, 0.0] } else { [0.0, s] } }).collect();
                write(&r, &v).unwrap();
                t += n as f64 / 48.0;
                sleep(20);
            }
        } else {
            let lane = |pid: &str, side, knob: &str| Lane::start(Route { person: 0, src: Source { pid: pid.parse().unwrap(), others: false }, out: a[0].into(), side, knob: knob.into() }).unwrap();
            let mut l = [lane(a[3], Side::Left, a[1]), lane(a[4], Side::Right, "")];
            sleep((a[2].parse::<u128>().unwrap() + 8300).saturating_sub(clock()) as u64);
            for l in &mut l { if l.dead() { panic!("{:?}", l.failure()) } }
        }
    }

    fn loudness(x: &[f32], ch: usize, hz: f64) -> f64 {
        let (s, c) = x.iter().skip(ch).step_by(2).enumerate().fold((0.0, 0.0), |(s, c), (i, &y)| { let a = i as f64 / RATE as f64 * std::f64::consts::TAU * hz; (s + y as f64 * a.sin(), c + y as f64 * a.cos()) });
        20.0 * (4.0 * (s * s + c * c).sqrt() / x.len() as f64).max(1e-9).log10()
    }
    /// 500 ms = whole periods of both tones.
    fn grab(c: &Com) -> Vec<f32> {
        let (mut v, t) = (vec![], Instant::now());
        read(c, |_| Ok(())).unwrap();
        while v.len() < 48000 { assert!(t.elapsed().as_secs() < 3, "no samples"); read(c, |x| { v.extend_from_slice(x); Ok(()) }).unwrap(); sleep(5) }
        v.truncate(48000);
        v
    }
    /// PC 1 (440 Hz) alone, PC 2 (1000 Hz) alone, both. `real` = output on that speaker; otherwise all on the silent one.
    fn sides(real: Option<&str>) {
        init_com();
        assert!(on_console(), "this desktop is switched away: Windows mutes it, nothing can be measured");
        let sink = endpoints().unwrap().into_iter().find(|s| s.name.contains(SINK)).expect("no silent speaker").id;
        let out = real.unwrap_or(&sink);
        let speaker = activate(&device(out).unwrap(), &IID_CLIENT).unwrap();
        if real.is_some() {
            assert!(level(&activate(&device(out).unwrap(), &IID_VOLUME).unwrap()).unwrap() > 0.0, "speaker is muted; left as it is");
            let c = start(&speaker, true).unwrap();
            // An idle speaker delivers no packets at all.
            for _ in 0..20 { sleep(50); read(&c, |x| { assert!(x.iter().all(|s| s.abs() < 1e-4), "somebody is playing sound on this speaker; not disturbing"); Ok(()) }).unwrap() }
        }
        let begin = clock() + 1500;
        // Each original is on the channel its owner must not end up on.
        let (mut pc1, mut host) = (tone(&sink, 440, begin, "1000-3000,6000-8000", 1), tone(&sink, 1000, begin, "3500-5500,6000-8000", 0));
        let mut seat = child("seat", &[out.into(), sink.clone(), begin.to_string(), pc1.id().to_string(), host.id().to_string()]);
        // Real speaker: everything it plays. Silent one: only the copies, because the originals are there too.
        let client = if real.is_some() { activate(&device(out).unwrap(), &IID_CLIENT).unwrap() } else { recorder(Source { pid: seat.id(), others: false }).unwrap() };
        if real.is_none() {
            // Original right, copy left on the same endpoint: the distance between the two onsets is the delay.
            let all = activate(&device(out).unwrap(), &IID_CLIENT).unwrap();
            let c = start(&all, true).unwrap();
            sleep((begin + 850).saturating_sub(clock()) as u64);
            let v = grab(&c);
            let onset = |ch: usize, min: f32| v.iter().skip(ch).step_by(2).position(|s| s.abs() > min).expect("no onset") as f64 / 48.0;
            let ms = onset(0, 0.005) - onset(1, 0.01);
            println!("delay {ms:.1} ms");
            assert!((0.0..120.0).contains(&ms));
        }
        let c = start(&client, true).unwrap();
        let mut bad = vec![];
        for (what, at, one, two) in [("PC 1", 1700, true, false), ("PC 2", 4200, false, true), ("both", 6700, true, true)] {
            sleep((begin + at).saturating_sub(clock()) as u64);
            let v = grab(&c);
            let [l1, l2, r1, r2] = [(0, 440.0), (0, 1000.0), (1, 440.0), (1, 1000.0)].map(|(ch, hz)| loudness(&v, ch, hz));
            println!("{what}: left 440 Hz {l1:.1} dB, 1000 Hz {l2:.1} dB | right 440 Hz {r1:.1} dB, 1000 Hz {r2:.1} dB");
            let near = |x: f64, on: bool| if on { x > -33.0 } else { x < -80.0 };
            if !(near(l1, one) && l2 < -80.0 && r1 < -80.0 && near(r2, two)) { bad.push(what) }
        }
        let ok = seat.wait().unwrap().success() & pc1.wait().unwrap().success() & host.wait().unwrap().success();
        assert!(ok && bad.is_empty(), "wrong: {bad:?}, children ok: {ok}");
    }
    /// Silent: cargo test --release sides_silent -- --ignored --nocapture
    #[test] #[ignore]
    fn sides_silent() { sides(None) }
    /// Quiet but audible, 8 s: cargo test --release sides_audible -- --ignored --nocapture
    #[test] #[ignore]
    fn sides_audible() { sides(Some(&default_speaker(0).unwrap())) }
    /// Changes nothing: the undocumented interface exists and its first slots answer.
    #[test] #[ignore]
    fn policy_interface() {
        init_com();
        let (p, mut f) = (create(&POLICY, &IID_POLICY).unwrap(), null_mut::<WAVEFORMATEX>());
        com!(p, 3, "GetMixFormat", wide(&default_speaker(1).unwrap()).as_ptr() => *const u16, &mut f => *mut *mut WAVEFORMATEX).unwrap();
        unsafe { println!("mix format: {} channels", { (*f).nChannels }); CoTaskMemFree(f.cast()) }
    }
}
