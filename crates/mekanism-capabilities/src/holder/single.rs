// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Single-container capability holders (energy containers and heat capacitors)
//! (`mekanism.common.capabilities.holder.single`).

use super::{
    BasicHolder, ConfigHolder, EntangloporterTile, FacingSupplier, Holder, HolderError,
    ProxiedHolder, QeConfigHolder, RelativeSidePredicate, SideConfiguration, SlotInfo,
};
use crate::TransmissionType;
use crate::energy::VariableCapacityEnergyContainer;
use mekanism_api::RelativeSide;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::heat::HeatCapacitor;
use mekanism_config::{CachedLongValue, MekanismConfig};
use mod_api::Direction;
use std::any::Any;
use std::sync::{Arc, OnceLock};

/// Single-container capability holder (`mekanism.common.capabilities.holder.single.ISingleContainerHolder`).
pub trait SingleContainerHolder<C>: Holder {
    /// Returns the container accessible on `side`, or `None` if unavailable on that side.
    fn container(&self, side: Option<Direction>) -> Option<C>;
}

/// Standard [`SlotInfo`] carrying a single [`EnergyContainer`] for `SingleConfigHolder::energy`.
pub struct EnergySlotInfo {
    pub can_input: bool,
    pub can_output: bool,
    pub container: Option<Arc<dyn EnergyContainer>>,
}

impl SlotInfo for EnergySlotInfo {
    fn can_input(&self) -> bool {
        self.can_input
    }
    fn can_output(&self) -> bool {
        self.can_output
    }
    fn is_empty(&self) -> bool {
        self.container.as_ref().is_none_or(|c| c.is_empty())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Standard [`SlotInfo`] carrying a single [`HeatCapacitor`] for `SingleConfigHolder::heat`.
pub struct HeatSlotInfo {
    pub can_input: bool,
    pub can_output: bool,
    pub capacitor: Option<Arc<dyn HeatCapacitor>>,
}

impl SlotInfo for HeatSlotInfo {
    fn can_input(&self) -> bool {
        self.can_input
    }
    fn can_output(&self) -> bool {
        self.can_output
    }
    fn is_empty(&self) -> bool {
        false
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Default [`SlotInfo`] parser for energy containers (`SingleConfigHolder.ENERGY_SLOT_PARSER`).
pub fn energy_slot_parser(info: &dyn SlotInfo) -> Option<Arc<dyn EnergyContainer>> {
    info.as_any()
        .downcast_ref::<EnergySlotInfo>()
        .and_then(|i| i.container.clone())
}

/// Default [`SlotInfo`] parser for heat capacitors (`SingleConfigHolder.HEAT_SLOT_PARSER`).
pub fn heat_slot_parser(info: &dyn SlotInfo) -> Option<Arc<dyn HeatCapacitor>> {
    info.as_any()
        .downcast_ref::<HeatSlotInfo>()
        .and_then(|i| i.capacitor.clone())
}

/// Basic directional single-container holder
/// (`mekanism.common.capabilities.holder.single.BasicSingleHolder`).
pub struct BasicSingleHolder<C> {
    base: BasicHolder,
    supported_sides: [bool; 6],
    container: C,
}

impl<C: Clone> BasicSingleHolder<C> {
    /// Creates a [`BasicSingleHolder`] supporting the specified `supported_sides`.
    pub fn with_sides(
        container: C,
        facing: FacingSupplier,
        supported_sides: &[RelativeSide],
    ) -> Self {
        Self::new(container, facing, None, None, Some(supported_sides))
    }

    /// Creates a [`BasicSingleHolder`] supporting all six sides with optional insert/extract
    /// predicates.
    pub fn with_predicates(
        container: C,
        facing: FacingSupplier,
        insert_predicate: Option<RelativeSidePredicate>,
        extract_predicate: Option<RelativeSidePredicate>,
    ) -> Self {
        Self::new(container, facing, insert_predicate, extract_predicate, None)
    }

    /// Creates a [`BasicSingleHolder`] with explicit predicates and optional side restriction
    /// (`None` means all six sides).
    pub fn new(
        container: C,
        facing: FacingSupplier,
        insert_predicate: Option<RelativeSidePredicate>,
        extract_predicate: Option<RelativeSidePredicate>,
        supported_sides: Option<&[RelativeSide]>,
    ) -> Self {
        let mut sides = [false; 6];
        match supported_sides {
            None => sides = [true; 6],
            Some(list) => {
                for &side in list {
                    sides[side.ordinal()] = true;
                }
            }
        }
        Self {
            base: BasicHolder::new(facing, insert_predicate, extract_predicate),
            supported_sides: sides,
            container,
        }
    }
}

impl<C: Send + Sync> Holder for BasicSingleHolder<C> {
    fn can_insert(&self, direction: Option<Direction>) -> bool {
        self.base.can_insert(direction)
    }

    fn can_extract(&self, direction: Option<Direction>) -> bool {
        self.base.can_extract(direction)
    }
}

impl<C: Clone + Send + Sync> SingleContainerHolder<C> for BasicSingleHolder<C> {
    fn container(&self, side: Option<Direction>) -> Option<C> {
        match side {
            None => Some(self.container.clone()),
            Some(dir) => {
                let rel = RelativeSide::from_directions(self.base.facing(), dir);
                if self.supported_sides[rel.ordinal()] {
                    Some(self.container.clone())
                } else {
                    None
                }
            }
        }
    }
}

/// Single-container holder supporting per-[`RelativeSide`] container overrides
/// (`mekanism.common.capabilities.holder.single.OverridingSingleHolder`).
pub struct OverridingSingleHolder<C> {
    base: BasicHolder,
    container: C,
    side_overrides: [Option<C>; 6],
}

impl<C: Clone> OverridingSingleHolder<C> {
    /// Creates an [`OverridingSingleHolder`] with no insert/extract predicates.
    pub fn new(
        container: C,
        facing: FacingSupplier,
        transformer: impl Fn(&C, RelativeSide) -> Option<C>,
    ) -> Result<Self, HolderError> {
        Self::with_predicates(container, facing, None, None, transformer)
    }

    /// Creates an [`OverridingSingleHolder`] with explicit insert/extract predicates.
    ///
    /// Returns [`HolderError::NoSideOverrides`] if `transformer` returns `None` for all six sides.
    pub fn with_predicates(
        container: C,
        facing: FacingSupplier,
        insert_predicate: Option<RelativeSidePredicate>,
        extract_predicate: Option<RelativeSidePredicate>,
        transformer: impl Fn(&C, RelativeSide) -> Option<C>,
    ) -> Result<Self, HolderError> {
        let mut overrides: [Option<C>; 6] = [None, None, None, None, None, None];
        let mut any = false;
        for side in RelativeSide::ALL {
            if let Some(transformed) = transformer(&container, side) {
                overrides[side.ordinal()] = Some(transformed);
                any = true;
            }
        }
        if !any {
            return Err(HolderError::NoSideOverrides);
        }
        Ok(Self {
            base: BasicHolder::new(facing, insert_predicate, extract_predicate),
            container,
            side_overrides: overrides,
        })
    }
}

impl<C: Send + Sync> Holder for OverridingSingleHolder<C> {
    fn can_insert(&self, direction: Option<Direction>) -> bool {
        self.base.can_insert(direction)
    }

    fn can_extract(&self, direction: Option<Direction>) -> bool {
        self.base.can_extract(direction)
    }
}

impl<C: Clone + Send + Sync> SingleContainerHolder<C> for OverridingSingleHolder<C> {
    fn container(&self, side: Option<Direction>) -> Option<C> {
        let Some(dir) = side else {
            return Some(self.container.clone());
        };
        let rel = RelativeSide::from_directions(self.base.facing(), dir);
        Some(
            self.side_overrides[rel.ordinal()]
                .as_ref()
                .unwrap_or(&self.container)
                .clone(),
        )
    }
}

/// Single-container holder delegating container lookup to a closure
/// (`mekanism.common.capabilities.holder.single.ProxiedSingleContainerHolder`).
pub struct ProxiedSingleContainerHolder<C> {
    base: ProxiedHolder,
    container_fn: Arc<dyn Fn(Option<Direction>) -> Option<C> + Send + Sync>,
}

impl<C> ProxiedSingleContainerHolder<C> {
    /// Creates a new [`ProxiedSingleContainerHolder`] (`ProxiedSingleContainerHolder.energy`).
    pub fn new(
        insert_predicate: impl Fn(Option<Direction>) -> bool + Send + Sync + 'static,
        extract_predicate: impl Fn(Option<Direction>) -> bool + Send + Sync + 'static,
        container_fn: impl Fn(Option<Direction>) -> Option<C> + Send + Sync + 'static,
    ) -> Self {
        Self {
            base: ProxiedHolder::new(insert_predicate, extract_predicate),
            container_fn: Arc::new(container_fn),
        }
    }
}

impl<C: Send + Sync> Holder for ProxiedSingleContainerHolder<C> {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        self.base.can_insert(side)
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        self.base.can_extract(side)
    }
}

impl<C: Send + Sync> SingleContainerHolder<C> for ProxiedSingleContainerHolder<C> {
    fn container(&self, side: Option<Direction>) -> Option<C> {
        (self.container_fn)(side)
    }
}

/// Side-config-backed single-container holder
/// (`mekanism.common.capabilities.holder.single.SingleConfigHolder`).
pub struct SingleConfigHolder<C> {
    config: ConfigHolder<Option<C>>,
    container: C,
}

impl<C: Clone> SingleConfigHolder<C> {
    /// Creates a new [`SingleConfigHolder`].
    pub fn new(
        container: C,
        side_configuration: Arc<dyn SideConfiguration>,
        transmission_type: TransmissionType,
        slot_info_parser: impl Fn(&dyn SlotInfo) -> Option<C> + Send + Sync + 'static,
    ) -> Self {
        Self {
            config: ConfigHolder::new(side_configuration, transmission_type, slot_info_parser),
            container,
        }
    }
}

impl SingleConfigHolder<Arc<dyn EnergyContainer>> {
    /// Creates an energy [`SingleConfigHolder`] (`SingleConfigHolder.energy`).
    pub fn energy(
        container: Arc<dyn EnergyContainer>,
        side_configuration: Arc<dyn SideConfiguration>,
    ) -> Self {
        Self::new(
            container,
            side_configuration,
            TransmissionType::Energy,
            energy_slot_parser,
        )
    }
}

impl SingleConfigHolder<Arc<dyn HeatCapacitor>> {
    /// Creates a heat [`SingleConfigHolder`] (`SingleConfigHolder.heat`).
    pub fn heat(
        capacitor: Arc<dyn HeatCapacitor>,
        side_configuration: Arc<dyn SideConfiguration>,
    ) -> Self {
        Self::new(
            capacitor,
            side_configuration,
            TransmissionType::Heat,
            heat_slot_parser,
        )
    }
}

impl<C: Send + Sync> Holder for SingleConfigHolder<C> {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        self.config.can_insert(side)
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        self.config.can_extract(side)
    }
}

impl<C: Clone + Send + Sync> SingleContainerHolder<C> for SingleConfigHolder<C> {
    fn container(&self, side: Option<Direction>) -> Option<C> {
        self.config
            .get_data(side, || Some(self.container.clone()), || None)
    }
}

/// Quantum Entangloporter single-container holder
/// (`mekanism.common.capabilities.holder.single.QESingleContainerHolder`).
pub struct QeSingleContainerHolder<E: EntangloporterTile, C> {
    inner: QeConfigHolder<E, Option<C>>,
}

impl<E: EntangloporterTile + 'static, C> QeSingleContainerHolder<E, C> {
    /// Creates a new [`QeSingleContainerHolder`].
    pub fn new(
        entangloporter: Arc<E>,
        transmission_type: TransmissionType,
        slot_info_parser: impl Fn(&dyn SlotInfo) -> Option<C> + Send + Sync + 'static,
        container_resolver: impl Fn(&E::Frequency) -> Option<C> + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner: QeConfigHolder::new(
                entangloporter,
                transmission_type,
                slot_info_parser,
                container_resolver,
            ),
        }
    }

    /// Returns the owning entangloporter tile.
    pub fn entangloporter(&self) -> &Arc<E> {
        self.inner.entangloporter()
    }
}

impl<E: EntangloporterTile + 'static, C: Send + Sync> Holder for QeSingleContainerHolder<E, C> {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        self.inner.can_insert(side)
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        self.inner.can_extract(side)
    }
}

impl<E: EntangloporterTile + 'static, C: Send + Sync> SingleContainerHolder<C>
    for QeSingleContainerHolder<E, C>
{
    fn container(&self, side: Option<Direction>) -> Option<C> {
        self.inner.get_data(side, || None)
    }
}

/// Quantum Entangloporter energy holder with lazy client-side fallback container
/// (`mekanism.common.capabilities.holder.single.QEEnergyHolder`).
pub struct QeEnergyHolder<E: EntangloporterTile> {
    inner: QeSingleContainerHolder<E, Arc<dyn EnergyContainer>>,
    client_buffer_config: CachedLongValue,
    client_container: OnceLock<Arc<dyn EnergyContainer>>,
}

impl<E: EntangloporterTile + 'static> QeEnergyHolder<E> {
    /// Creates a [`QeEnergyHolder`] backed by the global `MekanismConfig::general().entangloporter_energy_buffer`.
    pub fn new(
        entangloporter: Arc<E>,
        energy_resolver: impl Fn(&E::Frequency) -> Option<Arc<dyn EnergyContainer>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self::with_buffer_config(
            entangloporter,
            MekanismConfig::general()
                .entangloporter_energy_buffer
                .clone(),
            energy_resolver,
        )
    }

    /// Creates a [`QeEnergyHolder`] with an explicit [`CachedLongValue`] buffer capacity (useful
    /// in isolated unit tests).
    pub fn with_buffer_config(
        entangloporter: Arc<E>,
        client_buffer_config: CachedLongValue,
        energy_resolver: impl Fn(&E::Frequency) -> Option<Arc<dyn EnergyContainer>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            inner: QeSingleContainerHolder::new(
                entangloporter,
                TransmissionType::Energy,
                energy_slot_parser,
                energy_resolver,
            ),
            client_buffer_config,
            client_container: OnceLock::new(),
        }
    }

    fn get_or_init_client_container(&self) -> Arc<dyn EnergyContainer> {
        Arc::clone(self.client_container.get_or_init(|| {
            let cfg = self.client_buffer_config.clone();
            Arc::new(
                VariableCapacityEnergyContainer::create(move || cfg.get(), None)
                    .expect("entangloporter energy buffer capacity must be non-negative"),
            )
        }))
    }
}

impl<E: EntangloporterTile + 'static> Holder for QeEnergyHolder<E> {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        self.inner.can_insert(side)
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        self.inner.can_extract(side)
    }
}

impl<E: EntangloporterTile + 'static> SingleContainerHolder<Arc<dyn EnergyContainer>>
    for QeEnergyHolder<E>
{
    fn container(&self, side: Option<Direction>) -> Option<Arc<dyn EnergyContainer>> {
        if let Some(container) = self.inner.container(side) {
            return Some(container);
        }
        if self.inner.entangloporter().is_client_side() {
            return Some(self.get_or_init_client_container());
        }
        None
    }
}
