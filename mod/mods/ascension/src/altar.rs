//! The Paragon tile in the Flame altar's menu, beside the game's Reskill: its page takes
//! Paragon ranks back for Runes, one rank at a time or all at once, laid out like the
//! game's Reskill page (points, individual nodes, full reset).

use shroudlink_sdk::ui::{Item, Node, ToClient, Window, STATION_FLAME_ALTAR};
use shroudlink_sdk::{log, World};

use crate::progress::{Account, Settings, SKILLS};
use crate::ID;

/// The tile's id, and the window id of its page.
pub const PAGE: &str = "altar";

pub fn tile() -> ToClient {
    ToClient::StationTile {
        owner: ID.into(),
        station: STATION_FLAME_ALTAR.into(),
        id: PAGE.into(),
        title: "Paragon".into(),
        description: "Take Paragon ranks back for Runes: one rank at a time, or all of them at once.".into(),
    }
}

/// How far from the player an inventory counts as the base's storage: the game's Reskill
/// pays from the backpack and the base's chests, as crafting does; a fully upgraded
/// altar builds 160 m across. The nearest chests pay first, a neighbour's base last.
pub const STORAGE_RADIUS: f64 = 80.0;

/// Where a player's Runes (the refund item) are: in the backpack, and in the base's storage
/// as (inventory, slot, count).
pub struct Runes {
    pub carried: u32,
    pub stored: Vec<(u32, u64, u32)>,
}

impl Runes {
    pub fn find(world: &World, player: u32, item: u32) -> Runes {
        let carried = world.inventory(player).iter().filter(|s| s.item == item).map(|s| s.count).sum();
        let here = world.position(player).unwrap_or_default();
        let distance = |e: u32| world.position(e).map_or(f64::MAX, |p| (0..3).map(|i| (p[i] - here[i]).powi(2)).sum::<f64>());
        let mut near = world.inventories_near(player, STORAGE_RADIUS);
        near.sort_by(|&a, &b| distance(a).total_cmp(&distance(b)));
        let stored = near
            .into_iter()
            .flat_map(|inv| world.inventory(inv).into_iter().filter(|s| s.item == item && s.count > 0).map(move |s| (inv, s.id, s.count)))
            .collect();
        Runes { carried, stored }
    }

    pub fn total(&self) -> u32 {
        self.carried + self.stored.iter().map(|s| s.2).sum::<u32>()
    }

    /// Pays `cost`: from the backpack first, the rest from storage. Nothing is taken when
    /// there are not enough.
    pub fn pay(&self, world: &World, player: u32, item: u32, cost: u32) -> bool {
        if self.total() < cost {
            return false;
        }
        let from_backpack = self.carried.min(cost);
        if from_backpack > 0 && !world.pay_items(player, item, from_backpack) {
            return false;
        }
        let mut left = cost - from_backpack;
        for &(inv, slot, count) in &self.stored {
            if left == 0 {
                break;
            }
            left -= world.remove_items(inv, slot, left.min(count)).min(left);
        }
        if left > 0 {
            log!("ascension: {left} of {cost} Runes were missing from storage");
        }
        true
    }
}

/// "1 Rune", "3 Runes".
pub fn runes_text(n: u32) -> String {
    format!("{n} Rune{}", if n == 1 { "" } else { "s" })
}

/// Runes one rank of skill `i` costs to take back: its Paragon points.
pub fn unlearn_cost(i: usize, s: &Settings) -> u32 {
    SKILLS.get(i).map_or(0, |k| k.cost) * s.refund_point_cost
}

/// Runes taking every rank back costs: every Paragon point spent.
pub fn reset_cost(a: &Account, s: &Settings) -> u32 {
    a.paragon_spent() * s.refund_point_cost
}

pub fn page(a: &Account, s: &Settings, runes: u32) -> ToClient {
    let have = format!("{runes} in your backpack and the base's storage");
    let content = vec![
        Node::Text { text: format!("Available Paragon points: {}", a.paragon_unspent(s)) },
        Node::Text { text: format!("Refundable Paragon points: {}", a.paragon_spent()) },
        Node::Separator,
        Node::Heading { text: "INDIVIDUAL NODES".into() },
        Node::Text { text: format!("Cost: {} per Paragon point, {have}", runes_text(s.refund_point_cost)) },
        Node::Row {
            children: vec![
                Node::ItemGrid { id: "rank_cost".into(), columns: 1, items: vec![Item { id: s.refund_item, count: s.refund_point_cost }] },
                Node::Button { id: "modify".into(), label: "Modify Skill Tree...".into() },
            ],
        },
        Node::Separator,
        Node::Heading { text: "FULL RESET".into() },
        Node::Text { text: format!("Cost: {}, {have}", runes_text(reset_cost(a, s))) },
        Node::Row {
            children: vec![
                Node::ItemGrid { id: "all_cost".into(), columns: 1, items: vec![Item { id: s.refund_item, count: reset_cost(a, s) }] },
                Node::Button { id: "refund_all".into(), label: "Refund all".into() },
            ],
        },
    ];
    ToClient::Open { owner: ID.into(), window: Window { id: PAGE.into(), title: "Take Paragon ranks back".into(), content } }
}

/// What a click on the page, or the refund key in the Paragon tree, asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// the page opened: show it
    Show,
    /// show the Paragon tree in the altar's reskill tree screen
    ModifyTree,
    RefundAll,
    /// one rank of `SKILLS[i]`
    Unlearn(usize),
}

pub fn action(node: &str) -> Option<Action> {
    match node {
        "open" => Some(Action::Show),
        "modify" => Some(Action::ModifyTree),
        "refund_all" => Some(Action::RefundAll),
        _ => None,
    }
}

/// The refund key on a node of the Paragon tree.
pub fn tree_unlearn(node: &str) -> Option<Action> {
    SKILLS.iter().position(|s| s.key == node).map(Action::Unlearn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_map_to_actions() {
        assert_eq!(action("modify"), Some(Action::ModifyTree));
        assert_eq!(action("refund_all"), Some(Action::RefundAll));
        assert_eq!(tree_unlearn("glide"), Some(Action::Unlearn(SKILLS.iter().position(|s| s.key == "glide").unwrap())));
        assert_eq!(tree_unlearn("nope"), None);
    }

    #[test]
    fn costs_follow_paragon_points() {
        let s = Settings::default();
        let mut a = Account { level: 10, ..Account::default() };
        let mining = SKILLS.iter().position(|k| k.key == "mining").unwrap();
        let treasure = SKILLS.iter().position(|k| k.key == "treasure").unwrap();
        assert!(a.learn(mining, &s) && a.learn(treasure, &s));
        assert_eq!(unlearn_cost(treasure, &s), SKILLS[treasure].cost);
        assert_eq!(reset_cost(&a, &s), SKILLS[mining].cost + SKILLS[treasure].cost);
    }
}
