# Player level, XP, skills, attributes, enemy scaling (server build 26083076)

Legend: [V] verified in binary or game data, [I] inferred, [?] needs an in-game test.
Nothing was tested in game.

Local files in `research/decomp_endgame/stats/` (not in the repository): `decomp/*.c` (about 45 decompiles of every function named below);
`ecs_systems.txt` (653 named ECS systems with their update functions); `attribute_formulas.txt`
(every attribute's slots and decoded formula bytecode); `attribute_ids.txt` (hash id of every
attribute slot); `signatures.txt` (mksig output); `data/` (EML exports: BalancingTable,
AttributeContainer, 243 skill nodes, GameSettings presets, 608 enemy templates);
`stats_dump/`, `stats_dump2/` (the read-only exporters; run on a copy of the game folder).

## How every stat is stored [V]

- Level, Experience, Health, Strength, DamageMod … are attribute components, all
  `server_only`. Header: +0 rootId, +4 storageOffset u16, +6 flags (bit0 Initialized), +7
  count. Slot value at `comp + storageOffset + slot*4`.
- Slots and formulas are data: `Game38SharedResources.attributeContainer`, bytecode (Load,
  Add, Clamp, ScaleToNewMax …).
- Lookup `FUN_140986f90(out, attrId, registry)` [V, in the running server]: 32-byte entry,
  +0 root id, +4 slot id, +8 value type (u32 0x32940bec, s32 0x9859f31e, float 0xe89f7410),
  +0xc slot index (u16), +0x10 name pointer, +0x18 name length. Registry
  (`impact::AttributeRegistry`): impact program context `ctx+0xd0`. No pointer path from
  the core's world context (two levels searched); `*(world+0x1d8)+0x240` is not in the
  binary. The game passes it to lookups from startup, also without players: the core
  detours the lookup and remembers it.
- Typed recalc after a write: `FUN_1400a7c80` (u32), `FUN_14004f140` (s32), `FUN_140111620`
  (float). The u32 and s32 ones are byte-identical except for the evaluator they call
  (`FUN_140061230` / `FUN_14003a550`). Setters: `FUN_140197fa0(comp, registry, u32 val,
  attrId)` (set + u32 recalc), `FUN_140195fa0` (add), `FUN_140111ef0(comp, registry, f32,
  attrId)` (set + float recalc); there is no s32 setter. The
  `setAttribute` native's worker `FUN_140185a40(out, attrId, entity, typedVar, vm)` works for
  every type.
- Only Level and Experience are `savegame_relevant`; Health, Strength … are `do_not_save`
  and rebuilt at spawn.
- Client sees `NetworkPlayerAttributes` (mostly u16; `baseAttributes` u8), `NetworkLevel`
  (u16), `PlayerSkillsUi`.

## 1. Level and XP [V]

- Level (0xe550da37): [0] Level, [1] Level_Max, `clamp(Level, 0, Level_Max)`. Experience
  (0xa446f23f): [0] Experience, [1] Experiance_Gain (sic), [2] Experience_Required.
- BalancingTable: `playerLevelCap` (+0x10) = 50, `playerLevelMax` = 100 (normaliser only),
  `skillPointsPerLevel` = 2. `FUN_140936580(rules)` returns the cap (rules+0x20
  BalancingTable, rules+0x90 GameSettings).
- `FUN_140934910(level, rules)`: XP to leave a level. Levels 1-5 table 1000 / 2023 / 3046 /
  4069 / 5092; above `round((50 + 150*L/100) * 50 * 1.5 + 2562)` (L49 = 11825, L60 = 13062).
  Works for any level. Total 1 -> 50 about 429k.
- Sources add to `Experiance_Gain` and emit `XPGainedEvent{player, amount, source}`: combat
  `FUN_1400ed470` (formula `FUN_14092d290`: xpSeed x xpMod x level-difference factor clamped
  0.1-1.9 x group damper x experienceCombatFactor), mining `FUN_140227af0`, knowledge
  `FUN_1401b6340` / `FUN_1401b6220` / `FUN_1401b83e0`.
- `player_level` system `FUN_1400cfc80`, every frame: below the cap adds Gain, levels once
  per frame while `Experience >= Required`, recomputes Required, emits `LevelUpEvent`. **At
  the cap it zeroes Gain: overflow XP is discarded.**
- Spawn `FUN_1407a02b0` builds the player from the client's character save; sets
  `Level_Max = cap (50)` before Level, Experience, skills, so a saved level above 50 is
  clamped.
- Admin `FUN_1400b82c0` handles `AdminSetCharacterLevel{ver, target, u8 level}`.
- Paragon: count `XPGainedEvent` amounts of players at the cap (needs a Game call to read
  an attribute). Fallback: pre-hook `player_level` and take the Gain slot. Do not raise the
  real cap: client BalancingTable, NPA u16, `update_player_level_stats` `FUN_14010b330` feeds
  max/median player level into world scaling, and spawn resets `Level_Max` to 50.

## 2. Skills [V]

- 243 nodes; every node at max level costs 675 points. Available at the cap: 2 x 49 = 98
  from levels + 114 from 78 knowledge unlocks (`GameKnowledgeResource.skillPoints`) = 212.
  The whole tree needs +463. The 59 Attribute nodes each give +1 to one `X_Base`.
- Points are derived, never stored: available = `FUN_1400a6b30(out, knowledge, rules, level,
  player)` = knowledge points + 2 x (level - 1), at out+8; spent = `FUN_140918410`.
- `UnlockedSkillNodes` (2316 B, savegame_relevant, server_only, no_network):
  knownSkillNodes[256] +4, activeSkillImpacts +0x404, unlockLevel +0x804. The client gets
  `PlayerSkillsUi` (unlock masks), rebuilt by `FUN_1409236b0`.
- `player_skilltree` `FUN_1400d0810` handles `UnlockSkillAction` -> `FUN_1400b7e70(ctx,
  skillId)`: links `FUN_140915ab0`, `avail >= cost + spent` (free-skills cheat
  `FUN_14092f910` returns 0), unlock `FUN_140915fb0(nodeId, nodes, 1 add / 0 remove, tree)`.
- **Spawn check `FUN_1400dc0e0`: if spent > available, all skills are reset for free**
  (`FUN_1400b5cb0(ctx, 0)`).
- Mod options: post-hook `FUN_1400a6b30` to add bonus points (the only source of available
  points; unlocking and the spawn check honour it; the bonus must be there on every join or
  the tree is reset). Direct unlock: `FUN_140915fb0` then `FUN_1409236b0`.
- [?] The client has byte-identical copies of `FUN_1400a6b30` and `FUN_1400b7e70`: its
  skill UI may refuse to send an unlock when its own count is zero. If so, spend extra points
  through a mod UI that unlocks on the server.

## 3. Attributes and derived stats [V]

- Str/Int/Dex: [0] total, [1] X_Base, [2] X_Flame_Base. **End/Con/Spirit: [1] Flame_Base,
  [2] Base** (other order). Total = Base + Flame_Base.
- `X_Base`: only impacts (skill nodes; natives `applyAttributeValue` `FUN_140177240`,
  `revertApplyAttributeValue` `FUN_140185300`). `X_Flame_Base`: rewritten every tick by
  `server_progress_scaling` `FUN_1400d7ad0` from the flame level. `Health_Max_Base`:
  rewritten every tick by `health_max_scaling` `FUN_1400538e0` as `(100 + Con x 50) x
  playerHealthFactor` (`FUN_140915620`); mana 20 and stamina 10 per point likewise.
  `*_Max_Adder`, DamageMod Multiplier/Adder: buff and impact territory.
- Mod writes: `X_Base += N` (s32, recalc), re-applied after each spawn; `*_Max_Adder`;
  `DamageMod_Adder` (float).
- Combat is server-authoritative; the client displays NPA values [I].
- Write paths: (a) from the core's getSelf hook (as buffs.rs), call `FUN_140185a40`;
  registry `*(vm+0x30)+0xd0`; typed-value hashes u32 0x32940bec, s32 0x9859f31e, float
  0xe89f7410. (b) Directly via `components::of` plus typed recalc; [?] whether the core's
  `Ctx` carries the registry at +0xd0.
- Permanent buffs via applyBuff are limited to existing buff types and fixed values.

## 4. Enemy difficulty [V]

- Enemy level = its Level attribute (`Level_Max` 105; bosses 100/110), set at spawn by
  `copy_parent_level` `FUN_1400ee8b0` or `override_level` `FUN_1400557a0`;
  `FUN_1400886a0` mirrors it to `NetworkLevel`.
- `enemy_scaling` `FUN_14012b320`, every 5 s per enemy, skips unless player count or Level
  changed: `DamageMod_Multiplier = FUN_14092cbc0(rules, kind) x (1 + (n-1) x
  damageScaling)` (enemyDamageFactor +0x58, bossDamageFactor +0x68); `Health_Max_Base =
  FUN_14092c3d0(rules, Level, healthScaleFactor x playerCountScale, kind)`, about `10(1+0.15L)
  x 1.08 x (1+0.01L)^4 x 1.6 x (5+L/20) x enemyHealthFactor x factor` (4.3k at L45, 52k at
  L105); current health keeps its percentage; stamina `FUN_14092c6c0`.
- Enemy damage follows Level: native `getWeaponBaseDamage` `FUN_140182b70` reads the
  attacker's Level -> `FUN_140929150` = 10 + 1.5L.
- json `gameSettings` read by `FUN_1405335b0`, applied only with preset `Custom`
  (enemyDamage 0.25-2.5, enemyHealth 0.25-4).
- Best tier knob: write the enemy's Level (and `Level_Max` above 105) with the u32 path:
  health rescales within 5 s, damage immediately, combat XP rises (max x1.9), client shows the
  level. Per area: `entities_near` with EnemyScaling (0x49277fc2).
- Global alternative: post-hook `FUN_14092c3d0` / `FUN_14092cbc0` (only called from
  `enemy_scaling`, no entity argument, effective on rescale only).

## 5. Persistence

- [V] `server/savegame` holds only `world0.ksd`. The character travels in
  `CharacterSaveGameMessage` (`characterSetup` + `ECSCharacterSaveGameData`, chunked buffer
  0x2cc of savegame_relevant components); the client stores it and sends it on join;
  `FUN_1407a02b0` rebuilds the player.
- [I] Server writes to Level, Experience, skills end up in the client's next save, but every
  server re-clamps Level and resets an over-spent tree at spawn.
- Keep paragon, bonus points and tiers in a server-side mod store keyed by account +
  character id (`characterId` field not located).

## Hook table

"call n of F" = n-th call target in F (`call_targets`). Full signatures in `signatures.txt`.

| Name | Feature | Address | Signature / how to find | What | Conf | Risk |
|---|---|---|---|---|---|---|
| player_level | progression | 0x1400cfc80 | `48 89 4C 24 08 55 53 48 8D AC 24 E8 FE FF FF` | system; levels up, discards XP over cap | high | low |
| xp_required | progression | 0x140934910 | `4C 8B 4A 20 44 8B D1 4D 85 C9 75 ??` or call 23 of player_level | u32(u32 level, rules*) | high | low |
| level_cap | progression | 0x140936580 | call 11 of player_level | u32(rules*) | high | don't detour |
| combat_xp | progression | 0x14092d290 | `4C 8B 54 24 28 0F 28 E2 4D 8B 42 20` | i64(playerLvl, {lvl, valid}*, f32 xpMod, group, rules*) | high | low |
| combat_experience_source | progression | 0x1400ed470 | `48 89 4C 24 08 55 53 57 41 54 41 55 41 57 48 8D AC 24 F8 FE FF FF` | system; emits XPGainedEvent | high | low |
| skill_points | skills | 0x1400a6b30 | `48 89 5C 24 08 48 89 74 24 10 57 48 83 EC 30 41 8B F9` | out*(out{u8 err; u32; u32 pts}*, knowledge*, rules*, u32 lvl, u32 player); post-hook bonus | high | medium (tree reset if bonus missing at spawn) |
| unlock_skill | skills | 0x1400b7e70 | `48 89 5C 24 20 56 57 41 56 48 83 EC 50 48 8B B9 D0 00 00 00` | bool(skillctx*, u32 skillId) | high | low |
| skill_set_level | skills | 0x140915fb0 | `48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 57 41 54 41 55 41 56 41 57 48 83 EC 30 4C 8B F2` | bool(nodeId, UnlockedSkillNodes*, u8 add, tree*) | med-high | medium |
| skills_ui_sync | skills | 0x1409236b0 | `48 89 5C 24 08 4C 89 44 24 18 48 89 54 24 10 55 56 57 41 54 41 55 41 56 41 57 48 83 EC 40` | bool(PlayerSkillsUi*, nodes*, tree*) | medium | low |
| skills_validate | skills | 0x1400dc0e0 | `48 89 5C 24 08 48 89 6C 24 18 48 89 74 24 20 57 41 56 41 57 48 83 EC 50 48 8B AA D0 00 00 00` | spawn check; out[8] = valid | high | low |
| skills_reset | skills | 0x1400b5cb0 | `48 89 5C 24 10 48 89 6C 24 18 56 57 41 56 48 83 EC 30 4C 8D B1 D0 00 00 00` | void(skillctx*, bool withCost) | high | low |
| player_skilltree | skills | 0x1400d0810 | `48 89 74 24 18 55 48 8D 6C 24 A0 48 81 EC 60 01 00 00` | system; UnlockSkillAction | high | low |
| attr_lookup | attributes | 0x140986f90 | `89 54 24 10 53 48 83 EC 20 48 8B D9 48 8D 54 24 38 49 8D 48 68` | out*(out, attrId, registry*) | high | call only (hot) |
| attr_set_u32 | attributes | 0x140197fa0 | signatures.txt | void(comp*, registry*, u32 val, attrId) | high | call only |
| attr_recalc_u32 / s32 / f32 | attributes | 0x1400a7c80 / 0x14004f140 / 0x140111620 | not unique: call 14 of player_level / call 8 of override_level / call 32 of enemy_scaling | void(comp*, registry*) | high | call only |
| impact_set_attribute | attributes | 0x140185a40 | from setAttribute native 0x140185940 | out*(out, attrId, entity, ImpactVariable*, vm*) | high | from getSelf only |
| health_max_scaling | attributes | 0x1400538e0 | signatures.txt | system; Health_Max_Base every tick | high | don't fight it |
| server_progress_scaling | attributes | 0x1400d7ad0 | `48 89 4C 24 08 55 53 56 48 8D AC 24 00 FF FF FF` | system; *_Flame_Base every tick | high | - |
| enemy_scaling | enemies | 0x14012b320 | `48 89 4C 24 08 55 56 48 8D AC 24 28 FE FF FF` | system | high | low |
| enemy_health_for_level | enemies | 0x14092c3d0 | `48 83 EC 18 4C 8B 41 20 0F 29 34 24` (call 34 of enemy_scaling) | u32(rules*, level, f32 factor, u8 kind) | high | low |
| enemy_damage_factor | enemies | 0x14092cbc0 | `4C 8B 81 90 00 00 00 0F B6 CA 83 E9 01` (call 28 of enemy_scaling) | f32(rules*, u8 kind) | high | low |
| weapon_base_damage | enemies | 0x140929150 | `48 8B 41 20 48 85 C0 75 ?? B8 01 00 00 00 C3 8B 08` | u32(rules*, level) | high | medium (probably shared with player weapons) |
| impact_get_weapon_base_damage | enemies | 0x140182b70 | `48 8B C4 53 41 54 41 55 41 57 48 83 EC 58` | native; reads attacker's Level | high | low |
| copy_parent_level / override_level | enemies | 0x1400ee8b0 / 0x1400557a0 | `40 56 48 81 EC A0 00 00 00 41 B8 40 00 00 00` / `40 55 48 81 EC A0 00 00 00 41 B8 48 00 00 00` | systems; enemy level at spawn | high | low |
| spawn_player | persistence | 0x1407a02b0 | `4C 89 44 24 18 48 89 4C 24 08 55 53 56 57 41 54 41 55 41 56 48 8D AC 24 70 9C FF FF` | player from character save | high | medium |
| admin_player | persistence | 0x1400b82c0 | `48 89 4C 24 08 55 41 54 48 8D AC 24 18 E9 FF FF` | admin actions incl. set level | high | low |

Open: client skill UI with extra points;
`characterId` location; whether `XPGainedEvent` from every source reaches game_events.
