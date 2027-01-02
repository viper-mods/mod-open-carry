//! GTA VI 1.0.2.1. Probe current equipment only, never inventory or pending draws.
use viper::{Game, Ped};
use viper_rt::command::{self, Args, Handle};
use viper_rt::layout::game::GET_CURRENT_PED_WEAPON;

// GET_CURRENT_PED_WEAPON (0x213CCD0) and GET_CURRENT_PED_WEAPON_ENTITY_INDEX
// (0x213CE40) use mask 0x60F and the same slot map at 0x670EC90. Only 0/1
// have hand fallback. The other four are candidates, not verified bone IDs.
const NON_HAND_SLOTS: [i32; 4] = [2, 3, 9, 10];
const GET_WEAPONTYPE_GROUP: u64 = 0xAE66_00DA_1235_EB35;
const GET_CURRENT_PED_WEAPON_ENTITY_INDEX: u64 = 0x650F_4A03_C4C6_F56C;
const IS_ENTITY_VISIBLE: u64 = 0x805B_FB35_0036_9134;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Carry {
    InHand,
    OnBack(i32),
    Vehicle,
    BackDisabled,
    NoVisibleWeapon,
    Unavailable,
}

impl Carry {
    pub(super) fn active(self) -> bool {
        matches!(self, Self::InHand | Self::OnBack(_))
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::InHand => "In hand",
            Self::OnBack(_) => "On back",
            Self::Vehicle => "In vehicle",
            Self::BackDisabled => "Back carry off",
            Self::NoVisibleWeapon => "No visible weapon",
            Self::Unavailable => "Unavailable",
        }
    }
}

pub(super) fn detect(
    g: &Game<'_>,
    me: &Ped<'_>,
    armed: bool,
    in_vehicle: bool,
    enabled: bool,
) -> Carry {
    let mut handle = None;
    classify(armed, in_vehicle, enabled, |slot| {
        let ped = (*handle.get_or_insert_with(|| me.handle().ok()))?;
        visible_long_gun(g, ped, slot)
    })
}

fn classify(
    armed: bool,
    in_vehicle: bool,
    enabled: bool,
    mut probe: impl FnMut(i32) -> Option<bool>,
) -> Carry {
    if in_vehicle {
        return Carry::Vehicle;
    }
    if armed {
        return Carry::InHand;
    }
    if !enabled {
        return Carry::BackDisabled;
    }
    let mut fallback = Carry::NoVisibleWeapon;
    for slot in NON_HAND_SLOTS {
        match probe(slot) {
            Some(true) => return Carry::OnBack(slot),
            Some(false) => (),
            None => fallback = Carry::Unavailable,
        }
    }
    fallback
}

fn long_gun(group: u32) -> bool {
    // viper_layout::game::WEAPON_GROUPS: rifle, shotgun, sniper, machine gun.
    matches!(group, 0x39D5_C192 | 0x3343_1399 | 0xB7BB_D827 | 0x451B_04BC)
}

fn visible_long_gun(g: &Game<'_>, ped: Handle, slot: i32) -> Option<bool> {
    let mut weapon = 0u32;
    let mut args = Args::new();
    args.handle(ped).ptr(&mut weapon).i32(slot).bool(false);
    // SAFETY: same ABI as Ped::weapon_in_hand, live output, current slot only.
    if !unsafe { command::call(&GET_CURRENT_PED_WEAPON, &args, 1) }.bool() || weapon == 0 {
        return Some(false);
    }
    let mut args = Args::new();
    args.u32(weapon);
    // SAFETY: 0x4A87C60 (u32) -> u32, weapon metadata lookup only.
    let group = unsafe { g.call_by_hash(GET_WEAPONTYPE_GROUP, &args, 1) }?.u32();
    if !long_gun(group) {
        return Some(false);
    }
    let mut args = Args::new();
    args.handle(ped).i32(slot);
    // SAFETY: 0x4A82850 (Handle, i32) -> two-slot Handle, resolves the
    // equipment record's live entity through the pool, no current script.
    let entity = unsafe { g.call_by_hash(GET_CURRENT_PED_WEAPON_ENTITY_INDEX, &args, 2) }?.handle();
    if entity.is_none() {
        return Some(false);
    }
    let mut args = Args::new();
    args.handle(entity);
    // SAFETY: 0x3C0E7D0 (Handle) -> bool, reads entity visibility bit.
    Some(unsafe { g.call_by_hash(IS_ENTITY_VISIBLE, &args, 1) }?.bool())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_non_hand_equipment_can_add_back_carry() {
        let mut queried = Vec::new();
        assert_eq!(
            classify(false, false, true, |s| {
                queried.push(s);
                Some(false)
            }),
            Carry::NoVisibleWeapon
        );
        assert_eq!(queried, [2, 3, 9, 10]);
        for slot in queried {
            assert_eq!(
                classify(false, false, true, |s| Some(s == slot)),
                Carry::OnBack(slot)
            );
        }
        assert_eq!(classify(false, false, true, |_| None), Carry::Unavailable);
        assert!(!Carry::Unavailable.active());
    }

    #[test]
    fn skip_probes_in_vehicle_in_hand_or_when_disabled() {
        let skip = |_| panic!("unexpected slot probe");
        assert_eq!(classify(true, true, true, skip), Carry::Vehicle);
        assert_eq!(classify(false, true, true, skip), Carry::Vehicle);
        assert_eq!(classify(true, false, true, skip), Carry::InHand);
        assert_eq!(classify(false, false, false, skip), Carry::BackDisabled);
    }

    #[test]
    fn group_allowlist_matches_sdk() {
        for (hash, name) in viper_rt::layout::game::WEAPON_GROUPS {
            assert_eq!(
                long_gun(hash),
                matches!(name, "Rifle" | "Shotgun" | "Sniper" | "Machine gun")
            );
        }
        assert!(!long_gun(0));
    }
}
