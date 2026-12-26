// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The five payloads a QIO item viewer sends: taking and placing items, the shift-click take, and
//! the crafting window's fill and clear.
//!
//! QIO is package E16's; these payloads are what its windows send. Java's handlers reach the
//! player's open viewer through `containerMenu instanceof QIOItemViewerContainer`; the port finds
//! the network's store through the viewers the dashboard's menu opened it for, and its cursor
//! through the untyped menu handle (`PlayerRef::container_menu`, `MenuRef::cursor`).

use mekanism_api::security::SecurityMode;
use mekanism_menus::selected_window::SelectedWindowData;
use mekanism_qio::crafting::LevelCraftingRecipes;
use mekanism_qio::frequency::QioStore;
use mekanism_qio::menu::{QioItemViewer, ViewerInventory};
use mekanism_security::frequency::manager::with_manager;
use mekanism_security::{FrequencyIdentity, FrequencyType};
use mod_api::wire::{Reader, Wire, WireError, WireSchema, Writer};
use mod_api::{BlockEntityRef, Host, MenuRef};
use mod_api::{
    HostTransaction, IPayloadContext, Identifier, ItemPlace, ItemResource, PayloadId,
    PayloadRegistrar, PlayerRef, ServerHost,
};
use std::sync::{Arc, Mutex};

/// Empty one of the viewer's crafting windows (`PacketQIOClearCraftingWindow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct QioClearCraftingWindow {
    /// Which crafting window (`window`), one of the three the viewer has.
    pub window: i8,
    /// Whether the contents go to the player's inventory (`true`) or the QIO (`false`)
    /// (`toPlayerInv`).
    pub to_player_inv: bool,
}

/// The payload's channel (`PacketQIOClearCraftingWindow.TYPE`).
pub const QIO_CLEAR_ID: &str = "mekanism:clear_qio";

/// One source of an item for a crafting window slot (`QIOCraftingTransferHelper.SingularItemTypeSource`).
///
/// The codec writes one byte for the source slot, and the id `-1` means "from the QIO", where a
/// UUID follows. When the transfer moves as many items as possible (`transferMultiple`), the count
/// is written too; otherwise both the count and the list size are implied to be one, which is how
/// Mekanism keeps the common case small. [`QioFillCraftingWindow`]'s codec is the one that knows
/// whether they are on the wire, so it writes these fields itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SingularItemTypeSource {
    /// The source slot, or `None` when the item comes from the QIO frequency (`-1` on the wire).
    pub source_slot: Option<i8>,
    /// The UUID of the QIO entry, present exactly when `source_slot` is `None`.
    pub qio_source: Option<u128>,
    /// How many items this source contributes (`getUsed`), `1` when the count is not written.
    pub used: i32,
}

impl SingularItemTypeSource {
    /// A source in the player's crafting window or inventory (`new SingularItemTypeSource(byte,
    /// int)`).
    pub const fn from_slot(slot: i8, used: i32) -> Self {
        Self {
            source_slot: Some(slot),
            qio_source: None,
            used,
        }
    }

    /// A source in the QIO frequency (`new SingularItemTypeSource(UUID, int)`).
    pub const fn from_qio(uuid: u128, used: i32) -> Self {
        Self {
            source_slot: None,
            qio_source: Some(uuid),
            used,
        }
    }
}

/// Fill a QIO crafting window from a recipe (`PacketQIOFillCraftingWindow`).
///
/// The codec is written by hand (`STREAM_CODEC` is `ofMember`): the counts and list sizes are only
/// on the wire when `transfer_multiple` is set, and a QIO source appends its UUID where a slot
/// number would be. [`Self::to_wire`] and [`Self::from_wire`] are that layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QioFillCraftingWindow {
    /// The recipe to fill from (`recipeID`).
    pub recipe_id: Identifier,
    /// Whether the transfer moves as many items as possible, which is what puts the per-source
    /// counts and list sizes on the wire (`transferMultiple`).
    pub transfer_multiple: bool,
    /// Whether surplus items are rejected instead of going to the inventory
    /// (`rejectToInventory`).
    pub reject_to_inventory: bool,
    /// One entry per crafting slot: the target slot, then its sources (`sources`, a
    /// `Byte2ObjectMap`).
    pub sources: Vec<(i8, Vec<SingularItemTypeSource>)>,
    /// The transfer's id, `-1` when the sender does not want a reply (`transferId`).
    pub transfer_id: i32,
}

impl Wire for QioFillCraftingWindow {
    const MIN: usize = 12;

    fn describe(schema: &mut WireSchema) -> u64 {
        let mut hash = <Identifier as Wire>::describe(schema);
        for part in [
            <u8 as Wire>::describe(schema),
            <u8 as Wire>::describe(schema),
            <i8 as Wire>::describe(schema),
            <i8 as Wire>::describe(schema),
            <i32 as Wire>::describe(schema),
            <i32 as Wire>::describe(schema),
            <u128 as Wire>::describe(schema),
            <i32 as Wire>::describe(schema),
        ] {
            hash = WireSchema::mix(hash, part);
        }
        hash
    }

    fn put(&self, out: &mut Writer) {
        out.put(&self.recipe_id);
        out.put(&u8::from(self.transfer_multiple));
        out.put(&u8::from(self.reject_to_inventory));
        // "This should always be at most 9": the slot count is one byte.
        out.put(&(self.sources.len() as i8));
        for (target_slot, slot_sources) in &self.sources {
            out.put(target_slot);
            if self.transfer_multiple {
                out.put(&(slot_sources.len() as i32));
            }
            for source in slot_sources {
                out.put(&source.source_slot.unwrap_or(-1));
                if self.transfer_multiple {
                    out.put(&source.used);
                }
                match (source.source_slot, source.qio_source) {
                    (None, Some(id)) => out.put(&id),
                    (Some(slot), None) if slot != -1 => {}
                    _ => {
                        out.fail(WireError::Invalid("invalid QIO transfer source"));
                        return;
                    }
                }
            }
        }
        out.put(&self.transfer_id);
    }

    fn take(input: &mut Reader<'_>) -> Result<Self, WireError> {
        let recipe_id: Identifier = input.take()?;
        let transfer_multiple = input.take::<u8>()? != 0;
        let reject_to_inventory = input.take::<u8>()? != 0;
        let slot_count = input.take::<i8>()?;
        if !(0..=9).contains(&slot_count) {
            return Err(WireError::Invalid("invalid crafting slot count"));
        }
        let mut sources = Vec::with_capacity(slot_count as usize);
        for _ in 0..slot_count {
            let target_slot: i8 = input.take()?;
            let sub_sources = if transfer_multiple {
                let count: i32 = input.take()?;
                if count < 0 {
                    return Err(WireError::Invalid("a negative crafting source count"));
                }
                count
            } else {
                1
            };
            let mut slot_sources = Vec::new();
            for _ in 0..sub_sources {
                let source_slot: i8 = input.take()?;
                let used = if transfer_multiple {
                    input.take::<i32>()?
                } else {
                    1
                };
                if source_slot == -1 {
                    slot_sources.push(SingularItemTypeSource::from_qio(
                        input.take::<u128>()?,
                        used,
                    ));
                } else {
                    slot_sources.push(SingularItemTypeSource::from_slot(source_slot, used));
                }
            }
            sources.push((target_slot, slot_sources));
        }
        let transfer_id: i32 = input.take()?;
        Ok(Self {
            recipe_id,
            transfer_multiple,
            reject_to_inventory,
            sources,
            transfer_id,
        })
    }
}

/// The payload's channel (`PacketQIOFillCraftingWindow.TYPE`).
pub const QIO_FILL_ID: &str = "mekanism:fill_qio";

/// Put part of the carried stack into the QIO frequency (`PacketQIOItemViewerSlotPlace`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct QioSlotPlace {
    /// How many to place (`count`).
    pub count: i32,
}

/// The payload's channel (`PacketQIOItemViewerSlotPlace.TYPE`).
pub const QIO_PLACE_ID: &str = "mekanism:qio_place";

/// Take items of one type out of the QIO frequency onto the cursor (`PacketQIOItemViewerSlotTake`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct QioSlotTake {
    /// The QIO entry's UUID (`typeUUID`).
    pub type_uuid: u128,
    /// How many to take (`count`).
    pub count: i32,
}

/// The payload's channel (`PacketQIOItemViewerSlotTake.TYPE`).
pub const QIO_TAKE_ID: &str = "mekanism:qio_take";

/// Shift-click a QIO entry into the player's inventory (`PacketQIOItemViewerSlotShiftTake`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct QioSlotShiftTake {
    /// The QIO entry's UUID (`typeUUID`).
    pub type_uuid: u128,
}

/// The payload's channel (`PacketQIOItemViewerSlotShiftTake.TYPE`).
pub const QIO_SHIFT_TAKE_ID: &str = "mekanism:qio_shift_take";

payload_token!(
    QIO_CLEAR_CHANNEL,
    qio_clear_crafting_window_channel,
    QioClearCraftingWindow,
    ToServer
);
payload_token!(
    QIO_FILL_CHANNEL,
    qio_fill_crafting_window_channel,
    QioFillCraftingWindow,
    ToServer
);
payload_token!(
    QIO_PLACE_CHANNEL,
    qio_slot_place_channel,
    QioSlotPlace,
    ToServer
);
payload_token!(
    QIO_TAKE_CHANNEL,
    qio_slot_take_channel,
    QioSlotTake,
    ToServer
);
payload_token!(
    QIO_SHIFT_TAKE_CHANNEL,
    qio_slot_shift_take_channel,
    QioSlotShiftTake,
    ToServer
);

/// Registers the five QIO payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_server_typed::<QioClearCraftingWindow>(
        PayloadId(QIO_CLEAR_ID.to_owned()),
        |value, context| handle_qio_clear(context, value),
    );
    install_once!(QIO_CLEAR_CHANNEL, channel);
    let channel = view.play_to_server_typed::<QioFillCraftingWindow>(
        PayloadId(QIO_FILL_ID.to_owned()),
        |value, context| handle_qio_fill(context, value),
    );
    install_once!(QIO_FILL_CHANNEL, channel);
    let channel = view.play_to_server_typed::<QioSlotPlace>(
        PayloadId(QIO_PLACE_ID.to_owned()),
        |value, context| handle_qio_place(context, value),
    );
    install_once!(QIO_PLACE_CHANNEL, channel);
    let channel = view.play_to_server_typed::<QioSlotTake>(
        PayloadId(QIO_TAKE_ID.to_owned()),
        |value, context| handle_qio_take(context, value),
    );
    install_once!(QIO_TAKE_CHANNEL, channel);
    let channel = view.play_to_server_typed::<QioSlotShiftTake>(
        PayloadId(QIO_SHIFT_TAKE_ID.to_owned()),
        |value, context| handle_qio_shift_take(context, value),
    );
    install_once!(QIO_SHIFT_TAKE_CHANNEL, channel);
}

/// The dashboard data installed on a single server opening.
pub struct ViewerOpening {
    pub viewer: QioItemViewer,
    pub store: Option<Arc<QioStore>>,
    pub entity: BlockEntityRef,
    pub frequency: Arc<mekanism_tile::component::frequency::TileComponentFrequency>,
    pub identity: Option<FrequencyIdentity>,
    pub recipes: Arc<LevelCraftingRecipes>,
    pub inventory: ViewerInventory,
}

fn selected_window(
    host: &dyn Host,
    menu: MenuRef,
    player: PlayerRef,
) -> Result<Option<SelectedWindowData>, String> {
    let attachments =
        mekanism_menus::live::menu_attachments().ok_or("missing menu registration")?;
    Ok(attachments
        .get(host, menu)
        .map_err(|e| format!("{e:?}"))?
        .and_then(|opening| opening.selected().of(player.uuid())))
}

impl ViewerOpening {
    pub fn valid(&self, host: &dyn ServerHost, player: PlayerRef) -> bool {
        if self.entity.position(host).is_none()
            || self.frequency.identity(FrequencyType::Qio) != self.identity
            || self.store.as_ref().is_some_and(|store| store.removed())
        {
            return false;
        }
        let Some(identity) = &self.identity else {
            return true;
        };
        let mode = mekanism_security::frequency::identity::from_security_mode_name(
            identity.security_mode(),
        );
        mode == SecurityMode::Public
            || identity.owner_uuid() == Some(player.uuid())
            || with_manager(|manager| {
                manager.is_trusted(mode, identity.owner_uuid(), player.uuid())
            }) == Some(true)
    }

    pub fn selected(
        &self,
        host: &dyn Host,
        menu: MenuRef,
        player: PlayerRef,
    ) -> Result<Option<SelectedWindowData>, String> {
        selected_window(host, menu, player)
    }

    pub fn refresh(&self, host: &mut dyn ServerHost, index: usize) -> Result<(), String> {
        let grid = self.viewer.window(index).ok_or("missing crafting window")?;
        for i in 0..9 {
            grid.input_slot(i)
                .refresh_container(host)
                .map_err(|e| format!("{e:?}"))?;
        }
        grid.output_slot()
            .base()
            .refresh_container(host)
            .map_err(|e| format!("{e:?}"))?;
        grid.tick(host);
        Ok(())
    }
}

/// Portable viewers authorize storage operations only. They can never satisfy
/// current(), which grants access to the tile's writable crafting windows.
pub trait PortableAccess: Send + Sync {
    fn authorized_store(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
    ) -> Option<Arc<QioStore>>;
}

#[derive(Clone)]
enum Binding {
    Tile(Arc<ViewerOpening>),
    Portable(Arc<dyn PortableAccess>),
}

type ViewerKey = mod_api::AttachmentKey<Option<Binding>>;
static VIEWER_KEY: Mutex<Option<ViewerKey>> = Mutex::new(None);

pub fn register_viewer(registrar: &mut dyn mod_api::Registrar) -> Result<(), String> {
    let key = registrar.register_attachment_type(mod_api::AttachmentDescriptor::new(
        "mekanism:qio_viewer",
        || None,
    ))?;
    *VIEWER_KEY.lock().unwrap() = Some(key);
    Ok(())
}

pub fn bind(
    host: &mut dyn ServerHost,
    menu: MenuRef,
    value: Arc<ViewerOpening>,
) -> Result<(), String> {
    bind_view(host, menu, Binding::Tile(value))
}

pub fn bind_portable(
    host: &mut dyn ServerHost,
    menu: MenuRef,
    value: Arc<dyn PortableAccess>,
) -> Result<(), String> {
    bind_view(host, menu, Binding::Portable(value))
}

fn bind_view(host: &mut dyn ServerHost, menu: MenuRef, value: Binding) -> Result<(), String> {
    let key = VIEWER_KEY
        .lock()
        .unwrap()
        .clone()
        .ok_or("missing QIO viewer registration")?;
    key.set(host, menu.holder(), Some(value))
        .map_err(|e| format!("{e:?}"))
}

fn binding(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Result<Option<(MenuRef, Binding)>, String> {
    let Some(menu) = player.container_menu(host) else {
        return Ok(None);
    };
    if player.is_spectator(host) != Some(false) || menu.still_valid(host) != Some(true) {
        return Ok(None);
    }
    let key = VIEWER_KEY
        .lock()
        .unwrap()
        .clone()
        .ok_or("missing QIO viewer registration")?;
    let value = key
        .read(host, menu.holder(), |value| value.cloned().flatten())
        .map_err(|e| format!("{e:?}"))?;
    Ok(value.map(|value| (menu, value)))
}

pub fn current(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Result<Option<(MenuRef, Arc<ViewerOpening>)>, String> {
    let Some((menu, Binding::Tile(view))) = binding(host, player)? else {
        return Ok(None);
    };
    Ok(valid_tile(host, player, view).map(|view| (menu, view)))
}

fn valid_tile(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    view: Arc<ViewerOpening>,
) -> Option<Arc<ViewerOpening>> {
    Some(view).filter(|opening| {
        opening.valid(host, player)
            && opening.entity.position(host).is_some_and(|[x, y, z]| {
                crate::utils::accessible_block_entity(host, player, mod_api::BlockPos::new(x, y, z))
                    == Some(opening.entity)
            })
    })
}

fn storage(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Result<Option<(MenuRef, Arc<QioStore>)>, String> {
    let Some((menu, view)) = binding(host, player)? else {
        return Ok(None);
    };
    let store = match view {
        Binding::Tile(view) => valid_tile(host, player, view).and_then(|view| view.store.clone()),
        Binding::Portable(view) => view.authorized_store(host, player),
    };
    Ok(store.map(|store| (menu, store)))
}

fn handle_qio_clear(
    context: &mut dyn IPayloadContext,
    value: QioClearCraftingWindow,
) -> Result<(), String> {
    let player = context.player().map_err(|e| format!("{e:?}"))?;
    let host = context.server_host().map_err(|e| format!("{e:?}"))?;
    let Some((menu, opening)) = current(host, player)? else {
        return Ok(());
    };
    if let Some(grid) = QioItemViewer::selected_crafting_grid(opening.selected(host, menu, player)?)
        && grid as i8 == value.window
    {
        opening.refresh(host, grid)?;
        opening
            .viewer
            .clear_crafting_window(
                host,
                grid,
                value.to_player_inv,
                &opening.inventory,
                &opening.inventory.slots,
            )
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn handle_qio_fill(
    context: &mut dyn IPayloadContext,
    value: QioFillCraftingWindow,
) -> Result<(), String> {
    use mekanism_qio::transfer::SingularItemTypeSource as Source;
    let result = (|| {
        let player = context.player().map_err(|e| format!("{e:?}"))?;
        let host = context.server_host().map_err(|e| format!("{e:?}"))?;
        let Some((menu, opening)) = current(host, player)? else {
            return Ok(false);
        };
        let Some(grid) =
            QioItemViewer::selected_crafting_grid(opening.selected(host, menu, player)?)
        else {
            return Ok(false);
        };
        let mut targets = Vec::new();
        for (at, sources) in value.sources {
            if !(0..9).contains(&at) || targets.iter().any(|(slot, _)| *slot == at as u8) {
                return Ok(false);
            }
            let mut parts = Vec::new();
            for source in sources {
                if source.used <= 0 {
                    return Ok(false);
                }
                parts.push(match (source.source_slot, source.qio_source) {
                    (Some(i @ 0..=44), None) => Source::slot(i, source.used),
                    (None, Some(id)) => Source::network(id, source.used),
                    _ => return Ok(false),
                });
            }
            targets.push((at as u8, parts));
        }
        opening.refresh(host, grid)?;
        opening
            .viewer
            .fill(
                host,
                grid,
                &opening.inventory,
                &opening.inventory.slots,
                opening.recipes.as_ref(),
                opening.recipes.token(&value.recipe_id),
                &targets,
                value.reject_to_inventory,
            )
            .map_err(|e| e.to_string())
    })();
    if value.transfer_id != -1 {
        crate::to_client::misc::send_reply(context, value.transfer_id, matches!(result, Ok(true)))
            .ok_or("missing transfer result channel")?
            .map_err(|e| format!("{e:?}"))?;
    }
    result.map(|_| ())
}

fn handle_qio_place(context: &mut dyn IPayloadContext, value: QioSlotPlace) -> Result<(), String> {
    let player = context.player().map_err(|e| format!("{e:?}"))?;
    let host = context.server_host().map_err(|e| format!("{e:?}"))?;
    if let Some((menu, store)) = storage(host, player)? {
        place_from(host, &store, &menu.cursor(), value.count);
    }
    Ok(())
}

fn handle_qio_take(context: &mut dyn IPayloadContext, value: QioSlotTake) -> Result<(), String> {
    let player = context.player().map_err(|e| format!("{e:?}"))?;
    let host = context.server_host().map_err(|e| format!("{e:?}"))?;
    if let Some((menu, store)) = storage(host, player)? {
        take_into(host, &store, &menu.cursor(), value.type_uuid, value.count);
    }
    Ok(())
}

fn handle_qio_shift_take(
    context: &mut dyn IPayloadContext,
    value: QioSlotShiftTake,
) -> Result<(), String> {
    let player = context.player().map_err(|e| format!("{e:?}"))?;
    let host = context.server_host().map_err(|e| format!("{e:?}"))?;
    if let Some((menu, store)) = storage(host, player)? {
        let inventory = ViewerInventory::new(host, menu).ok_or("missing player slots")?;
        let selected = selected_window(host, menu, player)?;
        QioItemViewer::shift_take_from(
            &store,
            host,
            &inventory,
            &inventory.slots,
            selected.as_ref(),
            value.type_uuid,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// `PacketQIOItemViewerSlotPlace`'s body: put up to `count` of the cursor's stack into `store`.
///
/// From `PacketQIOItemViewerSlotPlace.java:26-47`: nothing for an empty cursor or a count that is
/// not positive, `min(count, curStack.count())` added, and the cursor shrunk by what the network
/// took inside the same transaction.
fn place_from(host: &mut dyn ServerHost, store: &Arc<QioStore>, cursor: &ItemPlace, count: i32) {
    let Some(Some(stack)) = cursor.with_stack(host, |stack| stack.project()) else {
        return;
    };
    if count <= 0 || stack.count() == 0 {
        return;
    }
    let to_add = count.min(stack.count() as i32);
    let resource = ItemResource::of(&stack);
    let outcome = host.transaction(|host, tx| -> Result<(), String> {
        let placed = store
            .add_item(host, tx, &resource, to_add)
            .map_err(|error| format!("qio_place: {error:?}"))?;
        if placed > 0 {
            let taken = cursor
                .extract(host, tx, &resource, placed as u32)
                .map_err(|error| format!("qio_place: {error:?}"))?;
            if taken != placed as u32 {
                return Err("short QIO cursor extraction".into());
            }
        }
        Ok(())
    });
    if let Err(error) = outcome {
        log::debug!("mekanism: the QIO place did not commit: {error:?}");
    }
}

/// `PacketQIOItemViewerSlotTake`'s body: take up to `count` of `store`'s `uuid` onto the cursor.
///
/// From `PacketQIOItemViewerSlotTake.java:31-65`: the count is clamped to the stack size minus what
/// the cursor already holds, the two must be the same item (`areItemsStackable`), and the cursor
/// grows by what the network gave inside the same transaction.
fn take_into(
    host: &mut dyn ServerHost,
    store: &Arc<QioStore>,
    cursor: &ItemPlace,
    uuid: u128,
    count: i32,
) {
    let Some(item_type) = store.lookup().resolved_type_by_uuid(uuid) else {
        return;
    };
    let held = cursor.amount(host);
    let max_stack = mekanism_qio::menu::stack_size(host, &item_type) as u32;
    let to_remove = count.min(max_stack.saturating_sub(held) as i32);
    if to_remove <= 0 {
        return;
    }
    let stackable = held == 0
        || cursor.with_stack(host, |stack| {
            stack
                .project()
                .is_some_and(|stack| item_type.matches(&stack))
        }) == Some(true);
    if !stackable {
        return;
    }
    let outcome = host.transaction(|host, tx| -> Result<(), String> {
        let extracted = store
            .remove_by_type(host, tx, &item_type, to_remove)
            .map_err(|error| format!("qio_take: {error:?}"))?;
        if extracted > 0 {
            let moved = cursor
                .insert(host, tx, &item_type, extracted as u32)
                .map_err(|error| format!("qio_take: {error:?}"))?;
            if moved as i32 != extracted {
                // Nothing is voided: the extraction is rolled back with the short insert.
                return Err(String::from("the cursor could not take what was extracted"));
            }
        }
        Ok(())
    });
    if let Err(error) = outcome {
        log::debug!("mekanism: the QIO take did not commit: {error:?}");
    }
}
