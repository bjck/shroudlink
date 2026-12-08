//! Undying servants and Lord of bones: the player's skeletons (the necromancy spell) and the
//! necromancy gems' servants stay until slain, and fight above their master's level.
//!
//! A summon (`Player_Companion_Lesser_Skeleton_Weakling_Necromancy_Spell_*` and the gems')
//! is a `PlayerAlly` (faction 11) with a `LifeTime` (60 s for the spell's skeleton, then
//! `endOfLife`), a `SpawnLimit` pool (Skeleton 1, the gems 2 to 4; Totem 0 and the spell
//! zones are not servants) and `EnemyScaling`, so its Level drives its health and damage as
//! an enemy's does (the game's `enemy_scaling`). Its master is `OwnerRelationship.ownerEntityId`; one
//! without an owner belongs to the nearest player. Survivors are `PlayerAlly` too but have
//! no `LifeTime`.
//!
//! Undying servants are sent away (their `endOfLife` goes back to when they came) when their
//! master rests in a bed, leaves them far behind, asks for it in the Ascension window or
//! takes Undying back. `LifeTime` is saved with the world and no summon template sets
//! `preventDestroy`: a servant that has it but that the mod does not know was made undying
//! before it unloaded or the server restarted, and is sent away too.

use std::collections::HashMap;

use shroudlink_sdk::{attr, log, World};

/// metres around a player in which their summons are looked for
const RADIUS: f64 = 60.0;
const PLAYER_ALLY: u8 = 11;
/// `keen::SpawnLimitPool`: Skeleton, GemOfLesserNecromancy, GemOfNecromancy, GemOfGreaterNecromancy
const SERVANT_POOLS: std::ops::RangeInclusive<u8> = 1..=4;
/// a permanent summon's end of life moves this many of its lifetimes ahead (60 s: 16 hours;
/// keeps the game's own time scale, whatever its unit)
const LIFETIMES_AHEAD: i64 = 1000;
/// metres from their master past which undying servants are sent away
const LEFT_BEHIND: f64 = 100.0;
/// `actor::StateFlag::Sleeping` in `Actor.currentState`
const SLEEPING: u64 = 1 << 11;

/// A summon the mod changed, so it is changed once.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Changed {
    master: u32,
    permanent: bool,
    level: f64,
    /// `endOfLife` when it came (the game's time), for sending it away
    came: Option<i64>,
    dismissed: bool,
}

#[derive(Default)]
pub struct Summons {
    changed: HashMap<u32, Changed>,
    logged: bool,
}

fn servant(world: &World, entity: u32) -> bool {
    let ally = world.field::<u8>(entity, "Faction", "faction") == Some(PLAYER_ALLY);
    // a pool the entity does not store says nothing: owner and LifeTime decide then
    ally && world.field::<u8>(entity, "SpawnLimit", "spawnLimitPool").is_none_or(|p| SERVANT_POOLS.contains(&p))
}

fn distance(a: Option<[f64; 3]>, b: Option<[f64; 3]>) -> f64 {
    match (a, b) {
        (Some(a), Some(b)) => ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt(),
        _ => f64::INFINITY,
    }
}

/// Whether `player` lies in a bed. A bed's action sets `Sleeping` through its overrides, not
/// in `currentState`: the game tests a flag as `currentState`, plus the action's
/// `setStateMask` and minus its `unsetStateMask` while the action plays (`playbackContext.state`
/// bit 0, docs/research/locomotion.md).
pub fn sleeping(world: &World, player: u32) -> bool {
    let actor = |path: &str| world.field::<u64>(player, "Actor", path);
    let Some(mut state) = actor("currentState") else { return false };
    if world.field::<u8>(player, "Actor", "currentAction.playbackContext.state").is_some_and(|s| s & 1 != 0) {
        state |= actor("currentAction.playbackContext.setStateMask").unwrap_or(0);
        state &= !actor("currentAction.playbackContext.unsetStateMask").unwrap_or(0);
    }
    state & SLEEPING != 0
}

/// Ends `entity`'s life now: `endOfLife` back to `came` (in the past), and the game may
/// destroy it again. The game removes it as it removes a summon whose time is up.
fn send_away(world: &World, entity: u32, came: Option<i64>) -> bool {
    let Some(came) = came else { return false };
    world.set_field(entity, "LifeTime", "preventDestroy", false) && world.set_field(entity, "LifeTime", "endOfLife.value", came)
}

impl Summons {
    /// The servants of `player` among the loaded entities around them. `players`: everyone
    /// online, for summons without an owner.
    fn of(world: &World, player: u32, players: &[u32]) -> Vec<u32> {
        let positions: Vec<(u32, Option<[f64; 3]>)> = players.iter().map(|&p| (p, world.position(p))).collect();
        world
            .entities_near(player, RADIUS, "LifeTime")
            .into_iter()
            .filter(|&e| !players.contains(&e) && servant(world, e))
            .filter(|&e| match world.field::<u32>(e, "OwnerRelationship", "ownerEntityId.id").filter(|&o| o != 0 && o != u32::MAX) {
                Some(owner) => owner == player,
                None => {
                    let at = world.position(e);
                    positions.iter().min_by(|a, b| distance(a.1, at).total_cmp(&distance(b.1, at))).is_some_and(|n| n.0 == player)
                }
            })
            .collect()
    }

    /// Applies `player`'s ranks to their servants: `permanent`, and `levels` above the
    /// player's own level (0: their own). Call every few seconds; returns how many changed.
    pub fn update(&mut self, world: &World, player: u32, players: &[u32], permanent: bool, levels: f64) -> u32 {
        let undying = self.changed.values().any(|c| c.master == player && c.permanent && !c.dismissed);
        if !permanent && levels <= 0.0 && !undying {
            return 0;
        }
        let master = world.attribute(player, attr::LEVEL).unwrap_or(0.0);
        let mut count = 0;
        for e in Summons::of(world, player, players) {
            if world.attribute(e, attr::HEALTH).is_none_or(|h| h <= 0.0) {
                continue;
            }
            let before = self.changed.get(&e).copied();
            if before.is_some_and(|c| c.dismissed) {
                continue;
            }
            let mut now = before.unwrap_or(Changed { master: player, permanent: false, level: 0.0, came: None, dismissed: false });
            let life = world.field::<i64>(e, "LifeTime", "lifeTime.value").unwrap_or(0);
            let end = world.field::<i64>(e, "LifeTime", "endOfLife.value");
            if before.is_none() && world.field::<bool>(e, "LifeTime", "preventDestroy") == Some(true) {
                // undying from before the mod lost it: left behind
                now.came = end.map(|end| end.saturating_sub(life.saturating_mul(LIFETIMES_AHEAD + 1)));
                now.permanent = true;
                now.dismissed = send_away(world, e, now.came);
                log!("ascension: undying summon {e} found again near player {player}, sent away: {}", now.dismissed);
            } else if permanent && !now.permanent {
                now.came = end.map(|end| end.saturating_sub(life));
                let moved = end.is_some_and(|end| life <= 0 || world.set_field(e, "LifeTime", "endOfLife.value", end.saturating_add(life.saturating_mul(LIFETIMES_AHEAD))));
                if world.set_field(e, "LifeTime", "preventDestroy", true) && moved {
                    now.permanent = true;
                }
                if !self.logged {
                    log!("ascension: summon {e} of player {player}: lifeTime {life}, endOfLife {end:?}, owner {:?}, pool {:?}", world.field::<u32>(e, "OwnerRelationship", "ownerEntityId.id"), world.field::<u8>(e, "SpawnLimit", "spawnLimitPool"));
                }
            } else if !permanent && now.permanent {
                // Undying taken back
                now.dismissed = send_away(world, e, now.came);
            }
            let want = (master + levels).round();
            let level = world.attribute(e, attr::LEVEL);
            if !now.dismissed && levels > 0.0 && level.is_some_and(|l| l < want) {
                if want > world.attribute(e, attr::LEVEL_MAX).unwrap_or(0.0) {
                    world.set_attribute(e, attr::LEVEL_MAX, want);
                }
                if world.set_attribute(e, attr::LEVEL, want) {
                    now.level = want;
                    if !self.logged {
                        log!("ascension: summon {e} of player {player}: level {:?} -> {want}", level);
                    }
                }
            }
            if Some(now) != before {
                self.changed.insert(e, now);
                self.logged = true;
                count += 1;
            }
        }
        count
    }

    /// Sends `player`'s undying servants away; returns how many went.
    pub fn dismiss(&mut self, world: &World, player: u32) -> u32 {
        let mut count = 0;
        for (&e, c) in self.changed.iter_mut().filter(|(_, c)| c.master == player && c.permanent && !c.dismissed) {
            if send_away(world, e, c.came) {
                c.dismissed = true;
                count += 1;
            }
        }
        count
    }

    /// Whether `player` has undying servants.
    pub fn has_undying(&self, player: u32) -> bool {
        self.changed.values().any(|c| c.master == player && c.permanent && !c.dismissed)
    }

    /// Sends away the undying servants whose master is offline or more than `LEFT_BEHIND`
    /// away. Returns the masters (online) who lost some.
    pub fn left_behind(&mut self, world: &World, players: &[u32]) -> Vec<u32> {
        let mut masters = Vec::new();
        for (&e, c) in self.changed.iter_mut().filter(|(_, c)| c.permanent && !c.dismissed) {
            let online = players.contains(&c.master);
            if online && distance(world.position(e), world.position(c.master)) <= LEFT_BEHIND {
                continue;
            }
            if send_away(world, e, c.came) {
                c.dismissed = true;
                log!("ascension: undying summon {e} of player {} left behind, sent away", c.master);
                if online && !masters.contains(&c.master) {
                    masters.push(c.master);
                }
            }
        }
        masters
    }

    /// Forgets summons that died or unloaded.
    pub fn forget_gone(&mut self, world: &World) {
        self.changed.retain(|&e, _| world.attribute(e, attr::HEALTH).is_some_and(|h| h > 0.0));
    }
}
