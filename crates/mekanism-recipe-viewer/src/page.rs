// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A category and its recipes as the one recipe surface Sunrise has: a page in the item panel
//! (`RecipesClientHost::panel_recipes`, [`RecipePage`]).
//!
//! Mekanism's JEI and EMI adapters made one viewer category per [`RvRecipeType`], with a sub-tab
//! per recipe-book category (`BookCategory`, package B6), and built a slot layout for each recipe
//! from the category's screen region. Sunrise draws the page itself, so what is left of that glue
//! is data: the title, the sub-tabs, and the recipes in the selected tab, in order.
//!
//! The screen region (`x_offset`, `y_offset`, `width`, `height`) is not applied: a Sunrise page has
//! no machine GUI behind it, and each recipe's own display already names its layout (package B6's
//! `view()`). `PORTING.md` records that as a drop.

use crate::category::RvRecipeType;
use mekanism_recipes::book::BookCategory;
use mod_api::{Host, Identifier, RecipePage, RecipeView, Stack, Text};

/// One recipe of a category, as the viewer shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct CategoryRecipe {
    /// The recipe's id (`mekanism:crushing/...`), which the page's click events come back as an
    /// index into, so the caller keeps the ids in the page's order.
    pub id: String,
    /// The recipe-book category the recipe is filed under (`MekanismRecipe::category`'s
    /// serialized name, such as `efficiency`), which selects its sub-tab.
    pub book_category: Option<String>,
    /// The recipe's slots, results and fluids, with its own layout (package B6's `view()`).
    pub view: RecipeView,
}

/// One sub-tab of a category: a recipe-book category and the item its tab draws.
///
/// Not `Eq`: the icon is a `mod_api::Stack`, which carries a component string and is only
/// `PartialEq`.
#[derive(Clone, Debug, PartialEq)]
pub struct CategoryTab {
    /// The book category's serialized name (`efficiency`), which
    /// [`CategoryRecipe::book_category`] matches.
    pub book_category: String,
    /// The item the tab draws: the category's primary icon (`BookIcon::item_id`), when the
    /// registry has one.
    pub icon: Option<Stack>,
}

/// A page ready for `panel_recipes`, with the recipe ids in the page's order.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewerPage {
    /// The page to show.
    pub page: RecipePage,
    /// The id of the recipe at each index of `page.recipes`, for `PanelEvent::SlotClicked` and
    /// `PanelEvent::Action`.
    pub recipe_ids: Vec<String>,
}

/// The sub-tabs a category's recipes are filed under: its recipe type's book categories, in
/// Mekanism's enum order (`RecipeViewerRecipeType`'s `BOOK_CATEGORY` parameter).
///
/// A vanilla recipe type and a fake category have no Mekanism book categories, so they have no
/// sub-tabs and their page lists every recipe.
pub fn category_tabs(host: &dyn Host, category: &RvRecipeType) -> Vec<CategoryTab> {
    let Some(book_type) = category.book_type() else {
        return Vec::new();
    };
    let Some(categories) = BookCategory::all_for(book_type) else {
        return Vec::new();
    };
    categories
        .into_iter()
        .map(|book_category| CategoryTab {
            book_category: book_category.name().to_owned(),
            icon: book_category
                .primary_icon()
                .item_id()
                .and_then(|id| stack_of(host, id)),
        })
        .collect()
}

/// The page `category` shows in tab `tab`: the category's name, its sub-tabs, and the recipes of
/// the selected sub-tab in the order given.
///
/// A recipe filed under no book category (`book_category: None`) is shown in every tab, so a
/// caller that does not resolve categories loses nothing. A `tab` past the sub-tab list shows the
/// last one, as a viewer that rebuilds its page does.
pub fn category_page(
    host: &dyn Host,
    category: &RvRecipeType,
    title: impl Into<String>,
    recipes: Vec<CategoryRecipe>,
    tab: usize,
) -> ViewerPage {
    // The panel numbers only the icons it draws, and returns to the item list for an
    // empty page. Keep tab indices aligned with the populated categories.
    let mut tabs = category_tabs(host, category);
    tabs.retain(|tab| {
        recipes.iter().any(|recipe| {
            recipe
                .book_category
                .as_ref()
                .is_none_or(|name| name == &tab.book_category)
        })
    });
    if tabs.iter().any(|tab| tab.icon.is_none()) {
        // With no registered item for one of the icons, show every recipe on one page.
        tabs.clear();
    }
    let selected = tab.min(tabs.len().saturating_sub(1));
    let shown: Vec<CategoryRecipe> = if tabs.is_empty() {
        recipes
    } else {
        let wanted = &tabs[selected].book_category;
        recipes
            .into_iter()
            .filter(|recipe| match &recipe.book_category {
                Some(filed) => filed == wanted,
                None => true,
            })
            .collect()
    };
    let views = shown
        .iter()
        .map(|recipe| recipe.view.clone())
        .collect::<Vec<_>>();
    let icons = tabs.iter().filter_map(|tab| tab.icon.clone()).collect();
    ViewerPage {
        page: RecipePage::new(title, views).with_tabs(icons, selected as u32),
        recipe_ids: shown.into_iter().map(|recipe| recipe.id).collect(),
    }
}

/// The category's name as a component, for a viewer that localizes it in the client's language.
///
/// `None` when the category is named after an item: resolve that item's name with
/// `Host::hover_name` instead.
pub fn name_text(category: &RvRecipeType) -> Option<Text> {
    category
        .name()
        .lang_key()
        .map(|key| Text::translate(key, Vec::new()))
}

fn stack_of(host: &dyn Host, id: &str) -> Option<Stack> {
    let identifier = match Identifier::parse(id) {
        Ok(identifier) => identifier,
        Err(error) => {
            mekanism_gui::screen_error(format_args!("recipe viewer item {id}"), error);
            return None;
        }
    };
    let item = host.item_key(&identifier)?;
    Some(Stack {
        item,
        count: 1,
        components: String::new(),
    })
}

use mekanism_recipes::json::RecipeJsonError;
use mekanism_recipes::{
    RecipeContext,
    basic::*,
    display::{ChemicalLookup, SlotDisplay, recipe::*},
    electrolysis::ElectrolysisRecipe,
    ingredient::InputIngredient,
    item_chemical_to_object::ItemStackChemicalToObjectRecipe,
    mekanism_recipe::MekanismRecipe,
    nucleosynthesizing::NucleosynthesizingRecipe,
    pressurized_reaction::PressurizedReactionRecipe,
    sawmill::SawmillRecipe,
    single_input::SingleInputRecipe,
    two_input::TwoInputMekRecipe,
    types::*,
};
use mekanism_utility_machines::liquifier::dynamic_recipe;
use mod_api::{ItemKey, ItemResource, ItemStack, Recipe, RecipeLayout, RecipeResult};

fn single(input: SlotDisplay, output: SlotDisplay, chemicals: &ChemicalLookup<'_>) -> RecipeView {
    OneInputRecipeDisplay::new(input, output, SlotDisplay::Empty, 0.0)
        .expect("zero experience")
        .view(chemicals)
}

fn panel_result(stack: &ItemStack) -> Result<Stack, RecipeJsonError> {
    let mut parts = Vec::new();
    if let Some(damage) = stack.damage_component() {
        parts.push(format!("minecraft:damage={damage}"));
    }
    if let Some(patch) = stack.components() {
        for (key, value) in patch.as_nbt() {
            let key = key
                .to_string()
                .map_err(|_| RecipeJsonError::invalid("components", "invalid component id"))?;
            if key.starts_with('!') {
                parts.push(key);
            } else {
                parts.push(format!(
                    "{key}={}",
                    mekanism_util::stack::stack_snbt(value)
                        .map_err(|reason| RecipeJsonError::invalid("components", reason))?
                ));
            }
        }
    }
    let components = if parts.is_empty() {
        String::new()
    } else {
        format!("[{}]", parts.join(","))
    };
    Ok(Stack {
        item: stack.item(),
        count: stack.count(),
        components,
    })
}

fn liquid_view(
    recipe: &BasicLiquificationRecipe,
    chemicals: &ChemicalLookup<'_>,
) -> Result<RecipeView, RecipeJsonError> {
    let output = recipe.output_raw();
    let mut view = single(recipe.input().display(), (&output.fluid).into(), chemicals);
    if let Some(item) = &output.optional_item {
        view.results
            .push(RecipeResult::new(vec![panel_result(item)?]));
    }
    Ok(view)
}

fn dynamic_entry(
    host: &dyn Host,
    item: ItemKey,
    chemicals: &ChemicalLookup<'_>,
) -> Result<Option<CategoryRecipe>, RecipeJsonError> {
    let Some(recipe) = dynamic_recipe(host, &ItemResource::of(&ItemStack::of(item)))? else {
        return Ok(None);
    };
    let id = item
        .id(host)
        .ok_or_else(|| RecipeJsonError::invalid("id", "unknown food item"))?
        .replace(':', "_");
    Ok(Some(CategoryRecipe {
        id: format!("mekanism:liquification/{id}"),
        book_category: Some(recipe.category().to_owned()),
        view: liquid_view(&recipe, chemicals)?,
    }))
}

/// Decode the host's actual recipe file with the same family codec used by its machine.
/// The two rotary categories select opposite halves of the same file.
fn file_entry(
    host: &dyn Host,
    context: &dyn RecipeContext,
    category: &RvRecipeType,
    file: &Recipe,
    chemicals: &ChemicalLookup<'_>,
) -> Option<CategoryRecipe> {
    macro_rules! checked {
        ($value:expr) => {
            match $value {
                Ok(value) => value,
                Err(error) => {
                    mekanism_gui::screen_error(
                        format_args!("build recipe viewer entry {}", file.id),
                        error,
                    );
                    return None;
                }
            }
        };
    }
    macro_rules! parsed {
        ($ty:ty) => {
            checked!(<$ty>::from_json(context, &file.json))
        };
    }
    macro_rules! one {
        ($ty:ty) => {{
            let r = parsed!($ty);
            (
                Some(r.category().to_owned()),
                single(r.input().display(), r.output_raw().into(), chemicals),
            )
        }};
    }
    macro_rules! two {
        ($ty:ty) => {{
            let r = parsed!($ty);
            let display = checked!(TwoInputRecipeDisplay::new(
                r.input_a().display(),
                r.input_b().display(),
                r.output_raw().into(),
                SlotDisplay::Empty,
                false,
                r.experience(),
            ));
            (Some(r.category().to_owned()), display.view(chemicals))
        }};
    }
    macro_rules! two_per_tick {
        ($ty:ty) => {{
            let r = parsed!($ty);
            let display = checked!(TwoInputRecipeDisplay::new(
                r.input_a().display(),
                r.input_b().display(),
                r.output_raw().into(),
                SlotDisplay::Empty,
                r.per_tick_usage(),
                r.experience(),
            ));
            (Some(r.category().to_owned()), display.view(chemicals))
        }};
    }
    let (book_category, mut view) = match file.kind.as_str() {
        NAME_CRUSHING => one!(BasicCrushingRecipe),
        NAME_ENRICHING => one!(BasicEnrichingRecipe),
        NAME_SMELTING => one!(BasicSmeltingRecipe),
        NAME_ACTIVATING => one!(BasicActivatingRecipe),
        NAME_CENTRIFUGING => one!(BasicCentrifugingRecipe),
        NAME_EVAPORATING => one!(BasicEvaporatingRecipe),
        NAME_CHEMICAL_CONVERSION => one!(BasicChemicalConversionRecipe),
        NAME_OXIDIZING => one!(BasicChemicalOxidizerRecipe),
        NAME_PIGMENT_EXTRACTING => one!(BasicPigmentExtractingRecipe),
        NAME_CRYSTALLIZING => {
            let r = parsed!(BasicChemicalCrystallizerRecipe);
            let display = checked!(CrystallizerRecipeDisplay::new(
                r.input().display(),
                SlotDisplay::Empty,
                r.output_raw().into(),
                SlotDisplay::Empty,
                r.experience(),
            ));
            (Some(r.category().to_owned()), display.view(chemicals))
        }
        NAME_COMBINING => two!(BasicCombinerRecipe),
        NAME_CHEMICAL_INFUSING => two!(BasicChemicalInfuserRecipe),
        NAME_DISSOLUTION => two!(BasicChemicalDissolutionRecipe),
        NAME_WASHING => two!(BasicWashingRecipe),
        NAME_COMPRESSING => two_per_tick!(BasicCompressingRecipe),
        NAME_PURIFYING => two_per_tick!(BasicPurifyingRecipe),
        NAME_INJECTING => two_per_tick!(BasicInjectingRecipe),
        NAME_PIGMENT_MIXING => two!(BasicPigmentMixingRecipe),
        NAME_METALLURGIC_INFUSING => two_per_tick!(BasicMetallurgicInfuserRecipe),
        NAME_PAINTING => two_per_tick!(BasicPaintingRecipe),
        NAME_NUCLEOSYNTHESIZING => {
            let r = parsed!(BasicNucleosynthesizingRecipe);
            let display = checked!(NucleosynthesizingRecipeDisplay::new(
                r.input_a().display(),
                r.input_b().display(),
                r.per_tick_usage(),
                r.output_raw().into(),
                SlotDisplay::Empty,
                r.duration(),
                r.experience(),
            ));
            (Some(r.category().to_owned()), display.view(chemicals))
        }
        NAME_SEPARATING => {
            let r = parsed!(BasicElectrolysisRecipe);
            let out = r.output_raw();
            let display = checked!(ElectrolysisRecipeDisplay::new(
                r.input().display(),
                (&out.left).into(),
                (&out.right).into(),
                SlotDisplay::Empty,
                r.energy_multiplier(),
                r.experience(),
            ));
            (Some(r.category().to_owned()), display.view(chemicals))
        }
        NAME_ROTARY => {
            let r = parsed!(BasicRotaryRecipe);
            let (input, output) = if category.id() == crate::table::CONDENSENTRATING.id() {
                (
                    r.chemical_input_raw()?.display(),
                    r.fluid_output_raw()?.into(),
                )
            } else {
                (
                    r.fluid_input_raw()?.display(),
                    r.chemical_output_raw()?.into(),
                )
            };
            (
                Some(r.category().to_owned()),
                single(input, output, chemicals),
            )
        }
        NAME_REACTION => {
            let r = parsed!(BasicPressurizedReactionRecipe);
            let out = r.output_raw();
            let outputs = out
                .item
                .iter()
                .map(SlotDisplay::from)
                .chain(out.chemical.iter().map(SlotDisplay::from))
                .collect();
            let display = checked!(ReactionRecipeDisplay::new(
                r.solid_input().display(),
                r.fluid_input().display(),
                r.chemical_input().display(),
                SlotDisplay::Composite(outputs),
                SlotDisplay::Empty,
                r.energy_required(),
                r.duration(),
                r.experience(),
            ));
            (Some(r.category().to_owned()), display.view(chemicals))
        }
        NAME_SAWING => {
            let r = parsed!(BasicSawmillRecipe);
            let mut outputs: Vec<_> = r
                .main_output_raw()
                .map(SlotDisplay::from)
                .into_iter()
                .collect();
            outputs.extend(
                r.secondary_output_raw()
                    .map(|s| SlotDisplay::chance(s.into(), r.secondary_chance())),
            );
            let display = checked!(SawingRecipeDisplay::new(
                r.input().display(),
                SlotDisplay::Composite(outputs),
                SlotDisplay::Empty,
                r.experience(),
            ));
            (Some(r.category().to_owned()), display.view(chemicals))
        }
        NAME_ENERGY_CONVERSION => {
            let r = parsed!(BasicItemStackToEnergyRecipe);
            (
                Some(r.category().to_owned()),
                single(
                    r.input().display(),
                    SlotDisplay::Energy(r.output_raw()),
                    chemicals,
                ),
            )
        }
        NAME_LIQUIFICATION => {
            let r = parsed!(BasicLiquificationRecipe);
            (
                Some(r.category().to_owned()),
                checked!(liquid_view(&r, chemicals)),
            )
        }
        "minecraft:smelting" | "minecraft:crafting" => {
            if file.results.is_empty() {
                return None;
            }
            let mut view = RecipeView::new(if file.kind == "minecraft:crafting" {
                RecipeLayout::Grid
            } else {
                RecipeLayout::Single
            });
            view.width = file
                .json
                .get("pattern")
                .and_then(|v| v.as_array())
                .and_then(|p| p.first())
                .and_then(|v| v.as_str())
                .map_or(file.ingredients.len().clamp(1, 3), |row| {
                    row.chars().count()
                }) as u32;
            view.height = file
                .ingredients
                .len()
                .div_ceil(view.width.max(1) as usize)
                .clamp(1, 3) as u32;
            view.slots = file
                .ingredients
                .iter()
                .map(|i| {
                    i.item_keys(host)
                        .into_iter()
                        .flat_map(|keys| {
                            keys.iter()
                                .copied()
                                .map(|item| Stack {
                                    item,
                                    count: 1,
                                    components: String::new(),
                                })
                                .collect::<Vec<_>>()
                        })
                        .collect()
                })
                .collect();
            view.results = file
                .results
                .iter()
                .flat_map(|s| SlotDisplay::from(s).view_results())
                .collect();
            (None, view)
        }
        _ => return None,
    };
    view.action = Some(true);
    Some(CategoryRecipe {
        id: file.id.clone(),
        book_category,
        view,
    })
}

/// Build a category from this client's current recipe and registry generation.
pub fn loaded_entries(
    host: &dyn Host,
    context: &dyn RecipeContext,
    category: &RvRecipeType,
    chemicals: &ChemicalLookup<'_>,
) -> Vec<CategoryRecipe> {
    let Some(kind) = category.recipe_type() else {
        return synthetic_entries(host, context, category, chemicals);
    };
    let entries = host
        .recipes_of_type(kind)
        .iter()
        .filter_map(|file| file_entry(host, context, category, file, chemicals))
        .collect();
    if kind != NAME_LIQUIFICATION {
        return entries;
    }
    crate::progress::liquification_recipes(entries, host.item_keys(), |item| {
        match dynamic_entry(host, item, chemicals) {
            Ok(entry) => entry,
            Err(error) => {
                mekanism_gui::screen_error(format_args!("liquification entry {item:?}"), error);
                None
            }
        }
    })
}

fn synthetic_entries(
    host: &dyn Host,
    context: &dyn RecipeContext,
    category: &RvRecipeType,
    chemicals: &ChemicalLookup<'_>,
) -> Vec<CategoryRecipe> {
    use crate::synthetic::{self, SpsRecipe};
    use mekanism_api::datamaps::chemical::attribute::{ChemicalCoolant, HeatedCoolant};
    if category.id() == crate::table::SPS.id() {
        let amount = mekanism_config::MekanismConfig::general()
            .sps_input_per_antimatter
            .get();
        return SpsRecipe::new("mekanism:polonium", "mekanism:antimatter", amount)
            .into_iter()
            .map(|r| CategoryRecipe {
                view: r.view(chemicals),
                id: r.id,
                book_category: None,
            })
            .collect();
    }
    let water = context.fluid_tag(synthetic::WATER_TAG).unwrap_or_default();
    let entries = match mod_api::data_map_entries(
        host,
        mekanism_api::registries::keys::CHEMICAL,
        HeatedCoolant::ID,
    ) {
        Ok(entries) => entries,
        Err(error) => {
            mekanism_gui::screen_error(format_args!("read boiler heated coolants"), error);
            // BoilerRecipeViewerRecipe.java:68-80 always adds the independent water recipe.
            &[]
        }
    };
    let loaded: Vec<_> = entries
        .iter()
        .filter_map(|(id, tag)| match HeatedCoolant::from_tag(tag) {
            Some(coolant) => Some((id, coolant)),
            None => {
                mekanism_gui::screen_error(format_args!("decode heated coolant {id}"), tag);
                None
            }
        })
        .collect();
    let coolants: Vec<_> = loaded
        .iter()
        .map(|(chemical, coolant)| synthetic::HeatedCoolant {
            chemical,
            cooled: coolant.other_variant().as_str(),
            thermal_enthalpy: coolant.thermal_enthalpy(),
        })
        .collect();
    synthetic::boiler_recipes_from_config(&coolants)
        .into_iter()
        .map(|r| CategoryRecipe {
            view: r.view(&water, chemicals),
            id: r.id,
            book_category: None,
        })
        .collect()
}

/// One populated category group inside [`ViewerSession`].
#[derive(Clone, Debug, PartialEq)]
pub struct ViewerGroup {
    /// The category definition from [`crate::table::ALL`].
    pub category: &'static RvRecipeType,
    /// Localized category title shown on the page header.
    pub title: String,
    /// Loaded recipes in this category for the current recipe generation.
    pub recipes: Vec<CategoryRecipe>,
}

/// Client-side recipe-viewer session state bridging [`loaded_entries`], [`category_page`],
/// [`crate::ghost::drop_on_screen`], and Sunrise's [`mod_api::PanelEvent`]s through an open
/// screen.
///
/// Reloading via [`ViewerSession::reload`] clears stale groups and hides any page whose recipes
/// were removed in the new generation.
#[derive(Default)]
pub struct ViewerSession {
    items: Vec<ItemKey>,
    subject: String,
    groups: Vec<ViewerGroup>,
    selected: Option<usize>,
    shown: Option<ViewerPage>,
}

impl ViewerSession {
    /// An empty viewer session before the first recipe generation loads.
    pub fn new() -> Self {
        Self::default()
    }

    /// Currently visible page, if a category is open.
    pub fn shown(&self) -> Option<&ViewerPage> {
        self.shown.as_ref()
    }

    /// Populated category groups for the active browse subject.
    pub fn groups(&self) -> &[ViewerGroup] {
        &self.groups
    }

    /// Current item list published to the panel.
    pub fn items(&self) -> &[ItemKey] {
        &self.items
    }

    /// Clears all viewer groups and hides any open recipe page (`recipes_received` /
    /// `client_level_load` / `client_level_unload`), then repopulates the panel's item list for
    /// the new generation so hidden or removed pages cannot linger.
    pub fn reload(&mut self, host: &mut dyn mod_api::ClientHost) {
        *self = Self::default();
        host.panel_recipes("mekanism", None);
        self.refresh_items(host, "");
    }

    /// Refreshes the panel's item list filtered by `query`.
    pub fn refresh_items(&mut self, host: &mut dyn mod_api::ClientHost, query: &str) {
        let search = query.to_lowercase();
        let items: Vec<_> = host
            .item_keys()
            .into_iter()
            .filter(|&item| {
                let Some(id) = item.id(host) else {
                    return false;
                };
                id != "minecraft:air"
                    && (search.is_empty()
                        || id.contains(&search)
                        || match host.hover_name(&ItemStack::of(item)) {
                            Ok(name) => host.text_string(&name).to_lowercase().contains(&search),
                            Err(_) => false,
                        })
            })
            .take(8192)
            .collect();
        let stacks = items
            .iter()
            .map(|&item| Stack {
                item,
                count: 1,
                components: String::new(),
            })
            .collect();
        self.items = items;
        host.panel_items("mekanism", stacks);
    }

    /// Opens the categories matching `item` (as workstation catalyst, uses, or outputs) from the
    /// current recipe generation. If nothing matches in the current generation, closes any stale
    /// page so hidden/removed recipes disappear cleanly.
    pub fn browse(
        &mut self,
        host: &mut dyn mod_api::ClientHost,
        context: &dyn RecipeContext,
        chemicals: &ChemicalLookup<'_>,
        item: ItemKey,
        uses: bool,
    ) {
        let Some(id) = item.id(host).map(str::to_owned) else {
            self.close(host);
            return;
        };
        let has_station = |category: &RvRecipeType| {
            category.catalysts().iter().any(|c| match c {
                crate::Catalyst::Item(cat) => *cat == id,
                crate::Catalyst::Composite(items) => items.contains(&id.as_str()),
            })
        };
        let station = crate::table::ALL.iter().any(has_station);
        let mut groups = Vec::new();
        for category in &crate::table::ALL {
            if station && !has_station(category) {
                continue;
            }
            let mut recipes = loaded_entries(host, context, category, chemicals);
            if !station {
                recipes.retain(|r| {
                    if uses {
                        r.view.slots.iter().flatten().any(|s| s.item == item)
                    } else {
                        r.view
                            .results
                            .iter()
                            .flat_map(|r| &r.stacks)
                            .any(|s| s.item == item)
                    }
                });
            }
            if !recipes.is_empty()
                && let Some(title) = category_title(host, category)
            {
                groups.push(ViewerGroup {
                    category,
                    title,
                    recipes,
                });
            }
        }
        if groups.is_empty() {
            self.close(host);
            return;
        }
        let subject = match host.hover_name(&ItemStack::of(item)) {
            Ok(name) => host.text_string(&name),
            Err(_) => id,
        };
        let selected = (groups.len() == 1).then_some(0);
        self.subject = subject;
        self.groups = groups;
        self.show_group(host, selected, 0);
    }

    /// Shows group `selected` at sub-tab `tab`, or the group chooser when `selected` is `None`.
    pub fn show_group(
        &mut self,
        host: &mut dyn mod_api::ClientHost,
        selected: Option<usize>,
        tab: usize,
    ) {
        self.selected = selected;
        let page = if let Some(group) = selected.and_then(|index| self.groups.get(index)) {
            let shown = category_page(
                host,
                group.category,
                &group.title,
                group.recipes.clone(),
                tab,
            );
            let page = shown.page.clone();
            self.shown = Some(shown);
            page
        } else {
            self.shown = None;
            let rows = self
                .groups
                .iter()
                .map(|g| {
                    RecipeView::new(RecipeLayout::Single)
                        .with_note(&g.title)
                        .with_action(true)
                })
                .collect();
            RecipePage::new(&self.subject, rows)
        };
        host.panel_recipes("mekanism", Some(page));
    }

    /// Closes the current recipe page and clears cached groups.
    pub fn close(&mut self, host: &mut dyn mod_api::ClientHost) {
        self.shown = None;
        self.selected = None;
        self.groups.clear();
        host.panel_recipes("mekanism", None);
    }

    /// Handles a Sunrise [`mod_api::PanelEvent`] against an open screen's root element, popup
    /// windows, and frame.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_event(
        &mut self,
        host: &mut dyn mod_api::ClientHost,
        context: &dyn RecipeContext,
        chemicals: &ChemicalLookup<'_>,
        event: &mod_api::PanelEvent,
        screen: Option<(
            &mut dyn mekanism_gui::element::Element,
            &mut [mekanism_gui::window::Window],
            mekanism_gui::screen::ScreenFrame,
        )>,
    ) {
        use mod_api::PanelEvent;
        match event {
            PanelEvent::Clicked { index, right } => {
                if let Some(&item) = self.items.get(*index as usize) {
                    self.browse(host, context, chemicals, item, *right);
                }
            }
            PanelEvent::Key { key, stack }
                if key == "key.keyboard.r" || key == "key.keyboard.u" =>
            {
                self.browse(
                    host,
                    context,
                    chemicals,
                    stack.item,
                    key == "key.keyboard.u",
                );
            }
            PanelEvent::SlotClicked {
                stack: Some(stack),
                right,
                ..
            } => self.browse(host, context, chemicals, stack.item, *right),
            PanelEvent::Search(query) => self.refresh_items(host, query),
            PanelEvent::Tab(tab) => {
                if self.selected.is_some() {
                    self.show_group(host, self.selected, *tab as usize);
                }
            }
            PanelEvent::Action(index) => {
                let idx = *index as usize;
                if self.selected.is_none() {
                    if idx < self.groups.len() {
                        self.show_group(host, Some(idx), 0);
                    }
                    return;
                }
                if let Some(shown) = &self.shown
                    && shown
                        .page
                        .recipes
                        .get(idx)
                        .is_some_and(|view| view.action == Some(true))
                {
                    let id = shown.recipe_ids[idx].clone();
                    host.transfer_recipe_id(&id, host.modifiers().shift());
                }
            }
            PanelEvent::Back => {
                if self.selected.is_some() && self.groups.len() > 1 {
                    self.show_group(host, None, 0);
                } else {
                    self.close(host);
                }
            }
            PanelEvent::Dropped { stack, x, y } => {
                if let Some((root, windows, frame)) = screen {
                    // Boolean return indicates whether a target consumed the drop; unhandled drops
                    // are a benign no-op for the panel.
                    let _consumed =
                        crate::ghost::drop_on_screen(root, windows, host, frame, stack, *x, *y);
                }
            }
            _ => {}
        }
    }
}

fn category_title(host: &dyn mod_api::ClientHost, category: &RvRecipeType) -> Option<String> {
    match category.name() {
        crate::Name::Lang(lang) => Some(
            host.translate(lang.key())
                .unwrap_or_else(|| lang.key().to_owned()),
        ),
        crate::Name::Item(id) => {
            let parsed = match Identifier::parse(id) {
                Ok(parsed) => parsed,
                Err(error) => {
                    mekanism_gui::screen_error(
                        format_args!("recipe viewer category item id {id}"),
                        error,
                    );
                    return None;
                }
            };
            let key = host.item_key(&parsed)?;
            match host.hover_name(&ItemStack::of(key)) {
                Ok(name) => Some(host.text_string(&name)),
                Err(_) => Some(id.to_owned()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table;
    use crate::test_support::host_with;
    use mod_api::prelude::ItemsHost;
    use mod_api::{RecipeLayout, Tag};

    fn view(note: &str) -> RecipeView {
        RecipeView::new(RecipeLayout::Single).with_note(note)
    }

    /// TileEntityNutritionalLiquifier.java:239–253, as enumerated by the recipe viewer.
    #[test]
    fn food_page_keeps_the_whole_remainder_or_refuses_the_entry() {
        use mekanism_utility_machines::liquifier::{
            FOOD_COMPONENT, NUTRITIONAL_PASTE, USE_REMAINDER_COMPONENT,
        };
        let mut host =
            mekanism_test_host::TestHost::from(host_with(&["minecraft:bread", "minecraft:bowl"]));
        host.fake
            .registries
            .resolve_fluids([NUTRITIONAL_PASTE])
            .unwrap();
        let bread = host
            .item_key(&Identifier::parse("minecraft:bread").unwrap())
            .unwrap();
        let bowl = host
            .item_key(&Identifier::parse("minecraft:bowl").unwrap())
            .unwrap();
        host.fake.registries.item_component(
            "minecraft:bread",
            FOOD_COMPONENT,
            Tag::compound([("nutrition", Tag::Int(5))]),
        );
        let read = |host: &dyn Host| dynamic_entry(host, bread, &|_| None);
        let plain = read(&host).unwrap().unwrap();
        assert_eq!(plain.view.fluid_outputs[0].amount, 250);
        assert!(plain.view.results.is_empty());

        host.fake.registries.item_component(
            "minecraft:bread",
            USE_REMAINDER_COMPONENT,
            Tag::compound([
                ("id", Tag::String("minecraft:bowl".into())),
                ("count", Tag::Int(2)),
                (
                    "components",
                    Tag::compound([(
                        "minecraft:custom_data",
                        Tag::compound([("batch", Tag::Long(42))]),
                    )]),
                ),
            ]),
        );
        let mut decoded = ItemStack::new(bowl, 2).unwrap();
        decoded
            .set_components(
                [(
                    "minecraft:custom_data".into(),
                    Tag::compound([("batch", Tag::Long(42))]),
                )]
                .into_iter()
                .collect(),
            )
            .unwrap();
        host.snbt_items.insert(
            r#"{components:{"minecraft:custom_data":{batch:42L}},count:2,id:"minecraft:bowl"}"#
                .into(),
            decoded,
        );
        let entry = read(&host).unwrap().unwrap();
        assert_eq!(entry.view.fluid_outputs, plain.view.fluid_outputs);
        assert_eq!(
            entry.view.results[0].stacks,
            vec![Stack {
                item: bowl,
                count: 2,
                components: "[minecraft:custom_data={batch:42L}]".into()
            }]
        );

        host.fake.registries.item_component(
            "minecraft:bread",
            USE_REMAINDER_COMPONENT,
            Tag::compound([
                ("id", Tag::String("minecraft:bowl".into())),
                ("count", Tag::Int(-1)),
            ]),
        );
        assert!(matches!(
            read(&host),
            Err(RecipeJsonError::InvalidField {
                field: "minecraft:use_remainder",
                ..
            })
        ));
    }

    /// A category's sub-tabs are its recipe type's book categories, in Mekanism's order, with
    /// their primary icons: crushing is building (cracked stone bricks), efficiency (dirty copper
    /// dust) and misc (a prismarine shard, with an emerald beside it).
    #[test]
    fn a_categorys_tabs_are_its_book_categories() {
        let host = host_with(&[
            "minecraft:cracked_stone_bricks",
            "mekanism:dirty_dust_copper",
            "minecraft:prismarine_shard",
        ]);
        let tabs = category_tabs(&host, &table::CRUSHING);
        assert_eq!(
            tabs.iter()
                .map(|tab| tab.book_category.as_str())
                .collect::<Vec<_>>(),
            vec!["building", "efficiency", "misc"]
        );
        for (tab, expected) in tabs.iter().zip([
            "minecraft:cracked_stone_bricks",
            "mekanism:dirty_dust_copper",
            "minecraft:prismarine_shard",
        ]) {
            let stack = tab.icon.as_ref().expect("a registered item icon");
            let key = host
                .item_key(&Identifier::parse(expected).expect("a valid id"))
                .expect("a resolved item");
            assert_eq!(stack.item, key);
            assert_eq!(stack.count, 1);
        }
    }

    /// Vanilla's crafting type is not a Mekanism recipe type, so its page has no sub-tabs and
    /// lists every recipe.
    #[test]
    fn a_vanilla_category_has_no_sub_tabs() {
        let host = host_with(&[]);
        assert!(category_tabs(&host, &table::VANILLA_CRAFTING).is_empty());
        let page = category_page(
            &host,
            &table::VANILLA_CRAFTING,
            "Crafting",
            vec![
                CategoryRecipe {
                    id: "minecraft:stick".into(),
                    book_category: None,
                    view: view("one"),
                },
                CategoryRecipe {
                    id: "minecraft:torch".into(),
                    book_category: None,
                    view: view("two"),
                },
            ],
            0,
        );
        assert_eq!(page.recipe_ids, vec!["minecraft:stick", "minecraft:torch"]);
        assert_eq!(page.page.recipes.len(), 2);
    }

    /// Selecting a sub-tab keeps that category's recipes and the unfiled ones, in order, and the
    /// page remembers which tab it is on.
    #[test]
    fn a_tab_filters_the_recipes_in_order() {
        let host = host_with(&[
            "minecraft:cracked_stone_bricks",
            "mekanism:dirty_dust_copper",
            "minecraft:prismarine_shard",
        ]);
        let entries = || {
            vec![
                CategoryRecipe {
                    id: "mekanism:crushing/stone".into(),
                    book_category: Some("building".into()),
                    view: view("a"),
                },
                CategoryRecipe {
                    id: "mekanism:crushing/ore".into(),
                    book_category: Some("efficiency".into()),
                    view: view("b"),
                },
                CategoryRecipe {
                    id: "mekanism:crushing/unfiled".into(),
                    book_category: None,
                    view: view("c"),
                },
            ]
        };
        let page = category_page(&host, &table::CRUSHING, "Crushing", entries(), 1);
        assert_eq!(page.page.tab, 1);
        assert_eq!(
            page.recipe_ids,
            vec!["mekanism:crushing/ore", "mekanism:crushing/unfiled"]
        );
        // A tab past the end shows the last tab rather than nothing.
        let last = category_page(&host, &table::CRUSHING, "Crushing", entries(), 9);
        assert_eq!(last.page.tab, 2);
        assert_eq!(last.recipe_ids, vec!["mekanism:crushing/unfiled"]);
    }

    /// A lang-named category's title text is its key, so the client localizes it; an item-named
    /// one has no key.
    #[test]
    fn a_lang_named_category_has_a_translation_key() {
        let energy = name_text(&table::ENERGY_CONVERSION).expect("a lang name");
        assert_eq!(
            energy.content,
            mod_api::text::TextContent::Translatable {
                key: "conversion.mekanism.energy".into(),
                fallback: None,
                arguments: Vec::new(),
            }
        );
        assert!(name_text(&table::CRUSHING).is_none());
    }

    /// End-to-end screen-driven proof of:
    /// - Sunrise `#7657` custom resource wells (`Water 2 -> Hydrogen 2 + Oxygen 1` separator
    ///   display order, Energy Conversion FE well, Boiler multi-output chemical order, SPS);
    /// - Sunrise `#7773` stack tab icons (`cracked_stone_bricks`, `dirty_dust_copper`);
    /// - `PanelEvent::{Clicked, Tab, Action, Back, Search, Dropped}` through an actual screen;
    /// - Recipe reload updating categories/pages cleanly and removing hidden/removed pages without
    ///   leaving stale entries.
    #[test]
    fn screen_viewer_session_proves_separator_order_tabs_events_ghost_drop_and_reload() {
        use mekanism_api::chemical::{self, Chemical, ChemicalResource};
        use mekanism_gui::{
            element::{Element, ElementState},
            geometry::Rect,
            screen::ScreenFrame,
            slot::{GuiSlot, SlotType},
        };
        use mod_api::{
            BlockKey, ClientHost, FluidKey, FluidStack, PanelEvent, RecipePage, WellIcon,
            prelude::BlockStatesHost,
        };
        use std::sync::{Arc, Mutex};

        struct PanelHost {
            fake: mod_api::testing::FakeHost,
            item_keys: Vec<ItemKey>,
            block_item: (ItemKey, BlockKey),
            published_items: Vec<Vec<Stack>>,
            published_pages: Vec<Option<RecipePage>>,
            transferred_ids: Vec<(String, bool)>,
        }

        impl mod_api::Host for PanelHost {
            fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
                self.fake.backend()
            }
        }
        mod_api::impl_host_areas!(PanelHost, except(items, keys, block_states, recipes, text));
        impl mod_api::prelude::KeysHost for PanelHost {
            fn item_keys(&self) -> Vec<ItemKey> {
                self.item_keys.clone()
            }
        }
        impl mod_api::prelude::ItemsHost for PanelHost {
            fn item_key(&self, id: &Identifier) -> Option<ItemKey> {
                self.fake.item_key(id)
            }
            fn hover_name(&self, stack: &ItemStack) -> Result<Text, mod_api::TextFormError> {
                Ok(Text::literal(
                    stack.item().id(&self.fake).unwrap_or("unknown").to_owned(),
                ))
            }
        }
        impl BlockStatesHost for PanelHost {
            fn fluid_key(&self, id: &str) -> Option<FluidKey> {
                self.fake.fluid_key(id)
            }
            fn item_block(&self, item: ItemKey) -> Option<BlockKey> {
                (item == self.block_item.0).then_some(self.block_item.1)
            }
        }
        impl mod_api::prelude::RecipesHost for PanelHost {
            fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
                self.fake.recipes_of_type(kind)
            }
            fn recipe_result(
                &self,
                json: &str,
            ) -> Result<Option<ItemStack>, mod_api::RecipeJsonError> {
                self.fake.recipe_result(json)
            }
            fn recipe_fluid_ingredient(
                &self,
                json: &str,
            ) -> Result<Option<mod_api::SizedFluidIngredient>, mod_api::RecipeJsonError>
            {
                self.fake.recipe_fluid_ingredient(json)
            }
        }
        impl mod_api::prelude::TextHost for PanelHost {
            fn text_string(&self, text: &Text) -> String {
                match &text.content {
                    mod_api::text::TextContent::Literal(s) => s.clone(),
                    mod_api::text::TextContent::Translatable { key, .. } => key.clone(),
                    _ => String::new(),
                }
            }
        }
        impl ClientHost for PanelHost {}
        mod_api::impl_client_host_areas!(PanelHost, except(recipes, effects, client_input, config));
        impl mod_api::prelude::RecipesClientHost for PanelHost {
            fn panel_items(&mut self, _mod_id: &str, items: Vec<Stack>) {
                self.published_items.push(items);
            }
            fn panel_recipes(&mut self, _mod_id: &str, page: Option<RecipePage>) {
                self.published_pages.push(page);
            }
            fn transfer_recipe_id(&mut self, recipe: &str, max: bool) {
                self.transferred_ids.push((recipe.to_owned(), max));
            }
        }
        impl mod_api::prelude::EffectsClientHost for PanelHost {
            fn play_local_sound(
                &self,
                _: &mod_api::SoundPlay,
                _: u32,
            ) -> Option<mod_api::SoundRef> {
                None
            }
        }
        impl mod_api::prelude::ClientInputClientHost for PanelHost {
            fn modifiers(&self) -> mod_api::ClientModifiers {
                mod_api::ClientModifiers::default()
            }
        }
        impl mod_api::prelude::ConfigClientHost for PanelHost {
            fn translate(&self, key: &str) -> Option<String> {
                Some(key.to_owned())
            }
        }

        struct ScreenRecipeContext<'a>(&'a mod_api::testing::FakeHost);

        impl RecipeContext for ScreenRecipeContext<'_> {
            fn item_key(&self, id: &str) -> Option<ItemKey> {
                let parsed = Identifier::parse(id).ok()?;
                self.0.item_key(&parsed)
            }
            fn fluid_key(&self, id: &str) -> Option<FluidKey> {
                self.0.fluid_key(id)
            }
            fn item_stack(
                &self,
                value: &mod_api::serde_json::Value,
            ) -> Result<ItemStack, RecipeJsonError> {
                let id = value
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or(RecipeJsonError::MissingField("id"))?;
                let count = value.get("count").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                let key = self
                    .item_key(id)
                    .ok_or_else(|| RecipeJsonError::invalid("id", id))?;
                ItemStack::new(key, count)
                    .ok_or_else(|| RecipeJsonError::invalid("count", "zero count"))
            }
            fn fluid_stack(
                &self,
                value: &mod_api::serde_json::Value,
            ) -> Result<FluidStack, RecipeJsonError> {
                let id = value
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or(RecipeJsonError::MissingField("id"))?;
                let amount = value.get("amount").and_then(|v| v.as_u64()).unwrap_or(1000) as u32;
                let key = self
                    .fluid_key(id)
                    .ok_or_else(|| RecipeJsonError::invalid("id", id))?;
                Ok(FluidStack::new(key, amount))
            }
            fn fluid_ingredient(
                &self,
                value: &mod_api::serde_json::Value,
            ) -> Result<mod_api::SizedFluidIngredient, RecipeJsonError> {
                mod_api::SizedFluidIngredient::from_json(value, &self.0.recipes)
                    .ok_or_else(|| RecipeJsonError::invalid("ingredient", "unresolved fluid"))
            }
            fn item_tag(&self, _name: &str) -> Option<Vec<ItemKey>> {
                None
            }
            fn fluid_tag(&self, name: &str) -> Option<Vec<FluidKey>> {
                (name == "minecraft:water")
                    .then(|| self.0.fluid_key("minecraft:water").into_iter().collect())
            }
        }

        struct ScreenRoot(ElementState);
        impl Element for ScreenRoot {
            fn state(&self) -> &ElementState {
                &self.0
            }
            fn state_mut(&mut self) -> &mut ElementState {
                &mut self.0
            }
        }

        let block_key_cell = Arc::new(std::sync::OnceLock::new());
        struct RegBlock(Arc<std::sync::OnceLock<BlockKey>>);
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for RegBlock {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                let _ = self.0.set(r.block_key("minecraft:stone"));
            }
        }
        mod_api::testing::run_parts(&[mod_api::ModEntry::new(
            "test",
            Box::new(RegBlock(block_key_cell.clone())),
        )])
        .unwrap();
        let stone_block = *block_key_cell.get().unwrap();

        let item_ids = [
            "mekanism:electrolytic_separator",
            "mekanism:crusher",
            "mekanism:basic_energy_cube",
            "mekanism:advanced_energy_cube",
            "mekanism:elite_energy_cube",
            "mekanism:ultimate_energy_cube",
            "minecraft:cracked_stone_bricks",
            "mekanism:dirty_dust_copper",
            "minecraft:prismarine_shard",
            "minecraft:stone",
            "minecraft:cobblestone",
            "minecraft:gravel",
            "minecraft:redstone",
            "minecraft:raw_copper",
        ];
        let make_fake = |include_separator: bool, include_efficiency_crush: bool| {
            let mut fake = host_with(&item_ids);
            fake.registries.resolve_fluids(["minecraft:water"]).unwrap();
            fake.recipes
                .fluid_tag("minecraft:water", ["minecraft:water"]);
            if include_separator {
                fake.recipes.recipe(
                    NAME_SEPARATING,
                    "mekanism:separator/water",
                    r##"{
                        "type":"mekanism:separating",
                        "input":{"amount":2,"ingredient":"#minecraft:water"},
                        "output":{
                            "left":{"amount":2,"id":"mekanism:hydrogen"},
                            "right":{"amount":1,"id":"mekanism:oxygen"}
                        }
                    }"##,
                );
            }
            fake.recipes.recipe(
                NAME_CRUSHING,
                "mekanism:crushing/gravel",
                r##"{
                    "type":"mekanism:crushing",
                    "category":"building",
                    "input":{"count":1,"ingredient":"minecraft:cobblestone"},
                    "output":{"count":1,"id":"minecraft:gravel"}
                }"##,
            );
            if include_efficiency_crush {
                fake.recipes.recipe(
                    NAME_CRUSHING,
                    "mekanism:crushing/copper",
                    r##"{
                        "type":"mekanism:crushing",
                        "category":"efficiency",
                        "input":{"count":1,"ingredient":"minecraft:raw_copper"},
                        "output":{"count":2,"id":"mekanism:dirty_dust_copper"}
                    }"##,
                );
            }
            fake.recipes.recipe(
                NAME_ENERGY_CONVERSION,
                "mekanism:energy_conversion/redstone",
                r##"{
                    "type":"mekanism:energy_conversion",
                    "input":{"count":1,"ingredient":"minecraft:redstone"},
                    "output":10000
                }"##,
            );
            fake
        };

        let chemicals = |resource: &ChemicalResource| -> Option<Box<dyn Chemical>> {
            let tint = match resource.id().as_str() {
                "mekanism:hydrogen" => 0xFFFF_FFFF,
                "mekanism:oxygen" => 0xFF6C_E2FF,
                "mekanism:steam" => 0xFFD8_D8D8,
                "mekanism:sodium" => 0xFFE9_FEF4,
                "mekanism:superheated_sodium" => 0xFFD1_9469,
                _ => return None,
            };
            Some(Box::new(
                chemical::BasicChemical::new(
                    Identifier::parse("mekanism:mek_liquid/liquid").unwrap(),
                    tint,
                    tint,
                    0,
                )
                .unwrap(),
            ))
        };

        let gen1 = make_fake(true, true);
        let item_keys: Vec<ItemKey> = item_ids
            .iter()
            .map(|id| gen1.item_key(&Identifier::parse(id).unwrap()).unwrap())
            .collect();
        let stone_item = gen1
            .item_key(&Identifier::parse("minecraft:stone").unwrap())
            .unwrap();
        let water_key = gen1.fluid_key("minecraft:water").unwrap();
        let mut host = PanelHost {
            fake: gen1,
            item_keys,
            block_item: (stone_item, stone_block),
            published_items: Vec::new(),
            published_pages: Vec::new(),
            transferred_ids: Vec::new(),
        };
        let mut session = ViewerSession::new();
        session.reload(&mut host);

        let frame = ScreenFrame::new(10, 20, 176, 166, 320, 240, 0);
        let mut root = ScreenRoot(ElementState::new(Rect::new(0, 0, 176, 166)));
        let dropped = Arc::new(Mutex::new(Vec::new()));
        let dropped_write = Arc::clone(&dropped);
        root.state_mut().children_mut().push(Box::new(
            GuiSlot::new(SlotType::Normal, 30, 30).on_block_drop(Box::new(move |_, item| {
                dropped_write.lock().unwrap().push(item);
            })),
        ));
        let mut windows = Vec::new();

        // 1. Click `mekanism:electrolytic_separator` -> Water 2 -> Hydrogen 2 + Oxygen 1 in exact order!
        let sep_idx = session
            .items()
            .iter()
            .position(|k| k.id(&host) == Some("mekanism:electrolytic_separator"))
            .unwrap() as u32;
        let ctx_host1 = make_fake(true, true);
        let ctx1 = ScreenRecipeContext(&ctx_host1);
        session.handle_event(
            &mut host,
            &ctx1,
            &chemicals,
            &PanelEvent::Clicked {
                index: sep_idx,
                right: false,
            },
            Some((&mut root, &mut windows, frame)),
        );
        let sep_page = host
            .published_pages
            .last()
            .and_then(Option::as_ref)
            .expect("separator page published");
        assert_eq!(sep_page.recipes.len(), 1);
        let sep_view = &sep_page.recipes[0];
        assert_eq!(sep_view.fluid_inputs, vec![FluidStack::new(water_key, 2)]);
        assert_eq!(sep_view.extra_outputs.len(), 2);
        assert_eq!(sep_view.extra_outputs[0].amount, 2);
        assert_eq!(sep_view.extra_outputs[0].unit, "mB");
        assert!(matches!(
            &sep_view.extra_outputs[0].icon,
            WellIcon::Sprite { name, tint } if name == "mekanism:mek_liquid/liquid" && *tint == 0xFFFF_FFFF
        ));
        assert_eq!(sep_view.extra_outputs[1].amount, 1);
        assert_eq!(sep_view.extra_outputs[1].unit, "mB");
        assert!(matches!(
            &sep_view.extra_outputs[1].icon,
            WellIcon::Sprite { name, tint } if name == "mekanism:mek_liquid/liquid" && *tint == 0xFF6C_E2FF
        ));

        // 2. Click `mekanism:crusher` -> 2 populated `#7773` stack tabs; switch to tab 1, press Action, press Back.
        let crusher_idx = session
            .items()
            .iter()
            .position(|k| k.id(&host) == Some("mekanism:crusher"))
            .unwrap() as u32;
        session.handle_event(
            &mut host,
            &ctx1,
            &chemicals,
            &PanelEvent::Clicked {
                index: crusher_idx,
                right: false,
            },
            Some((&mut root, &mut windows, frame)),
        );
        let crush_tab0 = host
            .published_pages
            .last()
            .and_then(Option::as_ref)
            .expect("crusher page");
        assert_eq!(crush_tab0.tabs.len(), 2);
        assert_eq!(crush_tab0.tab, 0);
        assert_eq!(
            session.shown().unwrap().recipe_ids,
            vec!["mekanism:crushing/gravel"]
        );

        session.handle_event(
            &mut host,
            &ctx1,
            &chemicals,
            &PanelEvent::Tab(1),
            Some((&mut root, &mut windows, frame)),
        );
        assert_eq!(
            session.shown().unwrap().recipe_ids,
            vec!["mekanism:crushing/copper"]
        );

        session.handle_event(
            &mut host,
            &ctx1,
            &chemicals,
            &PanelEvent::Action(0),
            Some((&mut root, &mut windows, frame)),
        );
        assert_eq!(
            host.transferred_ids,
            vec![("mekanism:crushing/copper".to_owned(), false)]
        );

        // 3. Drag `minecraft:stone` via `PanelEvent::Dropped` onto the open screen's GuiSlot at (10+30+4, 20+30+4).
        session.handle_event(
            &mut host,
            &ctx1,
            &chemicals,
            &PanelEvent::Dropped {
                stack: Stack {
                    item: stone_item,
                    count: 1,
                    components: String::new(),
                },
                x: 44.0,
                y: 54.0,
            },
            Some((&mut root, &mut windows, frame)),
        );
        assert_eq!(*dropped.lock().unwrap(), vec![stone_item]);

        // 4. Reload to generation 2 where `separator/water` and `crushing/copper` are removed!
        host.fake = make_fake(false, false);
        session.reload(&mut host);
        assert!(session.shown().is_none());
        assert!(session.groups().is_empty());
        assert_eq!(host.published_pages.last(), Some(&None));

        let ctx_host2 = make_fake(false, false);
        let ctx2 = ScreenRecipeContext(&ctx_host2);
        // Re-browsing separator now yields NO page (hidden/removed cleanly).
        session.handle_event(
            &mut host,
            &ctx2,
            &chemicals,
            &PanelEvent::Clicked {
                index: sep_idx,
                right: false,
            },
            Some((&mut root, &mut windows, frame)),
        );
        assert!(session.shown().is_none());
        assert_eq!(host.published_pages.last(), Some(&None));

        // Re-browsing crusher now shows only the surviving `building` tab (`gravel`), with `efficiency` gone.
        session.handle_event(
            &mut host,
            &ctx2,
            &chemicals,
            &PanelEvent::Clicked {
                index: crusher_idx,
                right: false,
            },
            Some((&mut root, &mut windows, frame)),
        );
        let reloaded_crush = host
            .published_pages
            .last()
            .and_then(Option::as_ref)
            .expect("reloaded crusher page");
        assert_eq!(reloaded_crush.tabs.len(), 1);
        assert_eq!(
            session.shown().unwrap().recipe_ids,
            vec!["mekanism:crushing/gravel"]
        );

        // 5. Verify Boiler multi-output synthetic well order: water fluid + superheated sodium -> steam THEN sodium!
        let boiler_recipes = crate::synthetic::boiler_recipes(
            10,
            0.7,
            &[crate::synthetic::HeatedCoolant {
                chemical: "mekanism:superheated_sodium",
                cooled: "mekanism:sodium",
                thermal_enthalpy: 5.0,
            }],
        );
        let sodium_boiler_view = boiler_recipes[1].view(&[water_key], &chemicals);
        assert_eq!(
            sodium_boiler_view.fluid_inputs,
            vec![FluidStack::new(water_key, 1)]
        );
        assert_eq!(sodium_boiler_view.extra_inputs.len(), 1);
        assert_eq!(sodium_boiler_view.extra_inputs[0].amount, 10);
        assert_eq!(sodium_boiler_view.extra_outputs.len(), 2);
        assert_eq!(sodium_boiler_view.extra_outputs[0].amount, 1);
        assert_eq!(
            sodium_boiler_view.extra_outputs[0].tooltip,
            vec![chemical::translated_name(
                &Identifier::parse("mekanism:steam").unwrap()
            )]
        );
        assert_eq!(sodium_boiler_view.extra_outputs[1].amount, 10);
        assert_eq!(
            sodium_boiler_view.extra_outputs[1].tooltip,
            vec![chemical::translated_name(
                &Identifier::parse("mekanism:sodium").unwrap()
            )]
        );
    }
}
