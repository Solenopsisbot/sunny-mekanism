// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's three multiblock types (`MekanismGeneratorsMultiblocks`).
//!
//! Java registers each one with the core mod's registry:
//! `REGISTRY.registerMultiblock(name, MultiblockCache::new, Validator::new)`. The *structure data*
//! of each is another crate's (the turbine's F1b, fission's F2a, fusion's F2b); what this module
//! owns is the registry the three share, the type ids the level's multiblock registry indexes by,
//! and the order they are declared in.
//!
//! A multiblock type is `(id, cache kind, validator kind)`; here it is the id plus which crate
//! supplies the other two, so the coordinator can wire the three crates into one registry in the
//! order Java declares them.

use crate::ids;

/// Which package supplies a multiblock's data, cache and validator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultiblockOwner {
    /// The industrial turbine.
    Turbine,
    /// The fission reactor.
    Fission,
    /// The fusion reactor.
    Fusion,
}

/// One multiblock type (`MekanismMultiblockRegistry.registerMultiblock`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultiblockType {
    /// The type's id inside the module's namespace (`industrial_turbine`, `fission_reactor`,
    /// `fusion_reactor`).
    pub name: &'static str,
    /// The crate that fills in the data, the cache and the validator.
    pub owner: MultiblockOwner,
}

impl MultiblockType {
    /// The type's full id (`mekanismgenerators:<name>`).
    pub fn id(self) -> String {
        ids::id(self.name)
    }
}

/// `MekanismGeneratorsMultiblocks.TURBINE`.
pub const TURBINE: MultiblockType = MultiblockType {
    name: ids::TURBINE_MULTIBLOCK,
    owner: MultiblockOwner::Turbine,
};

/// `MekanismGeneratorsMultiblocks.FISSION_REACTOR`.
pub const FISSION_REACTOR: MultiblockType = MultiblockType {
    name: ids::FISSION_REACTOR_MULTIBLOCK,
    owner: MultiblockOwner::Fission,
};

/// `MekanismGeneratorsMultiblocks.FUSION_REACTOR`.
pub const FUSION_REACTOR: MultiblockType = MultiblockType {
    name: ids::FUSION_REACTOR_MULTIBLOCK,
    owner: MultiblockOwner::Fusion,
};

/// The three types, in `MekanismGeneratorsMultiblocks`' declaration order.
pub const TYPES: [MultiblockType; 3] = [TURBINE, FISSION_REACTOR, FUSION_REACTOR];

/// The multiblock called `name`, if it is one of the module's.
pub fn by_name(name: &str) -> Option<MultiblockType> {
    TYPES.into_iter().find(|kind| kind.name == name)
}

/// The structures a block id belongs to, for `BuildCommand` and the recipe viewer
/// (`GeneratorTags.BlockItems`): a multiblock's structure tag names the blocks it is built from.
pub fn structure_tag_of(block_id: &str) -> Option<&'static str> {
    match block_id {
        // the turbine's seven blocks.
        "turbine_rotor"
        | "rotational_complex"
        | "electromagnetic_coil"
        | "turbine_casing"
        | "turbine_valve"
        | "turbine_vent"
        | "saturating_condenser" => Some(crate::tags::block_items::STRUCTURES_TURBINE.id()),
        // fission's five blocks, plus the shared reactor glass and glass-like matrix.
        "fission_reactor_casing"
        | "fission_reactor_port"
        | "fission_reactor_logic_adapter"
        | "fission_fuel_assembly"
        | "control_rod_assembly" => Some(crate::tags::block_items::STRUCTURES_FISSION.id()),
        // fusion's five blocks.
        "fusion_reactor_controller"
        | "fusion_reactor_frame"
        | "fusion_reactor_port"
        | "fusion_reactor_logic_adapter"
        | "laser_focus_matrix" => Some(crate::tags::block_items::STRUCTURES_FUSION.id()),
        crate::ids::REACTOR_GLASS_BLOCK => Some(crate::tags::block_items::STRUCTURES_REACTORS.id()),
        _ => None,
    }
}

// CasingMenuValues prefixes each page with volume, the two corners, and formed.
const CASING_SLOTS: usize = 8;

macro_rules! menu_fields {
    ($name:ident { $($field:ident: $ty:ty),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        pub struct $name {
            $(pub $field: $ty,)+
        }

        impl $name {
            pub const SLOTS: usize = CASING_SLOTS $(+ <$ty as mekanism_menus::sync::SyncValue>::WIDTH)+;

            pub fn append(&self, data: &mut Vec<i32>) {
                use mekanism_menus::sync::SyncValue;
                $(
                    let start = data.len();
                    data.resize(start + <$ty>::WIDTH, 0);
                    self.$field.encode(&mut data[start..]);
                )+
            }

            pub fn read(data: &[i32]) -> Option<Self> {
                use mekanism_menus::sync::SyncValue;
                if data.len() != Self::SLOTS || data[CASING_SLOTS - 1] == 0 {
                    return None;
                }
                let mut fields = &data[CASING_SLOTS..];
                $(
                    let (value, remaining) = fields.split_at(<$ty>::WIDTH);
                    let $field = <$ty>::decode(value)?;
                    fields = remaining;
                )+
                debug_assert!(fields.is_empty());
                Some(Self { $($field,)+ })
            }
        }
    };
}

menu_fields!(FissionValues {
    active: bool,
    force_disabled: bool,
    last_burn: f64,
    last_boil: i32,
    temperature: f64,
    damage: f64,
    rate_limit: f64,
    max_burn: i32,
    heat_capacity: f64,
    area: i32,
    efficiency: f64,
    mode: i32,
    status: i32,
    fuel: i64,
    fuel_cap: i64,
    waste: i64,
    waste_cap: i64,
    heated: i64,
    heated_cap: i64,
    coolant_water: i64,
    coolant_chemical: i64,
    coolant_cap: i64,
});

menu_fields!(FusionValues {
    rate: i32,
    mode: i32,
    outputting: bool,
    active_cooled: bool,
    burning: bool,
    plasma: f64,
    case: f64,
    transfer_loss: f64,
    environment_loss: f64,
    stored: i64,
    capacity: i64,
    generating: i64,
    water: i64,
    max_water: i64,
    steam: i64,
    max_steam: i64,
    deuterium: i64,
    tritium: i64,
    fuel: i64,
    fuel_capacity: i64,
    passive_min: i32,
    passive_ignition: f64,
    passive_plasma: f64,
    passive_case: f64,
    passive_generation: i64,
    active_min: i32,
    active_ignition: f64,
    active_plasma: f64,
    active_case: f64,
    active_generation: i64,
    steam_production: i32,
});

menu_fields!(TurbineValues {
    production: i32,
    flow: i32,
    flow_ratio: f64,
    min_flow_ratio: f64,
    steam: i64,
    steam_capacity: i64,
    max_flow: i32,
    stored: i64,
    capacity: i64,
    last_input: i64,
    lower_volume: i64,
    dispersers: i32,
    vents: i32,
    coils: i32,
    blades: i32,
    max_production: i32,
    max_water: i32,
    disperser_flow: f64,
    vent_flow: f64,
    blades_per_coil: i32,
});

/// The energy gauges only need the amount and capacity in the published opening.
pub struct GaugeEnergy(pub Box<dyn Fn() -> (i64, i64) + Send + Sync>);
impl mekanism_api::energy::EnergyContainer for GaugeEnergy {
    fn amount_as_long(&self) -> i64 {
        (self.0)().0
    }
    fn capacity_as_long(&self) -> i64 {
        (self.0)().1
    }
    fn set_energy(
        &self,
        _: i64,
        _: Option<(&mut dyn mod_api::ServerHost, &mod_api::TransactionContext)>,
    ) -> Result<(), mekanism_api::energy::EnergyTransferError> {
        Err(mekanism_api::energy::EnergyTransferError::InvalidTransaction)
    }
    fn insert_energy(
        &self,
        _: i32,
        _: &mut dyn mod_api::ServerHost,
        _: &mod_api::TransactionContext,
        _: mekanism_api::AutomationType,
    ) -> Result<i32, mekanism_api::energy::EnergyTransferError> {
        Err(mekanism_api::energy::EnergyTransferError::InvalidTransaction)
    }
    fn extract_energy(
        &self,
        _: i32,
        _: &mut dyn mod_api::ServerHost,
        _: &mod_api::TransactionContext,
        _: mekanism_api::AutomationType,
    ) -> Result<i32, mekanism_api::energy::EnergyTransferError> {
        Err(mekanism_api::energy::EnergyTransferError::InvalidTransaction)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_types_keep_mekanisms_ids() {
        assert_eq!(TURBINE.id(), "mekanismgenerators:industrial_turbine");
        assert_eq!(FISSION_REACTOR.id(), "mekanismgenerators:fission_reactor");
        assert_eq!(FUSION_REACTOR.id(), "mekanismgenerators:fusion_reactor");
        assert_eq!(by_name("fission_reactor"), Some(FISSION_REACTOR));
        assert_eq!(by_name("nope"), None);
    }

    #[test]
    fn each_structure_tag_covers_its_own_blocks() {
        assert_eq!(
            structure_tag_of("turbine_casing"),
            Some("mekanismgenerators:structures/turbine")
        );
        assert_eq!(
            structure_tag_of("control_rod_assembly"),
            Some("mekanismgenerators:structures/reactors/fission")
        );
        assert_eq!(
            structure_tag_of("fusion_reactor_frame"),
            Some("mekanismgenerators:structures/reactors/fusion")
        );
        // The reactor glass belongs to both reactors, so it carries the shared tag.
        assert_eq!(
            structure_tag_of(crate::ids::REACTOR_GLASS_BLOCK),
            Some("mekanismgenerators:structures/reactors")
        );
        // A generator is not a multiblock piece.
        assert_eq!(structure_tag_of(crate::ids::HEAT_GENERATOR_BLOCK), None);
    }
}
