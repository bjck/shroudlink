//! Torment, the difficulty the player picks with Ascension: from Torment 1 hostile enemies
//! around a player are at least `min_level` (50), and each Torment level above 1 adds
//! `levels_per_torment` more; Torment 0 is the game's own. The game does the rest:
//! `enemy_scaling` rescales an enemy's health when its Level changes (keeping the health
//! percentage), its damage and the XP it gives follow Level, and the client shows the new
//! level (tested: a wolf at 150 nearly one-shot a level 50 player). An enemy is raised once,
//! never lowered while it lives; where players at different Torment levels meet, the higher
//! one wins.

use std::collections::HashMap;

use shroudlink_sdk::{attr, World};

/// `keen::FactionType` values that fight players: Fogger, Vukah, Scavenger, WildBeast,
/// Skeleton, Cyclops, Drak, Ancients. Not Wildlife (deer, …), FarmAnimal, PlayerAlly
/// (survivors), Player or Environment.
const HOSTILE: [u8; 8] = [2, 3, 4, 6, 10, 13, 14, 15];

/// An enemy this mod raised: its own level and maximum, and what it was raised to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Raised {
    pub base: f64,
    pub base_max: f64,
    pub level: f64,
}

#[derive(Default)]
pub struct Torment {
    pub raised: HashMap<u32, Raised>,
}

/// The level an enemy of level `base` gets at Torment `torment`.
pub fn target(base: f64, torment: u32, levels_per_torment: u32, min_level: f64) -> f64 {
    if torment == 0 {
        return base;
    }
    base.max(min_level) + ((torment - 1) * levels_per_torment) as f64
}

/// The loot boost at Torment `torment` (`World::set_loot_boost`): items at least `min_level`
/// plus the same levels enemies get, and per Torment level 10 % fewer common, 10 % more
/// rare, 15 % more epic and 25 % more legendary rolls; `treasure` (Treasure hunter ranks)
/// multiplies the rarity further, also at Torment 0. Better, not more: the number of drops
/// stays the game's. Torment 0 without Treasure hunter: the game's own loot.
pub fn loot(torment: u32, treasure: u32, min_level: f64, levels_per_torment: u32) -> (f64, f64, [f64; 5]) {
    let r = treasure as f64;
    let treasure = [1.0 / (1.0 + 0.06 * r), 1.0, 1.0, 1.0 + 0.08 * r, 1.0 + 0.12 * r];
    if torment == 0 {
        return (0.0, 0.0, treasure);
    }
    let t = torment as f64;
    let rarity = [1.0 / (1.0 + 0.1 * t), 1.0, 1.0 + 0.1 * t, 1.0 + 0.15 * t, 1.0 + 0.25 * t];
    (min_level, ((torment - 1) * levels_per_torment) as f64, std::array::from_fn(|i| rarity[i] * treasure[i]))
}

/// An enemy's maximum health at `level` (`enemy_health_for_level` `FUN_14092c3d0`, without
/// the player count and difficulty factors, which cancel in a ratio): about
/// `10 (1 + 0.15 L) x 1.08 x (1 + 0.01 L)^4 x 1.6 x (5 + L / 20)` (4.3k at 45, 52k at 105).
pub fn enemy_health(level: f64) -> f64 {
    10.0 * (1.0 + 0.15 * level) * 1.08 * (1.0 + 0.01 * level).powi(4) * 1.6 * (5.0 + level / 20.0)
}

/// How much more damage a player at Torment `torment` deals (1: the game's own). Gear
/// stops at item level 55 and is made for enemies around level 50; a Torment enemy has
/// [`enemy_health`] of its raised level (10 times as much at Torment 20). Weapons follow
/// that, less `kill_time` per Torment level above 1, so a kill takes that much longer
/// (0.1: twice as long at Torment 11) before Paragon and attributes make up for it.
pub fn weapon_scaling(torment: u32, levels_per_torment: u32, min_level: f64, kill_time: f64) -> f64 {
    if torment == 0 {
        return 1.0;
    }
    let level = target(min_level, torment, levels_per_torment, min_level);
    (enemy_health(level) / enemy_health(min_level) / (1.0 + kill_time * (torment - 1) as f64)).max(1.0)
}

fn hostile(world: &World, entity: u32) -> bool {
    world.component(entity, "Faction").and_then(|f| f.first().copied()).is_some_and(|f| HOSTILE.contains(&f))
}

impl Torment {
    /// Raises the hostile enemies within `radius` of `player` to Torment `torment`; returns how
    /// many were raised now.
    pub fn sweep(&mut self, world: &World, player: u32, torment: u32, levels_per_torment: u32, min_level: f64, radius: f64) -> u32 {
        let mut count = 0;
        for enemy in world.entities_near(player, radius, "EnemyScaling") {
            let Some(level) = world.attribute(enemy, attr::LEVEL) else { continue };
            if world.attribute(enemy, attr::HEALTH).is_none_or(|h| h <= 0.0) || !hostile(world, enemy) {
                continue;
            }
            // an id seen before but at another level is a new enemy with a reused id
            let known = self.raised.get(&enemy).copied().filter(|r| r.level == level);
            let (base, base_max) = match known {
                Some(r) => (r.base, r.base_max),
                None => (level, world.attribute(enemy, attr::LEVEL_MAX).unwrap_or(level)),
            };
            let want = target(base, torment, levels_per_torment, min_level);
            if want <= level {
                continue;
            }
            if want > world.attribute(enemy, attr::LEVEL_MAX).unwrap_or(0.0) && !world.set_attribute(enemy, attr::LEVEL_MAX, want) {
                continue;
            }
            if world.set_attribute(enemy, attr::LEVEL, want) {
                self.raised.insert(enemy, Raised { base, base_max, level: want });
                count += 1;
            }
        }
        count
    }

    /// Forgets enemies that died, unloaded or whose id now belongs to another entity.
    pub fn forget_gone(&mut self, world: &World) {
        self.raised.retain(|&e, r| world.attribute(e, attr::LEVEL) == Some(r.level) && world.attribute(e, attr::HEALTH).is_some_and(|h| h > 0.0));
    }

    /// Puts every raised enemy that still lives back to its own level (Torment 0 for all,
    /// or the mod is being switched off).
    pub fn lower_all(&mut self, world: &World) -> u32 {
        let mut count = 0;
        for (e, r) in std::mem::take(&mut self.raised) {
            if world.attribute(e, attr::LEVEL) == Some(r.level) && world.set_attribute(e, attr::LEVEL, r.base) {
                world.set_attribute(e, attr::LEVEL_MAX, r.base_max);
                count += 1;
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loot_gets_better_with_torment() {
        assert_eq!(loot(0, 0, 50.0, 3), (0.0, 0.0, [1.0; 5]));
        let (min, add, rarity) = loot(3, 0, 50.0, 3);
        assert_eq!((min, add), (50.0, 6.0));
        assert!(rarity[0] < 1.0 && rarity[4] > rarity[3] && rarity[3] > rarity[2] && rarity[2] > 1.0);
        let (min, _, treasure) = loot(0, 10, 50.0, 3);
        assert_eq!(min, 0.0, "Treasure hunter alone keeps item levels");
        assert!(treasure[0] < 1.0 && treasure[4] > treasure[3] && treasure[3] > 1.0);
        let (_, _, both) = loot(3, 10, 50.0, 3);
        assert!(both[4] > rarity[4] && both[0] < rarity[0], "the two multiply");
    }

    #[test]
    fn weapons_follow_enemy_health() {
        assert!((enemy_health(45.0) - 4292.0).abs() < 5.0 && (enemy_health(105.0) - 52396.0).abs() < 50.0, "the research's values");
        assert_eq!(weapon_scaling(0, 3, 50.0, 0.1), 1.0);
        assert_eq!(weapon_scaling(1, 3, 50.0, 0.1), 1.0);
        let t20 = weapon_scaling(20, 3, 50.0, 0.1);
        assert!((3.3..3.5).contains(&t20), "{t20}: health x10, kills 2.9 times as long");
        assert!((weapon_scaling(20, 3, 50.0, 0.0) - 10.04).abs() < 0.01, "no kill time: health alone");
    }

    #[test]
    fn torment_lifts_to_the_floor_then_adds() {
        assert_eq!(target(1.0, 0, 3, 50.0), 1.0, "Torment 0 is vanilla");
        assert_eq!(target(1.0, 1, 3, 50.0), 50.0);
        assert_eq!(target(1.0, 4, 3, 50.0), 59.0);
        assert_eq!(target(105.0, 1, 3, 50.0), 105.0, "stronger enemies keep their level");
        assert_eq!(target(105.0, 2, 3, 50.0), 108.0);
    }
}
