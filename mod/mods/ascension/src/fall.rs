//! Feather fall and Weightless: a player's falls count as shorter.
//!
//! Where fall damage starts and kills (`FallDamage.fallDamageStartDistance` 8 m and
//! `fallDamageLethalDistance` 16 m) is template data that every player shares; an entity
//! stores only `DynamicFallDamage`. So the mod moves the start of each fall instead: while
//! `wasFalling`, `fallStartAltitude` is lowered by the player's bonus once per fall, and the
//! landing measures a shorter fall. Mods tick once a second and a fall that hurts lasts at
//! least 1.3 s, so every such fall is seen while it lasts. A jump resets the start at its
//! apex (`resetFallAltitudeOnApex`): that is a new start, and it is lowered again.

use std::collections::HashMap;

use shroudlink_sdk::{log, World};

const COMPONENT: &str = "FallDamage";

#[derive(Default)]
pub struct Fall {
    /// player -> the start altitude the mod wrote for the fall in progress
    written: HashMap<u32, f32>,
    /// players whose first shortened fall was logged (the scale is not tested yet)
    logged: Vec<u32>,
}

impl Fall {
    /// Shortens the fall `player` is in by `metres`; call once per tick for players with a bonus.
    pub fn update(&mut self, world: &World, player: u32, metres: f32) {
        if metres <= 0.0 || world.field::<bool>(player, COMPONENT, "wasFalling") != Some(true) {
            self.written.remove(&player);
            return;
        }
        let Some(start) = world.field::<f32>(player, COMPONENT, "fallStartAltitude") else { return };
        if self.written.get(&player) == Some(&start) {
            return;
        }
        let lowered = start - metres;
        if world.set_field(player, COMPONENT, "fallStartAltitude", lowered) {
            self.written.insert(player, lowered);
            if !self.logged.contains(&player) {
                self.logged.push(player);
                log!("ascension: player {player} falls from {start}, counted from {lowered} (at {:?})", world.position(player));
            }
        }
    }

    pub fn forget(&mut self, player: u32) {
        self.written.remove(&player);
    }
}
