// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Component-backed chemical tanks and builders
//! (`mekanism.common.component.containers.chemical.*`):
//! - [`ComponentBackedChemicalTank`]
//! - [`ComponentBackedChemicalTankTank`] (Creative/tiered Chemical Tank block item)
//! - [`ChemicalTanksBuilder`]

use crate::containers::resource::{
    AttachedResources, AttachmentInitFn, CapacitySupplier, ComponentBackedResourceContainer,
    ResourceAutomationFn, ResourceValidatorFn,
};
use crate::containers::{BaseContainerCreator, BasicContainerCreator, ContainsRecipe};
use crate::registry::descriptors;
use mekanism_api::AutomationType;
use mekanism_api::chemical::{
    AlwaysAllowAttributeValidator, ChemicalAttributeValidator, ChemicalResource,
    ChemicalResourceCodec, DefaultAttributeValidator,
};
use mekanism_api::resource::{LargeResourceStack, TransferError};
use mekanism_api::tier::BaseTier;
use mekanism_api::transaction::RateLimitTracker;
use mekanism_config::MekanismConfig;
use mod_api::{
    ComponentId, Host, HostTransaction, ItemPlace, ServerHost, TransactionContext, TransactionError,
};
use std::sync::Arc;

/// Component-backed chemical tank storing one slot in `mekanism:chemicals`
/// (`mekanism.common.component.containers.chemical.ComponentBackedChemicalTank`).
pub struct ComponentBackedChemicalTank {
    inner: ComponentBackedResourceContainer<ChemicalResource>,
    attribute_validator: Arc<dyn ChemicalAttributeValidator>,
}

impl ComponentBackedChemicalTank {
    /// Creates a chemical tank with an optional [`ChemicalAttributeValidator`] (defaults to
    /// [`DefaultAttributeValidator`]).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        place: ItemPlace,
        tank_index: usize,
        attachment_init: AttachmentInitFn<ChemicalResource>,
        can_extract: ResourceAutomationFn<ChemicalResource>,
        can_insert: ResourceAutomationFn<ChemicalResource>,
        validator: ResourceValidatorFn<ChemicalResource>,
        capacity: CapacitySupplier,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        attribute_validator: Option<Arc<dyn ChemicalAttributeValidator>>,
    ) -> Self {
        let attr_val: Arc<dyn ChemicalAttributeValidator> =
            attribute_validator.unwrap_or_else(|| Arc::new(DefaultAttributeValidator));
        let attr_for_validator = Arc::clone(&attr_val);
        let combined_validator: ResourceValidatorFn<ChemicalResource> =
            Arc::new(move |host, chem| {
                attr_for_validator.process(host, chem) && validator(host, chem)
            });
        let inner = ComponentBackedResourceContainer::new(
            place,
            ComponentId::new("mekanism:chemicals").expect("valid component id"),
            Arc::new(ChemicalResourceCodec),
            attachment_init,
            tank_index,
            can_extract,
            can_insert,
            combined_validator,
            capacity,
            insertion_rate_limiter,
            extraction_rate_limiter,
        );
        Self {
            inner,
            attribute_validator: attr_val,
        }
    }

    /// Borrows the underlying generic resource container.
    pub const fn inner(&self) -> &ComponentBackedResourceContainer<ChemicalResource> {
        &self.inner
    }

    /// Returns the active [`ChemicalAttributeValidator`].
    pub fn attribute_validator(&self) -> &dyn ChemicalAttributeValidator {
        self.attribute_validator.as_ref()
    }

    /// Reads the stored chemical stack.
    pub fn as_stack(&self, host: &mut dyn ServerHost) -> LargeResourceStack<ChemicalResource> {
        self.inner.as_stack(host)
    }

    /// Validates `chemical` against both the attribute validator and the tank's validator.
    pub fn is_valid(&self, host: &dyn Host, chemical: &ChemicalResource) -> bool {
        self.inner.is_valid(host, chemical)
    }

    /// Inserts chemical inside `tx`.
    pub fn insert(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .insert(resource, amount, host, tx, automation_type)
    }

    /// Extracts chemical inside `tx`.
    pub fn extract(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }
}

/// Special chemical tank for Chemical Tank block items (`mekanism:tier/chemical_tank`),
/// supporting Creative-tier simulated insert/extract and [`AlwaysAllowAttributeValidator`]
/// (`mekanism.common.component.containers.chemical.ComponentBackedChemicalTankTank`).
pub struct ComponentBackedChemicalTankTank {
    tank: ComponentBackedChemicalTank,
    is_creative: bool,
}

impl ComponentBackedChemicalTankTank {
    /// Constructs from the item's `mekanism:tier/chemical_tank` component (`create`).
    pub fn from_place(
        place: ItemPlace,
        tank_index: usize,
        host: &mut dyn ServerHost,
    ) -> Option<Self> {
        let resource = place.resource(host)?;
        let tier_tag = resource.value(
            &*host,
            &ComponentId::new("mekanism:tier/chemical_tank").expect("valid id"),
        )?;
        let tier = mod_api::Component::decode(&descriptors::CHEMICAL_TANK_TIER, &tier_tag)?;
        Some(Self::for_tier(place, tank_index, tier))
    }

    /// Constructs for an explicit [`BaseTier`], reading capacity from [`MekanismConfig::tiers`].
    pub fn for_tier(place: ItemPlace, tank_index: usize, tier: BaseTier) -> Self {
        let is_creative = tier == BaseTier::Creative;
        let capacity: CapacitySupplier = Arc::new(move |_| {
            MekanismConfig::global()
                .tiers
                .chemical_tank(tier)
                .capacity
                .get()
        });
        let attachment_init: AttachmentInitFn<ChemicalResource> =
            Arc::new(|_| Some(AttachedResources::with_empty_slots(1)));
        let attr_val: Option<Arc<dyn ChemicalAttributeValidator>> = if is_creative {
            Some(Arc::new(AlwaysAllowAttributeValidator))
        } else {
            None
        };
        let tank = ComponentBackedChemicalTank::new(
            place,
            tank_index,
            attachment_init,
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
            capacity,
            None,
            None,
            attr_val,
        );
        Self { tank, is_creative }
    }

    /// Returns `true` if this tank is Creative tier.
    pub const fn is_creative(&self) -> bool {
        self.is_creative
    }

    /// Borrows the wrapped [`ComponentBackedChemicalTank`].
    pub const fn tank(&self) -> &ComponentBackedChemicalTank {
        &self.tank
    }

    /// Inserts chemical; on Creative tier runs inside an aborted nested transaction so the item's
    /// stored chemical is never modified while returning the accepted amount.
    pub fn insert(
        &self,
        resource: &ChemicalResource,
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

    /// Extracts chemical; on Creative tier runs inside an aborted nested transaction so the item's
    /// stored chemical is never depleted.
    pub fn extract(
        &self,
        resource: &ChemicalResource,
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

/// Builder for attached chemical tanks (`mekanism.common.component.containers.chemical.ChemicalTanksBuilder`).
#[derive(Default)]
pub struct ChemicalTanksBuilder {
    creators: Vec<BasicContainerCreator<ComponentBackedChemicalTank>>,
}

impl ChemicalTanksBuilder {
    /// Starts a new builder (`ChemicalTanksBuilder.builder()`).
    pub fn builder() -> Self {
        Self::default()
    }

    /// Default item fill/drain rate from `MekanismConfig::general.chemical_item_fill_rate`.
    pub fn default_rate() -> i32 {
        MekanismConfig::global()
            .general
            .chemical_item_fill_rate
            .get()
    }

    /// Adds a custom chemical tank creator.
    pub fn add_tank(mut self, creator: BasicContainerCreator<ComponentBackedChemicalTank>) -> Self {
        self.creators.push(creator);
        self
    }

    /// Adds a basic chemical tank (`notExternal` extract, `alwaysTrue` insert, any chemical).
    pub fn add_basic(self, capacity: i64) -> Self {
        self.add_basic_with_validator(capacity, |_, _| true)
    }

    /// Adds a basic chemical tank validated by `is_valid`.
    pub fn add_basic_with_validator(
        self,
        capacity: i64,
        is_valid: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.add_internal_storage(Arc::new(move |_| capacity), Arc::new(is_valid))
    }

    /// Adds a basic chemical tank validated against a recipe cache via [`ContainsRecipe`].
    pub fn add_basic_recipe<Cache: Send + Sync + 'static>(
        self,
        capacity: i64,
        cache: Arc<Cache>,
        contains: impl ContainsRecipe<Cache, ChemicalResource> + 'static,
    ) -> Self {
        self.add_basic_with_validator(capacity, move |_host, chem| contains.check(&cache, chem))
    }

    /// Adds an extractable chemical tank (`alwaysTrue` extract & insert).
    pub fn add_basic_extractable(
        mut self,
        capacity: CapacitySupplier,
        is_valid: ResourceValidatorFn<ChemicalResource>,
    ) -> Self {
        let total_hint = self.creators.len() + 1;
        let creator: BasicContainerCreator<ComponentBackedChemicalTank> =
            Arc::new(move |place, idx| {
                let cap = Arc::clone(&capacity);
                let val = Arc::clone(&is_valid);
                let init: AttachmentInitFn<ChemicalResource> =
                    Arc::new(move |_| Some(AttachedResources::with_empty_slots(total_hint)));
                ComponentBackedChemicalTank::new(
                    place,
                    idx,
                    init,
                    Arc::new(|_, _| true),
                    Arc::new(|_, _| true),
                    val,
                    cap,
                    None,
                    None,
                    None,
                )
            });
        self.creators.push(creator);
        self
    }

    /// Adds an internal-storage chemical tank (`notExternal` extract, `alwaysTrue` insert).
    pub fn add_internal_storage(
        mut self,
        capacity: CapacitySupplier,
        is_valid: ResourceValidatorFn<ChemicalResource>,
    ) -> Self {
        let total_hint = self.creators.len() + 1;
        let creator: BasicContainerCreator<ComponentBackedChemicalTank> =
            Arc::new(move |place, idx| {
                let cap = Arc::clone(&capacity);
                let val = Arc::clone(&is_valid);
                let init: AttachmentInitFn<ChemicalResource> =
                    Arc::new(move |_| Some(AttachedResources::with_empty_slots(total_hint)));
                ComponentBackedChemicalTank::new(
                    place,
                    idx,
                    init,
                    Arc::new(|_, auto| !auto.is_external()),
                    Arc::new(|_, _| true),
                    val,
                    cap,
                    None,
                    None,
                    None,
                )
            });
        self.creators.push(creator);
        self
    }

    /// Builds the final [`BaseContainerCreator`] producing [`AttachedResources<ChemicalResource>`].
    pub fn build(
        self,
    ) -> BaseContainerCreator<ComponentBackedChemicalTank, AttachedResources<ChemicalResource>>
    {
        BaseContainerCreator::new(self.creators, |count| {
            if count == 0 {
                AttachedResources::empty()
            } else {
                AttachedResources::with_empty_slots(count)
            }
        })
    }
}
