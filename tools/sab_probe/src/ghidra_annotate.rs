//! `ghidra-annotate <pc-gog.functions.jsonl> <ghidra_images.tsv> <pc_symbol_map.tsv>
//! <lua_registration_map.tsv> <create_functions.tsv>` — the corpus annotate file of the `pc-gog`
//! image (`tools/corpus_mcp`, README "The ghidra source") on stdout.
//!
//! **Input.** The functions file written by `tools/ghidra/ExportFunctions.java`. Read: the image
//! record's `image_id`, `program_sha256` and `functions`; each function's `va`, `name`,
//! `name_source` and `thunk`; the end record's `functions`. It fails on a blank or non-JSON line, a
//! missing or mistyped field it reads, a `va` that is not `0x` + eight lowercase hex digits, a
//! repeated `va`, a first record that is not the image record, a record after the end record, a
//! missing end record, and counts that disagree.
//!
//! `ghidra_images.tsv` must hold exactly one row, `pc-gog`, whose sha256 is the functions file's
//! `program_sha256`: variants (`code_image`) and translations to other images are not produced.
//!
//! **Names**, in this order, every one listed:
//!
//! | source | name | detail |
//! |---|---|---|
//! | `ghidra:<name_source>` | the functions file's `name` | `thunk` for a thunk, else null |
//! | `symbol_map` | the `pc_symbol_map.tsv` row's `name` | `<source> <method>` of the row |
//! | `luareg` | `<table>.<lua_name>` of the `lua_registration_map.tsv` row whose `impl_va` it is | `cpp_symbol <cpp_symbol>` |
//!
//! **Map VAs that are not functions.** Every VA of either map that is not a function entry of the
//! functions file must be a `refused` row of `create_functions.tsv` (written by
//! `tools/ghidra/CreateFunctions.java`); each is reported on stderr with its reason. Any other such
//! VA fails the run.
//!
//! **Output**: `{"kind":"image","image_id","sha256","variants":[],"graph_images":[],
//! "untranslatable_images":[]}`, one `{"va","names","translations":[]}` per function in the
//! functions file's order, then `{"kind":"end","functions":N}`. Nothing is written until every
//! check has passed.

use std::collections::{BTreeMap, HashMap};

use serde_json::{json, Value};

use crate::function_names::{read_lua_map, read_symbol_map};
use crate::ghidra_seeds::IMAGE_ID;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    pub va: u32,
    pub name: String,
    pub name_source: String,
    pub thunk: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionsFile {
    pub image_id: String,
    pub program_sha256: String,
    pub functions: Vec<Function>,
}

fn parse_va(s: &str) -> Result<u32, String> {
    let ok = s.len() == 10 && s.starts_with("0x") && s[2..].bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));
    if !ok {
        return Err(format!("va {s:?} is not 0x + eight lowercase hex digits"));
    }
    Ok(u32::from_str_radix(&s[2..], 16).expect("checked hex"))
}

fn field<'a>(o: &'a Value, key: &str, at: &dyn Fn(String) -> String) -> Result<&'a Value, String> {
    o.get(key).ok_or_else(|| at(format!("no field {key:?}")))
}

fn string(o: &Value, key: &str, at: &dyn Fn(String) -> String) -> Result<String, String> {
    field(o, key, at)?.as_str().map(str::to_string).ok_or_else(|| at(format!("{key:?} is not a string")))
}

fn count(o: &Value, key: &str, at: &dyn Fn(String) -> String) -> Result<u64, String> {
    field(o, key, at)?.as_u64().ok_or_else(|| at(format!("{key:?} is not a non-negative integer")))
}

/// Read a functions file (see the module documentation for every rule).
pub fn read_functions(text: &str, file: &str) -> Result<FunctionsFile, String> {
    let mut header: Option<(String, String, u64)> = None;
    let mut end: Option<usize> = None;
    let mut functions = Vec::new();
    let mut seen: HashMap<u32, usize> = HashMap::new();
    for (i, line) in text.lines().enumerate() {
        let n = i + 1;
        let at = |m: String| format!("{file}:{n}: {m}");
        if let Some(e) = end {
            return Err(at(format!("a record after the end record on line {e}")));
        }
        if line.is_empty() {
            return Err(at("blank line".into()));
        }
        let o: Value = serde_json::from_str(line).map_err(|e| at(format!("not JSON: {e}")))?;
        let kind = string(&o, "kind", &at)?;
        match (kind.as_str(), n) {
            ("image", 1) => {
                header = Some((string(&o, "image_id", &at)?, string(&o, "program_sha256", &at)?, count(&o, "functions", &at)?));
            }
            (k, 1) => return Err(at(format!("the first record is a {k:?} record, not the image record"))),
            ("image", _) => return Err(at("a second image record".into())),
            ("function", _) => {
                let va_text = string(&o, "va", &at)?;
                let va = parse_va(&va_text).map_err(&at)?;
                if let Some(prev) = seen.insert(va, n) {
                    return Err(at(format!("va {va_text} repeats line {prev}")));
                }
                let thunk = field(&o, "thunk", &at)?.as_bool().ok_or_else(|| at("\"thunk\" is not a boolean".into()))?;
                functions.push(Function { va, name: string(&o, "name", &at)?, name_source: string(&o, "name_source", &at)?, thunk });
            }
            ("end", _) => {
                let c = count(&o, "functions", &at)?;
                if c != functions.len() as u64 {
                    return Err(at(format!("the end record says {c} functions, the file has {}", functions.len())));
                }
                end = Some(n);
            }
            (k, _) => return Err(at(format!("unknown record kind {k:?}"))),
        }
    }
    let (image_id, program_sha256, declared) = header.ok_or_else(|| format!("{file}: empty file"))?;
    if end.is_none() {
        return Err(format!("{file}: no end record (a truncated export)"));
    }
    if declared != functions.len() as u64 {
        return Err(format!("{file}: the image record says {declared} functions, the file has {}", functions.len()));
    }
    Ok(FunctionsFile { image_id, program_sha256, functions })
}

/// The `refused` rows of a CreateFunctions TSV (header `va disassembled result body_size detail`),
/// VA → detail.
pub fn read_refused(text: &str, file: &str) -> Result<BTreeMap<u32, String>, String> {
    let mut lines = text.lines();
    let header = lines.next().ok_or_else(|| format!("{file}: empty file"))?;
    if header != "va\tdisassembled\tresult\tbody_size\tdetail" {
        return Err(format!("{file}:1: header {header:?} is not va disassembled result body_size detail"));
    }
    let mut refused = BTreeMap::new();
    for (i, line) in lines.enumerate() {
        let n = i + 2;
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 5 {
            return Err(format!("{file}:{n}: {} fields, not 5", f.len()));
        }
        let va = parse_va(f[0]).map_err(|e| format!("{file}:{n}: {e}"))?;
        match f[2] {
            "refused" => {
                refused.insert(va, f[4].to_string());
            }
            "created" | "existing" => {}
            r => return Err(format!("{file}:{n}: result {r:?} is not created, existing or refused")),
        }
    }
    Ok(refused)
}

/// The one `ghidra_images.tsv` row, `(image_id, sha256)`; any other row is not handled.
fn only_image(text: &str, file: &str) -> Result<(String, String), String> {
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().ok_or_else(|| format!("{file}: empty file"))?.split('\t').collect();
    let col = |name: &str| header.iter().position(|h| *h == name).ok_or_else(|| format!("{file}:1: no column {name:?}"));
    let (id, sha, code) = (col("image_id")?, col("sha256")?, col("code_image")?);
    let rows: Vec<Vec<&str>> = lines.map(|l| l.split('\t').collect()).collect();
    if rows.len() != 1 || rows[0].len() != header.len() {
        return Err(format!(
            "{file}: holds {} rows; annotate handles exactly one image with no variants or translations",
            rows.len()
        ));
    }
    if rows[0][code] != "-" {
        return Err(format!("{file}:2: code_image {:?}: variants are not handled", rows[0][code]));
    }
    Ok((rows[0][id].to_string(), rows[0][sha].to_string()))
}

/// The annotate lines, and the report lines for map VAs that are not functions.
pub fn annotate(
    fns: &FunctionsFile,
    images: (&str, &str),
    sym: &[crate::function_names::SymbolRow],
    lua: &[crate::function_names::LuaRow],
    refused: &BTreeMap<u32, String>,
) -> Result<(Vec<String>, Vec<String>), String> {
    let (image_id, sha) = images;
    if image_id != IMAGE_ID || fns.image_id != IMAGE_ID {
        return Err(format!("image ids: ghidra_images.tsv {image_id}, functions file {}; annotate writes {IMAGE_ID}", fns.image_id));
    }
    if fns.program_sha256 != sha {
        return Err(format!("the functions file's program_sha256 {} is not ghidra_images.tsv's {sha}", fns.program_sha256));
    }
    let mut extra: BTreeMap<u32, Vec<Value>> = BTreeMap::new();
    for r in sym {
        extra.entry(r.va).or_default().push(json!({"name": r.name, "source": "symbol_map", "detail": format!("{} {}", r.source, r.method)}));
    }
    for r in lua {
        extra.entry(r.va).or_default().push(json!({
            "name": format!("{}.{}", r.table, r.lua_name), "source": "luareg", "detail": format!("cpp_symbol {}", r.cpp_symbol)
        }));
    }
    let entries: HashMap<u32, ()> = fns.functions.iter().map(|f| (f.va, ())).collect();
    let mut report = Vec::new();
    let mut unaccounted = Vec::new();
    for (va, names) in &extra {
        if entries.contains_key(va) {
            continue;
        }
        let list: Vec<&str> = names.iter().map(|n| n["name"].as_str().expect("built above")).collect();
        match refused.get(va) {
            Some(why) => report.push(format!("0x{va:08x} is not a function ({}): CreateFunctions refused it: {why}", list.join(" | "))),
            None => unaccounted.push(format!("0x{va:08x} ({})", list.join(" | "))),
        }
    }
    if !unaccounted.is_empty() {
        return Err(format!(
            "{} map VAs are neither function entries nor refused rows of the CreateFunctions TSV: {}",
            unaccounted.len(),
            unaccounted.join(", ")
        ));
    }
    let mut out = Vec::with_capacity(fns.functions.len() + 2);
    out.push(
        json!({"kind": "image", "image_id": IMAGE_ID, "sha256": sha, "variants": [], "graph_images": [], "untranslatable_images": []})
            .to_string(),
    );
    for f in &fns.functions {
        let mut names = vec![json!({
            "name": f.name, "source": format!("ghidra:{}", f.name_source), "detail": if f.thunk { json!("thunk") } else { Value::Null }
        })];
        if let Some(more) = extra.get(&f.va) {
            names.extend(more.iter().cloned());
        }
        out.push(json!({"va": format!("0x{:08x}", f.va), "names": names, "translations": []}).to_string());
    }
    out.push(json!({"kind": "end", "functions": fns.functions.len()}).to_string());
    Ok((out, report))
}

pub fn run(args: &[String]) {
    let [functions, images, symmap, luamap, created] = args else {
        eprintln!(
            "usage: sab_probe ghidra-annotate <pc-gog.functions.jsonl> <ghidra_images.tsv> <pc_symbol_map.tsv> \
             <lua_registration_map.tsv> <create_functions.tsv>"
        );
        std::process::exit(2);
    };
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}"));
    let fns = read_functions(&read(functions), functions).unwrap_or_else(|e| panic!("{e}"));
    let (id, sha) = only_image(&read(images), images).unwrap_or_else(|e| panic!("{e}"));
    let sym = read_symbol_map(&read(symmap), symmap).unwrap_or_else(|e| panic!("{e}"));
    let lua = read_lua_map(&read(luamap), luamap).unwrap_or_else(|e| panic!("{e}"));
    let refused = read_refused(&read(created), created).unwrap_or_else(|e| panic!("{e}"));
    let (out, report) = annotate(&fns, (&id, &sha), &sym, &lua, &refused).unwrap_or_else(|e| panic!("{e}"));
    let named = |src: &str, vas: &mut dyn Iterator<Item = u32>| {
        let set: std::collections::BTreeSet<u32> = vas.collect();
        let hit = fns.functions.iter().filter(|f| set.contains(&f.va)).count();
        eprintln!("{src}: {} distinct VAs, {hit} name a function of the export", set.len());
    };
    named("pc_symbol_map.tsv", &mut sym.iter().map(|r| r.va));
    named("lua_registration_map.tsv impl_va", &mut lua.iter().map(|r| r.va));
    for r in &report {
        eprintln!("{r}");
    }
    eprintln!("{functions}: {} functions annotated", fns.functions.len());
    use std::io::Write;
    let stdout = std::io::stdout();
    let mut w = std::io::BufWriter::new(stdout.lock());
    for line in out {
        writeln!(w, "{line}").expect("write stdout");
    }
    w.flush().expect("flush stdout");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::function_names::{LuaRow, SymbolRow};

    const SHA: &str = "628cdbb64a5317fef66d3c2fe87ab063b0c659dfc92f5882b85828f90568e4ef";

    fn functions_text() -> String {
        [
            format!(r#"{{"kind":"image","image_id":"pc-gog","program_sha256":"{SHA}","functions":2,"decomp":null}}"#),
            r#"{"kind":"function","va":"0x00401000","name":"FUN_00401000","name_source":"DEFAULT","thunk":false,"decomp":"x"}"#.into(),
            r#"{"kind":"function","va":"0x00422260","name":"thunk_FUN_1","name_source":"ANALYSIS","thunk":true}"#.into(),
            r#"{"kind":"end","functions":2,"decompiled":2,"failed":0}"#.into(),
        ]
        .join("\n")
    }

    #[test]
    fn reads_a_functions_file_and_rejects_a_truncated_one() {
        let f = read_functions(&functions_text(), "f").unwrap();
        assert_eq!(f.functions.len(), 2);
        assert!(f.functions[1].thunk);
        let text = functions_text();
        let truncated = text.lines().take(3).collect::<Vec<_>>().join("\n");
        assert!(read_functions(&truncated, "f").unwrap_err().contains("no end record"));
        let upper = functions_text().replace("0x00401000", "0x00401A00");
        assert!(read_functions(&upper, "f").unwrap_err().contains("lowercase"));
    }

    #[test]
    fn names_in_order_and_refused_vas_reported() {
        let f = read_functions(&functions_text(), "f").unwrap();
        let sym = [SymbolRow { va: 0x422260, name: "A::f".into(), source: "both".into(), method: "rtti_exact".into() }];
        let lua = [
            LuaRow { va: 0x401000, table: "Actor".into(), lua_name: "AddNeed".into(), cpp_symbol: "AddNeedImpl".into() },
            LuaRow { va: 0x500000, table: "Util".into(), lua_name: "X".into(), cpp_symbol: "X".into() },
        ];
        let mut refused = BTreeMap::new();
        let err = annotate(&f, ("pc-gog", SHA), &sym, &lua, &refused).unwrap_err();
        assert!(err.contains("0x00500000 (Util.X)"));
        refused.insert(0x500000, "inside FUN_004ff000 @0x004ff000".to_string());
        let (out, report) = annotate(&f, ("pc-gog", SHA), &sym, &lua, &refused).unwrap();
        assert_eq!(report, ["0x00500000 is not a function (Util.X): CreateFunctions refused it: inside FUN_004ff000 @0x004ff000"]);
        let rec: Value = serde_json::from_str(&out[2]).unwrap();
        assert_eq!(
            rec["names"],
            json!([
                {"name": "thunk_FUN_1", "source": "ghidra:ANALYSIS", "detail": "thunk"},
                {"name": "A::f", "source": "symbol_map", "detail": "both rtti_exact"}
            ])
        );
        let first: Value = serde_json::from_str(&out[1]).unwrap();
        assert_eq!(first["names"][1], json!({"name": "Actor.AddNeed", "source": "luareg", "detail": "cpp_symbol AddNeedImpl"}));
        assert_eq!(out.last().unwrap(), r#"{"functions":2,"kind":"end"}"#);
        assert!(annotate(&f, ("pc-gog", "00"), &sym, &lua, &refused).unwrap_err().contains("program_sha256"));
    }

    #[test]
    fn refused_rows_and_single_image_table() {
        let t = "va\tdisassembled\tresult\tbody_size\tdetail\n0x00500000\tno\trefused\t-\tinside X\n0x00401000\tyes\tcreated\t12\t-\n";
        assert_eq!(read_refused(t, "c").unwrap().into_iter().collect::<Vec<_>>(), [(0x500000, "inside X".to_string())]);
        assert!(read_refused("va\tresult\n", "c").unwrap_err().contains("header"));
        let img = format!("image_id\tsha256\tcode_image\npc-gog\t{SHA}\t-\n");
        assert_eq!(only_image(&img, "i").unwrap(), ("pc-gog".to_string(), SHA.to_string()));
        let two = format!("{img}pc-x\t{SHA}\tpc-gog\n");
        assert!(only_image(&two, "i").unwrap_err().contains("2 rows"));
    }
}
