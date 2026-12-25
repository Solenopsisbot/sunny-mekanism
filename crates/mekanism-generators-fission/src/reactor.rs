// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fission reactor's formed data (`common/content/fission/FissionReactorMultiblockData`).
//!
//! A reactor is a cuboid of casings around columns of fuel assemblies, each column topped by a
//! control rod. While it runs it turns fissile fuel into heat and nuclear waste; water (or a cooled
//! coolant) carries that heat out as steam (or the matching heated coolant). The heat is a
//! [`VariableHeatCapacitor`] whose capacity is the configuration's per-casing value times the frame
//! blocks, so a bigger reactor heats more slowly.
//!
//! # The tank halves
//!
//! Java builds four chemical tanks plus a merged coolant tank: fuel in, nuclear waste out, heated
//! coolant out, and the coolant that may be *either* water *or* a cooled coolant (`MergedTank`,
//! package B1). Which tanks a port exposes depends on its mode
//! ([`FissionPortMode`](crate::blocks::FissionPortMode)).
//!
//! # The numbers
//!
//! Every constant and formula is Mekanism's, pinned in `src/tests.rs` from Mekanism's own source:
//!
//! - damage starts at 1 200 K (`MIN_DAMAGE_TEMPERATURE`) and grows at `min(T, 1 800) / 12 000` per
//!   tick above it, repairing at `(1 200 - T) / 120 000` below it; 100 damage (`MAX_DAMAGE`) while
//!   still hot is a meltdown;
//! - the environment leak is `(T - ambient) / (10 000 + 10 000 + 10) · heatCapacity`;
//! - the boil efficiency is `min(1, (surfaceArea / assemblies) / surfaceAreaTarget)`;
//! - the fuel and waste capacity is `assemblies · maxFuelPerAssembly`, the burn ceiling
//!   `assemblies · burnPerAssembly`, and every millibucket burnt adds `energyPerFissionFuel` joules;
//! - the coolant capacities are `volume · fission{Cooled,Heated}CoolantPerTank`;
//! - a meltdown releases the tanks' radioactivity times 50, resets damage to `0.75 · 100` and empties
//!   the heated coolant.
//!
//! # RNG order
//!
//! Two draws come from the level's own stream, and both are made in vanilla's order: `handleDamage`'s
//! `nextDouble()` for the meltdown roll (only at 100 % damage, hot, and not already force-disabled)
//! and `radiateEntities`' `nextInt() % 20` (only while a formed reactor burns with radiation on).
//! The port draws through `LevelRef::with_random`, so the draws advance the level's live stream.

use crate::blocks::FissionPortMode;
use crate::math;
use mekanism_api::chemical::{
    AlwaysAllowAttributeValidator, ChemicalInstance, ChemicalResource, ChemicalTank,
    ids as chemical_ids,
};
use mekanism_api::datamaps::chemical::attribute::ChemicalCoolant;
use mekanism_api::heat::{HeatCapacitor, HeatError, HeatHandler};
use mekanism_api::radiation::{RadiationManager, is_radiation_enabled};
use mekanism_api::resource::{LargeResourceStack, ResourceContainer, ResourceTagCodec};
use mekanism_api::{AutomationType, ContentsListener, serialization_constants as keys};
use mekanism_capabilities::merged::MergedTank;
use mekanism_containers::AmbientTempSupplier;
use mekanism_containers::chemical::VariableCapacityChemicalTank;
use mekanism_containers::fluid::VariableCapacityFluidTank;
use mekanism_containers::heat::VariableHeatCapacitor;
use mekanism_generators::GeneratorsConfig;
use mekanism_multiblock::cache::MultiblockCache;
use mekanism_multiblock::data::{MultiblockBase, MultiblockData};
use mekanism_multiblocks::contents::{FormState, SaveListener, average_ambient_temperature};
use mekanism_multiblocks::output::Outputs;
use mekanism_radiation::RadiationPackage;
use mekanism_radiation::meltdown::{Meltdown, VoxelCuboid as MeltdownCuboid};
use mekanism_util::mekanism::{get_scale_of_resource, scale_changed};
use mod_api::{
    BlockPos, Compound, FluidIdentity, FluidResource, Host, HostTransaction, Identifier,
    JavaString, LevelRef, ResourceHandler, ServerHost, Tag, TransactionContext, TransactionError,
};
use std::any::Any;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// `FissionReactorMultiblockData.DEFAULT_REACTOR_DAMAGE`.
pub const DEFAULT_REACTOR_DAMAGE: f64 = 0.0;

/// `FissionReactorMultiblockData.DEFAULT_BURN_REMAINING`.
pub const DEFAULT_BURN_REMAINING: f64 = 0.0;

/// `FissionReactorMultiblockData.DEFAULT_PARTIAL_WASTE`.
pub const DEFAULT_PARTIAL_WASTE: f64 = 0.0;

/// `FissionReactorMultiblockData.DEFAULT_ACTIVE`.
pub const DEFAULT_ACTIVE: bool = false;

/// `FissionReactorMultiblockData.DEFAULT_FORCE_DISABLE`.
pub const DEFAULT_FORCE_DISABLE: bool = false;

/// One fuel assembly a formed reactor found (`FissionReactorValidator.FormedAssembly`).
///
/// The position is the column's lowest fuel block and the height is how many fuel blocks it holds;
/// the control rod sits on top of them. Java's `CODEC` bounds the height to `1..=MAX_SIZE - 3`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormedAssembly {
    pos: BlockPos,
    height: i32,
}

impl FormedAssembly {
    /// An assembly at `pos` with `height` fuel blocks, refusing a height Mekanism's codec refuses.
    pub fn new(pos: BlockPos, height: i32) -> Option<Self> {
        if !(1..=mekanism_multiblock::validator::MAX_SIZE - 3).contains(&height) {
            return None;
        }
        Some(Self { pos, height })
    }

    /// The column's lowest fuel block (`pos`).
    pub const fn pos(&self) -> BlockPos {
        self.pos
    }

    /// How many fuel blocks the column holds (`height`).
    pub const fn height(&self) -> i32 {
        self.height
    }

    /// The assembly as `FormedAssembly.CODEC` writes it: `{position: [x, y, z], height}`.
    pub fn to_tag(&self) -> Tag {
        Tag::compound([
            (
                JavaString::from(keys::POSITION),
                mekanism_multiblock::data::block_pos_tag(self.pos),
            ),
            (JavaString::from(keys::HEIGHT), Tag::Int(self.height)),
        ])
    }

    /// Reads a [`to_tag`](Self::to_tag) compound.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(compound) = tag else {
            return None;
        };
        let pos = compound
            .get(&JavaString::from(keys::POSITION))
            .and_then(mekanism_multiblock::data::read_block_pos)?;
        let height = match compound.get(&JavaString::from(keys::HEIGHT)) {
            Some(Tag::Int(height)) => *height,
            _ => return None,
        };
        Self::new(pos, height)
    }
}

/// The reactor state a restored cache hands to the data's next tick (`FissionReactorCache.apply`).
///
/// `MultiblockCache.apply` takes the data read-only, so the values travel here; the data's tick
/// takes them, force-disable first so a forced-off reactor is not started.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CachedFissionState {
    /// `reactorDamage`.
    pub reactor_damage: f64,
    /// `rateLimit`, already clamped to the reactor's ceiling.
    pub rate_limit: f64,
    /// `burnRemaining`.
    pub burn_remaining: f64,
    /// `partialWaste`.
    pub partial_waste: f64,
    /// `active`.
    pub active: bool,
    /// `forceDisable`.
    pub force_disable: bool,
}

/// A formed fission reactor (`FissionReactorMultiblockData`).
pub struct FissionReactorMultiblockData {
    base: MultiblockBase,
    form: FormState,
    /// The module's live settings (`MekanismGeneratorsConfig.generators`), read at each use as
    /// Java's `MekanismGeneratorsConfig.generators.*` is.
    config: Arc<GeneratorsConfig>,
    /// The radiation system, as Java's `IRadiationManager.INSTANCE` and the level's
    /// `MELTDOWN_DATA` attachment are reached.
    radiation: Option<Arc<RadiationPackage>>,
    /// The coolant, which is water or a cooled coolant but never both (`coolantTank`).
    pub coolant_tank: Arc<MergedTank>,
    /// The fissile fuel (`fuelTank`).
    pub fuel_tank: Arc<VariableCapacityChemicalTank>,
    /// The steam or heated coolant out (`heatedCoolantTank`).
    pub heated_coolant_tank: Arc<VariableCapacityChemicalTank>,
    /// The nuclear waste out (`wasteTank`).
    pub waste_tank: Arc<VariableCapacityChemicalTank>,
    /// The reactor's heat (`heatCapacitor`).
    pub heat_capacitor: Arc<VariableHeatCapacitor>,
    /// The assemblies a formation found (`assemblies`), in the order they were found.
    pub assemblies: Vec<FormedAssembly>,
    /// How many fuel assemblies the reactor has (`fuelAssemblies`).
    fuel_assemblies: i32,
    /// The fuel assemblies' total surface area (`surfaceArea`).
    surface_area: i32,
    /// The mean ambient temperature of the frame blocks (`biomeAmbientTemp`), which the heat
    /// capacitor reads.
    ambient: Arc<AtomicU64>,
    /// The heat lost to the air last tick, in Kelvin (`lastEnvironmentLoss`).
    pub last_environment_loss: f64,
    /// The millibuckets of coolant boiled last tick (`lastBoilRate`).
    pub last_boil_rate: i32,
    /// The millibuckets of fuel actually burnt last tick (`lastBurnRate`), a `double` in Java.
    pub last_burn_rate: f64,
    /// How damaged the reactor is, `0..` (`reactorDamage`); above 100 is a meltdown.
    pub reactor_damage: f64,
    /// The configured burn rate, mB/t (`rateLimit`).
    pub rate_limit: f64,
    /// Fuel the last burn could not take out of the tank, `0..1` (`burnRemaining`).
    pub burn_remaining: f64,
    /// Waste that did not fit in the tank, `0..1` (`partialWaste`).
    pub partial_waste: f64,
    /// Whether the reactor is running (`active`).
    active: bool,
    /// Whether a prevented meltdown forced the reactor off (`forceDisable`).
    force_disable: bool,
    /// Whether the reactor was burning on the last tick the client was told about
    /// (`clientBurning`).
    client_burning: bool,
    /// The coolant gauge's previous scale (`prevCoolantScale`), a `float`.
    pub prev_coolant_scale: f32,
    /// The fuel gauge's previous scale (`prevFuelScale`), a `float`.
    pub prev_fuel_scale: f32,
    /// The heated coolant gauge's previous scale (`prevHeatedCoolantScale`), a `float`.
    pub prev_heated_coolant_scale: f32,
    /// The waste gauge's previous scale (`prevWasteScale`), a `float`.
    pub prev_waste_scale: f32,
    /// The interior of the structure a radiation pass looks in (`hotZone`), as the box
    /// `[min + 1, max + 1]` a vanilla `AABB` of the inner blocks is.
    hot_zone: Option<([i32; 3], [i32; 3])>,
    /// The four tanks' capacities, read by the tanks themselves (`cooledCoolantCapacity`,
    /// `heatedCoolantCapacity`, `fuelCapacity`).
    cooled_coolant_capacity: Arc<AtomicI64>,
    heated_coolant_capacity: Arc<AtomicI64>,
    fuel_capacity: Arc<AtomicI64>,
    /// Whether the structure has taken its volume-derived capacities yet (`onCreated`'s work, which
    /// needs the host for the heat capacitor).
    created: bool,
    /// The temperature and comparator level the last host-bearing tick saw, for the host-free
    /// `redstone_level` and the tile's answers.
    temperature: f64,
    redstone_level: i32,
    /// The listener every tank reports changes to (`MultiblockData.createSaveAndComparator`, and
    /// `this` as an `IContentsListener`).
    save_listener: SaveListener,
    /// Tracks fuel-tank mutations so comparator valves update (`createSaveAndComparator`).
    comparator_listener: SaveListener,
    /// The last game tick this structure ran its host-carrying tick on.
    last_host_tick: Option<i64>,
    /// The level the structure is in, which Java's `Level` parameter carries into `tick`. The tile
    /// hands it over before its first tick (`set_level`) or through [`Self::tick_server`].
    level: Option<LevelRef>,
    /// The scalars a restored cache handed over, taken by the next tick or observed directly by
    /// `FissionReactorCache::sync` if a save happens before the first tick.
    pub(crate) pending_state: Mutex<Option<CachedFissionState>>,
}

/// Combined listener matching Java's `MultiblockData.createSaveAndComparator` for `fuelTank`
/// (`FissionReactorMultiblockData.java:173`).
struct SaveAndComparatorListener {
    save: Arc<dyn ContentsListener>,
    comparator: Arc<dyn ContentsListener>,
}

impl ContentsListener for SaveAndComparatorListener {
    fn on_contents_changed(&self) {
        self.save.on_contents_changed();
        self.comparator.on_contents_changed();
    }
}

impl FissionReactorMultiblockData {
    /// An unformed reactor (`new FissionReactorMultiblockData(tile)`), with `ambient` as the
    /// temperature the block it was created at sees.
    pub fn new(
        ambient: f64,
        config: Arc<GeneratorsConfig>,
        radiation: Option<Arc<RadiationPackage>>,
    ) -> Self {
        let form = FormState::new();
        let save_listener = SaveListener::new();
        let comparator_listener = SaveListener::new();
        let cooled_capacity = Arc::new(AtomicI64::new(0));
        let heated_capacity = Arc::new(AtomicI64::new(0));
        let fuel_capacity = Arc::new(AtomicI64::new(0));
        let ambient_bits = Arc::new(AtomicU64::new(ambient.to_bits()));

        // `FissionReactorMultiblockData.java:167-170`: both coolant halves pass `this` as listener.
        let coolant_fluid = {
            let capacity = Arc::clone(&cooled_capacity);
            let listener = save_listener.handle();
            VariableCapacityFluidTank::input_for_multiblock(
                form.handle(),
                move || capacity.load(Ordering::Relaxed),
                is_water,
                Some(listener),
            )
        };
        let coolant_chemical = {
            let capacity = Arc::clone(&cooled_capacity);
            let listener = save_listener.handle();
            VariableCapacityChemicalTank::input_for_multiblock(
                form.handle(),
                move || capacity.load(Ordering::Relaxed),
                |host, resource| resource.cooled_coolant(host).is_some(),
                None,
                Some(listener),
            )
        };
        let coolant_tank = MergedTank::create(Arc::new(coolant_fluid), Arc::new(coolant_chemical));
        // `FissionReactorMultiblockData.java:172-173`: `ChemicalAttributeValidator.ALWAYS_ALLOW`
        // + `createSaveAndComparator()`.
        let fuel_tank = {
            let capacity = Arc::clone(&fuel_capacity);
            let listener: Arc<dyn ContentsListener> = Arc::new(SaveAndComparatorListener {
                save: save_listener.handle(),
                comparator: comparator_listener.handle(),
            });
            Arc::new(VariableCapacityChemicalTank::input_for_multiblock(
                form.handle(),
                move || capacity.load(Ordering::Relaxed),
                |_, resource| resource.id().as_str() == chemical_ids::FISSILE_FUEL,
                Some(Arc::new(AlwaysAllowAttributeValidator)),
                Some(listener),
            ))
        };
        // `FissionReactorMultiblockData.java:174-175`.
        let heated_coolant_tank = {
            let capacity = Arc::clone(&heated_capacity);
            let listener = save_listener.handle();
            Arc::new(VariableCapacityChemicalTank::output_for_multiblock(
                form.handle(),
                move || capacity.load(Ordering::Relaxed),
                |host, resource| {
                    resource.id().as_str() == chemical_ids::STEAM
                        || resource.heated_coolant(host).is_some()
                },
                None,
                Some(listener),
            ))
        };
        // `FissionReactorMultiblockData.java:176-177`: `ChemicalAttributeValidator.ALWAYS_ALLOW`
        // so radioactive `mekanism:nuclear_waste` is accepted into the waste tank.
        let waste_tank = {
            let capacity = Arc::clone(&fuel_capacity);
            let listener = save_listener.handle();
            Arc::new(VariableCapacityChemicalTank::output_for_multiblock(
                form.handle(),
                move || capacity.load(Ordering::Relaxed),
                |_, resource| resource.id().as_str() == chemical_ids::NUCLEAR_WASTE,
                Some(Arc::new(AlwaysAllowAttributeValidator)),
                Some(listener),
            ))
        };
        let heat_capacitor = {
            let temperature = Arc::clone(&ambient_bits);
            let ambient_supplier: Arc<dyn AmbientTempSupplier> =
                Arc::new(move |_host: &dyn Host| {
                    f64::from_bits(temperature.load(Ordering::Relaxed))
                });
            let listener = save_listener.handle();
            Arc::new(
                VariableHeatCapacitor::create_full(
                    config.fission_casing_heat_capacity.get(),
                    || math::INVERSE_CONDUCTION_COEFFICIENT,
                    || math::INVERSE_INSULATION_COEFFICIENT,
                    Some(ambient_supplier),
                    Some(listener),
                )
                .expect("the configured casing heat capacity is valid"),
            )
        };

        let mut base = MultiblockBase::new();
        base.fluid_tanks
            .push(Arc::clone(coolant_tank.fluid_tank()) as Arc<dyn mekanism_api::fluid::FluidTank>);
        // `Collections.addAll(chemicalTanks, fuelTank, heatedCoolantTank, wasteTank,
        // coolantTank.getChemicalTank())`.
        base.chemical_tanks
            .push(Arc::clone(&fuel_tank) as Arc<dyn ChemicalTank>);
        base.chemical_tanks
            .push(Arc::clone(&heated_coolant_tank) as Arc<dyn ChemicalTank>);
        base.chemical_tanks
            .push(Arc::clone(&waste_tank) as Arc<dyn ChemicalTank>);
        base.chemical_tanks
            .push(Arc::clone(coolant_tank.chemical_tank()) as Arc<dyn ChemicalTank>);
        base.heat_capacitor = Some(Arc::clone(&heat_capacitor) as Arc<dyn HeatCapacitor>);

        // `rateLimit = MekanismGeneratorsConfig.generators.defaultBurnRate.get()`, read before the
        // handle itself moves into the data.
        let default_burn_rate = config.default_burn_rate.get();

        Self {
            base,
            form,
            config,
            radiation,
            coolant_tank,
            fuel_tank,
            heated_coolant_tank,
            waste_tank,
            heat_capacitor,
            assemblies: Vec::new(),
            fuel_assemblies: 0,
            surface_area: 0,
            ambient: ambient_bits,
            last_environment_loss: 0.0,
            last_boil_rate: 0,
            last_burn_rate: 0.0,
            reactor_damage: DEFAULT_REACTOR_DAMAGE,
            rate_limit: default_burn_rate,
            burn_remaining: DEFAULT_BURN_REMAINING,
            partial_waste: DEFAULT_PARTIAL_WASTE,
            active: DEFAULT_ACTIVE,
            force_disable: DEFAULT_FORCE_DISABLE,
            client_burning: false,
            prev_coolant_scale: 0.0,
            prev_fuel_scale: 0.0,
            prev_heated_coolant_scale: 0.0,
            prev_waste_scale: 0.0,
            hot_zone: None,
            cooled_coolant_capacity: cooled_capacity,
            heated_coolant_capacity: heated_capacity,
            fuel_capacity,
            created: false,
            temperature: ambient,
            redstone_level: 0,
            save_listener,
            comparator_listener,
            last_host_tick: None,
            level: None,
            pending_state: Mutex::new(None),
        }
    }

    /// Synchronizes [`FormState`] with `base.is_formed()`.
    pub fn sync_form(&self) {
        self.form.sync(self.base.is_formed());
    }

    /// Claims the host-carrying tick for `now`, returning `true` once per server tick.
    pub fn claim_host_tick(&mut self, now: i64) -> bool {
        if self.last_host_tick == Some(now) {
            return false;
        }
        self.last_host_tick = Some(now);
        true
    }

    /// Stores scalars restored by [`crate::cache::FissionReactorCache::apply`].
    pub(crate) fn set_pending_state(&self, state: CachedFissionState) {
        *self.pending_state.lock().expect("pending state lock") = Some(state);
    }

    /// Returns the effective scalars for [`crate::cache::FissionReactorCache::sync`], observing
    /// pending restored scalars if the first tick has not drained them yet.
    pub(crate) fn effective_cached_state(&self) -> CachedFissionState {
        if let Some(pending) = *self.pending_state.lock().expect("pending state lock") {
            let active = if pending.force_disable {
                false
            } else {
                pending.active
            };
            return CachedFissionState { active, ..pending };
        }
        CachedFissionState {
            reactor_damage: self.reactor_damage,
            rate_limit: self.rate_limit,
            burn_remaining: self.burn_remaining,
            partial_waste: self.partial_waste,
            active: self.active,
            force_disable: self.force_disable,
        }
    }

    /// Applies any pending scalars handed over by [`crate::cache::FissionReactorCache::apply`]
    /// (`FissionReactorCache.java:42-54`).
    pub fn apply_pending_state(&mut self) {
        let taken = self
            .pending_state
            .lock()
            .expect("pending state lock")
            .take();
        if let Some(state) = taken {
            self.reactor_damage = state.reactor_damage;
            self.rate_limit = state.rate_limit;
            self.burn_remaining = state.burn_remaining;
            self.partial_waste = state.partial_waste;
            // Force-disable first, so a reactor that must not start stays off
            // (`FissionReactorCache.java:48-53`).
            self.set_force_disable(state.force_disable);
            self.set_active(state.active);
        }
    }

    /// The module's live settings.
    pub fn config(&self) -> &GeneratorsConfig {
        &self.config
    }

    /// The mean ambient temperature of the frame blocks (`biomeAmbientTemp`).
    pub fn ambient(&self) -> f64 {
        f64::from_bits(self.ambient.load(Ordering::Relaxed))
    }

    /// The temperature the last host-bearing tick read (`heatCapacitor.getTemperature()`).
    pub const fn temperature(&self) -> f64 {
        self.temperature
    }

    /// How many fuel assemblies the reactor has (`fuelAssemblies`).
    pub const fn fuel_assemblies(&self) -> i32 {
        self.fuel_assemblies
    }

    /// The fuel assemblies' total surface area (`surfaceArea`).
    pub const fn surface_area(&self) -> i32 {
        self.surface_area
    }

    /// Sets the surface area a formation walk found (`surfaceArea`).
    pub fn set_surface_area(&mut self, surface_area: i32) {
        self.surface_area = surface_area;
    }

    /// Whether the reactor is running (`isActive`).
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Whether a prevented meltdown forced the reactor off (`isForceDisabled`).
    pub const fn is_force_disabled(&self) -> bool {
        self.force_disable
    }

    /// Whether the reactor burnt anything last tick (`isBurning`).
    pub fn is_burning(&self) -> bool {
        self.last_burn_rate > 0.0
    }

    /// Sets the running flag, refusing to start a force-disabled reactor (`setActive`).
    pub fn set_active(&mut self, active: bool) {
        if self.active != active && (!active || !self.is_force_disabled()) {
            self.active = active;
            self.base.mark_for_save();
        }
    }

    /// Sets the force-disabled flag, stopping the reactor when it comes on (`setForceDisable`).
    pub fn set_force_disable(&mut self, force_disable: bool) {
        if self.force_disable != force_disable {
            self.force_disable = force_disable;
            self.base.mark_for_save();
            if self.force_disable {
                self.set_active(false);
            }
        }
    }

    /// `getBoilEfficiency`.
    pub fn boil_efficiency(&self) -> f64 {
        math::boil_efficiency(
            self.surface_area,
            self.fuel_assemblies,
            self.config.fission_surface_area_target.get(),
        )
    }

    /// `getMaxBurnRate`, mB/t.
    pub fn max_burn_rate(&self) -> i32 {
        math::max_burn_rate(self.fuel_assemblies, self.config.burn_per_assembly.get())
    }

    /// `getDamagePercent`.
    pub fn damage_percent(&self) -> i64 {
        math::damage_percent(self.reactor_damage)
    }

    /// Whether this casing carries the reactor's sound (`handlesSound`): a corner of the frame.
    pub fn handles_sound(&self, pos: BlockPos) -> bool {
        self.base.bounds().is_on_corner(pos)
    }

    /// The fuel and waste capacity, in mB (`fuelCapacity`).
    pub fn fuel_capacity(&self) -> i64 {
        self.fuel_capacity.load(Ordering::Relaxed)
    }

    /// The coolant capacity, in mB (`cooledCoolantCapacity`).
    pub fn cooled_coolant_capacity(&self) -> i64 {
        self.cooled_coolant_capacity.load(Ordering::Relaxed)
    }

    /// The heated coolant capacity, in mB (`heatedCoolantCapacity`).
    pub fn heated_coolant_capacity(&self) -> i64 {
        self.heated_coolant_capacity.load(Ordering::Relaxed)
    }

    /// Sets the assembly count, and with it the fuel and waste capacity (`setAssemblies`).
    pub fn set_assemblies(&mut self, fuel_assemblies: i32) {
        if self.fuel_assemblies != fuel_assemblies {
            self.fuel_assemblies = fuel_assemblies;
            self.fuel_capacity.store(
                i64::from(fuel_assemblies) * self.config.max_fuel_per_assembly.get(),
                Ordering::Relaxed,
            );
        }
    }

    /// Sets the volume, and with it the two coolant capacities (`setVolume`).
    ///
    /// E8's `MultiblockBase::set_shape` writes the volume field directly rather than calling a hook,
    /// so this runs from [`on_created`](Self::on_created) and the client's update tag.
    pub fn set_volume(&mut self, volume: i32) {
        self.base.set_volume(volume);
        self.cooled_coolant_capacity.store(
            i64::from(volume) * self.config.fission_cooled_coolant_per_tank.get(),
            Ordering::Relaxed,
        );
        self.heated_coolant_capacity.store(
            i64::from(volume) * self.config.fission_heated_coolant_per_tank.get(),
            Ordering::Relaxed,
        );
    }

    /// Sets the burn rate, clamped to `0..=maxBurnRate` (`setRateLimit`).
    pub fn set_rate_limit(&mut self, rate: f64) {
        let max = f64::from(self.max_burn_rate());
        let rate = if rate < 0.0 {
            0.0
        } else if rate > max {
            max
        } else {
            rate
        };
        if !math::equal(self.rate_limit, rate) {
            self.rate_limit = rate;
            self.base.mark_for_save();
        }
    }

    /// The chemical tanks a port in `mode` exposes (`getChemicalTanks`).
    pub fn chemical_tanks(&self, mode: FissionPortMode) -> Vec<Arc<dyn ChemicalTank>> {
        match mode {
            // `inputTanks`: the fuel, then the coolant's chemical half.
            FissionPortMode::Input => vec![
                Arc::clone(&self.fuel_tank) as Arc<dyn ChemicalTank>,
                Arc::clone(self.coolant_tank.chemical_tank()) as Arc<dyn ChemicalTank>,
            ],
            FissionPortMode::OutputWaste => {
                vec![Arc::clone(&self.waste_tank) as Arc<dyn ChemicalTank>]
            }
            FissionPortMode::OutputCoolant => {
                vec![Arc::clone(&self.heated_coolant_tank) as Arc<dyn ChemicalTank>]
            }
        }
    }

    /// One server tick of the reactor's contents (`FissionReactorMultiblockData.tick`).
    ///
    /// Java's order (`FissionReactorMultiblockData.java:201-248`): the fuel burn, the coolant, the
    /// two valve emissions, the environment leak, then — outside the transaction — the damage and
    /// the entity radiation, and last the four gauge scales. The framework ticks the valves
    /// ([`MultiblockData::tick`]), so this answers only its own half of "does the client need an
    /// update".
    pub fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        tx: &TransactionContext,
        outputs: &mut Outputs<dyn ResourceHandler<ChemicalResource>, FissionPortMode>,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        self.tick_server_with_comparator(host, level, tx, outputs)
            .map(|(needs_packet, _)| needs_packet)
    }

    /// Full host-carrying server tick returning `(needs_packet, comparator_valves)`
    /// (`FissionReactorMultiblockData.java:201-248,621-623`).
    pub fn tick_server_with_comparator(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        tx: &TransactionContext,
        outputs: &mut Outputs<dyn ResourceHandler<ChemicalResource>, FissionPortMode>,
    ) -> Result<(bool, Vec<BlockPos>), Box<dyn std::error::Error + Send + Sync>> {
        self.level = Some(level);
        let result = self.tick_contents_with_comparator(host, tx, outputs)?;
        self.tick_world(host, level);
        Ok(result)
    }

    /// The part of the tick Java runs inside its transaction: the fuel, the coolant, the two valve
    /// emissions, the environment leak and the four gauge scales.
    pub fn tick_contents(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        outputs: &mut Outputs<dyn ResourceHandler<ChemicalResource>, FissionPortMode>,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        self.tick_contents_with_comparator(host, tx, outputs)
            .map(|(needs_packet, _)| needs_packet)
    }

    /// Like [`Self::tick_contents`], also returning port/valve positions whose comparator reading
    /// changed (`FissionReactorMultiblockData.java:173,621-623`).
    pub fn tick_contents_with_comparator(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        outputs: &mut Outputs<dyn ResourceHandler<ChemicalResource>, FissionPortMode>,
    ) -> Result<(bool, Vec<BlockPos>), Box<dyn std::error::Error + Send + Sync>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::InvalidTransactionContext.into());
        }
        self.form.sync(self.base.is_formed());
        self.apply_pending_state();
        self.created_work(host, tx)?;

        let overflow_radiation = if self.is_active() {
            match ChemicalResource::parse(chemical_ids::NUCLEAR_WASTE) {
                Some(waste) if !waste.is_empty_chemical() => self.burn_fuel(host, &waste, tx)?,
                _ => {
                    self.last_burn_rate = 0.0;
                    0.0
                }
            }
        } else {
            self.last_burn_rate = 0.0;
            0.0
        };

        self.handle_coolant(host, tx)?;

        if !outputs.is_empty() {
            if !self.heated_coolant_tank.is_empty() {
                outputs.emit_resource(
                    host,
                    tx,
                    &*self.heated_coolant_tank,
                    Some(FissionPortMode::OutputCoolant),
                )?;
            }
            if !self.waste_tank.is_empty() {
                outputs.emit_resource(
                    host,
                    tx,
                    &*self.waste_tank,
                    Some(FissionPortMode::OutputWaste),
                )?;
            }
        }

        self.last_environment_loss = self.simulate_environment(host, tx)?;
        self.temperature = self.heat_capacitor.temperature(host);

        // Emit full-waste overflow radiation only after every container step of the tick
        // succeeded (`FissionReactorMultiblockData.java:513-520`).
        if overflow_radiation > 0.0
            && let Some(manager) = self.manager()
            && let Some(level) = self.level
        {
            manager.radiate_pos(host, level, self.center(), overflow_radiation);
        }

        // `getMultiblockRedstoneLevel` reads the fuel tank's fill; the framework asks host-free.
        let prev_redstone = self.redstone_level;
        self.redstone_level = fuel_redstone_level(host, &*self.fuel_tank);
        let comparator_changed =
            self.redstone_level != prev_redstone || self.comparator_listener.is_dirty();
        self.comparator_listener.reset();
        let comparator_valves = if comparator_changed {
            self.base.valves.data().keys().copied().collect()
        } else {
            Vec::new()
        };

        let mut needs_packet = false;
        let burning = self.is_burning();
        // `FissionReactorMultiblockData.java:235`: `coolantTank.getCurrentContainer()`.
        let coolant_scale = match self.coolant_tank.current_type() {
            mekanism_capabilities::merged::CurrentType::Chemical => get_scale_of_resource(
                self.prev_coolant_scale,
                host,
                self.coolant_tank.chemical_tank().as_ref(),
            ),
            mekanism_capabilities::merged::CurrentType::Fluid
            | mekanism_capabilities::merged::CurrentType::Empty => get_scale_of_resource(
                self.prev_coolant_scale,
                host,
                self.coolant_tank.fluid_tank().as_ref(),
            ),
        };
        let fuel_scale = get_scale_of_resource(self.prev_fuel_scale, host, &*self.fuel_tank);
        let steam_scale = get_scale_of_resource(
            self.prev_heated_coolant_scale,
            host,
            &*self.heated_coolant_tank,
        );
        let waste_scale = get_scale_of_resource(self.prev_waste_scale, host, &*self.waste_tank);
        if burning != self.client_burning
            || scale_changed(coolant_scale, self.prev_coolant_scale)
            || scale_changed(fuel_scale, self.prev_fuel_scale)
            || scale_changed(steam_scale, self.prev_heated_coolant_scale)
            || scale_changed(waste_scale, self.prev_waste_scale)
        {
            needs_packet = true;
            self.prev_coolant_scale = coolant_scale;
            self.prev_fuel_scale = fuel_scale;
            self.prev_heated_coolant_scale = steam_scale;
            self.prev_waste_scale = waste_scale;
            self.client_burning = burning;
        }

        // A tank, the capacitor or the reactor's own fields marked it dirty.
        if self.save_listener.is_dirty() {
            self.save_listener.reset();
            self.base.mark_for_save();
        }
        Ok((needs_packet, comparator_valves))
    }

    /// The part of the tick Java runs *outside* its transaction: `handleDamage` and
    /// `radiateEntities`.
    ///
    /// Both draw from the level's own stream, so they need the level and are kept apart from
    /// [`tick_contents`](Self::tick_contents), which is everything a host and a transaction can do
    /// on their own.
    pub fn tick_world(&mut self, host: &mut dyn ServerHost, level: LevelRef) {
        self.handle_damage(host, level);
        self.radiate_entities(host, level);
    }

    /// `onCreated`'s work that needs a host: the mean ambient temperature, the heat capacity from
    /// the frame blocks, and the hot zone the radiation pass looks in.
    ///
    /// E8's `MultiblockData::on_created` takes no host, so the tile's first tick does this, exactly
    /// as package E9's boiler does. Volume-derived capacities come from
    /// [`set_volume`](Self::set_volume) in the same call.
    fn created_work(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), HeatError> {
        if self.created {
            return Ok(());
        }
        let level = self.level();
        let locations: Vec<BlockPos> = self.base.locations.iter().copied().collect();
        let ambient = average_ambient_temperature(host, level, locations.into_iter());
        self.ambient.store(ambient.to_bits(), Ordering::Relaxed);
        let wanted =
            self.config.fission_casing_heat_capacity.get() * self.base.locations.len() as f64;
        if wanted >= 1.0 {
            self.heat_capacitor
                .update_heat_and_capacity(wanted, host, Some(tx))?;
        }
        self.temperature = self.heat_capacitor.temperature(host);
        self.created = true;
        self.set_volume(self.base.volume());
        let min = self.base.min_pos();
        let max = self.base.max_pos();
        // `AABB.encapsulatingFullBlocks(min.offset(1, 1, 1), max.offset(-1, -1, -1))`: the inner
        // block box, whose far face is one past the last inner block.
        self.hot_zone = Some(([min.x + 1, min.y + 1, min.z + 1], [max.x, max.y, max.z]));
        Ok(())
    }

    /// The level the structure is in, for `calculateAverageAmbientTemperature`. The reactor keeps
    /// the level its block entity ticks in; see [`Self::set_level`].
    fn level(&self) -> Option<LevelRef> {
        self.level
    }

    /// Tells the data which level it lives in, which Java's `world` parameter carries into every
    /// call. The tile sets it before its first tick.
    pub fn set_level(&mut self, level: Option<LevelRef>) {
        self.level = level;
    }

    /// `simulateEnvironment` (`FissionReactorMultiblockData.java:278-283`): applies
    /// `-tempToTransfer * heatCapacity` joules to the capacitor and returns
    /// `Math.max(tempToTransfer, 0)` in Kelvin.
    pub fn simulate_environment(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<f64, mod_api::InvalidTransactionContext> {
        let temperature = self.heat_capacitor.temperature(host);
        let capacity = self.heat_capacitor.heat_capacity(host);
        let inv_conduction = mekanism_api::heat::AIR_INVERSE_COEFFICIENT
            + (math::INVERSE_INSULATION_COEFFICIENT + math::INVERSE_CONDUCTION_COEFFICIENT);
        let temp_to_transfer = (temperature - self.ambient()) / inv_conduction;
        self.heat_capacitor
            .handle_heat(host, -temp_to_transfer * capacity, tx)?;
        Ok(temp_to_transfer.max(0.0))
    }
}

// ---------------------------------------------------------------------------------------------
// The tick's steps
// ---------------------------------------------------------------------------------------------

impl FissionReactorMultiblockData {
    /// `burnFuel` (`FissionReactorMultiblockData.java:496-527`): take up to `rateLimit` of fissile
    /// fuel out of the tank, turn it into heat and push the matching waste out.
    ///
    /// Returns any overflow radioactivity (Sv) to release once the enclosing tick's container
    /// writes succeed. The partial millibucket lives in `burnRemaining` and `partialWaste`, both
    /// of which the save keeps, so a reactor that is broken mid-burn keeps its fraction.
    fn burn_fuel(
        &mut self,
        host: &mut dyn ServerHost,
        waste: &ChemicalResource,
        tx: &TransactionContext,
    ) -> Result<f64, mekanism_api::resource::TransferError> {
        let last_partial_waste = self.partial_waste;
        let last_burn_remaining = self.burn_remaining;
        let stored_fuel = self.fuel_tank.amount_as_long() as f64 + self.burn_remaining;
        let to_burn = math::burn_amount(self.rate_limit, stored_fuel, self.max_burn_rate());
        let stored_fuel = stored_fuel - to_burn;
        let fuel = self.fuel_tank.resource();
        let capacity = self.fuel_tank.capacity_as_long(host, fuel.as_ref());
        let amount = math::fuel_after_burn(stored_fuel, capacity);
        let next_burn_remaining = stored_fuel % 1.0;

        if let Some(fuel) = fuel {
            let stack = LargeResourceStack::of(fuel, amount.max(0))
                .map_err(mekanism_api::resource::LargeStackError::from)?;
            self.fuel_tank.set_contents(stack, Some((host, tx)))?;
        }
        self.heat_capacitor.handle_heat(
            host,
            to_burn * f64::from(self.config.energy_per_fission_fuel.get()),
            tx,
        )?;

        // Handle the waste (`FissionReactorMultiblockData.java:507-521`).
        let mut next_partial_waste = self.partial_waste + to_burn;
        let new_waste = math::floor(next_partial_waste);
        let mut overflow_radiation = 0.0;
        if new_waste > 0 {
            next_partial_waste %= 1.0;
            let not_inserted = new_waste
                - self
                    .waste_tank
                    .insert(waste, new_waste, host, tx, AutomationType::Internal)?;
            if not_inserted > 0 && is_radiation_enabled() {
                // The chemical's own radioactivity, not the stack's: the stack would multiply it
                // by its amount a second time.
                let radioactivity = waste.radioactivity(host);
                if radioactivity > 0.0 {
                    overflow_radiation = f64::from(not_inserted) * radioactivity;
                }
            }
        }

        self.burn_remaining = next_burn_remaining;
        self.partial_waste = next_partial_waste;
        self.last_burn_rate = to_burn;
        if !math::equal(last_partial_waste, self.partial_waste)
            || !math::equal(last_burn_remaining, self.burn_remaining)
        {
            self.base.mark_for_save();
        }
        Ok(overflow_radiation)
    }

    /// `handleCoolant` (`FissionReactorMultiblockData.java:436-494`): boil water (or cool a cooled
    /// coolant with the case's heat) into the heated coolant tank inside a nested transaction so a
    /// short extraction rolls back cleanly.
    fn handle_coolant(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), mekanism_api::resource::TransferError> {
        use mekanism_capabilities::merged::CurrentType;
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::InvalidTransactionContext.into());
        }
        let current_type = self.coolant_tank.current_type();
        if current_type == CurrentType::Empty {
            self.last_boil_rate = 0;
            return Ok(());
        }
        let heat = self.coolant_tank_heat(host);
        let (conductivity, enthalpy, heated) = match current_type {
            CurrentType::Fluid => {
                // Java writes `lastBurnRate = 0` here rather than `lastBoilRate`; the port keeps
                // Mekanism's line as it is (`FissionReactorMultiblockData.java:453`).
                let Some(steam) = ChemicalResource::parse(chemical_ids::STEAM) else {
                    self.last_burn_rate = 0.0;
                    return Ok(());
                };
                (
                    math::WATER_CONDUCTIVITY,
                    math::water_coolant_enthalpy(
                        mekanism_multiblocks::boiler::water_thermal_enthalpy(),
                        mekanism_multiblocks::boiler::STEAM_ENERGY_EFFICIENCY,
                    ),
                    steam,
                )
            }
            CurrentType::Chemical => {
                let Some(resource) = self.coolant_tank.chemical_tank().resource() else {
                    self.last_boil_rate = 0;
                    return Ok(());
                };
                let Some(coolant) = resource.cooled_coolant(host) else {
                    self.last_boil_rate = 0;
                    return Ok(());
                };
                let Some(heated) = ChemicalResource::of(coolant.other_variant().clone()) else {
                    self.last_boil_rate = 0;
                    return Ok(());
                };
                (coolant.conductivity(), coolant.thermal_enthalpy(), heated)
            }
            CurrentType::Empty => return Ok(()),
        };
        let stored = match current_type {
            CurrentType::Fluid => self.coolant_tank.fluid_tank().amount_as_int(),
            _ => self.coolant_tank.chemical_tank().amount_as_int(),
        };
        let case_coolant_heat = math::case_coolant_heat(heat, conductivity);
        let to_boil = math::clamp_coolant_heated(case_coolant_heat, enthalpy, stored);
        self.last_boil_rate = to_boil;
        if to_boil <= 0 {
            return Ok(());
        }
        // `FissionReactorMultiblockData.java:472-484`: open nested `subTransaction` so a short
        // coolant extraction aborts without leaking partial drains.
        let coolant_tank = Arc::clone(&self.coolant_tank);
        let heated_coolant_tank = Arc::clone(&self.heated_coolant_tank);
        let heat_capacitor = Arc::clone(&self.heat_capacitor);
        let sub = host.transaction(
            |host, sub_tx| -> Result<i32, Result<(), mekanism_api::resource::TransferError>> {
                let extracted = match current_type {
                    CurrentType::Fluid => {
                        let tank = coolant_tank.fluid_tank();
                        if let Some(resource) = tank.resource() {
                            tank.extract(&resource, to_boil, host, sub_tx, AutomationType::Internal)
                                .map_err(Err)?
                        } else {
                            0
                        }
                    }
                    _ => {
                        let tank = coolant_tank.chemical_tank();
                        if let Some(resource) = tank.resource() {
                            tank.extract(&resource, to_boil, host, sub_tx, AutomationType::Internal)
                                .map_err(Err)?
                        } else {
                            0
                        }
                    }
                };
                if extracted != to_boil {
                    return Err(Ok(()));
                }
                // The excess steam is vented: Java does not check that all of it fits
                // (`FissionReactorMultiblockData.java:475-476`).
                heated_coolant_tank
                    .insert(&heated, to_boil, host, sub_tx, AutomationType::Internal)
                    .map_err(Err)?;
                let case_coolant_heat = f64::from(to_boil) * enthalpy;
                heat_capacitor
                    .handle_heat(host, -case_coolant_heat, sub_tx)
                    .map_err(|err| Err(err.into()))?;
                Ok(to_boil)
            },
        );
        match sub {
            Ok(boiled) => {
                self.last_boil_rate = boiled;
                Ok(())
            }
            Err(TransactionError::Aborted(Ok(()))) => {
                // Failed to actually boil.
                self.last_boil_rate = 0;
                Ok(())
            }
            Err(TransactionError::Aborted(Err(err))) => Err(err),
            Err(
                TransactionError::InvalidContext
                | TransactionError::Unavailable
                | TransactionError::CommitRefused,
            ) => Err(mod_api::InvalidTransactionContext.into()),
        }
    }

    /// `handleCoolant`'s `heat`: `boilEfficiency · (heat - BASE_BOIL_TEMP · heatCapacity)`.
    fn coolant_tank_heat(&mut self, host: &mut dyn ServerHost) -> f64 {
        let boil_efficiency = self.boil_efficiency();
        let heat = self.heat_capacitor.heat(host);
        let capacity = self.heat_capacitor.heat_capacity(host);
        math::coolant_heat(boil_efficiency, heat, capacity)
    }
}

// ---------------------------------------------------------------------------------------------
// Damage, the meltdown and radiation
// ---------------------------------------------------------------------------------------------

impl FissionReactorMultiblockData {
    /// `handleDamage` (`FissionReactorMultiblockData.java:325-357`): grow or repair the damage,
    /// and decide whether this is a meltdown.
    ///
    /// The order is Java's, and matters for the RNG: the roll happens only when the damage is over
    /// 100 and the case is still above 1 200 K, and only when the reactor is not already
    /// force-disabled with meltdowns on.
    fn handle_damage(&mut self, host: &mut dyn ServerHost, level: LevelRef) {
        let last_damage = self.reactor_damage;
        let temperature = self.heat_capacitor.temperature(host);
        self.temperature = temperature;
        self.reactor_damage = math::apply_damage(self.reactor_damage, temperature);
        if math::can_melt_down(self.reactor_damage, temperature) {
            if self.is_force_disabled() && self.config.fission_meltdowns_enabled.get() {
                // Meltdowns were off when this reactor should have melted down; now that they are
                // on it melts down immediately.
                self.set_force_disable(false);
                self.create_meltdown(host, level);
            } else {
                let chance = math::meltdown_chance(
                    self.reactor_damage,
                    self.config.fission_meltdown_chance.get(),
                );
                if level
                    .with_random(host, |rng| rng.next_double())
                    .is_some_and(|roll| roll < chance)
                {
                    if self.config.fission_meltdowns_enabled.get() {
                        self.create_meltdown(host, level);
                    } else {
                        self.set_force_disable(true);
                    }
                }
            }
        } else if math::can_clear_force_disable(self.reactor_damage, temperature) {
            // A safe temperature and damage level let the reactor run again.
            self.set_force_disable(false);
        }
        if !math::equal(self.reactor_damage, last_damage) {
            self.base.mark_for_save();
        }
    }

    /// `createMeltdown` (`FissionReactorMultiblockData.java:359-362`): start a meltdown over the
    /// reactor's own box.
    ///
    /// Java hands the level's `MELTDOWN_DATA` attachment the bounds, the capacitor's heat as the
    /// magnitude, the explosion chance and the configured radius. The reactor's own reaction to the
    /// blast (`meltdownHappened`) is Java's `BlockMekanism.onBlockExploded`: it runs when the blast
    /// destroys one of the reactor's blocks, and only for a blast that names this multiblock.
    /// Sunrise's `LevelRef::explode` carries no such name and gives a block hook no way to read one,
    /// so the port runs the transactional reset first and only queues the meltdown blast once the
    /// reset commits (`docs/gaps/port-p49.md`).
    fn create_meltdown(&mut self, host: &mut dyn ServerHost, level: LevelRef) {
        let Some(radiation) = self.radiation.clone() else {
            return;
        };
        let Some(heat) = self.heat_or_none(host) else {
            return;
        };
        let radius = self.config.fission_meltdown_radius.get();
        let bounds = self.base.bounds();
        let Some(id) = self.base.inventory_id else {
            log::error!("Formed fission reactor has no inventory ID");
            return;
        };
        let cuboid = MeltdownCuboid::new(bounds.min_pos(), bounds.max_pos());
        if let Err(error) = host.transaction(|host, tx| self.meltdown_happened(host, level, tx)) {
            log::error!("Failed to reset fission reactor {id} after meltdown: {error:?}");
            return;
        }
        radiation.create_meltdown(
            host,
            level,
            Meltdown::new(cuboid, heat, math::EXPLOSION_CHANCE, radius, id),
        );
    }

    /// The capacitor's stored heat, if it can be read (`heatCapacitor.getHeat()`).
    fn heat_or_none(&self, host: &mut dyn ServerHost) -> Option<f64> {
        let heat = self.heat_capacitor.heat(host);
        heat.is_finite().then_some(heat)
    }

    /// `meltdownHappened` (`FissionReactorMultiblockData.java:365-398`): what the reactor does
    /// when its own blocks are blown up.
    ///
    /// Transactional safety (A1 audit): every radioactive tank clear, the heated-coolant clear, and
    /// the heat reset execute inside a nested sub-transaction. If any clear or reset fails, the
    /// sub-transaction rolls back every prior tank mutation, leaves all reactor scalars intact, and
    /// emits no radiation dose. Once cleared and committed, a repeat call observes empty tanks and
    /// zero `partial_waste`, so it cannot emit a second radiation dose.
    pub fn meltdown_happened(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        tx: &TransactionContext,
    ) -> Result<(), HeatError> {
        self.meltdown_happened_inner(host, level, tx, None)
            .map_err(|err| match err {
                MeltdownError::Heat(heat) => heat,
                MeltdownError::Cache(_) => HeatError::InvalidTransaction,
            })
    }

    /// Like [`Self::meltdown_happened`], also force-syncing `cache` inside the same nested
    /// transaction (`FissionReactorMultiblockData.java:390-395`) so a cache-sync error rolls back
    /// the clears, scalars and radiation release together.
    pub fn meltdown_happened_with_cache(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        tx: &TransactionContext,
        cache: Option<&mut crate::cache::FissionReactorCache>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.meltdown_happened_inner(host, level, tx, cache)
            .map_err(|err| match err {
                MeltdownError::Heat(heat) => Box::new(heat) as _,
                MeltdownError::Cache(cache_err) => cache_err,
            })
    }

    fn meltdown_happened_inner(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        tx: &TransactionContext,
        cache: Option<&mut crate::cache::FissionReactorCache>,
    ) -> Result<(), MeltdownError> {
        if !self.base.is_formed() {
            return Ok(());
        }
        if !host.transaction_matches(Some(tx)) {
            return Err(MeltdownError::Heat(HeatError::InvalidTransaction));
        }
        let saved_scalars = (
            self.active,
            self.reactor_damage,
            self.burn_remaining,
            self.partial_waste,
            self.temperature,
            self.redstone_level,
        );
        let post_damage = self.config.fission_post_meltdown_damage.get();
        let ambient = self.ambient();
        let rad_mult = self.config.fission_meltdown_radiation_multiplier.get();
        let manager = if is_radiation_enabled() {
            self.manager()
        } else {
            None
        };

        let sub = host.transaction(
            |host,
             sub_tx|
             -> Result<
                Option<(Arc<mekanism_radiation::manager::RadiationManagerImpl>, f64)>,
                MeltdownError,
            > {
                let release = if let Some(manager) = manager.clone() {
                    let fuel = clear_radioactive_tank(host, sub_tx, &*self.fuel_tank)
                        .map_err(MeltdownError::Heat)?;
                    let waste_type = self.waste_type_radioactivity(host);
                    let waste =
                        waste_type * (self.waste_tank.amount_as_long() as f64 + self.partial_waste);
                    if waste_type != 0.0 {
                        clear_tank_exact(host, sub_tx, &*self.waste_tank)
                            .map_err(MeltdownError::Heat)?;
                    }
                    let coolant_chem = clear_radioactive_tank(
                        host,
                        sub_tx,
                        self.coolant_tank.chemical_tank().as_ref(),
                    )
                    .map_err(MeltdownError::Heat)?;
                    let heated = clear_radioactive_tank(host, sub_tx, &*self.heated_coolant_tank)
                        .map_err(MeltdownError::Heat)?;
                    let radiation = (fuel + waste + coolant_chem + heated) * rad_mult;
                    Some((manager, radiation))
                } else {
                    None
                };
                // The heated coolant did not survive the meltdown
                // (`FissionReactorMultiblockData.java:378-379`).
                clear_tank_exact(host, sub_tx, &*self.heated_coolant_tank)
                    .map_err(MeltdownError::Heat)?;
                let capacity = self.heat_capacitor.heat_capacity(host);
                self.heat_capacitor
                    .set_heat((capacity * ambient).max(0.0), Some((host, sub_tx)))
                    .map_err(MeltdownError::Heat)?;

                // Stage post-meltdown scalars so an optional `cache.sync` sees the reset values;
                // restored below if the sub-transaction aborts.
                self.active = false;
                self.reactor_damage = post_damage;
                self.burn_remaining = 0.0;
                self.partial_waste = 0.0;
                self.temperature = self.heat_capacitor.temperature(host);
                self.redstone_level = fuel_redstone_level(host, &*self.fuel_tank);

                if let Some(cache) = cache {
                    cache
                        .sync(self, host, sub_tx)
                        .map_err(MeltdownError::Cache)?;
                }
                Ok(release)
            },
        );

        let release = match sub {
            Ok(release) => release,
            Err(error) => {
                (
                    self.active,
                    self.reactor_damage,
                    self.burn_remaining,
                    self.partial_waste,
                    self.temperature,
                    self.redstone_level,
                ) = saved_scalars;
                return Err(match error {
                    TransactionError::Aborted(inner) => inner,
                    TransactionError::InvalidContext
                    | TransactionError::Unavailable
                    | TransactionError::CommitRefused => {
                        MeltdownError::Heat(HeatError::InvalidTransaction)
                    }
                });
            }
        };

        if let Some((manager, radiation)) = release
            && radiation > 0.0
        {
            manager.radiate_pos(host, level, self.center(), radiation);
        }
        // Mark dirty so the manager's end-of-tick pass syncs the cache if no explicit cache was
        // passed (`docs/gaps/port-p49.md`).
        self.base.mark_for_save();
        Ok(())
    }

    fn waste_type_radioactivity(&self, host: &dyn Host) -> f64 {
        self.waste_tank
            .resource()
            .or_else(|| ChemicalResource::parse(chemical_ids::NUCLEAR_WASTE))
            .map_or(0.0, |waste| waste.radioactivity(host))
    }

    fn waste_tank_radioactivity(&self, host: &dyn Host) -> f64 {
        self.waste_type_radioactivity(host)
            * (self.waste_tank.amount_as_long() as f64 + self.partial_waste)
    }

    /// `radiateEntities`: once a second, dose everything inside the reactor's hot zone.
    fn radiate_entities(&mut self, host: &mut dyn ServerHost, level: LevelRef) {
        let Some((min, max)) = self.hot_zone else {
            return;
        };
        if !is_radiation_enabled() || !self.is_burning() {
            return;
        }
        if !level
            .with_random(host, |rng| rng.next_int())
            .is_some_and(math::radiation_roll_hits)
        {
            return;
        }
        let baseline =
            self.manager()
                .map_or(mekanism_api::radiation::BASELINE_RADIATION, |manager| {
                    mekanism_api::radiation::RadiationManager::baseline_radiation(manager.as_ref())
                });
        let waste_radiation = self.waste_tank_radioactivity(host);
        let magnitude = math::entity_radiation_magnitude(self.last_burn_rate, waste_radiation);
        if magnitude <= baseline {
            return;
        }
        let Some(manager) = self.manager() else {
            return;
        };
        let mut entities = Vec::new();
        let bounds = (
            [f64::from(min[0]), f64::from(min[1]), f64::from(min[2])],
            [f64::from(max[0]), f64::from(max[1]), f64::from(max[2])],
        );
        if let Err(error) = level.visit_entities_in(host, bounds.0, bounds.1, &mut |entity| {
            entities.push(entity);
            std::ops::ControlFlow::Continue(())
        }) {
            log::error!("Failed to query entities in fission reactor: {error:?}");
            return;
        }
        for entity in entities {
            if let Some(living) = host.living(entity) {
                manager.radiate_entity(host, living, magnitude);
            }
        }
    }

    /// The radiation manager, when the mod installed package B4.
    fn manager(&self) -> Option<Arc<mekanism_radiation::manager::RadiationManagerImpl>> {
        self.radiation
            .as_ref()
            .and_then(|package| package.manager())
    }

    /// `getBounds().getCenter()`: the middle of the structure, rounded down on each axis.
    pub fn center(&self) -> BlockPos {
        let min = self.base.min_pos();
        let max = self.base.max_pos();
        BlockPos::new(
            (min.x + max.x) / 2,
            (min.y + max.y) / 2,
            (min.z + max.z) / 2,
        )
    }
}

enum MeltdownError {
    Heat(HeatError),
    Cache(Box<dyn std::error::Error + Send + Sync>),
}

/// Clears `tank` inside `tx` and verifies it became empty (`ContainerType.CHEMICAL.clearContents`,
/// transactional A1 audit boundary).
fn clear_tank_exact(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    tank: &dyn ChemicalTank,
) -> Result<(), HeatError> {
    tank.set_contents(LargeResourceStack::empty(), Some((host, tx)))?;
    if !tank.is_empty() {
        return Err(HeatError::InvalidTransaction);
    }
    Ok(())
}

/// `getTankRadioactivityAndDump` (`FissionReactorMultiblockData.java:424-434`): reads a tank's
/// radioactivity and clears it inside `tx` only when radioactive.
fn clear_radioactive_tank(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    tank: &dyn ChemicalTank,
) -> Result<f64, HeatError> {
    if tank.is_empty() {
        return Ok(0.0);
    }
    let radioactivity = tank
        .resource()
        .map_or(0.0, |resource| resource.radioactivity(host))
        * tank.amount_as_long() as f64;
    if radioactivity > 0.0 {
        clear_tank_exact(host, tx, tank)?;
        return Ok(radioactivity);
    }
    Ok(0.0)
}

/// `ContainerType.CHEMICAL.getRedstoneSignalFromContainer(fuelTank)`, which is the reactor's
/// comparator level.
fn fuel_redstone_level(host: &dyn Host, tank: &dyn ChemicalTank) -> i32 {
    let fill = tank.amount_as_long();
    if fill <= 0 {
        return 0;
    }
    let resource = tank.resource();
    let capacity = tank.capacity_as_long(host, resource.as_ref());
    if capacity <= 0 {
        return 0;
    }
    let proportion = ((fill as f32) / (capacity as f32)).min(1.0);
    mekanism_components::lerp_discrete(proportion, 0, 15)
}

fn fluid_name(host: &dyn Host, resource: &FluidResource) -> Option<Identifier> {
    match resource.fluid() {
        FluidIdentity::Resolved(key) => match Identifier::parse(key.id(host)?) {
            Ok(id) => Some(id),
            Err(error) => {
                log::error!("Invalid fluid registry identifier: {error:?}");
                None
            }
        },
        FluidIdentity::Unresolved(unresolved) => Some(unresolved.id().clone()),
        _ => None,
    }
}

/// `FissionReactorMultiblockData.java:168`: `fluid -> fluid.is(FluidTags.WATER)`.
///
/// Queries the `minecraft:water` fluid tag on `host` when the fluid registry tag table is
/// populated, falling back to exact `minecraft:water` identity on tagless test hosts.
fn is_water(host: &dyn Host, resource: &FluidResource) -> bool {
    let Some(name) = fluid_name(host, resource) else {
        return false;
    };
    if let Some(entry) = host.registry_entry("minecraft:fluid", name.as_str())
        && let Some(in_tag) = host.registry_entry_in_tag(&entry, "minecraft:water")
    {
        return in_tag;
    }
    name.as_str() == "minecraft:water"
}

// ---------------------------------------------------------------------------------------------
// The framework's view
// ---------------------------------------------------------------------------------------------

impl MultiblockData for FissionReactorMultiblockData {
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

    /// The framework's half of Java's `tick` (`super.tick(world)`): the valves.
    ///
    /// The container half is [`tick_server`](Self::tick_server), which the tile calls with the host,
    /// exactly as package E9's multiblocks split it.
    fn tick(&mut self) -> bool {
        self.form.sync(self.base.is_formed());
        self.apply_pending_state();
        self.base_mut().valves.tick()
    }

    /// `onCreated`'s host-free half: the shape-derived capacities and the hot zone.
    ///
    /// Java also averages the ambient temperature and resizes the heat capacitor here, which need a
    /// host; the first [`tick_server`](Self::tick_server) does those.
    fn on_created(&mut self) {
        self.created = false;
        self.set_volume(self.base.volume());
        let min = self.base.min_pos();
        let max = self.base.max_pos();
        self.hot_zone = Some(([min.x + 1, min.y + 1, min.z + 1], [max.x, max.y, max.z]));
    }

    /// `getMultiblockRedstoneLevel`: the fuel tank's comparator level, cached by the last tick that
    /// had a host (the framework asks this host-free).
    fn redstone_level(&self) -> i32 {
        self.redstone_level
    }

    /// `writeUpdateTag`: the four gauge scales, the valves and the assemblies.
    ///
    /// The four tanks' contents are Java's too, but a resource needs a host to be encoded and this
    /// hook has none: [`write_contents_tag`](Self::write_contents_tag) writes them, and the tile
    /// calls it on the same tag (`docs/gaps/port-f2a.md`).
    fn write_update_tag(&self, tag: &mut Compound) {
        self.base.write_update_tag(tag);
        tag.insert(
            JavaString::from(keys::SCALE),
            Tag::Float(self.prev_coolant_scale.to_bits()),
        );
        tag.insert(
            JavaString::from(keys::SCALE_ALT),
            Tag::Float(self.prev_fuel_scale.to_bits()),
        );
        tag.insert(
            JavaString::from(keys::SCALE_ALT_2),
            Tag::Float(self.prev_heated_coolant_scale.to_bits()),
        );
        tag.insert(
            JavaString::from(keys::SCALE_ALT_3),
            Tag::Float(self.prev_waste_scale.to_bits()),
        );
        self.base.valves.write_valves(tag);
        if !self.assemblies.is_empty() {
            tag.insert(
                JavaString::from(keys::ASSEMBLIES),
                Tag::List(self.assemblies.iter().map(FormedAssembly::to_tag).collect()),
            );
        }
    }

    /// `readUpdateTag`.
    fn read_update_tag(&mut self, tag: &Compound) {
        let volume = match tag.get(&JavaString::from(keys::VOLUME)) {
            Some(Tag::Int(volume)) => *volume,
            _ => 0,
        };
        self.prev_coolant_scale = read_float(tag, keys::SCALE).unwrap_or(0.0);
        self.prev_fuel_scale = read_float(tag, keys::SCALE_ALT).unwrap_or(0.0);
        self.prev_heated_coolant_scale = read_float(tag, keys::SCALE_ALT_2).unwrap_or(0.0);
        self.prev_waste_scale = read_float(tag, keys::SCALE_ALT_3).unwrap_or(0.0);
        self.base.read_update_tag(tag);
        self.apply_volume(volume);
        self.form.sync(self.base.is_formed());
        self.base.valves.read_valves(tag);
        self.assemblies.clear();
        if let Some(Tag::List(list)) = tag.get(&JavaString::from(keys::ASSEMBLIES)) {
            for entry in list {
                if let Some(assembly) = FormedAssembly::from_tag(entry) {
                    self.assemblies.push(assembly);
                }
            }
        }
    }
}

impl FissionReactorMultiblockData {
    /// Sets the volume and recomputes both coolant capacities unconditionally (`setVolume`), for the
    /// client's update tag, where the base has already overwritten the field.
    pub fn apply_volume(&mut self, volume: i32) {
        self.base.set_volume(volume);
        self.cooled_coolant_capacity.store(
            i64::from(volume) * self.config.fission_cooled_coolant_per_tank.get(),
            Ordering::Relaxed,
        );
        self.heated_coolant_capacity.store(
            i64::from(volume) * self.config.fission_heated_coolant_per_tank.get(),
            Ordering::Relaxed,
        );
    }

    /// `writeUpdateTag`'s four tank lines, for a caller that has a host.
    ///
    /// Java writes them in [`write_update_tag`](MultiblockData::write_update_tag) itself; the port's
    /// framework hook takes no host, so the tile adds them to the same tag.
    pub fn write_contents_tag(&self, host: &dyn Host, tag: &mut Compound) {
        mekanism_api::fluid::FluidResourceCodec.store_non_empty(
            host,
            tag,
            keys::FLUID,
            &self.coolant_tank.fluid_tank().as_stack(),
        );
        mekanism_api::chemical::ChemicalResourceCodec.store_non_empty(
            host,
            tag,
            keys::CHEMICAL,
            &self.fuel_tank.as_stack(),
        );
        mekanism_api::chemical::ChemicalResourceCodec.store_non_empty(
            host,
            tag,
            keys::CHEMICAL_STORED_ALT,
            &self.heated_coolant_tank.as_stack(),
        );
        mekanism_api::chemical::ChemicalResourceCodec.store_non_empty(
            host,
            tag,
            keys::CHEMICAL_STORED_ALT_2,
            &self.waste_tank.as_stack(),
        );
    }

    /// [`write_contents_tag`](Self::write_contents_tag)'s other direction.
    pub fn read_contents_tag(
        &self,
        host: &dyn Host,
        tag: &Compound,
    ) -> Result<(), mod_api::InvalidTransactionContext> {
        let fluid = mekanism_api::fluid::FluidResourceCodec.read_or_empty(host, tag, keys::FLUID);
        self.coolant_tank.fluid_tank().set_contents(fluid, None)?;
        let fuel =
            mekanism_api::chemical::ChemicalResourceCodec.read_or_empty(host, tag, keys::CHEMICAL);
        self.fuel_tank.set_contents(fuel, None)?;
        let heated = mekanism_api::chemical::ChemicalResourceCodec.read_or_empty(
            host,
            tag,
            keys::CHEMICAL_STORED_ALT,
        );
        self.heated_coolant_tank.set_contents(heated, None)?;
        let waste = mekanism_api::chemical::ChemicalResourceCodec.read_or_empty(
            host,
            tag,
            keys::CHEMICAL_STORED_ALT_2,
        );
        self.waste_tank.set_contents(waste, None)?;
        Ok(())
    }
}

/// `input.getFloatOr(key, fallback)`: a `Tag::Float`'s bits back to an `f32`.
fn read_float(tag: &Compound, key: &str) -> Option<f32> {
    match tag.get(&JavaString::from(key)) {
        Some(Tag::Float(bits)) => Some(f32::from_bits(*bits)),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod p49_tests {
    use super::*;
    use mekanism_api::datamaps::chemical::attribute::{
        ChemicalRadioactivity, CooledCoolant, HeatedCoolant,
    };
    use mekanism_api::heat::AMBIENT_TEMP;
    use mekanism_api::radiation::BASELINE_RADIATION;
    use mekanism_api::registries;
    use mekanism_helpers::math::voxel::VoxelCuboid;
    use mekanism_multiblock::valve::Valves;
    use mod_api::__private::game::BackendMutRefOf;
    use mod_api::__private::{SnapshotEntry, SnapshotJournalId};
    use mod_api::prelude::*;
    use mod_api::testing::{FakeHost, FakeJournal};
    use mod_api::{
        AttachmentError, AttachmentStore, AttachmentStoreRead, BiomeProperties,
        BlockCapabilitySite, BlockEntityRef, BlockEntityTypeKey, BlockKey, BlockSide, BlockState,
        BlockStateError, BlockUpdateFlags, DataMapError, FluidStack, InvalidTransactionContext,
        LegacyRandomSource, LevelHost, LevelReadError, LevelWriteError, ModEntry, PlayerRef,
        RandomDraw, Registrar, RegistrationContext, RegistryEntry, Text, TextFormError,
        TransactionLifecycle, TransactionScopeError, TransactionUnavailable,
    };
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::AtomicBool;

    struct RadMod(Arc<RadiationPackage>);

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for RadMod {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            self.0.register(r).expect("register radiation package");
        }
    }

    pub(crate) struct FissionTestHost {
        pub(crate) fake: FakeHost,
        pub(crate) fluid_tags: HashMap<String, HashSet<String>>,
        rng: LegacyRandomSource,
    }

    impl FissionTestHost {
        pub(crate) fn new(seed: i64) -> Self {
            Self {
                fake: FakeHost::new(),
                fluid_tags: HashMap::new(),
                rng: LegacyRandomSource::new(seed),
            }
        }
    }

    impl Host for FissionTestHost {
        fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
            Some(mod_api::__private::backend_ref(self))
        }
        fn is_client_side(&self) -> bool {
            self.fake.is_client_side()
        }
    }
    impl mod_api::Backend for FissionTestHost {}
    impl mod_api::BackendMut for FissionTestHost {}

    mod_api::impl_host_areas!(
        FissionTestHost,
        except(block_entities, config, entities, keys, mod_state, players)
    );
    mod_api::impl_backend_areas!(
        FissionTestHost,
        except(
            block_entities,
            block_states,
            data_maps,
            level_block_updates,
            level_blocks,
            level_ticking,
            level_worldgen
        )
    );
    mod_api::impl_server_host_areas!(FissionTestHost, except(mod_state));
    mod_api::impl_backend_mut_areas!(
        FissionTestHost,
        except(
            level_block_updates,
            level_blocks,
            level_ticking,
            mod_state,
            player_messages
        )
    );

    impl ConfigHost for FissionTestHost {
        fn dimension(&self) -> &'static str {
            self.fake.level.level().dimension_id()
        }
    }

    impl EntitiesHost for FissionTestHost {
        fn level(&self, dimension: &str) -> Option<LevelRef> {
            EntitiesHost::level(&self.fake, dimension)
        }
    }

    impl BlockEntitiesHost for FissionTestHost {
        fn block_entity(&self, level: LevelRef, pos: [i32; 3]) -> Option<BlockEntityRef> {
            <FakeHost as BlockEntitiesHost>::block_entity(&self.fake, level, pos)
        }
    }

    impl BlockEntitiesBackend for FissionTestHost {
        fn block_entity_kind(&self, entity: BlockEntityRef) -> Option<BlockEntityTypeKey> {
            <FakeHost as BlockEntitiesBackend>::block_entity_kind(&self.fake, entity)
        }
    }

    impl BlockStatesBackend for FissionTestHost {
        fn block_metadata_property(
            &self,
            _state: BlockState,
            _name: &str,
        ) -> Result<Option<&str>, BlockStateError> {
            Ok(None)
        }
    }

    impl PlayersHost for FissionTestHost {
        fn player(&self, uuid: u128) -> Option<PlayerRef> {
            self.fake.player(uuid)
        }
    }

    impl PlayerMessagesBackendMut for FissionTestHost {
        fn player_action_bar(
            &mut self,
            player: PlayerRef,
            line: Text,
        ) -> Result<bool, TextFormError> {
            <FakeHost as PlayerMessagesBackendMut>::player_action_bar(&mut self.fake, player, line)
        }
    }

    impl LevelBlocksBackend for FissionTestHost {
        fn level_block(&self, level: LevelRef, pos: [i32; 3]) -> Option<BlockKey> {
            <FakeHost as LevelBlocksBackend>::level_block(&self.fake, level, pos)
        }

        fn level_block_state(&self, level: LevelRef, pos: [i32; 3]) -> Option<BlockState> {
            <FakeHost as LevelBlocksBackend>::level_block_state(&self.fake, level, pos)
        }

        fn level_with_capability_site(
            &self,
            at: BlockSide,
            visit: &mut dyn FnMut(&dyn LevelHost, BlockCapabilitySite),
        ) -> Result<(), LevelReadError> {
            <FakeHost as LevelBlocksBackend>::level_with_capability_site(&self.fake, at, visit)
        }
    }

    impl LevelBlocksBackendMut for FissionTestHost {
        fn level_set_block_property(
            &mut self,
            level: LevelRef,
            _pos: [i32; 3],
            _key: &str,
            _value: &str,
            _flags: BlockUpdateFlags,
        ) -> Result<bool, LevelWriteError> {
            if level != self.fake.level.level() {
                return Err(LevelWriteError::Stale);
            }
            Ok(false)
        }
    }

    impl LevelBlockUpdatesBackend for FissionTestHost {
        fn transaction_abort_epoch(&self) -> u64 {
            <FakeHost as LevelBlockUpdatesBackend>::transaction_abort_epoch(&self.fake)
        }

        fn level_capability_generation(&self, level: LevelRef, pos: [i32; 3]) -> Option<u64> {
            <FakeHost as LevelBlockUpdatesBackend>::level_capability_generation(
                &self.fake, level, pos,
            )
        }
    }

    impl LevelBlockUpdatesBackendMut for FissionTestHost {
        fn level_register_capability_listener(
            &mut self,
            at: BlockSide,
        ) -> Option<(Arc<AtomicBool>, Arc<AtomicBool>)> {
            <FakeHost as LevelBlockUpdatesBackendMut>::level_register_capability_listener(
                &mut self.fake,
                at,
            )
        }

        fn level_invalidate_capabilities(&mut self, level: LevelRef, pos: [i32; 3]) -> bool {
            <FakeHost as LevelBlockUpdatesBackendMut>::level_invalidate_capabilities(
                &mut self.fake,
                level,
                pos,
            )
        }
    }

    impl LevelWorldgenBackend for FissionTestHost {
        fn level_biome_at(&self, _level: LevelRef, _pos: [i32; 3]) -> Option<String> {
            None
        }

        fn level_biome_properties(
            &self,
            _level: LevelRef,
            _biome: &str,
        ) -> Option<BiomeProperties> {
            None
        }
    }

    impl ModStateBackendMut for FissionTestHost {
        fn level_attachments(
            &mut self,
            level: LevelRef,
            visit: &mut dyn FnMut(&mut dyn AttachmentStore),
        ) -> Result<(), AttachmentError> {
            <FakeHost as ModStateBackendMut>::level_attachments(&mut self.fake, level, visit)
        }
    }

    impl KeysHost for FissionTestHost {
        fn registry_entry(&self, registry: &str, id: &str) -> Option<RegistryEntry> {
            if registry != "minecraft:fluid" || !self.fluid_tags.contains_key(id) {
                return None;
            }
            Some(RegistryEntry::new(
                Identifier::parse(registry).expect("registry id"),
                Identifier::parse(id).expect("entry id"),
            ))
        }

        fn registry_entry_in_tag(&self, entry: &RegistryEntry, tag: &str) -> Option<bool> {
            if entry.registry.as_str() != "minecraft:fluid" {
                return None;
            }
            Some(self.fluid_tags.get(entry.id.as_str())?.contains(tag))
        }
    }

    impl ModStateHost for FissionTestHost {
        fn attachments(&mut self) -> &mut dyn AttachmentStore {
            &mut self.fake.attachments
        }
        fn attachments_read(&self) -> &dyn AttachmentStoreRead {
            &self.fake.attachments
        }
    }

    impl ModStateServerHost for FissionTestHost {
        fn transaction_lifecycle(&self) -> TransactionLifecycle {
            if self.fake.journal.depth() == 0 {
                TransactionLifecycle::None
            } else {
                TransactionLifecycle::Open
            }
        }
    }

    impl DataMapsBackend for FissionTestHost {
        fn data_map_value(
            &self,
            registry: &str,
            entry: &str,
            map: &str,
        ) -> Result<Option<&Tag>, DataMapError> {
            self.fake.data_map_value(registry, entry, map)
        }

        fn data_map_entries(
            &self,
            registry: &str,
            map: &str,
        ) -> Result<&[(String, Tag)], DataMapError> {
            self.fake.data_map_entries(registry, map)
        }
    }

    impl LevelTickingBackend for FissionTestHost {}

    impl LevelTickingBackendMut for FissionTestHost {
        fn with_level_random(&mut self, level: LevelRef, draw: RandomDraw<'_>) {
            if level == self.fake.level.level() {
                draw.run(&mut self.rng);
            }
        }
    }

    impl ServerHost for FissionTestHost {
        fn backend_mut(&mut self) -> Option<mod_api::BackendMutRef<'_>> {
            Some(mod_api::BackendMutRef::of(self))
        }

        fn with_transaction_scope(
            &mut self,
            callback: &mut dyn for<'a> FnMut(
                &'a mut dyn ServerHost,
                &'a TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            FakeJournal::with_scope(
                self,
                |h| &mut h.fake.journal,
                |h| {
                    (
                        h.fake.players.clone(),
                        h.fake.level.clone(),
                        h.fake.menus.clone(),
                        h.fake.payloads.clone(),
                        h.fake.attachments.clone(),
                        h.fake.level_attachments.clone(),
                    )
                },
                |h, (players, level, menus, payloads, attachments, level_attachments)| {
                    h.fake.players = players;
                    h.fake.level = level;
                    h.fake.payloads = payloads;
                    h.fake.menus = menus;
                    h.fake.attachments.replace_contents(attachments);
                    h.fake.level_attachments = level_attachments;
                },
                callback,
            )
        }

        fn with_current_transaction_scope(
            &mut self,
            callback: &mut dyn for<'a> FnMut(&'a mut dyn ServerHost, &'a TransactionContext),
        ) -> Result<(), TransactionUnavailable> {
            FakeJournal::with_current_scope(self, |h| &h.fake.journal, callback)
        }

        fn transaction_matches(&self, tx: Option<&TransactionContext>) -> bool {
            self.fake.journal.matches(tx)
        }

        fn enlist_snapshot_journal(
            &mut self,
            tx: &TransactionContext,
            id: SnapshotJournalId,
            capture: &mut dyn FnMut() -> SnapshotEntry,
        ) -> Result<(), InvalidTransactionContext> {
            self.fake.journal.enlist_snapshot_journal(tx, id, capture)
        }
    }

    fn seed_chemical_maps(fake: &mut FakeHost) {
        // Derived from `chemical_attribute_radioactivity.json:3-5` & `chemical_attribute_cooled_coolant.json:3-6`.
        let waste_rad = ChemicalRadioactivity::new(0.01).unwrap();
        let plut_rad = ChemicalRadioactivity::new(0.02).unwrap();
        fake.data_maps.set(
            registries::keys::CHEMICAL,
            ChemicalRadioactivity::ID,
            &[
                (chemical_ids::NUCLEAR_WASTE, waste_rad.to_tag()),
                (chemical_ids::PLUTONIUM, plut_rad.to_tag()),
            ],
        );
        let cooled_sodium = CooledCoolant::new(
            Identifier::parse("mekanism:superheated_sodium").unwrap(),
            5.0,
            CooledCoolant::DEFAULT_CONDUCTIVITY,
        )
        .unwrap();
        let heated_sodium =
            HeatedCoolant::with_defaults(Identifier::parse("mekanism:sodium").unwrap(), 5.0)
                .unwrap();
        fake.data_maps.set(
            registries::keys::CHEMICAL,
            CooledCoolant::ID,
            &[("mekanism:sodium", cooled_sodium.to_tag())],
        );
        fake.data_maps.set(
            registries::keys::CHEMICAL,
            HeatedCoolant::ID,
            &[("mekanism:superheated_sodium", heated_sodium.to_tag())],
        );
    }

    fn formed_shell_reactor(
        config: Arc<GeneratorsConfig>,
        radiation: Option<Arc<RadiationPackage>>,
    ) -> FissionReactorMultiblockData {
        let mut reactor = FissionReactorMultiblockData::new(AMBIENT_TEMP, config, radiation);
        reactor.set_assemblies(1);
        reactor.set_surface_area(6);
        reactor.set_volume(27);
        reactor.base_mut().set_shape(Some(VoxelCuboid::new(
            BlockPos::new(0, 0, 0),
            BlockPos::new(2, 2, 2),
        )));
        // 3×3×3 shell has 26 frame positions (excluding center (1,1,1)):
        // heat capacity = 26 * 1_000 = 26_000 J/K (`GeneratorsConfig.java:161-162`).
        let mut locations = std::collections::HashSet::new();
        for x in 0..3 {
            for y in 0..3 {
                for z in 0..3 {
                    if (x, y, z) != (1, 1, 1) {
                        locations.insert(BlockPos::new(x, y, z));
                    }
                }
            }
        }
        reactor
            .base_mut()
            .adopt(locations, Default::default(), Valves::new());
        reactor.base_mut().inventory_id = Some(42);
        reactor.base_mut().set_formed_force(true);
        reactor.on_created();
        reactor
    }

    fn fluid_resource(id: &str) -> FluidResource {
        FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name(id).expect("fluid id"),
            amount: 1,
            components: None,
        })
    }

    /// Exact Java tick trace (`FissionReactorMultiblockData.java:201-248,278-283,436-527`,
    /// `GeneratorsConfig.java:159-189`, `chemical_attribute_radioactivity.json:3-5`):
    /// - Running tick 1 (below boiling): exact fuel burn, heat gain, radioactive waste acceptance,
    ///   Kelvin `last_environment_loss` (`(T - 300) / 20_010`), and comparator level.
    /// - Running tick 2 (heated above 373.15 K, fractional burn 0.5 mB): exact `burnRemaining`,
    ///   `partialWaste`, water boiling (`floor(caseHeat / 50)`), steam output, and Kelvin loss.
    /// - Stopped tick 3 (`active = false`): zero fuel burn, coolant still boils residual heat,
    ///   environment cools.
    /// - Full-waste tick 4 (`wasteTank` at 8_000 / 8_000): exact overflow radiation `1 * 0.01 = 0.01 Sv`
    ///   emitted at `center() = (1, 1, 1)`.
    #[test]
    fn exact_java_tick_trace_for_running_stopped_and_full_waste() {
        let package = Arc::new(RadiationPackage::with_seed(7));
        let mods: mod_api::Mods = vec![ModEntry::new(
            "mekanism",
            Box::new(RadMod(Arc::clone(&package))),
        )]
        .into();
        mod_api::testing::with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods).unwrap();
            let mut host = FissionTestHost::new(1);
            seed_chemical_maps(&mut host.fake);
            host.fluid_tags.insert(
                "minecraft:water".to_owned(),
                HashSet::from(["minecraft:water".to_owned()]),
            );
            host.fluid_tags.insert(
                "test:spring_water".to_owned(),
                HashSet::from(["minecraft:water".to_owned()]),
            );
            host.fluid_tags
                .insert("minecraft:lava".to_owned(), HashSet::new());

            let level = host.fake.level.level();
            let config = Arc::new(GeneratorsConfig::default());
            let mut reactor = formed_shell_reactor(config, Some(Arc::clone(&package)));

            // Verify `#minecraft:water` fluid tag validation (`FissionReactorMultiblockData.java:168`)
            // and `ChemicalAttributeValidator.ALWAYS_ALLOW` on radioactive waste (`:177`).
            let water = fluid_resource("minecraft:water");
            let spring_water = fluid_resource("test:spring_water");
            let lava = fluid_resource("minecraft:lava");
            let fuel = ChemicalResource::parse(chemical_ids::FISSILE_FUEL).unwrap();
            let waste = ChemicalResource::parse(chemical_ids::NUCLEAR_WASTE).unwrap();
            assert!(reactor.coolant_tank.fluid_tank().is_valid(&host, &water));
            assert!(
                reactor
                    .coolant_tank
                    .fluid_tank()
                    .is_valid(&host, &spring_water)
            );
            assert!(!reactor.coolant_tank.fluid_tank().is_valid(&host, &lava));
            assert!(reactor.waste_tank.is_valid(&host, &waste));

            host.transaction(|host, tx| -> Result<(), ()> {
                reactor.sync_form();
                assert_eq!(
                    reactor
                        .fuel_tank
                        .insert(&fuel, 100, host, tx, AutomationType::External)
                        .unwrap(),
                    100
                );
                assert_eq!(
                    reactor
                        .coolant_tank
                        .fluid_tank()
                        .insert(&water, 100_000, host, tx, AutomationType::External)
                        .unwrap(),
                    100_000
                );
                Ok(())
            })
            .unwrap();

            reactor.set_rate_limit(1.0);
            reactor.set_active(true);
            let mut outputs: Outputs<dyn ResourceHandler<ChemicalResource>, FissionPortMode> =
                Outputs::new();

            // Tick 1 (running, below 373.15 K):
            // heat = 26_000 * 300 + 1_000_000 = 8_800_000 J (T = 338.46153846153845 K)
            // boil = 0; tempToTransfer = (338.46153846153845 - 300) / 20_010
            host.transaction(|host, tx| -> Result<(), ()> {
                let needs = reactor.tick_server(host, level, tx, &mut outputs).unwrap();
                assert!(needs, "transition to burning sends update packet");
                Ok(())
            })
            .unwrap();
            let expected_t1_before_env = 8_800_000.0 / 26_000.0;
            let expected_loss1_k = (expected_t1_before_env - 300.0) / 20_010.0;
            let expected_heat1 = 8_800_000.0 - expected_loss1_k * 26_000.0;
            assert_eq!(reactor.fuel_tank.amount_as_long(), 99);
            assert_eq!(reactor.burn_remaining, 0.0);
            assert_eq!(reactor.waste_tank.amount_as_long(), 1);
            assert_eq!(reactor.partial_waste, 0.0);
            assert_eq!(reactor.last_burn_rate, 1.0);
            assert_eq!(reactor.last_boil_rate, 0);
            assert!((reactor.last_environment_loss - expected_loss1_k).abs() < 1e-12);
            assert!((reactor.heat_capacitor.heat(&mut host) - expected_heat1).abs() < 1e-6);
            assert!((reactor.temperature() - expected_heat1 / 26_000.0).abs() < 1e-9);
            assert_eq!(reactor.reactor_damage, 0.0);

            // Tick 2 (running at 473.15 K with rate_limit = 0.5 mB/t):
            // heat before boil = 473.15 * 26_000 + 500_000 = 12_801_900 J
            // heat_avail = 1.0 * (12_801_900 - 373.15 * 26_000) = 3_100_000 J
            // caseCoolantHeat = 3_100_000 * 0.5 = 1_550_000 J; enthalpy = 10 / 0.2 = 50 J/mB
            // toBoil = floor(1_550_000 / 50) = 31_000 mB -> water = 69_000, steam = 31_000
            // heat after boil = 12_801_900 - 31_000 * 50 = 11_251_900 J
            reactor
                .heat_capacitor
                .set_heat(473.15 * 26_000.0, None)
                .unwrap();
            reactor.set_rate_limit(0.5);
            host.transaction(|host, tx| -> Result<(), ()> {
                reactor.tick_server(host, level, tx, &mut outputs).unwrap();
                Ok(())
            })
            .unwrap();
            let expected_t2_before_env = 11_251_900.0 / 26_000.0;
            let expected_loss2_k = (expected_t2_before_env - 300.0) / 20_010.0;
            let expected_heat2 = 11_251_900.0 - expected_loss2_k * 26_000.0;
            assert_eq!(reactor.fuel_tank.amount_as_long(), 98);
            assert_eq!(reactor.burn_remaining, 0.5);
            assert_eq!(reactor.waste_tank.amount_as_long(), 1);
            assert_eq!(reactor.partial_waste, 0.5);
            assert_eq!(reactor.last_burn_rate, 0.5);
            assert_eq!(reactor.last_boil_rate, 31_000);
            assert_eq!(reactor.coolant_tank.fluid_tank().amount_as_long(), 69_000);
            assert_eq!(reactor.heated_coolant_tank.amount_as_long(), 31_000);
            assert!((reactor.last_environment_loss - expected_loss2_k).abs() < 1e-12);
            assert!((reactor.heat_capacitor.heat(&mut host) - expected_heat2).abs() < 1e-6);

            // Tick 3 (stopped, active = false): zero fuel burn, coolant still boils residual heat
            // (`FissionReactorMultiblockData.java:213-217`).
            reactor.set_active(false);
            let heat_before_t3 = reactor.heat_capacitor.heat(&mut host);
            let expected_boil3 =
                (((heat_before_t3 - 373.15 * 26_000.0) * 0.5) / 50.0).floor() as i32;
            let heat_after_boil3 = heat_before_t3 - f64::from(expected_boil3) * 50.0;
            let expected_loss3_k = (heat_after_boil3 / 26_000.0 - 300.0) / 20_010.0;
            host.transaction(|host, tx| -> Result<(), ()> {
                reactor.tick_server(host, level, tx, &mut outputs).unwrap();
                Ok(())
            })
            .unwrap();
            assert_eq!(reactor.last_burn_rate, 0.0);
            assert_eq!(reactor.fuel_tank.amount_as_long(), 98);
            assert_eq!(reactor.burn_remaining, 0.5);
            assert_eq!(reactor.waste_tank.amount_as_long(), 1);
            assert_eq!(reactor.partial_waste, 0.5);
            assert_eq!(reactor.last_boil_rate, expected_boil3);
            assert_eq!(
                reactor.coolant_tank.fluid_tank().amount_as_long(),
                69_000 - i64::from(expected_boil3)
            );
            assert_eq!(
                reactor.heated_coolant_tank.amount_as_long(),
                31_000 + i64::from(expected_boil3)
            );
            assert!((reactor.last_environment_loss - expected_loss3_k).abs() < 1e-12);

            // Tick 4 (full waste condition): fill waste tank to 8_000 / 8_000, resume at 1.0 mB/t.
            // partialWaste = 0.5 + 1.0 = 1.5 -> newWaste = 1, not_inserted = 1 -> radiates 0.01 Sv
            // at center (1, 1, 1) (`FissionReactorMultiblockData.java:512-520`).
            reactor
                .waste_tank
                .set_contents_parts(Some(waste), 8_000, None)
                .unwrap();
            reactor.set_rate_limit(1.0);
            reactor.set_active(true);
            host.transaction(|host, tx| -> Result<(), ()> {
                reactor.tick_server(host, level, tx, &mut outputs).unwrap();
                Ok(())
            })
            .unwrap();
            assert_eq!(reactor.fuel_tank.amount_as_long(), 97);
            assert_eq!(reactor.burn_remaining, 0.5);
            assert_eq!(reactor.waste_tank.amount_as_long(), 8_000);
            assert_eq!(reactor.partial_waste, 0.5);
            let rad_level = package.radiation_level_at(&host, level, reactor.center());
            assert!(
                (rad_level - (BASELINE_RADIATION + 0.01)).abs() < 1e-9,
                "full-waste overflow must radiate 1 * 0.01 Sv above baseline, got {rad_level}"
            );
        });
    }

    /// `FissionReactorMultiblockData.java:235,456-486` + `chemical_attribute_cooled_coolant.json:3-6`:
    /// sodium chemical coolant boils into superheated sodium using enthalpy 5.0 and updates
    /// `prev_coolant_scale` from the chemical half of `MergedTank`.
    #[test]
    fn sodium_chemical_coolant_boils_and_updates_coolant_scale() {
        let mut host = FissionTestHost::new(2);
        seed_chemical_maps(&mut host.fake);
        let level = host.fake.level.level();
        let mut reactor = formed_shell_reactor(Arc::new(GeneratorsConfig::default()), None);
        let sodium = ChemicalResource::parse("mekanism:sodium").unwrap();
        let hot_sodium = ChemicalResource::parse("mekanism:superheated_sodium").unwrap();
        host.transaction(|host, tx| -> Result<(), ()> {
            reactor.sync_form();
            assert_eq!(
                reactor
                    .coolant_tank
                    .chemical_tank()
                    .insert(&sodium, 1_350_000, host, tx, AutomationType::External)
                    .unwrap(),
                1_350_000
            );
            Ok(())
        })
        .unwrap();
        // Set temperature to 374.15 K -> 1 K above BASE_BOIL_TEMP -> heat_avail = 26_000 J.
        // Sodium conductivity = 1.0, enthalpy = 5.0 -> toBoil = floor(26_000 / 5) = 5_200 mB.
        reactor
            .heat_capacitor
            .set_heat(374.15 * 26_000.0, None)
            .unwrap();
        let mut outputs: Outputs<dyn ResourceHandler<ChemicalResource>, FissionPortMode> =
            Outputs::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            // Tick once to initialize `created_work` (capacity = 26_000) then set heat cleanly.
            reactor.created_work(host, tx).unwrap();
            reactor
                .heat_capacitor
                .set_heat(374.15 * 26_000.0, Some((host, tx)))
                .unwrap();
            let needs = reactor.tick_server(host, level, tx, &mut outputs).unwrap();
            assert!(needs, "coolant scale changed from 0 to ~0.5");
            Ok(())
        })
        .unwrap();
        assert_eq!(reactor.last_boil_rate, 5_200);
        assert_eq!(
            reactor.coolant_tank.chemical_tank().amount_as_long(),
            1_350_000 - 5_200
        );
        assert_eq!(reactor.heated_coolant_tank.resource(), Some(hot_sodium));
        assert_eq!(reactor.heated_coolant_tank.amount_as_long(), 5_200);
        // Volume 27 * CHEMICAL_COOLANT_PER_VOLUME (1_000_000, `FissionReactorMultiblockData.java:53`)
        // = 27_000_000 mB chemical coolant capacity.
        let expected_scale = (1_344_800_f32) / (27_000_000_f32);
        assert!(
            (reactor.prev_coolant_scale - expected_scale).abs() < 1e-5,
            "chemical coolant scale must reflect chemical tank, got {}",
            reactor.prev_coolant_scale
        );
    }

    /// A1 audit transactional safety (`FissionReactorMultiblockData.java:365-434`,
    /// `GeneratorsConfig.java:187-189`, `chemical_attribute_radioactivity.json:3-5`):
    /// - Failed clear (stale tx) preserves EVERY tank's contents & scalars and emits ZERO dose.
    /// - Aborted outer tx rolls back tanks and radiation cleanly.
    /// - Committed meltdown clears radioactive tanks + heated coolant, resets scalars to 75 %
    ///   damage / inactive / ambient heat, and emits exact dose `(100 + 0.5) * 0.01 * 50 = 50.25 Sv`.
    /// - A repeat call on the already-melted reactor emits ZERO second dose.
    #[test]
    fn failed_clear_cannot_erase_contents_or_emit_a_second_radiation_dose() {
        let package = Arc::new(RadiationPackage::with_seed(11));
        let mods: mod_api::Mods = vec![ModEntry::new(
            "mekanism",
            Box::new(RadMod(Arc::clone(&package))),
        )]
        .into();
        mod_api::testing::with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods).unwrap();
            let mut host = FissionTestHost::new(3);
            seed_chemical_maps(&mut host.fake);
            let level = host.fake.level.level();
            let config = Arc::new(GeneratorsConfig::default());
            let mut reactor = formed_shell_reactor(Arc::clone(&config), Some(Arc::clone(&package)));

            let fuel = ChemicalResource::parse(chemical_ids::FISSILE_FUEL).unwrap();
            let waste = ChemicalResource::parse(chemical_ids::NUCLEAR_WASTE).unwrap();
            let steam = ChemicalResource::parse(chemical_ids::STEAM).unwrap();
            reactor.set_active(true);
            reactor.reactor_damage = 100.0;
            reactor.burn_remaining = 0.25;
            reactor.partial_waste = 0.5;
            reactor
                .fuel_tank
                .set_contents_parts(Some(fuel), 500, None)
                .unwrap();
            reactor
                .waste_tank
                .set_contents_parts(Some(waste), 100, None)
                .unwrap();
            reactor
                .heated_coolant_tank
                .set_contents_parts(Some(steam), 200, None)
                .unwrap();
            reactor
                .heat_capacitor
                .set_heat(1_500.0 * 1_000.0, None)
                .unwrap();

            // 1. Stale transaction context: meltdown refuses without erasing any tank or radiating.
            host.transaction(|host, outer| {
                host.transaction(|host, _| {
                    let err = reactor.meltdown_happened(host, level, outer);
                    assert_eq!(err, Err(HeatError::InvalidTransaction));
                    Ok::<(), ()>(())
                })
                .unwrap();
                Ok::<(), ()>(())
            })
            .unwrap();
            assert!(reactor.is_active());
            assert_eq!(reactor.reactor_damage, 100.0);
            assert_eq!(reactor.burn_remaining, 0.25);
            assert_eq!(reactor.partial_waste, 0.5);
            assert_eq!(reactor.fuel_tank.amount_as_long(), 500);
            assert_eq!(reactor.waste_tank.amount_as_long(), 100);
            assert_eq!(reactor.heated_coolant_tank.amount_as_long(), 200);
            assert_eq!(
                package.radiation_level_at(&host, level, reactor.center()),
                BASELINE_RADIATION
            );

            // 2. Valid transaction commits once: clears radioactive waste + heated coolant,
            // retains non-radioactive fissile fuel (`FissionReactorMultiblockData.java:426-430`),
            // resets heat/scalars, and releases exact single dose `(100 + 0.5) * 0.01 * 50 = 50.25 Sv`.
            let mut cache = crate::cache::FissionReactorCache::new(Arc::clone(&config));
            host.transaction(|host, tx| -> Result<(), ()> {
                reactor
                    .meltdown_happened_with_cache(host, level, tx, Some(&mut cache))
                    .unwrap();
                Ok(())
            })
            .unwrap();
            assert!(!reactor.is_active());
            assert_eq!(reactor.reactor_damage, 75.0);
            assert_eq!(reactor.burn_remaining, 0.0);
            assert_eq!(reactor.partial_waste, 0.0);
            assert_eq!(reactor.fuel_tank.amount_as_long(), 500);
            assert_eq!(reactor.waste_tank.amount_as_long(), 0);
            assert_eq!(reactor.heated_coolant_tank.amount_as_long(), 0);
            assert_eq!(cache.reactor_damage(), 75.0);
            assert!(!cache.active());
            assert_eq!(cache.partial_waste(), 0.0);
            let dose_after_first = package.radiation_level_at(&host, level, reactor.center());
            assert!(
                (dose_after_first - (BASELINE_RADIATION + 50.25)).abs() < 1e-9,
                "expected 50.25 Sv meltdown dose above baseline, got {dose_after_first}"
            );

            // 3. Second call on the already-melted reactor cannot emit a second radiation dose.
            host.transaction(|host, tx| -> Result<(), ()> {
                reactor.meltdown_happened(host, level, tx).unwrap();
                Ok(())
            })
            .unwrap();
            let dose_after_second = package.radiation_level_at(&host, level, reactor.center());
            assert!(
                (dose_after_second - (BASELINE_RADIATION + 50.25)).abs() < 1e-9,
                "repeat meltdown call must not emit a second dose, got {dose_after_second}"
            );
        });
    }

    /// `FissionReactorMultiblockData.java:325-357`: with meltdowns disabled, hitting the meltdown
    /// roll sets `force_disable = true` and stops the reactor; re-enabling meltdowns while still
    /// damaged and hot triggers `create_meltdown` immediately on the next tick without another roll.
    #[test]
    fn force_disable_triggers_when_meltdowns_off_and_melts_immediately_when_reenabled() {
        let package = Arc::new(RadiationPackage::with_seed(19));
        let mods: mod_api::Mods = vec![ModEntry::new(
            "mekanism",
            Box::new(RadMod(Arc::clone(&package))),
        )]
        .into();
        mod_api::testing::with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods).unwrap();
            let mut host = FissionTestHost::new(42);
            seed_chemical_maps(&mut host.fake);
            let level = host.fake.level.level();
            let config = Arc::new(GeneratorsConfig::default());
            config.fission_meltdowns_enabled.set(false);
            config.fission_meltdown_chance.set(1.0);
            let mut reactor = formed_shell_reactor(Arc::clone(&config), Some(Arc::clone(&package)));

            let waste = ChemicalResource::parse(chemical_ids::NUCLEAR_WASTE).unwrap();
            reactor
                .waste_tank
                .set_contents_parts(Some(waste), 20, None)
                .unwrap();
            reactor.set_active(true);
            reactor.reactor_damage = 100.0;
            // Initialize the 26-casing shell heat capacity (26_000 J/K) first, then heat to 1_500 K.
            host.transaction(|host, tx| -> Result<(), ()> {
                reactor.created_work(host, tx).unwrap();
                reactor
                    .heat_capacitor
                    .set_heat(1_500.0 * 26_000.0, Some((host, tx)))
                    .unwrap();
                Ok(())
            })
            .unwrap();

            // Tick 1 (`tick_world` runs `handle_damage` + `radiate_entities`):
            // damage adds `1_500 / 12_000 = 0.125` -> `100.125`; roll < chance hits ->
            // meltdowns disabled -> `force_disable = true`, `active = false`, no meltdown queued.
            let expected_damage = 100.0 + 1_500.0 / 12_000.0;
            reactor.tick_world(&mut host, level);
            assert!(reactor.is_force_disabled());
            assert!(!reactor.is_active());
            assert!((reactor.reactor_damage - expected_damage).abs() < 1e-12);
            assert!(package.meltdowns(&mut host, level).is_empty());
            assert_eq!(
                package.radiation_level_at(&host, level, reactor.center()),
                BASELINE_RADIATION
            );

            // Re-enabling meltdowns while still hot and >= 100 damage melts immediately
            // (`FissionReactorMultiblockData.java:337-341`), even if chance is 0.
            config.fission_meltdowns_enabled.set(true);
            config.fission_meltdown_chance.set(0.0);
            reactor.tick_world(&mut host, level);
            assert!(!reactor.is_force_disabled());
            assert!(!reactor.is_active());
            assert_eq!(reactor.reactor_damage, 75.0);
            assert_eq!(reactor.waste_tank.amount_as_long(), 0);
            assert_eq!(package.meltdowns(&mut host, level).meltdowns().len(), 1);
            // 20 * 0.01 * 50 = 10.0 Sv above baseline.
            let rad = package.radiation_level_at(&host, level, reactor.center());
            assert!(
                (rad - (BASELINE_RADIATION + 10.0)).abs() < 1e-9,
                "expected 10.0 Sv above baseline, got {rad}"
            );
        });
    }
}
