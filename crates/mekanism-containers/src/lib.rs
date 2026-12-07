// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism chemical, fluid, heat, and item containers ported to Sunrise's native mod API.
//!
//! Covers package B2 of the Mekanism → Sunrise port:
//! - [`chemical`]: `EnumColorPigment`, `VariableCapacityChemicalTank`, `ChemicalTankChemicalTank`,
//!   and `StackedWasteBarrel`
//! - [`fluid`]: `BasicFluidTank`, `VariableCapacityFluidTank`, `FluidTankFluidTank`,
//!   `FluidTankWrapper`, `ValveFluidTankWrapper`, and `MekanismFluidPart`
//! - [`heat`]: `BasicHeatCapacitor`, `VariableHeatCapacitor`, `CachedAmbientTemperature`,
//!   and `TileHeatHandler`
//! - [`item`]: `TransporterItemHandler` and `TransporterCapabilityResolver`

pub mod chemical;
pub mod fluid;
pub mod heat;
pub mod item;

pub use chemical::{
    ChemicalTankChemicalTank, ChemicalTankTile, EnumColorPigment, StackedWasteBarrel,
    TieredChemicalTankTile, VariableCapacityChemicalTank, WasteBarrelAttributeValidator,
    WasteBarrelTile, enum_color_pigment_serializer,
};
pub use fluid::{
    BasicFluidTank, COLD_FLUID_TEMPERATURE, FluidTankFluidTank, FluidTankTile, FluidTankWrapper,
    HOT_FLUID_TEMPERATURE, MekanismFluidPart, TieredFluidTankTile, VALVE_ACTIVE_TICKS,
    ValveFluidTankWrapper, ValveTransferListener, VariableCapacityFluidTank,
};
pub use heat::{
    AmbientTempSupplier, BasicHeatCapacitor, CachedAmbientTemperature, HeatCapacitorSnapshot,
    TileHeatHandler, VariableHeatCapacitor,
};
pub use item::{LogisticalTransporter, TransporterCapabilityResolver, TransporterItemHandler};

use mekanism_api::AutomationType;
use mekanism_api::resource::TransferError;
use mod_api::{HostTransaction, ServerHost, TransactionContext, TransactionError};
use std::sync::Arc;

/// Minimal multiblock formation check consumed by variable-capacity chemical and fluid tanks
/// (`MultiblockData#isFormed`, `formedBiPred`, `notExternalFormedBiPred`).
///
/// Implemented by `MultiblockData` in package E8 (`lib/multiblock`) and multiblock tanks/boilers
/// in package E9.
pub trait MultiblockFormState: Send + Sync {
    /// Returns `true` when the multiblock structure is currently formed.
    fn is_formed(&self) -> bool;
}

/// Predicate matching `MultiblockData#formedBiPred()`: allows any [`AutomationType`] while formed.
pub fn formed_predicate<R>(
    multiblock: Arc<dyn MultiblockFormState>,
) -> impl Fn(&R, AutomationType) -> bool + Send + Sync + 'static {
    move |_, _| multiblock.is_formed()
}

/// Predicate matching `MultiblockData#notExternalFormedBiPred()`: allows non-external
/// [`AutomationType`] while formed.
pub fn not_external_formed_predicate<R>(
    multiblock: Arc<dyn MultiblockFormState>,
) -> impl Fn(&R, AutomationType) -> bool + Send + Sync + 'static {
    move |_, automation_type| !automation_type.is_external() && multiblock.is_formed()
}

/// Runs `op` inside a nested Sunrise transaction that always aborts on exit, returning the
/// simulated result without retaining any journaled mutations (matching NeoForge's
/// `try (Transaction simulation = Transaction.open(transaction)) { return op(simulation); }`).
pub(crate) fn simulate_in_nested_tx<T>(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    op: impl FnOnce(&mut dyn ServerHost, &TransactionContext) -> Result<T, TransferError>,
) -> Result<T, TransferError> {
    if !host.transaction_matches(Some(tx)) {
        return Err(TransferError::InvalidTransaction);
    }
    enum SimOutcome<T> {
        Value(T),
        Error(TransferError),
    }
    match host.transaction(|host, sim_tx| -> Result<(), SimOutcome<T>> {
        match op(host, sim_tx) {
            Ok(val) => Err(SimOutcome::Value(val)),
            Err(err) => Err(SimOutcome::Error(err)),
        }
    }) {
        Err(TransactionError::Aborted(SimOutcome::Value(val))) => Ok(val),
        Err(TransactionError::Aborted(SimOutcome::Error(err))) => Err(err),
        Ok(()) | Err(_) => Err(TransferError::InvalidTransaction),
    }
}
