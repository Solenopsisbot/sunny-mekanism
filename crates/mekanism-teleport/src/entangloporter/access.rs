// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A retained face belongs to a particular resident and frequency. Its block, its live selection
//! and its side config are checked again on use, including after another node changed the shared
//! container, as Java's proxy asks `getFreq()` and the side config on every call.

use std::sync::{Arc, atomic::Ordering};

use super::frequency::{Buffers, InventoryFrequency};
use super::node::Node;
use mekanism_api::{
    AutomationType, RelativeSide,
    energy::EnergyContainer,
    heat::HeatHandler,
    resource::{ResourceContainer, TransferError},
};
use mekanism_components::side_config::{DataType, TransmissionType};
use mekanism_security::{
    Frequency, FrequencyKey, FrequencyType,
    frequency::{FrequencyIdentity, manager::with_manager},
};
use mekanism_tile::component::frequency::identity_mode;
use mod_api::{
    BlockEntityRef, BlockSide, Direction, EnergyHandler, Host, InvalidTransactionContext,
    Overanswered, ResourceHandler, RootCommitJournal, ServerHost, SnapshotJournal,
    TransactionContext, TransactionError,
};

const KIND: FrequencyType = FrequencyType::Inventory;

pub fn with_frequency<T>(
    identity: &FrequencyIdentity,
    read: impl FnOnce(&InventoryFrequency) -> T,
) -> Option<T> {
    with_manager(|manager| {
        let lookup = manager.lookup_existing::<InventoryFrequency>(
            KIND,
            identity.owner_uuid(),
            identity_mode(identity),
        )?;
        let key = FrequencyKey::of_identity(KIND.identity_serializer(), identity)?;
        let frequency = lookup.get(&key)?;
        (frequency.base().is_valid()
            && !frequency.base().is_removed()
            && frequency.base().identity().as_ref() == Some(identity))
        .then(|| read(frequency))
    })
    .flatten()
}

pub fn buffers(identity: &FrequencyIdentity) -> Option<Arc<Buffers>> {
    with_frequency(identity, |f| f.buffers().clone())
}

pub fn mark_dirty(host: &mut dyn ServerHost, identity: &FrequencyIdentity, storage: &Arc<Buffers>) {
    with_manager(|manager| {
        let Some(lookup) = manager.lookup_for_identity::<InventoryFrequency>(
            host,
            KIND,
            identity,
            identity.owner_uuid(),
        ) else {
            return;
        };
        let Some(key) = FrequencyKey::of_identity(KIND.identity_serializer(), identity) else {
            return;
        };
        if let Some(frequency) = lookup.get(&key)
            && Arc::ptr_eq(frequency.buffers(), storage)
        {
            frequency.record_heat(host);
            lookup.set_dirty();
        }
    });
}

/// Whether a side mode allows input (`DataType#canInput`): INPUT, INPUT1, INPUT2 or INPUT_OUTPUT.
pub fn can_input(mode: DataType) -> bool {
    matches!(
        mode,
        DataType::Input | DataType::Input1 | DataType::Input2 | DataType::InputOutput
    )
}

type Facing = fn(&dyn Host, BlockSide) -> Option<Direction>;

#[derive(Clone)]
pub struct Face {
    at: BlockSide,
    entity: BlockEntityRef,
    /// The resident behind the face: its selection, side config and loaded flag are read on every
    /// use, as Java's proxy calls `getFreq()` and `configComponent.getSlotInfo(side)` per call
    /// (`TileEntityQuantumEntangloporter.java:79–122`) instead of keeping the frequency it had
    /// when the capability was offered.
    node: Arc<Node>,
    identity: FrequencyIdentity,
    storage: Arc<Buffers>,
    facing: Facing,
}

impl Face {
    pub fn bind(
        at: BlockSide,
        entity: BlockEntityRef,
        node: &Arc<Node>,
        facing: Facing,
    ) -> Option<Self> {
        let identity = node.frequency.identity(KIND)?;
        let storage = buffers(&identity)?;
        Some(Self {
            at,
            entity,
            node: Arc::clone(node),
            identity,
            storage,
            facing,
        })
    }

    pub fn mode(&self, facing: Direction, kind: TransmissionType) -> Option<DataType> {
        match self.at.side {
            None => Some(DataType::InputOutput),
            Some(side) => self
                .node
                .config
                .data_type(kind, RelativeSide::from_directions(facing, side))
                .filter(|mode| *mode != DataType::None),
        }
    }

    fn current(&self, host: &dyn Host, kind: TransmissionType) -> Option<DataType> {
        if !self.node.loaded.load(Ordering::Acquire)
            || host.block_entity(self.at.level, self.at.pos) != Some(self.entity)
            || self.node.frequency.identity(KIND).as_ref() != Some(&self.identity)
            || !Arc::ptr_eq(&buffers(&self.identity)?, &self.storage)
        {
            return None;
        }
        self.mode((self.facing)(host, self.at)?, kind)
    }

    fn permits(&self, host: &dyn Host, kind: TransmissionType, insert: bool) -> bool {
        self.at.side.is_some()
            && self.current(host, kind).is_some_and(|mode| {
                if insert {
                    can_input(mode)
                } else {
                    mode.can_output()
                }
            })
    }

    fn changed(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        let identity = self.identity.clone();
        let storage = self.storage.clone();
        RootCommitJournal::new(move |host| mark_dirty(host, &identity, &storage))
            .update_snapshots(host, tx)
    }

    pub fn items(&self) -> impl ResourceHandler<mod_api::ItemResource> + use<> {
        ResourceFace {
            face: self.clone(),
            kind: TransmissionType::Item,
            container: items_container,
        }
    }
    pub fn fluids(&self) -> impl ResourceHandler<mod_api::FluidResource> + use<> {
        ResourceFace {
            face: self.clone(),
            kind: TransmissionType::Fluid,
            container: fluids_container,
        }
    }
    pub fn chemicals(
        &self,
    ) -> impl ResourceHandler<mekanism_api::chemical::ChemicalResource> + use<> {
        ResourceFace {
            face: self.clone(),
            kind: TransmissionType::Chemical,
            container: chemicals_container,
        }
    }

    fn energy_transfer(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
        insert: bool,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if !self.permits(host, TransmissionType::Energy, insert) {
            return Ok(0);
        }
        let amount = amount.min(i32::MAX as u32) as i32;
        let store = &self.storage.energy;
        let moved = if insert {
            store.insert_energy(amount, host, tx, AutomationType::External)
        } else {
            store.extract_energy(amount, host, tx, AutomationType::External)
        }
        .map_err(|e| e.into_transaction_error())?;
        if moved > 0 {
            self.changed(host, tx)
                .map_err(|_| TransactionError::InvalidContext)?;
        }
        Ok(moved as u32)
    }
}

impl EnergyHandler for Face {
    fn amount(&self, host: &mut dyn ServerHost) -> u64 {
        self.current(host, TransmissionType::Energy)
            .map_or(0, |_| self.storage.energy.amount_as_long() as u64)
    }
    fn capacity(&self, host: &mut dyn ServerHost) -> u64 {
        self.current(host, TransmissionType::Energy)
            .map_or(0, |_| self.storage.energy.capacity_as_long() as u64)
    }
    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.energy_transfer(host, tx, amount, true)
    }
    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.energy_transfer(host, tx, amount, false)
    }
}

impl HeatHandler for Face {
    fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.current(host, TransmissionType::Heat)
            .map_or(mekanism_api::heat::AMBIENT_TEMP, |_| {
                self.storage.heat.temperature(host)
            })
    }
    fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64 {
        self.current(host, TransmissionType::Heat)
            .map_or(mekanism_api::heat::DEFAULT_HEAT_CAPACITY, |_| {
                self.storage.heat.heat_capacity(host)
            })
    }
    fn inverse_conduction(&self, host: &mut dyn ServerHost) -> f64 {
        self.current(host, TransmissionType::Heat)
            .map_or(mekanism_api::heat::DEFAULT_INVERSE_CONDUCTION, |_| {
                self.storage.heat.inverse_conduction(host)
            })
    }
    fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        transfer: f64,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        if !host.transaction_matches(Some(tx)) {
            return Err(InvalidTransactionContext);
        }
        // TileEntityQuantumEntangloporter.java:93: the heat proxy accepts input only.
        if transfer > 0. && self.permits(host, TransmissionType::Heat, true) {
            self.storage.heat.handle_heat(host, transfer, tx)?;
            self.changed(host, tx)?;
        }
        Ok(())
    }
}

fn items_container(storage: &Buffers) -> &dyn ResourceContainer<mod_api::ItemResource> {
    &*storage.item
}

fn fluids_container(storage: &Buffers) -> &dyn ResourceContainer<mod_api::FluidResource> {
    &storage.fluid
}

fn chemicals_container(
    storage: &Buffers,
) -> &dyn ResourceContainer<mekanism_api::chemical::ChemicalResource> {
    &storage.chemical
}

struct ResourceFace<R> {
    face: Face,
    kind: TransmissionType,
    container: fn(&Buffers) -> &dyn ResourceContainer<R>,
}

impl<R: Clone + PartialEq + Send + Sync + 'static> ResourceFace<R> {
    fn get(&self, host: &dyn Host, index: usize) -> Option<&dyn ResourceContainer<R>> {
        if index != 0 {
            return None;
        }
        self.face.current(host, self.kind)?;
        Some((self.container)(&self.face.storage))
    }
    fn transfer(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
        insert: bool,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if index != 0 || !self.face.permits(host, self.kind, insert) {
            return Ok(0);
        }
        let store = (self.container)(&self.face.storage);
        let amount = amount.min(i32::MAX as u32) as i32;
        let moved = if insert {
            store.insert(resource, amount, host, tx, AutomationType::External)
        } else {
            store.extract(resource, amount, host, tx, AutomationType::External)
        }
        .map_err(TransferError::into_transaction_error)?;
        if moved > 0 {
            self.face
                .changed(host, tx)
                .map_err(|_| TransactionError::InvalidContext)?;
        }
        Ok(moved as u32)
    }
}
impl<R: Clone + PartialEq + Send + Sync + 'static> ResourceHandler<R> for ResourceFace<R> {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        usize::from(self.get(host, 0).is_some())
    }
    fn resource(&self, host: &mut dyn ServerHost, i: usize) -> Option<R> {
        self.get(host, i)?.resource()
    }
    fn amount(&self, host: &mut dyn ServerHost, i: usize) -> u64 {
        self.get(host, i).map_or(0, |c| c.amount_as_long() as u64)
    }
    fn capacity(&self, host: &mut dyn ServerHost, i: usize, r: Option<&R>) -> u64 {
        self.get(host, i)
            .map_or(0, |c| c.capacity_as_long(host, r) as u64)
    }
    fn is_valid(&self, host: &mut dyn ServerHost, i: usize, r: &R) -> bool {
        self.get(host, i).is_some_and(|c| c.is_valid(host, r))
    }
    fn insert_at(
        &self,
        h: &mut dyn ServerHost,
        tx: &TransactionContext,
        i: usize,
        r: &R,
        n: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.transfer(h, tx, i, r, n, true)
    }
    fn extract_at(
        &self,
        h: &mut dyn ServerHost,
        tx: &TransactionContext,
        i: usize,
        r: &R,
        n: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.transfer(h, tx, i, r, n, false)
    }
}
