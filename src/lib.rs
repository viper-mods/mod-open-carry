//! VIper Open Carry (`open-carry` v0.1.0)
//!
//! Lets you walk around, enter stores, and shop while carrying weapons without
//! civilians or store clerks panicking, fleeing, or calling 911 — as long as
//! you are not wanted and remain peaceful.
//!
//! The instant you fire a weapon, aim at a ped/shopkeeper, melee-attack,
//! damage/kill someone, cause an explosion, or commit a crime that raises a
//! real wanted level, normal AI and police law enforcement reactions are
//! restored immediately until your wanted level is 0 and the configurable
//! post-combat cooldown expires.
//!
//! Key bindings (all configurable in VIper Launcher -> Key Bindings):
//! - Mod Menu (`menu`): auto-assigned a free `F5`–`F12` key via `m.mod_menu(...)`
//! - `toggle_open_carry`: optional unbound quick toggle

#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]

extern crate alloc;

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use viper::camera;
use viper::controls;
use viper::events::GameEvent;
use viper::menu::{Event, Menu, MenuHandler, Page, Row};
use viper::query::Hits;
use viper::{Flow, Game, Mod, Ped, Result, TaskKind, Vec3};
use viper_rt::command::Args;

#[cfg(not(test))]
viper::register!(register);

// -------------------------------------------------------------------------------------------------
// Menu Page & Row Constants
// -------------------------------------------------------------------------------------------------

const PAGE_MAIN: u32 = 0;

const ROW_ENABLED: usize = 0;
const ROW_CALM_CIVILIANS: usize = 1;
const ROW_BLOCK_911: usize = 2;
const ROW_COOLDOWN: usize = 3;
const ROW_STATUS: usize = 4;

// -------------------------------------------------------------------------------------------------
// Configuration Presets, Timing & Radius Constants
// -------------------------------------------------------------------------------------------------

/// Configurable post-combat cooldown presets (milliseconds).
const COOLDOWN_PRESETS_MS: [u64; 4] = [10_000, 15_000, 30_000, 60_000];
const COOLDOWN_LABELS: [&str; 4] = ["10s", "15s", "30s", "60s"];
const DEFAULT_COOLDOWN_IDX: usize = 1; // 15s

/// Fast per-frame shocking/agitation suppression & trigger-pull check interval (ms).
const FRAME_TICK_INTERVAL_MS: u64 = 1;
/// Hostility & wanted-state entity scan interval (ms) — 20 Hz for instant restoration on combat.
const TICK_INTERVAL_MS: u64 = 50;
/// Civilian/clerk flee-calming scan interval (ms).
const CALM_SCAN_INTERVAL_MS: u64 = 150;
/// Menu live-refresh interval (ms) while open.
const MENU_REFRESH_MS: u64 = 250;
/// Default max wanted level to restore when leaving peaceful mode.
const DEFAULT_MAX_WANTED_LEVEL: u32 = 6;

/// Radius (m) within which nearby non-hostile civilians & store clerks are calmed.
const CALM_RADIUS_M: f32 = 45.0;
/// Maximum range (m) for free-aim raycast & cone detection against peds.
const AIM_CHECK_RANGE_M: f32 = 55.0;
/// Cosine of half-angle (~8 deg) for aim-at-ped cone fallback (catches clerks behind counters).
const AIM_CONE_MIN_COS: f32 = 0.990;
/// Maximum range (m) for aim-cone fallback check.
const AIM_CONE_MAX_DIST_M: f32 = 30.0;
/// Radius (m) around the player within which an explosion counts as hostile.
const EXPLOSION_CHECK_RADIUS_M: f32 = 35.0;
/// Distance (m) within which pressing Attack unarmed counts as a melee assault on a ped.
const MELEE_RANGE_M: f32 = 3.5;
/// Distance (m) within which a moving player vehicle hurting a ped counts as hostile.
const VEHICLE_STRIKE_RANGE_M: f32 = 5.5;
/// Minimum health drop on a nearby ped to count as damage.
const PED_DAMAGE_THRESHOLD: f32 = 5.0;
/// Cap tracked ped health entries to bound memory.
const MAX_TRACKED_PEDS: usize = 256;

/// Persistent `g.store()` keys.
const KEY_ENABLED: &str = "open_carry.enabled";
const KEY_CALM_CIVILIANS: &str = "open_carry.calm_civilians";
const KEY_BLOCK_911: &str = "open_carry.block_911";
const KEY_COOLDOWN_IDX: &str = "open_carry.cooldown_idx";

// -------------------------------------------------------------------------------------------------
// Verified GTA VI 1.0.2.1 Script Natives & AI Task IDs (from viper-layout & enemy-marker)
// -------------------------------------------------------------------------------------------------

/// `(Handle ped1, Handle ped2) -> u32` (`game_scarlett_master.exe` RVA `0x04BCE450`):
/// how `ped1`'s relationship group treats `ped2`'s relationship group
/// (`0 = Companion`, `1 = Respect`, `2 = Like`, `3 = Neutral`, `4 = Dislike`, `5 = Hate`).
const NATIVE_GET_RELATIONSHIP_BETWEEN_PEDS: u64 = 0xF150_8EDE_145A_52C5;
/// `(Handle ped) -> bool` (`game_scarlett_master.exe` RVA `0x04BD0A10`):
/// true when the ped archetype's species is human.
const NATIVE_IS_PED_HUMAN: u64 = 0x566D_8862_467F_F9E2;
/// `(Handle ped, i32 taskType) -> bool` (`game_scarlett_master.exe` RVA `0x044BEC30`):
/// true when `taskType` is currently active in the ped's `CQueriableInterface`.
const NATIVE_GET_IS_TASK_ACTIVE: u64 = 0x3855_BEAA_4F89_FCCE;
/// `PLAYER::PLAYER_ID() -> i32` (`game_scarlett_master.exe` RVA `0x022D3120`):
/// returns the local player index (typically `0`).
const NATIVE_PLAYER_ID: u64 = 0xBE0F_39BF_DF49_C015;
/// `PLAYER::SET_POLICE_IGNORE_PLAYER(Player player, BOOL toggle)` (`RVA 0x03E90FF0`):
/// full script-level police-ignore flag (prevents cop confrontation/targeting).
const NATIVE_SET_POLICE_IGNORE_PLAYER: u64 = 0x3CDC_5451_252F_7504;
/// `PLAYER::SET_DISPATCH_COPS_FOR_PLAYER(Player player, BOOL toggle)` (`RVA 0x03E90440`):
/// prevents patrol/dispatch units from being assigned to the player while peaceful.
const NATIVE_SET_DISPATCH_COPS_FOR_PLAYER: u64 = 0x7042_B9CC_AD69_C9EC;
/// `EVENT::SUPPRESS_SHOCKING_EVENTS_NEXT_FRAME()` (`RVA 0x03C17800`):
/// suppresses `EVENT_SHOCKING_VISIBLE_WEAPON` & weapon-threat events on the next frame.
const NATIVE_SUPPRESS_SHOCKING_EVENTS_NEXT_FRAME: u64 = 0xB1B1_B196_7B66_B052;
/// `EVENT::SUPPRESS_AGITATION_EVENTS_NEXT_FRAME()` (`RVA 0x03C177C0`):
/// suppresses RAGE police agitation/confrontation escalation on the next frame.
const NATIVE_SUPPRESS_AGITATION_EVENTS_NEXT_FRAME: u64 = 0xAC6D_FA7D_490B_7DAE;

/// Verified GTA VI 1.0.2.1 AI task type ID for `CTaskFlee` (`TASK_FLEE_ENTITY` / `TASK_FLEE_COORD`).
const TASK_TYPE_FLEE: i32 = 207;
/// Relationship level: Hate (attack on sight — never pacify real enemies).
const REL_HATE: u32 = 5;

/// Unique identity for a live ped in the entity pool: `(entity_address, pool_slot)`.
type EntityKey = (usize, u32);

// -------------------------------------------------------------------------------------------------
// Pure-Rust State Machine & Config (Host Unit-Tested)
// -------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OpenCarryConfig {
    enabled: bool,
    calm_civilians: bool,
    block_911: bool,
    cooldown_idx: usize,
}

impl Default for OpenCarryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            calm_civilians: true,
            block_911: true,
            cooldown_idx: DEFAULT_COOLDOWN_IDX,
        }
    }
}

impl OpenCarryConfig {
    fn cooldown_ms(self) -> u64 {
        COOLDOWN_PRESETS_MS[self.cooldown_idx.min(COOLDOWN_PRESETS_MS.len() - 1)]
    }

    fn cooldown_label(self) -> &'static str {
        COOLDOWN_LABELS[self.cooldown_idx.min(COOLDOWN_LABELS.len() - 1)]
    }

    fn cycle_cooldown(&mut self) {
        self.cooldown_idx = (self.cooldown_idx + 1) % COOLDOWN_PRESETS_MS.len();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostileReason {
    None,
    FiredWeapon,
    AimedAtPed,
    MeleeAttack,
    DamagedPed,
    Explosion,
    WantedActive,
}

impl HostileReason {
    fn label(self) -> &'static str {
        match self {
            Self::None => "Peaceful",
            Self::FiredWeapon => "Fired Weapon",
            Self::AimedAtPed => "Aimed at Ped",
            Self::MeleeAttack => "Melee Attack",
            Self::DamagedPed => "Damaged Ped",
            Self::Explosion => "Explosion",
            Self::WantedActive => "Wanted Crime",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusMode {
    Disabled,
    Peaceful,
    Hostile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProtectionDecision {
    mode: StatusMode,
    apply_police_ignore: bool,
    apply_everyone_ignore: bool,
    clamp_max_wanted: bool,
    disable_cop_dispatch: bool,
    suppress_events: bool,
    calm_nearby_peds: bool,
    clear_one_star_spike: bool,
    cooldown_remaining_ms: u64,
}

impl ProtectionDecision {
    const fn disabled() -> Self {
        Self {
            mode: StatusMode::Disabled,
            apply_police_ignore: false,
            apply_everyone_ignore: false,
            clamp_max_wanted: false,
            disable_cop_dispatch: false,
            suppress_events: false,
            calm_nearby_peds: false,
            clear_one_star_spike: false,
            cooldown_remaining_ms: 0,
        }
    }

    const fn hostile(cooldown_remaining_ms: u64) -> Self {
        Self {
            mode: StatusMode::Hostile,
            apply_police_ignore: false,
            apply_everyone_ignore: false,
            clamp_max_wanted: false,
            disable_cop_dispatch: false,
            suppress_events: false,
            calm_nearby_peds: false,
            clear_one_star_spike: false,
            cooldown_remaining_ms,
        }
    }
}

/// Returns true if a desired `true` flag needs to be written (either we haven't set it yet,
/// or the live game state was cleared by a script/transition).
const fn needs_enable_reassert(current_live: Option<bool>, we_own: bool) -> bool {
    !we_own || !matches!(current_live, Some(true))
}

#[derive(Clone, Debug, Default)]
struct PeacefulState {
    last_hostile_ms: Option<u64>,
    last_reason: HostileReason,
    /// True once a real (non-open-carry) wanted level is observed; prevents clearing wanted
    /// stars until the player loses the cops legitimately and wanted level returns to 0.
    had_legit_wanted: bool,
}

impl Default for HostileReason {
    fn default() -> Self {
        Self::None
    }
}

impl PeacefulState {
    fn record_hostile(&mut self, now_ms: u64, reason: HostileReason) {
        self.last_hostile_ms = Some(now_ms);
        self.last_reason = reason;
    }

    fn reset(&mut self) {
        self.last_hostile_ms = None;
        self.last_reason = HostileReason::None;
        self.had_legit_wanted = false;
    }

    fn cooldown_remaining_ms(&self, now_ms: u64, cooldown_ms: u64) -> u64 {
        match self.last_hostile_ms {
            None => 0,
            Some(ts) => {
                let elapsed = now_ms.saturating_sub(ts);
                cooldown_ms.saturating_sub(elapsed)
            }
        }
    }

    fn is_cooldown_clear(&self, now_ms: u64, cooldown_ms: u64) -> bool {
        self.cooldown_remaining_ms(now_ms, cooldown_ms) == 0
    }

    /// Evaluates whether peaceful open-carry protection should be active right now.
    ///
    /// Invariants:
    /// - When `config.enabled == false`, protection is always off (normal law).
    /// - Any wanted level >= 2 is always a real crime — never cleared, marks hostile.
    /// - A 1-star wanted level is ONLY treated as a non-violent open-carry spike and cleared
    ///   when `config.block_911` is on, `!had_legit_wanted`, AND the post-combat cooldown is
    ///   completely clear (no recent shooting, aiming at peds, melee, damage, or explosions).
    /// - Once `wanted_level == 0` and cooldown has elapsed, peaceful open-carry resumes.
    fn evaluate(
        &mut self,
        now_ms: u64,
        wanted_level: u32,
        config: OpenCarryConfig,
    ) -> ProtectionDecision {
        if !config.enabled {
            if wanted_level > 0 {
                self.had_legit_wanted = true;
            } else {
                self.had_legit_wanted = false;
            }
            return ProtectionDecision::disabled();
        }

        let cooldown_ms = config.cooldown_ms();

        if wanted_level >= 2 {
            self.had_legit_wanted = true;
            self.record_hostile(now_ms, HostileReason::WantedActive);
            return ProtectionDecision::hostile(cooldown_ms);
        }

        if wanted_level == 1 {
            let clean = !self.had_legit_wanted && self.is_cooldown_clear(now_ms, cooldown_ms);
            if clean && config.block_911 {
                return ProtectionDecision {
                    mode: StatusMode::Peaceful,
                    apply_police_ignore: true,
                    apply_everyone_ignore: config.calm_civilians,
                    clamp_max_wanted: true,
                    disable_cop_dispatch: true,
                    suppress_events: true,
                    calm_nearby_peds: config.calm_civilians,
                    clear_one_star_spike: true,
                    cooldown_remaining_ms: 0,
                };
            }
            // Real crime (earned after hostility or while block_911 was off) — never clear!
            self.had_legit_wanted = true;
            let remaining = self.cooldown_remaining_ms(now_ms, cooldown_ms);
            return ProtectionDecision::hostile(remaining);
        }

        // wanted_level == 0
        self.had_legit_wanted = false;
        let remaining = self.cooldown_remaining_ms(now_ms, cooldown_ms);
        if remaining > 0 {
            return ProtectionDecision::hostile(remaining);
        }

        self.last_reason = HostileReason::None;
        ProtectionDecision {
            mode: StatusMode::Peaceful,
            apply_police_ignore: config.block_911,
            apply_everyone_ignore: config.calm_civilians,
            clamp_max_wanted: config.block_911,
            disable_cop_dispatch: config.block_911,
            suppress_events: config.block_911 || config.calm_civilians,
            calm_nearby_peds: config.calm_civilians,
            clear_one_star_spike: false,
            cooldown_remaining_ms: 0,
        }
    }
}

/// Checks whether a ped at `ped_pos` lies inside a tight forward aim cone from `cam_pos`
/// along normalized `cam_dir` (within `max_dist` and `cos(angle) >= min_cos`).
fn is_in_aim_cone(
    cam_pos: Vec3,
    cam_dir: Vec3,
    ped_pos: Vec3,
    max_dist: f32,
    min_cos: f32,
) -> bool {
    let dir_len = cam_dir.length();
    if dir_len < 1e-4 {
        return false;
    }
    let dir = Vec3::new(cam_dir.x / dir_len, cam_dir.y / dir_len, cam_dir.z / dir_len);
    // Aim at torso/upper-body height (+0.45m above ped origin)
    let target = Vec3::new(ped_pos.x, ped_pos.y, ped_pos.z + 0.45);
    let to_ped = target - cam_pos;
    let dist = to_ped.length();
    if dist < 0.5 || dist > max_dist {
        return false;
    }
    let cos_angle = to_ped.dot(dir) / dist;
    cos_angle >= min_cos
}

/// Tracks previous health/alive state of nearby peds so we can detect player-inflicted
/// damage or kills even without a dedicated damage event hook.
#[derive(Default)]
struct PedHealthTracker {
    entries: BTreeMap<EntityKey, (f32, bool)>,
}

impl PedHealthTracker {
    fn clear(&mut self) {
        self.entries.clear();
    }

    /// Updates tracked peds and returns `true` if any previously-seen live ped took
    /// significant damage or died while the player could have caused it (combat action
    /// or close proximity / moving vehicle strike).
    fn update_and_detect_damage(
        &mut self,
        snapshot: &[(EntityKey, f32, bool, f32)],
        player_attacking: bool,
        player_veh_speed: f32,
    ) -> bool {
        let mut damaged = false;
        let mut seen = BTreeSet::new();

        for &(key, hp, alive, dist_to_player) in snapshot {
            seen.insert(key);
            if let Some(&(prev_hp, prev_alive)) = self.entries.get(&key) {
                let lost_hp = prev_hp - hp >= PED_DAMAGE_THRESHOLD;
                let just_died = prev_alive && !alive;
                if lost_hp || just_died {
                    let close_melee = dist_to_player <= MELEE_RANGE_M;
                    let veh_hit =
                        player_veh_speed > 3.0 && dist_to_player <= VEHICLE_STRIKE_RANGE_M;
                    if player_attacking || close_melee || veh_hit {
                        damaged = true;
                    }
                }
            }
            if self.entries.len() < MAX_TRACKED_PEDS || self.entries.contains_key(&key) {
                self.entries.insert(key, (hp, alive));
            }
        }

        self.entries.retain(|k, _| seen.contains(k));
        damaged
    }
}

// -------------------------------------------------------------------------------------------------
// Mod Runtime State
// -------------------------------------------------------------------------------------------------

struct OpenCarryState {
    config: OpenCarryConfig,
    peaceful: PeacefulState,
    /// Whether THIS mod currently owns the `ignored_by_police` flag on the player.
    we_set_police_ignore: bool,
    /// Whether THIS mod currently owns the `ignored_by_everyone` flag on the player.
    we_set_everyone_ignore: bool,
    /// Whether THIS mod currently clamped `max_wanted_level` to 0.
    we_clamped_max_wanted: bool,
    /// Previous non-zero `max_wanted_level` to restore when leaving peaceful mode.
    saved_max_wanted: u32,
    /// Whether THIS mod currently disabled `SET_DISPATCH_COPS_FOR_PLAYER`.
    we_disabled_dispatch: bool,
    /// Last observed `me.last_fired_ms()` timestamp for detecting new gunshots.
    prev_last_fired_ms: u32,
    /// Timestamp (ms) of the last civilian flee-calming scan.
    last_calm_scan_ms: u64,
    /// Number of civilians/store clerks calmed in the current session.
    calmed_total: u32,
    /// Number of currently nearby peds that were calmed recently.
    calmed_nearby: usize,
    /// Set of ped keys calmed during recent scans (pruned as peds leave range).
    calmed_keys: BTreeSet<EntityKey>,
    /// Nearby ped health tracker for damage/kill detection.
    ped_health: PedHealthTracker,
    /// Last evaluated decision (for menu live status readout & per-frame suppression).
    last_decision: ProtectionDecision,
    /// Last observed wanted level (for menu live status readout).
    last_wanted_level: u32,
}

impl Default for OpenCarryState {
    fn default() -> Self {
        Self {
            config: OpenCarryConfig::default(),
            peaceful: PeacefulState::default(),
            we_set_police_ignore: false,
            we_set_everyone_ignore: false,
            we_clamped_max_wanted: false,
            saved_max_wanted: DEFAULT_MAX_WANTED_LEVEL,
            we_disabled_dispatch: false,
            prev_last_fired_ms: 0,
            last_calm_scan_ms: 0,
            calmed_total: 0,
            calmed_nearby: 0,
            calmed_keys: BTreeSet::new(),
            ped_health: PedHealthTracker::default(),
            last_decision: ProtectionDecision::disabled(),
            last_wanted_level: 0,
        }
    }
}

type SharedState = Rc<RefCell<OpenCarryState>>;

// -------------------------------------------------------------------------------------------------
// Persistence (`g.store()`)
// -------------------------------------------------------------------------------------------------

fn load_config(g: &Game<'_>, state: &SharedState) {
    let store = g.store();
    let mut st = state.borrow_mut();
    if let Some(v) = store.get_bool(KEY_ENABLED) {
        st.config.enabled = v;
    }
    if let Some(v) = store.get_bool(KEY_CALM_CIVILIANS) {
        st.config.calm_civilians = v;
    }
    if let Some(v) = store.get_bool(KEY_BLOCK_911) {
        st.config.block_911 = v;
    }
    if let Some(idx) = store.get_i64(KEY_COOLDOWN_IDX) {
        if (0..COOLDOWN_PRESETS_MS.len() as i64).contains(&idx) {
            st.config.cooldown_idx = idx as usize;
        }
    }
}

fn save_config(g: &Game<'_>, cfg: OpenCarryConfig) {
    let store = g.store();
    let _ = store.set(KEY_ENABLED, cfg.enabled);
    let _ = store.set(KEY_CALM_CIVILIANS, cfg.calm_civilians);
    let _ = store.set(KEY_BLOCK_911, cfg.block_911);
    let _ = store.set(KEY_COOLDOWN_IDX, cfg.cooldown_idx as i64);
    if let Err(e) = store.save() {
        viper::log!("open-carry: failed to save settings: {e}");
    }
}

// -------------------------------------------------------------------------------------------------
// Verified Native Helpers
// -------------------------------------------------------------------------------------------------

fn ped_relationship_to(g: &Game<'_>, ped: &Ped<'_>, other: &Ped<'_>) -> Option<u32> {
    let h1 = ped.handle().ok()?;
    let h2 = other.handle().ok()?;
    let mut a = Args::new();
    a.handle(h1).handle(h2);
    // SAFETY: Verified GTA VI 1.0.2.1 native `GET_RELATIONSHIP_BETWEEN_PEDS` `(Handle, Handle) -> u32`.
    unsafe { g.call_by_hash(NATIVE_GET_RELATIONSHIP_BETWEEN_PEDS, &a, 1) }.map(|r| r.u32())
}

fn is_ped_human(g: &Game<'_>, ped: &Ped<'_>) -> bool {
    let Ok(h) = ped.handle() else { return false };
    let mut a = Args::new();
    a.handle(h);
    // SAFETY: Verified GTA VI 1.0.2.1 native `IS_PED_HUMAN` `(Handle) -> bool`.
    unsafe { g.call_by_hash(NATIVE_IS_PED_HUMAN, &a, 1) }
        .map(|r| r.bool())
        .unwrap_or(true)
}

fn is_ped_fleeing(g: &Game<'_>, ped: &Ped<'_>) -> bool {
    if let Ok(h) = ped.handle() {
        let mut a = Args::new();
        a.handle(h).i32(TASK_TYPE_FLEE);
        // SAFETY: Verified GTA VI 1.0.2.1 native `GET_IS_TASK_ACTIVE` `(Handle, i32) -> bool`.
        if unsafe { g.call_by_hash(NATIVE_GET_IS_TASK_ACTIVE, &a, 1) }.is_some_and(|r| r.bool()) {
            return true;
        }
    }
    ped.task_of(TaskKind::FLEE)
        .is_ok_and(|t| t.status(g).is_active())
}

fn local_player_id(g: &Game<'_>) -> i32 {
    // SAFETY: Verified GTA VI 1.0.2.1 native `PLAYER::PLAYER_ID` `() -> i32`.
    unsafe { g.call_by_hash(NATIVE_PLAYER_ID, &Args::new(), 1) }
        .map(|r| r.i32())
        .unwrap_or(0)
}

fn native_set_police_ignore_player(g: &Game<'_>, player_id: i32, ignored: bool) {
    let mut a = Args::new();
    a.i32(player_id).bool(ignored);
    // SAFETY: Verified GTA VI 1.0.2.1 native `PLAYER::SET_POLICE_IGNORE_PLAYER` `(i32, bool) -> ()`.
    let _ = unsafe { g.call_by_hash(NATIVE_SET_POLICE_IGNORE_PLAYER, &a, 0) };
}

fn native_set_dispatch_cops_for_player(g: &Game<'_>, player_id: i32, enabled: bool) {
    let mut a = Args::new();
    a.i32(player_id).bool(enabled);
    // SAFETY: Verified GTA VI 1.0.2.1 native `PLAYER::SET_DISPATCH_COPS_FOR_PLAYER` `(i32, bool) -> ()`.
    let _ = unsafe { g.call_by_hash(NATIVE_SET_DISPATCH_COPS_FOR_PLAYER, &a, 0) };
}

fn native_suppress_shocking_and_agitation_next_frame(g: &Game<'_>) {
    let empty = Args::new();
    // SAFETY: Verified GTA VI 1.0.2.1 natives `EVENT::SUPPRESS_SHOCKING_EVENTS_NEXT_FRAME` and
    // `EVENT::SUPPRESS_AGITATION_EVENTS_NEXT_FRAME`, both `() -> ()`.
    let _ = unsafe { g.call_by_hash(NATIVE_SUPPRESS_SHOCKING_EVENTS_NEXT_FRAME, &empty, 0) };
    let _ = unsafe { g.call_by_hash(NATIVE_SUPPRESS_AGITATION_EVENTS_NEXT_FRAME, &empty, 0) };
}

// -------------------------------------------------------------------------------------------------
// Protection Application & Clean Restoration
// -------------------------------------------------------------------------------------------------

fn restore_player_flags(g: &Game<'_>, st: &mut OpenCarryState) {
    let pid = local_player_id(g);
    if st.we_clamped_max_wanted {
        let restore = st.saved_max_wanted.clamp(1, DEFAULT_MAX_WANTED_LEVEL);
        let _ = g.set_max_wanted_level(restore);
        st.we_clamped_max_wanted = false;
    }
    if st.we_disabled_dispatch {
        native_set_dispatch_cops_for_player(g, pid, true);
        st.we_disabled_dispatch = false;
    }
    if let Ok(me) = g.player() {
        if st.we_set_police_ignore {
            let _ = me.set_ignored_by_police(false);
            native_set_police_ignore_player(g, pid, false);
            st.we_set_police_ignore = false;
        }
        if st.we_set_everyone_ignore {
            let _ = me.set_ignored_by_everyone(false);
            st.we_set_everyone_ignore = false;
        }
    } else {
        if st.we_set_police_ignore {
            native_set_police_ignore_player(g, pid, false);
        }
        st.we_set_police_ignore = false;
        st.we_set_everyone_ignore = false;
    }
}

fn apply_flags(
    g: &Game<'_>,
    st: &mut OpenCarryState,
    prev_mode: StatusMode,
    wanted: u32,
    decision: ProtectionDecision,
) {
    let Ok(me) = g.player() else { return };
    let pid = local_player_id(g);

    // 1. Clamp max_wanted_level to 0 while peaceful so edx != 0 unignorable crimes and APB
    //    incidents cannot accumulate points; re-assert if a game script raises it back.
    if decision.clamp_max_wanted {
        let cur_max = g.max_wanted_level();
        if !st.we_clamped_max_wanted && cur_max > 0 {
            st.saved_max_wanted = cur_max.min(DEFAULT_MAX_WANTED_LEVEL);
        }
        if !st.we_clamped_max_wanted || cur_max != 0 {
            if g.set_max_wanted_level(0).is_ok() {
                st.we_clamped_max_wanted = true;
            }
        }
    } else if st.we_clamped_max_wanted {
        let restore = st.saved_max_wanted.clamp(1, DEFAULT_MAX_WANTED_LEVEL);
        let _ = g.set_max_wanted_level(restore);
        st.we_clamped_max_wanted = false;
    }

    // 2. Disable cop dispatch while peaceful; restore immediately on hostility/disable.
    if decision.disable_cop_dispatch {
        native_set_dispatch_cops_for_player(g, pid, false);
        st.we_disabled_dispatch = true;
    } else if st.we_disabled_dispatch {
        native_set_dispatch_cops_for_player(g, pid, true);
        st.we_disabled_dispatch = false;
    }

    // 3. Continuously re-assert police ignore (CWantedComp + 0x14 + script native) whenever
    //    the game clears it (fixes stale-latch bug in v0.1.6).
    if decision.apply_police_ignore {
        let live_police = me.ignored_by_police().ok();
        if needs_enable_reassert(live_police, st.we_set_police_ignore) {
            if me.set_ignored_by_police(true).is_ok() {
                st.we_set_police_ignore = true;
            }
        }
        native_set_police_ignore_player(g, pid, true);
    } else if st.we_set_police_ignore {
        let _ = me.set_ignored_by_police(false);
        native_set_police_ignore_player(g, pid, false);
        st.we_set_police_ignore = false;
    }

    // 4. Continuously re-assert AI perception ignore (CWantedComp + 0x10) whenever cleared.
    if decision.apply_everyone_ignore {
        let live_everyone = me.ignored_by_everyone().ok();
        if needs_enable_reassert(live_everyone, st.we_set_everyone_ignore) {
            if me.set_ignored_by_everyone(true).is_ok() {
                st.we_set_everyone_ignore = true;
            }
        }
    } else if st.we_set_everyone_ignore {
        let _ = me.set_ignored_by_everyone(false);
        st.we_set_everyone_ignore = false;
    }

    // 5. Clear 1-star peaceful spikes, OR wipe residual APB/recognition state once when cleanly
    //    transitioning into Peaceful mode at 0 stars.
    let entered_peaceful_clean = prev_mode != StatusMode::Peaceful
        && decision.mode == StatusMode::Peaceful
        && decision.apply_police_ignore
        && wanted == 0;
    if decision.clear_one_star_spike || entered_peaceful_clean {
        let _ = me.clear_wanted_level();
    }

    // 6. Suppress shocking & police agitation events for the next frame while peaceful.
    if decision.suppress_events {
        native_suppress_shocking_and_agitation_next_frame(g);
    }
}

/// Lightweight per-frame tick (`1 ms`) that keeps `SUPPRESS_SHOCKING_EVENTS_NEXT_FRAME` and
/// `SUPPRESS_AGITATION_EVENTS_NEXT_FRAME` active on EVERY frame while peaceful, while dropping
/// protection on frame 0 the instant a gunshot or armed trigger pull is detected.
fn tick_frame_suppress(g: &Game<'_>, state: &SharedState) -> Result<Flow> {
    let Ok(me) = g.player() else {
        return Ok(Flow::Continue);
    };
    if !me.is_alive() {
        return Ok(Flow::Continue);
    }

    let now = g.now_ms();
    let fired_ms = me.last_fired_ms().unwrap_or(0);
    let armed = me.is_armed().unwrap_or(false);
    let attack_pressed = controls::pressed(g, controls::ATTACK);

    let mut st = state.borrow_mut();
    if !st.config.enabled {
        return Ok(Flow::Continue);
    }

    // Immediate frame-0 hostility check so shooting restores normal law with zero latency.
    let mut fired_now = false;
    if fired_ms != 0 && fired_ms != st.prev_last_fired_ms {
        st.prev_last_fired_ms = fired_ms;
        fired_now = true;
    } else if armed && attack_pressed {
        fired_now = true;
    }

    if fired_now {
        st.peaceful.record_hostile(now, HostileReason::FiredWeapon);
        let cfg = st.config;
        let wanted = me.wanted_level().unwrap_or(0);
        let prev_mode = st.last_decision.mode;
        let decision = st.peaceful.evaluate(now, wanted, cfg);
        st.last_decision = decision;
        st.last_wanted_level = wanted;
        apply_flags(g, &mut st, prev_mode, wanted, decision);
        return Ok(Flow::Continue);
    }

    if st.last_decision.suppress_events {
        native_suppress_shocking_and_agitation_next_frame(g);
    }

    Ok(Flow::Continue)
}

// -------------------------------------------------------------------------------------------------
// Hostility Detection & Civilian Calming Tick
// -------------------------------------------------------------------------------------------------

fn is_player_aiming_at_ped(g: &Game<'_>, me: &Ped<'_>, nearby_peds: &[Ped<'_>]) -> bool {
    let cam = g.gameplay_camera();
    let dir = camera::direction(cam.rotation);
    let from = cam.position;
    let to = from + dir * AIM_CHECK_RANGE_M;

    // 1. Direct LOS raycast from gameplay camera along aim ray.
    if let Ok(Some(hit)) = g.raycast(
        from,
        to,
        Hits::PEDS | Hits::MAP | Hits::VEHICLES,
        Some(&me.entity()),
    ) {
        if let Some(hit_ped) = hit.entity.and_then(|e| e.as_ped()) {
            if hit_ped.address() != me.address() && hit_ped.is_alive() {
                return true;
            }
        }
    }

    // 2. Tight aim-cone fallback for shopkeepers behind counters / glass where raycast hits counter.
    let my_addr = me.address();
    for ped in nearby_peds {
        if ped.address() == my_addr || !ped.is_alive() {
            continue;
        }
        let Ok(pos) = ped.position() else { continue };
        if is_in_aim_cone(from, dir, pos, AIM_CONE_MAX_DIST_M, AIM_CONE_MIN_COS) {
            return true;
        }
    }

    false
}

fn tick_open_carry(g: &Game<'_>, state: &SharedState) -> Result<Flow> {
    let now = g.now_ms();
    let Ok(me) = g.player() else {
        return Ok(Flow::Continue);
    };
    if !me.is_alive() {
        return Ok(Flow::Continue);
    }

    let my_addr = me.address();
    let me_pos = me.position().unwrap_or(Vec3::ZERO);
    let wanted = me.wanted_level().unwrap_or(0);
    let armed = me.is_armed().unwrap_or(false);
    let fired_ms = me.last_fired_ms().unwrap_or(0);
    let aiming = g.is_aiming() || controls::pressed(g, controls::AIM);
    let attack_pressed = controls::pressed(g, controls::ATTACK);
    let veh_speed = me
        .vehicle()
        .ok()
        .flatten()
        .and_then(|v| v.speed().ok())
        .unwrap_or(0.0);

    let nearby = g.nearby_peds(CALM_RADIUS_M).unwrap_or_default();

    // Build nearby ped health snapshot for damage/kill detection & melee proximity check.
    let mut health_snapshot: Vec<(EntityKey, f32, bool, f32)> = Vec::with_capacity(nearby.len());
    let mut ped_in_melee_range = false;
    for ped in &nearby {
        if ped.address() == my_addr {
            continue;
        }
        let key = (ped.address(), ped.slot());
        let alive = ped.is_alive();
        let hp = ped.entity().health().map(|(cur, _)| cur).unwrap_or(0.0);
        let dist = ped
            .position()
            .map(|p| p.distance(me_pos))
            .unwrap_or(f32::MAX);
        if alive && dist <= MELEE_RANGE_M {
            ped_in_melee_range = true;
        }
        health_snapshot.push((key, hp, alive, dist));
    }

    // Check hostility triggers.
    let mut hostile_trigger: Option<HostileReason> = None;

    {
        let mut st = state.borrow_mut();

        // 1. Weapon fired (`PedWeaponMgr_OnWeaponFired` timestamp advanced).
        if fired_ms != 0 && fired_ms != st.prev_last_fired_ms {
            st.prev_last_fired_ms = fired_ms;
            hostile_trigger = Some(HostileReason::FiredWeapon);
        }

        // 2. Trigger pull while armed (restores normal law on the exact frame of firing).
        if hostile_trigger.is_none() && armed && attack_pressed {
            hostile_trigger = Some(HostileReason::FiredWeapon);
        }

        // 3. Unarmed melee attack right next to a ped.
        if hostile_trigger.is_none() && !armed && attack_pressed && ped_in_melee_range {
            hostile_trigger = Some(HostileReason::MeleeAttack);
        }

        // 4. Nearby ped took damage or died from player action / proximity / vehicle strike.
        let damaged_ped = st.ped_health.update_and_detect_damage(
            &health_snapshot,
            attack_pressed || hostile_trigger.is_some(),
            veh_speed,
        );
        if hostile_trigger.is_none() && damaged_ped {
            hostile_trigger = Some(HostileReason::DamagedPed);
        }
    }

    // 5. Aiming weapon at any ped / shopkeeper.
    if hostile_trigger.is_none() && armed && aiming && is_player_aiming_at_ped(g, &me, &nearby) {
        hostile_trigger = Some(HostileReason::AimedAtPed);
    }

    // 6. Explosion near player.
    if hostile_trigger.is_none()
        && g.explosion_near(None, me_pos, EXPLOSION_CHECK_RADIUS_M)
            .unwrap_or(false)
    {
        hostile_trigger = Some(HostileReason::Explosion);
    }

    // Evaluate state machine & apply/restore flags immediately.
    let (decision, do_calm_scan) = {
        let mut st = state.borrow_mut();
        if let Some(reason) = hostile_trigger {
            st.peaceful.record_hostile(now, reason);
        }
        let cfg = st.config;
        let prev_mode = st.last_decision.mode;
        let decision = st.peaceful.evaluate(now, wanted, cfg);
        st.last_decision = decision;
        st.last_wanted_level = wanted;
        apply_flags(g, &mut st, prev_mode, wanted, decision);

        let should_scan = decision.calm_nearby_peds
            && now.saturating_sub(st.last_calm_scan_ms) >= CALM_SCAN_INTERVAL_MS;
        if should_scan {
            st.last_calm_scan_ms = now;
        }
        if !decision.calm_nearby_peds {
            st.calmed_keys.clear();
            st.calmed_nearby = 0;
        }
        (decision, should_scan)
    };

    // Calm panicking/fleeing non-hostile civilians & store clerks.
    if do_calm_scan && decision.calm_nearby_peds {
        let mut current_nearby_keys = BTreeSet::new();
        let mut newly_calmed = 0u32;

        for ped in &nearby {
            if ped.address() == my_addr || !ped.is_alive() {
                continue;
            }
            if !is_ped_human(g, ped) {
                continue;
            }
            // Never pacify actual enemies / hostile gang/mission peds.
            if ped_relationship_to(g, ped, &me) == Some(REL_HATE) {
                continue;
            }

            let key = (ped.address(), ped.slot());
            current_nearby_keys.insert(key);

            if is_ped_fleeing(g, ped) {
                if ped.clear_tasks().is_ok() {
                    let mut st = state.borrow_mut();
                    if st.calmed_keys.insert(key) {
                        newly_calmed += 1;
                    }
                }
            }
        }

        let mut st = state.borrow_mut();
        st.calmed_keys.retain(|k| current_nearby_keys.contains(k));
        st.calmed_total = st.calmed_total.saturating_add(newly_calmed);
        st.calmed_nearby = st.calmed_keys.len();
    }

    Ok(Flow::Continue)
}

// -------------------------------------------------------------------------------------------------
// In-Game Menu (`VIper Open Carry v0.1.0`)
// -------------------------------------------------------------------------------------------------

struct OpenCarryMenu {
    state: SharedState,
    last_refresh_ms: u64,
}

impl OpenCarryMenu {
    fn new(state: SharedState) -> Self {
        Self {
            state,
            last_refresh_ms: 0,
        }
    }

    fn build_rows(&self) -> Vec<Row> {
        let st = self.state.borrow();
        let cfg = st.config;
        let dec = st.last_decision;

        let (status_label, status_detail, status_desc) = match dec.mode {
            StatusMode::Disabled => (
                String::from("Status: Disabled"),
                String::from("Normal Law"),
                String::from("Open Carry Protection is turned off."),
            ),
            StatusMode::Peaceful => (
                String::from("Status: Peaceful Open Carry"),
                format!("Calmed: {} (total {})", st.calmed_nearby, st.calmed_total),
                String::from(
                    "Walk around & enter stores with weapons freely. Any shot, aiming at peds, or violence restores normal law immediately.",
                ),
            ),
            StatusMode::Hostile => {
                let detail = if st.last_wanted_level > 0 {
                    format!("Wanted: {}*", st.last_wanted_level)
                } else {
                    let secs = (dec.cooldown_remaining_ms + 999) / 1000;
                    format!("{} ({}s)", st.peaceful.last_reason.label(), secs)
                };
                (
                    String::from("Status: Hostile (Normal Law)"),
                    detail,
                    String::from(
                        "Normal civilian panic and police law enforcement are active until wanted level is 0 and cooldown finishes.",
                    ),
                )
            }
        };

        alloc::vec![
            Row::toggle("Open Carry Protection", cfg.enabled)
                .description("Master toggle: allow peaceful open-carry without panic or 911 calls"),
            Row::toggle("Calm Store Clerks & Civilians", cfg.calm_civilians)
                .description("Stop nearby non-hostile civilians & shopkeepers from panicking or fleeing while you are peaceful"),
            Row::toggle("Block 911 Open-Carry Reports", cfg.block_911)
                .description("Prevent non-violent weapon-carry 911 reports and instant 1-star spikes while peaceful"),
            Row::action("Peaceful Cooldown After Combat")
                .detail(cfg.cooldown_label())
                .description("Time after combat/hostility before Peaceful Open Carry automatically resumes (cycles 10s / 15s / 30s / 60s)"),
            Row::action(status_label)
                .detail(status_detail)
                .description(status_desc),
        ]
    }
}

impl MenuHandler for OpenCarryMenu {
    fn open(&mut self, g: &Game<'_>) -> Result<Page> {
        self.last_refresh_ms = g.now_ms();
        Ok(Page::new(
            PAGE_MAIN,
            concat!("VIper Open Carry v", env!("CARGO_PKG_VERSION")),
            self.build_rows(),
        ))
    }

    fn event(&mut self, g: &Game<'_>, menu: &mut Menu, event: Event) -> Result<()> {
        let Event::Selected { page: PAGE_MAIN, row } = event else {
            return Ok(());
        };

        let cfg_to_save = {
            let mut st = self.state.borrow_mut();
            match row {
                ROW_ENABLED => {
                    st.config.enabled = !st.config.enabled;
                    if !st.config.enabled {
                        restore_player_flags(g, &mut st);
                        st.last_decision = ProtectionDecision::disabled();
                    }
                    Some(st.config)
                }
                ROW_CALM_CIVILIANS => {
                    st.config.calm_civilians = !st.config.calm_civilians;
                    if !st.config.calm_civilians && st.we_set_everyone_ignore {
                        if let Ok(me) = g.player() {
                            let _ = me.set_ignored_by_everyone(false);
                        }
                        st.we_set_everyone_ignore = false;
                        st.calmed_keys.clear();
                        st.calmed_nearby = 0;
                    }
                    Some(st.config)
                }
                ROW_BLOCK_911 => {
                    st.config.block_911 = !st.config.block_911;
                    if !st.config.block_911 {
                        let pid = local_player_id(g);
                        if st.we_clamped_max_wanted {
                            let restore = st.saved_max_wanted.clamp(1, DEFAULT_MAX_WANTED_LEVEL);
                            let _ = g.set_max_wanted_level(restore);
                            st.we_clamped_max_wanted = false;
                        }
                        if st.we_disabled_dispatch {
                            native_set_dispatch_cops_for_player(g, pid, true);
                            st.we_disabled_dispatch = false;
                        }
                        if st.we_set_police_ignore {
                            if let Ok(me) = g.player() {
                                let _ = me.set_ignored_by_police(false);
                            }
                            native_set_police_ignore_player(g, pid, false);
                            st.we_set_police_ignore = false;
                        }
                    }
                    Some(st.config)
                }
                ROW_COOLDOWN => {
                    st.config.cycle_cooldown();
                    Some(st.config)
                }
                ROW_STATUS => None,
                _ => None,
            }
        };

        if let Some(cfg) = cfg_to_save {
            save_config(g, cfg);
        }

        if let Some(p) = menu.page_mut() {
            p.set_rows(self.build_rows());
        }
        Ok(())
    }

    fn tick(&mut self, g: &Game<'_>, menu: &mut Menu) {
        let now = g.now_ms();
        if now.saturating_sub(self.last_refresh_ms) >= MENU_REFRESH_MS {
            self.last_refresh_ms = now;
            if let Some(p) = menu.page_mut() {
                p.set_rows(self.build_rows());
            }
        }
    }
}

// -------------------------------------------------------------------------------------------------
// Mod Registration
// -------------------------------------------------------------------------------------------------

fn register(m: &mut Mod) {
    let state: SharedState = Rc::new(RefCell::new(OpenCarryState::default()));

    // Standardized Mod Menu (auto-assigned F5-F12 in VIper Launcher -> Key Bindings).
    m.mod_menu(OpenCarryMenu::new(Rc::clone(&state)));

    // Optional unbound quick toggle action.
    let s_toggle = Rc::clone(&state);
    m.unbound_action("toggle_open_carry", move |g| {
        let (enabled, cfg) = {
            let mut st = s_toggle.borrow_mut();
            st.config.enabled = !st.config.enabled;
            if !st.config.enabled {
                restore_player_flags(g, &mut st);
                st.last_decision = ProtectionDecision::disabled();
            }
            (st.config.enabled, st.config)
        };
        save_config(g, cfg);
        let _ = g.notify(if enabled {
            "Open Carry Protection: ON"
        } else {
            "Open Carry Protection: OFF"
        });
        Ok(())
    });

    // Startup: load persisted config, seed shot timestamp, start fast tick loop.
    let s_start = Rc::clone(&state);
    m.on_start(move |g| {
        load_config(g, &s_start);
        if let Ok(me) = g.player() {
            let mut st = s_start.borrow_mut();
            st.prev_last_fired_ms = me.last_fired_ms().unwrap_or(0);
        }
        viper::log!("open-carry v{} started", env!("CARGO_PKG_VERSION"));
        let s_frame = Rc::clone(&s_start);
        g.every(FRAME_TICK_INTERVAL_MS, move |g| {
            tick_frame_suppress(g, &s_frame)
        });
        let s_tick = Rc::clone(&s_start);
        g.every(TICK_INTERVAL_MS, move |g| tick_open_carry(g, &s_tick));
        Ok(())
    });

    // Reset flags & trackers cleanly on respawn / character switch / death.
    let s_evt = Rc::clone(&state);
    m.on_game_event(move |_, ev| {
        match ev {
            GameEvent::PlayerSpawned { ped } => {
                let mut st = s_evt.borrow_mut();
                st.we_set_police_ignore = false;
                st.we_set_everyone_ignore = false;
                st.we_clamped_max_wanted = false;
                st.we_disabled_dispatch = false;
                st.peaceful.reset();
                st.ped_health.clear();
                st.calmed_keys.clear();
                st.calmed_nearby = 0;
                st.prev_last_fired_ms = ped.last_fired_ms().unwrap_or(0);
            }
            GameEvent::PlayerDied => {
                let mut st = s_evt.borrow_mut();
                st.peaceful.reset();
                st.ped_health.clear();
                st.calmed_keys.clear();
                st.calmed_nearby = 0;
            }
            _ => {}
        }
        Ok(())
    });

    // Clean unload (hot-reload safe): restore any player flags we touched.
    let s_unload = Rc::clone(&state);
    m.on_unload(move |g| {
        let mut st = s_unload.borrow_mut();
        restore_player_flags(g, &mut st);
        viper::log!("open-carry v{} unloaded cleanly", env!("CARGO_PKG_VERSION"));
        Ok(())
    });
}

// -------------------------------------------------------------------------------------------------
// Host Unit Tests (`cargo test --lib --target aarch64-apple-darwin`)
// -------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaceful_by_default_when_enabled_and_unwanted() {
        let cfg = OpenCarryConfig::default();
        let mut st = PeacefulState::default();

        let dec = st.evaluate(1_000, 0, cfg);
        assert_eq!(dec.mode, StatusMode::Peaceful);
        assert!(dec.apply_police_ignore);
        assert!(dec.apply_everyone_ignore);
        assert!(dec.calm_nearby_peds);
        assert!(!dec.clear_one_star_spike);
        assert_eq!(dec.cooldown_remaining_ms, 0);
    }

    #[test]
    fn disabled_mode_never_applies_protection_or_clears_wanted() {
        let cfg = OpenCarryConfig {
            enabled: false,
            ..Default::default()
        };
        let mut st = PeacefulState::default();

        let dec0 = st.evaluate(1_000, 0, cfg);
        assert_eq!(dec0.mode, StatusMode::Disabled);
        assert!(!dec0.apply_police_ignore);
        assert!(!dec0.apply_everyone_ignore);
        assert!(!dec0.calm_nearby_peds);
        assert!(!dec0.clear_one_star_spike);

        let dec1 = st.evaluate(2_000, 1, cfg);
        assert_eq!(dec1.mode, StatusMode::Disabled);
        assert!(!dec1.clear_one_star_spike);
    }

    #[test]
    fn firing_weapon_immediately_restores_normal_law_for_cooldown() {
        let cfg = OpenCarryConfig::default(); // 15s cooldown
        let mut st = PeacefulState::default();

        st.record_hostile(10_000, HostileReason::FiredWeapon);

        // Immediately after firing: hostile, 15s remaining.
        let d1 = st.evaluate(10_000, 0, cfg);
        assert_eq!(d1.mode, StatusMode::Hostile);
        assert!(!d1.apply_police_ignore);
        assert!(!d1.apply_everyone_ignore);
        assert!(!d1.calm_nearby_peds);
        assert_eq!(d1.cooldown_remaining_ms, 15_000);

        // Halfway through cooldown: still hostile, 5s remaining.
        let d2 = st.evaluate(20_000, 0, cfg);
        assert_eq!(d2.mode, StatusMode::Hostile);
        assert_eq!(d2.cooldown_remaining_ms, 5_000);

        // At cooldown expiry (10_000 + 15_000): back to peaceful!
        let d3 = st.evaluate(25_000, 0, cfg);
        assert_eq!(d3.mode, StatusMode::Peaceful);
        assert!(d3.apply_police_ignore);
        assert!(d3.apply_everyone_ignore);
        assert!(d3.calm_nearby_peds);
        assert_eq!(d3.cooldown_remaining_ms, 0);
        assert_eq!(st.last_reason, HostileReason::None);
    }

    #[test]
    fn wanted_earned_after_hostility_is_never_cleared_even_after_cooldown() {
        let cfg = OpenCarryConfig::default(); // 15s cooldown
        let mut st = PeacefulState::default();

        // Player shoots someone at t=5_000 and gets 1 star at t=6_000.
        st.record_hostile(5_000, HostileReason::FiredWeapon);
        let d1 = st.evaluate(6_000, 1, cfg);
        assert_eq!(d1.mode, StatusMode::Hostile);
        assert!(!d1.clear_one_star_spike);
        assert!(st.had_legit_wanted);

        // Even 30s later (past the 15s cooldown), while still wanted (1 star), NEVER clear!
        let d2 = st.evaluate(35_000, 1, cfg);
        assert_eq!(d2.mode, StatusMode::Hostile);
        assert!(!d2.clear_one_star_spike);
        assert!(!d2.apply_police_ignore);

        // Once the player evades police and wanted level returns to 0, peaceful resumes.
        let d3 = st.evaluate(36_000, 0, cfg);
        assert_eq!(d3.mode, StatusMode::Peaceful);
        assert!(!st.had_legit_wanted);
    }

    #[test]
    fn peaceful_one_star_open_carry_spike_is_cleared_when_block_911_on() {
        let cfg = OpenCarryConfig::default();
        let mut st = PeacefulState::default();

        // Player is completely peaceful (no hostility), gets a 1-star open-carry report.
        let d1 = st.evaluate(5_000, 1, cfg);
        assert_eq!(d1.mode, StatusMode::Peaceful);
        assert!(d1.clear_one_star_spike);
        assert!(d1.apply_police_ignore);

        // If block_911 is OFF, do NOT clear the 1-star wanted level.
        let cfg_no_911 = OpenCarryConfig {
            block_911: false,
            ..Default::default()
        };
        let d2 = st.evaluate(6_000, 1, cfg_no_911);
        assert_eq!(d2.mode, StatusMode::Hostile);
        assert!(!d2.clear_one_star_spike);
    }

    #[test]
    fn two_or_more_stars_always_marks_hostile_and_never_clears() {
        let cfg = OpenCarryConfig::default();
        let mut st = PeacefulState::default();

        let d1 = st.evaluate(10_000, 2, cfg);
        assert_eq!(d1.mode, StatusMode::Hostile);
        assert!(!d1.clear_one_star_spike);
        assert!(!d1.apply_police_ignore);
        assert!(st.had_legit_wanted);
        assert_eq!(st.last_reason, HostileReason::WantedActive);
    }

    #[test]
    fn sub_toggles_control_police_and_civilian_flags_independently() {
        let mut st = PeacefulState::default();

        let only_civs = OpenCarryConfig {
            enabled: true,
            calm_civilians: true,
            block_911: false,
            cooldown_idx: DEFAULT_COOLDOWN_IDX,
        };
        let d1 = st.evaluate(1_000, 0, only_civs);
        assert_eq!(d1.mode, StatusMode::Peaceful);
        assert!(!d1.apply_police_ignore);
        assert!(d1.apply_everyone_ignore);
        assert!(d1.calm_nearby_peds);

        let only_911 = OpenCarryConfig {
            enabled: true,
            calm_civilians: false,
            block_911: true,
            cooldown_idx: DEFAULT_COOLDOWN_IDX,
        };
        let d2 = st.evaluate(2_000, 0, only_911);
        assert_eq!(d2.mode, StatusMode::Peaceful);
        assert!(d2.apply_police_ignore);
        assert!(!d2.apply_everyone_ignore);
        assert!(!d2.calm_nearby_peds);
    }

    #[test]
    fn cooldown_presets_cycle_cleanly() {
        let mut cfg = OpenCarryConfig::default();
        assert_eq!(cfg.cooldown_ms(), 15_000);
        assert_eq!(cfg.cooldown_label(), "15s");

        cfg.cycle_cooldown();
        assert_eq!(cfg.cooldown_ms(), 30_000);
        assert_eq!(cfg.cooldown_label(), "30s");

        cfg.cycle_cooldown();
        assert_eq!(cfg.cooldown_ms(), 60_000);
        assert_eq!(cfg.cooldown_label(), "60s");

        cfg.cycle_cooldown();
        assert_eq!(cfg.cooldown_ms(), 10_000);
        assert_eq!(cfg.cooldown_label(), "10s");

        cfg.cycle_cooldown();
        assert_eq!(cfg.cooldown_ms(), 15_000);
    }

    #[test]
    fn aim_cone_detects_direct_aim_and_rejects_side_peds() {
        let cam_pos = Vec3::new(0.0, 0.0, 1.6);
        let cam_dir = Vec3::new(0.0, 1.0, 0.0);

        // Clerk directly ahead at 8m (torso z ~ 1.45)
        let clerk_ahead = Vec3::new(0.0, 8.0, 1.0);
        assert!(is_in_aim_cone(
            cam_pos,
            cam_dir,
            clerk_ahead,
            AIM_CONE_MAX_DIST_M,
            AIM_CONE_MIN_COS
        ));

        // Bystander 5m off to the right
        let bystander_side = Vec3::new(5.0, 8.0, 1.0);
        assert!(!is_in_aim_cone(
            cam_pos,
            cam_dir,
            bystander_side,
            AIM_CONE_MAX_DIST_M,
            AIM_CONE_MIN_COS
        ));

        // Ped behind the player
        let ped_behind = Vec3::new(0.0, -5.0, 1.0);
        assert!(!is_in_aim_cone(
            cam_pos,
            cam_dir,
            ped_behind,
            AIM_CONE_MAX_DIST_M,
            AIM_CONE_MIN_COS
        ));
    }

    #[test]
    fn ped_health_tracker_detects_melee_damage_and_ignores_ambient_far_damage() {
        let mut tracker = PedHealthTracker::default();
        let clerk = (0x1000usize, 1u32);
        let far_ped = (0x2000usize, 2u32);

        // Initial baseline: no damage reported.
        assert!(!tracker.update_and_detect_damage(
            &[(clerk, 200.0, true, 2.0), (far_ped, 200.0, true, 30.0)],
            false,
            0.0,
        ));

        // Far ped hurt by something unrelated while player isn't attacking: NOT hostile.
        assert!(!tracker.update_and_detect_damage(
            &[(clerk, 200.0, true, 2.0), (far_ped, 150.0, true, 30.0)],
            false,
            0.0,
        ));

        // Nearby clerk loses health within melee range: hostile!
        assert!(tracker.update_and_detect_damage(
            &[(clerk, 170.0, true, 2.0), (far_ped, 150.0, true, 30.0)],
            false,
            0.0,
        ));
    }

    #[test]
    fn peaceful_clamps_max_wanted_disables_dispatch_and_suppresses_events() {
        let cfg = OpenCarryConfig::default();
        let mut st = PeacefulState::default();

        let dec = st.evaluate(1_000, 0, cfg);
        assert_eq!(dec.mode, StatusMode::Peaceful);
        assert!(dec.clamp_max_wanted);
        assert!(dec.disable_cop_dispatch);
        assert!(dec.suppress_events);

        // On firing, every protection layer drops immediately.
        st.record_hostile(2_000, HostileReason::FiredWeapon);
        let hostile = st.evaluate(2_000, 0, cfg);
        assert_eq!(hostile.mode, StatusMode::Hostile);
        assert!(!hostile.clamp_max_wanted);
        assert!(!hostile.disable_cop_dispatch);
        assert!(!hostile.suppress_events);
    }

    #[test]
    fn reassert_helper_reapplies_when_game_clears_flag() {
        // Not owned yet -> must apply.
        assert!(needs_enable_reassert(Some(false), false));
        assert!(needs_enable_reassert(Some(true), false));
        // Owned and still live -> no redundant write.
        assert!(!needs_enable_reassert(Some(true), true));
        // Owned, but game script cleared it back to false -> MUST re-apply!
        assert!(needs_enable_reassert(Some(false), true));
        // Live read failed / unavailable -> re-apply defensively.
        assert!(needs_enable_reassert(None, true));
    }

    #[test]
    fn sub_toggles_keep_event_suppression_only_when_any_protection_enabled() {
        let mut st = PeacefulState::default();

        let none = OpenCarryConfig {
            enabled: true,
            calm_civilians: false,
            block_911: false,
            cooldown_idx: DEFAULT_COOLDOWN_IDX,
        };
        let d_none = st.evaluate(1_000, 0, none);
        assert!(!d_none.clamp_max_wanted);
        assert!(!d_none.disable_cop_dispatch);
        assert!(!d_none.suppress_events);

        let only_civs = OpenCarryConfig {
            enabled: true,
            calm_civilians: true,
            block_911: false,
            cooldown_idx: DEFAULT_COOLDOWN_IDX,
        };
        let d_civs = st.evaluate(2_000, 0, only_civs);
        assert!(!d_civs.clamp_max_wanted);
        assert!(!d_civs.disable_cop_dispatch);
        assert!(d_civs.suppress_events);
    }
}
