// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The core mod's content tables: the blocks, block entity types and screens `Mekanism.java`'s
//! `MekanismBlocks`, `MekanismTileEntityTypes` and `ClientRegistration` declare (package W4 of the
//! port's core wiring).
//!
//! | Upstream | Here |
//! |---|---|
//! | `MekanismBlocks`' machine half, `MekanismBlockTypes` | [`register_blocks`] over `mekanism-blocks`' block-type table, for every block a family drives |
//! | `MekanismBlocks`' transmitter half | [`register_blocks`] over `mekanism-transmitter-blocks`' [`all_types`](mekanism_transmitter_blocks::tile::all_types) |
//! | `MekanismTileEntityTypes`' machine half | [`register_machines`] (`BlockEntityRegister` + [`MachinePart`]), one row per family |
//! | `MekanismTileEntityTypes`' transmitter half | [`register_transmitters`] (`mekanism_transmitter_blocks::tile::register`) |
//! | `ClientRegistration`'s machine screens | [`register_screens`] (`mekanism-machine-screens`'s frame table) |
//!
//! # The family table
//!
//! A machine family is its own file here (`e1.rs`, `e2.rs`, ...) behind [`MachineFamily`]: the
//! machine value each of its block ids builds, one [`machine_tile!`] row per machine type, and its
//! menus. [`FAMILIES`] is the ordered list of them, and [`machine_value`] walks it, so a family
//! joins by adding its file and one row — never by editing another family's file.
//!
//! The **blocks** are one list, [`MACHINE_BLOCKS`], in `MekanismBlocks`' registration order: Java
//! declares the factories first and then interleaves the rest family by family
//! (`MekanismBlocks.java:282` the enrichment chamber, `:388` the purification chamber, `:477` the
//! oxidizer, …), and registration order is content identity, so a family declares nothing about
//! where its blocks sit.
//!
//! # What a machine is, and where each piece comes from
//!
//! Package C3's `PORTING.md` §6 names the six pieces a machine value needs to become a block
//! entity; this module is pieces 1, 2 and 6 for the machines whose crate exposes a driver:
//!
//! * the block entity type and its part ([`register_machines`]),
//! * the tick over the machine: [`MachineTile`] + [`MachineTileOf`] give one machine value both
//!   traits it needs (C3's [`TileTick`] and this module's [`MachineTile`]), because neither
//!   `TileTick` nor a machine type belongs to this crate,
//! * the block's redstone power — `// GAP` below, because a `neighbor_changed` callback gets a
//!   level writer and a position but no block entity handle to read the machine from.
//!
//! The machine's own value lives in the block entity's attachment map ([`MachinePart`]'s
//! `BlockEntityPartState`), one per block entity, built when the entity loads from its saved
//! compound and dropped with it. It is a session value (no codec), because a machine holds
//! containers and recipe caches, not a value that encodes; the saved scalars are C3's
//! `TileState`, written by [`MachineTile::save`] from `block_entity_save_additional` and read by
//! [`MachineTile::load`] at load, so a chunk keeps exactly Mekanism's keys.
//!
//! # What is not wired, and why
//!
//! `docs/gaps/port-w4.md` carries the rows. In short:
//!
//! * **Menus.** A menu type is declared in `data/<mod>/sunrise/menu/<name>.json`, and the
//!   declarations are committed under this crate (`data/mekanism/sunrise/menu/`, see
//!   [`menus`] and `docs/gaps/port-w22.md`); `tools/carry_over.py` copies them beside the carried
//!   data. A block opens one through `Registrar::block_container` with the same slot count, which
//!   every family declares in its [`MachineFamily::menus`] row; `docs/gaps/port-w22.md` carries the
//!   row for the menus that are not a block container's to declare (the factories' among them).
//! * **A menu's values** are the block entity's, not the menu's: [`MACHINE_MENU_ATTACHMENT`] keeps
//!   one `TrackedList` per block entity, [`MachinePart`] sizes the block entity's data slots to it
//!   at load and writes the values that moved each tick, and the engine broadcasts them to every
//!   open menu. A family's machine states its list in [`MachineTile::track_container`], declares
//!   its width in [`MachineFamily::tracked_slots`] and builds its screen's elements from the same
//!   layout in [`MachineFamily::elements`]; `docs/gaps/port-w32.md` carries what does not travel
//!   (an item stack, a tank's type, a filter list: no payload channel yet).
//! * **Capabilities.** The energy, item, fluid and chemical providers are attached where the type
//!   is declared, out of the machine's slots and containers; the seams that turn a machine's slots
//!   into a handler (`mekanism-capabilities`' `*Tile`) are per-family work in E1–E4.
//! * **The families not in this table yet.** E19 (Robit) holds its behaviour; a family joins this table by adding its file with its
//!   [`MachineFamily`] row (see the family table above).
//!
//! # Families
//!
//! | Family | Machines |
//! |---|---|
//! | [`e1`] | the enrichment chamber, crusher, energized smelter, osmium compressor, precision sawmill, combiner and metallurgic infuser |
//! | [`e3b`] | the digital miner |
//! | [`e4`] | the nine factory kinds at four tiers |
//! | [`e3c`] | the rotary condensentrator, electrolytic separator, pressurized reaction chamber, fluidic plenisher, solar neutron activator, antiprotonic nucleosynthesizer and dimensional stabilizer (the electric pump waits on its value being `Send`, `docs/gaps/port-w16.md`) |
//! | [`e3d`] | the seismic vibrator, nutritional liquifier, oredictionificator, resistive and fuelwood heaters, pigment extractor and mixer, and painting machine |
//! | [`e16`] | the five QIO blocks: drive array, dashboard, importer, exporter and redstone adapter |
//! | [`crate::sorter`] | the logistical sorter |

use crate::ReportError as _;
use mekanism_api::chemical::ChemicalResource;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::FluidResource;
use mekanism_api::heat::HeatCapacitor;
use mekanism_api::resource::ResourceContainer;
use mekanism_capabilities::capabilities::ResourceHandle;
use mekanism_capabilities::holder::container::{
    MekContainerHelper, chemical_slot_parser, fluid_slot_parser,
};
use mekanism_capabilities::holder::single::{EnergySlotInfo, SingleConfigHolder};
use mekanism_capabilities::resolver::{HeatHandlerManager, ResourceHandlerManager};
use mekanism_capabilities::{EnergyHandlerManager, SideConfigComponent, SideConfiguration};
use mekanism_components::PersistentConfigInfo as _;
use mekanism_menus::sync::{MenuScalar, MenuValue};
use mekanism_screens::screen::registry::ScreenElements;
use mekanism_tile::component::config::TileComponentConfig;
use mekanism_tile::component::ejector::TileComponentEjector;
use mekanism_tile::component::host::ComponentHost;
use mekanism_tile::facts::TileFacts;
use mekanism_tile::gui_interaction::{self, GuiInteraction, TileInteraction};
use mekanism_tile::menu_data::{DataSlotUpdate, RecipeContainers, SyncUpdate, TrackedList};
use mekanism_tile::state::SharedState;
use mod_api::BlockEntityPartState;
use std::sync::{Arc, Mutex, MutexGuard};

pub mod e1;
pub mod e16;
pub mod e2;
pub mod e3b;
pub mod e3c;
pub mod e3d;
pub mod e4;
pub mod menus;
#[cfg(test)]
mod next_host_tests;
pub mod storage;

pub use e1::MACHINE_TILES;

/// The vanilla block a machine block copies; every fact a machine differs in is declared on top
/// (`BlockType::declare`), and stone's own rules are the defaults a `Properties.of()` block starts
/// from — the same template `mekanism-transmitter-blocks` uses, for the same reason.
pub const MACHINE_TEMPLATE: &str = "minecraft:stone";

/// The attachment a machine's live value is kept under. One key serves every machine type: the
/// value names its own machine, and two machine types never share a block entity.
pub const MACHINE_STATE_ATTACHMENT: &str = "mekanism:machine";

/// The attachment a machine's tracked menu values are kept under, beside the machine's own value.
///
/// The values live on the block entity and not on a menu: `entity.set_data_slot(host, i, v)` writes
/// them and the engine broadcasts them to every menu open on the block
/// (`docs/modding/src/how-to/world/machine-menu-data.md`). One vector per block entity, which is why
/// a block with two menus has one list (`docs/briefs/wiring-7.md`, rule 4).
///
/// The engine syncs that vector only to a **block** menu, so a second, blockless window over the
/// same block (the miner's configuration window) is fed by the machine's own tick, bounded by the
/// count its opener declared (`mekanism_menus::live::has_other_menu`,
/// `docs/gaps/triage-port-11.md`).
pub const MACHINE_MENU_ATTACHMENT: &str = "mekanism:machine_menu";

/// A machine's tracked menu values, one list per block entity: what `block_entity_tick` reads the
/// moved values from, and where the menu file's data slots come from.
pub type MenuSlots = Arc<Mutex<TrackedList>>;

/// The menu list a block entity holds before its machine loads.
pub fn no_menu_slots() -> MenuSlots {
    Arc::new(Mutex::new(TrackedList::new()))
}

/// A locked menu list, with a poisoned lock read as the list it last held.
pub fn lock_menu_slots(slots: &MenuSlots) -> MutexGuard<'_, TrackedList> {
    slots.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// One machine's live value, as the block entity part sees it: the recipe loop, the saved scalars
/// and the upgrade query a machine package already built, behind the shapes [`mekanism_tile`]'s
/// tick needs.
///
/// `Send + Sync` because the value lives in the block entity's attachment map, which the game may
/// move between threads (`BlockEntityPartState::Data` requires both). A machine holds its
/// `RecipeCaches`, so `mekanism_recipes`' `CachedRecipe` and every callback a cached recipe keeps
/// carry the same bounds.
pub trait MachineTile: Send + Sync {
    /// The resident QIO tile for its own menu actions.
    fn qio_tile_mut(&mut self) -> Option<&mut mekanism_qio::driver::QioTile> {
        None
    }

    /// The machine's support flags (C3's `TileFacts`).
    fn facts(&self) -> TileFacts;

    /// The machine's live scalars, shared with its recipe caches' callbacks.
    fn state(&self) -> SharedState;

    /// The block type's attributes, for the active state's read and write.
    fn attributes(&self) -> &mekanism_blocks::AttributeSet;

    /// `TileEntityMekanism.onUpdateServer` of the machine itself: the recipe loop, or the
    /// standalone tile's own work. `true` asks for an update packet.
    fn run(&mut self, host: &mut dyn mod_api::ServerHost) -> bool;

    /// The whole server tick, in C3's order (`mekanism_tile::tick::run`), with [`Self::run`] as
    /// step 7. A machine keeps no component list yet, so every other step is the trait's default.
    fn tick_server(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        pos: [i32; 3],
        state: mod_api::BlockState,
    ) -> bool;

    /// The machine's signal at `side`, with `back` the block's back (`getOppositeDirection`): the
    /// method an `AttributeRedstoneEmitter`'s `ToIntBiFunction` names
    /// (`TileEntityQIORedstoneAdapter.getRedstoneLevel`, `:52-59`). `None` for a machine whose
    /// class has no such method, so the block's emitter closure answers instead.
    fn redstone_level(
        &self,
        _side: Option<mod_api::Direction>,
        _back: mod_api::Direction,
    ) -> Option<i32> {
        None
    }

    /// `TileEntityMekanism.saveAdditional`'s own keys: `TileState::write`, the progress and the
    /// chemical an operation has spent so far.
    fn save(&self, tag: &mut mod_api::Compound);

    /// Saves through the live level. Custom family adapters may still supply their scalar codec.
    fn save_with_host(&self, _host: &dyn mod_api::LevelHost, tag: &mut mod_api::Compound) {
        self.save(tag);
    }

    /// `TileEntityMekanism.loadAdditional`'s same three fields.
    ///
    /// `host` is the load's own host (the servant `block_entity_on_load` holds): Java's
    /// `loadAdditional` reads the level and the registry — the pump resolves the fluid it was
    /// pumping (`TileEntityElectricPump.java:362`), the separator asks whether its tanks hold
    /// hydrogen (`TileEntityElectrolyticSeparator.java:328`) — so the compound is applied here and
    /// not on the first tick.
    fn load(&mut self, host: &mut dyn mod_api::ServerHost, tag: &mod_api::Compound);

    /// The machine's own GUI arms, which Java's subclasses of `TileEntityMekanism` override
    /// ([`GuiArms`](mekanism_tile::gui_interaction::GuiArms)): `IHasDumpButton`, `IHasMode`, the
    /// separator's gas modes, the stabilizer's grid, the miner's toggles, the factory's sorting.
    ///
    /// [`MachineInteraction`] runs them before the base tile's, and `None` — a machine whose class
    /// adds no arm — leaves the base alone.
    fn gui_arms(&mut self) -> Option<&mut dyn mekanism_tile::gui_interaction::GuiArms> {
        None
    }

    /// The menu values this machine tracks (`MekanismContainer.addContainerTrackers`), in Java's
    /// order, which the block entity's data slots carry to every open menu
    /// (`crates/mekanism-tile/src/menu_data.rs`).
    ///
    /// The default tracks nothing: a machine whose family has not landed its list yet writes no
    /// data slots, and its menu file keeps Java's number.
    fn track_container(&self, _tracked: &mut TrackedList) {}

    /// The machine's own scalar a tracked menu value reads, by the name the menu tracks it under
    /// (`SyncableInt.create(this::getX, …)`'s getter).
    ///
    /// `MenuPlan::track_machine` asks this through the list's attached reader, so a machine
    /// states its own value once and no shared cell sits beside it (`docs/gaps/port-w35.md`). A
    /// machine that tracks none of its own answers the default `None`.
    fn menu_value(&self, _name: &str) -> Option<MenuScalar> {
        None
    }

    /// The machine's own payload value, as its `Wire` bytes, by the name the menu tracks it under
    /// (`SyncableItemStack.create(this::getMissingStack, …)`'s getter).
    ///
    /// `MenuPlan::track_payload_machine` asks this through the same reader `menu_value` uses, and
    /// decodes the bytes as the type its call site names, so a value too wide for a data slot needs
    /// no shared cell beside the machine either (`docs/briefs/wiring-9.md`, W45). A value whose read
    /// needs a host is not one of these: it stays a value the tile memoises with a host and answers
    /// by name.
    fn menu_payload(&self, _name: &str) -> Option<Vec<u8>> {
        None
    }

    /// The machine's upgrade component (`IUpgradeTile.getComponent`), `None` for a machine whose
    /// block declares no `AttributeUpgradeSupport`.
    ///
    /// This is what the `upgrades` action removes an upgrade through
    /// (`PacketRemoveUpgrade.java:38-44`: the tile, then `getComponent()`), and what C3's step 3
    /// installs from (`TileTick::tick_upgrades`).
    fn upgrades(&self) -> Option<mekanism_tile::component::upgrade::TileComponentUpgrade> {
        None
    }

    /// The machine's filter list (`ITileFilterHolder.getFilterManager`), which the filter payloads
    /// add to and edit (`PacketUtils.filterManager`, `PacketUtils.java:104-110`).
    ///
    /// This is the "tile, if it is an `ITileFilterHolder`, answers its manager" half of Java's
    /// chain; `None` for a machine that keeps no list, which is every machine but the digital miner.
    fn filter_manager(&self) -> Option<Arc<Mutex<mekanism_content::filter::FilterManager>>> {
        None
    }

    /// The machine's frequency component (`IFrequencyHandler`'s frequency handler,
    /// `TileEntityMekanism.getFrequencyComponent`), `None` for a machine that tracks no frequency.
    ///
    /// This is what `PacketSetTileFrequency` selects a network through
    /// (`mekanism-network`'s `handle_set_tile_frequency` asks the installed
    /// [`GuiInteraction`](mekanism_tile::gui_interaction::GuiInteraction)), and the QIO blocks are
    /// its first user.
    fn frequency_component(
        &self,
    ) -> Option<Arc<mekanism_tile::component::frequency::TileComponentFrequency>> {
        None
    }

    /// The machine's fluid tanks in `getFluidTanks()` order
    /// (`TileEntityMekanism.java:1270-1290`), which is the order a gauge dropper's `tankId`
    /// counts (`PacketDropperUse.java:103-130`).
    ///
    /// Empty for a machine whose class holds no fluid tank, which is what Java's
    /// `getTank(List)` bounds check then refuses (`PacketDropperUse.java:103-106`).
    fn fluid_tanks(&self) -> Vec<Arc<dyn ResourceContainer<FluidResource>>> {
        Vec::new()
    }

    /// The machine's chemical tanks in `getChemicalTanks()` order, the same list
    /// `getChemicalTanks` answers for a gauge dropper's chemical tank.
    fn chemical_tanks(&self) -> Vec<Arc<dyn ResourceContainer<ChemicalResource>>> {
        Vec::new()
    }

    /// The items a recipe viewer's "+" places a recipe's stacks into
    /// (`IRecipeLookupHandler.getRecipeContainers`), which `transfer_recipe` moves over.
    ///
    /// `None` for a machine with no item slots to place into: a menu that answers nothing refuses
    /// the transfer rather than placing into the wrong slots.
    /// The factory this tile is, for the factory's own recipe bookkeeping
    /// (`crate::factory_transfer`); `None` for any other machine.
    fn factory(&mut self) -> Option<&mut mekanism_factories::Factory> {
        None
    }

    fn recipe_containers(&self) -> Option<RecipeContainers> {
        None
    }

    /// The persistent item slots in Java handler order. The load hook asks only when the family
    /// declares a storage layout for this block. Upgrade-window slots come from `upgrades`.
    fn container_slots(&self) -> Vec<Arc<mekanism_inventory::slot::BasicInventorySlot>> {
        Vec::new()
    }

    /// The machine's energy buffer (`getEnergyContainer`), which the load hook puts in the
    /// energy side configuration's input slot info.
    fn energy_container(&self) -> Option<Arc<dyn EnergyContainer>> {
        None
    }

    /// Binds the resident's one sided energy holder before the menu's first snapshot
    /// (`TileEntityMekanism`'s `EnergyHandlerManager`). The accessor P36 left: the offer reads
    /// [`Self::energy_handler`] and never builds a second manager.
    fn bind_energy_handler(
        &self,
        _sides: Arc<dyn SideConfiguration>,
    ) -> Option<&EnergyHandlerManager> {
        None
    }

    /// The same holder once bound, for each sided energy offer during this resident's lifetime.
    fn energy_handler(&self) -> Option<&EnergyHandlerManager> {
        None
    }

    /// The machine's heat capacitor (`getInitialHeatCapacitor`'s container), for the heat offer.
    /// No machine family supplies one yet; a machine that does answers it here.
    fn heat_capacitor(&self) -> Option<Arc<dyn HeatCapacitor>> {
        None
    }
}

/// What a machine's [`MachineTile::fluid_tanks`] answers, from `MachineSlots::fluid_tanks`'
/// order.
///
/// Generic over the concrete tank so this crate names no container type: the tanks are
/// `mekanism-containers`', which is only a dev-dependency here, and the machine's slot list is
/// already the order Java's `getFluidTanks` reports.
pub(crate) fn fluid_tank_handles<T>(
    tanks: &[Arc<T>],
) -> Vec<Arc<dyn ResourceContainer<FluidResource>>>
where
    T: ResourceContainer<FluidResource> + 'static,
{
    tanks
        .iter()
        .map(Arc::<T>::clone)
        .map(|tank| -> Arc<dyn ResourceContainer<FluidResource>> { tank })
        .collect()
}

/// [`fluid_tank_handles`] for a machine's chemical tanks (`getChemicalTanks`' order).
pub(crate) fn chemical_tank_handles<T>(
    tanks: &[Arc<T>],
) -> Vec<Arc<dyn ResourceContainer<ChemicalResource>>>
where
    T: ResourceContainer<ChemicalResource> + 'static,
{
    tanks
        .iter()
        .map(Arc::<T>::clone)
        .map(|tank| -> Arc<dyn ResourceContainer<ChemicalResource>> { tank })
        .collect()
}

/// A machine value behind both traits it needs, in a type this crate owns.
///
/// `TileTick` is foreign to this crate and so is every machine type, so `impl TileTick for
/// ElectricMachine` is refused by the orphan rule; the wrapper is local, so both `TileTick` and
/// [`MachineTile`] are implemented for `MachineTileOf<M>` (the same reason `mekanism-machines`'
/// base has its `held_recipe!` macro). Every machine value is boxed as a `MachineTileOf`.
pub struct MachineTileOf<M>(pub M);

/// One `impl` per machine type: the three machine facts, then the machine crate's own `tick`,
/// `save` and `load` (which take the type's `machine.machine` — the shared [`Machine`] C3 built),
/// and the [`TileTick`] C3's tick order asks for, forwarding to those.
///
/// [`Machine`]: mekanism_machines::base::Machine
macro_rules! machine_tile {
    ($($machine:ty),+ $(,)?) => {$(
        impl $crate::content::MachineTile for $crate::content::MachineTileOf<$machine> {
            fn facts(&self) -> mekanism_tile::facts::TileFacts {
                self.0.machine.machine.facts
            }

            fn state(&self) -> mekanism_tile::state::SharedState {
                self.0.machine.machine.state.clone_handle()
            }

            fn attributes(&self) -> &mekanism_blocks::AttributeSet {
                self.0.machine.machine.attributes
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
                mekanism_tile::tick::run(host, self, level, pos, state)
            }

            fn save(&self, tag: &mut mod_api::Compound) {
                self.0.machine.machine.save(tag);
            }

            fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut mod_api::Compound) {
                self.0.machine.machine.save_with_host(host, tag);
            }

            fn load(&mut self, host: &mut dyn mod_api::ServerHost, tag: &mod_api::Compound) {
                self.0.machine.machine.load_with_host(host, tag);
            }

            /// `PacketGuiInteract`'s arms the machine's own class owns: it extends the base tile,
            /// which [`MachineInteraction`] runs after these.
            fn gui_arms(
                &mut self,
            ) -> Option<&mut dyn mekanism_tile::gui_interaction::GuiArms> {
                Some(&mut self.0)
            }

            /// The values the machine's base class tracks (`TileEntityMekanism
            /// .addContainerTrackers` over the machine this family built).
            fn track_container(&self, tracked: &mut mekanism_tile::menu_data::TrackedList) {
                self.0.machine.machine.track_container(tracked);
            }

            /// The machine's recipe slots, for a viewer's transfer.
            fn recipe_containers(&self) -> Option<mekanism_tile::menu_data::RecipeContainers> {
                self.0.machine.machine.recipe_containers()
            }

            fn container_slots(
                &self,
            ) -> Vec<::std::sync::Arc<mekanism_inventory::slot::BasicInventorySlot>> {
                self.0.machine.machine.slots.container_slots()
            }

            fn energy_container(
                &self,
            ) -> Option<::std::sync::Arc<dyn mekanism_api::energy::EnergyContainer>> {
                Some(self.0.machine.machine.energy_container())
            }

            fn bind_energy_handler(
                &self,
                sides: ::std::sync::Arc<dyn mekanism_capabilities::SideConfiguration>,
            ) -> Option<&mekanism_capabilities::EnergyHandlerManager> {
                self.0.machine.machine.bind_energy_handler(sides)
            }

            fn energy_handler(&self) -> Option<&mekanism_capabilities::EnergyHandlerManager> {
                self.0.machine.machine.energy_handler()
            }

            /// The machine's fluid tanks (`getFluidTanks`), in the order a gauge dropper's
            /// `tankId` counts them.
            fn fluid_tanks(
                &self,
            ) -> Vec<::std::sync::Arc<dyn mekanism_api::resource::ResourceContainer<
                mekanism_api::fluid::FluidResource,
            >>> {
                $crate::content::fluid_tank_handles(
                    self.0.machine.machine.slots.fluid_tanks(),
                )
            }

            /// The machine's chemical tanks (`getChemicalTanks`), the same order.
            fn chemical_tanks(
                &self,
            ) -> Vec<::std::sync::Arc<dyn mekanism_api::resource::ResourceContainer<
                mekanism_api::chemical::ChemicalResource,
            >>> {
                $crate::content::chemical_tank_handles(
                    self.0.machine.machine.slots.chemical_tanks(),
                )
            }

            /// The machine's upgrade component (`IUpgradeTile.getComponent`): built by
            /// `Upgrades::for_block`, so a machine whose block declares no upgrade support
            /// answers `None`.
            fn upgrades(
                &self,
            ) -> Option<mekanism_tile::component::upgrade::TileComponentUpgrade> {
                self.0
                    .machine
                    .machine
                    .upgrades
                    .component()
                    .map(|upgrades| (**upgrades.component()).clone())
            }
        }

        impl mekanism_tile::tick::TileTick for $crate::content::MachineTileOf<$machine> {
            fn facts(&self) -> mekanism_tile::facts::TileFacts {
                <Self as $crate::content::MachineTile>::facts(self)
            }

            fn state(&self) -> mekanism_tile::state::SharedState {
                <Self as $crate::content::MachineTile>::state(self)
            }

            fn attributes(&self) -> &mekanism_blocks::AttributeSet {
                <Self as $crate::content::MachineTile>::attributes(self)
            }

            fn on_update_server(
                &mut self,
                host: &mut dyn mod_api::ServerHost,
                _level: mod_api::LevelRef,
                _pos: [i32; 3],
                _state: mod_api::BlockState,
            ) -> bool {
                <Self as $crate::content::MachineTile>::run(self, host)
            }

            fn check_energy_tick(
                &mut self,
                host: &mut dyn mod_api::ServerHost,
                level: mod_api::LevelRef,
                _pos: [i32; 3],
            ) {
                let machine = &self.0.machine.machine;
                if machine.energy_handler().is_some() {
                    if let Some(time) = level.game_time(host) {
                        machine.check_energy_tick(time);
                    } else {
                        log::warn!("Cannot rotate received energy without the resident level time");
                    }
                }
            }

            /// `TileComponentUpgrade.tickServer`, and the machine's own numbers when an upgrade
            /// changed: step 3 of C3's order installs, and the machine recalculates in the same
            /// tick, before step 7's recipe loop (`TileComponentUpgrade.java:146-152`'s
            /// `setUpgrades` → `recalculateUpgrades`, one tick later for the machine's own
            /// derivation, which is `docs/gaps/port-w50.md`'s deviation).
            fn tick_upgrades(
                &mut self,
                host: &mut dyn mod_api::ServerHost,
                _level: mod_api::LevelRef,
                _pos: [i32; 3],
            ) {
                if self.0.machine.machine.tick_upgrades(host) {
                    self.0.machine.machine.recalculate_upgrades();
                }
            }
        }
    )+};
}

pub(crate) use machine_tile;

/// A machine family: the machine value each of its block ids builds, plus the [`machine_tile!`]
/// rows for the types those values are and the menus its blocks open.
///
/// One implementation per family, in that family's file. A machine's block id is its block entity
/// type's id, its block's id and its menu's name (Mekanism's `IHasTileEntity` rule, which also
/// makes a block id a machine's identity in [`machine_value`]); the order the blocks are declared
/// in is [`MACHINE_BLOCKS`]', not a family's.
pub trait MachineFamily: Send + Sync {
    /// The machine `block_id` names, built from the recipe table in force and then given its saved
    /// scalars (Java's `loadAdditional`, over `host`), or `None` for a block this family does not
    /// drive.
    fn machine_value(
        &self,
        host: &mut dyn mod_api::ServerHost,
        block_id: &str,
        pos: [i32; 3],
        saved: Option<&mod_api::Compound>,
    ) -> Option<Box<dyn MachineTile>>;

    /// `MekanismContainerTypes`' rows for this family's blocks: each block's container and the
    /// menu type it opens (`Registrar::block_container`), from [`Self::menus`] and each row's
    /// [`MachineFamily::menu_container`] shape.
    ///
    /// A family declares all of its menus here; a menu a data file cannot describe
    /// (`docs/gaps/port-w22.md`) is the family's to add beside them.
    fn declare_containers(&self, registrar: &mut dyn mod_api::Registrar) {
        for menu in self.menus() {
            if let Some(layout) = self.storage_layout(menu.block) {
                storage::declare_container(registrar, menu, layout);
            } else {
                declare_container(registrar, menu, self.menu_container(menu));
            }
        }
    }

    /// The layout shipped in a converted block's menu JSON. Handler indices are also the
    /// indices used by hoppers. Each null position is supplied by the upgrade component.
    fn storage_layout(&self, _block: &str) -> Option<storage::MachineStorageLayout> {
        None
    }

    /// How one of this family's menus reaches the world: the block entity's container for a menu
    /// that is its handler (the default), and the shapes a menu that is not its handler takes
    /// (`docs/gaps/triage-port-13.md` §1-3).
    fn menu_container(&self, _menu: &MachineMenu) -> MenuContainer {
        MenuContainer::Handler
    }

    /// The menus this family's blocks open, one row per block (`MekanismContainerTypes`). A family
    /// whose menu a data file cannot describe leaves it out.
    fn menus(&self) -> &'static [MachineMenu] {
        &[]
    }

    /// The elements `menu`'s screen builds (`addGuiElements`), for a family whose machine crate
    /// can build them from the menu's tracked values, or `None` for a screen that draws its panel
    /// alone.
    ///
    /// [`register_screens`] inserts the kind [`mekanism_machine_screens::frames`] declared for
    /// `menu` with this builder, so a family wires its own screens by answering here.
    fn elements(&self, _menu: &str) -> Option<ScreenElements> {
        None
    }

    /// How many menu data slots this family's machine for `menu` tracks
    /// (`TrackedList::next_slot`), which is the menu file's `data_slots`.
    ///
    /// `None` for a family that has not landed its list: its files keep Java's number and the
    /// agreement test in [`menus`] skips it.
    fn tracked_slots(&self, _menu: &str) -> Option<i32> {
        None
    }
}

/// Every machine family this table drives, in the order its file was added. A family adds one row
/// here.
pub const FAMILIES: &[&dyn MachineFamily] = &[
    &e1::E1,
    &e2::E2,
    &e3b::E3b,
    &e3c::E3c,
    &e3d::E3D,
    &e4::E4,
    &e16::E16,
    &crate::sorter::Family,
];

/// The machine blocks that are not factories, in `MekanismBlocks`' declaration order.
///
/// Each entry is the field `MekanismBlocks` declares it in, which is the order the block deferred
/// register receives them: `MekanismBlocks.java:282` enrichment chamber, `:297` osmium compressor,
/// `:316` combiner, `:332` crusher, `:347` digital miner, `:369` metallurgic infuser, `:388`
/// purification chamber, `:407` energized smelter, `:429` electric pump, `:447` logistical
/// sorter, `:455` rotary condensentrator, `:477` chemical oxidizer, `:494` chemical infuser, `:514` chemical injection
/// chamber, `:533` electrolytic separator, `:557` precision sawmill, `:573` chemical dissolution
/// chamber, `:591` chemical washer, `:613` chemical crystallizer, `:629` seismic vibrator, `:635`
/// pressurized reaction chamber, `:656` isotopic centrifuge, `:674` nutritional liquifier, `:700`
/// fluidic plenisher, `:742` solar neutron activator, `:759` oredictionificator, `:771` resistive
/// heater, `:780` formulaic assemblicator, `:797` fuelwood heater, `:814` antiprotonic
/// nucleosynthesizer, `:832` pigment extractor, `:850` pigment mixer, `:870` painting machine,
/// `:902` dimensional stabilizer, `:911` the QIO drive array, `:918` the QIO dashboard, `:926` the
/// QIO importer, `:932` the QIO exporter, `:939` the QIO redstone adapter.
pub const MACHINE_IDS: [&str; 39] = [
    "mekanism:enrichment_chamber",
    "mekanism:osmium_compressor",
    "mekanism:combiner",
    "mekanism:crusher",
    "mekanism:digital_miner",
    "mekanism:metallurgic_infuser",
    "mekanism:purification_chamber",
    "mekanism:energized_smelter",
    "mekanism:electric_pump",
    crate::sorter::ID,
    "mekanism:rotary_condensentrator",
    "mekanism:chemical_oxidizer",
    "mekanism:chemical_infuser",
    "mekanism:chemical_injection_chamber",
    "mekanism:electrolytic_separator",
    "mekanism:precision_sawmill",
    "mekanism:chemical_dissolution_chamber",
    "mekanism:chemical_washer",
    "mekanism:chemical_crystallizer",
    "mekanism:seismic_vibrator",
    "mekanism:pressurized_reaction_chamber",
    "mekanism:isotopic_centrifuge",
    "mekanism:nutritional_liquifier",
    "mekanism:fluidic_plenisher",
    "mekanism:solar_neutron_activator",
    "mekanism:oredictionificator",
    "mekanism:resistive_heater",
    "mekanism:formulaic_assemblicator",
    "mekanism:fuelwood_heater",
    "mekanism:antiprotonic_nucleosynthesizer",
    "mekanism:pigment_extractor",
    "mekanism:pigment_mixer",
    "mekanism:painting_machine",
    "mekanism:dimensional_stabilizer",
    // `MekanismBlocks.java:911-943`: the five QIO blocks, in Java's declaration order.
    "mekanism:qio_drive_array",
    "mekanism:qio_dashboard",
    "mekanism:qio_importer",
    "mekanism:qio_exporter",
    "mekanism:qio_redstone_adapter",
];

/// Every machine block this table declares, in `MekanismBlocks`' registration order.
///
/// `MekanismBlocks.java:205-211`' `static` block registers the factories **first** — four tiers,
/// nine kinds each, tier-major — and the machine fields follow, so [`e4`]'s factory table leads and
/// [`MACHINE_IDS`] follows it. [`register_machines`] walks this list in order, which is what makes
/// a block entity type's id match the block's and the pack's order match upstream's.
pub static MACHINE_BLOCKS: std::sync::LazyLock<Vec<&'static str>> =
    std::sync::LazyLock::new(|| {
        let mut ids: Vec<&'static str> =
            Vec::with_capacity(e4::factory_blocks().len() + MACHINE_IDS.len());
        ids.extend_from_slice(e4::factory_blocks());
        ids.extend_from_slice(&MACHINE_IDS);
        ids
    });

/// The error recheck's per-tile offset, from the tile's position.
///
/// `// GAP`: Java draws it from the level's random
/// (`ThreadLocalRandom.nextInt(RECIPE_CHECK_FREQUENCY)`, `TileEntityRecipeMachine`), which no load
/// hook's host offers (`docs/gaps/port-w4.md`); a position-derived offset staggers the recheck the
/// same way without drawing from the level's sequence. Every recipe machine family uses this.
pub fn recheck_offset(pos: [i32; 3]) -> i32 {
    (pos[0].wrapping_mul(31) ^ pos[1].wrapping_mul(17) ^ pos[2])
        .rem_euclid(mekanism_tile::prefab::RECIPE_CHECK_FREQUENCY)
}

/// The machine a block id names, from the family that drives it: the first family with a value for
/// the id answers, and a block no family drives builds `None`.
pub fn machine_value(
    host: &mut dyn mod_api::ServerHost,
    block_id: &str,
    pos: [i32; 3],
    saved: Option<&mod_api::Compound>,
) -> Option<Box<dyn MachineTile>> {
    FAMILIES
        .iter()
        .find_map(|family| family.machine_value(host, block_id, pos, saved))
}

/// A locked machine value, with a poisoned lock read as the value it last wrote.
pub fn lock_machine(value: &Mutex<Box<dyn MachineTile>>) -> MutexGuard<'_, Box<dyn MachineTile>> {
    value.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// The machine attachment's key, as [`register_machines`] issued it.
///
/// The key is issued once, in the registration pass, and a caller that holds a block entity's
/// handle but no [`MachinePart`] — the server actions, which reach a tile from a menu's position
/// (`crates/mekanism/src/actions.rs`) — cannot ask for it again. W38's `transfer_recipe` is that
/// caller: it reads `MachineTile::recipe_containers` from here.
static MACHINE_KEY: Mutex<Option<mod_api::AttachmentKey<MachineAttachment>>> = Mutex::new(None);

/// The machine value of the block entity `entity`, for a caller that has its handle and no
/// [`MachinePart`].
///
/// `None` for a block entity that is not a machine, for a stale handle, and before registration
/// issued the key.
pub fn machine_of(
    host: &dyn mod_api::Host,
    entity: mod_api::BlockEntityRef,
) -> Option<MachineAttachment> {
    // Packet handlers read the recipe slots before beginning their own transaction.
    if let Some(session) = storage::session(entity)
        && !session.refresh(host)
    {
        return None;
    }
    let key = MACHINE_KEY
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()?;
    mod_api::read_state(host, entity, &key, |value| value.cloned())
        .reported("read machine for packet")
        .flatten()
}

/// The machine value of the block entity at `pos`, for a hook that has no entity handle and may
/// only read (`BlockEntity.preRemoveSideEffects`); `None` for anything but a machine.
pub(crate) fn machine_at(
    level: &mut dyn mod_api::LevelRandomHost,
    pos: [i32; 3],
) -> Option<MachineAttachment> {
    let key = MACHINE_KEY
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()?;
    key.get_in(level, mod_api::Holder::BlockEntity(pos), |value| {
        value.clone()
    })
    .reported("read machine at its removal")
}

/// The menu type `menu` names, when a machine block does (`IHasTileEntity`'s one type per block).
pub(crate) fn machine_menu(menu: &str) -> Option<&'static MachineMenu> {
    FAMILIES
        .iter()
        .find_map(|family| family.menus().iter().find(|menu_of| menu_of.block == menu))
}

/// The state the attachment holds before a block entity loads: a machine that does nothing, so a
/// read before `block_entity_on_load` answers a value instead of refusing.
struct NoMachine;

impl MachineTile for NoMachine {
    fn facts(&self) -> TileFacts {
        TileFacts::default()
    }

    fn state(&self) -> SharedState {
        SharedState::empty()
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        empty_attributes()
    }

    fn run(&mut self, _host: &mut dyn mod_api::ServerHost) -> bool {
        false
    }

    fn tick_server(
        &mut self,
        _host: &mut dyn mod_api::ServerHost,
        _level: mod_api::LevelRef,
        _pos: [i32; 3],
        _state: mod_api::BlockState,
    ) -> bool {
        false
    }

    fn save(&self, _tag: &mut mod_api::Compound) {}

    fn load(&mut self, _host: &mut dyn mod_api::ServerHost, _tag: &mod_api::Compound) {}
}

/// An attribute set with nothing in it, for [`NoMachine`].
fn empty_attributes() -> &'static mekanism_blocks::AttributeSet {
    static EMPTY: std::sync::LazyLock<mekanism_blocks::AttributeSet> =
        std::sync::LazyLock::new(mekanism_blocks::AttributeSet::new);
    &EMPTY
}

/// The default value of the machine attachment.
pub fn no_machine() -> Arc<Mutex<Box<dyn MachineTile>>> {
    Arc::new(Mutex::new(Box::new(NoMachine)))
}

// ============================================================================================
// The tile a machine's components and GUI payloads reach
// ============================================================================================

/// The machine's own methods as its components call them (`TileEntityMekanism`'s half of
/// package C4's [`ComponentHost`]): the facing its block loaded with.
///
/// `getUpgrades`/`supportsUpgrade` keep the trait's defaults (none installed, none supported): the
/// upgrade component is package C4's and no machine in this table builds one yet, so nothing asks,
/// and the block type's tag members are `docs/gaps/port-e3c.md`'s row. `markForSave` is nothing to
/// do, because a machine's state lives in the block entity's attachment and is written from it when
/// the chunk saves ([`MachinePart::block_entity_save_additional`]) rather than from a dirty flag.
struct MachineComponentHost {
    /// `getDirection()`: the facing the block state named when the block entity loaded
    /// (`docs/gaps/port-w23.md` has the row for reading it live).
    facing: mod_api::Direction,
}

impl ComponentHost for MachineComponentHost {
    fn facing(&self) -> mod_api::Direction {
        self.facing
    }

    fn mark_for_save(&self) {}
}

/// The side configuration's transmission types, from the block type's `AttributeSideConfig` in the
/// order the GUI shows them (`MekanismBlocks`' `.withSideConfig(...)`).
fn side_config_types(
    block_type: &'static mekanism_blocks::content::blocktype::BlockType,
) -> Vec<mekanism_components::side_config::TransmissionType> {
    block_type
        .get::<mekanism_blocks::attribute::features::AttributeSideConfig>()
        .map(|side_config| {
            side_config
                .supported_types
                .iter()
                .filter_map(|name| {
                    mekanism_components::side_config::TransmissionType::from_serialized_name(name)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The base tile's interaction — `TileEntityMekanism`'s own arms (`NEXT`/`PREVIOUS_REDSTONE_CONTROL`,
/// `STRICT_INPUT`) plus the side configuration, the ejector and the frequency handler the
/// configuration and frequency payloads read — over the machine's facts and state, the block type's
/// transmission types and the facing it loaded with. The second value is the side configuration the
/// machine's energy binding and capability offers read.
fn base_interaction(
    block_type: &'static mekanism_blocks::content::blocktype::BlockType,
    facts: TileFacts,
    state: SharedState,
    facing: mod_api::Direction,
) -> (TileInteraction, Arc<TileComponentConfig>) {
    let host: Arc<dyn ComponentHost> = Arc::new(MachineComponentHost { facing });
    let types = side_config_types(block_type);
    let side_config = Arc::new(TileComponentConfig::new(Arc::clone(&host), &types));
    apply_side_config_preset(&side_config, block_type);
    let ejector = Arc::new(
        TileComponentEjector::new(Arc::clone(&host)).set_output_data(&side_config, &types),
    );
    (
        TileInteraction::new(host, facts, state, Arc::clone(&side_config), ejector),
        side_config,
    )
}

/// Applies the side-configuration preset a machine's block item starts with (`AttachedSideConfig`
/// through `TileComponentConfig.applyImplicitComponents`): every machine's item carries it, and the
/// tile would read it at placement. The port has no placement stack at this seam, so the block
/// type's default preset is applied. A player-edited component is not restored; see
/// `docs/gaps/port-p24.md`.
fn apply_side_config_preset(
    side_config: &TileComponentConfig,
    block_type: &'static mekanism_blocks::content::blocktype::BlockType,
) {
    let Some(preset) =
        mekanism_blocks::item::block::machine_side_config(block_type.id()).or_else(|| {
            block_type
                .factory_type()
                .map(mekanism_blocks::item::block::factory_side_config)
        })
    else {
        return;
    };
    let attached = preset.config();
    for (kind, light) in &attached.config {
        let Some(info) = side_config.config_for(*kind) else {
            continue;
        };
        info.set_ejecting(light.is_ejecting());
        for (side, data_type) in light.entries() {
            // Applying the item's preset to a fresh config: there is no listener or saved value
            // to report, so the changed/no-op answer is irrelevant.
            info.set_data_type(data_type, side);
        }
    }
}

/// The tile's side configuration as the capability holders read it (`ISideConfiguration`).
struct ResidentSides {
    facing: mod_api::Direction,
    config: Arc<TileComponentConfig>,
}

impl SideConfiguration for ResidentSides {
    fn facing(&self) -> mod_api::Direction {
        self.facing
    }

    fn config_component(&self) -> Option<Arc<dyn SideConfigComponent>> {
        Some(self.config.clone())
    }
}

/// `TileEntityMekanism`'s constructor's energy half: put the tile's buffer in the energy side
/// configuration's input slot info and bind the one sided holder, before the first menu snapshot
/// (`TileEntityMekanism.java:296`; `setupInputConfig(ENERGY, energyContainer)`).
fn bind_resident_energy(machine: &dyn MachineTile, side_config: &Arc<TileComponentConfig>) {
    let Some(container) = machine.energy_container() else {
        return;
    };
    if side_config.supports(mekanism_components::side_config::TransmissionType::Energy) {
        side_config.setup_input_config(
            mekanism_components::side_config::TransmissionType::Energy,
            Arc::new(EnergySlotInfo {
                can_input: true,
                can_output: false,
                container: Some(container),
            }),
        );
    }
    let sides: Arc<dyn SideConfiguration> = Arc::new(ResidentSides {
        facing: side_config.facing(),
        config: Arc::clone(side_config),
    });
    // A machine whose family has not put it in the readout table has no manager to bind; its
    // energy offer is absent, exactly as its menu reads no received-energy word.
    if machine.bind_energy_handler(sides).is_none() {
        log::debug!(
            "{LOG_TAG} a machine outside the readout table bound no energy handler",
            LOG_TAG = crate::LOG_TAG
        );
    }
}

/// A machine's GUI-interaction handler: the machine's own arms
/// ([`MachineTile::gui_arms`]'s [`GuiArms`](mekanism_tile::gui_interaction::GuiArms), Java's
/// subclass), then the base tile's [`TileInteraction`], which is the order Java's subclasses
/// extended `TileEntityMekanism` in.
///
/// The machine's arms take `&mut self`, so they run under the block entity's own value lock: the
/// handler is cloned out of the registry before it runs (W13's dispatch), so the lock is free by
/// then, and a machine's arm runs outside any transaction because its containers journal their own
/// writes.
struct MachineInteraction {
    /// The machine's live value, from the block entity's attachment.
    value: MachineAttachment,
    /// `TileEntityMekanism`'s own half.
    base: TileInteraction,
}

impl GuiInteraction for MachineInteraction {
    fn consume(
        &self,
        host: &mut dyn mod_api::ServerHost,
        interaction: u16,
        extra: i32,
    ) -> gui_interaction::InteractionOutcome {
        let own = match lock_machine(&self.value).gui_arms() {
            Some(arms) => arms.consume(host, interaction, extra),
            None => gui_interaction::InteractionOutcome::Ignored,
        };
        if own.is_handled() {
            return own;
        }
        self.base.consume(host, interaction, extra)
    }

    /// `PacketTileGuiInteractItem`'s arm, in the same order as [`Self::consume`]: the machine's own
    /// class first (`TileEntityQIORedstoneAdapter.handleStackChange`), then the base tile's.
    fn consume_item(
        &self,
        host: &mut dyn mod_api::ServerHost,
        interaction: u16,
        stack: Option<&mod_api::ItemStack>,
    ) -> gui_interaction::InteractionOutcome {
        let own = match lock_machine(&self.value).gui_arms() {
            Some(arms) => arms.consume_item(host, interaction, stack),
            None => gui_interaction::InteractionOutcome::Ignored,
        };
        if own.is_handled() {
            return own;
        }
        self.base.consume_item(host, interaction, stack)
    }

    fn side_config(&self) -> Option<&TileComponentConfig> {
        self.base.side_config()
    }

    fn ejector(&self) -> Option<&TileComponentEjector> {
        self.base.ejector()
    }

    fn frequency(&self) -> Option<&mekanism_tile::component::frequency::TileComponentFrequency> {
        self.base.frequency()
    }
}

/// Installs the machine's GUI-interaction handler for its block entity (package W13's
/// `mekanism_tile::gui_interaction`).
///
/// The handler is the machine's own value plus the base tile's interaction:
/// `Arc::new(MachineInteraction { value, base: base_interaction(..) })`. A machine whose class
/// overrides an arm ([`MachineTile::gui_arms`]) answers it before the base does, exactly as
/// `PacketGuiInteract`'s chain ran the subclass' `IHasDumpButton`/`IHasMode` arm before
/// `TileEntityMekanism`'s own.
fn install_interaction(entity: mod_api::BlockEntityRef, interaction: Arc<dyn GuiInteraction>) {
    gui_interaction::install(entity, interaction);
}

/// Release the handler and any bound storage for this generation of the machine.
fn retire_machine(entity: mod_api::BlockEntityRef) {
    gui_interaction::remove(entity);
    storage::remove_machine(entity);
    // The logistical sorter's per-tile connection pair (package P21).
    crate::sorter::retire(entity);
}

/// Forgets every GUI-interaction handler: the server stopped, so no block entity is loaded and the
/// registry's entries all name handles that are gone.
pub fn clear_interactions() {
    storage::clear();
    gui_interaction::clear();
    crate::sorter::clear();
}

/// One machine's menu type and the container it shows (`MekanismContainerTypes`' block row plus
/// `MekanismTileContainer.addSlots`).
///
/// `MekanismTileContainer.addSlots` puts the upgrade component's two virtual slots first — for a
/// machine whose `supportsUpgrades()` is true — and then the tile's own `getInventorySlots` order,
/// so slot 0 is the upgrade input, slot 1 the upgrade output and the machine's own slots follow.
/// The container's menu is the declaration in `data/mekanism/sunrise/menu/<name>.json`, named after
/// the block (`ContainerTypeDeferredRegister`'s `register(MekanismBlocks.X, …)`).
pub struct MachineMenu {
    /// The block id, which is also the menu type's name (`IHasTileEntity`'s one-type-per-block rule).
    pub block: &'static str,
    /// The menu's slots: the two upgrade slots (when the machine supports upgrades) and then the
    /// machine's own.
    pub slots: usize,
    /// The slots a hopper may insert into (`TileComponentConfig.setupItemIOConfig`'s `INPUT` and
    /// `ENERGY` slot info, `setupItemIOExtraConfig`'s `INPUT`/`EXTRA`/`ENERGY`, and the hand-written
    /// `InventorySlotInfo`s whose `canInput` is true).
    pub inputs: &'static [usize],
    /// The slots a hopper may take from (`OUTPUT`, `ENERGY` and the same hand-written rows'
    /// `canOutput`).
    ///
    /// A tile that declares **no** item IO configuration lists its slots by kind instead, because
    /// `MekContainerHelper.forSide` exposes them on the relative sides Java names and the slot's own
    /// predicate decides: a drain, fill or fuel slot inserts, an `OutputInventorySlot` takes, and a
    /// `fillOrConvert` energy slot does both, since it lets out an item it cannot charge
    /// (`EnergyInventorySlot.java:32-35`). So an energy slot is in both lists here too, as a
    /// `setupItemIOConfig` machine's is; a fuel slot refuses extraction and stays in `inputs` alone.
    pub outputs: &'static [usize],
}

/// A menu type's id from the block it belongs to (`mekanism:enrichment_chamber`).
pub fn menu_id(menu: &MachineMenu) -> String {
    menu.block.to_owned()
}

/// Backs the private positions of a P-A machine menu immediately after the engine opens it.
/// Named positions are already the block entity's container slots from `block_slots`; only the
/// `Native` positions consume the machine provider's ordered keys.
pub fn back_machine_menu(
    host: &mut dyn mod_api::ServerHost,
    event: &mod_api::PlayerContainerOpenEvent<'_>,
) {
    let Some(layout) = FAMILIES
        .iter()
        .find_map(|family| family.storage_layout(event.menu_type))
    else {
        return;
    };
    layout.back_open_menu(host, event);
}

impl storage::MachineStorageLayout {
    /// Back the component positions, closing the opening if the installed file does not match.
    pub fn back_open_menu(
        self,
        host: &mut dyn mod_api::ServerHost,
        event: &mod_api::PlayerContainerOpenEvent<'_>,
    ) {
        let (Some(menu), Some(pos)) = (event.menu, event.pos) else {
            return;
        };
        let bound = host
            .level(event.dimension)
            .and_then(|level| host.block_entity(level, pos).map(|entity| (level, entity)))
            .and_then(|(level, entity)| {
                let session = storage::session(entity)?;
                session
                    .back_menu(host, menu, self, level, pos)
                    .then_some(())
            });
        if bound.is_none() {
            log::warn!(
                "{} refused storage for {} at {pos:?}",
                crate::LOG_TAG,
                event.menu_type
            );
            menu.close_container(host);
        }
    }
}

/// How a menu's slots reach the block entity's container, which is the one storage a block menu's
/// slots can be backed by (`docs/gaps/triage-port-13.md`: menu slot *i* reads and writes container
/// slot *i*, the engine saves the container as `Items`, and the two counts must agree for the menu
/// to open at all).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuContainer {
    /// The menu's slots are the block entity's container, index for index, and every side reaches
    /// every slot: the default, and every machine whose menu is its `getInventorySlots`.
    Handler,
    /// The menu's slots are the block entity's container, index for index, but no side reaches any
    /// of them: Java's `not_external`/manual slot predicates on every slot (the QIO drive array's
    /// `QIODriveSlot`, `QIODriveSlot.java:35`; the dashboard's crafting-window slots).
    Closed,
    /// The menu is not the block's handler: the block declares `slots` container slots (Java's own
    /// handler, 0 where it has none or does not persist it), no side reaches them, and it opens no
    /// menu — a menu whose slots come from a component's window cannot be declared until a block
    /// menu's slots can come from storage other than the container (Sunrise #7868,
    /// `docs/gaps/port-w57.md`).
    Inert { slots: usize },
}

/// Declares `menus`' containers with every face reaching every slot (the [`MenuContainer::Handler`]
/// shape).
pub fn declare_menus(registrar: &mut dyn mod_api::Registrar, menus: &[MachineMenu]) {
    for menu in menus {
        declare_container(registrar, menu, MenuContainer::Handler);
    }
}

/// Declares one menu's container in `shape`: the block's container slots, the menu type it opens
/// (`None` for a menu that is not its handler) and the automation roles the row names.
///
/// The engine opens a block's menu only when the container names it *and* its slot count agrees with
/// the container's (`Registrar::block_container`), so a family's row and its committed file are one
/// declaration in two halves (`docs/gaps/port-w22.md`).
pub fn declare_container(
    registrar: &mut dyn mod_api::Registrar,
    menu: &MachineMenu,
    shape: MenuContainer,
) {
    let (slots, faces, inputs, outputs, menu_type) = match shape {
        // `MekanismTileContainer.addSlots`' order, every side able to reach every slot until the
        // side config component (C4) narrows it, as Java's side modes are the player's to set. The
        // insertion and extraction roles are `TileComponentConfig`'s own.
        MenuContainer::Handler => (
            menu.slots,
            std::array::from_fn(|_| (0..menu.slots).collect::<Vec<_>>()),
            menu.inputs.to_vec(),
            menu.outputs.to_vec(),
            Some(menu_id(menu)),
        ),
        // Java spells these on the slot (`ITileSlotInfo`'s `canInput`/`canOutput` for every
        // `AutomationType`), so no side reaches the container and it has no role to declare.
        MenuContainer::Closed => (
            menu.slots,
            std::array::from_fn(|_| Vec::new()),
            Vec::new(),
            Vec::new(),
            Some(menu_id(menu)),
        ),
        // Java's own handler slots without the menu's: the block opens no menu.
        MenuContainer::Inert { slots } => (
            slots,
            std::array::from_fn(|_| Vec::new()),
            Vec::new(),
            Vec::new(),
            None,
        ),
    };
    let block = registrar.block_key(menu.block);
    registrar.block_container(
        &block,
        mod_api::ModContainer {
            items_path: Vec::new(),
            slots,
            faces,
            inputs,
            outputs,
            insert_rules: Vec::new(),
            menu: menu_type,
        },
    );
}

/// One machine block's behaviour at the block: the GUI a right-click opens
/// (`BlockTile.useWithoutItem`) and the wrench (`BlockTile.useItemOn`).
///
/// A machine opens its menu through the block's declared container
/// (`r.block_container(&block, container)`), whose menu type is a
/// `data/<mod>/sunrise/menu/<name>.json` file — [`menus`] holds the declarations and the family
/// declares the container from its [`MachineFamily::menus`] row. The wrench (`tryWrench`)
/// is `// GAP` (`docs/gaps/port-w4.md` row 5): the configurator's actions dispatch through
/// `mekanism_gear`'s wrench rules and the block's own components, which need C4's component list on
/// the part.
#[derive(Clone, Debug)]
pub struct MachineTileBehaviour {
    /// The same part the block entity attaches, so the tile's value is read through this crate's
    /// key (`MachinePart::state_existing_in`).
    part: MachinePart,
    /// The block type's attributes, for the state's facing (`AttributeSet::facing_in`).
    attributes: Arc<mekanism_blocks::AttributeSet>,
}

impl MachineTileBehaviour {
    /// The behaviour of the block whose machine part is `part`.
    pub fn new(part: MachinePart, attributes: Arc<mekanism_blocks::AttributeSet>) -> Self {
        Self { part, attributes }
    }
}

impl mekanism_blocks::TileBehaviour for MachineTileBehaviour {
    fn has_gui(&self) -> bool {
        self.attributes
            .has::<mekanism_blocks::attributes::AttributeGui>()
    }

    /// `BlockTile.useWithoutItem` delegates to `TileEntityMekanism.openGui`.
    fn open_gui(
        &self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        pos: [i32; 3],
        player: mod_api::PlayerRef,
    ) -> mod_api::InteractionResult {
        use mekanism_api::security::BlockSecurityUtils as _;
        use mekanism_blocks::attribute::{
            features::AttributeSecurity, state::AttributeStateFacing,
        };
        use mekanism_items::item::{ConfiguratorMode, ItemConfigurator};
        use mekanism_util::item_access::{as_stack, player_hand_access};
        use mod_api::InteractionResult;

        let Some(entity) = host.block_entity(level, pos) else {
            return InteractionResult::Pass;
        };
        if !self.has_gui() || player.is_secondary_use_active(host) != Some(false) {
            return InteractionResult::TryWithEmptyHand;
        }
        if self.attributes.has::<AttributeSecurity>()
            && !mekanism_security::security::block::BlockSecurityUtils::get()
                .can_access_or_display_error(
                    host,
                    player,
                    level,
                    mod_api::BlockPos::new(pos[0], pos[1], pos[2]),
                )
        {
            return InteractionResult::Fail;
        }
        if let Some(stack) = player_hand_access(host, player, mod_api::Hand::Main)
            .and_then(|place| as_stack(host, &place))
        {
            let handles_use = match stack.item().id(host) {
                Some("mekanism:configurator") => {
                    self.attributes.has::<AttributeStateFacing>()
                        && ItemConfigurator::new().mode(&stack) == ConfiguratorMode::Rotate
                }
                Some("mekanism:configuration_card") => level
                    .capability(host, &mekanism_api::CONFIG_CARD, pos, None)
                    .is_some(),
                _ => false,
            };
            if handles_use {
                return InteractionResult::TryWithEmptyHand;
            }
        }
        if player
            .open_menu(host, entity)
            .reported("open machine menu")
            .is_none()
        {
            return InteractionResult::Fail;
        }
        InteractionResult::Consume
    }

    /// `BlockTile.getSignal`: the machine's own signal first (`TileEntityQIORedstoneAdapter
    /// .getRedstoneLevel`, `TileEntityQIORedstoneAdapter.java:52-59`), with `back` from the block
    /// state's facing.
    fn redstone_level(
        &self,
        level: &dyn mod_api::LevelHost,
        pos: [i32; 3],
        side: Option<mod_api::Direction>,
    ) -> Option<i32> {
        let entity = level.block_entity(pos)?;
        let state = level.block_state(pos)?;
        let back = self.attributes.facing_in(level, state)?.opposite();
        let machine = self
            .part
            .state_existing_in(level, entity, |value| value.cloned())
            .reported("read redstone machine")??;
        lock_machine(&machine).redstone_level(side, back)
    }
}

/// The attachment a [`MachinePart`] keeps its value under.
pub type MachineAttachment = Arc<Mutex<Box<dyn MachineTile>>>;

/// A machine block entity type's Part: the type's machine value and the tick over it.
///
/// The part object is shared behaviour; the value is one per block entity, in the entity's
/// attachment map. `id` names the machine the type is (its block's id, as `IHasTileEntity` gives),
/// and is what [`machine_value`] builds from.
#[derive(Clone)]
pub struct MachinePart {
    /// The block id the machine is declared as, which is also its block entity type's id.
    id: &'static str,
    layout: Option<storage::MachineStorageLayout>,
    /// The value's attachment key, shared by every machine type.
    key: mod_api::AttachmentKey<MachineAttachment>,
    /// The tracked menu values' attachment key, shared by every machine type.
    menu_key: mod_api::AttachmentKey<MenuSlots>,
}

impl std::fmt::Debug for MachinePart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MachinePart").field("id", &self.id).finish()
    }
}

impl MachinePart {
    /// Install the machine's block use behaviour and its resident block entity together.
    pub fn register(
        self,
        registrar: &mut dyn mod_api::Registrar,
        parts: &mekanism_blocks::MachineParts,
    ) {
        let id = self.id;
        let Some(block_type) = mekanism_blocks::block_type(id) else {
            log::error!("{LOG_TAG} {id} has no block type", LOG_TAG = crate::LOG_TAG);
            return;
        };
        // The block's part: the type's attributes, its default particle effect, the wrench
        // predicate and (for a machine that declares one) its bounding cells.
        let block = registrar.block_key(id);
        let part = mekanism_blocks::machine_part(
            block_type,
            parts,
            Arc::new(MachineTileBehaviour::new(
                self.clone(),
                Arc::new(block_type.attributes().clone()),
            )),
        );
        registrar.block_part(block, part);
        // The type: the machine's own id (Mekanism's one-type-per-block rule), one valid block,
        // and a server-side tick.
        let capabilities = self.clone();
        let builder =
            mekanism_registration::BlockEntityRegister::for_block(registrar, block_type.entry())
                .server_ticker_only()
                .part_with_state(self);
        let built = capabilities.with_capabilities(builder).build();
        if let Err(error) = built {
            log::error!(
                "{LOG_TAG} {id} block entity refused: {error:?}",
                LOG_TAG = crate::LOG_TAG
            );
        }
    }

    /// The Part of the machine declared as `id`, keeping its value under `key` and its tracked menu
    /// values under `menu_key`.
    pub fn new(
        id: &'static str,
        key: mod_api::AttachmentKey<MachineAttachment>,
        menu_key: mod_api::AttachmentKey<MenuSlots>,
        layout: Option<storage::MachineStorageLayout>,
    ) -> Self {
        Self {
            id,
            key,
            menu_key,
            layout,
        }
    }

    /// The machine's value, for a caller that already has the block entity's handle.
    fn value(
        &self,
        host: &dyn mod_api::Host,
        entity: mod_api::BlockEntityRef,
    ) -> Option<MachineAttachment> {
        self.state(host, entity, Arc::clone)
            .reported(format_args!("read {} state", self.id))
    }

    /// The resident machine under this Part's key, for a capability provider's attachment read.
    fn resident(
        &self,
        level: &dyn mod_api::LevelHost,
        entity: mod_api::BlockEntityRef,
    ) -> Option<MachineAttachment> {
        self.state_existing_in(level, entity, |value| value.cloned())
            .reported(format_args!("read {} capability state", self.id))?
    }

    /// The resident and the side configuration its `GuiInteraction` installed.
    fn resident_with_config(
        &self,
        level: &dyn mod_api::LevelHost,
        entity: mod_api::BlockEntityRef,
    ) -> Option<(MachineAttachment, TileComponentConfig)> {
        let value = self.resident(level, entity)?;
        let config = gui_interaction::handler(entity)?.side_config()?.clone();
        Some((value, config))
    }

    /// The four sided offers a machine's block entity type registers
    /// (`TileEntityMekanism`'s handler managers, `Capabilities.registerCapabilities`): energy,
    /// fluids, chemicals and heat.
    ///
    /// Each provider reads the resident through this Part's key and resolves the per-side manager
    /// from the side configuration, so a face set to `NONE` — or a position with no resident —
    /// offers nothing. Energy is P36's one bound [`EnergyHandlerManager`]; the fluid, chemical and
    /// heat holders are the config-backed ones (`SingleConfigHolder`, `MekContainerHelper`), built
    /// per query so a side change is seen without a second cache.
    pub fn with_capabilities<'a>(
        &self,
        builder: mekanism_registration::BlockEntityBuilder<'a>,
    ) -> mekanism_registration::BlockEntityBuilder<'a> {
        let energy = self.clone();
        let builder =
            builder.with_capability(&mod_api::ENERGY, move |level, at, _state, entity, offer| {
                let Some(value) = energy.resident(level, entity) else {
                    return;
                };
                let machine = lock_machine(&value);
                let Some(manager) = machine.energy_handler() else {
                    return;
                };
                let Some(handler) = manager.resolve(at.side) else {
                    return;
                };
                let handler = (*handler).clone();
                drop(machine);
                offer.offer(move || Box::new(handler));
            });
        let fluids = self.clone();
        let builder =
            builder.with_capability(&mod_api::FLUIDS, move |level, at, _state, entity, offer| {
                let Some((_, config)) = fluids.resident_with_config(level, entity) else {
                    return;
                };
                let sides: Arc<dyn SideConfiguration> = Arc::new(ResidentSides {
                    facing: config.facing(),
                    config: Arc::new(config),
                });
                let mut helper =
                    MekContainerHelper::<ResourceHandle<FluidResource>>::for_side_with_config(
                        sides,
                        mekanism_capabilities::TransmissionType::Fluid,
                        |info| {
                            fluid_slot_parser(info)
                                .into_iter()
                                .map(ResourceHandle::<FluidResource>::fluid)
                                .collect()
                        },
                    );
                let holder = match helper.build() {
                    Ok(holder) => holder,
                    Err(error) => {
                        log::warn!(
                            "{} {}: fluid holder refused: {error:?}",
                            crate::LOG_TAG,
                            fluids.id
                        );
                        return;
                    }
                };
                let manager = ResourceHandlerManager::fluids(holder);
                if let Some(handler) = manager.resolve(at.side) {
                    offer.offer(|| Box::new((*handler).clone()));
                }
            });
        let chemicals = self.clone();
        let builder = builder.with_capability(
            &mekanism_capabilities::CHEMICALS,
            move |level, at, _state, entity, offer| {
                let Some((_, config)) = chemicals.resident_with_config(level, entity) else {
                    return;
                };
                let sides: Arc<dyn SideConfiguration> = Arc::new(ResidentSides {
                    facing: config.facing(),
                    config: Arc::new(config),
                });
                let mut helper =
                    MekContainerHelper::<ResourceHandle<ChemicalResource>>::for_side_with_config(
                        sides,
                        mekanism_capabilities::TransmissionType::Chemical,
                        |info| {
                            chemical_slot_parser(info)
                                .into_iter()
                                .map(ResourceHandle::<ChemicalResource>::chemical)
                                .collect()
                        },
                    );
                let holder = match helper.build() {
                    Ok(holder) => holder,
                    Err(error) => {
                        log::warn!(
                            "{} {}: chemical holder refused: {error:?}",
                            crate::LOG_TAG,
                            chemicals.id
                        );
                        return;
                    }
                };
                let manager = ResourceHandlerManager::chemicals(holder);
                if let Some(handler) = manager.resolve(at.side) {
                    offer.offer(|| Box::new((*handler).clone()));
                }
            },
        );
        let heat = self.clone();
        builder.with_capability(
            &mekanism_capabilities::HEAT,
            move |level, at, _state, entity, offer| {
                let Some((value, config)) = heat.resident_with_config(level, entity) else {
                    return;
                };
                let capacitor = {
                    let machine = lock_machine(&value);
                    machine.heat_capacitor()
                };
                let Some(capacitor) = capacitor else {
                    return;
                };
                let sides: Arc<dyn SideConfiguration> = Arc::new(ResidentSides {
                    facing: config.facing(),
                    config: Arc::new(config),
                });
                let holder = SingleConfigHolder::heat(capacitor, sides);
                let manager = HeatHandlerManager::new(Arc::new(holder));
                if let Some(handler) = manager.resolve(at.side) {
                    offer.offer(|| Box::new((*handler).clone()));
                }
            },
        )
    }

    /// The machine's tracked menu values, for a caller that already has its handle.
    pub fn menu_values(
        &self,
        host: &dyn mod_api::Host,
        entity: mod_api::BlockEntityRef,
    ) -> Option<MenuSlots> {
        mod_api::read_state(host, entity, &self.menu_key, |slots| slots.cloned())
            .reported(format_args!("read {} menu trackers", self.id))
            .flatten()
    }

    /// Builds the machine's tracked list and sizes the block entity's data slots to it
    /// (`docs/modding/src/how-to/world/machine-menu-data.md`, "Size the data vector").
    ///
    /// It runs once per load, where the host is available: the vector starts at the values the
    /// machine holds (`sendAllDataToRemote`), which is what the engine sends to a menu as it opens,
    /// and `block_entity_tick` writes only what moves after that. A machine that tracked nothing
    /// gets no list, no size and no writes.
    fn initial_menu_values(
        &self,
        host: &mut dyn mod_api::ServerHost,
        entity: mod_api::BlockEntityRef,
        value: &MachineAttachment,
    ) -> Option<MenuSlots> {
        let mut tracked = TrackedList::new();
        // The reader a tracked value of the machine's own asks for its live value
        // (`MenuPlan::track_machine` and `MenuPlan::track_payload_machine`): one closure over the
        // machine answers both a scalar and a payload's bytes. Weak, not strong: the menu list must
        // not keep the machine alive, and a list outliving its block entity then answers the
        // initial values (`docs/briefs/wiring-8.md`, W41).
        let weak = Arc::downgrade(value);
        tracked.attach(Arc::new(move |name| {
            let value = weak.upgrade()?;
            let machine = lock_machine(&value);
            machine
                .menu_value(name)
                .map(MenuValue::Scalar)
                .or_else(|| machine.menu_payload(name).map(MenuValue::Payload))
        }));
        lock_machine(value).track_container(&mut tracked);
        if tracked.is_empty() {
            return None;
        }
        let mut slots = vec![
            0i32;
            usize::try_from(tracked.next_slot())
                .reported("machine menu tracker count")?
        ];
        // Java reads every declared scalar when the menu opens (`sendAllDataToRemote`,
        // TileEntityMekanism.java:954–973), so each data slot must get a value here. A slot nothing
        // wrote means a tracked getter had no value at load: a wiring fault, reported by slot
        // rather than shown to the client as a silent zero.
        let mut written = vec![false; slots.len()];
        for moved in tracked.take_all().data {
            let index = moved.slot as usize;
            if let Some(slot) = slots.get_mut(index) {
                *slot = moved.value;
                written[index] = true;
            }
        }
        let missing: Vec<usize> = (0..written.len()).filter(|&i| !written[i]).collect();
        if !missing.is_empty() {
            log::error!(
                "{} {}: menu data slots {missing:?} had no value at load",
                crate::LOG_TAG,
                self.id
            );
        }
        if let Err(error) = entity.set_data_slots(host, slots) {
            log::warn!(
                "{} {}: menu data slots refused: {error:?}",
                crate::LOG_TAG,
                self.id
            );
        }
        Some(Arc::new(Mutex::new(tracked)))
    }

    /// Writes the values that moved since the last tick (`broadcastChanges`' dirty scan) into the
    /// block entity's data slots, one call per moved slot, and sends every open menu of this block
    /// the payload values — the ones that moved, or the whole set to an opening that has not had
    /// its first send (`sendAllDataToRemote`).
    ///
    /// The engine sends a value to a menu only when its slot changed
    /// (`crates/sunrise-sim/src/lan/containers.rs`, `sync_container_data`), so this is what makes a
    /// menu's power bar move. A payload takes no data slot, so it never arrives that way: the
    /// channel ([`mekanism_network::to_client::container::send_container_values`]) carries it, and
    /// only to the openings this block has (`live::openings_at`), never to every player.
    ///
    /// A block with a second, blockless window (the miner's configuration window) is the one case
    /// the engine's own sync does not cover: `sync_container_data` returns early unless the menu is
    /// a block's, so the machine pushes the moved slots the window declared itself
    /// ([`extra_window_values`]).
    fn write_menu_values(
        &self,
        host: &mut dyn mod_api::ServerHost,
        entity: mod_api::BlockEntityRef,
        level: mod_api::LevelRef,
        pos: [i32; 3],
        slots: &MenuSlots,
    ) {
        let dimension = level.dimension().id(&*host);
        let has_unsent = dimension.is_some_and(|id| mekanism_menus::live::has_unsent(id, pos));
        // Rule 7 of the round's brief: the list's lock is never held while the machine's is, and
        // the tick dropped the machine's before it got here. The guard ends before any send.
        // `take_dirty` then `take_all` read each getter twice, as Java's `isDirty` then
        // `getPropertyData` do (MekanismContainer.broadcastChanges / sendAllDataToRemote). Both
        // reads happen on the server thread inside this one tick, so they see the same state.
        let (moved, all) = {
            let mut tracked = lock_menu_slots(slots);
            let moved = tracked.take_dirty();
            let all = (!moved.payloads.is_empty() || has_unsent).then(|| tracked.take_all());
            (moved, all)
        };
        // Keep the opening handles before taking the host mutably for the writes below.
        let openings = dimension
            .filter(|id| {
                all.is_some()
                    || (!moved.data.is_empty()
                        && mekanism_menus::live::has_other_menu(id, pos, self.id))
            })
            .map(|id| mekanism_menus::live::openings_at(id, pos))
            .unwrap_or_default();
        for update in &moved.data {
            let Ok(slot) = u32::try_from(update.slot) else {
                continue;
            };
            if let Err(error) = entity.set_data_slot(host, slot, update.value) {
                log::warn!(
                    "{} {}: menu value {slot} refused: {error:?}",
                    crate::LOG_TAG,
                    self.id,
                    slot = update.slot
                );
                return;
            }
        }
        // A second window over the same block is not a block menu, so the engine's sync never
        // reaches it: the blockless opener was handed the first full set and the machine pushes
        // what moves after it, bounded by the count the opener declared
        // (`docs/gaps/triage-port-11.md`). One hash when the block has no other window.
        if !moved.data.is_empty() {
            for opening in &openings {
                let (Some(kind), Some(count)) = (opening.menu_type.as_deref(), opening.declared)
                else {
                    continue;
                };
                if kind == self.id {
                    continue;
                }
                for update in extra_window_values(&moved, count) {
                    let Ok(slot) = usize::try_from(update.slot) else {
                        continue;
                    };
                    if let Err(error) = opening.menu.set_data_slot(host, slot, update.value) {
                        log::debug!(
                            "{} {}: window {kind} value {slot} refused: {error:?}",
                            crate::LOG_TAG,
                            self.id
                        );
                    }
                }
            }
        }
        let Some(all) = all else {
            return;
        };
        for opening in openings {
            // QIOFrequencySelectTileContainer tracks its own per-player frequency list.
            if opening.menu_type.as_deref() == Some(e16::QIO_FREQUENCY_SELECT_MENU) {
                opening.take_unsent();
                continue;
            }
            // A peer without menu-extra revision 3 has no token, and a player who left is gone.
            let Some(token) = opening.menu.opening(&*host) else {
                continue;
            };
            let Some(player) = host.player(opening.player) else {
                continue;
            };
            let first = opening.take_unsent();
            let values = if first {
                &all.payloads
            } else {
                &moved.payloads
            };
            if values.is_empty() {
                continue;
            }
            mekanism_network::to_client::container::send_container_values(
                host, player, token, values,
            );
        }
    }
}

/// The moved values a second, blockless window over the same block can show: the ones its declared
/// count covers.
///
/// One block entity has one data vector and the second window declares a prefix of it (the miner's
/// configuration window: the base list's nine and its five, `digital_miner_config.json`), so a slot
/// past the declaration is dropped rather than pushed, which is the index the engine refuses
/// (`MenuDataRefusal::InvalidIndex`, `docs/gaps/triage-port-11.md`).
fn extra_window_values(moved: &SyncUpdate, count: i32) -> Vec<DataSlotUpdate> {
    moved
        .data
        .iter()
        .copied()
        .filter(|update| update.slot >= 0 && update.slot < count)
        .collect()
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for MachinePart {}

impl mod_api::BlockEntityPartState for MachinePart {
    type Data = MachineAttachment;

    fn state_key(&self) -> &mod_api::AttachmentKey<MachineAttachment> {
        &self.key
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for MachinePart {
    /// A factory's block is being removed: its contained experience drops (`preRemoveSideEffects`).
    /// Any other machine drops nothing here.
    fn pre_remove_side_effects(
        &self,
        host: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::PreRemoveSideEffectsEvent<'_>,
    ) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        crate::factory_transfer::removed(host, pos, &mut *event.effects);
    }

    /// `TileEntityMekanism`'s constructor: the machine value, over the scalars the saved compound
    /// carries. Runs once per instance, after its saved data applied (`block_entity_load_additional`
    /// reports that first), which is why the compound is read here rather than in that hook: this is
    /// the first moment the value can be written.
    fn block_entity_on_load(&self, event: &mut mod_api::BlockEntityOnLoadEvent<'_>) {
        let mod_api::BlockEntitySideScope::Server(scope) = &mut event.subject else {
            // The client's copy is a mirror: it reads the update tag, never the machine.
            return;
        };
        let Some((entity, pos, state, saved, contents)) = scope.with_view(|view| {
            let count = if self.layout.is_some() {
                view.item_slots()
            } else {
                0
            };
            let contents: Vec<Option<mod_api::ItemStack>> = (0..count as u32)
                .map(|slot| view.item_slot(slot).and_then(|stack| stack.to_owned()))
                .collect();
            (
                view.handle(),
                view.position(),
                view.state(),
                view.nbt().clone(),
                contents,
            )
        }) else {
            return;
        };
        let Some(block_type) = mekanism_blocks::block_type(self.id) else {
            log::warn!(
                "{LOG_TAG} {} has no block type",
                self.id,
                LOG_TAG = crate::LOG_TAG
            );
            return;
        };
        let Some(machine) = machine_value(scope.host(), self.id, pos, Some(&saved)) else {
            log::warn!(
                "{} {}: no machine value for this block",
                crate::LOG_TAG,
                self.id
            );
            return;
        };
        // `getDirection()`: the block state the entity loaded with names it, and a machine's
        // components need it before their first side change.
        // TileEntityMekanism.java:1027-1047 returns NORTH for a non-directional block.
        let facing = block_type
            .attributes()
            .facing(&*scope.host(), state)
            .unwrap_or(mod_api::Direction::North);
        // The machine's own arms read its value, so the attachment is built first and the handler
        // holds a clone of it: `TileEntityMekanism`'s subclass is the tile.
        if let Some(layout) = self.layout
            && !storage::register_machine(
                entity,
                layout,
                machine.container_slots(),
                &contents,
                machine.upgrades(),
            )
        {
            log::warn!(
                "{} {}: resident handler and menu layout disagree",
                crate::LOG_TAG,
                self.id
            );
            return;
        }
        let facts = machine.facts();
        let machine_state = machine.state();
        // `IFrequencyHandler`'s frequency handler, when the machine tracks one: the base
        // interaction carries it so `PacketSetTileFrequency` reaches the tile's component.
        let frequency = machine.frequency_component();
        let value: MachineAttachment = Arc::new(Mutex::new(machine));
        let (mut base, side_config) = base_interaction(block_type, facts, machine_state, facing);
        // Java binds the energy holder in the tile's constructor, before any menu snapshot
        // (`TileEntityMekanism.java:296`, P36's `bind_energy_handler`). The offer reads this one
        // manager; it is not built a second time.
        {
            let machine = lock_machine(&value);
            bind_resident_energy(&**machine, &side_config);
        }
        if let Some(frequencies) = frequency {
            base = base.with_frequency(frequencies);
        }
        install_interaction(
            entity,
            Arc::new(MachineInteraction {
                value: Arc::clone(&value),
                base,
            }),
        );
        let stored = Arc::clone(&value);
        if let Err(error) = self.edit_state(scope.host(), entity, |_, _, slot| *slot = value) {
            log::warn!(
                "{} {}: machine value refused: {error:?}",
                crate::LOG_TAG,
                self.id
            );
            retire_machine(entity);
            return;
        }
        // Apply any deferred tier-installer migration payload (package P61) before sampling the
        // initial menu values so newly upgraded factories immediately publish migrated state.
        if crate::upgrade::machine::apply_pending_machine_upgrade(scope.host(), entity) {
            log::debug!(
                "{} {}: applied pending tier upgrade to {entity:?}",
                crate::LOG_TAG,
                self.id
            );
        }
        // The menu's values, from the value just stored: a machine that tracks nothing writes no
        // data slots at all (`docs/gaps/port-w32.md`).
        let Some(menu) = self.initial_menu_values(scope.host(), entity, &stored) else {
            return;
        };
        if let Err(error) =
            mod_api::edit_part_state(scope.host(), entity, &self.menu_key, move |_, _, slot| {
                *slot = menu
            })
        {
            log::warn!(
                "{} {}: menu values refused: {error:?}",
                crate::LOG_TAG,
                self.id
            );
        }
    }

    /// `TileEntityMekanism.tickServer`: C3's order, with this machine's own tick in step 7.
    fn block_entity_tick(&self, event: &mut mod_api::BlockEntityTickEvent<'_>) {
        let Some((entity, level, pos, state)) = event
            .subject
            .with_view(|view| (view.handle(), view.level(), view.position(), view.state()))
        else {
            return;
        };
        let host = event.subject.host();
        let Some(value) = self.value(host, entity) else {
            return;
        };
        if self.layout.is_some() {
            if !storage::session(entity).is_some_and(|session| session.refresh(host)) {
                return;
            }
            // Nested recipe and inventory transactions settle before root-commit listeners run.
            // Release the tile lock before those listeners can query this same machine.
            if event
                .subject
                .transaction(|scope, _| {
                    lock_machine(&value).tick_server(scope.host(), level, pos, state);
                    Ok::<(), ()>(())
                })
                .reported(format_args!("tick {} at {pos:?}", self.id))
                .is_none()
            {
                return;
            }
        } else {
            lock_machine(&value).tick_server(host, level, pos, state);
        }
        // The menu's values after the tick: what the machine's tick changed reaches every open
        // menu through the block entity's data slots, and its wide values through the payload
        // channel.
        let host = event.subject.host();
        if let Some(slots) = self.menu_values(host, entity) {
            self.write_menu_values(host, entity, level, pos, &slots);
        }
    }

    /// Retire the departed generation, even when its position already holds another machine.
    fn set_removed(
        &self,
        _host: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::SetRemovedEvent,
    ) {
        retire_machine(event.block_entity);
    }

    /// The saved chunk may already have left the level. Retire its handler and storage by handle.
    fn on_chunk_unloaded(
        &self,
        _host: mod_api::HostSide<'_>,
        event: &mut mod_api::OnChunkUnloadedEvent<'_>,
    ) {
        retire_machine(event.block_entity);
    }

    /// `TileEntityMekanism.saveAdditional`: the tile's own saved scalars, in Mekanism's keys.
    fn block_entity_save_additional(
        &self,
        host: &dyn mod_api::LevelHost,
        event: &mut mod_api::BlockEntitySaveAdditionalEvent<'_>,
    ) {
        // The entity is still resident while its chunk saves; `block_entity` answers `None` for one
        // that is not, and then there is no live value to write.
        let Some(entity) = host.block_entity(event.pos) else {
            return;
        };
        let tag = &mut event.tag;
        if let Err(error) = self.state_existing_in(host, entity, |value| {
            if let Some(value) = value {
                lock_machine(value).save_with_host(host, tag);
            }
        }) {
            log::warn!(
                "{} {}: machine state not written: {error:?}",
                crate::LOG_TAG,
                self.id
            );
        }
    }
}

// ============================================================================================
// The tables
// ============================================================================================

/// `Hooks::register`'s content half: the block entity types, their parts and the client's screens.
///
/// The block declarations themselves are [`register_blocks`]'s (a block is declared in `blocks`,
/// not in `register`).
pub fn register(registrar: &mut dyn mod_api::Registrar, _context: &mod_api::RegistrationContext) {
    registrar.place_provider(
        storage::MACHINE_SLOT_PROVIDER,
        Arc::new(storage::MachineSlotProvider),
    );
    register_machines(registrar);
    e16::register_menu_parts(registrar);
    crate::factory_transfer::register_menu_parts(registrar);
    register_transmitters(registrar);
    register_screens(registrar);
}

/// `Hooks::blocks`: `MekanismBlocks`' machine half and its transmitter half.
///
/// A machine block is its block type's declaration over [`MACHINE_TEMPLATE`], with the block item
/// components the type's attributes imply (`MekanismBlockItemDefaults`) and the factory
/// components its kind carries (`item::machine_components`). The blocks are declared in
/// [`MACHINE_BLOCKS`]' order — Java's own — because registration order is content identity. A
/// transmitter block is `mekanism_transmitter_blocks::block::declare`'s, which sets every fact a
/// transmitter differs in from the template.
pub fn register_blocks(
    _context: &mod_api::RegistrationContext,
    event: &mut mod_api::BlocksEvent<'_>,
) {
    let mut blocks = mekanism_registration::BlockRegister::new(event);
    for &id in MACHINE_BLOCKS.iter() {
        let Some(block_type) = mekanism_blocks::block_type(id) else {
            log::error!("{LOG_TAG} {id} has no block type", LOG_TAG = crate::LOG_TAG);
            continue;
        };
        let defaults = block_type.item_defaults();
        let declared =
            blocks.register_mek(block_type.entry(), MACHINE_TEMPLATE, &defaults, |block| {
                block_type.declare(block);
                block
                    .components
                    .extend(mekanism_blocks::item::machine_components(block_type));
            });
        if let Err(error) = declared {
            log::error!(
                "{LOG_TAG} {} block refused: {error:?}",
                block_type.id(),
                LOG_TAG = crate::LOG_TAG
            );
        }
    }
    for tile in mekanism_transmitter_blocks::tile::all_types() {
        let id = mekanism_transmitter_blocks::block::id(tile.kind, tile.tier);
        let mut block = mod_api::Block::new(id.clone(), MACHINE_TEMPLATE);
        mekanism_transmitter_blocks::block::declare(&mut block, tile.kind, tile.tier);
        // `BlockTransmitter`'s item: no security, redstone or upgrade component, and the family's
        // description line (`MekanismLang.DESCRIPTION_CABLE` and friends).
        mekanism_registration::MekanismBlockItemDefaults {
            security: false,
            redstone_control: false,
            upgrades: false,
            description_key: Some(
                mekanism_transmitter_blocks::block::description_key(tile.kind).to_owned(),
            ),
        }
        .apply_to(&mut block);
        if let Err(error) = blocks.register_decl(block) {
            log::error!(
                "{LOG_TAG} {id} block refused: {error:?}",
                LOG_TAG = crate::LOG_TAG
            );
        }
    }
}

/// `MekanismTileEntityTypes`' machine half: one block entity type per block in [`MACHINE_BLOCKS`],
/// with its [`MachinePart`] and its block's [`MachineTileBehaviour`].
fn register_machines(registrar: &mut dyn mod_api::Registrar) {
    let key = match registrar.register_attachment_type(mod_api::AttachmentDescriptor::new(
        MACHINE_STATE_ATTACHMENT,
        no_machine,
    )) {
        Ok(key) => key,
        Err(error) => {
            log::error!(
                "{LOG_TAG} {MACHINE_STATE_ATTACHMENT} attachment refused: {error}",
                LOG_TAG = crate::LOG_TAG
            );
            return;
        }
    };
    // The menu's values are the block entity's own, beside the machine: a session value like the
    // machine (`docs/gaps/port-w32.md`), so nothing is saved with the chunk.
    let menu_key = match registrar.register_attachment_type(mod_api::AttachmentDescriptor::new(
        MACHINE_MENU_ATTACHMENT,
        no_menu_slots,
    )) {
        Ok(key) => key,
        Err(error) => {
            log::error!(
                "{LOG_TAG} {MACHINE_MENU_ATTACHMENT} attachment refused: {error}",
                LOG_TAG = crate::LOG_TAG
            );
            return;
        }
    };
    let parts = machine_parts(registrar);
    // The key is issued once per installation and every reader gets it from here; a runtime
    // caller without a `MachinePart` reads a machine through it (`machine_of`).
    *MACHINE_KEY
        .lock()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(key.clone());
    for family in FAMILIES {
        family.declare_containers(registrar);
    }
    for &id in MACHINE_BLOCKS.iter() {
        let layout = FAMILIES.iter().find_map(|family| family.storage_layout(id));
        let machine_part = MachinePart::new(id, key.clone(), menu_key.clone(), layout);
        machine_part.register(registrar, &parts);
    }
}

/// `MekanismTileEntityTypes`' transmitter half: every transmitter's block entity type and Part
/// (`mekanism_transmitter_blocks::tile::register`, which E6 writes because it owns the tiles).
fn register_transmitters(registrar: &mut dyn mod_api::Registrar) {
    for tile in mekanism_transmitter_blocks::tile::all_types() {
        if mekanism_transmitter_blocks::tile::register(registrar, tile).is_none() {
            log::error!(
                "{LOG_TAG} {} block entity refused",
                mekanism_transmitter_blocks::block::id(tile.kind, tile.tier),
                LOG_TAG = crate::LOG_TAG
            );
        }
    }
}

/// `ClientRegistration`'s machine screens: one menu screen per machine menu, from package D5a's
/// frame table, each with the elements its family builds.
///
/// The seam is `ScreenKind::with_elements` (package W30): a builder runs once per opening with the
/// opening's answers and the menu's live data slots ([`ElementSources`], [`MenuData`]), so a family
/// whose machine tracks its values (`MachineTile::track_container`) builds its panel, its power bar
/// and its arrow from those slots (`mekanism_machine_screens::readout::menu_values`). A family that
/// answers no [`MachineFamily::elements`] keeps the panel [`mekanism_machine_screens::frames`]
/// registered for it.
///
/// [`ElementSources`]: mekanism_screens::screen::registry::ElementSources
/// [`MenuData`]: mekanism_screens::screen::registry::MenuData
pub fn register_screens(registrar: &mut dyn mod_api::Registrar) {
    let mut catalog = mekanism_screens::screen::registry::ScreenCatalog::new();
    mekanism_machine_screens::frames::register(&mut catalog);
    // Every kind the frame table declared, not only the menus a family opens a block container
    // with: a machine's second window has no container slots of its own (`digital_miner_config`'s
    // configuration tab), so it is no `MachineMenu` row and its family's builder is the only thing
    // that can fill it. `docs/briefs/wiring-7.md`'s W32 seam: "inserts every kind
    // `frames::register` declared with its family's builder".
    for kind in catalog.kinds().to_vec() {
        let Some(elements) = FAMILIES
            .iter()
            .find_map(|family| family.elements(&kind.menu))
        else {
            continue;
        };
        catalog.insert(kind.with_elements(elements));
    }
    let menus: &mut dyn mod_api::MenusRegistrar = registrar;
    if let Err(error) = catalog.register(menus) {
        log::error!(
            "{LOG_TAG} machine screens refused: {error}",
            LOG_TAG = crate::LOG_TAG
        );
    }
}

/// The particle kinds and the bounding block key a machine's block part needs, requested once
/// (`mekanism_blocks::MachineParts::request`, over `Hooks::register`'s one receiver).
pub fn machine_parts(r: &mut dyn mod_api::Registrar) -> mekanism_blocks::MachineParts {
    mekanism_blocks::MachineParts::request(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_tile::redstone::RedstoneControl;
    use mod_api::HostTransaction as _;

    /// A host for the build-and-load path: Java's `loadAdditional` reads the level and the
    /// registry through one.
    fn host() -> mod_api::testing::FakeHost {
        mod_api::testing::FakeHost::new()
    }

    /// `MekanismBlocks`' machine block types and this table's list are the same seven machines:
    /// a row here that C1 does not declare would leave a block entity with no block, and a
    /// machine C1 declares that is not here would be a block with no tile.
    #[test]
    fn the_machine_table_names_c1s_seven_simple_machines() {
        for id in MACHINE_TILES {
            let block_type = mekanism_blocks::block_type(id)
                .unwrap_or_else(|| panic!("{id} is not a declared block type"));
            assert_eq!(block_type.tile_type(), Some(id), "{id}");
        }
        // The seven from `MekanismBlockTypes`' `MachineBuilder` rows E1 owns, in upstream order.
        assert_eq!(
            MACHINE_TILES,
            [
                "mekanism:enrichment_chamber",
                "mekanism:crusher",
                "mekanism:energized_smelter",
                "mekanism:osmium_compressor",
                "mekanism:precision_sawmill",
                "mekanism:combiner",
                "mekanism:metallurgic_infuser",
            ]
        );
    }

    /// The blocks are declared in `MekanismBlocks`' order, not family by family: Java's `static`
    /// block registers the four tiers × nine kinds of factory first (`MekanismBlocks.java:205-211`),
    /// and the machine fields follow in the order they are declared — the enrichment chamber at
    /// `:282`, the purification chamber at `:388`, the oxidizer at `:477`, … — so this list is the
    /// block deferred register's order and therefore the pack's.
    #[test]
    fn the_blocks_are_declared_in_mekanisms_order() {
        let mut expected: Vec<&str> = e4::factory_blocks().to_vec();
        expected.extend_from_slice(&[
            // `MekanismBlocks.java:282-407`: the four `BlockFactoryMachine` rows and the miner.
            "mekanism:enrichment_chamber",
            "mekanism:osmium_compressor",
            "mekanism:combiner",
            "mekanism:crusher",
            "mekanism:digital_miner",
            "mekanism:metallurgic_infuser",
            "mekanism:purification_chamber",
            "mekanism:energized_smelter",
            // `:429-557`: the pump (`:429`), the logistical sorter (`:447`), the rotary
            // condensentrator, the chemical machines' first four and the sawmill.
            "mekanism:electric_pump",
            "mekanism:logistical_sorter",
            "mekanism:rotary_condensentrator",
            "mekanism:chemical_oxidizer",
            "mekanism:chemical_infuser",
            "mekanism:chemical_injection_chamber",
            "mekanism:electrolytic_separator",
            "mekanism:precision_sawmill",
            // `:573-674`: the dissolution chamber, washer, crystallizer, the vibrator, the
            // reaction chamber, the centrifuge and the liquifier.
            "mekanism:chemical_dissolution_chamber",
            "mekanism:chemical_washer",
            "mekanism:chemical_crystallizer",
            "mekanism:seismic_vibrator",
            "mekanism:pressurized_reaction_chamber",
            "mekanism:isotopic_centrifuge",
            "mekanism:nutritional_liquifier",
            // `:700-797`: the plenisher, the activator, the oredictionificator, the resistive
            // heater, the formulaic assemblicator (`:780`) and the fuelwood heater.
            "mekanism:fluidic_plenisher",
            "mekanism:solar_neutron_activator",
            "mekanism:oredictionificator",
            "mekanism:resistive_heater",
            "mekanism:formulaic_assemblicator",
            "mekanism:fuelwood_heater",
            // `:814-902`: the nucleosynthesizer, the three pigment/painting machines and the
            // dimensional stabilizer.
            "mekanism:antiprotonic_nucleosynthesizer",
            "mekanism:pigment_extractor",
            "mekanism:pigment_mixer",
            "mekanism:painting_machine",
            "mekanism:dimensional_stabilizer",
            // `:911-943`: the five QIO blocks, in Java's declaration order.
            "mekanism:qio_drive_array",
            "mekanism:qio_dashboard",
            "mekanism:qio_importer",
            "mekanism:qio_exporter",
            "mekanism:qio_redstone_adapter",
        ]);
        assert_eq!(*MACHINE_BLOCKS, expected);
        // Every id in the list is a declared block type, and every family builds it: an id here
        // that no family drives would register a block entity nothing ticks.
        for id in MACHINE_BLOCKS.iter() {
            let block_type = mekanism_blocks::block_type(id)
                .unwrap_or_else(|| panic!("{id} is not a declared block type"));
            assert_eq!(block_type.tile_type(), Some(*id), "{id}");
            assert!(
                FAMILIES.iter().any(|family| family
                    .machine_value(&mut host(), id, [0, 0, 0], None)
                    .is_some()),
                "{id} has no machine value"
            );
        }
    }

    /// Every row of the table builds its machine, and a block the table does not drive builds none:
    /// the check a family's addition would fail loudly on.
    #[test]
    fn every_row_builds_a_machine_and_no_other_block_does() {
        for id in MACHINE_TILES {
            let machine = machine_value(&mut host(), id, [0, 0, 0], None);
            assert!(machine.is_some(), "{id} built no machine");
        }
        for id in ["minecraft:furnace", "mekanism:teleporter"] {
            assert!(
                machine_value(&mut host(), id, [0, 0, 0], None).is_none(),
                "{id} has no driver in this table"
            );
        }
    }

    /// `TileEntityMekanism.saveAdditional`'s keys are Mekanism's: the redstone mode goes into the
    /// compound under `control_type` and comes back out, so a saved machine keeps the mode it was
    /// left in (`TileState::write`/`read`).
    #[test]
    fn a_machines_saved_scalars_round_trip() {
        let machine = machine_value(&mut host(), "mekanism:enrichment_chamber", [0, 0, 0], None)
            .expect("the enrichment chamber is declared");
        let facts = machine.facts();
        assert!(
            facts.supports_redstone,
            "a machine block type declares AttributeRedstone"
        );
        assert!(
            machine
                .state()
                .lock()
                .set_control_type(facts, RedstoneControl::High),
            "the mode changes from the default"
        );
        let mut tag = mod_api::Compound::default();
        machine.save(&mut tag);
        assert_eq!(
            tag.get(&"control_type".into()),
            Some(&mod_api::Tag::String("high".into())),
            "Mekanism's own key and serialized name"
        );

        let reloaded = machine_value(
            &mut host(),
            "mekanism:enrichment_chamber",
            [0, 0, 0],
            Some(&tag),
        )
        .expect("the enrichment chamber is declared");
        assert_eq!(
            reloaded.state().lock().redstone.control_type(),
            RedstoneControl::High,
            "the mode a saved machine was left in"
        );
    }

    /// A machine's block entity load installs the machine's GUI handler (package W13's
    /// `gui_interaction`): the machine's own arms (none for the enrichment chamber) and then
    /// `TileEntityMekanism`'s own arms over the machine's state, with the side configuration over
    /// the block type's transmission types.
    ///
    /// Java: `TileEntityMekanism.provideCapabilities` is the tile's whole object, so
    /// `PacketGuiInteract#handle`'s `tile instanceof TileEntityMekanism` arm always answers, and the
    /// enrichment chamber's block declares `AttributeSideConfig::ELECTRIC_MACHINE` — items and
    /// energy (`MekanismBlockTypes`' `MachineBuilder` rows).
    #[test]
    fn a_machine_installs_the_base_tiles_interaction_and_drops_it_with_the_tile() {
        use mekanism_tile::gui_interaction::{self, InteractionOutcome, ordinal};
        use mekanism_tile::redstone::RedstoneControl;
        use mod_api::prelude::BlockEntitiesHost;

        let mut host = mod_api::testing::FakeHost::new();
        let at = [1, 64, 1];
        let level = host.level.level();
        host.level.block_entity(at);
        let entity = host
            .block_entity(level, at)
            .expect("the block entity is standing");
        let block_type = mekanism_blocks::block_type("mekanism:enrichment_chamber")
            .expect("the enrichment chamber's block type");
        let machine = machine_value(&mut host, "mekanism:enrichment_chamber", at, None)
            .expect("the enrichment chamber is declared");
        let state = machine.state();
        let value: MachineAttachment = Arc::new(Mutex::new(machine));
        install_interaction(
            entity,
            Arc::new(MachineInteraction {
                value: Arc::clone(&value),
                base: base_interaction(
                    block_type,
                    lock_machine(&value).facts(),
                    state.clone(),
                    mod_api::Direction::North,
                )
                .0,
            }),
        );

        // The side configuration is the block type's: `new` orders it by `TransmissionType`
        // ordinal, as Java's `EnumSet` does.
        let installed = gui_interaction::handler(entity).expect("the tile installed a handler");
        assert_eq!(
            installed
                .side_config()
                .expect("a machine has a side configuration")
                .transmissions()
                .to_vec(),
            vec![
                mekanism_components::side_config::TransmissionType::Energy,
                mekanism_components::side_config::TransmissionType::Item,
            ]
        );

        // `NEXT_REDSTONE_CONTROL(34)` is `setControlType(getControlType().getNext(this::supportsMode))`:
        // from DISABLED the next mode is HIGH, because `supportsMode` refuses PULSE.
        assert_eq!(
            state.lock().redstone.control_type(),
            RedstoneControl::Disabled
        );
        assert_eq!(
            gui_interaction::dispatch(&mut host, entity, ordinal::NEXT_REDSTONE_CONTROL, 0),
            InteractionOutcome::Handled
        );
        assert_eq!(
            state.lock().redstone.control_type(),
            RedstoneControl::High,
            "the arm reads and writes the machine's own state"
        );

        // `DUMP_BUTTON(11)` is `IHasDumpButton`'s: a machine that is not one falls through the
        // chain, which the base interaction answers as ignored.
        assert_eq!(
            gui_interaction::dispatch(&mut host, entity, ordinal::DUMP_BUTTON, 0),
            InteractionOutcome::Ignored
        );

        // The tile is gone: its handler is gone with it.
        gui_interaction::remove(entity);
        assert_eq!(
            gui_interaction::dispatch(&mut host, entity, ordinal::NEXT_REDSTONE_CONTROL, 0),
            InteractionOutcome::Ignored
        );
    }

    /// Every transmitter's block entity type id is its block's id, which is what
    /// [`register_transmitters`] declares and [`register_blocks`] registers against.
    #[test]
    fn a_transmitter_is_one_id_for_its_block_and_its_type() {
        let tiles = mekanism_transmitter_blocks::tile::all_types();
        // Five tiered families at four tiers, plus the restrictive and diversion transporters
        // (`MekanismBlocks`' transmitter rows).
        assert_eq!(tiles.len(), 22);
        for tile in tiles {
            assert_eq!(
                tile.type_id(),
                mekanism_transmitter_blocks::block::id(tile.kind, tile.tier),
                "{tile:?}"
            );
        }
    }

    /// The configuration window's push carries the slots it declares and nothing past them: the
    /// miner's vector is 22 wide and the window declares the base list's nine and its five
    /// (`DigitalMinerConfigContainer.java:24-32`, `digital_miner_config.json`), so a value that
    /// moved at slot 20 reaches the miner's own menu and never the window, whose index the engine
    /// would refuse (`MenuDataRefusal::InvalidIndex`).
    #[test]
    fn the_extra_windows_push_is_bounded_by_its_declared_count() {
        let mut moved = SyncUpdate::default();
        for slot in 9..14 {
            moved.data.push(DataSlotUpdate {
                slot,
                value: slot * 10,
            });
        }
        moved.data.push(DataSlotUpdate {
            slot: 20,
            value: 200,
        });
        assert_eq!(
            extra_window_values(&moved, crate::content::e3b::MINER_CONFIG_SLOTS),
            (9..14)
                .map(|slot| DataSlotUpdate {
                    slot,
                    value: slot * 10,
                })
                .collect::<Vec<_>>(),
            "the window's five values, and not the miner's slot 20"
        );
    }

    /// TileEntityMekanism.java:648–652,954–973; LastEnergyTracker.java:16–29. Each
    /// completed tick publishes the sum accepted on the sided handler, including idle ticks.
    #[test]
    fn e1_tick_sends_the_previous_ticks_received_energy() {
        use mekanism_capabilities::holder::single::EnergySlotInfo;
        use mekanism_capabilities::{SideConfigComponent, SideConfiguration};
        use mekanism_components::side_config::{DataType, TransmissionType};
        use mekanism_machines::{
            base::{Recipes, Upgrades},
            electric::ElectricMachine,
        };
        use mekanism_tile::component::host::DetachedHost;
        use mekanism_tile::tick::TileTick;
        use mod_api::{Direction, EnergyHandler, HostTransaction};

        struct Sides(Arc<TileComponentConfig>);
        impl SideConfiguration for Sides {
            fn facing(&self) -> Direction {
                Direction::North
            }
            fn config_component(&self) -> Option<Arc<dyn SideConfigComponent>> {
                Some(self.0.clone())
            }
        }

        let block = mekanism_blocks::block_type("mekanism:enrichment_chamber").unwrap();
        let mut tile = MachineTileOf(
            ElectricMachine::enrichment_chamber(
                Upgrades::for_block(block),
                0,
                Recipes::installed(),
            )
            .unwrap(),
        );
        let machine = &tile.0.machine.machine;
        machine.energy.set_max_energy(1_i64 << 33);
        let mut list = TrackedList::new();
        machine.track_container(&mut list);
        let plan = machine.menu_plan();
        let slot = plan.last_energy_received.unwrap();
        // Redstone occupies 0..3. The received long precedes capacity, rate and storage.
        assert_eq!(slot, 3);
        assert!(!list.take_all().data.iter().any(|word| word.slot == slot));
        let config = Arc::new(TileComponentConfig::new(
            Arc::new(DetachedHost::default()),
            &[TransmissionType::Energy],
        ));
        let input = config.setup_input_config(
            TransmissionType::Energy,
            Arc::new(EnergySlotInfo {
                can_input: true,
                can_output: false,
                container: Some(machine.energy_container()),
            }),
        );
        assert!(input.set_data_type(DataType::Input, mekanism_api::RelativeSide::Front));
        let manager = machine
            .bind_energy_handler(Arc::new(Sides(config)))
            .unwrap();
        let cable = manager.resolve(Some(Direction::North)).unwrap();
        let mut host = mekanism_test_host::TestHost::default();
        let level = host.fake.level.level();
        let tick = |tile: &mut MachineTileOf<ElectricMachine>,
                    host: &mut mekanism_test_host::TestHost,
                    time| {
            host.set_level_game_time(level, time);
            TileTick::check_energy_tick(tile, host, level, [0; 3]);
        };
        let words = |high, low| {
            vec![
                DataSlotUpdate { slot, value: high },
                DataSlotUpdate {
                    slot: slot + 1,
                    value: low,
                },
            ]
        };
        tick(&mut tile, &mut host, 20);
        assert_eq!(list.take_dirty().data, words(0, 0));
        let insert = |host: &mut mekanism_test_host::TestHost, amount| {
            assert_eq!(
                host.transaction(|host, tx| cable.insert(host, tx, amount))
                    .unwrap(),
                amount
            );
        };
        // 2 * Integer.MAX_VALUE + 9 = 0x1_0000_0007.
        for amount in [i32::MAX as u32, i32::MAX as u32, 9] {
            insert(&mut host, amount);
        }
        let stored = plan.energy.unwrap().amount;
        assert_eq!(
            list.take_dirty().data,
            vec![
                DataSlotUpdate {
                    slot: stored,
                    value: 1
                },
                DataSlotUpdate {
                    slot: stored + 1,
                    value: 7
                }
            ]
        );
        tick(&mut tile, &mut host, 21);
        assert_eq!(list.take_dirty().data, words(1, 7));
        tick(&mut tile, &mut host, 21);
        assert!(list.take_dirty().is_empty());
        insert(&mut host, 11);
        assert_eq!(
            list.take_dirty().data,
            vec![
                DataSlotUpdate {
                    slot: stored,
                    value: 1
                },
                DataSlotUpdate {
                    slot: stored + 1,
                    value: 18
                }
            ]
        );
        tick(&mut tile, &mut host, 22);
        assert_eq!(list.take_dirty().data, words(0, 11));
        tick(&mut tile, &mut host, 23);
        assert_eq!(list.take_dirty().data, words(0, 0));
        tick(&mut tile, &mut host, 24);
        assert!(list.take_dirty().is_empty());
    }

    /// A fixture that declares `id`'s block entity type with the machine's four capability
    /// offers, exactly as [`MachinePart::register`] does, and hands the Part back.
    fn with_capability_part(id: &'static str, run: impl FnOnce(MachinePart)) {
        struct Fixture {
            id: &'static str,
            result: Arc<Mutex<Option<MachinePart>>>,
        }
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for Fixture {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                r.block_entity_type_key(self.id);
                let key = r
                    .register_attachment_type(mod_api::AttachmentDescriptor::new(
                        MACHINE_STATE_ATTACHMENT,
                        no_machine,
                    ))
                    .unwrap();
                let menu_key = r
                    .register_attachment_type(mod_api::AttachmentDescriptor::new(
                        MACHINE_MENU_ATTACHMENT,
                        no_menu_slots,
                    ))
                    .unwrap();
                let part = MachinePart::new(self.id, key, menu_key, None);
                let block = mekanism_blocks::block_type(self.id).unwrap();
                let builder =
                    mekanism_registration::BlockEntityRegister::for_block(r, block.entry())
                        .server_ticker_only()
                        .part_with_state(part.clone());
                part.with_capabilities(builder).build().unwrap();
                *self.result.lock().unwrap() = Some(part);
            }
        }
        let result = Arc::new(Mutex::new(None));
        let mods = || {
            vec![mod_api::ModEntry::new(
                "mekanism",
                Box::new(Fixture {
                    id,
                    result: Arc::clone(&result),
                }),
            )]
        };
        mod_api::testing::with_mods(mods().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods()).unwrap();
            let part = result.lock().unwrap().take().expect("the fixture ran");
            run(part);
        });
    }

    /// A machine's energy offer exists on a face its side configuration leaves enabled and not on
    /// one it clears; an unowned position and a block with no resident offer nothing. The manager
    /// is P36's bound one, and the handler a neighbour holds is invalidated by a face change.
    /// Java: `CapabilityTileEntity.basicCapabilityProvider` → `CapabilityCache.isCapabilityDisabled`
    /// (`CapabilityCache.java:24-32`), `TileComponentConfig.isCapabilityDisabled`.
    #[test]
    fn a_machines_energy_offer_follows_the_side_configuration() {
        use mekanism_api::RelativeSide;
        use mekanism_components::side_config::{DataType, TransmissionType};
        use mekanism_test_host::TestHost;
        use mod_api::Direction;
        use mod_api::EnergyHandler;
        use mod_api::prelude::BlockEntitiesHost;

        const ID: &str = "mekanism:enrichment_chamber";
        with_capability_part(ID, |part| {
            let mut host = TestHost::default();
            let level = host.fake.level.level();
            let pos = [10, 64, 10];
            let facing = Direction::East;
            host.fake.level.set_block(pos, ID);
            host.fake.level.block_entity(pos).of_type(ID);
            let entity = host.block_entity(level, pos).expect("the machine stands");
            let block_type = mekanism_blocks::block_type(ID).expect("a declared block type");
            let machine = machine_value(&mut host, ID, pos, None).expect("the machine value");
            let facts = machine.facts();
            let state = machine.state();
            let (base, config) = base_interaction(block_type, facts, state, facing);
            bind_resident_energy(&*machine, &config);
            let value: MachineAttachment = Arc::new(Mutex::new(machine));
            install_interaction(
                entity,
                Arc::new(MachineInteraction {
                    value: Arc::clone(&value),
                    base,
                }),
            );
            // The level-side Part read goes through the index; the fake's store has to be
            // published under this holder before the value is written or read.
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
            part.edit_state(&mut host, entity, |_, _, slot| *slot = value)
                .expect("the resident value stores");
            // Only the front face is an energy input; the preset made every side one.
            let energy = config
                .config_for(TransmissionType::Energy)
                .expect("an energy config");
            // Overwrite the preset; the changed/no-op answer is not what this asserts.
            for side in RelativeSide::ALL {
                energy.set_data_type(DataType::None, side);
            }
            assert!(energy.set_data_type(DataType::Input, RelativeSide::Front));
            let front = RelativeSide::Front.direction(facing);
            let capacity = level
                .capability(&mut host, &mod_api::ENERGY, pos, Some(front))
                .expect("the input face offers energy");
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    capacity.insert(host, tx, 7).expect("the buffer takes it"),
                    7
                );
                Ok(())
            })
            .expect("the transaction commits");
            assert!(
                level
                    .capability(
                        &mut host,
                        &mod_api::ENERGY,
                        pos,
                        Some(RelativeSide::Left.direction(facing))
                    )
                    .is_none(),
                "a cleared face offers nothing"
            );
            // Rotated: the front is a different world side, and the face across from it offers
            // nothing.
            let rotated = RelativeSide::Front.direction(Direction::North);
            assert_ne!(rotated, front);
            assert!(
                level
                    .capability(&mut host, &mod_api::ENERGY, pos, Some(rotated))
                    .is_none()
            );
            // `sideChanged` invalidates the handler the neighbour's cache holds.
            energy.set_data_type(DataType::None, RelativeSide::Front);
            config.side_changed(TransmissionType::Energy, RelativeSide::Front);
            assert!(
                level
                    .capability(&mut host, &mod_api::ENERGY, pos, Some(front))
                    .is_none(),
                "a face changed to NONE stops offering energy"
            );
            // A resident another mod never gave a value offers nothing.
            let unowned = [11, 64, 10];
            host.fake.level.set_block(unowned, ID);
            host.fake.level.block_entity(unowned).of_type(ID);
            assert!(
                level
                    .capability(&mut host, &mod_api::ENERGY, unowned, Some(front))
                    .is_none()
            );
            // A capability query needs a block, but a block with no resident offers nothing.
            let empty = [12, 64, 10];
            host.fake.level.set_block(empty, ID);
            assert!(
                level
                    .capability(&mut host, &mod_api::ENERGY, empty, Some(front))
                    .is_none()
            );
        });
    }

    /// A chemical face's input/output mode selects which way the offered handler moves its tank,
    /// and a face set to `NONE` has no handler. The config holds the tank, as Java's
    /// `setupIOConfig(CHEMICAL, input, output)` does.
    #[test]
    fn a_machines_chemical_offer_follows_the_side_configuration() {
        use mekanism_api::RelativeSide;
        use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource};
        use mekanism_api::resource::ResourceContainer;
        use mekanism_capabilities::holder::container::ChemicalSlotInfo;
        use mekanism_components::side_config::{DataType, TransmissionType};
        use mekanism_test_host::TestHost;
        use mod_api::prelude::BlockEntitiesHost;
        use mod_api::{Direction, ResourceHandler};

        const ID: &str = "mekanism:metallurgic_infuser";
        with_capability_part(ID, |part| {
            // `TileEntityMetallurgicInfuser` owns an infusion tank and sets it up for the chemical
            // transmission (`TileEntityMetallurgicInfuser.java:118`:
            // `configComponent.setupIOConfig(TransmissionType.CHEMICAL, infusionTank)`), so its
            // block type carries the chemical side config (`AttributeSideConfig.ADVANCED_ELECTRIC_MACHINE`).
            let mut host = TestHost::default();
            let level = host.fake.level.level();
            let pos = [13, 64, 10];
            let facing = Direction::East;
            host.fake.level.set_block(pos, ID);
            host.fake.level.block_entity(pos).of_type(ID);
            let entity = host.block_entity(level, pos).expect("the machine stands");
            let block_type = mekanism_blocks::block_type(ID).expect("a declared block type");
            let machine = machine_value(&mut host, ID, pos, None).expect("the machine value");
            let facts = machine.facts();
            let state = machine.state();
            let (base, config) = base_interaction(block_type, facts, state, facing);
            bind_resident_energy(&*machine, &config);
            let value: MachineAttachment = Arc::new(Mutex::new(machine));
            install_interaction(
                entity,
                Arc::new(MachineInteraction {
                    value: Arc::clone(&value),
                    base,
                }),
            );
            // The level-side Part read goes through the index; the fake's store has to be
            // published under this holder before the value is written or read.
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
            part.edit_state(&mut host, entity, |_, _, slot| *slot = value)
                .expect("the resident value stores");
            let tank = Arc::new(BasicChemicalTank::create(1_000, None).expect("a tank"));
            config.setup_io_config(
                TransmissionType::Chemical,
                Arc::new(ChemicalSlotInfo {
                    can_input: true,
                    can_output: false,
                    tanks: vec![tank.clone()],
                }),
                Arc::new(ChemicalSlotInfo {
                    can_input: false,
                    can_output: true,
                    tanks: vec![tank.clone()],
                }),
                Arc::new(ChemicalSlotInfo {
                    can_input: true,
                    can_output: true,
                    tanks: vec![tank.clone()],
                }),
            );
            let chemical = config
                .config_for(TransmissionType::Chemical)
                .expect("a chemical config");
            // Overwrite the preset; the changed/no-op answer is not what this asserts.
            for side in RelativeSide::ALL {
                chemical.set_data_type(DataType::None, side);
            }
            assert!(chemical.set_data_type(DataType::Input, RelativeSide::Front));
            assert!(chemical.set_data_type(DataType::Output, RelativeSide::Left));
            let hydrogen = ChemicalResource::parse("mekanism:hydrogen").expect("a chemical");
            let input = RelativeSide::Front.direction(facing);
            let output = RelativeSide::Left.direction(facing);
            let none = RelativeSide::Back.direction(facing);
            let input_handler = level
                .capability(
                    &mut host,
                    &mekanism_capabilities::CHEMICALS,
                    pos,
                    Some(input),
                )
                .expect("the input face offers chemicals");
            let output_handler = level
                .capability(
                    &mut host,
                    &mekanism_capabilities::CHEMICALS,
                    pos,
                    Some(output),
                )
                .expect("the output face offers chemicals");
            assert!(
                level
                    .capability(
                        &mut host,
                        &mekanism_capabilities::CHEMICALS,
                        pos,
                        Some(none)
                    )
                    .is_none(),
                "a cleared face offers nothing"
            );
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    input_handler
                        .insert(host, tx, &hydrogen, 5)
                        .expect("the input face takes it"),
                    5
                );
                assert_eq!(
                    output_handler
                        .insert(host, tx, &hydrogen, 5)
                        .expect("the output face refuses insertion"),
                    0
                );
                assert_eq!(
                    output_handler
                        .extract(host, tx, &hydrogen, 3)
                        .expect("the output face gives it"),
                    3
                );
                Ok(())
            })
            .expect("the transaction commits");
            assert_eq!(tank.amount_as_long(), 2);
            // Rotated: the front face is a different world side; the face set to NONE stays off.
            assert_ne!(input, RelativeSide::Front.direction(Direction::North));
            assert!(
                level
                    .capability(
                        &mut host,
                        &mekanism_capabilities::CHEMICALS,
                        pos,
                        Some(RelativeSide::Front.direction(Direction::North))
                    )
                    .is_none()
            );
        });
    }
}
