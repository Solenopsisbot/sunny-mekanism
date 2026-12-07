// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E1's seven simple machines: the first row of the content family table ([`super::FAMILIES`]).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityEnrichmentChamber`, `TileEntityCrusher`, `TileEntityEnergizedSmelter` | [`ElectricMachine`]'s three kinds |
//! | `TileEntityOsmiumCompressor` | [`AdvancedMachine`]'s compressing kind |
//! | `TileEntityPrecisionSawmill` | [`Sawmill`] |
//! | `TileEntityCombiner` | [`Combiner`] |
//! | `TileEntityMetallurgicInfuser` | [`Infuser`] |
//!
//! Every one of them is an electric machine over the recipe table in force: this file is the block
//! id → constructor mapping the family table's `machine_value` walks, and the [`machine_tile!`] rows
//! that make each value both a [`MachineTile`] and C3's [`TileTick`].

use super::storage::{MachineItemFace as Face, MachineStorageLayout};
use super::{MachineFamily, MachineMenu, MachineTile, MachineTileOf, machine_tile, recheck_offset};
use crate::ReportError as _;
use mekanism_machines::advanced::{AdvancedKind, AdvancedMachine};
use mekanism_machines::base::{Recipes, Upgrades};
use mekanism_machines::combiner::Combiner;
use mekanism_machines::electric::ElectricMachine;
use mekanism_machines::infuser::Infuser;
use mekanism_machines::sawmill::Sawmill;
use mekanism_screens::screen::registry::ScreenElements;

machine_tile!(ElectricMachine, AdvancedMachine, Sawmill, Combiner, Infuser);

// MekanismTileContainer.addSlots puts the upgrade window ahead of getInitialInventory.
const THREE_HANDLERS: &[Option<usize>] = &[None, None, Some(0), Some(1), Some(2)];
const FOUR_HANDLERS: &[Option<usize>] = &[None, None, Some(0), Some(1), Some(2), Some(3)];

// TileComponentConfig.setupItemIOConfig / setupItemIOExtraConfig, in handler coordinates.
const ELECTRIC: MachineStorageLayout = MachineStorageLayout::new(THREE_HANDLERS, &[0, 2], &[1, 2])
    .with_faces(&Face::io(&[0], &[1], &[2], false));
// TileEntityOsmiumCompressor inherits setupItemIOExtraConfig, but its block ships
// AttachedSideConfig.ADVANCED_MACHINE (MekanismBlocks.java:301): the bottom stays an input face.
const COMPRESSOR: MachineStorageLayout =
    MachineStorageLayout::new(FOUR_HANDLERS, &[0, 1, 3], &[1, 2, 3]).with_faces(&Face::machine(
        Face::input(&[0]),
        Face::output(&[2]),
        Face::both(&[3]),
        Face::input(&[0]),
    ));
// The combiner ships EXTRA_MACHINE, so its bottom takes the extra input (MekanismBlocks.java:320).
const COMBINER: MachineStorageLayout = MachineStorageLayout::new(
    FOUR_HANDLERS,
    &[0, 1, 3],
    &[1, 2, 3],
)
.with_faces(&Face::io_extra(&[0], &[2], &[1], &[3]));
const SAWMILL: MachineStorageLayout = MachineStorageLayout::new(FOUR_HANDLERS, &[0, 3], &[1, 2, 3])
    .with_faces(&Face::io(&[0], &[1, 2], &[3], false));
const INFUSER: MachineStorageLayout = MachineStorageLayout::new(
    FOUR_HANDLERS,
    &[0, 1, 3],
    &[0, 2, 3],
)
.with_faces(&Face::io_extra(&[1], &[2], &[0], &[3]));

const fn menu(block: &'static str, layout: MachineStorageLayout) -> MachineMenu {
    MachineMenu {
        block,
        slots: layout.block_slots.len(),
        inputs: layout.inputs,
        outputs: layout.outputs,
    }
}

// The public id list, menu declarations and family lookup describe the same block rows.
macro_rules! e1_menus {
    ($($block:literal => $layout:ident),+ $(,)?) => {
        pub const MACHINE_TILES: [&str; 7] = [$($block),+];
        pub static MENUS: [MachineMenu; MACHINE_TILES.len()] = [$(menu($block, $layout)),+];

        fn layout(block: &str) -> Option<MachineStorageLayout> {
            match block {
                $($block => Some($layout),)+
                _ => None,
            }
        }
    };
}

e1_menus! {
    "mekanism:enrichment_chamber" => ELECTRIC,
    "mekanism:crusher" => ELECTRIC,
    "mekanism:energized_smelter" => ELECTRIC,
    "mekanism:osmium_compressor" => COMPRESSOR,
    "mekanism:precision_sawmill" => SAWMILL,
    "mekanism:combiner" => COMBINER,
    "mekanism:metallurgic_infuser" => INFUSER,
}

/// E1: the seven simple machines `MekanismBlockTypes`' `MachineBuilder` rows declare.
pub struct E1;

impl MachineFamily for E1 {
    fn menus(&self) -> &'static [MachineMenu] {
        &MENUS
    }

    fn storage_layout(&self, block: &str) -> Option<MachineStorageLayout> {
        layout(block)
    }

    /// `addGuiElements` of the screen each menu opens: the power bar, the progress arrow, the
    /// energy tab and the warning lamps, built from the opening's tracked values
    /// (`mekanism_machines::readout::screen_elements`).
    fn elements(&self, menu: &str) -> Option<ScreenElements> {
        mekanism_machines::readout::screen_elements(menu)
    }

    /// The data slots each menu tracks (`TrackedList::next_slot()`), which its file's `data_slots`
    /// is: the base list (`TileEntityMekanism.addContainerTrackers` over the machine's own error
    /// list and tanks), which no E1 machine appends to.
    fn tracked_slots(&self, menu: &str) -> Option<i32> {
        mekanism_machines::readout::tracked_slots(menu)
    }

    fn machine_value(
        &self,
        host: &mut dyn mod_api::ServerHost,
        block_id: &str,
        pos: [i32; 3],
        saved: Option<&mod_api::Compound>,
    ) -> Option<Box<dyn MachineTile>> {
        let recipes = Recipes::installed();
        // The block type's own upgrade support: its tag's members, and the component the machines
        // install through (`docs/briefs/wiring-10.md` § W50). Java builds the component from the
        // block's attribute in the base tile (`TileEntityMekanism.java:325-334`).
        let block_type = mekanism_blocks::block_type(block_id)?;
        let upgrades = || Upgrades::for_block(block_type);
        let offset = recheck_offset(pos);
        let mut machine: Box<dyn MachineTile> = match block_id {
            "mekanism:enrichment_chamber" => Box::new(MachineTileOf(
                ElectricMachine::enrichment_chamber(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:crusher" => Box::new(MachineTileOf(
                ElectricMachine::crusher(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:energized_smelter" => Box::new(MachineTileOf(
                ElectricMachine::energized_smelter(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:osmium_compressor" => Box::new(MachineTileOf(
                AdvancedMachine::new(AdvancedKind::Compressing, upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:precision_sawmill" => Box::new(MachineTileOf(
                Sawmill::new(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:combiner" => Box::new(MachineTileOf(
                Combiner::new(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:metallurgic_infuser" => Box::new(MachineTileOf(
                Infuser::new(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            _ => return None,
        };
        if let Some(tag) = saved {
            machine.load(host, tag);
        }
        Some(machine)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// getInitialInventory in TileEntityElectricMachine:100, AdvancedElectricMachine:160,
    /// PrecisionSawmill:112, Combiner:113 and MetallurgicInfuser:148. Each GUI coordinate
    /// identifies the actual recipe slot bound at that handler index, including both saw outputs.
    #[test]
    fn e1_binds_each_java_slot_at_its_handler_index() {
        let electric = &[(64, 17), (116, 35), (64, 53)][..];
        let extra = &[(64, 17), (64, 53), (116, 35), (39, 35)][..];
        let mut host = mod_api::testing::FakeHost::new();
        for (block, coordinates, inputs, outputs) in [
            ("enrichment_chamber", electric, &[0, 2][..], &[1, 2][..]),
            ("crusher", electric, &[0, 2], &[1, 2]),
            ("energized_smelter", electric, &[0, 2], &[1, 2]),
            ("osmium_compressor", extra, &[0, 1, 3], &[1, 2, 3]),
            ("combiner", extra, &[0, 1, 3], &[1, 2, 3]),
            (
                "precision_sawmill",
                &[(56, 17), (116, 35), (132, 35), (56, 53)],
                &[0, 3],
                &[1, 2, 3],
            ),
            (
                "metallurgic_infuser",
                &[(17, 35), (51, 43), (109, 43), (143, 35)],
                &[0, 1, 3],
                &[0, 2, 3],
            ),
        ] {
            let id = format!("mekanism:{block}");
            let machine = E1.machine_value(&mut host, &id, [0; 3], None).unwrap();
            let layout = E1.storage_layout(&id).unwrap();
            let handlers = machine.container_slots();
            assert_eq!((layout.inputs, layout.outputs), (inputs, outputs), "{id}");
            assert_eq!(layout.block_slots[..2], [None, None], "{id}");
            assert_eq!(handlers.len(), coordinates.len(), "{id}");
            assert_eq!(layout.block_slots.len(), coordinates.len() + 2, "{id}");
            for (i, (&expected, slot)) in coordinates.iter().zip(&handlers).enumerate() {
                assert_eq!(layout.block_slots[2 + i], Some(i), "{id}");
                assert_eq!((slot.gui_x(), slot.gui_y()), expected, "{id} handler {i}");
            }
        }
    }

    /// E1's seven menu files declare exactly the slot count its machines track
    /// (`TrackedList::next_slot()`): the number is both what the engine sends (indices
    /// `0..data_slots`) and what the client screen lays its plan out over, so the file and the
    /// list are one declaration (`docs/briefs/wiring-7.md`, rule 2).
    #[test]
    fn e1s_menu_files_declare_the_slots_its_machines_track() {
        for menu in MACHINE_TILES {
            let name = menu.strip_prefix("mekanism:").expect("a mekanism block");
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(crate::content::menus::MENU_DATA_DIR)
                .join(format!("{name}.json"));
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let declared: serde_json::Value =
                serde_json::from_str(&text).expect("a menu declaration");
            let data_slots = declared["data_slots"]
                .as_i64()
                .unwrap_or_else(|| panic!("{name} declares no data slots"));
            assert_eq!(
                i64::from(
                    E1.tracked_slots(menu)
                        .expect("a family with a tracked list")
                ),
                data_slots,
                "{name}: the tracked list and the menu file disagree"
            );
            assert!(
                E1.elements(menu).is_some(),
                "{name}: its screen builds no elements"
            );
        }
    }
}
