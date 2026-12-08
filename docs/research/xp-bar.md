# The level / XP displays (client 27093864)

Ascension in the game's own level displays at the cap: built as `ToClient::LevelBar`
(`mod/client/src/levelbar.rs`), seen working in game on 2026-12-08. RVAs from image base
0x7ff7b5310000.

## Source of the values

Both displays read a cache of the local player in the game state,
`state = *(*(*(GAME_UI)+0xd0))+0x38` (the same object as `state+0x2c50`):
`+0x740` u16 level, `+0x742` u16 experience, `+0x744` u16 experience required, `+0x748` u8
source of the last XP gain (HUD). A client update (chunk at RVA 0x2bbc30 of FUN 0x2bb320)
copies them from the player's `NetworkPlayerAttributes` (+0xb8 level, +0xa8 experience,
+0xaa required) every update. Read live: 50 / 244 / 11937.

Do not change the cache for everyone: enemy level colours (FUN 0xd5a6e0), the HUD
(0xc31290) and others (0xb3bb20, 0xba3420, 0xbb2440, 0xc0b810, 0xcfd0c0, 0xd94880,
0xdb2b80) read +0x740.

## Displays

- **CHARACTER page, right column** ("Level 50", thin bar): `xpWidget` FUN 0xd12580, `fn()`, only
  caller 0xd91a80. Text: `format("%s %u", loca(theme+0x1c0) "Level", &level)` (format
  0x11df7a0), style 0x111e4; bar `cur/req` via 0xdb25a0 and `xpBarWithBorder` 0xd118a0.
  Signature `48 8B C4 48 89 58 10 48 89 70 18 55 57 41 56 48 8D A8 A8 FD FF FF`.
- **Attributes screen, left column** (CHARACTER LEVEL, badge, "Experience Points",
  "244 / 11937"): `doAttributesSubmenu` FUN 0xb550b0, `fn()`, only caller 0xbfb300 (screen
  byte 0x12). Header loca(theme+0x1e0), badge `format("%u")` style 0x1236c, label
  loca(theme+0x1f0), `format("%d / %d")`. Signature
  `48 89 5C 24 20 55 56 57 41 54 41 55 41 56 41 57 48 8D AC 24 40 6E FD FF`.
- HUD XP popup: FUN 0xc31290 (`xpEntry` 0xd11a60), not covered by the plan below.

Text keys are FNV-1a32 of the 16-byte tags at those theme offsets (as
`station::reskill_key`): +0x1c0 0x4f965724 "Level", +0x1e0 0xad0825e0 "CHARACTER LEVEL",
+0x1f0 0x0ed6c766 "Experience Points", +0x5420 0xf6ba27e1 "All Attributes...".

## How it is done

Detour both builders: at the cap, save `state+0x740..0x746`, write the Ascension level,
XP and required XP, set a flag, call the original, restore. While the flag is set the
loca hook (`skilltree::loca_hook`) maps "Level" to "Ascension" and "CHARACTER LEVEL" to
"ASCENSION". The fields are u16: past 65535 the addon scales XP and required XP down
together (the bar stays right; the attributes screen's "%d / %d" then shows the scaled
numbers, from about Ascension 475). The bar animates, so it may slide once when the values switch.
