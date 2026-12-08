//! Movement abilities granted by server mods (`ToClient::Movement`): more updrafts per glide
//! (extra air jumps are granted but not applied yet). Movement is simulated twice: here, as
//! the client's prediction, and on the server, whose copy decides (the core runs the same
//! rule there: `server/src/movement.rs`). This side keeps the prediction in step, so the
//! game does not snap the player back. The rule itself is `chestsort_common::movement`;
//! the research is in docs/research/locomotion.md.
//!
//! The rule must run inside the simulation, right before each run of the glider system
//! (`FUN_7ff7eddf7990`): the client predicts with rollback (0-3 runs per frame, replays
//! restore the components' fields), so writes from the addon's own frame tick would race
//! the worker threads and be lost.
//!
//! The locomotion's and the actor's addresses come from the jump take-off
//! (`FUN_7ff7edf3b830(actor, locomotion, ..)`), the input's from the glider system's Jump
//! check (`FUN_7ff7edf8c690(input, 0x20)`: mask +8 now). A background thread checks the
//! three addresses (see [`LOCOMOTION_OK`]); the state bytes are checked before every access.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use chestsort_common::log;
use chestsort_common::movement::{updraft_rule, updraft_status, ACTOR_SIZE, INPUT_JUMP, LOCOMOTION_SIZE, MAX_EXTRA_UPDRAFTS, STATE};
use chestsort_common::scan::Module;
use retour::GenericDetour;

/// `FUN_7ff7edf3b830(actor, locomotion, ..)`: a jump takes off.
const SIG_TAKE_OFF: &str = "48 89 4C 24 08 57 41 54 41 55 41 56 41 57 48 83 EC 60 4C 8B B4 24 B0 00 00 00 48 8D 4C 24 30 44 0F B6 A4 24 B8 00 00 00 4D 8B F8 48 8B FA 45 0F B6 C4 49 8B D6 4D 8B E9";
/// `FUN_7ff7edf8c690(input, bit)`: an input was pressed this tick (current & !previous).
const SIG_PRESSED: &str = "4C 8B C1 B8 01 00 00 00 0F B6 CA 48 D3 E0 49 85 40 08 74 08 49 85 00 75 03 B0 01 C3";
/// `FUN_7ff7eddf7990(system)`: the glider system (client 26404966: pushes rbx instead of r14,
/// its local input copy grew to 0x5b0; the updraft code at +0x335d is unchanged; client
/// 27093864: the copy grew to 0x5c8). The dedicated server has the same function
/// (`FUN_1400ca7c0` in 27094742).
const SIG_GLIDER: &str = "48 89 4C 24 08 55 53 48 8D AC 24 C8 F5 FF FF 48 81 EC 38 0B 00 00 41 B8 C8 05 00 00 48 8D 55 F0 48 8B D9 E8";

/// `DynamicLocomotion` +0x5a previousState, +0x154 jumpType (sanity checks only)
const PREVIOUS_STATE: usize = 0x5a;
const JUMP_TYPE: usize = 0x154;
const LAST_STATE: u8 = 11;
const LAST_JUMP_TYPE: u8 = 19;
/// the input's current mask
const INPUT_NOW: usize = 8;

type TakeOffFn = unsafe extern "system" fn(u64, *mut u8, u64, u64, u64, u64) -> u64;
type GliderFn = unsafe extern "system" fn(u64) -> u64;
type PressedFn = unsafe extern "system" fn(*const u8, u8) -> u8;

struct Hooks {
    take_off: GenericDetour<TakeOffFn>,
    glider: GenericDetour<GliderFn>,
    pressed: GenericDetour<PressedFn>,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();
/// The local player's `DynamicLocomotion` and `BaseActor`, as last seen at a take-off.
static LOCOMOTION: AtomicUsize = AtomicUsize::new(0);
static ACTOR: AtomicUsize = AtomicUsize::new(0);
/// The input the glider system checks Jump in.
static INPUT: AtomicUsize = AtomicUsize::new(0);
/// How often the Jump input changed address. In singleplayer and when hosting the game
/// simulates the player twice in this process (the prediction and the host's copy, each
/// with its own input and locomotion), and one global address would mix them up (a
/// teleport). There the core handles the host's copy; this side stays out once the input
/// keeps switching.
static INPUT_SWITCHES: AtomicUsize = AtomicUsize::new(0);
const TWO_COPIES: usize = 8;

/// (owner, extra jumps, extra updrafts, recharge seconds) per mod
static GRANTS: Mutex<Vec<(String, u32, u32, f32)>> = Mutex::new(Vec::new());
/// extra updrafts per air time, from all grants
static EXTRA_UPDRAFTS: AtomicUsize = AtomicUsize::new(0);
/// seconds per recharged updraft (the fastest grant; 0: none), as f32 bits. The client
/// does not recharge itself: it replays ticks for its prediction (about twice the server's
/// runs per second), so a counter here would run ahead. The server's count of used
/// updrafts arrives with the replicated locomotion flags; the HUD times the recharge.
static RECHARGE_SECS: AtomicU32 = AtomicU32::new(0);
/// the badge's recharge clock: (extra updrafts used, when the current recharge started)
static RECHARGE_CLOCK: Mutex<Option<(u32, std::time::Instant)>> = Mutex::new(None);
/// glider-system runs, for measuring the simulation's tick (`RUNS_PER_SECOND`)
static RUNS: AtomicUsize = AtomicUsize::new(0);
static RATE_LOGS: AtomicUsize = AtomicUsize::new(0);

/// A mod's grant replaces its earlier one; zeros remove it.
pub fn grant(owner: String, jumps: u32, updrafts: u32, recharge: f32) {
    let mut grants = GRANTS.lock().unwrap();
    if grants.iter().any(|g| g.0 == owner && g.1 == jumps && g.2 == updrafts && g.3 == recharge) {
        return;
    }
    grants.retain(|g| g.0 != owner);
    if jumps > 0 || updrafts > 0 {
        log!("movement: {owner} grants {jumps} extra jump(s), {updrafts} extra updraft(s), recharge {recharge} s");
        grants.push((owner, jumps, updrafts, recharge));
    }
    EXTRA_UPDRAFTS.store(grants.iter().map(|g| g.2 as usize).sum::<usize>().min(MAX_EXTRA_UPDRAFTS as usize), Ordering::Relaxed);
    let fastest = grants.iter().map(|g| g.3).filter(|&r| r > 0.0).fold(0.0f32, |best, r| if best == 0.0 { r } else { best.min(r) });
    RECHARGE_SECS.store(fastest.to_bits(), Ordering::Relaxed);
}

/// Seconds per recharged updraft (0: none).
pub fn recharge_seconds() -> f32 {
    f32::from_bits(RECHARGE_SECS.load(Ordering::Relaxed))
}

/// Updrafts left and the recharge progress while the player is in the air with extra
/// updrafts, for the HUD.
pub fn updrafts() -> Option<(u32, f32)> {
    let extra = EXTRA_UPDRAFTS.load(Ordering::Relaxed) as u32;
    if extra == 0 {
        return None;
    }
    let loco = unsafe { locomotion() }?;
    let (left, _) = unsafe { updraft_status(loco, extra, 0) }?;
    let used = unsafe { (*(loco.add(chestsort_common::movement::FLAGS) as *const u16) & chestsort_common::movement::USED_MASK) >> chestsort_common::movement::USED_SHIFT } as u32;
    // what the prediction holds, as replicated from the server (Endless updraft relies on it)
    static SEEN: Mutex<Option<(u32, u32)>> = Mutex::new(None);
    let now = (used, left);
    if SEEN.lock().unwrap().replace(now) != Some(now) {
        log!("movement: prediction: extra updrafts used {used} of {extra}, {left} left");
    }
    let seconds = f32::from_bits(RECHARGE_SECS.load(Ordering::Relaxed));
    let mut clock = RECHARGE_CLOCK.lock().unwrap();
    // the server counts while extra updrafts are used and starts over when one comes back
    let progress = match *clock {
        _ if seconds <= 0.0 || used == 0 => {
            *clock = None;
            0.0
        }
        Some((before, at)) if used >= before => {
            *clock = Some((used, at));
            (at.elapsed().as_secs_f32() / seconds).min(0.99)
        }
        _ => {
            *clock = Some((used, std::time::Instant::now()));
            0.0
        }
    };
    Some((left, progress))
}

/// The addresses the checker last found to be committed read-write memory. `VirtualQuery`
/// costs milliseconds in this game (about 8 ms a call, measured 2026-11-03: checking on
/// every glider run dropped the game to 1 fps), so a background thread checks every 250 ms
/// and the game's threads only compare addresses.
static LOCOMOTION_OK: AtomicUsize = AtomicUsize::new(0);
static INPUT_OK: AtomicUsize = AtomicUsize::new(0);
static ACTOR_OK: AtomicUsize = AtomicUsize::new(0);
static CHECKER: AtomicBool = AtomicBool::new(false);

fn start_checker() {
    if CHECKER.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        while CHECKER.load(Ordering::Relaxed) {
            for (at, ok, len) in [(&LOCOMOTION, &LOCOMOTION_OK, LOCOMOTION_SIZE), (&INPUT, &INPUT_OK, INPUT_NOW + 8), (&ACTOR, &ACTOR_OK, ACTOR_SIZE)] {
                let a = at.load(Ordering::Relaxed);
                ok.store(if unsafe { writable(a, len) } { a } else { 0 }, Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
}

/// Whether `len` bytes at `at` are committed read-write memory (slow: see [`LOCOMOTION_OK`]).
unsafe fn writable(at: usize, len: usize) -> bool {
    use windows_sys::Win32::System::Memory::{VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_READWRITE};
    let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
    at != 0
        && VirtualQuery(at as *const _, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) != 0
        && info.State == MEM_COMMIT
        && info.Protect == PAGE_READWRITE
        && at + len <= info.BaseAddress as usize + info.RegionSize
}

/// The player's component, if its memory is still there and looks like one.
unsafe fn locomotion() -> Option<*mut u8> {
    let at = LOCOMOTION.load(Ordering::Relaxed);
    if at == 0 || LOCOMOTION_OK.load(Ordering::Relaxed) != at {
        return None;
    }
    let p = at as *mut u8;
    if *p.add(STATE) > LAST_STATE || *p.add(PREVIOUS_STATE) > LAST_STATE || *p.add(JUMP_TYPE) > LAST_JUMP_TYPE {
        log!("movement: the locomotion at {at:#x} is gone");
        LOCOMOTION.store(0, Ordering::Relaxed);
        return None;
    }
    Some(p)
}

unsafe extern "system" fn take_off_hook(actor: u64, locomotion: *mut u8, c: u64, d: u64, e: u64, f: u64) -> u64 {
    let r = HOOKS.get().unwrap().take_off.call(actor, locomotion, c, d, e, f);
    ACTOR.store(actor as usize, Ordering::Relaxed);
    if LOCOMOTION.swap(locomotion as usize, Ordering::Relaxed) != locomotion as usize {
        log!("movement: player locomotion at {:#x}, actor at {actor:#x}", locomotion as usize);
    }
    r
}

/// Whether Jump is down this tick in the glider system's input; None if unknown.
unsafe fn jump_held() -> Option<bool> {
    let at = INPUT.load(Ordering::Relaxed);
    if at == 0 || INPUT_OK.load(Ordering::Relaxed) != at {
        return None;
    }
    Some(*((at + INPUT_NOW) as *const u64) & (1u64 << INPUT_JUMP) != 0)
}

unsafe extern "system" fn pressed_hook(input: *const u8, bit: u8) -> u8 {
    if bit as u32 == INPUT_JUMP && INPUT.swap(input as usize, Ordering::Relaxed) != input as usize {
        let n = INPUT_SWITCHES.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 {
            log!("movement: player input at {:#x}", input as usize);
        } else if n == TWO_COPIES {
            log!("movement: the player is simulated twice (singleplayer or hosting): the core handles it");
        }
    }
    HOOKS.get().unwrap().pressed.call(input, bit)
}

/// Before every glider system run, replays included.
unsafe extern "system" fn glider_hook(system: u64) -> u64 {
    if INPUT_SWITCHES.load(Ordering::Relaxed) < TWO_COPIES {
        if let Some(p) = locomotion() {
            let actor = ACTOR.load(Ordering::Relaxed);
            let actor = if actor != 0 && actor == ACTOR_OK.load(Ordering::Relaxed) { actor as *mut u8 } else { std::ptr::null_mut() };
            updraft_rule(p, actor, jump_held(), EXTRA_UPDRAFTS.load(Ordering::Relaxed) as u32, 0);
        }
    }
    RUNS.fetch_add(1, Ordering::Relaxed);
    HOOKS.get().unwrap().glider.call(system)
}

/// Every client frame: grants end with the connection.
pub fn tick() {
    measure_rate();
    if !crate::link::connected() {
        let mut grants = GRANTS.lock().unwrap();
        if !grants.is_empty() {
            grants.clear();
            EXTRA_UPDRAFTS.store(0, Ordering::Relaxed);
        }
        LOCOMOTION.store(0, Ordering::Relaxed);
        INPUT_SWITCHES.store(0, Ordering::Relaxed);
    }
}

/// Logs the glider system's runs per second a few times (the simulation's tick, which
/// `RUNS_PER_SECOND` must match).
fn measure_rate() {
    static START: Mutex<Option<(std::time::Instant, usize)>> = Mutex::new(None);
    if RATE_LOGS.load(Ordering::Relaxed) >= 3 {
        return;
    }
    let mut start = START.lock().unwrap();
    let runs = RUNS.load(Ordering::Relaxed);
    match *start {
        None => *start = Some((std::time::Instant::now(), runs)),
        Some((at, before)) if at.elapsed().as_secs() >= 20 => {
            let rate = (runs - before) as f64 / at.elapsed().as_secs_f64();
            if rate > 0.0 {
                RATE_LOGS.fetch_add(1, Ordering::Relaxed);
                log!("movement: glider system runs {rate:.1} times per second (the rule assumes {})", chestsort_common::movement::RUNS_PER_SECOND);
            }
            *start = Some((std::time::Instant::now(), runs));
        }
        _ => {}
    }
}

/// Addresses found before the core loads: in singleplayer it hooks the glider system too.
static FOUND: OnceLock<Result<[usize; 3], String>> = OnceLock::new();

/// A function by its signature, also when a detour (the core's, in singleplayer) already
/// covers its first bytes: then the rest must match and the function must start with a jump.
fn find_maybe_hooked(module: &Module, signature: &str) -> Result<usize, String> {
    module.find(signature).or_else(|e| {
        const PATCH: usize = 14;
        let tokens: Vec<&str> = signature.split_whitespace().collect();
        if tokens.len() <= PATCH + 8 {
            return Err(e);
        }
        let tail = std::iter::repeat("??").take(PATCH).chain(tokens[PATCH..].iter().copied()).collect::<Vec<_>>().join(" ");
        let hooked: Vec<usize> = module.find_all(&tail, 3).into_iter().filter(|&a| matches!(unsafe { *(a as *const u8) }, 0xe9 | 0xff)).collect();
        match hooked.as_slice() {
            [one] => Ok(*one),
            _ => Err(e),
        }
    })
}

/// Where the first copy in this process found them: a hot-reloaded copy (development) can
/// not scan code the core has hooked meanwhile, and the addresses do not change.
const FOUND_VAR: &str = "SHROUDLINK_MOVEMENT_ADDRESSES";

pub fn find(module: &Module) {
    FOUND.get_or_init(|| {
        let scanned = (|| Ok::<_, String>([find_maybe_hooked(module, SIG_TAKE_OFF)?, find_maybe_hooked(module, SIG_GLIDER)?, find_maybe_hooked(module, SIG_PRESSED)?]))();
        match scanned {
            Ok(found) => {
                std::env::set_var(FOUND_VAR, found.map(|a| format!("{a:x}")).join(","));
                Ok(found)
            }
            Err(e) => {
                let earlier: Vec<usize> = std::env::var(FOUND_VAR).ok().into_iter().flat_map(|v| v.split(',').filter_map(|a| usize::from_str_radix(a, 16).ok()).collect::<Vec<_>>()).collect();
                match earlier.as_slice() {
                    [a, b, c] => {
                        log!("movement: using the addresses an earlier copy found ({e})");
                        Ok([*a, *b, *c])
                    }
                    _ => Err(e),
                }
            }
        }
    });
}

/// Hooks take-off, glider system and input press once the core has placed its hooks.
pub fn install() -> Result<(), String> {
    if std::path::Path::new("shroudlink_movement_off").exists() {
        return Err("shroudlink_movement_off is present".into());
    }
    let [take_off, glider, pressed] = FOUND.get().ok_or("not searched")?.clone()?;
    crate::host::after_core("movement", move || {
        let hooked = unsafe {
            (|| -> Result<(), String> {
                let hooks = Hooks {
                    take_off: GenericDetour::new(std::mem::transmute::<usize, TakeOffFn>(take_off), take_off_hook).map_err(|e| e.to_string())?,
                    glider: GenericDetour::new(std::mem::transmute::<usize, GliderFn>(glider), glider_hook).map_err(|e| e.to_string())?,
                    pressed: GenericDetour::new(std::mem::transmute::<usize, PressedFn>(pressed), pressed_hook).map_err(|e| e.to_string())?,
                };
                let hooks = HOOKS.get_or_init(|| hooks);
                hooks.take_off.enable().map_err(|e| e.to_string())?;
                hooks.glider.enable().map_err(|e| e.to_string())?;
                hooks.pressed.enable().map_err(|e| e.to_string())
            })()
        };
        match hooked {
            Ok(()) => {
                start_checker();
                log!("movement: hooks on take-off, glider system and input press");
            }
            Err(e) => log!("movement abilities off: {e}"),
        }
    });
    Ok(())
}

pub fn uninstall() {
    CHECKER.store(false, Ordering::Relaxed);
    if let Some(h) = HOOKS.get() {
        unsafe {
            let _ = h.take_off.disable();
            let _ = h.glider.disable();
            let _ = h.pressed.disable();
        }
    }
}
