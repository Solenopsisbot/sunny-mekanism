// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the five multiblocks share: the formed flag their tanks are gated on, the listener that
//! marks a multiblock dirty, and the ambient temperature the boiler and the evaporation plant start
//! from.

use mekanism_api::ContentsListener;
use mekanism_api::heat::{AMBIENT_TEMP, ambient_temp_at};
use mekanism_containers::MultiblockFormState;
use mod_api::{BlockPos, Host, LevelRef};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The formed flag a multiblock's tanks are gated on (`MultiblockData.isFormed`).
///
/// Java's `VariableCapacityFluidTank.create(MultiblockData, …)` closes over the multiblock itself;
/// Rust cannot (the data owns the tanks), so a multiblock creates one of these first, hands it to
/// its tanks, and keeps a copy. [`crate::contents::FormState::sync`] is called from the data's tick
/// so the flag follows the framework's `formed`; see `PORTING.md` §2.
#[derive(Clone, Debug, Default)]
pub struct FormState(Arc<AtomicBool>);

impl FormState {
    /// A flag that starts unformed.
    pub fn new() -> Self {
        Self::default()
    }

    /// The flag, as the container predicates take it.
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

/// A contents listener that marks a multiblock dirty (`MultiblockData.createSaveAndComparator`).
///
/// Java's listener also tells the comparator to re-read; the port recomputes the comparator level
/// every tick anyway (`PORTING.md` §2), so what is left is the dirty flag the manager syncs a cache
/// from.
#[derive(Debug, Default)]
pub struct SaveListener(Arc<AtomicBool>);

impl SaveListener {
    /// A listener over `dirty`.
    pub fn new() -> Self {
        Self::default()
    }

    /// The listener, as a container takes it.
    pub fn handle(&self) -> Arc<dyn ContentsListener> {
        Arc::new(Self(Arc::clone(&self.0)))
    }

    /// Whether anything marked the multiblock dirty since the last reset.
    pub fn is_dirty(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Clears the dirty flag.
    pub fn reset(&self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

impl ContentsListener for SaveListener {
    fn on_contents_changed(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// A value a cache hands back to its multiblock at formation.
///
/// `MultiblockCache::apply` takes `&dyn MultiblockData`, so a concrete cache cannot write a
/// multiblock's scalar fields (Java mutates the object). The port's reading: the cache *sets* the
/// value, and the multiblock's next tick takes it, which is before anything can read it (the
/// structure has just formed, its block entities are being invalidated, and no menu is open).
/// `PORTING.md` §2 records it.
#[derive(Debug)]
pub struct Pending<T>(std::sync::Mutex<Option<T>>);

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Self(std::sync::Mutex::new(None))
    }
}

impl<T> Pending<T> {
    /// Nothing pending.
    pub fn new() -> Self {
        Self::default()
    }

    /// Hands `value` to the next tick.
    pub fn set(&self, value: T) {
        *self.0.lock().expect("pending lock") = Some(value);
    }

    /// Takes what was handed over, if anything.
    pub fn take(&self) -> Option<T> {
        self.0.lock().expect("pending lock").take()
    }
}

/// `MultiblockData.calculateAverageAmbientTemperature`: the mean temperature of the structure's
/// frame blocks, in Kelvin.
///
/// Java walks `locations` and averages `world.getBiome(pos).getTemperature(pos, seaLevel)`; the port
/// averages [`ambient_temp_at`] over the same positions. An empty structure is [`AMBIENT_TEMP`],
/// which is what Java's division by zero would have produced as `NaN` — the port refuses to carry a
/// `NaN` into the heat model.
pub fn average_ambient_temperature(
    host: &dyn Host,
    level: Option<LevelRef>,
    locations: impl Iterator<Item = BlockPos>,
) -> f64 {
    let mut sum = 0.0;
    let mut count = 0_usize;
    for pos in locations {
        sum += ambient_temp_at(host, level, pos);
        count += 1;
    }
    if count == 0 {
        AMBIENT_TEMP
    } else {
        sum / count as f64
    }
}
