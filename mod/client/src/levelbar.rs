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
//!
//! The level-up banner (`drawCelebratoryMessage`, `FUN_7ff7b60258a0`) draws a message record
//! (`*rec` type: 0 level-up with the "Invest Skill Points" hint, 1 without; `+0x3e` u16 the
//! level on the badge, which the banner counts up by one). While a bar is shown it gets the
//! mod's level and the bar's hint, with the key of the mod's tab the hint names.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use chestsort_common::log;
use chestsort_common::scan::Module;
use retour::GenericDetour;

/// `xpWidget()`: "Level 50" and the thin bar in the CHARACTER page's right column.
const SIG_XP_WIDGET: &str = "48 8B C4 48 89 58 10 48 89 70 18 55 57 41 56 48 8D A8 A8 FD FF FF";
/// `doAttributesSubmenu()`: CHARACTER LEVEL, its badge and "Experience Points  x / y".
const SIG_ATTRIBUTES: &str = "48 89 5C 24 20 55 56 57 41 54 41 55 41 56 41 57 48 8D AC 24 40 6E FD FF";
/// `drawCelebratoryMessage(rec)`: LEVEL UP!, the level badge and the action hint.
const SIG_BANNER: &str = "48 8B C4 55 53 56 57 41 54 41 55 41 56 41 57 48 8D A8 18 FC FF FF";
/// The banner record's level (u16).
const BANNER_LEVEL: usize = 0x3e;

/// The level cache in the local player's state (`*(*(*(ui + 0xd0)) + 0x38)`): u16 level,
/// experience, experience required.
const CACHE: usize = 0x740;
/// Text links in the theme (`ui + 0xc8`), 16 bytes each; a text's key is FNV-1a 32 over them.
const THEME_LEVEL: usize = 0x1c0;
const THEME_CHARACTER_LEVEL: usize = 0x1e0;
/// "Invest Skill Points", the level-up banner's hint.
const THEME_INVEST: usize = 0x3770;

type BuilderFn = unsafe extern "system" fn();
type BannerFn = unsafe extern "system" fn(*mut i32) -> u64;

struct Hooks {
    xp: GenericDetour<BuilderFn>,
    attributes: GenericDetour<BuilderFn>,
    banner: GenericDetour<BannerFn>,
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
    pub hint: String,
    pub hint_tab: String,
}

static BAR: Mutex<Option<Bar>> = Mutex::new(None);
/// One of the builders runs with the mod's values in the cache.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The level-up banner draws with the mod's level.
static BANNER: AtomicBool = AtomicBool::new(false);
/// How far the banner record's level is below the game's level (it counts up by one), and
/// the level last written into a record, to tell a new record from one already changed.
static BANNER_DELTA: AtomicU32 = AtomicU32::new(0);
static BANNER_WRITTEN: AtomicU32 = AtomicU32::new(u32::MAX);
/// Texts handed out by the text lookup (`leak`).
static TEXTS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

pub fn install(module: &Module, game_ui: usize) -> Result<(), String> {
    let find = |sig: &str| module.find(sig);
    unsafe {
        let hooks = Hooks {
            xp: GenericDetour::new(std::mem::transmute::<usize, BuilderFn>(find(SIG_XP_WIDGET)?), xp_hook).map_err(|e| e.to_string())?,
            attributes: GenericDetour::new(std::mem::transmute::<usize, BuilderFn>(find(SIG_ATTRIBUTES)?), attributes_hook)
                .map_err(|e| e.to_string())?,
            banner: GenericDetour::new(std::mem::transmute::<usize, BannerFn>(find(SIG_BANNER)?), banner_hook).map_err(|e| e.to_string())?,
            game_ui,
        };
        let hooks = HOOKS.get_or_init(|| hooks);
        hooks.xp.enable().map_err(|e| e.to_string())?;
        hooks.attributes.enable().map_err(|e| e.to_string())?;
        hooks.banner.enable().map_err(|e| e.to_string())?;
    }
    log!("level bars: mods can show their level in the game's level displays");
    Ok(())
}

pub fn uninstall() {
    if let Some(h) = HOOKS.get() {
        unsafe {
            let _ = h.xp.disable();
            let _ = h.attributes.disable();
            let _ = h.banner.disable();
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

/// Level-up records (types 0 and 1) show the mod's level while its bar is shown.
unsafe extern "system" fn banner_hook(rec: *mut i32) -> u64 {
    let h = HOOKS.get().unwrap();
    let bar = BAR.try_lock().ok().and_then(|b| b.clone());
    let (Some(bar), Some(cache), false) = (bar, cache(h.game_ui), rec.is_null()) else {
        return h.banner.call(rec);
    };
    if !matches!(*rec, 0 | 1) {
        return h.banner.call(rec);
    }
    let shown = (rec as *mut u8).add(BANNER_LEVEL) as *mut u16;
    if *shown as u32 != BANNER_WRITTEN.load(Ordering::Relaxed) {
        BANNER_DELTA.store((*cache).saturating_sub(*shown).min(1) as u32, Ordering::Relaxed);
    }
    let level = bar.level.saturating_sub(BANNER_DELTA.load(Ordering::Relaxed)).min(u16::MAX as u32);
    *shown = level as u16;
    BANNER_WRITTEN.store(level, Ordering::Relaxed);
    BANNER.store(true, Ordering::Relaxed);
    let r = if bar.hint_tab.is_empty() {
        h.banner.call(rec)
    } else {
        // the hint's key: the one that opens the mod's tab (none if it has no key)
        crate::native::with_key(crate::ui::key_of_tab(&bar.owner, &bar.hint_tab), || h.banner.call(rec))
    };
    BANNER.store(false, Ordering::Relaxed);
    r
}

/// A text as the text lookup hands it out, kept for good (the game may hold a text it looked
/// up until the frame is drawn).
fn leak(text: &str) -> Option<&'static str> {
    let mut texts = TEXTS.try_lock().ok()?;
    if let Some(&t) = texts.iter().find(|t| **t == text) {
        return Some(t);
    }
    let t: &'static str = Box::leak(text.to_owned().into_boxed_str());
    texts.push(t);
    Some(t)
}

unsafe fn theme_key(game_ui: usize, offset: usize) -> Option<u32> {
    let ui = *(game_ui as *const usize);
    let theme = if ui == 0 { 0 } else { *((ui + 0xc8) as *const usize) };
    (theme != 0).then(|| crate::station::fnv1a32(std::slice::from_raw_parts((theme + offset) as *const u8, 16)))
}

/// The mod's label for "Level" and "CHARACTER LEVEL" while a builder runs with its values,
/// and its hint for the level-up banner's "Invest Skill Points". Called from the text lookup
/// (`skilltree::loca_hook`); never blocks.
pub fn text_override(key: u32) -> Option<&'static str> {
    let builder = ACTIVE.load(Ordering::Relaxed);
    let banner = BANNER.load(Ordering::Relaxed);
    if !builder && !banner {
        return None;
    }
    let h = HOOKS.get()?;
    let is = |offset| unsafe { theme_key(h.game_ui, offset) } == Some(key);
    let bar = BAR.try_lock().ok()?.clone()?;
    if banner {
        return (is(THEME_INVEST) && !bar.hint.is_empty()).then(|| leak(&bar.hint)).flatten();
    }
    if is(THEME_LEVEL) {
        leak(&bar.label)
    } else if is(THEME_CHARACTER_LEVEL) {
        leak(&bar.label.to_uppercase())
    } else {
        None
    }
}

/// Gives the displays back to the game (between sessions).
pub fn clear() {
    if let Ok(mut bar) = BAR.try_lock() {
        *bar = None;
    }
}
