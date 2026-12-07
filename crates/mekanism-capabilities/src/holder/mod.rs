// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Capability holders controlling per-side visibility, insert/extract rules, and side-config
//! caching (`mekanism.common.capabilities.holder`).

pub mod container;
pub mod single;

use crate::{TransmissionType, direction_index};
use mekanism_api::RelativeSide;
use mod_api::Direction;
use std::any::Any;
use std::fmt;
use std::sync::{Arc, Mutex};

/// Errors returned while constructing or mutating capability holders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HolderError {
    /// Attempted to add containers to a [`container::MekContainerHelper`] after `build()`.
    AlreadyBuilt,
    /// Attempted an operation unsupported by the underlying holder kind.
    UnsupportedOperation(&'static str),
    /// An overriding holder transformer produced no overrides on any of the six relative sides.
    NoSideOverrides,
}

impl fmt::Display for HolderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyBuilt => f.write_str("Builder has already built."),
            Self::UnsupportedOperation(msg) => f.write_str(msg),
            Self::NoSideOverrides => f.write_str("No side overrides added for container"),
        }
    }
}

impl std::error::Error for HolderError {}

/// Base capability holder interface gating per-side insertion and extraction
/// (`mekanism.common.capabilities.holder.IHolder`).
pub trait Holder: Send + Sync {
    /// Returns `true` if external insertion is permitted on `side`.
    fn can_insert(&self, _side: Option<Direction>) -> bool {
        true
    }

    /// Returns `true` if external extraction is permitted on `side`.
    fn can_extract(&self, _side: Option<Direction>) -> bool {
        true
    }
}

/// Predicate over a block's [`RelativeSide`].
pub type RelativeSidePredicate = Arc<dyn Fn(RelativeSide) -> bool + Send + Sync>;
/// Predicate over a world [`Direction`] (or `None` for unsided/internal).
pub type DirectionPredicate = Arc<dyn Fn(Option<Direction>) -> bool + Send + Sync>;
/// Supplier returning a block entity's current facing [`Direction`].
pub type FacingSupplier = Arc<dyn Fn() -> Direction + Send + Sync>;

/// Holder with optional [`RelativeSide`] insert/extract predicates evaluated relative to the
/// owning block's facing (`mekanism.common.capabilities.holder.BasicHolder`).
pub struct BasicHolder {
    facing: FacingSupplier,
    insert_predicate: Option<RelativeSidePredicate>,
    extract_predicate: Option<RelativeSidePredicate>,
}

impl BasicHolder {
    /// Creates a new [`BasicHolder`]. `None` predicates allow all non-`None` directions without
    /// querying `facing`.
    pub fn new(
        facing: FacingSupplier,
        insert_predicate: Option<RelativeSidePredicate>,
        extract_predicate: Option<RelativeSidePredicate>,
    ) -> Self {
        Self {
            facing,
            insert_predicate,
            extract_predicate,
        }
    }

    /// Returns the block's current facing direction.
    pub fn facing(&self) -> Direction {
        (self.facing)()
    }
}

impl Holder for BasicHolder {
    fn can_insert(&self, direction: Option<Direction>) -> bool {
        let Some(dir) = direction else {
            return false;
        };
        match &self.insert_predicate {
            None => true,
            Some(pred) => pred(RelativeSide::from_directions((self.facing)(), dir)),
        }
    }

    fn can_extract(&self, direction: Option<Direction>) -> bool {
        let Some(dir) = direction else {
            return false;
        };
        match &self.extract_predicate {
            None => true,
            Some(pred) => pred(RelativeSide::from_directions((self.facing)(), dir)),
        }
    }
}

/// Holder delegating `can_insert` / `can_extract` to explicit [`Direction`] predicates
/// (`mekanism.common.capabilities.holder.ProxiedHolder`).
pub struct ProxiedHolder {
    insert_predicate: DirectionPredicate,
    extract_predicate: DirectionPredicate,
}

impl ProxiedHolder {
    /// Creates a [`ProxiedHolder`] from explicit insert and extract predicates.
    pub fn new(
        insert_predicate: impl Fn(Option<Direction>) -> bool + Send + Sync + 'static,
        extract_predicate: impl Fn(Option<Direction>) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            insert_predicate: Arc::new(insert_predicate),
            extract_predicate: Arc::new(extract_predicate),
        }
    }
}

impl Holder for ProxiedHolder {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        (self.insert_predicate)(side)
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        (self.extract_predicate)(side)
    }
}

/// Minimal per-side slot-info contract consumed by [`ConfigHolder`]
/// (ports `mekanism.common.tile.component.config.slot.ISlotInfo` for C3/C4).
pub trait SlotInfo: Send + Sync {
    /// Returns `true` if this side mode permits input.
    fn can_input(&self) -> bool;

    /// Returns `true` if this side mode permits output.
    fn can_output(&self) -> bool;

    /// Returns `true` if this side mode permits either input or output (`ISlotInfo#isEnabled`).
    fn is_enabled(&self) -> bool {
        self.can_input() || self.can_output()
    }

    /// Returns `true` if none of the bound containers hold anything to output.
    fn is_empty(&self) -> bool;

    /// Downcast hook for typed slot-info parsers (`EnergySlotInfo`, `FluidSlotInfo`, etc.).
    fn as_any(&self) -> &dyn Any;
}

/// Minimal per-transmission-type side configuration contract
/// (ports `mekanism.common.tile.component.config.ConfigInfo#getSlotInfo`).
pub trait SideConfigInfo: Send + Sync {
    /// Returns the [`SlotInfo`] configured for `side`, or `None` if unconfigured (`DataType.NONE`).
    fn slot_info(&self, side: RelativeSide) -> Option<Arc<dyn SlotInfo>>;
}

/// Minimal machine side-config component contract
/// (ports `mekanism.common.tile.component.TileComponentConfig`).
pub trait SideConfigComponent: Send + Sync {
    /// Returns the [`SideConfigInfo`] for `transmission_type`, if this tile configures it.
    fn config(&self, transmission_type: TransmissionType) -> Option<Arc<dyn SideConfigInfo>>;

    /// Registers a listener notified with the affected world [`Direction`] whenever
    /// `transmission_type`'s side config changes.
    fn add_config_change_listener(
        &self,
        transmission_type: TransmissionType,
        listener: Arc<dyn Fn(Direction) + Send + Sync>,
    );

    /// Returns `true` if `capability_name` is disabled on `side`
    /// (`TileComponentConfig#isCapabilityDisabled`).
    fn is_capability_disabled(&self, capability_name: &str, side: Option<Direction>) -> bool;
}

impl<T: SideConfigComponent> crate::SideConfigCapabilityGate for T {
    fn is_capability_disabled(&self, capability_name: &str, side: Option<Direction>) -> bool {
        SideConfigComponent::is_capability_disabled(self, capability_name, side)
    }
}

/// Minimal tile contract for blocks carrying a [`SideConfigComponent`]
/// (ports `mekanism.common.tile.interfaces.ISideConfiguration` for C3/C4).
pub trait SideConfiguration: Send + Sync {
    /// Returns the tile's current facing [`Direction`] (`TileEntityMekanism#getDirection`).
    fn facing(&self) -> Direction;

    /// Returns the tile's side-config component, if initialized.
    fn config_component(&self) -> Option<Arc<dyn SideConfigComponent>>;
}

/// Parser turning a [`SlotInfo`] into the holder's container type
/// (`Function<ISlotInfo, T>` in `ConfigHolder`).
pub type SlotInfoParser<T> = Arc<dyn Fn(&dyn SlotInfo) -> T + Send + Sync>;
/// Resolves a bound frequency into the holder's container type
/// (`Function<FREQ, T>` in `QEConfigHolder`).
pub type FrequencyResolver<F, T> = dyn Fn(&F) -> T + Send + Sync;

/// Cached side slot lookup result mirroring `ConfigHolder`'s `NO_CONFIG` vs `null` vs `ISlotInfo`.
#[derive(Clone)]
enum CachedSlot {
    /// No config exists for this transmission type: behave as unrestricted (`NO_CONFIG`).
    NoConfig,
    /// Side is disabled or unconfigured (`null`).
    Disabled,
    /// Side has an enabled [`SlotInfo`].
    Enabled(Arc<dyn SlotInfo>),
}

struct ConfigHolderCache {
    entries: [Option<CachedSlot>; 6],
    last_direction: Option<Direction>,
    lazy_config: Option<Arc<dyn SideConfigInfo>>,
    retrieved_config: bool,
}

impl ConfigHolderCache {
    const fn new() -> Self {
        Self {
            entries: [None, None, None, None, None, None],
            last_direction: None,
            lazy_config: None,
            retrieved_config: false,
        }
    }

    fn clear_entries(&mut self) {
        self.entries = [None, None, None, None, None, None];
    }
}

/// Side-config-backed capability holder with per-direction caching, facing-change invalidation,
/// and config-change listener eviction (`mekanism.common.capabilities.holder.ConfigHolder`).
pub struct ConfigHolder<T> {
    cache: Arc<Mutex<ConfigHolderCache>>,
    slot_info_parser: SlotInfoParser<T>,
    side_configuration: Arc<dyn SideConfiguration>,
    transmission_type: TransmissionType,
}

impl<T> ConfigHolder<T> {
    /// Creates a new [`ConfigHolder`].
    pub fn new(
        side_configuration: Arc<dyn SideConfiguration>,
        transmission_type: TransmissionType,
        slot_info_parser: impl Fn(&dyn SlotInfo) -> T + Send + Sync + 'static,
    ) -> Self {
        Self {
            cache: Arc::new(Mutex::new(ConfigHolderCache::new())),
            slot_info_parser: Arc::new(slot_info_parser),
            side_configuration,
            transmission_type,
        }
    }

    fn get_slot_info(&self, side: Direction) -> CachedSlot {
        let direction = self.side_configuration.facing();
        let idx = direction_index(side);
        let mut guard = self.cache.lock().expect("config holder cache poisoned");

        if guard.last_direction != Some(direction) {
            guard.clear_entries();
            guard.last_direction = Some(direction);
        } else if let Some(cached) = &guard.entries[idx] {
            return cached.clone();
        }

        if !guard.retrieved_config {
            guard.retrieved_config = true;
            if let Some(config) = self.side_configuration.config_component() {
                let lazy = config.config(self.transmission_type);
                if lazy.is_some() {
                    let cache_weak = Arc::downgrade(&self.cache);
                    config.add_config_change_listener(
                        self.transmission_type,
                        Arc::new(move |changed_dir| {
                            if let Some(cache) = cache_weak.upgrade() {
                                let mut c = cache.lock().expect("config holder cache poisoned");
                                c.entries[direction_index(changed_dir)] = None;
                            }
                        }),
                    );
                }
                guard.lazy_config = lazy;
            }
        }

        let resolved = match &guard.lazy_config {
            None => CachedSlot::NoConfig,
            Some(cfg) => match cfg.slot_info(RelativeSide::from_directions(direction, side)) {
                Some(info) if info.is_enabled() => CachedSlot::Enabled(info),
                _ => CachedSlot::Disabled,
            },
        };
        guard.entries[idx] = Some(resolved.clone());
        resolved
    }

    /// Resolves data for `side` given `all_data` (used for unsided or `NO_CONFIG`) and
    /// `default_value` (used when disabled; `ConfigHolder#getData`).
    pub fn get_data(
        &self,
        side: Option<Direction>,
        all_data: impl FnOnce() -> T,
        default_value: impl FnOnce() -> T,
    ) -> T {
        let Some(dir) = side else {
            return all_data();
        };
        match self.get_slot_info(dir) {
            CachedSlot::NoConfig => all_data(),
            CachedSlot::Disabled => default_value(),
            CachedSlot::Enabled(info) => (self.slot_info_parser)(info.as_ref()),
        }
    }

    fn can_interact(&self, side: Option<Direction>, pred: impl Fn(&dyn SlotInfo) -> bool) -> bool {
        let Some(dir) = side else {
            return false;
        };
        match self.get_slot_info(dir) {
            CachedSlot::NoConfig => true,
            CachedSlot::Disabled => false,
            CachedSlot::Enabled(info) => pred(info.as_ref()),
        }
    }
}

impl<T> Holder for ConfigHolder<T> {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        self.can_interact(side, |info| info.can_input())
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        self.can_interact(side, |info| info.can_output())
    }
}

/// Minimal Quantum Entangloporter tile contract for [`QeConfigHolder`] and its subclasses
/// (ports `TileEntityQuantumEntangloporter` surface needed by B1 for E18).
pub trait EntangloporterTile: SideConfiguration {
    /// Frequency type holding shared buffers (`InventoryFrequency`).
    type Frequency: Send + Sync + 'static;

    /// Returns `true` if the entangloporter currently has a bound frequency (`hasFrequency`).
    fn has_frequency(&self) -> bool;

    /// Returns the currently bound frequency, if any (`getFreq`).
    fn frequency(&self) -> Option<Arc<Self::Frequency>>;

    /// Returns `true` when running on the logical client (used by [`single::QeEnergyHolder`]).
    fn is_client_side(&self) -> bool {
        false
    }
}

/// Quantum Entangloporter side-config holder that returns `default_value` whenever no frequency is
/// bound and otherwise resolves unsided/unconfigured data from the bound frequency
/// (`mekanism.common.capabilities.holder.QEConfigHolder`).
pub struct QeConfigHolder<E: EntangloporterTile, T> {
    inner: ConfigHolder<T>,
    entangloporter: Arc<E>,
    container_resolver: Arc<FrequencyResolver<E::Frequency, T>>,
}

impl<E: EntangloporterTile + 'static, T> QeConfigHolder<E, T> {
    /// Creates a new [`QeConfigHolder`].
    pub fn new(
        entangloporter: Arc<E>,
        transmission_type: TransmissionType,
        slot_info_parser: impl Fn(&dyn SlotInfo) -> T + Send + Sync + 'static,
        container_resolver: impl Fn(&E::Frequency) -> T + Send + Sync + 'static,
    ) -> Self {
        let side_cfg: Arc<dyn SideConfiguration> = entangloporter.clone();
        Self {
            inner: ConfigHolder::new(side_cfg, transmission_type, slot_info_parser),
            entangloporter,
            container_resolver: Arc::new(container_resolver),
        }
    }

    /// Returns the owning entangloporter tile.
    pub fn entangloporter(&self) -> &Arc<E> {
        &self.entangloporter
    }

    /// Returns the currently bound frequency, if any (`QEConfigHolder#getFrequency`).
    pub fn frequency(&self) -> Option<Arc<E::Frequency>> {
        self.entangloporter.frequency()
    }

    /// Resolves data for `side`, returning `default_value` when the entangloporter has no frequency.
    pub fn get_data(&self, side: Option<Direction>, default_value: impl Fn() -> T) -> T {
        if !self.entangloporter.has_frequency() {
            return default_value();
        }
        self.inner.get_data(
            side,
            || match self.frequency() {
                Some(freq) => (self.container_resolver)(&freq),
                None => default_value(),
            },
            &default_value,
        )
    }
}

impl<E: EntangloporterTile + 'static, T> Holder for QeConfigHolder<E, T> {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        self.inner.can_insert(side)
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        self.inner.can_extract(side)
    }
}
