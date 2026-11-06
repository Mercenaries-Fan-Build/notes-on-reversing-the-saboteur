//! `ghidra-seeds <Saboteur.exe> <ghidra_images.tsv> <flat decomp> <pc_symbol_map.tsv>
//! <lua_registration_map.tsv>` — every VA the symbol map or the Lua registration map names
//! (`impl_va`) that is not a function of the flat Ghidra decomp, with what the exe holds there.
//!
//! The exe must be the `pc-gog` image of `ghidra_images.tsv` (its sha256 is checked). Each VA is
//! located through the exe's section table (`sab_formats::pe`) and classed by its first byte:
//!
//! | class | meaning |
//! |---|---|
//! | `e9_jmp` | `E9 rel32`; detail `target 0x…`, and whether the flat decomp has a function there |
//! | `e9_short` | `E9` with fewer than four file bytes after it |
//! | `first_byte_cc` | `CC` (`int3`) |
//! | `first_byte_00` | `00` |
//! | `other` | any other byte |
//! | `beyond_raw` | inside a section past its file bytes (zero-filled memory) |
//! | `no_section` | in no section |
//!
//! The class is what the bytes are, not whether they are code: Ghidra's disassembly decides that
//! (`tools/ghidra/CreateFunctions.java`, which reads this list).
//!
//! stdout: TSV `va class section bytes detail names` (header first), one row per absent VA in
//! address order; `bytes` is the first 8 file bytes in hex (`-` without file bytes), `names` every
//! map name of the VA (`symbol_map:<name>`, `luareg:<table>.<lua_name>`) joined by ` | `.
//! stderr: the section table, then per map how many VAs the flat decomp has and lacks, and the
//! class counts of those it lacks.

use std::collections::BTreeMap;

use sab_formats::pe::{self, Location, Pe32};
use sha2::{Digest, Sha256};

use crate::function_names::{read_flat_decomp, read_lua_map, read_symbol_map};

pub const IMAGE_ID: &str = "pc-gog";

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The `sha256` column of `image_id`'s row in `ghidra_images.tsv`.
pub fn image_sha256(images_tsv: &str, file: &str, image_id: &str) -> Result<String, String> {
    let mut lines = images_tsv.lines();
    let header: Vec<&str> = lines.next().ok_or_else(|| format!("{file}: empty file"))?.split('\t').collect();
    let id = header.iter().position(|h| *h == "image_id").ok_or_else(|| format!("{file}:1: no image_id column"))?;
    let sha = header.iter().position(|h| *h == "sha256").ok_or_else(|| format!("{file}:1: no sha256 column"))?;
    let mut found = None;
    for (i, line) in lines.enumerate() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != header.len() {
            return Err(format!("{file}:{}: {} fields, the header has {}", i + 2, f.len(), header.len()));
        }
        if f[id] == image_id && found.replace(f[sha].to_string()).is_some() {
            return Err(format!("{file}:{}: image {image_id} repeats", i + 2));
        }
    }
    found.ok_or_else(|| format!("{file}: no row for image {image_id}"))
}

/// What the exe holds at a VA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bytes {
    pub class: &'static str,
    pub section: String,
    pub head: Option<Vec<u8>>,
    /// The `E9 rel32` target.
    pub jmp_target: Option<u32>,
}

/// Class the bytes at `va` (see the module table).
pub fn classify(img: &[u8], pe: &Pe32, va: u32) -> Bytes {
    match pe.locate(va) {
        Location::NoSection => Bytes { class: "no_section", section: "-".into(), head: None, jmp_target: None },
        Location::BeyondRaw { section } => {
            Bytes { class: "beyond_raw", section: pe.sections[section].name.clone(), head: None, jmp_target: None }
        }
        Location::File { section, file_offset } => {
            let end = (file_offset + 8).min(img.len());
            let head = img[file_offset..end].to_vec();
            let mut jmp_target = None;
            let class = match head[0] {
                0xE9 if head.len() >= 5 => {
                    let rel = i32::from_le_bytes(head[1..5].try_into().expect("4 bytes"));
                    jmp_target = Some(va.wrapping_add(5).wrapping_add(rel as u32));
                    "e9_jmp"
                }
                0xE9 => "e9_short",
                0xCC => "first_byte_cc",
                0x00 => "first_byte_00",
                _ => "other",
            };
            Bytes { class, section: pe.sections[section].name.clone(), head: Some(head), jmp_target }
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn run(args: &[String]) {
    let [exe, images, flat, symmap, luamap] = args else {
        eprintln!(
            "usage: sab_probe ghidra-seeds <Saboteur.exe> <ghidra_images.tsv> <saboteur_all_functions_decomp.txt> \
             <pc_symbol_map.tsv> <lua_registration_map.tsv>"
        );
        std::process::exit(2);
    };
    let img = std::fs::read(exe).unwrap_or_else(|e| panic!("{exe}: {e}"));
    let want = image_sha256(&read(images), images, IMAGE_ID).unwrap_or_else(|e| panic!("{e}"));
    let got = hex(&Sha256::digest(&img));
    if got != want {
        panic!("{exe} has sha256 {got}, not {want} (image {IMAGE_ID} in {images})");
    }
    let pe = pe::parse(&img).unwrap_or_else(|e| panic!("{exe}: {e}"));
    eprintln!("{exe}: sha256 {got} = {IMAGE_ID}; ImageBase 0x{:08x}", pe.image_base);
    for (i, s) in pe.sections.iter().enumerate() {
        eprintln!(
            "  section {:<8} RVA 0x{:07x} vsize 0x{:07x} raw 0x{:07x}+0x{:07x} exec {:<5} VA - file offset = 0x{:x}",
            s.name, s.virtual_address, s.virtual_size, s.raw_offset, s.raw_size, s.is_executable(), pe.file_delta(i)
        );
    }
    let flat_fns = read_flat_decomp(&read(flat), flat).unwrap_or_else(|e| panic!("{e}"));
    eprintln!("{flat}: {} functions", flat_fns.len());
    let sym = read_symbol_map(&read(symmap), symmap).unwrap_or_else(|e| panic!("{e}"));
    let lua = read_lua_map(&read(luamap), luamap).unwrap_or_else(|e| panic!("{e}"));

    let mut names: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    let mut per_map: Vec<(&str, usize, Vec<u32>)> = Vec::new();
    let mut sym_vas: Vec<u32> = Vec::new();
    for r in &sym {
        names.entry(r.va).or_default().push(format!("symbol_map:{}", r.name));
        sym_vas.push(r.va);
    }
    let mut lua_vas: Vec<u32> = Vec::new();
    for r in &lua {
        names.entry(r.va).or_default().push(format!("luareg:{}.{}", r.table, r.lua_name));
        lua_vas.push(r.va);
    }
    per_map.push(("pc_symbol_map.tsv", sym.len(), sym_vas));
    per_map.push(("lua_registration_map.tsv impl_va", lua.len(), lua_vas));

    println!("va\tclass\tsection\tbytes\tdetail\tnames");
    let mut classes: BTreeMap<u32, Bytes> = BTreeMap::new();
    for (&va, n) in &names {
        if flat_fns.contains_key(&va) {
            continue;
        }
        let b = classify(&img, &pe, va);
        let detail = match b.jmp_target {
            Some(t) => format!(
                "target 0x{t:08x} ({})",
                if flat_fns.contains_key(&t) { "a flat-decomp function" } else { "not a flat-decomp function" }
            ),
            None => "-".into(),
        };
        let bytes = b.head.as_deref().map(hex).unwrap_or_else(|| "-".into());
        println!("0x{va:08x}\t{}\t{}\t{bytes}\t{detail}\t{}", b.class, b.section, n.join(" | "));
        classes.insert(va, b);
    }
    for (map, rows, vas) in &per_map {
        let mut distinct = vas.clone();
        distinct.sort_unstable();
        distinct.dedup();
        let absent: Vec<u32> = distinct.iter().copied().filter(|v| !flat_fns.contains_key(v)).collect();
        let mut by_class: BTreeMap<&str, usize> = BTreeMap::new();
        for v in &absent {
            *by_class.entry(classes[v].class).or_default() += 1;
        }
        eprintln!(
            "{map}: {rows} rows, {} distinct VAs, {} in the flat decomp, {} absent: {by_class:?}",
            distinct.len(),
            distinct.len() - absent.len(),
            absent.len()
        );
    }
    eprintln!("seed VAs written: {}", classes.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_section_pe(text: &[u8]) -> (Vec<u8>, Pe32) {
        let pe = Pe32 {
            machine: 0x014C,
            image_base: 0x0040_0000,
            directories: vec![],
            sections: vec![pe::Section {
                name: ".text".into(),
                virtual_size: 0x40,
                virtual_address: 0x1000,
                raw_size: 0x20,
                raw_offset: 0x0,
                characteristics: pe::SCN_MEM_EXECUTE,
            }],
        };
        let mut img = text.to_vec();
        img.resize(0x20, 0x90);
        (img, pe)
    }

    #[test]
    fn classes_by_first_byte() {
        let (img, pe) = one_section_pe(&[0xE9, 0xFB, 0xFF, 0xFF, 0xFF, 0xCC, 0x00, 0x55]);
        let j = classify(&img, &pe, 0x0040_1000);
        assert_eq!((j.class, j.jmp_target), ("e9_jmp", Some(0x0040_1000)));
        assert_eq!(classify(&img, &pe, 0x0040_1005).class, "first_byte_cc");
        assert_eq!(classify(&img, &pe, 0x0040_1006).class, "first_byte_00");
        let o = classify(&img, &pe, 0x0040_1007);
        assert_eq!((o.class, o.head.as_deref().map(hex)), ("other", Some("5590909090909090".into())));
        assert_eq!(classify(&img, &pe, 0x0040_1030).class, "beyond_raw");
        assert_eq!(classify(&img, &pe, 0x0040_2000).class, "no_section");
    }

    #[test]
    fn image_row_by_header_name() {
        let t = "image_id\tplatform\tsha256\npc-gog\tpc\tab12\n";
        assert_eq!(image_sha256(t, "i", "pc-gog").unwrap(), "ab12");
        assert!(image_sha256(t, "i", "pc-x").unwrap_err().contains("no row"));
        assert!(image_sha256("image_id\tsha256\npc-gog\n", "i", "pc-gog").unwrap_err().contains("1 fields"));
    }
}
