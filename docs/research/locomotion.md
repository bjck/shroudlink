# Player movement: jumps, glider, updraft (2026-11-01)

Goal: mod-granted movement abilities (Paragon "Updraft boost": +2 updrafts per glide; a
triple jump), as a generic addon building block (`ToClient::Movement`), not Paragon code.
Client dump 2026-11-01 (base 0x7ff7edb20000). [V] = verified live, [S] = static reading.

## Extra updrafts: how it works [V, 2026-11-03, client 26404966 / server 26404334]

Working in game (local dedicated server): `chestsort_common::movement::updraft_rule`, run
by the addon (`client/src/movement.rs`) and the core (`server/src/movement.rs`, feature
"movement", HostApi v10 `set_movement`) right before every glider system run. One updraft
per glide is held by three things, and an extra updraft has to give back all three:

1. `DynamicLocomotion.flags` bit 6 IsUpdraftDepleted. Given back on **release** (gliding,
   flag set, Jump up): while clear, the updraft charges by itself; clearing it at a press
   releases an empty charge.
2. The actor's ability CanJump (`actor::AbilityFlag` 9): the glider's updraft code checks
   it first (`FUN_..21bb70(actor, 9)`). While a sequence plays
   (`currentAction.playbackContext.state` +0x1b1 bit 0) the mask is
   `currentAction.playbackContext.abilityMask` (+0xbc8), else `currentAbilityMask`
   (+0xc00). The updraft sequence leaves the glide without CanJump.
3. The action opportunity: the glider plays nothing itself, it triggers Jump (10) through
   the actor's follow-ups. `Movement_Tool_HangGlider_Start` runs `SetActionOportunity` at
   0.3 s (Jump, required skill = Updraft, follow-up `Movement_Tool_HangGlider_Updraft_Skill`
   56f35356-…, cost impact a24505f6-…) into `currentAction.playbackContext.followUps` (+0x1d8,
   6 × `actor::FollowUp` 0x1a8). The updraft sequence sets none. The rule copies the slot
   before the first updraft and writes it back into a free slot.

The count of given-back updrafts lives in unused bits 12-14 of the flags (restored with
the simulated state on rollback); the rule is a level, so replays decide the same.

**The server simulates the player too, and decides.** `FUN_1400c8c40` is the same glider
system. The player's `Locomotion` component (hash 0x410db2d6) is stored as the 456-byte
`DynamicLocomotion`, `Actor` (0x009e8b34) has the `BaseActor` fields at the same offsets,
input is `PlayerInput` +0x3b0 `fromClient.digitalInput`. Client-only fixes were undone
every frame by the server's state ("between runs 0x1000 -> 0x0040"). In the working test
only the server logged the opportunity restore: the client follows the server.

Costs that bit: `VirtualQuery` takes ~8 ms in this game (checking per glider run: 1 fps;
the addon checks addresses on a thread). In singleplayer/hosting the process simulates the
player twice (two inputs, two locomotions): the addon steps back there; untested.

## Components [V: reflection data, research/client/reflection_data.json]

- `keen::ecs::DynamicLocomotion` (456 bytes; on the server it is the player's `Locomotion`
  component, see above):
  +0x59 `state` (`LocomotionState`: 0 Walking, 2 Falling, 3 Flying, 4 HangGliding,
  5 HookPulling, ...), +0x5a `previousState`, +0xa0 `lastStateSwitchTime`, +0xb8
  `lastJumpTime` (keen::Time, ns), +0xf8 `flags` (`LocomotionMask` u16; bit 6
  IsUpdraftDepleted, bit 7 WantsToMove, bit 1 Sprinting), +0x154 `jumpType`
  (`actor::JumpType`: 1 Default, 2 DoubleDefault, 5 Sprint, 8 Glider, 17 Airwolf ...),
  +0x155 `jumpCount` u8.
- `keen::ecs::BaseActor` (3104 bytes): +0 `currentAction` (`actor::ActionSequence`), +0xbf8
  `currentState` (`actor::StateMask` u64, bits = `actor::StateFlag`: 0 Grounded, 1 Jumping,
  32 Falling, 37 HangGliding, 52 WantsToMove, 58 IsSequenceTriggerInputActive ...), +0xc00
  `currentAbilityMask`. `FUN_7ff7edd3aaa0(actor, flag)` tests a state flag (with overrides
  +0xbd0 on / +0xbd8 off while +0x1b1 bit 0). It sits next to the player's locomotion.
- `keen::ecs::PlayerInput` (1472 bytes): +0x8 `fromClient` (`ClientPlayerInputData`; +0x3a8
  `digitalInput` u64). `FUN_7ff7ede9f720(out, action, input, ..)` returns an input action's
  state (20 bytes, all zero = not pressed); the action ids are a table of their own
  (0x16 is the glider/jump press in the glider system, not `GameplayAction` 0x16).
- There is no updraft counter: one updraft per glide, then IsUpdraftDepleted.
- The double jump is an ability item granted by the skill: `Ability_DoubleJump` (item
  3701318086, with `Ability_SprintJump`, `Ability_MountainGoatingJump`, ...); its action
  sequences decide when space jumps in the air. There is no updraft ability item.

## Code [S unless marked]

- Jump system `FUN_7ff7edd86930`: when a sequence event `0x75dd70a9` fires, it calls the
  take-off `FUN_7ff7edf3b830(actor, locomotion, ..)` (jumpCount += 1, jumpType set, actor
  state Jumping set: `or [actor+0xbf8], 2`). [V: first argument = BaseActor, second = the
  locomotion; the locomotion moves when the entity changes archetype.]
- Glider system `FUN_7ff7eddf7990` (runs 0-3 times per frame [V], a fixed-tick
  simulation): per entity
  - `FUN_7ff7edde54c0`: turns jumpCount into animation tags ("jumped" if != 0, "double
    jumped" if > 1) for the action sequences.
  - glider request (+0x2f9a, `input(0x16)` while the actor may trigger the glider):
    `FUN_7ff7edde7650` opens the glider no earlier than these delays
    (`FUN_7ff7edf3d570` = may start, `FUN_7ff7edf3d490` = start at):

    | actor state | may start | start at |
    |---|---|---|
    | Jumping, jumpCount <= 1 | lastJumpTime | lastJumpTime + 0.3 s |
    | Jumping, jumpCount > 1 | lastJumpTime + 0.25 s | lastJumpTime + 0.6 s |
    | Falling | lastStateSwitchTime | + 0.2 s |

    These are glider delays, not the air jump check.
  - updraft (+0x2db6): while the actor is HangGliding (flag 37), the input `0x16` is
    pressed and IsUpdraftDepleted is clear, the updraft sequence starts
    (`FUN_7ff7edd36170`) and the flag is set (`or word [loco+0xf8], 0x40`, the only
    writer of the bit in the code).

## What did not work [V]

- Writing the locomotion from the addon's frame tick: the systems run on worker threads and
  the next run overwrites it (jumpCount back within ~20 ms).
- Clearing IsUpdraftDepleted while the press is still active: the game starts a new updraft
  charge every run (mana spent, "charges instantly", the HUD icon pulses), so all extra
  updrafts are gone within ~100 ms. The input query reports the press only once, so "space
  released" can not be read from it; per-run state is unreliable because of the 0-3 runs
  per frame.
- jumpCount 1 / jumpType Default / lastJumpTime moved, written before the glider system:
  a third press still opens the glider (except once, 0.39 s after the double jump, while
  the actor was still Jumping). The air jump is decided by the sequence system (the
  `Ability_DoubleJump` sequence's conditions), not by the counters above.
- Hardware write breakpoints (debug registers) never fire: the game's protection seems to
  clear them.

## Open

- Triple jump: probably the same three parts (an action opportunity for Jump from the
  double jump's sequence, CanJump, jumpCount). Look at the `Ability_DoubleJump` sequences
  with `research/scripts/assets.py` first.
- How the input `0x16` encodes press / hold / release (the 20-byte state).
