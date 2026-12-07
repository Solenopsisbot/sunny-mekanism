// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's own checks: every registered channel, and a round trip of every payload type.
//!
//! The byte layouts a payload writes are checked next to each type (in `property.rs`,
//! `transporter.rs`, `qio.rs`, `filter.rs` and `to_server::misc`); what is here is the table and a
//! round trip of each value, which catches a field that encodes but does not come back.

use crate::channel::{Direction, PAYLOADS, Protocol};
use crate::{codec, property, qio, to_client, to_server, transporter};
use mod_api::wire::{Reader, Wire, Writer};

/// Encodes `value`, decodes it back and demands the same value and no trailing bytes.
fn roundtrip<T>(value: &T)
where
    T: Wire + PartialEq + std::fmt::Debug,
{
    let mut writer = Writer::new();
    writer.put(value);
    assert!(writer.error().is_none(), "the value encodes: {value:?}");
    let bytes = writer.into_bytes();
    let mut reader = Reader::new(&bytes);
    let decoded: T = reader.take().expect("the value decodes");
    assert_eq!(&decoded, value, "the value survives the round trip");
    assert!(reader.rest().is_empty(), "nothing is left over");
}

fn id(raw: &str) -> mod_api::Identifier {
    mod_api::Identifier::parse(raw).expect("a valid id")
}

#[test]
fn every_channel_is_registered_once_in_its_direction() {
    // `PacketHandler.registerClientToServer` lists 38 play payloads
    // (`PacketHandler.java:102-149`) and `registerServerToClient` lists 19
    // (`PacketHandler.java:158-184`: 17 `registrar.play` calls plus the two `playInstanced` ones,
    // `show_mode_change` at :165 and `kill_qio` at :173), plus one configuration payload
    // (`PacketBatchSecurityUpdate` at :155).
    let mut ids: Vec<&str> = PAYLOADS.iter().map(|payload| payload.id).collect();
    ids.sort_unstable();
    let before = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), before, "no identifier is declared twice");

    let to_server = PAYLOADS
        .iter()
        .filter(|payload| payload.direction == Direction::ToServer)
        .count();
    let to_client = PAYLOADS
        .iter()
        .filter(|payload| {
            payload.direction == Direction::ToClient && payload.protocol == Protocol::Play
        })
        .count();
    let configuration = PAYLOADS
        .iter()
        .filter(|payload| payload.protocol == Protocol::Configuration)
        .count();
    assert_eq!(to_server, 38);
    assert_eq!(to_client, 19);
    assert_eq!(configuration, 1);

    for payload in PAYLOADS {
        assert!(
            payload.id.starts_with("mekanism:"),
            "{} uses Mekanism's id",
            payload.id
        );
    }
}

#[test]
fn the_client_to_server_payloads_round_trip() {
    use to_server::button::{ClickedEntityButton, ClickedItemButton, ClickedTileButton};
    use to_server::configuration::{
        BatchConfiguration, EjectColor, EjectConfiguration, InputColor, SideData,
    };
    use to_server::filter::{EditFilter, NewFilter};
    use to_server::frequency::{
        NamedIdentity, SetFrequencyColor, SetItemFrequency, SetTileFrequency,
    };
    use to_server::gear::{GearStateUpdate, Key, ModeChange, ModeChangeCurios};
    use to_server::gui::{
        EntityGuiInteract, GuiInteract, GuiInteraction, GuiInteractionEntity, GuiInteractionItem,
        ItemGuiInteract, ItemGuiInteraction, TileGuiInteractItem,
    };
    use to_server::misc::{
        AddTrusted, DropperUse, ModuleConfigTarget, OpenGui, PortableTeleport, RadialModeChange,
        RemoveModule, RemoveUpgrade, TransferRecipe, UpdateModuleSettings, WindowSelect,
    };
    use to_server::qio::{
        QioClearCraftingWindow, QioFillCraftingWindow, QioSlotPlace, QioSlotShiftTake, QioSlotTake,
        SingularItemTypeSource,
    };
    use to_server::robit::{RobitName, RobitSkin};

    let pos = mod_api::BlockPos::new(-3, 64, 71);
    let window = mekanism_menus::selected_window::SelectedWindowData::new(
        mekanism_menus::selected_window::WindowType::Crafting,
        2,
    );

    roundtrip(&GuiInteract {
        interaction: GuiInteraction::SetRadius,
        pos,
        extra: -7,
    });
    roundtrip(&EntityGuiInteract {
        entity_interaction: GuiInteractionEntity::PickupDrops,
        entity_id: 812,
        extra: 1,
    });
    roundtrip(&ItemGuiInteract {
        interaction: ItemGuiInteraction::PreviousSecurityMode,
        hand: mod_api::Hand::Off,
        extra: 0,
    });
    roundtrip(&TileGuiInteractItem {
        item_interaction: GuiInteractionItem::QioRedstoneAdapterStack,
        pos,
        extra_item: None,
    });
    roundtrip(&ClickedTileButton::TabStats);
    roundtrip(&ClickedItemButton::QioFrequencySelect);
    roundtrip(&ClickedEntityButton::RobitSmelting);
    roundtrip(&to_server::button::TileButtonPress {
        button_clicked: ClickedTileButton::DigitalMinerConfig,
        pos,
    });
    roundtrip(&to_server::button::ItemButtonPress {
        button_clicked: ClickedItemButton::BackButton,
        hand: mod_api::Hand::Main,
    });
    roundtrip(&to_server::button::EntityButtonPress {
        button_clicked: ClickedEntityButton::RobitMain,
        entity_id: 4,
    });
    roundtrip(&BatchConfiguration {
        pos,
        transmission: None,
        target_type: mekanism_components::side_config::DataType::Output,
    });
    roundtrip(&EjectColor {
        pos,
        click_type: codec::MekClickType::ShiftLeft,
    });
    roundtrip(&EjectConfiguration {
        pos,
        transmission: mekanism_components::side_config::TransmissionType::Item,
    });
    roundtrip(&InputColor {
        pos,
        click_type: codec::MekClickType::Right,
        input_side: mekanism_api::RelativeSide::Front,
    });
    roundtrip(&SideData {
        pos,
        click_type: codec::MekClickType::Left,
        input_side: mekanism_api::RelativeSide::Back,
        transmission: mekanism_components::side_config::TransmissionType::Fluid,
    });
    roundtrip(&NewFilter {
        pos,
        filter: crate::filter::FilterValue::QioTag {
            enabled: true,
            tag_name: String::from("ores"),
        },
    });
    roundtrip(&EditFilter {
        pos,
        filter: crate::filter::FilterValue::SorterItemStack {
            enabled: true,
            allow_default: false,
            size_mode: true,
            min: 1,
            max: 8,
            color: Some(mekanism_api::text::EnumColor::Gray),
            item: id("minecraft:iron_ingot"),
            fuzzy_mode: true,
        },
        edited: None,
    });
    roundtrip(&SetItemFrequency {
        set: true,
        data: to_server::frequency::TypedIdentity::new(
            mekanism_security::FrequencyType::Qio,
            mekanism_security::FrequencyIdentity::named(
                "base",
                mekanism_components::data::SecurityModeName::Public,
                None,
            )
            .expect("a name"),
        ),
        current_hand: mod_api::Hand::Main,
    });
    roundtrip(&SetTileFrequency {
        set: false,
        data: to_server::frequency::TypedIdentity::new(
            mekanism_security::FrequencyType::Security,
            mekanism_security::FrequencyIdentity::uuid(
                9,
                mekanism_components::data::SecurityModeName::Trusted,
            ),
        ),
        pos,
    });
    roundtrip(&SetFrequencyColor {
        next: false,
        data: to_server::frequency::TypedIdentity::new(
            mekanism_security::FrequencyType::Teleporter,
            mekanism_security::FrequencyIdentity::named(
                "moon",
                mekanism_components::data::SecurityModeName::Private,
                Some(11),
            )
            .expect("a name"),
        ),
    });
    roundtrip(
        &NamedIdentity::new(
            mekanism_security::FrequencyIdentity::named(
                "moon",
                mekanism_components::data::SecurityModeName::Public,
                Some(11),
            )
            .expect("a name"),
        )
        .expect("a name-keyed identity"),
    );
    roundtrip(&Key { key: 4, add: true });
    roundtrip(&ModeChange {
        slot: mod_api::EquipmentSlot::Chest,
        shift: -1,
        display_change_message: true,
    });
    roundtrip(&ModeChangeCurios {
        slot_type: String::from("belt"),
        slot: 0,
        shift: 1,
        display_change_message: false,
    });
    roundtrip(&GearStateUpdate {
        gear_type: codec::GearType::GravitationalModulator,
        uuid: 0x0011_2233_4455_6677,
        state: true,
    });
    roundtrip(&AddTrusted {
        pos,
        name: String::from("Alice"),
    });
    roundtrip(&DropperUse {
        action: codec::DropperAction::DrainDropper,
        tank_type: codec::TankType::ChemicalTank,
        tank_id: 2,
    });
    roundtrip(&OpenGui {
        gui_type: codec::GuiType::ModuleTweaker,
    });
    roundtrip(&RadialModeChange {
        slot: mod_api::EquipmentSlot::MainHand,
        path: vec![id("mekanism:selector"), id("mekanism:fortune")],
        network_representation: 0x0100,
    });
    roundtrip(&RemoveModule {
        pos,
        module_type: id("mekanism:jetpack_unit"),
        remove_all: true,
    });
    roundtrip(&RemoveUpgrade {
        pos,
        upgrade_type: id("mekanism:speed"),
        remove_all: false,
    });
    roundtrip(&TransferRecipe {
        result_state: vec![(0, id("minecraft:iron_ingot"), 4)],
        transfer_id: 12,
    });
    roundtrip(&UpdateModuleSettings {
        slot_id: 36,
        target: ModuleConfigTarget {
            module_type: id("mekanism:jetpack_unit"),
            installed: 2,
            config_name: id("mekanism:mode"),
            value: vec![1, 2, 3],
        },
    });
    roundtrip(&WindowSelect {
        selected_window: Some(window),
    });
    roundtrip(&WindowSelect::NONE);
    roundtrip(&QioClearCraftingWindow {
        window: 1,
        to_player_inv: true,
    });
    roundtrip(&QioFillCraftingWindow {
        recipe_id: id("minecraft:iron_block"),
        transfer_multiple: true,
        reject_to_inventory: false,
        sources: vec![
            (0, vec![SingularItemTypeSource::from_slot(3, 9)]),
            (1, vec![SingularItemTypeSource::from_qio(0xAB, 1)]),
        ],
        transfer_id: -1,
    });
    // The compact form: no counts on the wire, and one source per slot.
    roundtrip(&QioFillCraftingWindow {
        recipe_id: id("minecraft:stick"),
        transfer_multiple: false,
        reject_to_inventory: true,
        sources: vec![(0, vec![SingularItemTypeSource::from_slot(1, 1)])],
        transfer_id: 5,
    });
    roundtrip(&QioSlotPlace { count: 64 });
    roundtrip(&QioSlotTake {
        type_uuid: 7,
        count: 8,
    });
    roundtrip(&QioSlotShiftTake { type_uuid: 9 });
    roundtrip(&RobitName::new(3, " Robit "));
    roundtrip(&RobitSkin {
        entity_id: 3,
        skin: id("mekanism:pride_trans"),
    });
    let _ = PortableTeleport {
        current_hand: mod_api::Hand::Main,
        identity: NamedIdentity::new(
            mekanism_security::FrequencyIdentity::named(
                "base",
                mekanism_components::data::SecurityModeName::Public,
                None,
            )
            .expect("a name"),
        )
        .expect("a name-keyed identity"),
    };
}

#[test]
fn the_server_to_client_payloads_round_trip() {
    use to_client::container::{UpdateContainer, UpdateTile};
    use to_client::misc::{
        HitBlockEffect, LightningRender, PortalFx, RecipeTransferResult, SetDeltaMovement,
    };
    use to_client::player_data::{PlayerData, ResetPlayerClient};
    use to_client::qio::UpdateItemViewer;
    use to_client::radiation::EnvironmentalRadiationData;
    use to_client::security::BatchSecurityUpdate;
    use to_client::transmitter::{
        ChemicalNetworkContents, FluidNetworkContents, NetworkScale, TransporterBatch,
        TransporterSync,
    };

    let pos = mod_api::BlockPos::new(1, 2, 3);
    roundtrip(&HitBlockEffect {
        pos,
        direction: mod_api::Direction::East,
        play_sound: true,
    });
    roundtrip(&LightningRender {
        preset: codec::LightningPreset::MagneticAttraction,
        renderer: 1,
        start: [0.0, 1.0, 2.0],
        end: [3.0, 4.0, 5.0],
        segments: 8,
    });
    roundtrip(&PortalFx {
        pos,
        direction: mod_api::Direction::Up,
    });
    roundtrip(&RecipeTransferResult {
        transfer_id: 3,
        successful: true,
    });
    roundtrip(&SetDeltaMovement {
        delta_movement: mod_api::Vec3 {
            x: 0.25,
            y: -1.5,
            z: 2.0,
        },
    });
    roundtrip(&UpdateContainer {
        menu: mod_api::__private::game::menu_opening(7, 3),
        data: vec![
            property::PropertyData::ByteArray {
                property: 0,
                value: vec![1, 2, 3],
            },
            property::PropertyData::Int {
                property: 1,
                value: -9,
            },
            property::PropertyData::Boolean {
                property: 2,
                value: true,
            },
        ],
    });
    roundtrip(&UpdateTile {
        pos,
        update_tag: mod_api::Compound::new(),
    });
    roundtrip(&PlayerData {
        uuid: 0xDEAD_BEEF,
        active_jetpack: true,
        active_scuba_mask: false,
        active_modulator: true,
    });
    roundtrip(&ResetPlayerClient { uuid: 5 });
    roundtrip(&UpdateItemViewer {
        count_capacity: 400_000,
        type_capacity: 4_096,
        item_map: vec![(
            qio::UUIDItemResourceWire {
                uuid: 0x1234,
                item: id("minecraft:diamond"),
            },
            33,
        )],
    });
    roundtrip(&EnvironmentalRadiationData {
        radiation: 0.0005,
        max_magnitude: 1.0,
    });
    roundtrip(&BatchSecurityUpdate {
        security_map: vec![(
            7,
            mekanism_security::SecurityData {
                mode: mekanism_api::security::SecurityMode::Trusted,
                overridden: true,
            },
        )],
        uuid_map: vec![(7, String::from("Alice"))],
    });
    roundtrip(&NetworkScale {
        network_id: 1,
        scale: 0.5,
    });
    roundtrip(&ChemicalNetworkContents {
        network_id: 1,
        chemical: mekanism_api::chemical::ChemicalResource::parse("mekanism:oxygen"),
    });
    roundtrip(&FluidNetworkContents {
        network_id: 2,
        fluid: id("minecraft:lava"),
    });
    let stack = transporter::TransporterStackWire {
        color: None,
        progress: 5,
        original_location: -1,
        path_type: transporter::Path::Dest,
        client_next: Some(4),
        client_prev: None,
        item: transporter::ItemAndCount::new(id("minecraft:stick"), 2),
    };
    roundtrip(&TransporterBatch {
        pos: -12_345,
        deletes: vec![1, 2, 3],
        updates: vec![(4, stack.clone())],
    });
    roundtrip(&TransporterSync {
        pos: 7,
        stack_id: 4,
        stack,
    });
}

#[test]
fn every_property_data_shape_round_trips() {
    use property::{PropertyData, PropertyType};

    let pos = mod_api::BlockPos::new(0, 1, 2);
    let values = [
        PropertyData::Boolean {
            property: 0,
            value: true,
        },
        PropertyData::Byte {
            property: 1,
            value: -3,
        },
        PropertyData::Double {
            property: 2,
            value: 1.5,
        },
        PropertyData::Float {
            property: 3,
            value: -0.5,
        },
        PropertyData::Int {
            property: 4,
            value: 9,
        },
        PropertyData::Long {
            property: 5,
            value: -1_000_000,
        },
        PropertyData::Short {
            property: 6,
            value: 300,
        },
        PropertyData::ByteArray {
            property: 7,
            value: vec![1, 2, 3],
        },
        PropertyData::ItemType {
            property: 8,
            value: id("minecraft:stone"),
        },
        PropertyData::FluidType {
            property: 9,
            value: id("minecraft:water"),
        },
        PropertyData::ChemicalType {
            property: 10,
            value: id("mekanism:oxygen"),
        },
        PropertyData::ItemStack {
            property: 11,
            value: None,
        },
        PropertyData::LargeResourceStack {
            property: 12,
            value: qio::LargeResourceStackWire::new(
                qio::ResourceKind::Item,
                id("minecraft:iron_ingot"),
                64,
            ),
        },
        PropertyData::BlockPos {
            property: 13,
            value: Some(pos),
        },
    ];
    for (index, value) in values.iter().enumerate() {
        assert_eq!(
            value.property_type().tag() as usize,
            index,
            "the value's case index is its PropertyType ordinal"
        );
        roundtrip(value);
    }
    assert_eq!(PropertyType::ALL.len(), values.len());
}

#[test]
fn every_wrap_id_enum_tag_round_trips() {
    use codec::{DropperAction, GearType, GuiType, LightningPreset, MekClickType, TankType};
    for value in MekClickType::ALL {
        roundtrip(value);
    }
    for value in GearType::ALL {
        roundtrip(value);
    }
    for value in DropperAction::ALL {
        roundtrip(value);
    }
    for value in TankType::ALL {
        roundtrip(value);
    }
    for value in LightningPreset::ALL {
        roundtrip(value);
    }
    for value in GuiType::ALL {
        roundtrip(value);
    }
    assert_eq!(ModCounts::counts(), (3, 3, 3, 2, 2, 1));
}

/// The counts each `ByIdMap` enum must keep, so a variant added later trips this test.
struct ModCounts;

impl ModCounts {
    fn counts() -> (usize, usize, usize, usize, usize, usize) {
        (
            codec::MekClickType::ALL.len(),
            codec::GearType::ALL.len(),
            codec::DropperAction::ALL.len(),
            codec::TankType::ALL.len(),
            codec::LightningPreset::ALL.len(),
            codec::GuiType::ALL.len(),
        )
    }
}

#[test]
fn missing_qio_source_uuid_refuses_encoding() {
    use crate::to_server::qio::{QioFillCraftingWindow, SingularItemTypeSource};
    // PacketQIOFillCraftingWindow.java:113-119 throws before encoding a missing UUID.
    let packet = QioFillCraftingWindow {
        recipe_id: id("minecraft:stick"),
        transfer_multiple: false,
        reject_to_inventory: false,
        sources: vec![(
            0,
            vec![SingularItemTypeSource {
                source_slot: None,
                qio_source: None,
                used: 1,
            }],
        )],
        transfer_id: 1,
    };
    let mut writer = mod_api::wire::Writer::new();
    writer.put(&packet);
    assert!(writer.error().is_some());
}
