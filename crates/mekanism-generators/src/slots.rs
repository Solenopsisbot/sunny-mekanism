// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's fuel slot (`mekanism.generators.common.slot.FluidFuelInventorySlot`).
//!
//! A fluid container slot that also accepts raw fuel items: a lava bucket empties into the heat
//! generator's tank as a bucket of lava, and a piece of biofuel or a block of it converts into the
//! bio generator's bioethanol. Java extends `FluidInventorySlot` and overrides its two automation
//! predicates plus `fillOrBurn`, which is the only place the conversion happens:
//!
//! 1. if the item is a fluid container, empty it into the tank (the inherited behaviour);
//! 2. otherwise, if the item is fuel and its whole value fits in the tank's remaining space,
//!    consume one item and insert that much fuel.
//!
//! The predicates: manual and internal interaction always see the slot; external extraction is
//! allowed only for an item that is *not* fuel and cannot fill the tank (so a hopper cannot pull
//! the fuel back out), and external insertion only for fuel or a fluid container.
//!
//! `FluidInventorySlot`'s constructor is crate-private in `mekanism-inventory`, so the slot itself
//! is built there and the conversion is [`fill_or_burn`], which takes it. The gap is recorded in
//! `docs/gaps/port-f1a.md`.

use crate::config::BUCKET_VOLUME;
use mekanism_api::automation_type::AutomationType;
use mekanism_inventory::slot::FluidInventorySlot;
use mekanism_inventory::slot::basic::consume_and_replace;
use mod_api::{FluidIdentity, FluidResource, FluidStack, ServerHost};
use std::sync::Arc;

/// The heat generator's tank fluid (`Fluids.LAVA`).
pub const LAVA_FLUID: &str = "minecraft:lava";

/// Whether `fluid` is in the fluid tag `tag` (`FluidState.is(TagKey)`), which is how a tank's
/// validator asks for lava or bioethanol.
pub fn fluid_in(
    host: &dyn mod_api::Host,
    fluid: &FluidResource,
    tag: mekanism_api::tags::TagId<mod_api::FluidKey>,
) -> bool {
    let Some(key) = fluid.fluid().key() else {
        return false;
    };
    let Some(tag) = tag.resolve(host.tags()) else {
        return false;
    };
    key.is_in_tag(host.tags(), tag) == Some(true)
}

/// The bio generator's fuel fluid (`GeneratorsFluids.BIOETHANOL`).
pub const BIOETHANOL_FLUID: &str = "mekanismgenerators:bioethanol";

/// `FluidType.BUCKET_VOLUME`, the divisor in the heat generator's fuel value.
pub const BUCKET: i32 = BUCKET_VOLUME as i32;

/// The heat generator's fuel value for an item: `BUCKET_VOLUME * burnTime(item) /
/// burnTime(lava bucket)` — how many mB of lava the item is worth
/// (`TileEntityHeatGenerator.getInitialInventory`).
///
/// Integer division, as Java's `int` arithmetic: a plank (300 ticks over a lava bucket's 20 000) is
/// worth 15 mB.
pub fn heat_fuel_value(burn_ticks: i32, lava_bucket_burn_ticks: i32) -> i32 {
    if lava_bucket_burn_ticks == 0 {
        return 0;
    }
    BUCKET * burn_ticks / lava_bucket_burn_ticks
}

/// The bio generator's fuel value for an item: `bioFuelPerItem`, or nine times it for a biofuel
/// block (`TileEntityBioGenerator.biofuelFromItem`).
pub fn bio_fuel_value(per_item: i32, is_bio_fuel: bool, is_bio_block: bool) -> i32 {
    if is_bio_fuel {
        per_item
    } else if is_bio_block {
        9 * per_item
    } else {
        0
    }
}

/// `FluidFuelInventorySlot.forFuel`'s extraction rule: manual and internal interaction always see
/// the slot; external extraction only for an item that is not fuel and cannot fill the tank.
pub fn can_extract(is_fuel: bool, can_fill: bool, automation_type: AutomationType) -> bool {
    if !automation_type.is_external() {
        return true;
    }
    !is_fuel && !can_fill
}

/// `FluidFuelInventorySlot.forFuel`'s insertion rule: internal interaction always sees the slot;
/// otherwise the item must be fuel or a fluid container.
pub fn can_insert(is_fuel: bool, can_fill: bool, automation_type: AutomationType) -> bool {
    automation_type.is_internal() || is_fuel || can_fill
}

/// What the fuel slot computes for one item (`FluidFuelCalculator`).
///
/// Java passes `(ServerLevel, BlockEntity, ItemResource)`; the port takes the host and the item
/// resource, because the two calculators it has need only a cooking-fuel read and two tags.
pub type FluidFuelCalculator =
    Arc<dyn Fn(&mut dyn ServerHost, &mod_api::ItemResource) -> i32 + Send + Sync>;

/// The [`FluidResource`] of `amount` of `fluid_id`, or `None` for an unknown fluid.
pub fn fluid_resource(fluid_id: &str, amount: i32) -> Option<FluidResource> {
    let identity = FluidIdentity::of_name(fluid_id)?;
    Some(FluidResource::of(&FluidStack {
        fluid: identity,
        amount: amount as u32,
        components: None,
    }))
}

/// Fills the tank from the fuel slot, converting a raw fuel item when the item is not a fluid
/// container (`FluidFuelInventorySlot.fillOrBurn`).
///
/// `fuel_fluid` is the fluid a converted item becomes ([`LAVA_FLUID`] for the heat generator,
/// [`BIOETHANOL_FLUID`] for the bio generator). Returns whether the tank changed.
pub fn fill_or_burn(
    host: &mut dyn ServerHost,
    slot: &FluidInventorySlot,
    fuel_fluid: &str,
    fuel_value: &FluidFuelCalculator,
) -> bool {
    let base = slot.handler().base();
    if base.is_empty() {
        return false;
    }
    let tank = slot.tank();
    let needed = tank.needed_as_int(host, None).max(0);
    if needed == 0 {
        return false;
    }
    // First the inherited behaviour: empty a fluid container into the tank.
    if slot.fill_tank_in_place(host) {
        return true;
    }
    // Then the conversion: a raw fuel item worth at most the tank's remaining space.
    let Some(resource) = base.resource() else {
        return false;
    };
    let fuel = (fuel_value)(host, &resource);
    if fuel <= 0 || fuel > needed {
        return false;
    }
    let Some(fluid) = fluid_resource(fuel_fluid, fuel) else {
        return false;
    };
    match crate::generator::conditional_transfer(host, |host, tx| {
        if !consume_and_replace(host, base, tx, None)? {
            return Ok(None);
        }
        let inserted = tank.insert(&fluid, fuel, host, tx, AutomationType::Internal)?;
        Ok::<_, mekanism_api::resource::TransferError>((inserted == fuel).then_some(()))
    }) {
        Ok(result) => result.is_some(),
        Err(error) => {
            log::error!("Generator fuel conversion failed: {error:?}");
            false
        }
    }
}

/// The heat and bio generators' fuel slot and the energy slot every generator has
/// (`EnergyInventorySlot.drain(energyContainer(), listener, 143, 35)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotCoords {
    /// The slot's x in the menu.
    pub x: i32,
    /// The slot's y in the menu.
    pub y: i32,
}

impl SlotCoords {
    /// The heat, bio and gas generators' filler slot (`17, 35`).
    pub const FUEL: Self = Self { x: 17, y: 35 };
    /// The energy slot every generator has (`143, 35`).
    pub const ENERGY: Self = Self { x: 143, y: 35 };
}

/// The fuel slot's stack size (`ABSOLUTE_MAX_STACK_SIZE`, as a fluid container slot uses).
pub const SLOT_STACK_SIZE: u32 = 64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_heat_generators_fuel_value_divides_by_a_lava_bucket() {
        // A lava bucket's own burn time is 20 000 ticks, so a bucket is 1 000 mB and a plank
        // (300) is 1000 * 300 / 20000 = 15 mB.
        assert_eq!(heat_fuel_value(20_000, 20_000), BUCKET);
        assert_eq!(heat_fuel_value(300, 20_000), 15);
        assert_eq!(heat_fuel_value(0, 20_000), 0);
        // A zero divisor answers 0 instead of dividing by zero.
        assert_eq!(heat_fuel_value(300, 0), 0);
        // A block of coal (16 000 ticks) is 800 mB.
        assert_eq!(heat_fuel_value(16_000, 20_000), 800);
    }

    #[test]
    fn a_biofuel_block_is_worth_nine_items() {
        assert_eq!(bio_fuel_value(64, true, false), 64);
        assert_eq!(bio_fuel_value(64, false, true), 576);
        // The block tag and the item tag are separate: an item in both keeps the item's value.
        assert_eq!(bio_fuel_value(64, true, true), 64);
        assert_eq!(bio_fuel_value(64, false, false), 0);
        // The default per-item value times nine is the default tank size, 576 mB.
        assert_eq!(bio_fuel_value(64, false, true), 576);
    }

    #[test]
    fn the_automation_rules_match_the_java_predicates() {
        // External extraction: only a non-fuel that cannot fill the tank.
        assert!(!can_extract(true, true, AutomationType::External));
        assert!(!can_extract(false, true, AutomationType::External));
        assert!(can_extract(false, false, AutomationType::External));
        // Manual and internal interaction always see the slot.
        assert!(can_extract(true, true, AutomationType::Manual));
        assert!(can_extract(true, true, AutomationType::Internal));
        // Insertion: internal always, external only for fuel or a container.
        assert!(!can_insert(false, false, AutomationType::External));
        assert!(can_insert(true, false, AutomationType::External));
        assert!(can_insert(false, true, AutomationType::External));
        assert!(can_insert(false, false, AutomationType::Internal));
    }

    #[test]
    fn the_fuel_and_energy_slots_are_where_the_menus_draw_them() {
        assert_eq!(SlotCoords::FUEL, SlotCoords { x: 17, y: 35 });
        assert_eq!(SlotCoords::ENERGY, SlotCoords { x: 143, y: 35 });
        assert_eq!(SLOT_STACK_SIZE, 64);
    }
}
