//! Lua 5.1 bytecode in the dialect the game's VM loads.
//!
//! Every one of the 321 chunks in retail `LuaScripts.luap` starts with the 12-byte header
//! [`LUAQ_HEADER`]: LuaQ 5.1, official format, little-endian, `sizeof(int)`, `sizeof(size_t)`,
//! `sizeof(Instruction)` and `sizeof(lua_Number)` all 4, non-integral — a `float` `lua_Number`
//! (`docs/formats/lua_scripts.md`). That is byte-for-byte the dialect `mercs2_luac` emits
//! (`MERCS2_LUAQ_HEADER`), and recompiling the 321 decompiled sources with it reproduces retail's
//! code, constants and prototype shape in 7,992 of 7,993 prototypes
//! (`docs/tools/mercs2_port_survey.md`, Tier 1). Compilation is therefore `mercs2_luac`'s, behind a
//! check of this game's header.

/// The chunk header of every retail Saboteur Lua chunk.
pub const LUAQ_HEADER: [u8; 12] = [0x1b, 0x4c, 0x75, 0x61, 0x51, 0x00, 0x01, 0x04, 0x04, 0x04, 0x04, 0x00];

/// Compile Lua 5.1 `source` to a bytecode chunk the game loads. `chunk_name` is stored as the
/// chunk's source name (debug info, error messages); the retail chunks use
/// `@D:\projects\WildStar\pov\BinCommon\Scripts\<path>.lua`.
///
/// Fails on a syntax error (with Lua's message) and on output whose header is not [`LUAQ_HEADER`].
pub fn compile(source: &str, chunk_name: &str) -> Result<Vec<u8>, String> {
    let chunk = mercs2_luac::compile(source, chunk_name).map_err(|e| format!("{chunk_name}: {e}"))?;
    check_header(&chunk).map_err(|e| format!("{chunk_name}: {e}"))?;
    Ok(chunk)
}

/// Ok when `chunk` starts with [`LUAQ_HEADER`].
pub fn check_header(chunk: &[u8]) -> Result<(), String> {
    match chunk.get(..LUAQ_HEADER.len()) {
        Some(h) if h == LUAQ_HEADER => Ok(()),
        Some(h) => Err(format!("chunk header {h:02x?} is not the game's {LUAQ_HEADER:02x?}")),
        None => Err(format!("chunk is {} bytes, shorter than the 12-byte header", chunk.len())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_header_is_mercs2_luacs_header() {
        assert_eq!(LUAQ_HEADER, mercs2_luac::MERCS2_LUAQ_HEADER);
    }

    #[test]
    fn compiles_with_the_game_header_and_loads_back() {
        let chunk = compile("local t = {1.5, 'x'}\nreturn t[1] * 2\n", "@test.lua").unwrap();
        assert_eq!(&chunk[..12], &LUAQ_HEADER);
        mercs2_luac::check_loads(&chunk).unwrap();
    }

    #[test]
    fn a_syntax_error_names_the_chunk() {
        let e = compile("return return\n", "@bad.lua").unwrap_err();
        assert!(e.starts_with("@bad.lua: "), "{e}");
    }

    #[test]
    fn a_foreign_header_is_rejected() {
        let mut stock = LUAQ_HEADER.to_vec();
        stock[10] = 8; // sizeof(lua_Number) = 8: stock double-precision Lua
        assert!(check_header(&stock).unwrap_err().contains("is not the game's"));
        assert!(check_header(b"\x1bLua").unwrap_err().contains("shorter"));
    }

    /// The decompiled retail sources compile in this dialect.
    #[test]
    fn a_decompiled_retail_script_compiles() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/saboteur-luacd/src/Experimental/AttackAction.lua");
        let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let chunk = compile(&src, "@D:\\projects\\WildStar\\pov\\BinCommon\\Scripts\\Experimental\\AttackAction.lua").unwrap();
        mercs2_luac::check_loads(&chunk).unwrap();
    }
}
