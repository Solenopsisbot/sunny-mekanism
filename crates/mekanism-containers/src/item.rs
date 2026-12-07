// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Logistical Transporter item capability handler and per-side resolver
//! (`mekanism.common.capabilities.item`).
//!
//! Covers:
//! - [`TransporterItemHandler`][]: `capabilities/item/TransporterItemHandler.java`
//! - [`TransporterCapabilityResolver`][]: `capabilities/item/TransporterCapabilityResolver.java`

use mekanism_api::resource::TransferError;
use mod_api::{
    BlockPos, Direction, Host, ItemResource, LevelRef, Overanswered, ResourceHandler, ServerHost,
    TransactionContext, TransactionError,
};
use std::sync::{Arc, Mutex};

/// Minimal contract for Mekanism's `LogisticalTransporterBase` consumed by
/// [`TransporterItemHandler`] and [`TransporterCapabilityResolver`].
///
/// Implemented by `LogisticalTransporterBase` in packages E6/E7 (`content/network/transmitter`).
pub trait LogisticalTransporter: Send + Sync {
    /// Returns whether this transporter exposes its item insertion capability on `side`
    /// (`LogisticalTransporterBase#exposesInsertCap`).
    fn exposes_insert_cap(&self, side: Direction) -> bool;

    /// Returns this transporter's packed world position (`Transmitter#getWorldPositionLong`).
    fn world_position_long(&self) -> i64;

    /// Returns the maximum items accepted per transfer (`TransporterTier#getPullAmount`).
    fn pull_amount(&self) -> i32;

    /// Returns whether this transporter currently belongs to a transmitter network
    /// (`Transmitter#hasTransmitterNetwork`).
    fn has_transmitter_network(&self) -> bool;

    /// Returns the transporter's loaded level, if any (`Transmitter#getLevel`).
    fn level(&self, host: &dyn Host) -> Option<LevelRef>;

    /// Inserts up to `amount` (already capped by `pull_amount`) into the transporter network
    /// arriving from packed `from_pos` via `from_side`
    /// (`LogisticalTransporterBase#insertUnchecked`).
    #[allow(clippy::too_many_arguments)]
    fn insert_unchecked(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        from_pos: i64,
        from_side: Direction,
        resource: &ItemResource,
        amount: i32,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError>;
}

/// Computes `WorldUtils.relativePos(posLong, side)` on a packed [`BlockPos`].
#[inline]
pub const fn relative_pos_long(pos_long: i64, side: Direction) -> i64 {
    let p = BlockPos::unpack(pos_long);
    let [dx, dy, dz] = side.normal();
    BlockPos::new(p.x + dx, p.y + dy, p.z + dz).pack()
}

/// Single-slot insert-only [`ResourceHandler<ItemResource>`] exposing a Logistical Transporter to
/// adjacent blocks (`mekanism.common.capabilities.item.TransporterItemHandler`).
pub struct TransporterItemHandler {
    transporter: Arc<dyn LogisticalTransporter>,
    from_pos: i64,
    from_side: Direction,
}

impl TransporterItemHandler {
    /// Creates a handler for items entering `transporter` from packed `from_pos` via `from_side`.
    pub fn new(
        transporter: Arc<dyn LogisticalTransporter>,
        from_pos: i64,
        from_side: Direction,
    ) -> Self {
        Self {
            transporter,
            from_pos,
            from_side,
        }
    }

    /// Returns the underlying transporter (`TransporterItemHandler#getTransporter`).
    pub fn transporter(&self) -> &Arc<dyn LogisticalTransporter> {
        &self.transporter
    }

    /// Returns the packed neighbour position items arrive from.
    pub const fn from_pos(&self) -> i64 {
        self.from_pos
    }

    /// Returns the entry face on the transporter (`side.opposite()`).
    pub const fn from_side(&self) -> Direction {
        self.from_side
    }

    fn insert_inner(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if amount == 0 || !self.transporter.has_transmitter_network() {
            return Ok(0);
        }
        let Some(level) = self.transporter.level(host) else {
            return Ok(0);
        };
        let pull_limit = self.transporter.pull_amount().max(0);
        let requested = amount.min(i32::MAX as u32) as i32;
        let capped = requested.min(pull_limit);
        if capped == 0 {
            return Ok(0);
        }
        let inserted = self
            .transporter
            .insert_unchecked(
                host,
                level,
                self.from_pos,
                self.from_side,
                resource,
                capped,
                tx,
            )
            .map_err(TransferError::into_transaction_error)?;
        if inserted < 0 || inserted > capped {
            return Err(TransactionError::Unavailable);
        }
        Ok(inserted as u32)
    }
}

impl ResourceHandler<ItemResource> for TransporterItemHandler {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        1
    }

    fn resource(&self, _host: &mut dyn ServerHost, _index: usize) -> Option<ItemResource> {
        None
    }

    fn amount(&self, _host: &mut dyn ServerHost, _index: usize) -> u64 {
        0
    }

    fn capacity(
        &self,
        _host: &mut dyn ServerHost,
        index: usize,
        _resource: Option<&ItemResource>,
    ) -> u64 {
        if index == 0 {
            u64::from(self.transporter.pull_amount().max(0).unsigned_abs())
        } else {
            0
        }
    }

    fn is_valid(&self, _host: &mut dyn ServerHost, index: usize, _resource: &ItemResource) -> bool {
        index == 0
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if index != 0 {
            return Ok(0);
        }
        self.insert_inner(host, tx, resource, amount)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.insert_inner(host, tx, resource, amount)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        _index: usize,
        _resource: &ItemResource,
        _amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        Ok(0)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        _resource: &ItemResource,
        _amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        Ok(0)
    }
}

/// Lazily creates, caches, and invalidates per-side [`TransporterItemHandler`] instances for a
/// Logistical Transporter (`mekanism.common.capabilities.item.TransporterCapabilityResolver`).
///
/// Package B1's `CapabilityResolver` trait (in `crates/mekanism-capabilities`) can be implemented
/// directly on this type during merge, exposing [`mod_api::ITEMS`].
pub struct TransporterCapabilityResolver {
    transporter: Arc<dyn LogisticalTransporter>,
    /// Long-lived per-side handler instances reused across invalidations
    /// (`TransporterCapabilityResolver.transporterHandlers`).
    transporter_handlers: Mutex<[Option<Arc<TransporterItemHandler>>; 6]>,
    /// Currently active cached handlers per side (`TransporterCapabilityResolver.handlers`).
    active_handlers: Mutex<[Option<Arc<TransporterItemHandler>>; 6]>,
}

impl TransporterCapabilityResolver {
    /// Creates a resolver for `transporter`.
    pub fn new(transporter: Arc<dyn LogisticalTransporter>) -> Self {
        Self {
            transporter,
            transporter_handlers: Mutex::new(std::array::from_fn(|_| None)),
            active_handlers: Mutex::new(std::array::from_fn(|_| None)),
        }
    }

    /// Resolves the [`TransporterItemHandler`] for `side`, returning `None` for unsided (`None`)
    /// queries or sides where [`LogisticalTransporter::exposes_insert_cap`] is `false`
    /// (`TransporterCapabilityResolver#resolve`).
    pub fn resolve(&self, side: Option<Direction>) -> Option<Arc<TransporterItemHandler>> {
        let side = side?;
        let idx = side as usize;
        let mut active = self
            .active_handlers
            .lock()
            .expect("transporter active cache poisoned");
        if let Some(cached) = &active[idx] {
            return Some(Arc::clone(cached));
        }
        if !self.transporter.exposes_insert_cap(side) {
            return None;
        }
        let mut backing = self
            .transporter_handlers
            .lock()
            .expect("transporter handler cache poisoned");
        let handler = backing[idx].get_or_insert_with(|| {
            let from_pos = relative_pos_long(self.transporter.world_position_long(), side);
            Arc::new(TransporterItemHandler::new(
                Arc::clone(&self.transporter),
                from_pos,
                side.opposite(),
            ))
        });
        let cloned = Arc::clone(handler);
        active[idx] = Some(Arc::clone(&cloned));
        Some(cloned)
    }

    /// Invalidates the cached active handler on `side` (`TransporterCapabilityResolver#invalidate`).
    pub fn invalidate(&self, side: Option<Direction>) {
        if let Some(side) = side {
            self.active_handlers
                .lock()
                .expect("transporter active cache poisoned")[side as usize] = None;
        }
    }

    /// Invalidates all active cached handlers (`TransporterCapabilityResolver#invalidateAll`).
    pub fn invalidate_all(&self) {
        let mut active = self
            .active_handlers
            .lock()
            .expect("transporter active cache poisoned");
        for slot in active.iter_mut() {
            *slot = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::FakeHost;
    use mod_api::{DimensionKey, HostTransaction, Identifier, ItemStack, WorldEpoch};
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    struct MockTransporter {
        pos: BlockPos,
        pull: AtomicI32,
        has_network: AtomicBool,
        has_level: AtomicBool,
        exposed: Mutex<[bool; 6]>,
        last_insert: Mutex<Option<(i64, Direction, i32)>>,
    }

    impl MockTransporter {
        fn new(pos: BlockPos, pull: i32) -> Self {
            Self {
                pos,
                pull: AtomicI32::new(pull),
                has_network: AtomicBool::new(true),
                has_level: AtomicBool::new(true),
                exposed: Mutex::new([true; 6]),
                last_insert: Mutex::new(None),
            }
        }
    }

    impl LogisticalTransporter for MockTransporter {
        fn exposes_insert_cap(&self, side: Direction) -> bool {
            self.exposed.lock().unwrap()[side as usize]
        }

        fn world_position_long(&self) -> i64 {
            self.pos.pack()
        }

        fn pull_amount(&self) -> i32 {
            self.pull.load(Ordering::Relaxed)
        }

        fn has_transmitter_network(&self) -> bool {
            self.has_network.load(Ordering::Relaxed)
        }

        fn level(&self, _host: &dyn Host) -> Option<LevelRef> {
            self.has_level
                .load(Ordering::Relaxed)
                .then(|| LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD))
        }

        fn insert_unchecked(
            &self,
            _host: &mut dyn ServerHost,
            _level: LevelRef,
            from_pos: i64,
            from_side: Direction,
            _resource: &ItemResource,
            amount: i32,
            _tx: &TransactionContext,
        ) -> Result<i32, TransferError> {
            *self.last_insert.lock().unwrap() = Some((from_pos, from_side, amount));
            Ok(amount)
        }
    }

    #[test]
    fn transporter_handler_caps_by_pull_amount_and_resolver_caches_and_invalidates() {
        let mut host = FakeHost::new();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        let _ = host.registries.resolve_items([stone_id.clone()]);
        let stone_key = host.item_key(&stone_id).unwrap();
        let stone = ItemResource::of(&ItemStack::new(stone_key, 1).unwrap());

        // Elite transporter: pull_amount = 32.
        let origin = BlockPos::new(10, 64, -5);
        let transporter = Arc::new(MockTransporter::new(origin, 32));
        let resolver = TransporterCapabilityResolver::new(
            Arc::clone(&transporter) as Arc<dyn LogisticalTransporter>
        );

        // Unsided (None) returns no read-only view.
        assert!(resolver.resolve(None).is_none());

        // East face resolves handler with from_pos = (11, 64, -5) and from_side = West.
        let handler = resolver.resolve(Some(Direction::East)).unwrap();
        assert_eq!(
            BlockPos::unpack(handler.from_pos()),
            BlockPos::new(11, 64, -5)
        );
        assert_eq!(handler.from_side(), Direction::West);
        assert_eq!(handler.size(&mut host), 1);
        assert_eq!(handler.resource(&mut host, 0), None);
        assert_eq!(handler.amount(&mut host, 0), 0);
        assert_eq!(handler.capacity(&mut host, 0, Some(&stone)), 32);
        assert!(handler.is_valid(&mut host, 0, &stone));

        // Cached instance is returned while active.
        let handler_again = resolver.resolve(Some(Direction::East)).unwrap();
        assert!(Arc::ptr_eq(&handler, &handler_again));

        // Disabling expose on East still serves cached until invalidated.
        transporter.exposed.lock().unwrap()[Direction::East as usize] = false;
        assert!(resolver.resolve(Some(Direction::East)).is_some());
        resolver.invalidate(Some(Direction::East));
        assert!(resolver.resolve(Some(Direction::East)).is_none());

        // Re-enabling reuses the same backing TransporterItemHandler instance.
        transporter.exposed.lock().unwrap()[Direction::East as usize] = true;
        let reused = resolver.resolve(Some(Direction::East)).unwrap();
        assert!(Arc::ptr_eq(&handler, &reused));

        // Inserting 64 items caps to pull_amount = 32; extraction always returns 0.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(handler.insert_at(host, tx, 0, &stone, 64).unwrap(), 32);
            assert_eq!(
                *transporter.last_insert.lock().unwrap(),
                Some((BlockPos::new(11, 64, -5).pack(), Direction::West, 32))
            );
            assert_eq!(handler.extract_at(host, tx, 0, &stone, 64).unwrap(), 0);
            Ok(())
        })
        .unwrap();

        // Without a network or level, insertion returns 0.
        transporter.has_network.store(false, Ordering::Relaxed);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(handler.insert(host, tx, &stone, 16).unwrap(), 0);
            Ok(())
        })
        .unwrap();
        transporter.has_network.store(true, Ordering::Relaxed);
        transporter.has_level.store(false, Ordering::Relaxed);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(handler.insert(host, tx, &stone, 16).unwrap(), 0);
            Ok(())
        })
        .unwrap();

        // invalidate_all clears active cache.
        transporter.exposed.lock().unwrap()[Direction::East as usize] = false;
        resolver.invalidate_all();
        assert!(resolver.resolve(Some(Direction::East)).is_none());
    }
}
