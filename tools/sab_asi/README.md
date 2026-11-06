# sab_asi — in-process engine SDK for The Saboteur

A 32-bit DLL you inject into `Saboteur.exe`. It gives three live seams into the engine, all running on
the game's own threads at full speed — **no debugger, no breakpoints, no process freeze**, so it can't
trigger the "resume after a full-process pause" crash that a debugger read does.

1. **Dynamic hooks** (MinHook detours) that read engine state and append it to `sab_devlog.txt` next to
   the exe. Shipped hook: the human body-setup at `0x518490`, logging `[ecx+0x60]` (the combined-LOD
   model handle) plus the neighbouring blueprint / LOD-slot fields.
2. A **`Dev.*` Lua binding surface**: our own C functions registered into the live `lua_State` by
   piggy-backing on the engine's own table-publish routine (`0x6f8a90`). Callable from the game console
   or any script. Shipped: `Dev.Mark()`, `Dev.DumpNextBodySetup()`, `Dev.Log(text)`.
3. A **Lua console**: run your own Lua inside the game from files next to the exe (see below).

All engine addresses (retail GOG `Saboteur.exe`, imagebase `0x400000`, no ASLR) live in one place:
[`src/lib.rs` → `mod addrs`](src/lib.rs). A patched exe = update that module and `EXPECTED_CODE`.

**Build check.** Before installing anything, the DLL compares the first 8 bytes of every engine
function it hooks or calls (`EXPECTED_CODE` in `src/lib.rs`) with the retail GOG exe
(sha256 `628cdbb6…68e4ef`). When any differ it installs nothing and logs
`INSTALL FAILED: unsupported Saboteur.exe …` naming every site that differs. Supported and verified
against the GOG exe only. The Steam exe is untested: its `.text` is SteamStub-encrypted on disk and
decrypted in memory at start-up, so what the check reads there depends on when it runs.

## Build

```
cargo build --release           # target i686-pc-windows-msvc is pinned in .cargo/config.toml
```
One-time: `rustup target add i686-pc-windows-msvc`. Output: `target/i686-pc-windows-msvc/release/sab_asi.dll`.

## Inject

**Ultimate ASI Loader** (recommended):
1. Drop Ultimate ASI Loader in the game folder as `dinput8.dll` (the game loads `dinput8` from its own
   dir before SysWOW64 — confirmed; it is not a KnownDLL).
2. Copy `sab_asi.dll` → the game folder as **`sab_asi.asi`**.
3. Launch. The loader loads every `*.asi` at startup — early enough to hook the per-level VM publish.

**DXwrapper** works too (proxy `d3d9.dll`); point its plugin/ASI loading at `sab_asi.asi`.

## Use

- **Passive:** launch, reach gameplay, **swap a disguise** (rebuilds the player body). Watch
  `sab_devlog.txt` for `[bodysetup] this=… +0x60=…`. Do it somewhere quiet so the hit is unambiguously
  the player.
- **Targeted:** open the game console and call `Dev.DumpNextBodySetup()`, then swap the disguise — the
  next body-setup logs the full struct window (`+0x60`, `+0x78`, `+0xa4/a8/ac`) as `[bodysetup*]`.

## Lua console

No overlay: code comes from files next to the exe, output goes to `sab_devlog.txt`.

- **F9** (game window focused) runs `sab_run.lua`.
- **Saving `sab_cmd.lua`** runs it (polled every 100 ms; the version present at startup is not run),
  so an outside editor or script can drive the game.
- `print(...)` inside a chunk goes to the log (a one-line prelude rebinds it to `Dev.Log`, so error
  line numbers are unchanged); return values are logged as `[console] => …`; errors as
  `[console] error <status>: <message>`.

The VM is single-threaded, so chunks are queued and run at the top of the engine's next `lua_pcall`
(`0x408310`, hooked), on the `L` that call was given: `luaL_loadstring` (`0x15fe1a0`), the original
`lua_pcall(L, 0, LUA_MULTRET, 0)`, then `lua_settop` (`0x4011e0`) back to the entry height. This is
the seam BodyDrag runs in-game on the GOG exe (see Credits); this repository has not run it yet.

## Interpreting `+0x60`

The log prints the raw 32-bit value. If it's a heap-looking pointer (`0x0C……`/`0x1……`), it points at a
model object — add a follow-up read of its name field. If it's a scattered 32-bit value, it's a
`pandemic_hash` — resolve it against the asset name tables (`pandemic_hash` is in `sab_workshop/pack.rs`).
That resolved name is the combined-LOD WSModel to override / disable for the transparency fix.

## Status / next

- Type-checks and lints clean for 32-bit Windows (`cargo clippy --release --target
  i686-pc-windows-gnu -- -D warnings`, 2026-11-05). The release target is `i686-pc-windows-msvc`; on the
  Mac the i686 MinGW link fails (`_Unwind_Resume` undefined), so the DLL has not been linked there.
- **Not yet run in-process from this repository.** BodyDrag, built on this crate, runs in-game on the
  GOG exe and every build of it hooks `lua_pcall` (`0x408310`) — evidence the console seam works, not a
  run of this build. It hooks the binding publish (`0x6f8a90`) only in its `dev` build, so its release
  is no evidence for `Dev.*` registration.
  First run = confirm the `hooks installed` and `[lua] Dev.* registered` lines, then `Dev.Log("hi")`
  from `sab_cmd.lua`.
- Grow `Dev.*`: `Dev.PlayerModel()`, `Dev.OverrideCombinedLOD(hash)` to test the fix live without
  repacking assets.

## Credits

The build check, the Lua console, `Dev.Log` and the `lua_settop` / `lua_gettop` / `lua_tolstring`
addresses are back-ported from [BodyDrag](https://github.com/rr9889/BodyDrag) by rr9889 (MIT), which is
built on this crate; every address was re-read from the GOG exe before use. Licence text:
[`NOTICE`](NOTICE).
