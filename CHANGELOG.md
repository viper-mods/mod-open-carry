# Changelog

## v0.1.8-beta.2

- **Fixed: Cops instantly canceling when luring police with explosives (or committing 1-star crimes while carrying a slung rifle on the back) (reported by Sean Diaz Tech).**
  - Removed the `clear_one_star_spike` (`me.clear_wanted_level()`) call completely: Open Carry now prevents peaceful open-carry panic/911 reports purely via `ignored_by_police` + `ignored_by_everyone` + civilian flee-calming and **never** wipes an existing wanted level or `CWantedIncident` once police are alerted or another mod (such as Police Response Time) restores a held wanted level.
  - Added active GTA VI law-incident detection across all 3 regional `CWantedComp` slots (`LAW::_GET_WANTED_INCIDENT_FOR_PED`) plus sub-star wanted-points rise detection (`CWantedComp + 0x5F28`), keeping Open Carry in **Hostile (Law Investigation)** for the full duration of any police investigation/dispatch even while stars are `0`.
  - Excluded throwables (`WEAPON_GROUP_THROWN`: grenades, sticky bombs/C4, proximity mines, molotovs, pipe bombs) and heavy explosive launchers (`WEAPON_GROUP_HEAVY`) from peaceful carry (`Standby (Explosive in hand)` — never falls back to `On back`), and added ammo-drop planted-explosive tracking (2-minute armed window until detonation + cooldown) so remote C4 / proximity mine lures trigger normal law on frame 0.
  - Moved explosion detection (`250 m` radius) and `just_pressed`/`just_released` combat control checks into the fast per-frame tick so brief detonations and quick taps are never missed between 50 ms scans.
  - Fixed external flag ownership hygiene: if another mod (such as Police Response Time or Trainer Never Wanted) already owns `ignored_by_police` or `ignored_by_everyone`, Open Carry no longer hijacks ownership or clears that mod's flag.

## v0.1.8-beta.1

- Added **Slung Long Guns**, enabled by default. On foot, a visible rifle, shotgun, sniper rifle or machine gun in a non-hand equipment slot receives the same peaceful protection as a drawn weapon. The game exposes slot and entity visibility, so back placement is approximate.
- The menu distinguishes **In hand**, **On back** and **Standby**. The log records changes of carry, protection and reason, including the detected slot.
- Kept the combat cooldown and vehicle restrictions. An empty-handed attack while carrying on the back immediately releases protection. A one-star report can only be cleared during continuous peaceful carry with police protection already active. No wanted-level cap or transition clears.

## v0.1.7
- Stable release of v0.1.7-beta.3 (tester-confirmed: wanted stars and police investigations stay intact alongside Open Carry / Police Response Time). No code changes from v0.1.7-beta.3.

## v0.1.7-beta.3

- **Fixed: Open Carry suppressing real wanted levels ("no stars at all") and aborting active police investigations (reported by Sean Diaz Tech).**
  - Removed the per-frame `max_wanted_level = 0` clamp introduced in `v0.1.7-beta.1`/`.2` — real crimes (grenades, explosions, carjacking, murder, 2+ star crimes) now always raise wanted stars normally in GTA VI.
  - Removed the `me.clear_wanted_level()` call when transitioning back to Peaceful at 0 stars, which previously executed `WANTED_SET_LEVEL(ped, 0, 1, 1, 1)` and destroyed active `CWantedIncident` investigations and search areas.
  - Scoped peaceful open-carry flags (`ignored_by_police`, `ignored_by_everyone`, and 1-star open-carry spike clearing) strictly to when the player is **actually open-carrying on foot (`armed && !in_vehicle`)**; while unarmed or inside a vehicle, Open Carry immediately enters **Standby (Normal Law)** and releases all flags on frame 0.
  - Expanded explosion hostility detection radius from `35 m` to `120 m` and added frame-0 detection for throwable, detonate, melee, and vehicle-attack controls (`INPUT_THROW_GRENADE`, `INPUT_DETONATE`, `INPUT_MELEE_ATTACK_*`, `INPUT_VEH_ATTACK*`).

## v0.1.7-beta.2

- **Fixed: 100% crash on load (`0xc0000005` at game RVA `0x1c03384`, read `NULL + 0x248`).**
  - Removed raw `call_by_hash` calls to `PLAYER::PLAYER_ID` (which dereferences `scrThread` TLS on VIper's home thread where no script thread is active) as well as unverified `PLAYER::SET_POLICE_IGNORE_PLAYER`, `PLAYER::SET_DISPATCH_COPS_FOR_PLAYER`, and `EVENT::SUPPRESS_*_NEXT_FRAME` script natives.
  - Uses exclusively VIper's verified, `scrThread`-free typed SDK APIs (`g.set_max_wanted_level(0)`, continuously re-asserted `me.set_ignored_by_police(true)` / `me.set_ignored_by_everyone(true)`, and `me.clear_wanted_level()`), guarded by live `CWantedComp` readiness (`me.ignored_by_police().is_ok()`), plus a 1 ms fast tick for frame-0 hostility restoration and `max_wanted_level` clamping.

## v0.1.7-beta.1

- **Fixed: cops tagging/busting the player for open-carrying weapons.**
  - Clamps `max_wanted_level` to `0` while peaceful (blocking `edx != 0` unignorable crime flags and APB/recognition spikes that bypass `CWantedComp + 0x14` bit `0x20`), restoring the previous max wanted level (`6`) on the exact frame of any hostile action, toggle-off, or unload.
  - Continuously re-asserts `ignored_by_police`, `ignored_by_everyone`, `PLAYER::SET_POLICE_IGNORE_PLAYER(pid, true)`, and `PLAYER::SET_DISPATCH_COPS_FOR_PLAYER(pid, false)` when game scripts reset them, instead of latching them only once.
  - Adds a lightweight per-frame tick (`1 ms`) that calls `EVENT::SUPPRESS_SHOCKING_EVENTS_NEXT_FRAME` and `EVENT::SUPPRESS_AGITATION_EVENTS_NEXT_FRAME` while peaceful to stop `EVENT_SHOCKING_VISIBLE_WEAPON` and cop agitation/confrontation before officers react — while dropping all protection on frame 0 if you fire, aim at a ped, melee, damage someone, or cause an explosion.
  - Wipes residual APB/recognition state once when cleanly entering peaceful mode at 0 stars.
- **Updated VIper SDK to `4e6f1473` (`v0.3.12`)** for Scaleform menu fixes and per-mod logging.

## v0.1.6

- **Fixed: double presses in mod menus.** With several mods installed, one tap of an arrow key,
  Enter, the D-pad or A / Cross could count twice (moving two rows, or selecting and then closing
  the menu). Built on VIper 08494111, which stops the controller copy that older mods needed from
  being read a second time; one updated mod with a menu fixes it for every mod menu.

## v0.1.5

- **New controller chord: View + D-pad down** (hold it, 600 ms) opens the mod menus, instead of L3 + R3, which also is the game's focus mode. Change it with `pad_menu_chord` under `[viper]` in this mod's settings (for example `"L3+R3"` for the old one), and `pad_menu_hold_ms` for the hold time. Every mod uses the same chord. Arrow keys and controller buttons count once in menus. New: `game_language` under `[viper]` runs the game in any of its 13 languages, Japanese included (VIper 3b3fe10f).

## v0.1.4

- **Controller menus work alongside every other mod**: **L3 + R3** opens the newest mod's "VIper Mods" picker even when older mods are installed, and while any mod menu is open the game gets no controller or menu-key input at all (B no longer punches, D-pad up no longer opens the phone) until you let go of the buttons. Native DualSense under every runtime, LARP included (VIper 707533a1).

## v0.1.3

- **Controller menus**: this mod's menu now works with a controller, a native DualSense included. Press **L3 + R3** to open it (with several mods, pick it in the "VIper Mods" list); the D-pad or left stick moves, A / Cross selects, B / Circle goes back, LB / RB change pages, and L3 + R3 closes it. `[viper] pad_menu = false` in its settings turns this off (VIper aa18256e).

## v0.1.2

- **Fix: no more crash when the menu opens.** The previous release was built on a VIper menu change (text that shrinks to fit) that made the game crash with a "device removed" error whenever this mod's menu opened. The menu is back to the VIper 0.2.24 one; your keys and settings are kept (VIper 8711262f).

## v0.1.1

- Built on VIper framework 9d713180: menu text that is too long now shrinks, then ends in "…".
- No change to what the mod does or to its keys.

## v0.1.0

- Repository created from the VIper monorepo (`mods/examples/open-carry`). Same behaviour as the
  store's v0.1.0.
