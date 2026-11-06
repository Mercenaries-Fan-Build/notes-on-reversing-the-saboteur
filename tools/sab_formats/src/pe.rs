//! PE32 (32-bit Windows) image headers and section table, where a virtual address lives in the
//! file, the by-ordinal imports and the named exports. Read for the retail `Saboteur.exe` (GOG 1.3 hotfix 22140), whose `.text` and
//! `.rdata` map at `VA - 0x400E00` and `.secu` at `VA - 0x817600` — values this module derives from
//! the section table rather than assumes.
//!
//! ```text
//! +0x3C            u32  e_lfanew                 offset of the PE signature
//! e_lfanew + 0x00  char signature[4] = "PE\0\0"
//! COFF header (e_lfanew + 4)
//!   +0x00  u16  Machine                         0x014C for i386
//!   +0x02  u16  NumberOfSections
//!   +0x10  u16  SizeOfOptionalHeader
//! Optional header (COFF + 0x14)
//!   +0x00  u16  Magic                           0x010B for PE32
//!   +0x1C  u32  ImageBase
//!   +0x5C  u32  NumberOfRvaAndSizes
//!   +0x60  {u32 RVA, u32 Size} data directories[NumberOfRvaAndSizes]   0 exports, 1 imports
//! Section table (optional header + SizeOfOptionalHeader), 40 bytes per section
//!   +0x00  char Name[8]                         NUL-padded
//!   +0x08  u32  VirtualSize
//!   +0x0C  u32  VirtualAddress                  RVA of the section start
//!   +0x10  u32  SizeOfRawData
//!   +0x14  u32  PointerToRawData                file offset of the section start
//!   +0x24  u32  Characteristics                 0x20000000 = IMAGE_SCN_MEM_EXECUTE
//! ```
//!
//! A section's bytes in the file are `SizeOfRawData` long; a VA in the section past that (but
//! within `VirtualSize`) is zero-filled memory with no bytes in the file.

use crate::bytes;

/// `IMAGE_SCN_MEM_EXECUTE`.
pub const SCN_MEM_EXECUTE: u32 = 0x2000_0000;

/// One section table entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub raw_size: u32,
    pub raw_offset: u32,
    pub characteristics: u32,
}

impl Section {
    pub fn is_executable(&self) -> bool {
        self.characteristics & SCN_MEM_EXECUTE != 0
    }

    /// The span of RVAs the section occupies in memory: the larger of `VirtualSize` and
    /// `SizeOfRawData`.
    fn memory_len(&self) -> u32 {
        self.virtual_size.max(self.raw_size)
    }
}

/// The parsed headers of a PE32 image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pe32 {
    pub machine: u16,
    pub image_base: u32,
    /// The optional header's data directories, `(RVA, size)`; index 0 exports, 1 imports.
    pub directories: Vec<(u32, u32)>,
    pub sections: Vec<Section>,
}

/// One by-ordinal import: the import descriptor's DLL name and the ordinal.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OrdinalImport {
    pub dll: String,
    pub ordinal: u16,
}

/// Where a virtual address lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    /// In section `section`, backed by the file byte at `file_offset`.
    File { section: usize, file_offset: usize },
    /// In section `section`, past its `SizeOfRawData`: zero-filled memory, no file bytes.
    BeyondRaw { section: usize },
    /// In no section.
    NoSection,
}

/// Parse the headers of a PE32 image. Fails, naming the field, on a short buffer, a missing `PE\0\0`
/// signature, an optional header that is not PE32 (`0x010B`), a section name that is not UTF-8, and
/// overlapping sections.
pub fn parse(buf: &[u8]) -> Result<Pe32, String> {
    let pe = bytes::u32_le(buf, 0x3C, "e_lfanew")? as usize;
    let sig = bytes::slice(buf, pe, 4, "PE signature")?;
    if sig != b"PE\0\0" {
        return Err(format!("PE signature at 0x{pe:X} is {sig:02X?}, not \"PE\\0\\0\""));
    }
    let coff = pe + 4;
    let machine = bytes::u16_le(buf, coff, "COFF Machine")?;
    let count = bytes::u16_le(buf, coff + 0x02, "COFF NumberOfSections")? as usize;
    let opt_size = bytes::u16_le(buf, coff + 0x10, "COFF SizeOfOptionalHeader")? as usize;
    let opt = coff + 0x14;
    let magic = bytes::u16_le(buf, opt, "optional header Magic")?;
    if magic != 0x010B {
        return Err(format!("optional header Magic is 0x{magic:04X}, not 0x010B (PE32)"));
    }
    let image_base = bytes::u32_le(buf, opt + 0x1C, "optional header ImageBase")?;
    let dir_count = bytes::u32_le(buf, opt + 0x5C, "optional header NumberOfRvaAndSizes")? as usize;
    if 0x60 + dir_count * 8 > opt_size {
        return Err(format!("{dir_count} data directories do not fit an optional header of 0x{opt_size:X} bytes"));
    }
    let mut directories = Vec::with_capacity(dir_count);
    for i in 0..dir_count {
        let d = opt + 0x60 + i * 8;
        directories.push((bytes::u32_le(buf, d, "data directory RVA")?, bytes::u32_le(buf, d + 4, "data directory Size")?));
    }
    let table = opt + opt_size;
    let mut sections = Vec::with_capacity(count);
    for i in 0..count {
        let s = table + i * 40;
        let raw_name = bytes::slice(buf, s, 8, "section Name")?;
        let len = raw_name.iter().position(|&c| c == 0).unwrap_or(8);
        let name = std::str::from_utf8(&raw_name[..len])
            .map_err(|_| format!("section {i} name {raw_name:02X?} is not UTF-8"))?
            .to_string();
        sections.push(Section {
            name,
            virtual_size: bytes::u32_le(buf, s + 0x08, "section VirtualSize")?,
            virtual_address: bytes::u32_le(buf, s + 0x0C, "section VirtualAddress")?,
            raw_size: bytes::u32_le(buf, s + 0x10, "section SizeOfRawData")?,
            raw_offset: bytes::u32_le(buf, s + 0x14, "section PointerToRawData")?,
            characteristics: bytes::u32_le(buf, s + 0x24, "section Characteristics")?,
        });
    }
    for (i, a) in sections.iter().enumerate() {
        for b in &sections[i + 1..] {
            let (a0, a1) = (a.virtual_address as u64, a.virtual_address as u64 + a.memory_len() as u64);
            let (b0, b1) = (b.virtual_address as u64, b.virtual_address as u64 + b.memory_len() as u64);
            if a0 < b1 && b0 < a1 {
                return Err(format!("sections {} and {} overlap in memory", a.name, b.name));
            }
        }
    }
    Ok(Pe32 { machine, image_base, directories, sections })
}

/// The NUL-terminated ASCII string at file offset `off`.
fn c_string(buf: &[u8], off: usize, field: &str) -> Result<String, String> {
    let tail = buf.get(off..).ok_or_else(|| format!("{field}: offset 0x{off:X} is past the end of the file"))?;
    let len = tail.iter().position(|&c| c == 0).ok_or_else(|| format!("{field} at 0x{off:X} has no NUL"))?;
    std::str::from_utf8(&tail[..len]).map(str::to_string).map_err(|_| format!("{field} at 0x{off:X} is not UTF-8"))
}

impl Pe32 {
    /// The file offset of `rva`; an RVA with no file bytes is an error naming `field`.
    pub fn rva_offset(&self, rva: u32, field: &str) -> Result<usize, String> {
        match self.locate(self.image_base.wrapping_add(rva)) {
            Location::File { file_offset, .. } => Ok(file_offset),
            _ => Err(format!("{field}: RVA 0x{rva:X} has no file bytes")),
        }
    }

    fn directory(&self, i: usize) -> Option<(u32, u32)> {
        self.directories.get(i).copied().filter(|&(rva, _)| rva != 0)
    }

    /// The export directory's named exports, ordinal → name (ordinal = `Base` + the name's
    /// `AddressOfNameOrdinals` entry), and the DLL name it records. An image with no export
    /// directory is an error.
    ///
    /// ```text
    /// export directory (data directory 0)
    ///   +0x0C  u32  Name                    RVA of the DLL name
    ///   +0x10  u32  Base                    ordinal of AddressOfFunctions[0]
    ///   +0x18  u32  NumberOfNames
    ///   +0x20  u32  AddressOfNames          RVA of u32 name RVAs
    ///   +0x24  u32  AddressOfNameOrdinals   RVA of u16 indexes into AddressOfFunctions
    /// ```
    pub fn named_exports(&self, buf: &[u8]) -> Result<(String, std::collections::BTreeMap<u32, String>), String> {
        let (rva, _) = self.directory(0).ok_or("no export directory")?;
        let d = self.rva_offset(rva, "export directory")?;
        let dll = c_string(buf, self.rva_offset(bytes::u32_le(buf, d + 0x0C, "export Name")?, "export Name")?, "export Name")?;
        let base = bytes::u32_le(buf, d + 0x10, "export Base")?;
        let names = bytes::u32_le(buf, d + 0x18, "export NumberOfNames")? as usize;
        let name_rvas = self.rva_offset(bytes::u32_le(buf, d + 0x20, "export AddressOfNames")?, "AddressOfNames")?;
        let ords = self.rva_offset(bytes::u32_le(buf, d + 0x24, "export AddressOfNameOrdinals")?, "AddressOfNameOrdinals")?;
        let mut out = std::collections::BTreeMap::new();
        for i in 0..names {
            let name_rva = bytes::u32_le(buf, name_rvas + 4 * i, "export name RVA")?;
            let name = c_string(buf, self.rva_offset(name_rva, "export name")?, "export name")?;
            let ordinal = base + bytes::u16_le(buf, ords + 2 * i, "export name ordinal")? as u32;
            if let Some(prev) = out.insert(ordinal, name.clone()) {
                return Err(format!("ordinal {ordinal} is named both {prev} and {name}"));
            }
        }
        Ok((dll, out))
    }

    /// Every import taken by ordinal, in descriptor then thunk order.
    ///
    /// ```text
    /// import descriptor (data directory 1), 20 bytes each, ended by an all-zero descriptor
    ///   +0x00  u32  OriginalFirstThunk      RVA of the lookup table (0: use FirstThunk)
    ///   +0x0C  u32  Name                    RVA of the DLL name
    ///   +0x10  u32  FirstThunk              RVA of the address table
    /// lookup entry  u32, 0 ends the table; bit 31 set = by ordinal, the ordinal in bits 0-15
    /// ```
    pub fn ordinal_imports(&self, buf: &[u8]) -> Result<Vec<OrdinalImport>, String> {
        let (rva, _) = self.directory(1).ok_or("no import directory")?;
        let mut d = self.rva_offset(rva, "import directory")?;
        let mut out = Vec::new();
        loop {
            let desc = bytes::slice(buf, d, 20, "import descriptor")?;
            if desc.iter().all(|&b| b == 0) {
                break;
            }
            let lookup = match bytes::u32_le(buf, d, "OriginalFirstThunk")? {
                0 => bytes::u32_le(buf, d + 0x10, "FirstThunk")?,
                r => r,
            };
            let dll = c_string(buf, self.rva_offset(bytes::u32_le(buf, d + 0x0C, "import Name")?, "import Name")?, "import Name")?;
            let mut t = self.rva_offset(lookup, "import lookup table")?;
            loop {
                let e = bytes::u32_le(buf, t, "import lookup entry")?;
                if e == 0 {
                    break;
                }
                if e & 0x8000_0000 != 0 {
                    if e & 0x7FFF_0000 != 0 {
                        return Err(format!("{dll}: ordinal import entry 0x{e:08X} has bits 16-30 set"));
                    }
                    out.push(OrdinalImport { dll: dll.clone(), ordinal: e as u16 });
                }
                t += 4;
            }
            d += 20;
        }
        Ok(out)
    }
}

impl Pe32 {
    /// Where `va` lives. A VA below the image base is in no section.
    pub fn locate(&self, va: u32) -> Location {
        let Some(rva) = va.checked_sub(self.image_base) else {
            return Location::NoSection;
        };
        for (i, s) in self.sections.iter().enumerate() {
            let off = rva.wrapping_sub(s.virtual_address);
            if rva < s.virtual_address || off >= s.memory_len() {
                continue;
            }
            if off < s.raw_size {
                return Location::File { section: i, file_offset: s.raw_offset as usize + off as usize };
            }
            return Location::BeyondRaw { section: i };
        }
        Location::NoSection
    }

    /// The constant `VA - file offset` of section `i` (`ImageBase + VirtualAddress -
    /// PointerToRawData`).
    pub fn file_delta(&self, i: usize) -> u64 {
        let s = &self.sections[i];
        self.image_base as u64 + s.virtual_address as u64 - s.raw_offset as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal PE32: e_lfanew 0x40, two sections — `.text` (RVA 0x1000, 0x200 raw bytes at file
    /// 0x200, virtual size 0x300, executable) and `.data` (RVA 0x2000, 0x100 raw at 0x400).
    fn image() -> Vec<u8> {
        let mut b = vec![0u8; 0x500];
        b[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        b[0x40..0x44].copy_from_slice(b"PE\0\0");
        let coff = 0x44;
        b[coff..coff + 2].copy_from_slice(&0x014Cu16.to_le_bytes());
        b[coff + 2..coff + 4].copy_from_slice(&2u16.to_le_bytes());
        b[coff + 0x10..coff + 0x12].copy_from_slice(&0xE0u16.to_le_bytes());
        let opt = coff + 0x14;
        b[opt..opt + 2].copy_from_slice(&0x010Bu16.to_le_bytes());
        b[opt + 0x1C..opt + 0x20].copy_from_slice(&0x0040_0000u32.to_le_bytes());
        let table = opt + 0xE0;
        let mut sect = |i: usize, name: &[u8], vsize: u32, va: u32, rsize: u32, roff: u32, ch: u32| {
            let s = table + i * 40;
            b[s..s + name.len()].copy_from_slice(name);
            b[s + 0x08..s + 0x0C].copy_from_slice(&vsize.to_le_bytes());
            b[s + 0x0C..s + 0x10].copy_from_slice(&va.to_le_bytes());
            b[s + 0x10..s + 0x14].copy_from_slice(&rsize.to_le_bytes());
            b[s + 0x14..s + 0x18].copy_from_slice(&roff.to_le_bytes());
            b[s + 0x24..s + 0x28].copy_from_slice(&ch.to_le_bytes());
        };
        sect(0, b".text", 0x300, 0x1000, 0x200, 0x200, 0x6000_0020);
        sect(1, b".data", 0x100, 0x2000, 0x100, 0x400, 0xC000_0040);
        b
    }

    #[test]
    fn parses_headers_and_sections() {
        let pe = parse(&image()).unwrap();
        assert_eq!(pe.machine, 0x014C);
        assert_eq!(pe.image_base, 0x0040_0000);
        let names: Vec<&str> = pe.sections.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, [".text", ".data"]);
        assert!(pe.sections[0].is_executable());
        assert!(!pe.sections[1].is_executable());
        assert_eq!(pe.file_delta(0), 0x0040_0E00);
    }

    #[test]
    fn locates_file_bytes_zero_fill_and_gaps() {
        let pe = parse(&image()).unwrap();
        assert_eq!(pe.locate(0x0040_1000), Location::File { section: 0, file_offset: 0x200 });
        assert_eq!(pe.locate(0x0040_11FF), Location::File { section: 0, file_offset: 0x3FF });
        assert_eq!(pe.locate(0x0040_1200), Location::BeyondRaw { section: 0 });
        assert_eq!(pe.locate(0x0040_1300), Location::NoSection);
        assert_eq!(pe.locate(0x0040_2010), Location::File { section: 1, file_offset: 0x410 });
        assert_eq!(pe.locate(0x0010_0000), Location::NoSection);
    }

    #[test]
    fn rejects_a_missing_signature_and_pe32_plus() {
        let mut b = image();
        b[0x40] = b'X';
        assert!(parse(&b).unwrap_err().contains("PE signature"));
        let mut b = image();
        b[0x58..0x5A].copy_from_slice(&0x020Bu16.to_le_bytes());
        assert!(parse(&b).unwrap_err().contains("not 0x010B"));
    }

    /// `image()` with an export directory at RVA 0x2000 and an import directory at RVA 0x2080, both
    /// in `.data` (file offset = RVA - 0x2000 + 0x400).
    fn image_with_directories() -> Vec<u8> {
        let mut b = image();
        let opt = 0x58;
        let put = |b: &mut Vec<u8>, off: usize, v: u32| b[off..off + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut b, opt + 0x5C, 2);
        put(&mut b, opt + 0x60, 0x2000);
        put(&mut b, opt + 0x68, 0x2080);
        let f = |rva: usize| rva - 0x2000 + 0x400;
        put(&mut b, f(0x200C), 0x2040);
        put(&mut b, f(0x2010), 1);
        put(&mut b, f(0x2018), 2);
        put(&mut b, f(0x2020), 0x2030);
        put(&mut b, f(0x2024), 0x2038);
        put(&mut b, f(0x2030), 0x2050);
        put(&mut b, f(0x2034), 0x2058);
        b[f(0x2038)..f(0x2038) + 4].copy_from_slice(&[0, 0, 2, 0]);
        b[f(0x2040)..f(0x2040) + 6].copy_from_slice(b"T.dll\0");
        b[f(0x2050)..f(0x2050) + 2].copy_from_slice(b"a\0");
        b[f(0x2058)..f(0x2058) + 2].copy_from_slice(b"c\0");
        put(&mut b, f(0x2080), 0x20C0);
        put(&mut b, f(0x208C), 0x20B0);
        put(&mut b, f(0x2090), 0x20C0);
        b[f(0x20B0)..f(0x20B0) + 6].copy_from_slice(b"W.dll\0");
        put(&mut b, f(0x20C0), 0x8000_0010);
        put(&mut b, f(0x20C4), 0x0000_2100);
        put(&mut b, f(0x20C8), 0x8000_0002);
        b
    }

    #[test]
    fn named_exports_and_ordinal_imports() {
        let b = image_with_directories();
        let pe = parse(&b).unwrap();
        let (dll, names) = pe.named_exports(&b).unwrap();
        assert_eq!(dll, "T.dll");
        assert_eq!(names.into_iter().collect::<Vec<_>>(), [(1, "a".to_string()), (3, "c".to_string())]);
        let imports = pe.ordinal_imports(&b).unwrap();
        assert_eq!(
            imports,
            [OrdinalImport { dll: "W.dll".into(), ordinal: 16 }, OrdinalImport { dll: "W.dll".into(), ordinal: 2 }]
        );
        assert!(parse(&image()).unwrap().named_exports(&image()).unwrap_err().contains("no export directory"));
    }

    #[test]
    fn rejects_overlapping_sections() {
        let mut b = image();
        let s1 = 0x58 + 0xE0 + 40;
        b[s1 + 0x0C..s1 + 0x10].copy_from_slice(&0x1100u32.to_le_bytes());
        assert!(parse(&b).unwrap_err().contains("overlap"));
    }
}
