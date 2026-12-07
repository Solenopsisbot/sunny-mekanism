// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicInventorySlot` and the simple slot kinds (`inventory/slot`).

use crate::warning::WarningAdder;
use mekanism_api::functions::{internal_only, not_external};
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::{
    LargeResourceStack, LargeStackError, ResourceContainer, TransferError,
};
use mekanism_api::transaction::{RateLimitTracker, or_infinite};
use mekanism_api::{AutomationType, ContentsListener};
use mod_api::{
    ComponentId, Compound, Host, HostTransaction, InvalidTransactionContext, ItemPlace,
    ItemResource, ItemStack, JavaString, PlayerRef, ScratchError, ServerHost, SnapshotJournal, Tag,
    TransactionContext,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The most one slot ever holds whatever the item (`Item.ABSOLUTE_MAX_STACK_SIZE`, 99 in 26.3).
pub const ABSOLUTE_MAX_STACK_SIZE: i64 = 99;

/// Serialization key of a container slot's last transfer direction
/// (`SerializationConstants.LAST_TRANSFER_DIRECTION`).
pub const LAST_TRANSFER_DIRECTION: &str = "last_transfer_direction";

/// Insert/extract rule of a slot, by resource and [`AutomationType`]
/// (`BiPredicate<ItemResource, AutomationType>`).
pub type AutomationPredicate = Box<dyn Fn(&ItemResource, AutomationType) -> bool + Send + Sync>;

type ReadInsertRule = dyn Fn(&dyn Host, &ItemResource, AutomationType) -> bool + Send + Sync;

/// Whether a resource is allowed in a slot at all (`Predicate<ItemResource>`).
pub type SlotValidator = Box<dyn Fn(&dyn Host, &ItemResource) -> bool + Send + Sync>;

/// Insert/extract rule that needs a host to answer, such as the item capabilities a container
/// slot's rules consult (`BiPredicate<ItemResource, AutomationType>` in Java, where a capability
/// lookup needs no host).
pub type HostAutomationPredicate =
    Arc<dyn Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool + Send + Sync>;

/// Called after a slot's contents changed, with the contents from before and after the change
/// (`BasicResourceContainer#onContentsChanged`; Java's overrides read the live container, the port
/// passes both states because slots compose instead of subclassing).
pub type ContentsChangedHook =
    Arc<dyn Fn(&LargeResourceStack<ItemResource>, &LargeResourceStack<ItemResource>) + Send + Sync>;

/// Accepts anything (`ConstantPredicates.alwaysTrue` for a slot validator).
pub fn always_valid(_host: &dyn Host, _resource: &ItemResource) -> bool {
    true
}

/// Accepts any resource under any automation type, the shape [`AutomationPredicate`] takes
/// (`ConstantPredicates.alwaysTrueBi` for a slot rule).
pub fn always_true_automation(_resource: &ItemResource, _automation_type: AutomationType) -> bool {
    true
}

/// Clamps a non-negative `i64` to `i32::MAX` (`Ints.saturatedCast`).
pub(crate) fn saturated_i32(value: i64) -> i32 {
    value.clamp(0, i64::from(i32::MAX)) as i32
}

/// What kind of menu slot a slot becomes (`ContainerSlotType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ContainerSlotType {
    /// Not shown in a menu.
    Ignored,
    /// An ordinary slot.
    #[default]
    Normal,
    /// An energy slot.
    Power,
    /// An input slot.
    Input,
    /// An extra (container) slot.
    Extra,
    /// An output slot.
    Output,
    /// A slot whose contents only say whether something is valid.
    Validity,
}

/// Overlay drawn on top of a slot in a menu (`SlotOverlay`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlotOverlay {
    /// A minus sign ("take out").
    Minus,
    /// A plus sign ("put in").
    Plus,
    /// The energy overlay.
    Power,
    /// The input overlay.
    Input,
    /// The output overlay.
    Output,
    /// A check mark.
    Check,
    /// A cross.
    X,
    /// The formula overlay.
    Formula,
    /// The upgrade overlay.
    Upgrade,
    /// The select overlay.
    Select,
    /// The module overlay.
    Module,
}

impl SlotOverlay {
    /// Every overlay, in Mekanism's declaration order.
    pub const VALUES: [Self; 11] = [
        Self::Minus,
        Self::Plus,
        Self::Power,
        Self::Input,
        Self::Output,
        Self::Check,
        Self::X,
        Self::Formula,
        Self::Upgrade,
        Self::Select,
        Self::Module,
    ];

    /// Returns this overlay's texture identifier (`SlotOverlay#getTexture`).
    pub const fn texture_id(self) -> &'static str {
        match self {
            Self::Minus => "mekanism:slot/overlay/minus",
            Self::Plus => "mekanism:slot/overlay/plus",
            Self::Power => "mekanism:slot/overlay/power",
            Self::Input => "mekanism:slot/overlay/input",
            Self::Output => "mekanism:slot/overlay/output",
            Self::Check => "mekanism:slot/overlay/check",
            Self::X => "mekanism:slot/overlay/x",
            Self::Formula => "mekanism:slot/overlay/formula",
            Self::Upgrade => "mekanism:slot/overlay/upgrade",
            Self::Select => "mekanism:slot/overlay/select",
            Self::Module => "mekanism:slot/overlay/module",
        }
    }
}

/// Which way a container slot last moved its resource (`LastTransferDirection`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LastTransferDirection {
    /// Not moved yet since the slot last became empty.
    #[default]
    Unknown,
    /// Filling a tank from the item in the slot.
    FillFromItem,
    /// Draining the tank into the item in the slot.
    DrainIntoItem,
}

impl LastTransferDirection {
    /// Every direction, in Mekanism's declaration order.
    pub const VALUES: [Self; 3] = [Self::Unknown, Self::FillFromItem, Self::DrainIntoItem];

    /// Returns the serialized name (`LastTransferDirection#getSerializedName`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::FillFromItem => "fill_from_item",
            Self::DrainIntoItem => "drain_into_item",
        }
    }

    /// Reads a serialized name (`StringRepresentable.fromEnum`).
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "unknown" => Some(Self::Unknown),
            "fill_from_item" => Some(Self::FillFromItem),
            "drain_into_item" => Some(Self::DrainIntoItem),
            _ => None,
        }
    }

    /// Returns this direction's ordinal.
    pub const fn ordinal(self) -> usize {
        match self {
            Self::Unknown => 0,
            Self::FillFromItem => 1,
            Self::DrainIntoItem => 2,
        }
    }
}

/// Transactional holder of a container slot's last transfer direction
/// (`LastTransferDirection.LastDirectionJournal`).
pub struct LastDirectionJournal {
    direction: Mutex<LastTransferDirection>,
}

impl Default for LastDirectionJournal {
    fn default() -> Self {
        Self::new()
    }
}

impl LastDirectionJournal {
    /// Creates a journal holding [`LastTransferDirection::Unknown`].
    pub fn new() -> Self {
        Self {
            direction: Mutex::new(LastTransferDirection::Unknown),
        }
    }

    /// Returns the current direction (`LastDirectionJournal#getDirection`).
    pub fn direction(&self) -> LastTransferDirection {
        *self.direction.lock().expect("last direction poisoned")
    }

    /// Sets the direction, enlisting in `tx` so an abort restores it
    /// (`LastDirectionJournal#updateDirection`).
    pub fn update_direction(
        self: &Arc<Self>,
        direction: LastTransferDirection,
        host: Option<&mut dyn ServerHost>,
        tx: Option<&TransactionContext>,
    ) -> Result<(), InvalidTransactionContext> {
        if let (Some(host), Some(tx)) = (host, tx) {
            self.update_snapshots(host, tx)?;
        }
        *self.direction.lock().expect("last direction poisoned") = direction;
        Ok(())
    }

    /// Sets the direction back to unknown without a transaction
    /// (`updateDirection(UNKNOWN, null)`).
    pub fn reset(&self) {
        *self.direction.lock().expect("last direction poisoned") = LastTransferDirection::Unknown;
    }

    /// Returns `true` if the direction is [`LastTransferDirection::Unknown`].
    pub fn is_unknown(&self) -> bool {
        self.direction() == LastTransferDirection::Unknown
    }

    /// Writes the direction under [`LAST_TRANSFER_DIRECTION`] unless it is unknown
    /// (`LastDirectionJournal#serialize`).
    pub fn serialize(&self, output: &mut Compound) {
        let direction = self.direction();
        if direction != LastTransferDirection::Unknown {
            output.insert(
                JavaString::from(LAST_TRANSFER_DIRECTION),
                Tag::String(JavaString::from(direction.serialized_name())),
            );
        }
    }

    /// Reads the direction from [`LAST_TRANSFER_DIRECTION`] (`LastDirectionJournal#deserialize`).
    pub fn deserialize(&self, input: &Compound) {
        let direction = match input.get(&JavaString::from(LAST_TRANSFER_DIRECTION)) {
            Some(Tag::String(name)) => {
                { LastTransferDirection::from_serialized_name(&name.to_string_lossy()) }
                    .unwrap_or(LastTransferDirection::Unknown)
            }
            _ => LastTransferDirection::Unknown,
        };
        *self.direction.lock().expect("last direction poisoned") = direction;
    }
}

impl SnapshotJournal for LastDirectionJournal {
    type Snapshot = LastTransferDirection;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.direction()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        *self.direction.lock().expect("last direction poisoned") = snapshot;
    }
}

#[derive(Clone, Copy)]
enum SlotOwner {
    Container(mod_api::BlockEntityRef, u32),
    Upgrade(mod_api::BlockEntityRef),
}

/// Journaled contents and notification sinks of one slot.
struct SlotStorage {
    current: Mutex<LargeResourceStack<ItemResource>>,
    /// The block-container index this slot is bound to, when its contents are owned by the
    /// engine's `Items` list. The resident stack itself is hydrated by the machine part for each
    /// callback and remains journaled here while recipe code runs.
    owner: Mutex<Option<SlotOwner>>,
    listener: Option<Arc<dyn ContentsListener>>,
    on_changed: Option<ContentsChangedHook>,
}

impl SlotStorage {
    fn contents(&self) -> LargeResourceStack<ItemResource> {
        self.current.lock().expect("slot poisoned").clone()
    }

    fn contents_changed(&self, original: &LargeResourceStack<ItemResource>) {
        if let Some(listener) = &self.listener {
            listener.on_contents_changed();
        }
        if let Some(on_changed) = &self.on_changed {
            let current = self.contents();
            on_changed(original, &current);
        }
    }
}

impl SnapshotJournal for SlotStorage {
    type Snapshot = LargeResourceStack<ItemResource>;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.contents()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        // Directly, without telling anyone, like `BasicResourceContainer#revertToSnapshot`.
        *self.current.lock().expect("slot poisoned") = snapshot;
    }

    fn on_root_commit(&self, original_snapshot: Self::Snapshot, host: &mut dyn ServerHost) {
        if self.contents() != original_snapshot {
            let resident = *self.owner.lock().expect("resident slot poisoned");
            if let Some(SlotOwner::Container(entity, _) | SlotOwner::Upgrade(entity)) = resident
                && let Err(error) = entity.set_changed(host)
            {
                log::error!("Failed to mark inventory owner {entity:?} changed: {error:?}");
            }
            self.contents_changed(&original_snapshot);
        }
    }
}

/// A single-item slot with insert/extract rules, rate limits and menu metadata
/// (`mekanism.common.inventory.slot.BasicInventorySlot`).
///
/// Slots are shared as `Arc<BasicInventorySlot>`; the journaled contents live inside, so every
/// write made in a transaction rolls back with it.
pub struct BasicInventorySlot {
    can_extract: AutomationPredicate,
    can_insert: Box<ReadInsertRule>,
    /// Rules that consult the host (item capabilities); used by the real transfers.
    host_can_extract: Mutex<Option<HostAutomationPredicate>>,
    host_can_insert: Mutex<Option<HostAutomationPredicate>>,
    validator: SlotValidator,
    insertion_rate_limiter: Box<dyn RateLimitTracker>,
    extraction_rate_limiter: Box<dyn RateLimitTracker>,
    capacity: i64,
    storage: Arc<SlotStorage>,
    x: i32,
    y: i32,
    obey_stack_limit: AtomicBool,
    slot_type: Mutex<ContainerSlotType>,
    slot_overlay: Mutex<Option<SlotOverlay>>,
    recipe_crafting_slot: AtomicBool,
    warning_adder: Mutex<Option<WarningAdder>>,
}

impl BasicInventorySlot {
    /// Creates a slot with every rule spelled out (`BasicInventorySlot`'s protected constructor).
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        capacity: i64,
        can_extract: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        Self::create_with_hook(
            capacity,
            can_extract,
            can_insert,
            validator,
            insertion_rate_limiter,
            extraction_rate_limiter,
            listener,
            None,
            x,
            y,
        )
    }

    /// [`Self::create`] plus the contents-changed hook a slot kind installs.
    #[allow(clippy::too_many_arguments)]
    pub fn create_with_hook(
        capacity: i64,
        can_extract: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
        on_changed: Option<ContentsChangedHook>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        Self::with_read_insert_rule(
            capacity,
            can_extract,
            move |_, item, automation| can_insert(item, automation),
            validator,
            insertion_rate_limiter,
            extraction_rate_limiter,
            listener,
            on_changed,
            x,
            y,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn with_read_insert_rule(
        capacity: i64,
        can_extract: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&dyn Host, &ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
        on_changed: Option<ContentsChangedHook>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        assert!(
            capacity >= 0,
            "Expected container capacity to be non-negative"
        );
        Arc::new(Self {
            can_extract: Box::new(can_extract),
            can_insert: Box::new(can_insert),
            host_can_extract: Mutex::new(None),
            host_can_insert: Mutex::new(None),
            validator: Box::new(validator),
            insertion_rate_limiter: or_infinite(insertion_rate_limiter),
            extraction_rate_limiter: or_infinite(extraction_rate_limiter),
            capacity,
            storage: Arc::new(SlotStorage {
                current: Mutex::new(LargeResourceStack::empty()),
                owner: Mutex::new(None),
                listener,
                on_changed,
            }),
            x,
            y,
            obey_stack_limit: AtomicBool::new(true),
            slot_type: Mutex::new(ContainerSlotType::Normal),
            slot_overlay: Mutex::new(None),
            recipe_crafting_slot: AtomicBool::new(false),
            warning_adder: Mutex::new(None),
        })
    }

    /// A slot accepting anything (`BasicInventorySlot.at(listener, x, y)`).
    pub fn at(listener: Option<Arc<dyn ContentsListener>>, x: i32, y: i32) -> Arc<Self> {
        Self::at_checked(always_valid, listener, x, y)
    }

    /// A slot whose insert/extract rules need a host, such as a container slot asking the item for
    /// its fluid or chemical handler. The read-only `is_valid_for_insertion` query keeps the
    /// host-free rules (always true here), because [`Host`] cannot answer capabilities.
    #[allow(clippy::too_many_arguments)]
    pub fn create_host_aware(
        capacity: i64,
        can_extract: impl Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        can_insert: impl Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        validator: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
        on_changed: Option<ContentsChangedHook>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let slot = Self::create_with_hook(
            capacity,
            always_true_automation,
            always_true_automation,
            validator,
            insertion_rate_limiter,
            extraction_rate_limiter,
            listener,
            on_changed,
            x,
            y,
        );
        *slot.host_can_extract.lock().expect("extract rule poisoned") = Some(Arc::new(can_extract));
        *slot.host_can_insert.lock().expect("insert rule poisoned") = Some(Arc::new(can_insert));
        slot
    }

    /// Whether `resource` may be inserted, consulting the host rules when the slot has any.
    fn host_may_insert(
        &self,
        host: &mut dyn ServerHost,
        resource: &ItemResource,
        automation_type: AutomationType,
    ) -> bool {
        let rule = self
            .host_can_insert
            .lock()
            .expect("insert rule poisoned")
            .clone();
        match rule {
            Some(rule) => rule(host, resource, automation_type),
            None => (self.can_insert)(host, resource, automation_type),
        }
    }

    /// Whether the stored resource may be extracted, consulting the host rules when the slot has
    /// any.
    fn host_may_extract(
        &self,
        host: &mut dyn ServerHost,
        resource: &ItemResource,
        automation_type: AutomationType,
    ) -> bool {
        let rule = self
            .host_can_extract
            .lock()
            .expect("extract rule poisoned")
            .clone();
        match rule {
            Some(rule) => rule(host, resource, automation_type),
            None => (self.can_extract)(resource, automation_type),
        }
    }

    /// A slot accepting anything passing `validator`
    /// (`BasicInventorySlot.at(validator, listener, x, y)`).
    pub fn at_checked(
        validator: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        Self::at_capacity(ABSOLUTE_MAX_STACK_SIZE, validator, listener, x, y)
    }

    /// A slot with a custom capacity (`at(capacity, validator, listener, x, y)`).
    pub fn at_capacity(
        capacity: i64,
        validator: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        assert!(
            capacity >= 1,
            "Slots with a custom capacity must allow at least one item"
        );
        Self::create(
            capacity,
            always_true_automation,
            always_true_automation,
            validator,
            None,
            None,
            listener,
            x,
            y,
        )
    }

    /// A slot with insert/extract rules (`at(canExtract, canInsert, listener, x, y)`).
    pub fn at_predicates(
        can_extract: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        Self::at_full(can_extract, can_insert, always_valid, listener, x, y)
    }

    /// A slot with insert/extract rules and a validator
    /// (`at(canExtract, canInsert, validator, listener, x, y)`).
    pub fn at_full(
        can_extract: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        Self::create(
            ABSOLUTE_MAX_STACK_SIZE,
            can_extract,
            can_insert,
            validator,
            None,
            None,
            listener,
            x,
            y,
        )
    }

    /// Returns the slot's X position in its menu (`getGuiX`).
    pub const fn gui_x(&self) -> i32 {
        self.x
    }

    /// Returns the slot's Y position in its menu (`getGuiY`).
    pub const fn gui_y(&self) -> i32 {
        self.y
    }

    /// Returns the configured capacity, before the stack limit is applied (`capacity`).
    pub const fn raw_capacity(&self) -> i64 {
        self.capacity
    }

    /// Returns the slot type it becomes in a menu (`getSlotType`).
    pub fn slot_type(&self) -> ContainerSlotType {
        *self.slot_type.lock().expect("slot type poisoned")
    }

    /// Sets the slot type it becomes in a menu (`setSlotType`).
    pub fn set_slot_type(&self, slot_type: ContainerSlotType) -> &Self {
        *self.slot_type.lock().expect("slot type poisoned") = slot_type;
        self
    }

    /// Returns the slot overlay drawn in a menu (`getSlotOverlay`).
    pub fn slot_overlay(&self) -> Option<SlotOverlay> {
        *self.slot_overlay.lock().expect("slot overlay poisoned")
    }

    /// Sets the slot overlay drawn in a menu (`setSlotOverlay`).
    pub fn set_slot_overlay(&self, slot_overlay: Option<SlotOverlay>) -> &Self {
        *self.slot_overlay.lock().expect("slot overlay poisoned") = slot_overlay;
        self
    }

    /// Registers the warnings this slot raises (`tracksWarnings`); a menu hands them to the
    /// warning sink when it is built.
    pub fn tracks_warnings(&self, warning_adder: Option<WarningAdder>) -> &Self {
        *self.warning_adder.lock().expect("warning adder poisoned") = warning_adder;
        self
    }

    /// Returns the registered warning adder (`getWarningAdder`).
    pub fn warning_adder(&self) -> Option<WarningAdder> {
        self.warning_adder
            .lock()
            .expect("warning adder poisoned")
            .clone()
    }

    /// Marks the slot as part of a recipe (`setRecipeCraftingSlot`).
    pub fn set_recipe_crafting_slot(&self, recipe_crafting: bool) -> &Self {
        self.recipe_crafting_slot
            .store(recipe_crafting, Ordering::Relaxed);
        self
    }

    /// Returns whether the slot is part of a recipe (`isRecipeCraftingSlot`).
    pub fn is_recipe_crafting_slot(&self) -> bool {
        self.recipe_crafting_slot.load(Ordering::Relaxed)
    }

    /// Whether a stored stack is capped at the item's own stack size (`obeyStackLimit`).
    pub fn obey_stack_limit(&self) -> bool {
        self.obey_stack_limit.load(Ordering::Relaxed)
    }

    /// Stops capping the slot at the item's stack size, as a bin does (`obeyStackLimit = false`).
    pub fn set_obey_stack_limit(&self, obey: bool) {
        self.obey_stack_limit.store(obey, Ordering::Relaxed);
    }

    /// Returns the slot's contents as a stack, or `None` when empty
    /// (`IInventorySlot#asItemStack`).
    pub fn as_item_stack(&self) -> Option<ItemStack> {
        let stack = self.as_stack();
        let resource = stack.resource()?;
        resource.to_stack(stack.amount_as_u32())
    }

    /// Returns the stored amount as a `long` (`amountAsLong`).
    pub fn amount_as_long(&self) -> i64 {
        self.as_stack().amount()
    }

    /// Returns the stored amount clamped to `0..=i32::MAX` (`amountAsInt`).
    pub fn amount_as_int(&self) -> i32 {
        saturated_i32(self.amount_as_long())
    }

    /// Returns `true` when nothing is stored (`isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.amount_as_long() == 0
    }

    /// Returns the stored resource, if any (`resource`).
    pub fn resource(&self) -> Option<ItemResource> {
        self.as_stack().into_resource()
    }

    /// Lends a scratch copy of the slot's stack as an [`ItemPlace`] inside an aborted transaction
    /// (`asItemAccess`).
    ///
    /// Sunrise places name a menu slot, a block entity slot or a scratch copy; a mod's own
    /// container has no place of its own without registering a `PlaceProvider`, so queries run
    /// against a scratch copy (`docs/gaps/port-b8.md`).
    pub fn query_item_place<T>(
        &self,
        host: &mut dyn ServerHost,
        f: impl for<'loan> FnOnce(
            &'loan mut dyn ServerHost,
            &'loan TransactionContext,
            &'loan ItemPlace,
        ) -> T,
    ) -> Result<T, ScratchError<()>> {
        let Some(stack) = self.as_item_stack() else {
            return Err(ScratchError::Unavailable);
        };
        let mut out = None;
        let result = host.scratch_stack::<(), ()>(stack, |host, tx, place| {
            out = Some(f(host, tx, place));
            // Always abort: a query never keeps what it did.
            Err(())
        });
        match result {
            Err(ScratchError::Aborted(())) => Ok(out.expect("the scratch closure ran")),
            Err(error) => Err(error),
            Ok(_) => Ok(out.expect("the scratch closure ran")),
        }
    }

    /// Overrides the contents, notifying at the root commit of `tx` or immediately when it is
    /// `None` (`setContents`).
    pub fn set_contents(
        &self,
        contents: LargeResourceStack<ItemResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        let resident = *self.storage.owner.lock().expect("resident slot poisoned");
        if let Some(SlotOwner::Container(entity, index)) = resident {
            let Some((host, tx)) = tx else {
                return Err(InvalidTransactionContext);
            };
            let before = entity
                .item_slot(host, index)
                .map_err(|_| InvalidTransactionContext)?;
            if before != self.as_item_stack() {
                return Err(InvalidTransactionContext);
            }
            if self.as_stack() == contents {
                return Ok(());
            }
            let stack = match contents.resource() {
                Some(resource) => {
                    let count =
                        u32::try_from(contents.amount()).map_err(|_| InvalidTransactionContext)?;
                    Some(resource.to_stack(count).ok_or(InvalidTransactionContext)?)
                }
                None => None,
            };
            self.storage.update_snapshots(host, tx)?;
            entity
                .set_item_slot(host, tx, index, stack)
                .map_err(|_| InvalidTransactionContext)?;
            *self.storage.current.lock().expect("slot poisoned") = contents;
            return Ok(());
        }
        let current = self.as_stack();
        if current == contents {
            return Ok(());
        }
        match tx {
            None => {
                *self.storage.current.lock().expect("slot poisoned") = contents;
                self.storage.contents_changed(&current);
                Ok(())
            }
            Some((host, tx)) => {
                self.storage.update_snapshots(host, tx)?;
                *self.storage.current.lock().expect("slot poisoned") = contents;
                Ok(())
            }
        }
    }

    /// Tells the listener and hook that the contents changed, without changing them.
    pub fn notify_changed(&self) {
        let current = self.as_stack();
        self.storage.contents_changed(&current);
    }

    /// Attaches this recipe slot to the resident handler. Subsequent writes use the caller's
    /// transaction and the generation-checked block entity, including writes between ticks.
    pub fn bind_container_slot(
        &self,
        entity: mod_api::BlockEntityRef,
        index: u32,
        stack: Option<&ItemStack>,
    ) {
        *self.storage.owner.lock().expect("resident slot poisoned") =
            Some(SlotOwner::Container(entity, index));
        self.hydrate_container(stack);
    }

    /// The component owns the stack. A committed upgrade-window edit dirties its block entity.
    pub fn bind_component_owner(&self, entity: mod_api::BlockEntityRef) {
        *self.storage.owner.lock().expect("resident slot poisoned") =
            Some(SlotOwner::Upgrade(entity));
    }

    /// Refreshes the recipe's read view after an external write. Initial binding is silent.
    pub fn refresh_container(&self, host: &dyn Host) -> Result<(), mod_api::BlockEntityItemError> {
        let binding = *self.storage.owner.lock().expect("resident slot poisoned");
        let Some(SlotOwner::Container(entity, index)) = binding else {
            return Err(mod_api::BlockEntityItemError::Unavailable);
        };
        let stack = entity.item_slot(host, index)?;
        if self.as_item_stack() != stack {
            let original = self.as_stack();
            self.hydrate_container(stack.as_ref());
            self.storage.contents_changed(&original);
        }
        Ok(())
    }

    /// Hydrates a container-backed slot without firing its change listener.
    ///
    /// Hydration is deliberately separate from [`Self::set_contents`]. A hopper or menu may have
    /// changed the engine container since the last tick, and loading that authoritative value into
    /// the recipe slot must not look like a second committed write.
    fn hydrate_container(&self, stack: Option<&ItemStack>) {
        let contents = match stack {
            Some(stack) => {
                match LargeResourceStack::of(ItemResource::of(stack), i64::from(stack.count())) {
                    Ok(contents) => contents,
                    Err(error) => {
                        log::error!("Invalid resident slot stack: {error}");
                        return;
                    }
                }
            }
            None => LargeResourceStack::empty(),
        };
        *self.storage.current.lock().expect("slot poisoned") = contents;
    }

    /// The pickup predicate for the actual stack offered by a menu rule query.
    pub fn may_extract(&self, resource: &ItemResource, automation: AutomationType) -> bool {
        (self.can_extract)(resource, automation)
    }
}

impl ResourceContainer<ItemResource> for BasicInventorySlot {
    fn as_stack(&self) -> LargeResourceStack<ItemResource> {
        self.storage.contents()
    }

    fn is_valid(&self, host: &dyn Host, resource: &ItemResource) -> bool {
        (self.validator)(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.resource()
            .is_some_and(|resource| (self.can_extract)(&resource, automation_type))
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &ItemResource,
        automation_type: AutomationType,
    ) -> bool {
        self.is_valid(host, resource) && (self.can_insert)(host, resource, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ItemResource>) -> i64 {
        match resource {
            None => self.capacity,
            Some(resource) if self.is_valid(host, resource) => {
                if self.obey_stack_limit() {
                    // `capacityAsLong`: a slot is capped at the item's stack size
                    let item_max =
                        i64::from(mekanism_api::inventory::max_stack_size(host, resource));
                    self.capacity.min(item_max)
                } else {
                    self.capacity
                }
            }
            Some(_) => 0,
        }
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<ItemResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        BasicInventorySlot::set_contents(self, contents, tx)
    }

    fn insert(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if amount < 0 {
            return Err(TransferError::NegativeAmount(amount));
        }
        if !host.transaction_matches(Some(tx)) {
            return Err(TransferError::InvalidTransaction);
        }
        if amount == 0 {
            return Ok(0);
        }
        let current = self.as_stack();
        if !current.is_empty() && !current.matches(resource) {
            return Ok(0);
        }
        let current_stored = current.amount();
        let mut needed =
            saturated_i32(self.capacity_as_long(host, Some(resource)) - current_stored);
        needed = needed.min(self.insertion_rate_limiter.remaining_limit(automation_type));
        if needed <= 0 || !self.host_may_insert(host, resource, automation_type) {
            return Ok(0);
        }
        let to_add = amount.min(needed);
        self.set_contents(
            LargeResourceStack::of(resource.clone(), current_stored + i64::from(to_add))
                .map_err(LargeStackError::from)?,
            Some((host, tx)),
        )?;
        self.insertion_rate_limiter
            .consume_limit(to_add, automation_type, host, tx)?;
        Ok(to_add)
    }

    fn extract(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if amount < 0 {
            return Err(TransferError::NegativeAmount(amount));
        }
        if !host.transaction_matches(Some(tx)) {
            return Err(TransferError::InvalidTransaction);
        }
        let current = self.as_stack();
        if amount == 0 || !current.matches(resource) {
            return Ok(0);
        }
        if !self.host_may_extract(host, resource, automation_type) {
            return Ok(0);
        }
        let current_stored = current.amount();
        let mut to_remove = amount.min(saturated_i32(current_stored));
        to_remove = to_remove.min(
            self.extraction_rate_limiter
                .remaining_limit(automation_type),
        );
        if to_remove > 0 {
            self.set_contents(
                LargeResourceStack::of(resource.clone(), current_stored - i64::from(to_remove))
                    .map_err(LargeStackError::from)?,
                Some((host, tx)),
            )?;
            self.extraction_rate_limiter
                .consume_limit(to_remove, automation_type, host, tx)?;
        }
        Ok(to_remove)
    }
}

impl InventorySlot for BasicInventorySlot {}

/// A shared handle to a slot, and the type a multi-slot handler lists
/// (NeoForge's `IInventorySlot` reference; a shared slot cannot implement a foreign trait
/// directly, so this local handle does).
#[derive(Clone)]
pub struct SlotHandle {
    slot: Arc<BasicInventorySlot>,
}

impl SlotHandle {
    /// Borrows `slot` as a handle.
    pub fn new(slot: Arc<BasicInventorySlot>) -> Self {
        Self { slot }
    }

    /// Borrows the underlying slot.
    pub const fn slot(&self) -> &Arc<BasicInventorySlot> {
        &self.slot
    }
}

impl ResourceContainer<ItemResource> for SlotHandle {
    fn as_stack(&self) -> LargeResourceStack<ItemResource> {
        self.slot.as_stack()
    }

    fn is_valid(&self, host: &dyn Host, resource: &ItemResource) -> bool {
        ResourceContainer::is_valid(&*self.slot, host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.slot.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &ItemResource,
        automation_type: AutomationType,
    ) -> bool {
        self.slot
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ItemResource>) -> i64 {
        self.slot.capacity_as_long(host, resource)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<ItemResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        BasicInventorySlot::set_contents(&self.slot, contents, tx)
    }

    fn insert(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.slot
            .insert(resource, amount, host, tx, automation_type)
    }

    fn extract(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.slot
            .extract(resource, amount, host, tx, automation_type)
    }
}

impl InventorySlot for SlotHandle {}

/// An input slot: anything in, only manual or internal out (`InputInventorySlot`).
pub struct InputInventorySlot {
    base: Arc<BasicInventorySlot>,
}

impl InputInventorySlot {
    /// An input slot accepting anything (`InputInventorySlot.at(listener, x, y)`).
    pub fn at(listener: Option<Arc<dyn ContentsListener>>, x: i32, y: i32) -> Arc<Self> {
        Self::at_validated(always_valid, listener, x, y)
    }

    /// An input slot accepting anything passing `is_item_valid`
    /// (`InputInventorySlot.at(isItemValid, listener, x, y)`).
    pub fn at_validated(
        is_item_valid: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        Self::at_capacity(ABSOLUTE_MAX_STACK_SIZE, is_item_valid, listener, x, y)
    }

    /// An input slot with a custom capacity
    /// (`InputInventorySlot.at(capacity, isItemValid, listener, x, y)`).
    pub fn at_capacity(
        capacity: i64,
        is_item_valid: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        Self::at_with_insert_predicate(
            capacity,
            always_true_automation,
            is_item_valid,
            listener,
            x,
            y,
        )
    }

    /// An input slot with an insert predicate and a validator
    /// (`InputInventorySlot.at(capacity, insertPredicate, isItemValid, listener, x, y)`).
    pub fn at_with_insert_predicate(
        capacity: i64,
        insert_predicate: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        is_item_valid: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        Self::at_with_host_insert_predicate(
            capacity,
            move |_, item, automation| insert_predicate(item, automation),
            is_item_valid,
            listener,
            x,
            y,
        )
    }

    /// An input slot whose admission depends on host data such as the item's tags.
    pub fn at_with_host_insert_predicate(
        capacity: i64,
        insert_predicate: impl Fn(&dyn Host, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        is_item_valid: impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        assert!(
            capacity >= 1,
            "Slots with a custom capacity must allow at least one item"
        );
        let base = BasicInventorySlot::with_read_insert_rule(
            capacity,
            not_external,
            insert_predicate,
            is_item_valid,
            None,
            None,
            listener,
            None,
            x,
            y,
        );
        base.set_slot_type(ContainerSlotType::Input);
        Arc::new(Self { base })
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }
}

/// What happens when a player takes a recipe's output (`OutputInventorySlot#setOnTakeCheck`).
#[derive(Clone)]
pub struct OutputTakeCheck {
    /// Awards the recipes used and pops experience for `player` (`awardUsedRecipesAndPopExperience`).
    pub on_take: Arc<dyn Fn(PlayerRef) + Send + Sync>,
    /// Called when the output decreased (`outputDecreased`).
    pub on_decrease: Arc<dyn Fn() + Send + Sync>,
}

/// An output slot: automation may only put things in, anyone may take out (`OutputInventorySlot`).
pub struct OutputInventorySlot {
    base: Arc<BasicInventorySlot>,
    on_take_check: Arc<Mutex<Option<OutputTakeCheck>>>,
}

impl OutputInventorySlot {
    /// An output slot (`OutputInventorySlot.at(listener, x, y)`).
    pub fn at(listener: Option<Arc<dyn ContentsListener>>, x: i32, y: i32) -> Arc<Self> {
        let on_take_check = Arc::new(Mutex::new(None::<OutputTakeCheck>));
        let hook_state = Arc::clone(&on_take_check);
        let base = BasicInventorySlot::create_with_hook(
            ABSOLUTE_MAX_STACK_SIZE,
            always_true_automation,
            internal_only,
            always_valid,
            None,
            None,
            listener,
            Some(Arc::new(
                move |original: &LargeResourceStack<ItemResource>,
                      current: &LargeResourceStack<ItemResource>| {
                    if original.is_empty() {
                        return;
                    }
                    let Some(check) = hook_state.lock().expect("take check poisoned").clone()
                    else {
                        return;
                    };
                    let decreased = current
                        .resource()
                        .is_none_or(|new_type| !original.matches(new_type))
                        || current.amount() < original.amount();
                    if decreased {
                        (check.on_decrease)();
                    }
                },
            )),
            x,
            y,
        );
        base.set_slot_type(ContainerSlotType::Output);
        Arc::new(Self {
            base,
            on_take_check,
        })
    }

    /// Sets what happens when a player takes the output
    /// (`setOnTakeCheck(onTakeCheck, onDecrease)`).
    pub fn set_on_take_check(&self, check: OutputTakeCheck) -> &Self {
        *self.on_take_check.lock().expect("take check poisoned") = Some(check);
        self
    }

    /// Returns the take check, if one was set (`onTakeCheck`).
    pub fn take_check(&self) -> Option<OutputTakeCheck> {
        self.on_take_check
            .lock()
            .expect("take check poisoned")
            .clone()
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }
}

/// A slot machines use internally, never shown in a menu (`InternalInventorySlot`).
pub struct InternalInventorySlot {
    base: Arc<BasicInventorySlot>,
}

impl InternalInventorySlot {
    /// A slot only automation may touch (`InternalInventorySlot.create(listener)`).
    pub fn create(listener: Option<Arc<dyn ContentsListener>>) -> Arc<Self> {
        Arc::new(Self {
            base: BasicInventorySlot::create(
                ABSOLUTE_MAX_STACK_SIZE,
                internal_only,
                internal_only,
                always_valid,
                None,
                None,
                listener,
                0,
                0,
            ),
        })
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }
}

/// A fuel slot: automation may only add fuel, anyone may take it out (`FuelInventorySlot`).
pub struct FuelInventorySlot {
    base: Arc<BasicInventorySlot>,
}

impl FuelInventorySlot {
    /// A fuel slot (`FuelInventorySlot.forFuel(listener, x, y)`).
    ///
    /// Both the menu and transfer paths consult the effective cooking-fuel component.
    pub fn for_fuel(
        has_fuel: Arc<FuelPredicate>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let extract_fuel = Arc::clone(&has_fuel);
        let base = BasicInventorySlot::with_read_insert_rule(
            ABSOLUTE_MAX_STACK_SIZE,
            not_external,
            move |host, resource, automation| automation.is_internal() || has_fuel(host, resource),
            always_valid,
            None,
            None,
            listener,
            None,
            x,
            y,
        );
        *base.host_can_extract.lock().expect("extract rule poisoned") =
            Some(Arc::new(move |host, resource, automation| {
                !automation.is_external() || !extract_fuel(host, resource)
            }));
        Arc::new(Self { base })
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }

    /// Burns one item, replacing it with `remainder`, and returns the burn time it gives
    /// (`FuelInventorySlot#burn`); a fuel burns at half rate.
    pub fn burn(
        &self,
        host: &mut dyn ServerHost,
        burn_time: i32,
        remainder: Option<&ItemStack>,
    ) -> Result<i32, TransferError> {
        if self.base.is_empty() {
            return Ok(0);
        }
        let burn_time = burn_time / 2;
        if burn_time <= 0 {
            return Ok(0);
        }
        let consumed = host.transaction(|host, sub| {
            match consume_and_replace(host, &self.base, sub, remainder) {
                Ok(true) => Ok(()),
                Ok(false) | Err(_) => Err(()),
            }
        });
        Ok(match consumed {
            Ok(()) => burn_time,
            Err(_) => 0,
        })
    }
}

/// Consumes one fuel item and puts its container back, or asks for the transaction to roll back
/// (`FuelInventorySlot.consumeAndReplace`).
pub fn consume_and_replace(
    host: &mut dyn ServerHost,
    fuel_slot: &BasicInventorySlot,
    tx: &TransactionContext,
    remainder: Option<&ItemStack>,
) -> Result<bool, TransferError> {
    if fuel_slot.is_empty() {
        return Ok(false);
    }
    let Some(current_type) = fuel_slot.resource() else {
        return Ok(false);
    };
    if fuel_slot.extract(&current_type, 1, host, tx, AutomationType::Internal)? == 0 {
        return Ok(false);
    }
    let Some(remainder) = remainder else {
        // No container: consuming the item was all there was to do.
        return Ok(true);
    };
    let container_size = remainder.count();
    let inserted = fuel_slot.insert(
        &ItemResource::of(remainder),
        saturated_i32(i64::from(container_size)),
        host,
        tx,
        AutomationType::Internal,
    )?;
    Ok(inserted as u32 == container_size)
}

/// A fuel lookup may read the registered prototype as well as the individual stack patch.
pub type FuelPredicate = dyn Fn(&dyn Host, &ItemResource) -> bool + Send + Sync;

/// Java's `ItemResource.has(DataComponents.COOKING_FUEL)`, including explicit removals.
pub fn has_cooking_fuel_component(host: &dyn Host, resource: &ItemResource) -> bool {
    static FUEL: std::sync::LazyLock<ComponentId> = std::sync::LazyLock::new(|| {
        ComponentId::new("minecraft:cooking_fuel").expect("vanilla component identifier")
    });
    resource.value(host, &FUEL).is_some()
}

/// A slot that only says whether a formula is valid (`FormulaicCraftingSlot`).
pub struct FormulaicCraftingSlot {
    base: Arc<BasicInventorySlot>,
}

impl FormulaicCraftingSlot {
    /// A slot that refuses external inserts while the assembler is automatic
    /// (`FormulaicCraftingSlot.at(autoModeSupplier, listener, x, y)`).
    pub fn at(
        auto_mode: Arc<dyn Fn() -> bool + Send + Sync>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let base = BasicInventorySlot::create(
            ABSOLUTE_MAX_STACK_SIZE,
            always_true_automation,
            move |_: &ItemResource, automation_type: AutomationType| {
                automation_type.is_internal() || !auto_mode()
            },
            always_valid,
            None,
            None,
            listener,
            x,
            y,
        );
        base.set_slot_type(ContainerSlotType::Validity);
        Arc::new(Self { base })
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }
}

/// A slot that never reaches a menu (`EntangloporterInventorySlot`).
pub struct EntangloporterInventorySlot {
    base: Arc<BasicInventorySlot>,
}

impl EntangloporterInventorySlot {
    /// A slot with no restrictions (`EntangloporterInventorySlot.create(listener)`).
    pub fn create(listener: Option<Arc<dyn ContentsListener>>) -> Arc<Self> {
        Arc::new(Self {
            base: BasicInventorySlot::create(
                ABSOLUTE_MAX_STACK_SIZE,
                always_true_automation,
                always_true_automation,
                always_valid,
                None,
                None,
                listener,
                0,
                0,
            ),
        })
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }
}

/// A menu slot's read/write view of a Mekanism slot (`VanillaSlotAccess`).
#[derive(Clone)]
pub struct VanillaSlotAccess {
    slot: Arc<BasicInventorySlot>,
    read_only: bool,
}

impl VanillaSlotAccess {
    /// Creates an access to `slot`, refusing writes when `read_only`.
    pub fn new(slot: Arc<BasicInventorySlot>, read_only: bool) -> Self {
        Self { slot, read_only }
    }

    /// Returns the accessed slot.
    pub fn slot(&self) -> &Arc<BasicInventorySlot> {
        &self.slot
    }

    /// Returns whether writes are refused.
    pub const fn read_only(&self) -> bool {
        self.read_only
    }

    /// Returns the slot's stack (`SlotAccess#get`).
    pub fn get(&self) -> Option<ItemStack> {
        self.slot.as_item_stack()
    }

    /// Replaces the slot's contents, returning `false` when the access is read-only
    /// (`SlotAccess#set`).
    pub fn set(&self, resource: Option<&ItemResource>, amount: i64) -> bool {
        if self.read_only {
            return false;
        }
        self.slot
            .set_contents_parts(resource.cloned(), amount, None)
            .is_ok()
    }
}

/// Declares `ResourceContainer<ItemResource>` for a slot kind that owns a [`BasicInventorySlot`].
macro_rules! delegate_slot {
    ($kind:ty) => {
        impl ResourceContainer<ItemResource> for $kind {
            fn as_stack(&self) -> LargeResourceStack<ItemResource> {
                self.base.as_stack()
            }

            fn is_valid(&self, host: &dyn Host, resource: &ItemResource) -> bool {
                ResourceContainer::is_valid(&*self.base, host, resource)
            }

            fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
                self.base.is_current_valid_for_extraction(automation_type)
            }

            fn is_valid_for_insertion(
                &self,
                host: &dyn Host,
                resource: &ItemResource,
                automation_type: AutomationType,
            ) -> bool {
                self.base
                    .is_valid_for_insertion(host, resource, automation_type)
            }

            fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ItemResource>) -> i64 {
                self.base.capacity_as_long(host, resource)
            }

            fn set_contents(
                &self,
                contents: LargeResourceStack<ItemResource>,
                tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
            ) -> Result<(), InvalidTransactionContext> {
                BasicInventorySlot::set_contents(&self.base, contents, tx)
            }

            fn insert(
                &self,
                resource: &ItemResource,
                amount: i32,
                host: &mut dyn ServerHost,
                tx: &TransactionContext,
                automation_type: AutomationType,
            ) -> Result<i32, TransferError> {
                self.base
                    .insert(resource, amount, host, tx, automation_type)
            }

            fn extract(
                &self,
                resource: &ItemResource,
                amount: i32,
                host: &mut dyn ServerHost,
                tx: &TransactionContext,
                automation_type: AutomationType,
            ) -> Result<i32, TransferError> {
                self.base
                    .extract(resource, amount, host, tx, automation_type)
            }
        }

        impl InventorySlot for $kind {}
    };
}

delegate_slot!(InputInventorySlot);
delegate_slot!(OutputInventorySlot);
delegate_slot!(InternalInventorySlot);
delegate_slot!(FuelInventorySlot);
delegate_slot!(FormulaicCraftingSlot);
delegate_slot!(EntangloporterInventorySlot);

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::HostTransaction;
    use mod_api::Identifier;
    use mod_api::prelude::*;
    use mod_api::testing::FakeHost;

    fn host_with(items: &[&str]) -> (FakeHost, Vec<ItemResource>) {
        let mut host = FakeHost::new();
        let ids = items
            .iter()
            .map(|id| Identifier::parse(id).unwrap())
            .collect::<Vec<_>>();
        let _ = host.registries.resolve_items(ids.iter().cloned());
        let resources = ids
            .iter()
            .map(|id| {
                let key = host.item_key(id).expect("resolved item");
                ItemResource::of(&ItemStack::new(key, 1).unwrap())
            })
            .collect();
        (host, resources)
    }

    #[test]
    fn an_ordinary_slot_is_capped_at_the_items_stack_size_not_its_capacity() {
        let (mut host, r) = host_with(&["minecraft:stone", "minecraft:ender_pearl"]);
        let (stone, pearl) = (&r[0], &r[1]);
        // The cap is the item's own stack size (`BasicInventorySlot#capacityAsLong`), whatever the
        // fake registry answers for that item, and never more than the slot's capacity.
        let pearl_max = i64::from(host.max_stack_size(pearl.item()).expect("pearl stack size"));
        assert!(pearl_max <= ABSOLUTE_MAX_STACK_SIZE);

        let slot = BasicInventorySlot::at(None, 8, 18);
        assert_eq!(slot.raw_capacity(), ABSOLUTE_MAX_STACK_SIZE);
        assert_eq!(slot.capacity_as_long(&host, Some(pearl)), pearl_max);
        let stone_max = i64::from(host.max_stack_size(stone.item()).expect("stone stack size"));
        assert_eq!(slot.capacity_as_long(&host, Some(stone)), stone_max);

        host.transaction(|host, tx| -> Result<(), ()> {
            // More than the item stacks to is capped at its stack size, not at 99 or 64.
            assert_eq!(
                slot.insert(pearl, i32::MAX, host, tx, AutomationType::Internal),
                Ok(pearl_max as i32)
            );
            assert_eq!(slot.amount_as_int(), pearl_max as i32);
            // Full: the slot refuses more of the same item.
            assert_eq!(
                slot.insert(pearl, 1, host, tx, AutomationType::Internal),
                Ok(0)
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn container_binding_hydrates_and_round_trips_the_engine_stack() {
        let (mut host, resources) = host_with(&["minecraft:stone"]);
        host.level.block_entity([0, 0, 0]);
        let entity = mod_api::LevelHost::block_entity(&host, [0, 0, 0]).unwrap();
        let slot = BasicInventorySlot::at(None, 0, 0);
        let stack = resources[0].to_stack(3).unwrap();

        slot.bind_container_slot(entity, 2, Some(&stack));
        assert!(
            slot.set_contents(LargeResourceStack::empty(), None)
                .is_err()
        );
        assert_eq!(slot.as_item_stack(), Some(stack));
    }

    #[test]
    fn an_aborted_transaction_puts_the_slots_contents_back() {
        let (mut host, r) = host_with(&["minecraft:stone"]);
        let stone = &r[0];
        let slot = BasicInventorySlot::at(None, 0, 0);

        let outcome = host.transaction(|host, tx| -> Result<(), &'static str> {
            assert_eq!(
                slot.insert(stone, 5, host, tx, AutomationType::Internal),
                Ok(5)
            );
            assert_eq!(slot.amount_as_int(), 5);
            Err("roll back")
        });
        assert!(outcome.is_err());
        assert!(slot.is_empty());
    }

    #[test]
    fn input_slots_refuse_external_extraction_and_fuel_needs_its_predicate() {
        let (mut host, r) = host_with(&["minecraft:stone", "minecraft:coal"]);
        let (stone, coal) = (&r[0], &r[1]);

        let input = InputInventorySlot::at(None, 0, 0);
        assert_eq!(input.base().slot_type(), ContainerSlotType::Input);
        assert!(!input.is_current_valid_for_extraction(AutomationType::External));

        // Coal burns, stone does not.
        // FuelInventorySlot.java:22–25 queries the effective component, including removals.
        host.registries
            .item_component("minecraft:coal", "minecraft:cooking_fuel", Tag::Int(1600));
        let fuel = FuelInventorySlot::for_fuel(Arc::new(has_cooking_fuel_component), None, 0, 0);
        assert!(!fuel.is_valid_for_insertion(&host, stone, AutomationType::External));
        assert!(fuel.is_valid_for_insertion(&host, stone, AutomationType::Internal));
        assert!(fuel.is_valid_for_insertion(&host, coal, AutomationType::External));
        assert!(fuel.is_valid_for_insertion(&host, coal, AutomationType::Manual));

        let removed =
            coal.without_component(&host, &ComponentId::new("minecraft:cooking_fuel").unwrap());
        assert!(fuel.is_valid(&host, &removed));
        assert!(!fuel.is_valid_for_insertion(&host, &removed, AutomationType::Manual));
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                fuel.insert(&removed, 1, host, tx, AutomationType::External),
                Ok(0)
            );
            assert_eq!(
                fuel.insert(coal, 1, host, tx, AutomationType::External),
                Ok(1)
            );
            assert_eq!(
                fuel.extract(coal, 1, host, tx, AutomationType::External),
                Ok(0)
            );
            Ok(())
        })
        .unwrap();

        let output = OutputInventorySlot::at(None, 0, 0);
        assert!(output.is_valid_for_insertion(&host, stone, AutomationType::Internal));
        assert!(!output.is_valid_for_insertion(&host, stone, AutomationType::Manual));
        // `isCurrentValidForExtraction` needs something stored (`BasicResourceContainer.java:88-91`).
        assert!(!output.is_current_valid_for_extraction(AutomationType::Manual));

        host.transaction(|host, tx| -> Result<(), ()> {
            // Internal insertion then manual extraction, as a machine does.
            assert_eq!(
                output.insert(stone, 3, host, tx, AutomationType::Internal),
                Ok(3)
            );
            assert!(output.is_current_valid_for_extraction(AutomationType::Manual));
            assert_eq!(
                output.extract(stone, 2, host, tx, AutomationType::Manual),
                Ok(2)
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn output_slot_reports_a_decrease_from_before_the_change() {
        use std::sync::atomic::{AtomicI32, Ordering};
        let (mut host, r) = host_with(&["minecraft:iron_ingot"]);
        let ingot = &r[0];

        let decreased = Arc::new(AtomicI32::new(0));
        let counter = Arc::clone(&decreased);
        let output = OutputInventorySlot::at(None, 0, 0);
        output.set_on_take_check(OutputTakeCheck {
            on_take: Arc::new(|_| {}),
            on_decrease: Arc::new(move || {
                counter.fetch_add(1, Ordering::Relaxed);
            }),
        });

        host.transaction(|host, tx| -> Result<(), ()> {
            output
                .insert(ingot, 4, host, tx, AutomationType::Internal)
                .unwrap();
            Ok(())
        })
        .unwrap();
        // Filling the slot is not a decrease.
        assert_eq!(decreased.load(Ordering::Relaxed), 0);

        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                output.extract(ingot, 1, host, tx, AutomationType::Manual),
                Ok(1)
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(decreased.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn fuel_burns_at_half_rate_and_keeps_the_container() {
        let (mut host, r) = host_with(&["minecraft:lava_bucket", "minecraft:bucket"]);
        let (lava_bucket, bucket) = (&r[0], &r[1]);

        let lava = lava_bucket.clone();
        let container_item = bucket.clone();
        let slot = FuelInventorySlot::for_fuel(
            Arc::new(move |_, resource: &ItemResource| {
                resource == &lava || resource == &container_item
            }),
            None,
            0,
            0,
        );
        host.transaction(|host, tx| -> Result<(), ()> {
            slot.base()
                .insert(lava_bucket, 1, host, tx, AutomationType::Internal)
                .unwrap();
            Ok(())
        })
        .unwrap();

        // 20 000 ticks of fuel burn at half rate for 10 000 ticks, and the bucket comes back.
        let container = bucket.to_stack(1).unwrap();
        let ticks = slot.burn(&mut host, 20_000, Some(&container)).unwrap();
        assert_eq!(ticks, 10_000);
        assert_eq!(slot.base().resource(), Some(bucket.clone()));

        // An empty fuel slot burns nothing.
        let empty = FuelInventorySlot::for_fuel(Arc::new(|_, _: &ItemResource| false), None, 0, 0);
        assert_eq!(empty.burn(&mut host, 20_000, None).unwrap(), 0);
    }

    #[test]
    fn last_transfer_direction_round_trips_through_its_journal_and_nbt() {
        let journal = Arc::new(LastDirectionJournal::new());
        assert!(journal.is_unknown());
        journal.reset();
        assert_eq!(journal.direction(), LastTransferDirection::Unknown);
        for direction in LastTransferDirection::VALUES {
            assert_eq!(
                LastTransferDirection::from_serialized_name(direction.serialized_name()),
                Some(direction)
            );
            assert_eq!(direction.ordinal(), direction as usize);
        }

        journal
            .update_direction(LastTransferDirection::FillFromItem, None, None)
            .unwrap();
        let mut output = Compound::new();
        journal.serialize(&mut output);
        assert_eq!(
            output.get(&JavaString::from(LAST_TRANSFER_DIRECTION)),
            Some(&Tag::String(JavaString::from("fill_from_item")))
        );

        let read = LastDirectionJournal::new();
        read.deserialize(&output);
        assert_eq!(read.direction(), LastTransferDirection::FillFromItem);
    }

    #[test]
    fn slot_overlay_textures_are_mekanism_slot_overlays() {
        assert_eq!(
            SlotOverlay::Minus.texture_id(),
            "mekanism:slot/overlay/minus"
        );
        assert_eq!(
            SlotOverlay::Module.texture_id(),
            "mekanism:slot/overlay/module"
        );
        assert_eq!(SlotOverlay::VALUES.len(), 11);
    }
}
