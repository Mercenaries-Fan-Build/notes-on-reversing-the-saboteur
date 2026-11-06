# Ghidra: full-binary decompile export

`DecompileSaboteur.java` decompiles every non-thunk function in `Saboteur.exe` to one text file,
`saboteur_all_functions_decomp.txt` (~52 MB, gitignored), in the directory given as its script argument
— conventionally `output/_ghidra_saboteur/` in this checkout. ⚠️ Older notes cite a copy in the sibling
repo at `C:/Users/Shadow/Desktop/notes-on-the-released-game/output/_ghidra_saboteur/`; on a machine
where you have regenerated it here, grep this repo's `output/` instead. Because the retail
exe is unpacked and RTTI-rich, Ghidra's auto-analysis recovers thousands of class/function names, so the
export comes out substantially pre-named.

## Prereqs
- Ghidra 12.x + a JDK 21 (Temurin used originally).
- The **GOG** `Saboteur.exe` (1.3 hotfix 22140, sha256
  `628cdbb64a5317fef66d3c2fe87ab063b0c659dfc92f5882b85828f90568e4ef`). The **Steam** exe will not do: it
  carries `.secu` + `.bind` (SteamStub) sections and an encrypted `.text`, and Ghidra recovers only
  ~1,250 functions from it. Without a Windows machine, pull the exe out of the GOG installer with
  `innoextract --include Saboteur.exe --language en-US -d <dir> setup_the_saboteur_1.3_hotfix_(22140).exe`.

## Run (headless)
The output directory is the script's one required argument; it fails if it is missing.
```
analyzeHeadless <projectDir> SaboteurGOG \
  -import <path>/Saboteur.exe \
  -scriptPath tools/ghidra \
  -postScript DecompileSaboteur.java <checkout>/output/_ghidra_saboteur \
  -analysisTimeoutPerFile 5400 -max-cpu 6
```
Import + auto-analyze + the post-script export run in one pass (~30–90 min).

**macOS (Homebrew Ghidra + asdf Java):** `analyzeHeadless` is not on `PATH`; it is at
`$(brew --prefix)/Cellar/ghidra/<version>/libexec/support/analyzeHeadless`. Ghidra's launcher calls the
`java` shim, so with asdf and no `.tool-versions` you must set all three of
`ASDF_JAVA_VERSION=<temurin-21 version>`, `JAVA_HOME=$(asdf where java <version>)` and
`PATH="$JAVA_HOME/bin:$PATH"` — otherwise it prints "Unable to prompt user for JDK path, no TTY" and
**still exits 0**. Always check the log and the output header, not the exit code.

## Output
- `# Saboteur ALL export: <N> functions` header, then per-function blocks:
  `==== <name> @0xADDR  size=N  callers=[...] ====` followed by the decompiled C.
- First run (2026-10-11, Ghidra 12.1.4, GOG exe above): 36,935 functions, 1 decomp failure, 0 exceptions —
  identical counts to the original Windows export.
- Last run (2026-11-05, from the saved project after the seeding below): **38,031 functions**, 1 decomp
  failure, 0 exceptions. Docs citing "36,935 functions" predate it.

Grep this file as the engine oracle (it's authoritative — the exe is unpacked). It is intentionally
gitignored (too large); regenerate locally.

# Seeding functions analysis missed, and the corpus export

Auto-analysis left 1,105 of the VAs our maps name without a function: 931 of the 1,414
`data/symbol_map/pc_symbol_map.tsv` VAs and 174 of the 898 `data/lua_registration_map.tsv`
`impl_va`s were not in the flat decomp of 2026-10-11. The steps below seed them into the saved
project `output/_ghidra_project/SaboteurGOG` (the GOG exe; `SaboteurPC` beside it is not used),
regenerate the flat decomp, and write the corpus export pair `tools/corpus_mcp` indexes.

Scripts:
- `CreateFunctions.java <seeds.tsv> <out.tsv>` — creates a function at every `va` of the seed list.
  Each seed ends `created`, `existing` (a function already starts there) or `refused` with the
  reason (inside a function that existed before the run, inside an instruction or data, nothing to
  disassemble, Ghidra created none); the out TSV has one row per seed. An unreadable or malformed
  seed list stops it before anything changes. On a `-readOnly` program it is a dry run.
- `AnalyzeChanges.java` — auto-analyses what the earlier scripts of the run changed.
- `ExportFunctions.java <imageId> <sha256> <outFile> <ordinalTable>` — every non-external function
  (thunks included) as JSON Lines: names, block, size, thunk target, callers, call list, decompile.
  It decompiles in parallel; the thread count is the required `-Dcpu.core.override=<n>`.
- `CallList.java` — the call list and thunk targets (x86 PE only), shared by `ExportFunctions.java`
  and `GhidraBridge.java`.
- `GhidraBridge.java` — the live query server `tools/corpus_mcp/src/ghidra_bridge.js` starts per
  image (`tools/corpus_mcp/README.md`, "Ghidra bridge").
- `pe_import_ordinals.tsv` — the export names of the 27 imports `Saboteur.exe` takes by ordinal
  (23 `WS2_32.DLL`, 4 `XINPUT1_3.DLL`), which Ghidra labels `Ordinal_<n>`. Written by
  `sab_probe pe-ordinals` from the export directories of the Wine builtin DLLs in the Wine prefix
  (`ws2_32.dll` sha256 `f7fe6f01…`, `xinput1_3.dll` `22b7cec3…`, both "Wine builtin DLL"; the same
  files the Mercenaries 2 table was read from).

Run (the env trio as in "macOS" above; `$R` = the checkout, `$GOG` = the GOG exe):
```
# 1. the seed list, checked against data/ghidra_images.tsv's sha256
sab_probe ghidra-seeds "$GOG" data/ghidra_images.tsv output/_ghidra_saboteur/saboteur_all_functions_decomp.txt \
  data/symbol_map/pc_symbol_map.tsv data/lua_registration_map.tsv > output/_ghidra_seeds/pc-gog.seeds.tsv
# 2. create + analyse (writable; the run saves the project)
analyzeHeadless $R/output/_ghidra_project SaboteurGOG -process Saboteur.exe -noanalysis -scriptPath $R/tools/ghidra \
  -postScript CreateFunctions.java $R/output/_ghidra_seeds/pc-gog.seeds.tsv $R/output/_ghidra_seeds/pc-gog.create_functions.tsv \
  -postScript AnalyzeChanges.java
# 3. export + flat decomp (read-only)
GHIDRA_HEADLESS_MAXMEM=32G GHIDRA_HEADLESS_JAVA_OPTIONS="-Dcpu.core.override=16" \
analyzeHeadless $R/output/_ghidra_project SaboteurGOG -process Saboteur.exe -readOnly -noanalysis -scriptPath $R/tools/ghidra \
  -postScript ExportFunctions.java pc-gog <sha256> <scratch>/pc-gog.functions.jsonl $R/tools/ghidra/pe_import_ordinals.tsv \
  -postScript DecompileSaboteur.java $R/output/_ghidra_saboteur
# 4. annotate, then move both files into output/_ghidra_exports/ together
sab_probe ghidra-annotate <scratch>/pc-gog.functions.jsonl data/ghidra_images.tsv data/symbol_map/pc_symbol_map.tsv \
  data/lua_registration_map.tsv output/_ghidra_seeds/pc-gog.create_functions.tsv > <scratch>/pc-gog.annotate.jsonl
```
The ordinal table is regenerated with
`sab_probe pe-ordinals "$GOG" <prefix>/drive_c/windows/syswow64/ws2_32.dll <prefix>/drive_c/windows/syswow64/xinput1_3.dll > tools/ghidra/pe_import_ordinals.tsv`.
Once seeded, step 1 on the new flat decomp lists only the 20 seeds that are thunks (the flat decomp
skips thunks; CreateFunctions reports them `existing`). The seed list, the CreateFunctions TSV and
the run logs of 2026-11-05 are in `output/_ghidra_seeds/` (gitignored).

Last run (2026-11-05, Ghidra 12.1.4). Every count is PROVEN by the run's log or output file (logs in
`output/_ghidra_seeds/`), except the 1,085 + 11 split, which is arithmetic over them (closed by the
export's 2,059 thunks = 2,058 before + the one `E9` seed):
- **Before** (read-only check of the saved project): 39,282 functions = 289 external + 2,058 thunks
  + 36,935 others (the flat decomp's count). Of the 1,105 seeds, 19 had a function — all thunks
  (19 of the 20 `E9 rel32` seeds, all Lua `impl_va`s) — and 1,086 lay in no function at all: Ghidra
  had never created them (PROVEN, `getFunctionAt` / `getFunctionContaining`).
- **CreateFunctions**: 1,105 seeds, created 1,086 (0 splitting), existing 19, refused 0,
  disassembled 30. **AnalyzeChanges**: Stack, Call-Fixup, x86 Function Callee Purge, … over the
  changed addresses in 1 s; functions 40,368 → 40,379.
- **ExportFunctions**: 40,090 functions (40,379 − 289 external), 40,089 decompiled, 1 failed, 81 s on
  16 threads.
- **DecompileSaboteur**: 38,031 non-thunk functions (36,935 + 1,096: the 1,085 non-thunk seeds and
  11 functions AnalyzeChanges found), 1 decomp failure.
- **Coverage** (`ghidra-seeds` on the new flat decomp): symbol map 1,413 of 1,414 VAs in the flat
  decomp (was 483), Lua `impl_va` 879 of 898 (was 724). The 1 + 19 left are `E9 rel32` thunks —
  thunk functions, in the export, skipped by the flat file; every one jumps to a flat-decomp
  function. The 19 Lua ones are `Train.*` bindings, 17 of them jumping into `.secu`
  (0x01625d80…0x01628770).
- **ghidra-annotate**: all 1,414 symbol-map VAs and all 898 Lua `impl_va`s are function entries of
  the export, so no map VA was refused or left over.

# The 2008 Xbox 360 prototype binaries

The prototype's `Bin360/` ships two raw PowerPC PEs with linker maps — `WildStar_d.exe` (debug, PE
timestamp 2008-05-07) and `WildStar_p.exe` (profile, 2008-05-20) — plus `.xex` wrappers. They load
different asset revisions: `WildStar_p` (and `Saboteur.xex`, `WildStar_p-org.xex`) reads `SBL4` packs and
`MSH4` meshes, the revision the shipped data uses; `WildStar_d` reads `SBL6` / `MSH0`
(`sab_probe proto2008-binaries`). **Grep the `WildStar_p` export for 2008 format questions.**

Scripts (all take their paths as script arguments and fail without them):
- `PrepWildStarPreAnalysis.java` (pre-script, no args) — disables the crashing PDB analyzer and creates a
  function at every `.pdata` entry (Xbox 360 `.pdata` holds full big-endian VAs).
- `ApplyMapSymbolsWildStar.java <map>` — names functions from the linker map's "Publics by Value".
- `DecompileWildStar.java <out file>` — the full export, same format as `DecompileSaboteur.java`, with the
  decompiler's unreachable-block elimination **off**: with it on, a value read through `PblFile`'s virtual
  read into a stack local folds to its initial value and the branch testing it disappears (all of
  `ReadMesh` and `LoadBlock`'s `SBL4` check in `WildStar_p`).
- `ExportListing.java <out file> <name|0xaddr>…` — disassembly of the named functions, with the symbols
  each instruction references. Even with elimination off, `WildStar_p`'s inlined `PblFile` reads leave
  constant-folded conditions; read the field order off the listing.

Prereq: the GhidraXenon extension (`PowerPC:BE:64:Xenon`, VMX128), loaded from a settings directory so
the Ghidra install is untouched — unzip the extension into
`<out>/ghidra_settings/<user>-ghidra/ghidra_12.1.4_PUBLIC/Extensions/` and pass
`-Dapplication.settingsdir=<out>/ghidra_settings` in `GHIDRA_HEADLESS_JAVA_OPTIONS`.

```
analyzeHeadless <out>/proj WildStarP -import <Bin360>/WildStar_p.exe \
  -processor PowerPC:BE:64:Xenon -cspec default -scriptPath tools/ghidra \
  -preScript PrepWildStarPreAnalysis.java \
  -postScript ApplyMapSymbolsWildStar.java <Bin360>/WildStar_p.map \
  -postScript DecompileWildStar.java <out>/wildstar_p_all_functions_decomp.txt -max-cpu 8
```
Re-export from the saved project without re-analysing:
`analyzeHeadless <out>/proj WildStarP -process WildStar_p.exe -noanalysis -readOnly -scriptPath tools/ghidra -postScript DecompileWildStar.java <out file>`.

Last runs (2026-10-17, Ghidra 12.1.4, macOS): `WildStar_d.exe` 79,330 functions, 137 unnamed, 1 decomp
failure; `WildStar_p.exe` 31,788 functions, 103 unnamed, 0 failures. Check the log, the header line and
these counts, not the exit code.
