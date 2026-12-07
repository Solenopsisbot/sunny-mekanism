// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntitySolarNeutronActivator`: activating a chemical in sunlight (`mekanism:activating`).
//!
//! The machine has no energy buffer at all — its block type declares no `AttributeEnergy` — and what
//! it has instead is a *rate*: the recipe runs `productionRate` times a tick, where the rate is the
//! peak the biome allows (the config's `general.maxSolarNeutronActivatorRate` scaled by
//! `WorldUtils.calculateSolarProduction`'s climate factor) times the sky's brightness now. A rate
//! below one slows the operation down — it takes `ceil(1 / rate)` ticks to complete one operation —
//! and a rate of zero (no sun, the block above blocking the sky, or redstone) stops it.
//!
//! Both numbers are the machine's own (`setRequiredTicks`/`setBaselineMaxOperations` in
//! `createNewCachedRecipe`), which is why `Machine::set_ticks` exists, and `canFunction` is
//! `canSeeSun`, which is why `Machine::set_function_gate` does.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`SOLAR_ERRORS`] |
//! | `MAX_GAS = 10 * BUCKET_VOLUME` | [`crate::tanks::SOLAR_MAX_GAS`] |
//! | `inputTank`/`outputTank` | [`SolarNeutronActivator::input_tank`], [`SolarNeutronActivator::output_tank`] |
//! | `inputSlot = ChemicalInventorySlot.fill(inputTank, …)` | [`SolarNeutronActivator::input_slot`] |
//! | `createNewCachedRecipe`'s rate settings | [`SolarNeutronActivator::tick`] over `Machine::set_ticks` |
//! | `canFunction() && canSeeSun()` | `Machine::set_function_gate` |
//! | `peakProductionRate`/`productionRate` | the same fields |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalTank};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_config::MekanismConfig;
use mekanism_inventory::slot::ChemicalInventorySlot;
use mekanism_machine_screens::MachineReadout;
use mekanism_machine_screens::readout::{TankKind, tracked_tank};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::handlers::ChemicalInputSlot;
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicActivatingRecipe;
use mekanism_recipes::cache::{CachedRecipe, OneInputCachedRecipe, RecipeError};
use mekanism_screens::screen::MekanismScreen;
use mekanism_tile::menu_data::{BaseValues, MenuPlan, MenuValues, TrackedList};
use mekanism_util::world::calculate_solar_production;
use mod_api::{Host, LevelRef, ServerHost};

use crate::Held;
use crate::common::can_function;
use crate::handlers::ChemicalOutputSlot;
use crate::place::MachinePlace;
use crate::tanks;

/// Result of sampling sunlight at a Solar Neutron Activator's position.
///
/// Positioned `EnvironmentAttributes.SKY_LIGHT_FACTOR` is blocked under **B2** (`#4749`,
/// `LightLevelUtils.java:18-20`). Separating `Dark` from `Unavailable` ensures a missing level
/// read never silently masquerades as night or zero brightness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SunlightSample {
    /// Genuine darkness (dimension has no skylight, night `sky_darken >= 4`, or sky blocked).
    Dark,
    /// Scalar level-wide daylight approximation from `day_time` and `weather` (`GAP(B2)`: NOT
    /// positioned `EnvironmentAttributes.SKY_LIGHT_FACTOR` parity).
    ScalarApproximation(f32),
    /// Required dimension, sky, time, weather, or positioned environment-attribute input is
    /// unavailable; callers must defer without overwriting prior production state.
    Unavailable,
}

/// Samples sunlight above `place`, enforcing the explicit `GAP(B2)` boundary whenever required
/// level inputs are absent.
pub fn read_sunlight(host: &dyn ServerHost, place: MachinePlace) -> SunlightSample {
    let Some(dim_type) = place.level.dimension_type(host) else {
        return SunlightSample::Unavailable;
    };
    if !dim_type.has_skylight {
        return SunlightSample::Dark;
    }
    let Some(sky_darken) = place.level.get_sky_darken(host) else {
        return SunlightSample::Unavailable;
    };
    if sky_darken >= 4 {
        return SunlightSample::Dark;
    }
    let Some(sees_sky) = place.level.can_see_sky(host, place.above()) else {
        return SunlightSample::Unavailable;
    };
    if !sees_sky {
        return SunlightSample::Dark;
    }
    // GAP(B2): `LightLevelUtils.java:18-20` reads `EnvironmentAttributes.SKY_LIGHT_FACTOR` at the
    // tile position. Sunrise #4749 does not expose positioned environment attributes yet, so normal
    // daylight uses the level's time/weather scalar without claiming positional parity, and refuses
    // to fabricate zero weather or brightness when either level read is unavailable.
    let (Some(day_time), Some((rain, thunder))) =
        (place.level.day_time(host), place.level.weather(host))
    else {
        return SunlightSample::Unavailable;
    };
    SunlightSample::ScalarApproximation(brightness_at(day_time, rain, thunder))
}

/// `TileEntitySolarNeutronActivator.TRACKED_ERROR_TYPES`, in menu order.
pub const SOLAR_ERRORS: [RecipeError; 3] = [
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// The block this machine is declared as.
pub const BLOCK_ID: &str = "mekanism:solar_neutron_activator";

impl MachineRecipe for Held<BasicActivatingRecipe> {
    type Kind = ();

    fn find(machine: &Machine, _kind: (), _cache_index: i32) -> Option<Arc<Self>> {
        let input = machine.slots.chemical_input();
        let table = machine.table()?;
        table
            .activating
            .cache
            .find_first_recipe(&input)
            .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
    }

    fn cached(
        machine: &Machine,
        _kind: (),
        _cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        let input = Arc::clone(machine.slots.tank.as_ref().expect("the input tank"));
        let output = Arc::clone(machine.slots.output_tank.as_ref().expect("the output tank"));
        Box::new(OneInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(ChemicalInputSlot::new(input, RecipeError::NOT_ENOUGH_INPUT)),
            Box::new(ChemicalOutputSlot::new(
                output,
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )),
        ))
    }
}

/// The Solar Neutron Activator (`TileEntitySolarNeutronActivator`).
pub struct SolarNeutronActivator {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicActivatingRecipe>>,
    /// The chemical it activates (`inputTank`).
    pub input_tank: Arc<BasicChemicalTank>,
    /// The chemical it made (`outputTank`).
    pub output_tank: Arc<BasicChemicalTank>,
    /// The container that fills the input tank (5, 56).
    pub input_slot: Arc<ChemicalInventorySlot>,
    /// The container that empties the output tank (155, 56).
    pub output_slot: Arc<ChemicalInventorySlot>,
    /// `peakProductionRate`: the most this spot can make, from the biome's climate.
    peak_production_rate: f32,
    /// `productionRate`: the rate now, which is the peak times the sun's brightness.
    production_rate: f32,
    /// `settingsChecked`: the biome's climate is read once.
    settings_checked: bool,
}

impl SolarNeutronActivator {
    /// The machine: the input slot at (5, 56) and the output slot at (155, 56).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(BLOCK_ID).expect("a declared machine");
        let listener = MachineListener::new();
        let output_tank = tanks::output_gas_tank(tanks::SOLAR_MAX_GAS, Some(listener.contents()));
        let validator_recipes = recipes.clone();
        let input_tank = tanks::radioactive_input_tank(
            tanks::SOLAR_MAX_GAS,
            Arc::clone(&output_tank),
            move |_host: &dyn Host, chemical: &ChemicalResource| {
                tanks::activating_recipe_for(&validator_recipes, chemical)
            },
            Some(listener.contents()),
        );
        let dynamic_input: Arc<dyn ChemicalTank> = Arc::clone(&input_tank) as Arc<dyn ChemicalTank>;
        let dynamic_output: Arc<dyn ChemicalTank> =
            Arc::clone(&output_tank) as Arc<dyn ChemicalTank>;
        let input_slot =
            ChemicalInventorySlot::fill(dynamic_input, Some(listener.contents()), 5, 56);
        let output_slot =
            ChemicalInventorySlot::drain(dynamic_output, Some(listener.contents()), 155, 56);
        // The machine's output is a tank: the input slot fills it and the output slot empties it,
        // and neither is the base's single chemical slot pair, so both are `MachineSlots`' own.
        let slots = MachineSlots::of(
            Some(Arc::clone(input_slot.handler().base())),
            Some(Arc::clone(output_slot.handler().base())),
        )
        .with_tank(Arc::clone(&input_tank))
        .with_chemical_output(Arc::clone(&output_slot), Arc::clone(&output_tank))
        .with_container_slot_order(vec![
            Arc::clone(input_slot.handler().base()),
            Arc::clone(output_slot.handler().base()),
        ]);
        let machine = Machine::with_recipes(
            block_type,
            &SOLAR_ERRORS,
            1,
            slots,
            upgrades,
            recheck_offset,
            recipes,
            listener,
        )?;
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            input_tank,
            output_tank,
            input_slot,
            output_slot,
            peak_production_rate: 0.0,
            production_rate: 0.0,
            settings_checked: false,
        })
    }

    /// `onUpdateServer`: the peak production the biome allows, the sun's brightness now, the two
    /// container moves and then the recipe loop.
    pub fn tick(&mut self, host: &mut dyn ServerHost, place: MachinePlace) -> bool {
        if !self.settings_checked {
            let Some(climate) = calculate_solar_production(host, place.level, place.pos) else {
                return false;
            };
            self.peak_production_rate = MekanismConfig::general()
                .max_solar_neutron_activator_rate
                .get() as f32
                * climate;
            self.settings_checked = true;
        }
        // `canFunction() && canSeeSun()` (`TileEntitySolarNeutronActivator.java:175-189`): defer
        // without overwriting prior production state if any required level read is unavailable
        // (GAP(B2)).
        let (sees_sun, rate) = match read_sunlight(host, place) {
            SunlightSample::Unavailable => return false,
            SunlightSample::Dark => (false, 0.0),
            SunlightSample::ScalarApproximation(brightness) => {
                let rate = if can_function(&self.machine.machine) {
                    self.peak_production_rate * brightness
                } else {
                    0.0
                };
                (true, rate)
            }
        };
        self.machine.machine.set_function_gate(sees_sun);
        self.production_rate = rate;
        let (ticks_required, operations) = rate_settings(self.production_rate);
        self.machine.machine.set_ticks(ticks_required, operations);
        // `inputSlot.fillTankFromSlot(null)`, `outputSlot.drainTankIntoSlot(null)`: neither moves
        // the item anywhere, which is the in-place form of both.
        self.input_slot.fill_tank_in_place(host);
        self.output_slot.drain_tank_in_place(host);
        self.machine.tick(host)
    }

    /// `recalculateProductionRate`: the peak rate scaled by the sky's brightness, `Some(0.0)`
    /// while redstone-disabled or dark, or `None` when required level reads are unavailable
    /// (`GAP(B2)`).
    pub fn recalculate_production_rate(
        &self,
        host: &dyn ServerHost,
        place: MachinePlace,
    ) -> Option<f32> {
        if !can_function(&self.machine.machine) {
            return Some(0.0);
        }
        match read_sunlight(host, place) {
            SunlightSample::Dark => Some(0.0),
            SunlightSample::ScalarApproximation(brightness) => {
                Some(self.peak_production_rate * brightness)
            }
            SunlightSample::Unavailable => None,
        }
    }

    /// The peak production rate this machine settled on (`getPeakProductionRate`).
    pub const fn peak_production_rate(&self) -> f32 {
        self.peak_production_rate
    }

    /// The rate it is running at now (`getProductionRate`).
    pub const fn production_rate(&self) -> f32 {
        self.production_rate
    }

    /// The values the activator's menu tracks: a recipe machine's base list — `TileEntitySolarNeutronActivator`
    /// overrides no trackers.
    pub fn tracked_values(&self) -> BaseValues {
        self.machine.machine.menu_values()
    }

    /// The activator's tracked list: the base tile's alone.
    pub fn track_container(&self, tracked: &mut TrackedList) -> MenuPlan {
        self.machine.machine.track_container(tracked);
        self.machine.machine.menu_plan()
    }

    /// The layout of the values [`Self::track_container`] tracks, for the client's decode.
    pub fn menu_plan(&self) -> MenuPlan {
        self.machine.machine.menu_plan()
    }

    /// `GuiSolarNeutronActivator.addGuiElements`, over the values the menu tracks: the input and
    /// output gauges at the panel's two top corners and the progress arrow that fills while the
    /// machine runs.
    pub fn add_elements(
        &self,
        screen: &mut MekanismScreen,
        read: &MachineReadout,
        values: &MenuValues,
    ) {
        let input = tracked_tank(values, 0, crate::tanks::SOLAR_MAX_GAS, TankKind::Chemical);
        let output = tracked_tank(values, 1, crate::tanks::SOLAR_MAX_GAS, TankKind::Chemical);
        mekanism_machine_screens::processing::solar_neutron_activator(
            screen, read, &input, &output,
        );
    }
}

/// `createNewCachedRecipe`'s two rate settings, as the ticks and operations `Machine::set_ticks`
/// stores: below one operation a tick the operation takes `ceil(1 / rate)` ticks, and above it the
/// machine completes `rate` operations (truncated) a tick. `Mth.ceil` of a positive value.
pub fn rate_settings(production_rate: f32) -> (i32, i32) {
    if production_rate > 0.0 && production_rate < 1.0 {
        ((1.0 / production_rate).ceil() as i32, 1)
    } else {
        (1, production_rate as i32)
    }
}

/// `LightLevelUtils.getSunBrightness`: the level's sky light factor, the share of the sun's light
/// that reaches the world, dimmed by rain and thunder.
///
/// Sunrise's mod API does not expose positioned `EnvironmentAttributes.SKY_LIGHT_FACTOR` (`GAP(B2)`,
/// `#4749`), so this is the level-wide time/weather scalar over the reads it does expose. When
/// either `day_time` or `weather` is unavailable, returns `0.0` rather than fabricating clear
/// weather.
pub fn sun_brightness(host: &dyn ServerHost, level: LevelRef) -> f32 {
    let Some(day_time) = level.day_time(host) else {
        return 0.0;
    };
    let Some((rain, thunder)) = level.weather(host) else {
        return 0.0;
    };
    brightness_at(day_time, rain, thunder)
}

/// The sky light factor's own formula: the day time in ticks (`Level.getTimeOfDay`'s `0` at noon,
/// `0.5` at midnight), the rain level and the thunder level, each `0` to `1`.
pub fn brightness_at(day_time: i64, rain: f32, thunder: f32) -> f32 {
    let time_of_day = (day_time as f32 / 24_000.0 - 0.25).rem_euclid(1.0);
    let mut brightness = 1.0
        - (time_of_day * std::f32::consts::TAU)
            .cos()
            .mul_add(2.0, 0.2);
    brightness = brightness.clamp(0.0, 1.0);
    brightness = 1.0 - brightness;
    brightness *= 1.0 - rain * 5.0 / 16.0;
    brightness *= 1.0 - thunder * 5.0 / 16.0;
    brightness.max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    #[test]
    fn unavailable_level_reads_return_unavailable_and_preserve_prior_production_rate() {
        let mut host = FakeHost::new();
        let place = MachinePlace::new(host.level.level(), [0, 64, 0]);
        assert_eq!(read_sunlight(&host, place), SunlightSample::Unavailable);

        let mut sna =
            SolarNeutronActivator::new(Upgrades::none(&[]), 0, Recipes::installed()).unwrap();
        sna.settings_checked = true;
        sna.peak_production_rate = 4.0;
        sna.production_rate = 2.5;
        assert_eq!(sna.recalculate_production_rate(&host, place), None);
        assert!(!sna.tick(&mut host, place));
        // Deferring on `SunlightSample::Unavailable` must not overwrite prior production_rate.
        assert_eq!(sna.production_rate(), 2.5);
    }

    #[test]
    fn brightness_and_rate_settings_match_java_formula() {
        let noon_clear = brightness_at(6_000, 0.0, 0.0);
        let noon_rain = brightness_at(6_000, 1.0, 0.0);
        let noon_storm = brightness_at(6_000, 1.0, 1.0);
        let midnight = brightness_at(18_000, 0.0, 0.0);

        assert!((noon_clear - 1.0).abs() < 1e-5);
        assert!((noon_rain - (11.0 / 16.0)).abs() < 1e-5);
        assert!((noon_storm - (11.0 / 16.0) * (11.0 / 16.0)).abs() < 1e-5);
        assert_eq!(midnight, 0.0);

        assert_eq!(rate_settings(0.0), (1, 0));
        assert_eq!(rate_settings(0.5), (2, 1));
        assert_eq!(rate_settings(0.3), (4, 1));
        assert_eq!(rate_settings(2.9), (1, 2));
    }
}
