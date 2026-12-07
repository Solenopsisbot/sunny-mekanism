// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's menu types (`GeneratorsContainerTypes`).
//!
//! A menu's *layout* is the container-owned slot count, the synced data slots, the player
//! inventory's offset and whether the block's slots come from the formed multiblock. The screens
//! that draw them are package F1c's; the slot coordinates below are the ones each tile builds its
//! inventory at, so a screen and its container agree.
//!
//! | Menu | Kind | Layout |
//! |---|---|---|
//! | the six generator menus | tile | 1 or 2 slots, armor sidebar `(-20, 11, 0)` |
//! | `industrial_turbine` | tile, multiblock | no own slots, player inventory `(7, 0)` |
//! | `fission_reactor` | tile, multiblock | no own slots, player inventory `(10, 91)` |
//! | `fusion_reactor_controller` | tile | no own slots, player inventory `(5, 0)` |
//! | the six `*_stats`/`*_heat`/`*_fuel`/`*_logic_adapter` menus | empty | no slots, no player inventory |

use crate::ids;
use mekanism_registration::menu::{MenuEntry, MenuLayoutSpec};

/// How a menu is built (`ContainerTypeDeferredRegister`'s three methods).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    /// `MekanismTileContainer`: the tile's slots plus the player's.
    Tile,
    /// `EmptyTileContainer`: data only, drawn over the main GUI.
    Empty,
}

/// One menu's declaration: its handle, its kind and its layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuDecl {
    /// The menu's id inside the module's namespace.
    pub name: &'static str,
    /// Which container class builds it.
    pub kind: MenuKind,
    /// The layout the screen and the server both read.
    pub layout: MenuLayoutSpec,
}

impl MenuDecl {
    /// The menu's registry handle.
    pub fn entry(&self) -> MenuEntry {
        MenuEntry::new(ids::GENERATORS_MOD_ID, self.name)
    }

    /// The menu's full id (`mekanismgenerators:<name>`).
    pub fn id(&self) -> String {
        ids::menu_id(self.name)
    }
}

/// The armor sidebar every simple generator's menu uses (`.armorSideBar(-20, 11, 0)`).
const GENERATOR_SIDEBAR: (i32, i32, i32) = (-20, 11, 0);

const fn generator_menu(name: &'static str, slots: u32, data_slots: u32) -> MenuDecl {
    MenuDecl {
        name,
        kind: MenuKind::Tile,
        layout: MenuLayoutSpec {
            slots,
            data_slots,
            player_inventory: true,
            player_equipment: true,
            inventory_offset: (0, 0),
            armor_sidebar: Some(GENERATOR_SIDEBAR),
            is_multiblock: false,
        },
    }
}

const fn empty_menu(name: &'static str, data_slots: usize) -> MenuDecl {
    MenuDecl {
        name,
        kind: MenuKind::Empty,
        layout: MenuLayoutSpec {
            slots: 0,
            data_slots: data_slots as u32,
            player_inventory: false,
            player_equipment: false,
            inventory_offset: (0, 0),
            armor_sidebar: None,
            is_multiblock: false,
        },
    }
}

/// `GeneratorsContainerTypes.BIO_GENERATOR`: the fuel slot at `(17, 35)`, the energy slot at
/// `(143, 35)`.
pub const BIO_GENERATOR: MenuDecl = generator_menu(ids::BIO_GENERATOR_MENU, 2, 10);
/// `GeneratorsContainerTypes.GAS_BURNING_GENERATOR`: the same two slots.
pub const GAS_BURNING_GENERATOR: MenuDecl = generator_menu(ids::GAS_BURNING_GENERATOR_MENU, 2, 11);
/// `GeneratorsContainerTypes.HEAT_GENERATOR`: the fuel slot at `(17, 35)`, the energy slot at
/// `(143, 35)`, and no chemical slot.
pub const HEAT_GENERATOR: MenuDecl = generator_menu(ids::HEAT_GENERATOR_MENU, 2, 16);
/// `GeneratorsContainerTypes.SOLAR_GENERATOR`: the energy slot at `(143, 35)`.
pub const SOLAR_GENERATOR: MenuDecl = generator_menu(ids::SOLAR_GENERATOR_MENU, 1, 7);
/// `GeneratorsContainerTypes.ADVANCED_SOLAR_GENERATOR`: the energy slot at `(143, 35)`.
pub const ADVANCED_SOLAR_GENERATOR: MenuDecl =
    generator_menu(ids::ADVANCED_SOLAR_GENERATOR_MENU, 1, 7);
/// `GeneratorsContainerTypes.WIND_GENERATOR`: the energy slot at `(143, 35)`.
pub const WIND_GENERATOR: MenuDecl = generator_menu(ids::WIND_GENERATOR_MENU, 1, 7);

/// `GeneratorsContainerTypes.INDUSTRIAL_TURBINE`: the casings', valve's and vent's shared GUI.
pub const INDUSTRIAL_TURBINE: MenuDecl = MenuDecl {
    name: ids::INDUSTRIAL_TURBINE_MENU,
    kind: MenuKind::Tile,
    layout: MenuLayoutSpec {
        slots: 0,
        data_slots: crate::multiblocks::TurbineValues::SLOTS as u32,
        player_inventory: true,
        player_equipment: false,
        inventory_offset: (7, 0),
        armor_sidebar: None,
        is_multiblock: true,
    },
};

/// `GeneratorsContainerTypes.TURBINE_STATS`.
pub const TURBINE_STATS: MenuDecl = empty_menu(
    ids::TURBINE_STATS_MENU,
    crate::multiblocks::TurbineValues::SLOTS,
);

/// `GeneratorsContainerTypes.FISSION_REACTOR`: the casing's GUI, opened on the multiblock.
pub const FISSION_REACTOR: MenuDecl = MenuDecl {
    name: ids::FISSION_REACTOR_MENU,
    kind: MenuKind::Tile,
    layout: MenuLayoutSpec {
        slots: 0,
        data_slots: crate::multiblocks::FissionValues::SLOTS as u32,
        player_inventory: true,
        player_equipment: false,
        inventory_offset: (10, 91),
        armor_sidebar: None,
        is_multiblock: true,
    },
};

/// `GeneratorsContainerTypes.FISSION_REACTOR_STATS`.
pub const FISSION_REACTOR_STATS: MenuDecl = empty_menu(
    ids::FISSION_REACTOR_STATS_MENU,
    crate::multiblocks::FissionValues::SLOTS,
);
/// `GeneratorsContainerTypes.FISSION_REACTOR_LOGIC_ADAPTER`.
pub const FISSION_REACTOR_LOGIC_ADAPTER: MenuDecl = empty_menu(
    ids::FISSION_REACTOR_LOGIC_ADAPTER_MENU,
    crate::multiblocks::FissionValues::SLOTS,
);

/// `GeneratorsContainerTypes.FUSION_REACTOR_CONTROLLER`.
pub const FUSION_REACTOR_CONTROLLER: MenuDecl = MenuDecl {
    name: ids::FUSION_REACTOR_CONTROLLER_MENU,
    kind: MenuKind::Tile,
    layout: MenuLayoutSpec {
        slots: 0,
        data_slots: crate::multiblocks::FusionValues::SLOTS as u32,
        player_inventory: true,
        player_equipment: false,
        inventory_offset: (5, 0),
        armor_sidebar: None,
        is_multiblock: false,
    },
};

/// `GeneratorsContainerTypes.FUSION_REACTOR_FUEL`.
pub const FUSION_REACTOR_FUEL: MenuDecl = empty_menu(
    ids::FUSION_REACTOR_FUEL_MENU,
    crate::multiblocks::FusionValues::SLOTS,
);
/// `GeneratorsContainerTypes.FUSION_REACTOR_HEAT`.
pub const FUSION_REACTOR_HEAT: MenuDecl = empty_menu(
    ids::FUSION_REACTOR_HEAT_MENU,
    crate::multiblocks::FusionValues::SLOTS,
);
/// `GeneratorsContainerTypes.FUSION_REACTOR_LOGIC_ADAPTER`.
pub const FUSION_REACTOR_LOGIC_ADAPTER: MenuDecl = empty_menu(
    ids::FUSION_REACTOR_LOGIC_ADAPTER_MENU,
    crate::multiblocks::FusionValues::SLOTS,
);
/// `GeneratorsContainerTypes.FUSION_REACTOR_STATS`.
pub const FUSION_REACTOR_STATS: MenuDecl = empty_menu(
    ids::FUSION_REACTOR_STATS_MENU,
    crate::multiblocks::FusionValues::SLOTS,
);

/// Every menu, in `GeneratorsContainerTypes`' declaration order.
pub const ALL: [MenuDecl; 16] = [
    BIO_GENERATOR,
    GAS_BURNING_GENERATOR,
    HEAT_GENERATOR,
    INDUSTRIAL_TURBINE,
    FISSION_REACTOR,
    FISSION_REACTOR_STATS,
    FISSION_REACTOR_LOGIC_ADAPTER,
    FUSION_REACTOR_CONTROLLER,
    FUSION_REACTOR_FUEL,
    FUSION_REACTOR_HEAT,
    FUSION_REACTOR_LOGIC_ADAPTER,
    FUSION_REACTOR_STATS,
    SOLAR_GENERATOR,
    ADVANCED_SOLAR_GENERATOR,
    TURBINE_STATS,
    WIND_GENERATOR,
];

/// The menu called `name`, if it is one of the module's.
pub fn by_name(name: &str) -> Option<&'static MenuDecl> {
    ALL.iter().find(|menu| menu.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_six_generators_carry_mekanisms_armor_sidebar() {
        for menu in [
            BIO_GENERATOR,
            GAS_BURNING_GENERATOR,
            HEAT_GENERATOR,
            SOLAR_GENERATOR,
            ADVANCED_SOLAR_GENERATOR,
            WIND_GENERATOR,
        ] {
            assert_eq!(
                menu.layout.armor_sidebar,
                Some((-20, 11, 0)),
                "{}",
                menu.name
            );
            assert!(menu.layout.player_equipment);
        }
    }

    #[test]
    fn the_slot_counts_are_the_tiles_own_slots() {
        // A heat, bio or gas generator has one fuel slot and one energy slot; a solar or wind
        // generator only the energy slot (`getInitialInventory`).
        assert_eq!(HEAT_GENERATOR.layout.slots, 2);
        assert_eq!(BIO_GENERATOR.layout.slots, 2);
        assert_eq!(GAS_BURNING_GENERATOR.layout.slots, 2);
        assert_eq!(SOLAR_GENERATOR.layout.slots, 1);
        assert_eq!(ADVANCED_SOLAR_GENERATOR.layout.slots, 1);
        assert_eq!(WIND_GENERATOR.layout.slots, 1);
    }

    #[test]
    fn the_reactor_and_turbine_guis_open_on_the_multiblock() {
        // A multiblock menu is found by name, which is how the tab buttons open it.
        assert_eq!(
            by_name("industrial_turbine").map(|menu| menu.kind),
            Some(MenuKind::Tile)
        );
        assert_eq!(
            by_name("fission_reactor").map(|menu| menu.kind),
            Some(MenuKind::Tile)
        );
    }

    #[test]
    fn the_empty_menus_draw_no_player_inventory() {
        for menu in ALL.iter().filter(|menu| menu.kind == MenuKind::Empty) {
            assert!(!menu.layout.player_inventory, "{}", menu.name);
            assert_eq!(menu.layout.slots, 0, "{}", menu.name);
        }
    }

    #[test]
    fn every_menu_id_is_in_the_ids_table() {
        for menu in ALL {
            assert!(ids::MENUS.contains(&menu.name), "{}", menu.name);
            assert_eq!(menu.id(), format!("mekanismgenerators:{}", menu.name));
        }
    }
}
