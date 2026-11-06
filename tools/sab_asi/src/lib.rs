//! sab_asi — an in-process engine SDK for The Saboteur (retail GOG `Saboteur.exe`).
//!
//! The game is a 32-bit process loaded at a fixed base `0x400000` (no ASLR — verified live), so every
//! engine VA below is absolute and callable/hookable directly. Three surfaces:
//!
//!   1. **Dynamic hooks** (MinHook detours) that read engine state and append it to `sab_devlog.txt`
//!      next to the exe. Runs at full engine speed on the game's own threads — no debugger, no pause,
//!      so it cannot trigger the "resume after a full-process freeze" crash a breakpoint does.
//!   2. A **`Dev.*` Lua binding surface**: we register our own C functions into the live `lua_State`
//!      by piggy-backing on the engine's own table-publish routine, so they're callable from the
//!      game console / any script — a permanent live-inspection seam.
//!   3. A **Lua console**: chunks from `sab_run.lua` (F9) and `sab_cmd.lua` (on save) run at the top of
//!      the engine's next `lua_pcall`, on the `lua_State` that call was given.
//!
//! Every engine function hooked or called is checked against the retail GOG bytes before anything is
//! installed (`EXPECTED_CODE`); on any other build nothing is installed and the log names the sites.
//!
//! Injection: build as a cdylib, rename to `sab_asi.asi`, and load it with Ultimate ASI Loader
//! (proxy `dinput8.dll`) or DXwrapper dropped in the game folder. See README.md.
//!
//! Engine facts are sourced from `docs/sab-engine-lua-seam/` and the Ghidra decomp; see `addrs`.

#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

use core::ffi::{c_char, c_int, c_void};
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// Engine virtual addresses. Imagebase `0x400000`, no ASLR (confirmed: the module list reports base
/// `0x400000` under the debugger, and the decomp's absolute call targets resolve 1:1). If a future
/// build/patch shifts these, only this module changes.
mod addrs {
    /// `__thiscall` human body-setup (`WSFxHumanBodySetup`). `ecx` = the setup object; `+0x60` is the
    /// combined-LOD model handle (`SetupCombinedLODModel`'s write target). 15 params total
    /// (`this` + 14 stack args) — the detour must forward all of them.
    pub const BODY_SETUP: usize = 0x0051_8490;

    /// `__thiscall(manager, undefined4* pL)` — runs once per level load; publishes the engine's 26 Lua
    /// namespace tables. `L == *pL` (it feeds `*pL` to `luaL_register`/`luaL_loadstring`/`lua_pcall`).
    /// We hook it to grab `L` and append our own table right after. (docs/sab-engine-lua-seam/00 §7.1)
    pub const REGISTER_BINDINGS: usize = 0x006f_8a90;

    /// stock `luaL_openlib(lua_State* L, const char* libname, const luaL_Reg* l, int nup)` — cdecl.
    /// Creates-or-reuses the global table and installs the entries. (00 §7.1)
    pub const LUAL_OPENLIB: usize = 0x015f_d2d0;

    /// cdecl `lua_pcall(L, nargs, nresults, errfunc)`; entry is `push ebp; jmp short` + int3 padding.
    /// Hooked: the console drains its queue at the top of each call.
    pub const LUA_PCALL: usize = 0x0040_8310;
    /// cdecl `luaL_loadstring(L, const char*)`; the thunk at `0x4041b0` jumps here.
    pub const LUAL_LOADSTRING: usize = 0x015f_e1a0;
    /// cdecl `lua_settop(L, idx)`: `jmp` into `.secu`; the target of the engine wrappers
    /// `0x6f6980` / `0x6f7290`.
    pub const LUA_SETTOP: usize = 0x0040_11e0;
    /// cdecl `lua_gettop(L)` = `(L->top - L->base) >> 3` (`L+0x08` top, `L+0x0c` base, 8-byte TValue).
    pub const LUA_GETTOP: usize = 0x0040_11d0;
    /// cdecl `lua_tolstring(L, idx, size_t* len)`; NULL for a value that is neither string nor number.
    pub const LUA_TOLSTRING: usize = 0x006a_c630;
}

/// First 8 bytes of every engine function this DLL hooks or calls, read from the retail GOG
/// `Saboteur.exe` (sha256 `628cdbb6…68e4ef`) at each VA's file offset (`.text`: VA − 0x400E00;
/// `.secu`: VA − 0x817600). On disk the Steam exe's `.text` is SteamStub-encrypted and differs at every
/// `.text` site here; its `.secu` is byte-identical to GOG's.
const EXPECTED_CODE: [(&str, usize, [u8; 8]); 8] = [
    ("body setup", addrs::BODY_SETUP, [0x55, 0x8b, 0xec, 0x83, 0xe4, 0xf0, 0x6a, 0xff]),
    ("Lua binding publish", addrs::REGISTER_BINDINGS, [0x53, 0x55, 0x56, 0x57, 0x8b, 0xf1, 0x33, 0xff]),
    ("luaL_openlib", addrs::LUAL_OPENLIB, [0x55, 0xeb, 0x13, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc]),
    ("lua_pcall", addrs::LUA_PCALL, [0x55, 0xeb, 0x13, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc]),
    ("luaL_loadstring", addrs::LUAL_LOADSTRING, [0x55, 0xeb, 0x10, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc]),
    ("lua_settop", addrs::LUA_SETTOP, [0xe9, 0x4b, 0xb3, 0x1f, 0x01, 0x90, 0xcc, 0xcc]),
    ("lua_gettop", addrs::LUA_GETTOP, [0x8b, 0x4c, 0x24, 0x04, 0x8b, 0x41, 0x08, 0x2b]),
    ("lua_tolstring", addrs::LUA_TOLSTRING, [0x53, 0x55, 0x8b, 0x6c, 0x24, 0x10, 0x56, 0x57]),
];

/// The sites whose code differs from `EXPECTED_CODE` (empty = the supported build).
unsafe fn unsupported_code() -> Vec<String> {
    EXPECTED_CODE
        .iter()
        .filter(|(_, va, want)| core::slice::from_raw_parts(*va as *const u8, want.len()) != want)
        .map(|(name, va, _)| format!("{name} @0x{va:08x}"))
        .collect()
}

// ─────────────────────────── logging sink ───────────────────────────

static LOG: OnceLock<Mutex<std::fs::File>> = OnceLock::new();

fn logf(args: std::fmt::Arguments) {
    if let Some(m) = LOG.get() {
        if let Ok(mut f) = m.lock() {
            let _ = writeln!(f, "{args}");
            let _ = f.flush();
        }
    }
}
macro_rules! log {
    ($($t:tt)*) => { crate::logf(format_args!($($t)*)) };
}

/// `sab_devlog.txt` beside the host exe (`current_exe()` in an injected DLL is `Saboteur.exe`).
fn log_path() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("sab_devlog.txt")))
        .unwrap_or_else(|| "sab_devlog.txt".into())
}

/// Read a 32-bit word from process memory. Callers pass engine object pointers we already trust
/// (e.g. `this + 0x60`); a null base reads nothing. This is deliberately not SEH-guarded — the hook
/// sites hand us live, valid objects.
#[inline]
unsafe fn rd32(p: usize) -> u32 {
    if p == 0 {
        return 0;
    }
    core::ptr::read_unaligned(p as *const u32)
}

// ─────────────────────── dynamic hook: body setup ───────────────────────

/// `WSFxHumanBodySetup` setup, forwarding all 15 args unchanged. `undefined4` stack args are opaque
/// 4-byte slots — typing them `u32` preserves the callee-cleanup stack contract.
type BodySetupFn = unsafe extern "thiscall" fn(
    *mut c_void,
    u32, u32, u32, u32, u32, u32, u32, u32, u32, u32, u32, u32, u32, u32,
);
static BODY_ORIG: OnceLock<BodySetupFn> = OnceLock::new();

/// De-dup sets so the log stays readable: each distinct body-setup object and each distinct combined-LOD
/// model object is logged ONCE, not once per frame (the raw hook fires ~thousands/sec).
/// `Dev.DumpNextBodySetup()` clears both, forcing a fresh round of dumps (e.g. right after a disguise swap).
static SEEN_THIS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static SEEN_MODEL: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// True if `v` did not already contain `k` (and inserts it).
fn first_time(set: &Mutex<Vec<u32>>, k: u32) -> bool {
    let mut v = set.lock().unwrap();
    if v.contains(&k) {
        false
    } else {
        v.push(k);
        true
    }
}

/// A plausible in-process heap pointer (the observed combined-LOD objects sit at `0x0a……`–`0x2d……`).
#[inline]
fn looks_like_ptr(p: u32) -> bool {
    (0x0001_0000..0x7f00_0000).contains(&p)
}

/// Read `n` bytes at `addr` as space-separated LE dwords, for structure spelunking.
unsafe fn dump_words(addr: usize, n: usize) -> String {
    let mut s = String::with_capacity(n * 3);
    for i in 0..n / 4 {
        s.push_str(&format!("{:08x} ", rd32(addr + i * 4)));
    }
    s
}

#[allow(clippy::too_many_arguments)]
unsafe extern "thiscall" fn body_setup_detour(
    this: *mut c_void,
    a2: u32, a3: u32, a4: u32, a5: u32, a6: u32, a7: u32, a8: u32,
    a9: u32, a10: u32, a11: u32, a12: u32, a13: u32, a14: u32, a15: u32,
) {
    let t = this as usize;
    let p60 = rd32(t + 0x60);
    if first_time(&SEEN_THIS, t as u32) {
        log!(
            "[bodysetup] this=0x{:08x} +0x60=0x{:08x} +0x78(bp)=0x{:08x} +0xa4=0x{:08x}",
            t, p60, rd32(t + 0x78), rd32(t + 0xa4)
        );
    }
    // First time we see each distinct WSFxHumanBodyPartBlueprint at +0x60, dump 0x90 bytes (so we
    // capture the combined-LOD model pointer at partBP+0x84 — per sab-mattias-port-bugs), then FOLLOW
    // that pointer and dump the combined-LOD WSModel itself so we can name it (its +0x40 name-hash).
    if looks_like_ptr(p60) && first_time(&SEEN_MODEL, p60) {
        let m = p60 as usize;
        log!(
            "[partBP] ptr=0x{:08x} vtable=0x{:08x} | {}",
            p60, rd32(m), dump_words(m, 0x90)
        );
        let lod = rd32(m + 0x84);
        if looks_like_ptr(lod) {
            log!(
                "[lodmodel] via partBP+0x84 ptr=0x{:08x} vtable=0x{:08x} | {}",
                lod, rd32(lod as usize), dump_words(lod as usize, 0x60)
            );
        } else {
            log!("[lodmodel] partBP+0x84=0x{lod:08x} (not a pointer — no combined-LOD model set)");
        }
    }
    (BODY_ORIG.get().unwrap())(
        this, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15,
    )
}

// ─────────────────── binding surface: Dev.* Lua table ───────────────────

/// stock `luaL_Reg` — `{ const char *name; lua_CFunction func; }`.
#[repr(C)]
struct LuaLReg {
    name: *const c_char,
    func: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
}
type LuaLOpenlib = unsafe extern "C" fn(*mut c_void, *const c_char, *const LuaLReg, c_int);

type RegBindingsFn = unsafe extern "thiscall" fn(*mut c_void, *mut *mut c_void);
static REG_ORIG: OnceLock<RegBindingsFn> = OnceLock::new();

unsafe extern "thiscall" fn reg_bindings_detour(manager: *mut c_void, p_l: *mut *mut c_void) {
    // Let the engine create its own 26 tables first, then graft ours on. The publish runs once per
    // VM, and a reload builds a new VM, so `L` is used here and never kept.
    (REG_ORIG.get().unwrap())(manager, p_l);
    let l = *p_l; // L == *param_2  (docs/sab-engine-lua-seam/00 §7.1)
    register_dev(l);
    log!("[lua] Dev.* registered on L=0x{:08x}", l as usize);
}

// ---- Dev.* implementations (cdecl `lua_CFunction`: int f(lua_State*)) ----

/// `Dev.Mark()` — write a separator to the log so you can bracket an experiment.
unsafe extern "C" fn dev_mark(_l: *mut c_void) -> c_int {
    log!("──── Dev.Mark ────");
    0
}

/// `Dev.DumpNextBodySetup()` — clear the de-dup sets so every body-setup/model re-logs once more.
/// Call it, then swap a disguise, to force a fresh capture of the player's rebuilt body.
unsafe extern "C" fn dev_dump_next(_l: *mut c_void) -> c_int {
    SEEN_THIS.lock().unwrap().clear();
    SEEN_MODEL.lock().unwrap().clear();
    log!("[lua] Dev.DumpNextBodySetup: seen-sets cleared, will re-dump");
    0
}

/// `Dev.Log(s)` — append `s` (a string or number) to the log. The console's `print` routes here.
unsafe extern "C" fn dev_log(l: *mut c_void) -> c_int {
    match lua_str(l, 1) {
        Some(s) => log!("[lua] {s}"),
        None => log!("[lua] Dev.Log: argument 1 is neither a string nor a number"),
    }
    0
}

unsafe fn register_dev(l: *mut c_void) {
    // luaL_openlib copies these into the table during the call, so a local array is fine.
    let regs = [
        LuaLReg { name: c"Mark".as_ptr(), func: Some(dev_mark) },
        LuaLReg { name: c"DumpNextBodySetup".as_ptr(), func: Some(dev_dump_next) },
        LuaLReg { name: c"Log".as_ptr(), func: Some(dev_log) },
        LuaLReg { name: core::ptr::null(), func: None },
    ];
    let openlib: LuaLOpenlib = core::mem::transmute(addrs::LUAL_OPENLIB);
    openlib(l, c"Dev".as_ptr(), regs.as_ptr(), 0);
}

// ─────────────── Lua console: queued chunks run on the Lua thread ───────────────
//
// The VM is single-threaded, so the console never touches `L` from its own thread. Chunks are queued
// (F9 → `sab_run.lua`; each save of `sab_cmd.lua`) and drained at the top of the engine's next
// `lua_pcall`, on the `L` that call was given. A chunk is loaded and called above the engine's pushed
// function + arguments, and the stack is set back to that height afterwards.

type LuaPcallFn = unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int) -> c_int;
type LuaLoadstringFn = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type LuaSettopFn = unsafe extern "C" fn(*mut c_void, c_int);
type LuaGettopFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type LuaTolstringFn = unsafe extern "C" fn(*mut c_void, c_int, *mut usize) -> *const c_char;

static PCALL_ORIG: OnceLock<LuaPcallFn> = OnceLock::new();
static PENDING: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static HAS_PENDING: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

const LUA_MULTRET: c_int = -1;

/// Put on the chunk's first line, so error line numbers stay the file's own: `print` → `Dev.Log`.
const PRELUDE: &str = "local print=function(...) local t={} for i=1,select('#',...) do \
t[i]=tostring((select(i,...))) end Dev.Log(table.concat(t,'\\t')) end;";

/// `lua_tolstring(L, idx)` copied out (the engine's pointer is into a live, collectable TString).
unsafe fn lua_str(l: *mut c_void, idx: c_int) -> Option<String> {
    let tolstring: LuaTolstringFn = core::mem::transmute(addrs::LUA_TOLSTRING);
    let mut len = 0usize;
    let p = tolstring(l, idx, &mut len);
    if p.is_null() {
        return None;
    }
    Some(String::from_utf8_lossy(core::slice::from_raw_parts(p as *const u8, len)).into_owned())
}

fn queue_chunk(origin: &str, code: String) {
    PENDING.lock().unwrap().push((origin.to_owned(), code));
    HAS_PENDING.store(true, Ordering::SeqCst);
}

unsafe fn run_chunk(l: *mut c_void, origin: &str, code: &str) {
    let loadstring: LuaLoadstringFn = core::mem::transmute(addrs::LUAL_LOADSTRING);
    let settop: LuaSettopFn = core::mem::transmute(addrs::LUA_SETTOP);
    let gettop: LuaGettopFn = core::mem::transmute(addrs::LUA_GETTOP);
    let pcall = PCALL_ORIG.get().unwrap();

    let src = match std::ffi::CString::new(format!("{PRELUDE}{code}")) {
        Ok(s) => s,
        Err(_) => {
            log!("[console] {origin}: not run — the chunk contains a NUL byte");
            return;
        }
    };
    let base = gettop(l);
    log!("[console] run {origin} ({} bytes)", code.len());
    let mut st = loadstring(l, src.as_ptr());
    if st == 0 {
        st = pcall(l, 0, LUA_MULTRET, 0);
    }
    if st != 0 {
        let msg = lua_str(l, -1).unwrap_or_else(|| "(the error value is neither a string nor a number)".into());
        log!("[console] error {st}: {msg}");
    } else {
        for i in base + 1..=gettop(l) {
            match lua_str(l, i) {
                Some(v) => log!("[console] => {v}"),
                None => log!("[console] => (result {} is neither a string nor a number)", i - base),
            }
        }
    }
    settop(l, base);
}

unsafe extern "C" fn pcall_detour(l: *mut c_void, nargs: c_int, nres: c_int, errf: c_int) -> c_int {
    if HAS_PENDING.load(Ordering::Relaxed) && !RUNNING.swap(true, Ordering::SeqCst) {
        // The console thread fills PENDING; the game thread never waits on it. A busy queue is
        // drained by the next lua_pcall instead.
        if let Ok(mut q) = PENDING.try_lock() {
            HAS_PENDING.store(false, Ordering::SeqCst);
            let jobs = core::mem::take(&mut *q);
            drop(q);
            for (origin, code) in &jobs {
                run_chunk(l, origin, code);
            }
        }
        RUNNING.store(false, Ordering::SeqCst);
    }
    (PCALL_ORIG.get().unwrap())(l, nargs, nres, errf)
}

#[link(name = "user32")]
extern "system" {
    fn GetAsyncKeyState(vkey: c_int) -> i16;
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(hwnd: *mut c_void, pid: *mut u32) -> u32;
}

/// F9. The game binds F1–F6 (`InputTemplates.txt`; F6 = quickload); F7 is BodyDrag's default key.
const VK_F9: c_int = 0x78;

fn game_has_focus() -> bool {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    pid == std::process::id()
}

fn mtime(p: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Polls every 100 ms: F9 with the game focused queues `sab_run.lua`; a change of `sab_cmd.lua`'s
/// mtime queues it (the version present at startup is not run).
fn console_thread() {
    let run_file = log_path().with_file_name("sab_run.lua");
    let cmd_file = log_path().with_file_name("sab_cmd.lua");
    let mut last_cmd = mtime(&cmd_file);
    let mut f9_was_down = false;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(100));

        let f9_down = unsafe { GetAsyncKeyState(VK_F9) } as u16 & 0x8000 != 0;
        if f9_down && !f9_was_down && game_has_focus() {
            match std::fs::read_to_string(&run_file) {
                Ok(code) => queue_chunk("sab_run.lua (F9)", code),
                Err(e) => log!("[console] F9: cannot read {}: {e}", run_file.display()),
            }
        }
        f9_was_down = f9_down;

        let now = mtime(&cmd_file);
        if now.is_some() && now != last_cmd {
            last_cmd = now;
            // The editor may still be writing; give the save a moment to land.
            std::thread::sleep(std::time::Duration::from_millis(150));
            match std::fs::read_to_string(&cmd_file) {
                Ok(code) if code.trim().is_empty() => log!("[console] sab_cmd.lua saved empty — nothing to run"),
                Ok(code) => queue_chunk("sab_cmd.lua", code),
                Err(e) => log!("[console] cannot read {}: {e}", cmd_file.display()),
            }
        }
    }
}

// ─────────────────────────── install / entry ───────────────────────────

use minhook_sys::{MH_CreateHook, MH_EnableHook, MH_Initialize, MH_OK};

unsafe fn create(target: usize, detour: usize) -> Result<*mut c_void, String> {
    let mut orig: *mut c_void = core::ptr::null_mut();
    let st = MH_CreateHook(target as *mut c_void, detour as *mut c_void, &mut orig);
    if st != MH_OK {
        return Err(format!("MH_CreateHook(0x{target:08x}) = {st}"));
    }
    Ok(orig)
}

unsafe fn install() -> Result<(), String> {
    let bad = unsupported_code();
    if !bad.is_empty() {
        return Err(format!(
            "unsupported Saboteur.exe (sab_asi is built for the retail GOG executable): code differs at {} \
             — nothing installed, the game runs unmodified",
            bad.join(", ")
        ));
    }
    if MH_Initialize() != MH_OK {
        return Err("MH_Initialize failed".into());
    }
    let orig = create(addrs::BODY_SETUP, body_setup_detour as *const () as usize)?;
    BODY_ORIG.set(core::mem::transmute::<*mut c_void, BodySetupFn>(orig)).ok();

    let orig = create(addrs::REGISTER_BINDINGS, reg_bindings_detour as *const () as usize)?;
    REG_ORIG.set(core::mem::transmute::<*mut c_void, RegBindingsFn>(orig)).ok();

    let orig = create(addrs::LUA_PCALL, pcall_detour as *const () as usize)?;
    PCALL_ORIG.set(core::mem::transmute::<*mut c_void, LuaPcallFn>(orig)).ok();

    // MH_ALL_HOOKS == null.
    if MH_EnableHook(core::ptr::null_mut()) != MH_OK {
        return Err("MH_EnableHook failed".into());
    }
    Ok(())
}

fn init() {
    if let Ok(f) = OpenOptions::new().create(true).append(true).open(log_path()) {
        let _ = LOG.set(Mutex::new(f));
    }
    log!("═══ sab_asi attached ═══");
    match unsafe { install() } {
        Ok(()) => {
            log!("hooks installed: bodysetup@0x518490, regbindings@0x6f8a90, lua_pcall@0x408310; console: F9 runs sab_run.lua, saving sab_cmd.lua runs it");
            std::thread::spawn(console_thread);
        }
        Err(e) => log!("INSTALL FAILED: {e}"),
    }
}

/// Standard cdylib entry. Do no real work under the loader lock — spin up a thread.
#[no_mangle]
pub extern "system" fn DllMain(_module: *mut c_void, reason: u32, _reserved: *mut c_void) -> i32 {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        std::thread::spawn(init);
    }
    1
}
