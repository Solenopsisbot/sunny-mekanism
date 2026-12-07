// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The MekaSuit's damage absorption (`ItemMekaSuitArmor.getDamageAbsorbed`).
//!
//! The rule has two halves and they are tried in this order:
//!
//! 1. **Modules first.** Any enabled module on a worn piece that answers
//!    [`CustomModule::damage_absorb_info`] may absorb its own fraction for its own energy cost —
//!    the inhalation purification unit's `0.3` of preventable magic at 200 FE per point, for
//!    example. This runs before the armour's own share, so a module that fully absorbs a hit
//!    leaves the suit's energy untouched.
//! 2. **The pieces.** What is left is split across the four pieces in slot order, each absorbing
//!    `armorAbsorption * absorbRatio` of the hit while it has energy to pay for it: `0.15` for the
//!    helmet and boots, `0.3` for the leggings, `0.4` for the chestplate. `absorbRatio` is the
//!    damage type's own ratio from the `mekanism:mekasuit_absorption` data map, or
//!    `mekaSuitUnspecifiedDamageRatio` when the map has no row for it.
//!
//! A damage type in `minecraft:bypasses_armor` gets nothing beyond the module half unless it is
//! also in `mekanism:mekasuit_always_supported`, and a technical damage type
//! (`neoforge:is_technical`) gets nothing at all.
//!
//! The energy for both halves comes from each piece's own `sunrise:item_energy` handler, paid
//! inside the caller's transaction, so a refused hit costs nothing.

use mekanism_api::{datamaps::MekaSuitAbsorption, gear::AnyModule};
use mekanism_capabilities::ITEM_ENERGY;
use mekanism_config::MekanismConfig;
use mekanism_util::item_access::for_entity_slot;
use mod_api::{
    EntityRef, EquipmentSlot, Host, HurtSource, ServerHost, TransactionContext, TransactionError,
};

/// The `mekanism:module_containers_armor` item tag.
pub const MODULE_CONTAINERS_ARMOR: &str = "mekanism:module_containers_armor";

/// The `mekanism:mekasuit_absorption` damage-type data map, whose value is `{absorption: <ratio>}`.
pub const MEKASUIT_ABSORPTION_MAP: &str = MekaSuitAbsorption::ID;

/// `MekanismAPITags.DamageTypes.MEKASUIT_ALWAYS_SUPPORTED`.
pub const MEKASUIT_ALWAYS_SUPPORTED: &str = "mekanism:mekasuit_always_supported";

/// `Tags.DamageTypes.IS_TECHNICAL`.
pub const IS_TECHNICAL: &str = "neoforge:is_technical";

/// `DamageTypeTags.BYPASSES_ARMOR`.
pub const BYPASSES_ARMOR: &str = "minecraft:bypasses_armor";

/// A worn piece's own share of a hit (`getAbsorption`), by slot.
///
/// The values are scaled off netherite's defence values: a full humanoid set is about 20 armour
/// points, so 3/20 for the head and feet, 6/20 for the legs, 8/20 for the chest; a body (an
/// animal's armour slot) uses almost everything.
pub fn armor_absorption(slot: EquipmentSlot) -> f32 {
    match slot {
        EquipmentSlot::Head | EquipmentSlot::Feet => 0.15,
        EquipmentSlot::Chest => 0.4,
        EquipmentSlot::Legs => 0.3,
        EquipmentSlot::Body => 0.95,
        _ => 0.0,
    }
}

/// The energy one point of damage costs a piece (`getEnergyCost`), by slot.
pub fn energy_cost(slot: EquipmentSlot) -> i32 {
    let gear = MekanismConfig::gear();
    match slot {
        EquipmentSlot::Head => gear.meka_suit_helmet_energy_usage_damage.get(),
        // The chestplate's cost is reused for a body.
        EquipmentSlot::Chest | EquipmentSlot::Body => {
            gear.meka_suit_chestplate_energy_usage_damage.get()
        }
        EquipmentSlot::Legs => gear.meka_suit_leggings_energy_usage_damage.get(),
        EquipmentSlot::Feet => gear.meka_suit_boots_energy_usage_damage.get(),
        _ => 0,
    }
}

/// The four humanoid armour slots, in the order Java's `EquipmentSlotGroup.ARMOR` loops them.
pub const ARMOR_SLOTS: [EquipmentSlot; 4] = [
    EquipmentSlot::Feet,
    EquipmentSlot::Legs,
    EquipmentSlot::Chest,
    EquipmentSlot::Head,
];

/// What one absorbing piece costs: its energy handler, its share and its energy per point.
pub struct Piece {
    /// The slot.
    pub slot: EquipmentSlot,
    /// Its share of the hit (`getAbsorption`).
    pub armor_absorption: f32,
    /// Its energy per point of absorbed damage (`getEnergyCost`).
    pub energy_cost: i32,
}

impl Piece {
    /// The piece for `slot`.
    pub fn new(slot: EquipmentSlot) -> Self {
        Self {
            slot,
            armor_absorption: armor_absorption(slot),
            energy_cost: energy_cost(slot),
        }
    }
}

/// `absorbDamage`: how much of `amount` `absorption` may take, and what that costs.
///
/// Returns the fraction of the *whole hit* the piece absorbs. The energy left over from a partial
/// payment scales the absorption down proportionally, so a nearly empty piece still absorbs a
/// little instead of nothing.
pub fn absorb_damage(
    amount: f32,
    absorption: f32,
    current_absorbed: f32,
    energy_cost: i32,
    extract: impl FnOnce(u32) -> u32,
) -> f32 {
    // Cap the amount that we can absorb to how much we have left to absorb.
    let absorption = absorption.min(1.0 - current_absorbed);
    let to_absorb = amount * absorption;
    if to_absorb > 0.0 {
        let usage = crate::ceil_f32(energy_cost as f32 * to_absorb);
        if usage == 0 {
            // No energy is actually needed to absorb the damage, either because of the config or
            // how small the amount to absorb is.
            return absorption;
        }
        let energy_used = extract(usage.max(0) as u32);
        if energy_used as i32 >= usage {
            return absorption;
        } else if energy_used > 0 {
            let absorbed_percent = energy_used as f32 / usage as f32;
            return absorption * absorbed_percent;
        }
    }
    0.0
}

/// The ratio a damage type is absorbed at, or `None` when the type is not absorbable at all.
///
/// `bypasses_armor` types are refused unless they are `mekasuit_always_supported`, technical types
/// are always refused, and the data map's own ratio wins over the config's default.
pub fn absorb_ratio(host: &dyn Host, damage_type: &str) -> Option<f32> {
    if in_damage_tag(host, damage_type, IS_TECHNICAL) {
        return None;
    }
    if !in_damage_tag(host, damage_type, MEKASUIT_ALWAYS_SUPPORTED)
        && in_damage_tag(host, damage_type, BYPASSES_ARMOR)
    {
        return None;
    }
    let ratio = data_map_ratio(host, damage_type)
        .inspect_err(|e| log::error!("reading damage absorption for {damage_type}: {e:?}"))
        .ok()?
        .unwrap_or_else(|| {
            MekanismConfig::gear()
                .meka_suit_unspecified_damage_ratio
                .get()
        });
    (ratio != 0.0).then_some(ratio)
}

/// The data map's `absorption` for `damage_type`, if it has a row.
pub fn data_map_ratio(
    host: &dyn Host,
    damage_type: &str,
) -> Result<Option<f32>, mod_api::DataMapError> {
    let value = mod_api::data_map_value(
        host,
        "minecraft:damage_type",
        damage_type,
        MEKASUIT_ABSORPTION_MAP,
    )?;
    Ok(value
        .and_then(MekaSuitAbsorption::from_tag)
        .map(MekaSuitAbsorption::absorption))
}

/// Whether `damage_type` is in tag `tag` (`DamageSource.is`).
fn in_damage_tag(host: &dyn Host, damage_type: &str, tag: &str) -> bool {
    let Ok(id) = mod_api::Identifier::parse(damage_type) else {
        return false;
    };
    let entry = mod_api::RegistryEntry::new(
        mod_api::Identifier::parse("minecraft:damage_type").expect("static registry id"),
        id,
    );
    host.registry_entry_in_tag(&entry, tag).unwrap_or(false)
}

/// Whether `entity` wears a module container in `slot` (`itemType.is(MODULE_CONTAINERS_ARMOR)`).
pub fn wears_module_container(host: &dyn Host, entity: EntityRef, slot: EquipmentSlot) -> bool {
    let Some(living) = living_of(host, entity) else {
        return false;
    };
    let Some(item) = living.with_equipment(host, slot, |view| view.item()) else {
        return false;
    };
    let Some(id) = item.id(host) else {
        return false;
    };
    let Ok(id) = mod_api::Identifier::parse(id) else {
        return false;
    };
    let entry = mod_api::RegistryEntry::new(
        mod_api::Identifier::parse("minecraft:item").expect("static registry id"),
        id,
    );
    host.registry_entry_in_tag(&entry, MODULE_CONTAINERS_ARMOR)
        .unwrap_or(false)
}

/// Narrows an entity handle to a living one (`entity instanceof LivingEntity`).
pub fn living_of(host: &dyn Host, entity: EntityRef) -> Option<mod_api::LivingRef> {
    mekanism_radiation::util::living_of(host, entity)
}

/// The absorbable ratio for `source` against `entity`, or `None` when the suit cannot absorb it.
pub fn can_absorb(host: &dyn Host, damage_type: &str) -> Option<f32> {
    absorb_ratio(host, damage_type)
}

/// The energy handler of a worn piece.
fn piece_energy(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    slot: EquipmentSlot,
) -> Option<mod_api::Capability<dyn mod_api::EnergyHandler>> {
    let place = for_entity_slot(entity, slot);
    place.capability(host, &ITEM_ENERGY)
}

/// `ItemMekaSuitArmor.getDamageAbsorbed`: the fraction of `amount` the suit absorbs, paid from the
/// pieces' energy inside `tx`.
///
pub fn get_damage_absorbed(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    entity: EntityRef,
    source: &HurtSource<'_>,
    amount: f32,
) -> f32 {
    if amount <= 0.0 {
        return 0.0;
    }
    let mut ratio_absorbed = 0.0f32;
    let mut pieces: Vec<Piece> = Vec::new();
    // Modules first, allowing them to absorb damage if they can.
    for slot in ARMOR_SLOTS {
        if !wears_module_container(host, entity, slot) {
            continue;
        }
        if piece_energy(host, entity, slot).is_none() {
            continue;
        }
        let Some(living) = living_of(host, entity) else {
            continue;
        };
        let Some(stack) = living
            .with_equipment(host, slot, |view| view.project())
            .flatten()
        else {
            continue;
        };
        let container = crate::helper::Helper::global().container_unchecked(host, &stack);
        for module in container.module_list() {
            if !module.is_enabled() {
                continue;
            }
            let Some(info) = module.custom_instance().damage_absorb_info(module, source) else {
                continue;
            };
            let Some(handler) = piece_energy(host, entity, slot) else {
                continue;
            };
            ratio_absorbed += absorb_damage(
                amount,
                info.absorption_ratio,
                ratio_absorbed,
                info.energy_cost,
                |usage| {
                    handler.extract(host, tx, usage).unwrap_or_else(
                        |error: TransactionError<mod_api::Overanswered>| {
                            log::error!("MekaSuit energy extraction refused: {error:?}");
                            0
                        },
                    )
                },
            );
            if ratio_absorbed >= 1.0 {
                break;
            }
        }
        pieces.push(Piece::new(slot));
        if ratio_absorbed >= 1.0 {
            break;
        }
    }
    if ratio_absorbed < 1.0
        && !pieces.is_empty()
        && let Some(ratio) = absorb_ratio(host, source.damage_type)
    {
        for piece in &pieces {
            let absorption = piece.armor_absorption * ratio;
            let Some(handler) = piece_energy(host, entity, piece.slot) else {
                continue;
            };
            ratio_absorbed += absorb_damage(
                amount,
                absorption,
                ratio_absorbed,
                piece.energy_cost,
                |usage| {
                    handler.extract(host, tx, usage).unwrap_or_else(
                        |error: TransactionError<mod_api::Overanswered>| {
                            log::error!("MekaSuit energy extraction refused: {error:?}");
                            0
                        },
                    )
                },
            );
            if ratio_absorbed >= 1.0 {
                break;
            }
        }
    }
    ratio_absorbed.min(1.0)
}

/// Mekanism's armor reduction modifier (CommonPlayerTickHandler.java:232–249).
/// Pay only for damage left after the preceding armor reduction.
pub fn suit_armor_reduction(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    entity: EntityRef,
    source: &HurtSource<'_>,
    container: &mut mod_api::DamageContainer<'_>,
    reduction: f32,
) -> f32 {
    let damage = container.new_damage();
    if damage <= reduction {
        return reduction;
    }
    let ratio = get_damage_absorbed(host, tx, entity, source, damage - reduction);
    paid_reduction(damage, reduction, ratio, || {
        container.set_should_cause_side_effects(false)
    })
}

fn paid_reduction(damage: f32, reduction: f32, ratio: f32, suppress_effects: impl FnOnce()) -> f32 {
    if ratio >= 1.0 {
        suppress_effects();
        damage
    } else {
        reduction + (damage - reduction) * ratio
    }
}

/// The module half on its own, for a wearer whose pieces are not module containers: `None` when no
/// worn module absorbs this damage type.
pub fn module_absorb(modules: &[&dyn AnyModule], damage_type: &str) -> Option<f32> {
    let source = HurtSource {
        damage_type,
        causing: 0,
        direct: 0,
        direct_type: None,
        position: None,
    };
    modules
        .iter()
        .filter(|module| module.is_enabled())
        .flat_map(|module| {
            module
                .custom_instance()
                .damage_absorb_info(*module, &source)
        })
        .map(|info| info.absorption_ratio)
        .reduce(f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fully_funded_reduction_suppresses_hit_effects() {
        // CommonPlayerTickHandler.java:234–247 and ItemMekaSuitArmor.java:456–479:
        // two points past armor at 200 FE each. Exactly 400 FE stops the whole hit.
        for (energy, expected_reduction, expected_effects) in [(400, 3.0, false), (200, 2.0, true)]
        {
            let ratio = absorb_damage(2.0, 1.0, 0.0, 200, |needed| needed.min(energy));
            let mut effects = true;
            assert_eq!(
                paid_reduction(3.0, 1.0, ratio, || effects = false),
                expected_reduction
            );
            assert_eq!(effects, expected_effects);
        }
    }

    #[test]
    fn suit_reads_the_loaded_damage_type_ratio() {
        // MekaSuitAbsorption.CODEC accepts a scalar or the named field, including zero.
        let mut host = mod_api::testing::FakeHost::new();
        host.data_maps.set(
            "minecraft:damage_type",
            MEKASUIT_ABSORPTION_MAP,
            &[
                (
                    "minecraft:sonic_boom",
                    mod_api::Tag::compound([(
                        "absorption",
                        mod_api::Tag::Double(0.75_f64.to_bits()),
                    )]),
                ),
                ("minecraft:fall", mod_api::Tag::Int(0)),
            ],
        );
        assert_eq!(
            data_map_ratio(&host, "minecraft:sonic_boom").unwrap(),
            Some(0.75)
        );
        assert_eq!(data_map_ratio(&host, "minecraft:fall").unwrap(), Some(0.0));
        assert_eq!(data_map_ratio(&host, "minecraft:lava").unwrap(), None);
    }

    #[test]
    fn armor_absorption_matches_mekanism() {
        assert_eq!(armor_absorption(EquipmentSlot::Head), 0.15);
        assert_eq!(armor_absorption(EquipmentSlot::Feet), 0.15);
        assert_eq!(armor_absorption(EquipmentSlot::Legs), 0.3);
        assert_eq!(armor_absorption(EquipmentSlot::Chest), 0.4);
        assert_eq!(armor_absorption(EquipmentSlot::Body), 0.95);
    }

    #[test]
    fn a_full_piece_absorbs_its_share_and_pays_for_it() {
        let mut paid = 0;
        // 10 damage, the chestplate's 0.4, at 200 FE a point: 4 damage means 800 FE.
        let absorbed = absorb_damage(10.0, 0.4, 0.0, 200, |usage| {
            paid = usage;
            usage
        });
        assert_eq!(absorbed, 0.4);
        assert_eq!(paid, 800);
    }

    #[test]
    fn a_partial_payment_scales_the_absorption() {
        let absorbed = absorb_damage(10.0, 0.4, 0.0, 200, |_| 400);
        assert!((absorbed - 0.2).abs() < 1e-6);
    }

    #[test]
    fn an_empty_piece_absorbs_nothing_and_absorption_stops_at_one() {
        assert_eq!(absorb_damage(10.0, 0.4, 0.0, 200, |_| 0), 0.0);
        // Already 0.9 absorbed, so at most 0.1 more — as `Math.min(1 - currentAbsorbed,
        // absorption)` (`ItemMekaSuitArmor.java:458`) computes it in `float`, which is
        // `0.100000024` and not `0.1`.
        assert_eq!(absorb_damage(10.0, 0.4, 0.9, 0, |_| 0), 1.0f32 - 0.9f32);
    }

    #[test]
    fn zero_energy_cost_absorbs_without_paying() {
        assert_eq!(absorb_damage(10.0, 0.25, 0.0, 0, |_| 0), 0.25);
    }
}
