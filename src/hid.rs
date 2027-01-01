//! USB HID report descriptor + reports -> `Ev`. Pure code, no device access.
use std::collections::HashMap;
use super::input::Ev;

/// One input or output item: `n` fields of `bits` each. Array fields carry usage codes, variable fields one value per usage.
struct Field { id: u8, at: usize, bits: usize, n: usize, page: u16, usages: Vec<u16>, first: u16, array: bool, signed: bool, min: i32 }
/// `outs` = output items, `sizes` = bits per (report id, is output). Keys are usage page << 16 | usage. `brk` = Pause went down as Ctrl+Pause.
pub struct Parser { fields: Vec<Field>, outs: Vec<Field>, sizes: HashMap<(u8, bool), usize>, ids: bool, keys: Vec<(u8, Vec<u32>)>, brk: bool, buttons: Vec<(u8, u8)>, part: Vec<u8> }

/// Set 1 scan codes for HID keyboard usages 0x04..=0x65; bit 8 = E0 prefix, 0 = none.
const SCAN: [u16; 98] = [
    0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C, // a-z
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x1C, 0x01, 0x0E, 0x0F, 0x39, 0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x2B, 0x27, 0x28, 0x29, 0x33, 0x34, 0x35, 0x3A, // 1-0 Enter Esc Bksp Tab Space - = [ ] \ # ; ' ` , . / Caps
    0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58, 0x137, 0x46, 0, 0x152, 0x147, 0x149, 0x153, 0x14F, 0x151, 0x14D, 0x14B, 0x150, 0x148, // F1-F12 PrtSc ScrLk Pause Ins Home PgUp Del End PgDn arrows
    0x45, 0x135, 0x37, 0x4A, 0x4E, 0x11C, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x52, 0x53, 0x56, 0x15D, // keypad, ISO \, menu
];
/// (usage on the consumer page, E0 scan code): next, previous, stop, play/pause, mute, volume, media player, mail, calculator, my computer, browser keys.
const MEDIA: [(u16, u8); 18] = [(0xB5, 0x19), (0xB6, 0x10), (0xB7, 0x24), (0xCD, 0x22), (0xE2, 0x20), (0xE9, 0x30), (0xEA, 0x2E), (0x183, 0x6D), (0x18A, 0x6C), (0x192, 0x21), (0x194, 0x6B),
    (0x221, 0x65), (0x223, 0x32), (0x224, 0x6A), (0x225, 0x69), (0x226, 0x68), (0x227, 0x67), (0x22A, 0x66)];
const PAUSE: u32 = 7 << 16 | 0x48;
fn scan(key: u32) -> u16 {
    let usage = key as u16;
    if key >> 16 == 0xC { return MEDIA.iter().find(|m| m.0 == usage).map_or(0, |m| 0x100 | m.1 as u16) }
    match usage {
        0x48 => 0x145, // Pause, see `Ev`
        0x04..=0x65 => SCAN[usage as usize - 4],
        0x87 => 0x73, 0x88 => 0x70, 0x89 => 0x7D, 0x8A => 0x79, 0x8B => 0x7B,
        0x90 => 0x72, 0x91 => 0x71, // Hangul, Hanja
        0xE0..=0xE7 => [0x1D, 0x2A, 0x38, 0x15B, 0x11D, 0x36, 0x138, 0x15C][usage as usize - 0xE0],
        _ => 0,
    }
}
fn bits(b: &[u8], at: usize, n: usize) -> Option<u32> {
    if n == 0 || n > 32 || at + n > b.len() * 8 { return None }
    Some((0..n).fold(0, |v, i| v | (b[(at + i) / 8] as u32 >> ((at + i) % 8) & 1) << i))
}

impl Parser {
    pub fn new(d: &[u8]) -> Self {
        let mut p = Self { fields: vec![], outs: vec![], sizes: HashMap::new(), ids: false, keys: vec![], brk: false, buttons: vec![], part: vec![] };
        let (mut page, mut min, mut size, mut count, mut id) = (0u16, 0i32, 0usize, 0usize, 0u8);
        let (mut usages, mut lo, mut hi): (Vec<u16>, u16, u16) = (vec![], 0, 0);
        let mut stack = vec![];
        let mut i = 0;
        while i < d.len() {
            if d[i] == 0xFE { i += 3 + *d.get(i + 1).unwrap_or(&0) as usize; continue } // long item
            let n = [0, 1, 2, 4][(d[i] & 3) as usize];
            let Some(raw) = d.get(i + 1..i + 1 + n) else { break };
            let u = raw.iter().rev().fold(0u32, |v, &b| v << 8 | b as u32);
            let s = match n { 1 => u as u8 as i8 as i32, 2 => u as u16 as i16 as i32, _ => u as i32 };
            match d[i] & 0xFC {
                0x04 => page = u as u16,
                0x14 => min = s,
                0x74 => size = (u as usize).min(4096),
                0x94 => count = (u as usize).min(4096),
                0x84 => { id = u as u8; p.ids = true }
                0xA4 => stack.push((page, min, size, count, id)),
                0xB4 => if let Some(v) = stack.pop() { (page, min, size, count, id) = v },
                0x08 => usages.push(u as u16),
                0x18 => lo = u as u16,
                0x28 => hi = u as u16,
                tag @ (0x80 | 0x90) => {
                    let out = tag == 0x90;
                    let start = p.sizes.entry((id, out)).or_insert(0);
                    if u & 1 == 0 && size > 0 && size <= 32 {
                        if usages.is_empty() && hi >= lo && hi > 0 && u & 2 != 0 { usages = (lo..=hi).take(count).collect() }
                        if out { &mut p.outs } else { &mut p.fields }.push(Field { id, at: *start, bits: size, n: count, page, usages: std::mem::take(&mut usages), first: lo, array: u & 2 == 0, signed: min < 0, min });
                    }
                    *start += size * count;
                }
                _ => {}
            }
            if d[i] & 0x0C == 0 { usages.clear(); lo = 0; hi = 0 } // every main item ends the local ones
            i += 1 + n;
        }
        p
    }
    /// One packet of an interrupt pipe with packets of `max` bytes. A report ends with a shorter packet or when it has its full length.
    pub fn packet(&mut self, data: &[u8], max: usize) -> Vec<Ev> {
        self.part.extend(data);
        let id = if self.ids { self.part.first().copied().unwrap_or(0) } else { 0 };
        let full = self.sizes.get(&(id, false)).map_or(0, |b| b.div_ceil(8)) + self.ids as usize;
        if data.len() == max && self.part.len() < full { return vec![] }
        let report = std::mem::take(&mut self.part);
        self.feed(&report)
    }
    pub fn feed(&mut self, report: &[u8]) -> Vec<Ev> {
        let (id, b) = if self.ids { match report.split_first() { Some((&i, r)) => (i, r), None => return vec![] } } else { (0, report) };
        let (mut keys, mut has_keys, mut btn, mut has_btn, mut dx, mut dy, mut wheel): (Vec<u32>, bool, u8, bool, i32, i32, i32) = (vec![], false, 0, false, 0, 0, 0);
        for f in self.fields.iter().filter(|f| f.id == id) {
            for i in 0..f.n {
                let Some(raw) = bits(b, f.at + i * f.bits, f.bits) else { break };
                let v = if f.signed && f.bits < 32 && raw >> (f.bits - 1) & 1 != 0 { raw as i32 - (1i32 << f.bits.min(31)) } else { raw as i32 };
                // The last usage repeats when there are more fields than usages.
                let nth = (raw as i32).wrapping_sub(f.min);
                let usage = if f.array && !f.usages.is_empty() { usize::try_from(nth).ok().and_then(|i| f.usages.get(i)).copied().unwrap_or(0) }
                    else if f.array { nth.wrapping_add(f.first as i32) as u16 } else { f.usages.get(i).or(f.usages.last()).copied().unwrap_or(0) };
                match (f.page, usage) {
                    (7, 1..=3) if f.array => return vec![], // rollover: too many keys, keep the last state
                    (7, _) => { has_keys = true; if usage > 3 && (f.array || v != 0) { keys.push(7 << 16 | usage as u32) } }
                    (0xC, _) => { has_keys = true; if usage != 0 && (f.array || v != 0) { keys.push(0xC << 16 | usage as u32) } }
                    (9, 1..=5) if !f.array => { has_btn = true; if v != 0 { btn |= 1 << (usage - 1) } }
                    (1, 0x30) => { has_btn = true; dx += v }
                    (1, 0x31) => { has_btn = true; dy += v }
                    (1, 0x38) => { has_btn = true; wheel += v }
                    _ => {}
                }
            }
        }
        let mut out = vec![];
        if has_keys { out.extend(self.set_keys(id, keys)) }
        if has_btn {
            let known = self.buttons.iter_mut().find(|x| x.0 == id);
            match known { Some(x) => x.1 = btn, None => self.buttons.push((id, btn)) }
            let c = |v: i32| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            out.push(Ev::Mouse { dx: c(dx), dy: c(dy), wheel: wheel.clamp(-127, 127) as i8, buttons: self.buttons.iter().fold(0, |a, x| a | x.1) });
        }
        out
    }
    fn set_keys(&mut self, id: u8, now: Vec<u32>) -> Vec<Ev> {
        let i = self.keys.iter().position(|k| k.0 == id).unwrap_or_else(|| { self.keys.push((id, vec![])); self.keys.len() - 1 });
        let was = std::mem::replace(&mut self.keys[i].1, now.clone());
        // With Ctrl the key is Break, another scan code. It has to go up as what it went down as.
        if now.contains(&PAUSE) && !was.contains(&PAUSE) { self.brk = self.keys.iter().any(|k| k.1.iter().any(|&u| u == 7 << 16 | 0xE0 || u == 7 << 16 | 0xE4)) }
        let brk = self.brk;
        let ev = |u: &u32, down| { let s = if *u == PAUSE && brk { 0x146 } else { scan(*u) }; (s != 0).then_some(Ev::Key { scan: s as u8, e0: s & 0x100 != 0, down }) };
        // Modifiers go down first, so a chord arriving in one report still works.
        let mut new: Vec<u32> = now.iter().filter(|u| !was.contains(u)).copied().collect();
        new.sort_by_key(|u| !(7 << 16 | 0xE0..=7 << 16 | 0xE7).contains(u));
        was.iter().filter(|u| !now.contains(u)).filter_map(|u| ev(u, false)).chain(new.iter().filter_map(|u| ev(u, true))).collect()
    }
    /// (report id, output report) for every report with lock lights, showing `on`: bit 0 Num, 1 Caps, 2 Scroll.
    pub fn leds(&self, on: u8) -> Vec<(u8, Vec<u8>)> {
        let mut v: Vec<(u8, Vec<u8>)> = vec![];
        for f in self.outs.iter().filter(|f| f.page == 8 && !f.array) {
            for (i, &u) in f.usages.iter().enumerate().take(f.n).filter(|x| (1..=3).contains(x.1)) {
                let k = v.iter().position(|r| r.0 == f.id).unwrap_or_else(|| {
                    let mut r = if self.ids { vec![f.id] } else { vec![] };
                    r.resize(r.len() + self.sizes[&(f.id, true)].div_ceil(8), 0);
                    v.push((f.id, r));
                    v.len() - 1
                });
                let bit = f.at + i * f.bits + self.ids as usize * 8;
                v[k].1[bit / 8] |= (on >> (u - 1) & 1) << (bit % 8);
            }
        }
        v
    }
    /// For unplug: everything still held goes up.
    pub fn release(&mut self) -> Vec<Ev> {
        let ids: Vec<u8> = self.keys.iter().map(|k| k.0).collect();
        let mut v: Vec<Ev> = ids.into_iter().flat_map(|i| self.set_keys(i, vec![])).collect();
        if self.buttons.iter().any(|b| b.1 != 0) { v.push(Ev::Mouse { dx: 0, dy: 0, wheel: 0, buttons: 0 }) }
        self.buttons.clear();
        self.part.clear();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn k(scan: u8, e0: bool, down: bool) -> Ev { Ev::Key { scan, e0, down } }
    /// Standard boot keyboard descriptor (HID 1.11, appendix B.1).
    const KB: &[u8] = &[5, 1, 9, 6, 0xA1, 1, 5, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0x95, 1, 0x75, 8, 0x81, 1, 0x95, 5, 0x75, 1, 5, 8, 0x19, 1, 0x29, 5, 0x91, 2, 0x95, 1, 0x75, 3, 0x91, 1, 0x95, 6, 0x75, 8, 0x15, 0, 0x25, 0x65, 5, 7, 0x19, 0, 0x29, 0x65, 0x81, 0, 0xC0];
    #[test]
    fn keyboard() {
        let scan = |u: u32| scan(7 << 16 | u);
        assert_eq!((scan(0x65), scan(0x4F), scan(0x52), scan(0x53), scan(0x39), scan(0x3A)), (0x15D, 0x14D, 0x148, 0x45, 0x3A, 0x3B));
        let mut p = Parser::new(KB);
        assert_eq!(p.feed(&[2, 0, 4, 0, 0, 0, 0, 0]), [k(0x2A, false, true), k(0x1E, false, true)]); // Shift+A in one report
        assert_eq!(p.feed(&[2, 0, 1, 1, 1, 1, 1, 1]), []); // rollover keeps state
        assert_eq!(p.feed(&[2, 0, 0x50, 0, 0, 0, 0, 0]), [k(0x1E, false, false), k(0x4B, true, true)]);
        assert_eq!(p.release().len(), 2);
        assert_eq!(p.feed(&[]), []);
    }
    /// Mouse with report id 2, 5 buttons, 12-bit X/Y, 8-bit wheel.
    const MOUSE: &[u8] = &[5, 1, 9, 2, 0xA1, 1, 0x85, 2, 9, 1, 0xA1, 0, 5, 9, 0x19, 1, 0x29, 5, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 5, 0x81, 2, 0x75, 3, 0x95, 1, 0x81, 1, 5, 1, 9, 0x30, 9, 0x31, 0x16, 1, 0xF8, 0x26, 0xFF, 7, 0x75, 12, 0x95, 2, 0x81, 6, 9, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 1, 0x81, 6, 0xC0, 0xC0];
    #[test]
    fn mouse_with_id() {
        let mut p = Parser::new(MOUSE);
        // X = -2 (0xFFE), Y = 5
        assert_eq!(p.feed(&[2, 0b10001, 0xFE, 0x5F, 0x00, 0xFF]), [Ev::Mouse { dx: -2, dy: 5, wheel: -1, buttons: 0b10001 }]);
        assert_eq!(p.feed(&[9, 1, 2, 3]), []); // another report id
        assert_eq!(p.release(), [Ev::Mouse { dx: 0, dy: 0, wheel: 0, buttons: 0 }]);
    }
    /// The mouse this went wrong with: no report id, 8 button bits, 12-bit X/Y, wheel; reports of 5 bytes in packets of 5.
    #[test]
    fn packets() {
        let d = [5, 1, 9, 2, 0xA1, 1, 5, 9, 0x19, 1, 0x29, 8, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 5, 1, 9, 0x30, 9, 0x31, 0x16, 0, 0xF8, 0x26, 0xFF, 7, 0x75, 12, 0x95, 2, 0x81, 6, 9, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 1, 0x81, 6, 0xC0];
        let mut p = Parser::new(&d);
        let m = |dx, dy, buttons| Ev::Mouse { dx, dy, wheel: 0, buttons };
        for (b, e) in [([0, 3, 0x10, 0, 0], m(3, 1, 0)), ([0, 0xFF, 0xEF, 0xFF, 0], m(-1, -2, 0)), ([2, 0, 0, 0, 0], m(0, 0, 2)), ([0; 5], m(0, 0, 0))] { assert_eq!(p.packet(&b, 5), [e]) }
        // Longer than a packet, with a report id (6 bytes), then one that a short packet ends early.
        let mut p = Parser::new(MOUSE);
        assert_eq!((p.packet(&[2, 1, 0xFE, 0x5F], 4), p.packet(&[0, 0], 4)), (vec![], vec![m(-2, 5, 1)]));
        assert_eq!((p.packet(&[2, 0, 1], 3), p.packet(&[0, 0, 0], 3)), (vec![], vec![m(1, 0, 0)]));
        assert_eq!(p.packet(&[2, 1], 8), [m(0, 0, 1)]);
    }
    /// N-key rollover: one bit per key.
    #[test]
    fn nkro() {
        let mut p = Parser::new(&[5, 1, 9, 6, 0xA1, 1, 0x85, 1, 5, 7, 0x19, 4, 0x29, 0x1D, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 26, 0x81, 2, 0x95, 6, 0x81, 1, 0xC0]);
        assert_eq!(p.feed(&[1, 0b101, 0, 0, 0]), [k(0x1E, false, true), k(0x2E, false, true)]);
    }
    #[test]
    fn pause_and_break() {
        let mut p = Parser::new(KB);
        assert_eq!(p.feed(&[0, 0, 0x48, 0, 0, 0, 0, 0]), [k(0x45, true, true)]);
        assert_eq!(p.feed(&[1, 0, 0x48, 0, 0, 0, 0, 0]), [k(0x1D, false, true)]);
        assert_eq!(p.feed(&[1, 0, 0, 0, 0, 0, 0, 0]), [k(0x45, true, false)]);
        assert_eq!(p.feed(&[1, 0, 0x48, 0, 0, 0, 0, 0]), [k(0x46, true, true)]);
        assert_eq!(p.feed(&[0; 8]), [k(0x1D, false, false), k(0x46, true, false)]); // Ctrl goes up in the same report
    }
    /// Report 3: one 16-bit consumer usage. Report 4: three listed usages, one bit each. Report 5: the same as an array.
    const MEDIA_KEYS: &[u8] = &[5, 0xC, 9, 1, 0xA1, 1, 0x85, 3, 0x19, 0, 0x2A, 0x3C, 2, 0x15, 0, 0x26, 0x3C, 2, 0x75, 16, 0x95, 1, 0x81, 0, 0x85, 4, 9, 0xCD, 9, 0xE9, 9, 0xEA, 0x25, 1, 0x75, 1, 0x95, 3, 0x81, 2, 0x95, 5, 0x81, 1,
        0x85, 5, 9, 0xB5, 9, 0xE2, 0x15, 1, 0x25, 2, 0x75, 8, 0x95, 1, 0x81, 0, 0xC0];
    #[test]
    fn media_keys() {
        let mut p = Parser::new(MEDIA_KEYS);
        assert_eq!(p.feed(&[3, 0x23, 2]), [k(0x32, true, true)]);
        assert_eq!(p.feed(&[4, 0b101]), [k(0x22, true, true), k(0x2E, true, true)]); // another report leaves the first alone
        assert_eq!(p.feed(&[3, 0, 0]), [k(0x32, true, false)]);
        assert_eq!(p.feed(&[4, 0b100]), [k(0x22, true, false)]);
        assert_eq!((p.feed(&[5, 2]), p.feed(&[5, 0])), (vec![k(0x20, true, true)], vec![k(0x20, true, false)]));
        assert_eq!(p.release(), [k(0x2E, true, false)]);
    }
    /// Windows itself must take these codes for the keys they are meant to be.
    #[test]
    fn media_codes_in_windows() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        let vk = |s: u16| unsafe { MapVirtualKeyW(0xE000 | s as u32 & 0xFF, MAPVK_VSC_TO_VK_EX) } as u16;
        let want = [VK_MEDIA_NEXT_TRACK, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP, VK_MEDIA_PLAY_PAUSE, VK_VOLUME_MUTE, VK_VOLUME_UP, VK_VOLUME_DOWN, VK_LAUNCH_MEDIA_SELECT, VK_LAUNCH_MAIL, VK_LAUNCH_APP2, VK_LAUNCH_APP1,
            VK_BROWSER_SEARCH, VK_BROWSER_HOME, VK_BROWSER_BACK, VK_BROWSER_FORWARD, VK_BROWSER_STOP, VK_BROWSER_REFRESH, VK_BROWSER_FAVORITES];
        assert_eq!(MEDIA.map(|m| vk(scan(0xC << 16 | m.0 as u32))), want);
        assert_eq!(vk(0x46), VK_CANCEL);
    }
    #[test]
    fn lock_lights() {
        assert_eq!(Parser::new(KB).leds(0b010), [(0, vec![0b010])]);
        // Report 6: a byte for something else, then Scroll, Num, Caps.
        let p = Parser::new(&[5, 1, 9, 6, 0xA1, 1, 0x85, 6, 6, 0, 0xFF, 9, 1, 0x75, 8, 0x95, 1, 0x91, 2, 5, 8, 9, 3, 9, 1, 9, 2, 0x75, 1, 0x95, 3, 0x91, 2, 0x95, 5, 0x91, 1, 0xC0]);
        assert_eq!((p.leds(0b001), p.leds(0b111)), (vec![(6, vec![6, 0, 0b010])], vec![(6, vec![6, 0, 0b111])]));
        assert!(Parser::new(MOUSE).leds(7).is_empty());
    }
}
