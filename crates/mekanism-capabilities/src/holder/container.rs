// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Multi-container capability holders and builder helper
//! (`mekanism.common.capabilities.holder.container`).

use super::{
    BasicHolder, ConfigHolder, EntangloporterTile, FacingSupplier, Holder, HolderError,
    ProxiedHolder, QeConfigHolder, RelativeSidePredicate, SideConfiguration, SlotInfo,
};
use crate::TransmissionType;
use mekanism_api::chemical::{ChemicalInstance, ChemicalResource, ChemicalTank};
use mekanism_api::datamaps::chemical::attribute::is_radiation_enabled;
use mekanism_api::fluid::FluidTank;
use mekanism_api::inventory::InventorySlot;
use mekanism_api::{AutomationType, RelativeSide};
use mod_api::{Direction, Host};
use std::any::Any;
use std::sync::Arc;

/// Multi-container capability holder (`mekanism.common.capabilities.holder.container.IContainerHolder`).
pub trait ContainerHolder<C>: Holder {
    /// Returns the containers accessible from `side` (`None` = internal / all containers).
    fn containers(&self, side: Option<Direction>) -> Vec<C>;
}

/// Standard [`SlotInfo`] carrying item [`InventorySlot`]s for `MekContainerHelper::ITEM_SLOT_PARSER`.
pub struct InventorySlotInfo {
    pub can_input: bool,
    pub can_output: bool,
    pub slots: Vec<Arc<dyn InventorySlot>>,
}

impl SlotInfo for InventorySlotInfo {
    fn can_input(&self) -> bool {
        self.can_input
    }
    fn can_output(&self) -> bool {
        self.can_output
    }
    fn is_empty(&self) -> bool {
        self.slots.iter().all(|s| s.is_empty())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Standard [`SlotInfo`] carrying [`FluidTank`]s for `MekContainerHelper::FLUID_SLOT_PARSER`.
pub struct FluidSlotInfo {
    pub can_input: bool,
    pub can_output: bool,
    pub tanks: Vec<Arc<dyn FluidTank>>,
}

impl SlotInfo for FluidSlotInfo {
    fn can_input(&self) -> bool {
        self.can_input
    }
    fn can_output(&self) -> bool {
        self.can_output
    }
    fn is_empty(&self) -> bool {
        self.tanks.iter().all(|t| t.is_empty())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Standard [`SlotInfo`] carrying [`ChemicalTank`]s for `MekContainerHelper::CHEMICAL_SLOT_PARSER`.
pub struct ChemicalSlotInfo {
    pub can_input: bool,
    pub can_output: bool,
    pub tanks: Vec<Arc<dyn ChemicalTank>>,
}

impl SlotInfo for ChemicalSlotInfo {
    fn can_input(&self) -> bool {
        self.can_input
    }
    fn can_output(&self) -> bool {
        self.can_output
    }
    fn is_empty(&self) -> bool {
        self.tanks.iter().all(|t| t.is_empty())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Default [`SlotInfo`] parser for item slots (`MekContainerHelper.ITEM_SLOT_PARSER`).
pub fn item_slot_parser(info: &dyn SlotInfo) -> Vec<Arc<dyn InventorySlot>> {
    info.as_any()
        .downcast_ref::<InventorySlotInfo>()
        .map_or_else(Vec::new, |i| i.slots.clone())
}

/// Default [`SlotInfo`] parser for fluid tanks (`MekContainerHelper.FLUID_SLOT_PARSER`).
pub fn fluid_slot_parser(info: &dyn SlotInfo) -> Vec<Arc<dyn FluidTank>> {
    info.as_any()
        .downcast_ref::<FluidSlotInfo>()
        .map_or_else(Vec::new, |i| i.tanks.clone())
}

/// Default [`SlotInfo`] parser for chemical tanks (`MekContainerHelper.CHEMICAL_SLOT_PARSER`).
pub fn chemical_slot_parser(info: &dyn SlotInfo) -> Vec<Arc<dyn ChemicalTank>> {
    info.as_any()
        .downcast_ref::<ChemicalSlotInfo>()
        .map_or_else(Vec::new, |i| i.tanks.clone())
}

/// Extraction predicate for radioactive chemical input tanks
/// (`MekContainerHelper.radioactiveInputTankPredicate`).
///
/// Permits extraction if the automation type is not external, OR if the output tank is empty,
/// global radiation is enabled, and the chemical is radioactive.
pub fn radioactive_input_tank_predicate(
    output_tank: impl Fn() -> Arc<dyn ChemicalTank> + Send + Sync + 'static,
) -> impl Fn(&dyn Host, &ChemicalResource, AutomationType) -> bool + Send + Sync + 'static {
    move |host, chemical, automation_type| {
        !automation_type.is_external()
            || (output_tank().is_empty() && is_radiation_enabled() && chemical.is_radioactive(host))
    }
}

/// Basic directional multi-container holder
/// (`mekanism.common.capabilities.holder.container.BasicContainerHolder`).
pub struct BasicContainerHolder<C> {
    base: BasicHolder,
    containers: Vec<C>,
    directional: [Option<Vec<C>>; 6],
    has_directional: bool,
}

impl<C: Clone> BasicContainerHolder<C> {
    /// Creates a new [`BasicContainerHolder`].
    pub fn new(
        facing: FacingSupplier,
        insert_predicate: Option<RelativeSidePredicate>,
        extract_predicate: Option<RelativeSidePredicate>,
    ) -> Self {
        Self {
            base: BasicHolder::new(facing, insert_predicate, extract_predicate),
            containers: Vec::new(),
            directional: [None, None, None, None, None, None],
            has_directional: false,
        }
    }

    /// Adds `container` globally and optionally binds it to specific [`RelativeSide`]s.
    pub fn add_container(&mut self, container: C, sides: &[RelativeSide]) {
        self.containers.push(container.clone());
        if !sides.is_empty() {
            self.has_directional = true;
            for &side in sides {
                self.directional[side.ordinal()]
                    .get_or_insert_with(Vec::new)
                    .push(container.clone());
            }
        }
    }

    /// Returns the owning block's current facing direction.
    pub fn facing(&self) -> Direction {
        self.base.facing()
    }
}

impl<C: Send + Sync> Holder for BasicContainerHolder<C> {
    fn can_insert(&self, direction: Option<Direction>) -> bool {
        self.base.can_insert(direction)
    }

    fn can_extract(&self, direction: Option<Direction>) -> bool {
        self.base.can_extract(direction)
    }
}

impl<C: Clone + Send + Sync> ContainerHolder<C> for BasicContainerHolder<C> {
    fn containers(&self, side: Option<Direction>) -> Vec<C> {
        let Some(dir) = side else {
            return self.containers.clone();
        };
        if !self.has_directional {
            return self.containers.clone();
        }
        let rel = RelativeSide::from_directions(self.base.facing(), dir);
        self.directional[rel.ordinal()]
            .as_ref()
            .cloned()
            .unwrap_or_default()
    }
}

/// Multi-container holder allowing per-[`RelativeSide`] container wrapper overrides
/// (`mekanism.common.capabilities.holder.container.OverridingHolder`).
pub struct OverridingHolder<C> {
    inner: BasicContainerHolder<C>,
    side_overrides: [Option<Vec<C>>; 6],
}

impl<C: Clone> OverridingHolder<C> {
    /// Creates a new [`OverridingHolder`].
    pub fn new(
        facing: FacingSupplier,
        insert_predicate: Option<RelativeSidePredicate>,
        extract_predicate: Option<RelativeSidePredicate>,
    ) -> Self {
        Self {
            inner: BasicContainerHolder::new(facing, insert_predicate, extract_predicate),
            side_overrides: [None, None, None, None, None, None],
        }
    }

    /// Adds `container` with no side override.
    pub fn add_container(&mut self, container: C, sides: &[RelativeSide]) {
        self.inner.add_container(container, sides);
    }

    /// Adds `container` and applies `transformer` across all six [`RelativeSide`]s.
    ///
    /// `transformer` returns `Some(overridden)` when a side should expose a wrapped/different
    /// container, or `None` to fall back to the base container. Returns
    /// [`HolderError::NoSideOverrides`] if no side returned `Some`.
    pub fn add_container_with_override(
        &mut self,
        container: C,
        transformer: impl Fn(&C, RelativeSide) -> Option<C>,
    ) -> Result<(), HolderError> {
        let mut added_any = false;
        for side in RelativeSide::ALL {
            if let Some(transformed) = transformer(&container, side) {
                self.side_overrides[side.ordinal()]
                    .get_or_insert_with(Vec::new)
                    .push(transformed);
                added_any = true;
            }
        }
        self.inner.add_container(container, &[]);
        if !added_any && self.side_overrides.iter().all(Option::is_none) {
            return Err(HolderError::NoSideOverrides);
        }
        Ok(())
    }
}

impl<C: Send + Sync> Holder for OverridingHolder<C> {
    fn can_insert(&self, direction: Option<Direction>) -> bool {
        self.inner.can_insert(direction)
    }

    fn can_extract(&self, direction: Option<Direction>) -> bool {
        self.inner.can_extract(direction)
    }
}

impl<C: Clone + Send + Sync> ContainerHolder<C> for OverridingHolder<C> {
    fn containers(&self, side: Option<Direction>) -> Vec<C> {
        let Some(dir) = side else {
            return self.inner.containers(None);
        };
        let rel = RelativeSide::from_directions(self.inner.facing(), dir);
        if let Some(overrides) = &self.side_overrides[rel.ordinal()] {
            return overrides.clone();
        }
        self.inner.containers(Some(dir))
    }
}

/// Side-config-backed multi-container holder
/// (`mekanism.common.capabilities.holder.container.ContainerConfigHolder`).
pub struct ContainerConfigHolder<C> {
    config: ConfigHolder<Vec<C>>,
    containers: Vec<C>,
}

impl<C: Clone> ContainerConfigHolder<C> {
    /// Creates a new [`ContainerConfigHolder`].
    pub fn new(
        side_configuration: Arc<dyn SideConfiguration>,
        transmission_type: TransmissionType,
        slot_info_parser: impl Fn(&dyn SlotInfo) -> Vec<C> + Send + Sync + 'static,
    ) -> Self {
        Self {
            config: ConfigHolder::new(side_configuration, transmission_type, slot_info_parser),
            containers: Vec::new(),
        }
    }

    /// Registers a container owned by the tile.
    pub fn add_container(&mut self, container: C) {
        self.containers.push(container);
    }
}

impl<C: Send + Sync> Holder for ContainerConfigHolder<C> {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        self.config.can_insert(side)
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        self.config.can_extract(side)
    }
}

impl<C: Clone + Send + Sync> ContainerHolder<C> for ContainerConfigHolder<C> {
    fn containers(&self, side: Option<Direction>) -> Vec<C> {
        self.config
            .get_data(side, || self.containers.clone(), Vec::new)
    }
}

/// Multi-container holder delegating container lookup to a closure
/// (`mekanism.common.capabilities.holder.container.ProxiedContainerHolder`).
pub struct ProxiedContainerHolder<C> {
    base: ProxiedHolder,
    container_fn: Arc<dyn Fn(Option<Direction>) -> Vec<C> + Send + Sync>,
}

impl<C> ProxiedContainerHolder<C> {
    /// Creates a new [`ProxiedContainerHolder`].
    pub fn new(
        insert_predicate: impl Fn(Option<Direction>) -> bool + Send + Sync + 'static,
        extract_predicate: impl Fn(Option<Direction>) -> bool + Send + Sync + 'static,
        container_fn: impl Fn(Option<Direction>) -> Vec<C> + Send + Sync + 'static,
    ) -> Self {
        Self {
            base: ProxiedHolder::new(insert_predicate, extract_predicate),
            container_fn: Arc::new(container_fn),
        }
    }
}

impl<C: Send + Sync> Holder for ProxiedContainerHolder<C> {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        self.base.can_insert(side)
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        self.base.can_extract(side)
    }
}

impl<C: Send + Sync> ContainerHolder<C> for ProxiedContainerHolder<C> {
    fn containers(&self, side: Option<Direction>) -> Vec<C> {
        (self.container_fn)(side)
    }
}

/// Quantum Entangloporter multi-container holder
/// (`mekanism.common.capabilities.holder.container.QEContainerHolder`).
pub struct QeContainerHolder<E: EntangloporterTile, C> {
    inner: QeConfigHolder<E, Vec<C>>,
}

impl<E: EntangloporterTile + 'static, C> QeContainerHolder<E, C> {
    /// Creates a new [`QeContainerHolder`].
    pub fn new(
        entangloporter: Arc<E>,
        transmission_type: TransmissionType,
        slot_info_parser: impl Fn(&dyn SlotInfo) -> Vec<C> + Send + Sync + 'static,
        container_resolver: impl Fn(&E::Frequency) -> Vec<C> + Send + Sync + 'static,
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
}

impl<E: EntangloporterTile + 'static, C: Send + Sync> Holder for QeContainerHolder<E, C> {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        self.inner.can_insert(side)
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        self.inner.can_extract(side)
    }
}

impl<E: EntangloporterTile + 'static, C: Send + Sync> ContainerHolder<C>
    for QeContainerHolder<E, C>
{
    fn containers(&self, side: Option<Direction>) -> Vec<C> {
        self.inner.get_data(side, Vec::new)
    }
}

/// Internal-only container holder exposing containers only when `side == None` and denying all
/// external insert/extract (`mekanism.common.capabilities.holder.container.ReadOnlyHolder`).
pub struct ReadOnlyHolder<C> {
    containers: Vec<C>,
}

impl<C> Default for ReadOnlyHolder<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> ReadOnlyHolder<C> {
    /// Creates an empty [`ReadOnlyHolder`].
    pub const fn new() -> Self {
        Self {
            containers: Vec::new(),
        }
    }

    /// Adds a container visible only internally (`side == None`).
    pub fn add_container(&mut self, container: C) {
        self.containers.push(container);
    }
}

impl<C: Send + Sync> Holder for ReadOnlyHolder<C> {
    fn can_insert(&self, _direction: Option<Direction>) -> bool {
        false
    }

    fn can_extract(&self, _direction: Option<Direction>) -> bool {
        false
    }
}

impl<C: Clone + Send + Sync> ContainerHolder<C> for ReadOnlyHolder<C> {
    fn containers(&self, direction: Option<Direction>) -> Vec<C> {
        if direction.is_none() {
            self.containers.clone()
        } else {
            Vec::new()
        }
    }
}

enum HelperHolder<C> {
    Basic(BasicContainerHolder<C>),
    Overriding(OverridingHolder<C>),
    ReadOnly(ReadOnlyHolder<C>),
    Config(ContainerConfigHolder<C>),
}

/// Fluent builder for multi-container capability holders
/// (`mekanism.common.capabilities.holder.container.MekContainerHelper`).
pub struct MekContainerHelper<C> {
    holder: Option<HelperHolder<C>>,
    built: bool,
}

impl<C: Clone + Send + Sync + 'static> MekContainerHelper<C> {
    /// Creates a read-only (internal-only) holder builder (`MekContainerHelper.readOnly`).
    pub fn read_only() -> Self {
        Self {
            holder: Some(HelperHolder::ReadOnly(ReadOnlyHolder::new())),
            built: false,
        }
    }

    /// Creates a basic directional holder builder (`MekContainerHelper.forSide`).
    pub fn for_side(facing: FacingSupplier) -> Self {
        Self::for_side_with_predicates(facing, None, None)
    }

    /// Creates a basic directional holder builder with explicit insert/extract predicates.
    pub fn for_side_with_predicates(
        facing: FacingSupplier,
        insert_predicate: Option<RelativeSidePredicate>,
        extract_predicate: Option<RelativeSidePredicate>,
    ) -> Self {
        Self {
            holder: Some(HelperHolder::Basic(BasicContainerHolder::new(
                facing,
                insert_predicate,
                extract_predicate,
            ))),
            built: false,
        }
    }

    /// Creates an overriding directional holder builder (`MekContainerHelper.forSideWithOverrides`).
    pub fn for_side_with_overrides(facing: FacingSupplier) -> Self {
        Self::for_side_with_overrides_predicates(facing, None, None)
    }

    /// Creates an overriding directional holder builder with explicit insert/extract predicates.
    pub fn for_side_with_overrides_predicates(
        facing: FacingSupplier,
        insert_predicate: Option<RelativeSidePredicate>,
        extract_predicate: Option<RelativeSidePredicate>,
    ) -> Self {
        Self {
            holder: Some(HelperHolder::Overriding(OverridingHolder::new(
                facing,
                insert_predicate,
                extract_predicate,
            ))),
            built: false,
        }
    }

    /// Creates a side-config-backed holder builder (`MekContainerHelper.forSideWithConfig`).
    pub fn for_side_with_config(
        side_configuration: Arc<dyn SideConfiguration>,
        transmission_type: TransmissionType,
        slot_info_parser: impl Fn(&dyn SlotInfo) -> Vec<C> + Send + Sync + 'static,
    ) -> Self {
        Self {
            holder: Some(HelperHolder::Config(ContainerConfigHolder::new(
                side_configuration,
                transmission_type,
                slot_info_parser,
            ))),
            built: false,
        }
    }

    /// Adds a container to the builder (`MekContainerHelper#addContainer(CONT)`).
    pub fn add_container(&mut self, container: C) -> Result<C, HolderError> {
        if self.built {
            return Err(HolderError::AlreadyBuilt);
        }
        match self.holder.as_mut().expect("unbuilt helper has holder") {
            HelperHolder::Basic(h) => h.add_container(container.clone(), &[]),
            HelperHolder::Overriding(h) => h.add_container(container.clone(), &[]),
            HelperHolder::ReadOnly(h) => h.add_container(container.clone()),
            HelperHolder::Config(h) => h.add_container(container.clone()),
        }
        Ok(container)
    }

    /// Adds a container bound to specific [`RelativeSide`]s (`MekContainerHelper#addContainer(CONT, RelativeSide...)`).
    pub fn add_container_on_sides(
        &mut self,
        container: C,
        sides: &[RelativeSide],
    ) -> Result<C, HolderError> {
        if self.built {
            return Err(HolderError::AlreadyBuilt);
        }
        match self.holder.as_mut().expect("unbuilt helper has holder") {
            HelperHolder::Basic(h) => h.add_container(container.clone(), sides),
            HelperHolder::Overriding(h) => h.add_container(container.clone(), sides),
            _ => {
                return Err(HolderError::UnsupportedOperation(
                    "Holder does not know how to add containers on specific sides",
                ));
            }
        }
        Ok(container)
    }

    /// Adds a container with per-side wrapper overrides
    /// (`MekContainerHelper#addContainer(CONT, BiFunction)`).
    pub fn add_container_with_override(
        &mut self,
        container: C,
        transformer: impl Fn(&C, RelativeSide) -> Option<C>,
    ) -> Result<C, HolderError> {
        if self.built {
            return Err(HolderError::AlreadyBuilt);
        }
        match self.holder.as_mut().expect("unbuilt helper has holder") {
            HelperHolder::Overriding(h) => {
                h.add_container_with_override(container.clone(), transformer)?;
            }
            _ => {
                return Err(HolderError::UnsupportedOperation(
                    "Holder does not know how to add container overrides on specific sides",
                ));
            }
        }
        Ok(container)
    }

    /// Finalizes and returns the [`ContainerHolder`] (`MekContainerHelper#build`).
    pub fn build(&mut self) -> Result<Arc<dyn ContainerHolder<C>>, HolderError> {
        if self.built {
            return Err(HolderError::AlreadyBuilt);
        }
        self.built = true;
        let built: Arc<dyn ContainerHolder<C>> = match self.holder.take().expect("unbuilt helper") {
            HelperHolder::Basic(h) => Arc::new(h),
            HelperHolder::Overriding(h) => Arc::new(h),
            HelperHolder::ReadOnly(h) => Arc::new(h),
            HelperHolder::Config(h) => Arc::new(h),
        };
        Ok(built)
    }
}

impl MekContainerHelper<Arc<dyn InventorySlot>> {
    /// Creates an item-side-config holder builder (`MekContainerHelper.forSideWithItemConfig`).
    pub fn for_side_with_item_config(side_configuration: Arc<dyn SideConfiguration>) -> Self {
        Self::for_side_with_config(side_configuration, TransmissionType::Item, item_slot_parser)
    }
}

impl MekContainerHelper<Arc<dyn FluidTank>> {
    /// Creates a fluid-side-config holder builder (`MekContainerHelper.forSideWithFluidConfig`).
    pub fn for_side_with_fluid_config(side_configuration: Arc<dyn SideConfiguration>) -> Self {
        Self::for_side_with_config(
            side_configuration,
            TransmissionType::Fluid,
            fluid_slot_parser,
        )
    }
}

impl MekContainerHelper<Arc<dyn ChemicalTank>> {
    /// Creates a chemical-side-config holder builder (`MekContainerHelper.forSideWithChemicalConfig`).
    pub fn for_side_with_chemical_config(side_configuration: Arc<dyn SideConfiguration>) -> Self {
        Self::for_side_with_config(
            side_configuration,
            TransmissionType::Chemical,
            chemical_slot_parser,
        )
    }
}
