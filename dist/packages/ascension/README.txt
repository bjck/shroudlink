ascension - the game past the level cap (shroudlink mod)
=========================================================
Level 50 is no longer the end. XP you earn at the level cap fills Ascension levels,
without end. Every Ascension level gives you a Paragon point for the Paragon skill tree,
in four branches:

  Explorer  longer glides, more updrafts, softer falls (up to none at all), more time in
            the Shroud, faster swimming and more breath
  Survivor  mining, fishing, longer rest, reviving friends, better loot
  Defender  health, armour, regeneration, parrying, healing, and cheating death: a blow
            that would kill you leaves you at 30 % health, once every few minutes
  Fighter   weapon masteries, critical hits, cheaper spells, and an army of the dead:
            more skeletons that stay until slain and fight above your level

Every 5 Ascension levels add an attribute point (Constitution, Spirit, Endurance, Strength,
Dexterity or Intelligence) and open the next Torment level. At Ascension 100 you can fill
about half the Paragon tree and reach Torment 20; past that the levels keep coming.

Torment is the difficulty you pick. From Torment 1 the hostile enemies around you are at
least level 50, and stronger with every level: Torment 20 enemies have ten times the
health and hit twice as hard. Your weapons grow with them (three and a half times the
damage at Torment 20), so kills take longer but stay possible, and your Paragon skills
make up the rest. Loot gets better rarity (better drops, not more of them), and you earn
Ascension XP faster. Torment 0 is the game as it is; pick any level you have opened, at
any time, in the Torment tab.

Where to find it (press K for the MODS page):
  MODS > Ascension   tabs for attribute points, the Paragon skills and Torment
  Paragon tab (P)    next to MODS: the Paragon skills as a tree on the game's SKILLS page
                     (another key: "paragon": "X" in shroudlink_keys.json next to the game)

Attribute points can be taken back for free in MODS > Ascension. Paragon points come back
at a Flame altar: choose the Paragon tile below the game's Reskill. Like Reskill it costs
Runes, 1 per Paragon point, from your backpack or the chests of your base; take back one
rank at a time (Modify Skill Tree..., then F on a skill, as with Reskill) or all of them
(Refund all). Progress belongs to your Steam account and is kept by
the server in shroudlink_ascension.json (in singleplayer: next to the game). Back that file
up together with your savegame.

EXPERIMENTAL: stamina, movement speed and Updraft boost are checked in game; the other
Paragon skills are marked "(experimental)" in game until they are.

REQUIRES the shroudlink core (shroudlink-core.zip), and every player needs the shroudlink
addon of the same version (shroudlink-client.zip): without it nothing is counted.

INSTALL: unpack this zip into the server folder (where enshrouded_server.exe is), so that
ascension.dll lands in shroudlink_mods. In singleplayer, put ascension.dll into the
shroudlink_mods folder next to enshrouded.exe. To switch it off, remove ascension.dll: the
attribute points and Paragon skills are gone until you put it back; nothing in your
savegame changes.
