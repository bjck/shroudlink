//! Mod tiles in the Flame altar's menu (`ToClient::StationTile`, station "flame_altar").
//!
//! The altar menu (`doFlameAltarMenu()`, `FUN_7ff7b5edf420` in client 27093864) draws its
//! tiles one after another with the tile widget (`FUN_7ff7b5f585c0(tile, 0) -> clicked`);
//! a clicked tile names the HUD screen to open (`HudScreenType`: 0xd altar upgrade,
//! 0x10 `AltarReskill` ...), opened at the end through `FUN_7ff7b609e220(game_ui, screen)`.
//! The current screen is the byte the addon already reads (`Api::screen`).
//!
//! A mod tile is a copy of the game's Reskill tile with the mod's texts, drawn right
//! after it. Choosing it opens the Reskill screen with the mod's page in place of the
//! game's: the Reskill page builder (`FUN_7ff7b5fa1040()`) draws the mod's window then,
//! and the screen title (the Reskill tile's text) reads the tile's title.
//!
//! From that page a mod can show its own skill tree in the Reskill tree screen
//! (`ToClient::ReskillTree`, `HudScreenType::SkillTreeRespec`): the altar menu draws the
//! SKILLS page there in its reskill mode (`FUN_7ff7b5fe3600(1, 1)`), and `skilltree.rs` swaps
//! the mod's tree in as it does on the SKILLS page. The screen is pushed from the page's
//! next frame, since screens open only while the UI builds a frame.

use std::sync::{Mutex, OnceLock};

use chestsort_common::log;
use chestsort_common::scan::Module;
use retour::GenericDetour;
use shroudlink::ui::{Event, UiEvent};

use crate::native::{self, UiStr};

/// `FUN_7ff7b5f585c0(tile, flag) -> clicked`: one tile of the altar menu.
const SIG_TILE: &str = "48 8B C4 55 53 57 41 54 41 55 48 8D A8 68 FA FF FF";
/// `FUN_7ff7b609e220(game_ui, screen)`: queues a HUD screen (`HudScreenType`).
const SIG_OPEN_SCREEN: &str = "48 89 5C 24 10 48 89 74 24 18 57 48 81 EC 80 00 00 00";
/// `FUN_7ff7b5fa1040()`: the Reskill page of the altar ("reskillcLayoutParent").
const SIG_RESKILL_PAGE: &str = "4C 8B DC 55 57 49 8D AB 28 FA FF FF";
/// `FUN_7ff7b5d58810(game_ui, n)`: the altar calls it with 1 after every tile (it ends the
/// tile's entry in the focus order, for gamepads).
const SIG_TILE_END: &str = "40 55 56 48 83 EC 28 48 83 79 08 00";

/// `HudScreenType::AltarReskill`.
const SCREEN_RESKILL: u8 = 0x10;
/// `HudScreenType::SkillTreeRespec`: the Reskill tree ("Modify Skill Tree…").
const SCREEN_TREE: u8 = 0xb;
/// The Reskill tile's main text in the theme (`game_ui + 0xc8`): the flame altar's
/// `FbUiLocaMenuFlameAltar` sits at +0x9750 (client 27093864), `tileRespecMainText` at
/// +0x1f0 in it. A 16 byte text link; its key is FNV-1a 32 over those bytes.
const RESKILL_TEXT: usize = 0x9750 + 0x1f0;
/// The tile as the altar menu fills it: main text (a `UiStr`) at +0, the second line at
/// +0x18, the tile's look at +0x48; the rest are colours and flags. Copied whole.
const TILE_SIZE: usize = 0x100;
const TILE_TEXT: usize = 0;
const TILE_SUBTEXT: usize = 0x18;

type TileFn = unsafe extern "system" fn(tile: *mut u8, flag: u8) -> u8;
type OpenScreenFn = unsafe extern "system" fn(game_ui: usize, screen: u8) -> u64;
type PageFn = unsafe extern "system" fn();
type TileEndFn = unsafe extern "system" fn(game_ui: usize, n: u64);

struct Hooks {
    tile: GenericDetour<TileFn>,
    page: GenericDetour<PageFn>,
    open_screen: OpenScreenFn,
    tile_end: TileEndFn,
    game_ui: usize,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

/// A mod tile: owner, id, title, and the line under the title.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub owner: String,
    pub id: String,
    pub title: String,
    pub description: String,
}

struct State {
    tiles: Vec<Tile>,
    /// the tile whose page the Reskill screen shows now (None: the game's own page)
    active: Option<Tile>,
    /// the mod tree (owner, id) the Reskill tree screen shows, opened from the tile's page
    tree: Option<(String, String)>,
    /// the tree screen is to be pushed on the page's next frame
    open_tree: bool,
    /// the tree screen showed the tree: back on the page, it is done
    tree_shown: bool,
    /// the Reskill tile's text in the player's language, as the altar menu last showed it
    reskill_text: Option<String>,
}

static STATE: Mutex<State> = Mutex::new(State { tiles: Vec::new(), active: None, tree: None, open_tree: false, tree_shown: false, reskill_text: None });

pub fn install(module: &Module, game_ui: usize) -> Result<(), String> {
    let find = |sig: &str| module.find(sig);
    unsafe {
        let hooks = Hooks {
            tile: GenericDetour::new(std::mem::transmute::<usize, TileFn>(find(SIG_TILE)?), tile_hook).map_err(|e| e.to_string())?,
            page: GenericDetour::new(std::mem::transmute::<usize, PageFn>(find(SIG_RESKILL_PAGE)?), page_hook).map_err(|e| e.to_string())?,
            open_screen: std::mem::transmute::<usize, OpenScreenFn>(find(SIG_OPEN_SCREEN)?),
            tile_end: std::mem::transmute::<usize, TileEndFn>(find(SIG_TILE_END)?),
            game_ui,
        };
        let hooks = HOOKS.get_or_init(|| hooks);
        hooks.tile.enable().map_err(|e| e.to_string())?;
        hooks.page.enable().map_err(|e| e.to_string())?;
    }
    log!("station tiles: mods can add tiles to the Flame altar");
    Ok(())
}

pub fn uninstall() {
    if let Some(h) = HOOKS.get() {
        unsafe {
            let _ = h.tile.disable();
            let _ = h.page.disable();
        }
    }
}

/// Adds or replaces a mod's tile; an empty title removes it.
pub fn set_tile(tile: Tile) {
    let mut s = STATE.lock().unwrap();
    s.tiles.retain(|t| !(t.owner == tile.owner && t.id == tile.id));
    if !tile.title.is_empty() {
        log!("station: {} adds the altar tile '{}'", tile.owner, tile.title);
        s.tiles.push(tile);
    }
}

/// Whether a mod window is a tile's page (shown at the altar, not on the MODS page).
pub fn is_page(owner: &str, id: &str) -> bool {
    STATE.lock().is_ok_and(|s| s.tiles.iter().any(|t| t.owner == owner && t.id == id))
}

/// A mod asks to show its tree `id` in the Reskill tree screen (from its tile's page).
pub fn open_tree(owner: &str, id: &str) {
    let mut s = STATE.lock().unwrap();
    if s.active.as_ref().is_some_and(|t| t.owner == owner) {
        log!("station: {owner} shows its tree '{id}' in the reskill tree");
        s.tree = Some((owner.to_owned(), id.to_owned()));
        s.open_tree = true;
        s.tree_shown = false;
    }
}

/// The mod tree the Reskill tree screen shows now, if one does. Never blocks.
pub fn reskill_tree() -> Option<(String, String)> {
    let on_tree = native::api().is_some_and(|api| unsafe { api.screen() } == SCREEN_TREE);
    if !on_tree {
        return None;
    }
    let mut s = STATE.try_lock().ok()?;
    let tree = s.tree.clone()?;
    s.tree_shown = true;
    Some(tree)
}

pub(crate) fn fnv1a32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5u32, |h, &b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

/// The text key of the Reskill tile's title.
unsafe fn reskill_key(game_ui: usize) -> Option<u32> {
    let ui = *(game_ui as *const usize);
    let theme = *((ui + 0xc8) as *const usize);
    (theme != 0).then(|| fnv1a32(std::slice::from_raw_parts((theme + RESKILL_TEXT) as *const u8, 16)))
}

unsafe fn str_of(text: *const UiStr) -> String {
    let (ptr, len) = *(text as *const (*const u8, usize));
    if ptr.is_null() || len > 4096 {
        return String::new();
    }
    String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
}

/// Tile titles as the text lookup hands them out: kept for good (one per title), as the
/// game may hold a text it looked up until the frame is drawn.
static TITLES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// The title the Reskill screens show instead of the game's, while a tile's page (or the
/// tree it opened) is open. Called from the text lookup (`skilltree::loca_hook`); never
/// blocks.
pub fn text_override(key: u32) -> Option<&'static str> {
    let h = HOOKS.get()?;
    let (title, tree) = {
        let s = STATE.try_lock().ok()?;
        (s.active.as_ref()?.title.clone(), s.tree.is_some())
    };
    let screen = native::api().map_or(0, |api| unsafe { api.screen() });
    let on_page = screen == SCREEN_RESKILL || (tree && screen == SCREEN_TREE);
    if !on_page || unsafe { reskill_key(h.game_ui) } != Some(key) {
        return None;
    }
    let mut titles = TITLES.try_lock().ok()?;
    if let Some(&t) = titles.iter().find(|&&t| t == title) {
        return Some(t);
    }
    let t: &'static str = Box::leak(title.into_boxed_str());
    titles.push(t);
    Some(t)
}

/// The Reskill tree screen's title (its own text key, the same word as the tile) reads the
/// tile's title while it shows a mod tree. `text` is what the lookup found; never blocks.
pub unsafe fn retitle(text: *const UiStr) -> Option<&'static str> {
    if native::api().map_or(0, |api| api.screen()) != SCREEN_TREE {
        return None;
    }
    let title = {
        let s = STATE.try_lock().ok()?;
        s.tree.as_ref()?;
        let reskill = s.reskill_text.as_ref()?;
        if !str_of(text).eq_ignore_ascii_case(reskill) {
            return None;
        }
        s.active.as_ref()?.title.clone()
    };
    let mut titles = TITLES.try_lock().ok()?;
    if let Some(&t) = titles.iter().find(|&&t| t == title) {
        return Some(t);
    }
    let t: &'static str = Box::leak(title.into_boxed_str());
    titles.push(t);
    Some(t)
}

unsafe extern "system" fn tile_hook(tile: *mut u8, flag: u8) -> u8 {
    let h = HOOKS.get().unwrap();
    let clicked = h.tile.call(tile, flag);
    // the Reskill tile, told by its title: the mod tiles follow it
    let Some(key) = reskill_key(h.game_ui) else { return clicked };
    let tiles = {
        let Ok(mut s) = STATE.try_lock() else { return clicked };
        if s.tiles.is_empty() {
            return clicked;
        }
        // tiles are drawn on the altar's first screen only: no mod page is open now
        s.active = None;
        s.tree = None;
        s.tiles.clone()
    };
    let Some(reskill) = native::text_of(key) else { return clicked };
    if let Ok(mut s) = STATE.try_lock() {
        if s.reskill_text.as_deref() != Some(reskill.as_str()) {
            s.reskill_text = Some(reskill.clone());
        }
    }
    if str_of(tile.add(TILE_TEXT) as *const UiStr) != reskill {
        return clicked;
    }
    let mut chosen = None;
    for t in tiles.iter().filter(|t| crate::switches::is_on(&t.owner)) {
        let mut copy = [0u8; TILE_SIZE];
        std::ptr::copy_nonoverlapping(tile, copy.as_mut_ptr(), TILE_SIZE);
        // the texts outlive the call: the game keeps no pointer to them past the frame
        let (title, line) = (UiStr::hashed(&t.title), UiStr::hashed(&t.description));
        std::ptr::write_unaligned(copy.as_mut_ptr().add(TILE_TEXT) as *mut UiStr, title);
        std::ptr::write_unaligned(copy.as_mut_ptr().add(TILE_SUBTEXT) as *mut UiStr, line);
        (h.tile_end)(*(h.game_ui as *const usize), 1);
        if h.tile.call(copy.as_mut_ptr(), flag) != 0 {
            chosen = Some(t.clone());
        }
    }
    if let Some(t) = chosen {
        log!("station: altar tile '{}' of {} chosen", t.title, t.owner);
        crate::link::send(UiEvent { window: t.id.clone(), node: "open".into(), event: Event::Menu }.to_message(&t.owner));
        STATE.lock().unwrap().active = Some(t);
        (h.open_screen)(*(h.game_ui as *const usize), SCREEN_RESKILL);
    }
    clicked
}

unsafe extern "system" fn page_hook() {
    let h = HOOKS.get().unwrap();
    let (active, open_tree) = {
        let Ok(mut s) = STATE.lock() else { return h.page.call() };
        let open_tree = std::mem::take(&mut s.open_tree);
        if !open_tree && std::mem::take(&mut s.tree_shown) {
            // back from the tree screen
            s.tree = None;
        }
        (s.active.clone(), open_tree)
    };
    let (Some(tile), Some(api)) = (active, native::api()) else {
        h.page.call();
        return;
    };
    if open_tree {
        (h.open_screen)(*(h.game_ui as *const usize), SCREEN_TREE);
    }
    crate::ui::draw_station_page(api, &tile.owner, &tile.id);
}

// a tile's texts are written as `UiStr`s
const _: () = assert!(std::mem::size_of::<UiStr>() == 0x18);
