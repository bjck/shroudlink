ascension - the game past the level cap (shroudlink mod)
=========================================================
Level 50 is no longer the end. XP you earn at the level cap fills Ascension levels,
without end: the first come fast, then every level takes the same. Every Ascension level gives you Paragon points for the Paragon skill tree,
in four branches:

  Explorer  longer glides, more updrafts, softer falls (up to none at all), more time in
            the Shroud, faster swimming and more breath
  Survivor  mining, fishing, longer rest, reviving friends, better loot
  Defender  health, armour, regeneration, parrying, healing, and cheating death: a blow
            that would kill you leaves you at 30 % health, once every few minutes
  Fighter   weapon masteries, critical hits, cheaper spells, and an army of the dead:
            more skeletons that stay until slain and fight above your level (they go
            back to their graves when you lie in a bed, leave them far behind, or
            press "Send your servants away" in MODS > Ascension, Paragon)

Every 5 Ascension levels add an attribute point (Constitution, Spirit, Endurance, Strength,
Dexterity or Intelligence). Up to Ascension 100 the levels give Paragon points, enough for a little over half the
tree, so you choose a build, as in the game's own skill tree; past that the levels and
attribute points keep coming. The enemies stay as the game makes them.

Where to find it (press K for the MODS page):
  MODS > Ascension   attribute points, and your Paragon points to spend
  Paragon tab (P)    next to MODS: the Paragon skills as a tree on the game's SKILLS page
                     (another key: "paragon": "X" in shroudlink_keys.json next to the game)
  CHARACTER          at the level cap your Ascension level and its XP bar show where the
                     game showed "Level 50" (also in All Attributes...)

Attribute points can be taken back for free in MODS > Ascension. Paragon points come back
at a Flame altar: choose the Paragon tile below the game's Reskill. Like Reskill it costs
Runes, 1 per Paragon point, from your backpack or the chests of your base; take back one
rank at a time (Modify Skill Tree..., then F on a skill, as with Reskill) or all of them
(Refund all). Progress belongs to your Steam account and is kept by
the server in shroudlink_ascension.json (in singleplayer: next to the game). Back that file
up together with your savegame.

SETTINGS (for the server owner): stop the server, open shroudlink_ascension.json and change
the values under "settings", then start the server again (the server writes them on its
first save). The ones you will want:
  xp_multiplier     1.0   Ascension XP per game XP: 2.0 levels twice as fast, 100.0 almost
                          at once
  paragon_share     0.55  how much of the Paragon tree a player can buy: 1.0 is all of it
  paragon_last_level 100  the Ascension level that gives the last Paragon point: with 1
                          (and paragon_share 1.0) the whole tree comes at Ascension 1
  levels_per_attribute_point  5   Ascension levels per attribute point
The rest is explained in the mod's documentation (docs/ascension.md in the source).

EXPERIMENTAL: stamina, movement speed and Updraft boost are checked in game; the other
Paragon skills are marked "(experimental)" in game until they are.

REQUIRES the shroudlink core (shroudlink-core.zip) on the server, and every player needs
the shroudlink addon of the same version (shroudlink-client.zip): without it nothing is
counted. All three come from the same release; use the same version for all of them.

INSTALL ON A DEDICATED SERVER
1. Stop the server and copy its "savegame" folder somewhere safe.
2. Install the core once, as its README says (steam_api64.dll, see shroudlink-core.zip).
3. Unpack this zip into the server folder, the one with enshrouded_server.exe in it.
   ascension.dll must end up inside the shroudlink_mods folder.
4. Start the server. shroudlink.log should say "mod 'ascension' registered".

When you are done, the server folder looks like this:

  Enshrouded Dedicated Server\
    enshrouded_server.exe
    steam_api64.dll            <- the shroudlink core (from shroudlink-core.zip)
    steam_api64_o.dll          <- Steam's original, renamed
    shroudlink_mods\
      ascension.dll            <- from this zip
      chestsort.dll            (and any other mods you use)
    savegame\
    shroudlink_ascension.json  <- written by the mod: everyone's progress and settings

Every player puts dinput8.dll from shroudlink-client.zip next to enshrouded.exe:

  Enshrouded\                  (Steam: right-click Enshrouded > Manage > Browse local files)
    enshrouded.exe
    dinput8.dll                <- the shroudlink addon

INSTALL FOR SINGLEPLAYER
1. Install shroudlink-singleplayer.zip as its README says.
2. Copy ascension.dll from this zip into the shroudlink_mods folder next to enshrouded.exe.

  Enshrouded\
    enshrouded.exe
    dinput8.dll                <- from shroudlink-singleplayer.zip
    shroudlink_core.dll        <- from shroudlink-singleplayer.zip
    shroudlink_mods\
      ascension.dll            <- from this zip
      chestsort.dll            (and the other mods of the singleplayer zip)

Common mistakes: a folder "shroudlink_mods\shroudlink_mods\" (unpacked one level too deep),
or ascension.dll lying next to enshrouded_server.exe instead of inside shroudlink_mods.
Both mean the mod is not loaded.

UNINSTALL: remove ascension.dll from shroudlink_mods. The attribute points and Paragon
skills are gone until you put it back; nothing in your savegame changes.
