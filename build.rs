//! Puts the icons and the version into the exe. The GNU toolchain comes without a resource compiler, so the object file is written here.
use std::{env, fs, path::Path};

/// Resource ids 1 to 3, in the order of `icon::Look`. Windows shows the first one for the exe.
const ICONS: [&str; 3] = ["multiseat-com", "tray-off", "tray-problem"];
const ICON: u32 = 3;
const GROUP_ICON: u32 = 14;
const VERSION: u32 = 16;
const ENGLISH: u32 = 0x409;

fn u16_at(b: &[u8], i: usize) -> usize { u16::from_le_bytes([b[i], b[i + 1]]) as usize }
fn u32_at(b: &[u8], i: usize) -> usize { u16_at(b, i) | u16_at(b, i + 2) << 16 }
fn put(b: &mut Vec<u8>, v: &[u32]) { for n in v { b.extend(n.to_le_bytes()) } }
fn pad(b: &mut Vec<u8>, to: usize) { while b.len() % to != 0 { b.push(0) } }

/// One node of the version resource: its length, the value's length (in characters for text), text or not, key, value, children.
fn node(key: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend((if text { value.len() / 2 } else { value.len() } as u16).to_le_bytes());
    b.extend((text as u16).to_le_bytes());
    b.extend(utf16(key));
    pad(&mut b, 4);
    b.extend(value);
    for c in children { pad(&mut b, 4); b.extend(c) }
    let n = (b.len() as u16).to_le_bytes();
    b[..2].copy_from_slice(&n);
    b
}
fn utf16(s: &str) -> Vec<u8> { s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() }
fn version(v: &str) -> Vec<u8> {
    let p: Vec<u32> = v.split(['.', '-', '+']).map_while(|n| n.parse().ok()).chain([0; 3]).take(3).collect();
    let (high, low) = (p[0] << 16 | p[1], p[2] << 16);
    let mut fixed = vec![];
    // Signature, structure version, file and product version, flags mask and flags, Windows NT, application, no subtype, no date.
    put(&mut fixed, &[0xFEEF_04BD, 0x10000, high, low, high, low, 0x3F, 0, 0x40004, 1, 0, 0, 0]);
    let texts = [("FileDescription", "multiseatcom"), ("FileVersion", v), ("InternalName", "multiseat-com"), ("OriginalFilename", "multiseat-com.exe"), ("ProductName", "multiseatcom"), ("ProductVersion", v)]
        .map(|(k, v)| node(k, true, &utf16(v), &[]));
    let strings = node("StringFileInfo", true, &[], &[node("040904B0", true, &[], &texts)]);
    let mut unicode = vec![];
    put(&mut unicode, &[1200 << 16 | ENGLISH]);
    node("VS_VERSION_INFO", false, &fixed, &[strings, node("VarFileInfo", true, &[], &[node("Translation", false, &unicode, &[])])])
}

/// An object file with one section `.rsrc`: folders by type, id and language, then the entries (address, size), then the data.
/// `items` = (type, id, data), sorted by type and id. The linker fills in the addresses.
fn object(items: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut types: Vec<u32> = items.iter().map(|i| i.0).collect();
    types.dedup();
    let (n, folder) = (items.len(), |b: &mut Vec<u8>, entries: usize| put(b, &[0, 0, 0, (entries as u32) << 16]));
    let (ids_at, languages_at) = (16 + 8 * types.len(), 16 + 8 * types.len() + 16 * types.len() + 8 * n);
    let entries_at = languages_at + 24 * n;
    const SUB: u32 = 1 << 31;
    let mut s = vec![];
    folder(&mut s, types.len());
    for (i, t) in types.iter().enumerate() { put(&mut s, &[*t, (ids_at + 16 * i + 8 * items.iter().filter(|x| x.0 < *t).count()) as u32 | SUB]) }
    let mut k = 0;
    for t in &types {
        folder(&mut s, items.iter().filter(|x| x.0 == *t).count());
        for x in items.iter().filter(|x| x.0 == *t) { put(&mut s, &[x.1, (languages_at + 24 * k) as u32 | SUB]); k += 1 }
    }
    for i in 0..n { folder(&mut s, 1); put(&mut s, &[ENGLISH, (entries_at + 16 * i) as u32]) }
    let mut at = (entries_at + 16 * n).next_multiple_of(8);
    for x in items { put(&mut s, &[at as u32, x.2.len() as u32, 0, 0]); at = (at + x.2.len()).next_multiple_of(8) }
    for x in items { pad(&mut s, 8); s.extend(&x.2) }
    pad(&mut s, 8);

    let relocations = 60 + s.len();
    let mut b = vec![];
    put(&mut b, &[1 << 16 | 0x8664, 0, (relocations + 10 * n) as u32, 1, 0]); // x64, one section, one symbol
    b.truncate(20);
    b.extend(b".rsrc\0\0\0");
    put(&mut b, &[0, 0, s.len() as u32, 60, relocations as u32, 0, n as u32, 0x4040_0040]); // read-only data, aligned to 8
    b.extend(s);
    // Address relative to the image: what is there plus the start of symbol 0.
    for i in 0..n { put(&mut b, &[(entries_at + 16 * i) as u32, 0]); b.extend([3, 0]) }
    b.extend(b".rsrc\0\0\0");
    put(&mut b, &[0]);
    b.extend([1, 0, 0, 0, 3, 0]); // in section 1, static
    put(&mut b, &[4]); // empty string table
    b
}

fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    let (mut icons, mut groups) = (vec![], vec![]);
    for (g, name) in ICONS.iter().enumerate() {
        let path = format!("assets/{name}.ico");
        let f = fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let mut group = f[..6].to_vec();
        for e in f[6..].chunks(16).take(u16_at(&f, 4)) {
            let from = u32_at(e, 12);
            icons.push((ICON, icons.len() as u32 + 1, f[from..from + u32_at(e, 8)].to_vec()));
            // The same entry as in the file, but with the image's id in place of its offset.
            group.extend(&e[..12]);
            group.extend((icons.len() as u16).to_le_bytes());
        }
        groups.push((GROUP_ICON, g as u32 + 1, group));
    }
    icons.append(&mut groups);
    icons.push((VERSION, 1, version(&env::var("CARGO_PKG_VERSION").unwrap())));
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("resources.o");
    fs::write(&out, object(&icons)).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
