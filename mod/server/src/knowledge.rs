//! Knowledge conditions for mods (HostApi v16 `knowledge`): whether a `KnowledgeQueryData`
//! holds for a player as the game decides it, e.g. a recipe's `knowledgeRequirement`.
//! docs/research/endgame-quests.md has the knowledge store; this is how the game reads it.
//!
//! The game evaluates every `GameKnowledgeQueryResource` of its query db (`Q+0x40`,
//! `GameKnowledgeQueryResourceDb`) into a cache of two bytes per query index, on the server,
//! and sends the results to the clients (`FUN_1407b5470`, "Send Initial knowledge
//! queries"): world queries in `Q+0x110` (count `Q+0x118`), player queries (index from
//! `db.playerQueryStartIndex`) in one record per player entity (1..16), `*(Q+0x160) +
//! (player - 1) * 0x78` (count `Q+0x168`): +0 the byte pairs, +8 their count, +0x76 active.
//! The low byte is evaluated for shared progression, the high byte for personal
//! progression (`ecs::PlayerQuestProgressionMode.isInPersonalProgressionMode`, the player's
//! toggle); bit 1: evaluated, bit 2: holds. The query evaluator `FUN_140a1c6a0` reads them
//! so too (build 26083076; `FUN_140a395f0` in 27094742).
//!
//! A simple condition (one knowledge value: Bool, Count, Flag) is compared by the game's
//! own `FUN_140a1ce20(out, K, definition, query, player)` with the definition from its
//! player and world lookups, in the order the evaluator uses.
//!
//! `Q` and the knowledge store `K` are the arguments of the world query update
//! `FUN_140a25180(Q, K)` (`FUN_140a42200` in 27094742), which runs every frame; its detour
//! keeps them. The other functions are the calls inside it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use chestsort_common::scan::call_targets;
use retour::GenericDetour;
use shroudlink_sdk::KnowledgeQuery;

use crate::hooks;

type UpdateFn = unsafe extern "system" fn(queries: *mut u8, store: *mut u8);
/// `FUN_1409951f0` (player) / `FUN_140995320` (world): the knowledge definition of an id,
/// null if there is none; `view` points at `*(*(K+8)+0x10)` (`FUN_140995860`).
type LookupFn = unsafe extern "system" fn(view: *const usize, id: u32) -> *const u8;
/// `FUN_140a1ce20`: writes bit 1 (compared) and bit 2 (holds) into `out[0]`.
type CompareFn = unsafe extern "system" fn(out: *mut u8, store: *mut u8, definition: *const u8, query: *const KnowledgeQuery, player: u32) -> *mut u8;

struct Fns {
    update: GenericDetour<UpdateFn>,
    player_definition: LookupFn,
    world_definition: LookupFn,
    compare: CompareFn,
}
unsafe impl Send for Fns {}
unsafe impl Sync for Fns {}

static FNS: OnceLock<Fns> = OnceLock::new();
static QUERIES: AtomicUsize = AtomicUsize::new(0);
static STORE: AtomicUsize = AtomicUsize::new(0);
/// queryId -> query index, for the db it was read from
static INDEX: Mutex<Option<(usize, HashMap<u32, u32>)>> = Mutex::new(None);

/// `PlayerQuestProgressionMode`
const PROGRESSION_MODE: u32 = 0xd7504c00;

const EVALUATED: u8 = 2;
const HOLDS: u8 = 4;

pub fn install() -> Result<(), String> {
    unsafe {
        let update = hooks::address("knowledge_queries")?;
        let evaluator = *call_targets(update, 0x180).get(1).ok_or("knowledge_queries: no query evaluator call")?;
        let calls = call_targets(evaluator, 0x280);
        let [player, world, again, compare] = calls.get(..4).ok_or("query evaluator: fewer than 4 calls")? else { unreachable!() };
        if player != again || player == world {
            return Err(format!("query evaluator: unexpected calls {:x?}", &calls[..4]));
        }
        let detour = GenericDetour::<UpdateFn>::new(std::mem::transmute::<usize, UpdateFn>(update), update_hook).map_err(|e| e.to_string())?;
        let fns = FNS.get_or_init(|| Fns {
            update: detour,
            player_definition: std::mem::transmute::<usize, LookupFn>(*player),
            world_definition: std::mem::transmute::<usize, LookupFn>(*world),
            compare: std::mem::transmute::<usize, CompareFn>(*compare),
        });
        fns.update.enable().map_err(|e| e.to_string())?;
    }
    Ok(())
}

unsafe extern "system" fn update_hook(queries: *mut u8, store: *mut u8) {
    QUERIES.store(queries as usize, Ordering::Relaxed);
    STORE.store(store as usize, Ordering::Relaxed);
    FNS.get().unwrap().update.call(queries, store)
}

/// Whether the game has evaluated its knowledge queries yet (the world has loaded).
pub fn ready() -> bool {
    QUERIES.load(Ordering::Relaxed) != 0 && unsafe { db(QUERIES.load(Ordering::Relaxed)) }.is_some()
}

unsafe fn read<T: Copy>(at: usize) -> T {
    *(at as *const T)
}

/// The query db, `GameKnowledgeQueryResourceDb`: +4 playerQueryStartIndex, +0x10 queries.
unsafe fn db(q: usize) -> Option<usize> {
    let db: usize = read(q + 0x40);
    (db != 0).then_some(db)
}

/// The `GameKnowledgeQueryResource`s (0x30 bytes: +8 queryId, +0xc queryIndex).
unsafe fn queries_of(db: usize) -> impl Iterator<Item = (u32, u32)> {
    let offset: i32 = read(db + 0x10);
    let count: u32 = read(db + 0x14);
    let first = if offset == 0 { 0 } else { (db + 0x10).wrapping_add_signed(offset as isize) };
    (0..if first == 0 { 0 } else { count as usize }).map(move |i| (read::<u32>(first + i * 0x30 + 8), read::<u32>(first + i * 0x30 + 0xc)))
}

unsafe fn query_index(db: usize, id: u32) -> Option<u32> {
    let mut index = INDEX.lock().unwrap();
    if index.as_ref().is_none_or(|(of, _)| *of != db) {
        *index = Some((db, queries_of(db).collect()));
    }
    index.as_ref().unwrap().1.get(&id).copied()
}

/// Whether `player` (an entity id) is a player the knowledge system keeps a record for.
unsafe fn player_record(q: usize, player: u32) -> Option<usize> {
    let count: u32 = read(q + 0x168);
    if player == 0 || player > count {
        return None;
    }
    let record = read::<usize>(q + 0x160) + (player as usize - 1) * 0x78;
    (read::<u8>(record + 0x76) != 0).then_some(record)
}

fn personal(player: u32) -> bool {
    let mut mode = [0u8; 8];
    crate::world::read_component(player, PROGRESSION_MODE, &mut mode) >= 1 && mode[0] != 0
}

/// The cached result of a query of the db.
unsafe fn cached(q: usize, player: u32, id: u32, personal: bool) -> Option<bool> {
    let db = db(q)?;
    let index = query_index(db, id)?;
    let player_start: u32 = read(db + 4);
    let pair = if index < player_start {
        if index >= read::<u32>(q + 0x118) {
            return None;
        }
        read::<usize>(q + 0x110) + index as usize * 2
    } else {
        let record = player_record(q, player)?;
        let i = index - player_start;
        if i >= read::<u32>(record + 8) {
            return None;
        }
        read::<usize>(record) + i as usize * 2
    };
    let [shared, own]: [u8; 2] = read(pair);
    let byte = if personal && own & EVALUATED != 0 { own } else { shared };
    (byte & EVALUATED != 0).then_some(byte & HOLDS != 0)
}

/// A condition on one knowledge value.
unsafe fn simple(fns: &Fns, q: usize, store: usize, player: u32, query: &KnowledgeQuery, personal: bool) -> Option<bool> {
    let view: usize = read(read::<usize>(store + 8) + 0x10);
    let view = &view as *const usize;
    let mut definition = std::ptr::null();
    if personal {
        definition = (fns.player_definition)(view, query.id);
    }
    if definition.is_null() && !query.player_only {
        definition = (fns.world_definition)(view, query.id);
    }
    if definition.is_null() && !personal {
        definition = (fns.player_definition)(view, query.id);
    }
    if definition.is_null() {
        return None;
    }
    // a player knowledge (definition +6) is read from the player's record
    if read::<u8>(definition as usize + 6) != 0 && player_record(q, player).is_none() {
        return None;
    }
    let mut out = [0u8; 16];
    (fns.compare)(out.as_mut_ptr(), store as *mut u8, definition, query, player);
    (out[0] & EVALUATED != 0).then_some(out[0] & HOLDS != 0)
}

/// Whether a knowledge condition holds for a player (an entity id; world conditions hold
/// for anyone). None if it is not known. Game thread only.
pub fn evaluate(player: u32, query: &KnowledgeQuery) -> Option<bool> {
    if query.none() {
        return Some(true);
    }
    let fns = FNS.get()?;
    let (q, store) = (QUERIES.load(Ordering::Relaxed), STORE.load(Ordering::Relaxed));
    if q == 0 || store == 0 {
        return None;
    }
    let personal = personal(player);
    unsafe {
        match query.kind {
            KnowledgeQuery::EXTERN => cached(q, player, query.id, personal),
            KnowledgeQuery::BOOL | KnowledgeQuery::COUNT | KnowledgeQuery::FLAG => simple(fns, q, store, player, query, personal),
            _ => None,
        }
    }
}

/// For the self-test: world queries of the db (evaluated without a player) and the simple
/// conditions their actions check (`KnowledgeQueryActionInfo`, 0x24 bytes: +0 type,
/// Knowledge or Query below 2, +0xc the condition).
pub fn samples(limit: usize) -> (Vec<KnowledgeQuery>, Vec<KnowledgeQuery>) {
    let (mut world, mut simple) = (Vec::new(), Vec::new());
    unsafe {
        let Some(db) = db(QUERIES.load(Ordering::Relaxed)) else { return (world, simple) };
        let player_start: u32 = read(db + 4);
        let offset: i32 = read(db + 0x10);
        let first = (db + 0x10).wrapping_add_signed(offset as isize);
        for i in 0..read::<u32>(db + 0x14) as usize {
            let resource = first + i * 0x30;
            let (id, index) = (read::<u32>(resource + 8), read::<u32>(resource + 0xc));
            if index >= player_start || world.len() >= limit {
                continue;
            }
            world.push(KnowledgeQuery { id, ..Default::default() });
            let (offset, count): (i32, u32) = (read(resource + 0x18), read(resource + 0x1c));
            if offset == 0 {
                continue;
            }
            let actions = (resource + 0x18).wrapping_add_signed(offset as isize);
            for a in (0..count as usize).map(|j| actions + j * 0x24) {
                let query: KnowledgeQuery = read(a + 0xc);
                if read::<u8>(a) < 2 && query.kind != KnowledgeQuery::EXTERN && !query.player_only && simple.len() < limit {
                    simple.push(query);
                }
            }
        }
    }
    (world, simple)
}

/// HostApi v16: 1 holds, 0 does not, -1 unknown or the server cannot.
pub unsafe extern "C" fn api_knowledge(player: u32, query: *const KnowledgeQuery) -> i32 {
    if !hooks::available(hooks::Feature::Knowledge) || query.is_null() {
        return -1;
    }
    match evaluate(player, &*query) {
        Some(true) => 1,
        Some(false) => 0,
        None => -1,
    }
}
