// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! QIO crafting window actions and the Portable QIO Dashboard close/back boundary (package P70).
//!
//! - Placed dashboard crafting across all three independent grids (`QIOCraftingWindow.java:190-228,
//!   439-443`): select/close payloads, single-take and shift-craft dispatch, clear/fill dispatch,
//!   and explicit `GAP(B5)` refusal for unavailable recipe introspection.
//! - Portable QIO Dashboard close/back boundary (`PortableQIODashboardInventory.java:31-56`,
//!   `PortableQIODashboardContainer.java:128-146`, `GAP(B5)`): validates the exact held opening
//!   stack so replacing or swapping the held item keeps the replacement completely safe, closes
//!   the viewer cleanly, and explicitly refuses unsafe Back / mutable bound-hand grid writes
//!   without mutating the held stack or replacing the active menu.

use mekanism_api::security::TypedSecurityUtils;
use mekanism_components::HostComponentCodec;
use mekanism_components::qio::{PORTABLE_DASHBOARD_TOTAL_SLOTS, PortableDashboardContents};
use mekanism_components::registry::descriptors;
use mekanism_items::item::frequency::{
    HeldItemWindow, PortableDashboardView, open_held_item_window,
};
use mekanism_menus::container_type::ids::PORTABLE_QIO_DASHBOARD;
use mekanism_menus::selected_window::{SelectedWindowData, WindowType};
use mekanism_network::to_client::qio::PortableSnapshot;
use mekanism_network::to_client::qio::send_kill_item_viewer;
use mekanism_network::to_server::button::{ButtonOpenError, ClickedItemButton};
use mekanism_network::to_server::misc::{MenuWindows, select_window};
use mekanism_network::to_server::qio::PortableAccess;
use mekanism_network::to_server::qio::ViewerOpening;
use mekanism_qio::crafting::{CraftingInput, CraftingRecipes};
use mekanism_qio::crafting::{
    LevelCraftingRecipes, MAX_CRAFTING_WINDOWS, RecipeIntrospectionRefusal, SLOTS_PER_WINDOW,
};
use mekanism_qio::frequency::QioStore;
use mekanism_qio::menu::QioItemViewer;
use mekanism_qio::transfer::SingularItemTypeSource;
use mekanism_security::frequency::{FrequencyManager, manager::with_manager};
use mekanism_security::security::{ItemSecurityUtils, SecurityUtils, protection_allowed};
use mekanism_security::{Frequency, FrequencyIdentity, FrequencyType};
use mekanism_util::item_access::player_hand_access;
use mod_api::{Hand, Host, Identifier, ItemPlace, ItemStack, MenuRef, PlayerRef, ServerHost};
use mod_api::{
    HostSide, InteractionResult, ItemPart, ItemResource, MenuSlotPlace, ResourceHandler,
};
use std::sync::{Arc, LazyLock};

pub(crate) fn register_portable_dashboard(registrar: &mut dyn mod_api::Registrar) {
    use mekanism_api::security::{ITEM_OWNER, OwnerObject};
    let key = registrar.item_key(PORTABLE_QIO_DASHBOARD);
    registrar.item_part(key, PortableUse);
    registrar.item_capability(&ITEM_OWNER, PORTABLE_QIO_DASHBOARD, |host, place| {
        crate::personal::ItemSecurityObject::from_place(host, place.clone())
            .map(|owner| Box::new(owner) as Box<dyn OwnerObject>)
    });
    registrar.item_capability(
        &mod_api::ITEM_ITEMS,
        PORTABLE_QIO_DASHBOARD,
        |host, place| {
            let ItemPlace::PlayerHand { player, .. } = place else {
                return None;
            };
            let level = host.player(*player)?.level(host)?;
            let resource = place.resource(host)?;
            static CONTENTS: LazyLock<mod_api::ComponentId> = LazyLock::new(|| {
                mod_api::ComponentId::new(descriptors::QIO_DASHBOARD.id())
                    .expect("dashboard component id")
            });
            let contents = match resource.value(host, &CONTENTS) {
                Some(tag) => Some(descriptors::QIO_DASHBOARD.decode(host, &tag)?),
                None => None,
            };
            Some(Box::new(PortableSlots { contents, level })
                as Box<dyn ResourceHandler<ItemResource>>)
        },
    );
}

#[derive(Clone, Copy)]
struct PortableUse;

pub(crate) struct LinkedDashboard {
    guard: PortableHandGuard,
    pub(crate) identity: FrequencyIdentity,
    pub(crate) store: Arc<QioStore>,
}

fn resolve_store(
    manager: &mut FrequencyManager,
    host: &dyn ServerHost,
    player: u128,
    identity: &FrequencyIdentity,
) -> Option<Arc<QioStore>> {
    use mekanism_api::security::SecurityMode;
    use mekanism_security::frequency::identity::from_security_mode_name;
    let mode = from_security_mode_name(identity.security_mode());
    if mode != SecurityMode::Public
        && identity.owner_uuid() != Some(player)
        && !manager.is_trusted(mode, identity.owner_uuid(), player)
    {
        return None;
    }
    let frequency = manager.frequency::<mekanism_qio::frequency::QioFrequency>(
        host,
        FrequencyType::Qio,
        identity,
        Some(player),
    )?;
    // A lookup by name alone can return a different owner's network.
    (frequency.base().identity().as_ref() == Some(identity) && !frequency.store().removed())
        .then(|| frequency.store().clone())
}

impl PortableAccess for LinkedDashboard {
    fn authorized_store(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
    ) -> Option<Arc<QioStore>> {
        if self.guard.player != player || player.is_spectator(host) != Some(false) {
            return None;
        }
        self.guard.validate(host).ok()?;
        let live =
            with_manager(|manager| resolve_store(manager, host, player.uuid(), &self.identity))??;
        Arc::ptr_eq(&live, &self.store).then_some(live)
    }
}

fn portable_snapshot(store: &QioStore, name: String, hand: Hand) -> Option<Vec<u8>> {
    let snapshot = PortableSnapshot {
        name,
        items: crate::server::viewer_items(store, store.stored_uuid_counts())?,
        count_capacity: store.total_count_capacity(),
        type_capacity: store.total_type_capacity(),
    };
    let mut out = mod_api::wire::Writer::new();
    // ModMenuOpen::extra shares its 32 KiB with the target prefix. Refuse
    // before replacing the active window if the complete inventory won't fit.
    let prefix = mekanism_menus::container_type::ContainerTarget::Item { hand }.to_bytes();
    out.limit(32 * 1024 - prefix.len());
    out.put(&Some(snapshot));
    if out.error().is_some() {
        return None;
    }
    Some(out.into_bytes())
}

#[mod_api::sunrise_part]
impl ItemPart for PortableUse {
    fn use_item(
        &self,
        side: HostSide<'_>,
        event: &mut mod_api::UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = side else {
            return Some(InteractionResult::SuccessServer);
        };
        let player = host.player(event.player)?;
        if mekanism_items::parts::clicked_hand(host, player, event.hand, event.stack).is_none() {
            return Some(InteractionResult::Fail);
        }
        // ItemPortableQIODashboard.use claims on the first click. Bind the live menu
        // after claim_or_open_gui commits, as a staged MenuRef cannot back slots.
        let mut open = false;
        let result = ItemSecurityUtils::get().claim_or_open_gui(
            host,
            player,
            event.hand,
            |_, _, _, _, _| open = true,
        );
        if !open || result != InteractionResult::SuccessServer {
            return Some(result);
        }
        let hand = event.hand;
        let mut linked = None;
        let opened = open_held_item_window(
            host,
            player,
            hand,
            HeldItemWindow::Back,
            |host, _, place| {
                let resource = place.resource(host)?;
                let bulk_data = if resource
                    .value(host, &mod_api::ComponentId::new("mekanism:qio_frequency")?)
                    .is_some()
                {
                    let guard = PortableHandGuard::capture(host, player, hand).ok()?;
                    let identity = guard
                        .opening_stack
                        .get(&descriptors::QIO_FREQUENCY)?
                        .identity?;
                    let FrequencyIdentity::Named { ref name, .. } = identity else {
                        return None;
                    };
                    if player.is_spectator(host) != Some(false) {
                        return None;
                    }
                    let store = with_manager(|manager| {
                        resolve_store(manager, host, player.uuid(), &identity)
                    })??;
                    let bytes = portable_snapshot(&store, name.clone(), hand)?;
                    linked = Some(Arc::new(LinkedDashboard {
                        guard,
                        identity,
                        store,
                    }));
                    bytes
                } else {
                    vec![u8::from(false)]
                };
                Some(PortableDashboardView {
                    bulk_data,
                    results: std::array::from_fn(|window| MenuSlotPlace::HeldItem {
                        hand,
                        slot: PORTABLE_DASHBOARD_TOTAL_SLOTS + window,
                    }),
                })
            },
        );
        Some(match opened {
            Ok(Some(menu)) => {
                if let Some(view) = linked
                    && !crate::server::install_portable(host, player, menu, view)
                {
                    menu.close_container(host);
                    return Some(InteractionResult::Fail);
                }
                InteractionResult::SuccessServer
            }
            Ok(None) => InteractionResult::Fail,
            Err(error) => {
                log::warn!("portable dashboard open refused: {error:?}");
                InteractionResult::Fail
            }
        })
    }
}

// GAP(B5): the opening stack is immutable. Expose the real component and the
// level's recipe outputs, but refuse transfers that would invalidate the binding.
struct PortableSlots {
    contents: Option<PortableDashboardContents>,
    level: mod_api::LevelRef,
}

impl PortableSlots {
    fn result(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemStack> {
        let window = index.checked_sub(PORTABLE_DASHBOARD_TOTAL_SLOTS)?;
        let slots = self
            .contents
            .as_ref()?
            .contents()
            .as_chunks::<SLOTS_PER_WINDOW>()
            .0
            .get(window)?;
        let mut grid = CraftingInput::empty();
        for (slot, stack) in slots.iter().enumerate() {
            grid.set(slot, stack.resource().cloned());
        }
        if grid.is_empty() {
            return None;
        }
        Some(
            LevelCraftingRecipes::new(self.level)
                .resolve(host, &grid)?
                .output,
        )
    }
}

impl ResourceHandler<ItemResource> for PortableSlots {
    fn size(&self, _: &mut dyn ServerHost) -> usize {
        PORTABLE_DASHBOARD_TOTAL_SLOTS + MAX_CRAFTING_WINDOWS
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        match self
            .contents
            .as_ref()
            .and_then(|data| data.contents().get(index))
        {
            Some(stack) => stack.resource().cloned(),
            None => self.result(host, index).as_ref().map(ItemResource::of),
        }
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> i64 {
        match self
            .contents
            .as_ref()
            .and_then(|data| data.contents().get(index))
        {
            Some(stack) => stack.amount(),
            None => self
                .result(host, index)
                .map_or(0, |stack| i64::from(stack.count())),
        }
    }
    fn capacity(&self, _: &mut dyn ServerHost, _: usize, _: Option<&ItemResource>) -> i64 {
        0
    }
    fn is_valid(&self, _: &mut dyn ServerHost, _: usize, _: &ItemResource) -> bool {
        false
    }
    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &mod_api::TransactionContext,
        _: usize,
        _: &ItemResource,
        _: u32,
    ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::TransactionError::InvalidContext);
        }
        Ok(0)
    }
    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &mod_api::TransactionContext,
        _: usize,
        _: &ItemResource,
        _: u32,
    ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::TransactionError::InvalidContext);
        }
        Ok(0)
    }
}

/// Which result click a player performed on the selected QIO crafting grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QioCraftAction {
    /// Ordinary left/right click delivering one craft onto the player's menu cursor
    /// (`QIOCraftingWindow.performCraft(Player, ItemStack, int)`).
    TakeSingle,
    /// Shift-click crafting into hotbar and main inventory
    /// (`QIOCraftingWindow.performCraft(Player, List<HotBarSlot>, List<MainInventorySlot>)`).
    ShiftCraft,
}

/// Outcome of dispatching a craft on a QIO dashboard viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QioCraftOutcome {
    /// At least one craft committed on `grid` (or shift-craft ran on `grid`).
    Crafted { grid: usize },
    /// The selected grid had no craftable recipe or cursor/inventory could not accept the output.
    NotCraftable { grid: usize },
    /// No crafting grid (`WindowType::Crafting`, index `0..3`) is currently selected.
    NoSelectedGrid,
    /// The viewer opening is no longer valid (stale tile, switched/removed frequency, or lost trust).
    ViewerInvalid,
}

/// Typed errors returned by QIO crafting window action helpers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QioActionError {
    /// Requested crafting grid index is outside `0..MAX_CRAFTING_WINDOWS`.
    GridOutOfRange(u8),
    /// The menu does not declare `WindowType::Crafting`.
    CraftingWindowUndeclared,
    /// Refreshing the crafting grid container or performing a transfer failed.
    Failed(String),
}

/// Explicit refusal reasons at the Portable QIO Dashboard close/back boundary
/// (`PortableQIODashboardInventory.java:31-56`, `PortableQIODashboardContainer.java:128-146`,
/// `GAP(B5)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortableDashboardRefusal {
    /// The held hand is empty, stacked (`count != 1`), not a portable QIO dashboard, or was
    /// replaced / moved since the session opened (`PortableQIODashboardContainer.stillValid`).
    HeldStackReplaced,
    /// The player is not permitted to access the held dashboard (`canPlayerAccess`).
    AccessDenied,
    /// `GAP(B5)`: Sunrise's `MenuSlotPlace::HeldItem` and `OpeningItem::stack_matches` compare
    /// `mekanism:qio_dashboard` as part of the bound held-item identity
    /// (`native_menu_places.rs:30`), so writing crafting-grid changes back into the held stack
    /// invalidates the opening. Refused before mutating the held stack or replacing the open menu.
    MutableBoundHandUnsupported,
}

/// Outcome of validating a live portable dashboard session on tick or close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortableCloseOutcome {
    /// The original opening stack is still intact in the same hand and accessible.
    StillValid,
    /// The held item was replaced, stacked, removed, or moved to another slot; viewer closed and
    /// replacement item left untouched.
    ClosedHandReplaced,
    /// Security access to the held dashboard was revoked; viewer closed safely.
    ClosedAccessDenied,
}

/// Outcome of handling `PacketItemButtonPress` for held frequency items (`actions::item_button`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemButtonOutcome {
    /// A held-item menu opened cleanly.
    Opened(MenuRef),
    /// Portable QIO Dashboard `Back` refused under `GAP(B5)` while preserving the active window
    /// and leaving the held hand untouched.
    RefusedPortableBack(PortableDashboardRefusal),
    /// Request refused (wrong item, replaced hand, stacked item, or access denied); active menu
    /// preserved.
    Refused,
}

/// Selects one of the three independent QIO crafting grids (`0..MAX_CRAFTING_WINDOWS`) on `menu`
/// (`PacketWindowSelect` -> `MekanismContainer.setSelectedWindow`).
///
/// Rejects out-of-range grid indices and menus that do not declare `WindowType::Crafting` without
/// altering the player's prior selection.
pub fn select_crafting_grid(
    menu: &mut MenuWindows,
    player: u128,
    grid: u8,
) -> Result<SelectedWindowData, QioActionError> {
    if usize::from(grid) >= MAX_CRAFTING_WINDOWS {
        return Err(QioActionError::GridOutOfRange(grid));
    }
    let data = SelectedWindowData::new(WindowType::Crafting, grid as i8);
    if !select_window(menu, player, Some(data)) {
        return Err(QioActionError::CraftingWindowUndeclared);
    }
    Ok(data)
}

/// Clears the player's selected crafting window (`PacketWindowSelect` with `None`, or menu close).
pub fn close_crafting_grid(menu: &mut MenuWindows, player: u128) {
    // Clearing `None` is always accepted by `select_window` (`MekanismContainer.clearSelectedWindow`).
    let _cleared = select_window(menu, player, None);
}

/// Dispatches a crafting result click (`TakeSingle` or `ShiftCraft`) on the player's selected QIO
/// crafting grid (`QIOCraftingWindow.java:190-228, 439-534`).
///
/// Leaves the other two crafting grids untouched.
pub fn craft_selected_grid(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    opening: &ViewerOpening,
    selected: Option<SelectedWindowData>,
    action: QioCraftAction,
) -> Result<QioCraftOutcome, QioActionError> {
    if !opening.valid(host, player) {
        return Ok(QioCraftOutcome::ViewerInvalid);
    }
    let Some(grid) = QioItemViewer::selected_crafting_grid(selected) else {
        return Ok(QioCraftOutcome::NoSelectedGrid);
    };
    opening
        .refresh(host, grid)
        .map_err(QioActionError::Failed)?;
    let inv = &opening.inventory;
    match action {
        QioCraftAction::TakeSingle => {
            if opening
                .viewer
                .take_crafting_result(host, player, selected, inv, &inv.slots)
            {
                Ok(QioCraftOutcome::Crafted { grid })
            } else {
                Ok(QioCraftOutcome::NotCraftable { grid })
            }
        }
        QioCraftAction::ShiftCraft => {
            let Some(window) = opening.viewer.window(grid) else {
                return Err(QioActionError::GridOutOfRange(grid as u8));
            };
            let (hotbar, main): (Vec<_>, Vec<_>) = inv
                .slots
                .iter()
                .cloned()
                .partition(|slot| slot.player_slot().is_some_and(|p| p.inventory_index < 9));
            let before_stat = window
                .output_slot()
                .base()
                .as_item_stack()
                .and_then(|stack| stack.item().id(host).map(str::to_owned))
                .and_then(|id| player.stat(host, mod_api::StatType::Crafted, &id));
            window.perform_craft(host, player, inv, &inv.slots, &hotbar, &main);
            let after_stat = window
                .output_slot()
                .base()
                .as_item_stack()
                .and_then(|stack| stack.item().id(host).map(str::to_owned))
                .and_then(|id| player.stat(host, mod_api::StatType::Crafted, &id));
            if after_stat > before_stat {
                Ok(QioCraftOutcome::Crafted { grid })
            } else {
                Ok(QioCraftOutcome::NotCraftable { grid })
            }
        }
    }
}

/// Clears the selected crafting grid into the player's inventory or QIO frequency
/// (`PacketQIOClearCraftingWindow`, `QIOCraftingWindow.java:266-292`).
pub fn clear_selected_grid(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    opening: &ViewerOpening,
    selected: Option<SelectedWindowData>,
    grid: u8,
    to_player_inv: bool,
) -> Result<bool, QioActionError> {
    if usize::from(grid) >= MAX_CRAFTING_WINDOWS {
        return Err(QioActionError::GridOutOfRange(grid));
    }
    if !opening.valid(host, player) {
        return Ok(false);
    }
    let Some(active) = QioItemViewer::selected_crafting_grid(selected) else {
        return Ok(false);
    };
    if active != usize::from(grid) {
        return Ok(false);
    }
    opening
        .refresh(host, active)
        .map_err(QioActionError::Failed)?;
    opening
        .viewer
        .clear_crafting_window(
            host,
            active,
            to_player_inv,
            &opening.inventory,
            &opening.inventory.slots,
        )
        .map_err(|error| QioActionError::Failed(error.to_string()))?;
    Ok(true)
}

/// Fills the selected crafting grid from QIO/grid/player sources (`PacketQIOFillCraftingWindow`).
pub fn fill_selected_grid(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    opening: &ViewerOpening,
    selected: Option<SelectedWindowData>,
    recipe_id: &Identifier,
    targets: &[(u8, Vec<SingularItemTypeSource>)],
    reject_to_inventory: bool,
) -> Result<bool, QioActionError> {
    if !opening.valid(host, player) {
        return Ok(false);
    }
    let Some(grid) = QioItemViewer::selected_crafting_grid(selected) else {
        return Ok(false);
    };
    opening
        .refresh(host, grid)
        .map_err(QioActionError::Failed)?;
    let token = opening.recipes.token(recipe_id);
    opening
        .viewer
        .fill(
            host,
            grid,
            &opening.inventory,
            &opening.inventory.slots,
            opening.recipes.as_ref(),
            token,
            targets,
            reject_to_inventory,
        )
        .map_err(|error| QioActionError::Failed(error.to_string()))
}

/// Checks whether special-recipe / ingredient-display introspection is available for `recipes`
/// (`GAP(B5)`, Sunrise #5946). Always returns `Err(RecipeIntrospectionRefusal::...)` on this pin.
pub fn check_recipe_introspection(
    host: &dyn Host,
    recipes: &LevelCraftingRecipes,
    recipe: u64,
) -> Result<(), RecipeIntrospectionRefusal> {
    recipes.try_is_special(host, recipe)?;
    recipes.try_slot_candidates(host, recipe, 0)?;
    Ok(())
}

/// Snapshot of the held Portable QIO Dashboard bound to a player's hand at open time
/// (`PortableQIODashboardContainer.java:30-146`, `PortableQIODashboardInventory.java:31-56`).
#[derive(Clone, Debug, PartialEq)]
pub struct PortableHandGuard {
    player: PlayerRef,
    hand: Hand,
    place: ItemPlace,
    opening_stack: ItemStack,
}

impl PortableHandGuard {
    /// Captures the held portable QIO dashboard after validating its slot, count (`== 1`), item ID,
    /// and player security access (`PortableQIODashboardContainer.isValidType` + `canPlayerAccess`).
    pub fn capture(
        host: &mut dyn ServerHost,
        player: PlayerRef,
        hand: Hand,
    ) -> Result<Self, PortableDashboardRefusal> {
        let (place, stack) = read_portable_dashboard(host, player, hand)?;
        Ok(Self {
            player,
            hand,
            place,
            opening_stack: stack,
        })
    }

    /// The hand this guard captured.
    pub const fn hand(&self) -> Hand {
        self.hand
    }

    /// The exact `ItemPlace` bound at capture time.
    pub const fn place(&self) -> &ItemPlace {
        &self.place
    }

    /// Verifies that the player's hand still holds the exact opening dashboard stack at the same
    /// slot and remains accessible.
    ///
    /// Replacing the held item, moving hotbar selection, stacking, or dropping it returns
    /// `Err(PortableDashboardRefusal::HeldStackReplaced)`.
    pub fn validate(&self, host: &mut dyn ServerHost) -> Result<(), PortableDashboardRefusal> {
        let (live_place, live_stack) = read_portable_dashboard(host, self.player, self.hand)?;
        if live_place != self.place || live_stack != self.opening_stack {
            return Err(PortableDashboardRefusal::HeldStackReplaced);
        }
        Ok(())
    }

    /// Prepares the portable dashboard's `Back` view (`PacketItemButtonPress.BACK_BUTTON`).
    ///
    /// First validates that the held stack has not been replaced or revoked, then explicitly
    /// refuses under `GAP(B5)` because writing `mekanism:qio_dashboard` changes the held stack
    /// identity Sunrise validates (`native_menu_places.rs:30`).
    pub fn prepare_back(
        &self,
        host: &mut dyn ServerHost,
    ) -> Result<PortableDashboardView, PortableDashboardRefusal> {
        self.validate(host)?;
        // GAP(B5): PortableQIODashboardInventory.java:31-56 writes crafting inputs back into the
        // held stack's `mekanism:qio_dashboard` component, which invalidates Sunrise's
        // `MenuSlotPlace::HeldItem` / `OpeningItem::stack_matches` identity check.
        Err(PortableDashboardRefusal::MutableBoundHandUnsupported)
    }

    /// Attempts to write a portable crafting-grid input back into the held dashboard stack
    /// (`PortableQIODashboardInventory.java:36-43`).
    ///
    /// Always checks [`Self::validate`] first so a replaced item in hand is never overwritten,
    /// then explicitly refuses under `GAP(B5)` (`MutableBoundHandUnsupported`).
    pub fn write_grid_slot(
        &self,
        host: &mut dyn ServerHost,
        window: usize,
        slot: usize,
        _stack: Option<&ItemStack>,
    ) -> Result<(), PortableDashboardRefusal> {
        self.validate(host)?;
        if window >= MAX_CRAFTING_WINDOWS || slot >= SLOTS_PER_WINDOW {
            return Err(PortableDashboardRefusal::HeldStackReplaced);
        }
        // GAP(B5): Mutable bound-hand component writes invalidate the held menu identity.
        Err(PortableDashboardRefusal::MutableBoundHandUnsupported)
    }

    /// Enforces the portable close/back boundary: if the held item was replaced or access was
    /// revoked, unregisters the viewer from `store`, sends `kill_qio` when an opening token is
    /// live, closes `menu`, and leaves whatever now occupies the player's hand untouched.
    pub fn validate_or_close(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        store: Option<&Arc<QioStore>>,
    ) -> PortableCloseOutcome {
        match self.validate(host) {
            Ok(()) => PortableCloseOutcome::StillValid,
            Err(reason) => {
                if let Some(store) = store {
                    store.close_item_viewer(self.player);
                }
                if let Some(token) = menu.opening(host) {
                    match send_kill_item_viewer(host, self.player, token) {
                        Some(Ok(_)) => {}
                        error => log::debug!("portable QIO close notice refused: {error:?}"),
                    }
                }
                // Already closed is a no-op.
                let _closed = menu.close_container(host);
                match reason {
                    PortableDashboardRefusal::AccessDenied => {
                        PortableCloseOutcome::ClosedAccessDenied
                    }
                    PortableDashboardRefusal::HeldStackReplaced
                    | PortableDashboardRefusal::MutableBoundHandUnsupported => {
                        PortableCloseOutcome::ClosedHandReplaced
                    }
                }
            }
        }
    }
}

/// Coordinator-ready handler for `ServerActions::item_button` (`crates/mekanism/src/actions.rs`).
///
/// - `QioFrequencySelect`: opens `mekanism:qio_frequency_select_item` for a valid held portable
///   QIO dashboard (preserving the current menu on refusal).
/// - `BackButton`: opens `mekanism:portable_teleporter` for a held teleporter, and for a held
///   portable QIO dashboard checks the held hand and explicitly refuses under `GAP(B5)`
///   (`ItemButtonOutcome::RefusedPortableBack`) without replacing the current menu or mutating the
///   held stack.
pub fn handle_item_button(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    button: ClickedItemButton,
) -> Result<ItemButtonOutcome, ButtonOpenError> {
    let window = match button {
        ClickedItemButton::BackButton => HeldItemWindow::Back,
        ClickedItemButton::QioFrequencySelect => HeldItemWindow::QioFrequencySelect,
    };
    let mut portable_refusal = None;
    let opened = open_held_item_window(host, player, hand, window, |host, player, place| {
        let guard = match PortableHandGuard::capture(host, player, hand) {
            Ok(guard) if guard.place() == place => guard,
            Ok(_) => {
                portable_refusal = Some(PortableDashboardRefusal::HeldStackReplaced);
                return None;
            }
            Err(reason) => {
                portable_refusal = Some(reason);
                return None;
            }
        };
        match guard.prepare_back(host) {
            Ok(view) => Some(view),
            Err(reason) => {
                portable_refusal = Some(reason);
                None
            }
        }
    })
    .map_err(ButtonOpenError::Menu)?;

    if let Some(menu) = opened {
        return Ok(ItemButtonOutcome::Opened(menu));
    }
    if let Some(reason) = portable_refusal {
        return Ok(ItemButtonOutcome::RefusedPortableBack(reason));
    }
    Ok(ItemButtonOutcome::Refused)
}

fn read_portable_dashboard(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
) -> Result<(ItemPlace, ItemStack), PortableDashboardRefusal> {
    let place = player_hand_access(host, player, hand)
        .ok_or(PortableDashboardRefusal::HeldStackReplaced)?;
    let stack = place
        .with_stack(host, |view| view.project())
        .flatten()
        .ok_or(PortableDashboardRefusal::HeldStackReplaced)?;
    if stack.count() != 1 || stack.item().id(host) != Some(PORTABLE_QIO_DASHBOARD) {
        return Err(PortableDashboardRefusal::HeldStackReplaced);
    }
    if let Some(owner) = stack.get(&descriptors::OWNER)
        && owner != player.uuid()
        && protection_allowed()
        && !SecurityUtils::get().is_op(host, player)
    {
        return Err(PortableDashboardRefusal::AccessDenied);
    }
    if !ItemSecurityUtils::get().can_access_player(host, player, Some(&place)) {
        return Err(PortableDashboardRefusal::AccessDenied);
    }
    Ok((place, stack))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_components::qio::{DriveCapacity, DriveContents, DriveMetadata};
    use mekanism_menus::container_type::ids::{PORTABLE_TELEPORTER, QIO_FREQUENCY_SELECT_ITEM};
    use mekanism_menus::selected_window::SelectedWindows;
    use mekanism_qio::crafting::{CraftingRecipes, QioCraftingWindow, StoreHandle};
    use mekanism_qio::drive::{QioDriveKey, QioDriveSlot, drive_stack_with};
    use mekanism_qio::frequency::QioFrequency;
    use mekanism_qio::global_lookup::QioGlobalItemLookup;
    use mekanism_qio::menu::ViewerInventory;
    use mekanism_tile::component::frequency::{ManagerBinding, TileComponentFrequency};
    use mekanism_tile::component::host::ComponentHost;
    use mod_api::prelude::*;
    use mod_api::{
        Direction, GameRuleValue, HostTransaction, ItemResource, ModMenuOpen, RecipeMatch,
        StatType, Tag, Text, TransactionError,
    };
    use std::sync::Mutex;

    static MENU_LOCK: Mutex<()> = Mutex::new(());

    fn add_test_drive(
        host: &mut mekanism_test_host::TestHost,
        store: &Arc<QioStore>,
        stone_res: &ItemResource,
    ) {
        let level = host.fake.level.level();
        let drive_res = drive_stack_with(
            stone_res,
            DriveContents::EMPTY,
            DriveMetadata {
                count: 0,
                types: 0,
                capacity: DriveCapacity {
                    count: 1_000,
                    types: 16,
                },
            },
        )
        .unwrap();
        let drive_slot = QioDriveSlot::new(0, 0, 0);
        drive_slot
            .slot()
            .set_contents(LargeResourceStack::of(drive_res.clone(), 1).unwrap(), None)
            .unwrap();
        host.fake.level.block_entity([1, 64, 0]);
        let drive_entity = host.block_entity(level, [1, 64, 0]).unwrap();
        store
            .add_drive(
                host,
                QioDriveKey::new(drive_entity, 0),
                drive_slot,
                &drive_res,
            )
            .unwrap();
    }

    #[test]
    fn linked_snapshot_preserves_item_forms_and_later_updates_win() {
        let _lock = MENU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut host = mekanism_test_host::TestHost::default();
        let id = Identifier::parse("minecraft:stone").unwrap();
        host.fake.registries.resolve_items([id.clone()]).unwrap();
        let stone = ItemStack::of(host.fake.item_key(&id).unwrap());
        let store = QioStore::new(Arc::new(QioGlobalItemLookup::new()));
        add_test_drive(&mut host, &store, &ItemResource::of(&stone));
        let mut marked = stone.clone();
        marked.set_damage(7);
        host.transaction(|host, tx| {
            assert_eq!(
                store
                    .add_item(host, tx, &ItemResource::of(&marked), 13)
                    .unwrap(),
                13
            );
            assert_eq!(
                store
                    .add_item(host, tx, &ItemResource::of(&stone), 4)
                    .unwrap(),
                4
            );
            Ok::<_, ()>(())
        })
        .unwrap();
        let bytes = portable_snapshot(&store, "Workshop".into(), Hand::Off).unwrap();
        let mut client = mekanism_network::to_client::qio::ClientView::default();
        client
            .initialize_bulk(&host, mod_api::wire::Reader::decode(&bytes).unwrap())
            .unwrap();
        assert_eq!(client.frequency_name.as_deref(), Some("Workshop"));
        assert_eq!((client.count_capacity, client.type_capacity), (1000, 16));
        assert_eq!(client.rows.len(), 2);
        assert!(
            client
                .rows
                .iter()
                .any(|row| row.stack == marked && row.count == 13)
        );
        assert!(
            client
                .rows
                .iter()
                .any(|row| row.stack == stone && row.count == 4)
        );
        client.apply(true, Some("Workshop".into()), vec![], 1000, 16);
        client
            .initialize_bulk(&host, mod_api::wire::Reader::decode(&bytes).unwrap())
            .unwrap();
        assert!(client.rows.is_empty());
        assert!(portable_snapshot(&store, "x".repeat(32768), Hand::Main).is_none());
    }

    #[test]
    fn linked_lookup_rechecks_trust_and_never_substitutes_a_namesake() {
        use mekanism_api::security::SecurityMode;
        use mekanism_security::SecurityFrequency;
        let host = mekanism_test_host::TestHost::default();
        let mut manager = FrequencyManager::new(None, &host);
        assert!(manager.ensure::<QioFrequency>(FrequencyType::Qio, &host));
        let mut security = SecurityFrequency::new(2, SecurityMode::Trusted);
        security.add_trusted(1, "viewer");
        manager
            .lookup_for_frequency::<SecurityFrequency>(
                &host,
                FrequencyType::Security,
                SecurityMode::Public,
                None,
            )
            .unwrap()
            .add_frequency(security);
        for mode in [
            SecurityMode::Public,
            SecurityMode::Private,
            SecurityMode::Trusted,
        ] {
            let network = QioFrequency::new(
                "shared",
                Some(2),
                "owner",
                mode,
                Arc::new(QioGlobalItemLookup::new()),
            )
            .unwrap();
            let identity = network.base().identity().unwrap();
            let store = network.store().clone();
            assert!(resolve_store(&mut manager, &host, 1, &identity).is_none());
            manager
                .lookup_for_frequency::<QioFrequency>(&host, FrequencyType::Qio, mode, Some(2))
                .unwrap()
                .add_frequency(network);
            assert!(Arc::ptr_eq(
                &resolve_store(&mut manager, &host, 2, &identity).unwrap(),
                &store
            ));
            let other = resolve_store(&mut manager, &host, 1, &identity);
            if mode == SecurityMode::Private {
                assert!(other.is_none());
            } else {
                assert!(Arc::ptr_eq(&other.unwrap(), &store));
            }
            if mode == SecurityMode::Trusted {
                manager
                    .edit_security_frequency(2, |sec| sec.remove_trusted(0))
                    .unwrap()
                    .unwrap();
                assert!(resolve_store(&mut manager, &host, 1, &identity).is_none());
            }
            let impostor =
                FrequencyIdentity::named("shared", identity.security_mode(), Some(1)).unwrap();
            assert!(resolve_store(&mut manager, &host, 1, &impostor).is_none());
        }
    }

    struct DummyComponentHost;
    impl ComponentHost for DummyComponentHost {
        fn facing(&self) -> Direction {
            Direction::North
        }
        fn mark_for_save(&self) {}
    }

    fn make_dashboard_opening(
        host: &mut mekanism_test_host::TestHost,
        player: PlayerRef,
        menu: MenuRef,
        store: Arc<QioStore>,
    ) -> ViewerOpening {
        let level = host.fake.level.level();
        host.fake.level.block_entity([0, 64, 0]);
        let entity = host.block_entity(level, [0, 64, 0]).unwrap();
        let recipes = Arc::new(LevelCraftingRecipes::new(level));
        let handle = StoreHandle::fixed(Arc::clone(&store));
        let dyn_recipes: Arc<dyn CraftingRecipes> = recipes.clone();
        let windows: Vec<_> = (0..MAX_CRAFTING_WINDOWS)
            .map(|index| {
                QioCraftingWindow::new(
                    index as u8,
                    Arc::clone(&handle),
                    Arc::clone(&dyn_recipes),
                    [[0, 0]; SLOTS_PER_WINDOW],
                    [0, 0],
                )
            })
            .collect();
        for (index, window) in windows.iter().enumerate() {
            let base = (index * (SLOTS_PER_WINDOW + 1)) as u32;
            for i in 0..SLOTS_PER_WINDOW {
                let slot_index = base + i as u32;
                host.slots.insert((entity, slot_index), Ok(None));
                window
                    .input_slot(i)
                    .bind_container_slot(entity, slot_index, None);
            }
            let out_index = base + SLOTS_PER_WINDOW as u32;
            host.slots.insert((entity, out_index), Ok(None));
            window
                .output_slot()
                .base()
                .bind_container_slot(entity, out_index, None);
        }
        let viewer = QioItemViewer::new(handle, windows, true);
        let owner_lookup: mekanism_tile::component::frequency::OwnerLookup =
            Arc::new(move || Some(player.uuid()));
        let binding = ManagerBinding::<QioFrequency>::new(owner_lookup);
        let frequency = Arc::new(TileComponentFrequency::new(
            Arc::new(DummyComponentHost),
            binding,
        ));
        let inventory = ViewerInventory::new(host, menu).expect("viewer inventory");
        ViewerOpening {
            viewer,
            store: Some(store),
            entity,
            frequency,
            identity: None,
            recipes,
            inventory,
        }
    }

    /// QIOCraftingWindow.java:190-228, 439-534: select/close payloads across all 3 independent
    /// grids, crafting with remainders commits output/debit/remainder/stat/recipe unlock once,
    /// rolls back cleanly on abort, and leaves the other two grids untouched.
    #[test]
    fn three_independent_grids_select_craft_with_remainders_and_close_payloads() {
        let _lock = MENU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut host = mekanism_test_host::TestHost::default();
        let honey_id = Identifier::parse("minecraft:honey_bottle").unwrap();
        let sugar_id = Identifier::parse("minecraft:sugar").unwrap();
        let bottle_id = Identifier::parse("minecraft:glass_bottle").unwrap();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        host.fake
            .registries
            .resolve_items([
                honey_id.clone(),
                sugar_id.clone(),
                bottle_id.clone(),
                stone_id.clone(),
            ])
            .unwrap();
        for (id, max) in [
            ("minecraft:honey_bottle", 16),
            ("minecraft:sugar", 64),
            ("minecraft:glass_bottle", 64),
            ("minecraft:stone", 64),
        ] {
            host.fake
                .registries
                .item_component(id, "minecraft:max_stack_size", Tag::Int(max));
        }
        let honey = host.fake.item_key(&honey_id).unwrap();
        let sugar = host.fake.item_key(&sugar_id).unwrap();
        let bottle = host.fake.item_key(&bottle_id).unwrap();
        let stone = host.fake.item_key(&stone_id).unwrap();

        let level = host.fake.level.level();
        assert!(level.set_game_rule(
            &mut host,
            "minecraft:limited_crafting",
            GameRuleValue::Bool(false)
        ));

        let mut pattern = [None; 9];
        pattern[4] = Some(honey);
        let mut remainders = vec![None; 9];
        remainders[4] = ItemStack::new(bottle, 1);
        let recipe_id = Identifier::parse("minecraft:sugar_from_honey_bottle").unwrap();
        host.crafting_recipes.insert(
            ("minecraft:crafting".to_owned(), 3, 3, pattern.to_vec()),
            RecipeMatch::new(
                recipe_id.clone(),
                ItemStack::new(sugar, 3).unwrap(),
                remainders,
                0.0,
                0,
            ),
        );

        host.fake.join(7, 70);
        host.fake.resolve_entity_types().unwrap();
        let player = host.player(7).unwrap();
        let menu_key = host
            .fake
            .registries
            .menu_type("mekanism:qio_dashboard", 0)
            .unwrap();
        let menu = player
            .open_mod_menu(&mut host, ModMenuOpen::new(menu_key, Text::literal("QIO")))
            .unwrap()
            .unwrap();
        host.menu_player_slot_base.insert(menu, 30);

        let store = QioStore::new(Arc::new(QioGlobalItemLookup::new()));
        let stone_res = ItemResource::of(&ItemStack::of(stone));
        add_test_drive(&mut host, &store, &stone_res);

        let opening = make_dashboard_opening(&mut host, player, menu, Arc::clone(&store));

        // Populate all three grids independently; grid 2 holds honey_bottle at center cell 4.
        let honey_res = ItemResource::of(&ItemStack::of(honey));
        let bottle_res = ItemResource::of(&ItemStack::of(bottle));
        host.transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                opening
                    .viewer
                    .window(0)
                    .unwrap()
                    .input_slot(0)
                    .set_contents(
                        LargeResourceStack::of(stone_res.clone(), 3).unwrap(),
                        Some((host, tx)),
                    )?;
                opening
                    .viewer
                    .window(1)
                    .unwrap()
                    .input_slot(1)
                    .set_contents(
                        LargeResourceStack::of(stone_res.clone(), 5).unwrap(),
                        Some((host, tx)),
                    )?;
                opening
                    .viewer
                    .window(2)
                    .unwrap()
                    .input_slot(4)
                    .set_contents(
                        LargeResourceStack::of(honey_res.clone(), 1).unwrap(),
                        Some((host, tx)),
                    )?;
                Ok(())
            },
        )
        .unwrap();

        // Select/close payloads across grids 0, 1, 2 and reject out-of-range grid 3.
        let mut menu_windows = MenuWindows::new(
            Arc::new(Mutex::new(SelectedWindows::default())),
            vec![WindowType::Crafting],
        );
        assert_eq!(
            select_crafting_grid(&mut menu_windows, player.uuid(), 0),
            Ok(SelectedWindowData::new(WindowType::Crafting, 0))
        );
        assert_eq!(
            select_crafting_grid(&mut menu_windows, player.uuid(), 1),
            Ok(SelectedWindowData::new(WindowType::Crafting, 1))
        );
        let selected_grid2 = select_crafting_grid(&mut menu_windows, player.uuid(), 2).unwrap();
        assert_eq!(
            select_crafting_grid(&mut menu_windows, player.uuid(), 3),
            Err(QioActionError::GridOutOfRange(3))
        );
        // Out-of-range refusal preserves grid 2 as selected.
        assert_eq!(
            menu_windows.windows.lock().unwrap().of(player.uuid()),
            Some(selected_grid2)
        );

        // Aborted craft on grid 2 rolls back output, debit, remainder, stat, and recipe discovery.
        let aborted = host.transaction(|host, _| -> Result<(), ()> {
            let outcome = craft_selected_grid(
                host,
                player,
                &opening,
                Some(selected_grid2),
                QioCraftAction::TakeSingle,
            )
            .unwrap();
            assert_eq!(outcome, QioCraftOutcome::Crafted { grid: 2 });
            Err(())
        });
        assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
        assert_eq!(menu.carried(&host), Some(None));
        assert_eq!(
            opening.viewer.window(2).unwrap().input_slot(4).resource(),
            Some(honey_res.clone())
        );
        assert_eq!(
            player.stat(&host, StatType::Crafted, "minecraft:sugar"),
            Some(0)
        );
        assert_eq!(
            player.has_discovered_recipe(&host, recipe_id.as_str()),
            Some(false)
        );

        // Committed craft on grid 2 commits everything once; grids 0 and 1 stay untouched.
        let outcome = craft_selected_grid(
            &mut host,
            player,
            &opening,
            Some(selected_grid2),
            QioCraftAction::TakeSingle,
        )
        .unwrap();
        assert_eq!(outcome, QioCraftOutcome::Crafted { grid: 2 });
        assert_eq!(menu.carried(&host), Some(ItemStack::new(sugar, 3)));
        assert_eq!(
            opening.viewer.window(2).unwrap().input_slot(4).resource(),
            Some(bottle_res.clone())
        );
        assert_eq!(
            player.stat(&host, StatType::Crafted, "minecraft:sugar"),
            Some(3)
        );
        assert_eq!(
            player.has_discovered_recipe(&host, recipe_id.as_str()),
            Some(true)
        );
        assert!(host.awarded_experience.is_empty());
        assert_eq!(
            opening
                .viewer
                .window(0)
                .unwrap()
                .input_slot(0)
                .amount_as_int(),
            3
        );
        assert_eq!(
            opening
                .viewer
                .window(1)
                .unwrap()
                .input_slot(1)
                .amount_as_int(),
            5
        );

        // Clear grid 2 remainder into QIO frequency, then exercise ShiftCraft with 2 honey bottles
        // (6 sugar into hotbar, 2 glass bottles returned as remainders), then close selection.
        assert!(
            clear_selected_grid(&mut host, player, &opening, Some(selected_grid2), 2, false)
                .unwrap()
        );
        assert!(opening.viewer.window(2).unwrap().input_slot(4).is_empty());
        assert_eq!(store.stored(&bottle_res), 1);

        host.transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                opening
                    .viewer
                    .window(2)
                    .unwrap()
                    .input_slot(4)
                    .set_contents(
                        LargeResourceStack::of(honey_res, 2).unwrap(),
                        Some((host, tx)),
                    )
            },
        )
        .unwrap();
        let shift_outcome = craft_selected_grid(
            &mut host,
            player,
            &opening,
            Some(selected_grid2),
            QioCraftAction::ShiftCraft,
        )
        .unwrap();
        assert_eq!(shift_outcome, QioCraftOutcome::Crafted { grid: 2 });
        assert_eq!(
            player.stat(&host, StatType::Crafted, "minecraft:sugar"),
            Some(9)
        );
        let hotbar_sugar: u32 = (0..9)
            .filter_map(|slot| host.fake.players.get(player.uuid())?.slots.get(&slot))
            .filter(|stack| stack.item() == sugar)
            .map(ItemStack::count)
            .sum();
        assert_eq!(hotbar_sugar, 6);
        let grid_bottles = opening
            .viewer
            .window(2)
            .unwrap()
            .input_slot(4)
            .as_item_stack()
            .filter(|stack| stack.item() == bottle)
            .map_or(0, |stack| stack.count());
        let player_bottles: u32 = (0..36)
            .filter_map(|slot| host.fake.players.get(player.uuid())?.slots.get(&slot))
            .filter(|stack| stack.item() == bottle)
            .map(ItemStack::count)
            .sum();
        let freq_bottles = store.stored(&bottle_res) as u32;
        assert_eq!(
            grid_bottles + player_bottles + freq_bottles,
            3,
            "1 earlier bottle + 2 shift-craft remainders must all be accounted for"
        );
        assert!(host.awarded_experience.is_empty());

        close_crafting_grid(&mut menu_windows, player.uuid());
        assert_eq!(menu_windows.windows.lock().unwrap().of(player.uuid()), None);
        assert_eq!(
            craft_selected_grid(
                &mut host,
                player,
                &opening,
                None,
                QioCraftAction::TakeSingle
            )
            .unwrap(),
            QioCraftOutcome::NoSelectedGrid
        );

        // GAP(B5): recipe introspection explicitly refuses.
        let token = opening.recipes.token(&recipe_id);
        assert_eq!(
            check_recipe_introspection(&host, &opening.recipes, token),
            Err(RecipeIntrospectionRefusal::SpecialRecipeUnavailable)
        );
    }

    /// PortableQIODashboardInventory.java:31-56, PortableQIODashboardContainer.java:128-146,
    /// GAP(B5): selector open works in either hand; Back refuses mutable bound-hand opening
    /// without replacing the active menu; swapping/replacing the held item keeps the replacement
    /// safe and retires the portable viewer on close/validate.
    #[test]
    fn portable_dashboard_close_and_back_boundary_keeps_replacement_safe_and_refuses_b5() {
        let _lock = MENU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut host = mekanism_test_host::TestHost::default();
        let dash_id = Identifier::parse(PORTABLE_QIO_DASHBOARD).unwrap();
        let tele_id = Identifier::parse(PORTABLE_TELEPORTER).unwrap();
        let sword_id = Identifier::parse("minecraft:diamond_sword").unwrap();
        host.fake
            .registries
            .resolve_items([dash_id.clone(), tele_id.clone(), sword_id.clone()])
            .unwrap();
        let dash_stack = ItemStack::of(host.fake.item_key(&dash_id).unwrap());
        let tele_stack = ItemStack::of(host.fake.item_key(&tele_id).unwrap());
        let sword_stack = ItemStack::of(host.fake.item_key(&sword_id).unwrap());

        host.fake
            .registries
            .menu_type(PORTABLE_QIO_DASHBOARD, 0)
            .unwrap();
        host.fake
            .registries
            .menu_type(QIO_FREQUENCY_SELECT_ITEM, 0)
            .unwrap();
        host.fake
            .registries
            .menu_type(PORTABLE_TELEPORTER, 0)
            .unwrap();

        host.fake.join(11, 110);
        let player = host.player(11).unwrap();
        host.fake
            .players
            .get_mut(player.uuid())
            .unwrap()
            .slots
            .insert(0, dash_stack.clone());

        // 1. Frequency selector opens cleanly for a held Portable QIO Dashboard.
        let selector_menu = match handle_item_button(
            &mut host,
            player,
            Hand::Main,
            ClickedItemButton::QioFrequencySelect,
        )
        .unwrap()
        {
            ItemButtonOutcome::Opened(menu) => menu,
            other => panic!("expected selector open, got {other:?}"),
        };
        assert_eq!(player.container_menu(&host), Some(selector_menu));

        // 2. Back on Portable QIO Dashboard refuses under GAP(B5) and preserves the open selector.
        let back_outcome =
            handle_item_button(&mut host, player, Hand::Main, ClickedItemButton::BackButton)
                .unwrap();
        assert_eq!(
            back_outcome,
            ItemButtonOutcome::RefusedPortableBack(
                PortableDashboardRefusal::MutableBoundHandUnsupported
            )
        );
        assert_eq!(player.container_menu(&host), Some(selector_menu));

        // 3. Guard captured for the held dashboard refuses mutable grid write under GAP(B5) while
        //    the dashboard is still held, leaving the held stack untouched.
        let guard = PortableHandGuard::capture(&mut host, player, Hand::Main).unwrap();
        assert_eq!(
            guard.write_grid_slot(&mut host, 0, 0, Some(&sword_stack)),
            Err(PortableDashboardRefusal::MutableBoundHandUnsupported)
        );
        assert_eq!(
            host.fake.players.get(player.uuid()).unwrap().slots.get(&0),
            Some(&dash_stack)
        );

        // A byte-identical dashboard in a different hotbar slot is not the opener.
        let inventory = host.fake.players.get_mut(player.uuid()).unwrap();
        inventory.slots.insert(1, dash_stack.clone());
        inventory.selected_slot = 1;
        assert_eq!(
            guard.validate(&mut host),
            Err(PortableDashboardRefusal::HeldStackReplaced)
        );
        let inventory = host.fake.players.get_mut(player.uuid()).unwrap();
        inventory.selected_slot = 0;
        inventory.slots.remove(&1);
        assert_eq!(guard.validate(&mut host), Ok(()));

        // 4. Register viewer on a store, then replace the held dashboard with a diamond sword.
        //    Grid write, Back prep, and validate_or_close all detect HeldStackReplaced, retire the
        //    viewer, close the menu, and leave the replacement diamond sword completely untouched!
        let store = QioStore::new(Arc::new(QioGlobalItemLookup::new()));
        store.open_item_viewer(player);
        assert_eq!(store.viewers(), vec![player]);

        host.fake
            .players
            .get_mut(player.uuid())
            .unwrap()
            .slots
            .insert(0, sword_stack.clone());
        assert_eq!(
            guard.prepare_back(&mut host).err(),
            Some(PortableDashboardRefusal::HeldStackReplaced)
        );
        assert_eq!(
            guard.write_grid_slot(&mut host, 0, 0, Some(&dash_stack)),
            Err(PortableDashboardRefusal::HeldStackReplaced)
        );
        assert_eq!(
            guard.validate_or_close(&mut host, selector_menu, Some(&store)),
            PortableCloseOutcome::ClosedHandReplaced
        );
        assert!(
            store.viewers().is_empty(),
            "viewer must be retired on close"
        );
        assert_ne!(player.container_menu(&host), Some(selector_menu));
        assert_eq!(
            host.fake.players.get(player.uuid()).unwrap().slots.get(&0),
            Some(&sword_stack),
            "replacement item in hand must remain completely untouched"
        );

        // 5. Back on a Portable Teleporter in offhand still opens cleanly.
        host.fake
            .players
            .get_mut(player.uuid())
            .unwrap()
            .slots
            .insert(-106, tele_stack);
        let tele_menu =
            match handle_item_button(&mut host, player, Hand::Off, ClickedItemButton::BackButton)
                .unwrap()
            {
                ItemButtonOutcome::Opened(menu) => menu,
                other => panic!("expected teleporter open, got {other:?}"),
            };
        assert_eq!(player.container_menu(&host), Some(tele_menu));
    }
}
