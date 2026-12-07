// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the reactor's four block entities do beyond the multiblock (`common/tile/fission`).
//!
//! Java's classes there are thin: a casing carries the reactor's sound and its screen numbers, a
//! port is a casing whose whole job is to say which of the reactor's tanks it exposes, the logic
//! adapter turns the reactor into a redstone signal, and the two assemblies are plain inner blocks.
//! The port keeps the same state machines, and leaves the capability holders, slots and menus to the
//! mod crate that owns the block entities.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityFissionReactorCasing` | [`FissionCasingTile`] |
//! | `TileEntityFissionReactorPort` | [`FissionPortTile`], [`crate::output::port_output`] |
//! | `TileEntityFissionReactorLogicAdapter` (its enums, status and redstone) | [`FissionLogicAdapterTile`], [`FissionReactorLogic`], [`RedstoneStatus`] |
//! | `TileEntityFissionFuelAssembly` / `TileEntityControlRodAssembly` | nothing: both are `TileEntityInternalMultiblock` with only a commented-out model-data hook |
//!
//! # The logic adapter's redstone
//!
//! An adapter answers a signal on the sides that leave the reactor (`getRedstoneLevel`), and it
//! re-tells its neighbours whenever that answer changes (`onUpdateServer`): the outside face and its
//! neighbours, or the whole block when the reactor is not formed. Both are host writes, so
//! [`FissionLogicAdapterTile::notify`] takes the host and the level and makes them.

use crate::blocks::FissionPortMode;
use crate::reactor::FissionReactorMultiblockData;
use mekanism_api::chemical::ChemicalTank;
use mekanism_api::heat::HeatHandler;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mekanism_api::{MekanismLang, serialization_constants as keys};
use mekanism_generators::lang::GeneratorsLang;
use mekanism_multiblock::data::MultiblockData;
use mekanism_tile::redstone::{RedstoneControl, RedstoneState, supported_or_next};
use mod_api::{
    BlockPos, BlockState, Compound, Direction, JavaString, LevelRef, NeighbourUpdate, ServerHost,
    Tag, Text,
};
use std::sync::Arc;

/// `TileEntityFissionReactorCasing.DEFAULT_HANDLE_SOUND`.
pub const DEFAULT_HANDLE_SOUND: bool = false;

/// A reactor casing (`TileEntityFissionReactorCasing`).
#[derive(Debug, Default)]
pub struct FissionCasingTile {
    /// Whether the client was told this casing carries the reactor's sound (`handleSound`).
    handle_sound: bool,
    /// Whether it was burning on the last tick (`prevBurning`).
    prev_burning: bool,
}

impl FissionCasingTile {
    /// A casing that carries no sound and is not burning.
    pub const fn new() -> Self {
        Self {
            handle_sound: DEFAULT_HANDLE_SOUND,
            prev_burning: false,
        }
    }

    /// Whether the client was told this casing carries the sound (`canPlaySound`'s flag).
    pub const fn handle_sound(&self) -> bool {
        self.handle_sound
    }

    /// Reads the client's update tag (`handleUpdateTag`'s `HANDLE_SOUND`).
    pub fn read_handle_sound(&mut self, handle_sound: bool) {
        self.handle_sound = handle_sound;
    }

    /// `getBoilEfficiency`: the reactor's efficiency rounded to three decimals, which is what the
    /// screen shows (`Math.round(value * 1_000) / 1_000`).
    pub fn boil_efficiency(&self, boil_efficiency: f64) -> f64 {
        (boil_efficiency * 1_000.0).round() / 1_000.0
    }

    /// `getDamageColor`: green under a quarter, then yellow, orange and dark red.
    pub fn damage_color(&self, reactor_damage: f64) -> EnumColor {
        let damage = reactor_damage / crate::math::MAX_DAMAGE;
        if damage < 0.25 {
            EnumColor::BrightGreen
        } else if damage < 0.5 {
            EnumColor::Yellow
        } else if damage < 0.75 {
            EnumColor::Orange
        } else {
            EnumColor::DarkRed
        }
    }

    /// `getTempColor`: green under 600 K, then yellow, orange, red and dark red past 1 600 K.
    pub fn temp_color(&self, temperature: f64) -> EnumColor {
        if temperature < 600.0 {
            EnumColor::BrightGreen
        } else if temperature < 1_000.0 {
            EnumColor::Yellow
        } else if temperature < 1_200.0 {
            EnumColor::Orange
        } else if temperature < 1_600.0 {
            EnumColor::Red
        } else {
            EnumColor::DarkRed
        }
    }

    /// `canPlaySound`: a formed, burning reactor whose sound this casing carries.
    pub fn can_play_sound(formed: bool, burning: bool, handle_sound: bool) -> bool {
        formed && burning && handle_sound
    }

    /// `onUpdateServer`: whether the burning flag changed, so an update packet is needed.
    pub fn tick(&mut self, formed: bool, handles_sound: bool, burning: bool) -> bool {
        let burning = formed && handles_sound && burning;
        if burning == self.prev_burning {
            return false;
        }
        self.prev_burning = burning;
        true
    }

    /// `writeReducedUpdatedTag`: whether this casing carries the sound, and the burn rate the screen
    /// shows.
    pub fn write_update_tag(
        &self,
        tag: &mut Compound,
        formed: bool,
        handles_sound: bool,
        last_burn_rate: f64,
    ) {
        tag.insert(
            JavaString::from(keys::HANDLE_SOUND),
            Tag::Byte(i8::from(formed && handles_sound)),
        );
        if formed {
            tag.insert(
                JavaString::from(keys::BURNING),
                Tag::Double(last_burn_rate.to_bits()),
            );
        }
    }

    /// `handleUpdateTag`'s `BURNING`: the burn rate a formed reactor's client shows.
    pub fn read_last_burn_rate(&self, tag: &Compound, formed: bool) -> Option<f64> {
        if !formed {
            return None;
        }
        match tag.get(&JavaString::from(keys::BURNING)) {
            Some(Tag::Double(bits)) => Some(f64::from_bits(*bits)),
            _ => Some(0.0),
        }
    }
}

/// A reactor port (`TileEntityFissionReactorPort`).
///
/// The mode is the block's `mode` state property, so the port's block entity reads it from the state
/// and writes it back; [`Self::set_mode`] answers whether the state must change.
#[derive(Debug, Default)]
pub struct FissionPortTile {
    mode: FissionPortMode,
}

impl FissionPortTile {
    /// A port in input mode, which is the property's default (`getDefaultState`).
    pub const fn new() -> Self {
        Self {
            mode: FissionPortMode::Input,
        }
    }

    /// A port in `mode`, as a loaded block state says.
    pub const fn with_mode(mode: FissionPortMode) -> Self {
        Self { mode }
    }

    /// The port's mode (`getMode`).
    pub const fn mode(&self) -> FissionPortMode {
        self.mode
    }

    /// Sets the mode (`setMode`). `true` means the block state must be updated and the port's
    /// capabilities invalidated (`invalidateCapabilitiesAll(portCapabilities)`).
    pub fn set_mode(&mut self, mode: FissionPortMode) -> bool {
        if self.mode == mode {
            return false;
        }
        self.mode = mode;
        true
    }

    /// The next mode (`incrementMode`).
    pub fn increment_mode(&mut self) -> bool {
        self.set_mode(self.mode.next())
    }

    /// The previous mode (`decrementMode`).
    pub fn decrement_mode(&mut self) -> bool {
        self.set_mode(self.mode.previous())
    }

    /// `onSneakRightClick`'s message: `BOILER_VALVE_MODE_CHANGE.translateColored(GRAY, mode)`.
    pub fn mode_change_message(&self) -> Text {
        MekanismLang::BoilerValveModeChange
            .translate_colored_args(EnumColor::Gray, &[TextArg::from(self.mode.text())])
    }

    /// `getInitialChemicalTanks`: the reactor's tanks for this mode (`getChemicalTanks(getMode())`).
    pub fn chemical_tanks(
        &self,
        reactor: &FissionReactorMultiblockData,
    ) -> Vec<Arc<dyn ChemicalTank>> {
        reactor.chemical_tanks(self.mode)
    }

    /// `getInitialFluidTanks`: the reactor's water through a valve, and nothing on any other mode.
    pub fn fluid_tanks(
        &self,
        reactor: &FissionReactorMultiblockData,
        pos: BlockPos,
        is_client: bool,
    ) -> Vec<Arc<dyn mekanism_api::fluid::FluidTank>> {
        // `getMultiblock().getValveFluidTanks(getBlockPos())`: the port is a valve of its structure.
        reactor
            .base()
            .valve_fluid_tanks(pos, true, is_client)
            .into_iter()
            .filter(|_| self.mode == FissionPortMode::Input)
            .collect()
    }

    /// `persists`: the reactor's chemicals and fluids are the multiblock's, not this block's.
    pub const fn persists_containers(&self) -> bool {
        false
    }

    /// `getRedstoneLevel`: the reactor's comparator level.
    pub fn redstone_level(reactor: &FissionReactorMultiblockData) -> i32 {
        reactor.redstone_level()
    }
}

/// A reactor logic adapter's mode (`TileEntityFissionReactorLogicAdapter.FissionReactorLogic`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FissionReactorLogic {
    /// `DISABLED`: the adapter does nothing.
    #[default]
    Disabled,
    /// `ACTIVATION`: the reactor runs while the adapter is powered.
    Activation,
    /// `TEMPERATURE`: outputs while the reactor is at a dangerous temperature.
    Temperature,
    /// `CRITICAL_WASTE_LEVEL`: outputs while the waste tank is past the configured ratio.
    CriticalWasteLevel,
    /// `DAMAGED`: outputs at 100 % damage.
    Damaged,
    /// `DEPLETED`: outputs while the fuel tank is empty.
    Depleted,
}

impl FissionReactorLogic {
    /// Every mode, in ordinal order (`VALUES`).
    pub const ALL: [Self; 6] = [
        Self::Disabled,
        Self::Activation,
        Self::Temperature,
        Self::CriticalWasteLevel,
        Self::Damaged,
        Self::Depleted,
    ];

    /// The mode's ordinal, which is its stream codec id (`ordinal`).
    pub const fn ordinal(self) -> usize {
        match self {
            Self::Disabled => 0,
            Self::Activation => 1,
            Self::Temperature => 2,
            Self::CriticalWasteLevel => 3,
            Self::Damaged => 4,
            Self::Depleted => 5,
        }
    }

    /// The mode from an ordinal, out of range becoming [`Self::Disabled`]
    /// (`ByIdMap.continuous(..., ZERO)`).
    pub fn from_ordinal(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Self::Disabled)
    }

    /// The mode's serialized name (`StringRepresentable.getSerializedName`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Activation => "activation",
            Self::Temperature => "temperature",
            Self::CriticalWasteLevel => "critical_waste_level",
            Self::Damaged => "damaged",
            Self::Depleted => "depleted",
        }
    }

    /// The mode a saved name names.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }

    /// The mode's name as the player sees it (`getTranslationKey` through `IHasEnumName...`).
    pub fn text(self) -> Text {
        self.entry().translate_colored(self.color())
    }

    /// The mode's name, without the colour the screen adds.
    pub const fn entry(self) -> GeneratorsLang {
        match self {
            Self::Disabled => GeneratorsLang::ReactorLogicDisabled,
            Self::Activation => GeneratorsLang::ReactorLogicActivation,
            Self::Temperature => GeneratorsLang::ReactorLogicTemperature,
            Self::CriticalWasteLevel => GeneratorsLang::ReactorLogicCriticalWasteLevel,
            Self::Damaged => GeneratorsLang::ReactorLogicDamaged,
            Self::Depleted => GeneratorsLang::ReactorLogicDepleted,
        }
    }

    /// The mode's tooltip (`getDescription`).
    pub fn description(self, excess_waste_ratio: f64) -> Text {
        match self {
            Self::Disabled => GeneratorsLang::DescriptionReactorDisabled.translate(),
            Self::Activation => GeneratorsLang::DescriptionReactorActivation.translate(),
            Self::Temperature => GeneratorsLang::DescriptionReactorTemperature.translate(),
            Self::CriticalWasteLevel => GeneratorsLang::DescriptionReactorCriticalWasteLevel
                .translate_args(
                    &[TextArg::from(mekanism_util::text::text_utils::get_percent(
                        excess_waste_ratio,
                    ))],
                ),
            Self::Damaged => GeneratorsLang::DescriptionReactorDamaged.translate(),
            Self::Depleted => GeneratorsLang::DescriptionReactorDepleted.translate(),
        }
    }

    /// The stripe colour (`getColor`).
    pub const fn color(self) -> EnumColor {
        match self {
            Self::Disabled => EnumColor::DarkGray,
            Self::Activation => EnumColor::Aqua,
            _ => EnumColor::Red,
        }
    }

    /// The item the mode's button draws (`getRenderStack`).
    pub const fn render_item(self) -> &'static str {
        match self {
            Self::Disabled => "minecraft:gunpowder",
            Self::Activation => "minecraft:flint_and_steel",
            _ => "minecraft:redstone",
        }
    }
}

/// What a logic adapter's redstone output is doing (`RedstoneStatus`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RedstoneStatus {
    /// The adapter is not outputting (`IDLE`).
    #[default]
    Idle,
    /// It is outputting (`OUTPUTTING`).
    Outputting,
    /// The reactor follows its power (`POWERED`).
    Powered,
}

impl RedstoneStatus {
    /// Every status, in ordinal order (`values()`).
    pub const ALL: [Self; 3] = [Self::Idle, Self::Outputting, Self::Powered];

    /// The status's serialized id (`ordinal`).
    pub const fn ordinal(self) -> usize {
        match self {
            Self::Idle => 0,
            Self::Outputting => 1,
            Self::Powered => 2,
        }
    }

    /// The status from an ordinal, out of range becoming [`Self::Idle`].
    pub fn from_ordinal(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Self::Idle)
    }

    /// The status's name as the screen shows it (`IHasEnumNameTranslationKey`).
    pub fn text(self) -> Text {
        match self {
            Self::Idle => MekanismLang::Idle.translate(),
            Self::Outputting => GeneratorsLang::ReactorLogicOutputting.translate(),
            Self::Powered => GeneratorsLang::ReactorLogicPowered.translate(),
        }
    }
}

/// A reactor logic adapter (`TileEntityFissionReactorLogicAdapter`).
#[derive(Debug)]
pub struct FissionLogicAdapterTile {
    /// The selected mode (`logicType`).
    logic: FissionReactorLogic,
    /// The status the client was last told (`prevStatus`).
    prev_status: RedstoneStatus,
    /// Redstone sensitivity mode (`controlType`), defaulting to `HIGH` because `DISABLED` is not
    /// supported (`TileEntityFissionReactorLogicAdapter.java:152-155`, `TileEntityMekanism.java:1094`).
    control_type: RedstoneControl,
    /// Current incoming neighbour redstone power (`redstone`).
    powered: bool,
}

impl Default for FissionLogicAdapterTile {
    fn default() -> Self {
        Self::new()
    }
}

impl FissionLogicAdapterTile {
    /// An adapter in [`FissionReactorLogic::Disabled`] with [`RedstoneControl::High`].
    pub const fn new() -> Self {
        Self {
            logic: FissionReactorLogic::Disabled,
            prev_status: RedstoneStatus::Idle,
            control_type: RedstoneControl::High,
            powered: false,
        }
    }

    /// The selected mode (`getMode`).
    pub const fn logic(&self) -> FissionReactorLogic {
        self.logic
    }

    /// Sets the mode (`setLogicTypeFromPacket`), answering whether it changed so the tile saves.
    pub fn set_logic(&mut self, logic: FissionReactorLogic) -> bool {
        if self.logic == logic {
            return false;
        }
        self.logic = logic;
        true
    }

    /// `supportsMode` (`TileEntityFissionReactorLogicAdapter.java:152-155`, `ITileRedstone.java:13`):
    /// refuses both `DISABLED` and `PULSE`, accepting only `HIGH` and `LOW`.
    pub const fn supports_mode(mode: RedstoneControl) -> bool {
        matches!(mode, RedstoneControl::High | RedstoneControl::Low)
    }

    /// The adapter's redstone control mode (`getControlType`).
    pub const fn control_type(&self) -> RedstoneControl {
        self.control_type
    }

    /// Updates `control_type`, normalizing unsupported modes through `supported_or_next`
    /// (`TileEntityMekanism.java:1094-1098`). Returns `true` when it changed.
    pub fn set_control_type(&mut self, mode: RedstoneControl) -> bool {
        let next = supported_or_next(mode, Self::supports_mode);
        if next == self.control_type {
            return false;
        }
        self.control_type = next;
        true
    }

    /// Whether the adapter is currently receiving a redstone signal (`isPowered`).
    pub const fn is_powered(&self) -> bool {
        self.powered
    }

    /// Updates the incoming redstone power, returning `true` when it changed so the caller can
    /// run [`Self::on_power_change`].
    pub fn update_power(&mut self, powered: bool) -> bool {
        if self.powered == powered {
            return false;
        }
        self.powered = powered;
        true
    }

    /// Whether the adapter's own redstone sensitivity allows activation (`canFunction`).
    pub const fn can_function_state(&self) -> bool {
        match self.control_type {
            RedstoneControl::High => self.powered,
            RedstoneControl::Low => !self.powered,
            RedstoneControl::Disabled | RedstoneControl::Pulse => true,
        }
    }

    /// Applies an incoming power change to a formed reactor in `Activation` mode
    /// (`TileEntityFissionReactorLogicAdapter.java:159-169`).
    pub fn on_power_change(&self, reactor: &mut FissionReactorMultiblockData) {
        apply_power_change(reactor, self.logic, self.can_function_state());
    }

    /// The status the client was last told (`getStatusClient`).
    pub const fn prev_status(&self) -> RedstoneStatus {
        self.prev_status
    }

    /// `getStatusServer` (`TileEntityFissionReactorLogicAdapter.java:108-141`): what the adapter is
    /// doing, read live from the reactor's containers and heat capacitor.
    ///
    /// `excess_waste_ratio` is the config's `fissionExcessWasteRatio`, and `can_function` the
    /// tile's redstone answer (`canFunction()`).
    pub fn status_server(
        &self,
        host: &mut dyn ServerHost,
        reactor: &FissionReactorMultiblockData,
        excess_waste_ratio: f64,
        can_function: bool,
    ) -> RedstoneStatus {
        if !reactor.base().is_formed() {
            return RedstoneStatus::Idle;
        }
        match self.logic {
            FissionReactorLogic::Disabled => RedstoneStatus::Idle,
            FissionReactorLogic::Activation => {
                if can_function {
                    RedstoneStatus::Powered
                } else {
                    RedstoneStatus::Idle
                }
            }
            FissionReactorLogic::Temperature => {
                // `TileEntityFissionReactorLogicAdapter.java:118`: live capacitor temperature.
                if reactor.heat_capacitor.temperature(host) >= crate::math::MIN_DAMAGE_TEMPERATURE {
                    RedstoneStatus::Outputting
                } else {
                    RedstoneStatus::Idle
                }
            }
            FissionReactorLogic::CriticalWasteLevel => {
                let resource = reactor.waste_tank.resource();
                let capacity = reactor.waste_tank.capacity_as_long(host, resource.as_ref());
                let target =
                    mekanism_api::math::clamp_to_long(capacity as f64 * excess_waste_ratio);
                if reactor.waste_tank.amount_as_long() >= target {
                    RedstoneStatus::Outputting
                } else {
                    RedstoneStatus::Idle
                }
            }
            FissionReactorLogic::Damaged => {
                if reactor.reactor_damage >= crate::math::MAX_DAMAGE {
                    RedstoneStatus::Outputting
                } else {
                    RedstoneStatus::Idle
                }
            }
            FissionReactorLogic::Depleted => {
                if reactor.fuel_tank.is_empty() {
                    RedstoneStatus::Outputting
                } else {
                    RedstoneStatus::Idle
                }
            }
        }
    }

    /// `getRedstoneLevel(side)` using cached `prev_status`.
    pub fn redstone_level(&self, outside: bool) -> i32 {
        if outside && self.prev_status == RedstoneStatus::Outputting {
            15
        } else {
            0
        }
    }

    /// `getRedstoneLevel(side)` (`TileEntityFissionReactorLogicAdapter.java:93-102`): queries live
    /// server status directly, emitting 15 when `side` is `None` or leaves the formed reactor's
    /// bounds and `status_server() == RedstoneStatus::Outputting`.
    pub fn redstone_level_live(
        &self,
        host: &mut dyn ServerHost,
        reactor: &FissionReactorMultiblockData,
        pos: BlockPos,
        side: Option<Direction>,
        excess_waste_ratio: f64,
        can_function: bool,
    ) -> i32 {
        if !reactor.base().is_formed() {
            return 0;
        }
        let outside = match side {
            None => true,
            Some(dir) => {
                let [dx, dy, dz] = dir.normal();
                reactor
                    .base()
                    .is_position_outside_bounds(pos.offset(dx, dy, dz))
            }
        };
        if outside
            && self.status_server(host, reactor, excess_waste_ratio, can_function)
                == RedstoneStatus::Outputting
        {
            15
        } else {
            0
        }
    }

    /// Computes `(signal_mask, powered_input)` matching `mekanism_generators::block_types::publish_adapter_signal`.
    pub fn signal_mask(
        &self,
        host: &mut dyn ServerHost,
        reactor: &FissionReactorMultiblockData,
        pos: BlockPos,
        excess_waste_ratio: f64,
        can_function: bool,
    ) -> (u8, bool) {
        let status = self.status_server(host, reactor, excess_waste_ratio, can_function);
        let powered_input = status == RedstoneStatus::Powered;
        let mut mask = 0u8;
        if status == RedstoneStatus::Outputting {
            mask = 1 << 6;
            for side in Direction::ALL {
                let [dx, dy, dz] = side.normal();
                if reactor
                    .base()
                    .is_position_outside_bounds(pos.offset(dx, dy, dz))
                {
                    mask |= 1 << (side as u8);
                }
            }
        }
        (mask, powered_input)
    }

    /// `onUpdateServer`'s bookkeeping: whether the status changed, so the update packet and the
    /// neighbour notification both happen.
    pub fn tick(&mut self, status: RedstoneStatus) -> bool {
        if status == self.prev_status {
            return false;
        }
        self.prev_status = status;
        true
    }

    /// Complete `TileEntityFissionReactorLogicAdapter.onUpdateServer` (`:61-79`): computes live
    /// status, notifies neighbours ONCE when status changes (updating `prev_status` only after
    /// notification succeeds), and returns `Ok(true)` if a notification was sent.
    #[allow(clippy::too_many_arguments)]
    pub fn on_update_server(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        state: BlockState,
        reactor: &FissionReactorMultiblockData,
        excess_waste_ratio: f64,
        can_function: bool,
    ) -> Result<bool, mod_api::LevelWriteError> {
        let status = self.status_server(host, reactor, excess_waste_ratio, can_function);
        if status == self.prev_status {
            return Ok(false);
        }
        let outside_side = if reactor.base().is_formed() {
            reactor.base().get_outside_side(pos)
        } else {
            None
        };
        self.notify(host, level, pos, state, outside_side)?;
        self.prev_status = status;
        Ok(true)
    }

    /// `onUpdateServer`'s neighbour notification (`TileEntityFissionReactorLogicAdapter.java:66-75`).
    ///
    /// `outside_side` is `multiblock.getOutsideSide(worldPosition)`: with one, that neighbour hears
    /// the block changed and then the neighbours of that one, except back towards the adapter. With
    /// none (an unformed reactor) every neighbour hears it.
    pub fn notify(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        state: BlockState,
        outside_side: Option<Direction>,
    ) -> Result<(), mod_api::LevelWriteError> {
        let [px, py, pz] = [pos.x, pos.y, pos.z];
        match outside_side {
            None => {
                level.update_neighbors(host, [px, py, pz], state, NeighbourUpdate::Neighbours)?;
            }
            Some(side) => {
                let [dx, dy, dz] = side.normal();
                let to_update = [px + dx, py + dy, pz + dz];
                level.neighbor_changed(host, to_update, state)?;
                level.update_neighbors(
                    host,
                    to_update,
                    state,
                    NeighbourUpdate::NeighboursExcept(side.opposite()),
                )?;
            }
        }
        Ok(())
    }

    /// `writeSustainedData` (`TileEntityFissionReactorLogicAdapter.java:178-181`,
    /// `TileEntityMekanism.java:797-800`): writes `logic_type` and `control_type`.
    pub fn write_sustained_data(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(keys::LOGIC_TYPE),
            Tag::String(JavaString::from(self.logic.name())),
        );
        tag.insert(
            JavaString::from(keys::CONTROL_TYPE),
            Tag::String(JavaString::from(self.control_type.serialized_name())),
        );
    }

    /// `readSustainedData` (`TileEntityFissionReactorLogicAdapter.java:172-175`,
    /// `TileEntityMekanism.java:807-810`): restores `logic_type` and normalizes `control_type`.
    pub fn read_sustained_data(&mut self, tag: &Compound) {
        self.logic = match tag.get(&JavaString::from(keys::LOGIC_TYPE)) {
            Some(Tag::String(raw)) => {
                FissionReactorLogic::from_name(&raw.to_string_lossy()).unwrap_or_default()
            }
            _ => FissionReactorLogic::Disabled,
        };
        let raw_control = match tag.get(&JavaString::from(keys::CONTROL_TYPE)) {
            Some(Tag::String(raw)) => {
                RedstoneControl::by_name(&raw.to_string_lossy()).unwrap_or_default()
            }
            _ => RedstoneControl::Disabled,
        };
        self.control_type = supported_or_next(raw_control, Self::supports_mode);
    }

    /// Saves full block-entity state (`writeSustainedData` + `redstone` power flag,
    /// `TileEntityMekanism.java:789-800`).
    pub fn save_additional(&self, tag: &mut Compound) {
        self.write_sustained_data(tag);
        tag.insert(
            JavaString::from(keys::REDSTONE),
            Tag::Byte(i8::from(self.powered)),
        );
    }

    /// Restores full block-entity state on chunk load / server restart (`readSustainedData` +
    /// `redstone` power flag, leaving `prev_status = Idle` so the first server tick reconciles
    /// neighbour signals).
    pub fn load_additional(&mut self, tag: &Compound) {
        self.read_sustained_data(tag);
        self.powered = match tag.get(&JavaString::from(keys::REDSTONE)) {
            Some(Tag::Byte(v)) => *v != 0,
            _ => false,
        };
        self.prev_status = RedstoneStatus::Idle;
    }
}

/// `IReactorLogic`'s "the reactor follows the adapter": a redstone-powered reactor turns on and off
/// with its signal (`onPowerChange`).
pub fn apply_power_change(
    reactor: &mut FissionReactorMultiblockData,
    logic: FissionReactorLogic,
    can_function: bool,
) {
    if logic == FissionReactorLogic::Activation && reactor.base().is_formed() {
        reactor.set_active(can_function);
    }
}

/// `canFunction()` of a tile whose redstone mode is the adapter's: the redstone state's answer,
/// for a tile that supports redstone.
pub fn can_function(redstone: &RedstoneState) -> bool {
    redstone.is_redstone_activated(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::{ChemicalResource, ids as chemical_ids};
    use mekanism_api::heat::{AMBIENT_TEMP, HeatCapacitor};
    use mekanism_generators::GeneratorsConfig;
    use mekanism_helpers::math::voxel::VoxelCuboid;
    use mekanism_multiblock::valve::Valves;
    use mod_api::testing::{FakeBlockUpdate, FakeHost};

    fn formed_reactor() -> FissionReactorMultiblockData {
        let mut reactor = FissionReactorMultiblockData::new(
            AMBIENT_TEMP,
            Arc::new(GeneratorsConfig::default()),
            None,
        );
        reactor.set_assemblies(1);
        reactor.set_surface_area(6);
        reactor.set_volume(27);
        reactor.base_mut().set_shape(Some(VoxelCuboid::new(
            BlockPos::new(0, 0, 0),
            BlockPos::new(2, 2, 2),
        )));
        let locations = (0..3)
            .flat_map(|x| (0..3).flat_map(move |y| (0..3).map(move |z| BlockPos::new(x, y, z))))
            .collect();
        reactor
            .base_mut()
            .adopt(locations, Default::default(), Valves::new());
        reactor.base_mut().set_formed_force(true);
        reactor.on_created();
        reactor
    }

    /// `TileEntityFissionReactorLogicAdapter.java:61-101,108-181`:
    /// - Temperature/CriticalWasteLevel/Damaged/Depleted/Activation/Disabled modes match Java.
    /// - Output change notifies the outside neighbour ONCE (`NeighborChanged` +
    ///   `NeighborsUpdated(NeighboursExcept(opposite))`), steady-state ticks emit ZERO updates.
    /// - Mode, control type, and power survive restart via `save_additional`/`load_additional`,
    ///   `redstone_level_live` answers 15 on the outside face immediately after reload, and the
    ///   first post-restart tick reconciles once and stays silent thereafter.
    #[test]
    fn logic_adapter_output_changes_notify_once_and_survive_restart() {
        let mut host = FakeHost::new();
        let level = host.level.level();
        // Adapter sits in the center of the North wall of the 0..=2 cuboid -> outside is North.
        let adapter_pos = BlockPos::new(1, 1, 0);
        let outside_pos = [1, 1, -1];
        host.level.set_block(
            [adapter_pos.x, adapter_pos.y, adapter_pos.z],
            "mekanismgenerators:fission_reactor_logic_adapter",
        );
        host.level.set_block(outside_pos, "minecraft:redstone_wire");
        let state = mod_api::__private::block_state_from_ordinal(
            mod_api::__private::parts_installation::block_key(7),
            0,
        );
        let ratio = GeneratorsConfig::default().fission_excess_waste_ratio.get();

        let mut reactor = formed_reactor();
        let mut adapter = FissionLogicAdapterTile::new();
        // `supportsMode` refuses both `DISABLED` and `PULSE` (`:154` + `ITileRedstone.java:13`).
        assert!(!FissionLogicAdapterTile::supports_mode(
            RedstoneControl::Disabled
        ));
        assert!(!FissionLogicAdapterTile::supports_mode(
            RedstoneControl::Pulse
        ));
        assert!(FissionLogicAdapterTile::supports_mode(
            RedstoneControl::High
        ));
        assert!(FissionLogicAdapterTile::supports_mode(RedstoneControl::Low));
        assert_eq!(adapter.control_type(), RedstoneControl::High);

        assert!(adapter.set_logic(FissionReactorLogic::Temperature));
        assert!(adapter.set_control_type(RedstoneControl::Low));
        assert!(!adapter.set_control_type(RedstoneControl::Low));
        // Below 1 200 K -> Idle, no notification, signal 0.
        assert!(
            !adapter
                .on_update_server(&mut host, level, adapter_pos, state, &reactor, ratio, true)
                .unwrap()
        );
        assert!(host.block_updates.is_empty());
        assert_eq!(
            adapter.redstone_level_live(
                &mut host,
                &reactor,
                adapter_pos,
                Some(Direction::North),
                ratio,
                true
            ),
            0
        );

        // Heat live capacitor to 1 200 K (`MIN_DAMAGE_TEMPERATURE`): even without updating
        // `reactor.temperature()`, `status_server` reads the live heat capacitor (`:118`).
        let cap = reactor.heat_capacitor.heat_capacity(&mut host);
        reactor
            .heat_capacitor
            .set_heat(cap * 1_200.0, None)
            .unwrap();
        assert_eq!(
            adapter.redstone_level_live(
                &mut host,
                &reactor,
                adapter_pos,
                Some(Direction::North),
                ratio,
                true
            ),
            15
        );
        assert_eq!(
            adapter.redstone_level_live(
                &mut host,
                &reactor,
                adapter_pos,
                Some(Direction::South),
                ratio,
                true
            ),
            0,
            "inside face never emits redstone"
        );

        // Tick 1 at >= 1 200 K: notifies outside neighbour ONCE.
        assert!(
            adapter
                .on_update_server(&mut host, level, adapter_pos, state, &reactor, ratio, true)
                .unwrap()
        );
        assert_eq!(
            host.block_updates,
            vec![
                FakeBlockUpdate::NeighborChanged {
                    level,
                    pos: outside_pos,
                    source: state,
                },
                FakeBlockUpdate::NeighborsUpdated {
                    level,
                    pos: outside_pos,
                    source: state,
                    update: NeighbourUpdate::NeighboursExcept(Direction::South),
                },
            ]
        );

        // Tick 2 & Tick 3 while still >= 1 200 K: ZERO additional notifications.
        host.block_updates.clear();
        assert!(
            !adapter
                .on_update_server(&mut host, level, adapter_pos, state, &reactor, ratio, true)
                .unwrap()
        );
        assert!(
            !adapter
                .on_update_server(&mut host, level, adapter_pos, state, &reactor, ratio, true)
                .unwrap()
        );
        assert!(host.block_updates.is_empty());

        // Simulate restart: save to NBT, drop tile, reload into fresh `FissionLogicAdapterTile`.
        let mut saved = Compound::new();
        adapter.save_additional(&mut saved);
        let mut restarted = FissionLogicAdapterTile::new();
        restarted.load_additional(&saved);
        assert_eq!(restarted.logic(), FissionReactorLogic::Temperature);
        assert_eq!(restarted.control_type(), RedstoneControl::Low);
        assert_eq!(restarted.prev_status(), RedstoneStatus::Idle);
        // Live redstone signal survives immediately on reload before the first tick.
        assert_eq!(
            restarted.redstone_level_live(
                &mut host,
                &reactor,
                adapter_pos,
                Some(Direction::North),
                ratio,
                true
            ),
            15
        );
        // First post-restart tick reconciles once, second tick stays silent.
        assert!(
            restarted
                .on_update_server(&mut host, level, adapter_pos, state, &reactor, ratio, true)
                .unwrap()
        );
        assert_eq!(host.block_updates.len(), 2);
        host.block_updates.clear();
        assert!(
            !restarted
                .on_update_server(&mut host, level, adapter_pos, state, &reactor, ratio, true)
                .unwrap()
        );
        assert!(host.block_updates.is_empty());

        // Cooling below 1 200 K transitions Outputting -> Idle and notifies ONCE.
        reactor.heat_capacitor.set_heat(cap * 600.0, None).unwrap();
        assert!(
            restarted
                .on_update_server(&mut host, level, adapter_pos, state, &reactor, ratio, true)
                .unwrap()
        );
        assert_eq!(host.block_updates.len(), 2);
        host.block_updates.clear();
        assert!(
            !restarted
                .on_update_server(&mut host, level, adapter_pos, state, &reactor, ratio, true)
                .unwrap()
        );
        assert!(host.block_updates.is_empty());

        // Unformed reactor notifies all neighbours at `adapter_pos` (`:68-70`).
        restarted.set_logic(FissionReactorLogic::Depleted);
        assert!(
            restarted
                .on_update_server(&mut host, level, adapter_pos, state, &reactor, ratio, true)
                .unwrap()
        );
        host.block_updates.clear();
        reactor.base_mut().set_formed_force(false);
        assert!(
            restarted
                .on_update_server(&mut host, level, adapter_pos, state, &reactor, ratio, true)
                .unwrap()
        );
        assert_eq!(
            host.block_updates,
            vec![FakeBlockUpdate::NeighborsUpdated {
                level,
                pos: [1, 1, 0],
                source: state,
                update: NeighbourUpdate::Neighbours,
            }]
        );
    }

    /// `TileEntityFissionReactorLogicAdapter.java:122-127,159-169`:
    /// `CriticalWasteLevel` triggers at `floor(8_000 * 0.9) = 7_200 mB` (idle at 7_199), and
    /// `Activation` mode drives `reactor.set_active` on power change.
    #[test]
    fn critical_waste_threshold_and_activation_power_change_match_java() {
        let mut host = FakeHost::new();
        let ratio = GeneratorsConfig::default().fission_excess_waste_ratio.get();
        let mut reactor = formed_reactor();
        let waste = ChemicalResource::parse(chemical_ids::NUCLEAR_WASTE).unwrap();

        let mut adapter = FissionLogicAdapterTile::new();
        adapter.set_logic(FissionReactorLogic::CriticalWasteLevel);
        reactor
            .waste_tank
            .set_contents_parts(Some(waste.clone()), 7_199, None)
            .unwrap();
        assert_eq!(
            adapter.status_server(&mut host, &reactor, ratio, false),
            RedstoneStatus::Idle
        );
        reactor
            .waste_tank
            .set_contents_parts(Some(waste), 7_200, None)
            .unwrap();
        assert_eq!(
            adapter.status_server(&mut host, &reactor, ratio, false),
            RedstoneStatus::Outputting
        );

        // Activation mode (`High` control type): unpowered -> off, powered -> on.
        adapter.set_logic(FissionReactorLogic::Activation);
        assert!(adapter.update_power(true));
        assert!(!adapter.update_power(true));
        adapter.on_power_change(&mut reactor);
        assert!(reactor.is_active());
        assert_eq!(
            adapter.status_server(&mut host, &reactor, ratio, adapter.can_function_state()),
            RedstoneStatus::Powered
        );
        assert!(adapter.update_power(false));
        adapter.on_power_change(&mut reactor);
        assert!(!reactor.is_active());
        assert_eq!(
            adapter.status_server(&mut host, &reactor, ratio, adapter.can_function_state()),
            RedstoneStatus::Idle
        );
    }
}
