//! Windows that server mods open on this client (`"mod":"ui"` messages), drawn
//! with the game's own widgets (`native`) inside the game's UI pass.
//!
//! Mod windows are interactive only while a screen with a mouse cursor is open
//! (inventory / chest screens); otherwise a small status line sits on the HUD.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use chestsort_common::log;
use serde_json::Value;
use shroudlink::ui::{Event, HudRow, MenuEntry, Node, ToClient, TreeLink, TreeNode, UiEvent, Window};

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::native::{Api, Frame, Layer, UiStr, LAYER_HUD, LAYER_PAGE, LAYER_POPUP, STYLE_TAB_TEXT, STYLE_TITLE, STYLE_TOP_TAB};

mod page;

pub struct OpenWindow {
    pub owner: String,
    pub window: Window,
}

#[derive(Default)]
pub struct UiState {
    pub windows: Vec<OpenWindow>,
    pub menu: Vec<(String, MenuEntry)>,
    /// rows mods add to the chest screen's backpack panel: (owner, id, nodes)
    sections: Vec<(String, String, Vec<Node>)>,
    /// HUD messages and when they arrived
    notes: Vec<(String, Instant)>,
    /// HUD panels of mods, drawn in this order
    huds: Vec<Hud>,
    /// The HUD panel being dragged: its key and its offsets when the drag began
    drag: Option<(String, (f32, f32))>,
    last_screen: u8,
    /// mod tabs after MODS in the player menu: (owner, entry id, label)
    /// mod tabs: owner, id, label, key letter
    pub tabs: Vec<(String, String, String, Option<char>)>,
    /// mod skill trees: owner, id, version (changes with every update), nodes, links
    pub trees: Vec<(String, String, u64, Vec<TreeNode>, Vec<TreeLink>)>,
    /// their point counters ([in use, available]) and emblem tints, by owner and id
    pub tree_extras: Vec<(String, String, Option<[u32; 2]>, Option<u32>)>,
}

#[derive(Clone)]
struct Hud {
    owner: String,
    id: String,
    title: String,
    rows: Vec<HudRow>,
    /// where it was drawn last (UI units), for test automation
    rect: [f32; 4],
}

impl Hud {
    fn key(&self) -> String {
        format!("{}/{}", self.owner, self.id)
    }
}

pub static UI: Mutex<UiState> = Mutex::new(UiState { windows: Vec::new(), menu: Vec::new(), sections: Vec::new(), notes: Vec::new(), huds: Vec::new(), drag: None, last_screen: 0, tabs: Vec::new(), trees: Vec::new(), tree_extras: Vec::new() });
static TREE_VERSION: AtomicU64 = AtomicU64::new(1);

/// What the UI shows, for test automation.
pub fn snapshot() -> Value {
    let ui = UI.lock().unwrap();
    serde_json::json!({
        "screen": ui.last_screen,
        "page_open": mods_page_open(),
        "menu": ui.menu.iter().map(|(o, e)| serde_json::json!({ "owner": o, "id": e.id, "label": e.label })).collect::<Vec<_>>(),
        "windows": ui.windows.iter().map(|w| serde_json::json!({ "owner": w.owner, "id": w.window.id, "title": w.window.title })).collect::<Vec<_>>(),
        "sections": ui.sections.iter().map(|(o, i, _)| format!("{o}/{i}")).collect::<Vec<_>>(),
        "notes": ui.notes.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>(),
        "off": crate::switches::off(),
        "huds": ui.huds.iter().map(|h| serde_json::json!({ "key": h.key(), "title": h.title, "rect": h.rect, "rows": h.rows.iter().map(|r| format!("{} {}", r.label, r.value)).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "search": SEARCH.lock().unwrap().clone(),
        "search_open": SEARCH_OPEN.load(Ordering::Relaxed),
    })
}

/// How long a notification stays, and how many are shown at once.
const NOTE_SECONDS: u64 = 8;
/// Toasts on screen at once; older ones make room.
const NOTES_MAX: usize = 3;
/// Width of mod sections in the backpack panel (the search field's row).
const SECTION_WIDTH: f32 = 530.0;

/// HUD panels: width, background (plain blue panel, see-through), bars, and the default
/// distance from the bottom right corner (above the game's own HUD there).
const HUD_WIDTH: f32 = 340.0;
const HUD_PADDING: [f32; 4] = [14.0, 8.0, 14.0, 10.0];
const HUD_STYLE: u32 = 5;
const HUD_ALPHA: f32 = 0.55;
const HUD_BAR_HEIGHT: f32 = 10.0;
/// Style 0 draws a thin gold line with round ends (4 to 7 are blue strips that spill
/// out to the left, 8 to 10 gold ornaments and frames).
const HUD_BAR_STYLE: u32 = 0;
const HUD_BAR_ALPHA: f32 = 1.0;
/// Labels longer than this are cut, so they do not run into the value.
const HUD_LABEL_CHARS: usize = 16;
const HUD_OFFSET: (f32, f32) = (40.0, 260.0);
/// Where the player dragged HUD panels to: `{"meter/dps": [right, bottom]}` in UI units.
const HUD_FILE: &str = "shroudlink_hud.json";

/// Gameplay without a menu; every other screen (journal 0x04, inventories, ...) shows a cursor.
const SCREEN_GAMEPLAY: u8 = 0x01;
/// `HudScreenType::TextChat`: the chat's input line is open (Enter), until it is sent or cancelled.
const SCREEN_TEXT_CHAT: u8 = 0x2b;


const SLOT_SIZE: f32 = 64.0;
const SLOT_GAP: f32 = 4.0;
const PADDING: [f32; 4] = [24.0, 18.0, 24.0, 18.0];
const SPACING: f32 = 8.0;
/// Approximate heights in UI units, used to size panels (frames without a height fill their parent).
const TEXT_HEIGHT: f32 = 30.0;
const TITLE_HEIGHT: f32 = 40.0;
const SEPARATOR_HEIGHT: f32 = 10.0;
/// The MODS page below the player menu tab row.
const PAGE_WIDTH: f32 = 1800.0;
const PAGE_HEIGHT: f32 = 880.0;
const PAGE_TOP: f32 = 140.0;
const PAGE_LIST_WIDTH: f32 = 340.0;
/// Background of the MODS page: the plain blue panel.
const PAGE_STYLE: u32 = 7;
const PAGE_ALPHA: f32 = 0.97;
/// Entries per column of a list node.
const LIST_ROWS: usize = 6;

/// UI frames drawn so far; the MODS tab records the frame it was drawn in, so the
/// page is only shown while the player menu is actually on screen.
static FRAME: AtomicU64 = AtomicU64::new(0);
static TAB_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
static PAGE_OPEN: AtomicBool = AtomicBool::new(false);
/// Key of the focused text field (0: none); while set the keyboard goes to it.
static FOCUS: AtomicU64 = AtomicU64::new(0);
const TEXT_INPUT_WIDTH: f32 = 520.0;
const TEXT_INPUT_MAX: usize = 64;
/// Background of text fields: blue panel with a fine edge.
/// Index into the mod menu of the entry shown on the page.
static PAGE_SELECTED: AtomicU64 = AtomicU64::new(0);
/// The mod tab whose page is open (index into `UiState::tabs`); `NO_TAB`: the MODS page
/// with its list of mods.
static PAGE_TAB: AtomicU64 = AtomicU64::new(NO_TAB);
const NO_TAB: u64 = u64::MAX;

/// Development hot reload: the page state survives in the process environment.
const PAGE_VAR: &str = "SHROUDLINK_PAGE";

pub fn restore_page() {
    if let Some((open, selected)) = std::env::var(PAGE_VAR).ok().and_then(|v| {
        let (o, s) = v.split_once(':')?;
        Some((o == "1", s.parse::<u64>().ok()?))
    }) {
        PAGE_OPEN.store(open, Ordering::Relaxed);
        PAGE_SELECTED.store(selected, Ordering::Relaxed);
    }
}

fn save_page() {
    std::env::set_var(PAGE_VAR, format!("{}:{}", mods_page_open() as u8, PAGE_SELECTED.load(Ordering::Relaxed)));
}

/// Item search of inventory and chest screens (lower case); slots that do not
/// match are drawn faded while it is not empty.
static SEARCH: Mutex<String> = Mutex::new(String::new());
const SEARCH_KEY: &str = "shroudlinkItemSearch";
/// Screens of chests and other storages (the chest screen dispatches on 0x16, 0x1c and 0x29).
const CHEST_SCREENS: [u8; 3] = [0x16, 0x1c, 0x29];
const SEARCH_ROW_WIDTH: f32 = 210.0;
/// The open search field below the title, and the room the slot grid makes for it.
const SEARCH_FIELD_WIDTH: f32 = 470.0;

/// Position of the search inside the backpack panel's header (UI units from its top left).
const SEARCH_LEFT: f32 = 60.0;
const SEARCH_TOP: f32 = 44.0;
/// Panel whose header gets the search (0: backpack on the chest screen).
const SEARCH_PANEL: u8 = 0;
/// The search field is shown (otherwise only the "Search" label).
static SEARCH_OPEN: AtomicBool = AtomicBool::new(false);
/// A chest screen is shown: only there the search greys out slots.
static SEARCH_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Runs `f` with the active item search, if any.
pub fn with_search<R>(f: impl FnOnce(&str) -> R) -> Option<R> {
    if !SEARCH_ACTIVE.load(Ordering::Relaxed) {
        return None;
    }
    let query = SEARCH.lock().unwrap();
    (!query.trim().is_empty()).then(|| f(&query.to_lowercase()))
}

pub fn mods_page_open() -> bool {
    PAGE_OPEN.load(Ordering::Relaxed)
}

/// The MODS page with its list of mods is open (not a mod tab's page).
pub fn mods_list_open() -> bool {
    mods_page_open() && PAGE_TAB.load(Ordering::Relaxed) == NO_TAB
}

/// The open mod tab shows a skill tree (the game's SKILLS page with the mod's nodes).
pub fn tree_tab_open() -> bool {
    shown_tree_key().is_some()
}

fn shown_tree_key() -> Option<(String, String)> {
    // the altar's Reskill tree, opened from a mod's tile page
    if let Some((owner, id)) = crate::station::reskill_tree() {
        let ui = UI.lock().unwrap();
        return ui.trees.iter().any(|t| t.0 == owner && t.1 == id).then_some((owner, id));
    }
    if !mods_page_open() {
        return None;
    }
    let ui = UI.lock().unwrap();
    let (owner, id, ..) = ui.tabs.get(PAGE_TAB.load(Ordering::Relaxed) as usize)?;
    ui.trees.iter().any(|t| &t.0 == owner && &t.1 == id).then(|| (owner.clone(), id.clone()))
}

/// The shown mod tree's point counter ([in use, available]) and emblem tint.
pub fn shown_tree_extras() -> Option<(Option<[u32; 2]>, Option<u32>)> {
    let (owner, id) = shown_tree_key()?;
    UI.lock().unwrap().tree_extras.iter().find(|t| t.0 == owner && t.1 == id).map(|t| (t.2, t.3))
}

/// The mod tree to show on the SKILLS page now: owner, id, version, nodes, links.
pub fn shown_tree() -> Option<(String, String, u64, Vec<TreeNode>, Vec<TreeLink>)> {
    let (owner, id) = shown_tree_key()?;
    UI.lock().unwrap().trees.iter().find(|t| t.0 == owner && t.1 == id).cloned()
}

/// Labels of the mod tabs and whether each one's page is open.
pub fn mod_tabs() -> Vec<(String, bool, Option<char>)> {
    let open = if mods_page_open() { PAGE_TAB.load(Ordering::Relaxed) } else { NO_TAB };
    UI.lock().unwrap().tabs.iter().enumerate().map(|(i, t)| (t.2.clone(), open == i as u64, t.3)).collect()
}

/// The key letter of a mod's tab (none while the UI state is busy).
pub fn key_of_tab(owner: &str, id: &str) -> Option<char> {
    UI.try_lock().ok()?.tabs.iter().find(|t| t.0 == owner && t.1 == id)?.3
}

/// The letter that opens a mod tab: `shroudlink_keys.json` `{"<tab id>": "P"}` (an empty
/// string: none), else the mod's suggestion; never the MODS key.
fn tab_key(id: &str, suggested: &str) -> Option<char> {
    let chosen = crate::input::key_settings()[id].as_str().unwrap_or(suggested);
    chosen.chars().next().map(|c| c.to_ascii_uppercase()).filter(|c| c.is_ascii_uppercase() && *c != crate::input::mods_key())
}

fn publish_tab_keys(tabs: &[(String, String, String, Option<char>)]) {
    crate::input::set_tab_keys(tabs.iter().filter_map(|t| t.3).fold(0, |m, c| m | 1 << (c as u32 - 'A' as u32)));
}

/// A mod tab was clicked: its page opens (a second click closes it).
pub fn mod_tab_clicked(index: usize) {
    if mods_page_open() && PAGE_TAB.load(Ordering::Relaxed) == index as u64 {
        set_page_open(false);
        return;
    }
    let Some((owner, id, label, _)) = UI.lock().unwrap().tabs.get(index).cloned() else { return };
    log!("ui: {owner} tab '{label}' opened");
    PAGE_TAB.store(index as u64, Ordering::Relaxed);
    PAGE_OPEN.store(true, Ordering::Relaxed);
    save_page();
    crate::link::send(UiEvent { window: String::new(), node: id, event: Event::Menu }.to_message(&owner));
}

/// Draws the MODS tab inside the player menu tab row (called from the tab widget hook)
/// when the game cannot draw it as one of its own tabs (`native::draw_native_mods_tab`).
pub fn draw_mods_tab(api: &Api) {
    mods_tab_drawn();
    let label = if mods_page_open() { "» Mods «" } else { "Mods" };
    unsafe {
        // like the game's tabs: the key above the name
        let mut tab = Frame::new();
        api.open_column(&mut tab, &UiStr::name("shroudlinkModsTabColumn"), 2.0);
        api.set_alignment(&tab, 0x0101);
        let mut cap = Frame::new();
        api.open_column(&mut cap, &UiStr::name("shroudlinkModsTabKey"), 0.0);
        api.set_size(&cap, 26.0, 26.0);
        api.set_padding(&cap, [7.0, 1.0, 0.0, 0.0]);
        page::boxed(api, &mut cap, page::BOX, Some(page::RIM));
        api.text(&crate::input::mods_key().to_string(), STYLE_TAB_TEXT);
        api.close_frame(&mut cap);
        let clicked = api.text_button(label, STYLE_TOP_TAB, shroudlink::string_id(b"shroudlinkModsTab"));
        api.close_frame(&mut tab);
        if clicked {
            mods_tab_clicked();
        }
        for (i, (label, open, _)) in mod_tabs().into_iter().enumerate() {
            let label = if open { format!("» {label} «") } else { label };
            if api.text_button(&label, STYLE_TOP_TAB, shroudlink::string_id(format!("shroudlinkModTab{i}").as_bytes())) {
                mod_tab_clicked(i);
            }
        }
    }
}

/// The MODS tab was drawn this frame: the player menu is open.
pub fn mods_tab_drawn() {
    TAB_FRAME.store(FRAME.load(Ordering::Relaxed), Ordering::Relaxed);
}

/// The MODS tab was clicked: its page opens or closes; from a mod tab's page it switches
/// to the MODS page.
pub fn mods_tab_clicked() {
    if mods_page_open() && PAGE_TAB.load(Ordering::Relaxed) != NO_TAB {
        PAGE_TAB.store(NO_TAB, Ordering::Relaxed);
        set_page_open(true);
    } else {
        set_page_open(!mods_page_open());
    }
}

/// Opens or closes the MODS page in the player menu (as a click on its tab does).
fn set_page_open(open: bool) {
    PAGE_OPEN.store(open, Ordering::Relaxed);
    if !open {
        PAGE_TAB.store(NO_TAB, Ordering::Relaxed);
    }
    save_page();
    if open {
        if let Some((owner, entry)) = UI.lock().unwrap().menu.get(PAGE_SELECTED.load(Ordering::Relaxed) as usize).cloned() {
            crate::link::send(UiEvent { window: String::new(), node: entry.id, event: Event::Menu }.to_message(&owner));
        }
    }
}

/// A game tab was clicked (or stepped to with Q/E) while the MODS page was open: the
/// player menu shows that tab's page again.
pub fn game_tab_chosen() {
    PAGE_OPEN.store(false, Ordering::Relaxed);
    PAGE_TAB.store(NO_TAB, Ordering::Relaxed);
    save_page();
}

/// The MODS key (None) or a mod tab's key (its index) was pressed while playing: the player
/// menu is opening, that page follows (until this time).
static OPEN_WITH_MENU: Mutex<Option<(Instant, Option<usize>)>> = Mutex::new(None);

fn handle(message: &Value) {
    let mut m = message.clone();
    if let Some(o) = m.as_object_mut() {
        o.remove("mod");
    }
    let op: ToClient = match serde_json::from_value(m) {
        Ok(op) => op,
        Err(e) => {
            log!("ui: unsupported message ({e})");
            return;
        }
    };
    let mut ui = UI.lock().unwrap();
    match op {
        ToClient::Open { owner, window } => {
            log!("ui: {owner} opens '{}' ({} nodes, {} bytes)", window.id, window.content.len(), message.to_string().len());
            ui.windows.retain(|w| !(w.owner == owner && w.window.id == window.id));
            ui.windows.push(OpenWindow { owner, window });
        }
        ToClient::Close { owner, id } => ui.windows.retain(|w| !(w.owner == owner && w.window.id == id)),
        ToClient::Entries { owner, entries } => {
            ui.menu.retain(|(o, _)| *o != owner);
            ui.menu.extend(entries.into_iter().map(|e| (owner.clone(), e)));
        }
        // inventory building blocks: the slot module keeps them (its own lock)
        ToClient::SlotKeys { owner, keys } => {
            drop(ui);
            crate::slots::set_keys(owner, keys);
        }
        ToClient::Marks { owner, marks } => {
            drop(ui);
            crate::slots::set_marks(owner, marks);
        }
        ToClient::Store { owner, data } => {
            drop(ui);
            crate::slots::store(&owner, data);
        }
        ToClient::Section { owner, id, nodes } => {
            ui.sections.retain(|(o, i, _)| !(*o == owner && *i == id));
            if !nodes.is_empty() {
                ui.sections.push((owner, id, nodes));
            }
        }
        ToClient::Hud { owner, id, title, rows } => {
            let at = ui.huds.iter().position(|h| h.owner == owner && h.id == id);
            match (at, rows.is_empty()) {
                (Some(i), true) => drop(ui.huds.remove(i)),
                (Some(i), false) => (ui.huds[i].title, ui.huds[i].rows) = (title, rows),
                (None, false) => {
                    log!("ui: {owner} shows HUD panel {id}");
                    ui.huds.push(Hud { owner, id, title, rows, rect: [0.0; 4] });
                }
                (None, true) => {}
            }
        }
        ToClient::Tab { owner, id, label, key } => {
            let at = ui.tabs.iter().position(|t| t.0 == owner && t.1 == id);
            let key = tab_key(&id, &key);
            match (at, label.is_empty()) {
                (Some(i), true) => {
                    ui.tabs.remove(i);
                    PAGE_TAB.store(NO_TAB, Ordering::Relaxed);
                }
                (Some(i), false) => {
                    ui.tabs[i].2 = label;
                    ui.tabs[i].3 = key;
                }
                (None, false) => {
                    log!("ui: {owner} adds the tab '{label}' (key {key:?})");
                    ui.tabs.push((owner, id, label, key));
                }
                (None, true) => {}
            }
            publish_tab_keys(&ui.tabs);
        }
        ToClient::SkillTree { owner, id, nodes, links, points, tint } => {
            ui.trees.retain(|t| !(t.0 == owner && t.1 == id));
            ui.tree_extras.retain(|t| !(t.0 == owner && t.1 == id));
            if !nodes.is_empty() {
                ui.tree_extras.push((owner.clone(), id.clone(), points, tint));
                let version = TREE_VERSION.fetch_add(1, Ordering::Relaxed);
                ui.trees.push((owner, id, version, nodes, links));
            }
        }
        ToClient::StationTile { owner, station, id, title, description } => {
            drop(ui);
            if station == shroudlink::ui::STATION_FLAME_ALTAR {
                crate::station::set_tile(crate::station::Tile { owner, id, title, description });
            } else {
                log!("ui: {owner} wants a tile at the unknown station '{station}'");
            }
        }
        ToClient::ReskillTree { owner, id } => {
            drop(ui);
            crate::station::open_tree(&owner, &id);
        }
        ToClient::LevelBar { owner, label, level, xp, required, hint, hint_tab, color } => {
            let color = crate::levelbar::parse_color(&color);
            crate::levelbar::set(crate::levelbar::Bar { owner, label, level, xp, required, hint, hint_tab, color })
        }
        ToClient::Movement { owner, extra_jumps, extra_updrafts, updraft_recharge } => crate::movement::grant(owner, extra_jumps, extra_updrafts, updraft_recharge),
        ToClient::Notify { owner, text } => {
            log!("ui: {owner} notifies \"{text}\"");
            if !crate::switches::is_on(&owner) {
                return;
            }
            add_note(&mut ui.notes, text);
            let excess = ui.notes.len().saturating_sub(NOTES_MAX);
            ui.notes.drain(..excess);
        }
    }
}

pub fn install() {
    restore_page();
    crate::link::on_message("ui", handle);
}

/// Called every client frame on the game thread.
pub fn tick() {}

static DRAWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Collected while drawing, sent after the UI lock is released.
struct Pending {
    events: Vec<(String, UiEvent)>,
    closed: Vec<(String, String)>,
}

/// Per-frame drawing state: hands out frame keys. The game identifies frames by
/// key across frames, so every frame needs its own, stable key; drawing in the
/// same order each frame keeps the counter stable.
struct Draw<'a> {
    api: &'a Api,
    next_key: u64,
}

impl Draw<'_> {
    /// Key for fixed scaffolding frames, drawn in the same order every frame.
    fn key(&mut self, name: &'static str) -> UiStr {
        self.next_key += 1;
        UiStr::keyed(name, self.next_key)
    }
}

/// Key derived from what a frame shows (owner/window/node path or id, plus an index),
/// so it stays the same when other content changes. The game keeps hover and press
/// state per key: a key that moves to another button makes that button fire.
fn ident(name: &'static str, scope: &str, index: u64) -> UiStr {
    UiStr::keyed(name, shroudlink::string_id(scope.as_bytes()) ^ index.wrapping_mul(0x2545_f491_4f6c_dd1d))
}

/// Draws mod UI after the game's own UI for this frame.
pub fn draw(api: &Api) {
    let screen = unsafe { api.screen() };
    if screen == SCREEN_TEXT_CHAT {
        // typing a chat message: the mods' keys are letters like any other
        crate::input::set_game_keys_off();
    }
    let mut pending = Pending { events: Vec::new(), closed: Vec::new() };
    {
        let mut ui = UI.lock().unwrap();
        if screen != ui.last_screen {
            log!("ui: screen {:#04x} -> {screen:#04x}", ui.last_screen);
            ui.last_screen = screen;
        }
        if screen == 0 {
            // between sessions: the next server may not send a level
            crate::levelbar::clear();
            return;
        }
        let frame = FRAME.fetch_add(1, Ordering::Relaxed);
        let menu_visible = TAB_FRAME.load(Ordering::Relaxed) == frame;
        // the MODS key: in the player menu it opens the page, while playing the menu first
        if crate::input::take_mods_key() {
            log!("ui: mods key on screen {screen:#04x}, menu {menu_visible}");
            if menu_visible {
                drop(ui);
                set_page_open(!mods_page_open());
                ui = UI.lock().unwrap();
            } else if screen == SCREEN_GAMEPLAY {
                crate::input::press_menu_key();
                *OPEN_WITH_MENU.lock().unwrap() = Some((Instant::now() + Duration::from_secs(2), None));
            }
        }
        // a mod tab's key: its page, the same way
        let pressed = crate::input::take_tab_keys();
        if pressed != 0 {
            let tab = ui.tabs.iter().position(|t| t.3.is_some_and(|c| pressed & 1 << (c as u32 - 'A' as u32) != 0));
            log!("ui: tab key for tab {tab:?} on screen {screen:#04x}, menu {menu_visible}");
            if let Some(i) = tab {
                if menu_visible {
                    drop(ui);
                    mod_tab_clicked(i);
                    ui = UI.lock().unwrap();
                } else if screen == SCREEN_GAMEPLAY {
                    crate::input::press_menu_key();
                    *OPEN_WITH_MENU.lock().unwrap() = Some((Instant::now() + Duration::from_secs(2), Some(i)));
                }
            }
        }
        let waiting = OPEN_WITH_MENU.lock().unwrap().filter(|(until, _)| Instant::now() < *until);
        if let Some((_, target)) = waiting.filter(|_| menu_visible) {
            *OPEN_WITH_MENU.lock().unwrap() = None;
            drop(ui);
            match target {
                Some(i) => mod_tab_clicked(i),
                None => set_page_open(true),
            }
            ui = UI.lock().unwrap();
        }
        if mods_page_open() && !menu_visible {
            // player menu closed (a game tab chosen closes the page in the player menu hook)
            PAGE_OPEN.store(false, Ordering::Relaxed);
            PAGE_TAB.store(NO_TAB, Ordering::Relaxed);
            save_page();
        }
        let page = mods_page_open() && menu_visible;
        // mod windows live on the MODS page only; they never float over other screens
        if DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 3600 == 0 {
            log!("ui: screen {screen:#04x} page={page} menu={} open={}", ui.menu.len(), ui.windows.len());
        }
        let mut d = Draw { api, next_key: 0 };
        // item search only where inventories are shown: chest screens and the backpack tab
        // the chest screen embeds the item search in its backpack panel (after_panel_header)
        let search = !page && CHEST_SCREENS.contains(&screen);
        crate::input::arm_search_hotkey(search);
        // slot keys (chestsort's L) act on any menu screen (not while playing, not on the MODS page)
        crate::input::allow_slot_keys(!page && screen != SCREEN_GAMEPLAY);
        // the search term stays across chests (looking for something means opening many)
        SEARCH_ACTIVE.store(search, Ordering::Relaxed);
        if !page && !search && FOCUS.swap(0, Ordering::Relaxed) != 0 {
            crate::input::set_focus(false);
        }
        ui.notes.retain(|(_, at)| at.elapsed() < Duration::from_secs(NOTE_SECONDS));
        // a mod tree's tab shows the game's SKILLS page itself: nothing of ours over it
        let tree_page = ui.tabs.get(PAGE_TAB.load(Ordering::Relaxed) as usize).is_some_and(|t| ui.trees.iter().any(|tr| tr.0 == t.0 && tr.1 == t.1));
        unsafe {
            if page && tree_page {
            } else if page {
                draw_page(&mut d, &mut ui, &mut pending);
                // the game's tooltip opens its own layer above the page
                api.draw_item_tip();
            } else {
                draw_huds(&mut d, &mut ui, screen != SCREEN_GAMEPLAY);
                if screen == SCREEN_GAMEPLAY {
                    draw_updraft_count(api, frame);
                }
            }
            draw_notes(&mut d, &mut ui.notes, screen != SCREEN_GAMEPLAY);
        }
        for (owner, id) in &pending.closed {
            ui.windows.retain(|w| !(&w.owner == owner && &w.window.id == id));
        }
    }
    // an L press is meant for the slot under the cursor in the frame it happened
    crate::input::clear_slot_key();
    crate::automation::end_frame();
    for (owner, event) in pending.events {
        log!("ui: event {owner}/{}/{} {:?}", event.window, event.node, event.event);
        crate::link::send(event.to_message(&owner));
    }
}

/// The chest screen draws an inventory panel header (title row); index 0 is the backpack.
/// The item search is embedded right below it, inside the panel's own layout, so the
/// game moves the slot grid down instead of anything covering it.
pub fn after_panel_header(api: &Api, index: u8) {
    if index != SEARCH_PANEL {
        return;
    }
    let key = ident(SEARCH_KEY, "client", 0);
    if crate::input::search_requested() {
        SEARCH_OPEN.store(true, Ordering::Relaxed);
        FOCUS.store(key.id(), Ordering::Relaxed);
        crate::input::set_focus(true);
    }
    if SEARCH_OPEN.load(Ordering::Relaxed) {
        return; // the field is drawn below the title (before_backpack_grid)
    }
    unsafe {
        // the panel container overlays this frame: a full-size wrapper with padding puts the
        // label into the title line, left of the centred title
        let mut wrapper = Frame::new();
        api.open_column(&mut wrapper, &ident("shroudlinkSearchWrapper", "client", 0), 0.0);
        api.set_alignment(&wrapper, 0x0101);
        api.set_padding(&wrapper, [SEARCH_LEFT, SEARCH_TOP, 0.0, 0.0]);
        let mut row = Frame::new();
        api.open_row(&mut row, &ident("shroudlinkSearchRow", "client", 0), 8.0);
        api.set_size(&row, SEARCH_ROW_WIDTH, TEXT_HEIGHT + 12.0);
        if api.text_button("Search ( / )", STYLE_TAB_TEXT, ident("shroudlinkSearchOpen", "client", 0).id()) {
            SEARCH_OPEN.store(true, Ordering::Relaxed);
            FOCUS.store(key.id(), Ordering::Relaxed);
            crate::input::set_focus(true);
        }
        api.close_frame(&mut row);
        api.close_frame(&mut wrapper);
    }
}

/// HUD messages from mods, top centre, newest last.
/// A message of the addon itself, shown like a mod's.
pub fn note(text: String) {
    let mut ui = UI.lock().unwrap();
    let excess = ui.notes.len().saturating_sub(NOTES_MAX - 1);
    ui.notes.drain(..excess);
    add_note(&mut ui.notes, text);
}

/// Adds a toast; the same message again replaces the older one and counts: "… (×2)".
fn add_note(notes: &mut Vec<(String, Instant)>, text: String) {
    let repeats = |shown: &str| -> Option<u32> {
        let rest = shown.strip_prefix(text.as_str())?;
        if rest.is_empty() {
            return Some(1);
        }
        rest.strip_prefix(" (×")?.strip_suffix(')')?.parse().ok()
    };
    match notes.iter().position(|(shown, _)| repeats(shown).is_some()) {
        Some(i) => {
            let n = repeats(&notes.remove(i).0).unwrap_or(1) + 1;
            notes.push((format!("{text} (×{n})"), Instant::now()));
        }
        None => notes.push((text, Instant::now())),
    }
}

/// Messages of mods as toasts: at the top while playing; over menus (`over_menu`) at the
/// bottom, above the game's key hints, where they cover no page title.
unsafe fn draw_notes(d: &mut Draw, notes: &mut Vec<(String, Instant)>, over_menu: bool) {
    if notes.is_empty() {
        return;
    }
    let api = d.api;
    let mut layer = Layer::new();
    let root = api.begin_layer(&mut layer, &UiStr::name("shroudlinkNotes"), if over_menu { LAYER_POPUP } else { LAYER_HUD });
    let mut root_frame = Frame::new();
    api.open_root(&mut root_frame, root);
    crate::native::note_ui_root(api.rect(&root_frame));
    let mut column = Frame::new();
    api.open_column(&mut column, &d.key("shroudlinkNotes"), 8.0);
    if over_menu {
        api.set_alignment(&column, 0x0302);
        api.set_padding(&column, [0.0, 0.0, 0.0, 90.0]);
    } else {
        api.set_alignment(&column, 0x0102);
        api.set_padding(&column, [0.0, 160.0, 0.0, 0.0]);
    }
    let mut dismissed = None;
    for (i, (text, _)) in notes.iter().enumerate() {
        // as wide as the text (title glyphs are about 11.5 units), centred in it
        let width = (text.chars().count() as f32 * 11.5 + 56.0).min(1400.0);
        let mut toast = Frame::new();
        api.open_column(&mut toast, &ident("shroudlinkNote", "notes", i as u64), 0.0);
        api.set_size(&toast, width, 48.0);
        api.set_alignment(&toast, 0x0102);
        api.set_padding(&toast, [28.0, 9.0, 0.0, 0.0]);
        page::boxed(api, &mut toast, page::BOX_TOAST, Some(page::RIM));
        api.text(text, STYLE_TITLE);
        // a click dismisses it (only with a cursor: while playing a click is an attack)
        if over_menu && crate::native::mouse_click_in(api.rect(&toast)) {
            dismissed = Some(i);
        }
        api.close_frame(&mut toast);
    }
    api.close_frame(&mut column);
    api.close_frame(&mut root_frame);
    api.end_layer(&mut layer);
    if let Some(i) = dismissed {
        notes.remove(i);
    }
}

static HUD_POSITIONS: Mutex<Option<serde_json::Map<String, Value>>> = Mutex::new(None);

fn hud_offset(key: &str) -> (f32, f32) {
    hud_offset_or(key, HUD_OFFSET)
}

fn hud_offset_or(key: &str, default: (f32, f32)) -> (f32, f32) {
    let mut positions = HUD_POSITIONS.lock().unwrap();
    let positions = positions.get_or_insert_with(|| {
        std::fs::read_to_string(chestsort_common::game_dir().join(HUD_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    });
    positions.get(key).and_then(|v| Some((v.get(0)?.as_f64()? as f32, v.get(1)?.as_f64()? as f32))).unwrap_or(default)
}

fn set_hud_offset(key: &str, (right, bottom): (f32, f32), save: bool) {
    let mut positions = HUD_POSITIONS.lock().unwrap();
    let positions = positions.get_or_insert_with(Default::default);
    positions.insert(key.to_owned(), serde_json::json!([right.round(), bottom.round()]));
    if save {
        let _ = std::fs::write(chestsort_common::game_dir().join(HUD_FILE), serde_json::to_string_pretty(positions).unwrap_or_default());
    }
}

/// Mod panels on the HUD, bottom right. While a menu shows the cursor they sit above it
/// and can be dragged anywhere; the addon keeps where.
unsafe fn draw_huds(d: &mut Draw, ui: &mut UiState, menu: bool) {
    let api = d.api;
    let inner = HUD_WIDTH - HUD_PADDING[0] - HUD_PADDING[2];
    for hud in ui.huds.clone().into_iter().filter(|h| crate::switches::is_on(&h.owner)) {
        let key = hud.key();
        let (right, bottom) = hud_offset(&key);
        let mut layer = Layer::new();
        let root = api.begin_layer(&mut layer, &ident("shroudlinkHud", &key, 0), if menu { LAYER_POPUP } else { LAYER_HUD });
        let mut root_frame = Frame::new();
        api.open_root(&mut root_frame, root);
        crate::native::note_ui_root(api.rect(&root_frame));
        let mut column = Frame::new();
        api.open_column(&mut column, &ident("shroudlinkHudColumn", &key, 0), 0.0);
        api.set_alignment(&column, 0x0303);
        api.set_padding(&column, [0.0, 0.0, right, bottom]);
        let height = HUD_PADDING[1] + HUD_PADDING[3] + TEXT_HEIGHT + hud.rows.iter().map(|r| TEXT_HEIGHT + if r.fraction > 0.0 { HUD_BAR_HEIGHT } else { 0.0 }).sum::<f32>();
        let mut panel = Frame::new();
        api.open_column(&mut panel, &ident("shroudlinkHudPanel", &key, 0), 0.0);
        api.set_size(&panel, HUD_WIDTH, height);
        api.set_padding(&panel, HUD_PADDING);
        api.background(&mut panel, HUD_STYLE, HUD_ALPHA);
        api.text(&hud.title, STYLE_TAB_TEXT);
        for (i, row) in hud.rows.iter().enumerate() {
            let i = i as u64;
            let mut line = Frame::new();
            api.open_row(&mut line, &ident("shroudlinkHudLine", &key, i), 0.0);
            api.set_size(&line, inner, TEXT_HEIGHT);
            let mut label = Frame::new();
            api.open_column(&mut label, &ident("shroudlinkHudLabel", &key, i), 0.0);
            api.set_size(&label, inner * 0.62, TEXT_HEIGHT);
            api.text(&clip(&row.label, HUD_LABEL_CHARS), STYLE_TITLE);
            api.close_frame(&mut label);
            let mut value = Frame::new();
            api.open_column(&mut value, &ident("shroudlinkHudValue", &key, i), 0.0);
            api.set_size(&value, inner * 0.38, TEXT_HEIGHT);
            // right-aligned: a column fitting the text, at the end of the fixed one
            let mut fit = Frame::new();
            api.open_column(&mut fit, &ident("shroudlinkHudValueText", &key, i), 0.0);
            api.set_alignment(&fit, 0x0103);
            api.text(&row.value, STYLE_TITLE);
            api.close_frame(&mut fit);
            api.close_frame(&mut value);
            api.close_frame(&mut line);
            if row.fraction > 0.0 {
                let mut bar = Frame::new();
                api.open_row(&mut bar, &ident("shroudlinkHudBar", &key, i), 0.0);
                api.set_size(&bar, (inner * row.fraction.min(1.0)).max(2.0), HUD_BAR_HEIGHT);
                api.background(&mut bar, HUD_BAR_STYLE, HUD_BAR_ALPHA);
                api.close_frame(&mut bar);
            }
        }
        let rect = api.rect(&panel);
        api.close_frame(&mut panel);
        api.close_frame(&mut column);
        api.close_frame(&mut root_frame);
        api.end_layer(&mut layer);
        if let Some(h) = ui.huds.iter_mut().find(|h| h.key() == key) {
            h.rect = rect;
        }
        drag_hud(ui, &key, rect, (right, bottom), menu);
    }
}

/// Called by the game's hint widget right after it drew the hint for `action`. The
/// glider's "Updraft" hint (Jump, action 10) tells that the player glides; the count is
/// drawn by `draw_updraft_count`. Frames opened here are laid out into the row but never
/// drawn (measured 2026-12-07: placed on the game's own label, invisible), so nothing
/// of ours goes into the row itself.
pub fn after_hint(_api: &Api, action: u8) {
    const JUMP: u8 = 10;
    if action == JUMP {
        UPDRAFT_HINT.store(FRAME.load(Ordering::Relaxed), Ordering::Relaxed);
    }
}

/// The UI frame in which the game last drew the Updraft hint (0: never).
static UPDRAFT_HINT: AtomicU64 = AtomicU64::new(0);

/// "×2", or "×1 (6 s)" while one recharges.
fn updraft_text(left: u32, progress: f32) -> String {
    let seconds = crate::movement::recharge_seconds();
    if progress > 0.0 && seconds > 0.0 {
        format!("×{left} ({:.0} s)", (seconds * (1.0 - progress)).ceil())
    } else {
        format!("×{left}")
    }
}

/// Logs what the updraft count says when it changes (in game checks need it).
fn log_updraft_text(text: &str) {
    static LAST: Mutex<String> = Mutex::new(String::new());
    let mut last = LAST.lock().unwrap();
    if *last != text {
        log!("ui: updraft count {text}");
        *last = text.to_owned();
    }
}

/// The updrafts left, and the recharge of the next, on the game's round updraft icon
/// above the key hints, while the game shows its Updraft hint (gliding) or one recharges:
/// the count as a badge at the icon's lower right, and under the icon a thin bar that
/// fills up as the next updraft comes back. The game's own ring around the icon
/// (`FbUiHudPlayerStatus.updraftCircularBar`) is drawn by code not found yet, so these
/// are boxes of our own. Frames put into the game's row of key hints are never drawn.
unsafe fn draw_updraft_count(api: &Api, frame: u64) {
    let Some((left, progress)) = crate::movement::updrafts() else { return };
    let gliding = frame.saturating_sub(UPDRAFT_HINT.load(Ordering::Relaxed)) <= HINT_FRAMES;
    if !gliding && progress <= 0.0 {
        return;
    }
    log_updraft_text(&updraft_text(left, progress));
    let mut layer = Layer::new();
    let root = api.begin_layer(&mut layer, &UiStr::name("shroudlinkUpdraftCount"), LAYER_HUD);
    let mut root_frame = Frame::new();
    api.open_root(&mut root_frame, root);
    let screen = api.rect(&root_frame);
    let (cx, cy) = (screen[2] / 2.0 + UPDRAFT_ICON.0, screen[3] * UPDRAFT_ICON.1);
    if progress > 0.0 {
        let (x, y, w) = (cx - RECHARGE_BAR.0 / 2.0, cy + UPDRAFT_ICON_RADIUS + RECHARGE_BAR_GAP, RECHARGE_BAR.0);
        api.fill(&mut root_frame, [x - 1.0, y - 1.0, w + 2.0, RECHARGE_BAR.1 + 2.0], BADGE_COLOUR);
        api.fill(&mut root_frame, [x, y, (w * progress.min(1.0)).max(1.0), RECHARGE_BAR.1], RECHARGE_COLOUR);
    }
    let (bx, by) = (cx + UPDRAFT_ICON_RADIUS * 0.55, cy + UPDRAFT_ICON_RADIUS * 0.55 - BADGE_SIZE / 2.0);
    api.fill(&mut root_frame, [bx, by, BADGE_SIZE, BADGE_SIZE], BADGE_COLOUR);
    let mut column = Frame::new();
    api.open_column(&mut column, &UiStr::name("shroudlinkUpdraftBadgeAt"), 0.0);
    api.set_alignment(&column, 0x0101);
    api.set_padding(&column, [bx, by, 0.0, 0.0]);
    let mut badge = Frame::new();
    api.open_column(&mut badge, &UiStr::name("shroudlinkUpdraftBadge"), 0.0);
    api.set_size(&badge, BADGE_SIZE, BADGE_SIZE);
    let mut fit = Frame::new();
    api.open_column(&mut fit, &UiStr::name("shroudlinkUpdraftBadgeText"), 0.0);
    api.set_alignment(&fit, 0x0202);
    api.text(&left.to_string(), STYLE_TITLE);
    api.close_frame(&mut fit);
    api.close_frame(&mut badge);
    api.close_frame(&mut column);
    api.close_frame(&mut root_frame);
    api.end_layer(&mut layer);
}

/// the count's badge: side, and its colour (dark, translucent; 0xAARRGGBB with equal
/// channels, so the order of red and blue does not matter)
const BADGE_SIZE: f32 = 26.0;
const BADGE_COLOUR: u32 = 0xc018_1818;
/// the recharge bar under the icon (width, height), its gap to the icon, and its colour
/// (pale green like the icon; red and blue equal)
const RECHARGE_BAR: (f32, f32) = (64.0, 5.0);
const RECHARGE_BAR_GAP: f32 = 4.0;
const RECHARGE_COLOUR: u32 = 0xf0a8_f0a8;

/// UI frames after the last Updraft hint in which it still counts as shown
const HINT_FRAMES: u64 = 3;
/// the glider's round updraft icon above the key hints: its centre from the screen's
/// centre line and as a share of the height (964, 847 of 1920 x 1080, measured), radius
const UPDRAFT_ICON: (f32, f32) = (4.0, 847.2 / 1080.0);
const UPDRAFT_ICON_RADIUS: f32 = 36.0;


/// `text` cut to `max` characters, with an ellipsis.
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max - 1).collect();
    cut.push('…');
    cut
}

/// Drags a HUD panel while the button is held after a press inside it (menus only).
fn drag_hud(ui: &mut UiState, key: &str, rect: [f32; 4], offset: (f32, f32), menu: bool) {
    let inside = |(x, y): (f32, f32)| x >= rect[0] && x < rect[0] + rect[2] && y >= rect[1] && y < rect[1] + rect[3];
    match crate::native::mouse_held().filter(|_| menu) {
        Some((at, pos)) => {
            if ui.drag.is_none() && inside(at) {
                ui.drag = Some((key.to_owned(), offset));
            }
            if let Some((_, (right, bottom))) = ui.drag.as_ref().filter(|(k, _)| k == key) {
                set_hud_offset(key, ((right - (pos.0 - at.0)).max(0.0), (bottom - (pos.1 - at.1)).max(0.0)), false);
            }
        }
        None => {
            if ui.drag.as_ref().is_some_and(|(k, _)| k == key) {
                ui.drag = None;
                let offset = hud_offset(key);
                set_hud_offset(key, offset, true);
                log!("ui: HUD panel {key} moved to {offset:?}");
            }
        }
    }
}

/// Called inside the backpack panel's column right before its slot grid: the open search
/// field and the mods' sections sit below the title, and the game moves the grid down to
/// make room.
pub fn before_backpack_grid(api: &Api) {
    draw_search_field(api);
    let mut d = Draw { api, next_key: 0 };
    let mut pending = Pending { events: Vec::new(), closed: Vec::new() };
    {
        let mut ui = UI.lock().unwrap();
        for (owner, id, nodes) in ui.sections.iter_mut().filter(|(owner, _, _)| crate::switches::is_on(owner)) {
            unsafe {
                let height: f32 = nodes.iter().map(node_height).sum::<f32>() + SPACING * nodes.len() as f32;
                let mut column = Frame::new();
                api.open_column(&mut column, &ident("shroudlinkSection", &format!("{owner}/{id}"), 0), SPACING);
                api.set_size(&column, SECTION_WIDTH, height);
                for (i, node) in nodes.iter_mut().enumerate() {
                    draw_node(&mut d, owner, id, &i.to_string(), node, SECTION_WIDTH, &mut pending);
                }
                api.close_frame(&mut column);
            }
        }
    }
    for (owner, event) in pending.events {
        log!("ui: section event {owner}/{}/{} {:?}", event.window, event.node, event.event);
        crate::link::send(event.to_message(&owner));
    }
}

/// Size of a station tile's page (UI units), where the game's Reskill page would be.
const STATION_PAGE: (f32, f32) = (760.0, 620.0);

/// A mod tile's page at a station (`station.rs`): the owner's window `id`, drawn by the
/// game's page builder in place of its own page.
pub fn draw_station_page(api: &Api, owner: &str, id: &str) {
    let mut d = Draw { api, next_key: 0 };
    let mut pending = Pending { events: Vec::new(), closed: Vec::new() };
    {
        let mut ui = UI.lock().unwrap();
        unsafe {
            let mut column = Frame::new();
            api.open_column(&mut column, &ident("shroudlinkStationPage", &format!("{owner}/{id}"), 0), SPACING);
            api.set_size(&column, STATION_PAGE.0, STATION_PAGE.1);
            let mut shown: Vec<&mut OpenWindow> = ui.windows.iter_mut().filter(|w| w.owner == owner && w.window.id == id).collect();
            if shown.is_empty() {
                api.text("...", STYLE_TAB_TEXT);
            } else {
                page::draw_windows(&mut d, owner, &mut shown, STATION_PAGE.0, STATION_PAGE.1, &mut pending.events);
            }
            api.close_frame(&mut column);
            api.draw_item_tip();
        }
    }
    for (owner, event) in pending.events {
        log!("ui: station event {owner}/{}/{} {:?}", event.window, event.node, event.event);
        crate::link::send(event.to_message(&owner));
    }
}

fn draw_search_field(api: &Api) {
    if !SEARCH_OPEN.load(Ordering::Relaxed) {
        return;
    }
    let mut d = Draw { api, next_key: 0 };
    let key = ident(SEARCH_KEY, "client", 0);
    unsafe {
        let mut row = Frame::new();
        api.open_row(&mut row, &ident("shroudlinkSearchField", "client", 0), 12.0);
        api.set_size(&row, SEARCH_FIELD_WIDTH + 60.0, TEXT_HEIGHT + 20.0);
        api.set_padding(&row, [0.0, 4.0, 0.0, 4.0]);
        let mut query = SEARCH.lock().unwrap();
        let was_focused = FOCUS.load(Ordering::Relaxed) == key.id();
        text_field(&mut d, &key, &mut query, "Item name", SEARCH_FIELD_WIDTH);
        if api.text_button("X", STYLE_TAB_TEXT, ident("shroudlinkSearchClear", "client", 0).id()) {
            query.clear();
            collapse_search();
        }
        // Esc on an empty field leaves it: back to the label in the title line
        if was_focused && FOCUS.load(Ordering::Relaxed) != key.id() && query.is_empty() {
            collapse_search();
        }
        drop(query);
        api.close_frame(&mut row);
    }
}

fn collapse_search() {
    SEARCH_OPEN.store(false, Ordering::Relaxed);
    FOCUS.store(0, Ordering::Relaxed);
    crate::input::set_focus(false);
}

/// Average glyph width of the tab text style (capitals), in UI units.
const GLYPH_WIDTH: f32 = 12.0;

/// `text` shortened from the front with "…" to fit `width` UI units.
fn fit_end(text: &str, width: f32) -> String {
    let max = ((width / GLYPH_WIDTH) as usize).max(4);
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let tail: String = text.chars().skip(count - (max - 1)).collect();
    format!("…{tail}")
}

/// A text field editing `value` in place; returns true when Enter was pressed.
unsafe fn text_field(d: &mut Draw, key: &UiStr, value: &mut String, hint: &str, width: f32) -> bool {
    let api = d.api;
    let focused = FOCUS.load(Ordering::Relaxed) == key.id();
    let mut field = Frame::new();
    api.open_column(&mut field, key, 0.0);
    api.set_size(&field, width, TEXT_HEIGHT + 12.0);
    api.set_padding(&field, [10.0, 6.0, 10.0, 6.0]);
    page::boxed(api, &mut field, 0xe0180e0a, Some(if focused { page::RIM_HOVER } else { page::RIM }));
    let shown = if focused {
        format!("{value}|")
    } else if value.is_empty() {
        format!("{hint}…")
    } else {
        value.clone()
    };
    // the game's text widget does not clip: show only the end of long input
    api.text(&fit_end(&shown, width - 32.0), STYLE_TAB_TEXT);
    let rect = api.rect(&field);
    api.close_frame(&mut field);
    let mut submitted = false;
    if crate::native::mouse_click_in(rect) {
        FOCUS.store(key.id(), Ordering::Relaxed);
        crate::input::set_focus(true);
    } else if focused {
        if crate::native::mouse_clicked() {
            // a click somewhere else ends the editing
            FOCUS.store(0, Ordering::Relaxed);
            crate::input::set_focus(false);
        }
        for k in crate::input::take_keys() {
            match k {
                crate::input::Key::Char(c) if value.chars().count() < TEXT_INPUT_MAX => value.push(c),
                crate::input::Key::Char(_) => {}
                crate::input::Key::Backspace => {
                    value.pop();
                }
                crate::input::Key::Enter => {
                    submitted = true;
                    FOCUS.store(0, Ordering::Relaxed);
                    crate::input::set_focus(false);
                }
                // first Esc clears the text, the second one leaves the field
                crate::input::Key::Escape if !value.is_empty() => value.clear(),
                crate::input::Key::Escape => {
                    FOCUS.store(0, Ordering::Relaxed);
                    crate::input::set_focus(false);
                }
            }
        }
    }
    submitted
}


/// The MODS page: mod entries on the left, the selected mod's windows on the right.
unsafe fn draw_page(d: &mut Draw, ui: &mut UiState, pending: &mut Pending) {
    let api = d.api;
    let mut layer = Layer::new();
    let root = api.begin_layer(&mut layer, &UiStr::name("shroudlinkPage"), LAYER_PAGE);
    let mut root_frame = Frame::new();
    api.open_root(&mut root_frame, root);
    crate::native::note_ui_root(api.rect(&root_frame));
    let mut column = Frame::new();
    api.open_column(&mut column, &d.key("shroudlinkPageColumn"), 0.0);
    api.set_alignment(&column, 0x0102);
    api.set_padding(&column, [0.0, PAGE_TOP, 0.0, 0.0]);

    let mut page = Frame::new();
    api.open_row(&mut page, &d.key("shroudlinkPageRow"), 24.0);
    api.set_size(&page, PAGE_WIDTH, PAGE_HEIGHT);
    api.set_padding(&page, PADDING);
    // opaque: the game's own tab is drawn behind the page
    api.background(&mut page, PAGE_STYLE, PAGE_ALPHA);

    // a mod tab's page: that mod's windows alone, over the full width; a mod tree is drawn
    // by the game's SKILLS page instead (skilltree.rs)
    let tab = ui.tabs.get(PAGE_TAB.load(Ordering::Relaxed) as usize).cloned();
    if tab.as_ref().is_some_and(|t| ui.trees.iter().any(|tr| tr.0 == t.0 && tr.1 == t.1)) {
        api.close_frame(&mut page);
        api.close_frame(&mut column);
        api.close_frame(&mut root_frame);
        api.end_layer(&mut layer);
        return;
    }
    if let Some((owner, _, label, _)) = tab {
        let width = PAGE_WIDTH - PADDING[0] - PADDING[2];
        let mut content = Frame::new();
        api.open_column(&mut content, &d.key("shroudlinkTabContent"), SPACING);
        api.set_size(&content, width, PAGE_HEIGHT - PADDING[1] - PADDING[3]);
        if crate::switches::is_on(&owner) {
            let mut shown: Vec<&mut OpenWindow> = ui.windows.iter_mut().filter(|w| w.owner == owner && !crate::station::is_page(&w.owner, &w.window.id)).collect();
            page::draw_windows(d, &owner, &mut shown, width, PAGE_HEIGHT - PADDING[1] - PADDING[3] - 10.0, &mut pending.events);
        } else {
            api.text(&format!("{label} is switched off on this PC: switch it on in MODS."), STYLE_TITLE);
        }
        api.close_frame(&mut content);
        api.close_frame(&mut page);
        api.close_frame(&mut column);
        api.close_frame(&mut root_frame);
        api.end_layer(&mut layer);
        return;
    }


    // left: one entry per mod menu item
    let mut list = Frame::new();
    api.open_column(&mut list, &d.key("shroudlinkPageList"), 6.0);
    api.set_size(&list, PAGE_LIST_WIDTH, PAGE_HEIGHT - PADDING[1] - PADDING[3]);
    api.text("Server mods", STYLE_TITLE);
    let selected = PAGE_SELECTED.load(Ordering::Relaxed) as usize;
    let mut toggled = None;
    for (i, (owner, entry)) in ui.menu.iter().enumerate() {
        let on = crate::switches::is_on(owner);
        let scope = format!("{owner}/{}", entry.id);
        let mut row = Frame::new();
        api.open_row(&mut row, &ident("shroudlinkModRow", &scope, 0), 8.0);
        api.set_size(&row, PAGE_LIST_WIDTH, 40.0);
        // the switch: a mod switched off stays listed, so it can be switched on again
        if page::switch(d, &ident("shroudlinkModSwitch", &scope, 0), on, 64.0, 36.0) {
            toggled = Some(owner.clone());
        }
        let label = if on { entry.label.clone() } else { format!("{} (off)", entry.label) };
        if page::button(d, &ident("shroudlinkModEntry", &scope, 0), &label, PAGE_LIST_WIDTH - 72.0, 36.0, i == selected) {
            PAGE_SELECTED.store(i as u64, Ordering::Relaxed);
            save_page();
            if on {
                pending.events.push((owner.clone(), UiEvent { window: String::new(), node: entry.id.clone(), event: Event::Menu }));
            }
        }
        api.close_frame(&mut row);
    }
    if let Some(owner) = toggled {
        crate::switches::toggle(&owner);
        // switched on while shown: the mod refreshes its window
        if let Some((_, entry)) = ui.menu.get(selected).filter(|(o, _)| *o == owner && crate::switches::is_on(o)) {
            pending.events.push((owner.clone(), UiEvent { window: String::new(), node: entry.id.clone(), event: Event::Menu }));
        }
    }
    if ui.menu.is_empty() {
        let text = if crate::link::connected() { "This server has no mods with a menu." } else { "Not connected to a shroudlink server." };
        api.text(text, STYLE_TAB_TEXT);
    }
    api.close_frame(&mut list);

    // right: the windows of the selected mod
    let owner = ui.menu.get(selected).map(|(o, _)| o.clone());
    let width = PAGE_WIDTH - PAGE_LIST_WIDTH - PADDING[0] - PADDING[2] - 24.0;
    let mut content = Frame::new();
    api.open_column(&mut content, &d.key("shroudlinkPageContent"), SPACING);
    api.set_size(&content, width, PAGE_HEIGHT - PADDING[1] - PADDING[3]);
    if let Some((_, entry)) = ui.menu.get(selected).filter(|(o, _)| !crate::switches::is_on(o)) {
        api.text(&format!("{} is switched off on this PC", entry.label), STYLE_TITLE);
        api.text("Its windows, panels, marks and keys are hidden here; on the server it keeps running. Click OFF to switch it on.", STYLE_TAB_TEXT);
    }
    if let Some(owner) = owner.as_ref().filter(|o| crate::switches::is_on(o)) {
        let mut shown: Vec<&mut OpenWindow> = ui.windows.iter_mut().filter(|w| &w.owner == owner && !crate::station::is_page(&w.owner, &w.window.id)).collect();
        page::draw_windows(d, owner, &mut shown, width, PAGE_HEIGHT - PADDING[1] - PADDING[3] - 10.0, &mut pending.events);
    }
    api.close_frame(&mut content);

    api.close_frame(&mut page);
    api.close_frame(&mut column);
    api.close_frame(&mut root_frame);
    api.end_layer(&mut layer);
}

fn node_height(node: &Node) -> f32 {
    match node {
        Node::Text { .. } | Node::Button { .. } | Node::Toggle { .. } | Node::TextInput { .. } | Node::Tabs { .. } => TEXT_HEIGHT,
        Node::Heading { .. } => TITLE_HEIGHT,
        Node::Separator => SEPARATOR_HEIGHT,
        Node::Row { children } => children.iter().map(node_height).fold(TEXT_HEIGHT, f32::max),
        Node::List { entries, .. } => entries.len().min(LIST_ROWS) as f32 * (TEXT_HEIGHT + 2.0),
        Node::ItemGrid { columns, items, .. } => {
            let rows = items.len().div_ceil((*columns).max(1) as usize);
            // plus a line for the name of the item under the cursor
            rows as f32 * (SLOT_SIZE + SLOT_GAP) + TEXT_HEIGHT
        }
    }
}


unsafe fn draw_node(d: &mut Draw, owner: &str, window: &str, path: &str, node: &mut Node, width: f32, pending: &mut Pending) {
    let api = d.api;
    let scope = format!("{owner}/{window}/{path}");
    let height = node_height(node);
    let mut event = |node: &str, event: Event| {
        pending.events.push((owner.to_owned(), UiEvent { window: window.to_owned(), node: node.to_owned(), event }));
    };
    match node {
        Node::Text { text } => api.text(text, STYLE_TAB_TEXT),
        Node::Heading { text } => api.text(text, STYLE_TITLE),
        Node::Separator => {
            let mut f = Frame::new();
            api.open_column(&mut f, &ident("shroudlinkSeparator", &scope, 0), 0.0);
            api.set_size(&f, width, SEPARATOR_HEIGHT);
            api.close_frame(&mut f);
        }
        Node::Row { children } => {
            let mut row = Frame::new();
            api.open_row(&mut row, &ident("shroudlinkRow", &scope, 0), 16.0);
            api.set_size(&row, width, height);
            for (i, child) in children.iter_mut().enumerate() {
                draw_node(d, owner, window, &format!("{path}.{i}"), child, width, pending);
            }
            api.close_frame(&mut row);
        }
        Node::Button { id, label } => {
            if api.text_button(&format!("[ {label} ]"), STYLE_TAB_TEXT, ident("shroudlinkButton", &format!("{owner}/{window}/{id}"), 0).id()) {
                event(id, Event::Click { index: None });
            }
        }
        // a backpack section has no room for tabs: the tab names as buttons in a row
        Node::Tabs { id, tabs, selected } => {
            let mut row = Frame::new();
            api.open_row(&mut row, &ident("shroudlinkTabs", &scope, 0), 12.0);
            for (i, tab) in tabs.iter().enumerate() {
                let label = if i as u32 == *selected { format!("» {tab} «") } else { tab.clone() };
                if api.text_button(&label, STYLE_TAB_TEXT, ident("shroudlinkTab", &format!("{owner}/{window}/{id}"), i as u64).id()) {
                    event(id, Event::Click { index: Some(i as u32) });
                }
            }
            api.close_frame(&mut row);
        }
        Node::Toggle { id, label, value } => {
            // the game font has no check box glyphs
            let mark = if *value { "[x]" } else { "[ ]" };
            if api.text_button(&format!("{mark} {label}"), STYLE_TAB_TEXT, ident("shroudlinkToggle", &format!("{owner}/{window}/{id}"), 0).id()) {
                *value = !*value;
                event(id, Event::Change { value: Value::Bool(*value) });
            }
        }
        Node::TextInput { id, value, hint } => {
            let key = ident("shroudlinkTextInput", &format!("{owner}/{window}/{id}"), 0);
            if text_field(d, &key, value, hint, TEXT_INPUT_WIDTH.min(width)) {
                event(id, Event::Submit { value: value.clone() });
            }
        }
        Node::List { id, entries } => {
            // long lists flow into columns of LIST_ROWS entries
            let columns = entries.len().div_ceil(LIST_ROWS).max(1);
            let mut list = Frame::new();
            api.open_row(&mut list, &ident("shroudlinkList", &format!("{owner}/{window}/{id}"), 0), 24.0);
            api.set_size(&list, width, height);
            for (c, chunk) in entries.chunks(LIST_ROWS).enumerate() {
                let mut col = Frame::new();
                api.open_column(&mut col, &ident("shroudlinkListColumn", &format!("{owner}/{window}/{id}"), c as u64), 2.0);
                api.set_size(&col, width / columns as f32 - 24.0, height);
                for (r, entry) in chunk.iter().enumerate() {
                    if api.text_button(entry, STYLE_TAB_TEXT, ident("shroudlinkListEntry", &format!("{owner}/{window}/{id}"), (c * LIST_ROWS + r) as u64).id()) {
                        event(id, Event::Click { index: Some((c * LIST_ROWS + r) as u32) });
                    }
                }
                api.close_frame(&mut col);
            }
            api.close_frame(&mut list);
        }
        Node::ItemGrid { id, columns, items } => {
            let columns = (*columns).max(1) as usize;
            let mut grid = Frame::new();
            api.open_column(&mut grid, &ident("shroudlinkGrid", &format!("{owner}/{window}/{id}"), 0), SLOT_GAP);
            api.set_size(&grid, width, height);
            let mut hovered = None;
            for (r, chunk) in items.chunks(columns).enumerate() {
                let mut row = Frame::new();
                api.open_row(&mut row, &ident("shroudlinkSlotRow", &format!("{owner}/{window}/{id}"), r as u64), SLOT_GAP);
                api.set_size(&row, width, SLOT_SIZE);
                for (c, item) in chunk.iter().enumerate() {
                    let (clicked, over) = api.item_slot(item.id, item.count, SLOT_SIZE);
                    if clicked {
                        event(id, Event::Click { index: Some((r * columns + c) as u32) });
                    }
                    if over {
                        hovered = Some(item);
                    }
                }
                api.close_frame(&mut row);
            }
            // the name of the item under the cursor, in the game's language
            let name = hovered.map(|item| {
                let name = api.item_display_name(item.id).unwrap_or_else(|| format!("item {}", item.id));
                if item.count > 1 { format!("{name} ×{}", item.count) } else { name }
            });
            api.text(&name.unwrap_or_default(), STYLE_TAB_TEXT);
            api.close_frame(&mut grid);
        }
    }
}

#[cfg(test)]
mod note_tests {
    use super::*;

    #[test]
    fn a_repeated_message_counts_instead_of_stacking() {
        let mut notes = Vec::new();
        add_note(&mut notes, "Fish caught.".into());
        add_note(&mut notes, "Order done.".into());
        add_note(&mut notes, "Fish caught.".into());
        add_note(&mut notes, "Fish caught.".into());
        let texts: Vec<&str> = notes.iter().map(|n| n.0.as_str()).collect();
        assert_eq!(texts, vec!["Order done.", "Fish caught. (×3)"]);
    }
}
