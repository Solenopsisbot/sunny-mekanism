// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! InventoryFrequency.handleEject. Drop the manager borrow before contacting another block:
//! that block may itself be bound to a different inventory frequency.

use super::{InventoryFrequency, frequency::Buffers};
use mekanism_api::{
    AutomationType, chemical::ChemicalResource, energy::EnergyContainer,
    resource::ResourceContainer,
};
use mekanism_security::{
    Frequency, FrequencyKey, FrequencyType,
    frequency::{FrequencyIdentity, manager::with_manager},
};
use mekanism_transmitters::distribution::{
    EnergyHandlers, Needed, ResourceHandlers, SplitInfo, Target, send_to_acceptors,
};
use mod_api::{
    Capability, EnergyHandler, FluidResource, GlobalPos, HostTransaction, ResourceHandler,
    ServerHost, TransactionContext,
};
use std::sync::Arc;

pub fn begin(
    host: &dyn ServerHost,
    identity: &FrequencyIdentity,
    time: i64,
) -> Option<(Arc<Buffers>, Vec<GlobalPos>)> {
    with_manager(|manager| {
        let kind = FrequencyType::Inventory;
        let lookup = manager.lookup_for_identity::<InventoryFrequency>(
            host,
            kind,
            identity,
            identity.owner_uuid(),
        )?;
        let frequency = lookup.get_mut(&FrequencyKey::of_identity(
            kind.identity_serializer(),
            identity,
        )?)?;
        if frequency.base().identity().as_ref() != Some(identity) || !frequency.can_eject(time) {
            return None;
        }
        frequency.begin_eject(time);
        Some((frequency.buffers().clone(), frequency.active_qes()))
    })
    .flatten()
}

#[derive(Default)]
pub struct Targets {
    pub energy: Vec<Capability<dyn EnergyHandler>>,
    pub fluid: Vec<Capability<dyn ResourceHandler<FluidResource>>>,
    pub chemical: Vec<Capability<dyn ResourceHandler<ChemicalResource>>>,
}

fn send(
    host: &mut dyn ServerHost,
    amount: i32,
    target: &mut dyn Target,
    debit: impl FnOnce(&mut dyn ServerHost, &TransactionContext, i32) -> Result<i32, ()>,
) -> bool {
    if amount <= 0 || target.is_empty() {
        return false;
    }
    host.transaction(|host: &mut dyn ServerHost, tx: &TransactionContext| {
        let mut split = SplitInfo::new(i64::from(amount), target.len() as u32);
        let sent = send_to_acceptors(host, tx, target, &mut split, &mut Needed::new());
        if sent == 0 {
            return Err(());
        }
        let count = i32::try_from(sent)
            .map_err(|e| log::error!("entangloporter distribution exceeded offer: {e}"))?;
        (debit(host, tx, count)? == count).then_some(()).ok_or(())
    })
    .is_ok()
}

fn resource<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    handlers: &[Capability<dyn ResourceHandler<R>>],
) -> bool {
    let Some(resource) = container.resource() else {
        return false;
    };
    send(
        host,
        container.amount_as_int(),
        &mut ResourceHandlers::new(handlers.iter().collect(), resource.clone()),
        |host, tx, amount| {
            container
                .extract(&resource, amount, host, tx, AutomationType::Internal)
                .map_err(|e| log::error!("extracting entangloporter contents: {e}"))
        },
    )
}

pub fn push(host: &mut dyn ServerHost, storage: &Buffers, targets: &Targets) -> bool {
    let energy = send(
        host,
        storage.energy.amount_as_long().min(i64::from(i32::MAX)) as i32,
        &mut EnergyHandlers::new(targets.energy.iter().collect()),
        |host, tx, amount| {
            storage
                .energy
                .extract_energy(amount, host, tx, AutomationType::Internal)
                .map_err(|e| log::error!("extracting entangloporter energy: {e}"))
        },
    );
    let fluid = resource(host, &storage.fluid, &targets.fluid);
    let chemical = resource(host, &storage.chemical, &targets.chemical);
    energy || fluid || chemical
}
