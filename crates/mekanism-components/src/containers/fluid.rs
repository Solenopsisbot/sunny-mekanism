// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Component-backed fluid tanks and builders
//! (`mekanism.common.component.containers.fluid.*`):
//! - [`ComponentBackedFluidTank`]
//! - [`ComponentBackedFluidTankFluidTank`] (Creative/tiered Fluid Tank block item)
//! - [`FluidTanksBuilder`]

use crate::containers::resource::{
    AttachedResources, AttachmentInitFn, CapacitySupplier, ComponentBackedResourceContainer,
    ResourceAutomationFn, ResourceValidatorFn,
};
use crate::containers::{BaseContainerCreator, BasicContainerCreator, ContainsRecipe};
use crate::registry::descriptors;
use mekanism_api::AutomationType;
use mekanism_api::fluid::{FluidResource, FluidResourceCodec};
use mekanism_api::resource::{LargeResourceStack, TransferError};
use mekanism_api::tier::BaseTier;
use mekanism_api::transaction::RateLimitTracker;
use mekanism_config::MekanismConfig;
use mod_api::{
    ComponentId, Host, HostTransaction, ItemPlace, ServerHost, TransactionContext, TransactionError,
};
use std::sync::Arc;

/// Component-backed fluid tank storing one slot in `mekanism:fluids`
/// (`mekanism.common.component.containers.fluid.ComponentBackedFluidTank`).
pub struct ComponentBackedFluidTank {
    inner: ComponentBackedResourceContainer<FluidResource>,
}

impl ComponentBackedFluidTank {
    /// Creates a fluid tank backed by `mekanism:fluids` at `tank_index`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        place: ItemPlace,
        tank_index: usize,
        attachment_init: AttachmentInitFn<FluidResource>,
        can_extract: ResourceAutomationFn<FluidResource>,
        can_insert: ResourceAutomationFn<FluidResource>,
        validator: ResourceValidatorFn<FluidResource>,
        capacity: CapacitySupplier,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
    ) -> Self {
        let inner = ComponentBackedResourceContainer::new(
            place,
            ComponentId::new("mekanism:fluids").expect("valid component id"),
            Arc::new(FluidResourceCodec),
            attachment_init,
            tank_index,
            can_extract,
            can_insert,
            validator,
            capacity,
            insertion_rate_limiter,
            extraction_rate_limiter,
        );
        Self { inner }
    }

    /// Borrows the underlying generic resource container.
    pub const fn inner(&self) -> &ComponentBackedResourceContainer<FluidResource> {
        &self.inner
    }

    /// Reads the stored fluid stack.
    pub fn as_stack(&self, host: &mut dyn ServerHost) -> LargeResourceStack<FluidResource> {
        self.inner.as_stack(host)
    }

    /// Inserts fluid inside `tx`.
    pub fn insert(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .insert(resource, amount, host, tx, automation_type)
    }

    /// Extracts fluid inside `tx`.
    pub fn extract(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }
}

/// Special fluid tank for Fluid Tank block items (`mekanism:tier/fluid_tank`), supporting
/// Creative-tier simulated insert/extract
/// (`mekanism.common.component.containers.fluid.ComponentBackedFluidTankFluidTank`).
pub struct ComponentBackedFluidTankFluidTank {
    tank: ComponentBackedFluidTank,
    is_creative: bool,
}

impl ComponentBackedFluidTankFluidTank {
    /// Constructs from the item's `mekanism:tier/fluid_tank` component (`create`).
    pub fn from_place(
        place: ItemPlace,
        tank_index: usize,
        host: &mut dyn ServerHost,
    ) -> Option<Self> {
        let resource = place.resource(host)?;
        let tier_tag = resource.value(
            &*host,
            &ComponentId::new("mekanism:tier/fluid_tank").expect("valid id"),
        )?;
        let tier = mod_api::Component::decode(&descriptors::FLUID_TANK_TIER, &tier_tag)?;
        Some(Self::for_tier(place, tank_index, tier))
    }

    /// Constructs for an explicit [`BaseTier`], reading capacity from [`MekanismConfig::tiers`].
    pub fn for_tier(place: ItemPlace, tank_index: usize, tier: BaseTier) -> Self {
        let is_creative = tier == BaseTier::Creative;
        let capacity: CapacitySupplier = Arc::new(move |_| {
            MekanismConfig::global()
                .tiers
                .fluid_tank(tier)
                .capacity
                .get()
        });
        let attachment_init: AttachmentInitFn<FluidResource> =
            Arc::new(|_| Some(AttachedResources::with_empty_slots(1)));
        let tank = ComponentBackedFluidTank::new(
            place,
            tank_index,
            attachment_init,
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
            capacity,
            None,
            None,
        );
        Self { tank, is_creative }
    }

    /// Returns `true` if this tank is Creative tier.
    pub const fn is_creative(&self) -> bool {
        self.is_creative
    }

    /// Borrows the wrapped [`ComponentBackedFluidTank`].
    pub const fn tank(&self) -> &ComponentBackedFluidTank {
        &self.tank
    }

    /// Inserts fluid; on Creative tier runs in an aborted nested transaction.
    pub fn insert(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if self.is_creative {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransferError::InvalidTransaction);
            }
            match host.transaction(|host, sim_tx| -> Result<(), Result<i32, TransferError>> {
                let res = self
                    .tank
                    .insert(resource, amount, host, sim_tx, automation_type);
                Err(res)
            }) {
                Err(TransactionError::Aborted(res)) => res,
                Err(TransactionError::InvalidContext) => Err(TransferError::InvalidTransaction),
                _ => Ok(0),
            }
        } else {
            self.tank
                .insert(resource, amount, host, tx, automation_type)
        }
    }

    /// Extracts fluid; on Creative tier runs in an aborted nested transaction.
    pub fn extract(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if self.is_creative {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransferError::InvalidTransaction);
            }
            match host.transaction(|host, sim_tx| -> Result<(), Result<i32, TransferError>> {
                let res = self
                    .tank
                    .extract(resource, amount, host, sim_tx, automation_type);
                Err(res)
            }) {
                Err(TransactionError::Aborted(res)) => res,
                Err(TransactionError::InvalidContext) => Err(TransferError::InvalidTransaction),
                _ => Ok(0),
            }
        } else {
            self.tank
                .extract(resource, amount, host, tx, automation_type)
        }
    }
}

/// Builder for attached fluid tanks (`mekanism.common.component.containers.fluid.FluidTanksBuilder`).
#[derive(Default)]
pub struct FluidTanksBuilder {
    creators: Vec<BasicContainerCreator<ComponentBackedFluidTank>>,
}

impl FluidTanksBuilder {
    /// Starts a new builder (`FluidTanksBuilder.builder()`).
    pub fn builder() -> Self {
        Self::default()
    }

    /// Default item fill/drain rate from `MekanismConfig::general.fluid_item_fill_rate`.
    pub fn default_rate() -> i32 {
        MekanismConfig::global().general.fluid_item_fill_rate.get()
    }

    /// Adds a custom fluid tank creator.
    pub fn add_tank(mut self, creator: BasicContainerCreator<ComponentBackedFluidTank>) -> Self {
        self.creators.push(creator);
        self
    }

    /// Adds a basic fluid tank (`notExternal` extract, `alwaysTrue` insert, any fluid).
    pub fn add_basic(self, capacity: i64) -> Self {
        self.add_basic_with_validator(capacity, |_, _| true)
    }

    /// Adds a basic fluid tank validated by `is_valid`.
    pub fn add_basic_with_validator(
        self,
        capacity: i64,
        is_valid: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.add_internal_storage(Arc::new(move |_| capacity), Arc::new(is_valid))
    }

    /// Adds a basic fluid tank validated against a recipe cache via [`ContainsRecipe`].
    pub fn add_basic_recipe<Cache: Send + Sync + 'static>(
        self,
        capacity: i64,
        cache: Arc<Cache>,
        contains: impl ContainsRecipe<Cache, FluidResource> + 'static,
    ) -> Self {
        self.add_basic_with_validator(capacity, move |_host, fluid| contains.check(&cache, fluid))
    }

    /// Adds an extractable fluid tank (`alwaysTrue` extract & insert).
    pub fn add_basic_extractable(
        mut self,
        capacity: CapacitySupplier,
        is_valid: ResourceValidatorFn<FluidResource>,
    ) -> Self {
        let total_hint = self.creators.len() + 1;
        let creator: BasicContainerCreator<ComponentBackedFluidTank> =
            Arc::new(move |place, idx| {
                let cap = Arc::clone(&capacity);
                let val = Arc::clone(&is_valid);
                let init: AttachmentInitFn<FluidResource> =
                    Arc::new(move |_| Some(AttachedResources::with_empty_slots(total_hint)));
                ComponentBackedFluidTank::new(
                    place,
                    idx,
                    init,
                    Arc::new(|_, _| true),
                    Arc::new(|_, _| true),
                    val,
                    cap,
                    None,
                    None,
                )
            });
        self.creators.push(creator);
        self
    }

    /// Adds an internal-storage fluid tank (`notExternal` extract, `alwaysTrue` insert).
    pub fn add_internal_storage(
        mut self,
        capacity: CapacitySupplier,
        is_valid: ResourceValidatorFn<FluidResource>,
    ) -> Self {
        let total_hint = self.creators.len() + 1;
        let creator: BasicContainerCreator<ComponentBackedFluidTank> =
            Arc::new(move |place, idx| {
                let cap = Arc::clone(&capacity);
                let val = Arc::clone(&is_valid);
                let init: AttachmentInitFn<FluidResource> =
                    Arc::new(move |_| Some(AttachedResources::with_empty_slots(total_hint)));
                ComponentBackedFluidTank::new(
                    place,
                    idx,
                    init,
                    Arc::new(|_, auto| !auto.is_external()),
                    Arc::new(|_, _| true),
                    val,
                    cap,
                    None,
                    None,
                )
            });
        self.creators.push(creator);
        self
    }

    /// Builds the final [`BaseContainerCreator`] producing [`AttachedResources<FluidResource>`].
    pub fn build(
        self,
    ) -> BaseContainerCreator<ComponentBackedFluidTank, AttachedResources<FluidResource>> {
        BaseContainerCreator::new(self.creators, |count| {
            if count == 0 {
                AttachedResources::empty()
            } else {
                AttachedResources::with_empty_slots(count)
            }
        })
    }
}
