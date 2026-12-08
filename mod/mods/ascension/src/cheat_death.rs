//! Cheat death: a blow that would kill the player leaves them alive, then a cooldown.
//!
//! The core does the save (`World::set_death_guard`, host v13): right before the game's
//! death system, a guarded entity below 1 health gets a share of its maximum back and its
//! guard is used up. The mod arms the guard while the skill is ready, sees a used-up guard as
//! a save and arms it again after the cooldown. The cooldown belongs to the account, so
//! leaving and joining does not reset it.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use shroudlink_sdk::World;

/// share of the maximum health a saved player is left with
pub const SHARE: f32 = 0.3;

#[derive(Default)]
pub struct CheatDeath {
    /// player entities the mod armed a guard on
    armed: HashSet<u32>,
    /// account -> when Cheat death last saved it
    saved: HashMap<u64, Instant>,
}

impl CheatDeath {
    /// Arms, disarms or notices a save for `player`; call every tick. `cooldown`: seconds,
    /// None without the skill. Returns a message for the player when something happened.
    pub fn update(&mut self, world: &World, player: u32, account: u64, cooldown: Option<f32>) -> Option<String> {
        let Some(cooldown) = cooldown else {
            self.forget(world, player);
            return None;
        };
        if self.armed.contains(&player) {
            if world.death_guard(player).is_some() {
                return None;
            }
            self.armed.remove(&player);
            self.saved.insert(account, Instant::now());
            return Some(format!("Cheat death saved you. It is ready again in {}.", duration(cooldown)));
        }
        let cooling = self.saved.get(&account).map(|at| at.elapsed().as_secs_f32());
        if cooling.is_some_and(|s| s < cooldown) || !world.set_death_guard(player, SHARE) {
            return None;
        }
        self.armed.insert(player);
        cooling.map(|_| {
            self.saved.remove(&account);
            "Cheat death is ready again.".into()
        })
    }

    /// Removes `player`'s guard: the skill is gone, or the entity is no longer theirs.
    pub fn forget(&mut self, world: &World, player: u32) {
        if self.armed.remove(&player) {
            world.set_death_guard(player, 0.0);
        }
    }
}

fn duration(seconds: f32) -> String {
    let minutes = (seconds / 60.0).round() as u32;
    match minutes {
        0 => format!("{} seconds", seconds.round() as u32),
        1 => "1 minute".into(),
        m => format!("{m} minutes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_like_text() {
        assert_eq!(duration(300.0), "5 minutes");
        assert_eq!(duration(60.0), "1 minute");
        assert_eq!(duration(20.0), "20 seconds");
    }
}
