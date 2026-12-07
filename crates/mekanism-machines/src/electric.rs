// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The one-input electric machines: the Enrichment Chamber, the Crusher and the Energized Smelter
//! (`TileEntityEnrichmentChamber`, `TileEntityCrusher`, `TileEntityEnergizedSmelter`, and the
//! `TileEntityElectricMachine` frame they share).
//!
//! The three Java classes are 32 lines each: a constructor naming the block and `BASE_TICKS_REQUIRED`
//! (200), `getRecipeType()` and `recipeViewerType()`. Everything else is
//! `TileEntityElectricMachine`, which the port keeps once, here:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityElectricMachine`'s `TRACKED_ERROR_TYPES` | [`ELECTRIC_ERRORS`] |
//! | `BASE_TICKS_REQUIRED` | [`ELECTRIC_BASE_TICKS`] |
//! | `inputSlot = InputInventorySlot.at(this::containsRecipe, …)` | [`ElectricMachine::new`] |
//! | `outputSlot`/`energySlot` | the same |
//! | `getRecipe` → `findFirstRecipe(inputHandler)` | [`ItemToItemRecipe`]'s `find` |
//! | `createNewCachedRecipe` → `OneInputCachedRecipe` | [`ItemToItemRecipe`]'s `cached` |
//!
//! The Energized Smelter's `getRecipeType()` is the mod's own `mekanism:smelting` type, which is
//! empty unless a data pack adds an override, so its `find` asks vanilla's `minecraft:smelting`
//! recipes when the mod's table has nothing ([`crate::smelting`]) — what
//! `MekanismRecipeType.SMELTING` does in Java by copying them in.

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{EnergyInventorySlot, InputInventorySlot, OutputInventorySlot};
use mekanism_recipes::basic::{BasicCrushingRecipe, BasicEnrichingRecipe, BasicSmeltingRecipe};
use mekanism_recipes::cache::{CachedRecipe, OneInputCachedRecipe, RecipeError};
use mekanism_recipes::single_input::{ItemInputRecipe, SingleInputRecipe};
use mekanism_recipes::{MekanismRecipe, RecipeMeta};
use mekanism_tile::prefab::Machines;
use mod_api::{Host, ItemResource, ItemStack, RandomSource, ServerHost};

use crate::base::{LookupKind, Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use crate::conversions::EnergyConversionTable;
use crate::handlers::{ItemInputSlot, ItemOutputSlot};
use crate::recipe::{MachineRecipe, ProgressMachine};
use crate::smelting::{VanillaSmelting, VanillaSmeltingRecipe};

/// `TileEntityElectricMachine.TRACKED_ERROR_TYPES`, in menu order.
pub const ELECTRIC_ERRORS: [RecipeError; 4] = Machines::ELECTRIC_ERRORS;

/// `TileEntityElectricMachine.BASE_TICKS_REQUIRED`: `10 * SharedConstants.TICKS_PER_SECOND`.
pub const ELECTRIC_BASE_TICKS: i32 = Machines::BASE_TICKS_REQUIRED;

/// The upgrades every machine of the seven supports: `AttributeUpgradeSupport`'s
/// `DEFAULT_MACHINE_UPGRADES` (energy and speed).
pub const DEFAULT_MACHINE_UPGRADES: [&str; 2] = [upgrade_ids::ENERGY, upgrade_ids::SPEED];

/// Which one-input machine a [`ProgressMachine`] is: they share a recipe struct, so the recipe
/// lookup needs to know the type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElectricKind {
    /// `mekanism:enriching`.
    Enriching,
    /// `mekanism:crushing`.
    Crushing,
    /// `mekanism:smelting`, plus vanilla's own.
    Smelting,
}

impl ElectricKind {
    /// The type a slot validator asks about (`containsRecipe`).
    pub const fn lookup(self) -> LookupKind {
        match self {
            Self::Enriching => LookupKind::Enriching,
            Self::Crushing => LookupKind::Crushing,
            Self::Smelting => LookupKind::Smelting,
        }
    }

    /// The block this machine is declared as (`MekanismBlocks`).
    pub const fn block_id(self) -> &'static str {
        match self {
            Self::Enriching => "mekanism:enrichment_chamber",
            Self::Crushing => "mekanism:crusher",
            Self::Smelting => "mekanism:energized_smelter",
        }
    }
}

/// A one-input recipe: crushing, enriching or smelting, or vanilla's own smelting recipe the
/// Energized Smelter falls back to.
///
/// The table hands out `Arc`s, so the variants hold them; a recipe is never copied.
pub enum ItemToItemRecipe {
    /// `BasicCrushingRecipe`.
    Crushing(Arc<BasicCrushingRecipe>),
    /// `BasicEnrichingRecipe`.
    Enriching(Arc<BasicEnrichingRecipe>),
    /// `BasicSmeltingRecipe`.
    Smelting(Arc<BasicSmeltingRecipe>),
    /// `WrappedSmelterRecipe`: one of vanilla's own `minecraft:smelting` recipes.
    Vanilla(Arc<VanillaSmeltingRecipe>),
}

impl MekanismRecipe for ItemToItemRecipe {
    fn meta(&self) -> &RecipeMeta {
        match self {
            Self::Crushing(recipe) => recipe.meta(),
            Self::Enriching(recipe) => recipe.meta(),
            Self::Smelting(recipe) => recipe.meta(),
            Self::Vanilla(recipe) => recipe.meta(),
        }
    }

    fn type_id(&self) -> &'static str {
        match self {
            Self::Crushing(recipe) => recipe.type_id(),
            Self::Enriching(recipe) => recipe.type_id(),
            Self::Smelting(recipe) => recipe.type_id(),
            Self::Vanilla(recipe) => recipe.type_id(),
        }
    }

    fn missing_tags(&self) -> Vec<String> {
        match self {
            Self::Crushing(recipe) => recipe.missing_tags(),
            Self::Enriching(recipe) => recipe.missing_tags(),
            Self::Smelting(recipe) => recipe.missing_tags(),
            Self::Vanilla(recipe) => recipe.missing_tags(),
        }
    }
}

impl SingleInputRecipe for ItemToItemRecipe {
    type Stack = Option<ItemStack>;
    type Ingredient = mekanism_recipes::ingredient::ItemStackIngredient;
    type Output = ItemStack;

    fn input(&self) -> &Self::Ingredient {
        match self {
            Self::Crushing(recipe) => recipe.input(),
            Self::Enriching(recipe) => recipe.input(),
            Self::Smelting(recipe) => recipe.input(),
            Self::Vanilla(recipe) => recipe.input(),
        }
    }

    fn output(&self, input: &Self::Stack, random: &mut dyn RandomSource) -> Self::Output {
        match self {
            Self::Crushing(recipe) => recipe.output(input, random),
            Self::Enriching(recipe) => recipe.output(input, random),
            Self::Smelting(recipe) => recipe.output(input, random),
            Self::Vanilla(recipe) => recipe.output(input, random),
        }
    }
}

impl ItemInputRecipe for ItemToItemRecipe {}

impl MachineRecipe for ItemToItemRecipe {
    type Kind = ElectricKind;

    fn find(machine: &Machine, kind: ElectricKind, cache_index: i32) -> Option<Arc<Self>> {
        let process = machine
            .slots
            .process(cache_index)
            .expect("the machine's item slots");
        let input = process.item_input();
        let table = machine.table();
        match kind {
            ElectricKind::Enriching => table
                .as_ref()
                .and_then(|table| table.enriching.cache.find_first_recipe(&input))
                .map(|recipe| Arc::new(Self::Enriching(Arc::clone(recipe)))),
            ElectricKind::Crushing => table
                .as_ref()
                .and_then(|table| table.crushing.cache.find_first_recipe(&input))
                .map(|recipe| Arc::new(Self::Crushing(Arc::clone(recipe)))),
            ElectricKind::Smelting => {
                // `MekanismRecipeType.SMELTING`'s own recipes first, then vanilla's, which the
                // port does not copy into the type (see `crate::smelting`).
                let own = table
                    .as_ref()
                    .and_then(|table| table.smelting.cache.find_first_recipe(&input))
                    .map(|recipe| Arc::new(Self::Smelting(Arc::clone(recipe))));
                own.or_else(|| {
                    machine
                        .smelting
                        .as_ref()
                        .and_then(|smelting| smelting.find(&input))
                        .map(|recipe| Arc::new(Self::Vanilla(recipe)))
                })
            }
        }
    }

    fn cached(
        machine: &Machine,
        _kind: ElectricKind,
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        let process = machine
            .slots
            .process(cache_index)
            .expect("the machine's item input and output");
        Box::new(OneInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(ItemInputSlot::new(
                process.input,
                RecipeError::NOT_ENOUGH_INPUT,
            )),
            Box::new(ItemOutputSlot::new(
                process.output,
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )),
        ))
    }
}

/// The enrichment chamber, the crusher and the energized smelter (`TileEntityElectricMachine`).
pub struct ElectricMachine {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<ItemToItemRecipe>,
    /// Which of the three it is.
    pub kind: ElectricKind,
}

impl ElectricMachine {
    /// The machine over `block`, with Java's slot layout for `TileEntityElectricMachine`:
    /// the input at (64, 17), the output at (116, 35) and the charging slot at (64, 53).
    ///
    /// The charging slot wraps the machine's energy container, so it is attached after the
    /// machine exists — Java's `getInitialEnergyContainer` runs before `getInitialInventory`,
    /// which the port answers by building in the same order.
    pub fn new(
        kind: ElectricKind,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(kind.block_id()).expect("a declared machine");
        let listener = MachineListener::new();
        // The smelter's own type can be empty — a pack's overrides are all `mekanism:smelting`
        // has — so its input slot also accepts what vanilla's smelting recipes make, which is what
        // Java's `containsRecipe` sees because it copies those recipes into the type.
        let fallback =
            (kind == ElectricKind::Smelting).then(|| Arc::new(VanillaSmelting::from_host()));
        let input = {
            let recipes = recipes.clone();
            let fallback = fallback.clone();
            InputInventorySlot::at_validated(
                move |_host: &dyn Host, resource: &ItemResource| {
                    let Some(stack) = resource.to_stack(1) else {
                        return false;
                    };
                    let own = recipes
                        .table()
                        .is_some_and(|table| kind.lookup().contains(&table, &Some(stack.clone())));
                    own || fallback
                        .as_ref()
                        .is_some_and(|smelting| smelting.find(&Some(stack)).is_some())
                },
                Some(listener.contents()),
                64,
                17,
            )
        };
        let output = OutputInventorySlot::at(Some(listener.contents()), 116, 35);
        let mut machine = Machine::with_recipes(
            block_type,
            &ELECTRIC_ERRORS,
            ELECTRIC_BASE_TICKS,
            MachineSlots::new(Arc::clone(input.base()), Arc::clone(output.base())),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?;
        // `TileEntityElectricMachine.getInitialInventory`'s `EnergyInventorySlot.fillOrConvert`.
        let container = machine.energy_container();
        machine.slots.energy = Some(EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            64,
            53,
        ));
        if let Some(smelting) = fallback {
            machine = machine.with_smelting_fallback(smelting);
        }
        Ok(Self {
            machine: ProgressMachine::new(machine, kind),
            kind,
        })
    }

    /// `TileEntityEnrichmentChamber`.
    pub fn enrichment_chamber(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        Self::new(ElectricKind::Enriching, upgrades, recheck_offset, recipes)
    }

    /// `TileEntityCrusher`.
    pub fn crusher(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        Self::new(ElectricKind::Crushing, upgrades, recheck_offset, recipes)
    }

    /// `TileEntityEnergizedSmelter`.
    pub fn energized_smelter(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        Self::new(ElectricKind::Smelting, upgrades, recheck_offset, recipes)
    }

    /// `TileEntityElectricMachine.onUpdateServer`: the smelter re-reads vanilla's smelting list,
    /// then the shared recipe loop runs.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.machine.refresh_smelting(host);
        self.machine.tick(host)
    }

    /// Whether `input` is something this machine's type has a recipe for (`containsRecipe`, which
    /// its input slot asks before accepting an item).
    pub fn contains_recipe(&self, input: &Option<ItemStack>) -> bool {
        self.machine
            .machine
            .table()
            .is_some_and(|table| self.kind.lookup().contains(&table, input))
    }
}
