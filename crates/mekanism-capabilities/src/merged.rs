// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mutually-exclusive fluid + chemical merged tank wrappers
//! (`mekanism.common.capabilities.merged`).

use mekanism_api::chemical::{
    ChemicalAttributeValidator, ChemicalResource, ChemicalResourceCodec, ChemicalTank,
};
use mekanism_api::fluid::{FluidResourceCodec, FluidTank};
use mekanism_api::resource::{
    LargeResourceStack, ResourceContainer, ResourceContainerUnwrap, ResourceTagCodec, TransferError,
};
use mekanism_api::{AutomationType, serialization_constants};
use mod_api::{
    Compound, FluidResource, Host, InvalidTransactionContext, ServerHost, TransactionContext,
};
use std::sync::{Arc, Weak};

/// Which substance a [`MergedTank`] currently holds (`MergedTank.CurrentType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CurrentType {
    /// Both the fluid tank and the chemical tank are empty.
    Empty,
    /// The fluid tank is non-empty.
    Fluid,
    /// The fluid tank is empty and the chemical tank is non-empty.
    Chemical,
}

/// Wrapper around an [`Arc<dyn ChemicalTank>`] gating insertion on an external check (e.g., that
/// the sibling fluid tank of a [`MergedTank`] is empty;
/// `mekanism.common.capabilities.merged.ChemicalTankWrapper`).
pub struct ChemicalTankWrapper {
    internal: Arc<dyn ChemicalTank>,
    insert_check: Arc<dyn Fn() -> bool + Send + Sync>,
    merged_tank: Weak<MergedTank>,
}

impl ChemicalTankWrapper {
    /// Creates a [`ChemicalTankWrapper`] linked to `merged_tank`.
    pub fn new(
        merged_tank: Weak<MergedTank>,
        internal: Arc<dyn ChemicalTank>,
        insert_check: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            internal,
            insert_check: Arc::new(insert_check),
            merged_tank,
        }
    }

    /// Returns the owning [`MergedTank`] if still alive (`ChemicalTankWrapper#getMergedTank`).
    pub fn merged_tank(&self) -> Option<Arc<MergedTank>> {
        self.merged_tank.upgrade()
    }

    /// Borrows the wrapped chemical tank.
    pub fn internal(&self) -> &Arc<dyn ChemicalTank> {
        &self.internal
    }
}

impl ResourceContainer<ChemicalResource> for ChemicalTankWrapper {
    fn as_stack(&self) -> LargeResourceStack<ChemicalResource> {
        self.internal.as_stack()
    }

    fn insert(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if (self.insert_check)() {
            self.internal
                .insert(resource, amount, host, tx, automation_type)
        } else {
            Ok(0)
        }
    }

    fn extract(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.internal
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ChemicalResource>) -> i64 {
        self.internal.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &ChemicalResource) -> bool {
        self.internal.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.internal
            .is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &ChemicalResource,
        automation_type: AutomationType,
    ) -> bool {
        self.internal
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<ChemicalResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.internal.set_contents(contents, tx)
    }
}

impl ChemicalTank for ChemicalTankWrapper {
    fn attribute_validator(&self) -> &dyn ChemicalAttributeValidator {
        self.internal.attribute_validator()
    }
}

impl ResourceContainerUnwrap<ChemicalResource> for ChemicalTankWrapper {
    fn innermost(&self) -> &dyn ResourceContainer<ChemicalResource> {
        self.internal.as_ref()
    }
}

/// Wrapper around an [`Arc<dyn FluidTank>`] gating insertion on the sibling chemical tank being
/// empty (matches `mekanism.common.capabilities.fluid.FluidTankWrapper`, used by [`MergedTank`]).
pub struct MergedFluidTankWrapper {
    internal: Arc<dyn FluidTank>,
    chemical_tank: Arc<dyn ChemicalTank>,
    merged_tank: Weak<MergedTank>,
}

impl MergedFluidTankWrapper {
    /// Creates a [`MergedFluidTankWrapper`] linked to `merged_tank`.
    pub fn new(
        merged_tank: Weak<MergedTank>,
        internal: Arc<dyn FluidTank>,
        chemical_tank: Arc<dyn ChemicalTank>,
    ) -> Self {
        Self {
            internal,
            chemical_tank,
            merged_tank,
        }
    }

    /// Returns the owning [`MergedTank`] if still alive (`FluidTankWrapper#getMergedTank`).
    pub fn merged_tank(&self) -> Option<Arc<MergedTank>> {
        self.merged_tank.upgrade()
    }

    /// Borrows the wrapped fluid tank.
    pub fn internal(&self) -> &Arc<dyn FluidTank> {
        &self.internal
    }
}

impl ResourceContainer<FluidResource> for MergedFluidTankWrapper {
    fn as_stack(&self) -> LargeResourceStack<FluidResource> {
        self.internal.as_stack()
    }

    fn insert(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if self.chemical_tank.is_empty() {
            self.internal
                .insert(resource, amount, host, tx, automation_type)
        } else {
            Ok(0)
        }
    }

    fn extract(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.internal
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&FluidResource>) -> i64 {
        self.internal.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &FluidResource) -> bool {
        self.internal.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.internal
            .is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &FluidResource,
        automation_type: AutomationType,
    ) -> bool {
        self.internal
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<FluidResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.internal.set_contents(contents, tx)
    }
}

impl FluidTank for MergedFluidTankWrapper {}

impl ResourceContainerUnwrap<FluidResource> for MergedFluidTankWrapper {
    fn innermost(&self) -> &dyn ResourceContainer<FluidResource> {
        self.internal.as_ref()
    }
}

/// Pairs one [`FluidTank`] and one [`ChemicalTank`] so at most one holds contents at any time
/// (`mekanism.common.capabilities.merged.MergedTank`).
pub struct MergedTank {
    fluid_tank: Arc<MergedFluidTankWrapper>,
    chemical_tank: Arc<ChemicalTankWrapper>,
}

impl MergedTank {
    /// Creates a [`MergedTank`] wrapping `fluid_tank` and `chemical_tank` (`MergedTank.create`).
    pub fn create(
        fluid_tank: Arc<dyn FluidTank>,
        chemical_tank: Arc<dyn ChemicalTank>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|weak| {
            let wrapped_fluid = Arc::new(MergedFluidTankWrapper::new(
                weak.clone(),
                fluid_tank,
                Arc::clone(&chemical_tank),
            ));
            let fluid_for_check = Arc::clone(&wrapped_fluid);
            let wrapped_chemical = Arc::new(ChemicalTankWrapper::new(
                weak.clone(),
                chemical_tank,
                move || fluid_for_check.is_empty(),
            ));
            Self {
                fluid_tank: wrapped_fluid,
                chemical_tank: wrapped_chemical,
            }
        })
    }

    /// Returns which tank currently holds contents (`MergedTank#getCurrentType`).
    pub fn current_type(&self) -> CurrentType {
        if self.fluid_tank.is_empty() {
            if self.chemical_tank.is_empty() {
                CurrentType::Empty
            } else {
                CurrentType::Chemical
            }
        } else {
            CurrentType::Fluid
        }
    }

    /// Returns the wrapped fluid tank (`MergedTank#getFluidTank`).
    pub fn fluid_tank(&self) -> &Arc<MergedFluidTankWrapper> {
        &self.fluid_tank
    }

    /// Returns the wrapped chemical tank (`MergedTank#getChemicalTank`).
    pub fn chemical_tank(&self) -> &Arc<ChemicalTankWrapper> {
        &self.chemical_tank
    }

    /// Writes non-empty fluid/chemical contents to an update-tag [`Compound`] under
    /// [`serialization_constants::FLUID`] and [`serialization_constants::CHEMICAL`]
    /// (`MergedTank#addToUpdateTag`).
    pub fn add_to_update_tag(&self, host: &dyn Host, output: &mut Compound) {
        FluidResourceCodec.store_non_empty(
            host,
            output,
            serialization_constants::FLUID,
            &self.fluid_tank.as_stack(),
        );
        ChemicalResourceCodec.store_non_empty(
            host,
            output,
            serialization_constants::CHEMICAL,
            &self.chemical_tank.as_stack(),
        );
    }

    /// Reads fluid/chemical contents from an update-tag [`Compound`]
    /// (`MergedTank#readFromUpdateTag`).
    pub fn read_from_update_tag(&self, host: &dyn Host, input: &Compound) {
        let fluid = FluidResourceCodec.read_or_empty(host, input, serialization_constants::FLUID);
        if let Err(error) = self.fluid_tank.set_contents(fluid, None) {
            log::error!("mekanism: read merged fluid tank: {error:?}");
        }
        let chem =
            ChemicalResourceCodec.read_or_empty(host, input, serialization_constants::CHEMICAL);
        if let Err(error) = self.chemical_tank.set_contents(chem, None) {
            log::error!("mekanism: read merged chemical tank: {error:?}");
        }
    }
}
