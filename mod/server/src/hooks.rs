//! Every place the core hooks or calls in the server, by feature. At startup all of them
//! are looked up; a feature whose hook points are missing (a game update changed that
//! code) is switched off on its own while the others keep working. The result goes to the
//! log, to `shroudlink_hooks.txt` and, as the feature list, to every addon in the welcome.
//!
//! `research/scripts/checksigs.py` checks these signatures against a new game build before
//! anything is deployed.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use chestsort_common::log;
use chestsort_common::scan::Module;

pub const REPORT: &str = "shroudlink_hooks.txt";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Feature {
    /// the channel to client addons (mods, windows, building blocks)
    Channel,
    /// inventory events for quick stack and Quick Stack Stations, the game API
    Inventory,
    /// inventory events for "move all"
    MoveAll,
    /// a game context outside inventory hooks (self-test, actions like teleport)
    WorldContext,
    /// game events (died, picked up, levelled up, built …) for mods
    GameEvents,
    /// buffs for mods, through the game's impact VM
    Buffs,
    /// creating and removing items for mods (`server/src/items.rs`)
    Items,
    /// reading and writing attributes (Level, Strength_Base, DamageMod …) for mods
    Attributes,
    /// better loot rolls for mods (`server/src/loot.rs`)
    Loot,
    /// movement abilities for mods: extra updrafts (`server/src/movement.rs`)
    Movement,
    /// one-shot saves from death for mods (`server/src/death.rs`)
    Death,
    /// knowledge conditions for mods: unlocked recipes, quest progress (`server/src/knowledge.rs`)
    Knowledge,
}

impl Feature {
    pub fn name(self) -> &'static str {
        match self {
            Feature::Channel => "channel",
            Feature::Inventory => "inventory",
            Feature::MoveAll => "move_all",
            Feature::WorldContext => "world_context",
            Feature::GameEvents => "game_events",
            Feature::Buffs => "buffs",
            Feature::Items => "items",
            Feature::Attributes => "attributes",
            Feature::Loot => "loot",
            Feature::Movement => "movement",
            Feature::Death => "death",
            Feature::Knowledge => "knowledge",
        }
    }
}

pub struct HookPoint {
    pub name: &'static str,
    pub feature: Feature,
    /// IDA-style pattern at the function entry, unique in `.text`
    pub signature: &'static str,
}

pub const POINTS: &[HookPoint] = &[
    // FUN_140909660(out, strings, oldId, &text): stores a rename sent by a client (the
    // client exe has a second function with the first 12 bytes, hence the longer pattern)
    HookPoint { name: "set_string", feature: Feature::Channel, signature: "48 89 5C 24 10 55 56 57 41 54 41 57 48 83 EC 30" },
    // FUN_1409234b0(strings, &id, &text, &size, slot, gen): next string to send to a slot
    HookPoint { name: "next_pending", feature: Feature::Channel, signature: "48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 57 41 54 41 55 41 56 41 57 48 83 EC 20 8B 7C 24 70" },
    // FUN_140942620(strings, id, &text, slot, size): a string was sent
    HookPoint { name: "mark_sent", feature: Feature::Channel, signature: "48 89 74 24 20 57 48 83 EC 20 83 B9 E4 01 00 00 00" },
    // FUN_1401ad1c0(out, ctx, to, from, feedback): quick stack; its calls give the helpers
    HookPoint { name: "quick_stack", feature: Feature::Inventory, signature: "48 89 5C 24 18 48 89 4C 24 08 55 56 57 41 54 41 55 41 56 41 57 48 8D AC 24 20 FE FF FF 48 81 EC E0 02 00 00 48 8B 72 18" },
    // FUN_1401ac400(out, ctx, player, station, sound): Quick Stack Station; gives the entity lookup
    HookPoint { name: "area_deposit", feature: Feature::Inventory, signature: "48 89 5C 24 18 48 89 4C 24 08 55 56 57 41 54 41 55 41 56 41 57 48 8D AC 24 20 FE FF FF 48 81 EC E0 02 00 00 4C 8B FA" },
    // FUN_1401ad940(out, ctx, from, to, mode, flag): move all
    HookPoint { name: "move_all", feature: Feature::MoveAll, signature: "48 89 4C 24 08 55 53 56 57 41 54 41 56 48 8D AC 24 A8 FC FF FF" },
    // FUN_14019c480(system): world system that builds an inventory context once after loading
    HookPoint { name: "boot_system", feature: Feature::WorldContext, signature: "48 89 5C 24 18 55 56 57 41 56 41 57 48 8D AC 24 30 8E FF FF" },
    // FUN_1401b2bf0(ctx, descriptor): fills an inventory context
    HookPoint { name: "build_ctx", feature: Feature::WorldContext, signature: "C6 81 A8 71 00 00 00 48 8B 42 08 48 89 01" },
    // FUN_1406ba490(scheduler): dispatches the frame's game events and empties the queues
    HookPoint { name: "dispatch_events", feature: Feature::GameEvents, signature: "40 56 41 55 41 56 48 83 EC 40 48 8B 31 45 33 ED 4C 8B F1 4C 39 A9" },
    // FUN_140182290(out, args, vm): impact native getSelf, called by nearly every program
    HookPoint { name: "impact_get_self", feature: Feature::Buffs, signature: "40 57 48 83 EC 20 48 8B 02 48 8B F9 4D 8B 08 8B 08 85 C9 74 ?? 0F B7 C1 49 8B 48 30 48 89 5C 24 38" },
    // FUN_1401775c0(out, args, vm): impact native applyBuff(buffType, target, …)
    HookPoint { name: "impact_apply_buff", feature: Feature::Buffs, signature: "4C 89 44 24 18 55 56 57 41 54 41 55 41 56 41 57 48 8D 6C 24 80" },
    // FUN_1401ac790(out, ctx, entity, slot, item, count, level?, rarity?, data?): puts items into an inventory
    HookPoint { name: "give_items", feature: Feature::Items, signature: "4C 89 4C 24 20 48 89 54 24 10 48 89 4C 24 08 55 53 56 57 41 54 41 55 41 56 48 8D AC 24 60 FF FF FF" },
    // FUN_1401b3c00(out, ctx, slot, count, clear): takes items out of a slot
    HookPoint { name: "take_items", feature: Feature::Items, signature: "40 53 55 57 41 54 41 56 48 83 EC 60" },
    // FUN_140986f90(out, attrId, registry): an attribute slot's entry in the registry
    HookPoint { name: "attr_lookup", feature: Feature::Attributes, signature: "89 54 24 10 53 48 83 EC 20 48 8B D9 48 8D 54 24 38 49 8D 48 68" },
    // FUN_140197fa0(comp, registry, u32 value, attrId): sets a u32 slot, then its call 2 recomputes the component
    HookPoint { name: "attr_set_u32", feature: Feature::Attributes, signature: "48 89 5C 24 08 48 89 74 24 10 57 48 83 EC 30 41 8B F0 48 8B FA 4C 8B C2 48 8B D9 41 8B D1 48 8D 4C 24 20 E8 ?? ?? ?? ?? 0F B6 4C 24 20 84 C9 74 ?? 33 C0 84 C9 75 ?? EB ?? 48 8B 44 24 28 0F B7 40 0C 0F B7 D0 48 85 DB 74 ?? F6 43 06 01 74 ?? 0F B7 4B 04 48 03 CB 89 34 91" },
    // FUN_140111ef0(comp, registry, f32 value, attrId): sets a float slot and recomputes
    HookPoint { name: "attr_set_f32", feature: Feature::Attributes, signature: "48 89 5C 24 08 57 48 83 EC 40 48 8B FA 0F 29 74 24 30 48 8B D9 4C 8B C2 41 8B D1 48 8D 4C 24 20 0F 28 F2 E8 ?? ?? ?? ?? 0F B6 4C 24 20 84 C9 74 ?? 33 C0 84 C9 75 ?? EB ?? 48 8B 44 24 28 0F B7 40 0C 0F B7 D0 48 85 DB 74 ?? F6 43 06 01 74 ?? 0F B7 4B 04 48 03 CB F3 0F 11 34 91" },
    // FUN_140166180(slot, item, gen, rarity): one rolled slot (+0 item, +4 count, +6 rarity, +8 level)
    HookPoint { name: "loot_slot", feature: Feature::Loot, signature: "48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 57 41 54 41 55 41 56 41 57 48 83 EC 30 4D 8B 58 10" },
    // FUN_140166d60(out, gen, lootSys, defaults, req): the generator state of every loot roll
    HookPoint { name: "loot_gen_init", feature: Feature::Loot, signature: "48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 57 41 56 41 57 48 83 EC 20 48 8B 7C 24 60" },
    // FUN_1400ca7c0(system): the glider system (updrafts), the same code as the client's
    // FUN_14008a5a0(system): the death system (health below 1: Dead, EntityDiedEvent)
    HookPoint { name: "death_system", feature: Feature::Death, signature: "40 55 56 48 8D 6C 24 E8 48 81 EC 18 01 00 00 41 B8 88 00 00 00" },
    HookPoint { name: "glider", feature: Feature::Movement, signature: "48 89 4C 24 08 55 53 48 8D AC 24 C8 F5 FF FF 48 81 EC 38 0B 00 00 41 B8 C8 05 00 00 48 8D 55 F0 48 8B D9 E8" },
    // FUN_140a25180(queries, store): the world knowledge query update, every frame; its
    // calls give the query evaluator and through it the knowledge lookups and comparison
    HookPoint { name: "knowledge_queries", feature: Feature::Knowledge, signature: "48 8B C4 53 41 54 48 81 EC 88 00 00 00 48 83 79 40 00 4C 8B E2 48 8B D9 0F 84 ?? ?? ?? ?? 48 89 78 E0" },
    // FUN_14003fb40(ctx): zeroes an inventory context. Build 27094742 reordered its stores
    // (same layout up to +0x71a8), so the signature starts at the new first stores.
    HookPoint { name: "init_ctx", feature: Feature::WorldContext, signature: "33 D2 48 8D 81 18 01 00 00 88 91 8C 00 00 00 88 91 B0 00 00 00 48 89 91 E0 00 00 00 48 89 11 48 89 51 08" },
];

pub struct Registry {
    found: BTreeMap<&'static str, Result<usize, String>>,
    /// features switched off later (e.g. a hook that could not be installed), with the reason
    disabled: BTreeMap<Feature, String>,
}

static REGISTRY: OnceLock<std::sync::Mutex<Registry>> = OnceLock::new();

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    REGISTRY.get().expect("hooks::scan runs first").lock().unwrap_or_else(|e| e.into_inner())
}

/// Looks up every hook point once. The self-test can simulate a game update that broke
/// hook points: lines `break <name>` in its marker file make them missing.
pub fn scan(module: &Module) {
    let marker = std::fs::read_to_string(chestsort_common::game_dir().join(crate::selftest::MARKER)).unwrap_or_default();
    let broken: Vec<&str> = marker.lines().filter_map(|l| l.trim().strip_prefix("break ")).map(str::trim).collect();
    let found = POINTS
        .iter()
        .map(|p| (p.name, if broken.contains(&p.name) { Err("broken by the self-test".to_string()) } else { module.find(p.signature) }))
        .collect();
    let _ = REGISTRY.set(std::sync::Mutex::new(Registry { found, disabled: BTreeMap::new() }));
}

/// Address of a hook point, if it was found.
pub fn address(name: &str) -> Result<usize, String> {
    registry().found.get(name).cloned().unwrap_or_else(|| Err(format!("unknown hook point {name}")))
}

/// Why a feature is off, or None when all its hook points were found and it was not disabled.
pub fn problem(feature: Feature) -> Option<String> {
    let r = registry();
    if let Some(reason) = r.disabled.get(&feature) {
        return Some(reason.clone());
    }
    let missing: Vec<String> = POINTS.iter().filter(|p| p.feature == feature).filter_map(|p| r.found[p.name].as_ref().err().map(|e| format!("{}: {e}", p.name))).collect();
    (!missing.is_empty()).then(|| missing.join("; "))
}

pub fn available(feature: Feature) -> bool {
    problem(feature).is_none()
}

/// Switches a feature off (its hook points were found, but something else failed).
pub fn disable(feature: Feature, reason: String) {
    log!("feature '{}' off: {reason}", feature.name());
    registry().disabled.insert(feature, reason);
}

pub const FEATURES: &[Feature] = &[Feature::Channel, Feature::Inventory, Feature::MoveAll, Feature::GameEvents, Feature::WorldContext, Feature::Buffs, Feature::Items, Feature::Attributes, Feature::Loot, Feature::Movement, Feature::Death, Feature::Knowledge];

/// The features that work, for addons and mods (none before the scan, e.g. in unit tests).
pub fn working() -> Vec<&'static str> {
    if REGISTRY.get().is_none() {
        return Vec::new();
    }
    FEATURES.iter().filter(|&&f| available(f)).map(|f| f.name()).collect()
}

/// Logs the result and writes `shroudlink_hooks.txt`.
pub fn report(module: &Module) {
    let mut text = String::new();
    for &feature in FEATURES {
        match problem(feature) {
            None => {
                let _ = writeln!(text, "ON  {}", feature.name());
            }
            Some(why) => {
                let _ = writeln!(text, "OFF {}: {why}", feature.name());
            }
        }
    }
    let r = registry();
    for p in POINTS {
        let _ = match &r.found[p.name] {
            Ok(addr) => writeln!(text, "    {:<14} {:<10} +{:#x}", p.name, p.feature.name(), module.rva(*addr)),
            Err(e) => writeln!(text, "    {:<14} {:<10} {e}", p.name, p.feature.name()),
        };
    }
    drop(r);
    let _ = std::fs::write(chestsort_common::game_dir().join(REPORT), &text);
    log!("features: {}", FEATURES.iter().map(|&f| format!("{} {}", f.name(), if available(f) { "on" } else { "OFF" })).collect::<Vec<_>>().join(", "));
}
