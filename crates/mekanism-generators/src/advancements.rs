// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's four advancements (`GeneratorsAdvancements`).
//!
//! | Advancement | Parent |
//! |---|---|
//! | `mekanismgenerators:heat_generator` | `mekanism:materials` |
//! | `mekanismgenerators:solar_generator` | `mekanismgenerators:heat_generator` |
//! | `mekanismgenerators:wind_generator` | `mekanismgenerators:heat_generator` |
//! | `mekanismgenerators:burn_the_gas` | `mekanismgenerators:wind_generator` |
//!
//! The advancement JSON itself is carried data; this module names the ids and the tree so a block
//! or a screen can grant one through `PlayerRef::trigger_criterion` without rebuilding the graph.

use crate::ids;

/// One advancement and its parent (`new MekanismAdvancement(parent, MekanismGenerators.rl(name))`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Advancement {
    /// The advancement's name inside the module's namespace.
    pub name: &'static str,
    /// The parent's full id, or `None` for a root that hangs off the core mod's tree.
    pub parent: Option<&'static str>,
}

impl Advancement {
    /// The advancement's full id (`mekanismgenerators:<name>`).
    pub fn id(self) -> String {
        ids::advancement_id(self.name)
    }
}

/// `GeneratorsAdvancements.HEAT_GENERATOR`, a child of the core mod's `mekanism:materials`.
pub const HEAT_GENERATOR: Advancement = Advancement {
    name: "heat_generator",
    parent: Some("mekanism:materials"),
};

/// `GeneratorsAdvancements.SOLAR_GENERATOR`.
pub const SOLAR_GENERATOR: Advancement = Advancement {
    name: "solar_generator",
    parent: Some("mekanismgenerators:heat_generator"),
};

/// `GeneratorsAdvancements.WIND_GENERATOR`.
pub const WIND_GENERATOR: Advancement = Advancement {
    name: "wind_generator",
    parent: Some("mekanismgenerators:heat_generator"),
};

/// `GeneratorsAdvancements.BURN_THE_GAS`.
pub const BURN_THE_GAS: Advancement = Advancement {
    name: "burn_the_gas",
    parent: Some("mekanismgenerators:wind_generator"),
};

/// The four advancements, in `GeneratorsAdvancements`' declaration order.
pub const ALL: [Advancement; 4] = [
    HEAT_GENERATOR,
    SOLAR_GENERATOR,
    WIND_GENERATOR,
    BURN_THE_GAS,
];

/// The advancement called `name`, if it is one of the module's.
pub fn by_name(name: &str) -> Option<Advancement> {
    ALL.into_iter().find(|advancement| advancement.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_advancement_tree_hangs_off_the_heat_generator() {
        assert_eq!(HEAT_GENERATOR.id(), "mekanismgenerators:heat_generator");
        assert_eq!(HEAT_GENERATOR.parent, Some("mekanism:materials"));
        assert_eq!(
            SOLAR_GENERATOR.parent,
            Some("mekanismgenerators:heat_generator")
        );
        assert_eq!(
            WIND_GENERATOR.parent,
            Some("mekanismgenerators:heat_generator")
        );
        assert_eq!(
            BURN_THE_GAS.parent,
            Some("mekanismgenerators:wind_generator")
        );
    }

    #[test]
    fn every_parent_is_a_declared_advancement_or_the_core_mods() {
        for advancement in ALL {
            let Some(parent) = advancement.parent else {
                continue;
            };
            if let Some((_, name)) = parent.split_once(':') {
                assert!(
                    by_name(name).is_some() || parent.starts_with("mekanism:"),
                    "{parent} is a declared advancement or the core mod's"
                );
            }
        }
    }

    #[test]
    fn the_ids_match_the_ids_table() {
        for advancement in ALL {
            assert!(ids::ADVANCEMENTS.contains(&advancement.name));
        }
    }
}
