// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's two MekaSuit units (`GeneratorsModules`).
//!
//! | Module | Gear | Rarity | Stack |
//! |---|---|---|---|
//! | `solar_recharging_unit` | the helmet | rare | 8 |
//! | `geothermal_generator_unit` | the pants | rare | 8 |
//!
//! Both declarations use Java's shared, stateless custom instance. Each installed module has
//! its own count and enabled config in the gear's module container.

use crate::ids;
use mekanism_api::gear::{CustomModule, ModuleData, ModuleDataBuilder, ModuleDataError};
use mod_api::{Identifier, ItemRarity};
use std::sync::Arc;

/// Which gear item a module can be installed on, as the module's own documentation names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleGear {
    /// The MekaSuit helmet.
    Helmet,
    /// The MekaSuit pants.
    Pants,
}

/// One module's declaration (`GeneratorsModules.registerInstanced`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleDecl {
    /// The module's id inside the module's namespace.
    pub name: &'static str,
    /// The gear item it goes on.
    pub gear: ModuleGear,
    /// The rarity the module item has (`.rarity(Rarity.RARE)`).
    pub rarity: ItemRarity,
    /// How many units one gear item holds (`.maxStackSize(8)`).
    pub max_stack_size: usize,
}

impl ModuleDecl {
    /// The module's full id (`mekanismgenerators:<name>`).
    pub fn id(self) -> String {
        ids::id(self.name)
    }

    /// Binds the tick behaviour to the declaration stored in the core module registry.
    pub fn build(self, instance: Arc<dyn CustomModule>) -> Result<ModuleData, ModuleDataError> {
        ModuleDataBuilder::custom_instanced(instance)
            .rarity(self.rarity)?
            .max_stack_size(self.max_stack_size)?
            .build(Identifier::parse(&self.id()).expect("static Generators module id"))
    }

    /// The module item's name key (`module.<ns>.<path>`).
    pub fn translation_key(self) -> String {
        format!("module.{}.{}", ids::GENERATORS_MOD_ID, self.name)
    }

    /// The module's description key (`description.<ns>.<path>`).
    pub fn description_key(self) -> String {
        format!("description.{}.{}", ids::GENERATORS_MOD_ID, self.name)
    }
}

/// `GeneratorsModules.SOLAR_RECHARGING_UNIT` (`ModuleSolarRechargingUnit`, the helmet).
pub const SOLAR_RECHARGING_UNIT: ModuleDecl = ModuleDecl {
    name: ids::SOLAR_RECHARGING_UNIT_MODULE,
    gear: ModuleGear::Helmet,
    rarity: ItemRarity::Rare,
    max_stack_size: 8,
};

/// `GeneratorsModules.GEOTHERMAL_GENERATOR_UNIT` (`ModuleGeothermalGeneratorUnit`, the pants).
pub const GEOTHERMAL_GENERATOR_UNIT: ModuleDecl = ModuleDecl {
    name: ids::GEOTHERMAL_GENERATOR_UNIT_MODULE,
    gear: ModuleGear::Pants,
    rarity: ItemRarity::Rare,
    max_stack_size: 8,
};

/// The two modules, in `GeneratorsModules`' declaration order.
pub const ALL: [ModuleDecl; 2] = [SOLAR_RECHARGING_UNIT, GEOTHERMAL_GENERATOR_UNIT];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_modules_are_rare_and_stack_to_eight() {
        for module in ALL {
            assert_eq!(module.rarity, ItemRarity::Rare, "{}", module.name);
            assert_eq!(module.max_stack_size, 8, "{}", module.name);
        }
    }

    #[test]
    fn each_module_has_its_own_gear() {
        assert_eq!(SOLAR_RECHARGING_UNIT.gear, ModuleGear::Helmet);
        assert_eq!(GEOTHERMAL_GENERATOR_UNIT.gear, ModuleGear::Pants);
        assert_eq!(
            SOLAR_RECHARGING_UNIT.translation_key(),
            "module.mekanismgenerators.solar_recharging_unit"
        );
        assert_eq!(
            GEOTHERMAL_GENERATOR_UNIT.description_key(),
            "description.mekanismgenerators.geothermal_generator_unit"
        );
    }

    #[test]
    fn module_ids_are_in_the_ids_table() {
        for module in ALL {
            assert!(ids::MODULES.contains(&module.name));
        }
    }
}
