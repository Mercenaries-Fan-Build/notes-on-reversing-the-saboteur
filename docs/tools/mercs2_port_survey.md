# Mercenaries 2 tooling → The Saboteur: port survey

**Surveyed 2026-11-05** against Mercs 2 `mercenaries-game` (crates repo `tools/wad_simulator`, its own git
repo) and this repo at `a65d760`. It answers one question: of the tooling built for Mercs 2 since this
project last pulled from it, what can The Saboteur use, as **code** (the bytes or behaviour are proven
the same) or as an **idea** (a sibling, re-derived from the Saboteur exe/data per
[`lineage_and_divergence.md`](../lineage_and_divergence.md))?

Baselines: the last ports were the workshop export bundle (`e0f1978`, 2026-07-26) and the AP0L splice /
`anim_patch_saboteur` (`7bda3d7`, 2026-09-14). Since 2026-07 the Mercs 2 side added the whole
quartermaster/Shipment family (first commit 2026-07-25), the m2-sdk runtime + lua-bridge, the profiler,
`mercs2_exemap`, `mercs2_bink`, `mercs2_gfx`, and ~513 workshop commits.

Grades: **PROVEN** = checked on 2026-11-05 by a throwaway probe or a decomp/byte read, with the recipe
under Method; re-run it as a `sab_probe` bin before citing the number elsewhere. **INFERRED** = reasoned
from code, not run. **SPECULATIVE**. All Saboteur VAs are in the **GOG** exe (sha256 `628cdbb6…`).

## Method

Five read-only passes, split by bucket (mod pipeline; live runtime; direct-code candidates; RE
infrastructure; workshop + generic format code). Byte checks and decode tests ran in throwaway Rust
crates outside the repo that path-depend on the Mercs 2 crates. **They are not kept.** The recipe for
each number follows.

Absence claims ("no tool does X") were re-checked with `/usr/bin/grep`. In the Claude Code shell,
`grep` is a wrapper function, and it silently returned nothing on at least one file.

- **LuaQ header.** Every `1B 4C 75 61 51` offset in retail `LuaScripts.luap`; `xxd -l 12` at each;
  count the distinct values. One value across all 321.
- **Lua round-trip and recompile.**
  - Round-trip: `mercs2_luac::check_loads` on each retail chunk, then `luaL_loadbuffer` +
    `lua_dump`, then byte-compare.
  - Recompile: `mercs2_luac::compile` on each `docs/saboteur-luacd/src` file with the retail chunk
    name. Compare the prototype tree (code, constants, shape, locals, upvalues) with retail,
    ignoring line info.
- **Bink.**
  - Parse the `BIKi` header plus audio track table of each `Bink/*.bik`.
  - Decode with `mercs2_bink`. Compare yuv420p SHA-256 with
    `ffmpeg -i X -f rawvideo -pix_fmt yuv420p`, and s16 audio sample-by-sample.
- **GFx.**
  - Scan retail megapacks for `CFX`/`GFX`/`FWS`/`CWS` signatures with plausible lengths.
  - Parse with `mercs2_formats::gfx`, count tag types (DoABC = 82, DoAction = 12).
  - Run `mercs2_gfx` `Player::new` + 30 × `advance`/`draw`.
- **Exe comparison.** A PE section-table reader over both exes. Byte-equal count per section; the
  equality rate compared with chance gives the encryption verdict.
- **Missing decomp functions.**
  - Each VA from `data/symbol_map/pc_symbol_map.tsv` and the Lua registration map is looked up
    against the decomp's function-entry list.
  - Absent VAs are classified by the bytes at `VA - 0x400E00` in the GOG exe.
- **Coverage join.** The union of decomp functions named by any of: `FUN_` tokens under `docs/`,
  symbol-map VAs, Lua `impl_va`, and Ghidra-assigned names (minus `caseD_`/`switchD` labels).
- **Lua seam VAs.** Decomp bodies plus r2 disassembly of the GOG exe at the call sites named in the
  text.

### Where this disagrees with `lineage_and_divergence.md`

Not edited there yet. Each row below rests on one throwaway probe, so it should be re-run before the
lineage doc changes.

- **UI row.** It says to assume no GFx detail transfers. The retail movies found are CFX **v8**, the
  same version byte as Mercs 2, and AS2-only; `mercs2_formats::gfx` parses all 64 found.
- **Bink.** Absent from the lineage doc. Both games ship `BIKi`; `binkw32` is 1.9a in Mercs 2 and 1.9n
  in Saboteur.
- **SHARED Lua row.** Strengthened: the header bytes are identical (`…04 04 04 04 00`, float
  `lua_Number`), and the round-trip and recompile results above back it up.

## Excluded up front (AGENTS.md "not carried over")

- **Reimplementation crates.** `mercs2_core`, `_engine`, `_game`, `_ai`, `_combat`, `_vehicle`,
  `_physics`, `_anim`, `_audio`, `_ui`, `_net`, `_player`, `_population`, `_water`, `_decal`, `_jobs`,
  `_faction`, `_destruction`, `_script`, `_autoplay`. Reimplementation is not a goal here.
- **SecuROM.** `securom_unwrap`, `src/mercs2-securom-bypass`, and the SecuROM-workaround parts of
  `pmc_blackbox`/`freecam`. Saboteur has no DRM.
- **FFCS/WAD machinery.** `wad_builder`'s WAD code, `mercs2_smuggler`, `ucfx_byteswap`, `dlc_port`,
  `ps3_dlc_crypt`, `densify`. Saboteur uses megapacks plus the patch layer instead.
- **The ~300 Python scripts.** Rust-only rule; most have Rust successors in `mercs2_probe`.

## Tier 1: usable as code (proven on Saboteur data)

| Mercs 2 | What it gives Saboteur | Evidence | Grade |
|---|---|---|---|
| `mercs2_luac` | Compile Lua to Saboteur's bytecode dialect | All 321 chunks in retail `LuaScripts.luap` have header `1b4c7561 51 00 01 04 04 04 04 00`, identical to `MERCS2_LUAQ_HEADER` (`mercs2_luac/src/lib.rs:40-49`). The Mercs 2 VM loads all 321 and re-dumps each byte-identically. Recompiling the 321 decompiled sources (`docs/saboteur-luacd/src`) matches retail in code, constants and prototype shape for 7,992 of 7,993 prototypes; only line info differs, which the decompiler loses. One unexplained JMP offset, in `Missions/Paris_1_Mission_1B.lua`. Saboteur's exe identifies its Lua as `Lua 5.1 … 1994-2006`, Mercs 2's as 5.1.2; the recompile is the opcode-compatibility evidence. **In game (2026-11-05):** a chunk compiled with it ran from `DLC/01/Scripts` on the GOG exe ([`lua_scripts.md`](../formats/lua_scripts.md#in-game-check-2026-11-05)). Ported as `sab_formats::luac` + `sab_tools lua compile`. | PROVEN, offline and in game |
| `mercs2_bink` | Decode all 12 retail movies (`BIKi`, 1280×720, DCT stereo audio) | First 60 frames of all 12 decode. Three movies fully decoded to yuv420p have SHA-256 equal to ffmpeg's. Audio is off from ffmpeg by up to 605 (s16) inside the 256-sample crossfade only (vs ≤1 on Mercs 2 movies). Saboteur ships `binkw32` 1.9n; the crate spec was read from 1.9a. | Video PROVEN; audio PROVEN close but not exact |
| `mercs2_formats::texture_encode` (published 5.0) | BC1/BC3 encode plus box-filter mip chain, for writing DTEX | Public `encode_bc1`/`encode_bc3`/`box_down`/`mip_chain`. Skip `mip_count`, `ucfx_texture` and `build_dxt5nm_container` (Mercs 2 facts). Saboteur has no encoder today. | PROVEN API; not run on Saboteur |
| lua-bridge wire protocol + `mercs2_bridge` client | `<<<RUN>>>`/`<<<END>>>` TCP REPL client; the protocol is pure TCP | The client has no game addresses. The server side is Tier 2. | INFERRED |
| `mercs2_profd` + Tracy client + D3D9 Present hook | Profile capture service, engine-agnostic | profd has no game addresses. Zones need Saboteur sites (Tier 2). | INFERRED |

Not a port, kept as-is: `sab_formats::pixels` (BC1–5 plus uncompressed, clips partial blocks) is
**more complete** than `mercs2_formats`' BC1/BC3 decoder. Keep it. Likewise `sab_formats::hash`
(sign-extends, engine-faithful) over `pandemic_hash_m2`.

## Tier 2: ideas with a proven Saboteur seam

### Live Lua bridge in `sab_asi` (m2-sdk model)

The Saboteur seam, found statically in the GOG exe (PROVEN unless noted):

- **One `lua_State`.** `lua_newstate` is `FUN_00404680`. It is called only from `FUN_01639500`,
  which then runs `luaL_openlibs` (`FUN_00404840`).
- **Standard libraries.** The lualibs table at `0x010a29c8` opens base, package, table, io, os,
  string, math and **debug**, so `debug.traceback` is available as a pcall handler.
- **C API, cdecl, checked at call sites:**
  - `luaL_loadstring` `0x015fe1a0`
  - `lua_pcall` `0x00408310`
  - `luaL_openlib` `0x015fd2d0`
- **Per-frame tick.** `FUN_006fb2c0` (fastcall, ecx = manager) is called from `0x0043a16d`,
  `0x0043a681` and `0x0043ca78`.
  - Read `L` fresh each tick as `**(manager+0x124)`, because a reload builds a new VM.
  - That the tick runs on the same thread as Init is INFERRED.
- **Binding publish.** `FUN_006f8a90`, called from Init `FUN_006faad0` at `0x006fab46`.
- **`print` is silenced.** Init sets `_G.print` to `0x006f8220` (`xor eax,eax; ret`).
- **Lua error sink.** `FUN_016390b0` calls through the pointer at `.data:0x011249d8`, which holds a
  bare `ret` (`0x006f69b0`). Swapping that pointer captures every Lua error with no code patch.

Gap at survey time: `sab_asi` had 2 hooks and hardcoded VAs (`lib.rs:30-50`), no tick, no exec and no
signature resolution. Effort M.

**Update, same day:** [BodyDrag](https://github.com/rr9889/BodyDrag), a third-party mod built on
`sab_asi`, runs in-game on the GOG exe. It executes Lua at the **entry of `lua_pcall`** instead of at a
tick. Its console, build check and Lua helper addresses are now back-ported into `sab_asi` (see
[Community derivatives](#community-derivatives-third-party)). So the exec path exists without a tick
hook, and the m2-sdk-style tick is no longer needed for it.

### Mod packaging and merging (quartermaster family)

- **Multi-mod merge (`qm link` idea).** This is the most valuable pipeline port.
  - The engine loads one fixed filename per patch slot (`FUN_009f2df0`). Two mods that both ship
    `Global\patchdynamic0.megapack` overwrite each other.
  - `sab_pack patch` emits a single entry (`sab_pack/main.rs:244-262`).
  - `sab_formats::megapack::write(&[Item])` already takes many items (`megapack.rs:115`).
  - Grade: PROVEN; effort M.
- **Overlay-aware validation (`wad_simulator` idea).** `sab_validator` checks one archive at a time
  (README:89-95). The missing checks are, all re-derived from Saboteur:
  - **Patch over base.** Model the mount priority walk (`FUN_00e350d0`/`FUN_00e35140`).
  - **Dead override.** A patch `crc` that exists in no base pack.
  - **Duplicate `crc` within one pack.** `FUN_00e42740` uses `bsearch`, so which duplicate wins is
    unspecified (PROVEN).
  - **ALBS count vs `.map` record for X==0 packs.** Currently skipped as `unchecked`
    (`consume.rs:117`). That counts are keyed this way is PROVEN; the engine's behaviour on a
    mismatch is INFERRED.
  - **`patchmegaN` gap.** The mount loop stops at the first missing `patchmegaN` (`FUN_009f4320`), so
    `patchmega2` without `patchmega1` never mounts. INFERRED: the `%d` arguments are elided in the
    decomp.
  - **Mount-table cap of 10 packs** (`FUN_00e34f70`). The cap is PROVEN; that a modder can hit it is
    SPECULATIVE.
  - Effort L.
- **Shipment manifest layer.**
  - Separable as code: format dispatch, semver requires/conflicts, load plan, merge classes. Its
    `mercs2_formats` coupling is the hash (`manifest.rs:215`), `blast.rs` and `compat.rs:75`, and
    nothing in `discover`, `plan` or `names`.
  - The 47 contribution kinds (`manifest.rs:791-1532`) are Mercs 2 only; port them as ideas.
  - Lint rules with a Saboteur sibling: M0002/M0003/M0182 (already at parity in `sab_validator`),
    M0004, M0180, M0181/M0239, M0192, M0130, M0162/M0211.
  - Don't port M0001: Saboteur keeps LOD inside the mesh.
  - Effort M–L.
- **Minting new objects (`smuggler` idea).** X==0 ALBS counts live in `global.map`/`France.map`
  (`FUN_00659f20`, `FUN_00658870`). New assets need a map edit, not just a patch entry. Effort M.
- **Write-path self-check (`wad_builder` idea).** The library is already at byte-identity parity.
  The gap is that `sab_pack patch` doesn't re-verify its output and panics instead of erroring
  (`main.rs:216-219`). Effort S.

### RE infrastructure (`mercs2_exemap`, `mercs2_reassemble`)

- **Seed the missing functions and re-export (exemap `seeds`).** This is the strongest RE port.
  - 931 of 1,414 `pc_symbol_map.tsv` VAs and 174 of 898 Lua `impl_va` targets are absent from the
    decomp export.
  - 930 + 155 of them sit in gaps between exported functions with real code bytes there (e.g.
    `0x422260`); only 1 + 19 are `E9` thunks.
  - Absence and bytes are PROVEN; "Ghidra never created them" is INFERRED.
  - Effort S–M (a `tools/ghidra/` script plus a `sab_probe` seed list).
- **Exe catalogue (exemap `identify`).** PROVEN by section compare:
  - Steam and GOG share timestamp, section RVAs and data sections, but Steam's `.text` is
    SteamStub-encrypted (46,955 of 11,992,591 bytes equal) and Steam raw offsets sit 0x200 lower.
  - `VA - 0x400E00` holds for GOG only.
  - About 9 distinct images across the prototype drops; `Branches/WildStar-MS/Saboteur.exe` is XEX2
    with a PDB.
  - No tool identifies which exe it was handed (`game_paths.rs:20` only checks the file exists).
  - Effort S.
- **Attribution coverage (`reassemble` idea).** 3,171 of 36,935 decomp functions (8.6%) are
  attributed anywhere. That figure is the union of doc `FUN_` tokens, symbol-map hits, Lua
  `impl_va`, and Ghidra-named functions. Nothing ranks the remainder. Effort M, as `sab_probe
  decomp-coverage`.
- **Hash constants in code as name targets (exemap `hashsites` idea).** `sab_probe hash-names` takes
  its targets only from game data. Effort M.
- **Port the MSVC RTTI walk to Rust.** `tools/rtti_symbol_map.py` and `tools/xsym/*.py` are Python
  with hardcoded Windows paths; exemap's `rtti` module is the Rust model. Effort M.

### Load diagnostics (`loadprobe`)

The game writes no load log (PROVEN: every `.log`/`.txt` literal in the decomp is data;
`LoadedBlocks.txt`'s writer `FUN_009fef80` has no callers). A loadprobe port therefore first needs a
milestone emitter in `sab_asi`; the analyzer core can then be reused. Effort M.

## Tier 3: workshop features (`mercs2_workshop` → `sab_workshop`)

Format-independent, would work over Saboteur data via `sab_formats`:

- OBJ+MTL+PNG export (S)
- anims "hero picker", which ranks models by bone coverage (S)
- `--ui-state` capture, `run_headless` test frames, `--hash` (S–M)
- audio-bank browser + WAV/captions batch export (M; `sab_formats::wwise`/`pcm` exist)
- Lua script viewer (S; a Blueprint-style editor is L)
- a Live page once the bridge exists (L)

Blocked on unreversed Saboteur formats: Saves, FaceFX, fonts, VFX. Not portable: Shipment/publish
pages (WAD), Retarget/Fit benches (HIER).

The renderer is not shareable. `mercs2_workshop` draws through `mercs2_engine` (left-handed, bound to
Mercs 2 formats and ~20 `mercs2_*` crates). `sab_workshop` is on wgpu 0.20 / egui 0.28 against
Mercs 2's wgpu 30 / egui 0.37, and its Cargo.toml comment "mirrors the Mercs2 workshop" is stale.
INFERRED; no port attempted.

## Not worth porting

- **`windowed_mode_asi`.** Saboteur has a native `Windowed` config key (PROVEN).
- **`lua_enum_asi`.** `data/lua_bindings.txt` covers it, and a bridge `pairs(_G)` replaces it.
- **`runtime_trace`.** Python, tied to the Mercs 2 simulator.
- **`fidb`.** The vendored databases are gcc/libc/Qt; Saboteur is MSVC.
- **`freecam`.** Its input-hook workaround existed for SecuROM. A Saboteur freecam would be a new
  build; the camera is unmapped (SPECULATIVE).

## Community derivatives (third-party)

Mods by rr9889 built on this repository. Their claims are **third-party**: not re-run here unless noted.

- **[BodyDrag](https://github.com/rr9889/BodyDrag)** (MIT, 2026-10-28): body-dragging ASI, built on a copy
  of `sab_asi`. Its in-game screenshots are the first evidence that `sab_asi`'s `lua_pcall` (`0x408310`)
  seam runs in-process on the GOG exe. Every BodyDrag build hooks it; the binding publish (`0x6f8a90`) is
  hooked only in its `dev` build, so the release says nothing about that one.
  - **Back-ported (2026-11-05)** into `tools/sab_asi`: the build check, the Lua console, `Dev.Log`, and the
    `lua_settop` / `lua_gettop` / `lua_tolstring` addresses. Every address's first 8 bytes were re-read
    from the GOG exe; its MIT notice is in `tools/sab_asi/NOTICE`.
  - **Recorded only:** its camera, ragdoll and HUD addresses, in
    [`sab-engine-lua-seam/04` §8](../sab-engine-lua-seam/04-vm-lifecycle-and-script-objects.md#running-our-own-lua-the-lua_pcall-entry-seam).
  - **Not taken:** the mod itself, the camera log, the dev/release feature split (it relies on a
    crate-wide `allow(dead_code)`), the per-hook "disable on prologue mismatch" branches, and the
    channel logger.
- **[Sean-Outfit-Swap](https://github.com/rr9889/Sean-Outfit-Swap)** (MIT code, 2026-11-01): disguises wear
  the soldier's uniform.
  - Its `docs/MECHANISM.md` says a body part's model must be registered by its body setup's **own**
    bundle (5494/5494 in retail), traced through `WSHumanBlueprint::IsReady` `0x506fb0` → `0x515ef0` →
    `0x5192f0` → `FUN_00453070`. That is relevant to the Mattias port and to "minting new objects" above.
  - It credits `build/vendor/cp_addparts.rs` as copied from this repo's `tools/sab_poc`. No such file
    exists in this repository on any branch, so the command is the author's own work.
  - Its installer needs Python on the player's machine.

## Found along the way (defects, not ports)

- **Broken `corpus` MCP server config.** `.mcp.json` launched
  `../notes-on-the-released-game/tools/corpus_mcp/src/server.js`, which doesn't exist on the Mac.
  **Resolved 2026-11-05:** the tool is adopted into this repo as `tools/corpus_mcp` (Node, the one
  sanctioned non-Rust tool) and retargeted at this repo; see its README.
- **`retail_dir` was the Steam install**, while the AGENTS.md file-offset rule and `sab_asi`'s VAs are
  GOG-only. **Moved to the GOG install 2026-11-05**; the GOG/Steam data differences are recorded in
  [`format_consolidation.md`](format_consolidation.md) (Stage 2).
- **Rule violations in existing tools:**
  - `tools/sab_tools` does not exist yet, though AGENTS.md names it.
  - `anim_patch_saboteur` and `sab_gametext` are CLIs inside `sab_formats/src/bin`.
  - `sab_workshop` carries private `dtex`/`pack`/`havok`(AP0L)/`wsao` parsers, each behind
    `#![allow(dead_code)]`. Its BC decoder silently `continue`s on short blocks.
  - `sab_asi` used `#[allow(dead_code)]` (`lib.rs:46,48`) and cached `L` (`lib.rs:181,187`), which went
    stale on a VM reload. **Fixed 2026-11-05** with the back-port: both constants are now used and the
    cache is gone.
- **Stale copy of `saboteur_audio` in the Mercs 2 repo.** `mercenaries-game/tools/saboteur_audio` is
  byte-identical to this repo's first commit (`f213bc1`), so it still has the `0x28` table-offset bug
  fixed here in `d325ee8`.
- **Doc correction for [`sab-engine-lua-seam/04`](../sab-engine-lua-seam/04-vm-lifecycle-and-script-objects.md).**
  "LuaUpdateFunction" is one of 67 identical class-name registrations (object-pool descriptor), not a
  profile bucket. INFERRED.
- **Dangling memory-note reference.** `anim_patch_saboteur.rs:44` cites a memory note
  `dlc-slot-mount-rules` that is not in `memory/`.

## Needs check (exact checks)

1. **In-game Lua acceptance.** **Done 2026-11-05** — a compiled chunk runs from `DLC/01/Scripts`, and the
   `.lua`/`.luac` selector flags are never written, so only `.lua` names load
   ([`lua_scripts.md`](../formats/lua_scripts.md#loose-scripts-in-a-folder--fun_006fa920--0x006fa920)).
   Still open: whether a chunk replacing a `.luap` script must keep the retail `@D:\projects\…` source
   name (`FUN_00706200` searches it for `\bincommon\scripts\`).
2. **Loose-file override of a luap script.** `FUN_006fa430` falls back to disk only when `param_9`
   is set; trace its callers.
3. **Bink audio exactness.** Compare against `binkw32` 1.9n output, not ffmpeg, before calling the
   crossfade delta a bug.
4. **`patchmegaN` priorities.** Disassemble the `FUN_009f4320` call sites `0x009f4a02..0x009f4b12`.
   Only patchdynamic0 = `0x18704` and patchpalettes0 = `0x186fa` are proven.
5. **ALBS count mismatch.** Patch one extra DTEX into an X==0 pack and run it under Wine, or trace
   the `obj+0x12C` count uses in `FUN_00658870`.
6. **GFx.** 38 unique CFX v8, AS2-only movies were found (64 total).
   - 31 of 38 run through `mercs2_gfx` for 30 frames; "run" means no error, not correct rendering.
   - Gaps: `DefineButton2`; AVM `0x9F`/`0x11`; `TextField.setImageSubstitutions`,
     `Object.exGammaLoaded`, `MovieClip.localToGlobal`.
   - Movies inside compressed sub-packs were not scanned.
7. **Steam `.text`.** Dump the decrypted section at runtime and compare it with GOG's, or declare the
   tooling GOG-only.
8. **Bridge preconditions.** `sab_asi` now runs chunks at `lua_pcall` entry, not at the
   `FUN_006fb2c0` tick, so the tick-entry checks no longer apply. What remains is to run it: confirm
   the `hooks installed` line, `[lua] Dev.* registered`, and a `Dev.Log` from `sab_cmd.lua` on the
   GOG exe.
