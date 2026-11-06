//! `pe-ordinals <exe> <dll>...` — the export name of every import `<exe>` takes by ordinal, read
//! from the export directories of the given DLLs (`sab_formats::pe`). `tools/ghidra/CallList.java`
//! reads the result (`tools/ghidra/pe_import_ordinals.tsv`) to write an ordinal import, which Ghidra
//! labels `Ordinal_<n>`, as `ext:<library>!<name>`.
//!
//! A DLL serves the import descriptor whose name equals its export directory's `Name`, compared
//! without case. Every DLL the exe imports by ordinal must be given, every given DLL must serve
//! one, and every imported ordinal must be a named export; anything else fails the run.
//!
//! stdout: `#` lines (the columns, then per DLL its file name, sha256 and export `Name`), then one
//! row per distinct (library, ordinal) in library then ordinal order: `library ordinal name
//! sha256`. `library` is the descriptor name in upper case, as Ghidra's PE loader names the
//! external library (`WS2_32.DLL`); `sha256` is the serving DLL file's.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use sab_formats::pe;
use sha2::{Digest, Sha256};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// One served DLL: its export `Name`, named exports and sha256.
pub struct Dll {
    pub file: String,
    pub export_name: String,
    pub exports: BTreeMap<u32, String>,
    pub sha256: String,
}

/// The table rows `(library, ordinal, name, sha256)`.
pub fn resolve(imports: &[pe::OrdinalImport], dlls: &[Dll]) -> Result<Vec<(String, u16, String, String)>, String> {
    let wanted: BTreeSet<(String, u16)> = imports.iter().map(|i| (i.dll.to_ascii_uppercase(), i.ordinal)).collect();
    let libraries: BTreeSet<&str> = wanted.iter().map(|(l, _)| l.as_str()).collect();
    let mut serving: BTreeMap<&str, &Dll> = BTreeMap::new();
    for d in dlls {
        let key = d.export_name.to_ascii_uppercase();
        let lib = libraries
            .iter()
            .find(|l| **l == key)
            .ok_or_else(|| format!("{} (export Name {}) serves no by-ordinal import of the exe", d.file, d.export_name))?;
        if serving.insert(lib, d).is_some() {
            return Err(format!("two DLLs serve {lib}"));
        }
    }
    let mut rows = Vec::new();
    for (lib, ordinal) in &wanted {
        let d = serving.get(lib.as_str()).ok_or_else(|| format!("the exe imports {lib} ordinal {ordinal} and no DLL given serves {lib}"))?;
        let name = d
            .exports
            .get(&(*ordinal as u32))
            .ok_or_else(|| format!("{} has no named export with ordinal {ordinal} (imported from {lib})", d.file))?;
        rows.push((lib.clone(), *ordinal, name.clone(), d.sha256.clone()));
    }
    Ok(rows)
}

pub fn run(args: &[String]) {
    let [exe, dll_paths @ ..] = args else {
        eprintln!("usage: sab_probe pe-ordinals <exe> <dll>...");
        std::process::exit(2);
    };
    if dll_paths.is_empty() {
        eprintln!("usage: sab_probe pe-ordinals <exe> <dll>...");
        std::process::exit(2);
    }
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| panic!("{p}: {e}"));
    let img = read(exe);
    let pe_img = pe::parse(&img).unwrap_or_else(|e| panic!("{exe}: {e}"));
    let imports = pe_img.ordinal_imports(&img).unwrap_or_else(|e| panic!("{exe}: {e}"));
    let mut dlls = Vec::new();
    for p in dll_paths {
        let b = read(p);
        let h = pe::parse(&b).unwrap_or_else(|e| panic!("{p}: {e}"));
        let (export_name, exports) = h.named_exports(&b).unwrap_or_else(|e| panic!("{p}: {e}"));
        let file = Path::new(p).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
        dlls.push(Dll { file, export_name, exports, sha256: hex(&Sha256::digest(&b)) });
    }
    let rows = resolve(&imports, &dlls).unwrap_or_else(|e| panic!("{e}"));
    println!("# library (as Ghidra names the external library)\tordinal\texport name\tsha256 of the DLL");
    for d in &dlls {
        println!("# {} sha256 {} export Name {}", d.file, d.sha256, d.export_name);
    }
    for (lib, ordinal, name, sha) in &rows {
        println!("{lib}\t{ordinal}\t{name}\t{sha}");
    }
    eprintln!("{exe}: {} by-ordinal import entries, {} distinct (library, ordinal)", imports.len(), rows.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dll(name: &str, exports: &[(u32, &str)]) -> Dll {
        Dll {
            file: name.to_lowercase(),
            export_name: name.into(),
            exports: exports.iter().map(|(o, n)| (*o, n.to_string())).collect(),
            sha256: "ab".into(),
        }
    }

    #[test]
    fn resolves_each_distinct_ordinal_once() {
        let imports = [
            pe::OrdinalImport { dll: "WS2_32.dll".into(), ordinal: 16 },
            pe::OrdinalImport { dll: "WS2_32.dll".into(), ordinal: 3 },
            pe::OrdinalImport { dll: "WS2_32.dll".into(), ordinal: 16 },
        ];
        let rows = resolve(&imports, &[dll("ws2_32.dll", &[(3, "closesocket"), (16, "recv")])]).unwrap();
        assert_eq!(
            rows,
            [
                ("WS2_32.DLL".to_string(), 3, "closesocket".to_string(), "ab".to_string()),
                ("WS2_32.DLL".to_string(), 16, "recv".to_string(), "ab".to_string())
            ]
        );
    }

    #[test]
    fn missing_dlls_unused_dlls_and_unnamed_ordinals_fail() {
        let imports = [pe::OrdinalImport { dll: "XINPUT1_3.dll".into(), ordinal: 5 }];
        assert!(resolve(&imports, &[]).unwrap_err().contains("no DLL given serves XINPUT1_3.DLL"));
        assert!(resolve(&imports, &[dll("other.dll", &[])]).unwrap_err().contains("serves no by-ordinal import"));
        assert!(resolve(&imports, &[dll("xinput1_3.dll", &[(4, "x")])]).unwrap_err().contains("no named export with ordinal 5"));
    }
}
