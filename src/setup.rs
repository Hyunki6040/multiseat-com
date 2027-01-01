//! One elevated step: install to Program Files, open the shared settings to every user, register the service, control window at logon.
use std::{fs::{self, File, OpenOptions}, io::Write, mem::zeroed, os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle, process::CommandExt}, path::{Path, PathBuf}, process::Command, ptr::{null, null_mut}};
use windows_sys::{w, Win32::{Security::*, Storage::FileSystem::*, System::Registry::*}};
use super::{config, seat, seat2, service, update, usb, wide};

const RUN: &str = r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run";
/// Who may write what. IU = whoever sits at a desktop of this PC. On the folder itself only reading and "add files": with more, somebody
/// could put a link in its place and so choose where another account's program writes. An empty folder could still be made one, hence `PIN`.
const SHARED: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200ab;;;IU)(A;OIIO;0x1301bf;;;IU)";
const SHARED_FILE: &str = "D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x1301bf;;;IU)";
const PIN: (&str, &str) = ("readme.txt", "O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;IU)");
/// Only administrators and the account that publishes updates: whoever can write there decides what runs as SYSTEM.
fn publisher(sid: &str) -> String { format!("O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200ab;;;{sid})(A;OIIO;0x1301bf;;;{sid})") }

pub fn target() -> PathBuf { config::program_dir().join("multiseat-com.exe") }
fn shortcut() -> PathBuf { config::dir().with_file_name(r"Microsoft\Windows\Start Menu\Programs\multiseatcom.lnk") }

pub fn tool(name: &str, args: &[&str]) -> Result<(), String> {
    let o = Command::new(name).args(args).creation_flags(0x0800_0000).output().map_err(|e| format!("{name}: {e}"))?;
    if o.status.success() { Ok(()) } else { Err(format!("{name}: {} {}", o.status, String::from_utf8_lossy(&o.stderr).trim())) }
}
fn quoted(p: &Path) -> String { format!("'{}'", p.display().to_string().replace('\'', "''")) }
fn shell(script: &str) -> Result<(), String> { tool("powershell", &["-NoProfile", "-NonInteractive", "-Command", &format!("$ErrorActionPreference = 'Stop'; {script}; exit 0")]) }
/// PowerShell condition for processes running the installed copy, of any user, except this one.
fn ours() -> String { format!("$_.Id -ne {} -and $_.Path -like {}", std::process::id(), quoted(&config::program_dir().join("multiseat-com.*"))) }
/// Stops the service, which undoes sound and drivers first. `kill` = also what else runs from Program Files (control windows, versions before the service).
fn halt(kill: bool) -> Result<(), String> {
    if service::state() != service::State::Missing { service::control(service::Action::Stop)? }
    // Debug mode: an administrator may otherwise not touch the other user's processes.
    if kill { shell(&format!("[Diagnostics.Process]::EnterDebugMode(); $p = @(Get-Process multiseat-com -ErrorAction SilentlyContinue | Where-Object {{ {} }}); if ($p) {{ $p | Stop-Process -Force; $p | Wait-Process -Timeout 10 }}", ours()))? }
    // Only does something when a crash skipped it.
    seat::restore()
}

/// Gives the open file or folder exactly these rights. By handle, so nobody can put something else in its place meanwhile.
fn protect(f: &File, sddl: &str) -> Result<(), String> {
    let what = DACL_SECURITY_INFORMATION | if sddl.starts_with("O:") { OWNER_SECURITY_INFORMATION } else { 0 };
    if unsafe { SetKernelObjectSecurity(f.as_raw_handle(), what, service::descriptor(sddl)?.0) } == 0 { Err(format!("Setting permissions: {}", std::io::Error::last_os_error())) } else { Ok(()) }
}
/// Every user can write to the shared folder, so elevated code must not follow a link planted there. While the result lives, the folder cannot be swapped.
fn own_folder(dir: &Path) -> Result<File, String> {
    let bad = |e: std::io::Error| format!("{}: {e}", dir.display());
    fs::create_dir_all(dir).map_err(bad)?;
    let f = OpenOptions::new().access_mode(FILE_GENERIC_READ | WRITE_DAC | WRITE_OWNER).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(dir).map_err(bad)?;
    if f.metadata().map_err(bad)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 { return Err(format!("{}: a link, not a folder", dir.display())) }
    Ok(f)
}
/// Files made while other rights applied to the folder: every user may write them now. Links and files that also have a name elsewhere stay as they are.
fn open_to_all(dir: &Path) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(f) = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | READ_CONTROL | WRITE_DAC).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(e.path()) else { continue };
        let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
        if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } != 0 && i.nNumberOfLinks == 1 && i.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == 0 { let _ = protect(&f, SHARED_FILE); }
    }
}
fn share(dir: &Path) -> Result<(), String> {
    let folder = own_folder(dir)?;
    protect(&folder, SHARED)?;
    let pin = dir.join(PIN.0);
    let bad = |e: std::io::Error| format!("{}: {e}", pin.display());
    // Anew: one that was there already may be a link, or somebody still has it open. And closed to others until its rights are set.
    let _ = fs::remove_file(&pin);
    let mut f = OpenOptions::new().access_mode(FILE_GENERIC_WRITE | WRITE_DAC | WRITE_OWNER).share_mode(0).create_new(true).write(true).open(&pin).map_err(bad)?;
    f.write_all("Settings folder of multiseatcom. This file keeps the folder from being redirected, so please do not delete it.\r\n".as_bytes()).map_err(bad)?;
    open_to_all(dir);
    protect(&f, PIN.1)
}

/// Writes all of it to disk, for `swap`.
pub fn write_through(file: &Path, exe: &[u8]) -> Result<(), String> { File::create(file).and_then(|mut f| { f.write_all(exe)?; f.sync_all() }).map_err(|e| format!("{}: {e}", file.display())) }
/// Puts the finished file `new` of the same folder in the installed exe's place, in one step: even after a power cut there is one.
/// A running exe cannot be overwritten, but one of its two names can. Returns the other name of the old one.
pub fn swap(new: &Path, exe: &Path) -> Result<PathBuf, String> {
    let old = (0..).map(|n| exe.with_extension(format!("{n}.old"))).find(|p| !p.exists()).unwrap();
    if exe.exists() { fs::hard_link(exe, &old).map_err(|e| format!("{}: {e}", old.display()))? }
    let (from, to, t) = (wide(&new.display().to_string()), wide(&exe.display().to_string()), std::time::Instant::now());
    while unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } == 0 {
        let e = std::io::Error::last_os_error();
        // A virus scanner opens every new exe for a moment.
        if new.exists() && t.elapsed().as_secs() < 5 { std::thread::sleep(std::time::Duration::from_millis(100)); continue }
        let _ = fs::remove_file(&old);
        return Err(format!("{}: {e}", exe.display()))
    }
    Ok(old)
}

/// The control window started this without a console, so a failure is shown there.
pub fn install(owner: &str, pc2: &str) -> Result<(), String> {
    replace(owner, pc2).inspect_err(|e| {
        // Not as "service": that one writes its own in a moment.
        config::report("update", &format!("Installation failed: {e}"));
        // Better the version that was there than none.
        let _ = service::control(service::Action::Start);
    })
}
/// The exe goes to Program Files because the service and every logon start it: from a folder anyone can write to, any user could swap it.
/// `owner` = the account that may publish updates; anybody may use the PC.
fn replace(owner: &str, pc2: &str) -> Result<(), String> {
    let (exe, new, me) = (target(), update::new_exe(), std::env::current_exe().map_err(|e| e.to_string())?);
    // Wrong names must fail before anything is touched.
    let sid = service::account_sid(owner)?;
    service::account_sid(pc2)?;
    fs::create_dir_all(config::program_dir()).map_err(|e| format!("{}: {e}", exe.display()))?;
    // Version 0.1.0 has no mark, and its control windows do not notice a new exe: end them this once. Later ones restart themselves.
    let blind = me != exe && fs::read(&exe).is_ok_and(|b| update::version_of(&b).is_none());
    halt(blind)?;
    if me != exe {
        write_through(&new, &fs::read(&me).map_err(|e| format!("{}: {e}", me.display()))?)?;
        swap(&new, &exe)?;
    }
    // What an account published that may no longer do so goes too.
    let _ = fs::remove_dir_all(update::folder());
    protect(&own_folder(&update::folder())?, &publisher(&sid))?;
    config::report("update", "");
    share(&config::dir())?;
    seat2::enable_child_sessions(true)?;
    service::install(&exe)?;
    tool("reg", &["add", RUN, "/v", "multiseat-com", "/t", "REG_SZ", "/d", &format!("\"{}\" logon", exe.display()), "/f"])?;
    // Its icon is the exe's.
    shell(&format!("$s = (New-Object -ComObject WScript.Shell).CreateShortcut({}); $s.TargetPath = {}; $s.Save()", quoted(&shortcut()), quoted(&exe)))?;
    if blind { service::start_with_windows() } else { service::control(service::Action::Start) }
}

/// Undoes `install`, and first gives every device back to Windows; the settings and the stored PC 2 account stay.
pub fn remove() -> Result<(), String> {
    halt(true)?;
    usb::sync(&config::Config::default())?;
    service::uninstall()?;
    // Missing already = fine.
    let _ = tool("reg", &["delete", RUN, "/v", "multiseat-com", "/f"]);
    let _ = fs::remove_file(shortcut());
    seat2::enable_child_sessions(false)?;
    let (exe, dir) = (target(), config::program_dir());
    // Under another name, or the next start would delete one that was installed again meanwhile.
    if exe.exists() { fs::rename(&exe, (0..).map(|n| exe.with_extension(format!("{n}.old"))).find(|p| !p.exists()).unwrap()).map_err(|e| format!("{}: {e}", exe.display()))? }
    let _ = fs::remove_dir_all(update::folder());
    // This may be the running copy: Windows deletes it at the next start.
    for f in fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).chain([dir.clone()]) {
        if fs::remove_file(&f).or_else(|_| fs::remove_dir(&f)).is_err() && f.exists() { unsafe { MoveFileExW(wide(&f.display().to_string()).as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT) }; }
    }
    Ok(())
}

// ---- tray ----
/// Whether an entry of Explorer's list is the installed exe. Explorer writes "Program Files" as the id of that folder.
fn is_installed(path: &str, exe: &Path) -> bool {
    let files = exe.parent().and_then(Path::parent).unwrap_or(exe).display().to_string();
    let known = path.get(..38).filter(|id| ["{6D809377-6AF0-444B-8957-A3773F02200E}", "{905E63B6-C1BF-494E-B29C-65B732D3D21A}"].iter().any(|k| k.eq_ignore_ascii_case(id)));
    known.map_or(path.into(), |id| files + &path[id.len()..]).eq_ignore_ascii_case(&exe.display().to_string())
}
/// Takes our icon out of the tray's overflow, once: an entry that already says shown or hidden is the user's choice.
/// Explorer makes the entry a moment after the first NIM_ADD, so call this a few seconds later. Does nothing when there is none yet.
pub fn promote_tray() {
    unsafe {
        let mut list = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Control Panel\NotifyIconSettings"), 0, KEY_READ, &mut list) != 0 { return }
        let (mut i, mut name, on) = (0, [0u16; 256], 1u32);
        while RegEnumKeyExW(list, i, name.as_mut_ptr(), &mut 256, null(), null_mut(), null_mut(), null_mut()) == 0 {
            i += 1;
            let (mut path, mut n) = ([0u16; 1024], 2048);
            if RegGetValueW(list, name.as_ptr(), w!("ExecutablePath"), RRF_RT_REG_SZ, null_mut(), path.as_mut_ptr().cast(), &mut n) != 0 { continue }
            let path = String::from_utf16_lossy(&path[..n as usize / 2]);
            if is_installed(path.trim_end_matches('\0'), &target()) && RegGetValueW(list, name.as_ptr(), w!("IsPromoted"), RRF_RT_ANY, null_mut(), null_mut(), null_mut()) == 2 { // ERROR_FILE_NOT_FOUND
                RegSetKeyValueW(list, name.as_ptr(), w!("IsPromoted"), REG_DWORD, (&raw const on).cast(), 4);
            }
        }
        RegCloseKey(list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn folder(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("ms_{name}_{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); d }
    fn rights(f: &Path) -> String { let o = Command::new("icacls").arg(f).output().unwrap(); String::from_utf8_lossy(&o.stdout).into() }
    #[test]
    fn process_filter() {
        // Really parsed by PowerShell; the running test is not in Program Files.
        let check = |path: &str| shell(&format!("$r = [pscustomobject]@{{ Id = 0; Path = '{path}' }} | Where-Object {{ {} }}; if (-not $r) {{ exit 1 }}", ours())).is_ok();
        assert!(check(&target().display().to_string()) && check(&target().with_extension("0.old").display().to_string()) && !check(r"C:\Develop\x\dist\multiseat-com.exe"));
    }
    #[test]
    fn shared_rights() {
        let d = folder("share");
        // Without the owner part, which needs elevation.
        let rule = |s: &str| s.trim_start_matches("O:BA").to_string();
        fs::write(d.join("old.txt"), "x").unwrap();
        fs::write(d.join("two.txt"), "x").unwrap();
        fs::hard_link(d.join("two.txt"), std::env::temp_dir().join(format!("ms_two_{}", std::process::id()))).unwrap();
        let before = rights(&d.join("two.txt"));
        protect(&own_folder(&d).unwrap(), &rule(SHARED)).unwrap();
        open_to_all(&d);
        fs::write(d.join("new.txt"), "x").unwrap();
        let (dir, old, new) = (rights(&d), rights(&d.join("old.txt")), rights(&d.join("new.txt")));
        // Nothing inherited from above, everybody may change files, but not the folder.
        assert!(!dir.contains("(I)") && dir.contains("(RX,WD)") && dir.contains("(OI)(IO)(M)"), "{dir}");
        assert!(new.contains("(M)") && old.replace("old.txt", "") == new.replace("new.txt", ""), "{old}{new}");
        assert_eq!(rights(&d.join("two.txt")), before); // it has a second name elsewhere
        // What saving does: one file in another's place, and deleting.
        fs::rename(d.join("new.txt"), d.join("old.txt")).unwrap();
        fs::remove_file(d.join("old.txt")).unwrap();
        assert!(service::descriptor(&publisher("S-1-5-21-1-2-3-1006")).is_ok() && service::descriptor(PIN.1).is_ok());
        fs::remove_file(std::env::temp_dir().join(format!("ms_two_{}", std::process::id()))).unwrap();
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn swaps_a_running_exe() {
        let d = folder("swap");
        let (exe, new) = (d.join("m.exe"), d.join("m.new.exe"));
        fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        write_through(&new, b"new").unwrap();
        let mut run = Command::new(&exe).args(["-n", "20", "127.0.0.1"]).creation_flags(0x0800_0000).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert!(fs::write(&exe, "x").is_err());
        let old = swap(&new, &exe).unwrap();
        assert!(fs::read(&exe).unwrap() == b"new" && !new.exists() && run.try_wait().unwrap().is_none());
        // And back, as a failed update does.
        let failed = swap(&old, &exe).unwrap();
        assert!(fs::read(&exe).unwrap().starts_with(b"MZ") && fs::read(&failed).unwrap() == b"new" && failed != old);
        assert!(swap(&new, &exe).is_err() && exe.exists() && !old.exists()); // nothing to put there: nothing changes
        let _ = run.kill();
        let _ = run.wait();
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn whose_tray_icon() {
        let exe = Path::new(r"C:\Program Files\multiseat-com\multiseat-com.exe");
        let is = |p: &str| is_installed(p, exe);
        assert!(is(r"{6D809377-6AF0-444B-8957-A3773F02200E}\multiseat-com\multiseat-com.exe") && is(r"{905e63b6-c1bf-494e-b29c-65b732d3d21a}\multiseat-com\multiseat-com.exe") && is(r"c:\program files\multiseat-com\multiseat-com.exe"));
        assert!(!is(r"C:\Develop\x\dist\multiseat-com.exe") && !is(r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\multiseat-com\multiseat-com.exe") && !is(r"{6D809377-6AF0-444B-8957-A3773F02200E}\multiseat-com\multiseat-com.exe.old") && !is("") && !is("€€€€€€€€€€€€€€€€€€€€€"));
        assert!(shortcut().ends_with(r"ProgramData\Microsoft\Windows\Start Menu\Programs\multiseatcom.lnk"));
    }
}
