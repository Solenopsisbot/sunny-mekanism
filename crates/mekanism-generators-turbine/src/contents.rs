// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the turbine shares with the framework's tank predicates: the formed flag its tanks are
//! gated on.
//!
//! Java's `VariableCapacityChemicalTank.create(MultiblockData, …)` closes over the multiblock
//! object, which the port's data cannot hand to a tank it owns. Each data creates one of these
//! first, hands it to its tanks and keeps a copy; the tick syncs it from the framework's
//! `is_formed` (the same reading package E9 took, `PORTING.md` §2).

use mekanism_containers::MultiblockFormState;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The formed flag a turbine's tanks and energy container are gated on (`MultiblockData.isFormed`).
#[derive(Clone, Debug, Default)]
pub struct FormState(Arc<AtomicBool>);

impl FormState {
    /// A flag that starts unformed.
    pub fn new() -> Self {
        Self::default()
    }

    /// The flag, as the containers' predicates take it.
    pub fn handle(&self) -> Arc<dyn MultiblockFormState> {
        Arc::new(self.clone())
    }

    /// Whether the multiblock is formed.
    pub fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Sets the flag (`tick`'s `sync` and the client's update tag).
    pub fn set(&self, formed: bool) {
        self.0.store(formed, Ordering::Relaxed);
    }

    /// Follows the framework's formed flag.
    pub fn sync(&self, formed: bool) {
        self.set(formed);
    }
}

impl MultiblockFormState for FormState {
    fn is_formed(&self) -> bool {
        self.get()
    }
}
