// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The three "open another window" payloads: a click on a tab or a back button sends which window
//! the screen wants next, and the server opens the menu for it.

use crate::codec::wrap_id_enum;
use crate::utils;
use mod_api::{BlockPos, Hand, IPayloadContext, PayloadId, PayloadRegistrar};

// A window a tile's screen can ask for, in ordinal order
// (`PacketTileButtonPress.ClickedTileButton`).
wrap_id_enum! {
    /// The window a tile GUI button opens (`PacketTileButtonPress.ClickedTileButton`).
    ClickedTileButton {
        /// Back to the tile's default GUI (`BACK_BUTTON`).
        BackButton = 0,
        /// The QIO frequency selection window (`QIO_FREQUENCY_SELECT`).
        QioFrequencySelect = 1,
        /// The digital miner's configuration window (`DIGITAL_MINER_CONFIG`).
        DigitalMinerConfig = 2,
        /// A multiblock's main window (`TAB_MAIN`).
        TabMain = 3,
        /// A multiblock's statistics window (`TAB_STATS`).
        TabStats = 4,
    }
}

/// A click on a tab or back button in a tile's GUI (`PacketTileButtonPress`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct TileButtonPress {
    /// Which window (`buttonClicked`).
    pub button_clicked: ClickedTileButton,
    /// The tile's position (`pos`).
    pub pos: BlockPos,
}

/// The payload's channel (`PacketTileButtonPress.TYPE`).
pub const TILE_BUTTON_ID: &str = "mekanism:tile_button";

// A window a held item's screen can ask for, in ordinal order
// (`PacketItemButtonPress.ClickedItemButton`).
wrap_id_enum! {
    /// The window an item GUI button opens (`PacketItemButtonPress.ClickedItemButton`).
    ClickedItemButton {
        /// Back to the item's default GUI (`BACK_BUTTON`).
        BackButton = 0,
        /// The QIO frequency selection window (`QIO_FREQUENCY_SELECT`).
        QioFrequencySelect = 1,
    }
}

/// A click on a back button in a held item's GUI (`PacketItemButtonPress`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct ItemButtonPress {
    /// Which window (`buttonClicked`).
    pub button_clicked: ClickedItemButton,
    /// The hand holding the item (`hand`).
    pub hand: Hand,
}

/// The payload's channel (`PacketItemButtonPress.TYPE`).
pub const ITEM_BUTTON_ID: &str = "mekanism:item_button";

// A window a robit's screen can ask for, in ordinal order
// (`PacketEntityButtonPress.ClickedEntityButton`).
wrap_id_enum! {
    /// The window an entity GUI button opens (`PacketEntityButtonPress.ClickedEntityButton`).
    ClickedEntityButton {
        /// The robit's crafting window (`ROBIT_CRAFTING`).
        RobitCrafting = 0,
        /// The robit's inventory (`ROBIT_INVENTORY`).
        RobitInventory = 1,
        /// The robit's main window (`ROBIT_MAIN`).
        RobitMain = 2,
        /// The robit's repair window (`ROBIT_REPAIR`).
        RobitRepair = 3,
        /// The robit's smelting window (`ROBIT_SMELTING`).
        RobitSmelting = 4,
    }
}

/// A click on a window button in an entity's GUI (`PacketEntityButtonPress`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct EntityButtonPress {
    /// Which window (`buttonClicked`).
    pub button_clicked: ClickedEntityButton,
    /// The entity's network id (`entityID`).
    pub entity_id: i32,
}

/// The payload's channel (`PacketEntityButtonPress.TYPE`).
pub const ENTITY_BUTTON_ID: &str = "mekanism:entity_button";

payload_token!(
    TILE_BUTTON_CHANNEL,
    tile_button_press_channel,
    TileButtonPress,
    ToServer
);
payload_token!(
    ITEM_BUTTON_CHANNEL,
    item_button_press_channel,
    ItemButtonPress,
    ToServer
);
payload_token!(
    ENTITY_BUTTON_CHANNEL,
    entity_button_press_channel,
    EntityButtonPress,
    ToServer
);

/// Registers the three button payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_server_typed::<TileButtonPress>(
        PayloadId(TILE_BUTTON_ID.to_owned()),
        |value, context| handle_tile_button(context, value),
    );
    install_once!(TILE_BUTTON_CHANNEL, channel);
    let channel = view.play_to_server_typed::<ItemButtonPress>(
        PayloadId(ITEM_BUTTON_ID.to_owned()),
        |value, context| handle_item_button(context, value),
    );
    install_once!(ITEM_BUTTON_CHANNEL, channel);
    let channel = view.play_to_server_typed::<EntityButtonPress>(
        PayloadId(ENTITY_BUTTON_ID.to_owned()),
        |value, context| handle_entity_button(context, value),
    );
    install_once!(ENTITY_BUTTON_CHANNEL, channel);
}

/// The two tile provider APIs report different host errors.
#[derive(Debug)]
pub enum ButtonOpenError {
    Block(mod_api::BlockEntityError),
    Menu(mod_api::OpenMenuError),
}

// A refused provider leaves the current menu alone. Only a host error fails the payload.
fn finish_button(id: &str, result: Result<bool, ButtonOpenError>) -> Result<(), String> {
    match result {
        Ok(true) => Ok(()),
        Ok(false) => {
            log::trace!("{id}: menu open refused");
            Ok(())
        }
        Err(error) => Err(format!("{id}: {error:?}")),
    }
}

/// PacketTileButtonPress.handle and PacketUtils.blockEntity check the player's access first.
fn handle_tile_button(
    context: &mut dyn IPayloadContext,
    value: TileButtonPress,
) -> Result<(), String> {
    handle_tile_button_with(context, value, crate::to_server::misc::actions())
}

/// Same as [`handle_tile_button`], parameterized by an explicit [`ServerActions`] delegate.
pub fn handle_tile_button_with(
    context: &mut dyn IPayloadContext,
    value: TileButtonPress,
    actions: Option<&dyn crate::to_server::misc::ServerActions>,
) -> Result<(), String> {
    let player = context
        .player()
        .map_err(|error| format!("tile_button: {error:?}"))?;
    let host = context
        .server_host()
        .map_err(|error| format!("tile_button: {error:?}"))?;
    let Some(tile) = utils::accessible_block_entity(host, player, value.pos) else {
        return Ok(());
    };
    let result = match actions {
        Some(actions) => actions.tile_button(host, player, tile, value.button_clicked),
        None if value.button_clicked == ClickedTileButton::BackButton => {
            player.open_menu(host, tile).map_err(ButtonOpenError::Block)
        }
        None => return Err(String::from("tile_button: server actions unavailable")),
    };
    finish_button(TILE_BUTTON_ID, result)
}

/// The item provider resolves and validates the stack in the packet hand before opening.
fn handle_item_button(
    context: &mut dyn IPayloadContext,
    value: ItemButtonPress,
) -> Result<(), String> {
    handle_item_button_with(context, value, crate::to_server::misc::actions())
}

/// Same as [`handle_item_button`], parameterized by an explicit [`ServerActions`] delegate.
pub fn handle_item_button_with(
    context: &mut dyn IPayloadContext,
    value: ItemButtonPress,
    actions: Option<&dyn crate::to_server::misc::ServerActions>,
) -> Result<(), String> {
    let player = context
        .player()
        .map_err(|error| format!("item_button: {error:?}"))?;
    let host = context
        .server_host()
        .map_err(|error| format!("item_button: {error:?}"))?;
    let actions = actions.ok_or("item_button: server actions unavailable")?;
    finish_button(
        ITEM_BUTTON_ID,
        actions.item_button(host, player, value.hand, value.button_clicked),
    )
}

fn handle_entity_button(
    context: &mut dyn IPayloadContext,
    value: EntityButtonPress,
) -> Result<(), String> {
    super::robit::dispatch(
        context,
        value.entity_id,
        super::robit::RobitAction::Open(value.button_clicked),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{GuiType, TankType};
    use crate::to_server::gui::fake::FakePayload;
    use crate::to_server::misc::{DropperTanks, MenuWindows, ModuleConfigTarget, ServerActions};
    use mekanism_api::radial::AnyRadialData;
    use mekanism_api::security::{BLOCK_OWNER, OwnerObject};
    use mekanism_content::filter::FilterManager;
    use mekanism_security::frequency::FrequencyIdentity;
    use mekanism_tile::component::upgrade::TileComponentUpgrade;
    use mod_api::prelude::{BlockEntitiesHost, PlayersHost};
    use mod_api::{
        BlockEntityRef, EquipmentSlot, Hooks, Host, Identifier, PlayerRef, Registrar,
        RegistrationContext, ServerHost, TransactionContext,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    struct SpyActions {
        tile_calls: AtomicUsize,
        item_calls: AtomicUsize,
        tile_result: fn() -> Result<bool, ButtonOpenError>,
        item_result: fn() -> Result<bool, ButtonOpenError>,
    }

    impl SpyActions {
        fn new(
            tile_result: fn() -> Result<bool, ButtonOpenError>,
            item_result: fn() -> Result<bool, ButtonOpenError>,
        ) -> Self {
            Self {
                tile_calls: AtomicUsize::new(0),
                item_calls: AtomicUsize::new(0),
                tile_result,
                item_result,
            }
        }
    }

    impl ServerActions for SpyActions {
        fn add_trusted(&self, _: &mut dyn ServerHost, _: PlayerRef, _: BlockEntityRef, _: &str) {}
        fn dropper_tanks(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: TankType,
        ) -> Option<DropperTanks> {
            None
        }
        fn dump_tank(&self, _: &mut dyn ServerHost, _: PlayerRef, _: TankType, _: i32) {}
        fn open_gui(&self, _: &mut dyn ServerHost, _: PlayerRef, _: GuiType) {}
        fn portable_teleport(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: Hand,
            _: &FrequencyIdentity,
        ) {
        }
        fn radial_data(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: EquipmentSlot,
        ) -> Option<Arc<dyn AnyRadialData>> {
            None
        }
        fn set_radial_mode(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: EquipmentSlot,
            _: &[Identifier],
            _: i32,
        ) {
        }
        fn remove_module(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: BlockEntityRef,
            _: &Identifier,
            _: bool,
        ) {
        }
        fn upgrades(&self, _: &dyn Host, _: BlockEntityRef) -> Option<TileComponentUpgrade> {
            None
        }
        fn transfer_recipe(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: &[(i32, Identifier, i32)],
        ) -> bool {
            false
        }
        fn update_module(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: i32,
            _: &ModuleConfigTarget,
        ) -> Result<(), String> {
            Ok(())
        }
        fn windows(&self, _: &dyn Host, _: PlayerRef) -> Option<MenuWindows> {
            None
        }
        fn tile_button(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: BlockEntityRef,
            _: ClickedTileButton,
        ) -> Result<bool, ButtonOpenError> {
            self.tile_calls.fetch_add(1, Ordering::Relaxed);
            (self.tile_result)()
        }
        fn item_button(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: Hand,
            _: ClickedItemButton,
        ) -> Result<bool, ButtonOpenError> {
            self.item_calls.fetch_add(1, Ordering::Relaxed);
            (self.item_result)()
        }
        fn filters(&self, _: &dyn Host, _: BlockEntityRef) -> Option<Arc<Mutex<FilterManager>>> {
            None
        }
    }

    struct FixedOwner(u128);

    impl OwnerObject for FixedOwner {
        fn owner_uuid(&self, _: &dyn Host) -> Option<u128> {
            Some(self.0)
        }
        fn owner_name(&self, _: &dyn Host) -> Option<String> {
            None
        }
        fn set_owner_uuid(
            &self,
            _: &mut dyn ServerHost,
            _: Option<u128>,
            _: Option<&TransactionContext>,
        ) {
        }
    }

    #[test]
    fn tile_button_blocks_inaccessible_and_missing_tiles_before_delegate() {
        struct OwnerMod(Arc<Mutex<Option<mod_api::BlockKey>>>);
        #[mod_api::__subscriptions]
        impl Hooks for OwnerMod {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                let block = r.block_key("mekanism:security_desk");
                *self.0.lock().unwrap() = Some(block);
                r.block_capability(&BLOCK_OWNER, &block, |_, _, _, _, offer| {
                    offer.offer(|| Box::new(FixedOwner(7)));
                });
            }
        }

        let block_slot = Arc::new(Mutex::new(None));
        let entries = || {
            vec![mod_api::ModEntry::new(
                "mekanism",
                Box::new(OwnerMod(Arc::clone(&block_slot))),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let _block = block_slot.lock().unwrap().unwrap();
            let pos = [3, 64, 3];
            let (mut ctx, _tile) = FakePayload::with_tile(pos);
            let owner = ctx.player;
            ctx.host.join(2, 2);
            let intruder = ctx.host.player(2).unwrap();
            ctx.host.level.set_block(pos, "mekanism:security_desk");
            ctx.host
                .level
                .block_entity(pos)
                .of_type("mekanism:security_desk");
            assert!(ctx.host.block_entity(ctx.host.level.level(), pos).is_some());

            let actions = SpyActions::new(|| Ok(true), || Ok(true));
            let packet = TileButtonPress {
                button_clicked: ClickedTileButton::BackButton,
                pos: BlockPos::new(pos[0], pos[1], pos[2]),
            };

            // Intruder is blocked by `accessible_block_entity` before delegate runs.
            ctx.player = intruder;
            handle_tile_button_with(&mut ctx, packet, Some(&actions)).unwrap();
            assert_eq!(actions.tile_calls.load(Ordering::Relaxed), 0);

            // Missing block entity is ignored without calling delegate.
            ctx.player = owner;
            let missing = TileButtonPress {
                button_clicked: ClickedTileButton::BackButton,
                pos: BlockPos::new(99, 64, 99),
            };
            handle_tile_button_with(&mut ctx, missing, Some(&actions)).unwrap();
            assert_eq!(actions.tile_calls.load(Ordering::Relaxed), 0);

            // Owner reaches delegate exactly once.
            handle_tile_button_with(&mut ctx, packet, Some(&actions)).unwrap();
            assert_eq!(actions.tile_calls.load(Ordering::Relaxed), 1);
        });
    }

    #[test]
    fn item_button_refusal_is_ok_and_host_error_propagates() {
        let (mut ctx, _) = FakePayload::with_tile([0, 64, 0]);
        let packet = ItemButtonPress {
            button_clicked: ClickedItemButton::BackButton,
            hand: Hand::Off,
        };

        let refused = SpyActions::new(|| Ok(false), || Ok(false));
        assert!(handle_item_button_with(&mut ctx, packet, Some(&refused)).is_ok());
        assert_eq!(refused.item_calls.load(Ordering::Relaxed), 1);

        let failed = SpyActions::new(
            || Ok(false),
            || Err(ButtonOpenError::Menu(mod_api::OpenMenuError::NotModMenu)),
        );
        assert!(handle_item_button_with(&mut ctx, packet, Some(&failed)).is_err());
        assert_eq!(failed.item_calls.load(Ordering::Relaxed), 1);
    }
}
