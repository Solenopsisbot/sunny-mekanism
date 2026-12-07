// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The five side-configuration payloads: a click in the side-configuration tab of a machine's GUI.
//!
//! They change package C4's `TileComponentConfig` and `TileComponentEjector` through the tile's
//! [`GuiInteraction`](mekanism_tile::gui_interaction::GuiInteraction): `PacketUtils.config` and
//! `PacketUtils.ejector` ask the tile at the payload's position for those two components.

use crate::codec::MekClickType;
use mekanism_api::RelativeSide;
use mekanism_components::side_config::{DataType, TransmissionType};
use mekanism_tile::component::config::TileComponentConfig;
use mekanism_tile::component::ejector::TileComponentEjector;
use mekanism_tile::gui_interaction::{self, GuiInteraction};
use mekanism_util::transporter::{decrement, increment};
use mod_api::{BlockPos, IPayloadContext, PayloadId, PayloadRegistrar};
use std::sync::Arc;

/// Set every side of one transmission — or of every transmission — to one data type
/// (`PacketBatchConfiguration`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct BatchConfiguration {
    /// The machine's position (`pos`).
    pub pos: BlockPos,
    /// The transmission to change, `None` for all of them (`transmission`).
    pub transmission: Option<TransmissionType>,
    /// The data type to set (`targetType`).
    pub target_type: DataType,
}

/// The payload's channel (`PacketBatchConfiguration.TYPE`).
pub const BATCH_CONFIGURATION_ID: &str = "mekanism:batch_configuration";

/// Step the ejector's output colour (`PacketEjectColor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct EjectColor {
    /// The machine's position (`pos`).
    pub pos: BlockPos,
    /// Which way to step: up, down, or clear (`clickType`).
    pub click_type: MekClickType,
}

/// The payload's channel (`PacketEjectColor.TYPE`).
pub const EJECT_COLOR_ID: &str = "mekanism:eject_color";

/// Toggle one transmission's auto-eject (`PacketEjectConfiguration`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct EjectConfiguration {
    /// The machine's position (`pos`).
    pub pos: BlockPos,
    /// The transmission whose ejection is toggled (`transmission`).
    pub transmission: TransmissionType,
}

/// The payload's channel (`PacketEjectConfiguration.TYPE`).
pub const EJECT_CONFIGURATION_ID: &str = "mekanism:eject_configuration";

/// Step one input side's colour (`PacketInputColor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct InputColor {
    /// The machine's position (`pos`).
    pub pos: BlockPos,
    /// Which way to step (`clickType`).
    pub click_type: MekClickType,
    /// The side being recoloured (`inputSide`).
    pub input_side: RelativeSide,
}

/// The payload's channel (`PacketInputColor.TYPE`).
pub const INPUT_COLOR_ID: &str = "mekanism:input_color";

/// Step one side's data type for one transmission (`PacketSideData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct SideData {
    /// The machine's position (`pos`).
    pub pos: BlockPos,
    /// Which way to step (`clickType`).
    pub click_type: MekClickType,
    /// The side being changed (`inputSide`).
    pub input_side: RelativeSide,
    /// The transmission being changed (`transmission`).
    pub transmission: TransmissionType,
}

/// The payload's channel (`PacketSideData.TYPE`).
pub const SIDE_DATA_ID: &str = "mekanism:side_data";

payload_token!(
    BATCH_CONFIGURATION_CHANNEL,
    batch_configuration_channel,
    BatchConfiguration,
    ToServer
);
payload_token!(
    EJECT_COLOR_CHANNEL,
    eject_color_channel,
    EjectColor,
    ToServer
);
payload_token!(
    EJECT_CONFIGURATION_CHANNEL,
    eject_configuration_channel,
    EjectConfiguration,
    ToServer
);
payload_token!(
    INPUT_COLOR_CHANNEL,
    input_color_channel,
    InputColor,
    ToServer
);
payload_token!(SIDE_DATA_CHANNEL, side_data_channel, SideData, ToServer);

/// Registers the five side-configuration payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_server_typed::<BatchConfiguration>(
        PayloadId(BATCH_CONFIGURATION_ID.to_owned()),
        |value, context| handle_batch_configuration(context, value),
    );
    install_once!(BATCH_CONFIGURATION_CHANNEL, channel);
    let channel = view.play_to_server_typed::<EjectColor>(
        PayloadId(EJECT_COLOR_ID.to_owned()),
        |value, context| handle_eject_color(context, value),
    );
    install_once!(EJECT_COLOR_CHANNEL, channel);
    let channel = view.play_to_server_typed::<EjectConfiguration>(
        PayloadId(EJECT_CONFIGURATION_ID.to_owned()),
        |value, context| handle_eject_configuration(context, value),
    );
    install_once!(EJECT_CONFIGURATION_CHANNEL, channel);
    let channel = view.play_to_server_typed::<InputColor>(
        PayloadId(INPUT_COLOR_ID.to_owned()),
        |value, context| handle_input_color(context, value),
    );
    install_once!(INPUT_COLOR_CHANNEL, channel);
    let channel = view
        .play_to_server_typed::<SideData>(PayloadId(SIDE_DATA_ID.to_owned()), |value, context| {
            handle_side_data(context, value)
        });
    install_once!(SIDE_DATA_CHANNEL, channel);
}

/// The tile the player may access, which every one of these payloads acts on
/// (`PacketUtils.blockEntity` after the same access check), and the handler it installed.
fn tile_of(
    context: &mut dyn IPayloadContext,
    payload: &str,
    pos: BlockPos,
) -> Result<Option<Arc<dyn GuiInteraction>>, String> {
    let Ok(player) = context.player() else {
        return Err(format!("{payload} outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("{payload}: {error:?}"))?;
    let Some(tile) = crate::utils::accessible_block_entity(host, player, pos) else {
        return Ok(None);
    };
    Ok(gui_interaction::handler(tile))
}

/// The tile's side configuration (`PacketUtils.config`'s `ISideConfiguration.getConfig`).
fn config_of<'a>(
    tile: &'a Arc<dyn GuiInteraction>,
    payload: &str,
) -> Option<&'a TileComponentConfig> {
    let config = tile.side_config();
    if config.is_none() {
        log::debug!("mekanism: {payload} reached a tile with no side configuration");
    }
    config
}

/// The tile's ejector (`PacketUtils.ejector`'s `ISideConfiguration.getEjector`).
fn ejector_of<'a>(
    tile: &'a Arc<dyn GuiInteraction>,
    payload: &str,
) -> Option<&'a TileComponentEjector> {
    let ejector = tile.ejector();
    if ejector.is_none() {
        log::debug!("mekanism: {payload} reached a tile with no ejector");
    }
    ejector
}

/// `PacketBatchConfiguration#handle`: `ConfigInfo.setDataType(targetType, side)` for every side of
/// the named transmissions, then `sideChanged` for each one that moved.
///
/// A transmission named on the wire that the tile does not carry is Java's `info == null`; one the
/// tile carries but that cannot hold `target_type` is `info.supports(targetType)`'s refusal.
fn handle_batch_configuration(
    context: &mut dyn IPayloadContext,
    value: BatchConfiguration,
) -> Result<(), String> {
    let Some(tile) = tile_of(context, "batch_configuration", value.pos)? else {
        return Ok(());
    };
    let Some(config) = config_of(&tile, "batch_configuration") else {
        return Ok(());
    };
    match value.transmission {
        None => {
            // The walk may change the list, so it runs over a copy of the types.
            for kind in config.transmissions().to_vec() {
                update_all_sides(config, kind, value.target_type);
            }
        }
        Some(kind) => update_all_sides(config, kind, value.target_type),
    }
    Ok(())
}

/// `updateAllSides`: every face the tile offers becomes `target_type` when the type is supported.
fn update_all_sides(config: &TileComponentConfig, kind: TransmissionType, target: DataType) {
    let Some(info) = config.config_for(kind) else {
        return;
    };
    if !info.supports(target) {
        return;
    }
    for side in RelativeSide::ALL {
        if info.set_data_type(target, side) {
            config.side_changed(kind, side);
        }
    }
}

/// `PacketEjectColor#handle`: step the ejector's output colour
/// (`TransporterUtils.increment/decrement`, or `None` on a shift click), which is C4's
/// [`TileComponentEjector::set_output_color`] and saves on a change.
fn handle_eject_color(context: &mut dyn IPayloadContext, value: EjectColor) -> Result<(), String> {
    let Some(tile) = tile_of(context, "eject_color", value.pos)? else {
        return Ok(());
    };
    let Some(ejector) = ejector_of(&tile, "eject_color") else {
        return Ok(());
    };
    let color = match value.click_type {
        MekClickType::Left => increment(ejector.output_color()),
        MekClickType::Right => decrement(ejector.output_color()),
        MekClickType::ShiftLeft => None,
    };
    ejector.set_output_color(color);
    Ok(())
}

/// `PacketEjectConfiguration#handle`: flip one transmission's `ConfigInfo.isEjecting` and mark the
/// tile for saving.
///
/// `ConfigInfo::set_ejecting` leaves the save to its caller, as Java's `TileComponentConfig` does.
fn handle_eject_configuration(
    context: &mut dyn IPayloadContext,
    value: EjectConfiguration,
) -> Result<(), String> {
    let Some(tile) = tile_of(context, "eject_configuration", value.pos)? else {
        return Ok(());
    };
    let Some(config) = config_of(&tile, "eject_configuration") else {
        return Ok(());
    };
    let Some(info) = config.config_for(value.transmission) else {
        return Ok(());
    };
    info.set_ejecting(!info.is_ejecting());
    tile.mark_for_save();
    Ok(())
}

/// `PacketInputColor#handle`: step one input side's colour, per side
/// (`ejector.setInputColor(side, TransporterUtils.increment/decrement(...))`).
fn handle_input_color(context: &mut dyn IPayloadContext, value: InputColor) -> Result<(), String> {
    let Some(tile) = tile_of(context, "input_color", value.pos)? else {
        return Ok(());
    };
    let Some(ejector) = ejector_of(&tile, "input_color") else {
        return Ok(());
    };
    let color = match value.click_type {
        MekClickType::Left => increment(ejector.input_color(value.input_side)),
        MekClickType::Right => decrement(ejector.input_color(value.input_side)),
        MekClickType::ShiftLeft => None,
    };
    ejector.set_input_color(value.input_side, color);
    Ok(())
}

/// `PacketSideData#handle`: step one side's data type for one transmission, then `sideChanged`
/// when it moved.
fn handle_side_data(context: &mut dyn IPayloadContext, value: SideData) -> Result<(), String> {
    let Some(tile) = tile_of(context, "side_data", value.pos)? else {
        return Ok(());
    };
    let Some(config) = config_of(&tile, "side_data") else {
        return Ok(());
    };
    let Some(info) = config.config_for(value.transmission) else {
        return Ok(());
    };
    let before = info.data_type(value.input_side);
    let after = match value.click_type {
        MekClickType::Left => info.increment_data_type(value.input_side),
        MekClickType::Right => info.decrement_data_type(value.input_side),
        // A shift click clears the side, and only a side that had a type needs telling.
        MekClickType::ShiftLeft => {
            if before != DataType::None {
                info.set_data_type(DataType::None, value.input_side);
            }
            DataType::None
        }
    };
    if before != after {
        config.side_changed(value.transmission, value.input_side);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::to_server::gui::fake::FakePayload;
    use mekanism_api::text::EnumColor;
    use mekanism_capabilities::holder::single::EnergySlotInfo;
    use mekanism_tile::component::host::DetachedHost;
    use mekanism_tile::gui_interaction::TileInteraction;
    use mekanism_tile::state::SharedState;
    use mod_api::BlockEntityRef;

    /// The tile's components: a side config offering input/output on every face of the energy
    /// transmission, plus the ejector, installed for the payload handlers.
    fn configured_tile(
        entity: BlockEntityRef,
    ) -> (Arc<TileComponentConfig>, Arc<TileComponentEjector>) {
        let host: Arc<dyn mekanism_tile::component::host::ComponentHost> =
            Arc::new(DetachedHost::default());
        let config = Arc::new(TileComponentConfig::new(
            Arc::clone(&host),
            &[TransmissionType::Energy],
        ));
        let info = config.config_nn(TransmissionType::Energy);
        info.add_slot_info(
            DataType::InputOutput,
            Arc::new(EnergySlotInfo {
                can_input: true,
                can_output: true,
                container: None,
            }),
        );
        let ejector = Arc::new(TileComponentEjector::new(Arc::clone(&host)));
        let tile = TileInteraction::new(
            host,
            mekanism_tile::TileFacts::default(),
            SharedState::empty(),
            Arc::clone(&config),
            Arc::clone(&ejector),
        );
        gui_interaction::install(entity, Arc::new(tile));
        (config, ejector)
    }

    /// `PacketBatchConfiguration`'s `updateAllSides`: every face of the named transmission takes
    /// the type, and no other transmission moves (`PacketBatchConfiguration.java:36-50`).
    #[test]
    fn a_batch_configuration_sets_every_side_of_one_transmission() {
        let (mut context, entity) = FakePayload::with_tile([4, 64, 4]);
        let pos = BlockPos { x: 4, y: 64, z: 4 };
        let (config, _) = configured_tile(entity);
        let info = config.config_nn(TransmissionType::Energy);
        let payload = BatchConfiguration {
            pos,
            transmission: Some(TransmissionType::Energy),
            target_type: DataType::InputOutput,
        };
        handle_batch_configuration(&mut context, payload).expect("the handler runs");
        assert_eq!(
            info.side_config(),
            [DataType::InputOutput; 6],
            "every face of the energy transmission"
        );
        // A type the tile cannot hold is `info.supports(targetType)`'s refusal: the faces stay.
        let refused = BatchConfiguration {
            pos,
            transmission: Some(TransmissionType::Energy),
            target_type: DataType::Extra,
        };
        handle_batch_configuration(&mut context, refused).expect("the handler runs");
        assert_eq!(info.side_config(), [DataType::InputOutput; 6]);
        gui_interaction::remove(entity);
    }

    /// `PacketSideData`'s left click steps one face up and leaves the other five where they were
    /// (`incrementDataType`), telling the tile once through `sideChanged`.
    #[test]
    fn a_side_data_cycle_changes_exactly_one_side() {
        let (mut context, entity) = FakePayload::with_tile([5, 64, 5]);
        let pos = BlockPos { x: 5, y: 64, z: 5 };
        let (config, _) = configured_tile(entity);
        let info = config.config_nn(TransmissionType::Energy);
        info.set_data_type(DataType::Input, RelativeSide::Front);
        let payload = SideData {
            pos,
            click_type: MekClickType::Left,
            input_side: RelativeSide::Front,
            transmission: TransmissionType::Energy,
        };
        handle_side_data(&mut context, payload).expect("the handler runs");
        assert_eq!(info.data_type(RelativeSide::Front), DataType::InputOutput);
        for side in RelativeSide::ALL {
            if side != RelativeSide::Front {
                assert_eq!(info.data_type(side), DataType::None, "{side:?}");
            }
        }
        gui_interaction::remove(entity);
    }

    /// `PacketEjectColor`/`PacketInputColor`: a left click is `TransporterUtils.increment`, a right
    /// click `decrement`, and a shift click clears the colour (`None`); the ejector writes the
    /// result (`TransporterUtils.increment(None) = Black`, `transporter.rs:110`).
    #[test]
    fn eject_color_and_input_color_step_the_ejector_colours() {
        let (mut context, entity) = FakePayload::with_tile([6, 64, 6]);
        let pos = BlockPos { x: 6, y: 64, z: 6 };
        let (_, ejector) = configured_tile(entity);
        assert_eq!(ejector.output_color(), None);

        let click = |context: &mut FakePayload, click_type: MekClickType| {
            let payload = EjectColor { pos, click_type };
            handle_eject_color(context, payload).expect("the handler runs");
            ejector.output_color()
        };
        assert_eq!(
            click(&mut context, MekClickType::Left),
            Some(EnumColor::Black)
        );
        assert_eq!(
            click(&mut context, MekClickType::Left),
            Some(EnumColor::DarkBlue)
        );
        assert_eq!(
            click(&mut context, MekClickType::Right),
            Some(EnumColor::Black)
        );
        assert_eq!(click(&mut context, MekClickType::ShiftLeft), None);

        let input = |context: &mut FakePayload, click_type: MekClickType| {
            let payload = InputColor {
                pos,
                click_type,
                input_side: RelativeSide::Right,
            };
            handle_input_color(context, payload).expect("the handler runs");
            ejector.input_color(RelativeSide::Right)
        };
        assert_eq!(
            input(&mut context, MekClickType::Left),
            Some(EnumColor::Black)
        );
        assert_eq!(
            input(&mut context, MekClickType::Right),
            None,
            "Black steps back to no colour"
        );
        gui_interaction::remove(entity);
    }

    /// `PacketEjectConfiguration` flips the named transmission's `isEjecting` and marks the tile
    /// for saving (`PacketEjectConfiguration.java:25-35`).
    #[test]
    fn eject_configuration_flips_the_transmission() {
        let (mut context, entity) = FakePayload::with_tile([7, 64, 7]);
        let pos = BlockPos { x: 7, y: 64, z: 7 };
        let (config, _) = configured_tile(entity);
        let info = config.config_nn(TransmissionType::Energy);
        assert!(!info.is_ejecting());
        let payload = EjectConfiguration {
            pos,
            transmission: TransmissionType::Energy,
        };
        handle_eject_configuration(&mut context, payload).expect("the handler runs");
        assert!(info.is_ejecting());
        handle_eject_configuration(&mut context, payload).expect("the handler runs");
        assert!(!info.is_ejecting());
        gui_interaction::remove(entity);
    }

    /// A tile that never installed a handler answers nothing: the payloads are dropped rather than
    /// acting on another tile's components.
    #[test]
    fn a_tile_without_a_handler_is_dropped() {
        let (mut context, entity) = FakePayload::with_tile([8, 64, 8]);
        gui_interaction::remove(entity);
        let payload = EjectColor {
            pos: BlockPos { x: 8, y: 64, z: 8 },
            click_type: MekClickType::Left,
        };
        assert!(handle_eject_color(&mut context, payload).is_ok());
    }
}
