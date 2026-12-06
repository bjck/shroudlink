# Item / loot / rarity research (server build 26083076)

Legend: [V] verified in the decompiled binary or exported data, [I] inferred. No hook was
installed or tested on a running server.

Local files in `research/decomp_endgame/items/` (not in the repository): `raw/*.c` (about 55 current-build decompiles, every function named here and all
callers of give_items); `eml/loot_dump`, `eml/loot_dump2` (read-only exporters, run with
`--export` only, removed from `server/mods` afterwards); `emlout/loot.txt`,
`emlout/loot2.txt` (BalancingTable, LootableItemsResource, 4262 ItemInfos, 700 scene loot
settings, 365 perks); `tools/` (rf.py: reflection query with inherited fields, immfind.py,
callers.py, dispfind.py).

## 1. Item instance model

- A slot is only `ItemStack {id, count, pide}` (12 bytes) [V]. Gear (ItemInfo +0x5d8
  `HasPIDE`) stacks to 1 and owns a "PIDE" entity spawned from `ItemInfo.pidEntity`
  (+0x54c); templates `Base_Pide`, `Base_Pide_Durability`.
- PIDE components [V]:
  - `UsedItem` (0x0b02361d): item id.
  - `ItemState` (0x3a2fac75), replicated: +0 containedInSlotId, +8 itemId, +0xc
    baseDamageUi u16, +0xe stateMask, +0x10 itemRarityUi, +0x11 itemLevelUi u8.
  - `OwnerRelationship` (0xd7361788).
  - `Level` (0xe550da37): UInt32Attribute, server_only, saved; sub-value 0x724bf568 = level,
    0x638a979a = max level.
  - `PerkContainerNew` (0xe288d50c), replicated, saved: availablePerks u8, unlockedPerks u8.
  - `WeaponGemSlot` (0x84ba9b52): an ItemStack; the gem has its own PIDE and level.
  - `Durability` / `NetworkDurability`, `FuelPercentageInit`, `ColorPaletteItem` (tint).
  - `PerkContainer` (legacy, hidden): perkIds[5] + unlock flags. `PideRebalanced`
    (do_not_save) marks a PIDE as rebalanced this session.
- Rarity has no field of its own [V]: `availablePerks = rarity + 1`, capped at 5.
  `FUN_1401ac160` adds `PerkContainerNew` only if `ItemInfo.perkReferences[rarity]` is set.
- PIDE creation [V]: `FUN_1401ac160(out, rng[2], ItemInfo*, slot, invctx, req{+0 level u32,
  +4 set, +8 rarity, +9 set, +0xc data, +0x10 set})`. give_items (`FUN_1401ac790`) only
  queues a 0x34-byte change record at ctx+0xf0 (`FUN_1401acd80`); the commit
  `FUN_1401aa0a0` calls `FUN_1401ac160` for each gear item.
  - Level: a given level is clamped to `ItemInfo.itemLevelRange` (+0x674 min, +0x678 max);
    without one it is rolled uniformly in the range. Max sub-value = range.max. Items with
    range 0-0 take a given level unclamped.
  - Rarity: given, else `ItemInfo.rarity`, or with `generateRarity` the lowest enabled.
  - Weapons (category 2) get a gem slot with chance `gemSlotProbability[rarity]`:
    0 / 0.05 / 0.25 / 0.5 / 1.0.
- Stats:
  - [V] Per item type from ItemInfo: `damageSetup`, `armorSetup`, 5 fixed perks
    (`perkReferences` +0x608, `perkIds` +0x658).
  - [V] Global BalancingTable: itemLevelCap 55, powerCreepWeapon 0.15, epicWeaponBonus 1.6,
    perkPower 0.2 ("5 perks = 100% stronger"), armorSetup {offset 23, gradient 15}
    (armor = offset + gradient x level), rarityDurabilityMod.
  - [V] Per instance: level, available/unlocked perks, gem, durability.
  - [I] stats = type data x f(level) x unlocked perks x gem; the damage formula is not
    decompiled.
- Levels in data [V]: loot weapons 1-55 (340 items); armor and crafted gear fixed (5-5 ..
  45-45); gems 1-105; 15 armor "_Loot" pieces 30-55.
- Bounds:
  - [V] Rarity 0..4; nothing above Legendary (5 perk slots).
  - [V] Level ceilings: the range clamp at creation; the rebalancer `FUN_1401a7430` (once
    per PIDE per session: base = level - unlocked, clamp base to range, level = base +
    unlocked, max = base + available, so a level above the range is pulled back after a
    reload, [I] for every PIDE; each unlocked perk is +1 level); u8 fields (`itemLevelUi`,
    `PickupLootSlot.spawnItemLevel`, the compact record): 255 is the hard ceiling.
  - Persistent levels above 55 need an EML patch of `ItemInfo.itemLevelRange.maxLevel`
    (build-specific, <= 255), probably also `itemLevelCap` [I].
- Client [I]: `Level` is server_only; the client sees ItemState UI fields,
  `PerkContainerNew`, gem slot, durability, and evaluates perks and damage from its own
  ItemInfo data. Levels above 255 wrap in the UI.
- Compact record [V code, I purpose]: `FUN_1407a2bf0` rebuilds a PIDE from 0x38 bytes:
  +2 level u8, +5/+6 available/unlocked perks, +8 itemId, +0xc/+0x10 durability cur/max,
  +0x18/+0x1c fuel cur/max, +0x24 tint, +0x2c gem item id, +0x30 gem level u8. Probably the
  client-side character save: nothing a mod adds to a PIDE beyond these fields survives in
  a backpack across sessions. Items in world chests keep their full PIDE.

## 2. Loot roll pipeline [V]

- Containers: `FUN_1401a5dd0` (RandomLootContainer system) builds a request (+0 nodeId,
  +4 labels, +8/+0xa slotsMin/Max, +0xc probability, +0x10 players, +0x14 level from the
  container's Level attribute, +0x18 isSet, +0x20 rng) and calls `FUN_140167820` per
  container. `FUN_140166d60` builds the generator state (+0x3c0 level, +0x3c4 levelOffset,
  +0x3c8/+0x3cc offset range, +0x3ec 5 rarity weights from `globalRarityDropRates`
  40.59 / 27.35 / 17.06 / 9.71 / 5.29); `FUN_1401699e0` applies LootModifiers
  (Set/Add/Multiply). `FUN_1401659c0` fills the container: per slot `FUN_140944fe0` rolls
  rarity, `FUN_1401673b0` picks the item, `FUN_140166180` sets level = round(level + offset
  + random in range) with no upper clamp (u16); then give_items with level and rarity set,
  and the commit creates the PIDEs.
- Single items: `FUN_140167b80` rolls one item from the same generator state. Callers:
  `FUN_14019c4f0` (DefaultInventory entries with loot labels: enemy corpses via
  `TransformToLoot.defaultInventory`, crops), `FUN_1401a6630` (PickupLootSlot),
  `FUN_1400e7c90` (world pickups). Crafting (`FUN_1401519a0`) uses the rarity roll too,
  with level = range max.
- Data: all 700 scene loot settings have level mode None: item level comes from the world
  level map, rarity from the global rates.

## 3. Affixes

No per-instance stat rolls exist [V]: perks are fixed per item type, rarity only sets how
many of the 5 can be unlocked; the legacy `PerkContainer` is converted away by the
rebalancer. Substitutes, cheapest first:
1. Level plus rarity as the tier (native, replicated, survives the compact record).
2. Pre-socketed high-level gems as weapon "affixes" (gem id and level survive).
3. Buffs while equipped, tracked by the mod, keyed on fields that survive (item id, level,
   perks, tint, gem); PIDE ids change between sessions.
4. EML item clones with other perks (needs client data too: heavy).

## 4. Equip detection

- [V] `HandleEquipmentSlotChangedEvent` (0xfb52dfc7; +8 player, +0xc EquipmentSlot) is
  raised by the server in `FUN_1401b3020` (at 0x1401b32d8, after the inventory commit) and
  already reaches mods through game events. Not yet seen in a probe log.
- [V] `ChangeEquipmentEvent` (0xec1750c7) never appears in server code (client-only).
- State: diff the player's `Equipment` component (0x633bfbc9): +8 equipmentImpacts[11] of
  ItemImpact (72 bytes: `ItemInstanceInfo{slot, itemId, pide, mask}`, +0x18
  perkEntities[5], +0x2c perkIds[5], gem entities), indexed by `ImpactEquippedItems`.

## 5. Hook table

Signatures from mksig.py, unique in .text of build 26083076. Confidence is about the
function's role, risk about hooking it.

| Name | Feature | Address | What | Call | Entry signature | Conf | Risk |
|---|---|---|---|---|---|---|---|
| loot_gen_init | loot | 0x140166d60 | generator state: level, rarity weights, LootModifiers | (out, gen, lootSys, defaults, req) | `48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 57 41 56 41 57 48 83 EC 20 48 8B 7C 24 60` | high | low; post-hook `gen+0x3c0 += tier`, scale `gen+0x3ec[i]` |
| loot_slot | loot | 0x140166180 | one LootSlotInfo (+6 rarity, +8 level u16) | (LootSlotInfo*, u32* item, gen, {u8 r, u8 set}*) | `48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 57 41 54 41 55 41 56 41 57 48 83 EC 30 4D 8B 58 10` | high | low |
| rarity_roll | loot | 0x140944fe0 | weighted rarity pick | (out{r, ok}, rng[2], f32 w[5], u8* mask) | `48 89 5C 24 08 41 0F B6 01 4D 8B D0` | high | low; shared with crafting and default inventories; short signature |
| loot_fill | loot | 0x1401659c0 | fills a container through give_items | (out, invctx, candidates, u8* mask, req, gen) | `48 8B C4 4C 89 48 20 4C 89 40 18 48 89 50 10 48 89 48 08 55 53 56 57 41 54 41 55 41 56 41 57 48 8D 6C 24 98` | high | low; post-hook can add drops before the commit |
| loot_container | loot | 0x140167820 | per-container wrapper; slot counts req+8 / +0xa | (out, invctx, lootSys, defaults, req) | `40 55 56 41 54 41 57 48 8D AC 24 38 CC FF FF` | high | low |
| loot_single | loot | 0x140167b80 | one random item | (out, LootSlotInfo*, lootSys, defaults, req) | `40 55 53 57 41 55 41 57 48 8D AC 24 E0 CB FF FF` | high | low |
| loot_modifier | loot | 0x1401699e0 | applies one LootSettingsResource | (gen, settings*) | `48 89 5C 24 08 48 89 74 24 10 57 48 83 EC 30 48 8B FA 33 F6` | high | low |
| random_loot_system | loot | 0x1401a5dd0 | RandomLootContainer system | (world) | `40 55 41 54 41 56 48 8D AC 24 80 8A FF FF` | high | medium |
| default_inv_entry | loot | 0x14019c4f0 | one DefaultInventory entry (enemy drops) | (applyCtx, ItemStackInfoResource*) | `40 55 53 57 41 56 48 8D 6C 24 C1 48 81 EC E8 00 00 00` | high | low |
| default_inv_apply | loot | 0x140196020 | applies a DefaultInventory, then commits | (ctx*, ?, ?) | `40 55 53 48 8D AC 24 38 8C FF FF B8 C8 74 00 00 E8 ?? ?? ?? ?? 48 2B E0 41 0F 10 00 48 89 B4 24 E8 74 00 00` | medium | low |
| pickup_loot_slot | loot | 0x1401a6630 | PickupLootSlot system (level u8) | (world) | `40 55 41 54 41 56 41 57 48 8D AC 24 68 FE FF FF` | medium | medium |
| create_pide | items | 0x1401ac160 | PIDE: level clamp, rarity -> perk slots, gem slot | (out, rng, ItemInfo*, slot, invctx, req*) | `48 89 5C 24 20 55 57 41 54 41 55 41 56 48 8D AC 24 50 FF FF FF` | high | medium; entry hook may rewrite req |
| commit_inventory | items | 0x1401aa0a0 | applies change records | (invctx) | `40 55 53 41 55 48 8D AC 24 30 FC FF FF` | high | call, don't hook |
| pide_rebalance | items | 0x1401a7430 | clamps level to the range each session | (world) | `40 55 41 55 48 8D 6C 24 B1 48 81 EC F8 00 00 00` | high | high; be aware, don't hook |
| pide_from_record | items | 0x1407a2bf0 | PIDE from the compact record | (record*, owner, ItemInfo*, ctx*) | `40 55 57 41 57 48 8D AC 24 00 FE FF FF` | high (purpose [I]) | research only |
| inventory_events | game_events | 0x1401b3020 | raises HandleEquipmentSlotChanged, Pickup | (invctx) | `40 55 53 56 57 41 56 48 8D AC 24 F0 FE FF FF 48 81 EC 10 02 00 00 48 83 B9 D8 00 00 00 00` | high | no hook needed |
| give_items (existing) | items | 0x1401ac790 | level, rarity, data are `{value, set}` | in hooks.rs | - | high | - |

## 6. Recommended plan

1. Core: `items.rs` `give()` passes `{level,1}` and `{rarity,1}` and allows `HasPIDE` gear
   into non-player inventories (how the game's own loot creates gear): tier drops.
2. New `loot` feature: post-hook `loot_gen_init` (tier -> level offset, rarity weight
   multipliers) and `loot_fill` / `default_inv_entry` (extra drops before the commit);
   exposed to mods as a "loot roll" event.
3. EML: raise `itemLevelRange.maxLevel` (<= 255) on gear that should scale; otherwise the
   creation clamp and the rebalancer cap levels at vanilla.
4. Affixes: rarity, level and gems natively, plus optional buffs driven by
   `HandleEquipmentSlotChangedEvent` and the `Equipment` component.

Open (live tests): weapon damage past level 55; whether a server-only level-range patch
confuses the client; whether `HandleEquipmentSlotChangedEvent` fires on equipment-set
swaps; which code fills the `ItemState` UI fields.
