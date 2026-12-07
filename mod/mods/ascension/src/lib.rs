//! Ascension, the game past the level cap (mod/docs/ascension.md), in three parts:
//!
//! - **Ascension levels**: XP past the cap fills them without end. Each gives an attribute
//!   point for one of the six primary attributes and a Paragon point, and unlocks the next
//!   Torment level.
//! - **Paragon** (`progress.rs` `SKILLS`): a skill tree past the game's own, in four
//!   branches (Explorer, Survivor, Defender, Fighter) of skills that improve what the
//!   character already does; a few reach past attribute slots: falls (`fall.rs`), the
//!   player's summons (`summons.rs`) and loot (Treasure hunter). Shown on the game's SKILLS page under its own Paragon tab, and as a list in the
//!   Ascension window where the tree is not available.
//! - **Torment** (`torment.rs`): the difficulty a player picks up to their Ascension level.
//!   Enemies around them get stronger, loot and Ascension XP better.
//!
//! - XP: the game discards XP at the cap (`player_level` zeroes the gain) but still sends
//!   `XPGainedEvent`; XP of a player whose Level is at Level_Max counts here.
//! - Key: the player's Steam account (`World::player_account`, reported by the addon),
//!   as entity ids change every session. Characters of one account share it.
//! - Points go onto `X_Base` (what skill nodes raise), never the Flame or derived slots;
//!   Paragon ranks onto the slots of their skill. Slots are rebuilt when a player spawns:
//!   the mod adds its amount to each player entity once, on top of what the game, buffs and
//!   gear put there, and adds it again when the slot drops by exactly that much (a rebuild).
//!   What it added to which entity is saved with the server's process id, so a hot reload
//!   does not add twice and a restart starts over.
//! - Saved in `shroudlink_ascension.json` next to the server (`.new`, then renamed).

mod altar;
mod cheat_death;
mod fall;
mod progress;
mod summons;
mod torment;

use std::collections::HashMap;
use std::path::Path;

use cheat_death::CheatDeath;
use fall::Fall;
use summons::Summons;
use torment::Torment;
use progress::{ascension_required, Account, Branch, Settings, SKILLS, STATS};
use shroudlink_sdk::ui::{Event, MenuEntry, Node, ToClient, TreeLink, TreeNode, UiEvent, Window};
use shroudlink_sdk::{attr, export_mod, json, log, Events, GameEvent, Host, Known, Mod, Value, World};

const ID: &str = "ascension";
/// The Paragon tree (`ToClient::SkillTree`) and the tab that shows it share this id.
const TREE: &str = "paragon";
/// Centre of the game's skill tree space; the branch hubs around it, then the skills' rings.
const TREE_CENTRE: (f32, f32) = (4000.0, 4000.0);
const HUB_RADIUS: f32 = 420.0;
const RING_RADIUS: f32 = 820.0;
/// How much further out each ring sits than the one before.
const RING_STEP: f32 = 360.0;
/// The skill point emblem on the Paragon tree: purple (0xAABBGGRR; it multiplies the gold).
const PARAGON_TINT: u32 = 0xffff_3080;
const FILE: &str = "shroudlink_ascension.json";
/// ticks (about seconds) between saves of new XP
const SAVE_EVERY: u32 = 30;
/// ticks between checks for raised enemies and summons that are gone
const FORGET_EVERY: u32 = 30;
/// ticks between looks for new summons (a world scan per player with summon ranks)
const SUMMONS_EVERY: u32 = 2;

/// The tabs of the Ascension window (MODS > Ascension). The Paragon tab next to MODS shows
/// the Paragon skills as a tree as well.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tab {
    Attributes,
    Paragon,
    Torment,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Attributes, Tab::Paragon, Tab::Torment];

    fn label(self) -> &'static str {
        match self {
            Tab::Attributes => "Attributes",
            Tab::Paragon => "Paragon",
            Tab::Torment => "Torment",
        }
    }
}

const WINDOW: &str = "main";
/// metres from a Flame altar within which Paragon ranks can be taken back
const ALTAR_RADIUS: f64 = 10.0;
/// `PlayerSpawnPoint.target` of a Flame altar (`PlayerSpawnType::Base`)
const SPAWN_BASE: u8 = 2;

/// Whether `player` stands at a Flame altar: every altar is a base's spawn point. (The
/// game's own skill reset at the Flame raises no `UnlearnSkillEvent`, so it cannot take
/// Paragon ranks back with it: measured 2026-12-07.)
fn at_altar(world: &World, player: u32) -> bool {
    world.entities_near(player, ALTAR_RADIUS, "PlayerSpawnPoint").into_iter().any(|e| world.field::<u8>(e, "PlayerSpawnPoint", "target") == Some(SPAWN_BASE))
}

/// What the mod added to one player entity in this server run.
#[derive(Clone, Debug, PartialEq)]
struct Applied {
    account: u64,
    /// slot id -> (amount added, the slot right after the last look: a drop by exactly the
    /// amount is a rebuild)
    slots: HashMap<u32, (f64, f64)>,
    /// slot id -> (rebuilds seen, when the first of them was): a slot the game keeps
    /// rebuilding is one it sets itself (Comfort, from the shelter around the player)
    rebuilds: HashMap<u32, (u32, std::time::Instant)>,
}

/// rebuilds within `REBUILD_WINDOW` after which a slot is left to the game
const REBUILDS_GIVE_UP: u32 = 3;
const REBUILD_WINDOW: std::time::Duration = std::time::Duration::from_secs(60);

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-3 * a.abs().max(b.abs()).max(1.0)
}

#[derive(Default)]
pub struct Ascension {
    settings: Settings,
    accounts: HashMap<u64, Account>,
    applied: HashMap<u32, Applied>,
    clients: Vec<u64>,
    /// client -> its player entity, as last seen
    players: HashMap<u64, u32>,
    /// clients with the window open, and its tab
    open: HashMap<u64, Tab>,
    /// players at the cap without a known account, told once
    warned: Vec<u32>,
    dirty: bool,
    ticks: u32,
    torment: Torment,
    /// round robin over the players at a torment, one sweep per tick
    sweep_next: usize,
    /// clients that have their Paragon tree
    trees_sent: Vec<u64>,
    fall: Fall,
    summons: Summons,
    cheat_death: CheatDeath,
    /// player -> the Rested slot as last seen: logged when it changes, to check Home comforts
    rested: HashMap<u32, f64>,
}

impl Ascension {
    fn load(&mut self) {
        let Ok(text) = std::fs::read_to_string(FILE) else { return };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            log!("ascension: {FILE} is not valid JSON, starting empty (the file is kept until the next save)");
            return;
        };
        self.settings = Settings::from_json(&v["settings"]);
        self.accounts = v["accounts"].as_object().into_iter().flatten().filter_map(|(k, a)| Some((k.parse().ok()?, Account::from_json(a)))).collect();
        // settings or skills changed: more spent than they give comes back for free
        for (key, a) in &mut self.accounts {
            if a.validate(&self.settings) {
                log!("ascension: account {key}: more points spent than Ascension {} gives now, taken back", a.level);
                self.dirty = true;
            }
        }
        // what was added to which entity survives a hot reload, not a server restart
        if v["session"]["pid"].as_u64() == Some(std::process::id() as u64) {
            for a in v["session"]["applied"].as_array().into_iter().flatten() {
                let (Some(entity), Some(account)) = (a["entity"].as_u64(), a["account"].as_str().and_then(|s| s.parse().ok())) else { continue };
                let slots = a["slots"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| Some((s[0].as_u64()? as u32, (s[1].as_f64()?, s[2].as_f64().unwrap_or(f64::NAN)))))
                    .collect();
                self.applied.insert(entity as u32, Applied { account, slots, rebuilds: HashMap::new() });
            }
        }
        log!("ascension: {} account(s), {} player(s) with points this run", self.accounts.len(), self.applied.len());
    }

    fn save(&mut self) {
        let accounts: serde_json::Map<String, Value> = self.accounts.iter().map(|(k, a)| (k.to_string(), a.to_json())).collect();
        let applied: Vec<Value> = self
            .applied
            .iter()
            .map(|(e, a)| {
                let slots: Vec<Value> = a.slots.iter().map(|(id, (amount, seen))| json!([id, amount, if seen.is_finite() { json!(seen) } else { Value::Null }])).collect();
                json!({ "entity": e, "account": a.account.to_string(), "slots": slots })
            })
            .collect();
        let text = serde_json::to_string_pretty(&json!({
            "settings": self.settings.to_json(),
            "accounts": accounts,
            "session": { "pid": std::process::id(), "applied": applied },
        }))
        .unwrap_or_default();
        let new = Path::new(FILE).with_extension("json.new");
        match std::fs::write(&new, text).and_then(|_| std::fs::rename(&new, FILE)) {
            Ok(()) => self.dirty = false,
            Err(e) => log!("ascension: could not save {FILE}: {e}"),
        }
    }

    fn client_of(&self, player: u32) -> Option<u64> {
        self.players.iter().find(|(_, &p)| p == player).map(|(&c, _)| c)
    }

    /// Adds or takes back what the account gives (attribute points, Paragon ranks, and
    /// `weapons`, the Torment's damage factor, on `DamageMod_Multiplier`) until each slot of
    /// the player holds it on top of its own value. Returns whether anything was written.
    fn sync(&mut self, world: &World, player: u32, account: u64, weapons: f64) -> bool {
        let wanted: Vec<(u32, f64)> = self.accounts.get(&account).map_or_else(Vec::new, |a| {
            let mut by_slot: Vec<(u32, f64)> = Vec::new();
            let torment = (weapons > 1.0).then_some(("DamageMod_Multiplier", weapons - 1.0));
            for (name, amount) in a.bonuses().into_iter().chain(torment) {
                let Some(id) = attr::id_of(name) else { continue };
                match by_slot.iter_mut().find(|s| s.0 == id) {
                    Some(s) => s.1 += amount,
                    None => by_slot.push((id, amount)),
                }
            }
            by_slot
        });
        let entry = self.applied.entry(player).or_insert_with(|| Applied { account, slots: HashMap::new(), rebuilds: HashMap::new() });
        if entry.account != account {
            *entry = Applied { account, slots: HashMap::new(), rebuilds: HashMap::new() };
        }
        // slots the account no longer adds to are taken back too
        let mut ids: Vec<u32> = wanted.iter().map(|w| w.0).collect();
        let old: Vec<u32> = entry.slots.keys().filter(|id| !ids.contains(id)).copied().collect();
        ids.extend(old);
        let mut wrote = false;
        for id in ids {
            let want = wanted.iter().find(|w| w.0 == id).map_or(0.0, |w| w.1);
            let Some(current) = world.attribute(player, id) else { continue };
            let (mut added, seen) = entry.slots.get(&id).copied().unwrap_or((0.0, f64::NAN));
            // the game rebuilt the slot (a spawn): what we added is gone
            if entry.rebuilds.get(&id).is_some_and(|r| r.0 >= REBUILDS_GIVE_UP) {
                continue;
            }
            if added != 0.0 && seen.is_finite() && same(current, seen - added) {
                added = 0.0;
                let r = entry.rebuilds.entry(id).or_insert((0, std::time::Instant::now()));
                if r.1.elapsed() > REBUILD_WINDOW {
                    *r = (0, std::time::Instant::now());
                }
                r.0 += 1;
                if r.0 >= REBUILDS_GIVE_UP {
                    log!("ascension: player {player}: the game keeps setting {} itself ({} rebuilds within {} s): left alone", attr::name_of(id).unwrap_or("?"), r.0, REBUILD_WINDOW.as_secs());
                    entry.slots.remove(&id);
                    continue;
                }
                log!("ascension: player {player}: slot {id:#010x} was rebuilt, adding {want} again");
            }
            let mut written = false;
            if want != added && world.set_attribute(player, id, current + want - added) {
                added = want;
                wrote = true;
                written = true;
            }
            let now = world.attribute(player, id).unwrap_or(current);
            if written {
                // the scale of most Paragon slots is not known yet: this is how it gets measured
                log!("ascension: player {player}: {} {current} -> {now} (adds {want})", attr::name_of(id).unwrap_or("?"));
            }
            if added == 0.0 && want == 0.0 {
                entry.slots.remove(&id);
            } else {
                entry.slots.insert(id, (added, now));
            }
        }
        wrote
    }

    /// Raises the enemies around one player at a torment (round robin, one per tick); with
    /// nobody at a torment, puts raised enemies back to their own level.
    fn sweep(&mut self, world: &World) {
        if self.ticks % FORGET_EVERY == 0 {
            self.torment.forget_gone(world);
            self.summons.forget_gone(world);
        }
        let tormented: Vec<(u32, u32)> = self
            .players
            .values()
            .filter_map(|&p| {
                let torment = self.accounts.get(&world.player_account(p)?)?.torment(&self.settings);
                (torment > 0).then_some((p, torment))
            })
            .collect();
        // loot follows the highest Torment and Treasure hunter among the players online (the
        // game's loot rolls carry no player; on a server of friends they mostly play together)
        let highest = tormented.iter().map(|d| d.1).max().unwrap_or(0);
        let treasure = self.players.values().filter_map(|&p| Some(self.accounts.get(&world.player_account(p)?)?.treasure())).max().unwrap_or(0);
        let (min_level, add_levels, rarity) = torment::loot(highest, treasure, self.settings.torment_min_level, self.settings.levels_per_torment);
        world.set_loot_boost(min_level, add_levels, rarity);
        if tormented.is_empty() {
            if !self.torment.raised.is_empty() {
                let lowered = self.torment.lower_all(world);
                log!("ascension: nobody at a Torment level, {lowered} enemy(s) back to their own level");
            }
            return;
        }
        let (player, torment) = tormented[self.sweep_next % tormented.len()];
        self.sweep_next = self.sweep_next.wrapping_add(1);
        let raised = self.torment.sweep(world, player, torment, self.settings.levels_per_torment, self.settings.torment_min_level, self.settings.torment_radius);
        if raised > 0 {
            log!("ascension: {raised} enemy(s) around player {player} raised to Torment {torment} ({} raised in all)", self.torment.raised.len());
        }
    }

    fn window(&self, world: &World, client: u64, tab: Tab) -> ToClient {
        let selected = Tab::ALL.iter().position(|&t| t == tab).unwrap_or(0) as u32;
        let mut content = vec![Node::Tabs { id: "tabs".into(), tabs: Tab::ALL.iter().map(|t| t.label().to_string()).collect(), selected }];
        let player = self.players.get(&client).copied();
        let account = player.and_then(|p| world.player_account(p));
        match (player, account) {
            (None, _) => content.push(Node::Text { text: "Open any chest once, so the server knows which player you are.".into() }),
            (Some(_), None) => content.push(Node::Text { text: "Your shroudlink addon is too old to keep Ascension: please update it.".into() }),
            (Some(p), Some(account)) => {
                let a = self.accounts.get(&account).cloned().unwrap_or_default();
                self.header(world, p, &a, &mut content);
                match tab {
                    Tab::Attributes => self.attributes_tab(&a, &mut content),
                    Tab::Paragon => self.paragon_tab(&a, &mut content),
                    Tab::Torment => self.torment_tab(world, p, &a, &mut content),
                }
            }
        }
        ToClient::Open { owner: ID.into(), window: Window { id: WINDOW.into(), title: "Ascension".into(), content } }
    }

    /// The Paragon page of the Flame altar (`altar::page`) and the refund key in the Paragon
    /// tree it opens.
    fn altar_event(&mut self, host: &mut Host, client: u64, action: altar::Action) {
        let world = host.world();
        let Some(player) = world.player_of(client) else { return };
        let Some(key) = world.player_account(player) else { return };
        self.players.insert(client, player);
        let mut note = None;
        let s = &self.settings;
        if let altar::Action::RefundAll | altar::Action::Unlearn(_) = action {
            let a = self.accounts.entry(key).or_default();
            let mut after = a.clone();
            let (possible, cost) = match action {
                altar::Action::Unlearn(i) => (after.unlearn(i), altar::unlearn_cost(i, s)),
                _ => {
                    after.reset_paragon();
                    (a.paragon_ranks() > 0, altar::reset_cost(a, s))
                }
            };
            if !at_altar(&world, player) {
                note = Some("Stand at a Flame altar to take Paragon ranks back.".to_string());
            } else if !possible {
                note = Some(match action {
                    altar::Action::Unlearn(i) if a.paragon[i] == 0 => format!("{} has no rank to take back.", SKILLS[i].name),
                    altar::Action::Unlearn(i) => format!("{} keeps its last rank: another skill needs it.", SKILLS[i].name),
                    _ => "No Paragon ranks to take back.".into(),
                });
            } else if !altar::Runes::find(&world, player, s.refund_item).pay(&world, player, s.refund_item, cost) {
                note = Some(format!("Taking that back costs {}, from your backpack or the base's storage.", altar::runes_text(cost)));
            } else {
                log!("ascension: player {player} paid {}: {action:?}", altar::runes_text(cost));
                *a = after;
                self.dirty = true;
            }
        }
        if self.dirty {
            let weapons = self.weapons(&world, player);
            if self.sync(&world, player, key, weapons) {
                self.save();
            }
        }
        let runes = altar::Runes::find(&world, player, self.settings.refund_item).total();
        let page = self.accounts.get(&key).map(|a| altar::page(a, &self.settings, runes));
        drop(world);
        if let Some(page) = page {
            host.send(client, &page.to_message());
        }
        if let Some(text) = note {
            host.send(client, &ToClient::Notify { owner: ID.into(), text }.to_message());
        }
        self.send_tree(host, client);
        if action == altar::Action::ModifyTree {
            host.send(client, &ToClient::ReskillTree { owner: ID.into(), id: TREE.into() }.to_message());
        }
    }

    fn header(&self, world: &World, player: u32, a: &Account, content: &mut Vec<Node>) {
        content.push(Node::Heading { text: format!("Ascension {}", a.level) });
        let at_cap = matches!((world.attribute(player, attr::LEVEL), world.attribute(player, attr::LEVEL_MAX)), (Some(l), Some(m)) if l >= m);
        content.push(Node::Text {
            text: if at_cap {
                format!("XP {} / {} to Ascension {}", a.xp, ascension_required(a.level), a.level + 1)
            } else {
                "Ascension starts at the level cap: XP you earn past it counts here.".into()
            },
        });
        content.push(Node::Separator);
    }

    fn attributes_tab(&self, a: &Account, content: &mut Vec<Node>) {
        let s = &self.settings;
        content.push(Node::Text { text: format!("Points to spend: {}", a.unspent(s)) });
        content.push(Node::Text {
            text: format!(
                "{} point{} every {} Ascension levels, at most {} per attribute, on top of what your skills and gear give.",
                s.points_per_level,
                if s.points_per_level == 1 { "" } else { "s" },
                s.levels_per_attribute_point,
                s.max_points_per_attribute
            ),
        });
        for (i, (key, name)) in STATS.iter().enumerate() {
            content.push(Node::Row {
                children: vec![Node::Button { id: format!("add:{key}"), label: "+1".into() }, Node::Text { text: format!("{name} +{}", a.points[i]) }],
            });
        }
        content.push(Node::Row { children: vec![Node::Button { id: "reset".into(), label: "Take all points back".into() }] });
    }

    fn paragon_tab(&self, a: &Account, content: &mut Vec<Node>) {
        let s = &self.settings;
        content.push(Node::Text { text: format!("Paragon points to spend: {} of {}", a.paragon_unspent(s), a.level * s.paragon_per_level) });
        content.push(Node::Text { text: "Spend them here, or on the Paragon tab of the SKILLS page. The Paragon tile of a Flame altar takes ranks back for Runes.".into() });
        for branch in Branch::ALL {
            content.push(Node::Separator);
            content.push(Node::Heading { text: branch.name().into() });
            for (i, skill) in SKILLS.iter().enumerate().filter(|(_, s)| s.branch == branch) {
                content.push(Node::Row {
                    children: vec![
                        Node::Button { id: format!("learn:{}", skill.key), label: "+1".into() },
                        Node::Text { text: format!("{}  {}/{}{}", skill.name, a.paragon[i], skill.max_rank, if skill.verified { "" } else { "  (experimental)" }) },
                    ],
                });
                // the game's font has no filled box glyph: the ranks as text
                let after = skill.requires.and_then(|k| SKILLS.iter().find(|s| s.key == k)).map_or(String::new(), |p| format!(", after a rank of {}", p.name));
                let cost = if skill.cost == 1 { String::new() } else { format!(", {} points a rank", skill.cost) };
                let per_rank = if skill.max_rank == 1 { "" } else { " per rank" };
                content.push(Node::Text { text: format!("{}{per_rank}{cost}{after}", skill.effect) });
            }
        }
    }

    /// Torment as a table: one row per level, clicked to choose it.
    fn torment_tab(&self, world: &World, player: u32, a: &Account, content: &mut Vec<Node>) {
        let s = &self.settings;
        let (chosen, unlocked) = (a.torment(s), a.unlocked_torment(s));
        let level = |t: u32| torment::target(s.torment_min_level, t, s.levels_per_torment, s.torment_min_level);
        let health = |t: u32| torment::enemy_health(level(t)) / torment::enemy_health(s.torment_min_level);
        let weapons = |t: u32| torment::weapon_scaling(t, s.levels_per_torment, s.torment_min_level, s.torment_kill_time);
        let legendary = |t: u32| (torment::loot(t, 0, s.torment_min_level, s.levels_per_torment).2[4] - 1.0) * 100.0;
        content.push(Node::Heading { text: if chosen == 0 { "Torment off".into() } else { format!("Torment {chosen}") } });
        content.push(Node::Text {
            text: if chosen == 0 {
                "Enemies, loot and XP as the game made them.".into()
            } else {
                format!(
                    "Hostile enemies around you are at least level {:.0} with {:.1} times the health and hit harder. Your weapons deal {:.1} times the damage. More rare, epic and legendary loot, {:.0} % more Ascension XP.",
                    level(chosen),
                    health(chosen),
                    weapons(chosen),
                    s.torment_xp_bonus * chosen as f64 * 100.0
                )
            },
        });
        let effective = self.effective_torment(world, player);
        if effective > chosen {
            content.push(Node::Text { text: format!("A player near you is at Torment {effective}: the enemies around you and your weapons follow it.") });
        }
        content.push(Node::Text {
            text: if unlocked < s.max_torment {
                format!("Click a level to choose it. Torment {} opens at Ascension {}.", unlocked + 1, (unlocked + 1) * s.levels_per_torment_unlock)
            } else {
                "Click a level to choose it.".into()
            },
        });
        let mut rows = vec!["\tEnemies\tEnemy health\tYour weapons\tLegendary loot\tXP".to_string()];
        for t in 0..=s.max_torment {
            let mark = if t == chosen { "* " } else { "" };
            rows.push(match t {
                0 => format!("{mark}Off\tas made\tx1.0\tx1.0\t+0 %\t+0 %"),
                t if t > unlocked => format!("Torment {t}\topens at Ascension {}", t * s.levels_per_torment_unlock),
                t => format!(
                    "{mark}Torment {t}\tlevel {:.0}+\tx{:.1}\tx{:.1}\t+{:.0} %\t+{:.0} %",
                    level(t),
                    health(t),
                    weapons(t),
                    legendary(t),
                    s.torment_xp_bonus * t as f64 * 100.0
                ),
            });
        }
        content.push(Node::List { id: "torment".into(), entries: rows });
    }

    /// The Torment a player's surroundings are at: the highest of the players within the
    /// Torment radius (enemies follow it, so weapons do too).
    fn effective_torment(&self, world: &World, player: u32) -> u32 {
        let at = world.position(player);
        self.players
            .values()
            .filter(|&&p| {
                p == player
                    || match (at, world.position(p)) {
                        (Some(a), Some(b)) => ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() <= self.settings.torment_radius,
                        _ => false,
                    }
            })
            .filter_map(|&p| Some(self.accounts.get(&world.player_account(p)?)?.torment(&self.settings)))
            .max()
            .unwrap_or(0)
    }

    /// How much more damage the player's weapons deal at their surroundings' Torment.
    fn weapons(&self, world: &World, player: u32) -> f64 {
        let s = &self.settings;
        torment::weapon_scaling(self.effective_torment(world, player), s.levels_per_torment, s.torment_min_level, s.torment_kill_time)
    }

    /// The Paragon skills as a skill tree for the game's SKILLS page: a start node in the
    /// middle, a hub per branch around it, and each branch's skills on rings further out
    /// in the branch's direction (`Skill::at`).
    fn paragon_tree(&self, account: Option<&Account>) -> ToClient {
        let (cx, cy) = TREE_CENTRE;
        let at = |degrees: f32, radius: f32| (cx + radius * degrees.to_radians().cos(), cy + radius * degrees.to_radians().sin());
        let unspent = account.map_or(0, |a| a.paragon_unspent(&self.settings));
        let mut nodes = vec![TreeNode { id: "start".into(), x: cx, y: cy, name: "Paragon".into(), description: format!("{unspent} Paragon point(s) to spend."), rank: 0, max_rank: 0, cost: 0, icon: 0 }];
        let mut links = Vec::new();
        for branch in Branch::ALL {
            let (x, y) = at(branch.angle(), HUB_RADIUS);
            let id = format!("branch:{}", branch.key());
            nodes.push(TreeNode { id: id.clone(), x, y, name: branch.name().into(), description: branch.description().into(), rank: 0, max_rank: 0, cost: 0, icon: 0 });
            links.push(TreeLink { from: "start".into(), to: id });
        }
        for (i, skill) in SKILLS.iter().enumerate() {
            let (offset, ring) = skill.at;
            let (x, y) = at(skill.branch.angle() + offset, RING_RADIUS + RING_STEP * ring.saturating_sub(1) as f32);
            let rank = account.map_or(0, |a| a.paragon[i]);
            nodes.push(TreeNode {
                id: skill.key.into(),
                x,
                y,
                name: skill.name.into(),
                description: format!(
                    "{}{}.{} Costs {} Paragon point{} per rank.{}",
                    skill.effect,
                    if skill.max_rank == 1 { "" } else { " per rank" },
                    skill.needs.map_or(String::new(), |n| format!(" Needs the {n} skill.")),
                    skill.cost,
                    if skill.cost == 1 { "" } else { "s" },
                    if skill.verified { "" } else { " (experimental)" }
                ),
                rank,
                max_rank: skill.max_rank,
                cost: skill.cost,
                icon: skill.icon,
            });
            let from = skill.requires.map_or_else(|| format!("branch:{}", skill.branch.key()), String::from);
            links.push(TreeLink { from, to: skill.key.into() });
        }
        let spent = account.map_or(0, |a| a.paragon_spent());
        ToClient::SkillTree { owner: ID.into(), id: TREE.into(), nodes, links, points: Some([spent, unspent]), tint: Some(PARAGON_TINT) }
    }

    fn send_tree(&mut self, host: &mut Host, client: u64) {
        let account = self.players.get(&client).and_then(|&p| host.world().player_account(p));
        let progress = account.and_then(|a| self.accounts.get(&a));
        let tree = self.paragon_tree(progress);
        host.send(client, &tree.to_message());
        let [extra_jumps, extra_updrafts] = progress.map_or([0, 0], |a| a.movement());
        let updraft_recharge = progress.map_or(0.0, |a| a.updraft_recharge());
        host.send(client, &ToClient::Movement { owner: ID.into(), extra_jumps, extra_updrafts, updraft_recharge }.to_message());
        // the server simulates movement too, and its copy decides
        if let Some(&player) = self.players.get(&client) {
            host.world().set_movement(player, extra_jumps, extra_updrafts);
            host.world().set_updraft_recharge(player, updraft_recharge);
        }
        if account.is_some() && !self.trees_sent.contains(&client) {
            self.trees_sent.push(client);
        }
    }

    fn refresh(&self, host: &mut Host) {
        for (&client, &tab) in &self.open {
            let window = self.window(&host.world(), client, tab);
            host.send(client, &window.to_message());
        }
    }

}

impl Mod for Ascension {
    fn id(&self) -> &'static str {
        ID
    }

    fn on_load(&mut self) {
        self.load();
    }

    fn game_events(&self) -> Vec<&'static str> {
        vec!["XPGainedEvent"]
    }

    fn on_game_event(&mut self, events: &Events, event: &GameEvent) {
        let Some(Known::XpGained { player, amount }) = event.known() else { return };
        let world = events.world();
        match (world.attribute(player, attr::LEVEL), world.attribute(player, attr::LEVEL_MAX)) {
            (Some(level), Some(max)) if level >= max => {}
            _ => return,
        }
        let Some(account) = world.player_account(player) else {
            if !self.warned.contains(&player) {
                self.warned.push(player);
                log!("ascension: player {player} is at the cap but has no Steam account known (no addon, an old addon, or no chest opened yet): XP not counted");
            }
            return;
        };
        let a = self.accounts.entry(account).or_default();
        let gain = a.ascension_xp(amount, &self.settings);
        let gained = a.add_xp(gain);
        self.dirty = true;
        if gained > 0 {
            let level = a.level;
            log!("ascension: player {player} reached Ascension {level}");
            if let Some(client) = self.client_of(player) {
                let text = format!("Ascension {level}! New attribute and Paragon points wait in MODS > Ascension.");
                events.send(client, &ToClient::Notify { owner: ID.into(), text }.to_message());
                if let Some(&page) = self.open.get(&client) {
                    events.send(client, &self.window(&world, client, page).to_message());
                }
            }
        }
    }

    fn on_join(&mut self, host: &mut Host, client: u64) {
        // a reloaded addon joins again under the same id: it has lost the tree and grant
        self.clients.retain(|&c| c != client);
        self.trees_sent.retain(|&c| c != client);
        self.clients.push(client);
        let entries = ToClient::Entries {
            owner: ID.into(),
            entries: vec![MenuEntry { id: "open".into(), label: "Ascension".into() }],
        };
        host.send(client, &entries.to_message());
        // the Paragon tree as a tab of its own next to MODS (the Ascension window has the list)
        host.send(client, &ToClient::Tab { owner: ID.into(), id: "paragon".into(), label: "Paragon".into(), key: "P".into() }.to_message());
        // taking ranks back: a tile of its own in the Flame altar's menu
        host.send(client, &altar::tile().to_message());
    }

    fn on_leave(&mut self, host: &mut Host, client: u64) {
        self.clients.retain(|&c| c != client);
        self.trees_sent.retain(|&c| c != client);
        self.open.remove(&client);
        if let Some(player) = self.players.remove(&client) {
            self.applied.remove(&player);
            self.fall.forget(player);
            self.cheat_death.forget(&host.world(), player);
            host.world().set_movement(player, 0, 0);
            host.world().set_updraft_recharge(player, 0.0);
        }
        self.save();
    }

    fn on_message(&mut self, host: &mut Host, client: u64, message: &Value) {
        let Some(UiEvent { window, node, event }) = UiEvent::from_message(message) else { return };
        if window == altar::PAGE {
            if let Some(action) = altar::action(&node).filter(|_| matches!(event, Event::Click { .. } | Event::Menu)) {
                self.altar_event(host, client, action);
            }
            return;
        }
        if window == TREE && matches!(event, Event::Unlearn) {
            if let Some(action) = altar::tree_unlearn(&node) {
                self.altar_event(host, client, action);
            }
            return;
        }
        if matches!(event, Event::Closed) {
            self.open.remove(&client);
            return;
        }
        // the Paragon tree on the SKILLS page sends from its own id and keeps the window's tab
        let mut tab = self.open.get(&client).copied().unwrap_or(Tab::Attributes);
        let world = host.world();
        let player = world.player_of(client);
        if let Some(p) = player {
            self.players.insert(client, p);
        }
        let account = player.and_then(|p| world.player_account(p));
        drop(world);
        match (node.as_str(), &event, account) {
            ("open", Event::Menu, _) => {}
            ("tabs", Event::Click { index: Some(i) }, _) => tab = Tab::ALL.get(*i as usize).copied().unwrap_or(tab),
            // row 0 is the table's header, row 1 Torment 0
            ("torment", Event::Click { index: Some(row) }, Some(account)) => {
                let Some(want) = row.checked_sub(1) else { return };
                let a = self.accounts.entry(account).or_default();
                if want > a.unlocked_torment(&self.settings) {
                    return;
                }
                let chosen = a.choose_torment(want, &self.settings);
                log!("ascension: player {:?} chose Torment {chosen}", player);
                self.dirty = true;
            }
            ("reset", Event::Click { .. }, Some(account)) => {
                self.accounts.entry(account).or_default().reset();
                self.dirty = true;
            }
            (id, Event::Click { .. }, Some(account)) => {
                let a = self.accounts.entry(account).or_default();
                let done = if let Some(i) = id.strip_prefix("add:").and_then(|k| STATS.iter().position(|s| s.0 == k)) {
                    a.spend(i, &self.settings)
                } else if let Some(i) = id.strip_prefix("learn:").and_then(|k| SKILLS.iter().position(|s| s.key == k)) {
                    a.learn(i, &self.settings)
                } else if let Some(i) = SKILLS.iter().position(|s| s.key == id).filter(|_| window == TREE) {
                    // invested in a node of the Paragon tree
                    a.learn(i, &self.settings)
                } else {
                    false
                };
                if !done {
                    return;
                }
                self.dirty = true;
            }
            _ => return,
        }
        if let (Some(p), Some(account)) = (player, account) {
            let weapons = self.weapons(&host.world(), p);
            if self.sync(&host.world(), p, account, weapons) {
                self.save();
            }
        }
        self.send_tree(host, client);
        if window == TREE {
            return;
        }
        self.open.insert(client, tab);
        let window = self.window(&host.world(), client, tab);
        host.send(client, &window.to_message());
    }

    fn on_tick(&mut self, host: &mut Host) {
        self.ticks += 1;
        let world = host.world();
        let mut wrote = false;
        for client in self.clients.clone() {
            let Some(player) = world.player_of(client) else { continue };
            if let Some(old) = self.players.insert(client, player).filter(|&old| old != player) {
                self.applied.remove(&old);
                self.cheat_death.forget(&world, old);
                // a new entity: its movement grant goes out again
                self.trees_sent.retain(|&c| c != client);
            }
            if let Some(account) = world.player_account(player) {
                let weapons = self.weapons(&world, player);
                wrote |= self.sync(&world, player, account, weapons);
            }
        }
        let players: Vec<u32> = self.players.values().copied().collect();
        let mut notes = Vec::new();
        for &player in &players {
            let Some((key, a)) = world.player_account(player).and_then(|k| Some((k, self.accounts.get(&k)?))) else { continue };
            self.fall.update(&world, player, a.fall());
            if let Some(r) = world.attribute(player, attr::RESTED).filter(|&r| self.rested.insert(player, r) != Some(r)) {
                log!("ascension: player {player}: Rested {r} (Rested_MinDuration {:?}, Rested_DurationMod {:?}, Comfort {:?})", world.attribute(player, attr::RESTED_MINDURATION), world.attribute(player, attr::RESTED_DURATIONMOD), world.attribute(player, attr::COMFORT));
            }
            if let Some(text) = self.cheat_death.update(&world, player, key, a.death_save()) {
                log!("ascension: player {player}: {text}");
                notes.extend(self.client_of(player).map(|c| (c, text)));
            }
            let (permanent, levels) = a.summons();
            if self.ticks % SUMMONS_EVERY == 0 {
                let changed = self.summons.update(&world, player, &players, permanent, levels);
                if changed > 0 {
                    log!("ascension: {changed} summon(s) of player {player} changed (permanent {permanent}, +{levels} levels)");
                }
            }
        }
        self.sweep(&world);
        // the Paragon tree goes out once a client's account is known, before its tab is opened
        let waiting: Vec<u64> = self.clients.iter().copied().filter(|c| !self.trees_sent.contains(c) && self.players.get(c).is_some_and(|&p| world.player_account(p).is_some())).collect();
        for (client, text) in notes {
            host.send(client, &ToClient::Notify { owner: ID.into(), text }.to_message());
        }
        for client in waiting {
            self.send_tree(host, client);
        }
        if wrote {
            self.save();
            self.refresh(host);
        } else if self.dirty && self.ticks % SAVE_EVERY == 0 {
            self.save();
        }
    }
}

export_mod!(Ascension);
