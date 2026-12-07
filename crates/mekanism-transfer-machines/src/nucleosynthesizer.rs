// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityAntiprotonicNucleosynthesizer`: making an item out of a chemical and time
//! (`mekanism:nucleosynthesizing`).
//!
//! Its recipe does two things a plain processing machine does not: it sets the operation's length
//! (the recipe's own `duration`), and it is paid for **with energy instead of speed** — the machine
//! runs `sqrt(stored / energyPerTick)` operations a tick, so a full buffer finishes a stack's worth
//! of work at once and an almost empty one crawls. That is
//! `NucleosynthesizerRecipeCacheLookupMonitor`: it reads the buffer before the recipe loop and after
//! it, runs the extra operations itself, and reports the energy that actually went, which the
//! screen shows as the process rate.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`NUCLEOSYNTHESIZER_ERRORS`] |
//! | `BASE_TICKS_REQUIRED = 20 * TICKS_PER_SECOND` | [`BASE_TICKS_REQUIRED`] |
//! | `MAX_GAS = 10 * BUCKET_VOLUME` | [`crate::tanks::NUCLEOSYNTHESIZER_MAX_GAS`] |
//! | `gasTank` (`BasicChemicalTank.input`) | [`Nucleosynthesizer::gas_tank`] |
//! | `onCachedRecipeChanged`'s duration | [`Nucleosynthesizer::sync_recipe`] |
//! | `NucleosynthesizerRecipeCacheLookupMonitor.updateAndProcess` | [`Nucleosynthesizer::tick`] |
//! | `getEnergyUsed`/`getProcessRate` | the same methods |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{
    ABSOLUTE_MAX_STACK_SIZE, ChemicalInventorySlot, EnergyInventorySlot, InputInventorySlot,
    OutputInventorySlot,
};
use mekanism_machine_screens::MachineReadout;
use mekanism_machine_screens::readout::{TankKind, tracked_tank};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::handlers::{ChemicalInputSlot, ItemInputSlot, ItemOutputSlot};
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicNucleosynthesizingRecipe;
use mekanism_recipes::cache::{
    CachedRecipe, ItemStackConstantChemicalToObjectCachedRecipe, RecipeError, TwoInputCachedRecipe,
    constant_use,
};
use mekanism_recipes::inputs::IInputHandler;
use mekanism_recipes::item_chemical_to_object::ItemStackChemicalToObjectRecipe;
use mekanism_recipes::nucleosynthesizing::NucleosynthesizingRecipe;
use mekanism_recipes::outputs::IOutputHandler;
use mekanism_screens::screen::MekanismScreen;
use mekanism_tile::menu_data::{BaseValues, MenuPlan, MenuScalar, MenuValues, TrackedList, track};
use mekanism_tile::prefab::Progress;
use mod_api::{Host, ItemStack, LegacyRandomSource, ServerHost};

use crate::Held;
use crate::tanks;

/// The errors the nucleosynthesizer tracks, in menu order.
pub const NUCLEOSYNTHESIZER_ERRORS: [RecipeError; 5] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityAntiprotonicNucleosynthesizer.BASE_TICKS_REQUIRED`: twenty seconds, and the length of
/// a machine with no recipe.
pub const BASE_TICKS_REQUIRED: i32 = 400;

/// The block this machine is declared as.
pub const BLOCK_ID: &str = "mekanism:antiprotonic_nucleosynthesizer";

/// The menu's name for `getEnergyUsed`, which the server tracks and the screen reads.
pub const ENERGY_USED: &str = "energy_used";

/// `BasicNucleosynthesizingRecipe` is both an item-and-chemical recipe and a constant-use one; the
/// port's `Held` forwards both families, so this impl names only the machine's own difference.
impl MachineRecipe for Held<BasicNucleosynthesizingRecipe> {
    type Kind = ();

    fn find(machine: &Machine, _kind: (), _cache_index: i32) -> Option<Arc<Self>> {
        let item = machine.slots.item_input();
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        table
            .nucleosynthesizing
            .cache
            .find_first_recipe(&item, &chemical)
            .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
    }

    fn cached(
        machine: &Machine,
        _kind: (),
        _cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        let item_slot = Arc::clone(machine.slots.input.as_ref().expect("the item input"));
        let output_slot = Arc::clone(machine.slots.output.as_ref().expect("the item output"));
        let gas = Arc::clone(machine.slots.tank.as_ref().expect("the gas tank"));
        let item = || {
            Box::new(ItemInputSlot::new(
                Arc::clone(&item_slot),
                RecipeError::NOT_ENOUGH_INPUT,
            )) as Box<dyn IInputHandler<Option<ItemStack>>>
        };
        let chemical = || {
            Box::new(ChemicalInputSlot::new(
                Arc::clone(&gas),
                RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
            )) as Box<dyn IInputHandler<ChemicalStack>>
        };
        let output = || {
            Box::new(ItemOutputSlot::new(
                Arc::clone(&output_slot),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )) as Box<dyn IOutputHandler<ItemStack>>
        };
        if recipe.per_tick_usage() {
            // `ItemStackConstantChemicalToObjectCachedRecipe.create(recipe, …, chemicalUsageMultiplier,
            // used -> usedSoFar = used, outputHandler)`, with the multiplier Java builds as
            // `ChemicalUsageMultiplier.constantUse(() -> ticksRequired, this::getTicksRequired)`.
            let ticks = Arc::clone(&machine.ticks);
            let more = Arc::clone(&machine.ticks);
            let saved = machine.used_so_far.clone().expect("saved by the machine");
            let changed = Arc::clone(&saved);
            let mut cached = ItemStackConstantChemicalToObjectCachedRecipe::new(
                recipe,
                machine.viewers.predicate(),
                item(),
                chemical(),
                constant_use(
                    move || ticks.ticks_required(),
                    move || more.ticks_required(),
                ),
                move |used| changed.store(used, std::sync::atomic::Ordering::Relaxed),
                output(),
            );
            cached.load_saved_usage_so_far(saved.load(std::sync::atomic::Ordering::Relaxed));
            Box::new(cached)
        } else {
            Box::new(TwoInputCachedRecipe::new(
                recipe,
                machine.viewers.predicate(),
                item(),
                chemical(),
                output(),
            ))
        }
    }
}

/// The Antiprotonic Nucleosynthesizer (`TileEntityAntiprotonicNucleosynthesizer`).
pub struct Nucleosynthesizer {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicNucleosynthesizingRecipe>>,
    /// The gas it consumes (`gasTank`).
    pub gas_tank: Arc<BasicChemicalTank>,
    /// The container that fills the gas tank (6, 69).
    pub gas_input_slot: Arc<ChemicalInventorySlot>,
    /// The item input (26, 40).
    pub input_slot: Arc<InputInventorySlot>,
    /// The item output (152, 40).
    pub output_slot: Arc<OutputInventorySlot>,
    /// The charging slot (173, 69).
    pub energy_slot: Arc<EnergyInventorySlot>,
    /// The recipe the operation's length came from, so a change is noticed once.
    recipe: Option<Arc<Held<BasicNucleosynthesizingRecipe>>>,
    /// The stream the extra operations draw from. The shapes this machine runs draw nothing, so the
    /// stream exists only so the loop can be driven outside the cache's own tick.
    extra_random: LegacyRandomSource,
    /// `clientEnergyUsed`: the energy the last tick actually spent (`getEnergyUsed`).
    client_energy_used: i32,
}

impl Nucleosynthesizer {
    /// The machine at Java's slot coordinates.
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(BLOCK_ID).expect("a declared machine");
        let listener = MachineListener::new();
        let validator_recipes = recipes.clone();
        let gas_tank = tanks::recipe_input_tank(
            tanks::NUCLEOSYNTHESIZER_MAX_GAS,
            move |_host: &dyn Host, chemical: &ChemicalResource| {
                tanks::nucleosynthesizing_recipe_uses(&validator_recipes, chemical)
            },
            Some(listener.contents()),
        );
        let dynamic_gas: Arc<dyn ChemicalTank> = Arc::clone(&gas_tank) as Arc<dyn ChemicalTank>;
        let gas_input_slot = ChemicalInventorySlot::fill_or_convert(
            dynamic_gas,
            Arc::new(mekanism_machines::conversions::ChemicalConversionTable::new(recipes.clone())),
            Some(listener.contents()),
            6,
            69,
        );
        let item_recipes = recipes.clone();
        let insert_recipes = recipes.clone();
        let gas = Arc::clone(&gas_tank);
        let input = InputInventorySlot::at_with_insert_predicate(
            ABSOLUTE_MAX_STACK_SIZE,
            move |item, _| {
                let gas = gas
                    .resource()
                    .map(|r| ChemicalStack::new(r.id().clone(), 1))
                    .unwrap_or_default();
                insert_recipes.table().is_some_and(|table| {
                    table
                        .nucleosynthesizing
                        .cache
                        .contains_input_ab(&item.to_stack(1), &gas)
                })
            },
            move |_, item| {
                item_recipes.table().is_some_and(|table| {
                    table
                        .nucleosynthesizing
                        .cache
                        .contains_input_a(&item.to_stack(1))
                })
            },
            Some(listener.contents()),
            26,
            40,
        );
        let output = OutputInventorySlot::at(Some(listener.contents()), 152, 40);
        let slots = MachineSlots::of(
            Some(Arc::clone(input.base())),
            Some(Arc::clone(output.base())),
        )
        .with_chemical(Arc::clone(&gas_input_slot), Arc::clone(&gas_tank));
        let mut machine = Machine::with_recipes(
            block_type,
            &NUCLEOSYNTHESIZER_ERRORS,
            BASE_TICKS_REQUIRED,
            slots,
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_used_so_far();
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            machine.energy_container(),
            Arc::new(mekanism_machines::conversions::EnergyConversionTable::new(
                recipes,
            )),
            Some(listener.contents()),
            173,
            69,
        );
        machine.slots = machine
            .slots
            .with_energy(Arc::clone(&energy_slot))
            .with_container_slot_order(vec![
                Arc::clone(gas_input_slot.handler().base()),
                Arc::clone(input.base()),
                Arc::clone(output.base()),
                Arc::clone(energy_slot.base()),
            ]);
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            gas_tank,
            gas_input_slot,
            input_slot: input,
            output_slot: output,
            energy_slot,
            recipe: None,
            extra_random: LegacyRandomSource::new(0x4E55_1C10),
            client_energy_used: 0,
        })
    }

    /// `onUpdateServer`: the recipe's duration, then `NucleosynthesizerRecipeCacheLookupMonitor`'s
    /// energy-for-speed loop.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.sync_recipe(host);
        // `super.onUpdateServer`'s container steps, then the monitor's own loop: `prev` is read
        // between them, which is what `ProcessSlots`' order is.
        self.machine.machine.fill_containers(host);
        let before = self.machine.machine.energy.amount_as_long();
        if !self.machine.process(host) {
            // "If we don't have a cached recipe so didn't process anything at all just return zero."
            self.client_energy_used = 0;
            return false;
        }
        let energy_per_tick = i64::from(self.machine.machine.energy.energy_per_tick());
        if energy_per_tick > 0 {
            // `toProcess = (int) Math.sqrt(prev / (double) energyPerTick)`, then `toProcess - 1`
            // more operations (the tick's own loop already ran one).
            let to_process = (before.max(0) as f64 / energy_per_tick as f64).sqrt() as i32;
            let Self {
                machine,
                extra_random,
                ..
            } = self;
            for _ in 0..to_process.saturating_sub(1) {
                if let Some(cached) = machine.caches.slot(0).and_then(|slot| slot.cached_mut()) {
                    cached.process(host, extra_random);
                }
            }
        }
        let after = self.machine.machine.energy.amount_as_long();
        self.client_energy_used = i64::from(0).max(before - after).min(i64::from(i32::MAX)) as i32;
        self.machine.machine.monitor.persist();
        false
    }

    /// `onCachedRecipeChanged`: the recipe's duration becomes the operation's ticks.
    ///
    /// "Because we don't support speed or energy upgrades we can do this in a much cleaner way than
    /// how we have to do it for the PRC."
    fn sync_recipe(&mut self, host: &dyn Host) {
        let next = crate::recipe::upcoming_recipe(&self.machine);
        if !crate::recipe::changed(self.recipe.as_ref(), next.as_ref()) {
            let _ = host;
            return;
        }
        let duration = next
            .as_ref()
            .map_or(BASE_TICKS_REQUIRED, |recipe| recipe.inner().duration());
        self.recipe = next;
        if self.machine.machine.progress.base_ticks_required() != duration {
            self.machine.machine.progress = Progress::new(duration);
            self.machine.recalculate_upgrades();
            // The container's rates follow the new length (`energyContainer.updateEnergy`).
            self.machine
                .machine
                .energy
                .update_energy(self.machine.machine.upgrades.max_lookup());
        }
    }

    /// `getEnergyUsed`: the energy the last tick spent, which the screen shows.
    pub fn energy_used(&self) -> i32 {
        self.client_energy_used
    }

    /// The machine's own tracked scalar, by the name the menu tracks it under: `getEnergyUsed`
    /// (`TileEntityAntiprotonicNucleosynthesizer.java:248-253`).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        match name {
            ENERGY_USED => Some(MenuScalar::Int(self.client_energy_used)),
            _ => None,
        }
    }

    /// `getProcessRate`: how much of a tick's worth of energy the machine is spending, which is how
    /// fast it is running relative to one operation a tick.
    pub fn process_rate(&self) -> f64 {
        let energy_per_tick = self.machine.machine.energy.energy_per_tick();
        if energy_per_tick <= 0 {
            return 0.0;
        }
        f64::from(self.energy_used()) / f64::from(energy_per_tick)
    }

    /// The chemical the current operation has spent (`getSavedUsedSoFar`).
    pub fn used_so_far(&self) -> i32 {
        self.machine
            .machine
            .used_so_far
            .as_ref()
            .map_or(0, |used| used.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// `saveAdditional`: the base's fields and `used_so_far`.
    pub fn save(&self, tag: &mut mod_api::Compound) {
        self.machine.save(tag);
    }

    /// `loadAdditional`.
    pub fn load(&mut self, tag: &mod_api::Compound) {
        self.machine.load(tag);
    }

    /// The values the nucleosynthesizer's menu tracks: a progress recipe machine's base list.
    pub fn tracked_values(&self) -> BaseValues {
        self.machine.machine.menu_values()
    }

    /// `TileEntityAntiprotonicNucleosynthesizer.addContainerTrackers`
    /// (`TileEntityAntiprotonicNucleosynthesizer.java:248-253`): the base list, then `getEnergyUsed`.
    pub fn track_container(&self, tracked: &mut TrackedList) -> MenuPlan {
        let mut plan = track(tracked, &self.tracked_values());
        plan.track_machine(tracked, ENERGY_USED, self.client_energy_used);
        plan
    }

    /// The layout of the values [`Self::track_container`] tracks, for the client's decode.
    pub fn menu_plan(&self) -> MenuPlan {
        let mut tracked = TrackedList::new();
        self.track_container(&mut tracked)
    }

    /// `GuiAntiprotonicNucleosynthesizer.addGuiElements`, over the values the menu tracks: the
    /// inner screen that reports the process rate, the energy tab, the small medium chemical and
    /// energy gauges and the rate bar.
    pub fn add_elements(
        &self,
        screen: &mut MekanismScreen,
        read: &MachineReadout,
        values: &MenuValues,
    ) {
        let gas = tracked_tank(
            values,
            0,
            crate::tanks::NUCLEOSYNTHESIZER_MAX_GAS,
            TankKind::Chemical,
        );
        // `getProcessRate` is `getEnergyUsed / getEnergyPerTick`, both of which the menu tracks.
        let rated = values.clone();
        let process_rate: Arc<dyn Fn() -> f64 + Send + Sync> = Arc::new(move || {
            let per_tick = rated.energy_per_tick();
            if per_tick <= 0 {
                return 0.0;
            }
            f64::from(rated.i32_at(ENERGY_USED)) / f64::from(per_tick)
        });
        mekanism_machine_screens::advanced::antiprotonic_nucleosynthesizer(
            screen,
            read,
            &gas,
            process_rate,
        );
    }
}
