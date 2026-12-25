// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The thermoelectric boiler (`common/content/boiler`).
//!
//! A boiler is a cuboid of boiler casings around a floor of pressure dispersers, with
//! superheating elements in it. Water under the dispersers becomes steam above them; superheated
//! coolant (sodium) becomes cooled coolant. Its heat is a [`VariableHeatCapacitor`] whose capacity
//! is `CASING_HEAT_CAPACITY` (50) per casing block, isolated with a coefficient of 100 000 so a
//! boiler loses very little heat to the air.
//!
//! # The numbers
//!
//! Everything here is Mekanism's, taken from `BoilerMultiblockData` and `HeatUtils`:
//!
//! - `CASING_HEAT_CAPACITY` 50, `CASING_INVERSE_INSULATION_COEFFICIENT` 100 000,
//!   `CASING_INVERSE_CONDUCTION_COEFFICIENT` 1;
//! - `BASE_BOIL_TEMP` = `CELSIUS.zeroOffset + 100` = 373.15 K;
//! - `getSteamEnergyEfficiency()` = 0.2, `getWaterThermalEnthalpy()` = `maxEnergyPerSteam` (10);
//! - the heat available to boil is `(T - BASE_BOIL_TEMP) · heatCapacity · waterConductivity`,
//!   capped at `superheatingHeatTransfer · superheatingElements` (16 000 000 J each by default);
//! - the boil rate is `floor(0.2 · heatAvailable / waterThermalEnthalpy)` mB/t, and losing a
//!   millibucket of water takes `waterThermalEnthalpy / 0.2` joules of heat;
//! - capacities are `waterVolume · boilerWaterPerTank` (16 000 mB), `steamVolume ·
//!   boilerSteamPerTank` (160 000 mB) and the two coolant capacities at 256 000 mB each.
//!
//! # What is where
//!
//! | Mekanism | Here |
//! |---|---|
//! | `BoilerMultiblockData` | [`BoilerMultiblockData`], its maths as [`boiler_heat_available`], [`boil_rate`], [`boil_capacity`], [`environment_loss`], [`coolant_to_cool`] |
//! | `BoilerValidator` | [`BoilerRules`] (with [`spread_water_volume`] and [`steam_volume`]) |
//! | `MultiblockCache` (no subclass) | [`BaseMultiblockCache`](mekanism_multiblock::cache::BaseMultiblockCache) |
//! | `MekanismMultiblocks.BOILER`'s factories | [`BoilerKind`] |

use crate::blocks::{MultiblockBlock, MultiblockBlocks};
use crate::contents::{FormState, SaveListener};
use crate::output::{BoilerValveMode, Outputs};
use mekanism_api::MekanismLang;
use mekanism_api::chemical::{ChemicalInstance, ChemicalResource, ChemicalTank};
use mekanism_api::datamaps::chemical::attribute::ChemicalCoolant;
use mekanism_api::fluid::FluidTank;
use mekanism_api::heat::{AMBIENT_TEMP, HeatCapacitor, HeatHandler};
use mekanism_api::resource::ResourceContainer;
use mekanism_config::MekanismConfig;
use mekanism_containers::chemical::VariableCapacityChemicalTank;
use mekanism_containers::fluid::VariableCapacityFluidTank;
use mekanism_containers::heat::{AmbientTempSupplier, VariableHeatCapacitor};
use mekanism_multiblock::cache::{BaseMultiblockCache, MultiblockCache};
use mekanism_multiblock::data::{MultiblockBase, MultiblockData, SharedData};
use mekanism_multiblock::formation::{FormationResult, explore_default};
use mekanism_multiblock::manager::MultiblockKind;
use mekanism_multiblock::validator::{
    CasingType, CuboidRules, CuboidStructureValidator, StructureValidator,
};
use mekanism_multiblock::world::{MultiblockType, StructureWorld, immutable};
use mekanism_util::mekanism::{get_scale_of_resource, scale_changed};
use mod_api::{
    BlockPos, Host, HostTransaction, ResourceHandler, ServerHost, TransactionContext,
    TransactionError,
};
use std::any::Any;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// `BoilerMultiblockData.CASING_HEAT_CAPACITY`: the heat one casing block holds, in joules per
/// Kelvin.
pub const CASING_HEAT_CAPACITY: f64 = 50.0;

/// `BoilerMultiblockData.CASING_INVERSE_INSULATION_COEFFICIENT`: how little a boiler leaks.
pub const CASING_INVERSE_INSULATION_COEFFICIENT: f64 = 100_000.0;

/// `BoilerMultiblockData.CASING_INVERSE_CONDUCTION_COEFFICIENT`.
pub const CASING_INVERSE_CONDUCTION_COEFFICIENT: f64 = 1.0;

/// `HeatUtils.getSteamEnergyEfficiency()`: how much of the heat a millibucket of steam carries is
/// energy, which is what the turbine will get out of it.
pub const STEAM_ENERGY_EFFICIENCY: f64 = 0.2;

/// `HeatUtils.BASE_BOIL_TEMP`: water boils at 100 °C, `373.15` K.
pub const BASE_BOIL_TEMP: f64 = 273.15 + 100.0;

/// `HeatUtils.getWaterThermalEnthalpy()`: `general.maxEnergyPerSteam` (10 J/mB by default).
pub fn water_thermal_enthalpy() -> f64 {
    MekanismConfig::general().max_energy_per_steam.get() as f64
}

/// `BoilerMultiblockData.getHeatAvailable`: the heat this tick can put into boiling, in joules.
///
/// `(temperature - BASE_BOIL_TEMP) · heatCapacity · general.boiler.waterConductivity`, capped at
/// `general.boiler.superheatingHeatTransfer · superheatingElements`: the elements are what moves
/// heat into the water, so a boiler with one element cannot boil faster than that element can
/// carry, whatever its temperature.
pub fn boiler_heat_available(
    temperature: f64,
    heat_capacity: f64,
    superheating_elements: i32,
) -> f64 {
    let general = MekanismConfig::general();
    let heat_available =
        (temperature - BASE_BOIL_TEMP) * (heat_capacity * general.boiler_water_conductivity.get());
    heat_available.min(general.superheating_heat_transfer.get() * f64::from(superheating_elements))
}

/// `tick`'s `lastMaxBoil` before the tank limits apply: the most this tick could boil.
pub fn boil_rate(heat_available: f64) -> i32 {
    (STEAM_ENERGY_EFFICIENCY * heat_available / water_thermal_enthalpy()).floor() as i32
}

/// The heat a boil of `boiled` millibuckets takes out of the boiler
/// (`-boiled * waterThermalEnthalpy / steamEnergyEfficiency`).
pub fn heat_used_by_boiling(boiled: i32) -> f64 {
    f64::from(boiled) * water_thermal_enthalpy() / STEAM_ENERGY_EFFICIENCY
}

/// `getBoilCapacity`: the boiler's maximum rate, from its superheating elements alone.
pub fn boil_capacity(superheating_elements: i32) -> i32 {
    let general = MekanismConfig::general();
    let capacity = general.superheating_heat_transfer.get() * f64::from(superheating_elements)
        / water_thermal_enthalpy();
    mekanism_api::math::clamp_to_int(capacity * STEAM_ENERGY_EFFICIENCY)
}

/// `simulateEnvironment`: the heat a boiler loses to the air this tick, in joules.
///
/// `invConduction = AIR_INVERSE_COEFFICIENT + (CASING_INVERSE_INSULATION_COEFFICIENT +
/// CASING_INVERSE_CONDUCTION_COEFFICIENT)`, and the heat lost is
/// `(T - ambient) / invConduction · heatCapacity`. Returns the loss in joules (never negative).
pub fn environment_loss(temperature: f64, ambient: f64, heat_capacity: f64) -> f64 {
    let inv_conduction = mekanism_api::heat::AIR_INVERSE_COEFFICIENT
        + (CASING_INVERSE_INSULATION_COEFFICIENT + CASING_INVERSE_CONDUCTION_COEFFICIENT);
    let temp_to_transfer = (temperature - ambient) / inv_conduction;
    (temp_to_transfer * heat_capacity).max(0.0)
}

/// Exact `BoilerMultiblockData.simulateEnvironment` (`BoilerMultiblockData.java:303-309`):
/// returns `(heat_transfer_joules, last_environment_loss_kelvin)`.
///
/// Unlike [`environment_loss`], `heat_transfer_joules` is signed (`-tempToTransfer * heatCapacity`,
/// so a boiler colder than ambient warms up) and `last_environment_loss_kelvin` is in Kelvin
/// (`Math.max(tempToTransfer, 0)`).
pub fn simulate_environment_step(temperature: f64, ambient: f64, heat_capacity: f64) -> (f64, f64) {
    let inv_conduction = mekanism_api::heat::AIR_INVERSE_COEFFICIENT
        + (CASING_INVERSE_INSULATION_COEFFICIENT + CASING_INVERSE_CONDUCTION_COEFFICIENT);
    let temp_to_transfer = (temperature - ambient) / inv_conduction;
    (-temp_to_transfer * heat_capacity, temp_to_transfer.max(0.0))
}

/// `tick`'s coolant branch: how much heated coolant `portion` of the tank can cool at this
/// temperature, and the heat it then holds.
///
/// `Ints.saturatedCast(Math.round(conductivity · amount · (1 - T / coolantTemperature)))`
/// (`BoilerMultiblockData.java:180-181`).
pub fn coolant_to_cool(
    conductivity: f64,
    amount: i64,
    temperature: f64,
    coolant_temperature: f64,
) -> i32 {
    let portion_to_cool = conductivity * amount as f64;
    let raw = portion_to_cool * (1.0 - temperature / coolant_temperature);
    if raw.is_nan() {
        return 0;
    }
    // Java `Math.round(double)` rounds ties toward +infinity: `floor(x + 0.5)`.
    let rounded = (raw + 0.5).floor();
    rounded.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// The heat a cooled amount puts back into the boiler (`amountCooled · thermalEnthalpy`).
pub fn coolant_heat_gained(amount_cooled: i32, thermal_enthalpy: f64) -> f64 {
    f64::from(amount_cooled) * thermal_enthalpy
}

/// Whether the boiler is hot (`hotMap.put(inventoryID, getTemperature() >= BASE_BOIL_TEMP - 0.01)`):
/// the superheating elements glow while it is.
pub fn is_hot(temperature: f64) -> bool {
    temperature >= BASE_BOIL_TEMP - 0.01
}

/// `BoilerValidator`'s water-plane geometry: how many blocks of water the structure holds.
///
/// The boiler's water occupies every position below the disperser plane that is air or a frame
/// block, and every one of them must be reachable from the first such position, or the boiler has
/// an air pocket and fails to form (`BOILER_INVALID_AIR_POCKETS`). Returns `(water volume, total
/// air-or-frame count)`.
pub fn water_volume(
    world: &dyn StructureWorld,
    render: BlockPos,
    length: i32,
    width: i32,
    disperser_y: i32,
    is_air_or_frame: impl Fn(&dyn StructureWorld, BlockPos) -> bool,
) -> (i32, i32) {
    let mut total_air = 0;
    let mut first: Option<BlockPos> = None;
    for x in render.x..render.x + length {
        for y in render.y..disperser_y {
            for z in render.z..render.z + width {
                let pos = BlockPos::new(x, y, z);
                if is_air_or_frame(world, pos) {
                    if first.is_none() {
                        first = Some(pos);
                    }
                    total_air += 1;
                }
            }
        }
    }
    let volume = match first {
        Some(start) => explore_default(world, start, &(), |world, _, _, pos| {
            pos.y >= render.y - 1
                && pos.y < disperser_y
                && pos.x >= render.x
                && pos.x < render.x + length
                && pos.z >= render.z
                && pos.z < render.z + width
                && is_air_or_frame(world, pos)
        }) as i32,
        None => 0,
    };
    (volume, total_air)
}

/// `postcheck`'s steam volume: `width · length · (renderY + height - 2 - disperserY)`.
pub const fn steam_volume(
    length: i32,
    width: i32,
    height: i32,
    render_y: i32,
    disperser_y: i32,
) -> i32 {
    width * length * (render_y + height - 2 - disperser_y)
}

/// The boiler's own fields on top of the framework's (`BoilerMultiblockData`'s non-tank state).
pub struct BoilerMultiblockData {
    base: MultiblockBase,
    form: FormState,
    save_listener: SaveListener,
    /// The water (`waterTank`).
    pub water_tank: Arc<VariableCapacityFluidTank>,
    /// The steam (`steamTank`).
    pub steam_tank: Arc<VariableCapacityChemicalTank>,
    /// The heated coolant that goes in (`superheatedCoolantTank`).
    pub superheated_coolant_tank: Arc<VariableCapacityChemicalTank>,
    /// The cooled coolant that comes out (`cooledCoolantTank`).
    pub cooled_coolant_tank: Arc<VariableCapacityChemicalTank>,
    /// The boiler's heat (`heatCapacitor`).
    pub heat_capacitor: Arc<VariableHeatCapacitor>,
    /// The ambient temperature the structure averages to (`biomeAmbientTemp`).
    pub ambient: f64,
    /// Shared bit-pattern of `ambient` read by `heat_capacitor`'s [`AmbientTempSupplier`].
    ambient_bits: Arc<AtomicU64>,
    /// Whether `ambient` has been averaged over the formed structure's frame positions.
    ambient_initialized: bool,
    /// The heat lost to the air last tick, in Kelvin (`lastEnvironmentLoss`).
    pub last_environment_loss: f64,
    /// The millibuckets boiled last tick (`lastBoilRate`).
    pub last_boil_rate: i32,
    /// The most this boiler has ever been able to boil (`lastMaxBoil`).
    pub last_max_boil: i32,
    /// How many superheating elements are connected (`superheatingElements`).
    pub superheating_elements: i32,
    /// The water volume the water plane holds (`waterVolume`).
    water_volume: i32,
    /// The steam volume (`steamVolume`).
    steam_volume: i32,
    /// The four tanks' capacities (`waterTankCapacity`, `steamTankCapacity`, …), read by the tanks.
    water_capacity: Arc<AtomicI64>,
    steam_capacity: Arc<AtomicI64>,
    superheated_coolant_capacity: Arc<AtomicI64>,
    cooled_coolant_capacity: Arc<AtomicI64>,
    /// The block the steam is drawn from (`upperRenderLocation`).
    pub upper_render_location: Option<BlockPos>,
    /// The water gauge scale (`prevWaterScale`).
    pub prev_water_scale: f32,
    /// The steam gauge scale (`prevSteamScale`).
    pub prev_steam_scale: f32,
    /// The temperature the last tick saw, for host-free reads.
    temperature: f64,
    /// Whether the boiler was hot at the start of the last tick (`BoilerMultiblockData.hotMap`).
    hot: bool,
    /// The last game tick this structure ran its host-carrying tick on.
    last_host_tick: Option<i64>,
    /// Optional override for heated coolant lookup; `None` reads the host's `HeatedCoolant` data map.
    coolant_lookup: Option<CoolantLookup>,
}

impl BoilerMultiblockData {
    /// A boiler with no structure yet (`new BoilerMultiblockData(tile)`), reading heated/cooled
    /// coolant attributes directly from the host's chemical data maps
    /// (`BoilerMultiblockData.java:125-137`).
    ///
    /// Every tank's capacity is 0 until the structure's volumes are set, as Java's are.
    pub fn new(ambient: f64) -> Self {
        Self::build(ambient, None)
    }

    /// A boiler with no structure yet, reading coolants through `coolant_lookup` before falling
    /// back to the host's chemical data map.
    pub fn with_coolant_lookup(ambient: f64, coolant_lookup: CoolantLookup) -> Self {
        Self::build(ambient, Some(coolant_lookup))
    }

    fn build(ambient: f64, coolant_lookup: Option<CoolantLookup>) -> Self {
        let form = FormState::new();
        let save_listener = SaveListener::new();
        let ambient_bits = Arc::new(AtomicU64::new(ambient.to_bits()));
        let water_capacity = Arc::new(AtomicI64::new(0));
        let steam_capacity = Arc::new(AtomicI64::new(0));
        let heated_capacity = Arc::new(AtomicI64::new(0));
        let cooled_capacity = Arc::new(AtomicI64::new(0));

        let water_cap = Arc::clone(&water_capacity);
        let water_tank = Arc::new(VariableCapacityFluidTank::input_for_multiblock(
            form.handle(),
            move || water_cap.load(Ordering::Relaxed),
            is_water_fluid,
            Some(save_listener.handle()),
        ));
        let steam_cap = Arc::clone(&steam_capacity);
        let steam_tank = Arc::new(VariableCapacityChemicalTank::output_for_multiblock(
            form.handle(),
            move || steam_cap.load(Ordering::Relaxed),
            |_, resource| is_chemical(resource, mekanism_api::chemical::ids::STEAM),
            None,
            Some(save_listener.handle()),
        ));
        let heated_cap = Arc::clone(&heated_capacity);
        let heated_lookup = coolant_lookup.clone();
        let superheated_coolant_tank =
            Arc::new(VariableCapacityChemicalTank::input_for_multiblock(
                form.handle(),
                move || heated_cap.load(Ordering::Relaxed),
                move |host, resource| {
                    heated_lookup
                        .as_ref()
                        .and_then(|lookup| lookup(resource))
                        .is_some()
                        || resource.heated_coolant(host).is_some()
                },
                None,
                Some(save_listener.handle()),
            ));
        let cooled_cap = Arc::clone(&cooled_capacity);
        let has_custom_coolant = coolant_lookup.is_some();
        let cooled_coolant_tank = Arc::new(VariableCapacityChemicalTank::output_for_multiblock(
            form.handle(),
            move || cooled_cap.load(Ordering::Relaxed),
            move |host, resource| has_custom_coolant || resource.cooled_coolant(host).is_some(),
            None,
            Some(save_listener.handle()),
        ));
        let supplier_bits = Arc::clone(&ambient_bits);
        let ambient_supplier: Arc<dyn AmbientTempSupplier> =
            Arc::new(move |_host: &dyn Host| f64::from_bits(supplier_bits.load(Ordering::Relaxed)));
        let heat_capacitor = Arc::new(
            VariableHeatCapacitor::create_full(
                CASING_HEAT_CAPACITY,
                || CASING_INVERSE_CONDUCTION_COEFFICIENT,
                || CASING_INVERSE_INSULATION_COEFFICIENT,
                Some(ambient_supplier),
                Some(save_listener.handle()),
            )
            .expect("the casing heat capacity is valid"),
        );
        let mut base = MultiblockBase::new();
        base.fluid_tanks
            .push(Arc::clone(&water_tank) as Arc<dyn FluidTank>);
        base.chemical_tanks
            .push(Arc::clone(&steam_tank) as Arc<dyn ChemicalTank>);
        base.chemical_tanks
            .push(Arc::clone(&superheated_coolant_tank) as Arc<dyn ChemicalTank>);
        base.chemical_tanks
            .push(Arc::clone(&cooled_coolant_tank) as Arc<dyn ChemicalTank>);
        base.heat_capacitor = Some(Arc::clone(&heat_capacitor) as Arc<dyn HeatCapacitor>);
        Self {
            base,
            form,
            save_listener,
            water_tank,
            steam_tank,
            superheated_coolant_tank,
            cooled_coolant_tank,
            heat_capacitor,
            ambient,
            ambient_bits,
            ambient_initialized: false,
            last_environment_loss: 0.0,
            last_boil_rate: 0,
            last_max_boil: 0,
            superheating_elements: 0,
            water_volume: 0,
            steam_volume: 0,
            water_capacity,
            steam_capacity,
            superheated_coolant_capacity: heated_capacity,
            cooled_coolant_capacity: cooled_capacity,
            upper_render_location: None,
            prev_water_scale: 0.0,
            prev_steam_scale: 0.0,
            temperature: ambient,
            hot: false,
            last_host_tick: None,
            coolant_lookup,
        }
    }

    /// Synchronizes [`FormState`] with `base.is_formed()`.
    pub fn sync_form(&self) {
        self.form.sync(self.base.is_formed());
    }

    /// Whether the boiler's average ambient temperature has been initialized from the level.
    pub const fn ambient_initialized(&self) -> bool {
        self.ambient_initialized
    }

    /// Sets the boiler's average ambient temperature (`BoilerMultiblockData.java:148`).
    pub fn initialize_ambient(&mut self, ambient: f64) {
        self.ambient = ambient;
        self.ambient_bits
            .store(ambient.to_bits(), Ordering::Relaxed);
        self.ambient_initialized = true;
    }

    /// Claims the host-carrying tick for `now`, returning `true` once per server tick.
    pub fn claim_host_tick(&mut self, now: i64) -> bool {
        if self.last_host_tick == Some(now) {
            return false;
        }
        self.last_host_tick = Some(now);
        true
    }

    /// Whether the boiler was hot (`BoilerMultiblockData.hotMap`, `:168`) for superheating elements.
    pub const fn is_hot_state(&self) -> bool {
        self.hot
    }

    /// The chemical tank list exposed by a boiler valve in `mode` (`BoilerMultiblockData.java:257-263`).
    pub fn chemical_tanks_for_mode(&self, mode: BoilerValveMode) -> Vec<Arc<dyn ChemicalTank>> {
        match mode {
            BoilerValveMode::Input => {
                vec![Arc::clone(&self.superheated_coolant_tank) as Arc<dyn ChemicalTank>]
            }
            BoilerValveMode::OutputSteam => {
                vec![Arc::clone(&self.steam_tank) as Arc<dyn ChemicalTank>]
            }
            BoilerValveMode::OutputCoolant => {
                vec![Arc::clone(&self.cooled_coolant_tank) as Arc<dyn ChemicalTank>]
            }
        }
    }

    /// The boiler's temperature in Kelvin (`getTemperature`).
    pub const fn temperature(&self) -> f64 {
        self.temperature
    }

    /// The water volume (`getWaterVolume`).
    pub const fn water_volume(&self) -> i32 {
        self.water_volume
    }

    /// The steam volume (`getSteamVolume`).
    pub const fn steam_volume(&self) -> i32 {
        self.steam_volume
    }

    /// Sets the water volume, recomputing the water and heated-coolant capacities
    /// (`setWaterVolume`).
    pub fn set_water_volume(&mut self, volume: i32) {
        if self.water_volume == volume {
            return;
        }
        let general = MekanismConfig::general();
        self.water_volume = volume;
        self.water_capacity.store(
            i64::from(volume) * general.boiler_water_per_tank.get(),
            std::sync::atomic::Ordering::Relaxed,
        );
        self.superheated_coolant_capacity.store(
            i64::from(volume) * general.boiler_heated_coolant_per_tank.get(),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// Sets the steam volume, recomputing the steam and cooled-coolant capacities
    /// (`setSteamVolume`).
    pub fn set_steam_volume(&mut self, volume: i32) {
        if self.steam_volume == volume {
            return;
        }
        let general = MekanismConfig::general();
        self.steam_volume = volume;
        self.steam_capacity.store(
            i64::from(volume) * general.boiler_steam_per_tank.get(),
            std::sync::atomic::Ordering::Relaxed,
        );
        self.cooled_coolant_capacity.store(
            i64::from(volume) * general.boiler_cooled_coolant_per_tank.get(),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// The boiler's maximum boil rate from its elements (`getBoilCapacity`).
    pub fn boil_capacity(&self) -> i32 {
        boil_capacity(self.superheating_elements)
    }
}

/// The common boiler trackers used by both providers (BoilerMultiblockData.java:73–111).
/// The heat capacitor and fluid name need a Host. Read them after releasing the structure lock.
pub struct BoilerMenuReadout {
    values: mekanism_multiblock::tiles::CasingMenuValues,
    water: Option<mod_api::FluidResource>,
    heat: Arc<VariableHeatCapacitor>,
}

impl BoilerMultiblockData {
    pub fn menu_readout(&self) -> BoilerMenuReadout {
        let mut values = mekanism_multiblock::tiles::CasingMenuValues::new(&self.base);
        for tank in [
            &self.superheated_coolant_tank,
            &self.cooled_coolant_tank,
            &self.steam_tank,
        ] {
            values.push(tank.amount_as_long());
            values
                .tank_types
                .push(tank.resource().map(|r| r.id().clone()));
        }
        values.push(self.water_tank.amount_as_long());
        values.push_double(self.last_environment_loss);
        values.data.extend([
            self.last_boil_rate,
            self.last_max_boil,
            self.superheating_elements,
            self.water_volume,
            self.steam_volume,
        ]);
        BoilerMenuReadout {
            values,
            water: self.water_tank.resource(),
            heat: self.heat_capacitor.clone(),
        }
    }
}

impl BoilerMenuReadout {
    pub fn finish(
        mut self,
        host: &mut dyn ServerHost,
    ) -> mekanism_multiblock::tiles::CasingMenuValues {
        self.values.tank_types.push(
            self.water
                .as_ref()
                .and_then(|water| fluid_name(host, water)),
        );
        self.values.push_double(self.heat.heat(host));
        self.values.push_double(self.heat.heat_capacity(host));
        self.values
    }
}

fn fluid_name(
    host: &dyn mod_api::Host,
    resource: &mod_api::FluidResource,
) -> Option<mod_api::Identifier> {
    match resource.fluid() {
        mod_api::FluidIdentity::Resolved(key) => mod_api::Identifier::parse(key.id(host)?)
            .inspect_err(|error| log::error!("Invalid fluid registry identifier: {error:?}"))
            .ok(),
        mod_api::FluidIdentity::Unresolved(unresolved) => Some(unresolved.id().clone()),
        _ => None,
    }
}

/// `BoilerMultiblockData.java:127`: `fluid -> fluid.is(FluidTags.WATER)`.
///
/// Queries the `minecraft:water` fluid tag on `host` when the fluid registry tag table is
/// populated, falling back to exact `minecraft:water` identity on tagless test hosts.
fn is_water_fluid(host: &dyn Host, resource: &mod_api::FluidResource) -> bool {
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

/// Whether `resource` is the chemical with `id`.
fn is_chemical(resource: &ChemicalResource, id: &str) -> bool {
    resource.id().as_str() == id
}

/// What a heated coolant's data map says (`mekanism.api.datamaps.chemical.attribute.HeatedCoolant`).
#[derive(Clone, Debug, PartialEq)]
pub struct CoolantData {
    /// How much of the tank's contents cools per tick (`conductivity`).
    pub conductivity: f64,
    /// The temperature below which it stops cooling (`temperature`), in Kelvin.
    pub temperature: f64,
    /// The heat a millibucket puts back into the boiler (`thermalEnthalpy`).
    pub thermal_enthalpy: f64,
    /// The cooled chemical it becomes (`otherVariant`).
    pub other: ChemicalResource,
}

/// Optional test override for [`BoilerMultiblockData`]'s heated coolant lookup.
/// By default, [`BoilerMultiblockData::new`] reads `ChemicalInstance::heated_coolant(host)` from
/// the host's chemical data maps (`BoilerMultiblockData.java:160-163`).
pub type CoolantLookup = Arc<dyn Fn(&ChemicalResource) -> Option<CoolantData> + Send + Sync>;

impl BoilerMultiblockData {
    fn resolve_coolant(&self, host: &dyn Host, resource: &ChemicalResource) -> Option<CoolantData> {
        if let Some(lookup) = &self.coolant_lookup
            && let Some(data) = lookup(resource)
        {
            return Some(data);
        }
        let heated = resource.heated_coolant(host)?;
        let other = ChemicalResource::parse(heated.other_variant().as_str())?;
        Some(CoolantData {
            conductivity: heated.conductivity(),
            temperature: heated.temperature(),
            thermal_enthalpy: heated.thermal_enthalpy(),
            other,
        })
    }

    /// One tick of the boiler, from the tile that has the host (`BoilerMultiblockData.tick`).
    ///
    /// The order is Java's (`BoilerMultiblockData.java:166-232`): `hotMap`, environment loss,
    /// coolant heat transfer, water boiling (reading live post-coolant temperature), valve
    /// emission, and gauge scales.
    pub fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        outputs: &mut Outputs<dyn ResourceHandler<ChemicalResource>, BoilerValveMode>,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        self.tick_server_with_comparator(host, tx, outputs)
            .map(|(needs_packet, _)| needs_packet)
    }

    /// Full host-carrying server tick returning `(needs_packet, comparator_valves)`
    /// (`BoilerMultiblockData.java:166-232,294-296`).
    pub fn tick_server_with_comparator(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        outputs: &mut Outputs<dyn ResourceHandler<ChemicalResource>, BoilerValveMode>,
    ) -> Result<(bool, Vec<BlockPos>), Box<dyn std::error::Error + Send + Sync>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::InvalidTransactionContext.into());
        }
        self.form.sync(self.base.is_formed());
        let mut needs_packet = false;
        // The casing heat capacity is 50 per frame block (`onCreated`'s
        // `updateHeatAndCapacity(CASING_HEAT_CAPACITY * locations.size())`).
        let wanted = CASING_HEAT_CAPACITY * self.base.locations.len() as f64;
        let capacity = self.heat_capacitor.heat_capacity(host);
        if (capacity - wanted).abs() > 1.0e-9 && wanted >= 1.0 {
            self.heat_capacitor
                .update_heat_and_capacity(wanted, host, Some(tx))?;
        }
        let capacity = self.heat_capacitor.heat_capacity(host);
        let start_temp = self.heat_capacitor.temperature(host);
        self.hot = is_hot(start_temp);

        // External heat dissipation (`BoilerMultiblockData.java:170-173,303-309`).
        let (env_heat, env_loss_kelvin) =
            simulate_environment_step(start_temp, self.ambient, capacity);
        self.heat_capacitor.handle_heat(host, env_heat, tx)?;
        self.last_environment_loss = env_loss_kelvin;

        // Coolant heat transfer (`BoilerMultiblockData.java:175-189`), reading live temperature
        // after environment dissipation and committing atomically only when exact extract matches.
        if !self.superheated_coolant_tank.is_empty()
            && let Some(resource) = self.superheated_coolant_tank.resource()
            && let Some(coolant) = self.resolve_coolant(host, &resource)
        {
            let amount = self.superheated_coolant_tank.amount_as_long();
            let current_temp = self.heat_capacitor.temperature(host);
            let to_cool = coolant_to_cool(
                coolant.conductivity,
                amount,
                current_temp,
                coolant.temperature,
            );
            if to_cool > 0 {
                let superheated = Arc::clone(&self.superheated_coolant_tank);
                let cooled_tank = Arc::clone(&self.cooled_coolant_tank);
                let heat_cap = Arc::clone(&self.heat_capacitor);
                let coolant_result =
                    host.transaction(
                        |host,
                         sub_tx|
                         -> Result<
                            bool,
                            Result<bool, Box<dyn std::error::Error + Send + Sync>>,
                        > {
                            let cooled = cooled_tank
                                .insert(
                                    &coolant.other,
                                    to_cool,
                                    host,
                                    sub_tx,
                                    mekanism_api::AutomationType::Internal,
                                )
                                .map_err(|e| {
                                    Err(Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
                                })?;
                            if cooled > 0
                                && superheated
                                    .extract(
                                        &resource,
                                        cooled,
                                        host,
                                        sub_tx,
                                        mekanism_api::AutomationType::Internal,
                                    )
                                    .map_err(|e| {
                                        Err(Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
                                    })?
                                    == cooled
                            {
                                heat_cap
                                    .handle_heat(
                                        host,
                                        coolant_heat_gained(cooled, coolant.thermal_enthalpy),
                                        sub_tx,
                                    )
                                    .map_err(|e| {
                                        Err(Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
                                    })?;
                                Ok(true)
                            } else {
                                Err(Ok(false))
                            }
                        },
                    );
                match coolant_result {
                    Ok(_) | Err(TransactionError::Aborted(Ok(_))) => {}
                    Err(TransactionError::Aborted(Err(err))) => return Err(err),
                    Err(TransactionError::InvalidContext) => {
                        return Err(mod_api::InvalidTransactionContext.into());
                    }
                    Err(TransactionError::Unavailable) => {
                        return Err(
                            TransactionError::<mod_api::InvalidTransactionContext>::Unavailable
                                .into(),
                        );
                    }
                    Err(TransactionError::CommitRefused) => {
                        return Err(
                            TransactionError::<mod_api::InvalidTransactionContext>::CommitRefused
                                .into(),
                        );
                    }
                }
            }
        }

        // Water heat transfer (`BoilerMultiblockData.java:191-212`), reading live post-coolant
        // temperature and committing atomically only when exact steam insertion matches.
        let current_temp = self.heat_capacitor.temperature(host);
        if current_temp >= BASE_BOIL_TEMP && !self.water_tank.is_empty() {
            let heat_available =
                boiler_heat_available(current_temp, capacity, self.superheating_elements);
            self.last_max_boil = boil_rate(heat_available);
            match (
                self.water_tank.resource(),
                ChemicalResource::parse(mekanism_api::chemical::ids::STEAM),
            ) {
                (Some(water), Some(steam)) => {
                    let amount_to_boil = self
                        .last_max_boil
                        .min(self.steam_tank.needed_as_int(host, Some(&steam)))
                        .max(0);
                    if amount_to_boil > 0 {
                        let water_tank = Arc::clone(&self.water_tank);
                        let steam_tank = Arc::clone(&self.steam_tank);
                        let heat_cap = Arc::clone(&self.heat_capacitor);
                        let boil_result = host.transaction(
                            |host,
                             sub_tx|
                             -> Result<
                                i32,
                                Result<i32, Box<dyn std::error::Error + Send + Sync>>,
                            > {
                                let boiled = water_tank
                                    .extract(
                                        &water,
                                        amount_to_boil,
                                        host,
                                        sub_tx,
                                        mekanism_api::AutomationType::Internal,
                                    )
                                    .map_err(|e| {
                                        Err(Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
                                    })?;
                                if boiled > 0
                                    && steam_tank
                                        .insert(
                                            &steam,
                                            boiled,
                                            host,
                                            sub_tx,
                                            mekanism_api::AutomationType::Internal,
                                        )
                                        .map_err(|e| {
                                            Err(Box::new(e)
                                                as Box<dyn std::error::Error + Send + Sync>)
                                        })?
                                        == boiled
                                {
                                    heat_cap
                                        .handle_heat(host, -heat_used_by_boiling(boiled), sub_tx)
                                        .map_err(|e| {
                                            Err(Box::new(e)
                                                as Box<dyn std::error::Error + Send + Sync>)
                                        })?;
                                    Ok(boiled)
                                } else {
                                    Err(Ok(0))
                                }
                            },
                        );
                        self.last_boil_rate = match boil_result {
                            Ok(boiled) | Err(TransactionError::Aborted(Ok(boiled))) => boiled,
                            Err(TransactionError::Aborted(Err(err))) => return Err(err),
                            Err(TransactionError::InvalidContext) => {
                                return Err(mod_api::InvalidTransactionContext.into());
                            }
                            Err(TransactionError::Unavailable) => {
                                return Err(
                                    TransactionError::<mod_api::InvalidTransactionContext>::Unavailable
                                        .into(),
                                );
                            }
                            Err(TransactionError::CommitRefused) => {
                                return Err(
                                    TransactionError::<mod_api::InvalidTransactionContext>::CommitRefused
                                        .into(),
                                );
                            }
                        };
                    } else {
                        self.last_boil_rate = 0;
                    }
                }
                _ => self.last_boil_rate = 0,
            }
        } else {
            self.last_boil_rate = 0;
            self.last_max_boil = 0;
        }
        self.temperature = self.heat_capacitor.temperature(host);

        // Valve emission (`BoilerMultiblockData.java:213-220`).
        if !outputs.is_empty() {
            if !self.steam_tank.is_empty() {
                outputs.emit_resource(
                    host,
                    tx,
                    &*self.steam_tank,
                    Some(BoilerValveMode::OutputSteam),
                )?;
            }
            if !self.cooled_coolant_tank.is_empty() {
                outputs.emit_resource(
                    host,
                    tx,
                    &*self.cooled_coolant_tank,
                    Some(BoilerValveMode::OutputCoolant),
                )?;
            }
        }

        // Gauge scales (`BoilerMultiblockData.java:221-230`).
        let water_scale = get_scale_of_resource(self.prev_water_scale, host, &*self.water_tank);
        if scale_changed(water_scale, self.prev_water_scale) {
            needs_packet = true;
            self.prev_water_scale = water_scale;
        }
        let steam_scale = get_scale_of_resource(self.prev_steam_scale, host, &*self.steam_tank);
        if scale_changed(steam_scale, self.prev_steam_scale) {
            needs_packet = true;
            self.prev_steam_scale = steam_scale;
        }

        if self.save_listener.is_dirty() {
            self.base.mark_for_save();
            self.save_listener.reset();
        }
        let comparator_valves = self
            .base
            .mark_dirty_comparator(self.redstone_level())
            .unwrap_or_default();
        Ok((needs_packet, comparator_valves))
    }
}

impl MultiblockData for BoilerMultiblockData {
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
        if self.save_listener.is_dirty() {
            self.base.mark_for_save();
            self.save_listener.reset();
        }
        self.base_mut().valves.tick()
    }

    fn on_created(&mut self) {
        self.form.set(true);
    }

    /// `getMultiblockRedstoneLevel` (`BoilerMultiblockData.java:294-296`,
    /// `ResourceContainerType.java:343-354`): `Mth.lerpDiscrete(waterAmount / waterCapacity, 0, 15)`.
    fn redstone_level(&self) -> i32 {
        let amount = self.water_tank.amount_as_long();
        let capacity = self.water_capacity.load(Ordering::Relaxed);
        if amount <= 0 || capacity <= 0 {
            return 0;
        }
        let proportion = (amount as f32 / capacity as f32).min(1.0);
        (proportion.clamp(0.0, 1.0) * 14.0).floor() as i32 + i32::from(proportion > 0.0)
    }
}

/// The boiler's casing and valve blocks, and its disperser plane (`BoilerValidator`).
#[derive(Clone, Copy, Debug)]
pub struct BoilerRules {
    blocks: MultiblockBlocks,
}

impl BoilerRules {
    /// Rules over the mod's block table.
    pub const fn new(blocks: MultiblockBlocks) -> Self {
        Self { blocks }
    }

    /// Whether `pos` is a pressure disperser (`TileEntityPressureDisperser`).
    fn is_disperser(&self, world: &dyn StructureWorld, pos: BlockPos) -> bool {
        self.is_internal_tile(world, pos, MultiblockBlock::PressureDisperser)
    }

    fn is_element(&self, world: &dyn StructureWorld, pos: BlockPos) -> bool {
        self.is_internal_tile(world, pos, MultiblockBlock::SuperheatingElement)
    }

    fn is_internal_tile(
        &self,
        world: &dyn StructureWorld,
        pos: BlockPos,
        block: MultiblockBlock,
    ) -> bool {
        world
            .block_state(pos)
            .is_some_and(|state| self.blocks.is(state, block))
            && world
                .node(pos)
                .is_some_and(|node| node.kind == mekanism_multiblock::NodeKind::Internal)
    }

    fn is_air_or_frame(
        &self,
        world: &dyn StructureWorld,
        pos: BlockPos,
        multiblock: MultiblockType,
    ) -> bool {
        world
            .block_state(pos)
            .is_some_and(|state| world.is_air(state))
            || mekanism_multiblock::validator::is_frame_compatible(
                world.node(pos),
                world,
                pos,
                multiblock,
            )
    }
}

impl CuboidRules for BoilerRules {
    fn casing_type(&self, state: mod_api::BlockState) -> CasingType {
        match self.blocks.block_of(state) {
            Some(MultiblockBlock::BoilerCasing) => CasingType::Frame,
            Some(MultiblockBlock::BoilerValve) => CasingType::Valve,
            _ => CasingType::Invalid,
        }
    }

    /// `validateInner`: air, or a pressure disperser, or a superheating element.
    fn validate_inner(
        &self,
        state: mod_api::BlockState,
        world: &dyn StructureWorld,
        _pos: BlockPos,
    ) -> bool {
        if world.is_air(state) {
            return true;
        }
        self.blocks.is(state, MultiblockBlock::PressureDisperser)
            || self.blocks.is(state, MultiblockBlock::SuperheatingElement)
    }

    /// `postcheck`: the water plane, the connected elements, the water volume and the steam
    /// volume.
    fn postcheck(
        &self,
        data: &mut dyn MultiblockData,
        world: &dyn StructureWorld,
    ) -> FormationResult {
        let multiblock = crate::MekanismMultiblocks::BOILER;
        // Collect the dispersers and the elements, sorted so a test sees one order.
        let mut dispersers: Vec<BlockPos> = data
            .base()
            .internal_locations
            .iter()
            .copied()
            .filter(|pos| self.is_disperser(world, *pos))
            .collect();
        let mut elements: Vec<BlockPos> = data
            .base()
            .internal_locations
            .iter()
            .copied()
            .filter(|pos| self.is_element(world, *pos))
            .collect();
        dispersers.sort_by_key(|pos| (pos.x, pos.y, pos.z));
        elements.sort_by_key(|pos| (pos.x, pos.y, pos.z));
        if dispersers.is_empty() {
            return FormationResult::fail_entry(MekanismLang::BoilerInvalidNoDisperser);
        }
        if elements.is_empty() {
            return FormationResult::fail_entry(MekanismLang::BoilerInvalidSuperheating);
        }
        let init_disperser = dispersers[0];
        let Some(render) = data.base().render_location else {
            return FormationResult::FAIL;
        };
        // A full horizontal plane of dispersers must surround the one found.
        let mut plane: Vec<BlockPos> = Vec::new();
        for x in 1..data.base().length() - 1 {
            for z in 1..data.base().width() - 1 {
                let pos = BlockPos::new(render.x + x, init_disperser.y, render.z + z);
                if !self.is_disperser(world, pos) {
                    return FormationResult::fail_entry_pos(
                        MekanismLang::BoilerInvalidMissingDisperser,
                        pos,
                    );
                }
                plane.push(immutable(pos));
            }
        }
        // Any disperser off that plane is an extra one.
        if dispersers
            .iter()
            .any(|pos| pos.y != init_disperser.y || pos.x < render.x + 1 || pos.z < render.z + 1)
        {
            return FormationResult::fail_entry(MekanismLang::BoilerInvalidExtraDisperser);
        }
        if dispersers.iter().any(|pos| !plane.contains(pos)) {
            return FormationResult::fail_entry(MekanismLang::BoilerInvalidExtraDisperser);
        }
        // The elements connected to the first one, below the disperser plane.
        let superheating = explore_default(world, elements[0], &(), |world, _, _, pos| {
            pos.y < init_disperser.y && self.is_element(world, pos)
        }) as i32;
        if elements.len() as i32 > superheating {
            return FormationResult::fail_entry(MekanismLang::BoilerInvalidSuperheating);
        }
        // Water fills everything below the dispersers that is air or frame.
        let (water_volume, total_air) = water_volume(
            world,
            render,
            data.base().length(),
            data.base().width(),
            init_disperser.y,
            |world, pos| self.is_air_or_frame(world, pos, multiblock),
        );
        if total_air > water_volume {
            return FormationResult::fail_entry(MekanismLang::BoilerInvalidAirPockets);
        }
        let steam = steam_volume(
            data.base().length(),
            data.base().width(),
            data.base().height(),
            render.y,
            init_disperser.y,
        );
        let Some(boiler) = data.as_any_mut().downcast_mut::<BoilerMultiblockData>() else {
            return FormationResult::FAIL;
        };
        boiler.superheating_elements = superheating;
        boiler.set_water_volume(water_volume);
        boiler.set_steam_volume(steam);
        boiler.upper_render_location =
            Some(BlockPos::new(render.x, init_disperser.y + 1, render.z));
        FormationResult::SUCCESS
    }
}

/// `MekanismMultiblocks.BOILER`'s three factories.
pub struct BoilerKind {
    blocks: MultiblockBlocks,
}

impl BoilerKind {
    /// The type's factories over `blocks`.
    pub const fn new(blocks: MultiblockBlocks) -> Self {
        Self { blocks }
    }
}

impl MultiblockKind for BoilerKind {
    fn multiblock_type(&self) -> MultiblockType {
        crate::MekanismMultiblocks::BOILER
    }

    fn create_data(&self) -> SharedData {
        mekanism_multiblock::data::shared(BoilerMultiblockData::new(AMBIENT_TEMP))
    }

    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        Arc::new(Mutex::new(BaseMultiblockCache::with_default_prefabs()))
    }

    fn create_validator(&self) -> Box<dyn StructureValidator> {
        Box::new(CuboidStructureValidator::new(BoilerRules::new(self.blocks)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::AutomationType;
    use mekanism_api::datamaps::chemical::attribute::{CooledCoolant, HeatedCoolant};
    use mekanism_api::registries;
    use mod_api::__private::game::BackendMutRefOf;
    use mod_api::__private::{SnapshotEntry, SnapshotJournalId};
    use mod_api::prelude::*;
    use mod_api::testing::{FakeHost, FakeJournal};
    use mod_api::{
        DataMapError, FluidIdentity, FluidResource, FluidStack, Identifier,
        InvalidTransactionContext, RegistryEntry, Tag, TransactionScopeError,
        TransactionUnavailable,
    };
    use std::collections::{HashMap, HashSet};

    #[derive(Default)]
    struct BoilerTestHost {
        fake: FakeHost,
        fluid_tags: HashMap<String, HashSet<String>>,
    }

    impl Host for BoilerTestHost {
        fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
            Some(mod_api::__private::backend_ref(self))
        }
        fn is_client_side(&self) -> bool {
            self.fake.is_client_side()
        }
    }
    impl mod_api::Backend for BoilerTestHost {}
    impl mod_api::BackendMut for BoilerTestHost {}

    mod_api::impl_host_areas!(BoilerTestHost, except(keys));
    mod_api::impl_backend_areas!(BoilerTestHost, except(data_maps));
    mod_api::impl_server_host_areas!(BoilerTestHost);
    mod_api::impl_backend_mut_areas!(BoilerTestHost);

    impl KeysHost for BoilerTestHost {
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

    impl DataMapsBackend for BoilerTestHost {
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

    impl ServerHost for BoilerTestHost {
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

    /// `BoilerMultiblockData.java:166-212,294-309` + datagen sodium coolant maps:
    /// verifies live post-coolant temperature boiling, exact heat & mass conservation, Kelvin
    /// `last_environment_loss`, `hotMap` tracking, `#minecraft:water` fluid tag validation, and
    /// water comparator signal.
    #[test]
    fn boiler_tick_balances_coolant_heat_water_steam_and_kelvin_loss() {
        let mut host = BoilerTestHost::default();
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

        let heated_sodium =
            HeatedCoolant::with_defaults(Identifier::parse("mekanism:sodium").unwrap(), 5.0)
                .unwrap();
        let cooled_sodium = CooledCoolant::new(
            Identifier::parse("mekanism:superheated_sodium").unwrap(),
            5.0,
            CooledCoolant::DEFAULT_CONDUCTIVITY,
        )
        .unwrap();
        host.fake.data_maps.set(
            registries::keys::CHEMICAL,
            HeatedCoolant::ID,
            &[("mekanism:superheated_sodium", heated_sodium.to_tag())],
        );
        host.fake.data_maps.set(
            registries::keys::CHEMICAL,
            CooledCoolant::ID,
            &[("mekanism:sodium", cooled_sodium.to_tag())],
        );

        let mut boiler = BoilerMultiblockData::new(AMBIENT_TEMP);
        // 3x5x3 frame has 45 - 3 = 42 shell blocks -> heat capacity = 42 * 50 = 2 100 J/K.
        for i in 0..42 {
            boiler.base_mut().locations.insert(BlockPos::new(i, 0, 0));
        }
        boiler.superheating_elements = 1;
        boiler.set_water_volume(17);
        boiler.set_steam_volume(18);
        boiler.base_mut().set_formed_force(true);
        boiler.on_created();

        // Seed 100 000 mB superheated sodium and 10 000 mB water; verify tag & coolant validation.
        let hot_na = ChemicalResource::parse("mekanism:superheated_sodium").unwrap();
        let steam = ChemicalResource::parse(mekanism_api::chemical::ids::STEAM).unwrap();
        let water = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 1,
            components: None,
        });
        let spring_water = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("test:spring_water").unwrap(),
            amount: 1,
            components: None,
        });
        let lava = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:lava").unwrap(),
            amount: 1,
            components: None,
        });
        assert!(boiler.water_tank.is_valid(&host, &water));
        assert!(boiler.water_tank.is_valid(&host, &spring_water));
        assert!(!boiler.water_tank.is_valid(&host, &lava));
        assert!(boiler.superheated_coolant_tank.is_valid(&host, &hot_na));
        assert!(!boiler.superheated_coolant_tank.is_valid(&host, &steam));

        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                boiler
                    .superheated_coolant_tank
                    .insert(&hot_na, 100_000, host, tx, AutomationType::External)
                    .unwrap(),
                100_000
            );
            assert_eq!(
                boiler
                    .water_tank
                    .insert(&water, 10_000, host, tx, AutomationType::External)
                    .unwrap(),
                10_000
            );
            Ok(())
        })
        .unwrap();

        let mut outputs: Outputs<dyn ResourceHandler<ChemicalResource>, BoilerValveMode> =
            Outputs::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            boiler.tick_server(host, tx, &mut outputs).unwrap();
            Ok(())
        })
        .unwrap();

        // Derived independently from `BoilerMultiblockData.java:180-206`:
        // toCool = round(0.4 * 100_000 * (1 - 300 / 100_000)) = 39_880 mB
        // heatGained = 39_880 * 5 = 199_400 J -> T = (630_000 + 199_400) / 2_100 = 394.95238095238096 K
        // heatAvailable = (T - 373.15) * (2_100 * 0.7) = 32_049.5 J
        // lastMaxBoil = floor(0.2 * 32_049.5 / 10) = 640 mB; heatUsed = 640 * 50 = 32_000 J
        // finalHeat = 630_000 + 199_400 - 32_000 = 797_400 J
        assert!(!boiler.is_hot_state(), "started tick 1 at 300 K");
        assert_eq!(boiler.last_environment_loss, 0.0);
        assert_eq!(boiler.superheated_coolant_tank.amount_as_long(), 60_120);
        assert_eq!(boiler.cooled_coolant_tank.amount_as_long(), 39_880);
        assert_eq!(boiler.water_tank.amount_as_long(), 9_360);
        assert_eq!(boiler.steam_tank.amount_as_long(), 640);
        assert_eq!(boiler.last_max_boil, 640);
        assert_eq!(boiler.last_boil_rate, 640);
        let heat_after_tick1 = boiler.heat_capacitor.heat(&mut host);
        assert!((heat_after_tick1 - 797_400.0).abs() < 1.0e-6);
        assert!((boiler.temperature() - 797_400.0 / 2_100.0).abs() < 1.0e-9);
        // Comparator: `Mth.lerpDiscrete(9360 / 272000, 0, 15)` = floor(0.03441176 * 14) + 1 = 1.
        assert_eq!(boiler.redstone_level(), 1);

        // Tick 2 starts at 379.7142857142857 K >= BASE_BOIL_TEMP - 0.01 -> hotMap true,
        // and `last_environment_loss` is in Kelvin (`(T - 300) / 110_001`).
        let expected_loss_k = (797_400.0 / 2_100.0 - 300.0) / 110_001.0;
        host.transaction(|host, tx| -> Result<(), ()> {
            boiler.tick_server(host, tx, &mut outputs).unwrap();
            Ok(())
        })
        .unwrap();
        assert!(boiler.is_hot_state());
        assert!((boiler.last_environment_loss - expected_loss_k).abs() < 1.0e-12);
    }
}
