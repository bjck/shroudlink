//! Ascension progress of one account and the settings that shape it: pure logic, no game.

use serde_json::{json, Value};

/// The six primary attributes points can go to, in the order of the game's character screen.
pub const STATS: [(&str, &str); 6] = [
    ("con", "Constitution"),
    ("spi", "Spirit"),
    ("end", "Endurance"),
    ("str", "Strength"),
    ("dex", "Dexterity"),
    ("int", "Intelligence"),
];

/// The four branches of the Paragon tree, each a hub around the tree's centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Branch {
    Explorer,
    Survivor,
    Defender,
    Fighter,
}

impl Branch {
    pub const ALL: [Branch; 4] = [Branch::Explorer, Branch::Survivor, Branch::Defender, Branch::Fighter];

    pub fn key(self) -> &'static str {
        match self {
            Branch::Explorer => "explorer",
            Branch::Survivor => "survivor",
            Branch::Defender => "defender",
            Branch::Fighter => "fighter",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Branch::Explorer => "Explorer",
            Branch::Survivor => "Survivor",
            Branch::Defender => "Defender",
            Branch::Fighter => "Fighter",
        }
    }

    /// what the branch is about, for its hub's tooltip
    pub fn description(self) -> &'static str {
        match self {
            Branch::Explorer => "Gliding, falling, climbing, swimming and longer trips into the Shroud.",
            Branch::Survivor => "Rest, comfort, reviving friends, mining, fishing and better loot.",
            Branch::Defender => "Health, armour, regeneration and parrying.",
            Branch::Fighter => "Weapon mastery, critical hits, spells and an army of the dead.",
        }
    }

    /// direction of the branch from the tree's centre, in degrees (-90: up); a branch's
    /// skills stay within 45 degrees of it
    pub fn angle(self) -> f32 {
        match self {
            Branch::Explorer => -90.0,
            Branch::Survivor => 0.0,
            Branch::Defender => 90.0,
            Branch::Fighter => 180.0,
        }
    }
}

/// What a skill does to the player's summons (skeletons and the necromancy gems' servants).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Summons {
    None,
    /// they no longer crumble when their time runs out
    Permanent,
    /// enemy levels they get above their master's level, per rank
    Levels(f64),
}

/// A Paragon skill: ranks bought with Paragon points, each adding its amount to every
/// slot in `slots` (attribute slot name, amount per rank; `shroudlink_sdk::attr`) on top of
/// what the game, buffs and gear put there. Integer slots (u32, s32 in the game's attribute container)
/// get whole amounts: the core rounds what it writes.
///
/// Only slots the server decides belong here. A slot the client simulates from its own
/// copy (spell and bow charge times) makes the two disagree: the game then breaks off the
/// action (Blizzard and Fireball could not be cast with the first "Cast speed").
pub struct Skill {
    pub key: &'static str,
    pub name: &'static str,
    pub slots: &'static [(&'static str, f64)],
    pub max_rank: u32,
    /// what one rank does, for the page
    pub effect: &'static str,
    /// tested in game: the player notices it
    pub verified: bool,
    /// the game skill whose icon the node in the Paragon tree borrows (0: a small node)
    pub icon: u32,
    /// Paragon points one rank costs
    pub cost: u32,
    /// the skill (key) that needs a rank first; the tree links this one behind it
    pub requires: Option<&'static str>,
    /// extra air jumps and updrafts per rank (`ToClient::Movement`, applied by the addon)
    pub movement: [u32; 2],
    /// used extra updrafts come back while gliding: seconds at rank 1, and how many fewer
    /// each further rank (`World::set_updraft_recharge`)
    pub recharge: (f32, f32),
    /// metres each of the player's falls counts as shorter, per rank (`fall.rs`)
    pub fall: f32,
    /// metres each fall counts as shorter at the last rank instead (0: ranks add up)
    pub fall_last: f32,
    /// what it does to the player's summons (`summons.rs`)
    pub summons: Summons,
    /// better loot rolls per rank (`World::set_loot_boost`, the best rank online counts)
    pub treasure: bool,
    /// a blow that would kill leaves the player alive instead (`World::set_death_guard`):
    /// seconds until it works again at rank 1, and how many fewer each further rank
    pub death_save: (f32, f32),
    /// the game skill the effect builds on, named in the tooltip
    pub needs: Option<&'static str>,
    pub branch: Branch,
    /// where the node sits: degrees off its branch's direction, and its ring (1 nearest)
    pub at: (f32, u8),
}

/// A skill with the common defaults: 1 point per rank, not verified, no requirement.
#[allow(clippy::too_many_arguments)]
const fn skill(branch: Branch, at: (f32, u8), key: &'static str, name: &'static str, slots: &'static [(&'static str, f64)], max_rank: u32, effect: &'static str, icon: u32) -> Skill {
    Skill { key, name, slots, max_rank, effect, verified: false, icon, cost: 1, requires: None, movement: [0, 0], recharge: (0.0, 0.0), fall: 0.0, fall_last: 0.0, summons: Summons::None, treasure: false, death_save: (0.0, 0.0), needs: None, branch, at }
}

impl Skill {
    const fn verified(self) -> Skill {
        Skill { verified: true, ..self }
    }
    const fn cost(self, cost: u32) -> Skill {
        Skill { cost, ..self }
    }
    const fn requires(self, key: &'static str) -> Skill {
        Skill { requires: Some(key), ..self }
    }
    const fn needs(self, game_skill: &'static str) -> Skill {
        Skill { needs: Some(game_skill), ..self }
    }
    const fn movement(self, jumps: u32, updrafts: u32) -> Skill {
        Skill { movement: [jumps, updrafts], ..self }
    }
    const fn recharge(self, first: f32, step: f32) -> Skill {
        Skill { recharge: (first, step), ..self }
    }
    const fn fall(self, metres: f32) -> Skill {
        Skill { fall: metres, ..self }
    }
    const fn fall_last(self, metres: f32) -> Skill {
        Skill { fall_last: metres, ..self }
    }
    const fn summons(self, summons: Summons) -> Skill {
        Skill { summons, ..self }
    }
    const fn treasure(self) -> Skill {
        Skill { treasure: true, ..self }
    }
    const fn death_save(self, first: f32, step: f32) -> Skill {
        Skill { death_save: (first, step), ..self }
    }
}

use Branch::{Defender, Explorer, Fighter, Survivor};

/// The Paragon skills: progression past the level cap that improves what a character
/// already does (mod/docs/ascension.md has the reasons and the open questions). Movement
/// speed (Movement_Run 5.0 m/s, Movement_Sprint 8.4 m/s for a player; Movement_Mod has no
/// effect on players) and stamina are measured in game. The others write their slots on the
/// server; whether the client uses the ones it computes itself (gliding, climbing,
/// swimming) is not tested yet, nor the scale of most slots: the mod logs each slot before
/// and after its first write. The keys are saved: never rename one (the ranks of a removed
/// key are dropped on load, which refunds their points). A key may get a new effect: its
/// ranks stay ("cast" and "draw" did).
pub const SKILL_COUNT: usize = SKILLS.len();

/// Paragon points every rank of the tree costs together.
pub const TREE_COST: u32 = {
    let mut total = 0;
    let mut i = 0;
    while i < SKILLS.len() {
        total += SKILLS[i].max_rank * SKILLS[i].cost;
        i += 1;
    }
    total
};

pub const SKILLS: &[Skill] = &[
    // Explorer: the glider first
    skill(Explorer, (-11.0, 1), "glide", "Glider endurance", &[("StaminaDepletionMod_Glider", -0.06)], 5, "6 % less stamina used while gliding", 0x4475_e8dd), // Airborne Architect
    skill(Explorer, (-11.0, 2), "updraft", "Updraft boost", &[], 2, "+2 updrafts per glide", 0xb81e_3dcc).cost(3).requires("glide").needs("Updraft").movement(0, 2).verified(), // Updraft; the addon applies it
    skill(Explorer, (-11.0, 3), "endless", "Endless updraft", &[], 3, "A used extra updraft comes back while you glide: every 20 s, 15 s at rank 2, 10 s at rank 3", 0xc14d_4ff4).cost(4).requires("updraft").recharge(20.0, 5.0).verified(), // Blink
    skill(Explorer, (11.0, 1), "shroud", "Shroud walker", &[("FogResistance_MaxAdder", 60.0)], 5, "+60 s in the Shroud", 0x407f_0db5), // Veiled Vigor; s32
    // the last rank ends fall damage, so no rank before it is wasted
    skill(Explorer, (11.0, 2), "feather", "Feather fall", &[], 5, "Falls hurt as if they were 4 m shorter per rank (damage starts at 8 m, death at 16 m); the 5th rank ends fall damage", 0).requires("shroud").fall(4.0).fall_last(10_000.0),
    skill(Explorer, (-33.0, 1), "stamina", "Stamina", &[("Stamina_Max_Adder", 50.0)], 5, "+50 maximum stamina", 0xf2a8_b9be).verified(), // Athlete
    skill(Explorer, (-33.0, 2), "climb", "Climber", &[("StaminaDepletionMod_Climb", -0.06)], 5, "6 % less stamina used while climbing", 0).requires("stamina"),
    skill(Explorer, (33.0, 1), "speed", "Movement speed", &[("Movement_Run", 0.3), ("Movement_Sprint", 0.5)], 5, "+6 % running and sprinting speed", 0xc4f9_ee05).verified(), // Splash Dash
    skill(Explorer, (33.0, 2), "swim", "Swimmer", &[("Movement_SwimRun", 0.1), ("Movement_SwimSprint", 0.16), ("Oxygen_MaxAdder", 6.0)], 5, "Faster swimming and diving, +6 breath", 0x5482_295c).requires("speed"), // Water Aura; oxygen s32
    skill(Explorer, (33.0, 3), "breath", "Deep breath", &[("Oxygen_MaxAdder", 10.0)], 5, "+10 breath under water", 0).requires("swim"), // s32
    // Survivor
    skill(Survivor, (-33.0, 1), "mining", "Mining", &[("ToolDamageMod_Wood", 0.2), ("ToolDamageMod_Stone", 0.2), ("ToolDamageMod_Metal", 0.2)], 5, "+20 % tool damage on wood, stone and metal", 0xfa13_85f4), // Pickaxe Specialization
    skill(Survivor, (-38.0, 2), "fishing", "Angler", &[("FishingStrength_Adder", 0.1), ("FishingEndurance_Adder", 0.1)], 5, "+10 % fishing strength and endurance", 0).requires("mining"),
    skill(Survivor, (-24.0, 2), "treasure", "Treasure hunter", &[], 5, "Better loot for everyone around: 6 % fewer common, 8 % more epic and 12 % more legendary drops", 0).cost(2).requires("mining").treasure(),
    skill(Survivor, (-11.0, 1), "rested", "Well rested", &[("Rested_DurationMod", 0.1)], 5, "Rested lasts 10 % longer", 0x0883_621b), // Dessert Stomach
    // Comfort itself is set by the game from the shelter every second (no adder slot);
    // Rested_MinDuration is 5 on a fresh player: minutes, as far as one value tells
    skill(Survivor, (-11.0, 2), "comfort", "Home comforts", &[("Rested_MinDuration", 1.0)], 3, "Rested lasts at least 1 minute longer, wherever you rest", 0).cost(2).requires("rested"),
    skill(Survivor, (11.0, 1), "regen", "Second wind", &[("StaminaRechargeMod", 0.06)], 5, "6 % faster stamina regeneration", 0),
    skill(Survivor, (11.0, 2), "medic", "Field medic", &[("Revive_Delay_Mod", -0.1)], 5, "Reviving takes 10 % less time", 0x760e_a7fa).requires("regen"), // Life Essences
    skill(Survivor, (11.0, 3), "lifesaver", "Lifesaver", &[("Revive_Healing_Percentage", 0.05)], 5, "Friends you revive come back with 5 % more health", 0).requires("medic"),
    skill(Survivor, (33.0, 1), "cold", "Cold blood", &[("FreezingResistance_Base", 1.0)], 5, "+1 cold resistance", 0), // u32
    // Defender
    skill(Defender, (0.0, 1), "toughness", "Toughness", &[("Health_Max_Adder", 60.0)], 5, "+60 maximum health", 0),
    skill(Defender, (0.0, 2), "vitality", "Regeneration", &[("HealthRechargeMod", 0.1)], 5, "10 % faster health regeneration", 0).requires("toughness"),
    skill(Defender, (0.0, 3), "cheat_death", "Cheat death", &[], 3, "A blow that would kill you leaves you at 30 % health instead: once every 5 minutes, every 4 at rank 2, every 3 at rank 3", 0xf0ca_1815).cost(4).requires("vitality").death_save(300.0, 60.0), // Martyr
    skill(Defender, (-25.0, 1), "bulwark", "Bulwark", &[("ArmorPoints_Physical_Adder", 12.0)], 5, "+12 physical armour", 0),
    skill(Defender, (-25.0, 2), "parry", "Parry master", &[("ParryProficiency_Adder", 0.1)], 5, "Better parries", 0).requires("bulwark"),
    skill(Defender, (25.0, 1), "ward", "Spell ward", &[("ArmorPoints_Magical_Adder", 12.0)], 5, "+12 magic armour", 0),
    skill(Defender, (25.0, 2), "mend", "Iron will", &[("HealingMod_Adder", 0.06)], 5, "+6 % healing received", 0).requires("ward"),
    // Fighter: one mastery per weapon kind
    skill(Fighter, (-32.0, 1), "one_handed", "One-handed mastery", &[("WeaponCategoryDamageMod_Single", 0.1)], 5, "+10 % damage with one-handed weapons", 0xad15_8475), // One-Handed Specialization
    skill(Fighter, (-32.0, 2), "hunter", "Shroud hunter", &[("DamageModAgainst_Faction_Fogger", 0.06)], 5, "+6 % damage against the Shroud's creatures", 0x8bd5_9975).requires("one_handed"), // Nemesis
    skill(Fighter, (-16.0, 1), "two_handed", "Two-handed mastery", &[("WeaponCategoryDamageMod_TwoHand", 0.1), ("WeaponCategoryDamageMod_GreatSword", 0.1)], 5, "+10 % damage with two-handed weapons", 0xfe2b_40d4), // Two-Handed Specialization
    skill(Fighter, (-20.0, 2), "rhythm", "Battle rhythm", &[("StaminaDamageMod_Melee", -0.06)], 5, "Melee attacks use 6 % less stamina", 0).requires("two_handed"),
    skill(Fighter, (-20.0, 3), "keen", "Keen edge", &[("CritChance_Adder_Melee", 0.02)], 5, "+2 % critical chance in melee", 0).requires("rhythm"),
    skill(Fighter, (0.0, 1), "dagger", "Dagger mastery", &[("WeaponCategoryDamageMod_Dagger", 0.1)], 5, "+10 % damage with daggers", 0xb619_f987), // Dagger Specialization
    skill(Fighter, (-8.0, 2), "precision", "Precision", &[("CritChance_Adder", 0.01), ("CritDamageMod_Adder", 0.04)], 5, "+1 % critical chance, +4 % critical damage", 0x40d0_ebc6).requires("dagger"), // Eagle Eye
    skill(Fighter, (8.0, 2), "backstab", "Assassin", &[("DamageModBackstab_Adder", 0.09), ("DamageModSneak_Adder", 0.09)], 5, "+9 % backstab and sneak attack damage", 0x2426_1b53).requires("dagger"), // Sneak Attack
    skill(Fighter, (16.0, 1), "bow", "Bow mastery", &[("WeaponCategoryDamageMod_Bow", 0.1)], 5, "+10 % damage with bows", 0x5dca_1d18), // Bow Specialization
    skill(Fighter, (20.0, 2), "draw", "Sharpshooter", &[("CritChance_Adder_Ranged", 0.01), ("DamageModSkillShot_Adder", 0.06)], 5, "+1 % critical chance at range, +6 % weak spot damage", 0xbd80_4792).requires("bow"), // Multi Shot
    skill(Fighter, (32.0, 1), "magic", "Magic mastery", &[("WeaponCategoryDamageMod_Staff", 0.1), ("WeaponCategoryDamageMod_Wand", 0.1)], 5, "+10 % damage with staffs and wands", 0x6c18_dc03), // Radiant Aura
    skill(Fighter, (32.0, 2), "cast", "Spell efficiency", &[("ManaCostMod", -0.06)], 5, "Spells cost 6 % less mana", 0x4826_aafc).requires("magic"), // Wand Specialization
    skill(Fighter, (32.0, 3), "necromancer", "Necromancer", &[("MaxSkeletonSpellCount", 1.0)], 3, "+1 skeleton you can raise at once", 0xe887_d6dc).cost(3).requires("cast").verified(), // Unity; u32
    skill(Fighter, (26.0, 4), "undying", "Undying servants", &[], 1, "Your skeletons and the necromancy gems' servants stay until they are slain", 0).cost(5).requires("necromancer").summons(Summons::Permanent).verified(),
    skill(Fighter, (38.0, 4), "bonelord", "Lord of bones", &[], 5, "Your servants fight 4 levels above your own", 0).cost(2).requires("necromancer").summons(Summons::Levels(4.0)).verified(),
];

/// The `X_Base` slot of each of [`STATS`]: what skill nodes raise.
pub const BASE_SLOTS: [&str; 6] = ["Constitution_Base", "Spirit_Base", "Endurance_Base", "Strength_Base", "Dexterity_Base", "Intelligence_Base"];

/// `Material_T1_Token_WeaponUpgrade_Rune01`: Runes, what the game's own Reskill costs.
pub const RUNES: u32 = 1101501148;

/// The loot's rarity weights (common, uncommon, rare, epic, legendary;
/// `World::set_loot_boost`) at `ranks` of Treasure hunter: 6 % fewer common, 8 % more epic
/// and 12 % more legendary rolls per rank. Better, not more: the number of drops stays the
/// game's. No ranks: the game's own loot.
pub fn treasure_rarity(ranks: u32) -> [f64; 5] {
    let r = ranks as f64;
    [1.0 / (1.0 + 0.06 * r), 1.0, 1.0, 1.0 + 0.08 * r, 1.0 + 0.12 * r]
}

/// What the server owner can tune (`settings` in the file).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Ascension XP per game XP
    pub xp_multiplier: f64,
    /// XP from Ascension 0 to 1; each level after it takes `level_xp_step` more, up to
    /// `level_xp_max`, and from there every level takes the same (the first come fast, then
    /// it evens out)
    pub first_level_xp: u64,
    pub level_xp_step: u64,
    pub level_xp_max: u64,
    /// attribute points every `levels_per_attribute_point` Ascension levels
    pub points_per_level: u32,
    /// Ascension levels per attribute point (5: 20 points at Ascension 100)
    pub levels_per_attribute_point: u32,
    /// the share of the Paragon tree a player can pay for at most (0.55: a little over half,
    /// as the game's own tree at its level cap); 1.0 is the whole tree
    pub paragon_share: f64,
    /// the Ascension level that reaches that share: points come evenly up to it, none after
    pub paragon_last_level: u32,
    /// points one attribute can take (the client shows primary attributes as one byte)
    pub max_points_per_attribute: u32,
    /// what taking Paragon ranks back at a Flame altar costs: the item (Runes, as the game's
    /// Reskill)
    pub refund_item: u32,
    /// items per Paragon point given back (the game's Reskill takes 1 per skill point, one
    /// node or all of them)
    pub refund_point_cost: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            xp_multiplier: 1.0,
            first_level_xp: 500,
            level_xp_step: 100,
            level_xp_max: 5000,
            points_per_level: 1,
            levels_per_attribute_point: 5,
            paragon_share: 0.55,
            paragon_last_level: 100,
            max_points_per_attribute: 100,
            refund_item: RUNES,
            refund_point_cost: 1,
        }
    }
}

impl Settings {
    /// Paragon points at an Ascension level: `paragon_share` of the tree at
    /// `paragon_last_level`, evenly before it, no more after it.
    pub fn paragon_points(&self, level: u32) -> u32 {
        let last = self.paragon_last_level.max(1) as u64;
        let budget = (TREE_COST as f64 * self.paragon_share.clamp(0.0, 1.0)).round() as u64;
        (level.min(last as u32) as u64 * budget / last) as u32
    }

    pub fn from_json(v: &Value) -> Settings {
        let d = Settings::default();
        Settings {
            xp_multiplier: v["xp_multiplier"].as_f64().filter(|m| m.is_finite() && *m >= 0.0).unwrap_or(d.xp_multiplier),
            first_level_xp: v["first_level_xp"].as_u64().map_or(d.first_level_xp, |x| x.clamp(1, 10_000_000)),
            level_xp_step: v["level_xp_step"].as_u64().map_or(d.level_xp_step, |x| x.min(10_000_000)),
            level_xp_max: v["level_xp_max"].as_u64().map_or(d.level_xp_max, |x| x.clamp(1, 100_000_000)),
            points_per_level: v["points_per_level"].as_u64().map_or(d.points_per_level, |p| p.min(100) as u32),
            levels_per_attribute_point: v["levels_per_attribute_point"].as_u64().map_or(d.levels_per_attribute_point, |p| p.clamp(1, 100) as u32),
            paragon_share: v["paragon_share"].as_f64().filter(|s| s.is_finite()).map_or(d.paragon_share, |s| s.clamp(0.0, 1.0)),
            paragon_last_level: v["paragon_last_level"].as_u64().map_or(d.paragon_last_level, |l| l.clamp(1, 100_000) as u32),
            max_points_per_attribute: v["max_points_per_attribute"].as_u64().map_or(d.max_points_per_attribute, |p| p.min(200) as u32),
            refund_item: v["refund_item"].as_u64().filter(|&i| i > 0 && i <= u32::MAX as u64).map_or(d.refund_item, |i| i as u32),
            refund_point_cost: v["refund_point_cost"].as_u64().map_or(d.refund_point_cost, |c| c.min(1000) as u32),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "xp_multiplier": self.xp_multiplier,
            "first_level_xp": self.first_level_xp,
            "level_xp_step": self.level_xp_step,
            "level_xp_max": self.level_xp_max,
            "points_per_level": self.points_per_level,
            "levels_per_attribute_point": self.levels_per_attribute_point,
            "paragon_share": self.paragon_share,
            "paragon_last_level": self.paragon_last_level,
            "max_points_per_attribute": self.max_points_per_attribute,
            "refund_item": self.refund_item,
            "refund_point_cost": self.refund_point_cost,
        })
    }
}

/// XP to reach Ascension `n + 1` from `n`: `first_level_xp`, `level_xp_step` more per
/// level, at most `level_xp_max` (never less than the first level).
pub fn ascension_required(n: u32, s: &Settings) -> u64 {
    s.first_level_xp.saturating_add(s.level_xp_step.saturating_mul(n as u64)).min(s.level_xp_max.max(s.first_level_xp))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub level: u32,
    /// XP into the current Ascension level
    pub xp: u64,
    /// points on each of [`STATS`]
    pub points: [u32; 6],
    /// ranks of each of [`SKILLS`]
    pub paragon: [u32; SKILL_COUNT],
}

impl Default for Account {
    fn default() -> Account {
        Account { level: 0, xp: 0, points: [0; 6], paragon: [0; SKILL_COUNT] }
    }
}

impl Account {
    pub fn from_json(v: &Value) -> Account {
        let mut points = [0u32; 6];
        for (i, (key, _)) in STATS.iter().enumerate() {
            points[i] = v["points"][key].as_u64().unwrap_or(0) as u32;
        }
        let mut paragon = [0u32; SKILL_COUNT];
        for (i, skill) in SKILLS.iter().enumerate() {
            // a skill whose maximum went down keeps its maximum; the rest is refunded
            paragon[i] = (v["paragon"][skill.key].as_u64().unwrap_or(0) as u32).min(skill.max_rank);
        }
        Account { level: v["level"].as_u64().unwrap_or(0) as u32, xp: v["xp"].as_u64().unwrap_or(0), points, paragon }
    }

    pub fn to_json(&self) -> Value {
        let points: serde_json::Map<String, Value> = STATS.iter().zip(self.points).map(|((k, _), p)| (k.to_string(), json!(p))).collect();
        let paragon: serde_json::Map<String, Value> = SKILLS.iter().zip(self.paragon).map(|(s, r)| (s.key.to_string(), json!(r))).collect();
        json!({ "level": self.level, "xp": self.xp, "points": points, "paragon": paragon })
    }

    /// Adds Ascension XP; returns how many levels were gained.
    pub fn add_xp(&mut self, xp: u64, s: &Settings) -> u32 {
        self.xp = self.xp.saturating_add(xp);
        let mut gained = 0;
        while self.xp >= ascension_required(self.level, s) {
            self.xp -= ascension_required(self.level, s);
            self.level += 1;
            gained += 1;
        }
        gained
    }

    pub fn spent(&self) -> u32 {
        self.points.iter().sum()
    }

    pub fn unspent(&self, settings: &Settings) -> u32 {
        self.attribute_points(settings).saturating_sub(self.spent())
    }

    /// Attribute points the Ascension level gives.
    pub fn attribute_points(&self, settings: &Settings) -> u32 {
        self.level / settings.levels_per_attribute_point.max(1) * settings.points_per_level
    }

    /// Takes points back for free where more are spent than the settings now give (as the
    /// game does with an over-spent skill tree); returns whether anything was taken back.
    pub fn validate(&mut self, settings: &Settings) -> bool {
        let mut changed = false;
        if self.spent() > self.attribute_points(settings) || self.points.iter().any(|&p| p > settings.max_points_per_attribute) {
            self.reset();
            changed = true;
        }
        if self.paragon_spent() > settings.paragon_points(self.level) {
            self.reset_paragon();
            changed = true;
        }
        changed
    }

    /// Puts one point on stat `i`; false if none is left or the stat is full.
    pub fn spend(&mut self, i: usize, settings: &Settings) -> bool {
        if i >= 6 || self.unspent(settings) == 0 || self.points[i] >= settings.max_points_per_attribute {
            return false;
        }
        self.points[i] += 1;
        true
    }

    /// Extra air jumps and updrafts from the Paragon ranks.
    pub fn movement(&self) -> [u32; 2] {
        SKILLS.iter().zip(self.paragon).fold([0, 0], |[j, u], (s, r)| [j + s.movement[0] * r, u + s.movement[1] * r])
    }

    /// Seconds after which a used extra updraft comes back while gliding (0: never).
    pub fn updraft_recharge(&self) -> f32 {
        SKILLS
            .iter()
            .zip(self.paragon)
            .filter(|(s, r)| *r > 0 && s.recharge.0 > 0.0)
            .map(|(s, r)| (s.recharge.0 - s.recharge.1 * (r - 1) as f32).max(1.0))
            .fold(0.0, |best: f32, x| if best == 0.0 { x } else { best.min(x) })
    }

    /// Metres each fall counts as shorter.
    pub fn fall(&self) -> f32 {
        SKILLS.iter().zip(self.paragon).map(|(s, r)| if r == s.max_rank && s.fall_last > 0.0 { s.fall_last } else { s.fall * r as f32 }).sum()
    }

    /// What the ranks do to summons: permanent, and enemy levels above their master's.
    pub fn summons(&self) -> (bool, f64) {
        SKILLS.iter().zip(self.paragon).filter(|(_, r)| *r > 0).fold((false, 0.0), |(permanent, levels), (s, r)| match s.summons {
            Summons::Permanent => (true, levels),
            Summons::Levels(per_rank) => (permanent, levels + per_rank * r as f64),
            Summons::None => (permanent, levels),
        })
    }

    /// Seconds between saves from death (None: no rank of Cheat death).
    pub fn death_save(&self) -> Option<f32> {
        SKILLS
            .iter()
            .zip(self.paragon)
            .filter(|(s, r)| *r > 0 && s.death_save.0 > 0.0)
            .map(|(s, r)| (s.death_save.0 - s.death_save.1 * (r - 1) as f32).max(10.0))
            .reduce(f32::min)
    }

    /// Ranks of Treasure hunter.
    pub fn treasure(&self) -> u32 {
        SKILLS.iter().zip(self.paragon).filter(|(s, _)| s.treasure).map(|(_, r)| r).sum()
    }

    /// Paragon points in ranks (each rank costs its skill's `cost`).
    pub fn paragon_spent(&self) -> u32 {
        SKILLS.iter().zip(self.paragon).map(|(s, r)| s.cost * r).sum()
    }

    pub fn paragon_unspent(&self, settings: &Settings) -> u32 {
        (settings.paragon_points(self.level)).saturating_sub(self.paragon_spent())
    }

    /// Buys one rank of skill `i`; false if its cost is not left, the skill is at its
    /// maximum or the skill it requires has no rank.
    pub fn learn(&mut self, i: usize, settings: &Settings) -> bool {
        let Some(skill) = SKILLS.get(i) else { return false };
        let required = skill.requires.is_none_or(|k| SKILLS.iter().position(|s| s.key == k).is_some_and(|r| self.paragon[r] > 0));
        if self.paragon_unspent(settings) < skill.cost || self.paragon[i] >= skill.max_rank || !required {
            return false;
        }
        self.paragon[i] += 1;
        true
    }

    /// Takes one rank of skill `i` back; false if it has none, or if it is the last rank
    /// of a skill another learned skill requires.
    pub fn unlearn(&mut self, i: usize) -> bool {
        let Some(skill) = SKILLS.get(i) else { return false };
        let needed = || SKILLS.iter().zip(self.paragon).any(|(s, r)| r > 0 && s.requires == Some(skill.key));
        if self.paragon[i] == 0 || (self.paragon[i] == 1 && needed()) {
            return false;
        }
        self.paragon[i] -= 1;
        true
    }

    /// Paragon ranks learned (each can be taken back one by one, a chain from its end).
    pub fn paragon_ranks(&self) -> u32 {
        self.paragon.iter().sum()
    }

    /// Takes every Paragon rank back.
    pub fn reset_paragon(&mut self) {
        self.paragon = [0; SKILL_COUNT];
    }

    /// What this account adds to each slot (by name): attribute points and Paragon ranks.
    pub fn bonuses(&self) -> Vec<(&'static str, f64)> {
        let mut out: Vec<(&'static str, f64)> = Vec::new();
        for (slot, &points) in BASE_SLOTS.iter().zip(&self.points) {
            out.push((slot, points as f64));
        }
        for (skill, &rank) in SKILLS.iter().zip(&self.paragon) {
            for &(slot, per_rank) in skill.slots {
                out.push((slot, per_rank * rank as f64));
            }
        }
        out
    }

    /// Ascension XP for `xp` game XP.
    pub fn ascension_xp(&self, xp: u32, settings: &Settings) -> u64 {
        (xp as f64 * settings.xp_multiplier).round() as u64
    }

    /// Takes every point back (free).
    pub fn reset(&mut self) {
        self.points = [0; 6];
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn a_little_over_half_the_tree_at_ascension_100() {
        let s = Settings::default();
        let at_100 = s.paragon_points(100);
        assert!(at_100 > TREE_COST / 2 && at_100 < TREE_COST * 6 / 10, "{at_100} of {TREE_COST}");
        assert_eq!(s.paragon_points(1000), at_100);
        assert!(s.paragon_points(99) < at_100);
        assert!(s.paragon_points(1) >= 1);
        assert_eq!(s.paragon_points(0), 0);
        let whole = Settings { paragon_share: 1.0, paragon_last_level: 1, ..Settings::default() };
        assert_eq!(whole.paragon_points(1), TREE_COST);
    }

    #[test]
    fn first_levels_are_fast_then_it_evens_out() {
        let s = Settings::default();
        assert_eq!(ascension_required(0, &s), 500);
        assert_eq!(ascension_required(1, &s), 600);
        assert_eq!(ascension_required(45, &s), 5000);
        assert_eq!(ascension_required(1000, &s), 5000);
        let total = |n: u32| (0..n).map(|l| ascension_required(l, &s)).sum::<u64>();
        assert_eq!(total(10), 9_500);
        assert_eq!(total(100), 396_500);
        // a maximum below the first level never makes levels cheaper than the first
        let odd = Settings { first_level_xp: 800, level_xp_max: 100, ..s };
        assert_eq!(ascension_required(5, &odd), 800);
    }

    #[test]
    fn xp_levels_up_and_carries_over() {
        let s = Settings::default();
        let mut a = Account::default();
        assert_eq!(a.add_xp(450, &s), 0);
        assert_eq!(a.add_xp(100, &s), 1);
        assert_eq!((a.level, a.xp), (1, 50));
        assert_eq!(a.add_xp(ascension_required(1, &s) + ascension_required(2, &s), &s), 2);
        assert_eq!((a.level, a.xp), (3, 50));
    }

    #[test]
    fn points_are_limited() {
        let s = Settings { max_points_per_attribute: 2, levels_per_attribute_point: 1, ..Settings::default() };
        let mut a = Account { level: 3, ..Account::default() };
        assert!(a.spend(0, &s) && a.spend(0, &s));
        assert!(!a.spend(0, &s), "full");
        assert!(a.spend(3, &s));
        assert!(!a.spend(4, &s), "none left");
        assert_eq!(a.unspent(&s), 0);
        a.reset();
        assert_eq!(a.unspent(&s), 3);
    }

    #[test]
    fn ranks_cost_and_require() {
        let s = one_per_level();
        let updraft = SKILLS.iter().position(|k| k.key == "updraft").unwrap();
        let glide = SKILLS.iter().position(|k| k.key == "glide").unwrap();
        let mut a = Account { level: 4, ..Account::default() };
        assert!(!a.learn(updraft, &s), "needs a rank of glider endurance first");
        assert!(a.learn(glide, &s));
        assert!(a.learn(updraft, &s), "3 of the 3 points left");
        assert_eq!(a.paragon_unspent(&s), 0);
        assert!(!a.learn(updraft, &s), "the second rank costs 3 again");
    }

    #[test]
    fn ranks_come_back_from_the_end_of_a_chain() {
        let s = one_per_level();
        let updraft = SKILLS.iter().position(|k| k.key == "updraft").unwrap();
        let glide = SKILLS.iter().position(|k| k.key == "glide").unwrap();
        let mut a = Account { level: 10, ..Account::default() };
        assert!(a.learn(glide, &s) && a.learn(glide, &s) && a.learn(updraft, &s));
        assert!(a.unlearn(glide), "a second rank is not needed by updraft");
        assert!(!a.unlearn(glide), "the last rank is: updraft requires it");
        assert!(a.unlearn(updraft) && a.unlearn(glide));
        assert!(!a.unlearn(glide), "nothing left");
        assert_eq!(a.paragon_ranks(), 0);
        assert_eq!(a.paragon_unspent(&s), 10);
    }

    #[test]
    fn paragon_ranks() {
        let s = one_per_level();
        let mining = SKILLS.iter().position(|k| k.key == "mining").unwrap();
        let mut a = Account { level: 2, ..Account::default() };
        assert!(a.learn(mining, &s) && a.learn(mining, &s));
        assert!(!a.learn(0, &s), "no point left");
        let mining: f64 = a.bonuses().iter().filter(|b| b.0 == "ToolDamageMod_Stone").map(|b| b.1).sum();
        assert!((mining - 0.4).abs() < 1e-9);
        a.reset_paragon();
        assert_eq!(a.paragon_unspent(&s), 2);
        for skill in SKILLS {
            for (slot, _) in skill.slots {
                assert!(shroudlink_sdk::attr::id_of(slot).is_some(), "{slot} is an attribute");
            }
        }
        for slot in BASE_SLOTS {
            assert!(shroudlink_sdk::attr::id_of(slot).is_some(), "{slot} is an attribute");
        }
    }

    #[test]
    fn the_tree_holds_together() {
        for (i, skill) in SKILLS.iter().enumerate() {
            assert!(SKILLS[..i].iter().all(|o| o.key != skill.key), "{} twice", skill.key);
            assert!(SKILLS.iter().all(|o| o.key == skill.key || o.branch != skill.branch || o.at != skill.at), "{} shares its place", skill.key);
            assert!(skill.max_rank > 0 && skill.cost > 0, "{}", skill.key);
            match skill.requires.map(|k| SKILLS.iter().find(|o| o.key == k)) {
                None => assert_eq!(skill.at.1, 1, "{} without a requirement belongs on ring 1", skill.key),
                Some(None) => panic!("{} requires an unknown skill", skill.key),
                Some(Some(parent)) => {
                    assert_eq!(parent.branch, skill.branch, "{} and what it requires share a branch", skill.key);
                    assert_eq!(parent.at.1 + 1, skill.at.1, "{} sits one ring past what it requires", skill.key);
                }
            }
        }
    }

    #[test]
    fn nodes_keep_apart() {
        // positions as lib.rs draws them (ring 1 at 820, 360 per ring)
        let at = |s: &Skill| {
            let (deg, r) = ((s.branch.angle() + s.at.0).to_radians(), 820.0 + 360.0 * (s.at.1 - 1) as f32);
            (r * deg.cos(), r * deg.sin())
        };
        for (i, a) in SKILLS.iter().enumerate() {
            assert!(a.at.0.abs() <= 40.0, "{} strays from its branch", a.key);
            for b in &SKILLS[..i] {
                let ((ax, ay), (bx, by)) = (at(a), at(b));
                assert!((ax - bx).hypot(ay - by) >= 180.0, "{} and {} overlap", a.key, b.key);
            }
        }
    }

    #[test]
    fn a_removed_skill_refunds_its_points() {
        let s = one_per_level();
        let a = Account::from_json(&json!({ "level": 5, "paragon": { "jump": 5, "glide": 2 } }));
        assert_eq!(a.paragon_spent(), 2);
        assert_eq!(a.paragon_unspent(&s), 3);
    }

    #[test]
    fn ascension_100_pays_for_a_little_over_half_the_tree() {
        let s = Settings::default();
        let a = Account { level: 100, ..Account::default() };
        assert_eq!(a.paragon_unspent(&s), s.paragon_points(100));
        assert_eq!(a.attribute_points(&s), 20);
    }

    /// One Paragon point per level, which the rank tests count with.
    fn one_per_level() -> Settings {
        Settings { paragon_share: 1.0, paragon_last_level: TREE_COST, ..Settings::default() }
    }

    #[test]
    fn descriptions_start_like_sentences() {
        for skill in SKILLS {
            let first = skill.effect.chars().next().unwrap();
            assert!(first.is_uppercase() || first.is_ascii_digit() || first == '+', "{}: {}", skill.key, skill.effect);
        }
        for branch in Branch::ALL {
            assert!(branch.description().starts_with(char::is_uppercase));
        }
    }

    #[test]
    fn cheat_death_comes_back_faster_per_rank() {
        let s = Settings::default();
        let key = |k: &str| SKILLS.iter().position(|x| x.key == k).unwrap();
        let mut a = Account { level: 100, ..Account::default() };
        assert_eq!(a.death_save(), None);
        assert!(a.learn(key("toughness"), &s) && a.learn(key("vitality"), &s) && a.learn(key("cheat_death"), &s));
        assert_eq!(a.death_save(), Some(300.0));
        assert!(a.learn(key("cheat_death"), &s) && a.learn(key("cheat_death"), &s));
        assert_eq!(a.death_save(), Some(180.0));
    }

    #[test]
    fn over_spent_points_come_back() {
        let s = one_per_level();
        let mut a = Account { level: 10, points: [5, 0, 0, 0, 0, 0], ..Account::default() };
        a.paragon[0] = 5;
        assert!(a.validate(&s), "10 levels give 2 attribute points");
        assert_eq!((a.spent(), a.paragon_spent()), (0, 5));
        assert!(!a.validate(&s));
    }

    #[test]
    fn ranks_above_a_lowered_maximum_are_refunded() {
        let a = Account::from_json(&json!({ "level": 30, "paragon": { "cast": 15 } }));
        let cast = SKILLS.iter().position(|k| k.key == "cast").unwrap();
        assert_eq!(a.paragon[cast], SKILLS[cast].max_rank);
        assert_eq!(a.paragon_spent(), SKILLS[cast].max_rank * SKILLS[cast].cost);
    }

    #[test]
    fn endless_updraft_recharges_faster_per_rank() {
        let s = Settings::default();
        let key = |k: &str| SKILLS.iter().position(|x| x.key == k).unwrap();
        let mut a = Account { level: 60, ..Account::default() };
        assert_eq!(a.updraft_recharge(), 0.0);
        assert!(!a.learn(key("endless"), &s), "needs Updraft boost");
        assert!(a.learn(key("glide"), &s) && a.learn(key("updraft"), &s) && a.learn(key("endless"), &s));
        assert_eq!(a.updraft_recharge(), 20.0);
        assert!(a.learn(key("endless"), &s) && a.learn(key("endless"), &s));
        assert_eq!(a.updraft_recharge(), 10.0);
    }

    #[test]
    fn feather_fall_ends_fall_damage_at_its_last_rank() {
        let i = SKILLS.iter().position(|x| x.key == "feather").unwrap();
        let mut a = Account::default();
        a.paragon[i] = 4;
        assert_eq!(a.fall(), 16.0);
        a.paragon[i] = SKILLS[i].max_rank;
        assert_eq!(a.fall(), 10_000.0);
    }

    #[test]
    fn treasure_hunter_shifts_rarity_only_with_ranks() {
        assert_eq!(treasure_rarity(0), [1.0; 5]);
        let r = treasure_rarity(5);
        assert!(r[0] < 1.0 && r[3] > 1.0 && r[4] > r[3]);
    }

    #[test]
    fn json_round_trip() {
        let mut paragon = [0; SKILL_COUNT];
        paragon[0] = 1;
        paragon[2] = 2;
        paragon[SKILLS.len() - 1] = 1;
        let a = Account { level: 4, xp: 77, points: [1, 0, 0, 2, 0, 1], paragon };
        assert_eq!(Account::from_json(&a.to_json()), a);
        let s = Settings {
            xp_multiplier: 2.0,
            first_level_xp: 300,
            level_xp_step: 50,
            level_xp_max: 9000,
            points_per_level: 2,
            levels_per_attribute_point: 3,
            paragon_share: 0.75,
            paragon_last_level: 60,
            max_points_per_attribute: 50,
            refund_item: 7,
            refund_point_cost: 3,
        };
        assert_eq!(Settings::from_json(&s.to_json()), s);
        assert_eq!(Settings::from_json(&json!({})), Settings::default());
    }
}
