# sab_tools — The Saboteur command-line tools

One binary, one subcommand family per format, each a thin layer over [`sab_formats`](../sab_formats).
It is the home the format-consolidation plan names for every user-facing CLI
([`docs/tools/format_consolidation.md`](../../docs/tools/format_consolidation.md)); the older single-tool
crates move in as their replacements reproduce their goldens.

Every failure exits non-zero with a message naming what failed. Run with no arguments for usage.

## Build

```
ASDF_RUST_VERSION=1.94.1 cargo build --release --manifest-path tools/sab_tools/Cargo.toml
```

## `lua compile`

```
sab_tools lua compile <in.lua> <out> [--chunk-name <name>]
```

Compiles Lua 5.1 source to a bytecode chunk in the game's dialect (`sab_formats::luac`, over
`mercs2_luac`): header `1b 4c 75 61 51 00 01 04 04 04 04 00`, the one on all 321 retail
`LuaScripts.luap` chunks. `--chunk-name` sets the chunk's source name (debug info and error
messages); the default is `@<in file name>`; the retail chunks use
`@D:\projects\WildStar\pov\BinCommon\Scripts\<path>.lua`. The output is read back and compared before
the command reports success.

The engine loads loose scripts from a script folder by the **`.lua`** extension only (never `.luac`),
so a compiled chunk dropped into e.g. `DLC/01/Scripts` keeps a `.lua` name —
[`docs/formats/lua_scripts.md`](../../docs/formats/lua_scripts.md), "Loose scripts in a folder".
