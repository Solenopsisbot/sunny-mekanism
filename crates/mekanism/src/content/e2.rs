// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E2's eight chemical machines: the second row of the content family table ([`super::FAMILIES`]).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityPurificationChamber` | [`Chamber<Held<BasicPurifyingRecipe>>`] |
//! | `TileEntityChemicalOxidizer` | [`Oxidizer`] |
//! | `TileEntityChemicalInfuser` | [`Infuser`] |
//! | `TileEntityChemicalInjectionChamber` | [`Chamber<Held<BasicInjectingRecipe>>`] |
//! | `TileEntityChemicalDissolutionChamber` | [`DissolutionChamber`] |
//! | `TileEntityChemicalWasher` | [`Washer`] |
//! | `TileEntityChemicalCrystallizer` | [`Crystallizer`] |
//! | `TileEntityIsotopicCentrifuge` | [`Centrifuge`] |
//!
//! A chemical machine's constructor takes its upgrades, its error-recheck offset and the recipe
//! table (`mekanism-chemical-machines` builds its own tanks and slots from its block type, at
//! Java's coordinates), so this file is the block id → constructor mapping and the
//! [`machine_tile!`] rows that make each value both a [`MachineTile`] and C3's [`TileTick`].

use super::storage::{MachineItemFace as Face, MachineStorageLayout};
use super::{
    MachineFamily, MachineMenu, MachineTile, MachineTileOf, ScreenElements, machine_tile,
    recheck_offset,
};
use crate::ReportError as _;
use mekanism_chemical_machines::centrifuge::Centrifuge;
use mekanism_chemical_machines::chambers::Chamber;
use mekanism_chemical_machines::crystallizer::Crystallizer;
use mekanism_chemical_machines::dissolution::DissolutionChamber;
use mekanism_chemical_machines::infuser::Infuser;
use mekanism_chemical_machines::oxidizer::Oxidizer;
use mekanism_chemical_machines::recipe::Held;
use mekanism_chemical_machines::washer::Washer;
use mekanism_machines::base::{Recipes, Upgrades};
use mekanism_recipes::basic::{BasicInjectingRecipe, BasicPurifyingRecipe};
machine_tile!(
    Chamber<Held<BasicPurifyingRecipe>>,
    Oxidizer,
    Infuser,
    Chamber<Held<BasicInjectingRecipe>>,
    DissolutionChamber,
    Washer,
    Crystallizer,
    Centrifuge,
);

// MekanismTileContainer.addSlots puts the upgrade window ahead of getInitialInventory.
const THREE_HANDLERS: &[Option<usize>] = &[None, None, Some(0), Some(1), Some(2)];
const FOUR_HANDLERS: &[Option<usize>] = &[None, None, Some(0), Some(1), Some(2), Some(3)];

// TileComponentConfig.setupItemIOConfig / setupItemIOExtraConfig, in handler coordinates.
const THREE_SLOT_IO: MachineStorageLayout = MachineStorageLayout::new(
    THREE_HANDLERS,
    &[0, 2],
    &[1, 2],
)
.with_faces(&Face::io(&[0], &[1], &[2], false));
const EXTRA_INPUT: MachineStorageLayout = MachineStorageLayout::new(
    FOUR_HANDLERS,
    &[0, 1, 3],
    &[1, 2, 3],
)
.with_faces(&Face::io_extra(&[0], &[2], &[1], &[3]));
const INFUSER: MachineStorageLayout =
    MachineStorageLayout::new(FOUR_HANDLERS, &[0, 1, 2, 3], &[0, 1, 2, 3])
        .with_faces(&Face::TWO_INPUT);
const DISSOLUTION: MachineStorageLayout = MachineStorageLayout::new(
    FOUR_HANDLERS,
    &[0, 1, 3],
    &[0, 2, 3],
)
.with_faces(&Face::io_extra(&[1], &[2], &[0], &[3]));
const WASHER: MachineStorageLayout = MachineStorageLayout::new(
    FOUR_HANDLERS,
    &[0, 2, 3],
    &[0, 1, 2, 3],
)
.with_faces(&Face::io(&[0], &[2, 1], &[3], true));

// AttachedSideConfig.CENTRIFUGE removes the machine preset's top input.
const CENTRIFUGE: MachineStorageLayout = THREE_SLOT_IO.with_faces(&[
    Face::input(&[0]),
    Face::input(&[0]),
    Face::output(&[1]),
    Face::both(&[2]),
    Face::CLOSED,
    Face::input(&[0]),
]);

const fn menu(block: &'static str, layout: MachineStorageLayout) -> MachineMenu {
    MachineMenu {
        block,
        slots: layout.block_slots.len(),
        inputs: layout.inputs,
        outputs: layout.outputs,
    }
}

// The public id list, menu declarations and family lookup describe the same block rows.
macro_rules! e2_menus {
    ($($block:literal => $layout:ident),+ $(,)?) => {
        pub const MACHINE_TILES: [&str; 8] = [$($block),+];
        pub static MENUS: [MachineMenu; MACHINE_TILES.len()] = [$(menu($block, $layout)),+];

        fn layout(block: &str) -> Option<MachineStorageLayout> {
            match block {
                $($block => Some($layout),)+
                _ => None,
            }
        }
    };
}

e2_menus! {
    "mekanism:purification_chamber" => EXTRA_INPUT,
    "mekanism:chemical_oxidizer" => THREE_SLOT_IO,
    "mekanism:chemical_infuser" => INFUSER,
    "mekanism:chemical_injection_chamber" => EXTRA_INPUT,
    "mekanism:chemical_dissolution_chamber" => DISSOLUTION,
    "mekanism:chemical_washer" => WASHER,
    "mekanism:chemical_crystallizer" => THREE_SLOT_IO,
    "mekanism:isotopic_centrifuge" => CENTRIFUGE,
}

/// E2: the eight machines whose recipe moves a chemical (`common/tile/machine`, package E2).
pub struct E2;

impl MachineFamily for E2 {
    fn menus(&self) -> &'static [MachineMenu] {
        &MENUS
    }

    fn storage_layout(&self, block: &str) -> Option<MachineStorageLayout> {
        layout(block)
    }

    /// Each menu's screen from this crate's client half: the panel's power bar, its arrow, its
    /// energy tab and its gauges, all read from the menu's tracked values
    /// (`mekanism_chemical_machines::readout::elements`).
    fn elements(&self, menu: &str) -> Option<ScreenElements> {
        mekanism_chemical_machines::readout::elements(menu)
    }

    /// The eight machines track the base tile's values and their tanks, and nothing of their own
    /// (none of them overrides `addContainerTrackers`, `docs/briefs/wiring-7.md`), so the width is
    /// the layout [`Machine::menu_plan`](mekanism_machines::base::Machine::menu_plan) computes.
    fn tracked_slots(&self, menu: &str) -> Option<i32> {
        mekanism_chemical_machines::readout::tracked_slots(menu)
    }

    fn machine_value(
        &self,
        host: &mut dyn mod_api::ServerHost,
        block_id: &str,
        pos: [i32; 3],
        saved: Option<&mod_api::Compound>,
    ) -> Option<Box<dyn MachineTile>> {
        let recipes = Recipes::installed();
        // The block type's own upgrade support: its tag's members and the component the machines
        // install through (`docs/briefs/wiring-10.md` § W50). Java builds the component from the
        // block's attribute in the base tile (`TileEntityMekanism.java:325-334`).
        let block_type = mekanism_blocks::block_type(block_id)?;
        let upgrades = || Upgrades::for_block(block_type);
        let offset = recheck_offset(pos);
        let mut machine: Box<dyn MachineTile> = match block_id {
            "mekanism:purification_chamber" => Box::new(MachineTileOf(
                Chamber::purification_chamber(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:chemical_oxidizer" => Box::new(MachineTileOf(
                Oxidizer::new(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:chemical_infuser" => Box::new(MachineTileOf(
                Infuser::new(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:chemical_injection_chamber" => Box::new(MachineTileOf(
                Chamber::injection_chamber(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:chemical_dissolution_chamber" => Box::new(MachineTileOf(
                DissolutionChamber::new(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:chemical_washer" => Box::new(MachineTileOf(
                Washer::new(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:chemical_crystallizer" => Box::new(MachineTileOf(
                Crystallizer::new(upgrades(), offset, recipes)
                    .reported(format_args!("construct {block_id}"))?,
            )),
            "mekanism:isotopic_centrifuge" => Box::new(MachineTileOf(
                Centrifuge::new(upgrades(), offset, recipes)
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
    use mekanism_tile::redstone::RedstoneControl;
    use mekanism_tile::tick::TileTick;

    /// A host for the build-and-load path: Java's `loadAdditional` reads the level and the registry
    /// through one.
    fn host() -> mod_api::testing::FakeHost {
        mod_api::testing::FakeHost::new()
    }

    /// The block type `id` declares.
    fn block_type(id: &str) -> &'static mekanism_blocks::content::blocktype::BlockType {
        mekanism_blocks::block_type(id)
            .unwrap_or_else(|| panic!("{id} is not a declared block type"))
    }

    /// A stack of `minecraft:stick` carrying an upgrade type, which is the item an upgrade is
    /// installed as (`IUpgradeHelper.asStack`: an `ItemUpgrade` sets
    /// `MekanismDataComponents.UPGRADE_TYPE`).
    fn upgrade_stack(upgrade: &str) -> mod_api::ItemStack {
        use mod_api::prelude::ItemsHost;
        let id = mod_api::Identifier::parse("minecraft:stick").expect("a valid item id");
        let mut host = host();
        crate::test_items::resolve(&mut host);
        let key = host.item_key(&id).expect("the resolved test item");
        let mut stack = mod_api::ItemStack::new(key, 1).expect("a positive count");
        let mut patch = mod_api::Compound::new();
        patch.insert(
            mod_api::JavaString::from("mekanism:upgrade_type"),
            mod_api::Tag::String(mod_api::JavaString::from(upgrade)),
        );
        stack
            .apply_components(&patch)
            .expect("the upgrade type applies");
        stack
    }

    /// Puts `stack` in `slot` directly, as a player shift-clicking it in would (`setContents`).
    fn put(slot: &mekanism_inventory::slot::BasicInventorySlot, stack: mod_api::ItemStack) {
        let resource = mod_api::ItemResource::of(&stack);
        let contents =
            mekanism_api::resource::LargeResourceStack::of(resource, i64::from(stack.count()))
                .expect("a positive count");
        let _ = slot.set_contents(contents, None);
    }

    /// A level handle for the upgrade tick (`TileTick::tick_upgrades`).
    fn level() -> mod_api::LevelRef {
        mod_api::LevelRef::new(
            mod_api::WorldEpoch::new(1),
            mod_api::DimensionKey::OVERWORLD,
        )
    }

    /// `MekanismBlocks`' eight chemical machines are C1's declared machine types: a row here that
    /// C1 does not declare would leave a block entity with no block, and the order is the order
    /// `MekanismBlocks` declares them in (registration order is content identity).
    #[test]
    fn the_chemical_machines_are_c1s_declared_types_in_mekanisms_order() {
        for id in MACHINE_TILES {
            let block_type = mekanism_blocks::block_type(id)
                .unwrap_or_else(|| panic!("{id} is not a declared block type"));
            assert_eq!(block_type.tile_type(), Some(id), "{id}");
        }
        assert_eq!(
            MACHINE_TILES,
            [
                "mekanism:purification_chamber",
                "mekanism:chemical_oxidizer",
                "mekanism:chemical_infuser",
                "mekanism:chemical_injection_chamber",
                "mekanism:chemical_dissolution_chamber",
                "mekanism:chemical_washer",
                "mekanism:chemical_crystallizer",
                "mekanism:isotopic_centrifuge",
            ]
        );
    }

    /// Every row builds its machine, and another family's block builds none from this one: the
    /// check a wrong block id in the table would fail loudly on.
    #[test]
    fn every_row_builds_a_chemical_machine_and_no_other_family_builds_here() {
        for id in MACHINE_TILES {
            assert!(
                E2.machine_value(&mut host(), id, [0, 0, 0], None).is_some(),
                "{id} built no machine"
            );
        }
        for id in [
            "mekanism:enrichment_chamber",
            "mekanism:metallurgic_infuser",
            "mekanism:chemical_oxidizer_of_no_kind",
        ] {
            assert!(
                E2.machine_value(&mut host(), id, [0, 0, 0], None).is_none(),
                "{id} has no driver in E2"
            );
        }
    }

    /// `TileEntityMekanism.saveAdditional`'s keys are Mekanism's for a chemical machine too: the
    /// crystallizer's redstone mode goes into `control_type` and comes back out, and its chemical
    /// input tank is the slot `TileEntityChemicalCrystallizer` gives at (8, 65).
    #[test]
    fn a_chemical_machines_saved_scalars_round_trip() {
        let machine = E2
            .machine_value(
                &mut host(),
                "mekanism:chemical_crystallizer",
                [0, 0, 0],
                None,
            )
            .expect("the crystallizer is declared");
        let facts = machine.facts();
        assert!(
            machine
                .state()
                .lock()
                .set_control_type(facts, RedstoneControl::Low),
            "the mode changes from the default"
        );
        let mut tag = mod_api::Compound::default();
        machine.save_with_host(&host(), &mut tag);
        assert_eq!(
            tag.get(&"control_type".into()),
            Some(&mod_api::Tag::String("low".into())),
            "Mekanism's own key and serialized name"
        );

        let reloaded = E2
            .machine_value(
                &mut host(),
                "mekanism:chemical_crystallizer",
                [0, 0, 0],
                Some(&tag),
            )
            .expect("the crystallizer is declared");
        assert_eq!(
            reloaded.state().lock().redstone.control_type(),
            RedstoneControl::Low,
            "the mode a saved machine was left in"
        );
    }

    /// MekanismContainerTypes.java:107–112,131,137 binds these blocks to MekanismTileContainer,
    /// whose addSlots (lines 77–89) prepends the upgrade pair. The coordinates below identify
    /// the actual slot objects added by each tile's getInitialInventory, in handler order.
    #[test]
    fn packaged_menus_reach_each_tiles_java_inventory() {
        let chambers = &[(64, 17), (64, 53), (116, 35), (39, 35)][..];
        type Inventory<'a> = (&'a str, &'a [(i32, i32)], &'a [usize]);
        let inventories: &[Inventory<'_>] = &[
            // TileEntityAdvancedElectricMachine.java:160–169 (both chambers).
            ("purification_chamber", chambers, &[1, 4]),
            ("chemical_injection_chamber", chambers, &[1, 4]),
            // TileEntityChemicalOxidizer.java:122–129.
            ("chemical_oxidizer", &[(26, 36), (152, 55), (152, 14)], &[1]),
            // TileEntityChemicalInfuser.java:157–169.
            (
                "chemical_infuser",
                &[(6, 56), (154, 56), (80, 65), (154, 14)],
                &[1],
            ),
            // TileEntityChemicalDissolutionChamber.java:162–171.
            (
                "chemical_dissolution_chamber",
                &[(8, 65), (28, 36), (152, 55), (152, 14)],
                &[1],
            ),
            // TileEntityChemicalWasher.java:156–165.
            (
                "chemical_washer",
                &[(-21, 71), (-21, 102), (152, 56), (152, 14)],
                &[1, 3],
            ),
            // TileEntityChemicalCrystallizer.java:120–128.
            (
                "chemical_crystallizer",
                &[(8, 65), (129, 57), (152, 5)],
                &[1, 3],
            ),
            // TileEntityIsotopicCentrifuge.java:135–144.
            (
                "isotopic_centrifuge",
                &[(5, 56), (155, 56), (155, 14)],
                &[1],
            ),
        ];
        for &(name, positions, results) in inventories {
            let id = format!("mekanism:{name}");
            let tile = E2.machine_value(&mut host(), &id, [0; 3], None).unwrap();
            let slots = tile.container_slots();
            let coords: Vec<_> = slots
                .iter()
                .map(|slot| (slot.gui_x(), slot.gui_y()))
                .collect();
            assert_eq!(coords, positions, "{id}");
            let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("data/mekanism/sunrise/menu")
                .join(format!("{name}.json"));
            let json: serde_json::Value =
                serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            let mapping: Vec<_> = [None, None]
                .into_iter()
                .chain((0..positions.len()).map(Some))
                .collect();
            assert_eq!(json["block_slots"], serde_json::json!(mapping), "{id}");
            assert_eq!(E2.storage_layout(&id).unwrap().block_slots, mapping, "{id}");
            assert_eq!(json["results"], serde_json::json!(results), "{id}");
        }
    }

    /// TileComponentUpgrade.java:257–262 and IListContainerType.java:80–108 put only the
    /// occupied upgrade slot in component_upgrade.items. The engine retains its own Items.
    #[test]
    fn washer_saves_and_restores_its_upgrade_output_independently_of_handler_one() {
        use mod_api::{Compound, Tag};
        let mut host = host();
        let block = "mekanism:chemical_washer";
        let machine = E2.machine_value(&mut host, block, [0; 3], None).unwrap();
        let stack = upgrade_stack("mekanism:speed");
        put(
            machine.upgrades().unwrap().output_slot().base(),
            stack.clone(),
        );

        let result = Tag::List(vec![Tag::compound([
            ("Slot", Tag::Byte(1)),
            ("id", Tag::String("minecraft:bucket".into())),
            ("count", Tag::Int(4)),
        ])]);
        let mut saved: Compound = [("Items".into(), result.clone())].into();
        machine.save_with_host(&host, &mut saved);
        let child = Tag::compound([(
            "items",
            Tag::List(vec![Tag::compound([
                ("container", Tag::Byte(1)),
                (
                    "stored",
                    Tag::compound([
                        (
                            "type",
                            Tag::compound([
                                ("id", Tag::String("minecraft:stick".into())),
                                ("count", Tag::Int(1)),
                                (
                                    "components",
                                    Tag::compound([(
                                        "mekanism:upgrade_type",
                                        Tag::String("mekanism:speed".into()),
                                    )]),
                                ),
                            ]),
                        ),
                        ("amount", Tag::Long(1)),
                    ]),
                ),
            ])]),
        )]);
        assert_eq!(saved.get(&"component_upgrade".into()), Some(&child));
        assert_eq!(saved.get(&"Items".into()), Some(&result));
        let restored = E2
            .machine_value(&mut host, block, [0; 3], Some(&saved))
            .unwrap();
        assert_eq!(
            restored
                .upgrades()
                .unwrap()
                .output_slot()
                .base()
                .as_item_stack(),
            Some(stack)
        );
        assert!(restored.upgrades().unwrap().input_slot().base().is_empty());
    }

    /// A chemical machine's upgrades come from its block type's `AttributeUpgradeSupport`, as
    /// every machine's do (`TileEntityMekanism.java:325-334`): the oxidizer declares
    /// `DEFAULT_MACHINE_UPGRADES` (`crates/mekanism-blocks/src/content/blocktype/types.rs:596`)
    /// and the dissolution chamber `DEFAULT_ADVANCED_MACHINE_UPGRADES`
    /// (`.../types.rs:560`), the tag that adds `mekanism:chemical`. Before the component existed
    /// this family answered `Upgrades::none` and no machine had an upgrade window at all.
    #[test]
    fn a_chemical_machines_upgrades_are_its_block_types_tag() {
        for (id, tag) in [
            (
                "mekanism:chemical_oxidizer",
                "mekanism:upgrade_support/default_machine",
            ),
            (
                "mekanism:chemical_dissolution_chamber",
                "mekanism:upgrade_support/default_advanced_machine",
            ),
        ] {
            let machine = E2
                .machine_value(&mut host(), id, [0, 0, 0], None)
                .unwrap_or_else(|| panic!("{id} built no machine"));
            let component = machine
                .upgrades()
                .unwrap_or_else(|| panic!("{id} has no upgrade component"));
            assert_eq!(component.supported_types(), tag, "{id}'s support tag");
        }
    }

    /// The component's install reaches the chemical machine's own numbers in the same tick.
    ///
    /// Java: `TileComponentUpgrade.tickServer` installs on the twenty-first tick
    /// (`UPGRADE_TICKS_REQUIRED = 20`), `setUpgrades` recalculates, and
    /// `TileEntityProgressMachine.recalculateUpgrades` sets
    /// `ticksRequired = UpgradeUtils.getTicks(baseTicksRequired, speed, totalInstalled)`.
    /// `TileEntityChemicalOxidizer.BASE_TICKS_REQUIRED = 5 * SharedConstants.TICKS_PER_SECOND`
    /// = 100 (`TileEntityChemicalOxidizer.java:67`), so one speed upgrade out of eight gives
    /// `100 * 10^(-1/8)` = 74.99 and `clampToInt` truncates to 74 (`UpgradeUtils.java:75-86`).
    #[test]
    fn an_install_reaches_a_chemical_machines_ticks_in_the_same_tick() {
        // The install asks the live `mekanism:upgrade` tags (`TileComponentUpgrade.java:213`);
        // the oxidizer's shipped `default_machine.json` lists `mekanism:speed`.
        let mut host = mekanism_test_host::TestHost::default();
        let mut tile = MachineTileOf(
            Oxidizer::new(
                Upgrades::for_block(block_type("mekanism:chemical_oxidizer")),
                0,
                Recipes::installed(),
            )
            .expect("the oxidizer builds"),
        );
        assert_eq!(tile.0.machine.machine.ticks_required(), 100);
        let component = tile
            .0
            .machine
            .machine
            .upgrades
            .component()
            .expect("the oxidizer supports upgrades")
            .component()
            .clone();
        put(
            component.input_slot().base(),
            upgrade_stack(mekanism_api::upgrade::ids::SPEED),
        );
        host.registry_entry_tags
            .entry(mekanism_api::registries::keys::UPGRADES.to_owned())
            .or_default()
            .entry(mekanism_api::upgrade::ids::SPEED.to_owned())
            .or_default()
            .insert(component.supported_types().to_owned());

        let mut installed_on = None;
        for tick in 1..=21 {
            TileTick::tick_upgrades(&mut tile, &mut host, level(), [0, 0, 0]);
            if component.upgrades_of(mekanism_api::upgrade::ids::SPEED) == 1 {
                installed_on.get_or_insert(tick);
            }
        }
        assert_eq!(installed_on, Some(21), "the install tick");
        assert_eq!(tile.0.machine.machine.ticks_required(), 74);
    }
}
