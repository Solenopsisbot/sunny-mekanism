// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E3b's two machines: the digital miner and the formulaic assemblicator (the fourth row of the
//! content family table, [`super::FAMILIES`]).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityDigitalMiner` | `mekanism_miner`'s [`MinerTile`] |
//! | `TileEntityFormulaicAssemblicator` | `mekanism_miner`'s [`AssemblicatorTile`] |
//! | `Machine.DIGITAL_MINER`'s block type (`MekanismBlocks.DIGITAL_MINER`) | [`MACHINE_TILES`]'s first id |
//! | `Machine.FORMULAIC_ASSEMBLICATOR` (`MekanismBlocks.FORMULAIC_ASSEMBLICATOR`) | its second |
//!
//! `MekanismBlocks.DIGITAL_MINER` is a bounding multiblock whose placed block is the centre of its
//! 3×2×3 hull; `FORMULAIC_ASSEMBLICATOR` is an ordinary machine block. Both values need the block
//! type's energy attribute and the energy-conversion table each charging slot
//! reads, which this file hands them ([`mekanism_machines::base::energy_attribute`],
//! [`mekanism_machines::conversions::EnergyConversionTable`]): the two machines sit below
//! `mekanism-machines` (that crate depends on `mekanism-machine-screens`, which depends on
//! `mekanism-miner`), so they cannot read either themselves.
//!
//! **The menus' values.** Each machine's menu carries its tracked list through the block entity's
//! data slots (`track_container` → `TrackedList`), and its screens read them back through the same
//! layout (`mekanism_machine_screens::{miner,assemblicator}`, `docs/gaps/port-w37.md`). The values
//! too wide for a data slot — the miner's inverse replacement target and missing stack, and the
//! assembler's nine formula stacks and eighteen stock-control entries — travel in the menu's own
//! payload (`mekanism:update_container`, `docs/briefs/wiring-8.md` §§ W42, W43). The miner tracks its filter list in that payload too.

use super::storage::{MachineItemFace as Face, MachineStorageLayout};
use super::{MachineFamily, MachineMenu, MachineTile, MachineTileOf};
use mekanism_miner::{AssemblicatorTile, CONFIG_VALUES, MinerTile, miner_menu_plan};
use mekanism_screens::screen::registry::ScreenElements;
use mekanism_tile::facts::TileFacts;
use mekanism_tile::menu_data::{MenuPlan, TrackedList};
use std::sync::{Arc, LazyLock};

/// E3b's machines: each block id is also its block entity type's id and its menu's name
/// (Mekanism's `IHasTileEntity` one-type-per-block rule).
pub const MACHINE_TILES: [&str; 2] = ["mekanism:digital_miner", ASSEMBLICATOR_MENU];

/// The digital miner's own menu.
pub const MINER_MENU: &str = "mekanism:digital_miner";

/// The formulaic assemblicator's menu (`FormulaicAssemblicatorContainer`), which is also its block
/// id and its block entity type's id.
pub const ASSEMBLICATOR_MENU: &str = "mekanism:formulaic_assemblicator";

/// The miner's configuration window (`DigitalMinerConfigContainer`): a second menu over the same
/// block entity, with no container slots of its own.
pub const MINER_CONFIG_MENU: &str = "mekanism:digital_miner_config";

// MekanismTileContainer.addSlots puts both component slots before the tile's inventory.
const fn block_slots<const N: usize>() -> [Option<usize>; N] {
    let mut mapping = [None; N];
    let mut i = 2;
    while i < N {
        mapping[i] = Some(i - 2);
        i += 1;
    }
    mapping
}

// Only the 27 main slots are assigned to the miner's top and back faces.
// BasicContainerHolder.getContainers returns the energy slot only for an unsided query.
const MAIN: &[usize] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26,
];
const MINER: MachineStorageLayout = MachineStorageLayout::new(&block_slots::<30>(), MAIN, MAIN)
    .with_faces(&[
        Face::CLOSED,
        Face::CLOSED,
        Face::CLOSED,
        Face::output(MAIN),
        Face::input(MAIN),
        Face::CLOSED,
    ]);
const ASSEMBLER: MachineStorageLayout = MachineStorageLayout::new(
    &block_slots::<37>(),
    &[
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 34,
    ],
    &[0, 28, 29, 30, 31, 32, 33, 34],
)
.with_faces(&Face::io_extra(
    &[
        1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
    ],
    &[28, 29, 30, 31, 32, 33],
    &[0],
    &[34],
));

const fn menu(block: &'static str, layout: MachineStorageLayout) -> MachineMenu {
    MachineMenu {
        block,
        slots: layout.block_slots.len(),
        inputs: layout.inputs,
        outputs: layout.outputs,
    }
}

pub static MENUS: [MachineMenu; 2] = [menu(MINER_MENU, MINER), menu(ASSEMBLICATOR_MENU, ASSEMBLER)];

/// E3b: the digital miner and the formulaic assemblicator.
pub struct E3b;

/// `MekanismConfig.general.minerMaxRadius`'s digit count, which caps the configuration window's
/// radius field (`GuiDigitalMinerConfig`: `Integer.toString(minerMaxRadius).length()`).
///
/// 32 in the config's default table, so three characters.
const MINER_RADIUS_LENGTH: usize = 3;

/// The level's `getMinY()`/`getMaxY()` digit count, which caps the window's two Y fields
/// (`GuiDigitalMinerConfig`'s constructor: `Math.max(Integer.toString(level.getMinY()).length(),
/// Integer.toString(level.getMaxY()).length())`).
///
/// Java reads the client player's level; a screen builder runs without a host, so this is the
/// overworld's `-64..=320`, three characters each (`docs/gaps/port-w37.md`).
const MINER_HEIGHT_LENGTH: usize = 3;

/// The miner's menu layout, from its block type alone (a screen has no block entity).
fn miner_plan() -> MenuPlan {
    static PLAN: LazyLock<MenuPlan> = LazyLock::new(|| {
        let block_type = mekanism_blocks::block_type(MINER_MENU)
            .expect("the digital miner's block type is declared");
        miner_menu_plan(block_type)
    });
    PLAN.clone()
}

/// The assembler's menu layout, from its block type alone: the shape its own tile tracks
/// ([`AssemblicatorTile::shape_over`]), which is what its screen builds too.
fn assemblicator_plan() -> MenuPlan {
    static PLAN: LazyLock<MenuPlan> = LazyLock::new(|| {
        let block_type = mekanism_blocks::block_type(ASSEMBLICATOR_MENU)
            .expect("the formulaic assemblicator's block type is declared");
        MenuPlan::of(&AssemblicatorTile::shape_over(TileFacts::of(
            block_type, true,
        )))
    });
    PLAN.clone()
}

/// How many data slots the miner's configuration window declares: the base list's nine values and
/// then the window's five (`CONFIG_VALUES`), which follow them in the one vector the block entity
/// has.
///
/// Java's `DigitalMinerConfigContainer` is a second container over the same tile
/// (`DigitalMinerConfigContainer.java:29-33`) and one block entity has one data vector, so the
/// window declares the base list's slots to reach its own (`docs/gaps/port-w37.md`). The engine
/// checks a blockless open's `data` against this, and a test ties it to the plan's offset and the
/// committed file, so the const cannot drift from either.
pub const MINER_CONFIG_SLOTS: i32 = 9 + CONFIG_VALUES as i32;

impl MachineFamily for E3b {
    fn menus(&self) -> &'static [MachineMenu] {
        &MENUS
    }

    fn storage_layout(&self, block: &str) -> Option<MachineStorageLayout> {
        match block {
            MINER_MENU => Some(MINER),
            ASSEMBLICATOR_MENU => Some(ASSEMBLER),
            _ => None,
        }
    }

    /// The elements each of E3b's screens adds (`addGuiElements`), built from the values its menu
    /// tracks ([`mekanism_machine_screens::miner`], [`mekanism_machine_screens::assemblicator`]).
    ///
    /// The miner's configuration window is a kind with no container slots of its own
    /// (`FrameSpec`'s 276 by 254 `GuiFilterHolder` panel), so it is no [`MachineMenu`] row and its
    /// kind is the frame table's; the registration asks every kind, not only the menus a family
    /// opens a block with ([`super::register_screens`]).
    fn elements(&self, menu: &str) -> Option<ScreenElements> {
        match menu {
            MINER_MENU => Some(mekanism_machine_screens::miner::digital_miner_elements(
                miner_plan(),
            )),
            MINER_CONFIG_MENU => Some(
                mekanism_machine_screens::miner::digital_miner_config_elements(
                    miner_plan(),
                    MINER_RADIUS_LENGTH,
                    MINER_HEIGHT_LENGTH,
                ),
            ),
            ASSEMBLICATOR_MENU => Some(
                mekanism_machine_screens::assemblicator::formulaic_assemblicator_elements(
                    assemblicator_plan(),
                ),
            ),
            _ => None,
        }
    }

    /// The data slots each menu carries, which the menu file's `data_slots` states:
    ///
    /// - the miner's own menu is its whole tracked list (`TrackedList::next_slot()`, 22 slots);
    /// - its configuration window is the same vector, and the engine sends indices `0..data_slots`
    ///   of it, so the window declares enough to reach its five values at the offset they sit at
    ///   (after the base list, 9) — Java's numbers and order, the port's offset
    ///   (`docs/gaps/port-w37.md`);
    /// - the assembler's is its tile's own layout: the base list's nine slots and its eight, the
    ///   two port-only flags included (`docs/gaps/port-w43.md`). Its 27 payloads take a property
    ///   index and no data slot, so they move neither number.
    fn tracked_slots(&self, menu: &str) -> Option<i32> {
        match menu {
            MINER_MENU => Some(miner_plan().width()),
            MINER_CONFIG_MENU => Some(MINER_CONFIG_SLOTS),
            ASSEMBLICATOR_MENU => Some(assemblicator_plan().width()),
            _ => None,
        }
    }

    fn machine_value(
        &self,
        host: &mut dyn mod_api::ServerHost,
        block_id: &str,
        _pos: [i32; 3],
        saved: Option<&mod_api::Compound>,
    ) -> Option<Box<dyn MachineTile>> {
        if !MACHINE_TILES.contains(&block_id) {
            return None;
        }
        let block_type = mekanism_blocks::block_type(block_id)?;
        let energy_attribute = mekanism_machines::base::energy_attribute(block_type);
        let conversions = Arc::new(mekanism_machines::conversions::EnergyConversionTable::new(
            mekanism_machines::base::Recipes::installed(),
        ));
        let mut tile: Box<dyn MachineTile> = match block_id {
            MINER_MENU => {
                let mut miner = MinerTile::new(block_type, energy_attribute, conversions)?;
                if let Some(controller) = crate::registration::chunk_loader_controller() {
                    miner = miner.with_chunk_loader(controller);
                }
                Box::new(MachineTileOf(miner))
            }
            ASSEMBLICATOR_MENU => Box::new(MachineTileOf(AssemblicatorTile::new(
                block_type,
                energy_attribute,
                conversions,
            )?)),
            _ => return None,
        };
        if let Some(tag) = saved {
            tile.load(host, tag);
        }
        Some(tile)
    }
}

// Neither value is one of E1's machines (the miner has no recipe loop and no `Machine`, and the
// assembler matches its own grid), so the `machine_tile!` row does not fit. Both ticks need their
// level and block state, which `MachineTile::run` does not carry: step 7 of C3's order is this
// family's `TileTick::on_update_server`, and `run` answers for a caller that has no level.
impl MachineTile for MachineTileOf<MinerTile> {
    fn facts(&self) -> TileFacts {
        self.0.facts()
    }

    fn state(&self) -> mekanism_tile::state::SharedState {
        self.0.state()
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        self.0.attributes()
    }

    fn container_slots(&self) -> Vec<Arc<mekanism_inventory::slot::BasicInventorySlot>> {
        self.0
            .slots()
            .iter()
            .chain(std::iter::once(self.0.energy_slot().base()))
            .cloned()
            .collect()
    }

    fn run(&mut self, _host: &mut dyn mod_api::ServerHost) -> bool {
        // `onUpdateServer` without a level: the miner's own tick reads its level, its position and
        // its block state (the facing), so it runs in `TileTick::on_update_server` instead. Nothing
        // asks for an update packet here.
        false
    }

    fn tick_server(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        pos: [i32; 3],
        state: mod_api::BlockState,
    ) -> bool {
        mekanism_tile::tick::run(host, self, level, pos, state)
    }

    fn save(&self, tag: &mut mod_api::Compound) {
        self.0.save(tag);
    }

    fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut mod_api::Compound) {
        self.0.save_with_host(host, tag);
    }

    fn load(&mut self, host: &mut dyn mod_api::ServerHost, tag: &mod_api::Compound) {
        self.0.load(host, tag);
    }

    /// The miner's upgrade component (`IUpgradeTile.getComponent`), built from the block type's
    /// `AttributeUpgradeSupport` (`mekanism_miner::MinerTile::upgrades_component`): `None` for a
    /// block type with no upgrade support.
    fn upgrades(&self) -> Option<mekanism_tile::component::upgrade::TileComponentUpgrade> {
        self.0.upgrades_component()
    }

    /// The values the miner's two menus carry (`TileEntityDigitalMiner.addContainerTrackers`): the
    /// base tile's list and then its own, which the block entity's data slots send
    /// (`docs/modding/src/how-to/world/machine-menu-data.md`).
    fn track_container(&self, tracked: &mut TrackedList) {
        self.0.track_container(tracked);
    }

    /// The miner's own scalar a tracked menu value reads, by name (W41's seam): the tile's
    /// `getRadius`, `isRunning`, `getToMine`, … as `MenuPlan::track_machine` asks for them.
    fn menu_value(&self, name: &str) -> Option<mekanism_menus::sync::MenuScalar> {
        self.0.menu_value(name)
    }

    /// The miner's own payload values by name (W45's seam): `getInverseReplaceTarget` and
    /// `getMissingStack` as the `Wire` bytes of a count-1 `Option<ItemStack>`, which
    /// `MenuPlan::track_payload_machine` decodes for the payload the menu tracks, and its filter
    /// list as the bytes of a `Vec<FilterValue>` (W53).
    fn menu_payload(&self, name: &str) -> Option<Vec<u8>> {
        self.0.menu_payload(name)
    }

    /// The miner's filter list (`ITileFilterHolder.getFilterManager`): the handle the filter
    /// payloads edit, which the action answers through this machine.
    fn filter_manager(
        &self,
    ) -> Option<std::sync::Arc<std::sync::Mutex<mekanism_content::filter::FilterManager>>> {
        mekanism_content::filter::holder::TileFilterHolder::filter_manager(&self.0)
    }

    /// The miner's own GUI arms (`INVERSE_BUTTON`, `SILK_TOUCH_BUTTON`, `AUTO_EJECT_BUTTON`, …),
    /// which run before the base tile's arms.
    fn gui_arms(&mut self) -> Option<&mut dyn mekanism_tile::gui_interaction::GuiArms> {
        Some(&mut self.0)
    }

    fn energy_container(&self) -> Option<Arc<dyn mekanism_api::energy::EnergyContainer>> {
        Some(self.0.energy_container())
    }

    fn bind_energy_handler(
        &self,
        sides: Arc<dyn mekanism_capabilities::holder::SideConfiguration>,
    ) -> Option<&mekanism_capabilities::EnergyHandlerManager> {
        self.0.bind_energy_handler(sides)
    }

    fn energy_handler(&self) -> Option<&mekanism_capabilities::EnergyHandlerManager> {
        self.0.energy_handler()
    }
}

impl MachineTile for MachineTileOf<AssemblicatorTile> {
    fn facts(&self) -> TileFacts {
        self.0.facts()
    }

    fn state(&self) -> mekanism_tile::state::SharedState {
        self.0.state()
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        self.0.attributes()
    }

    fn container_slots(&self) -> Vec<Arc<mekanism_inventory::slot::BasicInventorySlot>> {
        self.0.menu_slots()
    }

    fn run(&mut self, _host: &mut dyn mod_api::ServerHost) -> bool {
        // The assembler re-matches its grid and reads its level, so its tick runs in
        // `TileTick::on_update_server` as the miner's does.
        false
    }

    fn tick_server(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        pos: [i32; 3],
        state: mod_api::BlockState,
    ) -> bool {
        mekanism_tile::tick::run(host, self, level, pos, state)
    }

    fn save(&self, tag: &mut mod_api::Compound) {
        self.0.save(tag);
    }

    fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut mod_api::Compound) {
        self.0.save_with_host(host, tag);
    }

    fn load(&mut self, host: &mut dyn mod_api::ServerHost, tag: &mod_api::Compound) {
        self.0.load(host, tag);
    }

    /// The assembler's upgrade component (`IUpgradeTile.getComponent`), built from the block type's
    /// `AttributeUpgradeSupport` (`mekanism_miner::AssemblicatorTile::upgrades_component`): `None`
    /// for a block type with no upgrade support.
    fn upgrades(&self) -> Option<mekanism_tile::component::upgrade::TileComponentUpgrade> {
        self.0.upgrades_component()
    }

    /// `TileEntityFormulaicAssemblicator.addContainerTrackers`: the base list, its six, the two
    /// port-only flags and its 27 payload values.
    fn track_container(&self, tracked: &mut TrackedList) {
        self.0.track_container(tracked);
    }

    /// The assembler's own scalars by name (W41's seam): `getAutoMode`, `getOperatingTicks`,
    /// `getTicksRequired`, `hasRecipe`, `getStockControl`, `usedEnergy`, `hasValidFormula` and the
    /// memoised `formula_blank`.
    fn menu_value(&self, name: &str) -> Option<mekanism_menus::sync::MenuScalar> {
        self.0.menu_value(name)
    }

    /// The assembler's own payload values by name (W47's seam): the nine formula stacks and the
    /// eighteen stock-control entries as the `Wire` bytes of a count-1 `Option<ItemStack>`, which
    /// `MenuPlan::track_payload_machine` decodes for the payloads the menu tracks.
    fn menu_payload(&self, name: &str) -> Option<Vec<u8>> {
        self.0.menu_payload(name)
    }

    /// The recipe viewer's "+": the crafting grid is the input and the six output slots the
    /// result (`FormulaicRecipeTransferInfo`).
    fn recipe_containers(&self) -> Option<mekanism_tile::menu_data::RecipeContainers> {
        Some(self.0.recipe_containers())
    }

    /// The assembler's eight arms (`ENCODE_FORMULA`, `CRAFT_SINGLE`, `NEXT_MODE`, …), which run
    /// before the base tile's.
    fn gui_arms(&mut self) -> Option<&mut dyn mekanism_tile::gui_interaction::GuiArms> {
        Some(&mut self.0)
    }

    fn energy_container(&self) -> Option<Arc<dyn mekanism_api::energy::EnergyContainer>> {
        Some(self.0.energy_container())
    }

    fn bind_energy_handler(
        &self,
        sides: Arc<dyn mekanism_capabilities::holder::SideConfiguration>,
    ) -> Option<&mekanism_capabilities::EnergyHandlerManager> {
        self.0.bind_energy_handler(sides)
    }

    fn energy_handler(&self) -> Option<&mekanism_capabilities::EnergyHandlerManager> {
        self.0.energy_handler()
    }
}

impl mekanism_tile::tick::TileTick for MachineTileOf<MinerTile> {
    fn facts(&self) -> TileFacts {
        <Self as MachineTile>::facts(self)
    }

    fn state(&self) -> mekanism_tile::state::SharedState {
        <Self as MachineTile>::state(self)
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        <Self as MachineTile>::attributes(self)
    }

    fn check_energy_tick(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        _pos: [i32; 3],
    ) {
        if self.0.energy_handler().is_some()
            && let Some(time) = level.game_time(host)
        {
            self.0.check_energy_tick(time);
        }
    }

    /// `TileComponentUpgrade.tickServer` at step 3 of C3's order, and the miner's own numbers when
    /// it installs or removes one (`TileEntityDigitalMiner.recalculateUpgrades`).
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
        level: mod_api::LevelRef,
        pos: [i32; 3],
        state: mod_api::BlockState,
    ) -> bool {
        self.0.tick(host, level, pos, state)
    }
}

impl mekanism_tile::tick::TileTick for MachineTileOf<AssemblicatorTile> {
    fn facts(&self) -> TileFacts {
        <Self as MachineTile>::facts(self)
    }

    fn state(&self) -> mekanism_tile::state::SharedState {
        <Self as MachineTile>::state(self)
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        <Self as MachineTile>::attributes(self)
    }

    fn check_energy_tick(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        _pos: [i32; 3],
    ) {
        if self.0.energy_handler().is_some()
            && let Some(time) = level.game_time(host)
        {
            self.0.check_energy_tick(time);
        }
    }

    /// `TileComponentUpgrade.tickServer` at step 3 of C3's order, and the assembler's own numbers
    /// when it installs or removes one (`TileEntityFormulaicAssemblicator.recalculateUpgrades`).
    fn tick_upgrades(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        _level: mod_api::LevelRef,
        _pos: [i32; 3],
    ) {
        self.0.tick_upgrades(host);
    }

    /// The assembler accepts every redstone mode, `PULSE` included
    /// (`TileEntityFormulaicAssemblicator.supportsMode`, `assemblicator::supports_mode`).
    fn on_update_server(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        pos: [i32; 3],
        state: mod_api::BlockState,
    ) -> bool {
        self.0.tick(host, level, pos, state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::machine_value;

    /// A host for the build-and-load path: Java's `loadAdditional` reads the level and the registry
    /// through one.
    fn host() -> mod_api::testing::FakeHost {
        mod_api::testing::FakeHost::new()
    }

    /// Both of E3b's blocks are driven, and they are the blocks Mekanism declares for them
    /// (`MekanismBlocks.DIGITAL_MINER`, `.FORMULAIC_ASSEMBLICATOR`, and `Machine`'s rows).
    #[test]
    fn both_of_e3bs_machines_are_driven() {
        assert_eq!(
            MACHINE_TILES,
            ["mekanism:digital_miner", "mekanism:formulaic_assemblicator"]
        );
        for id in MACHINE_TILES {
            let block_type =
                mekanism_blocks::block_type(id).unwrap_or_else(|| panic!("{id} is declared"));
            assert_eq!(block_type.tile_type(), Some(id), "one type per block");
            assert!(
                machine_value(&mut host(), id, [0, 0, 0], None).is_some(),
                "{id} builds a machine value"
            );
        }
    }

    /// One committed menu declaration's `data_slots`, read the way the engine reads it.
    fn data_slots(name: &str) -> i32 {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(crate::content::menus::MENU_DATA_DIR)
            .join(format!("{name}.json"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let value: serde_json::Value = serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        value["data_slots"]
            .as_i64()
            .unwrap_or_else(|| panic!("{name} declares no data slots")) as i32
    }

    /// One committed menu declaration's slot count.
    fn menu_slots(name: &str) -> usize {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(crate::content::menus::MENU_DATA_DIR)
            .join(format!("{name}.json"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let value: serde_json::Value = serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        value["slots"]
            .as_u64()
            .unwrap_or_else(|| panic!("{name} declares no slots")) as usize
    }

    /// The three menus E3b's screens draw declare the port's counts, which are both what the engine
    /// sends — indices `0..data_slots` of the block entity's data vector
    /// (`crates/sunrise-sim/src/lan/containers.rs`, `sync_container_data`) — and what a screen's
    /// plan lays out (`docs/briefs/wiring-7.md`, rule 2).
    ///
    /// The miner: `docs/gaps/port-w22.md`'s 24 Java properties, less the four values that do not
    /// travel in the data slots (the security mode, `lastEnergyReceived`, the inverse replacement
    /// target and the missing stack, which travel as payloads or not at all) and the filter list,
    /// whose bytes need a host to encode, plus the three slots the port's data slots need over
    /// Java's single property each for the two `long`s, plus `getActive`: 24 - 5 + 2 + 1 = 22.
    ///
    /// The assembler: the same base list's nine slots and `TileEntityFormulaicAssemblicator
    /// .addContainerTrackers`' six (`:738-745`), plus the two the port adds because Java's client
    /// recomputes them from its own formula (`docs/gaps/port-w43.md`): 9 + 6 + 2 = 17.
    ///
    /// A payload takes a property index and no data slot, so the miner's two and the assembler's
    /// 27 move neither number.
    #[test]
    fn e3bs_three_menus_declare_the_port_s_tracked_count() {
        assert_eq!(data_slots("digital_miner"), 22);
        assert_eq!(E3b.tracked_slots(MINER_MENU), Some(22));
        // The configuration window carries the same vector, so it declares the base list's nine
        // slots and then its own five (`DigitalMinerConfigContainer.java:29-33`); the const and the
        // plan's offset agree.
        assert_eq!(
            miner_plan()
                .extra("radius")
                .expect("the window's first value")
                .slot
                + CONFIG_VALUES as i32,
            MINER_CONFIG_SLOTS
        );
        assert_eq!(MINER_CONFIG_SLOTS, 14);
        // The assembler: its base list and its own eight, which its tile tracks.
        assert_eq!(
            E3b.tracked_slots(ASSEMBLICATOR_MENU),
            Some(17),
            "the assembler's layout: nine base slots, six of Java's and the port's two"
        );
        for (menu, name) in [
            (MINER_MENU, "digital_miner"),
            (MINER_CONFIG_MENU, "digital_miner_config"),
            (ASSEMBLICATOR_MENU, "formulaic_assemblicator"),
        ] {
            assert_eq!(
                E3b.tracked_slots(menu),
                Some(data_slots(name)),
                "{name}: the family's count and its file disagree"
            );
        }
    }

    /// MekanismContainerTypes.java:115,122,170 and MekanismTileContainer.java:71–90.
    /// Check the actual tile inventory in getInitialInventory order, including the energy slot.
    #[test]
    fn e3b_handlers_match_java_inventory_order_and_roles() {
        // TileEntityDigitalMiner.java:218–237, BasicContainerHolder.java:25–46.
        let mut miner: Vec<_> = (0..27)
            .map(|i| (8 + 18 * (i % 9), 92 + 18 * (i / 9)))
            .collect();
        miner.push((152, 20));
        let main: Vec<_> = (0..27).collect();
        // TileEntityFormulaicAssemblicator.java:133–140,152–201.
        let mut assembler = vec![(6, 26)];
        assembler.extend((0..18).map(|i| (8 + 18 * (i % 9), 98 + 18 * (i / 9))));
        assembler.extend((0..9).map(|i| (26 + 18 * (i % 3), 17 + 18 * (i / 3))));
        assembler.extend((0..6).map(|i| (116 + 18 * (i % 2), 17 + 18 * (i / 2))));
        assembler.push((152, 76));
        for (id, expected, inserts, extracts) in [
            (MINER_MENU, miner, main.clone(), main),
            (
                ASSEMBLICATOR_MENU,
                assembler,
                (0..=18).chain([34]).collect(),
                vec![0, 28, 29, 30, 31, 32, 33, 34],
            ),
        ] {
            let layout = E3b.storage_layout(id).unwrap();
            let tile = E3b.machine_value(&mut host(), id, [0; 3], None).unwrap();
            let slots = tile.container_slots();
            assert_eq!(slots.len(), expected.len());
            assert_eq!(layout.inputs, inserts);
            assert_eq!(layout.outputs, extracts);
            assert_eq!(&layout.block_slots[..2], &[None, None]);
            for (index, (slot, coordinates)) in slots.iter().zip(expected).enumerate() {
                assert_eq!(layout.block_slots[index + 2], Some(index));
                assert_eq!((slot.gui_x(), slot.gui_y()), coordinates);
            }
        }
        assert!(E3b.storage_layout(MINER_CONFIG_MENU).is_none());
        assert_eq!(menu_slots("digital_miner_config"), 0);
    }

    /// Each of E3b's three screens answers a builder, and each menu has the panel the frame table
    /// declared for it: a builder the registration asks for a kind that has no frame would keep the
    /// panel alone.
    #[test]
    fn e3bs_three_screens_answer_their_element_builders() {
        for menu in [MINER_MENU, MINER_CONFIG_MENU, ASSEMBLICATOR_MENU] {
            assert!(
                mekanism_machine_screens::frames::frame_of(menu).is_some(),
                "{menu} has no screen frame"
            );
            assert!(
                E3b.elements(menu).is_some(),
                "{menu} has no element builder"
            );
        }
    }
}
