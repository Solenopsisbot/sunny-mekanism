// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E3d's eight utility machines: the second row of the content family table
//! ([`super::FAMILIES`]).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntitySeismicVibrator` | `mekanism_utility_machines::SeismicVibrator` |
//! | `TileEntityNutritionalLiquifier` | `mekanism_utility_machines::NutritionalLiquifier` |
//! | `TileEntityOredictionificator` | `mekanism_utility_machines::Oredictionificator` |
//! | `TileEntityResistiveHeater` | `mekanism_utility_machines::ResistiveHeater` |
//! | `TileEntityFuelwoodHeater` | `mekanism_utility_machines::FuelwoodHeater` |
//! | `TileEntityPigmentExtractor` | `mekanism_utility_machines::PigmentExtractor` |
//! | `TileEntityPigmentMixer` | `mekanism_utility_machines::PigmentMixer` |
//! | `TileEntityPaintingMachine` | `mekanism_utility_machines::PaintingMachine` |
//!
//! The crate hands this table one value per block entity ([`UtilityMachine`]) built from the block
//! id, the tile's position, the error recheck's offset and the installed recipe table; this file is
//! the row that names the ids and gives that value both traits a block entity needs
//! ([`MachineTile`] and C3's [`TileTick`]).
//!
//! **A menu's values and its screen.** The machines state their tracked values in their own crate
//! ([`mekanism_utility_machines::driver::UtilityMachine::track_container`]), which the block entity
//! part turns into the block entity's data slots; this file answers the two halves the registration
//! asks a family for: what each menu tracks ([`MachineFamily::tracked_slots`], the menu file's
//! `data_slots`) and the elements its screen builds from those slots
//! ([`MachineFamily::elements`], `mekanism_utility_machines::readout::menu_elements`).
//!
//! [`TileTick`]: mekanism_tile::tick::TileTick

use mekanism_api::chemical::ChemicalResource;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::FluidResource;
use mekanism_api::heat::HeatCapacitor;
use mekanism_api::resource::ResourceContainer;
use mekanism_capabilities::{EnergyHandlerManager, SideConfiguration};
use mekanism_machines::base::Recipes;
use mekanism_screens::screen::registry::ScreenElements;
use mekanism_tile::menu_data::{MenuScalar, RecipeContainers};
use mekanism_utility_machines::driver::{BLOCK_IDS, UtilityMachine};
use std::sync::Arc;

use super::storage::{MachineItemFace as Face, MachineStorageLayout};
use super::{MachineFamily, MachineMenu, MachineTile, MachineTileOf, recheck_offset};

/// E3d's machines: the block id of each.
///
/// The list is the machine crate's own ([`BLOCK_IDS`]), because it is the crate that declares which
/// blocks it drives; a machine's block id is its block entity type's id and its menu's name
/// (Mekanism's `IHasTileEntity` one-type-per-block rule). The order the blocks are **declared** in
/// is [`super::MACHINE_BLOCKS`]'.
pub const MACHINE_TILES: [&str; 8] = BLOCK_IDS;

/// E3d: the eight utility machines (`MekanismBlocks.java:629, 674, 759, 771, 797, 832, 850, 870`).
pub struct E3D;

impl MachineFamily for E3D {
    fn menus(&self) -> &'static [MachineMenu] {
        &MENUS
    }

    fn storage_layout(&self, block: &str) -> Option<MachineStorageLayout> {
        layout(block)
    }

    fn machine_value(
        &self,
        host: &mut dyn mod_api::ServerHost,
        block_id: &str,
        pos: [i32; 3],
        saved: Option<&mod_api::Compound>,
    ) -> Option<Box<dyn MachineTile>> {
        let machine =
            UtilityMachine::build(block_id, pos, recheck_offset(pos), Recipes::installed())?;
        let mut machine: Box<dyn MachineTile> = Box::new(MachineTileOf(machine));
        if let Some(tag) = saved {
            machine.load(host, tag);
        }
        Some(machine)
    }

    /// The elements `menu`'s screen builds (`addGuiElements`): this family's machines read their
    /// values from the menu's data slots, so the crate that owns them builds the screen
    /// (`mekanism_utility_machines::readout::menu_elements`).
    fn elements(&self, menu: &str) -> Option<ScreenElements> {
        mekanism_utility_machines::readout::menu_elements(menu)
    }

    /// How many data slots this family's machine for `menu` tracks, which is the menu file's
    /// `data_slots` (`TrackedList::next_slot`).
    fn tracked_slots(&self, menu: &str) -> Option<i32> {
        mekanism_utility_machines::readout::menu_slots(menu)
    }
}

// MekanismTileContainer.addSlots puts the upgrade component first when the block supports it.
const ONE: &[Option<usize>] = &[Some(0)];
const TWO: &[Option<usize>] = &[Some(0), Some(1)];
const UPGRADE_ONE: &[Option<usize>] = &[None, None, Some(0)];
const UPGRADE_THREE: &[Option<usize>] = &[None, None, Some(0), Some(1), Some(2)];
const UPGRADE_FOUR: &[Option<usize>] = &[None, None, Some(0), Some(1), Some(2), Some(3)];
const UPGRADE_FIVE: &[Option<usize>] = &[None, None, Some(0), Some(1), Some(2), Some(3), Some(4)];

// MachineMenu and the shared ITEMS provider both use handler indices for automation roles.
// A holder that names no side reaches every side with its whole inventory
// (BasicContainerHolder.java:35–39): the vibrator, the resistive heater and the fuelwood heater.
const ALL_SIDES_FACES: [Face; 6] = [Face::both(&[0]); 6];
const LIQUIFIER_FACES: [Face; 6] = Face::io(&[0, 2], &[1, 3], &[4], false);
// `setupIOConfig(ITEM, input, output)` under `LightConfigInfo.OUT_NO_EJECT`: every side an input
// but the right output (TileEntityOredictionificator.java:61, MekanismBlocks.java:763).
const OREDICTIONIFICATOR_FACES: [Face; 6] = [
    Face::input(&[0]),
    Face::input(&[0]),
    Face::output(&[1]),
    Face::input(&[0]),
    Face::input(&[0]),
    Face::input(&[0]),
];
const PIGMENT_EXTRACTOR_FACES: [Face; 6] = Face::io(&[0], &[1], &[2], false);
const PAINTING_FACES: [Face; 6] = Face::io_extra(&[1], &[2], &[0], &[3]);

macro_rules! utility_menus {
    ($($block:literal => ($slots:ident, $inputs:expr, $outputs:expr, $faces:expr)),+ $(,)?) => {
        pub static MENUS: [MachineMenu; MACHINE_TILES.len()] = [$(MachineMenu {
            block: $block,
            slots: $slots.len(),
            inputs: $inputs,
            outputs: $outputs,
        }),+];

        fn layout(block: &str) -> Option<MachineStorageLayout> {
            match block {
                $($block => Some(MachineStorageLayout::new($slots, $inputs, $outputs).with_faces(&$faces)),)+
                _ => None,
            }
        }
    };
}

utility_menus! {
    "mekanism:seismic_vibrator" => (ONE, &[0], &[0], &ALL_SIDES_FACES),
    "mekanism:nutritional_liquifier" => (UPGRADE_FIVE, &[0, 2, 4], &[1, 3, 4], &LIQUIFIER_FACES),
    "mekanism:oredictionificator" => (TWO, &[0], &[1], &OREDICTIONIFICATOR_FACES),
    "mekanism:resistive_heater" => (UPGRADE_ONE, &[0], &[0], &ALL_SIDES_FACES),
    "mekanism:fuelwood_heater" => (ONE, &[0], &[], &ALL_SIDES_FACES),
    "mekanism:pigment_extractor" => (UPGRADE_THREE, &[0, 2], &[1, 2], &PIGMENT_EXTRACTOR_FACES),
    "mekanism:pigment_mixer" => (UPGRADE_FOUR, &[0, 1, 2, 3], &[0, 1, 2, 3], &Face::TWO_INPUT),
    "mekanism:painting_machine" => (UPGRADE_FOUR, &[0, 1, 3], &[0, 2, 3], &PAINTING_FACES),
}

/// E3d's machine value behind both traits its block entity needs.
///
/// The [`machine_tile!`](super::machine_tile) rows are E1's shape, a machine whose `Machine` sits at
/// `value.machine.machine`; a driver value answers the same questions itself, so this is the one row
/// written out. Java's tile sees its level for the first time in the tick
/// (`ITileWrapper.getTileGlobalPos`), which is why [`UtilityMachine::locate`] runs there.
impl MachineTile for MachineTileOf<UtilityMachine> {
    fn facts(&self) -> mekanism_tile::facts::TileFacts {
        self.0.facts()
    }

    fn state(&self) -> mekanism_tile::state::SharedState {
        self.0.state()
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        self.0.attributes()
    }

    fn run(&mut self, host: &mut dyn mod_api::ServerHost) -> bool {
        self.0.tick(host)
    }

    fn tick_server(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        pos: [i32; 3],
        state: mod_api::BlockState,
    ) -> bool {
        self.0.locate(level);
        if let Some(facing) = MachineTile::attributes(self).facing(&*host, state) {
            self.0.set_facing(facing);
        }
        mekanism_tile::tick::run(host, self, level, pos, state)
    }

    fn energy_container(&self) -> Option<Arc<dyn EnergyContainer>> {
        self.0.energy_container()
    }

    fn bind_energy_handler(
        &self,
        sides: Arc<dyn SideConfiguration>,
    ) -> Option<&EnergyHandlerManager> {
        self.0.bind_energy_handler(sides)
    }

    fn energy_handler(&self) -> Option<&EnergyHandlerManager> {
        self.0.energy_handler()
    }

    fn recipe_containers(&self) -> Option<RecipeContainers> {
        self.0.recipe_containers()
    }

    fn heat_capacitor(&self) -> Option<Arc<dyn HeatCapacitor>> {
        self.0.heat_capacitor()
    }

    fn save(&self, tag: &mut mod_api::Compound) {
        self.0.save(tag);
    }

    fn container_slots(&self) -> Vec<std::sync::Arc<mekanism_inventory::slot::BasicInventorySlot>> {
        self.0.container_slots()
    }

    fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut mod_api::Compound) {
        self.0.save_with_host(host, tag);
    }

    fn load(&mut self, host: &mut dyn mod_api::ServerHost, tag: &mod_api::Compound) {
        self.0.load(host, tag);
    }

    /// The machine's own GUI arms (`ENERGY_USAGE` for the resistive heater), which run before the
    /// base tile's.
    fn gui_arms(&mut self) -> Option<&mut dyn mekanism_tile::gui_interaction::GuiArms> {
        Some(&mut self.0)
    }

    /// The values this machine's menu tracks (`TileEntityMekanism.addContainerTrackers`), which the
    /// block entity's data slots carry to every open menu.
    fn track_container(&self, tracked: &mut mekanism_tile::menu_data::TrackedList) {
        self.0.track_container(tracked);
    }

    /// The machine's own tracked scalar, read by the name its menu tracks it under
    /// (`SyncableInt.create(this::getX, …)`): W41's seam (`MenuPlan::track_machine`).
    fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        self.0.menu_value(name)
    }

    /// The machine's upgrade component (`IUpgradeTile.getComponent`): the driver built it from the
    /// block type, so the three tiles without `AttributeUpgradeSupport` answer `None`.
    fn upgrades(&self) -> Option<mekanism_tile::component::upgrade::TileComponentUpgrade> {
        self.0.upgrades()
    }

    /// The machine's filter list (`ITileFilterHolder.getFilterManager`): the oredictionificator's
    /// manager, and `None` for the other seven utility machines.
    fn filter_manager(
        &self,
    ) -> Option<std::sync::Arc<std::sync::Mutex<mekanism_content::filter::FilterManager>>> {
        self.0.filter_manager()
    }

    /// The machine's fluid tanks (`getFluidTanks`): the nutritional liquifier's, and none for the
    /// other seven.
    fn fluid_tanks(&self) -> Vec<std::sync::Arc<dyn ResourceContainer<FluidResource>>> {
        super::fluid_tank_handles(self.0.fluid_tanks())
    }

    /// The machine's chemical tanks (`getChemicalTanks`): the pigment extractor's, mixer's and
    /// painting machine's.
    fn chemical_tanks(&self) -> Vec<std::sync::Arc<dyn ResourceContainer<ChemicalResource>>> {
        super::chemical_tank_handles(self.0.chemical_tanks())
    }
}

impl mekanism_tile::tick::TileTick for MachineTileOf<UtilityMachine> {
    fn facts(&self) -> mekanism_tile::facts::TileFacts {
        <Self as MachineTile>::facts(self)
    }

    fn state(&self) -> mekanism_tile::state::SharedState {
        <Self as MachineTile>::state(self)
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        <Self as MachineTile>::attributes(self)
    }

    /// `TileComponentUpgrade.tickServer`, then the machine's own numbers when an upgrade changed:
    /// step 3 of C3's order installs, and the machine recalculates in the same tick, before step
    /// 7's work (`TileComponentUpgrade.java:146-152`, `docs/gaps/port-w50.md`'s deviation).
    fn tick_upgrades(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        _level: mod_api::LevelRef,
        _pos: [i32; 3],
    ) {
        self.0.tick_upgrades(host);
    }

    fn on_update_server(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        _level: mod_api::LevelRef,
        _pos: [i32; 3],
        _state: mod_api::BlockState,
    ) -> bool {
        <Self as MachineTile>::run(self, host)
    }

    fn check_energy_tick(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        _pos: [i32; 3],
    ) {
        if self.0.energy_handler().is_some() {
            if let Some(time) = level.game_time(host) {
                self.0.check_energy_tick(time);
            } else {
                log::warn!("Cannot rotate received energy without the resident level time");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_tile::redstone::RedstoneControl;

    /// A host for the build-and-load path: Java's `loadAdditional` reads the level and the registry
    /// through one.
    fn host() -> mod_api::testing::FakeHost {
        mod_api::testing::FakeHost::new()
    }

    /// `InputInventorySlot.at((itemType, _) -> hasResult(...), this::hasFilterableTags, ...)`
    /// (`TileEntityOredictionificator.java:69`): the input admits an item only when an enabled
    /// filter would rewrite it, while a resident stack only needs a filterable tag. The host's tags
    /// answer both.
    #[test]
    fn oredictionificator_insert_needs_a_filter_and_a_resident_stack_needs_only_a_tag() {
        use mekanism_api::AutomationType;
        use mekanism_api::resource::ResourceContainer as _;
        use mekanism_content::filter::FilterKind;
        use mekanism_content::filter::oredictionificator::OredictionificatorItemFilter;
        use mekanism_machines::base::Recipes;
        use mekanism_test_host::TestHost;
        use mekanism_utility_machines::driver::UtilityMachine;
        use mod_api::prelude::{ItemsHost, TagsHost};
        use mod_api::{HostTransaction, Identifier, ItemResource, ItemStack};
        use std::sync::Arc;

        mod_api::testing::with_recipe_types(&[], || {
            let mut host = TestHost::default();
            let id = |name: &str| Identifier::parse(name).expect("a valid id");
            let iron = id("minecraft:iron_ingot");
            let gold = id("minecraft:gold_ingot");
            let stick = id("minecraft:stick");
            crate::test_items::resolve(&mut host.fake);
            let key =
                |host: &TestHost, id: &Identifier| host.fake.item_key(id).expect("a resolved item");
            let iron = key(&host, &iron);
            let gold = key(&host, &gold);
            let stick = key(&host, &stick);
            let ingot_tag = id("c:ingots/iron");
            let ingots = id("c:ingots");
            host.item_tags
                .insert(iron, vec![ingots.clone(), ingot_tag.clone()]);
            host.item_tags.insert(stick, vec![ingots.clone()]);
            let tag_key = |host: &TestHost, tag: &Identifier| {
                host.tags().key(tag).expect("a tag key").typed()
            };
            host.tag_members
                .insert(tag_key(&host, &ingot_tag), vec![iron, gold]);

            let mut machine = UtilityMachine::build(
                "mekanism:oredictionificator",
                [0, 0, 0],
                0,
                Recipes::installed(),
            )
            .expect("the oredictionificator");
            let input = Arc::clone(&machine.container_slots()[0]);
            let output = Arc::clone(&machine.container_slots()[1]);
            let stack = |key| ItemStack::new(key, 1).expect("a single item");
            let iron = ItemResource::of(&stack(iron));
            let stick = ItemResource::of(&stack(stick));

            // No filter: an item with a filterable tag is a valid resident but is not admitted.
            assert!(input.is_valid(&host, &iron));
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    input.insert(&iron, 1, host, tx, AutomationType::External),
                    Ok(0)
                );
                // `OutputInventorySlot` is manual on both sides (OutputInventorySlot.java:14–17).
                assert_eq!(
                    output.insert(&iron, 1, host, tx, AutomationType::External),
                    Ok(0)
                );
                Ok(())
            })
            .unwrap();
            assert!(input.as_item_stack().is_none());

            // An enabled filter on another tag admits nothing.
            let list = machine
                .filter_manager()
                .expect("the oredictionificator keeps a list");
            let mut manager = list.lock().expect("the list is not poisoned");
            assert!(manager.add_filter(FilterKind::OredictionificatorItem(
                OredictionificatorItemFilter::with(true, Some(id("c:ingots/gold")), None)
            )));
            drop(manager);
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    input.insert(&iron, 1, host, tx, AutomationType::External),
                    Ok(0)
                );
                Ok(())
            })
            .unwrap();
            let list = machine
                .filter_manager()
                .expect("the oredictionificator keeps a list");
            let mut manager = list.lock().expect("the list is not poisoned");
            assert!(manager.add_filter(FilterKind::OredictionificatorItem(
                OredictionificatorItemFilter::with(true, Some(ingot_tag.clone()), None)
            )));
            drop(manager);
            // A new filter has no tag members until the tick its `markForSave` flags rereads them.
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    input.insert(&iron, 1, host, tx, AutomationType::External),
                    Ok(0)
                );
                Ok(())
            })
            .unwrap();
            machine.tick(&mut host);
            let members = machine
                .filter_manager()
                .expect("the oredictionificator keeps a list")
                .lock()
                .expect("the list is not poisoned")
                .filters()
                .last()
                .cloned();
            // The tag's first member is the filter's output (`getResult`).
            let Some(FilterKind::OredictionificatorItem(mut filter)) = members else {
                panic!("the oredictionificator keeps oredictionificator filters");
            };
            assert_eq!(filter.get_result_element(), Some(iron.item()));
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    input.insert(&iron, 1, host, tx, AutomationType::External),
                    Ok(1)
                );
                Ok(())
            })
            .unwrap();
            assert_eq!(
                input.as_item_stack(),
                Some(iron.to_stack(1).expect("one item"))
            );

            // `hasFilterableTags` alone: an item with a tag the config cannot filter is neither.
            assert!(!input.is_valid(&host, &stick));
            assert!(input.is_valid(&host, &iron));
        });
    }

    /// `MekanismBlocks`' eight utility machine rows and this family's list are the same eight
    /// (`MekanismBlocks.java:629, 674, 759, 771, 797, 832, 850, 870`), and each is a declared block
    /// type whose tile is the block: a row C1 does not declare would leave a block entity with no
    /// block.
    #[test]
    fn the_utility_family_names_c1s_eight_utility_machines() {
        assert_eq!(
            MACHINE_TILES,
            [
                "mekanism:seismic_vibrator",
                "mekanism:nutritional_liquifier",
                "mekanism:oredictionificator",
                "mekanism:resistive_heater",
                "mekanism:fuelwood_heater",
                "mekanism:pigment_extractor",
                "mekanism:pigment_mixer",
                "mekanism:painting_machine",
            ]
        );
        for id in MACHINE_TILES {
            let block_type = mekanism_blocks::block_type(id)
                .unwrap_or_else(|| panic!("{id} is not a declared block type"));
            assert_eq!(block_type.tile_type(), Some(id), "{id}");
        }
    }

    /// MekanismContainerTypes.java:123,127,133,138–139,144–146 uses MekanismTileContainer;
    /// its addSlots (lines 71–86) prepends the two upgrade slots only for supporting tiles.
    /// Each coordinate below identifies the actual slot added by the cited getInitialInventory.
    #[test]
    fn utility_handlers_follow_java_inventory_order_and_automation_roles() {
        let mut host = host();
        for (block, prefix, coordinates, inputs, outputs) in [
            // TileEntitySeismicVibrator.java:56–59
            ("seismic_vibrator", 0, &[(143, 35)][..], &[0][..], &[0][..]),
            // TileEntityNutritionalLiquifier.java:125,156–167
            (
                "nutritional_liquifier",
                2,
                &[(26, 36), (110, 36), (155, 25), (155, 56), (155, 5)],
                &[0, 2, 4],
                &[1, 3, 4],
            ),
            // TileEntityOredictionificator.java:61,66–71
            (
                "oredictionificator",
                0,
                &[(56, 115), (164, 115)],
                &[0],
                &[1],
            ),
            // TileEntityResistiveHeater.java:86–89
            ("resistive_heater", 2, &[(15, 35)], &[0], &[0]),
            // TileEntityFuelwoodHeater.java:56–59; FuelInventorySlot.java:22–25
            ("fuelwood_heater", 0, &[(15, 29)], &[0], &[]),
            // TileEntityPigmentExtractor.java:93,123–130
            (
                "pigment_extractor",
                2,
                &[(26, 36), (152, 55), (152, 14)],
                &[0, 2],
                &[1, 2],
            ),
            // TileEntityPigmentMixer.java:114–118,164–176
            (
                "pigment_mixer",
                2,
                &[(6, 56), (154, 56), (80, 65), (154, 14)],
                &[0, 1, 2, 3],
                &[0, 1, 2, 3],
            ),
            // TileEntityPaintingMachine.java:110,142–152
            (
                "painting_machine",
                2,
                &[(6, 56), (45, 35), (116, 35), (144, 35)],
                &[0, 1, 3],
                &[0, 2, 3],
            ),
        ] {
            let id = format!("mekanism:{block}");
            let machine = E3D.machine_value(&mut host, &id, [0; 3], None).unwrap();
            let layout = E3D.storage_layout(&id).unwrap();
            let handlers = machine.container_slots();
            assert_eq!((layout.inputs, layout.outputs), (inputs, outputs), "{id}");
            assert_eq!(handlers.len(), coordinates.len(), "{id}");
            let mapping: Vec<_> = std::iter::repeat_n(None, prefix)
                .chain((0..coordinates.len()).map(Some))
                .collect();
            assert_eq!(layout.block_slots, mapping, "{id}");
            for (i, (slot, &expected)) in handlers.iter().zip(coordinates).enumerate() {
                assert_eq!((slot.gui_x(), slot.gui_y()), expected, "{id} handler {i}");
            }
        }
    }

    /// Every row of the family builds its machine, and a block another family drives builds none:
    /// the check a row added over a block the crate cannot build would fail loudly on.
    #[test]
    fn every_utility_row_builds_a_machine_and_no_other_block_does() {
        for id in MACHINE_TILES {
            assert!(
                E3D.machine_value(&mut host(), id, [0, 0, 0], None)
                    .is_some(),
                "{id} built no machine"
            );
        }
        // E1's machines, an E3b miner and a vanilla block: other families or none at all.
        for id in [
            "mekanism:enrichment_chamber",
            "mekanism:digital_miner",
            "minecraft:furnace",
        ] {
            assert!(
                E3D.machine_value(&mut host(), id, [0, 0, 0], None)
                    .is_none(),
                "{id} is not one of E3d's machines"
            );
        }
    }

    /// `TileEntityMekanism.saveAdditional`'s `control_type` (`TileEntityMekanism.java:774-797`) is
    /// the value a saved block entity keeps: the family's `saved` argument hands the compound to
    /// the machine, and a machine that declares redstone comes back in the mode it was left in.
    /// The fuelwood heater, which declares none, writes only the base keys.
    #[test]
    fn a_utility_machines_saved_scalars_round_trip() {
        for id in MACHINE_TILES {
            let machine = E3D
                .machine_value(&mut host(), id, [0, 0, 0], None)
                .unwrap_or_else(|| panic!("{id} built no machine"));
            let facts = machine.facts();
            if !facts.supports_redstone {
                let mut tag = mod_api::Compound::default();
                machine.save(&mut tag);
                assert!(
                    tag.get(&"control_type".into()).is_none(),
                    "{id} declares no redstone, so Java writes no mode"
                );
                continue;
            }
            assert!(
                machine
                    .state()
                    .lock()
                    .set_control_type(facts, RedstoneControl::Low),
                "{id}: the mode changes from the default"
            );
            let mut tag = mod_api::Compound::default();
            machine.save(&mut tag);
            assert_eq!(
                tag.get(&"control_type".into()),
                Some(&mod_api::Tag::String("low".into())),
                "{id}: Mekanism's own key and serialized name"
            );
            let reloaded = E3D
                .machine_value(&mut host(), id, [0, 0, 0], Some(&tag))
                .unwrap_or_else(|| panic!("{id} built no machine"));
            assert_eq!(
                reloaded.state().lock().redstone.control_type(),
                RedstoneControl::Low,
                "{id}: the mode a saved machine was left in"
            );
        }
    }

    /// The family row hands C3's step 3 and the `upgrades` action the driver's component: five of
    /// the eight blocks declare `AttributeUpgradeSupport` and three (the menu table's note above)
    /// declare none, so `TileEntityMekanism.java:325-327` builds no component for them.
    #[test]
    fn the_family_row_answers_each_machines_upgrade_component() {
        for id in MACHINE_TILES {
            let machine = E3D
                .machine_value(&mut host(), id, [0, 0, 0], None)
                .unwrap_or_else(|| panic!("{id} built no machine"));
            let expected = !matches!(
                id,
                "mekanism:seismic_vibrator"
                    | "mekanism:oredictionificator"
                    | "mekanism:fuelwood_heater"
            );
            assert_eq!(
                machine.upgrades().is_some(),
                expected,
                "{id}: its block type's upgrade support"
            );
        }
    }

    #[test]
    fn utility_family_exposes_energy_heat_and_recipe_containers_per_machine() {
        let mut h = host();
        for id in MACHINE_TILES {
            let machine = E3D.machine_value(&mut h, id, [0, 64, 0], None).unwrap();
            let powered = !matches!(
                id,
                "mekanism:oredictionificator" | "mekanism:fuelwood_heater"
            );
            let heated = matches!(id, "mekanism:resistive_heater" | "mekanism:fuelwood_heater");
            let has_recipe_items = matches!(
                id,
                "mekanism:nutritional_liquifier" | "mekanism:painting_machine"
            );
            assert_eq!(machine.energy_container().is_some(), powered, "{id}");
            assert_eq!(machine.heat_capacitor().is_some(), heated, "{id}");
            assert_eq!(
                machine.recipe_containers().is_some(),
                has_recipe_items,
                "{id}"
            );
        }
    }
}
