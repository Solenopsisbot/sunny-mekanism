// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The dynamic tank (`common/content/tank`).
//!
//! A dynamic tank is a cuboid of tank blocks around a hollow of any size (3³ to 18³) that holds
//! **one** substance: a fluid or a chemical, never both ([`MergedTank`]). Its capacity is the
//! structure's volume times `general.dynamic_tank.mBPerTank` (16 000 000 mB by default), so a tank
//! grows with the structure and every reshaping recomputes it.
//!
//! The stored-substance half — capacity per block, the container edit mode, the smoothed gauge
//! scale, the comparator level and the save format — is package E21's
//! ([`mekanism_content::tank::TankContents`]); this module is the multiblock around it: the merged
//! tank, the input and output slots and the update tag.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TankMultiblockData` | [`TankMultiblockData`] |
//! | `TankCache` | [`TankCache`] |
//! | `TankValidator` | [`TankRules`] |
//! | `MekanismMultiblocks.TANK`'s factories | [`TankKind`] |

use crate::blocks::{MultiblockBlock, MultiblockBlocks};
use crate::contents::{FormState, Pending, SaveListener};
use mekanism_api::ContentsListener;
use mekanism_api::chemical::ChemicalTank;
use mekanism_api::fluid::FluidTank;
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::serialization_constants;
use mekanism_capabilities::merged::{CurrentType, MergedTank};
use mekanism_config::MekanismConfig;
use mekanism_containers::chemical::VariableCapacityChemicalTank;
use mekanism_containers::fluid::VariableCapacityFluidTank;
use mekanism_content::tank::{
    DEFAULT_EDIT_MODE, TankContents, TankKind as TankContentsKind, redstone_level,
};
use mekanism_inventory::slot::ContainerEditMode;
use mekanism_inventory::slot::OutputInventorySlot;
use mekanism_inventory::slot::resource::HybridInventorySlot;
use mekanism_multiblock::cache::{BaseMultiblockCache, MultiblockCache};
use mekanism_multiblock::data::{MultiblockBase, MultiblockData, SharedData};
use mekanism_multiblock::manager::MultiblockKind;
use mekanism_multiblock::validator::{
    CasingType, CuboidRules, CuboidStructureValidator, StructureValidator,
};
use mekanism_multiblock::world::MultiblockType;
use mod_api::{Compound, Host, JavaString, ServerHost, Tag, TransactionContext};
use std::any::Any;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

/// `general.dynamic_tank.mBPerTank`'s default, for a caller that builds a tank outside the config.
pub const DEFAULT_FLUID_PER_TANK: i64 = 16_000 * 1_000;

/// `TankMultiblockData`'s own fields on top of the framework's.
pub struct TankMultiblockData {
    base: MultiblockBase,
    form: FormState,
    save: SaveListener,
    /// The stored substance, capacity, edit mode and gauge scale (E21's `TankContents`).
    pub contents: TankContents,
    /// The capacity the tanks read, kept in step with [`TankContents::capacity`].
    capacity: Arc<AtomicI64>,
    /// The fluid and chemical tanks this tank picks between (`mergedTank`).
    pub merged_tank: Arc<MergedTank>,
    /// The fluid tank, as the multiblock exposes it (`mergedTank.getFluidTank()`).
    fluid: Arc<dyn FluidTank>,
    /// The chemical tank, as the multiblock exposes it (`mergedTank.getChemicalTank()`).
    chemical: Arc<dyn ChemicalTank>,
    /// The container slot (`inputSlot`).
    pub input_slot: Arc<HybridInventorySlot>,
    /// The slot a drained container goes to (`outputSlot`).
    pub output_slot: Arc<OutputInventorySlot>,
    /// The comparator level the last tick computed (`getMultiblockRedstoneLevel`).
    redstone: i32,
    /// The edit mode a restored cache handed over (see [`Pending`]).
    pending_edit_mode: Pending<ContainerEditMode>,
    /// The server game tick that last ran [`Self::tick_server`], so multiple casings run once.
    last_host_tick: Option<i64>,
}

impl TankMultiblockData {
    /// A tank with no structure yet (`new TankMultiblockData(tile)`).
    ///
    /// `fluid_per_tank` is `general.dynamic_tank.mBPerTank`; the capacity is 0 until the tank forms.
    pub fn new(fluid_per_tank: i64) -> Self {
        let form = FormState::new();
        let save = SaveListener::new();
        let capacity = Arc::new(AtomicI64::new(0));
        let fluid_capacity = Arc::clone(&capacity);
        let fluid = VariableCapacityFluidTank::create_for_multiblock(
            form.handle(),
            move || fluid_capacity.load(Ordering::Relaxed),
            |_, _| true,
            Some(save.handle()),
        );
        let chemical_capacity = Arc::clone(&capacity);
        let chemical = VariableCapacityChemicalTank::create_for_multiblock(
            form.handle(),
            move || chemical_capacity.load(Ordering::Relaxed),
            |_, _| true,
            Some(save.handle()),
        );
        let merged_tank = MergedTank::create(Arc::new(fluid), Arc::new(chemical));
        let input_slot =
            HybridInventorySlot::input(Arc::clone(&merged_tank), Some(save.handle()), 146, 21);
        let output_slot = OutputInventorySlot::at(Some(save.handle()), 146, 51);
        let fluid: Arc<dyn FluidTank> = Arc::clone(merged_tank.fluid_tank()) as Arc<dyn FluidTank>;
        let chemical: Arc<dyn ChemicalTank> =
            Arc::clone(merged_tank.chemical_tank()) as Arc<dyn ChemicalTank>;
        let mut base = MultiblockBase::new();
        base.fluid_tanks.push(Arc::clone(&fluid));
        base.chemical_tanks.push(Arc::clone(&chemical));
        base.inventory_slots
            .push(Arc::clone(input_slot.handler().base()) as Arc<dyn InventorySlot>);
        base.inventory_slots
            .push(Arc::clone(output_slot.base()) as Arc<dyn InventorySlot>);
        Self {
            base,
            form,
            save,
            contents: TankContents::new(fluid_per_tank),
            capacity,
            merged_tank,
            fluid,
            chemical,
            input_slot,
            output_slot,
            redstone: 0,
            pending_edit_mode: Pending::new(),
            last_host_tick: None,
        }
    }

    /// A tank whose capacity is the configured per-block amount.
    pub fn with_config() -> Self {
        Self::new(MekanismConfig::general().dynamic_tank_fluid_per_tank.get())
    }

    /// The tank's capacity in millibuckets (`getTankCapacity`).
    pub fn tank_capacity(&self) -> i64 {
        self.contents.capacity()
    }

    /// Sets the structure's volume, which recomputes the capacity (`setVolume`).
    pub fn set_volume(&mut self, volume: i32) {
        if self.contents.set_volume(volume) {
            self.capacity
                .store(self.contents.capacity(), Ordering::Relaxed);
        }
    }

    /// The container edit mode (`getContainerEditMode`).
    pub const fn edit_mode(&self) -> ContainerEditMode {
        self.contents.edit_mode()
    }

    /// Sets the container edit mode (`setContainerEditMode`), marking the tank for save.
    pub fn set_edit_mode(&mut self, mode: ContainerEditMode) {
        if self.contents.set_edit_mode(mode) {
            self.input_slot.handler().reset_last_transfer_direction();
            self.save.on_contents_changed();
        }
    }

    /// The next container edit mode (`incrementContainerEditMode`).
    pub fn increment_edit_mode(&mut self) {
        self.set_edit_mode(mekanism_content::tank::next_edit_mode(self.edit_mode()));
    }

    /// The previous container edit mode (`decrementContainerEditMode`).
    pub fn decrement_edit_mode(&mut self) {
        self.set_edit_mode(mekanism_content::tank::previous_edit_mode(self.edit_mode()));
    }

    /// Whether the tank holds nothing (`isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.merged_tank.current_type() == CurrentType::Empty
    }

    /// What the tank currently holds, as E21's `TankKind`.
    pub fn contents_kind(&self) -> TankContentsKind {
        TankContentsKind::of(
            self.merged_tank.fluid_tank().amount_as_long() == 0,
            self.merged_tank.chemical_tank().amount_as_long() == 0,
        )
    }

    /// The fluid tank (`getFluidTank`).
    pub fn fluid_tank(&self) -> &Arc<dyn FluidTank> {
        &self.fluid
    }

    /// The chemical tank (`getChemicalTank`).
    pub fn chemical_tank(&self) -> &Arc<dyn ChemicalTank> {
        &self.chemical
    }

    /// The amount the tank holds (`getStoredAmount`).
    pub fn stored_amount(&self) -> i64 {
        match self.merged_tank.current_type() {
            CurrentType::Empty => 0,
            CurrentType::Fluid => self.merged_tank.fluid_tank().amount_as_long(),
            CurrentType::Chemical => self.merged_tank.chemical_tank().amount_as_long(),
        }
    }

    /// The fill ratio (`getFilledPercentage`), out of the capacity.
    pub fn filled_percentage(&self) -> f64 {
        self.contents.filled_percentage(self.stored_amount())
    }

    /// Keeps the tanks' formed gate aligned with `base.is_formed()`.
    pub fn sync_form(&self) {
        self.form.sync(self.base.is_formed());
    }

    /// Claims host-side ticking for game tick `now`, returning `false` if another casing already
    /// ticked this structure on the same tick.
    pub fn claim_host_tick(&mut self, now: i64) -> bool {
        if self.last_host_tick == Some(now) {
            return false;
        }
        self.last_host_tick = Some(now);
        true
    }

    /// One tick of the tank's contents, from the tile that has the host
    /// (`TankMultiblockData.tick`'s slot and scale half).
    ///
    /// Returns whether the gauge scale moved enough to need an update packet.
    pub fn tick_contents(&mut self, host: &mut dyn ServerHost) -> bool {
        self.form.sync(self.base.is_formed());
        self.take_pending_edit_mode();
        // TankMultiblockData.tick cares about the resulting gauge scale, not the changed flag.
        self.input_slot
            .handle_tank(host, self.output_slot.base(), self.contents.edit_mode());
        let kind = self.contents_kind();
        let (stored, capacity, empty) = match kind {
            TankContentsKind::Empty => (0, self.contents.capacity(), true),
            TankContentsKind::Fluid => {
                let tank = self.merged_tank.fluid_tank();
                let resource = tank.resource();
                (
                    tank.amount_as_long(),
                    tank.capacity_as_long(host, resource.as_ref()),
                    tank.is_empty(),
                )
            }
            TankContentsKind::Chemical => {
                let tank = self.merged_tank.chemical_tank();
                let resource = tank.resource();
                (
                    tank.amount_as_long(),
                    tank.capacity_as_long(host, resource.as_ref()),
                    tank.is_empty(),
                )
            }
        };
        self.redstone = redstone_level(
            host,
            kind,
            &**self.merged_tank.fluid_tank(),
            &**self.merged_tank.chemical_tank(),
        );
        if self.save.is_dirty() {
            self.save.reset();
            self.base.mark_for_save();
        }
        self.contents.update_scale(kind, stored, capacity, empty)
    }

    /// Runs [`Self::tick_contents`] and returns `(needs_packet, comparator_valves)` when the
    /// comparator level changed (`MultiblockData.markDirtyComparator`).
    pub fn tick_server(&mut self, host: &mut dyn ServerHost) -> (bool, Vec<mod_api::BlockPos>) {
        let needs_packet = self.tick_contents(host);
        let comparator_valves = self
            .base
            .mark_dirty_comparator(self.redstone)
            .unwrap_or_default();
        (needs_packet, comparator_valves)
    }

    /// The tank's tracked menu values (`TankMultiblockData.java:51-55`, `MultiblockData.java:67-83`).
    ///
    /// Data slots (`13` words):
    /// - `0..8`: `CasingMenuValues::new(&self.base)` (`volume`, `min_pos[3]`, `max_pos[3]`, `formed`)
    /// - `8..10`: `merged_tank.fluid_tank().amount_as_long()` (`i64`, high word first)
    /// - `10..12`: `merged_tank.chemical_tank().amount_as_long()` (`i64`, high word first)
    /// - `12`: `edit_mode` ordinal (`IFluidContainerManager.ContainerEditMode`: `0 = BOTH, 1 = FILL, 2 = EMPTY`)
    ///
    /// Tank type payloads (`2`): `[fluid_id, chemical_id]`, finished after dropping the structure lock.
    pub fn menu_readout(&self) -> TankMenuReadout {
        let mut values = mekanism_multiblock::tiles::CasingMenuValues::new(&self.base);
        values.push(self.merged_tank.fluid_tank().amount_as_long());
        values.push(self.merged_tank.chemical_tank().amount_as_long());
        let mode_ordinal = match self.edit_mode() {
            ContainerEditMode::Both => 0,
            ContainerEditMode::Fill => 1,
            ContainerEditMode::Empty => 2,
        };
        values.data.push(mode_ordinal);
        TankMenuReadout {
            values,
            fluid: self.merged_tank.fluid_tank().resource(),
            chemical: self
                .merged_tank
                .chemical_tank()
                .resource()
                .map(|r| r.id().clone()),
        }
    }

    /// Whether the tank is dirty, so its cache must be synced (`isDirty`).
    pub fn is_dirty(&self) -> bool {
        self.save.is_dirty()
    }

    /// Clears the dirty flag.
    pub fn reset_dirty(&self) {
        self.save.reset();
    }

    /// Writes the tank's half of the update tag (`writeUpdateTag`), which the framework's
    /// [`MultiblockData::write_update_tag`] cannot: the merged tank's contents need a host.
    pub fn write_contents_update_tag(&self, host: &dyn Host, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::SCALE),
            Tag::Float(self.contents.prev_scale().to_bits()),
        );
        self.merged_tank.add_to_update_tag(host, tag);
    }

    /// Takes the edit mode a restored cache handed over (`TankCache.apply`).
    pub fn take_pending_edit_mode(&mut self) {
        if let Some(mode) = self.pending_edit_mode.take() {
            self.set_edit_mode(mode);
        }
    }

    /// Reads the tank's half of the update tag (`readUpdateTag`).
    pub fn read_contents_update_tag(&mut self, host: &dyn Host, tag: &Compound) {
        self.contents.read_update_tag(tag);
        self.merged_tank.read_from_update_tag(host, tag);
    }
}

impl MultiblockData for TankMultiblockData {
    fn base(&self) -> &MultiblockBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MultiblockBase {
        &mut self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    /// The framework's tick: the valves and the formed flag. The contents tick from the tile,
    /// which has the host ([`TankMultiblockData::tick_contents`]).
    fn tick(&mut self) -> bool {
        self.form.sync(self.base.is_formed());
        if let Some(mode) = self.pending_edit_mode.take() {
            self.set_edit_mode(mode);
        }
        if self.save.is_dirty() {
            self.save.reset();
            self.base.mark_for_save();
        }
        self.base_mut().valves.tick()
    }

    /// `onCreated`: the capacity follows the volume the formation walk found.
    ///
    /// Java gets this from `setShape` calling the overridden `setVolume`; the port's
    /// `MultiblockBase::set_shape` writes the volume field directly, so the tank recomputes here.
    fn on_created(&mut self) {
        self.set_volume(self.base.volume());
        self.take_pending_edit_mode();
        self.form.set(true);
    }

    /// `getMultiblockRedstoneLevel`: the fill of whichever tank holds the contents.
    fn redstone_level(&self) -> i32 {
        self.redstone
    }

    fn write_update_tag(&self, tag: &mut Compound) {
        self.base.write_update_tag(tag);
    }

    /// `readUpdateTag`: the framework's half, then the volume the capacity follows.
    fn read_update_tag(&mut self, tag: &Compound) {
        self.base.read_update_tag(tag);
        let volume = self.base.volume();
        self.set_volume(volume);
        self.form.sync(self.base.is_formed());
    }
}

/// The dynamic tank's menu readout before resolving the fluid registry id (`TankMultiblockData.java:51-55`).
pub struct TankMenuReadout {
    values: mekanism_multiblock::tiles::CasingMenuValues,
    fluid: Option<mod_api::FluidResource>,
    chemical: Option<mod_api::Identifier>,
}

impl TankMenuReadout {
    /// Resolves the fluid identifier against `host` after the multiblock lock is released.
    pub fn finish(mut self, host: &dyn Host) -> mekanism_multiblock::tiles::CasingMenuValues {
        self.values.tank_types.push(
            self.fluid
                .as_ref()
                .and_then(|fluid| fluid_name(host, fluid)),
        );
        self.values.tank_types.push(self.chemical);
        self.values
    }
}

fn fluid_name(host: &dyn Host, resource: &mod_api::FluidResource) -> Option<mod_api::Identifier> {
    match resource.fluid() {
        mod_api::FluidIdentity::Resolved(key) => mod_api::Identifier::parse(key.id(host)?)
            .inspect_err(|error| log::error!("Invalid fluid registry identifier: {error:?}"))
            .ok(),
        mod_api::FluidIdentity::Unresolved(unresolved) => Some(unresolved.id().clone()),
        _ => None,
    }
}

/// The tank's saved contents and edit mode (`TankCache`).
pub struct TankCache {
    base: BaseMultiblockCache,
    edit_mode: ContainerEditMode,
}

impl Default for TankCache {
    fn default() -> Self {
        Self::new()
    }
}

impl TankCache {
    /// An empty cache with the default edit mode.
    pub fn new() -> Self {
        Self {
            base: BaseMultiblockCache::with_default_prefabs(),
            edit_mode: DEFAULT_EDIT_MODE,
        }
    }

    /// The edit mode the cache carries (`TankCache`'s field).
    pub const fn edit_mode(&self) -> ContainerEditMode {
        self.edit_mode
    }

    /// The cache's containers.
    pub const fn contents(&self) -> &BaseMultiblockCache {
        &self.base
    }
}

use mekanism_multiblock::cache::CacheResult;

impl MultiblockCache for TankCache {
    fn apply(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        self.base.apply_to(data, host, tx)?;
        // `cache.apply` hands the edit mode to the multiblock's own pending slot, which its next
        // tick takes; a slot on the cache would never be read.
        if let Some(tank) = data.as_any().downcast_ref::<TankMultiblockData>() {
            tank.pending_edit_mode.set(self.edit_mode);
        }
        Ok(())
    }

    fn sync(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        self.base.sync_from(data, host, tx)?;
        if let Some(tank) = data.as_any().downcast_ref::<TankMultiblockData>() {
            self.edit_mode = tank.edit_mode();
        }
        Ok(())
    }

    fn merge(
        &mut self,
        other: &dyn MultiblockCache,
        reject: &mut mekanism_multiblock::cache::RejectContents,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        if let Some(other) = other.as_any().downcast_ref::<TankCache>() {
            self.base.merge_from(&other.base, reject, host, tx)?;
            self.edit_mode = other.edit_mode;
        }
        Ok(())
    }

    fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) -> CacheResult {
        self.base.load_tag(host, tag)?;
        let mut contents = TankContents::new(0);
        contents.load(tag);
        self.edit_mode = contents.edit_mode();
        Ok(())
    }

    fn save(&self, host: &mut dyn ServerHost) -> CacheResult<Compound> {
        let mut tag = self.base.save_tag(host)?;
        // `TankCache.save` writes the edit mode under `edit_mode`, as `ContainerEditMode.CODEC`
        // does; the cache's own value is the authority, so it goes into a bare `TankContents`.
        let mut contents = TankContents::new(0);
        contents.set_edit_mode(self.edit_mode);
        contents.save(&mut tag);
        Ok(tag)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The dynamic tank's casing and valve blocks (`TankValidator`).
#[derive(Clone, Copy, Debug)]
pub struct TankRules {
    blocks: MultiblockBlocks,
}

impl TankRules {
    /// Rules over the mod's block table.
    pub const fn new(blocks: MultiblockBlocks) -> Self {
        Self { blocks }
    }
}

impl CuboidRules for TankRules {
    fn casing_type(&self, state: mod_api::BlockState) -> CasingType {
        match self.blocks.block_of(state) {
            Some(MultiblockBlock::Tank) => CasingType::Frame,
            Some(MultiblockBlock::TankValve) => CasingType::Valve,
            _ => CasingType::Invalid,
        }
    }
}

/// `MekanismMultiblocks.TANK`'s three factories.
pub struct TankKind {
    blocks: MultiblockBlocks,
}

impl TankKind {
    /// The type's factories over `blocks`.
    pub const fn new(blocks: MultiblockBlocks) -> Self {
        Self { blocks }
    }
}

impl MultiblockKind for TankKind {
    fn multiblock_type(&self) -> MultiblockType {
        crate::MekanismMultiblocks::TANK
    }

    fn create_data(&self) -> SharedData {
        mekanism_multiblock::data::shared(TankMultiblockData::with_config())
    }

    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        Arc::new(Mutex::new(TankCache::new()))
    }

    fn create_validator(&self) -> Box<dyn StructureValidator> {
        Box::new(CuboidStructureValidator::new(TankRules::new(self.blocks)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::AutomationType;
    use mod_api::HostTransaction;
    use mod_api::prelude::BlockStatesHost;
    use mod_api::testing::{FakeHost, with_recipe_types};

    #[test]
    fn tank_on_created_sizes_capacity_enables_form_and_builds_java_menu_readout() {
        with_recipe_types(&[], || {
            // `TankMultiblockData.java:51-55,147-152`, `GeneralConfig.java:165`:
            // 3×3×3 cuboid -> volume 27 -> capacity 27 * 16_000_000 = 432_000_000 mB.
            let mut host = FakeHost::new();
            host.registries.resolve_fluids(["minecraft:water"]).unwrap();
            let water_key = host.fluid_key("minecraft:water").unwrap();
            let water = mod_api::FluidResource::of(&mod_api::FluidStack::new(water_key, 1));

            let mut tank = TankMultiblockData::new(DEFAULT_FLUID_PER_TANK);
            assert!(tank.base_mut().set_shape(Some(
                mekanism_helpers::math::voxel::VoxelCuboid::from_dimensions(3, 3, 3)
            )));
            tank.base_mut().set_formed_force(true);
            tank.on_created();
            assert_eq!(tank.tank_capacity(), 27 * 16_000_000);

            // Because `on_created` synced `form`, external insertion works immediately before `tick`.
            let inserted = host
                .transaction(|host, tx| -> Result<i32, ()> {
                    Ok(tank
                        .fluid_tank()
                        .insert(&water, 12_500, host, tx, AutomationType::External)
                        .unwrap())
                })
                .unwrap();
            assert_eq!(inserted, 12_500);

            tank.increment_edit_mode(); // Both (0) -> Fill (1)
            let values = tank.menu_readout().finish(&host);
            assert_eq!(values.data.len(), 13);
            assert_eq!(values.data[0], 27);
            assert_eq!(values.data[7], 1);
            assert_eq!(values.data[8], 0);
            assert_eq!(values.data[9], 12_500);
            assert_eq!(values.data[10], 0);
            assert_eq!(values.data[11], 0);
            assert_eq!(values.data[12], 1);
            assert_eq!(
                values.tank_types,
                vec![
                    Some(mod_api::Identifier::parse("minecraft:water").unwrap()),
                    None,
                ]
            );
        });
    }
}
