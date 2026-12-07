// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The thermal evaporation plant (`common/content/evaporation`).
//!
//! A plant is a tower: a 4×N×4 cuboid (N from 3 to 18) of evaporation blocks, with its controller
//! in a wall. It boils water into the brine the electrolytic separator wants, and a heated coolant
//! can drive it, but its primary heat is the sun: up to four solar panels on the tower's top raise
//! the temperature, and the height of the tower is the multiplier.
//!
//! # The numbers
//!
//! From `EvaporationMultiblockData` and `GeneralConfig`:
//!
//! - `MAX_HEIGHT` = 18, `MAX_MULTIPLIER_TEMP` = 3 000 K;
//! - `simulateEnvironment`: the solar panels add
//!   `activeSolars · evaporationSolarMultiplier · heatCapacity` (0.2 by default); then the plant
//!   loses `evaporationHeatDissipation · sqrt(|T - ambient|)` per tick of its capacity (0.02 by
//!   default), or snaps to the ambient when the two are within 0.001 K;
//! - the temperature multiplier is `(min(MAX_MULTIPLIER_TEMP, T) - AMBIENT_TEMP) ·
//!   evaporationTempMultiplier · (height / MAX_HEIGHT)` (0.4 by default): 1.0 at 3000 K in an
//!   18-high tower;
//! - the recipe runs one operation every `ceil(1 / multiplier)` ticks under 1.0, or `multiplier`
//!   operations a tick above it, and `lastGain` reports the per-tick yield;
//! - the input tank holds `(volume / 4) · evaporationFluidPerTank` (64 000 mB per layer) and the
//!   output tank `evaporationOutputTankCapacity` (10 000 mB).
//!
//! # What is where
//!
//! | Mekanism | Here |
//! |---|---|
//! | `EvaporationMultiblockData` | [`EvaporationMultiblockData`] |
//! | `EvaporationValidator` | [`EvaporationRules`] |
//! | `EvaporationCache` | [`EvaporationCache`] |
//! | `MekanismMultiblocks.EVAPORATION`'s factories | [`EvaporationKind`] |

use crate::blocks::{MultiblockBlock, MultiblockBlocks};
use crate::contents::{FormState, Pending, SaveListener};
use mekanism_api::fluid::FluidResourceCodec;
use mekanism_api::fluid::FluidTank;
use mekanism_api::heat::{AMBIENT_TEMP, HeatCapacitor, HeatHandler};
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::{ResourceContainer, ResourceTagCodec};
use mekanism_api::serialization_constants;
use mekanism_api::{AutomationType, ContentsListener, EvaporationSolar, MekanismLang};
use mekanism_config::MekanismConfig;
use mekanism_containers::fluid::VariableCapacityFluidTank;
use mekanism_containers::heat::VariableHeatCapacitor;
use mekanism_helpers::math::voxel::{CuboidSide, VoxelCuboid, WallRelative};
use mekanism_inventory::slot::OutputInventorySlot;
use mekanism_inventory::slot::resource::FluidInventorySlot;
use mekanism_multiblock::cache::{
    BaseMultiblockCache, CacheResult, MultiblockCache, RejectContents,
};
use mekanism_multiblock::data::{MultiblockBase, MultiblockData, SharedData};
use mekanism_multiblock::formation::{FormationContext, FormationResult};
use mekanism_multiblock::manager::MultiblockKind;
use mekanism_multiblock::validator::{
    CasingType, CuboidRules, CuboidStructureValidator, StructureHelper, StructureRequirement,
    StructureValidator, default_structure_requirement,
};
use mekanism_multiblock::world::{MultiblockType, StructureWorld};
use mekanism_util::mekanism::{get_scale_of_resource, redstone_level_from_contents, scale_changed};
use mod_api::{
    BlockPos, Compound, Host, HostTransaction, JavaString, ServerHost, Tag, TransactionContext,
};
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

/// `EvaporationMultiblockData.MAX_HEIGHT`: the tallest a plant may be.
pub const MAX_HEIGHT: i32 = 18;

/// `EvaporationMultiblockData.MAX_MULTIPLIER_TEMP`: the temperature the multiplier stops growing at.
pub const MAX_MULTIPLIER_TEMP: f64 = 3_000.0;

/// `EvaporationValidator`'s smallest cuboid: `new VoxelCuboid(4, 3, 4)`.
pub const MIN_CUBOID: (i32, i32, i32) = (4, 3, 4);

/// `EvaporationValidator.precheck`'s tolerance: eight missing blocks over the five sides it reads.
pub const PRECHECK_TOLERANCE: i32 = 8;

/// `simulateEnvironment`: the heat the plant gains from the sun and loses to the air, in joules.
///
/// Returns the loss (Java's `lastEnvironmentLoss`), in Kelvin, which is what the computer reads.
pub fn simulate_environment(
    heat_capacity: f64,
    heat: f64,
    ambient: f64,
    active_solars: i32,
) -> (f64, f64) {
    let general = MekanismConfig::general();
    // `getTemperature()` is the capacitor's `heat / heatCapacity`, absolute Kelvin.
    let temperature = heat / heat_capacity;
    let solar =
        f64::from(active_solars) * general.evaporation_solar_multiplier.get() * heat_capacity;
    let difference = (temperature - ambient).abs();
    if difference < 0.001 {
        // Snap to the ambient: `biomeAmbientTemp * heatCapacity - heat`.
        let transfer = ambient * heat_capacity - heat;
        return (solar + transfer, 0.0);
    }
    let mut incr = general.evaporation_heat_dissipation.get() * difference.sqrt();
    if temperature > ambient {
        incr = -incr;
    }
    let transfer = heat_capacity * incr;
    let loss = if incr < 0.0 { -incr } else { 0.0 };
    (solar + transfer, loss)
}

/// `tick`'s temperature multiplier (`tempMultiplier`).
pub fn temperature_multiplier(temperature: f64, height: i32) -> f64 {
    (temperature.min(MAX_MULTIPLIER_TEMP) - AMBIENT_TEMP)
        * MekanismConfig::general().evaporation_temp_multiplier.get()
        * (f64::from(height) / f64::from(MAX_HEIGHT))
}

/// The ticks one operation takes at `multiplier` (`setRequiredTicks`).
pub fn required_ticks(multiplier: f64) -> i32 {
    if multiplier > 0.0 && multiplier < 1.0 {
        (1.0 / multiplier).ceil() as i32
    } else {
        1
    }
}

/// How many operations a tick runs at `multiplier` (`setBaselineMaxOperations`).
pub fn baseline_max_operations(multiplier: f64) -> i32 {
    if multiplier > 0.0 && multiplier < 1.0 {
        1
    } else {
        multiplier as i32
    }
}

/// What `lastGain` reports at `multiplier` (`setActive`): the millibuckets a tick yields.
pub fn last_gain(multiplier: f64) -> f64 {
    if multiplier > 0.0 && multiplier < 1.0 {
        1.0 / (1.0 / multiplier).ceil()
    } else {
        multiplier
    }
}

/// The input tank's capacity for a structure of `volume` blocks
/// (`setVolume`: `(volume / 4) · evaporationFluidPerTank`).
pub fn input_capacity(volume: i32) -> i64 {
    i64::from(volume / 4) * MekanismConfig::general().evaporation_fluid_per_tank.get()
}

/// The four corners the plant reads solar panels at (`updateSolars`): the top layer's corners,
/// three blocks in along each axis, in Java's order.
pub fn solar_corners(max_pos: BlockPos) -> [BlockPos; 4] {
    [
        max_pos,
        BlockPos::new(max_pos.x - 3, max_pos.y, max_pos.z),
        BlockPos::new(max_pos.x, max_pos.y, max_pos.z - 3),
        BlockPos::new(max_pos.x - 3, max_pos.y, max_pos.z - 3),
    ]
}

/// One matched `mekanism:evaporating` recipe (`FluidToFluidRecipe`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvaporationRecipeMatch {
    /// Recipe identifier (`RecipeHolder.id()`), stored in [`EvaporationMultiblockData::recipes_used`].
    pub id: String,
    /// Input millibuckets consumed per operation (`SizedFluidIngredient.amount()`).
    pub input_amount: i32,
    /// Output fluid produced per operation.
    pub output: mod_api::FluidResource,
    /// Output millibuckets produced per operation.
    pub output_amount: i32,
}

/// Recipe lookup for the thermal evaporation plant (`FluidRecipeLookupHandler` for
/// `MekanismRecipeType.EVAPORATING`).
pub trait EvaporationRecipes: Send + Sync {
    /// Whether any evaporating recipe accepts `fluid` regardless of amount
    /// (`AbstractInputRecipeCache.containsInput`).
    fn contains_input(&self, host: &dyn Host, fluid: &mod_api::FluidResource) -> bool;

    /// The first evaporating recipe matching `fluid` by type (`findTypeBasedRecipe`), regardless
    /// of stored volume so `NOT_ENOUGH_INPUT` can be reported.
    fn find_for_fluid(
        &self,
        host: &dyn Host,
        fluid: &mod_api::FluidResource,
    ) -> Option<EvaporationRecipeMatch>;
}

struct AcceptAllEvaporationRecipes;

impl EvaporationRecipes for AcceptAllEvaporationRecipes {
    fn contains_input(&self, _host: &dyn Host, _fluid: &mod_api::FluidResource) -> bool {
        true
    }

    fn find_for_fluid(
        &self,
        _host: &dyn Host,
        _fluid: &mod_api::FluidResource,
    ) -> Option<EvaporationRecipeMatch> {
        None
    }
}

/// The plant's own fields on top of the framework's.
pub struct EvaporationMultiblockData {
    base: MultiblockBase,
    form: FormState,
    save: SaveListener,
    recipes: Arc<dyn EvaporationRecipes>,
    /// The water in (`inputTank`).
    pub input_tank: Arc<VariableCapacityFluidTank>,
    /// The brine out (`outputTank`).
    pub output_tank: Arc<VariableCapacityFluidTank>,
    /// The plant's heat (`heatCapacitor`).
    pub heat_capacitor: Arc<VariableHeatCapacitor>,
    /// Input-side container fill slot (`inputInputSlot`, index 0).
    pub input_input_slot: Arc<FluidInventorySlot>,
    /// Input-side emptied container output slot (`outputInputSlot`, index 1).
    pub output_input_slot: Arc<OutputInventorySlot>,
    /// Output-side container drain slot (`inputOutputSlot`, index 2).
    pub input_output_slot: Arc<FluidInventorySlot>,
    /// Output-side filled container output slot (`outputOutputSlot`, index 3).
    pub output_output_slot: Arc<OutputInventorySlot>,
    /// The ambient temperature the structure averages to (`biomeAmbientTemp`).
    pub ambient: f64,
    /// The temperature multiplier (`tempMultiplier`).
    pub temp_multiplier: f64,
    /// The millibuckets a tick produced last tick (`lastGain`).
    pub last_gain: f64,
    /// The heat lost to the air last tick (`lastEnvironmentLoss`).
    pub last_environment_loss: f64,
    /// The input gauge scale (`prevScale`).
    pub prev_scale: f32,
    /// Tracked recipe errors (`EvaporationMultiblockData.java:82-86,117`):
    /// `[NOT_ENOUGH_INPUT, NOT_ENOUGH_OUTPUT_SPACE, INPUT_DOESNT_PRODUCE_OUTPUT]`.
    pub tracked_errors: [bool; 3],
    /// Fractional-rate operating ticks accumulator (`CachedRecipe.operatingTicks`).
    operating_ticks: i32,
    /// The input tank's capacity (`inputTankCapacity`).
    input_capacity: Arc<AtomicI64>,
    /// The solar panels' capability caches (`cachedSolar`), by corner index.
    pub solars: [Option<mod_api::BlockCapabilityCache<dyn EvaporationSolar>>; 4],
    /// Whether `updateSolars` and `calculateAverageAmbientTemperature` ran after formation.
    solars_initialized: bool,
    /// The recipes this plant has used, for the cache (`getRecipesUsed`).
    pub recipes_used: BTreeMap<String, i32>,
    /// The recipes a restored cache handed over (`usedRecipesLoaded`).
    pending_recipes: Pending<BTreeMap<String, i32>>,
    /// The temperature the last tick saw.
    temperature: f64,
    /// The comparator level computed from `inputTank` (`getMultiblockRedstoneLevel`).
    redstone: i32,
    /// The server game tick that last ran host-side ticking.
    last_host_tick: Option<i64>,
}

impl EvaporationMultiblockData {
    /// A plant with no structure yet (`new EvaporationMultiblockData(tile)`), accepting any fluid
    /// when no recipe table is supplied.
    pub fn new(ambient: f64) -> Self {
        Self::with_recipes(ambient, Arc::new(AcceptAllEvaporationRecipes))
    }

    /// A plant with no structure yet backed by `recipes` for `inputTank` validation and conversion.
    pub fn with_recipes(ambient: f64, recipes: Arc<dyn EvaporationRecipes>) -> Self {
        let form = FormState::new();
        let save = SaveListener::new();
        let capacity = Arc::new(AtomicI64::new(0));
        let input_cap = Arc::clone(&capacity);
        let validator_recipes = Arc::clone(&recipes);
        let input_tank = Arc::new(VariableCapacityFluidTank::input_for_multiblock(
            form.handle(),
            move || input_cap.load(Ordering::Relaxed),
            move |host, fluid| validator_recipes.contains_input(host, fluid),
            Some(save.handle()),
        ));
        let output_tank = Arc::new(VariableCapacityFluidTank::output_for_multiblock(
            form.handle(),
            || {
                MekanismConfig::general()
                    .evaporation_output_tank_capacity
                    .get()
            },
            |_, _| true,
            Some(save.handle()),
        ));
        // `VariableHeatCapacitor.create(evaporationHeatCapacity * 3, ambient, this)`; the capacity
        // grows to one per block of height when the plant forms (`onCreated`).
        let heat_capacitor = Arc::new(
            VariableHeatCapacitor::create(
                MekanismConfig::general().evaporation_heat_capacity.get() * 3.0,
                None,
                None,
            )
            .expect("the evaporation heat capacity is valid"),
        );
        // `EvaporationMultiblockData.java:145-150`: four container slots in declaration order.
        let input_input_slot = FluidInventorySlot::fill(
            Arc::clone(&input_tank) as Arc<dyn FluidTank>,
            Some(save.handle()),
            28,
            20,
        );
        let output_input_slot = OutputInventorySlot::at(Some(save.handle()), 28, 51);
        let input_output_slot = FluidInventorySlot::drain(
            Arc::clone(&output_tank) as Arc<dyn FluidTank>,
            Some(save.handle()),
            152,
            20,
        );
        let output_output_slot = OutputInventorySlot::at(Some(save.handle()), 152, 51);
        let mut base = MultiblockBase::new();
        base.fluid_tanks
            .push(Arc::clone(&input_tank) as Arc<dyn FluidTank>);
        base.fluid_tanks
            .push(Arc::clone(&output_tank) as Arc<dyn FluidTank>);
        base.inventory_slots
            .push(Arc::clone(input_input_slot.handler().base()) as Arc<dyn InventorySlot>);
        base.inventory_slots
            .push(Arc::clone(output_input_slot.base()) as Arc<dyn InventorySlot>);
        base.inventory_slots
            .push(Arc::clone(input_output_slot.handler().base()) as Arc<dyn InventorySlot>);
        base.inventory_slots
            .push(Arc::clone(output_output_slot.base()) as Arc<dyn InventorySlot>);
        base.heat_capacitor = Some(Arc::clone(&heat_capacitor) as Arc<dyn HeatCapacitor>);
        Self {
            base,
            form,
            save,
            recipes,
            input_tank,
            output_tank,
            heat_capacitor,
            input_input_slot,
            output_input_slot,
            input_output_slot,
            output_output_slot,
            ambient,
            temp_multiplier: 0.0,
            last_gain: 0.0,
            last_environment_loss: 0.0,
            prev_scale: 0.0,
            tracked_errors: [false; 3],
            operating_ticks: 0,
            input_capacity: capacity,
            solars: [None, None, None, None],
            solars_initialized: false,
            recipes_used: BTreeMap::new(),
            pending_recipes: Pending::new(),
            temperature: AMBIENT_TEMP,
            redstone: 0,
            last_host_tick: None,
        }
    }

    /// The plant's temperature (`getTemperature`).
    pub const fn temperature(&self) -> f64 {
        self.temperature
    }

    /// Keeps the tanks' formed gate aligned with `base.is_formed()`.
    pub fn sync_form(&self) {
        self.form.sync(self.base.is_formed());
    }

    /// Claims host-side ticking for game tick `now`, returning `false` if already ticked this tick.
    pub fn claim_host_tick(&mut self, now: i64) -> bool {
        if self.last_host_tick == Some(now) {
            return false;
        }
        self.last_host_tick = Some(now);
        true
    }

    /// Whether solar corner caches and average ambient temperature have been initialized after
    /// formation.
    pub const fn solars_initialized(&self) -> bool {
        self.solars_initialized
    }

    /// Marks solar caches and average ambient temperature initialized (`onCreated`).
    pub fn mark_solars_initialized(&mut self, ambient: f64) {
        self.ambient = ambient;
        self.solars_initialized = true;
    }

    /// Current input tank capacity (`inputTankCapacity`).
    pub fn current_input_capacity(&self) -> i64 {
        self.input_capacity.load(Ordering::Relaxed)
    }

    /// Sets the structure's volume, which sizes the input tank (`setVolume`).
    pub fn set_volume(&mut self, volume: i32) {
        if self.base.volume() == volume {
            return;
        }
        self.base.set_volume(volume);
        self.input_capacity
            .store(input_capacity(volume), Ordering::Relaxed);
    }

    /// One tick of the plant, from the tile that has the host (`EvaporationMultiblockData.tick`).
    ///
    /// The order is Java's (`EvaporationMultiblockData.java:177-197`): the environment, the
    /// temperature multiplier, the two container slots, then the recipe.
    pub fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<bool, mekanism_api::heat::HeatError> {
        self.form.sync(self.base.is_formed());
        if let Some(recipes) = self.pending_recipes.take() {
            self.recipes_used = recipes;
        }
        // The heat capacity is one per block of height (`onCreated`, `EvaporationMultiblockData.java:164`).
        let wanted = MekanismConfig::general().evaporation_heat_capacity.get()
            * f64::from(self.base.height());
        let capacity = self.heat_capacitor.heat_capacity(host);
        if wanted >= 1.0 && (capacity - wanted).abs() > 1.0e-9 {
            self.heat_capacitor
                .update_heat_and_capacity(wanted, host, Some(tx))?;
        }
        let capacity = self.heat_capacitor.heat_capacity(host);
        let heat = self.heat_capacitor.heat(host);
        let active_solars = self.active_solars(host);
        let (transfer, loss) = simulate_environment(capacity, heat, self.ambient, active_solars);
        self.heat_capacitor.handle_heat(host, transfer, tx)?;
        self.last_environment_loss = loss;
        self.temperature = self.heat_capacitor.temperature(host);
        // The multiplier uses the ambient *without* the biome, as Java notes (`:183-185`).
        self.temp_multiplier = temperature_multiplier(self.temperature, self.base.height());
        // Container slots (`EvaporationMultiblockData.java:186-187`).
        self.input_output_slot
            .drain_tank_into_slot(host, self.output_output_slot.base());
        self.input_input_slot
            .fill_tank_from_slot(host, self.output_input_slot.base());
        // Evaporating recipe (`EvaporationMultiblockData.java:190,314-337`, `CachedRecipe.java:251-323`).
        self.process_recipe(host, tx);
        let input_cap = self
            .input_tank
            .capacity_as_long(host, self.input_tank.resource().as_ref());
        self.redstone = redstone_level_from_contents(self.input_tank.amount_as_long(), input_cap);
        if self.save.is_dirty() {
            self.save.reset();
            self.base.mark_for_save();
        }
        let mut needs_packet = false;
        let scale = get_scale_of_resource(self.prev_scale, host, &*self.input_tank);
        if scale_changed(scale, self.prev_scale) {
            self.prev_scale = scale;
            needs_packet = true;
        }
        Ok(needs_packet)
    }

    /// Runs [`Self::tick_server`] and returns `(needs_packet, comparator_valves)` when the
    /// comparator level changed (`MultiblockData.markDirtyComparator`).
    pub fn tick_server_with_comparator(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(bool, Vec<BlockPos>), mekanism_api::heat::HeatError> {
        let needs_packet = self.tick_server(host, tx)?;
        let comparator_valves = self
            .base
            .mark_dirty_comparator(self.redstone)
            .unwrap_or_default();
        Ok((needs_packet, comparator_valves))
    }

    fn process_recipe(&mut self, host: &mut dyn ServerHost, tx: &TransactionContext) {
        let Some(input_fluid) = self.input_tank.resource() else {
            self.tracked_errors = [false; 3];
            self.last_gain = 0.0;
            self.operating_ticks = 0;
            return;
        };
        let Some(recipe) = self.recipes.find_for_fluid(host, &input_fluid) else {
            self.tracked_errors = [false; 3];
            self.last_gain = 0.0;
            self.operating_ticks = 0;
            return;
        };
        if recipe.input_amount <= 0 || recipe.output_amount <= 0 {
            self.tracked_errors = [false, false, true];
            self.last_gain = 0.0;
            return;
        }
        let baseline_ops = baseline_max_operations(self.temp_multiplier);
        if baseline_ops <= 0 {
            self.tracked_errors = [false; 3];
            self.last_gain = 0.0;
            return;
        }
        let mut errors = [false; 3];
        let input_ops = (self.input_tank.amount_as_long() / i64::from(recipe.input_amount))
            .min(i64::from(i32::MAX)) as i32;
        if input_ops == 0 {
            errors[0] = true;
        }
        let output_ops = if !self.output_tank.is_empty()
            && self.output_tank.resource().as_ref() != Some(&recipe.output)
        {
            errors[1] = true;
            0
        } else {
            let needed = self
                .output_tank
                .capacity_as_long(host, Some(&recipe.output))
                .saturating_sub(self.output_tank.amount_as_long());
            let ops = (needed / i64::from(recipe.output_amount)).min(i64::from(i32::MAX)) as i32;
            if ops == 0 {
                errors[1] = true;
            }
            ops
        };
        self.tracked_errors = errors;
        let operations = baseline_ops.min(input_ops).min(output_ops);
        if operations <= 0 {
            self.last_gain = 0.0;
            return;
        }
        let ticks_required = required_ticks(self.temp_multiplier);
        if self.operating_ticks >= ticks_required - 1 {
            let Some(consume) = operations.checked_mul(recipe.input_amount) else {
                self.last_gain = 0.0;
                return;
            };
            let Some(produce) = operations.checked_mul(recipe.output_amount) else {
                self.last_gain = 0.0;
                return;
            };
            let moved = host.transaction(|host, sub| -> Result<bool, ()> {
                let extracted = self
                    .input_tank
                    .extract(&input_fluid, consume, host, sub, AutomationType::Internal)
                    .map_err(|_| ())?;
                if extracted != consume {
                    return Err(());
                }
                let inserted = self
                    .output_tank
                    .insert(&recipe.output, produce, host, sub, AutomationType::Internal)
                    .map_err(|_| ())?;
                if inserted != produce {
                    return Err(());
                }
                Ok(true)
            });
            if matches!(moved, Ok(true)) {
                *self.recipes_used.entry(recipe.id).or_insert(0) += operations;
                self.last_gain = last_gain(self.temp_multiplier);
                if ticks_required > 1 {
                    self.operating_ticks = 0;
                }
                self.save.on_contents_changed();
            } else {
                self.last_gain = 0.0;
            }
        } else {
            let _ = tx;
            self.operating_ticks += 1;
            self.last_gain = last_gain(self.temp_multiplier);
        }
    }

    /// The evaporation plant's tracked menu values (`EvaporationMultiblockData.java:90-118`,
    /// `MultiblockData.java:67-83`).
    ///
    /// Data slots (`23` words):
    /// - `0..8`: `CasingMenuValues::new(&self.base)` (`volume`, `min_pos[3]`, `max_pos[3]`, `formed`)
    /// - `8..10`: `input_tank.amount_as_long()` (`i64`)
    /// - `10..12`: `output_tank.amount_as_long()` (`i64`)
    /// - `12..14`: `heat_capacitor.heat(host)` (`f64`, appended in [`EvaporationMenuReadout::finish`])
    /// - `14..16`: `heat_capacitor.heat_capacity(host)` (`f64`, appended in `finish`)
    /// - `16..18`: `last_gain` (`f64`)
    /// - `18..20`: `last_environment_loss` (`f64`)
    /// - `20..23`: `tracked_errors` (`[NOT_ENOUGH_INPUT, NOT_ENOUGH_OUTPUT_SPACE, INPUT_DOESNT_PRODUCE_OUTPUT]`)
    ///
    /// Tank type payloads (`2`): `[input_fluid_id, output_fluid_id]`.
    pub fn menu_readout(&self) -> EvaporationMenuReadout {
        let mut values = mekanism_multiblock::tiles::CasingMenuValues::new(&self.base);
        values.push(self.input_tank.amount_as_long());
        values.push(self.output_tank.amount_as_long());
        EvaporationMenuReadout {
            values,
            input: self.input_tank.resource(),
            output: self.output_tank.resource(),
            heat: Arc::clone(&self.heat_capacitor),
            last_gain: self.last_gain,
            last_environment_loss: self.last_environment_loss,
            tracked_errors: self.tracked_errors,
        }
    }

    /// How many solar panels can see the sun (`getActiveSolars`).
    pub fn active_solars(&mut self, host: &mut dyn ServerHost) -> i32 {
        let mut count = 0;
        for cache in self.solars.iter_mut().flatten() {
            let Some(solar) = cache.get(host) else {
                continue;
            };
            if solar.can_see_sun(host) {
                count += 1;
            }
        }
        count
    }

    /// Takes the four corner caches the tile built (`updateSolars`).
    pub fn set_solar_caches(
        &mut self,
        caches: [Option<mod_api::BlockCapabilityCache<dyn EvaporationSolar>>; 4],
    ) {
        self.solars = caches;
    }

    /// Writes the plant's half of the update tag (`writeUpdateTag`).
    pub fn write_contents_update_tag(&self, host: &dyn Host, tag: &mut Compound) {
        FluidResourceCodec.store_non_empty(
            host,
            tag,
            serialization_constants::FLUID,
            &self.input_tank.as_stack(),
        );
        tag.insert(
            JavaString::from(serialization_constants::SCALE),
            Tag::Float(self.prev_scale.to_bits()),
        );
    }

    /// Reads the plant's half of the update tag (`readUpdateTag`).
    pub fn read_contents_update_tag(
        &mut self,
        host: &dyn Host,
        tag: &Compound,
    ) -> Result<(), mod_api::InvalidTransactionContext> {
        let input = FluidResourceCodec.read_or_empty(host, tag, serialization_constants::FLUID);
        self.input_tank.set_contents(input, None)?;
        self.prev_scale = match tag.get(&JavaString::from(serialization_constants::SCALE)) {
            Some(Tag::Float(bits)) => f32::from_bits(*bits),
            _ => 0.0,
        };
        Ok(())
    }
}

impl MultiblockData for EvaporationMultiblockData {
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

    fn tick(&mut self) -> bool {
        self.form.sync(self.base.is_formed());
        if let Some(recipes) = self.pending_recipes.take() {
            self.recipes_used = recipes;
        }
        if self.save.is_dirty() {
            self.save.reset();
            self.base.mark_for_save();
        }
        self.base_mut().valves.tick()
    }

    fn on_created(&mut self) {
        self.input_capacity
            .store(input_capacity(self.base.volume()), Ordering::Relaxed);
        if let Some(recipes) = self.pending_recipes.take() {
            self.recipes_used = recipes;
        }
        self.form.set(true);
    }

    fn redstone_level(&self) -> i32 {
        self.redstone
    }

    fn read_update_tag(&mut self, tag: &Compound) {
        self.base.read_update_tag(tag);
        self.input_capacity
            .store(input_capacity(self.base.volume()), Ordering::Relaxed);
        self.form.sync(self.base.is_formed());
    }

    /// `allowsStructuralGuiAccess`: a plant's glass is not a way into its screen, because the
    /// controller is.
    fn allows_structural_gui_access(&self, _pos: BlockPos) -> bool {
        false
    }
}

/// The evaporation plant's menu readout before resolving host-side fluid names and heat
/// (`EvaporationMultiblockData.java:90-118`).
pub struct EvaporationMenuReadout {
    values: mekanism_multiblock::tiles::CasingMenuValues,
    input: Option<mod_api::FluidResource>,
    output: Option<mod_api::FluidResource>,
    heat: Arc<VariableHeatCapacitor>,
    last_gain: f64,
    last_environment_loss: f64,
    tracked_errors: [bool; 3],
}

impl EvaporationMenuReadout {
    /// Finishes the readout against `host` after dropping the multiblock mutex.
    pub fn finish(
        mut self,
        host: &mut dyn ServerHost,
    ) -> mekanism_multiblock::tiles::CasingMenuValues {
        self.values.tank_types.push(
            self.input
                .as_ref()
                .and_then(|fluid| fluid_name(host, fluid)),
        );
        self.values.tank_types.push(
            self.output
                .as_ref()
                .and_then(|fluid| fluid_name(host, fluid)),
        );
        self.values.push_double(self.heat.heat(host));
        self.values.push_double(self.heat.heat_capacity(host));
        self.values.push_double(self.last_gain);
        self.values.push_double(self.last_environment_loss);
        for error in self.tracked_errors {
            self.values.data.push(i32::from(error));
        }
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

/// The plant's casing, valve and controller blocks (`EvaporationValidator`).
#[derive(Debug)]
pub struct EvaporationRules {
    blocks: MultiblockBlocks,
    /// Whether the walk has already found a controller (`foundController`).
    ///
    /// Java's validator is a mutable object per formation; the port's `CuboidRules` methods take
    /// `&self`, so the flag is an atomic — the rules themselves are made fresh per walk
    /// (`MultiblockKind::create_validator`), so it is still one flag per formation.
    found_controller: std::sync::atomic::AtomicBool,
}

impl EvaporationRules {
    /// Rules over the mod's block table.
    pub const fn new(blocks: MultiblockBlocks) -> Self {
        Self {
            blocks,
            found_controller: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

impl CuboidRules for EvaporationRules {
    fn casing_type(&self, state: mod_api::BlockState) -> CasingType {
        match self.blocks.block_of(state) {
            Some(MultiblockBlock::EvaporationBlock) => CasingType::Frame,
            Some(MultiblockBlock::EvaporationValve) => CasingType::Valve,
            Some(MultiblockBlock::EvaporationController) => CasingType::Other,
            _ => CasingType::Invalid,
        }
    }

    /// `MIN_CUBOID`/`MAX_CUBOID`: 4×3×4 to 4×18×4.
    fn min_bounds(&self) -> VoxelCuboid {
        VoxelCuboid::from_dimensions(MIN_CUBOID.0, MIN_CUBOID.1, MIN_CUBOID.2)
    }

    fn max_bounds(&self) -> VoxelCuboid {
        VoxelCuboid::from_dimensions(MIN_CUBOID.0, MAX_HEIGHT, MIN_CUBOID.2)
    }

    /// `precheck`: every side but the top, tolerating eight missing blocks (the top's holes).
    fn precheck(
        &self,
        structure: &mekanism_multiblock::structure::Structure,
    ) -> Option<VoxelCuboid> {
        let sides: BTreeSet<CuboidSide> = CuboidSide::VALUES
            .into_iter()
            .filter(|side| *side != CuboidSide::Top)
            .collect();
        StructureHelper::fetch_cuboid_sides(
            structure,
            self.min_bounds(),
            self.max_bounds(),
            &sides,
            PRECHECK_TOLERANCE,
        )
    }

    /// `getStructureRequirement`: the top layer is open — its corners are ignored, its edges must
    /// be casing and its middle is inner (a hole in the roof, not a wall).
    fn structure_requirement(&self, pos: BlockPos, cuboid: VoxelCuboid) -> StructureRequirement {
        let relative: WallRelative = cuboid.wall_relative(pos);
        if pos.y == cuboid.max_pos().y {
            if relative.is_on_corner() {
                StructureRequirement::Ignored
            } else if !relative.is_on_edge() {
                StructureRequirement::Inner
            } else {
                StructureRequirement::Other
            }
        } else {
            default_structure_requirement(pos, cuboid)
        }
    }

    /// `validateFrame`: only one controller may join the structure, and a second one fails even in
    /// a corner the requirement ignores (`fail(..., true)`).
    fn validate_frame(
        &self,
        ctx: &mut FormationContext<'_>,
        pos: BlockPos,
        state: mod_api::BlockState,
        casing: CasingType,
        needs_frame: bool,
        cuboid: VoxelCuboid,
    ) -> FormationResult {
        let controller = self
            .blocks
            .is(state, MultiblockBlock::EvaporationController)
            && ctx.world.block_entity(pos).is_some();
        if controller
            && self
                .found_controller
                .swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            return FormationResult::fail_entry_pos_no_ignore(
                MekanismLang::MultiblockInvalidControllerConflict,
                pos,
            );
        }
        mekanism_multiblock::validator::default_validate_frame(
            ctx,
            pos,
            state,
            casing,
            needs_frame,
            cuboid,
        )
    }

    /// `postcheck`: the plant must have found its controller.
    fn postcheck(
        &self,
        _data: &mut dyn MultiblockData,
        _world: &dyn StructureWorld,
    ) -> FormationResult {
        if self
            .found_controller
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            FormationResult::SUCCESS
        } else {
            FormationResult::fail_entry(MekanismLang::MultiblockInvalidNoController)
        }
    }
}

/// The plant's saved recipe usage (`EvaporationCache`).
pub struct EvaporationCache {
    base: BaseMultiblockCache,
    /// How many of each recipe the plant has run (`recipesUsed`).
    recipes_used: BTreeMap<String, i32>,
}

impl Default for EvaporationCache {
    fn default() -> Self {
        Self::new()
    }
}

impl EvaporationCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self {
            base: BaseMultiblockCache::with_default_prefabs(),
            recipes_used: BTreeMap::new(),
        }
    }

    /// The recipe counts the cache carries.
    pub const fn recipes_used(&self) -> &BTreeMap<String, i32> {
        &self.recipes_used
    }
}

impl MultiblockCache for EvaporationCache {
    fn apply(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        self.base.apply_to(data, host, tx)?;
        if let Some(plant) = data.as_any().downcast_ref::<EvaporationMultiblockData>() {
            plant.pending_recipes.set(self.recipes_used.clone());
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
        if let Some(plant) = data.as_any().downcast_ref::<EvaporationMultiblockData>() {
            self.recipes_used = plant.recipes_used.clone();
        }
        Ok(())
    }

    fn merge(
        &mut self,
        other: &dyn MultiblockCache,
        reject: &mut RejectContents,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        if let Some(other) = other.as_any().downcast_ref::<EvaporationCache>() {
            self.base.merge_from(&other.base, reject, host, tx)?;
            if self.recipes_used.is_empty() {
                self.recipes_used = other.recipes_used.clone();
            } else {
                for (recipe, count) in &other.recipes_used {
                    *self.recipes_used.entry(recipe.clone()).or_insert(0) += count;
                }
            }
        }
        Ok(())
    }

    fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) -> CacheResult {
        self.base.load_tag(host, tag)?;
        self.recipes_used.clear();
        if let Some(Tag::Compound(recipes)) =
            tag.get(&JavaString::from(serialization_constants::RECIPES_USED))
        {
            for (id, value) in recipes.iter() {
                if let Tag::Int(count) = value {
                    self.recipes_used.insert(id.to_string_lossy(), *count);
                }
            }
        }
        Ok(())
    }

    fn save(&self, host: &mut dyn ServerHost) -> CacheResult<Compound> {
        let mut tag = self.base.save_tag(host)?;
        if !self.recipes_used.is_empty() {
            let mut recipes = Compound::new();
            for (id, count) in &self.recipes_used {
                recipes.insert(JavaString::from(id.as_str()), Tag::Int(*count));
            }
            tag.insert(
                JavaString::from(serialization_constants::RECIPES_USED),
                Tag::Compound(recipes),
            );
        }
        Ok(tag)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// `MekanismMultiblocks.EVAPORATION`'s three factories.
pub struct EvaporationKind {
    blocks: MultiblockBlocks,
    recipes: Arc<dyn EvaporationRecipes>,
}

impl EvaporationKind {
    /// The type's factories over `blocks`, accepting any fluid when no recipe table is supplied.
    pub fn new(blocks: MultiblockBlocks) -> Self {
        Self {
            blocks,
            recipes: Arc::new(AcceptAllEvaporationRecipes),
        }
    }

    /// The type's factories over `blocks` and the live `mekanism:evaporating` recipe lookup.
    pub fn with_recipes(blocks: MultiblockBlocks, recipes: Arc<dyn EvaporationRecipes>) -> Self {
        Self { blocks, recipes }
    }
}

impl MultiblockKind for EvaporationKind {
    fn multiblock_type(&self) -> MultiblockType {
        crate::MekanismMultiblocks::EVAPORATION
    }

    fn create_data(&self) -> SharedData {
        mekanism_multiblock::data::shared(EvaporationMultiblockData::with_recipes(
            AMBIENT_TEMP,
            Arc::clone(&self.recipes),
        ))
    }

    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        Arc::new(Mutex::new(EvaporationCache::new()))
    }

    fn create_validator(&self) -> Box<dyn StructureValidator> {
        Box::new(CuboidStructureValidator::new(EvaporationRules::new(
            self.blocks,
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::BlockStatesHost;
    use mod_api::testing::{FakeHost, with_recipe_types};

    struct BrineRecipes {
        water: mod_api::FluidResource,
        brine: mod_api::FluidResource,
    }

    impl EvaporationRecipes for BrineRecipes {
        fn contains_input(&self, _host: &dyn Host, fluid: &mod_api::FluidResource) -> bool {
            *fluid == self.water
        }

        fn find_for_fluid(
            &self,
            _host: &dyn Host,
            fluid: &mod_api::FluidResource,
        ) -> Option<EvaporationRecipeMatch> {
            // `datagen/.../recipe/evaporating/brine.json`: 10 mB water -> 1 mB brine.
            (*fluid == self.water).then(|| EvaporationRecipeMatch {
                id: "mekanism:evaporating/brine".to_owned(),
                input_amount: 10,
                output: self.brine.clone(),
                output_amount: 1,
            })
        }
    }

    #[test]
    fn evaporation_converts_water_to_brine_with_java_rates_errors_and_cache() {
        with_recipe_types(&[], || {
            let mut host = FakeHost::new();
            host.registries
                .resolve_fluids(["minecraft:water", "mekanism:brine", "minecraft:lava"])
                .unwrap();
            let water = mod_api::FluidResource::of(&mod_api::FluidStack::new(
                host.fluid_key("minecraft:water").unwrap(),
                1,
            ));
            let brine = mod_api::FluidResource::of(&mod_api::FluidStack::new(
                host.fluid_key("mekanism:brine").unwrap(),
                1,
            ));
            let lava = mod_api::FluidResource::of(&mod_api::FluidStack::new(
                host.fluid_key("minecraft:lava").unwrap(),
                1,
            ));
            let recipes = Arc::new(BrineRecipes {
                water: water.clone(),
                brine: brine.clone(),
            });

            // 4×3×4 tower: volume = 48, input capacity = (48 / 4) * 64_000 = 768_000 mB,
            // output capacity = 10_000 mB (`EvaporationMultiblockData.java:282`, `GeneralConfig.java:296-298`).
            let mut plant = EvaporationMultiblockData::with_recipes(AMBIENT_TEMP, recipes.clone());
            assert!(
                plant
                    .base_mut()
                    .set_shape(Some(VoxelCuboid::from_dimensions(4, 3, 4)))
            );
            plant.base_mut().set_formed_force(true);
            plant.on_created();
            assert_eq!(
                plant.input_tank.capacity_as_long(&host, Some(&water)),
                768_000
            );
            assert_eq!(
                plant.output_tank.capacity_as_long(&host, Some(&brine)),
                10_000
            );
            assert_eq!(plant.base().inventory_slots.len(), 4);

            // Non-recipe fluid is rejected; recipe input is accepted; output refuses external insert.
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    plant
                        .input_tank
                        .insert(&lava, 1_000, host, tx, AutomationType::External)
                        .unwrap(),
                    0
                );
                assert_eq!(
                    plant
                        .input_tank
                        .insert(&water, 100, host, tx, AutomationType::External)
                        .unwrap(),
                    100
                );
                assert_eq!(
                    plant
                        .input_tank
                        .extract(&water, 10, host, tx, AutomationType::External)
                        .unwrap(),
                    0
                );
                assert_eq!(
                    plant
                        .output_tank
                        .insert(&brine, 10, host, tx, AutomationType::External)
                        .unwrap(),
                    0
                );
                // Heat the 3-high tower (heat capacity = 300 J/K) to 400.0 K: +100 K * 300 J/K = 30_000 J.
                plant
                    .heat_capacitor
                    .handle_heat(host, 30_000.0, tx)
                    .unwrap();
                plant.tick_server(host, tx).unwrap();
                Ok(())
            })
            .unwrap();

            // At 400 K over 300 K ambient: incr = 0.02 * sqrt(100) = 0.2 K -> T = 399.8 K.
            // tempMultiplier = (399.8 - 300.0) * 0.4 * (3 / 18) = 6.653333... -> 6 ops = 60 mB water -> 6 mB brine.
            let expected_mult = (399.8 - AMBIENT_TEMP) * 0.4 * (3.0 / 18.0);
            assert!((plant.last_gain - expected_mult).abs() < 1.0e-9);
            assert_eq!(plant.input_tank.amount_as_long(), 40);
            assert_eq!(plant.output_tank.amount_as_long(), 6);
            assert_eq!(
                plant.recipes_used.get("mekanism:evaporating/brine"),
                Some(&6)
            );
            assert_eq!(plant.tracked_errors, [false, false, false]);

            // Menu readout has 23 data slots and both fluid ids.
            let values = plant.menu_readout().finish(&mut host);
            assert_eq!(values.data.len(), 23);
            assert_eq!(values.data[0], 48);
            assert_eq!(values.data[7], 1);
            assert_eq!(values.data[8], 0);
            assert_eq!(values.data[9], 40);
            assert_eq!(values.data[10], 0);
            assert_eq!(values.data[11], 6);
            assert_eq!(
                values.tank_types,
                vec![
                    Some(mod_api::Identifier::parse("minecraft:water").unwrap()),
                    Some(mod_api::Identifier::parse("mekanism:brine").unwrap()),
                ]
            );

            // Cache sync/save/load/apply preserves recipes_used into the reformed plant.
            let mut cache = EvaporationCache::new();
            host.transaction(|host, tx| -> Result<(), ()> {
                cache.sync(&plant, host, tx).unwrap();
                Ok(())
            })
            .unwrap();
            let saved = cache.save(&mut host).unwrap();
            let mut reloaded_cache = EvaporationCache::new();
            reloaded_cache.load(&mut host, &saved).unwrap();
            let mut reformed = EvaporationMultiblockData::with_recipes(AMBIENT_TEMP, recipes);
            assert!(
                reformed
                    .base_mut()
                    .set_shape(Some(VoxelCuboid::from_dimensions(4, 3, 4)))
            );
            host.transaction(|host, tx| -> Result<(), ()> {
                reloaded_cache.apply(&reformed, host, tx).unwrap();
                Ok(())
            })
            .unwrap();
            reformed.base_mut().set_formed_force(true);
            reformed.on_created();
            assert_eq!(
                reformed.recipes_used.get("mekanism:evaporating/brine"),
                Some(&6)
            );
            assert_eq!(reformed.input_tank.amount_as_long(), 40);
            assert_eq!(reformed.output_tank.amount_as_long(), 6);
        });
    }

    #[test]
    fn evaporation_reports_insufficient_input_and_output_full_without_consuming() {
        with_recipe_types(&[], || {
            let mut host = FakeHost::new();
            host.registries
                .resolve_fluids(["minecraft:water", "mekanism:brine"])
                .unwrap();
            let water = mod_api::FluidResource::of(&mod_api::FluidStack::new(
                host.fluid_key("minecraft:water").unwrap(),
                1,
            ));
            let brine = mod_api::FluidResource::of(&mod_api::FluidStack::new(
                host.fluid_key("mekanism:brine").unwrap(),
                1,
            ));
            let recipes = Arc::new(BrineRecipes {
                water: water.clone(),
                brine: brine.clone(),
            });

            let mut plant = EvaporationMultiblockData::with_recipes(AMBIENT_TEMP, recipes);
            assert!(
                plant
                    .base_mut()
                    .set_shape(Some(VoxelCuboid::from_dimensions(4, 3, 4)))
            );
            plant.base_mut().set_formed_force(true);
            plant.on_created();

            // Only 9 mB water (< 10 mB needed): NOT_ENOUGH_INPUT, consumes 0.
            host.transaction(|host, tx| -> Result<(), ()> {
                plant
                    .input_tank
                    .insert(&water, 9, host, tx, AutomationType::External)
                    .unwrap();
                plant
                    .heat_capacitor
                    .handle_heat(host, 30_000.0, tx)
                    .unwrap();
                plant.tick_server(host, tx).unwrap();
                Ok(())
            })
            .unwrap();
            assert_eq!(plant.tracked_errors, [true, false, false]);
            assert_eq!(plant.input_tank.amount_as_long(), 9);
            assert_eq!(plant.last_gain, 0.0);

            // Fill output tank to 10_000 mB and add enough water: NOT_ENOUGH_OUTPUT_SPACE, consumes 0.
            host.transaction(|host, tx| -> Result<(), ()> {
                plant
                    .input_tank
                    .insert(&water, 50, host, tx, AutomationType::External)
                    .unwrap();
                plant
                    .output_tank
                    .insert(&brine, 10_000, host, tx, AutomationType::Internal)
                    .unwrap();
                plant.tick_server(host, tx).unwrap();
                Ok(())
            })
            .unwrap();
            assert_eq!(plant.tracked_errors, [false, true, false]);
            assert_eq!(plant.input_tank.amount_as_long(), 59);
            assert_eq!(plant.output_tank.amount_as_long(), 10_000);
            assert_eq!(plant.last_gain, 0.0);
        });
    }
}
