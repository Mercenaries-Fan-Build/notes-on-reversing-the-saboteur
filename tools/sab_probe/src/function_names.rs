//! The two committed tables that name functions of the retail PC `Saboteur.exe` by VA, and the flat
//! Ghidra decomp's function list, read for `ghidra-seeds` and `ghidra-annotate`.
//!
//! * `data/symbol_map/pc_symbol_map.tsv` — header `pc_va name source method`, `pc_va` as `0x` + hex
//!   (`data/symbol_map/README.md`).
//! * `data/lua_registration_map.tsv` — 13 columns by header name; `impl_va` is eight bare hex digits
//!   (`docs/sab-engine-lua-seam/01-registration-and-dispatch.md`).
//! * `output/_ghidra_saboteur/saboteur_all_functions_decomp.txt` — written by
//!   `tools/ghidra/DecompileSaboteur.java`: a `# Saboteur ALL export: N functions` line, then one
//!   `==== <name> @0x%08x  size=N  callers=[...] ====` line per function.
//!
//! Every reader fails, naming the file and line, on a header it does not expect, a row with the
//! wrong number of fields, an empty name, or a VA it cannot parse.

use std::collections::BTreeMap;

/// One name the symbol map gives a VA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolRow {
    pub va: u32,
    pub name: String,
    /// The map's `source` column (`both`, `single-A`, …).
    pub source: String,
    /// The map's `method` column (`rtti_exact`, …).
    pub method: String,
}

/// One Lua binding's implementation VA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LuaRow {
    pub va: u32,
    pub table: String,
    pub lua_name: String,
    pub cpp_symbol: String,
}

fn lines(text: &str) -> Vec<&str> {
    let mut v: Vec<&str> = text.split('\n').collect();
    if v.last() == Some(&"") {
        v.pop();
    }
    v
}

fn hex_u32(s: &str, what: &str) -> Result<u32, String> {
    if s.is_empty() || s.len() > 8 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("{what} {s:?} is not 1-8 hex digits"));
    }
    u32::from_str_radix(s, 16).map_err(|e| format!("{what} {s:?}: {e}"))
}

/// A TSV row: its 1-based line number and fields.
type Row<'a> = (usize, Vec<&'a str>);

/// Split a TSV into `(header, rows)`, every row checked to have the header's field count.
fn tsv<'a>(text: &'a str, file: &str) -> Result<(Vec<&'a str>, Vec<Row<'a>>), String> {
    let all = lines(text);
    let Some(first) = all.first() else {
        return Err(format!("{file}: empty file"));
    };
    let header: Vec<&str> = first.split('\t').collect();
    let mut rows = Vec::with_capacity(all.len());
    for (i, line) in all.iter().enumerate().skip(1) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != header.len() {
            return Err(format!("{file}:{}: {} fields, the header has {}", i + 1, f.len(), header.len()));
        }
        rows.push((i + 1, f));
    }
    Ok((header, rows))
}

fn column(header: &[&str], name: &str, file: &str) -> Result<usize, String> {
    header.iter().position(|h| *h == name).ok_or_else(|| format!("{file}:1: no column {name:?}"))
}

/// `pc_symbol_map.tsv`; its header must be exactly `pc_va name source method`.
pub fn read_symbol_map(text: &str, file: &str) -> Result<Vec<SymbolRow>, String> {
    let (header, rows) = tsv(text, file)?;
    if header != ["pc_va", "name", "source", "method"] {
        return Err(format!("{file}:1: header is {header:?}, not pc_va name source method"));
    }
    let mut out = Vec::with_capacity(rows.len());
    for (n, f) in rows {
        let va = f[0]
            .strip_prefix("0x")
            .ok_or_else(|| format!("{file}:{n}: pc_va {:?} has no 0x prefix", f[0]))
            .and_then(|h| hex_u32(h, "pc_va").map_err(|e| format!("{file}:{n}: {e}")))?;
        if f[1].is_empty() {
            return Err(format!("{file}:{n}: empty name"));
        }
        out.push(SymbolRow { va, name: f[1].into(), source: f[2].into(), method: f[3].into() });
    }
    Ok(out)
}

/// `lua_registration_map.tsv`: `impl_va` (eight hex digits), `table`, `lua_name`, `cpp_symbol`.
pub fn read_lua_map(text: &str, file: &str) -> Result<Vec<LuaRow>, String> {
    let (header, rows) = tsv(text, file)?;
    let (iv, it, il, ic) = (
        column(&header, "impl_va", file)?,
        column(&header, "table", file)?,
        column(&header, "lua_name", file)?,
        column(&header, "cpp_symbol", file)?,
    );
    let mut out = Vec::with_capacity(rows.len());
    for (n, f) in rows {
        if f[iv].len() != 8 {
            return Err(format!("{file}:{n}: impl_va {:?} is not eight hex digits", f[iv]));
        }
        let va = hex_u32(f[iv], "impl_va").map_err(|e| format!("{file}:{n}: {e}"))?;
        for (i, what) in [(it, "table"), (il, "lua_name"), (ic, "cpp_symbol")] {
            if f[i].is_empty() {
                return Err(format!("{file}:{n}: empty {what}"));
            }
        }
        out.push(LuaRow { va, table: f[it].into(), lua_name: f[il].into(), cpp_symbol: f[ic].into() });
    }
    Ok(out)
}

/// The flat decomp's functions, VA → name. Fails when the count line is missing or disagrees with
/// the number of function lines, and on a repeated VA.
pub fn read_flat_decomp(text: &str, file: &str) -> Result<BTreeMap<u32, String>, String> {
    let mut declared: Option<usize> = None;
    let mut fns = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        let n = i + 1;
        if let Some(rest) = line.strip_prefix("# Saboteur ALL export: ") {
            let count = rest
                .strip_suffix(" functions")
                .and_then(|c| c.parse().ok())
                .ok_or_else(|| format!("{file}:{n}: count line {line:?} is not '# Saboteur ALL export: N functions'"))?;
            if declared.replace(count).is_some() {
                return Err(format!("{file}:{n}: a second count line"));
            }
            continue;
        }
        let Some(rest) = line.strip_prefix("==== ") else { continue };
        let (head, _) = rest
            .split_once("  size=")
            .ok_or_else(|| format!("{file}:{n}: function line has no '  size='"))?;
        let (name, va) = head
            .rsplit_once(" @0x")
            .ok_or_else(|| format!("{file}:{n}: function line has no ' @0x'"))?;
        let va = hex_u32(va, "function VA").map_err(|e| format!("{file}:{n}: {e}"))?;
        if fns.insert(va, name.to_string()).is_some() {
            return Err(format!("{file}:{n}: VA 0x{va:08x} repeats"));
        }
    }
    let declared = declared.ok_or_else(|| format!("{file}: no '# Saboteur ALL export: N functions' line"))?;
    if declared != fns.len() {
        return Err(format!("{file}: the count line says {declared} functions, the file has {}", fns.len()));
    }
    Ok(fns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_map_rows() {
        let t = "pc_va\tname\tsource\tmethod\n0x422260\tA::`vector deleting dtor'\tboth\trtti_exact\n";
        let r = read_symbol_map(t, "m").unwrap();
        assert_eq!(r, [SymbolRow { va: 0x422260, name: "A::`vector deleting dtor'".into(), source: "both".into(), method: "rtti_exact".into() }]);
        assert!(read_symbol_map("pc_va\tname\n", "m").unwrap_err().contains("header"));
        assert!(read_symbol_map("pc_va\tname\tsource\tmethod\n422260\tA\tb\tc\n", "m").unwrap_err().contains("no 0x prefix"));
        assert!(read_symbol_map("pc_va\tname\tsource\tmethod\n0x1\tA\tb\n", "m").unwrap_err().contains("3 fields"));
    }

    #[test]
    fn lua_map_rows_by_header_name() {
        let t = "table\tlua_name\tcpp_symbol\tcpp_class\timpl_va\nActor\tAddNeed\tAddNeed\t\t00710a80\n";
        let r = read_lua_map(t, "l").unwrap();
        assert_eq!(r, [LuaRow { va: 0x710a80, table: "Actor".into(), lua_name: "AddNeed".into(), cpp_symbol: "AddNeed".into() }]);
        let bad = "table\tlua_name\tcpp_symbol\timpl_va\nActor\tAddNeed\tAddNeed\t710a80\n";
        assert!(read_lua_map(bad, "l").unwrap_err().contains("eight hex digits"));
        assert!(read_lua_map("table\tlua_name\n", "l").unwrap_err().contains("no column"));
    }

    #[test]
    fn flat_decomp_function_lines() {
        let t = "# Saboteur ALL export: 2 functions\n=====\n==== FUN_00401000 @0x00401000  size=129  callers=[] ====\nint x;\n==== ___delayLoadHelper2@8 @0x00db2d6f  size=573  callers=[0x00db27f8(FUN_00db27f0)] ====\n";
        let f = read_flat_decomp(t, "d").unwrap();
        assert_eq!(f.get(&0x00401000).map(String::as_str), Some("FUN_00401000"));
        assert_eq!(f.get(&0x00db2d6f).map(String::as_str), Some("___delayLoadHelper2@8"));
        assert!(read_flat_decomp("# Saboteur ALL export: 3 functions\n", "d").unwrap_err().contains("says 3"));
        assert!(read_flat_decomp("==== A @0x1  size=1 ====\n", "d").unwrap_err().contains("no '# Saboteur"));
    }
}
