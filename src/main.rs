//! Two people, one PC: PC 1 is the normal desktop, PC 2 a Windows child session on the second monitor.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod agent;
mod audio;
mod config;
mod devices;
mod extras;
mod fence;
mod gui;
mod hid;
mod icon;
mod input;
mod lang;
mod seat;
mod seat2;
mod service;
mod setup;
mod update;
mod usb;

use std::{io::Read, os::windows::io::AsRawHandle, ptr::null_mut, time::Duration};
use windows_sys::Win32::{Foundation::RECT, Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType}, System::{Console::{ATTACH_PARENT_PROCESS, AttachConsole}, Threading::GetCurrentThreadId}, UI::WindowsAndMessaging::{GetSystemMetrics, PostThreadMessageW, SM_REMOTESESSION, WM_QUIT}};

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
fn move_cursor((x, y): (i32, i32), (dx, dy): (i32, i32), (w, h): (i32, i32)) -> (i32, i32) { ((x + dx).clamp(0, w - 1), (y + dy).clamp(0, h - 1)) }
/// true inside PC 2.
fn in_pc2() -> bool { unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 } }

fn list() {
    for m in devices::monitors() { println!("monitor {m:?}") }
    for d in devices::list() { println!("{}{} {} [{}] {}", if d.keyboard { "K" } else { "-" }, if d.mouse { "M" } else { "-" }, d.name, if d.usb { "USB" } else { "Bluetooth/other" }, d.id) }
}

/// PC 2 full screen on its own monitor, until it disconnects or the seat process closes our input (also by dying).
fn host() -> Result<(), String> {
    let main = unsafe { GetCurrentThreadId() };
    if unsafe { GetFileType(std::io::stdin().as_raw_handle()) } == FILE_TYPE_PIPE {
        std::thread::spawn(move || {
            let _ = std::io::stdin().read_to_end(&mut vec![]);
            // Refused only while the thread has no message queue yet.
            while unsafe { PostThreadMessageW(main, WM_QUIT, 0, 0) } == 0 { std::thread::sleep(Duration::from_millis(50)) }
        });
    }
    let (x, y, w, h) = devices::pc2_monitor(&config::Config::load().monitor).ok_or("The second monitor is not extended")?.rect;
    let rect = RECT { left: x, top: y, right: x + w, bottom: y + h };
    let account = seat2::stored_user().ok_or("No PC 2 account is stored")?;
    seat2::host(rect, |_, win| if let Err(e) = input::start(win, rect, &account) { eprintln!("error: {e}") })
}
/// The input agent in PC 2, until the service lets go of it.
fn agent() -> Result<(), String> {
    let line = service::Line::open()?;
    std::thread::spawn(agent::run);
    while line.alive() { std::thread::sleep(Duration::from_millis(100)) }
    // The service crashed: PC 2's screen closes too, and only then are the keys held through it released.
    std::thread::sleep(Duration::from_secs(5));
    Ok(())
}
/// Two Steams of one person end each other's window process, so in PC 2 every Steam icon has to lead to the same one.
fn steam(normal: &std::path::Path) -> Result<(), String> {
    let copy = std::path::Path::new(r"C:\Steam-PC2\steam.exe");
    let mut c = std::process::Command::new(if in_pc2() && copy.exists() { copy } else { normal });
    if c.get_program() == copy { c.args(["-master_ipc_name_override", "multiseat-com_pc2"]); }
    c.spawn().map(|_| ()).map_err(|e| format!("Steam: {e}"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    let r = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => { gui::run(false); Ok(()) }
        // Machine-wide logon entry: the control window, for every account.
        ["logon"] => { gui::run(true); Ok(()) }
        // After an update: started by the old window that was closed to the tray, or by the service.
        ["tray", ..] => { gui::run_hidden(); Ok(()) }
        ["update"] => update::run(),
        ["version"] => { println!("{}", update::VERSION); Ok(()) }
        // Started by Windows (service), by the service (update above, seat, restore, agent) and by the seat (host).
        ["service", ..] => service::run(),
        ["seat", _] => seat::run(),
        ["restore", _] => seat::restore(),
        ["agent", _] => agent(),
        ["host"] => host(),
        ["start"] => service::control(service::Action::Start),
        ["stop"] => service::control(service::Action::Stop),
        ["restart"] => service::control(service::Action::Restart),
        ["status"] => { println!("{:?}", service::state()); Ok(()) }
        ["plan"] => { let (take, give) = usb::plan(&config::Config::load()); println!("to PC 2: {take:#?}\nback to PC 1: {give:#?}"); Ok(()) }
        ["list"] => { list(); Ok(()) }
        // Behind the shared Steam shortcut. Steam runs once per PC, so PC 2 has its own copy, see tools/steam-pc2.ps1.
        ["steam", normal] => steam(normal.as_ref()),
        ["pc2-user"] => seat2::ask_credentials(null_mut()).map(|_| ()),
        // PC 2 in a small window; sends no input.
        ["pc2-test"] => seat2::host(RECT { left: 100, top: 100, right: 1124, bottom: 868 }, |id, _| println!("child session {id} is up")),
        ["setup", owner, pc2] => setup::install(owner, pc2),
        ["remove"] => setup::remove(),
        _ => Err("usage: multiseat-com [start | stop | restart | status | list | plan | pc2-user | pc2-test | version | setup <updating account> <PC 2 account> | remove]   (no arguments = control window)".into()),
    };
    if let Err(e) = r { eprintln!("error: {e}"); std::process::exit(1) }
}
