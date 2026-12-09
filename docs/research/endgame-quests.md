# Quest / journal / knowledge research (server build 26083076)

Legend: [V] verified in binary or data, [I] inferred, [T] needs an in-game test.
Local files in `research/decomp_endgame/quests/` (not in the repository): Ghidra decompiles `<addr>.c`; `quests_dump.txt` (EML export: 188 quests with
entries, requirements and rewards, 10687 player and 5819 world knowledge objects, 181 XP
values); `knowledge_templates.txt` (837 templates with Boss, KnowledgeTriggerOnKill,
KnowledgeTriggerRange or MapMarker); `ecs_systems_knowledge.txt` (server ECS systems by
name and entry address); `eml/quest_dump`, `eml/knowledge_template_dump` (read-only
exporters, run export-only; remove from `server/mods` after use).

## 1. How quests work

- Quests are fixed data; their state is only knowledge flags. [V]
  - `JournalRegistryResource.quests[]` holds `JournalQuestResource` (44 bytes): entryId +0,
    name +8, entries[] +0x18, source +0x20, type +0x21 (Auto/WorldQuest/PlayerQuest),
    isMainQuest, unlockForAllPlayers, rewards[] +0x24.
  - `JournalEntryResource` (72 bytes): knowledgeRequirement +0x10, completionRequirement
    +0x1c, progressStepsRequirement[] +0x28, recommendedLevel +0x44.
  - Every requirement is a `KnowledgeQueryData`: id, compare value and operator, type
    (Extern query, SimpleBool, SimpleCount, SimpleFlag).
  - `QuestRewardResource` (24 bytes): itemId +0x10, experienceValueId +0x14.
- Knowledge is a flat store HashKey32 -> u32, each id Bool, Counter or Flags, once for the
  world and once per player. Definitions: `GameKnowledgeResource`; player objects carry
  `experienceGainId` (+0x10) and skill points. A quest's `entryId` is a player Bool "done,
  rewards paid". Item knowledge uses the item id (Flags: pickup, use, inspect). [V]
- Applying an op (`FUN_140993060`): Bool sets 1 (value ignored), Counter adds, Flags ORs
  `1<<value`. No clear op. Unknown ids are dropped. [V]
- Steps complete when game systems push `KnowledgeUnlockOperation`s into the
  `KnowledgeTriggerQueue`: kills, entering a range (695 POI labels), toggles, loot
  interactions, pickups, crafting, cooking, dialog, query triggers, impact native
  `triggerKnowledge`, client input. [V]
- State: `G38Knowledge` system at world+0x1b8 (registered in `FUN_14022e680`),
  `K = *(G38Knowledge+8)`. World values: hash map K+0x10, values K+0x50 (8 bytes/slot).
  Player records `*(K+0x98) + (playerEntityId-1)*0x90`: value map +0, values +0x40, change
  list +0x58, active flag +0x8a. Player entity ids 1..16. Changes go to clients via
  `KnowledgeServerMessage`; clients only send resend requests. [V]
- Persistence [I]: world knowledge saved with the world; player knowledge travels with the
  character (`isSavegameData`, personal-progression mode). Save code not traced.
- Rewards [V]: changing a player knowledge with `experienceGainId` pays XP once
  (`update_knowledge_system_server` 0x1401b83e0: `FUN_14092d150` value id -> amount times
  server XP factor, `FUN_140195fa0` adds to Experience attribute 0x1d7dd102, then
  `XPGainedEvent`). `trigger_quest_rewards` (0x1401b8130) checks up to 50 quests per player
  per frame; when the last entry's completionRequirement holds, `FUN_1401b6340` sets
  entryId and pays the rewards' XP. Item rewards are claimed by the client with
  `CreateItemAction{itemId, ClaimQuestItem}`.
- Server-authoritative. Risk [V]: `handle_knowledge_trigger_input` (0x1401b68a0) enqueues
  any client `TriggerKnowledgeAction` with a non-zero id, world knowledge included: a
  modified client can set arbitrary knowledge.

## 2. New quests at runtime: no

The client renders the journal from its own kfc (`JournalRegistryResource`, loca), driven
by replicated knowledge [I]; the server drops ids not in `GameKnowledgeResource` [V]. New
quests would need patched data in every client for the exact build. Reusing vanilla
entries fails too: fixed texts, only 3 Counter player knowledges (all used by quest
66631369), and writing vanilla quest knowledge corrupts persisted progression.

Recommendation: a Contracts window/tab plus HUD notifications in the addon, state in the
mod's json, progress from game events, rewards via `give_items` and the quest XP path
(section 4). Optional [T]: write the server `PlayerWaypoint` component (enabled +0,
WorldPosition +8) with `set_component` to point players at targets.

## 3. Progress tracking needs no new hooks

- Kill: `EntityDiedEvent` (0xd8ec982a) carries only deadEntityId (+8). The killer is the
  dead entity's `ExperienceSource`.lastHitPlayerId (+0), set by `combat_experience_source`
  from `HitEvent.rootSourceId` with pets resolved to their owner; `trigger_knowledge_on_kill`
  reads it the same way [V]. Level, CurrentTransform, Faction from components. Groups:
  `ServerPlayerGroupMembers`.
- Damage: `HitEvent` rootSourceId +0x90, targetId +0x94, rootTargetId +0xa0, healthChange
  +0xbc.
- Boss: the dead entity has `Boss` (0x9475619e); named bosses also `BossHealthBar`. 54 boss
  templates; their kill knowledge is assigned per scene placement.
- Area / dungeon: positions and radii from MapMarker placements; shroud is
  `EnvironmentSensor.fogType`; `MapMarker.dungeonId`, `isInBigDungeon`.
- Chest / loot: `LootInteractionEvent` (guest +8, host +0xc, lootAll +0x14, 8 knowledge ops
  +0x18). Any interaction: `InteractionAcceptedEvent`.
- Rewards observed: `XPGainedEvent` {player, amount, source} (Quest=3, Combat=4).
  `KnowledgeAnalyticsEvent` has a knowledge id but no player.
- [T] reading components inside the `EntityDiedEvent` callback (the game's own consumers
  read them later, so it should work).

## 4. Paying XP from a mod

- Game path (call sequence [T]): `FUN_1401b6340(out, deps, &player, &{QuestRewardResource*
  p, u32 n}, knowledgeId)` pays each entry's experienceValueId with the server quest factor,
  handles level-up, raises `XPGainedEvent` (Quest) and enqueues the knowledge. `deps` is
  `trigger_quest_rewards`' dependency block positioned on the player: +8 Experience, +0x38
  balancing, +0x58 attribute registry, +0x60 queue, +0x68 events. Inside a detour of
  0x1401b8130: `FUN_14065cb40(sys, deps, 0x70)`, iterate with `FUN_1406576e0` /
  `FUN_140654ab0`, then call it with knowledgeId 0 (ignored). The player must pass the
  system's `FUN_14015dc60 & 0x20` gate.
  - **At most 3 non-zero XP entries per call**: a fourth hits a fatal "SmallDynamicArray
    is out of elements" and kills the server.
  - Quest XP value ids work as currency, 5..3200 XP (1674984971=10, 2960520456=100,
    1422171779=1000; full list under `XPVALUE` in `quests_dump.txt`).
- Direct: `FUN_140195fa0(ExperienceComp, attrRegistry, amount, 0x1d7dd102)`, then reserve
  an `XPGainedEvent` with `FUN_1401b6220`.
- Via knowledge: pays only once; no vanilla Counter knowledge pays XP.

Granting knowledge [V]: `knowledge_enqueue(queue, entry16)`, entry `{u32 id; u8 type; pad;
u32 value; u32 target}`; target `{u8 1, 0, u16 player}` for one player, `{0, 0, u16 bit(player-1)}`
for several, 0 for world (`FUN_140994690` / `FUN_1409946b0`). Queue `{+8 u32 count, +0xc
entry[0x800]}`, applied and reset once per frame in `update_knowledge_system_server`.
Queue pointer `*(*(vm+0x30)+0xd8)` (as in native `triggerKnowledge`), capturable in the
core's getSelf hook. Reading knowledge: `K = *(X+8)` with X at deps+8 of
`update_world_knowledge_queries_server` (0x1401b8bb0).

## 5. Evaluating conditions (recipe unlocks), Dec 2026

Builds 26083076 and 27094742 (same layout; addresses of 27094742 in brackets). [V] from
the decompiles unless marked.

- Every requirement (`RecipeInfo.knowledgeRequirement` +0x50, journal, customization) is a
  `KnowledgeQueryData` (12 bytes): id +0, compareValue +4, operator +8 (GreaterThan,
  LessThan, Equals), type +9 (Extern: a query of the db by `queryId`; SimpleBool,
  SimpleCount, SimpleFlag: one knowledge value), isExplicitPlayerKnowledgeQuery +0xa.
- The query system Q evaluates the whole `GameKnowledgeQueryResourceDb` (Q+0x40; +4
  playerQueryStartIndex, +0x10 queries, 0x30 bytes each: +8 queryId, +0xc queryIndex,
  +0x18 actions of 0x24 bytes) into u16 per query index: world queries at Q+0x110 (count
  +0x118), player queries per player entity at `*(Q+0x160) + (player-1)*0x78` (count
  Q+0x168; +0 pairs, +8 count, +0x76 active). Low byte shared progression, high byte
  personal progression; bit 1 evaluated, bit 2 holds (after invertResult). At most 500
  dirty queries per frame: `FUN_140a25180(Q, K)` [0x140a42200] (world, from
  `world_knowledge_queries`), `FUN_140a1de00(Q, K, player)` [0x140a3ad50] (per player
  entity). The results go to the clients (`FUN_1407b5470`); the crafting menus show them [I].
- `FUN_140a1c6a0(out, ctx, personal)` [0x140a395f0] evaluates one query; a simple action
  looks up the definition (player `FUN_1409951f0`, world `FUN_140995320`, view
  `*(*(K+8)+0x10)`), player first when personal, and compares with
  `FUN_140a1ce20(out, K, def, data, player)` [0x140a39d70] (def +6: player knowledge).
- Recipes the assistants run (build 27094742): 473 per-player queries with optional player
  progression, 9 world queries, 43 simple world knowledge (Pickup flags), 20 without any.
- The personal toggle is `PlayerQuestProgressionMode.isInPersonalProgressionMode` on the
  player entity.

## Hook table

| Name | Feature | Address | Call | Entry signature | Conf | Risk |
|---|---|---|---|---|---|---|
| knowledge_enqueue | knowledge | 0x140998ed0 | `bool(queue*, entry16*)`: grant, or detour to observe | `4C 8B C1 B8 01 00 00 00 F0 0F C1 41 08` | high | low |
| knowledge_target_player | knowledge | 0x140994690 | `u32(u32 player)`, 0 = world | `85 C9 75 ?? 8B 05 ?? ?? ?? ?? C3 C6 44 24 08 01` | high | none |
| knowledge_target_players | knowledge | 0x1409946b0 | `u32({u32*,u64 n}*)` bitmask | `4C 8B 41 08 4D 85 C0 75 ?? 8B 05 ?? ?? ?? ??` | high | none |
| impact_trigger_knowledge | knowledge | 0x14018a0f0 | native triggerKnowledge (0x0f150d49); queue at ctx+0xd8 | `48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 57 48 83 EC 30 4D 8B 10` | high | low |
| knowledge_changed | knowledge | 0x140994de0 | `void(list*, u32 id, u64 val)`, real changes only; K+0x68 world, record+0x58 player | `40 53 48 83 EC 30 89 54 24 20 48 8B D9` | high | low |
| knowledge_apply_player | knowledge | 0x140999ca0 | `void(K*, xpOut*, entry*, u32 player)` | `48 89 5C 24 10 48 89 6C 24 20 56 57 41 56 48 83 EC 20 48 8B 41 08` | high | low |
| knowledge_apply_entry | knowledge | 0x1409959f0 | `void(K*, xpOut*, entry*)` | `40 53 55 56 57 41 57 48 83 EC 20 48 8B E9` | high | low |
| knowledge_apply_queue | knowledge | 0x140995bb0 | `void(K*, queue*, xpOut*)`, once per frame | `48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 57 48 83 EC 20 8B 42 08` | high | low |
| update_knowledge_system_server | knowledge | 0x1401b83e0 | ECS system `void(sys*)` | `48 89 5C 24 08 55 56 57 41 54 41 55 41 56 41 57 48 8D 6C 24 C0 48 81 EC 40 01 00 00 41 B8 88 00 00 00` | high | med |
| world_knowledge_queries | knowledge | 0x1401b8bb0 | ECS system; deps+8 = G38Knowledge -> K | `48 89 5C 24 08 57 48 83 EC 30 41 B8 10 00 00 00` | high | low |
| trigger_quest_rewards | quest_xp | 0x1401b8130 | ECS system; host for mod XP payouts | `40 55 56 41 55 48 8D 6C 24 D0 48 81 EC 30 01 00 00` | high | med |
| grant_quest_rewards | quest_xp | 0x1401b6340 | `out*(out, deps*, u32* player, rewards*, u32 kid)`; max 3 XP entries | `4C 89 44 24 18 48 89 4C 24 08 55 41 54 41 55 41 56 41 57` | high | med |
| experience_value | quest_xp | 0x14092d150 | `out*(out, balancing*, u32* valueId)`, amount at out+0x10 | not unique: 2nd call in grant_quest_rewards | high | none |
| add_experience | quest_xp | 0x140195fa0 | `void(Experience*, attrReg*, i32, 0x1d7dd102)` | long, see agent notes; or 21st call in 0x1401b83e0 | high | med |
| reserve_xp_event | quest_xp | 0x1401b6220 | `u8*(eventSys*)` -> XPGainedEvent payload | `48 89 5C 24 08 57 48 83 EC 20 48 8B F9 E8 ?? ?? ?? ?? 48 8B CF 0F B7 D8 E8 ?? ?? ?? ?? 44 0F B7 CB BA DB 71 51 5D` | high | low |
| system_deps / system_next / system_entity | ecs | 0x14065cb40 / 0x1406576e0 / 0x140654ab0 | resolve deps; iterate; current entity | `48 89 5C 24 10 55 56 57 41 54 41 55 41 56 41 57 48 83 EC 60` / `40 57 48 83 EC 20 4C 8B 01 48 8B FA` / `8B 41 08 4C 8B C2 85 C0 75 ?? 89 02 48 8B C2 C3 8D 50 FF 48 8B 01 48 03 D2 48 8B 88 28 08 00 00 8B 04 D1` | high | low |
| trigger_knowledge_on_kill | reference | 0x1401b7c30 | killer = ExperienceSource.lastHitPlayerId | `48 89 4C 24 08 55 56 41 55 41 57 48 8D AC 24 78 FF FF FF` | high | - |
| combat_experience_source | reference | 0x1400ed470 | kill XP; sets ExperienceSource | `48 89 4C 24 08 55 53 57 41 54 41 55 41 57 48 8D AC 24 F8 FE FF FF` | high | - |
| death / actor_basics | reference | 0x140085bf0 / 0x140072c40 | raise EntityDiedEvent | `40 55 56 48 8D 6C 24 E8 48 81 EC 18 01 00 00 41 B8 88 00 00 00` / `48 89 4C 24 08 55 56 48 8D AC 24 D8 FC FF FF` | high | - |
| trigger_knowledge_in_shape | reference | 0x1401b79e0 | range (POI) knowledge triggers | `40 55 41 54 48 8D 6C 24 F8 48 81 EC 08 01 00 00` | high | - |
| handle_knowledge_trigger_input | reference | 0x1401b68a0 | unvalidated client TriggerKnowledgeAction | `48 89 7C 24 18 55 48 8D 6C 24 A9 48 81 EC 90 00 00 00 41 B8 48 00 00 00` | high | could harden |
| knowledge_queries | knowledge | 0x140a25180 [0x140a42200] | world query update `void(Q*, K*)`, every frame; calls give the evaluator, lookups, comparison | `48 8B C4 53 41 54 48 81 EC 88 00 00 00 48 83 79 40 00 4C 8B E2 48 8B D9 0F 84 ?? ?? ?? ?? 48 89 78 E0` | high | low |

Open [T]: components in the EntityDied callback; server-written PlayerWaypoint on the
client; the XP payout detour and its `& 0x20` gate; player knowledge persistence;
`KnowledgeGained` (UI event) is never raised by server code with an immediate hash,
probably client-side [I].
