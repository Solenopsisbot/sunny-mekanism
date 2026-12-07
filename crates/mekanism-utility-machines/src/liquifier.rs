// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Nutritional Liquifier (`TileEntityNutritionalLiquifier`).
//!
//! Any food in, nutritional paste out: a `mekanism:liquification` recipe turns one item into paste,
//! and a container item in the slot beside the tank takes the paste out. Datagen writes no
//! liquification file, because the machine *makes* one for every food:
//!
//! - `createDynamicRecipe` reads the item's `minecraft:food` component and builds a recipe that
//!   produces `nutrition * 50` millibuckets of `mekanism:nutritional_paste`, plus whatever
//!   `minecraft:use_remainder` the food leaves (a bowl, a bottle);
//! - a food with no nutrition produces nothing and is not accepted at all
//!   (`isValidDynamic`), and an explicit data pack recipe takes precedence over the dynamic one.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`LIQUIFIER_ERRORS`] |
//! | `NOT_ENOUGH_SPACE_ITEM_OUTPUT_ERROR` | [`NOT_ENOUGH_SPACE_ITEM_OUTPUT`] |
//! | `MAX_FLUID = 10 * FluidType.BUCKET_VOLUME` | [`MAX_FLUID`] |
//! | `BASE_TICKS_REQUIRED = 5 * 20` | [`LIQUIFIER_BASE_TICKS`] |
//! | `BasicFluidTank.output(MAX_FLUID, …)` | [`NutritionalLiquifier::new`] |
//! | `createDynamicRecipe` | [`dynamic_recipe`] over the stack's effective components |
//! | `findFirstRecipe` (explicit, then dynamic) | [`NutritionalLiquifier::update_recipe`] |
//! | `containerFillSlot.drainTankIntoSlot(containerOutputSlot, null)` | [`NutritionalLiquifier::tick`] |
//! | `getScale`/`scaleChanged` (`lastPasteScale`) | [`NutritionalLiquifier::paste_scale`] |
//!
//! The machine resolves its current stack before processing. A stack replacement or a recipe
//! reload can change the output even when the item id stays the same.

use std::sync::{Arc, LazyLock};

use mekanism_api::PreconditionError;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_inventory::slot::{
    BasicInventorySlot, EnergyInventorySlot, FluidInventorySlot, InputInventorySlot,
    OutputInventorySlot,
};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_machines::handlers::ItemInputSlot;
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicLiquificationRecipe;
use mekanism_recipes::cache::{CachedRecipe, OneInputCachedRecipe, RecipeError};
use mekanism_recipes::ingredient::{ItemStackIngredient, Selection};
use mekanism_recipes::item_stack_to_fluid_optional_item::FluidOptionalItemOutput;
use mekanism_recipes::json::RecipeJsonError;
use mekanism_recipes::mekanism_recipe::{BookInfo, CommonInfo, MekanismRecipe, RecipeMeta};
use mekanism_recipes::single_input::SingleInputRecipe;
use mod_api::{
    ComponentId, FluidIdentity, FluidStack, Host, ItemKey, ItemResource, ItemStack, ServerHost, Tag,
};

use crate::handlers::FluidOptionalItemOutput as FluidItemOutput;
use crate::held::Held;

/// `TileEntityNutritionalLiquifier.TRACKED_ERROR_TYPES`, in menu order.
pub const LIQUIFIER_ERRORS: [RecipeError; 5] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    NOT_ENOUGH_SPACE_ITEM_OUTPUT,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityNutritionalLiquifier.NOT_ENOUGH_SPACE_ITEM_OUTPUT_ERROR`: the second output (the
/// food's leftover, a bowl) has no room.
pub const NOT_ENOUGH_SPACE_ITEM_OUTPUT: RecipeError =
    RecipeError::create("mekanism:not_enough_space_item_output");

/// `TileEntityNutritionalLiquifier.MAX_FLUID`: `10 * FluidType.BUCKET_VOLUME`.
pub const MAX_FLUID: i64 = 10 * 1000;

/// `TileEntityNutritionalLiquifier.BASE_TICKS_REQUIRED`: `5 * SharedConstants.TICKS_PER_SECOND`.
pub const LIQUIFIER_BASE_TICKS: i32 = 5 * 20;

/// The fluid every food turns into (`MekanismFluids.NUTRITIONAL_PASTE`).
pub const NUTRITIONAL_PASTE: &str = "mekanism:nutritional_paste";

/// `createDynamicRecipe`'s `MekanismFluids.NUTRITIONAL_PASTE.asTemplate(food.nutrition() * 50)`.
pub const PASTE_PER_NUTRITION: i32 = 50;

/// The `minecraft:food` component: its `nutrition` field.
pub const FOOD_COMPONENT: &str = "minecraft:food";

/// The `minecraft:use_remainder` component: the item the food leaves behind.
pub const USE_REMAINDER_COMPONENT: &str = "minecraft:use_remainder";

/// `createDynamicRecipe`: the recipe a food makes, or `None` when it provides no paste.
///
/// `nutrition` is the item's `minecraft:food`'s nutrition and `remainder` its
/// `minecraft:use_remainder` stack: Java refuses a food with no nutrition (`nutrition() <= 0`)
/// before it builds anything.
pub fn food_recipe(
    item: ItemKey,
    nutrition: Option<i32>,
    remainder: Option<ItemStack>,
) -> Option<BasicLiquificationRecipe> {
    let nutrition = nutrition?;
    if nutrition <= 0 {
        return None;
    }
    let ingredient = ItemStackIngredient::new(1, Selection::One(item), Vec::new())
        .inspect_err(|e| log::error!("Building liquifier food ingredient: {e:?}"))
        .ok()?;
    let paste = FluidIdentity::of_name(NUTRITIONAL_PASTE)?;
    let output = FluidOptionalItemOutput::new(
        FluidStack {
            fluid: paste,
            amount: u32::try_from(nutrition.wrapping_mul(PASTE_PER_NUTRITION))
                .inspect_err(|e| log::error!("Invalid paste yield for nutrition {nutrition}: {e}"))
                .ok()?,
            components: None,
        },
        remainder,
    );
    let meta = RecipeMeta::new(
        CommonInfo {
            // `new Recipe.CommonInfo(false)`: a machine-made recipe shows no toast.
            show_notification: false,
        },
        // `new LiquificationBookInfo(LiquificationBookCategory.MISC, "dynamic")`.
        BookInfo::new(BookInfo::DEFAULT_CATEGORY, "dynamic"),
        0.0,
    )
    .inspect_err(|e| log::error!("Building dynamic liquification recipe: {e:?}"))
    .ok()?;
    Some(BasicLiquificationRecipe::new(meta, ingredient, output))
}

/// A `Tag`'s number as Java's `Number.intValue` (`getIntOr`).
fn tag_int(tag: &Tag) -> Option<i32> {
    Some(match tag {
        Tag::Byte(value) => i32::from(*value),
        Tag::Short(value) => i32::from(*value),
        Tag::Int(value) => *value,
        Tag::Long(value) => *value as i32,
        Tag::Float(value) => f32::from_bits(*value) as i32,
        Tag::Double(value) => f64::from_bits(*value) as i32,
        _ => return None,
    })
}

/// Resolve the effective components of this stack, including overrides and removals.
pub fn dynamic_recipe(
    host: &dyn Host,
    resource: &ItemResource,
) -> Result<Option<BasicLiquificationRecipe>, RecipeJsonError> {
    static FOOD: LazyLock<ComponentId> =
        LazyLock::new(|| ComponentId::new(FOOD_COMPONENT).expect("vanilla food id"));
    static REMAINDER: LazyLock<ComponentId> =
        LazyLock::new(|| ComponentId::new(USE_REMAINDER_COMPONENT).expect("vanilla remainder id"));
    let Some(food) = resource.value(host, &FOOD) else {
        return Ok(None);
    };
    let nutrition = food
        .get("nutrition")
        .and_then(tag_int)
        .ok_or_else(|| RecipeJsonError::invalid(FOOD_COMPONENT, "missing or invalid nutrition"))?;
    if nutrition <= 0 {
        return Ok(None);
    }
    let remainder = resource
        .value(host, &REMAINDER)
        .map(|tag| {
            // ItemStackTemplate also accepts a bare item id with implicit count one.
            let saved = match tag {
                Tag::String(_) => Tag::compound([("id", tag)]),
                _ => tag,
            };
            let text = mekanism_util::stack::stack_snbt(&saved)
                .map_err(|reason| RecipeJsonError::invalid(USE_REMAINDER_COMPONENT, reason))?;
            host.item_from_snbt(&text).ok_or_else(|| {
                RecipeJsonError::invalid(
                    USE_REMAINDER_COMPONENT,
                    "host refused the saved remainder stack",
                )
            })
        })
        .transpose()?;
    Ok(food_recipe(resource.item(), Some(nutrition), remainder))
}

/// Whether an explicit recipe or the effective food components admit this input.
pub fn accepts(recipes: &Recipes, host: &dyn Host, item: &ItemResource) -> bool {
    let explicit = recipes.table().is_some_and(|table| {
        table
            .liquification
            .cache
            .contains_input(&Some(item.as_stack().clone()))
    });
    explicit
        || match dynamic_recipe(host, item) {
            Ok(recipe) => recipe.is_some(),
            Err(error) => {
                log::error!("Liquifier input {:?}: {error}", item.item());
                false
            }
        }
}

impl MachineRecipe for Held<BasicLiquificationRecipe> {
    type Kind = Option<Arc<BasicLiquificationRecipe>>;

    fn find(_machine: &Machine, recipe: Self::Kind, _cache_index: i32) -> Option<Arc<Self>> {
        recipe.map(|recipe| Arc::new(Held::new(recipe)))
    }

    fn cached(
        machine: &Machine,
        _kind: Self::Kind,
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        let process = machine
            .slots
            .process(cache_index)
            .expect("the liquifier's item slots");
        Box::new(OneInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(ItemInputSlot::new(
                process.input,
                RecipeError::NOT_ENOUGH_INPUT,
            )),
            Box::new(FluidItemOutput::new(
                Arc::clone(
                    machine
                        .slots
                        .fluid_tanks()
                        .first()
                        .expect("the liquifier's tank"),
                ),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
                process.output,
                NOT_ENOUGH_SPACE_ITEM_OUTPUT,
            )),
        ))
    }
}

/// The Nutritional Liquifier (`TileEntityNutritionalLiquifier`).
pub struct NutritionalLiquifier {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicLiquificationRecipe>>,
    /// `fluidTank`: the paste tank.
    pub fluid_tank: Arc<BasicFluidTank>,
    /// `inputSlot`.
    pub input_slot: Arc<InputInventorySlot>,
    /// `outputSlot`: the food's leftover, when the recipe has one.
    pub output_slot: Arc<OutputInventorySlot>,
    /// `containerFillSlot`: the container item the tank is drained into.
    pub container_fill_slot: Arc<FluidInventorySlot>,
    /// `containerOutputSlot`: where the filled container goes.
    pub container_output_slot: Arc<OutputInventorySlot>,
    /// `energySlot`.
    pub energy_slot: Arc<EnergyInventorySlot>,
    last_input: Option<ItemStack>,
    recipe_generation: u64,
    /// `lastPasteScale`: the smoothed gauge scale the update packet carries.
    last_paste_scale: f32,
}

impl NutritionalLiquifier {
    /// The liquifier, with Java's layout: the item input at (26, 36), the output at (110, 36), the
    /// container slot at (155, 25), the filled container's output at (155, 56) and the charging
    /// slot at (155, 5).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:nutritional_liquifier").expect("a declared machine");
        let listener = MachineListener::new();
        let fluid_tank = Arc::new(
            BasicFluidTank::output(MAX_FLUID, Some(listener.contents()))
                .expect("a positive capacity"),
        );
        let input = {
            let recipes = recipes.clone();
            InputInventorySlot::at_validated(
                move |host: &dyn Host, resource: &ItemResource| accepts(&recipes, host, resource),
                Some(listener.contents()),
                26,
                36,
            )
        };
        let output = OutputInventorySlot::at(Some(listener.contents()), 110, 36);
        let container_fill_slot = FluidInventorySlot::drain(
            Arc::clone(&fluid_tank) as Arc<dyn mekanism_api::fluid::FluidTank>,
            Some(listener.contents()),
            155,
            25,
        );
        let container_output_slot = OutputInventorySlot::at(Some(listener.contents()), 155, 56);
        let mut machine = Machine::with_recipes(
            block_type,
            &LIQUIFIER_ERRORS,
            LIQUIFIER_BASE_TICKS,
            MachineSlots::new(Arc::clone(input.base()), Arc::clone(output.base())),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?;
        let container = machine.energy_container();
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            155,
            5,
        );
        machine.slots.energy = Some(Arc::clone(&energy_slot));
        // `getFluidTanks()`: the paste tank, whose amount `TileEntityMekanism.java:942-946` tracks.
        // The tank is output-only (the container slot below drains it), so the machine states the
        // order and no fill slot.
        machine.slots = machine
            .slots
            .clone()
            .with_fluid_tank_order(vec![Arc::clone(&fluid_tank)]);
        Ok(Self {
            machine: ProgressMachine::new(machine, None),
            fluid_tank,
            input_slot: input,
            output_slot: output,
            container_fill_slot,
            container_output_slot,
            energy_slot,
            last_input: None,
            recipe_generation: 0,
            last_paste_scale: 0.0,
        })
    }

    /// Resolve explicit recipes first, then the dynamic recipe of this exact food stack.
    fn update_recipe(&mut self, host: &dyn Host) {
        let input = self.machine.machine.slots.item_input();
        let recipes = &self.machine.machine.recipes;
        let generation = recipes.generation();
        if self.last_input == input && self.recipe_generation == generation {
            return;
        }
        let recipe = recipes
            .table()
            .and_then(|table| table.liquification.cache.find_first_recipe(&input).cloned())
            .or_else(|| {
                let stack = input.as_ref()?;
                match dynamic_recipe(host, &ItemResource::of(stack)) {
                    Ok(recipe) => recipe.map(Arc::new),
                    Err(error) => {
                        log::error!("Liquifier input {:?}: {error}", stack.item());
                        None
                    }
                }
            });
        // A cached item ingredient tests only the item id. Do not let it run an old
        // output after a patch change. Topping up a stack keeps the current operation.
        let same_recipe = match (&self.machine.kind, &recipe) {
            (Some(old), Some(new)) => {
                Arc::ptr_eq(old, new)
                    || (old.input() == new.input()
                        && old.output_raw() == new.output_raw()
                        && old.meta() == new.meta())
            }
            (None, None) => true,
            _ => false,
        };
        if !same_recipe {
            let slot = self.machine.caches.slot(0).expect("liquifier cache");
            if let Some(cached) = slot.cached() {
                cached.core().report_active(false);
                self.machine
                    .machine
                    .monitor
                    .inherit_saved_operating_ticks(0);
            }
            slot.invalidate();
            slot.input_changed();
        }
        self.machine.kind = recipe;
        self.last_input = input;
        self.recipe_generation = generation;
    }

    /// Charge the buffer, drain the container, and process the current stack's recipe.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.machine.fill_containers(host);
        self.container_fill_slot
            .drain_tank_into_slot(host, self.container_output_slot.base());
        self.update_recipe(host);
        self.machine.process(host);
        let mut send_update = false;
        // `MekanismUtils.getScale(lastPasteScale, fluidTank)` / `scaleChanged`: the smoothed gauge
        // scale is what the update packet carries.
        let scale = self.paste_scale(host);
        if mekanism_util::mekanism::scale_changed(scale, self.last_paste_scale) {
            self.last_paste_scale = scale;
            send_update = true;
        }
        send_update
    }

    /// `MekanismUtils.getScale(lastPasteScale, fluidTank)`: the smoothed fill fraction the block
    /// entity renderer draws.
    pub fn paste_scale(&self, host: &dyn ServerHost) -> f32 {
        mekanism_util::mekanism::get_scale_of_resource(
            self.last_paste_scale,
            host,
            &*self.fluid_tank,
        )
    }

    /// The paste in the tank, as the gauge reads it (`fluidTank.resource()`).
    pub fn paste(&self) -> FluidStack {
        chemical_free_fluid(self.fluid_tank.as_ref(), NUTRITIONAL_PASTE)
    }

    /// `getRenderStack()`: the item the block entity renderer shows in the tank.
    pub fn render_stack(&self) -> Option<ItemStack> {
        self.machine.machine.slots.item_input()
    }

    /// The machine's slots in Java's `getInitialInventory` order: the input, the output, the
    /// container slot, the filled container's output and the charging slot.
    pub fn menu_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        vec![
            Arc::clone(self.input_slot.base()),
            Arc::clone(self.output_slot.base()),
            Arc::clone(self.container_fill_slot.handler().base()),
            Arc::clone(self.container_output_slot.base()),
            Arc::clone(self.energy_slot.base()),
        ]
    }

    /// What a machine screen reads from this machine (package D5a's `MachineReadout`).
    pub fn readout(&self) -> mekanism_machine_screens::readout::MachineReadout {
        self.machine.readout()
    }
}

/// The fluid a tank holds, as a stack (`tank.resource()`), or `amount` 0 of `empty`.
fn chemical_free_fluid(tank: &BasicFluidTank, empty: &str) -> FluidStack {
    use mekanism_api::resource::ResourceContainer;
    let stored = tank.as_stack();
    let fluid = FluidIdentity::of_name(empty).expect("a declared fluid");
    match stored.resource() {
        Some(resource) => resource.to_stack(stored.amount().min(i64::from(u32::MAX)) as u32),
        None => FluidStack {
            fluid,
            amount: 0,
            components: None,
        },
    }
}
