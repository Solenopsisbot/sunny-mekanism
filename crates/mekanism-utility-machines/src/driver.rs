// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The driver the core mod's content family table builds an E3d machine through
//! (`crates/mekanism/src/content/e3d.rs`, one row of `content::FAMILIES`).
//!
//! Java builds a tile per block with `MekanismTileEntityTypes` and ticks it through a
//! `BlockEntityTicker`. The port's block entity part asks one value per block entity, built here
//! from the block id `MekanismBlocks` registers, the installed recipe table and the error recheck's
//! offset: a [`UtilityMachine`] over the eight machines this crate ports.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MekanismBlocks`' eight machine rows | [`BLOCK_IDS`] |
//! | `MekanismTileEntityTypes`' block entity ticker | [`UtilityMachine::build`] |
//! | `TileEntityMekanism.onUpdateServer` | [`UtilityMachine::tick`] |
//! | `TileEntityMekanism.saveAdditional`/`loadAdditional` | [`UtilityMachine::save`]/[`UtilityMachine::load`] |
//! | `TileEntityMekanism.setRemoved` (the vibrator's and the oredictionificator's halves) | [`Drop`] |
//! | `TileEntityMekanism.getInitialHeatCapacitor`'s `CachedAmbientTemperature` | [`UtilityMachine::build`] |
//! | `ITileWrapper.getTileGlobalPos` | [`UtilityMachine::locate`] |
//!
//! Nothing here is behaviour of its own: every method forwards to the machine's own function, so a
//! machine keeps the one implementation E3d wrote. The two moments Java's base class supplies and a
//! bare machine does not are the removal (`Drop`) and the heat capacitor's ambient temperature and
//! neighbour query (`CachedAmbientTemperature`, a machine this crate's driver has not been wired a
//! heat capability for yet).
//!
//! # Why a driver, when E2's family calls its constructors directly
//!
//! Four of these eight constructors are already entry points (`(upgrades, recheck_offset,
//! recipes)`), as E2's are, so a family file could build them the way `content/e2.rs` does. The
//! other four cannot: `SeismicVibrator`, `Oredictionificator`, `ResistiveHeater` and
//! `FuelwoodHeater` are plain tiles with no `Machine` to reach (`machine.facts`, `machine.state`),
//! the two heaters take an `AmbientTempSupplier` and a neighbour query, and the vibrator takes the
//! level-and-position identity Java hands it in `getTileGlobalPos` — none of which the family table
//! offers. One value for the whole family keeps that wiring in the crate that owns the machines and
//! the content table's row one shape (`MachineTile` + `TileTick`), instead of two.

use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};

use mekanism_api::RelativeSide;
use mekanism_api::chemical::BasicChemicalTank;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::heat::HeatCapacitor;
use mekanism_api::serialization_constants;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_blocks::AttributeSet;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_capabilities::holder::single::BasicSingleHolder;
use mekanism_capabilities::{EnergyHandlerManager, SideConfiguration};
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_containers::heat::{AmbientTempSupplier, CachedAmbientTemperature};
use mekanism_content::filter::holder::TileFilterHolder;
use mekanism_inventory::slot::BasicInventorySlot;
use mekanism_machines::base::{
    Machine, Recipes, Upgrades, load_energy_container, read_single_from_nbt, save_energy_container,
    save_single_to_nbt,
};
use mekanism_recipes::cache::RecipeError;
use mekanism_tile::component::upgrade::{MachineUpgrades, TileComponentUpgrade};
use mekanism_tile::facts::TileFacts;
use mekanism_tile::interfaces::TilePos;
use mekanism_tile::menu_data::{
    BaseValues, MenuPlan, MenuScalar, MenuShape, RecipeContainers, TrackedList,
};
use mekanism_tile::state::SharedState;
use mod_api::{BlockPos, Compound, Direction, JavaString, LevelRef, ServerHost};

use crate::fuelwood_heater::FuelwoodHeater;
use crate::heat::level_adjacent_heat;
use crate::liquifier::NutritionalLiquifier;
use crate::oredictionificator::Oredictionificator;
use crate::painting_machine::PaintingMachine;
use crate::pigment_extractor::PigmentExtractor;
use crate::pigment_mixer::PigmentMixer;
use crate::resistive_heater::ResistiveHeater;
use crate::vibrator::SeismicVibrator;

/// The eight block ids this crate drives, in `MekanismBlocks`' order.
///
/// A machine's block id is its block entity type's id and its menu's name (Mekanism's
/// `IHasTileEntity` one-type-per-block rule), so this list is what the content table's
/// `machine_value` answers for and what `register_blocks` declares.
pub const BLOCK_IDS: [&str; 8] = [
    // `MekanismBlocks.SEISMIC_VIBRATOR`, `MekanismBlocks.java:628`.
    "mekanism:seismic_vibrator",
    // `MekanismBlocks.NUTRITIONAL_LIQUIFIER`, `MekanismBlocks.java:673`.
    "mekanism:nutritional_liquifier",
    // `MekanismBlocks.OREDICTIONIFICATOR`, `MekanismBlocks.java:758`.
    "mekanism:oredictionificator",
    // `MekanismBlocks.RESISTIVE_HEATER`, `MekanismBlocks.java:770`.
    "mekanism:resistive_heater",
    // `MekanismBlocks.FUELWOOD_HEATER`, `MekanismBlocks.java:796`.
    "mekanism:fuelwood_heater",
    // `MekanismBlocks.PIGMENT_EXTRACTOR`, `MekanismBlocks.java:831`.
    "mekanism:pigment_extractor",
    // `MekanismBlocks.PIGMENT_MIXER`, `MekanismBlocks.java:849`.
    "mekanism:pigment_mixer",
    // `MekanismBlocks.PAINTING_MACHINE`, `MekanismBlocks.java:869`.
    "mekanism:painting_machine",
];

/// `AttributeUpgradeSupport.DEFAULT_MACHINE_UPGRADES` as the ids its tag lists.
///
/// The four recipe machines declare it (`MekanismBlockTypes.java:598, 621, 631, 644`), and the tag
/// is `#mekanism:upgrade_support/default_machine` =
/// `#mekanism:upgrade_support/simple_machine` (energy and speed) plus muffling and xp containment
/// (`data/mekanism/tags/mekanism/upgrade/upgrade_support/default_machine.json`).
pub const DEFAULT_MACHINE_UPGRADES: [&str; 4] = [
    upgrade_ids::ENERGY,
    upgrade_ids::SPEED,
    upgrade_ids::MUFFLING,
    upgrade_ids::XP_CONTAINMENT,
];

/// One of E3d's eight machines.
///
/// The four recipe machines are E1's base (`ProgressMachine<Held<R>>`: the `Machine` and its
/// caches); the four others are plain tiles over their own state. The field keeps the kind private
/// so a caller only ever names a block id.
pub struct UtilityMachine {
    kind: Kind,
    /// The upgrade component the block type declares (`TileEntityMekanism.upgradeComponent`),
    /// `None` for the three blocks that declare no `AttributeUpgradeSupport` (the seismic
    /// vibrator, the oredictionificator and the fuelwood heater,
    /// `crates/mekanism/src/content/e3d.rs`'s menu table).
    upgrades: Option<Arc<MachineUpgrades>>,
    /// The level the tile lives in, once the server tick has reported it (`ITileWrapper`).
    ///
    /// The heaters' `CachedAmbientTemperature` samples it, and the vibrator's identity in
    /// `Mekanism.activeVibrators` is this level with the tile's position.
    level: Arc<OnceLock<LevelRef>>,
    /// The tile's position, which the ambient cache and the vibrator's identity read.
    pos: [i32; 3],
    /// Current horizontal facing (for fixed-side energy holders on plain tiles without
    /// `AttributeSideConfig`), defaulting to `Direction::North` until the first server tick.
    facing: Arc<AtomicU8>,
    /// Last reported level game time for plain tiles' `EnergyHandlerManager`.
    game_time: Arc<AtomicI64>,
    /// Fixed-side energy handler for plain powered tiles without `AttributeSideConfig`
    /// (`SeismicVibrator` = Back, `ResistiveHeater` = Left | Right).
    fixed_energy: Option<EnergyHandlerManager>,
}

/// The eight machine values the driver builds.
enum Kind {
    Vibrator(SeismicVibrator),
    Liquifier(NutritionalLiquifier),
    Oredictionificator(Oredictionificator),
    ResistiveHeater(ResistiveHeater),
    FuelwoodHeater(FuelwoodHeater),
    PigmentExtractor(PigmentExtractor),
    PigmentMixer(PigmentMixer),
    PaintingMachine(PaintingMachine),
}

impl Kind {
    fn recipe_machine(&self) -> Option<&Machine> {
        match self {
            Self::Liquifier(machine) => Some(&machine.machine.machine),
            Self::PigmentExtractor(machine) => Some(&machine.machine.machine),
            Self::PigmentMixer(machine) => Some(&machine.machine.machine),
            Self::PaintingMachine(machine) => Some(&machine.machine.machine),
            _ => None,
        }
    }
}

impl UtilityMachine {
    /// The machine `block_id` names, or `None` for a block this crate does not drive.
    ///
    /// `recheck_offset` is the tile's error-recheck tick, which the content table derives from the
    /// tile's position (`content::recheck_offset`); a machine with no recipe loop ignores it.
    /// `recipes` is the recipe table in force when the block entity loads.
    pub fn build(
        block_id: &str,
        pos: [i32; 3],
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Option<Self> {
        let level = Arc::new(OnceLock::new());
        // The block type's own upgrade support (`TileEntityMekanism.java:325-334`): the component
        // every tile of a block that declares `AttributeUpgradeSupport` builds, and the query each
        // of the four recipe machines installs through. The tag table answers the members
        // (`Upgrades::for_block`), so this family keeps no copy of them.
        let declared = block_type(block_id)?;
        let upgrades = Upgrades::for_block(declared);
        let component = upgrades.component().cloned();
        let upgrades = || upgrades.clone();
        let ambient = ambient_temperature(Arc::clone(&level), pos);
        let adjacent_heat = level_adjacent_heat(Arc::clone(&level), pos);
        let facing = Arc::new(AtomicU8::new(direction_to_u8(Direction::North)));
        let game_time = Arc::new(AtomicI64::new(0));
        let kind = match block_id {
            "mekanism:seismic_vibrator" => Kind::Vibrator(SeismicVibrator::new(
                recheck_offset,
                recipes,
                // `setRemoved`/`getTileGlobalPos`: the tile's identity arrives with the first tick
                // (`Self::locate`), because no load hook offers the level here.
                None,
            )),
            "mekanism:nutritional_liquifier" => Kind::Liquifier(
                NutritionalLiquifier::new(upgrades(), recheck_offset, recipes)
                    .inspect_err(|e| log::error!("Building {block_id} at {pos:?}: {e}"))
                    .ok()?,
            ),
            "mekanism:oredictionificator" => Kind::Oredictionificator(Oredictionificator::new()),
            "mekanism:resistive_heater" => Kind::ResistiveHeater(ResistiveHeater::new(
                recipes,
                ambient,
                Some(adjacent_heat),
                None,
            )),
            "mekanism:fuelwood_heater" => {
                Kind::FuelwoodHeater(FuelwoodHeater::new(ambient, Some(adjacent_heat)))
            }
            "mekanism:pigment_extractor" => Kind::PigmentExtractor(
                PigmentExtractor::new(upgrades(), recheck_offset, recipes)
                    .inspect_err(|e| log::error!("Building {block_id} at {pos:?}: {e}"))
                    .ok()?,
            ),
            "mekanism:pigment_mixer" => Kind::PigmentMixer(
                PigmentMixer::new(upgrades(), recheck_offset, recipes)
                    .inspect_err(|e| log::error!("Building {block_id} at {pos:?}: {e}"))
                    .ok()?,
            ),
            "mekanism:painting_machine" => Kind::PaintingMachine(
                PaintingMachine::new(upgrades(), recheck_offset, recipes)
                    .inspect_err(|e| log::error!("Building {block_id} at {pos:?}: {e}"))
                    .ok()?,
            ),
            _ => return None,
        };
        let fixed_energy = fixed_energy_handler(&kind, &facing, &game_time);
        Some(Self {
            kind,
            upgrades: component,
            level,
            pos,
            facing,
            game_time,
            fixed_energy,
        })
    }

    /// The block id this machine is declared as.
    pub fn block_id(&self) -> &'static str {
        match &self.kind {
            Kind::Vibrator(_) => "mekanism:seismic_vibrator",
            Kind::Liquifier(_) => "mekanism:nutritional_liquifier",
            Kind::Oredictionificator(_) => "mekanism:oredictionificator",
            Kind::ResistiveHeater(_) => "mekanism:resistive_heater",
            Kind::FuelwoodHeater(_) => "mekanism:fuelwood_heater",
            Kind::PigmentExtractor(_) => "mekanism:pigment_extractor",
            Kind::PigmentMixer(_) => "mekanism:pigment_mixer",
            Kind::PaintingMachine(_) => "mekanism:painting_machine",
        }
    }

    /// The item slots the machine actually operates on, in Java's `getInitialInventory` order.
    pub fn container_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        match &self.kind {
            Kind::Vibrator(machine) => vec![Arc::clone(machine.energy_slot.base())],
            Kind::Liquifier(machine) => machine.menu_slots(),
            Kind::Oredictionificator(machine) => machine.menu_slots(),
            Kind::ResistiveHeater(machine) => vec![Arc::clone(machine.energy_slot.base())],
            Kind::FuelwoodHeater(machine) => machine.menu_slots(),
            Kind::PigmentExtractor(machine) => machine.menu_slots(),
            Kind::PigmentMixer(machine) => machine.menu_slots(),
            Kind::PaintingMachine(machine) => machine.menu_slots(),
        }
    }

    /// The machine's support flags (`setSupportedTypes`).
    pub fn facts(&self) -> TileFacts {
        match &self.kind {
            Kind::Vibrator(machine) => machine.facts,
            Kind::Liquifier(machine) => machine.machine.machine.facts,
            Kind::Oredictionificator(machine) => machine.facts,
            Kind::ResistiveHeater(machine) => machine.facts,
            Kind::FuelwoodHeater(machine) => machine.facts,
            Kind::PigmentExtractor(machine) => machine.machine.machine.facts,
            Kind::PigmentMixer(machine) => machine.machine.machine.facts,
            Kind::PaintingMachine(machine) => machine.machine.machine.facts,
        }
    }

    /// The resistive heater, for its GUI arm (`ENERGY_USAGE`'s `setEnergyUsageFromPacket`): the one
    /// machine of this crate whose class adds one (`crate::gui`).
    pub fn resistive_heater(&self) -> Option<&ResistiveHeater> {
        match &self.kind {
            Kind::ResistiveHeater(machine) => Some(machine),
            _ => None,
        }
    }

    /// The tile's live state (`currentActive`, the redstone mode, `progress`).
    pub fn state(&self) -> SharedState {
        match &self.kind {
            Kind::Vibrator(machine) => machine.state.clone_handle(),
            Kind::Liquifier(machine) => machine.machine.machine.state.clone_handle(),
            Kind::Oredictionificator(machine) => machine.state.clone_handle(),
            Kind::ResistiveHeater(machine) => machine.state.clone_handle(),
            Kind::FuelwoodHeater(machine) => machine.state.clone_handle(),
            Kind::PigmentExtractor(machine) => machine.machine.machine.state.clone_handle(),
            Kind::PigmentMixer(machine) => machine.machine.machine.state.clone_handle(),
            Kind::PaintingMachine(machine) => machine.machine.machine.state.clone_handle(),
        }
    }

    /// The block type's attributes, for the active state's read and write.
    pub fn attributes(&self) -> &'static AttributeSet {
        match &self.kind {
            Kind::Liquifier(machine) => machine.machine.machine.attributes,
            Kind::PigmentExtractor(machine) => machine.machine.machine.attributes,
            Kind::PigmentMixer(machine) => machine.machine.machine.attributes,
            Kind::PaintingMachine(machine) => machine.machine.machine.attributes,
            // The four tiles that are not `Machine`s keep their state and facts themselves; the
            // attributes are their block type's (`getBlockType`).
            _ => block_attributes(self.block_id()),
        }
    }
}

impl UtilityMachine {
    /// `ITileWrapper.getTileGlobalPos`: the level the tile lives in, reported by the server tick.
    ///
    /// The heaters' ambient cache samples this level, and a vibrator joins
    /// `Mekanism.activeVibrators` under this level and its position. The level never changes for a
    /// block entity, so the first tick's report is the one kept and a later one is ignored.
    pub fn locate(&mut self, level: LevelRef) {
        if self.level.set(level).is_err() {
            return;
        }
        let tile = TilePos::new(level, self.pos);
        match &mut self.kind {
            // `setTile` also refreshes the active set, as `updateActiveVibrators` does per tick.
            Kind::Vibrator(machine) => machine.set_tile(Some(tile)),
            // `getTileGlobalPos` for the heat capability a heater answers.
            Kind::ResistiveHeater(machine) => machine.tile = Some(tile),
            _ => {}
        }
    }

    /// `TileEntityMekanism.onUpdateServer`: the machine's own work. `true` asks for an update
    /// packet.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        match &mut self.kind {
            Kind::Vibrator(machine) => machine.tick(host),
            Kind::Liquifier(machine) => machine.tick(host),
            Kind::Oredictionificator(machine) => machine.tick(host),
            Kind::ResistiveHeater(machine) => machine.tick(host),
            Kind::FuelwoodHeater(machine) => machine.tick(host),
            Kind::PigmentExtractor(machine) => machine.tick(host),
            Kind::PigmentMixer(machine) => machine.tick(host),
            Kind::PaintingMachine(machine) => machine.tick(host),
        }
    }

    /// The machine's upgrade component (`IUpgradeTile.getComponent`), `None` for a block that
    /// declares no `AttributeUpgradeSupport`.
    pub fn upgrades(&self) -> Option<TileComponentUpgrade> {
        self.upgrades
            .as_ref()
            .map(|upgrades| (**upgrades.component()).clone())
    }

    /// `TileComponentUpgrade.tickServer`, then the machine's own recalculate when it asks: step 3
    /// of C3's order installs, and the machine's numbers follow in the same tick, before step 7's
    /// work (`TileComponentUpgrade.java:146-152`'s `setUpgrades` → `recalculateUpgrades`, the same
    /// one-tick flag `docs/gaps/port-w50.md` records).
    ///
    /// The four recipe machines' `TileEntityProgressMachine.recalculateUpgrades` is
    /// `Machine::recalculate_upgrades`' (the ticks, the operations and the energy rates). The four
    /// plain tiles support no speed or energy upgrade (the vibrator, the oredictionificator and
    /// the fuelwood heater declare none at all; the resistive heater's tag is `muffling_only`), so
    /// Java's base recalculate has nothing of theirs to re-derive.
    pub fn tick_upgrades(&mut self, host: &mut dyn ServerHost) {
        let Some(upgrades) = &self.upgrades else {
            return;
        };
        upgrades.tick_server(host);
        if !upgrades.take_recalculated() {
            return;
        }
        match &mut self.kind {
            Kind::Liquifier(machine) => machine.machine.recalculate_upgrades(),
            Kind::PigmentExtractor(machine) => machine.machine.recalculate_upgrades(),
            Kind::PigmentMixer(machine) => machine.machine.recalculate_upgrades(),
            Kind::PaintingMachine(machine) => machine.machine.recalculate_upgrades(),
            Kind::Vibrator(_)
            | Kind::Oredictionificator(_)
            | Kind::ResistiveHeater(_)
            | Kind::FuelwoodHeater(_) => {}
        }
    }

    /// The tile state and the keys a plain tile writes without a level.
    fn save_plain_state(&self, tag: &mut Compound) {
        self.state().lock().write(self.facts(), tag);
        match &self.kind {
            Kind::Vibrator(machine) => {
                save_energy_container(tag, &machine.energy);
            }
            Kind::ResistiveHeater(machine) => {
                save_energy_container(tag, &machine.energy);
                tag.remove(&JavaString::from(serialization_constants::HEAT_CAPACITOR));
                save_single_to_nbt(
                    tag,
                    serialization_constants::HEAT_CAPACITOR,
                    Some(&machine.heat),
                    |heat, child| heat.serialize_tag(child),
                );
            }
            Kind::FuelwoodHeater(machine) => {
                machine.save(tag);
                tag.remove(&JavaString::from(serialization_constants::HEAT_CAPACITOR));
                save_single_to_nbt(
                    tag,
                    serialization_constants::HEAT_CAPACITOR,
                    Some(&machine.heat),
                    |heat, child| heat.serialize_tag(child),
                );
            }
            _ => {}
        }
    }

    /// The oredictionificator's filter list (`ITileFilterHolder.getFilterManager`), `None` for
    /// the seven machines that keep none.
    pub fn filter_manager(
        &self,
    ) -> Option<Arc<std::sync::Mutex<mekanism_content::filter::FilterManager>>> {
        match &self.kind {
            Kind::Oredictionificator(machine) => machine.filter_manager(),
            _ => None,
        }
    }

    /// The keys that need no level, for a caller that has only the machine: the tile state and
    /// the upgrade window. A full save is [`Self::save_with_host`], which also writes what asks
    /// the level for item ids and tags.
    pub fn save(&self, tag: &mut Compound) {
        if let Some(machine) = self.kind.recipe_machine() {
            machine.save(tag);
        } else {
            self.save_plain_state(tag);
            if let Some(upgrades) = &self.upgrades {
                upgrades.save(None, tag);
            }
        }
    }

    /// `TileEntityMekanism.saveAdditional` through the live level: the tile state, the upgrade
    /// window and the oredictionificator's filters (`writeSustainedData`,
    /// `TileEntityOredictionificator.java:177-181`), which are written here and nowhere else.
    /// The engine saves the bound inventory.
    pub fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut Compound) {
        if let Some(machine) = self.kind.recipe_machine() {
            machine.save_with_host(host, tag);
            return;
        }
        self.save_plain_state(tag);
        if let Some(upgrades) = &self.upgrades {
            upgrades.save_with_host(host, tag);
        }
        if let Kind::Oredictionificator(machine) = &self.kind {
            machine.save(host, tag);
        }
    }

    /// `TileEntityMekanism.loadAdditional`, including the upgrade component's private slots.
    pub fn load(&mut self, host: &dyn mod_api::Host, tag: &Compound) {
        match &mut self.kind {
            Kind::Liquifier(machine) => machine.machine.machine.load_with_host(host, tag),
            Kind::PigmentExtractor(machine) => machine.machine.machine.load_with_host(host, tag),
            Kind::PigmentMixer(machine) => machine.machine.machine.load_with_host(host, tag),
            Kind::PaintingMachine(machine) => machine.machine.machine.load_with_host(host, tag),
            Kind::Vibrator(machine) => {
                machine.state.lock().read(machine.facts, tag);
                load_energy_container(tag, &machine.energy);
            }
            Kind::ResistiveHeater(machine) => {
                machine.state.lock().read(machine.facts, tag);
                if let Some(upgrades) = &self.upgrades {
                    upgrades.load_with_host(host, tag);
                }
                load_energy_container(tag, &machine.energy);
                read_single_from_nbt(
                    tag,
                    serialization_constants::HEAT_CAPACITOR,
                    Some(&machine.heat),
                    |heat, child| heat.deserialize_tag(child),
                );
            }
            Kind::FuelwoodHeater(machine) => {
                machine.state.lock().read(machine.facts, tag);
                machine.load(tag);
                read_single_from_nbt(
                    tag,
                    serialization_constants::HEAT_CAPACITOR,
                    Some(&machine.heat),
                    |heat, child| heat.deserialize_tag(child),
                );
            }
            Kind::Oredictionificator(machine) => {
                machine.state.lock().read(machine.facts, tag);
                machine.load(host, tag);
            }
        }
    }

    /// Updates the tile's horizontal facing for fixed-side energy holders
    /// (`SeismicVibrator` = Back, `ResistiveHeater` = Left | Right).
    pub fn set_facing(&self, facing: Direction) {
        self.facing
            .store(direction_to_u8(facing), Ordering::Relaxed);
    }

    /// Owned energy container handle for capability holders (`TileEntityMekanism.getEnergyContainer`).
    pub fn energy_container(&self) -> Option<Arc<dyn EnergyContainer>> {
        match &self.kind {
            Kind::Vibrator(machine) => Some(Arc::new(machine.energy.clone())),
            Kind::Liquifier(machine) => Some(machine.machine.machine.energy_container()),
            Kind::ResistiveHeater(machine) => Some(Arc::new(machine.energy.clone())),
            Kind::PigmentExtractor(machine) => Some(machine.machine.machine.energy_container()),
            Kind::PigmentMixer(machine) => Some(machine.machine.machine.energy_container()),
            Kind::PaintingMachine(machine) => Some(machine.machine.machine.energy_container()),
            Kind::FuelwoodHeater(_) | Kind::Oredictionificator(_) => None,
        }
    }

    /// Binds the resident's sided energy handler once for side-configured recipe machines, or
    /// returns the fixed-side handler for `SeismicVibrator` / `ResistiveHeater`.
    pub fn bind_energy_handler(
        &self,
        sides: Arc<dyn SideConfiguration>,
    ) -> Option<&EnergyHandlerManager> {
        if let Some(machine) = self.kind.recipe_machine() {
            return machine.bind_energy_handler(sides);
        }
        self.fixed_energy.as_ref()
    }

    /// The bound sided energy handler (`&ENERGY` capability).
    pub fn energy_handler(&self) -> Option<&EnergyHandlerManager> {
        if let Some(machine) = self.kind.recipe_machine() {
            return machine.energy_handler();
        }
        self.fixed_energy.as_ref()
    }

    /// Rotates the energy receive tracker on each level tick.
    pub fn check_energy_tick(&self, game_time: i64) {
        self.game_time.store(game_time, Ordering::Relaxed);
        if let Some(machine) = self.kind.recipe_machine() {
            machine.check_energy_tick(game_time);
        } else if let Some(manager) = &self.fixed_energy {
            manager.last_energy_tracker().check_tick_changed();
        }
    }

    /// The item containers a viewer's recipe transfer fills (`IRecipeLookupHandler.getRecipeContainers`).
    pub fn recipe_containers(&self) -> Option<RecipeContainers> {
        self.kind
            .recipe_machine()
            .and_then(Machine::recipe_containers)
    }

    /// The heat capacitor exposed on all six faces for `ResistiveHeater` and `FuelwoodHeater`
    /// (`TileEntityResistiveHeater.java:80`, `TileEntityFuelwoodHeater.java:46`).
    pub fn heat_capacitor(&self) -> Option<Arc<dyn HeatCapacitor>> {
        match &self.kind {
            Kind::ResistiveHeater(machine) => Some(machine.heat.capacitor_handle()),
            Kind::FuelwoodHeater(machine) => Some(machine.heat.capacitor_handle()),
            _ => None,
        }
    }

    /// The machine's energy buffer (`getEnergyContainer`), for the capability a family declares
    /// and for the energy tab; the fuelwood heater and the oredictionificator have none.
    pub fn energy(&self) -> Option<&dyn EnergyContainer> {
        match &self.kind {
            Kind::Vibrator(machine) => Some(&machine.energy),
            Kind::Liquifier(machine) => Some(&machine.machine.machine.energy),
            Kind::ResistiveHeater(machine) => Some(&machine.energy),
            Kind::PigmentExtractor(machine) => Some(&machine.machine.machine.energy),
            Kind::PigmentMixer(machine) => Some(&machine.machine.machine.energy),
            Kind::PaintingMachine(machine) => Some(&machine.machine.machine.energy),
            Kind::FuelwoodHeater(_) | Kind::Oredictionificator(_) => None,
        }
    }

    /// The machine's fluid tanks in `getFluidTanks()` order (`TileEntityMekanism`): the
    /// nutritional liquifier's water tank, and no fluid tank for the other seven.
    pub fn fluid_tanks(&self) -> &[Arc<BasicFluidTank>] {
        match &self.kind {
            Kind::Liquifier(machine) => machine.machine.machine.slots.fluid_tanks(),
            _ => &[],
        }
    }

    /// The machine's chemical tanks in `getChemicalTanks()` order: the pigment extractor's,
    /// mixer's and painting machine's, and none for the other five.
    pub fn chemical_tanks(&self) -> &[Arc<BasicChemicalTank>] {
        match &self.kind {
            Kind::PigmentExtractor(machine) => machine.machine.machine.slots.chemical_tanks(),
            Kind::PigmentMixer(machine) => machine.machine.machine.slots.chemical_tanks(),
            Kind::PaintingMachine(machine) => machine.machine.machine.slots.chemical_tanks(),
            _ => &[],
        }
    }
}

impl UtilityMachine {
    /// The values this machine's menu tracks (`MekanismContainer.addContainerTrackers`), from the
    /// machine that owns them.
    ///
    /// The four recipe machines answer package E1's base list (`Machine::menu_values`); the
    /// vibrator, the oredictionificator and the two heaters state their own.
    pub fn menu_values(&self) -> BaseValues {
        match &self.kind {
            Kind::Vibrator(machine) => machine.menu_values(),
            Kind::Liquifier(machine) => machine.machine.machine.menu_values(),
            Kind::Oredictionificator(machine) => machine.menu_values(),
            Kind::ResistiveHeater(machine) => machine.menu_values(),
            Kind::FuelwoodHeater(machine) => machine.menu_values(),
            Kind::PigmentExtractor(machine) => machine.machine.machine.menu_values(),
            Kind::PigmentMixer(machine) => machine.machine.machine.menu_values(),
            Kind::PaintingMachine(machine) => machine.machine.machine.menu_values(),
        }
    }

    /// What this machine tracks: the base list, then the values its own class adds.
    pub fn menu_shape(&self) -> MenuShape {
        match &self.kind {
            Kind::Oredictionificator(machine) => machine.menu_shape(),
            Kind::ResistiveHeater(machine) => machine.menu_shape(),
            Kind::FuelwoodHeater(machine) => machine.menu_shape(),
            _ => self.menu_values().shape(),
        }
    }

    /// The layout of the values [`Self::track_container`] tracks, which is the menu file's
    /// `data_slots` and a client screen's plan.
    pub fn menu_plan(&self) -> MenuPlan {
        MenuPlan::of(&self.menu_shape())
    }

    /// `TileEntityMekanism.addContainerTrackers` over this machine; the layout the values land in
    /// is [`Self::menu_plan`].
    pub fn track_container(&self, tracked: &mut TrackedList) {
        match &self.kind {
            Kind::Vibrator(machine) => machine.track_container(tracked),
            Kind::Oredictionificator(machine) => machine.track_container(tracked),
            Kind::ResistiveHeater(machine) => machine.track_container(tracked),
            Kind::FuelwoodHeater(machine) => machine.track_container(tracked),
            // The four recipe machines track package E1's base list and add nothing of their own
            // (`TileEntityNutritionalLiquifier` and its three siblings override no tracker).
            Kind::Liquifier(machine) => machine.machine.machine.track_container(tracked),
            Kind::PigmentExtractor(machine) => machine.machine.machine.track_container(tracked),
            Kind::PigmentMixer(machine) => machine.machine.machine.track_container(tracked),
            Kind::PaintingMachine(machine) => machine.machine.machine.track_container(tracked),
        }
    }

    /// The machine's own tracked scalar, by the name its menu tracks it under
    /// (`SyncableInt.create(this::getX, …)`): the three tiles of this family that own one, and
    /// `None` for the four recipe machines and the vibrator, which track nothing of their own.
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        match &self.kind {
            Kind::Oredictionificator(machine) => machine.menu_value(name),
            Kind::ResistiveHeater(machine) => machine.menu_value(name),
            Kind::FuelwoodHeater(machine) => machine.menu_value(name),
            Kind::Vibrator(_)
            | Kind::Liquifier(_)
            | Kind::PigmentExtractor(_)
            | Kind::PigmentMixer(_)
            | Kind::PaintingMachine(_) => None,
        }
    }

    /// `TileEntityRecipeMachine.TRACKED_ERROR_TYPES`: one warning lamp per entry, in this order.
    ///
    /// A machine that is not a recipe machine tracks none (`TileEntityMekanism` alone).
    pub fn tracked_errors(&self) -> &'static [RecipeError] {
        match &self.kind {
            Kind::Liquifier(_) => &crate::liquifier::LIQUIFIER_ERRORS,
            Kind::PigmentExtractor(_) => &crate::pigment_extractor::PIGMENT_EXTRACTOR_ERRORS,
            Kind::PigmentMixer(_) => &crate::pigment_mixer::PIGMENT_MIXER_ERRORS,
            Kind::PaintingMachine(_) => &crate::painting_machine::PAINTING_MACHINE_ERRORS,
            Kind::Vibrator(_)
            | Kind::Oredictionificator(_)
            | Kind::ResistiveHeater(_)
            | Kind::FuelwoodHeater(_) => &[],
        }
    }
}

/// `TileEntityMekanism.setRemoved`'s two halves that own something outside the tile: the vibrator
/// leaves `Mekanism.activeVibrators` (`TileEntitySeismicVibrator.java:102-105`) and the
/// oredictionificator drops its config listener (`TileEntityOredictionificator.java:109-112`).
///
/// The port has no removal hook on a machine value, so the value's own end is the moment: the block
/// entity's attachment drops its machine with the entity, on removal and on chunk unload, which is
/// when Java calls `setRemoved`.
impl Drop for UtilityMachine {
    fn drop(&mut self) {
        match &mut self.kind {
            Kind::Vibrator(machine) => machine.set_removed(),
            Kind::Oredictionificator(machine) => machine.set_removed(),
            _ => {}
        }
    }
}

/// `TileEntityMekanism`'s `CachedAmbientTemperature`: the ambient temperature at the tile's
/// position, sampled through the level once the server tick has reported it.
fn ambient_temperature(
    level: Arc<OnceLock<LevelRef>>,
    pos: [i32; 3],
) -> Arc<dyn AmbientTempSupplier> {
    Arc::new(CachedAmbientTemperature::new(
        move |_host| level.get().copied(),
        move || BlockPos::new(pos[0], pos[1], pos[2]),
    ))
}

/// The attributes the block type `id` declares (`getBlockType().getAttributes()`).
fn block_attributes(id: &str) -> &'static AttributeSet {
    block_type(id)
        .unwrap_or_else(|| panic!("{id} is not a declared block type"))
        .attributes()
}

fn direction_to_u8(direction: Direction) -> u8 {
    match direction {
        Direction::Down => 0,
        Direction::Up => 1,
        Direction::North => 2,
        Direction::South => 3,
        Direction::West => 4,
        Direction::East => 5,
    }
}

fn u8_to_direction(raw: u8) -> Direction {
    match raw {
        0 => Direction::Down,
        1 => Direction::Up,
        2 => Direction::North,
        3 => Direction::South,
        4 => Direction::West,
        5 => Direction::East,
        _ => Direction::North,
    }
}

/// Builds the fixed-side [`EnergyHandlerManager`] for plain powered tiles without
/// `AttributeSideConfig`: `SeismicVibrator` (`Back`, `TileEntitySeismicVibrator.java:52`) and
/// `ResistiveHeater` (`Left | Right`, `TileEntityResistiveHeater.java:76`).
fn fixed_energy_handler(
    kind: &Kind,
    facing: &Arc<AtomicU8>,
    game_time: &Arc<AtomicI64>,
) -> Option<EnergyHandlerManager> {
    let (container, sides): (Arc<dyn EnergyContainer>, &[RelativeSide]) = match kind {
        Kind::Vibrator(machine) => (Arc::new(machine.energy.clone()), &[RelativeSide::Back]),
        Kind::ResistiveHeater(machine) => (
            Arc::new(machine.energy.clone()),
            &[RelativeSide::Left, RelativeSide::Right],
        ),
        _ => return None,
    };
    let facing_ref = Arc::clone(facing);
    let holder = BasicSingleHolder::with_sides(
        container,
        Arc::new(move || u8_to_direction(facing_ref.load(Ordering::Relaxed))),
        sides,
    );
    let clock = Arc::clone(game_time);
    Some(EnergyHandlerManager::new(Arc::new(holder), move || {
        clock.load(Ordering::Relaxed)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{block_usage, host, item};
    use crate::vibrator::is_active_vibrator;
    use mekanism_api::AutomationType;
    use mekanism_tile::redstone::RedstoneControl;
    use mod_api::{DimensionKey, HostTransaction, Tag, WorldEpoch};

    /// A level handle for [`UtilityMachine::locate`].
    fn level() -> LevelRef {
        LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD)
    }

    /// `MekanismBlocks` declares these eight machine ids, in this order (`MekanismBlocks.java:628,
    /// 673, 758, 770, 796, 831, 849, 869`), and the driver builds exactly those: a block id whose
    /// block type has no tile would leave the content table a row it cannot declare.
    #[test]
    fn the_driver_builds_mekanism_blocks_eight_utility_machines() {
        assert_eq!(
            BLOCK_IDS,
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
        for id in BLOCK_IDS {
            let block_type = block_type(id).unwrap_or_else(|| panic!("{id} is not declared"));
            assert_eq!(block_type.tile_type(), Some(id), "{id}");
            let machine = UtilityMachine::build(id, [0, 0, 0], 0, Recipes::installed())
                .unwrap_or_else(|| panic!("{id} built no machine"));
            assert_eq!(machine.block_id(), id);
            assert!(
                std::ptr::eq(machine.attributes(), block_type.attributes()),
                "{id}: the attributes are the block type's (`getBlockType`)"
            );
        }
        for id in [
            "mekanism:crusher",
            "mekanism:digital_miner",
            "minecraft:furnace",
        ] {
            assert!(
                UtilityMachine::build(id, [0, 0, 0], 0, Recipes::installed()).is_none(),
                "{id} is not one of E3d's machines"
            );
        }
    }

    /// `TileEntityMekanism.saveAdditional` writes `redstone` for every tile and `control_type` for a
    /// tile that supports redstone (`TileEntityMekanism.java:774-797`); `loadAdditional` reads both
    /// back (`:751-772`). `updatePower` only records a signal for a tile that supports redstone
    /// (`TileEntityMekanism.java:1110-1118`), so a heater that declares none saves `redstone` false.
    /// The fuelwood heater adds `burn_time` and `max_burn_time`
    /// (`TileEntityFuelwoodHeater.java:105-116`).
    #[test]
    fn a_saved_machine_keeps_the_tile_state_java_writes() {
        for id in BLOCK_IDS {
            let mut machine = UtilityMachine::build(id, [0, 0, 0], 0, Recipes::installed())
                .expect("a machine of this family");
            let facts = machine.facts();
            let powered = {
                let state = machine.state();
                let mut state = state.lock();
                assert_eq!(
                    state.redstone.update_power(facts.supports_redstone, true),
                    facts.supports_redstone,
                    "{id}: only a tile that supports redstone records the signal"
                );
                if facts.supports_redstone {
                    assert!(state.set_control_type(facts, RedstoneControl::High), "{id}");
                }
                state.redstone.raw_powered()
            };
            let mut tag = Compound::default();
            machine.save(&mut tag);
            assert_eq!(
                tag.get(&"redstone".into()),
                Some(&Tag::Byte(i8::from(powered))),
                "{id}: `TileEntityMekanism.saveAdditional`'s `redstone`"
            );
            if facts.supports_redstone {
                assert_eq!(
                    tag.get(&"control_type".into()),
                    Some(&Tag::String("high".into())),
                    "{id}: the mode's serialized name"
                );
            }
            machine.load(&host(), &tag);
            let state = machine.state();
            let state = state.lock();
            assert_eq!(
                state.redstone.raw_powered(),
                powered,
                "{id}: the signal comes back as it was saved"
            );
            if facts.supports_redstone {
                assert_eq!(
                    state.redstone.control_type(),
                    RedstoneControl::High,
                    "{id}: the mode comes back"
                );
            }
        }
        // The fuelwood heater's own two keys, on a fresh tile at Java's defaults (`getIntOr(.., 0)`).
        let heater = UtilityMachine::build(
            "mekanism:fuelwood_heater",
            [0, 0, 0],
            0,
            Recipes::installed(),
        )
        .expect("the fuelwood heater");
        let mut tag = Compound::default();
        heater.save(&mut tag);
        assert_eq!(tag.get(&"burn_time".into()), Some(&Tag::Int(0)));
        assert_eq!(tag.get(&"max_burn_time".into()), Some(&Tag::Int(0)));
    }

    /// `writeSustainedData`/`readSustainedData` carry the oredictionificator's filters
    /// (`TileEntityOredictionificator.java:177-181`): a saved list reopens with its filters, their
    /// order, their enabled flags and their tags, and the other seven machines keep no list.
    #[test]
    fn a_saved_oredictionificator_reopens_with_its_filters() {
        use mekanism_content::filter::oredictionificator::OredictionificatorItemFilter;
        use mekanism_content::filter::{Filter as _, FilterKind};
        use mod_api::Identifier;

        let host = host();
        let build = || {
            UtilityMachine::build(
                "mekanism:oredictionificator",
                [0, 0, 0],
                0,
                Recipes::installed(),
            )
            .expect("the oredictionificator")
        };
        let machine = build();
        let manager = machine.filter_manager().expect("the machine keeps a list");
        let tag = |name: &str| Identifier::parse(name).expect("a valid tag id");
        let mut first =
            OredictionificatorItemFilter::with(true, Some(tag("c:ingots/copper")), None);
        first.is_valid = true;
        let mut second =
            OredictionificatorItemFilter::with(false, Some(tag("c:ores/copper")), None);
        second.is_valid = true;
        let mut manager = manager.lock().expect("the list is not poisoned");
        assert!(manager.add_filter(FilterKind::OredictionificatorItem(first)));
        assert!(manager.add_filter(FilterKind::OredictionificatorItem(second)));
        let filters = manager.filters().to_vec();
        drop(manager);

        let mut saved = Compound::default();
        machine.save_with_host(&host, &mut saved);
        let Some(Tag::List(rows)) = saved.get(&"filters".into()) else {
            panic!("the filters are missing from the save: {saved:?}");
        };
        assert_eq!(rows.len(), 2, "one row per filter");
        let mut reopened = build();
        assert_eq!(
            reopened
                .filter_manager()
                .expect("a list")
                .lock()
                .expect("not poisoned")
                .count(),
            0,
            "a fresh machine has no filters"
        );
        reopened.load(&host, &saved);
        let manager = reopened.filter_manager().expect("the machine keeps a list");
        let manager = manager.lock().expect("the list is not poisoned");
        assert_eq!(
            manager.filters(),
            filters,
            "the list comes back as it was saved"
        );
        assert!(manager.filters()[0].is_enabled());
        assert!(!manager.filters()[1].is_enabled());
        // Java's `writeSustainedData` writes only the filters; the other plain tiles keep no list.
        for id in BLOCK_IDS {
            let machine = UtilityMachine::build(id, [0, 0, 0], 0, Recipes::installed())
                .unwrap_or_else(|| panic!("{id} built no machine"));
            assert_eq!(
                machine.filter_manager().is_some(),
                id == "mekanism:oredictionificator",
                "{id}"
            );
        }
    }

    /// `updateActiveVibrators` adds a running vibrator under its global position and `setRemoved`
    /// takes it out (`TileEntitySeismicVibrator.java:93-105`); the port's removal moment is the
    /// machine value's own end.
    #[test]
    fn a_running_vibrator_joins_the_active_set_and_a_removed_one_leaves_it() {
        let mut host = host();
        let pos = [3, 70, -4];
        let level = level();
        let mut machine =
            UtilityMachine::build("mekanism:seismic_vibrator", pos, 0, Recipes::installed())
                .expect("the seismic vibrator");
        machine.locate(level);
        let tile = TilePos::new(level, pos);
        assert!(
            !is_active_vibrator(&tile),
            "nothing runs before an energy tick"
        );
        let per_tick = block_usage("mekanism:seismic_vibrator");
        {
            let energy = machine.energy().expect("the vibrator has a buffer");
            host.transaction(|host, tx| -> Result<(), ()> {
                energy
                    .insert_energy(per_tick, host, tx, AutomationType::External)
                    .expect("the buffer takes a tick's energy");
                Ok(())
            })
            .expect("an empty transaction");
        }
        assert!(
            !machine.tick(&mut host),
            "a spent tick reports no update packet"
        );
        assert!(
            is_active_vibrator(&tile),
            "a running vibrator sounds its chunk"
        );
        drop(machine);
        assert!(
            !is_active_vibrator(&tile),
            "setRemoved leaves the active set"
        );
    }

    /// `TileEntityMekanism.java:325-327` builds the upgrade component only for a block that
    /// declares `AttributeUpgradeSupport`: the pigment mixer declares `DEFAULT_MACHINE_UPGRADES`
    /// (`crates/mekanism-blocks/src/content/blocktype/types.rs:1041`) and the resistive heater
    /// `MUFFLING_ONLY` (`.../types.rs:858`), while the seismic vibrator, the oredictionificator
    /// and the fuelwood heater declare none (`crates/mekanism/src/content/e3d.rs`'s menu table).
    #[test]
    fn a_utility_machines_upgrade_component_follows_its_block_type() {
        for (id, tag) in [
            (
                "mekanism:pigment_mixer",
                "mekanism:upgrade_support/default_machine",
            ),
            (
                "mekanism:resistive_heater",
                "mekanism:upgrade_support/muffling_only",
            ),
        ] {
            let machine = UtilityMachine::build(id, [0, 0, 0], 0, Recipes::installed())
                .unwrap_or_else(|| panic!("{id} built no machine"));
            let component = machine
                .upgrades()
                .unwrap_or_else(|| panic!("{id} has no upgrade component"));
            assert_eq!(component.supported_types(), tag, "{id}'s support tag");
        }
        for id in [
            "mekanism:seismic_vibrator",
            "mekanism:oredictionificator",
            "mekanism:fuelwood_heater",
        ] {
            let machine = UtilityMachine::build(id, [0, 0, 0], 0, Recipes::installed())
                .unwrap_or_else(|| panic!("{id} built no machine"));
            assert!(
                machine.upgrades().is_none(),
                "{id} declares no upgrade support"
            );
        }
    }

    /// The install reaches the machine's own numbers in the same tick, and the save keeps the
    /// component's child compound under Java's `component_upgrade` key.
    ///
    /// Java: `TileComponentUpgrade.tickServer` installs on the twenty-first tick
    /// (`UPGRADE_TICKS_REQUIRED = 20`), `setUpgrades` recalculates, and
    /// `TileEntityProgressMachine.recalculateUpgrades` sets
    /// `ticksRequired = UpgradeUtils.getTicks(baseTicksRequired, speed, totalInstalled)`.
    /// `TileEntityNutritionalLiquifier.BASE_TICKS_REQUIRED = 5 * SharedConstants.TICKS_PER_SECOND`
    /// = 100 (`TileEntityNutritionalLiquifier.java:90`), so one speed upgrade out of eight gives
    /// `100 * 10^(-1/8)` = 74.99 and `clampToInt` truncates to 74 (`UpgradeUtils.java:75-86`).
    #[test]
    fn an_install_reaches_the_liquifiers_ticks_and_saves_its_child_compound() {
        // The install asks the live `mekanism:upgrade` tags (`TileComponentUpgrade.java:213`);
        // the liquifier's shipped support tag lists `mekanism:speed`.
        let mut host = mekanism_test_host::TestHost::from(host());
        let mut machine = UtilityMachine::build(
            "mekanism:nutritional_liquifier",
            [0, 0, 0],
            0,
            Recipes::installed(),
        )
        .expect("the nutritional liquifier");
        let component = machine.upgrades().expect("the liquifier supports upgrades");
        assert_eq!(progress_ticks(&machine), 100);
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
            machine.tick_upgrades(&mut host);
            if component.upgrades_of(mekanism_api::upgrade::ids::SPEED) == 1 {
                installed_on.get_or_insert(tick);
            }
        }
        assert_eq!(installed_on, Some(21), "the install tick");
        assert_eq!(progress_ticks(&machine), 74);

        let mut tag = Compound::default();
        machine.save_with_host(&host.level_host(), &mut tag);
        let child = match tag.get(&"component_upgrade".into()) {
            Some(Tag::Compound(child)) => child,
            other => panic!("the component's child compound is missing: {other:?}"),
        };
        assert!(
            child.get(&"upgrades".into()).is_some(),
            "the installed counts are under the child's `upgrades` key"
        );

        let mut reloaded = UtilityMachine::build(
            "mekanism:nutritional_liquifier",
            [0, 0, 0],
            0,
            Recipes::installed(),
        )
        .expect("the nutritional liquifier");
        reloaded.load(&host, &tag);
        assert_eq!(
            reloaded
                .upgrades()
                .expect("the liquifier supports upgrades")
                .upgrades_of(mekanism_api::upgrade::ids::SPEED),
            1
        );
    }

    /// TileComponentUpgrade.java:257–262 and IListContainerType.java:80–108 save the
    /// output window at component index 1, even when the input window is empty.
    #[test]
    fn recipe_and_plain_tiles_restore_their_upgrade_output_independently() {
        let host = host();
        let stack = item("minecraft:iron_ingot", 4);
        for block in [
            "mekanism:nutritional_liquifier",
            "mekanism:resistive_heater",
        ] {
            let build = || UtilityMachine::build(block, [0; 3], 0, Recipes::installed()).unwrap();
            let machine = build();
            put(
                machine.upgrades().unwrap().output_slot().base(),
                stack.clone(),
            );
            let mut tag = Compound::default();
            machine.save_with_host(&host, &mut tag);
            assert!(tag.get(&"Items".into()).is_none());
            let Some(Tag::Compound(component)) = tag.get(&"component_upgrade".into()) else {
                panic!("{block}: missing upgrade component");
            };
            let Some(Tag::List(rows)) = component.get(&"items".into()) else {
                panic!("{block}: missing upgrade slots");
            };
            let [Tag::Compound(row)] = rows.as_slice() else {
                panic!("{block}: expected one occupied upgrade slot");
            };
            assert_eq!(row.get(&"container".into()), Some(&Tag::Byte(1)));
            let mut reopened = build();
            reopened.load(&host, &tag);
            let window = reopened.upgrades().unwrap();
            assert!(window.input_slot().base().is_empty());
            assert_eq!(
                window.output_slot().base().as_item_stack().as_ref(),
                Some(&stack)
            );
        }
    }

    /// The liquifier's operation length (`TileEntityProgressMachine.ticksRequired`).
    fn progress_ticks(machine: &UtilityMachine) -> i32 {
        match &machine.kind {
            Kind::Liquifier(machine) => machine.machine.machine.ticks_required(),
            _ => panic!("the value is not the nutritional liquifier"),
        }
    }

    /// A stack carrying an upgrade type, which is the item an upgrade is installed as
    /// (`IUpgradeHelper.asStack`: an `ItemUpgrade` sets `MekanismDataComponents.UPGRADE_TYPE`).
    /// The carrier is any item; the component names the upgrade.
    fn upgrade_stack(upgrade: &str) -> mod_api::ItemStack {
        let mut stack = item("minecraft:stone", 1);
        let mut patch = Compound::new();
        patch.insert("mekanism:upgrade_type".into(), Tag::String(upgrade.into()));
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

    #[test]
    fn plain_utility_machines_persist_energy_and_heat_and_expose_fixed_side_capabilities() {
        let mut h = host();

        // Resistive heater: energy, energy_usage, heat_capacitor, fixed Left/Right &ENERGY, &HEAT.
        let mut resistive = UtilityMachine::build(
            "mekanism:resistive_heater",
            [0, 64, 0],
            0,
            Recipes::installed(),
        )
        .unwrap();
        assert!(resistive.heat_capacitor().is_some());
        resistive.set_facing(Direction::North);
        let energy_handler = resistive
            .energy_handler()
            .expect("resistive heater has fixed-side energy handler");
        // Facing North: Left = East, Right = West, Back = South.
        assert!(energy_handler.resolve(Some(Direction::East)).is_some());
        assert!(energy_handler.resolve(Some(Direction::West)).is_some());
        assert!(energy_handler.resolve(Some(Direction::North)).is_none());
        assert!(energy_handler.resolve(Some(Direction::South)).is_none());

        resistive.resistive_heater().unwrap().set_energy_usage(400);
        h.transaction(|host, tx| -> Result<(), ()> {
            resistive
                .energy_container()
                .unwrap()
                .insert_energy(5_000, host, tx, AutomationType::Internal)
                .unwrap();
            resistive
                .heat_capacitor()
                .unwrap()
                .handle_heat(host, 12_000.0, tx)
                .unwrap();
            Ok(())
        })
        .unwrap();
        resistive.tick(&mut h);
        let expected_energy = resistive.energy().unwrap().amount_as_long();
        let expected_temp = resistive.resistive_heater().unwrap().temperature(&mut h);
        assert!(expected_energy > 0);

        let mut tag = Compound::new();
        resistive.save(&mut tag);
        let mut restored = UtilityMachine::build(
            "mekanism:resistive_heater",
            [0, 64, 0],
            0,
            Recipes::installed(),
        )
        .unwrap();
        restored.load(&h, &tag);
        assert_eq!(restored.resistive_heater().unwrap().energy_per_tick(), 400);
        assert_eq!(restored.energy().unwrap().amount_as_long(), expected_energy);
        assert!(
            (restored.resistive_heater().unwrap().temperature(&mut h) - expected_temp).abs() < 1e-6
        );

        // Seismic vibrator: fixed Back-only &ENERGY, energy_container persistence, no &HEAT.
        let vibrator = UtilityMachine::build(
            "mekanism:seismic_vibrator",
            [1, 64, 0],
            0,
            Recipes::installed(),
        )
        .unwrap();
        assert!(vibrator.heat_capacitor().is_none());
        vibrator.set_facing(Direction::East);
        let vib_handler = vibrator
            .energy_handler()
            .expect("vibrator has fixed-side energy handler");
        // Facing East: Back = West.
        assert!(vib_handler.resolve(Some(Direction::West)).is_some());
        assert!(vib_handler.resolve(Some(Direction::East)).is_none());
        let inserted_vib = h
            .transaction(|host, tx| -> Result<i32, ()> {
                Ok(vibrator
                    .energy_container()
                    .unwrap()
                    .insert_energy(2_400, host, tx, AutomationType::Internal)
                    .unwrap())
            })
            .unwrap();
        assert!(inserted_vib > 0);
        let mut vtag = Compound::new();
        vibrator.save(&mut vtag);
        let mut restored_vib = UtilityMachine::build(
            "mekanism:seismic_vibrator",
            [1, 64, 0],
            0,
            Recipes::installed(),
        )
        .unwrap();
        restored_vib.load(&h, &vtag);
        assert_eq!(
            restored_vib.energy().unwrap().amount_as_long(),
            i64::from(inserted_vib)
        );

        // Fuelwood heater: &HEAT present, no &ENERGY, heat_capacitor persists.
        let fuelwood = UtilityMachine::build(
            "mekanism:fuelwood_heater",
            [2, 64, 0],
            0,
            Recipes::installed(),
        )
        .unwrap();
        assert!(fuelwood.heat_capacitor().is_some());
        assert!(fuelwood.energy_handler().is_none());
    }
}
