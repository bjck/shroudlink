# Ascension: the game past the level cap

Status (2026-12-06, game build 27094742 / client 27093864): built as one mod,
`mods/ascension` (`shroudlink_mods/ascension.dll`), with a core and addon on the same
branch. Ascension levels, attribute points, the Paragon tree (stamina, movement speed and
Updraft boost checked in game) and Torment's enemy levels work; the other Paragon skills and
Torment's loot are not checked in game yet. Contracts and Breaches are plans (end of this
file). The research behind it: `docs/research/endgame-stats.md`, `endgame-quests.md`,
`endgame-items.md`, `locomotion.md`, `skilltree-ui.md`.

## What a player gets

The game ends at level 50. Ascension makes it endless, in three parts that feed each other:

| Part | What it is | Where |
|---|---|---|
| **Ascension levels** | XP earned at the level cap fills Ascension levels without end (the game's own XP curve, continued). Each level gives a Paragon point; every 5th an attribute point and the next Torment level, so Ascension 100 reaches Torment 20 and about half the Paragon tree, and the levels go on. | MODS > Ascension (tabs Attributes, Paragon, Torment) |
| **Attributes** | Points on the six primary attributes (Constitution … Intelligence), on top of what skills and gear give. Free to take back. | MODS > Ascension |
| **Paragon** | A skill tree past the game's own: 41 skills (about 220 points) in four branches (Explorer, Survivor, Defender, Fighter) that improve what the character already does: longer glides, softer falls, more breath, armour and health, weapon masteries, permanent and stronger skeletons, better loot. Taken back at a Flame altar (a base's `PlayerSpawnPoint`, target `Base`, within 10 m) on the **Paragon** tile next to the game's Reskill (`altar.rs`): one rank at a time (Modify) or all at once, for Runes like Reskill, 1 per Paragon point; the Runes come from the backpack first, then from inventories within 80 m, nearest first (the game's Reskill counts the base's storage too). The game's own Reskill raises no `UnlearnSkillEvent`, so it cannot take Paragon ranks back with it. | the Paragon tab next to MODS (the game's SKILLS page showing the Paragon tree); a list in MODS > Ascension |
| **Torment** | The difficulty, picked up to the Ascension level. From Torment 1 hostile enemies around the player are at least level 50 and stronger with every level; loot gets a higher item level and better rarity, Ascension XP a bonus. Torment 0 is the game as it is. | MODS > Ascension |

The loop: play at the cap → Ascension levels → points make the character stronger and the
next Torment level opens → harder enemies give more XP and better loot.

Progress belongs to the Steam account (the addon reports it), not to a character or a
world: the save is `shroudlink_ascension.json` next to the server (in singleplayer next to
the game). Without the addon, or with one older than this branch, nothing is counted.

## Settings

`settings` in `shroudlink_ascension.json`; the mod writes the defaults on its first save.

| Key | Default | Meaning |
|---|---|---|
| `xp_multiplier` | 1.0 | Ascension XP per game XP |
| `points_per_level` | 1 | attribute points every `levels_per_attribute_point` levels |
| `levels_per_attribute_point` | 5 | Ascension levels per attribute point (20 at Ascension 100) |
| `paragon_per_level` | 1 | Paragon points per Ascension level |
| `max_points_per_attribute` | 100 | attribute points one attribute can take |
| `max_torment` | 20 | highest Torment level |
| `levels_per_torment_unlock` | 5 | Ascension levels per Torment level opened (Torment 20 at Ascension 100) |
| `levels_per_torment` | 3 | enemy levels added per Torment level above 1 |
| `torment_min_level` | 50 | the level hostile enemies have at least from Torment 1 |
| `torment_xp_bonus` | 0.1 | extra Ascension XP per Torment level (+10 %) |
| `torment_radius` | 80 | metres around a player in which enemies are raised |
| `refund_item` | 1101501148 | what taking Paragon ranks back costs: Runes, the game's Reskill item (`Material_T1_Token_WeaponUpgrade_Rune01`) |
| `refund_point_cost` | 1 | items per Paragon point given back, one rank or all of them |
| `torment_kill_time` | 0.1 | how much longer a kill takes per Torment level above 1 once weapons scale (below) |

An account that has more points spent than the settings give (settings changed, a skill's
maximum went down) gets them back for free when the file loads.

### Balance around Ascension 100

The full game, level 1 to 50, is 447 100 XP; Ascension 100 is 1.76 million, about four
playthroughs. There a player has 100 Paragon points (about half the tree), 20 attribute
points and Torment 20. Ranks are few and large (5 ranks of +10 % rather than 25 of +2 %).

Torment 20 enemies are level 107: `enemy_health` gives them 10.0 times the health of level
50, and their weapon damage (10 + 1.5 L) doubles. Gear stops at item level 55, so the
player's `DamageMod_Multiplier` follows the enemies (`torment::weapon_scaling`): health
ratio / (1 + `torment_kill_time` x (T - 1)), x3.46 at Torment 20, where a kill then takes
2.9 times as long before Paragon damage. The factor follows the highest Torment among the
players within `torment_radius`, as the enemies do.

Files written before Torment had its name (`max_depth`, `levels_per_depth`,
`depth_xp_bonus`, `depth_radius`, an account's `depth`) still load.

## How it works

- **XP.** At the cap the game zeroes the XP gain but still sends `XPGainedEvent`; the mod
  counts it for a player whose Level is at Level_Max. The real level cap is never raised.
- **Attributes and Paragon** write attribute slots (`World::set_attribute`, core feature
  `attributes`): points go onto `X_Base`, Paragon ranks onto their skill's slots, on top of
  what the game, buffs and gear put there. A spawn rebuilds the slots; the mod notices the
  drop and adds its amount again. Updraft boost and Endless updraft go through the
  movement rule instead (`World::set_movement`, `ToClient::Movement`; the server's copy of
  the rule decides, see `docs/research/locomotion.md`).
- **The Paragon tree** is the generic `ToClient::SkillTree` + `ToClient::Tab`: the addon
  shows any mod's tree on the game's SKILLS page under the mod's tab, and an invested node
  comes back as a `ui_event` click (`client/src/skilltree.rs`). If its hooks are missing
  after a game update, the list in the Ascension window still works.
- **Torment** raises hostile enemies' Level (and Level_Max) once, one player's surroundings
  per tick; `enemy_scaling` rescales their health, and damage and XP follow Level. With
  nobody at a Torment level, raised enemies go back to their own level. Loot follows the
  highest Torment level online through `World::set_loot_boost` (core feature `loot`).

## Paragon skills

### Why these skills

Players ask for something to do with XP after level 50. Some ask for Paragon levels
outright. Others warn against the power creep that comes with them. So most skills make a
character more capable (longer glides, more time in the Shroud, faster swimming, longer
rest) rather than only stronger. The combat branch grows in small steps over many ranks.

What players and other mods ask for (November 2026):

- The glider: a Nexus mod that only makes Airborne Architect free, and Shroudtopia's
  glider flight.
- Fall damage: its own Nexus mod (91) and a request on the official feedback board.
- Endgame loops: Elixir Well Infestations (stat elixirs as late-game rewards), Blight and
  Banner (classes, elites, difficulty scaling), Enemy Leveler and Loot Leveler.
- The owner's own wishes after playing it (2026-12-06): casting must not break, a
  necromancer army with permanent skeletons, less or no fall damage, more breath, better
  defence, attack speed for melee, more quality of life, and better drops: quality, not
  quantity.

### The branches

| Branch | Skills (key) |
|---|---|
| Explorer | glide, updraft, endless, shroud, feather, weightless, stamina, climb, speed, swim, breath |
| Survivor | mining, fishing, treasure, rested, comfort, regen, medic, lifesaver, cold |
| Defender | toughness, vitality, bulwark, parry, ward, mend, cheat_death |
| Fighter | one_handed, hunter, two_handed, rhythm, keen, dagger, precision, backstab, bow, draw, magic, cast, necromancer, undying, bonelord |

The tree on the SKILLS page puts a hub per branch around the start node; a skill sits on
ring `at.1` at `at.0` degrees off its branch's direction, and one ring past the skill it
requires; a branch's skills stay within 40 degrees of it (`nodes_keep_apart`). Keys are
saved in `shroudlink_ascension.json`: never rename one. A removed key (the triple jump,
`jump`, was taken out until the jump itself works) is dropped on load, which refunds its
points. A key may change its effect and keep its ranks: `cast` was "Cast speed" and `draw`
"Draw speed" (both shortened charge times); they are now Spell efficiency (mana cost) and
Sharpshooter (ranged critical hits and weak spots).

### Only slots the server decides

The client simulates spell and bow charging from its own copy of `RangedCombat`
(`Spell_ChargeDurationMod`, `Spell_FireDurationMod`, `Arrow_*`); `NetworkPlayerAttributes`
does not carry them. A server-only change made the two disagree, and the game broke off
charged spells: Blizzard and Fireball could not be cast. A Paragon slot must be one the
server decides or sends to the client (damage, armour, health, mana cost, oxygen,
parry, movement). Attack and cast speed need a client building block that writes the
same amount on the player's PC (the lost `attributes.rs` of 2026-11-17 did that), or a
hook on the animation speed: see Ideas.

### Beyond slots

- **Falls** (`fall.rs`): where fall damage starts and kills is template data shared by all
  players (`FallDamage`, 8 m and 16 m); an entity stores only `DynamicFallDamage`. While a
  player falls (`wasFalling`) the mod lowers `fallStartAltitude` by their bonus once per
  fall, so the landing measures a shorter fall. Mods tick once a second, a fall that hurts
  lasts at least 1.3 s. Open: that the server decides fall damage, and that a start far
  below the landing (Weightless: 10 000 m) gives no damage rather than something odd. The
  first shortened fall per player is logged with the player's position.
- **Summons** (`summons.rs`): every 2 s, the `PlayerAlly` entities with a `LifeTime` and a
  servant `SpawnLimit` pool (Skeleton, the three necromancy gems) within 60 m of a player
  whose `OwnerRelationship` names the player (or, without one, whose nearest player it is).
  Undying sets `LifeTime.preventDestroy` and moves `endOfLife` 1000 lifetimes ahead; Lord
  of bones raises Level (Level_Max first) to the player's level + 2 per rank, and
  `EnemyScaling` does the rest as for Torment. Open: whether `preventDestroy` also keeps
  the spell's pool from replacing the oldest skeleton (more skeletons than
  `MaxSkeletonSpellCount`), and whether owner and pool are stored per entity (logged once).
- **Cheat death** (`cheat_death.rs`): the game has no "cannot die" flag and no death-save
  effect, so the core gained one (`World::set_death_guard`, host v13, feature `death`): the
  game decides death in one system (health below 1, unless Spawning, sets Dead and raises
  `EntityDiedEvent`), and right before it a guarded entity below 1 health gets 30 % of its
  maximum back and its guard is used up. The mod arms the guard while the skill is ready,
  takes a missing guard as a save (tells the player, logs it) and arms it again after the
  cooldown: 5 minutes, 4 at rank 2, 3 at rank 3. The cooldown belongs to the account, so
  leaving does not reset it; it is not saved across server restarts. Open: whether the
  blow's own death animation or knock-down still plays.
- **Loot** (Treasure hunter): the highest rank online multiplies the five rarity weights of
  `World::set_loot_boost` (common / 1.03 per rank, epic +4 %, legendary +6 %), with or
  without Torment, whose own rarity grew to rare +10 %, epic +15 %, legendary +25 % per
  level. The number of drops stays the game's: better, not more.

### Slots and their types

Every skill writes attribute slots through `World::set_attribute`. Types come from the
game's `AttributeContainerResource` (build 26404334): most are f32. These are integers, so
their amounts per rank are whole numbers (the core rounds):

| Slot | Type |
|---|---|
| `FogResistance_MaxAdder`, `Oxygen_MaxAdder`, `Stamina_Max_Adder` | s32 |
| `FreezingResistance_Base`, `MaxSkeletonSpellCount` | u32 |

The skills' own amounts in the game (Airborne Architect and others) live in per-node
config values of shared impact programs and were not decoded. The amounts here are first
guesses: "-0.03" on a `StaminaDepletionMod_*` slot assumes a fraction (Airborne Architect
is -30 % in game), "+15" on `FogResistance_MaxAdder` assumes seconds.

### Measuring in game

On the first write to a slot, the mod logs it in `shroudlink.log`:

```
ascension: player 1234: FogResistance_MaxAdder 0 -> 15 (adds 15)
```

That gives each slot's normal value and scale. Then check what a player notices, and set
`verified` on the skill:

| Skill | How to check |
|---|---|
| glide, climb | stamina bar while gliding or climbing, with and without ranks |
| shroud | the Shroud timer when entering the Shroud |
| swim | swim speed, breath bar under water |
| rested | Rested duration after resting |
| regen | time to refill the stamina bar |
| medic | time to revive a downed friend |
| cold | cold resistance on the character screen |
| fishing | the fishing minigame |
| masteries, hunter, backstab, precision | damage numbers / the meter mod |
| draw | critical hits at range, weak spot damage |
| cast | mana cost of a spell; Blizzard and Fireball cast normally |
| necromancer | the number of skeletons a skeleton spell keeps alive |
| undying, bonelord | skeletons stay past 60 s; their level above their heads |
| feather, weightless | a jump from 10 to 20 m, the log line of the first fall |
| breath | the breath bar under water |
| toughness, bulwark, ward | health and armour on the character screen |
| vitality, mend, parry | health refill time, healing from food and potions, parry window |
| rhythm, keen | stamina per melee swing, critical hits |
| comfort, lifesaver | comfort level when resting, health of a revived friend |
| treasure | rarity of drops over an evening of play |

Open: whether the client uses the slots it computes itself (gliding, climbing, swimming),
and whether `StaminaRechargeMod` (a root slot) survives the game's recompute.

### Ideas

- **Attack speed** for melee: no player slot exists (`TimeStepMod` is not on players,
  `ItemDamageSetup.speedMod` is per item). It needs research: the client's animation
  playback rate and the server's hit timing, both changed the same way.
- **Cast and draw speed back**: a client building block that writes attribute slots on the
  player's PC too, so client and server agree.
- **Monster summons**: a necromancer raising the enemies they kill, as servants. Needs a
  spawn building block (an impact VM native, like buffs) and a way to turn an enemy
  template into a `PlayerAlly`.
- **More totems** (`MaxTotemCount`, u32) for a Survivor or Fighter skill.
- **Auto-loot** of nearby drops, **item level past 55** (an EML data patch, phase 3).
- Glider flight and the triple jump need hooks, like the updraft
  (`docs/research/locomotion.md`).
- **Feather fall before Weightless** (user, 2026-12-07): one point in Weightless already
  ends fall damage, and a path only needs a rank of the skill before it, so Feather fall's
  4 ranks are wasted once Weightless is taken. Fold Weightless into Feather fall's last
  rank, or make Weightless need Feather fall maxed.
- **Modify Skill Tree… as a tree**: the altar's Modify view is a list with a −1 button per
  learned skill; the game's Reskill shows the tree instead, where a click takes a rank back.

## Plans

What is designed but not built. The research summary first, then the parts still to come.

### What the game allows (research summary)

| Fact | Consequence |
|---|---|
| The character (level, XP, skills) is saved **on the client** and sent on join; the server sets `Level_Max` to the cap (50) at spawn and **resets the whole tree for free** if more points are spent than available (`skills_validate`) | Everything the mod adds is kept in a **server-side mod store** and re-applied at every spawn. Never raise the real level cap. |
| At the cap `player_level` zeroes the XP gain: overflow XP is lost | Ascension counts `XPGainedEvent` amounts itself. It needs no hook to do that. |
| Skill points are derived (`knowledge + 2 × (level − 1)`), never stored; 212 at the cap, the full tree costs 675 | A post-hook on `skill_points` adds the Ascension bonus. The game's own unlocking and spawn check then accept it. |
| Primary attributes have `X_Base` (skill nodes) and `X_Flame_Base` (rewritten every tick from the flame level); health/mana/stamina max follow Con/Int/End every tick | The mod adds to `X_Base` (and `*_Max_Adder`). It never writes the Flame or derived slots. |
| Enemy health and damage are functions of the enemy's **Level** (`enemy_scaling` rescales health when Level changes; weapon base damage = 10 + 1.5 L) | Torment = writing enemy Level (and `Level_Max` above 105). The client shows the new level. |
| Quests are fixed client data driven by knowledge flags; the server drops unknown ids | New journal quests are impossible. Contracts live in the addon's UI, and vanilla quest knowledge is never written. |
| Quest XP is paid by `grant_quest_rewards` with XP value ids (5 … 3200 XP each), **at most 3 per call** (a 4th crashes the server) | Below the cap, contract XP goes through that function in batches of at most 3. At the cap it goes to the Ascension counter. |
| Items carry no per-instance stat rolls: level, rarity (= perk slots, 0..4), one gem, durability. Item level is clamped to the item's `itemLevelRange` (loot weapons 1-55) at creation and again by the rebalancer every session; gems go up to 105 | Loot scales by rarity, quantity and gem level natively; item level above 55 needs an EML data patch (phase 3). There are no real affixes. |
| The loot generator state (`loot_gen_init`) holds level, level offset and five rarity weights before every container or drop roll | A single post-hook gives Torment-based loot. |

### Contracts

- Three contracts per player per day, plus one group contract. They are drawn from
  templates and scaled to the player's Torment level:

  | Template | Progress from |
  |---|---|
  | Kill N enemies (of a faction) in region R | `EntityDiedEvent` + the dead entity's `ExperienceSource.lastHitPlayerId`, `Faction`, `CurrentTransform` |
  | Kill boss B | dead entity has `Boss` (54 boss templates; their positions come from the knowledge template dump) |
  | Clear area A (a POI, shroud root, dungeon) | kills within A's radius until no enemy is left near its centre |
  | Loot K containers in R | `LootInteractionEvent` (guest, host) |
  | Deal / heal X at Torment ≥ d | `HitEvent` (the meter's reader) |

- Kills count for the killer's group within 50 m. Pets count for their owner.
- **Rewards.** Ascension XP at the cap, or game XP below it (`grant_quest_rewards`, at most
  3 XP entries per call, the rest on the next frames). Also a Torment cache, and **embers**:
  a mod currency for a vendor page that rerolls a cache, buys a gem for the Torment level, or
  rerolls a contract.
- **UI.** The contract list is a section of the Ascension page. The active contract shows
  as a HUD row with progress, and completion triggers a HUD notification. A waypoint to the
  target is a nice-to-have: writing `PlayerWaypoint` from the server might show up on the
  client (open test).

### Breaches

- The player starts a Breach at a chosen Torment level from the Ascension page. The mod then picks
  a dungeon or shroud area with a boss near the player's region and sets a waypoint.
- Entering the area's radius starts a 15-minute timer, shown on the HUD. Kills inside it
  fill a progress bar: normal 1, elite 4, boss 25 points, against a target derived from the
  area's enemy count. At 100 % the area's boss becomes the guardian; when it dies the Breach
  is done.
- In time: the next Torment level unlocks for every group member present, there is a Breach chest
  (cache at Torment + 2, gems), and the time goes on a per-Torment leaderboard. Late: the chest
  only. Leaving the radius for more than 60 s or wiping: failed, no unlock.
- **Version 1 uses the area's existing enemies.** Spawning extra waves needs research on
  the spawner (`EnemySpawnerClient`, `SceneEntitySpawnEntry`). Whether bosses and dungeon
  enemies respawn, and how fast, is an open question; if they do not, Breaches rotate
  through areas that do.

### SDK and core changes

New core features in `server/src/hooks.rs`, each switching off on its own when its hook
points are missing. Appended to `HostApi` (v9) and `ModDecl`:

| SDK | Core feature | Hook points (research names) | Use |
|---|---|---|---|
| `World::attribute(entity, id) / set_attribute / add_attribute`, `shroudlink_sdk::attr` (all 307 slot ids) | `attributes` (**done**) | `attr_lookup` (detoured: it remembers the registry the game passes, no context leads to it), `attr_set_u32`, `attr_set_f32`, the s32 recompute (the u32 recompute's twin, found by a template) | call |
| `Mod::skill_points(&World, player) -> u32` (bonus) | `skills` | `skill_points` | post-hook |
| `World::unlock_skill(player, node)` | `skills` | `skill_set_level`, `skills_ui_sync` (and `unlock_skill` for its link check) | call |
| `World::grant_xp(player, amount)` (queued, paid at most 3 value ids per call) | `xp` | `trigger_quest_rewards` (host), `grant_quest_rewards`, `system_deps` / `system_next` / `system_entity` | detour + call |
| `Mod::on_loot_roll(&World, &mut LootRoll { source, players, level, level_offset, rarity_weights: [f32; 5], extra_rolls })` | `loot` | `loot_gen_init` (post), `loot_fill` / `default_inv_entry` (extra rolls before the commit) | post-hook |
| `World::give_gear(entity, item, count, level, rarity)` | `items` (existing) | `give_items` with `{level, 1}` / `{rarity, 1}`; allow `HasPIDE` gear into chests | call |
| none (existing events) | `game_events` | `XPGainedEvent`, `LevelUpEvent`, `EntityDiedEvent`, `HitEvent`, `LootInteractionEvent`, `HandleEquipmentSlotChangedEvent` | read |

Knowledge hooks (`knowledge_enqueue`, `knowledge_changed`) are not needed for this design.
The research also found that the server accepts any `TriggerKnowledgeAction` from a client
(`handle_knowledge_trigger_input`); hardening that is a separate core task.

The game functions that must **not** be hooked or fought: `level_cap` (a tiny leaf, read by
the client's own data too), `pide_rebalance`, `health_max_scaling` and
`server_progress_scaling` (they rewrite their slots every tick), and `commit_inventory`
(call it, never detour it).

### Open tests (in game, before each phase)

- Reading components inside the `EntityDiedEvent` callback (killer, faction, position).
- Does the vanilla skill tree let a player spend bonus points from the `skill_points`
  hook, or does the client block it?
- ~~An enemy raised to level 150: does the client show the level, does it scale health and
  damage?~~ Yes (2026-11-01, local server, `attributes`): a wolf written from Level 1 to
  150 (Level_Max first) showed 150 above its head, `enemy_scaling` raised its health from
  34 to 69 398 within a second and back on reset, and its hits nearly killed a level 50
  player. Open: does its loot level follow? A player's Strength_Base / Constitution_Base
  written on the server shows on the client's character screen, health follows
  Constitution (50 per point).
- Calling `grant_quest_rewards` from the `trigger_quest_rewards` detour, and its
  `& 0x20` player gate.
- Where `characterId` sits in `CharacterSaveGameMessage`. Leads (reflection): `keen::CharacterId`
  is a Guid; the world save keeps `KnownUserData { knownCharacters[10] (KnownCharacter:
  characterId Guid +0, baseId +0x10 …), accountIdHash +0x1e0 }`; `PlayerSpawnInfoChangeEvent`
  carries `playerCharacterId` at +8 but fires on respawn, not reliably at join. Next: log
  that event's Guid in a session and search the player's components for it.
- ~~Does `XPGainedEvent` reach mods for a player at the cap?~~ Yes: the local server logged
  about 30 during a level-50 player's fights (2026-11-01) while Experience stayed put.
  Layout from reflection: playerEntityId +8, amount +0xc, source +0x10.
- A server-written `PlayerWaypoint`.
- Do bosses and dungeon enemies respawn, and how fast?
- Damage and the client UI for items past level 55 (before phase 3).
- `HandleEquipmentSlotChangedEvent` on equipment set swaps (phase 3).

### Safety

- Torment 0 must behave exactly like vanilla: no Level writes, no loot changes.
- Never write vanilla quest knowledge, never raise the player level cap, never pass more
  than 3 XP entries to `grant_quest_rewards`.
- The phase 3 EML patch follows the production rules in `AGENTS.md`: built for one game
  build, deployed through `UPDATE-SERVER.ps1`, savegame backed up first.
- `ascension.json` is backed up together with `savegame/`.
