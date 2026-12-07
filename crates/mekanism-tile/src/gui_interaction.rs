// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiInteraction.consume` (`common/network/to_server/PacketGuiInteract`): what a tile does with
//! the ordinal a GUI payload carried.
//!
//! Java's handler is one `if (tile instanceof X) x.doThing()` chain per arm, in the tile class'
//! own package, so the packet can name any tile of the mod. The port keeps the payload in
//! `mekanism-network` and the tiles in the machine crates above it, so the chain becomes this
//! trait: a tile answers the ordinals it owns with [`InteractionOutcome::Handled`] and the rest
//! with [`InteractionOutcome::Ignored`], which is Java's failed `instanceof`.
//!
//! # Which ordinal is which arm
//!
//! The numbers are the wire enum's (`mekanism_network::to_server::gui::GuiInteraction`), whose
//! ordinals are `PacketGuiInteract.GuiInteraction`'s declaration order. [`ordinal`] names the
//! ones the base tile and its components answer; a machine that adds an arm matches on its own
//! number there.
//!
//! # Reaching the tile
//!
//! The payload arrives with a [`BlockEntityRef`], and Java's handler reaches the tile through
//! `level.getBlockEntity(pos)` because a tile is a Java object. The port has no part-by-position
//! read (`crates/mekanism-tile/PORTING.md` §C4.3 records the same for the chunk loader's
//! validator), so the tile installs its handler in [`install`] when its block entity loads and
//! removes it in [`remove`] when it unloads: the registry is keyed by the [`BlockEntityRef`],
//! whose generation makes a stale handle miss rather than reach a replacement.
//!
//! # `&self`, not `&mut self`
//!
//! `TileEntityMekanism`'s state is shared behind handles (package C4's components, [`SharedState`],
//! the journaling containers), so a handler never needs to be alone to change the tile. Taking
//! `&self` lets [`dispatch`] clone the handler out of the registry and call it after the
//! registry's lock is released, which is what keeps a handler that installs another one from
//! deadlocking on a non-reentrant `Mutex`.

use crate::component::config::TileComponentConfig;
use crate::component::ejector::TileComponentEjector;
use crate::component::frequency::TileComponentFrequency;
use crate::component::host::ComponentHost;
use crate::facts::TileFacts;
use crate::redstone::default_supports_mode;
use crate::state::SharedState;
use mekanism_api::incremental_enum::IncrementalEnum;
use mod_api::{BlockEntityRef, ItemStack, ServerHost};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

/// The wire ordinals the base tile, package C4's components and the machines' own classes answer
/// (`PacketGuiInteract.GuiInteraction`).
///
/// The whole enum is `mekanism-network`'s; these are the arms a `TileEntityMekanism` itself owns
/// ([`TileInteraction`]) and the ones its subclasses override ([`GuiArms`]), with the Java constant
/// each number is.
pub mod ordinal {
    /// `AUTO_SORT_BUTTON(8)`: `TileEntityFactory.toggleSorting()`.
    pub const AUTO_SORT_BUTTON: u16 = 8;
    /// `DUMP_BUTTON(11)`: `IHasDumpButton.dump()`.
    pub const DUMP_BUTTON: u16 = 11;
    /// `GAS_MODE_BUTTON(12)`: `IHasGasMode.nextMode(extra)`, the tank's index in `extra`.
    pub const GAS_MODE_BUTTON: u16 = 12;
    /// `AUTO_EJECT_BUTTON(13)`: `TileEntityDigitalMiner.toggleAutoEject()`.
    pub const AUTO_EJECT_BUTTON: u16 = 13;
    /// `AUTO_PULL_BUTTON(14)`: `TileEntityDigitalMiner.toggleAutoPull()`.
    pub const AUTO_PULL_BUTTON: u16 = 14;
    /// `INVERSE_BUTTON(15)`: `TileEntityDigitalMiner.toggleInverse()`.
    pub const INVERSE_BUTTON: u16 = 15;
    /// `INVERSE_REQUIRES_REPLACEMENT_BUTTON(16)`: `TileEntityDigitalMiner.toggleInverseRequiresReplacement()`.
    pub const INVERSE_REQUIRES_REPLACEMENT_BUTTON: u16 = 16;
    /// `RESET_BUTTON(17)`: `TileEntityDigitalMiner.reset()`.
    pub const RESET_BUTTON: u16 = 17;
    /// `SILK_TOUCH_BUTTON(18)`: `TileEntityDigitalMiner.toggleSilkTouch()`.
    pub const SILK_TOUCH_BUTTON: u16 = 18;
    /// `START_BUTTON(19)`: `TileEntityDigitalMiner.start()`.
    pub const START_BUTTON: u16 = 19;
    /// `STOP_BUTTON(20)`: `TileEntityDigitalMiner.stop()`.
    pub const STOP_BUTTON: u16 = 20;
    /// `SET_RADIUS(21)`: `TileEntityDigitalMiner.setRadiusFromPacket(extra)`.
    pub const SET_RADIUS: u16 = 21;
    /// `SET_MIN_Y(22)`: `TileEntityDigitalMiner.setMinYFromPacket(extra)`.
    pub const SET_MIN_Y: u16 = 22;
    /// `SET_MAX_Y(23)`: `TileEntityDigitalMiner.setMaxYFromPacket(extra)`.
    pub const SET_MAX_Y: u16 = 23;
    /// `NEXT_MODE(32)`: `IHasMode.nextMode()`.
    pub const NEXT_MODE: u16 = 32;
    /// `PREVIOUS_MODE(33)`: `IHasMode.previousMode()`.
    pub const PREVIOUS_MODE: u16 = 33;
    /// `NEXT_REDSTONE_CONTROL(34)`: `tile.setControlType(tile.getControlType().getNext(tile::supportsMode))`.
    pub const NEXT_REDSTONE_CONTROL: u16 = 34;
    /// `PREVIOUS_REDSTONE_CONTROL(35)`: the same stepping back.
    pub const PREVIOUS_REDSTONE_CONTROL: u16 = 35;
    /// `ENCODE_FORMULA(36)`: `TileEntityFormulaicAssemblicator.encodeFormula()`.
    pub const ENCODE_FORMULA: u16 = 36;
    /// `STOCK_CONTROL_BUTTON(37)`: `TileEntityFormulaicAssemblicator.toggleStockControl(level)`.
    pub const STOCK_CONTROL_BUTTON: u16 = 37;
    /// `CRAFT_SINGLE(38)`: `TileEntityFormulaicAssemblicator.craftSingle(level)`.
    pub const CRAFT_SINGLE: u16 = 38;
    /// `CRAFT_ALL(39)`: `TileEntityFormulaicAssemblicator.craftAll(level)`.
    pub const CRAFT_ALL: u16 = 39;
    /// `EMPTY_GRID(40)`: `TileEntityFormulaicAssemblicator.emptyGrid(level)`.
    pub const EMPTY_GRID: u16 = 40;
    /// `FILL_GRID(41)`: `TileEntityFormulaicAssemblicator.fillGrid(level)`.
    pub const FILL_GRID: u16 = 41;
    /// `STRICT_INPUT(42)`: `sideConfiguration.getEjector().setStrictInput(!hasStrictInput())`.
    pub const STRICT_INPUT: u16 = 42;
    /// `ENERGY_USAGE(51)`: `TileEntityResistiveHeater.setEnergyUsageFromPacket(extra)`.
    pub const ENERGY_USAGE: u16 = 51;
    /// `TOGGLE_CHUNKLOAD(52)`: `TileEntityDimensionalStabilizer.toggleChunkLoadingAt(extra / diameter, extra % diameter)`.
    pub const TOGGLE_CHUNKLOAD: u16 = 52;
    /// `ENABLE_RADIUS_CHUNKLOAD(53)`: `adjustChunkLoadingRadius(extra, true)`.
    pub const ENABLE_RADIUS_CHUNKLOAD: u16 = 53;
    /// `DISABLE_RADIUS_CHUNKLOAD(54)`: `adjustChunkLoadingRadius(extra, false)`.
    pub const DISABLE_RADIUS_CHUNKLOAD: u16 = 54;
}

/// What a tile did with one GUI interaction (`GuiInteraction.consume`'s `instanceof` result).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionOutcome {
    /// The tile owns the ordinal and ran its body.
    Handled,
    /// No part of the tile owns it (Java's chain of failed `instanceof`s), or nothing is
    /// installed for the tile at all.
    Ignored,
}

impl InteractionOutcome {
    /// Whether the tile ran the arm.
    pub const fn is_handled(self) -> bool {
        matches!(self, Self::Handled)
    }
}

/// The tile a GUI payload acts on: the arms it answers, and the components a side-configuration or
/// frequency payload reads (`ISideConfiguration`, `IFrequencyHandler`).
///
/// A machine implements this once over its part state, exactly as package E1's machines implement
/// [`TileTick`](crate::tick::TileTick); [`TileInteraction`] is the base implementation every
/// machine starts from.
pub trait GuiInteraction: Send + Sync {
    /// `interaction.consume(level, tile, player, extra)` for a tile arm: `interaction` is the wire
    /// enum's ordinal and `extra` its argument.
    fn consume(
        &self,
        _host: &mut dyn ServerHost,
        _interaction: u16,
        _extra: i32,
    ) -> InteractionOutcome {
        InteractionOutcome::Ignored
    }

    /// `itemInteraction.consume(tile, player, extraItem)` (`PacketTileGuiInteractItem`): the
    /// carried stack, if any, is the arm's argument.
    fn consume_item(
        &self,
        _host: &mut dyn ServerHost,
        _interaction: u16,
        _stack: Option<&ItemStack>,
    ) -> InteractionOutcome {
        InteractionOutcome::Ignored
    }

    /// The tile's side configuration (`ISideConfiguration.getConfig`), for the five
    /// side-configuration payloads.
    fn side_config(&self) -> Option<&TileComponentConfig> {
        None
    }

    /// The tile's ejector (`ISideConfiguration.getEjector`).
    fn ejector(&self) -> Option<&TileComponentEjector> {
        None
    }

    /// The tile's frequency component (`IFrequencyHandler`'s frequency handler), for
    /// `PacketSetTileFrequency`.
    fn frequency(&self) -> Option<&TileComponentFrequency> {
        None
    }

    /// `tile.markForSave`: the change a payload made is dirty. Java calls it from the payloads
    /// themselves (`PacketEjectConfiguration#handle`); a component's own setter marks what it
    /// changes.
    fn mark_for_save(&self) {}
}

/// The arms a machine's own class adds, which Java's subclasses of `TileEntityMekanism` override:
/// `IHasDumpButton`'s `DUMP_BUTTON`, `IHasMode`'s `NEXT_MODE`/`PREVIOUS_MODE`, the separator's gas
/// modes, the stabilizer's chunk grid, the miner's toggles and the factory's sorting toggle.
///
/// A machine crate implements this over its own value, and the core mod's handler
/// (`crates/mekanism/src/content/mod.rs`'s `MachineInteraction`) runs it **before** the base tile's
/// [`TileInteraction`], which is Java's subclass order. Taking `&mut self` is what the tile's own
/// class has: Java's arms write fields of the tile, while the base tile's arms reach components.
pub trait GuiArms: Send + Sync {
    /// `interaction.consume(level, tile, player, extra)` for an arm the machine's own class owns.
    /// [`InteractionOutcome::Ignored`] is Java's failed `instanceof`, which lets the base run.
    fn consume(
        &mut self,
        _host: &mut dyn ServerHost,
        _interaction: u16,
        _extra: i32,
    ) -> InteractionOutcome {
        InteractionOutcome::Ignored
    }

    /// `itemInteraction.consume(tile, player, extraItem)` (`PacketTileGuiInteractItem`) for an arm
    /// the machine's own class owns: the carried stack, when any, is the arm's argument
    /// (`TileEntityQIORedstoneAdapter.handleStackChange`, the miner's replacement item).
    fn consume_item(
        &mut self,
        _host: &mut dyn ServerHost,
        _interaction: u16,
        _stack: Option<&ItemStack>,
    ) -> InteractionOutcome {
        InteractionOutcome::Ignored
    }
}

/// The handlers of the tiles that are loaded, keyed by the block entity each one belongs to.
static HANDLERS: LazyLock<Mutex<HashMap<BlockEntityRef, Arc<dyn GuiInteraction>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn handlers() -> std::sync::MutexGuard<'static, HashMap<BlockEntityRef, Arc<dyn GuiInteraction>>> {
    HANDLERS.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Installs `handler` for `entity`, replacing one a reload left behind.
///
/// A tile calls this when its block entity loads (`BlockEntityScope`'s load hook) and [`remove`]
/// when it unloads or is removed, which is Java's lifetime for the tile object itself.
pub fn install(entity: BlockEntityRef, handler: Arc<dyn GuiInteraction>) {
    handlers().insert(entity, handler);
}

/// Forgets the handler of `entity` (`setRemoved`, or an unload). Returns it when one was there.
pub fn remove(entity: BlockEntityRef) -> Option<Arc<dyn GuiInteraction>> {
    handlers().remove(&entity)
}

/// The handler of `entity`, cloned so the caller holds no lock while it runs.
pub fn handler(entity: BlockEntityRef) -> Option<Arc<dyn GuiInteraction>> {
    handlers().get(&entity).map(Arc::clone)
}

/// Forgets every handler: a world unload, and the tests that share the table.
pub fn clear() {
    handlers().clear();
}

/// `PacketGuiInteract#handle`'s dispatch: the tile's arm for `interaction`.
///
/// A tile nobody installed, or one that does not own the ordinal, answers
/// [`InteractionOutcome::Ignored`]; the payload logs it, as Java's chain silently did.
pub fn dispatch(
    host: &mut dyn ServerHost,
    entity: BlockEntityRef,
    interaction: u16,
    extra: i32,
) -> InteractionOutcome {
    match handler(entity) {
        Some(tile) => tile.consume(host, interaction, extra),
        None => InteractionOutcome::Ignored,
    }
}

/// `PacketTileGuiInteractItem#handle`'s dispatch: the tile's item-carrying arm.
pub fn dispatch_item(
    host: &mut dyn ServerHost,
    entity: BlockEntityRef,
    interaction: u16,
    stack: Option<&ItemStack>,
) -> InteractionOutcome {
    match handler(entity) {
        Some(tile) => tile.consume_item(host, interaction, stack),
        None => InteractionOutcome::Ignored,
    }
}

/// `TileEntityMekanism`'s own half of [`GuiInteraction`]: the redstone-control arms and, through
/// its ejector, strict input.
///
/// A machine builds one over the state it already has (`ComponentHost`'s implementation, its
/// [`TileFacts`], its [`SharedState`] and its two configuration components) and installs it for
/// its block entity. A machine that adds arms implements [`GuiInteraction`] itself and delegates
/// the rest to this value, as `TileEntityMekanism`'s subclasses do.
pub struct TileInteraction {
    host: Arc<dyn ComponentHost>,
    facts: TileFacts,
    state: SharedState,
    side_config: Arc<TileComponentConfig>,
    ejector: Arc<TileComponentEjector>,
    frequency: Option<Arc<TileComponentFrequency>>,
    /// Whether the tile accepts `PULSE` (`ITileRedstone.supportsMode`), which the assemblicator
    /// overrides.
    supports_mode: fn(crate::redstone::RedstoneControl) -> bool,
}

impl TileInteraction {
    /// The base interaction of a machine with no frequency handler.
    pub fn new(
        host: Arc<dyn ComponentHost>,
        facts: TileFacts,
        state: SharedState,
        side_config: Arc<TileComponentConfig>,
        ejector: Arc<TileComponentEjector>,
    ) -> Self {
        Self {
            host,
            facts,
            state,
            side_config,
            ejector,
            frequency: None,
            supports_mode: default_supports_mode,
        }
    }

    /// The same, with the tile's frequency component (`IFrequencyHandler`).
    pub fn with_frequency(mut self, frequency: Arc<TileComponentFrequency>) -> Self {
        self.frequency = Some(frequency);
        self
    }

    /// The same, with a `supportsMode` other than `ITileRedstone`'s default.
    pub fn with_supports_mode(
        mut self,
        supports_mode: fn(crate::redstone::RedstoneControl) -> bool,
    ) -> Self {
        self.supports_mode = supports_mode;
        self
    }

    /// `setControlType(getControlType().getNext/Previous(this::supportsMode))`.
    ///
    /// `set_control_type` refuses a mode the tile cannot run and answers whether it changed, which
    /// is Java's `markForSave` trigger.
    fn step_redstone_control(&self, next: bool) -> InteractionOutcome {
        let supports_mode = self.supports_mode;
        let current = self.state.lock().redstone.control_type();
        let mode = if next {
            current.next_matching(supports_mode)
        } else {
            current.previous_matching(supports_mode)
        };
        let changed = self.state.lock().set_control_type(self.facts, mode);
        if changed {
            self.host.mark_for_save();
        }
        InteractionOutcome::Handled
    }

    /// `strictInput`: the ejector's toggle.
    fn toggle_strict_input(&self) -> InteractionOutcome {
        self.ejector.set_strict_input(!self.ejector.strict_input());
        InteractionOutcome::Handled
    }
}

impl GuiInteraction for TileInteraction {
    fn consume(
        &self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        _extra: i32,
    ) -> InteractionOutcome {
        match interaction {
            ordinal::NEXT_REDSTONE_CONTROL => self.step_redstone_control(true),
            ordinal::PREVIOUS_REDSTONE_CONTROL => self.step_redstone_control(false),
            ordinal::STRICT_INPUT => self.toggle_strict_input(),
            _ => InteractionOutcome::Ignored,
        }
    }

    fn side_config(&self) -> Option<&TileComponentConfig> {
        Some(&self.side_config)
    }

    fn ejector(&self) -> Option<&TileComponentEjector> {
        Some(&self.ejector)
    }

    fn frequency(&self) -> Option<&TileComponentFrequency> {
        self.frequency.as_deref()
    }

    fn mark_for_save(&self) {
        self.host.mark_for_save();
    }
}

impl GuiInteraction for TileComponentEjector {
    /// The ejector owns `STRICT_INPUT` (`ISideConfiguration.getEjector().setStrictInput`).
    fn consume(
        &self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        _extra: i32,
    ) -> InteractionOutcome {
        match interaction {
            ordinal::STRICT_INPUT => {
                self.set_strict_input(!self.strict_input());
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }

    fn ejector(&self) -> Option<&TileComponentEjector> {
        Some(self)
    }
}

#[cfg(test)]
mod tests;
