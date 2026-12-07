// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Chemical tank constants and helpers (`mekanism.common.util.ChemicalUtils`).
//!
//! [`DumpMode`] mirrors `TileEntityChemicalTank.GasMode`; the tank itself is package C3, so the
//! mode enum stays here until that tile lands.

use mekanism_api::chemical::{ChemicalInstance, ChemicalResource, ITEM_CHEMICALS, ids};
use mekanism_api::math::clamp_to_long;
use mekanism_api::resource::ResourceContainer;
use mekanism_config::MekanismConfig;
use mod_api::{
    Host, Identifier, ItemPlace, LevelRef, ServerHost, TransactionContext, resource_util,
};

/// Fallback hydrogen fuel energy density (`ChemicalUtils.DEFAULT_HYDROGEN_ENERGY_DENSITY`).
pub const DEFAULT_HYDROGEN_ENERGY_DENSITY: i32 = 2;

/// Default fraction of tank capacity retained when dumping excess
/// (`GeneralConfig.dumpExcessKeepRatio`, `GeneralConfig.java:174`).
pub const DEFAULT_DUMP_EXCESS_KEEP_RATIO: f64 = 0.85;

/// Tank dumping mode corresponding to `TileEntityChemicalTank.GasMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DumpMode {
    Idle,
    DumpingExcess,
    Dumping,
}

/// Returns `chemical` as a transfer resource when the active datapack declares it, or `None` for a
/// chemical the game does not have (`ChemicalUtils.getResource`; Java's `ChemicalResource.EMPTY` is
/// `None` here).
pub fn get_resource(
    host: &dyn Host,
    level: LevelRef,
    chemical: &Identifier,
) -> Result<Option<ChemicalResource>, mod_api::DatapackReadError> {
    match level.datapack_read(
        host,
        mekanism_api::registries::keys::CHEMICAL,
        chemical.as_str(),
        &mut |_| {},
    ) {
        Ok(()) => Ok(ChemicalResource::of(chemical.clone())),
        Err(mod_api::DatapackReadError::MissingEntry) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Returns whether the chemical handler of `place`'s item holds `chemical`
/// (`ChemicalUtils.hasChemicalOfType(ItemAccess, Holder<Chemical>)`).
pub fn has_chemical_of_type(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
    chemical: &ChemicalResource,
) -> bool {
    let Some(handler) = place.capability(host, &ITEM_CHEMICALS) else {
        return false;
    };
    resource_util::contains(host, &handler, chemical)
}

/// Returns the `mekanism:chemical_fuel` energy density of `mekanism:hydrogen`, or `0` when the
/// loaded datapack has none (`ChemicalUtils.hydrogenEnergyDensity(HolderGetter.Provider)`).
pub fn hydrogen_energy_density(
    host: &dyn Host,
    level: LevelRef,
) -> Result<i32, mod_api::DatapackReadError> {
    let hydrogen = Identifier::parse(ids::HYDROGEN).expect("hydrogen id is valid");
    Ok(get_resource(host, level, &hydrogen)?
        .map_or(0, |resource| resource.fuel_energy_density(host)))
}

/// Computes the new chemical amount remaining after a dump step (`ChemicalUtils.dump`).
///
/// Returns `None` if no dumping should occur (`Idle`, empty tank, or amount already at/below
/// the excess keep threshold). `dump_excess_keep_ratio` is the pure formula's input; [`dump`]
/// passes `MekanismConfig.general.dumpExcessKeepRatio`.
pub fn compute_dumped_amount(
    mode: DumpMode,
    current_amount: i64,
    capacity: i64,
    dumping_amount: i64,
    dump_excess_rate: i64,
    dump_excess_keep_ratio: f64,
) -> Option<i64> {
    if mode == DumpMode::Idle || current_amount <= 0 {
        return None;
    }
    let to_dump = match mode {
        DumpMode::Idle => 0,
        DumpMode::Dumping => dumping_amount,
        DumpMode::DumpingExcess => {
            let target_level = clamp_to_long(capacity as f64 * dump_excess_keep_ratio);
            if target_level < current_amount {
                (current_amount - target_level).min(dump_excess_rate)
            } else {
                0
            }
        }
    };
    if to_dump > 0 {
        Some((current_amount - to_dump).max(0))
    } else {
        None
    }
}

/// Dumps from `container` in `dump_mode`, keeping `MekanismConfig.general.dumpExcessKeepRatio` of
/// its capacity when dumping the excess (`ChemicalUtils.dump(IChemicalTank, GasMode, long, long)`).
///
/// Returns the amount dumped (`0` when nothing was).
pub fn dump(
    host: &mut dyn ServerHost,
    tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    container: &dyn ResourceContainer<ChemicalResource>,
    dump_mode: DumpMode,
    dumping_amount: i64,
    dump_excess_rate: i64,
) -> i64 {
    let Some(chemical) = container.resource() else {
        return 0;
    };
    let amount = container.amount_as_long();
    let capacity = container.capacity_as_long(host, Some(&chemical));
    let Some(remaining) = compute_dumped_amount(
        dump_mode,
        amount,
        capacity,
        dumping_amount,
        dump_excess_rate,
        MekanismConfig::general().dump_excess_keep_ratio.get(),
    ) else {
        return 0;
    };
    let dumped = amount - remaining;
    if dumped > 0
        && container
            .set_contents_parts(Some(chemical), remaining, tx)
            .is_err()
    {
        return 0;
    }
    dumped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dump_calculation_matches_mekanism_modes() {
        // Idle never dumps
        assert_eq!(
            compute_dumped_amount(
                DumpMode::Idle,
                1000,
                1000,
                256,
                256,
                DEFAULT_DUMP_EXCESS_KEEP_RATIO
            ),
            None
        );
        // Dumping removes up to dumping_amount, clamped at 0
        assert_eq!(
            compute_dumped_amount(
                DumpMode::Dumping,
                1000,
                1000,
                256,
                128,
                DEFAULT_DUMP_EXCESS_KEEP_RATIO
            ),
            Some(744)
        );
        assert_eq!(
            compute_dumped_amount(
                DumpMode::Dumping,
                100,
                1000,
                256,
                128,
                DEFAULT_DUMP_EXCESS_KEEP_RATIO
            ),
            Some(0)
        );
        // DumpingExcess retains 85% of 1000 (= 850)
        assert_eq!(
            compute_dumped_amount(
                DumpMode::DumpingExcess,
                850,
                1000,
                256,
                256,
                DEFAULT_DUMP_EXCESS_KEEP_RATIO
            ),
            None
        );
        assert_eq!(
            compute_dumped_amount(
                DumpMode::DumpingExcess,
                950,
                1000,
                256,
                64,
                DEFAULT_DUMP_EXCESS_KEEP_RATIO
            ),
            Some(886)
        );
        assert_eq!(
            compute_dumped_amount(
                DumpMode::DumpingExcess,
                900,
                1000,
                256,
                256,
                DEFAULT_DUMP_EXCESS_KEEP_RATIO
            ),
            Some(850)
        );
        // The configured ratio is the one the formula is given.
        assert_eq!(
            MekanismConfig::general().dump_excess_keep_ratio.get(),
            DEFAULT_DUMP_EXCESS_KEEP_RATIO
        );
    }
}
