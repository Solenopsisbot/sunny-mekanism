// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Metallurgic Infuser (`TileEntityMetallurgicInfuser`).
//!
//! An item and an infuse type in, one item out. Three things are this machine's own:
//!
//! - **the infuse-type tank** (`infusionTank`): 1000 units (`MAX_INFUSE`, `FluidType.BUCKET_VOLUME`),
//!   filled from a chemical container item in its own slot at (17, 35), and dumped by the screen's
//!   dump button;
//! - **the saved `used_so_far`**: an infusing recipe with `per_tick_usage` drains its chemical a
//!   tick at a time through B6's `ItemStackConstantChemicalToObjectCachedRecipe`, which spreads
//!   `ticksRequired` units over the operation
//!   (`ChemicalUsageMultiplier.constantUse(() -> ticksRequired, this::getTicksRequired)`);
//! - **the item and the tank validate each other**: the input slot accepts an item only if the tank
//!   holds a chemical some recipe pairs with it (`containsRecipeAB`), and the tank accepts a
//!   chemical only if what the input holds has a recipe with it as the second input
//!   (`containsRecipeBA`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`INFUSER_ERRORS`] |
//! | `MAX_INFUSE = FluidType.BUCKET_VOLUME` | [`MAX_INFUSE`] |
//! | `BASE_TICKS_REQUIRED = 10 * 20` | [`INFUSER_BASE_TICKS`] |
//! | `BasicChemicalTank.create(MAX_INFUSE, …)` | [`Infuser::new`] |
//! | `getRecipe` → `findFirstRecipe(itemInputHandler, infusionInputHandler)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe`'s two shapes | [`cached_infusing`] |
//! | `saveAdditional`/`loadAdditional`'s `used_so_far` | [`Machine::save`]/[`Machine::load`] |
//! | `dump()` (`ContainerType.CHEMICAL.dumpOrClearContents`) | [`Infuser::dump`] |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_api::resource::ResourceContainer;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{
    BasicInventorySlot, ChemicalInventorySlot, EnergyInventorySlot, InputInventorySlot,
    OutputInventorySlot,
};
use mekanism_recipes::basic::BasicMetallurgicInfuserRecipe;
use mekanism_recipes::cache::{CachedRecipe, RecipeError, constant_use};
use mod_api::{HostTransaction, ItemResource, ServerHost};

use crate::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use crate::conversions::{ChemicalConversionTable, EnergyConversionTable};
use crate::recipe::{MachineRecipe, ProgressMachine};

/// `TileEntityMetallurgicInfuser.TRACKED_ERROR_TYPES`, in menu order.
pub const INFUSER_ERRORS: [RecipeError; 5] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityMetallurgicInfuser.MAX_INFUSE`: `FluidType.BUCKET_VOLUME`, 1000 units.
pub const MAX_INFUSE: i64 = 1000;

/// `TileEntityMetallurgicInfuser.BASE_TICKS_REQUIRED`: `10 * SharedConstants.TICKS_PER_SECOND`.
pub const INFUSER_BASE_TICKS: i32 = 10 * 20;

/// `createNewCachedRecipe` for a metallurgic infusing recipe: the per-tick shape when the recipe
/// asks for it, the two-input shape otherwise.
///
/// The infuser's per-tick total is `ticksRequired` units
/// (`ChemicalUsageMultiplier.constantUse(() -> ticksRequired, this::getTicksRequired)`), not the
/// advanced machine's `getBaseUsage` — the factory of the infusing kind uses the factory's rule
/// ([`crate::advanced::cached_item_chemical`] with a constant usage).
pub fn cached_infusing(
    machine: &Machine,
    cache_index: i32,
    recipe: Arc<BasicMetallurgicInfuserRecipe>,
) -> Box<dyn CachedRecipe<BasicMetallurgicInfuserRecipe>> {
    let total = Arc::clone(&machine.ticks);
    let ticks = Arc::clone(&machine.ticks);
    crate::advanced::cached_item_chemical(
        machine,
        cache_index,
        recipe,
        constant_use(
            move || total.ticks_required(),
            move || ticks.ticks_required(),
        ),
    )
}

impl MachineRecipe for BasicMetallurgicInfuserRecipe {
    type Kind = ();

    fn find(machine: &Machine, _kind: (), cache_index: i32) -> Option<Arc<Self>> {
        let item = machine
            .slots
            .process(cache_index)
            .expect("the infuser's item slots")
            .item_input();
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        table
            .metallurgic_infusing
            .cache
            .find_first_recipe(&item, &chemical)
            .map(Arc::clone)
    }

    fn cached(
        machine: &Machine,
        _kind: (),
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        cached_infusing(machine, cache_index, recipe)
    }
}

/// Whether the infuser's tank takes `chemical` with `input` in its input slot
/// (`containsRecipeBA`, the tank's insert predicate).
pub fn pair_accepts(
    recipes: &Recipes,
    input: Option<&Arc<BasicInventorySlot>>,
    chemical: &ChemicalResource,
) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    let item = input.and_then(|slot| slot.as_item_stack());
    recipes.table().is_some_and(|table| {
        table
            .metallurgic_infusing
            .cache
            .contains_input_ba(&item, &stack)
    })
}

/// Whether any infusing recipe uses `chemical` as its second input (`containsRecipeB`, the tank's
/// validator).
pub fn chemical_accepts(recipes: &Recipes, chemical: &ChemicalResource) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes
        .table()
        .is_some_and(|table| table.metallurgic_infusing.cache.contains_input_b(&stack))
}

/// The Metallurgic Infuser (`TileEntityMetallurgicInfuser`).
pub struct Infuser {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<BasicMetallurgicInfuserRecipe>,
}

impl Infuser {
    /// The infuser, with Java's slot layout: the infusion slot at (17, 35), the item input at
    /// (51, 43), the output at (109, 43) and the charging slot at (143, 35).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:metallurgic_infuser").expect("a declared machine");
        let listener = MachineListener::new();
        // `getInitialChemicalTanks` runs before `getInitialInventory`, so the tank exists when the
        // input slot's validator is built.
        // `getInitialChemicalTanks` runs before `getInitialInventory`, but the tank's *insert*
        // predicate asks what the input slot holds (`containsRecipeBA(inputSlot.resource(),
        // chemicalType)`), so the slot is handed to it through a cell the same way the combiner's
        // two slots see each other.
        let input_cell: crate::combiner::SlotCell = Arc::new(std::sync::OnceLock::new());
        let tank = Arc::new(
            BasicChemicalTank::create_full(
                MAX_INFUSE,
                // `ConstantPredicates.alwaysTrueBi()`: external extraction is allowed.
                |_, _| true,
                {
                    let recipes = recipes.clone();
                    let input_cell = Arc::clone(&input_cell);
                    move |chemical: &ChemicalResource, _automation: mekanism_api::AutomationType| {
                        pair_accepts(&recipes, input_cell.get(), chemical)
                    }
                },
                // `this::containsRecipeB`: any recipe whose second input is this chemical.
                {
                    let recipes = recipes.clone();
                    move |_host: &dyn mod_api::Host, chemical: &ChemicalResource| {
                        chemical_accepts(&recipes, chemical)
                    }
                },
                None,
                None,
                None,
                Some(listener.contents()),
            )
            .expect("a positive capacity"),
        );
        let input = {
            // `(itemType, _) -> containsRecipeAB(itemType, infusionTank.resource())`.
            let recipes = recipes.clone();
            let tank = Arc::clone(&tank);
            let input_listener = listener.clone();
            InputInventorySlot::at_validated(
                move |_host, resource| {
                    let Some(stack) = resource.to_stack(1) else {
                        return false;
                    };
                    let chemical = crate::handlers::chemical_of(&tank);
                    recipes.table().is_some_and(|table| {
                        table
                            .metallurgic_infusing
                            .cache
                            .contains_input_ab(&Some(stack), &chemical)
                    })
                },
                Some(input_listener.contents()),
                51,
                43,
            )
        };
        input_cell.get_or_init(|| Arc::clone(input.base()));
        let dynamic: Arc<dyn ChemicalTank> = Arc::clone(&tank) as Arc<dyn ChemicalTank>;
        let infusion = ChemicalInventorySlot::fill_or_convert(
            dynamic,
            Arc::new(ChemicalConversionTable::new(recipes.clone())),
            Some(listener.contents()),
            17,
            35,
        );
        let output = OutputInventorySlot::at(Some(listener.contents()), 109, 43);
        // TileEntityMetallurgicInfuser.getInitialInventory adds infusion before item input.
        let mut handlers = vec![
            Arc::clone(infusion.handler().base()),
            Arc::clone(input.base()),
            Arc::clone(output.base()),
        ];
        let mut machine = Machine::with_recipes(
            block_type,
            &INFUSER_ERRORS,
            INFUSER_BASE_TICKS,
            MachineSlots::new(Arc::clone(input.base()), Arc::clone(output.base()))
                .with_chemical(infusion, Arc::clone(&tank)),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_used_so_far();
        let container = machine.energy_container();
        let energy = EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            143,
            35,
        );
        handlers.push(Arc::clone(energy.base()));
        machine.slots = machine
            .slots
            .with_energy(energy)
            .with_container_slot_order(handlers);
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
        })
    }

    /// `TileEntityMetallurgicInfuser.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The infuse type the tank holds (`infusionTank.resource()`), with its amount.
    pub fn infusion(&self) -> ChemicalStack {
        self.machine.machine.slots.chemical_input()
    }

    /// `dump()`: empties the infuse-type tank
    /// (`ContainerType.CHEMICAL.dumpOrClearContents(level, worldPosition, infusionTank, null)`).
    ///
    /// The dump button (`GuiDumpButton`) is package D5a's and sends the machine's dump interaction;
    /// the core mod's part calls this with the level's host.
    pub fn dump(&self, host: &mut dyn ServerHost) -> i32 {
        let Some(tank) = &self.machine.machine.slots.tank else {
            return 0;
        };
        let stored = tank.as_stack();
        let Some(resource) = stored.resource() else {
            return 0;
        };
        host.transaction(|host, tx| {
            tank.extract(
                resource,
                stored.amount().min(i64::from(i32::MAX)) as i32,
                host,
                tx,
                mekanism_api::AutomationType::Internal,
            )
        })
        .unwrap_or_else(|error| {
            log::error!("Chemical tank dump failed: {error:?}");
            0
        })
    }

    /// Whether the tank takes `chemical` with what the input slot holds (`containsRecipeBA`, the
    /// tank's insert predicate).
    pub fn accepts_chemical(&self, chemical: &ChemicalResource) -> bool {
        pair_accepts(
            &self.machine.machine.recipes,
            self.machine.machine.slots.input.as_ref(),
            chemical,
        )
    }

    /// Whether any infusing recipe uses `chemical` as its second input (`containsRecipeB`, the
    /// tank's validator).
    pub fn accepts_tank_chemical(&self, chemical: &ChemicalResource) -> bool {
        chemical_accepts(&self.machine.machine.recipes, chemical)
    }

    /// Whether the input slot would accept `item`, given what the tank holds (`containsRecipeAB`).
    pub fn accepts_input(&self, item: &ItemResource) -> bool {
        let Some(stack) = item.to_stack(1) else {
            return false;
        };
        let chemical = self.machine.machine.slots.chemical_input();
        self.machine.machine.table().is_some_and(|table| {
            table
                .metallurgic_infusing
                .cache
                .contains_input_ab(&Some(stack), &chemical)
        })
    }
}
