// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One transmitter block entity type's behaviour: `TileEntityTransmitter` and its five subclasses,
//! as a Part.
//!
//! Mekanism has one tile class per kind and tier (`MekanismTileEntityTypes.BASIC_UNIVERSAL_CABLE`,
//! …), each holding a `Transmitter` subclass and a capability resolver. The port keeps the
//! one-type-per-kind-and-tier shape — the type's id names both — so a Part instance knows what it is
//! without reading the block state, and one [`TransmitterTile`] per type is registered.
//!
//! # The three moments
//!
//! | Java | Port | What it does |
//! |---|---|---|
//! | `onAdded`/`clearRemoved` | `block_entity_on_load` | reads the saved state and joins the level's registry |
//! | `tickServer` | `block_entity_tick` | the connection pass, the pull loop, the level's networks |
//! | `saveAdditional` | `block_entity_save_additional` | writes the tile's state and its share |
//!
//! The tile's live state lives in [`LevelNets`](crate::networks::LevelNets), not in the Part: the
//! Part is a stateless dispatch that finds it by position. That is also why `block_entity_tick`
//! touches no NBT: reading the saved compound every tick would allocate six arrays and a boxed
//! resource per transmitter per tick.
//!
//! # Interaction
//!
//! Java's right-click rules are [`click`], a pure function of the click; the Part's `use_*` hooks are
//! only the plumbing that finds the tile and sends the message. The distinction Java draws between
//! `onRightClick` and `onSneakRightClick` has no direct port (the mod API does not tell a block
//! whether the player is sneaking, `docs/gaps/port-e6.md`), so the port splits it by what the hand
//! holds: the configurator takes the sneak path, an empty hand the plain one.

use mekanism_api::serialization_constants as keys;
use mekanism_api::text::EnumColor;
use mekanism_api::tier::BaseTier;
use mekanism_transmitters::acceptor::keys as cap_keys;
use mekanism_transmitters::{Kind, Mode};
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockEntityOnLoadEvent, BlockEntityPart,
    BlockEntityPartState, BlockEntitySaveAdditionalEvent, BlockEntitySideScope,
    BlockEntityTickEvent, BlockPart, JavaString, LevelHost, Registrar, ServerHost, Tag,
};

use crate::cell::{DiversionControl, TransmitterState};
use crate::kind::TransmitterType;
use crate::networks::with_level_networks;
use crate::shape::SIDES;
use crate::wire::{read_state, write_state};

/// One transmitter block entity type's Part: which kind and tier its block is.
///
/// The type's id is the block's (`mekanism:basic_universal_cable`), so [`TransmitterTile::from_type_id`] can
/// rebuild a Part from an id, and [`TransmitterTile::type_id`] answers it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransmitterTile {
    /// Its kind, which is its family and its size.
    pub kind: TransmitterType,
    /// Its tier, which resolves its numbers.
    pub tier: BaseTier,
}

impl TransmitterTile {
    /// Apply the reduced update tag to the client registry before rendering.
    pub fn receive_client_state(
        &self,
        level: mod_api::LevelRef,
        tile: mod_api::BlockEntityRef,
        tag: &mod_api::Compound,
    ) {
        let mut state = self.fresh_state();
        let save = read_state(tag, &mut state);
        mekanism_transmitters::client::update_tile(
            level,
            tile,
            save.network,
            state.family(),
            save.scale,
            save.resource,
        );
    }

    /// The Part for `kind` at `tier`.
    pub const fn new(kind: TransmitterType, tier: BaseTier) -> Self {
        Self { kind, tier }
    }

    /// The type id (`mekanism:basic_universal_cable`), which is also its block's id.
    pub fn type_id(&self) -> String {
        crate::block::id(self.kind, self.tier)
    }

    /// The Part a type id names, if it names a transmitter at all.
    pub fn from_type_id(id: &str) -> Option<Self> {
        let path = id.strip_prefix("mekanism:").unwrap_or(id);
        let (kind, tier) = crate::kind::parse_path(path)?;
        Some(Self::new(kind, tier))
    }

    /// A fresh tile state at `pos`'s tier.
    pub fn fresh_state(&self) -> TransmitterState {
        TransmitterState::new(self.kind, self.tier)
    }
}

/// What a click on a transmitter does (`Transmitter.onRightClick`,
/// `TileEntityTransmitter.onSneakRightClick`, `LogisticalTransporter.onConfigure`,
/// `DiversionTransporter.onRightClick`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// The configurator path: `onConfigure`, then the mode cycle on the clicked part.
    Configurator { side: usize },
    /// A plain right-click on the side (`onRightClick`).
    Plain { side: usize },
}

/// What the tile did, so the caller can send the message and mark the chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClickResult {
    /// The overlay message Mekanism sends, if any.
    pub message: Message,
    /// Whether the tile's saved state changed.
    pub changed: bool,
    /// Whether the connection pass has to run again (`refreshConnections`).
    pub refresh: bool,
}

/// The overlay message a click sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    /// `REDSTONE_SENSITIVITY`: the new sensitivity.
    RedstoneSensitivity(bool),
    /// `CONNECTION_TYPE`: the side's new mode.
    ConnectionType(Mode),
    /// `TOGGLE_COLOR`: the transporter's new colour.
    ToggleColour(Option<EnumColor>),
    /// `CURRENT_COLOR`: the transporter's colour, unchanged.
    CurrentColour(Option<EnumColor>),
    /// `TOGGLE_DIVERTER`: the side's new control.
    ToggledDiversion(DiversionControl),
    /// Nothing to say.
    None,
}

/// A click's effect on one transmitter's state: the state machine `onRightClick`/
/// `onSneakRightClick`/`onConfigure`/`updateMode` describe, without a level.
///
/// `side` is the part the click landed on, or the face it was on when it landed on the core
/// (`getSideLookingAt`'s fallback). `redstone_powered` is the block's current power, which a diversion
/// side's control needs.
pub fn click(state: &mut TransmitterState, click: Click, redstone_powered: bool) -> ClickResult {
    state.set_powered(redstone_powered);
    match click {
        Click::Configurator { side } => {
            // `onSneakRightClick`: `onConfigure` first (the transporter's colour), then the mode
            // cycle and its message.
            if state.kind == TransmitterType::DiversionTransporter {
                // `DiversionTransporter.onRightClick`: cycle the clicked side's control.
                let next = state.diversion(side).next();
                state.set_diversion(side, next);
                return ClickResult {
                    message: Message::ToggledDiversion(next),
                    changed: true,
                    refresh: true,
                };
            }
            let mut message = Message::None;
            if crate::kind::has_colour(state.kind) {
                // `LogisticalTransporter.onConfigure`: the colour cycles and the path cache drops.
                state.cycle_colour();
                message = Message::ToggleColour(state.colour);
            }
            let next = next_mode(state.mode(side));
            state.set_mode(side, next);
            ClickResult {
                message: if message == Message::None {
                    Message::ConnectionType(next)
                } else {
                    message
                },
                changed: true,
                refresh: true,
            }
        }
        Click::Plain { .. } => {
            if !crate::kind::handles_redstone(state.kind) {
                // `LogisticalTransporter.onRightClick`: report the colour, change nothing.
                if crate::kind::has_colour(state.kind) {
                    return ClickResult {
                        message: Message::CurrentColour(state.colour),
                        changed: false,
                        refresh: false,
                    };
                }
                return ClickResult {
                    message: Message::None,
                    changed: false,
                    refresh: false,
                };
            }
            let on = state.toggle_redstone();
            ClickResult {
                message: Message::RedstoneSensitivity(on),
                changed: true,
                refresh: true,
            }
        }
    }
}

/// `ConnectionType.getNext`: NORMAL → PUSH → PULL → NONE → NORMAL.
pub const fn next_mode(mode: Mode) -> Mode {
    match mode {
        Mode::Normal => Mode::Push,
        Mode::Push => Mode::Pull,
        Mode::Pull => Mode::None,
        Mode::None => Mode::Normal,
    }
}

/// `ConnectionType.getPrevious`.
pub const fn previous_mode(mode: Mode) -> Mode {
    match mode {
        Mode::Normal => Mode::None,
        Mode::Push => Mode::Normal,
        Mode::Pull => Mode::Push,
        Mode::None => Mode::Pull,
    }
}

/// The side a hit face names (`Direction.from3DDataValue`/`getFace`), for a click that landed on the
/// core.
pub fn face_side(face: [i32; 3]) -> Option<usize> {
    (0..SIDES).find(|side| mekanism_transmitters::kind::DIRECTIONS[*side].normal() == face)
}

/// The tier a block's item declares, for a save that has no tier of its own.
pub const fn tier_of(state: &TransmitterState) -> BaseTier {
    state.tier
}

/// Why a server tick could not find its tile, for the one log line a broken registration deserves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// No level entry: the tile never joined.
    NotJoined,
    /// The level was unloaded.
    NoLevel,
}

/// The dispatch a transmitter's server tick runs, with the world-facing parts passed in so a test
/// can drive it: `TileEntityTransmitter.onUpdateServer`. Answers whether a transporter wrote
/// anything it had in flight (`markForSave`'s condition).
pub fn server_tick(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    pos: [i32; 3],
) -> Option<bool> {
    with_level_networks(level, |nets| nets.tick_tile(host, pos))
}

/// Registers one transmitter block entity type and its Part, answering whether the type was declared.
///
/// The caller declares the block itself (`Hooks::blocks`, using [`crate::block::declare`]) and passes
/// its id here; the type takes the same id, as `IHasTileEntity`'s one-type-per-block rule gives.
pub fn register(
    r: &mut dyn Registrar,
    tile: TransmitterTile,
) -> Option<mod_api::BlockEntityTypeKey> {
    let id = tile.type_id();
    let key = r.block_entity_type(&id).blocks(&[&id]).build();
    const SIGNAL: &str = "mekanism:transmitter_neighbor_change";
    let signal = match r.attachment_key(SIGNAL) {
        Ok(key) => key,
        Err(mod_api::AttachmentError::Undeclared { .. }) => match r
            .register_attachment_type(AttachmentDescriptor::new(SIGNAL, NeighborChange::default))
        {
            Ok(key) => key,
            Err(error) => {
                log::warn!("transmitter {id}: could not declare neighbour state: {error}");
                return None;
            }
        },
        Err(error) => {
            log::warn!("transmitter {id}: could not resolve neighbour state: {error:?}");
            return None;
        }
    };
    let part = TransmitterPart { tile, signal };
    // Sunrise attaches the type's Part to each member block, including neighbor_changed.
    match r.block_entity_part_with_state(&key, part) {
        Ok(()) => {
            register_capabilities(r, tile, &key);
            Some(key)
        }
        Err(error) => {
            log::warn!("transmitter {id}: could not attach its block entity part: {error:?}");
            None
        }
    }
}

/// Attaches the block entity capability provider for each non-item transmitter family
/// (`TileEntityUniversalCable.java:31-53`, `TileEntityResourceTransmitter.java:38-59`,
/// `TileEntityThermodynamicConductor.java:21-31`).
fn register_capabilities(
    r: &mut dyn Registrar,
    tile: TransmitterTile,
    key: &mod_api::BlockEntityTypeKey,
) {
    match crate::kind::family(tile.kind) {
        Kind::Energy => {
            r.block_entity_capability_before_game(
                cap_keys::ENERGY_KEY,
                key,
                |_level, at, _state, entity, offer| {
                    crate::networks::offer_energy(at.level, at.pos, entity, at.side, offer);
                },
            );
        }
        Kind::Fluid => {
            r.block_entity_capability_before_game(
                cap_keys::FLUID_KEY,
                key,
                |_level, at, _state, entity, offer| {
                    crate::networks::offer_fluid(at.level, at.pos, entity, at.side, offer);
                },
            );
        }
        Kind::Chemical => {
            r.block_entity_capability_before_game(
                cap_keys::CHEMICAL_KEY,
                key,
                |_level, at, _state, entity, offer| {
                    crate::networks::offer_chemical(at.level, at.pos, entity, at.side, offer);
                },
            );
        }
        Kind::Heat => {
            r.block_entity_capability_before_game(
                cap_keys::HEAT_KEY,
                key,
                |_level, at, _state, entity, offer| {
                    crate::networks::offer_heat(at.level, at.pos, entity, at.side, offer);
                },
            );
        }
        Kind::Item => {}
    }
}

/// Every transmitter block entity type, in registry order: the five tiered kinds at four tiers, then
/// the two special transporters (`MekanismBlocks`' own order).
pub fn all_types() -> Vec<TransmitterTile> {
    let mut all = Vec::new();
    for tier in [
        BaseTier::Basic,
        BaseTier::Advanced,
        BaseTier::Elite,
        BaseTier::Ultimate,
    ] {
        for kind in crate::kind::TIERED_KINDS {
            all.push(TransmitterTile::new(kind, tier));
        }
    }
    all.push(TransmitterTile::new(
        TransmitterType::RestrictiveTransporter,
        BaseTier::Basic,
    ));
    all.push(TransmitterTile::new(
        TransmitterType::DiversionTransporter,
        BaseTier::Basic,
    ));
    all
}

#[derive(Clone, Default)]
struct NeighborChange {
    revision: u64,
    powered: bool,
}

struct TransmitterPart {
    tile: TransmitterTile,
    signal: AttachmentKey<NeighborChange>,
}

impl BlockEntityPartState for TransmitterPart {
    type Data = NeighborChange;

    fn state_key(&self) -> &AttachmentKey<NeighborChange> {
        &self.signal
    }
}

#[mod_api::sunrise_part]
impl BlockPart for TransmitterPart {
    fn neighbor_changed(
        &self,
        level: &mut dyn mod_api::LevelWriteHost,
        event: &mut mod_api::NeighborChangedEvent,
    ) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        if let (Some(entity), Some(powered)) =
            (level.block_entity(pos), level.has_neighbor_signal(pos))
            && let Err(error) = self.edit_state_in(level, entity, |change| {
                change.powered = powered;
                change.revision = change.revision.wrapping_add(1);
            })
        {
            log::error!("Updating transmitter neighbor state at {pos:?}: {error:?}");
        }
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for TransmitterPart {
    /// `TileEntityTransmitter.onAdded`/`clearRemoved` → `registerOrphanTransmitter`: the tile joins
    /// the level's registry, and its first tick runs a full connection pass.
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        let BlockEntitySideScope::Server(scope) = &mut event.subject else {
            // The client's copy is package E10's: it reads the update tag, never the save.
            return;
        };
        let Some((entity, level, pos, state, save, heat)) = scope.with_view(|view| {
            let mut state = self.tile.fresh_state();
            let save = read_state(view.nbt(), &mut state);
            let heat = (state.family() == Kind::Heat)
                .then(
                    || match view.nbt().get(&JavaString::from(keys::HEAT_STORED)) {
                        Some(Tag::Double(bits)) => Some(f64::from_bits(*bits)),
                        Some(Tag::Long(value)) => Some(*value as f64),
                        _ => None,
                    },
                )
                .flatten();
            // `LogisticalTransporterBase.read` (`:406-412`): the stacks the save left in flight.
            if crate::transporter::is_transporter(state.kind) {
                crate::logistical::read_transit(view.level(), view.position(), view.nbt());
            }
            (
                view.handle(),
                view.level(),
                view.position(),
                state,
                save,
                heat,
            )
        }) else {
            return;
        };
        // `redstoneSet` starts false, so the first connection pass reads the level.
        let share = (save.share != 0 || save.resource.is_some())
            .then(|| (save.share, save.resource.clone()));
        with_level_networks(level, |nets| {
            nets.join_resident(entity, pos, state, share);
            if let Some(heat) = heat {
                nets.set_heat(pos, heat);
            }
        });
    }

    fn set_removed(
        &self,
        _host: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::SetRemovedEvent,
    ) {
        crate::networks::retire_resident(
            event.block_entity,
            [event.pos.x, event.pos.y, event.pos.z],
        );
    }

    fn on_chunk_unloaded(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::OnChunkUnloadedEvent<'_>,
    ) {
        if matches!(host, mod_api::HostSide::Server(_)) {
            crate::networks::retire_resident(event.block_entity, event.pos);
        } else {
            crate::client_stacks::forget_tile(event.block_entity);
        }
    }

    fn block_entity_data_received(&self, event: &mut mod_api::BlockEntityDataReceivedEvent<'_>) {
        event.subject.with_view(|view| {
            self.tile
                .receive_client_state(view.level(), view.handle(), view.nbt());
        });
    }

    fn block_entity_client_tick(&self, event: &mut mod_api::BlockEntityClientTickEvent<'_>) {
        if crate::transporter::is_transporter(self.tile.kind) {
            event.subject.with_view(|view| {
                crate::client_stacks::advance_client(
                    view.level(),
                    view.handle(),
                    crate::tier::spec_for(mekanism_transmitters::Kind::Item, self.tile.tier).speed,
                );
            });
        }
    }

    /// `TileEntityTransmitter.tickServer` → `onUpdateServer`: the pull and, once a level tick, the
    /// level's networks.
    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        let Some((entity, level, pos)) = event
            .subject
            .with_view(|view| (view.handle(), view.level(), view.position()))
        else {
            return;
        };
        let written = {
            let host = event.subject.host();
            let change = match self.state_existing(host, entity, |change| change.cloned()) {
                Ok(change) => change,
                Err(error) => {
                    log::error!("Reading transmitter state at {pos:?}: {error:?}");
                    return;
                }
            };
            with_level_networks(level, |nets| {
                if let Some(change) = change {
                    nets.neighbor_changed(pos, change.revision, change.powered);
                }
                nets.tick_tile(host, pos)
            })
            .unwrap_or(false)
        };
        if written {
            // `getTransmitterTile().markForSave()`: a stack moved, so the chunk is unsaved.
            if let Err(error) = entity.set_changed(event.subject.host()) {
                log::error!("Marking transmitter at {pos:?} dirty: {error:?}");
            }
        }
    }

    /// `TileEntityTransmitter.saveAdditional`: the tile's state, its bitsets and its share.
    fn block_entity_save_additional(
        &self,
        _host: &dyn LevelHost,
        event: &mut BlockEntitySaveAdditionalEvent<'_>,
    ) {
        let Some((state, save, saved_heat)) = with_level_networks(event.level, |nets| {
            let (state, save) = nets.save(event.pos)?;
            Some((state, save, nets.saved_heat(event.pos)))
        })
        .flatten() else {
            return;
        };
        write_state(event.tag, &state, &save);
        if state.family() == Kind::Heat
            && let Some(heat) = saved_heat
        {
            event.tag.insert(
                JavaString::from(keys::HEAT_STORED),
                Tag::Double(heat.to_bits()),
            );
        }
        // `LogisticalTransporterBase.write` (`:414-424`): the stacks in flight at this tile.
        if crate::transporter::is_transporter(state.kind) {
            crate::logistical::write_transit(event.level, event.pos, event.tag);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cable() -> TransmitterState {
        TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic)
    }

    #[test]
    fn a_plain_click_toggles_redstone_sensitivity() {
        // `Transmitter.onRightClick`: flip `redstoneReactive`, refresh and say so.
        let mut state = cable();
        let result = click(&mut state, Click::Plain { side: 0 }, false);
        assert_eq!(result.message, Message::RedstoneSensitivity(true));
        assert!(state.redstone_reactive);
        assert!(result.refresh);
        assert!(result.changed);
        let result = click(&mut state, Click::Plain { side: 0 }, false);
        assert_eq!(result.message, Message::RedstoneSensitivity(false));
        assert!(!state.redstone_reactive);
    }

    #[test]
    fn a_transporters_plain_click_only_reports_its_colour() {
        // `LogisticalTransporter.onRightClick`: "Current color: …", then `super` does nothing.
        let mut state =
            TransmitterState::new(TransmitterType::LogisticalTransporter, BaseTier::Basic);
        state.colour = Some(EnumColor::Red);
        let result = click(&mut state, Click::Plain { side: 2 }, false);
        assert_eq!(result.message, Message::CurrentColour(Some(EnumColor::Red)));
        assert!(!result.changed);
        assert!(!result.refresh);
        assert_eq!(state.colour, Some(EnumColor::Red), "the colour stays");
    }

    #[test]
    fn the_configurator_cycles_a_sides_mode_through_mekanisms_order() {
        // `ConnectionType.getNext`: NORMAL → PUSH → PULL → NONE → NORMAL.
        let mut state = cable();
        let mut seen = Vec::new();
        for _ in 0..4 {
            let result = click(&mut state, Click::Configurator { side: 4 }, false);
            let Message::ConnectionType(mode) = result.message else {
                panic!("a mode message, got {:?}", result.message);
            };
            seen.push(mode);
        }
        assert_eq!(seen, vec![Mode::Push, Mode::Pull, Mode::None, Mode::Normal]);
        assert_eq!(state.mode(4), Mode::Normal);
        // The cycle is invertible.
        for mode in Mode::ALL {
            assert_eq!(previous_mode(next_mode(mode)), mode);
        }
    }

    #[test]
    fn the_configurator_colours_a_transporter_and_still_cycles_the_mode() {
        // `LogisticalTransporter.onConfigure` runs before the mode cycle in `onSneakRightClick`.
        let mut state =
            TransmitterState::new(TransmitterType::LogisticalTransporter, BaseTier::Basic);
        let result = click(&mut state, Click::Configurator { side: 1 }, false);
        assert_eq!(
            result.message,
            Message::ToggleColour(Some(EnumColor::Black))
        );
        assert_eq!(state.colour, Some(EnumColor::Black));
        assert_eq!(state.mode(1), Mode::Push, "the mode cycled too");
        assert!(result.refresh);
    }

    #[test]
    fn the_configurator_cycles_a_diversion_side_instead() {
        // `DiversionTransporter.onRightClick`: `updateMode(side, modes[side].getNext())`.
        let mut state =
            TransmitterState::new(TransmitterType::DiversionTransporter, BaseTier::Basic);
        let result = click(&mut state, Click::Configurator { side: 0 }, true);
        assert_eq!(
            result.message,
            Message::ToggledDiversion(DiversionControl::High)
        );
        assert_eq!(state.diversion(0), DiversionControl::High);
        assert_eq!(
            state.mode(0),
            Mode::Normal,
            "a diversion click leaves the mode"
        );
        let result = click(&mut state, Click::Configurator { side: 0 }, true);
        assert_eq!(
            result.message,
            Message::ToggledDiversion(DiversionControl::Low)
        );
    }

    #[test]
    fn a_hit_face_names_its_side() {
        // `Direction.get3DDataValue` order: DOWN, UP, NORTH, SOUTH, WEST, EAST.
        assert_eq!(face_side([0, -1, 0]), Some(0));
        assert_eq!(face_side([0, 1, 0]), Some(1));
        assert_eq!(face_side([0, 0, -1]), Some(2));
        assert_eq!(face_side([0, 0, 1]), Some(3));
        assert_eq!(face_side([-1, 0, 0]), Some(4));
        assert_eq!(face_side([1, 0, 0]), Some(5));
        assert_eq!(face_side([1, 1, 0]), None);
    }

    #[test]
    fn transmitter_types_register_once_on_their_mekanism_blocks() {
        struct Transmitters;

        #[mod_api::__subscriptions]
        impl mod_api::Hooks for Transmitters {
            fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                for tile in all_types() {
                    let key = super::register(r, tile).expect("transmitter block entity");
                    let id = format!("mekanism:{}", crate::kind::block_path(tile.kind, tile.tier));
                    assert_eq!(key, r.block_entity_type_key(&id));
                }
            }
        }

        let recorded = mod_api::testing::run_parts(&[mod_api::ModEntry::new(
            "mekanism",
            Box::new(Transmitters),
        )])
        .expect("transmitter registration");
        let expected: std::collections::BTreeSet<_> = all_types()
            .into_iter()
            .map(|tile| format!("mekanism:{}", crate::kind::block_path(tile.kind, tile.tier)))
            .collect();
        for id in recorded.block_keys() {
            assert!(
                expected.contains(id),
                "unexpected transmitter block key {id}"
            );
        }
    }

    #[test]
    fn a_tiles_type_id_names_its_kind_and_tier() {
        let tile = TransmitterTile::new(TransmitterType::MechanicalPipe, BaseTier::Elite);
        assert_eq!(tile.type_id(), "mekanism:elite_mechanical_pipe");
        assert_eq!(TransmitterTile::from_type_id(&tile.type_id()), Some(tile));
        assert_eq!(
            TransmitterTile::from_type_id("elite_mechanical_pipe"),
            Some(tile)
        );
        assert_eq!(tile.fresh_state().tier, BaseTier::Elite);
        // Twenty-two types: five kinds at four tiers, plus the two special transporters.
        let all = all_types();
        assert_eq!(all.len(), 22);
        assert_eq!(
            all.iter()
                .filter(|t| crate::kind::is_tiered(t.kind))
                .count(),
            20
        );
    }
}
