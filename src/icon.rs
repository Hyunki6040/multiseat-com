//! The logo as a window and tray icon, from the resources that `build.rs` puts into the exe.
use std::{ptr::{null, null_mut}, sync::Mutex};
use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::{HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW, LoadImageW}};

/// On = in use, Off = grey, Problem = with a warning dot.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look { On, Off, Problem }
/// Valid for the life of the process; the caller does not destroy it. On is drawn for sizes up to 256, the others up to 48.
pub fn load(look: Look, px: i32) -> HICON {
    static LOADED: Mutex<Vec<(Look, i32, usize)>> = Mutex::new(vec![]);
    let mut l = LOADED.lock().unwrap();
    if let Some(i) = l.iter().find(|i| (i.0, i.1) == (look, px)) { return i.2 as HICON }
    let h = unsafe { LoadImageW(GetModuleHandleW(null()), (look as usize + 1) as *const u16, IMAGE_ICON, px, px, LR_DEFAULTCOLOR) };
    if h.is_null() { return unsafe { LoadIconW(null_mut(), IDI_APPLICATION) } }
    l.push((look, px, h as usize));
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::{GetIconInfo, ICONINFO}};
    /// Its colours, by size.
    fn pixels(h: HICON, px: i32) -> Vec<u32> {
        unsafe {
            let (mut i, mut b): (ICONINFO, BITMAP) = (std::mem::zeroed(), std::mem::zeroed());
            assert!(GetIconInfo(h, &mut i) != 0);
            GetObjectW(i.hbmColor, size_of::<BITMAP>() as i32, (&raw mut b).cast());
            assert_eq!((b.bmWidth, b.bmHeight), (px, px));
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: px, biHeight: px, biPlanes: 1, biBitCount: 32, ..bi.bmiHeader };
            let (dc, mut v) = (CreateCompatibleDC(null_mut()), vec![0u32; (px * px) as usize]);
            assert_eq!(GetDIBits(dc, i.hbmColor, 0, px as u32, v.as_mut_ptr().cast(), &mut bi, DIB_RGB_COLORS), px);
            DeleteDC(dc);
            DeleteObject(i.hbmColor);
            DeleteObject(i.hbmMask);
            v
        }
    }
    #[test]
    fn every_look_and_size() {
        for px in [16, 20, 32] {
            let v = [Look::On, Look::Off, Look::Problem].map(|l| {
                assert!(load(l, px) == load(l, px) && load(l, px) != unsafe { LoadIconW(null_mut(), IDI_APPLICATION) });
                pixels(load(l, px), px)
            });
            assert!(v[0] != v[1] && v[1] != v[2] && v[0] != v[2]);
        }
    }
}
