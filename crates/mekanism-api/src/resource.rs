// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Generic resource containers, large resource stacks, and `mod_api::ResourceHandler` adapters
//! (`mekanism.api.resource`).

use crate::preconditions::{PreconditionError, check_non_negative_i64};
use crate::serialization_constants;
use crate::transaction::{RateLimitError, RateLimitTracker, or_infinite};
use crate::{AutomationType, ContentsListener};
use mod_api::{
    Compound, Host, InvalidTransactionContext, JavaString, Overanswered, ResourceHandler,
    ServerHost, SnapshotJournal, Tag, TransactionContext, TransactionError,
};
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

/// Clamps a non-negative `i64` to `i32::MAX` (matching Guava's `Ints.saturatedCast` for `>= 0`).
#[inline]
pub(crate) fn saturated_i64_to_i32(value: i64) -> i32 {
    value.clamp(0, i64::from(i32::MAX)) as i32
}

/// Bridges the non-negative Java long amount of a storage handler to Sunrise's unsigned read.
pub fn handler_amount(value: i64) -> u64 {
    match u64::try_from(value) {
        Ok(value) => value,
        Err(error) => {
            log::error!(
                "Storage handler returned a negative amount or capacity ({value}): {error}"
            );
            0
        }
    }
}

/// Error constructing or growing a [`LargeResourceStack`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LargeStackError {
    /// Amount was negative.
    NegativeAmount(i64),
    /// `resource.is_none()` did not match `amount == 0`.
    EmptyMismatch,
    /// Attempted to grow an empty stack by a positive amount.
    GrowEmpty,
    /// Growing the stack overflowed `i64::MAX` when `clamp` was `false`.
    Overflow,
}

impl fmt::Display for LargeStackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeAmount(v) => write!(f, "Expected value to be non-negative: {v}"),
            Self::EmptyMismatch => {
                f.write_str("The resource can only be empty if the amount is zero")
            }
            Self::GrowEmpty => f.write_str("Cannot grow empty stack"),
            Self::Overflow => f.write_str("Long overflow growing resource stack"),
        }
    }
}

impl std::error::Error for LargeStackError {}

impl From<PreconditionError> for LargeStackError {
    fn from(err: PreconditionError) -> Self {
        match err {
            PreconditionError::NegativeI64(v) => Self::NegativeAmount(v),
            _ => Self::EmptyMismatch,
        }
    }
}

/// Error returned by transactional resource container operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferError {
    /// Requested transfer amount was negative.
    NegativeAmount(i32),
    /// Supplied [`TransactionContext`] was not the innermost open transaction on `host`.
    InvalidTransaction,
    /// Per-tick rate limit consumption failed.
    RateLimit(RateLimitError),
    /// Invalid resource stack invariant.
    InvalidStack(LargeStackError),
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeAmount(v) => write!(f, "Expected amount to be non-negative: {v}"),
            Self::InvalidTransaction => f.write_str("invalid transaction context"),
            Self::RateLimit(err) => err.fmt(f),
            Self::InvalidStack(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for TransferError {}

impl From<InvalidTransactionContext> for TransferError {
    fn from(_: InvalidTransactionContext) -> Self {
        Self::InvalidTransaction
    }
}

impl From<RateLimitError> for TransferError {
    fn from(err: RateLimitError) -> Self {
        match err {
            RateLimitError::InvalidTransaction => Self::InvalidTransaction,
            other => Self::RateLimit(other),
        }
    }
}

impl From<LargeStackError> for TransferError {
    fn from(err: LargeStackError) -> Self {
        Self::InvalidStack(err)
    }
}

impl TransferError {
    /// Converts this error into Sunrise's [`TransactionError<Overanswered>`] at a
    /// [`ResourceHandler`] boundary.
    pub fn into_transaction_error(self) -> TransactionError<Overanswered> {
        match self {
            Self::InvalidTransaction => TransactionError::InvalidContext,
            Self::NegativeAmount(_) | Self::RateLimit(_) | Self::InvalidStack(_) => {
                TransactionError::Unavailable
            }
        }
    }
}

/// A resource paired with a `long` (`i64`) amount (`mekanism.api.resource.LargeResourceStack`).
///
/// Sunrise transfer resources (`mod_api::ItemResource`, `mod_api::FluidResource`,
/// `ChemicalResource`) are always non-empty; emptiness is represented by `resource == None` and
/// `amount == 0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LargeResourceStack<R> {
    resource: Option<R>,
    amount: i64,
}

impl<R> Default for LargeResourceStack<R> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<R> LargeResourceStack<R> {
    /// Returns the empty stack (`None`, `0`).
    pub const fn empty() -> Self {
        Self {
            resource: None,
            amount: 0,
        }
    }

    /// Creates a stack enforcing Mekanism's strict constructor invariant:
    /// `amount >= 0` and `resource.is_none() == (amount == 0)`.
    pub fn new(resource: Option<R>, amount: i64) -> Result<Self, LargeStackError> {
        check_non_negative_i64(amount)?;
        if resource.is_none() != (amount == 0) {
            return Err(LargeStackError::EmptyMismatch);
        }
        Ok(Self { resource, amount })
    }

    /// Creates a stack from a non-empty `resource` and `amount`, collapsing `amount == 0` into
    /// [`Self::empty`] (matches `LargeResourceStack.StackHelper#createStack`).
    pub fn of(resource: R, amount: i64) -> Result<Self, PreconditionError> {
        check_non_negative_i64(amount)?;
        if amount == 0 {
            Ok(Self::empty())
        } else {
            Ok(Self {
                resource: Some(resource),
                amount,
            })
        }
    }

    /// Creates a stack from an optional resource and `amount`, returning [`Self::empty`] if either
    /// is empty (matches `LargeResourceStack.StackHelper#createStack`).
    pub fn of_opt(resource: Option<R>, amount: i64) -> Result<Self, PreconditionError> {
        check_non_negative_i64(amount)?;
        match resource {
            Some(res) if amount > 0 => Ok(Self {
                resource: Some(res),
                amount,
            }),
            _ => Ok(Self::empty()),
        }
    }

    /// Returns the stored resource, or `None` if empty.
    pub fn resource(&self) -> Option<&R> {
        self.resource.as_ref()
    }

    /// Consumes this stack and returns the stored resource, if non-empty.
    pub fn into_resource(self) -> Option<R> {
        self.resource
    }

    /// Returns the stored amount (`0` when empty).
    pub const fn amount(&self) -> i64 {
        self.amount
    }

    /// Returns the stored amount clamped to `0..=i32::MAX` (`LargeResourceStack#amountAsInt`).
    pub const fn amount_as_int(&self) -> i32 {
        if self.amount > i32::MAX as i64 {
            i32::MAX
        } else {
            self.amount as i32
        }
    }

    /// Returns the stored amount clamped to `0..=u32::MAX`.
    pub const fn amount_as_u32(&self) -> u32 {
        if self.amount > u32::MAX as i64 {
            u32::MAX
        } else {
            self.amount as u32
        }
    }

    /// Returns `true` if `amount == 0`.
    pub const fn is_empty(&self) -> bool {
        self.amount == 0
    }

    /// Returns `true` if this stack holds a resource equal to `resource`.
    pub fn matches(&self, resource: &R) -> bool
    where
        R: PartialEq,
    {
        self.resource.as_ref() == Some(resource)
    }

    /// Returns `true` if this stack's resource (or emptiness) matches `resource`.
    pub fn matches_opt(&self, resource: Option<&R>) -> bool
    where
        R: PartialEq,
    {
        self.resource.as_ref() == resource
    }

    /// Returns a new stack grown by `amount_to_grow` (`LargeResourceStack#grow`).
    ///
    /// If `clamp` is `true`, overflow clamps to `i64::MAX`; otherwise returns
    /// [`LargeStackError::Overflow`].
    pub fn grow(&self, amount_to_grow: i64, clamp: bool) -> Result<Self, LargeStackError>
    where
        R: Clone,
    {
        check_non_negative_i64(amount_to_grow)?;
        if amount_to_grow == 0 {
            return Ok(self.clone());
        }
        if self.is_empty() {
            return Err(LargeStackError::GrowEmpty);
        }
        let next = if clamp {
            self.amount.saturating_add(amount_to_grow)
        } else {
            self.amount
                .checked_add(amount_to_grow)
                .ok_or(LargeStackError::Overflow)?
        };
        Ok(Self {
            resource: self.resource.clone(),
            amount: next,
        })
    }
}

impl<R: fmt::Display> fmt::Display for LargeResourceStack<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.resource {
            Some(res) => write!(f, "{}x {res}", self.amount),
            None => write!(f, "0x empty"),
        }
    }
}

/// NBT tag serializer/deserializer for a transfer resource type
/// (ports `LargeResourceStack.StackHelper<RESOURCE>`).
pub trait ResourceTagCodec<R>: Send + Sync {
    /// Encodes a non-empty resource into an NBT [`Tag`].
    fn encode_resource(&self, host: &dyn Host, resource: &R) -> Option<Tag>;

    /// Decodes a non-empty resource from an NBT [`Tag`].
    fn decode_resource(&self, host: &dyn Host, tag: &Tag) -> Option<R>;

    /// Encodes a non-empty [`LargeResourceStack`] as `{ "type": <resource>, "amount": <long> }`.
    fn encode_stack(&self, host: &dyn Host, stack: &LargeResourceStack<R>) -> Option<Tag> {
        let resource = stack.resource()?;
        let encoded = self.encode_resource(host, resource)?;
        Some(Tag::compound([
            (serialization_constants::TYPE, encoded),
            (serialization_constants::AMOUNT, Tag::Long(stack.amount())),
        ]))
    }

    /// Decodes a [`LargeResourceStack`] from `{ "type": <resource>, "amount": <long> }`.
    fn decode_stack(&self, host: &dyn Host, tag: &Tag) -> Option<LargeResourceStack<R>> {
        let Tag::Compound(_) = tag else {
            return None;
        };
        let amount = match tag.get(serialization_constants::AMOUNT)? {
            Tag::Long(v) => *v,
            Tag::Int(v) => i64::from(*v),
            Tag::Short(v) => i64::from(*v),
            Tag::Byte(v) => i64::from(*v),
            _ => return None,
        };
        if amount < 0 {
            return None;
        }
        if amount == 0 {
            return Some(LargeResourceStack::empty());
        }
        let resource_tag = tag.get(serialization_constants::TYPE)?;
        let resource = self.decode_resource(host, resource_tag)?;
        Some(LargeResourceStack {
            resource: Some(resource),
            amount,
        })
    }

    /// Stores `stack` into `output` under `key` only when non-empty
    /// (`StackHelper#storeNonEmpty`).
    fn store_non_empty(
        &self,
        host: &dyn Host,
        output: &mut Compound,
        key: &str,
        stack: &LargeResourceStack<R>,
    ) {
        if !stack.is_empty()
            && let Some(encoded) = self.encode_stack(host, stack)
        {
            output.insert(JavaString::from(key), encoded);
        }
    }

    /// Reads `key` from `input`, returning [`LargeResourceStack::empty`] if absent or invalid
    /// (`StackHelper#readOrEmpty`).
    fn read_or_empty(&self, host: &dyn Host, input: &Compound, key: &str) -> LargeResourceStack<R> {
        input
            .get(&JavaString::from(key))
            .and_then(|tag| self.decode_stack(host, tag))
            .unwrap_or_else(LargeResourceStack::empty)
    }
}

/// Generic single-slot/single-tank resource container (`mekanism.api.resource.IResourceContainer`).
pub trait ResourceContainer<R: Clone + PartialEq + Send + Sync + 'static>: Send + Sync {
    /// Returns the stored stack (empty when nothing is stored).
    fn as_stack(&self) -> LargeResourceStack<R>;

    /// Returns the stored resource, or `None` when empty.
    fn resource(&self) -> Option<R> {
        self.as_stack().into_resource()
    }

    /// Returns the stored amount as a `long` (`0..=i64::MAX`).
    fn amount_as_long(&self) -> i64 {
        self.as_stack().amount()
    }

    /// Returns the stored amount clamped to `0..=i32::MAX`.
    fn amount_as_int(&self) -> i32 {
        saturated_i64_to_i32(self.amount_as_long())
    }

    /// Inserts up to `amount` of `resource` inside `tx` using `automation_type`.
    fn insert(
        &self,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError>;

    /// Extracts up to `amount` of `resource` inside `tx` using `automation_type`.
    fn extract(
        &self,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError>;

    /// Returns the container capacity for `resource` (`None` for general capacity).
    ///
    /// Implementations should return `0` for any `Some(r)` where [`Self::is_valid`] is `false`.
    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&R>) -> i64;

    /// Returns the container capacity clamped to `0..=i32::MAX`.
    fn capacity_as_int(&self, host: &dyn Host, resource: Option<&R>) -> i32 {
        saturated_i64_to_i32(self.capacity_as_long(host, resource))
    }

    /// Returns how much more of `resource` (`None` for the currently stored resource) is needed
    /// to fill this container (`IResourceContainer#getNeededAsLong`).
    fn needed_as_long(&self, host: &dyn Host, resource: Option<&R>) -> i64 {
        let current = self.resource();
        match resource {
            None => (self.capacity_as_long(host, current.as_ref()) - self.amount_as_long()).max(0),
            Some(target) => {
                if let Some(ref cur) = current
                    && cur != target
                {
                    return 0;
                }
                (self.capacity_as_long(host, Some(target)) - self.amount_as_long()).max(0)
            }
        }
    }

    /// Returns [`Self::needed_as_long`] clamped to `0..=i32::MAX`.
    fn needed_as_int(&self, host: &dyn Host, resource: Option<&R>) -> i32 {
        saturated_i64_to_i32(self.needed_as_long(host, resource))
    }

    /// Returns whether `resource` is generally allowed in this container.
    fn is_valid(&self, host: &dyn Host, resource: &R) -> bool;

    /// Returns whether the currently stored resource may be extracted via `automation_type`.
    fn is_current_valid_for_extraction(&self, _automation_type: AutomationType) -> bool {
        true
    }

    /// Returns whether `resource` may be inserted via `automation_type`.
    fn is_valid_for_insertion(
        &self,
        _host: &dyn Host,
        _resource: &R,
        _automation_type: AutomationType,
    ) -> bool {
        true
    }

    /// Returns `true` if `amount_as_long() == 0`.
    fn is_empty(&self) -> bool {
        self.amount_as_long() == 0
    }

    /// Returns `true` if `amount_as_long() >= capacity_as_long(resource())`.
    fn is_full(&self, host: &dyn Host) -> bool {
        let current = self.resource();
        self.amount_as_long() >= self.capacity_as_long(host, current.as_ref())
    }

    /// Overrides the container's contents, enlisting in `tx` when provided or firing listeners
    /// immediately when `tx` is `None`.
    fn set_contents(
        &self,
        contents: LargeResourceStack<R>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext>;

    /// Convenience helper building a [`LargeResourceStack`] from `resource` and `stored_amount`
    /// and delegating to [`Self::set_contents`].
    fn set_contents_parts(
        &self,
        resource: Option<R>,
        stored_amount: i64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), TransferError> {
        let stack =
            LargeResourceStack::of_opt(resource, stored_amount).map_err(LargeStackError::from)?;
        self.set_contents(stack, tx)?;
        Ok(())
    }

    /// Copies contents from `other` into this container (`IResourceContainer#copyContents`).
    fn copy_contents(
        &self,
        other: &dyn ResourceContainer<R>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.set_contents(other.as_stack(), tx)
    }

    /// Serializes stored contents into `output` under [`serialization_constants::STORED`].
    fn serialize_tag(
        &self,
        host: &dyn Host,
        codec: &dyn ResourceTagCodec<R>,
        output: &mut Compound,
    ) {
        codec.store_non_empty(
            host,
            output,
            serialization_constants::STORED,
            &self.as_stack(),
        );
    }

    /// Deserializes stored contents from `input` under [`serialization_constants::STORED`].
    fn deserialize_tag(&self, host: &dyn Host, codec: &dyn ResourceTagCodec<R>, input: &Compound) {
        let stack = codec.read_or_empty(host, input, serialization_constants::STORED);
        if let Err(error) = self.set_contents(stack, None) {
            log::error!("Failed to load resource container: {error:?}");
        }
    }
}

/// Predicate controlling whether a resource may be inserted or extracted under an [`AutomationType`].
pub type ResourceAutomationPredicate<R> = Box<dyn Fn(&R, AutomationType) -> bool + Send + Sync>;
/// Predicate controlling whether a resource is generally valid for a container.
pub type ResourceValidator<R> = Box<dyn Fn(&dyn Host, &R) -> bool + Send + Sync>;

/// Basic transactional resource container backed by [`SnapshotJournal`]
/// (`mekanism.api.resource.BasicResourceContainer`).
pub struct BasicResourceContainer<R: Clone + PartialEq + Send + Sync + 'static> {
    can_extract: ResourceAutomationPredicate<R>,
    can_insert: ResourceAutomationPredicate<R>,
    validator: ResourceValidator<R>,
    insertion_rate_limiter: Box<dyn RateLimitTracker>,
    extraction_rate_limiter: Box<dyn RateLimitTracker>,
    listener: Option<Arc<dyn ContentsListener>>,
    capacity: i64,
    current: Mutex<LargeResourceStack<R>>,
}

impl<R: Clone + PartialEq + Send + Sync + 'static> BasicResourceContainer<R> {
    /// Creates a new [`BasicResourceContainer`] wrapped in an [`Arc`] ready to enlist in
    /// [`SnapshotJournal`].
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        capacity: i64,
        can_extract: impl Fn(&R, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&R, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &R) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Arc<Self>, PreconditionError> {
        check_non_negative_i64(capacity)?;
        Ok(Arc::new(Self {
            can_extract: Box::new(can_extract),
            can_insert: Box::new(can_insert),
            validator: Box::new(validator),
            insertion_rate_limiter: or_infinite(insertion_rate_limiter),
            extraction_rate_limiter: or_infinite(extraction_rate_limiter),
            listener,
            capacity,
            current: Mutex::new(LargeResourceStack::empty()),
        }))
    }

    fn notify_changed(&self) {
        if let Some(listener) = &self.listener {
            listener.on_contents_changed();
        }
    }

    /// Returns the base configured capacity before resource validation.
    pub const fn raw_capacity(&self) -> i64 {
        self.capacity
    }

    /// Sets the contents on an `Arc<Self>`, enlisting in `tx` when present.
    pub fn set_contents_arc(
        self: &Arc<Self>,
        contents: LargeResourceStack<R>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        let same = {
            let guard = self.current.lock().expect("container lock poisoned");
            *guard == contents
        };
        if same {
            return Ok(());
        }
        match tx {
            None => {
                {
                    let mut guard = self.current.lock().expect("container lock poisoned");
                    *guard = contents;
                }
                self.notify_changed();
                Ok(())
            }
            Some((host, tx)) => {
                self.update_snapshots(host, tx)?;
                let mut guard = self.current.lock().expect("container lock poisoned");
                *guard = contents;
                Ok(())
            }
        }
    }
}

impl<R: Clone + PartialEq + Send + Sync + 'static> SnapshotJournal for BasicResourceContainer<R> {
    type Snapshot = LargeResourceStack<R>;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.current
            .lock()
            .expect("container lock poisoned")
            .clone()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        let mut guard = self.current.lock().expect("container lock poisoned");
        *guard = snapshot;
    }

    fn on_root_commit(&self, original_snapshot: Self::Snapshot, _host: &mut dyn ServerHost) {
        let changed = {
            let guard = self.current.lock().expect("container lock poisoned");
            *guard != original_snapshot
        };
        if changed {
            self.notify_changed();
        }
    }
}

impl<R: Clone + PartialEq + Send + Sync + 'static> ResourceContainer<R>
    for Arc<BasicResourceContainer<R>>
{
    fn as_stack(&self) -> LargeResourceStack<R> {
        self.current
            .lock()
            .expect("container lock poisoned")
            .clone()
    }

    fn is_valid(&self, host: &dyn Host, resource: &R) -> bool {
        (self.validator)(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        let guard = self.current.lock().expect("container lock poisoned");
        guard
            .resource()
            .is_some_and(|res| (self.can_extract)(res, automation_type))
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &R,
        automation_type: AutomationType,
    ) -> bool {
        self.is_valid(host, resource) && (self.can_insert)(resource, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&R>) -> i64 {
        match resource {
            None => self.capacity,
            Some(res) if self.is_valid(host, res) => self.capacity,
            Some(_) => 0,
        }
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<R>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        BasicResourceContainer::set_contents_arc(self, contents, tx)
    }

    fn insert(
        &self,
        resource: &R,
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
        let cap = self.capacity_as_long(host, Some(resource));
        let mut needed = saturated_i64_to_i32(cap.saturating_sub(current_stored));
        let insertion_rate = self.insertion_rate_limiter.remaining_limit(automation_type);
        needed = needed.min(insertion_rate);
        if needed <= 0 || !(self.can_insert)(resource, automation_type) {
            return Ok(0);
        }
        let to_add = amount.min(needed);
        let next = LargeResourceStack::of(resource.clone(), current_stored + i64::from(to_add))
            .map_err(LargeStackError::from)?;
        self.set_contents_arc(next, Some((host, tx)))?;
        self.insertion_rate_limiter
            .consume_limit(to_add, automation_type, host, tx)?;
        Ok(to_add)
    }

    fn extract(
        &self,
        resource: &R,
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
        if amount == 0
            || !current.matches(resource)
            || !self.is_current_valid_for_extraction(automation_type)
        {
            return Ok(0);
        }
        let current_stored = current.amount();
        let mut to_remove = amount.min(saturated_i64_to_i32(current_stored));
        let extraction_rate = self
            .extraction_rate_limiter
            .remaining_limit(automation_type);
        to_remove = to_remove.min(extraction_rate);
        if to_remove > 0 {
            let next =
                LargeResourceStack::of(resource.clone(), current_stored - i64::from(to_remove))
                    .map_err(LargeStackError::from)?;
            self.set_contents_arc(next, Some((host, tx)))?;
            self.extraction_rate_limiter
                .consume_limit(to_remove, automation_type, host, tx)?;
        }
        Ok(to_remove)
    }
}

/// Trait implemented by wrappers around a [`ResourceContainer`] so callers can locate the
/// innermost backing container (`ResourceContainerWrapper#getInternal`).
pub trait ResourceContainerUnwrap<R: Clone + PartialEq + Send + Sync + 'static>:
    ResourceContainer<R>
{
    /// Returns the innermost underlying [`ResourceContainer`].
    fn innermost(&self) -> &dyn ResourceContainer<R>;
}

/// Delegating wrapper around a [`ResourceContainer`] (`mekanism.api.resource.ResourceContainerWrapper`).
pub struct ResourceContainerWrapper<R, C> {
    internal: C,
    _marker: PhantomData<fn() -> R>,
}

impl<R, C> ResourceContainerWrapper<R, C> {
    /// Wraps `internal`.
    pub const fn new(internal: C) -> Self {
        Self {
            internal,
            _marker: PhantomData,
        }
    }

    /// Borrows the direct wrapped container.
    pub const fn internal(&self) -> &C {
        &self.internal
    }
}

impl<R, C> ResourceContainer<R> for ResourceContainerWrapper<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R>,
{
    fn as_stack(&self) -> LargeResourceStack<R> {
        self.internal.as_stack()
    }

    fn resource(&self) -> Option<R> {
        self.internal.resource()
    }

    fn amount_as_long(&self) -> i64 {
        self.internal.amount_as_long()
    }

    fn insert(
        &self,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.internal
            .insert(resource, amount, host, tx, automation_type)
    }

    fn extract(
        &self,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.internal
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&R>) -> i64 {
        self.internal.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &R) -> bool {
        self.internal.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.internal
            .is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &R,
        automation_type: AutomationType,
    ) -> bool {
        self.internal
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<R>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.internal.set_contents(contents, tx)
    }

    fn copy_contents(
        &self,
        other: &dyn ResourceContainer<R>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.internal.copy_contents(other, tx)
    }

    fn serialize_tag(
        &self,
        host: &dyn Host,
        codec: &dyn ResourceTagCodec<R>,
        output: &mut Compound,
    ) {
        self.internal.serialize_tag(host, codec, output);
    }

    fn deserialize_tag(&self, host: &dyn Host, codec: &dyn ResourceTagCodec<R>, input: &Compound) {
        self.internal.deserialize_tag(host, codec, input);
    }
}

impl<R, C> ResourceContainerUnwrap<R> for ResourceContainerWrapper<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R>,
{
    fn innermost(&self) -> &dyn ResourceContainer<R> {
        &self.internal
    }
}

/// Multi-container handler exposing indexed [`ResourceContainer`]s with [`AutomationType`]
/// awareness (`mekanism.api.resource.IMekanismResourceHandler`).
pub trait MekanismResourceHandler<R: Clone + PartialEq + Send + Sync + 'static>:
    Send + Sync
{
    /// Concrete container type managed by this handler.
    type Container: ResourceContainer<R>;

    /// Returns the slice of containers exposed by this handler.
    fn containers(&self) -> &[Self::Container];

    /// Returns the container at `index`, if in bounds.
    fn container(&self, index: usize) -> Option<&Self::Container> {
        self.containers().get(index)
    }

    /// Inserts up to `amount` of `resource` into `index` using `automation_type`.
    fn insert_at_with_automation(
        &self,
        index: usize,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        let Some(container) = self.container(index) else {
            return Ok(0);
        };
        container.insert(resource, amount, host, tx, automation_type)
    }

    /// Inserts up to `amount` of `resource` across all containers using Mekanism's two-pass
    /// strategy: merge into matching non-empty containers first, then fill empty containers
    /// (`IMekanismResourceHandler#insert(RESOURCE, int, TransactionContext, AutomationType)`).
    fn insert_with_automation(
        &self,
        resource: &R,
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
        let containers = self.containers();
        if containers.is_empty() || amount == 0 {
            return Ok(0);
        }
        if containers.len() == 1 {
            return containers[0].insert(resource, amount, host, tx, automation_type);
        }
        let mut inserted = 0;
        let mut empty_indices = Vec::with_capacity(containers.len());
        for (idx, container) in containers.iter().enumerate() {
            if container.is_empty() {
                empty_indices.push(idx);
            } else {
                inserted +=
                    container.insert(resource, amount - inserted, host, tx, automation_type)?;
                if inserted == amount {
                    return Ok(inserted);
                }
            }
        }
        for idx in empty_indices {
            inserted +=
                containers[idx].insert(resource, amount - inserted, host, tx, automation_type)?;
            if inserted == amount {
                return Ok(inserted);
            }
        }
        Ok(inserted)
    }

    /// Extracts up to `amount` of `resource` from `index` using `automation_type`.
    fn extract_at_with_automation(
        &self,
        index: usize,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        let Some(container) = self.container(index) else {
            return Ok(0);
        };
        container.extract(resource, amount, host, tx, automation_type)
    }

    /// Extracts up to `amount` of `resource` from containers in order
    /// (`IMekanismResourceHandler#extract(RESOURCE, int, TransactionContext, AutomationType)`).
    fn extract_with_automation(
        &self,
        resource: &R,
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
        let mut extracted = 0;
        for container in self.containers() {
            extracted +=
                container.extract(resource, amount - extracted, host, tx, automation_type)?;
            if extracted == amount {
                break;
            }
        }
        Ok(extracted)
    }
}

/// Bridges any [`MekanismResourceHandler`] onto Sunrise's [`mod_api::ResourceHandler`], using
/// [`AutomationType::External`] by default (matching `IMekanismResourceHandler#defaultAutomationType`).
pub struct ResourceHandlerAdapter<R, H> {
    handler: H,
    automation_type: AutomationType,
    _marker: PhantomData<fn() -> R>,
}

impl<R, H> ResourceHandlerAdapter<R, H> {
    /// Adapts `handler` for external capability exposure (`AutomationType::External`).
    pub const fn external(handler: H) -> Self {
        Self::with_automation(handler, AutomationType::External)
    }

    /// Adapts `handler` with an explicit [`AutomationType`].
    pub const fn with_automation(handler: H, automation_type: AutomationType) -> Self {
        Self {
            handler,
            automation_type,
            _marker: PhantomData,
        }
    }

    /// Borrows the underlying Mekanism handler.
    pub const fn inner(&self) -> &H {
        &self.handler
    }
}

impl<R, H> ResourceHandler<R> for ResourceHandlerAdapter<R, H>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    H: MekanismResourceHandler<R>,
{
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        self.handler.containers().len()
    }

    fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<R> {
        self.handler.container(index)?.resource()
    }

    fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
        self.handler
            .container(index)
            .map_or(0, |c| crate::resource::handler_amount(c.amount_as_long()))
    }

    fn capacity(&self, host: &mut dyn ServerHost, index: usize, resource: Option<&R>) -> u64 {
        self.handler.container(index).map_or(0, |c| {
            crate::resource::handler_amount(c.capacity_as_long(host, resource))
        })
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &R) -> bool {
        self.handler
            .container(index)
            .is_some_and(|c| c.is_valid(host, resource))
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.handler
            .insert_at_with_automation(index, resource, clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.handler
            .extract_at_with_automation(index, resource, clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.handler
            .insert_with_automation(resource, clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.handler
            .extract_with_automation(resource, clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::functions::{internal_only, not_external};
    use crate::transaction::internal_bypass_rate_limit;
    use mod_api::HostTransaction;
    use mod_api::testing::FakeHost;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct TestRes(&'static str);

    struct TestHandler {
        containers: Vec<Arc<BasicResourceContainer<TestRes>>>,
    }

    impl MekanismResourceHandler<TestRes> for TestHandler {
        type Container = Arc<BasicResourceContainer<TestRes>>;

        fn containers(&self) -> &[Self::Container] {
            &self.containers
        }
    }

    #[test]
    fn large_resource_stack_invariants_and_grow() {
        let empty = LargeResourceStack::<TestRes>::empty();
        assert!(empty.is_empty());
        assert_eq!(empty.amount(), 0);
        assert_eq!(empty.grow(0, false), Ok(empty.clone()));
        assert_eq!(empty.grow(1, false), Err(LargeStackError::GrowEmpty));

        assert_eq!(
            LargeResourceStack::<TestRes>::new(None, 5),
            Err(LargeStackError::EmptyMismatch)
        );
        assert_eq!(
            LargeResourceStack::new(Some(TestRes("a")), 0),
            Err(LargeStackError::EmptyMismatch)
        );
        assert_eq!(
            LargeResourceStack::new(Some(TestRes("a")), -1),
            Err(LargeStackError::NegativeAmount(-1))
        );

        let stack = LargeResourceStack::of(TestRes("a"), i64::MAX - 5).unwrap();
        assert_eq!(stack.amount_as_int(), i32::MAX);
        assert_eq!(stack.grow(10, true).unwrap().amount(), i64::MAX);
        assert_eq!(stack.grow(10, false), Err(LargeStackError::Overflow));
        assert!(stack.matches(&TestRes("a")));
        assert!(!stack.matches(&TestRes("b")));
    }

    #[test]
    fn basic_container_commits_aborts_and_respects_rate_limits() {
        let notifications = Arc::new(AtomicUsize::new(0));
        let notify_hits = Arc::clone(&notifications);
        let tick = Arc::new(AtomicI64::new(1));
        let tick_reader = Arc::clone(&tick);

        let container = BasicResourceContainer::new(
            1_000,
            not_external,
            |_, _| true,
            |_, r: &TestRes| r.0 != "forbidden",
            Some(Box::new(internal_bypass_rate_limit(
                move || tick_reader.load(Ordering::Relaxed),
                || 100,
            ))),
            None,
            Some(Arc::new(move || {
                notify_hits.fetch_add(1, Ordering::Relaxed);
            })),
        )
        .unwrap();

        let mut host = FakeHost::new();

        // Aborted transaction rolls back contents and does not notify listener.
        let res: Result<(), TransactionError<&str>> = host.transaction(|host, tx| {
            let inserted = container
                .insert(&TestRes("h2"), 250, host, tx, AutomationType::External)
                .unwrap();
            assert_eq!(inserted, 100); // clamped by rate limit
            assert_eq!(container.amount_as_long(), 100);
            Err("abort")
        });
        assert!(res.is_err());
        assert!(container.is_empty());
        assert_eq!(notifications.load(Ordering::Relaxed), 0);

        // Committed transaction updates contents and fires listener once at root commit.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                container
                    .insert(
                        &TestRes("forbidden"),
                        50,
                        host,
                        tx,
                        AutomationType::Internal
                    )
                    .unwrap(),
                0
            );
            let a = container
                .insert(&TestRes("h2"), 250, host, tx, AutomationType::External)
                .unwrap();
            assert_eq!(a, 100);
            // Internal bypasses rate limiter.
            let b = container
                .insert(&TestRes("h2"), 250, host, tx, AutomationType::Internal)
                .unwrap();
            assert_eq!(b, 250);
            // Different resource rejected while non-empty.
            assert_eq!(
                container
                    .insert(&TestRes("o2"), 50, host, tx, AutomationType::Internal)
                    .unwrap(),
                0
            );
            // External extract blocked by not_external.
            assert_eq!(
                container
                    .extract(&TestRes("h2"), 50, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            Ok(())
        })
        .unwrap();

        assert_eq!(container.amount_as_long(), 350);
        assert_eq!(notifications.load(Ordering::Relaxed), 1);
        assert_eq!(container.needed_as_long(&host, Some(&TestRes("h2"))), 650);
        assert_eq!(container.needed_as_long(&host, Some(&TestRes("o2"))), 0);
        assert_eq!(container.needed_as_long(&host, None), 650);
    }

    #[test]
    fn mekanism_handler_merges_existing_before_empty_slots() {
        let c0 = BasicResourceContainer::new(
            100,
            |_, _| true,
            |_, _| true,
            |_, _: &TestRes| true,
            None,
            None,
            None,
        )
        .unwrap();
        let c1 = BasicResourceContainer::new(
            100,
            |_, _| true,
            |_, _| true,
            |_, _: &TestRes| true,
            None,
            None,
            None,
        )
        .unwrap();
        // Pre-fill slot 1 so slot 0 is empty and slot 1 holds 40 of "a".
        c1.set_contents(LargeResourceStack::of(TestRes("a"), 40).unwrap(), None)
            .unwrap();

        let adapter = ResourceHandlerAdapter::external(TestHandler {
            containers: vec![Arc::clone(&c0), Arc::clone(&c1)],
        });
        let mut host = FakeHost::new();

        host.transaction(|host, tx| -> Result<(), ()> {
            let inserted = ResourceHandler::insert(&adapter, host, tx, &TestRes("a"), 80).unwrap();
            assert_eq!(inserted, 80);
            Ok(())
        })
        .unwrap();

        // Slot 1 filled to 100 first (+60), overflow (+20) went to empty slot 0.
        assert_eq!(c1.amount_as_long(), 100);
        assert_eq!(c0.amount_as_long(), 20);
        assert_eq!(c0.resource(), Some(TestRes("a")));
    }

    #[test]
    fn internal_only_container_rejects_external_adapter_writes() {
        let c = BasicResourceContainer::new(
            1_000,
            |_, _| true,
            internal_only,
            |_, _: &TestRes| true,
            None,
            None,
            None,
        )
        .unwrap();
        let adapter = ResourceHandlerAdapter::external(TestHandler {
            containers: vec![Arc::clone(&c)],
        });
        let mut host = FakeHost::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                ResourceHandler::insert(&adapter, host, tx, &TestRes("x"), 10).unwrap(),
                0
            );
            Ok(())
        })
        .unwrap();
    }
}
