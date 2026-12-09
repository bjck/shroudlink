//! Ascension, the game past the level cap (mod/docs/ascension.md), in two parts:
//!
//! - **Ascension levels**: XP past the cap fills them without end. Each gives a Paragon
//!   point, and every few levels an attribute point for one of the six primary attributes.
//! - **Paragon** (`progress.rs` `SKILLS`): a skill tree past the game's own, in four
//!   branches (Explorer, Survivor, Defender, Fighter) of skills that improve what the
//!   character already does; a few reach past attribute slots: falls (`fall.rs`), the
//!   player's summons (`summons.rs`) and loot (Treasure hunter). Shown on the game's SKILLS page under its own
//!   Paragon tab; the Ascension window only counts the points.
//!
//! Torment, a difficulty picked with Ascension, lives on the branch `feature/torment`: enemy
//! levels in a world players share are corner cases all the way down.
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

use std::collections::HashMap;
use std::path::Path;

use cheat_death::CheatDeath;
use fall::Fall;
use summons::Summons;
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
/// The oldest core Ascension works with: host ABI v15 (`raise_event`), shroudlink 0.9.0.
/// Older cores (Kiln ships its own copy of the 0.8.0 core, v8) answer no player account,
/// so nothing would be counted.
const NEEDS_HOST: u32 = 15;
/// What players and the log read on an older core.
const OLD_CORE: &str = "The server's shroudlink core is too old for Ascension: it needs shroudlink 0.9.0 or newer on the server. Kiln servers run Kiln's own copy of the core, which is older.";
/// ticks (about seconds) between saves of new XP
const SAVE_EVERY: u32 = 30;
/// ticks between repeats of an unchanged level bar (an addon between sessions drops it)
const BAR_EVERY: u32 = 10;
/// ticks between checks for summons that are gone
const FORGET_EVERY: u32 = 30;
/// ticks between looks for new summons (a world scan per player with summon ranks)
const SUMMONS_EVERY: u32 = 2;

/// The tabs of the Ascension window (MODS > Ascension). The Paragon tab next to MODS shows
/// the Paragon skills as a tree as well.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tab {
    Attributes,
    Paragon,
}

impl Tab {
    const ALL: [Tab; 2] = [Tab::Attributes, Tab::Paragon];

    fn label(self) -> &'static str {
        match self {
            Tab::Attributes => "Attributes",
            Tab::Paragon => "Paragon",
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
    /// clients that have their Paragon tree
    trees_sent: Vec<u64>,
    fall: Fall,
    summons: Summons,
    cheat_death: CheatDeath,
    /// client -> the Ascension level, XP and XP required its level bars show (None: the
    /// game's level), and the tick it went out
    bars: HashMap<u64, (Option<(u32, u64, u64)>, u32)>,
    /// the header of the last game XP event (see `level_up_event`)
    xp_header: Vec<u8>,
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

    /// Adds or takes back what the account gives (attribute points, Paragon ranks) until
    /// each slot of the player holds it on top of its own value. Returns whether anything
    /// was written.
    fn sync(&mut self, world: &World, player: u32, account: u64) -> bool {
        let wanted: Vec<(u32, f64)> = self.accounts.get(&account).map_or_else(Vec::new, |a| {
            let mut by_slot: Vec<(u32, f64)> = Vec::new();
            for (name, amount) in a.bonuses() {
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

    /// Loot follows the highest Treasure hunter rank among the players online (the game's
    /// loot rolls carry no player; on a server of friends they mostly play together).
    fn loot(&mut self, world: &World) {
        if self.ticks % FORGET_EVERY == 0 {
            self.summons.forget_gone(world);
        }
        let treasure = self.players.values().filter_map(|&p| Some(self.accounts.get(&world.player_account(p)?)?.treasure())).max().unwrap_or(0);
        world.set_loot_boost(0.0, 0.0, progress::treasure_rarity(treasure));
    }

    fn window(&self, world: &World, client: u64, tab: Tab) -> ToClient {
        let selected = Tab::ALL.iter().position(|&t| t == tab).unwrap_or(0) as u32;
        let mut content = vec![Node::Tabs { id: "tabs".into(), tabs: Tab::ALL.iter().map(|t| t.label().to_string()).collect(), selected }];
        let player = self.players.get(&client).copied();
        let account = player.and_then(|p| world.player_account(p));
        match (player, account) {
            _ if world.host_version() < NEEDS_HOST => content.push(Node::Text { text: OLD_CORE.into() }),
            (None, _) => content.push(Node::Text { text: "Open any chest once, so the server knows which player you are.".into() }),
            (Some(_), None) => content.push(Node::Text { text: "Your shroudlink addon is too old to keep Ascension: please update it.".into() }),
            (Some(p), Some(account)) => {
                let a = self.accounts.get(&account).cloned().unwrap_or_default();
                self.header(world, p, &a, &mut content);
                match tab {
                    Tab::Attributes => self.attributes_tab(&a, &mut content),
                    Tab::Paragon => self.paragon_tab(&a, &mut content),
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
            if self.sync(&world, player, key) {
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

    /// Game XP a player earned: at the level cap it counts towards Ascension. Returns the
    /// messages for the players.
    fn earn(&mut self, world: &World, player: u32, amount: u32) -> Vec<(u64, Value)> {
        let mut out = Vec::new();
        match (world.attribute(player, attr::LEVEL), world.attribute(player, attr::LEVEL_MAX)) {
            (Some(level), Some(max)) if level >= max => {}
            _ => return out,
        }
        let Some(account) = world.player_account(player) else {
            if !self.warned.contains(&player) {
                self.warned.push(player);
                log!("ascension: player {player} is at the cap but has no Steam account known (no addon, an old addon, or no chest opened yet): XP not counted");
            }
            return out;
        };
        let a = self.accounts.entry(account).or_default();
        let gain = a.ascension_xp(amount, &self.settings);
        let gained = a.add_xp(gain, &self.settings);
        self.dirty = true;
        if gained == 0 {
            return out;
        }
        let level = a.level;
        // a level is kept at once, not with the next periodic save
        self.save();
        let every = self.settings.levels_per_attribute_point.max(1);
        let attribute = (level + 1 - gained..=level).any(|l| l % every == 0) && self.settings.points_per_level > 0;
        log!("ascension: player {player} reached Ascension {level}");
        // the game's own level-up (its banner and effect), raised as its player_level system raises it
        let raised = world.position(player).is_some_and(|pos| world.raise_event("LevelUpEvent", &level_up_event(&self.xp_header, pos, player, level as i32)));
        if let Some(client) = self.client_of(player) {
            // the banner says the level and the Paragon point; a note says what it does not
            let text = match (raised, attribute) {
                (true, false) => None,
                (true, true) => Some("+1 attribute point".to_string()),
                (false, true) => Some(format!("Ascension {level}: +Paragon, +attribute")),
                (false, false) => Some(format!("Ascension {level}: +Paragon point")),
            };
            if let Some(text) = text {
                out.push((client, ToClient::Notify { owner: ID.into(), text }.to_message()));
            }
            // the tree's point counter only changes when the tree goes out again
            out.push((client, self.paragon_tree(self.accounts.get(&account)).to_message()));
            if let Some(&page) = self.open.get(&client) {
                out.push((client, self.window(world, client, page).to_message()));
            }
        }
        out
    }

    /// At the level cap the game's level displays show Ascension: its level, and the XP
    /// towards the next one in the bar. Sent when it changes, and again now and then.
    fn send_bars(&mut self, host: &mut Host) {
        let world = host.world();
        let mut out = Vec::new();
        for (&client, &player) in &self.players {
            let at_cap = matches!((world.attribute(player, attr::LEVEL), world.attribute(player, attr::LEVEL_MAX)), (Some(l), Some(m)) if l >= m);
            let bar = world
                .player_account(player)
                .and_then(|k| self.accounts.get(&k))
                .filter(|_| at_cap)
                .map(|a| (a.level, a.xp, ascension_required(a.level, &self.settings)));
            let last = self.bars.get(&client);
            let due = match last {
                None => bar.is_some(),
                Some(&(shown, tick)) => shown != bar || (bar.is_some() && self.ticks.wrapping_sub(tick) >= BAR_EVERY),
            };
            if due {
                self.bars.insert(client, (bar, self.ticks));
                out.push((client, bar));
            }
        }
        drop(world);
        for (client, bar) in out {
            let (label, (level, xp, required)) = match bar {
                Some(b) => ("Ascension", b),
                None => ("", (0, 0, 0)),
            };
            let (hint, hint_tab, color) = if label.is_empty() {
                (String::new(), String::new(), String::new())
            } else {
                ("Invest Paragon Points".into(), "paragon".into(), "#c8a8ff".into())
            };
            host.send(client, &ToClient::LevelBar { owner: ID.into(), label: label.into(), level, xp, required, hint, hint_tab, color }.to_message());
        }
    }

    fn header(&self, world: &World, player: u32, a: &Account, content: &mut Vec<Node>) {
        content.push(Node::Heading { text: format!("Ascension {}", a.level) });
        let at_cap = matches!((world.attribute(player, attr::LEVEL), world.attribute(player, attr::LEVEL_MAX)), (Some(l), Some(m)) if l >= m);
        content.push(Node::Text {
            text: if at_cap {
                format!("XP {} / {} to Ascension {}", a.xp, ascension_required(a.level, &self.settings), a.level + 1)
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
        content.push(Node::Text { text: format!("Paragon points to spend: {} of {}", a.paragon_unspent(s), s.paragon_points(a.level)) });
        content.push(Node::Text { text: "Spend them in the Paragon tree: the Paragon tab of the SKILLS page (P). The Paragon tile of a Flame altar takes ranks back for Runes.".into() });
        if a.summons().0 {
            content.push(Node::Separator);
            content.push(Node::Row { children: vec![Node::Button { id: "dismiss".into(), label: "Send your servants away".into() }] });
            content.push(Node::Text { text: "Undying servants also leave while you lie in a bed, and when you leave them far behind.".into() });
        }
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
                    if skill.max_rank == 1 || skill.effect.contains("per rank") { "" } else { " per rank" },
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
        // the event header of a game XP gain, for the level-up this mod raises
        self.xp_header.clear();
        self.xp_header.extend_from_slice(&event.data[..event.data.len().min(8)]);
        let world = events.world();
        for (client, message) in self.earn(&world, player, amount) {
            events.send(client, &message);
        }
    }

    fn on_join(&mut self, host: &mut Host, client: u64) {
        // a reloaded addon joins again under the same id: it has lost the tree and grant
        self.clients.retain(|&c| c != client);
        self.trees_sent.retain(|&c| c != client);
        self.bars.remove(&client);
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
        self.bars.remove(&client);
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
        // development: {"mod": "ascension", "op": "debug_xp", "amount": n} with the file
        // shroudlink_ascension_debug next to the server
        if message["op"] == "debug_xp" && std::path::Path::new("shroudlink_ascension_debug").exists() {
            let world = host.world();
            let amount = message["amount"].as_u64().unwrap_or(1000).min(u32::MAX as u64) as u32;
            let out = world.player_of(client).map(|p| self.earn(&world, p, amount)).unwrap_or_default();
            drop(world);
            log!("ascension: debug: {amount} XP for client {client}");
            for (c, m) in out {
                host.send(c, &m);
            }
            return;
        }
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
            ("dismiss", Event::Click { .. }, _) => {
                if let Some(p) = player {
                    let gone = self.summons.dismiss(&host.world(), p);
                    log!("ascension: player {p} sent {gone} servant(s) away");
                    let text = if gone == 0 { "No undying servants nearby." } else { "Your servants return to their graves." };
                    host.send(client, &ToClient::Notify { owner: ID.into(), text: text.into() }.to_message());
                }
                return;
            }
            ("reset", Event::Click { .. }, Some(account)) => {
                self.accounts.entry(account).or_default().reset();
                self.dirty = true;
            }
            (id, Event::Click { .. }, Some(account)) => {
                let a = self.accounts.entry(account).or_default();
                let done = if let Some(i) = id.strip_prefix("add:").and_then(|k| STATS.iter().position(|s| s.0 == k)) {
                    a.spend(i, &self.settings)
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
            if self.sync(&host.world(), p, account) {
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
        if self.ticks == 1 && world.host_version() < NEEDS_HOST {
            log!("ascension: host v{} - {OLD_CORE}", world.host_version());
        }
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
                wrote |= self.sync(&world, player, account);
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
            if summons::sleeping(&world, player) && self.summons.has_undying(player) {
                let gone = self.summons.dismiss(&world, player);
                log!("ascension: player {player} sleeps, {gone} servant(s) sent away");
                notes.extend(self.client_of(player).map(|c| (c, "Your servants return to their graves while you sleep.".to_string())));
            }
            if self.ticks % SUMMONS_EVERY == 0 {
                let changed = self.summons.update(&world, player, &players, permanent, levels);
                if changed > 0 {
                    log!("ascension: {changed} summon(s) of player {player} changed (permanent {permanent}, +{levels} levels)");
                }
            }
        }
        for master in self.summons.left_behind(&world, &players) {
            notes.extend(self.client_of(master).map(|c| (c, "Your servants were left behind and return to their graves.".to_string())));
        }
        self.loot(&world);
        // the Paragon tree goes out once a client's account is known, before its tab is opened
        let waiting: Vec<u64> = self.clients.iter().copied().filter(|c| !self.trees_sent.contains(c) && self.players.get(c).is_some_and(|&p| world.player_account(p).is_some())).collect();
        for (client, text) in notes {
            host.send(client, &ToClient::Notify { owner: ID.into(), text }.to_message());
        }
        for client in waiting {
            self.send_tree(host, client);
        }
        self.send_bars(host);
        if wrote {
            self.save();
            self.refresh(host);
        } else if self.dirty && self.ticks % SAVE_EVERY == 0 {
            self.save();
        }
    }
}

/// `keen::ecs::LevelUpEvent` (0x38 bytes): the event header (+0, copied from the XP event
/// that caused the level), position (+8, `WorldPosition`: metres * 2^32), player (+0x20),
/// duration (+0x28, ns), level (+0x30).
fn level_up_event(xp_event: &[u8], pos: [f64; 3], player: u32, level: i32) -> Vec<u8> {
    let mut e = vec![0u8; 0x38];
    let n = xp_event.len().min(8);
    e[..n].copy_from_slice(&xp_event[..n]);
    for (i, m) in pos.iter().enumerate() {
        let fixed = (m * 4_294_967_296.0) as i64;
        e[8 + i * 8..16 + i * 8].copy_from_slice(&fixed.to_le_bytes());
    }
    e[0x20..0x24].copy_from_slice(&player.to_le_bytes());
    e[0x28..0x30].copy_from_slice(&3_000_000_000i64.to_le_bytes());
    e[0x30..0x34].copy_from_slice(&level.to_le_bytes());
    e
}

export_mod!(Ascension);
