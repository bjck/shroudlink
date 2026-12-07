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

/// A summon the mod changed, so it is changed once.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Changed {
    permanent: bool,
    level: f64,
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
        if !permanent && levels <= 0.0 {
            return 0;
        }
        let master = world.attribute(player, attr::LEVEL).unwrap_or(0.0);
        let mut count = 0;
        for e in Summons::of(world, player, players) {
            if world.attribute(e, attr::HEALTH).is_none_or(|h| h <= 0.0) {
                continue;
            }
            let before = self.changed.get(&e).copied();
            let mut now = before.unwrap_or(Changed { permanent: false, level: 0.0 });
            if permanent && !now.permanent {
                let life = world.field::<i64>(e, "LifeTime", "lifeTime.value").unwrap_or(0);
                let end = world.field::<i64>(e, "LifeTime", "endOfLife.value");
                let moved = end.is_some_and(|end| life <= 0 || world.set_field(e, "LifeTime", "endOfLife.value", end.saturating_add(life.saturating_mul(LIFETIMES_AHEAD))));
                if world.set_field(e, "LifeTime", "preventDestroy", true) && moved {
                    now.permanent = true;
                }
                if !self.logged {
                    log!("ascension: summon {e} of player {player}: lifeTime {life}, endOfLife {end:?}, owner {:?}, pool {:?}", world.field::<u32>(e, "OwnerRelationship", "ownerEntityId.id"), world.field::<u8>(e, "SpawnLimit", "spawnLimitPool"));
                }
            }
            let want = (master + levels).round();
            let level = world.attribute(e, attr::LEVEL);
            if levels > 0.0 && level.is_some_and(|l| l < want) {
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

    /// Forgets summons that died or unloaded.
    pub fn forget_gone(&mut self, world: &World) {
        self.changed.retain(|&e, _| world.attribute(e, attr::HEALTH).is_some_and(|h| h > 0.0));
    }
}
