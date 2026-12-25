// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.display`: what a recipe looks like in the recipe book and the recipe
//! viewer (`api/recipes/display/`, 1,211 lines).
//!
//! Java's package is built on vanilla 26.3's `SlotDisplay` and `RecipeDisplay`: each recipe family
//! builds one record (`CrushingRecipeDisplay`, `SawingRecipeDisplay`, …) over slot displays, and
//! the game resolves those to item, fluid and chemical stacks through per-kind contents
//! factories. Two slot displays are Mekanism's own: [`SlotDisplay::WithAmount`] (an ingredient's
//! count or amount) and [`SlotDisplay::Chance`] (the sawmill's secondary output).
//!
//! The port keeps the slot model ([`SlotDisplay`]) and the per-family display values
//! ([`recipe`]), and maps them to the mod API where it has a type for them:
//!
//! - the recipe book's pictures are [`RecipeBookDisplay`] (via
//!   [`OneInputRecipeDisplay::book_display`](display::recipe::OneInputRecipeDisplay::book_display)),
//!   the `Custom` layout with the recipe's ingredient slots, result and station;
//! - the recipe viewer's pages are [`RecipeView`] (via
//!   [`RecipeView`](display::recipe::OneInputRecipeDisplay::view)), with item slots, results and
//!   fluid, chemical and energy wells.
//!

pub mod recipe;

use crate::ingredient::Selection;
use mekanism_api::chemical::{
    self, Chemical, ChemicalResource, ChemicalStack, ChemicalStackTemplate, SizedChemicalInstance,
};
use mod_api::{
    FluidKey, FluidStack, ItemKey, ItemStack, RecipeBookDisplay, RecipeResult, RecipeSlotDisplay,
    RecipeView, RecipeWell, Stack,
};

/// Reads the icon and tint from the active level's synchronized chemical declaration.
pub fn level_chemicals(
    host: &dyn mod_api::Host,
    level: mod_api::LevelRef,
) -> impl Fn(&ChemicalResource) -> Option<Box<dyn Chemical>> + '_ {
    move |resource| {
        let mut chemical = None;
        if let Err(error) = level.datapack_read(
            host,
            mekanism_api::registries::keys::CHEMICAL,
            resource.id().as_str(),
            &mut |entry| {
                chemical = chemical::decode_chemical_datapack_entry(host, entry)
                    .inspect_err(|error| {
                        log::error!("Decoding recipe chemical {}: {error:?}", resource.id())
                    })
                    .ok();
            },
        ) {
            log::error!("Reading recipe chemical {}: {error:?}", resource.id());
        }
        chemical
    }
}

/// Lookup used while assembling a viewer page.
pub type ChemicalLookup<'a> = dyn Fn(&ChemicalResource) -> Option<Box<dyn Chemical>> + 'a;

/// One slot of a recipe display (`SlotDisplay`): what the recipe book and the viewer draw.
#[derive(Clone, Debug, PartialEq)]
pub enum SlotDisplay {
    /// Nothing (`SlotDisplay.Empty`).
    Empty,
    /// One item, one of it (`SlotDisplay.ItemSlotDisplay`).
    Item(ItemKey),
    /// A stack with its count (`SlotDisplay.ItemStackSlotDisplay`).
    ItemStack(ItemStack),
    /// A fluid and its amount (`FluidSlotDisplay`).
    Fluid {
        /// The fluid.
        fluid: FluidKey,
        /// The millibuckets.
        amount: u32,
    },
    /// A chemical and its amount (Mekanism's chemical slot display).
    Chemical {
        /// The chemical's resource.
        chemical: mekanism_api::chemical::ChemicalResource,
        /// The units.
        amount: i32,
    },
    /// An amount of energy (`EnergySlotDisplay`).
    Energy(i32),
    /// Several displays in one slot (`SlotDisplay.Composite`).
    Composite(Vec<SlotDisplay>),
    /// A display whose stacks carry the given amount (`WithAmountSlotDisplay`).
    WithAmount {
        /// The display it wraps.
        source: Box<SlotDisplay>,
        /// The count or amount every stack resolves to.
        amount: i32,
    },
    /// A display that is only produced with the given chance (`ChanceSlotDisplay`).
    Chance {
        /// The display it wraps.
        source: Box<SlotDisplay>,
        /// The chance, from 0 to 1.
        chance: f64,
    },
}

impl SlotDisplay {
    /// `ChanceSlotDisplay.create`: a chance of zero draws nothing, a chance of one is the display
    /// itself.
    pub fn chance(source: SlotDisplay, chance: f64) -> Self {
        if chance <= 0.0 {
            Self::Empty
        } else if chance == 1.0 {
            source
        } else {
            Self::Chance {
                source: Box::new(source),
                chance,
            }
        }
    }

    /// The item stacks this display resolves to, one entry per accepted item.
    ///
    pub fn item_stacks(&self) -> Vec<ItemStack> {
        match self {
            Self::Empty | Self::Fluid { .. } | Self::Chemical { .. } | Self::Energy(_) => {
                Vec::new()
            }
            Self::Item(item) => ItemStack::new(*item, 1).into_iter().collect(),
            Self::ItemStack(stack) => vec![stack.clone()],
            Self::Composite(children) => children
                .iter()
                .flat_map(Self::item_stacks)
                .collect::<Vec<_>>(),
            Self::WithAmount { source, amount } => {
                let count = (*amount).max(0) as u32;
                source
                    .item_stacks()
                    .into_iter()
                    .filter_map(|stack| mod_api::ItemResource::of(&stack).to_stack(count))
                    .collect()
            }
            Self::Chance { source, .. } => source.item_stacks(),
        }
    }

    /// The fluids this display resolves to, with their amounts.
    pub fn fluids(&self) -> Vec<FluidStack> {
        match self {
            Self::Empty
            | Self::Item(_)
            | Self::ItemStack(_)
            | Self::Chemical { .. }
            | Self::Energy(_) => Vec::new(),
            Self::Fluid { fluid, amount } => vec![FluidStack::new(*fluid, *amount)],
            Self::Composite(children) => children.iter().flat_map(Self::fluids).collect(),
            Self::WithAmount { source, amount } => {
                let amount = (*amount).max(0) as u32;
                source
                    .fluids()
                    .into_iter()
                    .map(|fluid| fluid.with_amount(amount))
                    .collect()
            }
            Self::Chance { source, .. } => source.fluids(),
        }
    }

    /// `ChemicalSlotDisplay` + `ForChemicalStacks.forStack(Holder<Chemical>)`: a bare chemical
    /// defaults to one bucket (`FluidType.BUCKET_VOLUME = 1000`) unless wrapped in
    /// [`SlotDisplay::WithAmount`].
    pub fn chemical_slot(chemical: ChemicalResource) -> Self {
        Self::Chemical {
            chemical,
            amount: crate::ingredient::fluid::BUCKET_VOLUME,
        }
    }

    /// `ChemicalTagSlotDisplay`: every chemical in a tag at the default bucket volume, in tag
    /// order (`ChemicalTagSlotDisplay.java:26-48`).
    pub fn chemical_tag(members: &[ChemicalResource]) -> Self {
        match members {
            [] => Self::Empty,
            [one] => Self::chemical_slot(one.clone()),
            many => Self::Composite(many.iter().cloned().map(Self::chemical_slot).collect()),
        }
    }

    /// The chemical stacks this display resolves to (`ForChemicalStacks` /
    /// `ChemicalStackContentsFactory`, `ChemicalStackSlotDisplay.java:31-33`,
    /// `WithAmountSlotDisplay.java:40-41`). Non-chemical displays resolve to empty.
    pub fn chemicals(&self) -> Vec<ChemicalStack> {
        match self {
            Self::Empty
            | Self::Item(_)
            | Self::ItemStack(_)
            | Self::Fluid { .. }
            | Self::Energy(_) => Vec::new(),
            Self::Chemical { chemical, amount } => {
                if *amount <= 0 {
                    Vec::new()
                } else {
                    vec![ChemicalStack::new(chemical.id().clone(), *amount)]
                }
            }
            Self::Composite(children) => children.iter().flat_map(Self::chemicals).collect(),
            Self::WithAmount { source, amount } => {
                if *amount <= 0 {
                    Vec::new()
                } else {
                    source
                        .chemicals()
                        .into_iter()
                        .map(|stack| stack.copy_with_amount(*amount))
                        .collect()
                }
            }
            Self::Chance { source, .. } => source.chemicals(),
        }
    }

    /// The energy amounts this display resolves to (`EnergySlotDisplay.java:28-30`).
    pub fn energy_amounts(&self) -> Vec<i32> {
        match self {
            Self::Energy(amount) => vec![*amount],
            Self::Composite(children) => children.iter().flat_map(Self::energy_amounts).collect(),
            Self::WithAmount { source, amount } => {
                if *amount <= 0 {
                    Vec::new()
                } else {
                    source
                        .energy_amounts()
                        .into_iter()
                        .map(|_| *amount)
                        .collect()
                }
            }
            Self::Chance { source, .. } => source.energy_amounts(),
            Self::Empty
            | Self::Item(_)
            | Self::ItemStack(_)
            | Self::Fluid { .. }
            | Self::Chemical { .. } => Vec::new(),
        }
    }

    /// Appends chemical and energy wells in display order, including wrapped ingredients.
    fn append_wells(
        &self,
        chemicals: &ChemicalLookup<'_>,
        amount_override: Option<i32>,
        wells: &mut Vec<RecipeWell>,
    ) {
        match self {
            Self::Chemical { chemical, amount } => {
                let effective = amount_override.unwrap_or(*amount);
                if effective > 0
                    && let Some(definition) = chemicals(chemical)
                {
                    wells.push(
                        RecipeWell::sprite(
                            definition.icon().as_str(),
                            definition.tint(),
                            i64::from(effective),
                        )
                        .with_unit("mB")
                        .with_tooltip(vec![chemical::translated_name(chemical.id())]),
                    );
                }
            }
            Self::Energy(amount) => {
                let effective = amount_override.unwrap_or(*amount);
                if effective > 0 {
                    wells.push(
                        RecipeWell::sprite(
                            "mekanism:transmission/energy",
                            u32::MAX,
                            i64::from(effective),
                        )
                        .with_unit("FE"),
                    );
                }
            }
            Self::Composite(children) => {
                for child in children {
                    child.append_wells(chemicals, amount_override, wells);
                }
            }
            Self::WithAmount { source, amount } => {
                if *amount > 0 {
                    source.append_wells(chemicals, amount_override.or(Some(*amount)), wells)
                }
            }
            Self::Chance { source, .. } => source.append_wells(chemicals, amount_override, wells),
            Self::Empty | Self::Fluid { .. } | Self::Item(_) | Self::ItemStack(_) => {}
        }
    }

    /// The extra wells on one side of the recipe arrow.
    pub fn wells_of<'a>(
        slots: impl IntoIterator<Item = &'a SlotDisplay>,
        chemicals: &ChemicalLookup<'_>,
    ) -> Vec<RecipeWell> {
        let mut wells = Vec::new();
        for slot in slots {
            slot.append_wells(chemicals, None, &mut wells);
        }
        wells
    }

    /// The chance this display is produced with, in percent, if it has one.
    ///
    /// [`RecipeResult::chance`] is a percentage; Java's chance is a fraction.
    pub fn chance_percent(&self) -> Option<f32> {
        match self {
            Self::Chance { chance, .. } => Some((*chance * 100.0) as f32),
            Self::Composite(children) => children.iter().find_map(Self::chance_percent),
            _ => None,
        }
    }

    /// The mod API's book slot, or `None` when it has no kind for this (`// GAP(B11, #7566)`).
    pub fn to_recipe_slot_display(&self) -> Option<RecipeSlotDisplay> {
        match self {
            Self::Empty => Some(RecipeSlotDisplay::Empty),
            // The book takes a stack, so an item becomes a one-count stack; the game resolves it
            // the same way `ItemSlotDisplay` does.
            Self::Item(item) => ItemStack::new(*item, 1).map(RecipeSlotDisplay::ItemStack),
            Self::ItemStack(stack) => Some(RecipeSlotDisplay::ItemStack(stack.clone())),
            Self::Composite(children) => {
                let slots = children
                    .iter()
                    .map(Self::to_recipe_slot_display)
                    .collect::<Option<Vec<_>>>()?;
                Some(RecipeSlotDisplay::Composite(slots))
            }
            Self::Chance { source, .. } => source.to_recipe_slot_display(),
            Self::WithAmount { source, amount } => {
                // A book slot has no amount of its own: an item's count is the stack's
                // (`WithAmountSlotDisplay.java:36-37`, applied recursively through composites).
                let source = source.to_recipe_slot_display()?;
                let count = (*amount).max(0) as u32;
                apply_slot_count(source, count)
            }
            // GAP(B11, #7566): no chemical, fluid or energy slot kind in vanilla `RecipeSlotDisplay`.
            Self::Fluid { .. } | Self::Chemical { .. } | Self::Energy(_) => None,
        }
    }

    /// The recipe viewer's input stacks for this one slot.
    pub fn view_slot(&self) -> Vec<Stack> {
        self.item_stacks()
            .into_iter()
            .map(|stack| Stack {
                item: stack.item(),
                count: stack.count(),
                // A recipe output's component patch has no JSON form on this side of the API;
                // Mekanism's own outputs carry none.
                components: String::new(),
            })
            .collect()
    }

    /// The viewer results for this display, with its chance when it has one.
    pub fn view_results(&self) -> Vec<RecipeResult> {
        let stacks = self.view_slot();
        if stacks.is_empty() {
            return Vec::new();
        }
        let mut result = RecipeResult::new(stacks);
        if let Some(chance) = self.chance_percent() {
            result = result.with_chance(chance);
        }
        // A composite's second element is the sawmill's chance output: one result per part.
        match self {
            Self::Composite(children) if children.len() > 1 => {
                children.iter().flat_map(Self::view_results).collect()
            }
            _ => vec![result],
        }
    }
}

impl SlotDisplay {
    /// The recipe book's `Custom` display over these input slots, result and station.
    ///
    /// Returns `None` under `GAP(B11, #7566)` whenever any input, result, or station requires a
    /// chemical, fluid, or energy slot display that vanilla `RecipeSlotDisplay` cannot represent,
    /// refusing to substitute empty or generic item boxes.
    pub fn book_display(
        ingredients: &[SlotDisplay],
        result: &SlotDisplay,
        station: &SlotDisplay,
    ) -> Option<RecipeBookDisplay> {
        // GAP(B11, #7566): RecipeSlotDisplay lacks chemical, fluid, and energy slot kinds.
        let slots = ingredients
            .iter()
            .map(SlotDisplay::to_recipe_slot_display)
            .collect::<Option<Vec<_>>>()?;
        Some(RecipeBookDisplay::Custom {
            slots,
            result: result.to_recipe_slot_display()?,
            station: station.to_recipe_slot_display()?,
        })
    }

    /// The viewer's input slots from these displays.
    pub fn view_slots(slots: &[SlotDisplay]) -> Vec<Vec<Stack>> {
        slots.iter().map(SlotDisplay::view_slot).collect()
    }

    /// The viewer's results from these displays, flattening each one's items and keeping its
    /// chance.
    pub fn view_results_of(displays: &[SlotDisplay]) -> Vec<RecipeResult> {
        displays
            .iter()
            .flat_map(SlotDisplay::view_results)
            .collect()
    }

    /// The fluids these displays resolve to, in one list.
    pub fn fluids_of(displays: &[SlotDisplay]) -> Vec<FluidStack> {
        displays.iter().flat_map(SlotDisplay::fluids).collect()
    }

    /// A viewer with the layout already set, so callers only add its slots.
    pub fn view_with(layout: mod_api::RecipeLayout, width: u32, height: u32) -> RecipeView {
        RecipeView::new(layout).with_size(width, height)
    }
}

/// `ItemStackIngredient.display`: the accepted items, each carrying the recipe's count
/// (`WithAmountSlotDisplay` over the vanilla ingredient's display).
pub(crate) fn item_ingredient_display(selection: &Selection<ItemKey>, count: i32) -> SlotDisplay {
    let items = selection_items(selection);
    let source = match items.as_slice() {
        [] => SlotDisplay::Empty,
        [one] => SlotDisplay::Item(*one),
        many => SlotDisplay::Composite(many.iter().copied().map(SlotDisplay::Item).collect()),
    };
    SlotDisplay::WithAmount {
        source: Box::new(source),
        amount: count,
    }
}

/// `FluidStackIngredient.display`.
pub(crate) fn fluid_ingredient_display(
    selection: &Selection<FluidKey>,
    amount: i32,
) -> SlotDisplay {
    let fluids = selection_fluids(selection);
    let source = match fluids.as_slice() {
        [] => SlotDisplay::Empty,
        [one] => SlotDisplay::Fluid {
            fluid: *one,
            amount: 1,
        },
        many => SlotDisplay::Composite(
            many.iter()
                .map(|fluid| SlotDisplay::Fluid {
                    fluid: *fluid,
                    amount: 1,
                })
                .collect(),
        ),
    };
    SlotDisplay::WithAmount {
        source: Box::new(source),
        amount,
    }
}

/// `ChemicalStackIngredient.display`.
pub(crate) fn chemical_ingredient_display(
    selection: &Selection<mekanism_api::chemical::ChemicalResource>,
    amount: i32,
) -> SlotDisplay {
    let chemicals = selection_chemicals(selection);
    let source = match chemicals.as_slice() {
        [] => SlotDisplay::Empty,
        [one] => SlotDisplay::Chemical {
            chemical: one.clone(),
            amount: 1,
        },
        many => SlotDisplay::Composite(
            many.iter()
                .map(|chemical| SlotDisplay::Chemical {
                    chemical: chemical.clone(),
                    amount: 1,
                })
                .collect(),
        ),
    };
    SlotDisplay::WithAmount {
        source: Box::new(source),
        amount,
    }
}

impl From<&ItemStack> for SlotDisplay {
    fn from(stack: &ItemStack) -> Self {
        Self::ItemStack(stack.clone())
    }
}

impl From<&ChemicalStackTemplate> for SlotDisplay {
    fn from(template: &ChemicalStackTemplate) -> Self {
        Self::Chemical {
            chemical: mekanism_api::chemical::ChemicalResource::from_template(template),
            amount: template.amount(),
        }
    }
}

impl From<&FluidStack> for SlotDisplay {
    fn from(stack: &FluidStack) -> Self {
        match stack.key() {
            Some(fluid) => Self::Fluid {
                fluid,
                amount: stack.amount,
            },
            // An unresolved saved fluid has no key to draw; the viewer skips it.
            None => Self::Empty,
        }
    }
}

/// The item keys a selection accepts, in the order its JSON named them.
///
/// `All` is the intersection of its children and `Difference` its base without the subtracted
/// set; tags were resolved to members when the ingredient was parsed, so every shape enumerates.
fn selection_items(selection: &Selection<ItemKey>) -> Vec<ItemKey> {
    selection_resources(selection)
}

/// The fluid keys a selection accepts.
fn selection_fluids(selection: &Selection<FluidKey>) -> Vec<FluidKey> {
    selection_resources(selection)
}

/// The chemicals a selection accepts.
fn selection_chemicals(
    selection: &Selection<mekanism_api::chemical::ChemicalResource>,
) -> Vec<mekanism_api::chemical::ChemicalResource> {
    selection_resources(selection)
}

/// Applies `WithAmountSlotDisplay`'s count to a resolved item `RecipeSlotDisplay`, recursing
/// through `Composite` displays (`WithAmountSlotDisplay.java:36-37`).
fn apply_slot_count(slot: RecipeSlotDisplay, count: u32) -> Option<RecipeSlotDisplay> {
    if count == 0 {
        return Some(RecipeSlotDisplay::Empty);
    }
    match slot {
        RecipeSlotDisplay::ItemStack(stack) => mod_api::ItemResource::of(&stack)
            .to_stack(count)
            .map(RecipeSlotDisplay::ItemStack),
        RecipeSlotDisplay::Composite(children) => {
            let scaled = children
                .into_iter()
                .map(|child| apply_slot_count(child, count))
                .collect::<Option<Vec<_>>>()?;
            Some(RecipeSlotDisplay::Composite(scaled))
        }
        other => Some(other),
    }
}

/// Enumerate a selection: union for `Any`, intersection for `All`, base minus subtracted for
/// `Difference`.
fn selection_resources<R: Clone + PartialEq>(selection: &Selection<R>) -> Vec<R> {
    selection.enumerate()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingredient::{InputIngredient, ItemStackIngredient};
    use crate::test_support::TestContext;
    use mod_api::RecipeLayout;
    use mod_api::serde_json::json;

    fn stone_ingredient(count: i32) -> ItemStackIngredient {
        ItemStackIngredient::from_json(
            &TestContext::new(),
            &json!({"count": count, "ingredient": "minecraft:stone"}),
        )
        .unwrap()
    }

    #[test]
    fn an_item_ingredient_displays_its_count_on_every_accepted_item() {
        let display = stone_ingredient(4).display();
        let stacks = display.item_stacks();
        assert_eq!(stacks.len(), 1);
        assert_eq!(
            stacks[0].item(),
            crate::test_support::item("minecraft:stone", 1).item()
        );
        // `WithAmountSlotDisplay` resolves the count the ingredient asks for.
        assert_eq!(stacks[0].count(), 4);

        // The book's slot carries the same stack; the viewer's slot the same count.
        let book = display.to_recipe_slot_display().unwrap();
        assert!(matches!(book, RecipeSlotDisplay::ItemStack(_)));
        let slot = display.view_slot();
        assert_eq!(slot[0].count, 4);
    }

    #[test]
    fn a_chance_of_zero_draws_nothing_and_of_one_is_the_display() {
        assert_eq!(
            SlotDisplay::chance(SlotDisplay::Empty, 0.0),
            SlotDisplay::Empty
        );
        let stone = SlotDisplay::Item(crate::test_support::item("minecraft:stone", 1).item());
        assert_eq!(SlotDisplay::chance(stone.clone(), 1.0), stone);
        let half = SlotDisplay::chance(stone, 0.25);
        assert_eq!(half.chance_percent(), Some(25.0));
        // Chance carries no item kind of its own; the wrapped display shows.
        assert_eq!(half.item_stacks().len(), 1);
    }

    #[test]
    fn the_sawmill_result_splits_into_a_main_and_a_chance_output() {
        let main = SlotDisplay::Item(crate::test_support::item("minecraft:stone", 1).item());
        let secondary = SlotDisplay::ItemStack(crate::test_support::item("minecraft:dirt", 2));
        let result =
            SlotDisplay::Composite(vec![main.clone(), SlotDisplay::chance(secondary, 0.5)]);
        let (main_output, secondary_output) = super::recipe::decompose_result(&result);
        assert_eq!(main_output, main);
        assert_eq!(secondary_output.chance_percent(), Some(50.0));

        // The viewer shows two results, the second with its chance.
        let results = result.view_results();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].chance, None);
        assert_eq!(results[1].chance, Some(50.0));
        assert_eq!(results[1].stacks[0].count, 2);

        // A lone result is the main output, as Java's fallback makes it.
        let (only_main, only_secondary) = super::recipe::decompose_result(&main);
        assert_eq!(only_main, main);
        assert_eq!(only_secondary, SlotDisplay::Empty);
    }

    #[test]
    fn wrapped_chemical_amount_reaches_the_viewer_well() {
        let chemical = SlotDisplay::WithAmount {
            source: Box::new(SlotDisplay::Chemical {
                chemical: mekanism_api::chemical::ChemicalResource::parse("mekanism:hydrogen")
                    .unwrap(),
                amount: 1,
            }),
            amount: 10,
        };
        assert!(chemical.item_stacks().is_empty());
        assert_eq!(chemical.to_recipe_slot_display(), None);
        let display = super::recipe::OneInputRecipeDisplay::new(
            chemical,
            SlotDisplay::Item(crate::test_support::item("minecraft:stone", 1).item()),
            SlotDisplay::Item(crate::test_support::item("mekanism:osmium_ore", 1).item()),
            0.25,
        )
        .unwrap();
        let view = display.view(&definition);
        assert_eq!(view.extra_inputs[0].amount, 10);
        assert_eq!(view.layout, RecipeLayout::Single);
        assert_eq!(view.slots.len(), 1);
        assert!(view.slots[0].is_empty());
        assert_eq!(view.results.len(), 1);
        // GAP(B11, #7566): vanilla `RecipeSlotDisplay` lacks a chemical kind, so the book display
        // refuses rather than dropping the required input or substituting a generic item box.
        assert_eq!(display.book_display(), None);
    }

    #[test]
    fn chemical_slot_stack_and_tag_displays_resolve_with_amounts_and_refuse_book_slots() {
        // `ChemicalSlotDisplay.java:23-36`, `ChemicalStackSlotDisplay.java:12-34`,
        // `ChemicalTagSlotDisplay.java:26-48`, `ForChemicalStacks.java:18-25`,
        // `WithAmountSlotDisplay.java:36-42`.
        let hydrogen = ChemicalResource::parse("mekanism:hydrogen").unwrap();
        let oxygen = ChemicalResource::parse("mekanism:oxygen").unwrap();
        let chlorine = ChemicalResource::parse("mekanism:chlorine").unwrap();

        let bare = SlotDisplay::chemical_slot(hydrogen.clone());
        assert_eq!(
            bare.chemicals(),
            vec![ChemicalStack::new(hydrogen.id().clone(), 1000)]
        );
        assert!(bare.item_stacks().is_empty());
        assert!(bare.fluids().is_empty());
        assert_eq!(bare.to_recipe_slot_display(), None);

        let template =
            ChemicalStackTemplate::new(mod_api::Identifier::parse("mekanism:oxygen").unwrap(), 250)
                .unwrap();
        let stack_display = SlotDisplay::from(&template);
        assert_eq!(
            stack_display.chemicals(),
            vec![ChemicalStack::new(oxygen.id().clone(), 250)]
        );
        assert_eq!(stack_display.to_recipe_slot_display(), None);

        let tag_display =
            SlotDisplay::chemical_tag(&[hydrogen.clone(), oxygen.clone(), chlorine.clone()]);
        let scaled_tag = SlotDisplay::WithAmount {
            source: Box::new(tag_display),
            amount: 5,
        };
        assert_eq!(
            scaled_tag.chemicals(),
            vec![
                ChemicalStack::new(hydrogen.id().clone(), 5),
                ChemicalStack::new(oxygen.id().clone(), 5),
                ChemicalStack::new(chlorine.id().clone(), 5),
            ]
        );
        assert!(
            SlotDisplay::WithAmount {
                source: Box::new(bare),
                amount: 0,
            }
            .chemicals()
            .is_empty()
        );
        assert_eq!(SlotDisplay::chemical_tag(&[]), SlotDisplay::Empty);
        // Energy and fluid displays also refuse vanilla book conversion (`GAP(B11, #7566)`).
        let energy = SlotDisplay::Energy(10_000);
        assert_eq!(energy.energy_amounts(), vec![10_000]);
        assert_eq!(energy.to_recipe_slot_display(), None);
        let fluid = SlotDisplay::from(&crate::test_support::fluid("minecraft:water", 2));
        assert_eq!(fluid.to_recipe_slot_display(), None);
    }

    #[test]
    fn with_amount_scales_every_item_inside_a_composite_book_slot() {
        let stone = crate::test_support::item("minecraft:stone", 1).item();
        let dirt = crate::test_support::item("minecraft:dirt", 1).item();
        let composite = SlotDisplay::WithAmount {
            source: Box::new(SlotDisplay::Composite(vec![
                SlotDisplay::Item(stone),
                SlotDisplay::Item(dirt),
            ])),
            amount: 8,
        };
        let RecipeSlotDisplay::Composite(slots) = composite.to_recipe_slot_display().unwrap()
        else {
            panic!("expected composite book slot");
        };
        assert_eq!(slots.len(), 2);
        for (slot, expected_item) in slots.iter().zip([stone, dirt]) {
            let RecipeSlotDisplay::ItemStack(stack) = slot else {
                panic!("expected item stack slot");
            };
            assert_eq!(stack.item(), expected_item);
            assert_eq!(stack.count(), 8);
        }
    }

    // Datagen mekanism/chemical/{hydrogen,oxygen,brine}.json.
    fn definition(resource: &ChemicalResource) -> Option<Box<dyn Chemical>> {
        let tint = match resource.id().as_str() {
            "mekanism:hydrogen" => "#ffffffff",
            "mekanism:oxygen" => "#ff6ce2ff",
            "mekanism:brine" => "#fffeef9c",
            _ => return None,
        };
        Some(Box::new(
            chemical::decode_basic_chemical_json(&json!({
                "icon":"mekanism:mek_liquid/liquid", "tint":tint
            }))
            .unwrap(),
        ))
    }

    #[test]
    fn separating_water_keeps_left_then_right_well() {
        use crate::{basic::BasicElectrolysisRecipe, single_input::SingleInputRecipe};
        // recipe/separator/water.json:3-16 and ElectrolysisRecipeDisplay.java:30-45.
        let context = TestContext::new().fluids_in("minecraft:water", ["minecraft:water"]);
        let recipe = BasicElectrolysisRecipe::from_json(&context, &json!({
            "input": {"ingredient":"#minecraft:water","amount":2},
            "output":{"left":{"id":"mekanism:hydrogen","amount":2},"right":{"id":"mekanism:oxygen","amount":1}}
        })).unwrap();
        let output = recipe.output_raw();
        let display = super::recipe::ElectrolysisRecipeDisplay::new(
            recipe.input().display(),
            (&output.left).into(),
            (&output.right).into(),
            SlotDisplay::Empty,
            1,
            0.0,
        )
        .unwrap();
        let view = display.view(&definition);
        assert_eq!(
            view.fluid_inputs,
            [crate::test_support::fluid("minecraft:water", 2)]
        );
        let expected = [
            ("mekanism:hydrogen", 2, 0xffffffff),
            ("mekanism:oxygen", 1, 0xff6ce2ff),
        ];
        assert_eq!(view.extra_outputs.len(), expected.len());
        for (well, (id, amount, tint)) in view.extra_outputs.iter().zip(expected) {
            assert_eq!(well.amount, amount);
            assert_eq!(well.unit, "mB");
            assert_eq!(
                well.tooltip,
                [chemical::translated_name(
                    &mod_api::Identifier::parse(id).unwrap()
                )]
            );
            assert!(
                matches!(&well.icon, mod_api::WellIcon::Sprite {name, tint: actual} if name == "mekanism:mek_liquid/liquid" && *actual == tint)
            );
        }
    }

    #[test]
    fn rotary_brine_wells_follow_the_recipe_direction() {
        // recipe/rotary/brine.json:3-19.
        let context = TestContext::new().fluids_in("c:brine", ["mekanism:brine"]);
        let recipe = crate::basic::BasicRotaryRecipe::from_json(
            &context,
            &json!({
                "chemical_input":{"amount":1,"ingredient":"mekanism:brine"},
                "chemical_output":{"amount":1,"id":"mekanism:brine"},
                "fluid_input":{"amount":1,"ingredient":"#c:brine"},
                "fluid_output":{"amount":1,"id":"mekanism:brine"}
            }),
        )
        .unwrap();
        let view = |input, output| {
            super::recipe::OneInputRecipeDisplay::new(input, output, SlotDisplay::Empty, 0.0)
                .unwrap()
                .view(&definition)
        };
        let fluid_to_chemical = view(
            recipe.fluid_input_raw().unwrap().display(),
            recipe.chemical_output_raw().unwrap().into(),
        );
        let chemical_to_fluid = view(
            recipe.chemical_input_raw().unwrap().display(),
            recipe.fluid_output_raw().unwrap().into(),
        );
        assert_eq!(
            fluid_to_chemical.fluid_inputs,
            [crate::test_support::fluid("mekanism:brine", 1)]
        );
        assert_eq!(fluid_to_chemical.extra_outputs.len(), 1);
        assert_eq!(fluid_to_chemical.extra_outputs[0].amount, 1);
        assert_eq!(
            chemical_to_fluid.extra_inputs,
            fluid_to_chemical.extra_outputs
        );
        assert_eq!(
            chemical_to_fluid.fluid_outputs,
            fluid_to_chemical.fluid_inputs
        );
        assert!(
            fluid_to_chemical.extra_inputs.is_empty() && chemical_to_fluid.extra_outputs.is_empty()
        );
    }

    #[test]
    fn item_slots_and_energy_conversion_keep_their_own_units() {
        let ingredient = stone_ingredient(1).display();
        let display = |output| {
            super::recipe::OneInputRecipeDisplay::new(
                ingredient.clone(),
                output,
                SlotDisplay::Empty,
                0.0,
            )
            .unwrap()
            .view(&definition)
        };
        let items = display(ingredient.clone());
        assert!(items.extra_inputs.is_empty() && items.extra_outputs.is_empty());
        assert_eq!(items.slots[0], items.results[0].stacks);
        // recipe/energy_conversion/redstone.json:7.
        let energy = display(SlotDisplay::Energy(10000));
        assert_eq!(energy.slots, items.slots);
        assert_eq!(energy.extra_outputs.len(), 1);
        assert_eq!(energy.extra_outputs[0].amount, 10000);
        assert_eq!(energy.extra_outputs[0].unit, "FE");
    }
}

#[cfg(test)]
mod amount_display_tests {
    use super::*;

    #[test]
    fn amount_display_preserves_item_components_and_resolves_zero_as_empty() {
        // WithAmountSlotDisplay.java:36-41 uses copyWithCount on the resolved stack.
        let mut original = crate::test_support::stone(1);
        original.set_damage(7);
        let display = |amount| SlotDisplay::WithAmount {
            source: Box::new(SlotDisplay::ItemStack(original.clone())),
            amount,
        };
        let stacks = display(3).item_stacks();
        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].damage_component(), Some(7));
        assert_eq!(stacks[0].count(), 3);
        assert!(display(0).item_stacks().is_empty());
    }
}
