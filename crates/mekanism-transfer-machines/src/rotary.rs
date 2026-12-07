// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityRotaryCondensentrator`: condensing a fluid into a chemical and decondensating it back.
//!
//! The machine has one mode: `mode = true` is fluid → chemical (condensentrating), `false` is
//! chemical → fluid (decondensentrating). The mode decides which tank is the input and which is the
//! output, which slot moves fluid each tick, which direction's recipes are looked up and which tank
//! the ejector and the comparator read.
//!
//! It is an exponential machine (`TileEntityExponentialMachine`): a speed upgrade doubles the
//! operations a tick completes instead of shortening the operation, so four upgrades turn one
//! operation a tick into sixteen.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`ROTARY_ERRORS`] |
//! | `CAPACITY = 10 * BUCKET_VOLUME` | [`crate::tanks::ROTARY_CAPACITY`] |
//! | `gasTank`/`fluidTank` (`BasicChemicalTank.create`/`BasicFluidTank.create`) | [`crate::tanks::rotary_gas_tank`], [`crate::tanks::rotary_fluid_tank`] |
//! | `getRecipe` (`mode ? findFirstRecipe(fluid) : findFirstRecipe(chemical)`) | [`BasicRotaryRecipe`]'s `find` |
//! | `createNewCachedRecipe` → `RotaryCachedRecipe` | the same impl's `cached` |
//! | `nextMode`/`previousMode` | [`RotaryCondensentrator::set_mode`] |
//! | `saveSustainedData`'s `mode` | [`RotaryCondensentrator::save`], [`RotaryCondensentrator::load`] |

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::Held;
use mekanism_api::PreconditionError;
use mekanism_api::chemical::BasicChemicalTank;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_inventory::slot::{
    BasicInventorySlot, ChemicalInventorySlot, EnergyInventorySlot, FluidInventorySlot,
};
use mekanism_machine_screens::MachineReadout;
use mekanism_machine_screens::readout::{TankKind, tracked_tank};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::handlers::ChemicalInputSlot;
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicRotaryRecipe;
use mekanism_recipes::cache::{CachedRecipe, RecipeError, RotaryCachedRecipe};
use mekanism_screens::screen::MekanismScreen;
use mekanism_tile::menu_data::{BaseValues, MenuPlan, MenuScalar, MenuValues, TrackedList, track};
use mod_api::{Host, JavaString, ServerHost, Tag};

use crate::handlers::{ChemicalOutputSlot, FluidInputSlot, FluidOutputSlot};
use crate::tanks;

/// The errors the rotary condensentrator tracks, in menu order.
pub const ROTARY_ERRORS: [RecipeError; 7] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE,
    RecipeError::create("mekanism:not_enough_fluid_input"),
    RecipeError::create("mekanism:not_enough_gas_input"),
    RecipeError::create("mekanism:not_enough_space_gas_output"),
    RecipeError::create("mekanism:not_enough_space_fluid_output"),
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// The block this machine is declared as.
pub const BLOCK_ID: &str = "mekanism:rotary_condensentrator";

/// `DEFAULT_MODE`: the machine starts decondensentrating (chemical → fluid).
pub const DEFAULT_MODE: bool = false;

/// The menu's name for `getMode`, which the server tracks and the screen reads.
pub const MODE: &str = "mode";

impl MachineRecipe for Held<BasicRotaryRecipe> {
    /// The direction the machine is in (`getMode`), which picks the input and the cache's recipe:
    /// `true` condenses a fluid, `false` decondensates a chemical. Java reads the tile's field; the
    /// port's recipe lookup and cache builder see only the base machine, and the cached recipe's
    /// own mode supplier is a separate handle on the same flag, so both are updated together.
    type Kind = bool;

    fn find(machine: &Machine, mode: bool, _cache_index: i32) -> Option<Arc<Self>> {
        let table = machine.table()?;
        if mode {
            let fluid = machine.slots.fluid_input();
            table
                .rotary
                .cache
                .find_first_recipe_fluid(&fluid)
                .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
        } else {
            let chemical = machine.slots.chemical_input();
            table
                .rotary
                .cache
                .find_first_recipe_chemical(&chemical)
                .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
        }
    }

    fn cached(
        machine: &Machine,
        mode: bool,
        _cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        let gas = Arc::clone(machine.slots.tank.as_ref().expect("the rotary's gas tank"));
        let fluid = Arc::clone(
            machine
                .slots
                .fluid_tank
                .as_ref()
                .expect("the rotary's fluid tank"),
        );
        Box::new(RotaryCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(FluidInputSlot::new(
                Arc::clone(&fluid),
                RecipeError::create("mekanism:not_enough_fluid_input"),
            )),
            Box::new(ChemicalInputSlot::new(
                Arc::clone(&gas),
                RecipeError::create("mekanism:not_enough_gas_input"),
            )),
            Box::new(ChemicalOutputSlot::new(
                gas,
                RecipeError::create("mekanism:not_enough_space_gas_output"),
            )),
            Box::new(FluidOutputSlot::new(
                fluid,
                RecipeError::create("mekanism:not_enough_space_fluid_output"),
            )),
            // The cache is rebuilt when the direction flips (`isInputValid` fails then, as Java's
            // does), so the direction it was built for is the direction it runs.
            move || mode,
        ))
    }
}

/// The Rotary Condensentrator (`TileEntityRotaryCondensentrator`).
pub struct RotaryCondensentrator {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicRotaryRecipe>>,
    /// The chemical tank (`gasTank`), which is the input in one mode and the output in the other.
    pub gas_tank: Arc<BasicChemicalTank>,
    /// The fluid tank (`fluidTank`), the same way round.
    pub fluid_tank: Arc<BasicFluidTank>,
    /// The slot that fills the chemical tank (5, 25).
    pub gas_input_slot: Arc<ChemicalInventorySlot>,
    /// The slot a drained container moves to (5, 56).
    pub gas_output_slot: Arc<BasicInventorySlot>,
    /// The slot that fills the fluid tank (155, 25).
    pub fluid_input_slot: Arc<FluidInventorySlot>,
    /// The slot a drained container moves to (155, 56).
    pub fluid_output_slot: Arc<BasicInventorySlot>,
    /// The charging slot (155, 5).
    pub energy_slot: Arc<EnergyInventorySlot>,
    /// `mode`: `true` condenses a fluid into a chemical.
    mode: Arc<AtomicBool>,
}

impl RotaryCondensentrator {
    /// The machine at Java's slot coordinates.
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(BLOCK_ID).expect("a declared machine");
        let listener = MachineListener::new();
        let mode = Arc::new(AtomicBool::new(DEFAULT_MODE));
        let gas_tank = tanks::rotary_gas_tank(
            Arc::clone(&mode),
            recipes.clone(),
            Some(listener.contents()),
        );
        let fluid_tank = tanks::rotary_fluid_tank(
            Arc::clone(&mode),
            recipes.clone(),
            Some(listener.contents()),
        );
        let dynamic_gas: Arc<dyn mekanism_api::chemical::ChemicalTank> =
            Arc::clone(&gas_tank) as Arc<dyn mekanism_api::chemical::ChemicalTank>;
        let dynamic_fluid: Arc<dyn mekanism_api::fluid::FluidTank> =
            Arc::clone(&fluid_tank) as Arc<dyn mekanism_api::fluid::FluidTank>;
        let gas_mode = Arc::clone(&mode);
        let gas_input_slot = ChemicalInventorySlot::rotary(
            dynamic_gas,
            Arc::new(move || !gas_mode.load(Ordering::Relaxed)),
            Some(listener.contents()),
            5,
            25,
        );
        let gas_output_slot =
            mekanism_inventory::slot::OutputInventorySlot::at(Some(listener.contents()), 5, 56);
        let fluid_mode = Arc::clone(&mode);
        let fluid_input_slot = FluidInventorySlot::rotary(
            dynamic_fluid,
            Arc::new(move || fluid_mode.load(Ordering::Relaxed)),
            Some(listener.contents()),
            155,
            25,
        );
        let fluid_output_slot =
            mekanism_inventory::slot::OutputInventorySlot::at(Some(listener.contents()), 155, 56);
        let slots = MachineSlots::of(
            Some(Arc::clone(gas_input_slot.handler().base())),
            Some(Arc::clone(fluid_output_slot.base())),
        )
        .with_tank(Arc::clone(&gas_tank))
        // `getFluidTanks()`' order for the menu: the condensentrator's tank is filled by its slot,
        // which `with_fluid` would also declare as the machine's fluid slot, and the menu reads
        // only the list (`docs/gaps/port-w32.md`).
        .with_fluid_tank_order(vec![Arc::clone(&fluid_tank)]);
        let mut machine = Machine::with_recipes(
            block_type,
            &ROTARY_ERRORS,
            1,
            slots,
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_exponential_speed();
        machine.slots.fluid_tank = Some(Arc::clone(&fluid_tank));
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            machine.energy_container(),
            Arc::new(mekanism_machines::conversions::EnergyConversionTable::new(
                recipes,
            )),
            Some(listener.contents()),
            155,
            5,
        );
        machine.slots = machine
            .slots
            .with_energy(Arc::clone(&energy_slot))
            .with_container_slot_order(vec![
                Arc::clone(gas_input_slot.handler().base()),
                Arc::clone(gas_output_slot.base()),
                Arc::clone(fluid_input_slot.handler().base()),
                Arc::clone(fluid_output_slot.base()),
                Arc::clone(energy_slot.base()),
            ]);
        Ok(Self {
            machine: ProgressMachine::new(machine, DEFAULT_MODE),
            gas_tank,
            fluid_tank,
            gas_input_slot,
            gas_output_slot: Arc::clone(gas_output_slot.base()),
            fluid_input_slot,
            fluid_output_slot: Arc::clone(fluid_output_slot.base()),
            energy_slot,
            mode,
        })
    }

    /// `onUpdateServer`: the charging slot and the mode's two container moves, then the recipe
    /// loop.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.energy_slot.fill_container_or_convert(host);
        if self.get_mode() {
            // Fluid to gas: the fluid slot fills the fluid tank, the gas slot drains the gas tank.
            self.fluid_input_slot
                .fill_tank_from_slot(host, &self.fluid_output_slot);
            self.gas_input_slot
                .drain_tank_into_slot(host, &self.gas_output_slot);
        } else {
            // Gas to fluid: the gas slot fills the gas tank, the fluid slot drains the fluid tank.
            self.gas_input_slot
                .fill_tank_from_slot(host, &self.gas_output_slot);
            self.fluid_input_slot
                .drain_tank_into_slot(host, &self.fluid_output_slot);
        }
        self.machine.tick(host)
    }

    /// `getMode`: `true` while it condenses a fluid into a chemical.
    pub const fn get_mode(&self) -> bool {
        self.machine.kind
    }

    /// `setMode`/`nextMode`: flip the direction, reporting whether it changed.
    pub fn set_mode(&mut self, mode: bool) -> bool {
        if self.get_mode() == mode {
            return false;
        }
        self.machine.kind = mode;
        self.mode.store(mode, Ordering::Relaxed);
        // The cached recipe belongs to the other direction: `invalidateCache` rebuilds it from the
        // new mode's input on the next tick.
        for slot in 0..self.machine.caches.len() {
            if let Some(slot) = self.machine.caches.slot(slot as i32) {
                slot.invalidate();
                slot.input_changed();
            }
        }
        self.machine.machine.mark_dirty();
        true
    }

    /// `nextMode`: the other direction.
    pub fn next_mode(&mut self) -> bool {
        self.set_mode(!self.get_mode())
    }

    /// `isCondensentrating()`: the machine is decondensentrating when `mode` is false.
    pub const fn is_condensentrating(&self) -> bool {
        !self.machine.kind
    }

    /// `readSustainedData`'s `mode`.
    pub fn load(&mut self, host: &dyn mod_api::Host, tag: &mod_api::Compound) {
        self.machine.machine.load_with_host(host, tag);
        let mode = match tag.get(&JavaString::from(
            mekanism_api::serialization_constants::MODE,
        )) {
            Some(Tag::Byte(value)) => *value != 0,
            _ => DEFAULT_MODE,
        };
        // The saved mode is the machine's direction, not a toggle: it replaces the old one and
        // drops any cached recipe built for the opposite direction.
        if self.machine.kind != mode {
            self.machine.kind = mode;
            self.mode.store(mode, Ordering::Relaxed);
            for slot in 0..self.machine.caches.len() {
                if let Some(slot) = self.machine.caches.slot(slot as i32) {
                    slot.invalidate();
                    slot.input_changed();
                }
            }
        }
    }

    /// `writeSustainedData`'s `mode`.
    pub fn save(&self, tag: &mut mod_api::Compound) {
        self.machine.save(tag);
        self.save_fields(tag);
    }

    /// Writes this tile's fields after the base machine has saved its state and upgrades.
    pub fn save_fields(&self, tag: &mut mod_api::Compound) {
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::MODE),
            Tag::Byte(i8::from(self.get_mode())),
        );
    }

    /// The values the condensentrator's menu tracks: an exponential recipe machine's base list
    /// (`TileEntityRecipeMachine`'s lamps and `TileEntityProgressMachine`'s progress pair).
    pub fn tracked_values(&self) -> BaseValues {
        self.machine.machine.menu_values()
    }

    /// `TileEntityRotaryCondensentrator.addContainerTrackers`
    /// (`TileEntityRotaryCondensentrator.java:298-303`): the base list, then `getMode`.
    ///
    /// The tracked value is the shared cell its recipe caches read, so a direction change reaches
    /// the menu without a second copy of the flag: the cell stays because the tanks' `'static`
    /// predicate closures share it (`docs/gaps/port-w41.md`), and the seam reads it.
    pub fn track_container(&self, tracked: &mut TrackedList) -> MenuPlan {
        let mut plan = track(tracked, &self.tracked_values());
        plan.track_machine(tracked, MODE, self.get_mode());
        plan
    }

    /// The machine's own tracked scalar, by the name the menu tracks it under: `getMode`
    /// (`TileEntityRotaryCondensentrator.java:298-303`).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        match name {
            MODE => Some(MenuScalar::Bool(self.get_mode())),
            _ => None,
        }
    }

    /// The layout of the values [`Self::track_container`] tracks, for the client's decode.
    pub fn menu_plan(&self) -> MenuPlan {
        let mut tracked = TrackedList::new();
        self.track_container(&mut tracked)
    }

    /// `GuiRotaryCondensentrator.addGuiElements`, over the values the menu tracks: the two arrows
    /// into the tanks, the power bar, the energy tab, the fluid and chemical gauges, the pair of
    /// progress arrows and the mode toggle.
    pub fn add_elements(
        &self,
        screen: &mut MekanismScreen,
        read: &MachineReadout,
        values: &MenuValues,
        pos: mod_api::BlockPos,
    ) {
        let gas = tracked_tank(values, 0, crate::tanks::ROTARY_CAPACITY, TankKind::Chemical);
        let fluid = tracked_tank(values, 0, crate::tanks::ROTARY_CAPACITY, TankKind::Fluid);
        let toggled = values.clone();
        let mode: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(move || toggled.bool_at(MODE));
        mekanism_machine_screens::advanced::rotary_condensentrator(
            screen, read, &fluid, &gas, mode, pos,
        );
    }

    /// `getRedstoneLevel`: the tank the current direction fills.
    pub fn redstone_level(&self, host: &dyn Host) -> i32 {
        use mekanism_api::resource::ResourceContainer;
        let (amount, capacity) = if self.get_mode() {
            let resource = self.fluid_tank.resource();
            (
                self.fluid_tank.amount_as_long(),
                self.fluid_tank.capacity_as_long(host, resource.as_ref()),
            )
        } else {
            let resource = self.gas_tank.resource();
            (
                self.gas_tank.amount_as_long(),
                self.gas_tank.capacity_as_long(host, resource.as_ref()),
            )
        };
        if capacity <= 0 {
            return 0;
        }
        let filled = amount.saturating_mul(15) / capacity;
        filled.clamp(0, 15) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::AutomationType;
    use mekanism_api::chemical::{ChemicalResource, ids as chem_ids};
    use mekanism_api::energy::EnergyContainer;
    use mekanism_api::resource::ResourceContainer;
    use mod_api::prelude::BlockStatesHost;
    use mod_api::{Compound, FluidResource, FluidStack, HostTransaction};

    #[test]
    fn rotary_mode_toggle_swaps_external_tank_directions_and_persists_state() {
        let mut host = crate::test_support::host();
        let recipes = Recipes::fixed(crate::test_support::table());
        let mut rotary =
            RotaryCondensentrator::new(Upgrades::none(&[]), 0, recipes.clone()).unwrap();
        let water_key = host.fluid_key("minecraft:water").expect("water fluid key");
        let water = FluidResource::of(&FluidStack::new(water_key, 1));
        let steam = ChemicalResource::parse(chem_ids::STEAM).unwrap();

        // Seed both tanks internally so we can observe mode-dependent external extraction & comparator.
        let inserted_energy = host
            .transaction(|host, tx| -> Result<i32, ()> {
                assert_eq!(
                    rotary
                        .gas_tank
                        .insert(&steam, 5_000, host, tx, AutomationType::Internal)
                        .unwrap(),
                    5_000
                );
                assert_eq!(
                    rotary
                        .fluid_tank
                        .insert(&water, 2_000, host, tx, AutomationType::Internal)
                        .unwrap(),
                    2_000
                );
                Ok(rotary
                    .machine
                    .machine
                    .energy
                    .insert_energy(4_000, host, tx, AutomationType::Internal)
                    .unwrap())
            })
            .unwrap();
        assert!(inserted_energy > 0);

        // Default mode `false` (Condensentrating: gas -> fluid):
        // fluid_tank allows external extract, gas_tank refuses external extract; comparator reads gas_tank.
        assert!(!rotary.get_mode());
        assert!(rotary.is_condensentrating());
        assert!(
            !rotary
                .gas_tank
                .is_current_valid_for_extraction(AutomationType::External)
        );
        assert!(
            rotary
                .fluid_tank
                .is_current_valid_for_extraction(AutomationType::External)
        );
        assert_eq!(rotary.redstone_level(&host), 7);

        // Toggle to `true` (Decondensentrating: fluid -> gas):
        // directions swap cleanly and comparator reads fluid_tank.
        assert!(rotary.next_mode());
        assert!(rotary.get_mode());
        assert!(!rotary.is_condensentrating());
        assert!(
            rotary
                .gas_tank
                .is_current_valid_for_extraction(AutomationType::External)
        );
        assert!(
            !rotary
                .fluid_tank
                .is_current_valid_for_extraction(AutomationType::External)
        );
        assert_eq!(rotary.redstone_level(&host), 3);

        // Save and restore: mode, tanks, and energy all survive.
        let mut tag = Compound::new();
        rotary.save(&mut tag);
        let mut restored = RotaryCondensentrator::new(Upgrades::none(&[]), 0, recipes).unwrap();
        restored.load(&host, &tag);
        assert!(restored.get_mode());
        assert_eq!(restored.gas_tank.amount_as_long(), 5_000);
        assert_eq!(restored.fluid_tank.amount_as_long(), 2_000);
        assert_eq!(
            restored.machine.machine.energy.amount_as_long(),
            i64::from(inserted_energy)
        );
    }
}
