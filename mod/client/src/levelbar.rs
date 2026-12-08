//! A mod's own level in the game's level displays (`ToClient::LevelBar`), e.g. Ascension
//! past the level cap. See docs/research/xp-bar.md.
//!
//! Both displays read a cache of the local player's level and experience in the game
//! state (`+0x740` u16 level, `+0x742` experience, `+0x744` experience required), which a
//! client update copies from `NetworkPlayerAttributes` every update. Other code reads it
//! too (enemy level colours, the HUD), so it is swapped only around the two builders:
//! the CHARACTER page's level line and bar (`xpWidget`, `FUN_7ff7b6022580` in client 27093864)
//! and the attributes screen's CHARACTER LEVEL column (`doAttributesSubmenu`,
//! `FUN_7ff7b5e650b0`). While they run, the text lookup (`skilltree::loca_hook`) hands
//! out the mod's label for "Level" and "CHARACTER LEVEL".

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use chestsort_common::log;
use chestsort_common::scan::Module;
use retour::GenericDetour;

/// `xpWidget()`: "Level 50" and the thin bar in the CHARACTER page's right column.
const SIG_XP_WIDGET: &str = "48 8B C4 48 89 58 10 48 89 70 18 55 57 41 56 48 8D A8 A8 FD FF FF";
/// `doAttributesSubmenu()`: CHARACTER LEVEL, its badge and "Experience Points  x / y".
const SIG_ATTRIBUTES: &str = "48 89 5C 24 20 55 56 57 41 54 41 55 41 56 41 57 48 8D AC 24 40 6E FD FF";

/// The level cache in the local player's state (`*(*(*(ui + 0xd0)) + 0x38)`): u16 level,
/// experience, experience required.
const CACHE: usize = 0x740;
/// Text links in the theme (`ui + 0xc8`), 16 bytes each; a text's key is FNV-1a 32 over them.
const THEME_LEVEL: usize = 0x1c0;
const THEME_CHARACTER_LEVEL: usize = 0x1e0;

type BuilderFn = unsafe extern "system" fn();

struct Hooks {
    xp: GenericDetour<BuilderFn>,
    attributes: GenericDetour<BuilderFn>,
    game_ui: usize,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub owner: String,
    pub label: String,
    pub level: u32,
    pub xp: u64,
    pub required: u64,
}

static BAR: Mutex<Option<Bar>> = Mutex::new(None);
/// One of the builders runs with the mod's values in the cache.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Labels as the text lookup hands them out, kept for good (the game may hold a text it
/// looked up until the frame is drawn): (label, upper-cased label).
static LABELS: Mutex<Vec<(&'static str, &'static str)>> = Mutex::new(Vec::new());

pub fn install(module: &Module, game_ui: usize) -> Result<(), String> {
    let find = |sig: &str| module.find(sig);
    unsafe {
        let hooks = Hooks {
            xp: GenericDetour::new(std::mem::transmute::<usize, BuilderFn>(find(SIG_XP_WIDGET)?), xp_hook).map_err(|e| e.to_string())?,
            attributes: GenericDetour::new(std::mem::transmute::<usize, BuilderFn>(find(SIG_ATTRIBUTES)?), attributes_hook)
                .map_err(|e| e.to_string())?,
            game_ui,
        };
        let hooks = HOOKS.get_or_init(|| hooks);
        hooks.xp.enable().map_err(|e| e.to_string())?;
        hooks.attributes.enable().map_err(|e| e.to_string())?;
    }
    log!("level bars: mods can show their level in the game's level displays");
    Ok(())
}

pub fn uninstall() {
    if let Some(h) = HOOKS.get() {
        unsafe {
            let _ = h.xp.disable();
            let _ = h.attributes.disable();
        }
    }
}

/// A mod's level for the displays; an empty label gives them back to the game (only the
/// owner's own bar is removed).
pub fn set(bar: Bar) {
    let mut current = BAR.lock().unwrap();
    if bar.label.is_empty() {
        if current.as_ref().is_some_and(|b| b.owner == bar.owner) {
            log!("level bars: {} gives the level displays back", bar.owner);
            *current = None;
        }
        return;
    }
    if current.as_ref().is_none_or(|b| b.owner != bar.owner || b.label != bar.label) {
        log!("level bars: {} shows '{}' {}", bar.owner, bar.label, bar.level);
    }
    *current = Some(bar);
}

unsafe fn cache(game_ui: usize) -> Option<*mut u16> {
    let ui = *(game_ui as *const usize);
    if ui == 0 {
        return None;
    }
    let player = *((ui + 0xd0) as *const usize);
    if player == 0 || *(player as *const usize) == 0 {
        return None;
    }
    let state = *((*(player as *const usize) + 0x38) as *const usize);
    (state != 0).then_some((state + CACHE) as *mut u16)
}

/// Calls a builder with the mod's level, experience and required experience in the cache.
/// The fields are u16: larger numbers are scaled down together, which keeps the bar right.
unsafe fn with_bar(builder: &GenericDetour<BuilderFn>) {
    let h = HOOKS.get().unwrap();
    let bar = BAR.try_lock().ok().and_then(|b| b.clone());
    let (Some(bar), Some(cache)) = (bar, cache(h.game_ui)) else {
        builder.call();
        return;
    };
    let scale = bar.required.div_ceil(u16::MAX as u64).max(1);
    let saved = [*cache, *cache.add(1), *cache.add(2)];
    *cache = bar.level.min(u16::MAX as u32) as u16;
    *cache.add(1) = (bar.xp.min(bar.required) / scale) as u16;
    *cache.add(2) = (bar.required / scale).max(1) as u16;
    ACTIVE.store(true, Ordering::Relaxed);
    builder.call();
    ACTIVE.store(false, Ordering::Relaxed);
    *cache = saved[0];
    *cache.add(1) = saved[1];
    *cache.add(2) = saved[2];
}

unsafe extern "system" fn xp_hook() {
    with_bar(&HOOKS.get().unwrap().xp);
}

unsafe extern "system" fn attributes_hook() {
    with_bar(&HOOKS.get().unwrap().attributes);
}

unsafe fn theme_key(game_ui: usize, offset: usize) -> Option<u32> {
    let ui = *(game_ui as *const usize);
    let theme = if ui == 0 { 0 } else { *((ui + 0xc8) as *const usize) };
    (theme != 0).then(|| crate::station::fnv1a32(std::slice::from_raw_parts((theme + offset) as *const u8, 16)))
}

/// The mod's label for "Level" and "CHARACTER LEVEL" while a builder runs with its values.
/// Called from the text lookup (`skilltree::loca_hook`); never blocks.
pub fn text_override(key: u32) -> Option<&'static str> {
    if !ACTIVE.load(Ordering::Relaxed) {
        return None;
    }
    let h = HOOKS.get()?;
    let upper = if unsafe { theme_key(h.game_ui, THEME_LEVEL) } == Some(key) {
        false
    } else if unsafe { theme_key(h.game_ui, THEME_CHARACTER_LEVEL) } == Some(key) {
        true
    } else {
        return None;
    };
    let label = BAR.try_lock().ok()?.as_ref()?.label.clone();
    let mut labels = LABELS.try_lock().ok()?;
    let &(plain, caps) = match labels.iter().find(|(l, _)| *l == label) {
        Some(found) => found,
        None => {
            let caps: &'static str = Box::leak(label.to_uppercase().into_boxed_str());
            labels.push((Box::leak(label.into_boxed_str()), caps));
            labels.last().unwrap()
        }
    };
    Some(if upper { caps } else { plain })
}

/// Gives the displays back to the game (between sessions).
pub fn clear() {
    if let Ok(mut bar) = BAR.try_lock() {
        *bar = None;
    }
}
