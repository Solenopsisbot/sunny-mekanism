// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Engine-hosted books for machines whose ingredients and results fit vanilla item slots.

use mekanism_recipes::{
    HostContext, RecipeContext, basic::*, book::BookCategory, display::SlotDisplay,
    ingredient::InputIngredient, mekanism_recipe::MekanismRecipe, sawmill::SawmillRecipe,
    single_input::SingleInputRecipe, two_input::TwoInputMekRecipe, types,
};
use mod_api::{
    Host, ItemStack, PlacementInfo, Recipe, RecipeBookCategory, RecipeBookDisplayEntry,
    RecipeBookLayout, RecipeBookTypeKey, Registrar,
};

// IRecipeLookupHandler.getRecipeBookType delegates to the machine's recipe type.
//
// GAP(B11, #7566): only machines whose inputs and results fit vanilla `RecipeSlotDisplay` register
// an engine-hosted recipe book; chemical, fluid, and energy families stay out rather than
// substituting generic item boxes (they render full resource wells in `mekanism-recipe-viewer` via
// `#7657`). `mekanism:energized_smelter` also stays out of mod-hosted books because it reads
// vanilla `minecraft:smelting` (zero `mekanism:smelting` datapack files exist on disk, while
// Sunrise's `ModBookIndex::build` rejects both `minecraft:` mod book types and recipe types absent
// from `recipes().by_type`, `mod_index.rs:71,87` & `native_book_displays.rs:77`). Each book also
// binds strictly one canonical target menu (the base machine, not its factory variants) because
// Sunrise's recipe-book index enforces one target menu per book and refuses duplicate recipe IDs
// (`mod_index.rs:140,169`).
const BOOKS: &[(&str, &str)] = &[
    ("mekanism:crusher", types::NAME_CRUSHING),
    ("mekanism:enrichment_chamber", types::NAME_ENRICHING),
    ("mekanism:combiner", types::NAME_COMBINING),
    ("mekanism:precision_sawmill", types::NAME_SAWING),
];

/// The canonical `(menu_id, recipe_type_id)` pairs hosted in Sunrise's vanilla recipe book.
pub const fn hosted_books() -> &'static [(&'static str, &'static str)] {
    BOOKS
}

/// Declare the book identity and its owning container during mod registration.
pub fn register(registrar: &mut dyn Registrar) -> Result<(), String> {
    for &(menu, kind) in BOOKS {
        let book = registrar.recipe_book_type(kind)?;
        registrar.menu_recipe_book(menu, &book, kind, RecipeBookLayout::Mod)?;
    }
    Ok(())
}

/// Rebuild the categories from the active host's recipe generation.
pub fn categories(host: &dyn Host, out: &mut Vec<RecipeBookCategory>) {
    let context = HostContext::new(host);
    for &(menu, kind) in BOOKS {
        let Some((book, _, _)) = RecipeBookLayout::registered(menu) else {
            continue;
        };
        append_categories(host, &context, menu, kind, book, out);
    }
}

fn append_categories(
    host: &dyn Host,
    context: &dyn RecipeContext,
    menu: &str,
    kind: &str,
    book: RecipeBookTypeKey,
    out: &mut Vec<RecipeBookCategory>,
) {
    // Sunrise's `ModBookIndex::build` checks `recipes().by_type.contains_key(kind)` atomically
    // (`native_book_displays.rs:77`). Skip types with zero loaded datapack recipes (such as
    // `mekanism:smelting`, whose Energized Smelter reads vanilla `minecraft:smelting`) so an empty
    // type never rejects all Mekanism recipe books.
    let recipes = host.recipes_of_type(kind);
    if recipes.is_empty() {
        return;
    }
    let mut tabs = Vec::new();
    for tab in BookCategory::all_for(kind).expect("machine book has categories") {
        let icon = |icon: mekanism_recipes::book::BookIcon| {
            host.item_key(&mod_api::Identifier::parse_namespaced(icon.item_id()?)?)
                .map(ItemStack::of)
        };
        let Some(primary) = icon(tab.primary_icon()) else {
            log::warn!("missing tab icon for {}", tab.book_category_id());
            continue;
        };
        tabs.push((
            tab.name(),
            RecipeBookCategory {
                id: tab.book_category_id(),
                recipe_type: kind.to_owned(),
                icon: primary,
                secondary_icon: tab.secondary_icon().and_then(icon),
                target_menu: menu.to_owned(),
                book: book.clone(),
                search_group: format!("{kind}_search"),
                displays: Vec::new(),
            },
        ));
    }
    let mut seen_recipes = std::collections::HashSet::new();
    for file in recipes.iter() {
        // GAP(B11): Sunrise's display index refuses duplicate recipe IDs (`mod_index.rs:169`).
        if !seen_recipes.insert(file.id.as_str()) {
            log::warn!("refusing duplicate recipe id {} in {menu} book", file.id);
            continue;
        }
        match entry(host, context, menu, file) {
            Ok((name, entry)) => {
                if let Some((_, tab)) = tabs.iter_mut().find(|(n, _)| *n == name) {
                    tab.displays.push(entry);
                } else {
                    log::warn!("recipe {} has unavailable {kind} tab {name}", file.id);
                }
            }
            Err(error) => log::warn!("cannot add recipe {} to {menu}: {error}", file.id),
        }
    }
    out.extend(tabs.into_iter().map(|(_, tab)| tab));
}

fn entry(
    host: &dyn Host,
    context: &dyn RecipeContext,
    menu: &str,
    file: &Recipe,
) -> Result<(String, RecipeBookDisplayEntry), Box<dyn std::error::Error>> {
    macro_rules! single {
        ($ty:ty) => {{
            let r = <$ty>::from_json(context, &file.json)?;
            (
                r.category().to_owned(),
                vec![r.input().display()],
                r.output_raw().into(),
            )
        }};
    }
    let (category, inputs, result): (_, _, SlotDisplay) = match file.kind.as_str() {
        types::NAME_ENRICHING => single!(BasicEnrichingRecipe),
        types::NAME_CRUSHING => single!(BasicCrushingRecipe),
        types::NAME_SMELTING => single!(BasicSmeltingRecipe),
        types::NAME_COMBINING => {
            let r = BasicCombinerRecipe::from_json(context, &file.json)?;
            (
                r.category().to_owned(),
                vec![r.input_a().display(), r.input_b().display()],
                r.output_raw().into(),
            )
        }
        types::NAME_SAWING => {
            let r = BasicSawmillRecipe::from_json(context, &file.json)?;
            let mut outputs: Vec<SlotDisplay> = r
                .main_output_raw()
                .into_iter()
                .map(SlotDisplay::from)
                .collect();
            if let Some(secondary) = r.secondary_output_raw() {
                let chance = SlotDisplay::chance(secondary.into(), r.secondary_chance());
                if chance != SlotDisplay::Empty {
                    outputs.push(chance);
                }
            }
            let result = match outputs.as_slice() {
                [] => SlotDisplay::Empty,
                [one] => one.clone(),
                _ => SlotDisplay::Composite(outputs),
            };
            (r.category().to_owned(), vec![r.input().display()], result)
        }
        _ => return Err(format!("unsupported recipe type {}", file.kind).into()),
    };
    let station = SlotDisplay::Item(context.item_key(menu).ok_or("missing workstation item")?);
    let display = SlotDisplay::book_display(&inputs, &result, &station)
        .ok_or("unrepresentable book display")?;
    // Java strips the SizedIngredient for placement; the picture retains its count.
    let fields: &[&str] = if file.kind == types::NAME_COMBINING {
        &["main_input", "extra_input"]
    } else {
        &["input"]
    };
    let mut cells = Vec::with_capacity(fields.len());
    for field in fields {
        let value = file.json[*field]
            .get("ingredient")
            .ok_or("missing placement ingredient")?;
        let ingredient = host
            .recipe_ingredient(&value.to_string())
            .map_err(|e| format!("invalid placement ingredient: {e:?}"))?
            .ok_or("unresolved placement ingredient")?;
        cells.push(Some(ingredient));
    }
    Ok((
        category,
        RecipeBookDisplayEntry {
            recipe: file.id.clone(),
            displays: vec![display],
            placement: Some(PlacementInfo { cells, shape: None }),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::{ItemsHost, RecipesHost};

    mod_api::__install_engine_test_platform!();

    struct MachineBooks;
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for MachineBooks {
        fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
            register(r).expect("register machine books");
        }
    }

    #[test]
    fn the_open_menu_hosts_only_its_own_recipe_book() {
        // GuiMekanismTile.java:55–58, 75–76 and TileEntityEnrichmentChamber.java:25–26.
        let mods: mod_api::Mods =
            vec![mod_api::ModEntry::new("mekanism", Box::new(MachineBooks))].into();
        mod_api::testing::with_mods(mods.clone(), || {
            mod_api::testing::engine_platform::install_parts_fixture(&mods).expect("install books");
            for (menu, expected) in [
                ("mekanism:enrichment_chamber", Some("mekanism:enriching")),
                ("mekanism:crusher", Some("mekanism:crushing")),
                ("mekanism:combiner", Some("mekanism:combining")),
                ("mekanism:precision_sawmill", Some("mekanism:sawing")),
                // GAP(B11): energized smelter reads vanilla `minecraft:smelting` (no `mekanism:smelting`
                // datapack files on disk; Sunrise refuses empty/minecraft mod book types), factories
                // cannot share the machine's book id, and non-item machines (e.g. electrolytic_separator)
                // have no vanilla book slots (`#7566`).
                ("mekanism:energized_smelter", None),
                ("mekanism:basic_enriching_factory", None),
                ("mekanism:electrolytic_separator", None),
                ("mekanism:digital_miner_config", None),
            ] {
                let mut layout = mod_api::MenuScreenLayout {
                    width: 176.0,
                    ..Default::default()
                };
                mekanism_screens::tile::mount_recipe_book(menu, &mut layout);
                assert_eq!(layout.recipe_book.as_ref().map(|b| b.as_str()), expected);
                assert_eq!(
                    layout.recipe_book_toggle.map(|a| (a.x, a.y)),
                    expected.map(|_| (176.0, 62.0))
                );
            }
        });
    }

    /// Minimal `Host` wrapper around `FakeHost` supplying `RecipesHost::recipe_result` (which
    /// `FakeHost` leaves unimplemented).
    struct CatalogHost(mod_api::testing::FakeHost);

    impl mod_api::Host for CatalogHost {}
    mod_api::impl_host_areas!(CatalogHost, except(items, keys, block_states, recipes));
    mod_api::impl_backend_areas!(CatalogHost, except(keys));
    impl mod_api::prelude::KeysHost for CatalogHost {
        fn item_keys(&self) -> Vec<mod_api::ItemKey> {
            self.0.item_keys()
        }
    }
    impl mod_api::prelude::KeysBackend for CatalogHost {
        fn item_key_id(&self, key: mod_api::ItemKey) -> Option<&str> {
            key.id(&self.0)
        }
    }
    impl mod_api::prelude::ItemsHost for CatalogHost {
        fn item_key(&self, id: &mod_api::Identifier) -> Option<mod_api::ItemKey> {
            self.0.item_key(id)
        }
    }
    impl mod_api::prelude::BlockStatesHost for CatalogHost {
        fn fluid_key(&self, id: &str) -> Option<mod_api::FluidKey> {
            self.0.fluid_key(id)
        }
    }
    impl RecipesHost for CatalogHost {
        fn recipes_of_type(&self, kind: &str) -> std::sync::Arc<[Recipe]> {
            self.0.recipes_of_type(kind)
        }
        fn recipe_ingredient(
            &self,
            json: &str,
        ) -> Result<Option<mod_api::Ingredient>, mod_api::RecipeJsonError> {
            self.0.recipe_ingredient(json)
        }
        fn recipe_result(&self, json: &str) -> Result<Option<ItemStack>, mod_api::RecipeJsonError> {
            let value: mod_api::serde_json::Value = mod_api::serde_json::from_str(json)
                .map_err(|_| mod_api::RecipeJsonError::InvalidJson)?;
            let id = value
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or(mod_api::RecipeJsonError::InvalidJson)?;
            let count = value.get("count").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
            let parsed = mod_api::Identifier::parse(id)
                .map_err(|_| mod_api::RecipeJsonError::InvalidJson)?;
            let Some(key) = self.0.item_key(&parsed) else {
                return Ok(None);
            };
            Ok(ItemStack::new(key, count))
        }
    }

    #[test]
    fn categories_reload_cleanly_refuse_duplicates_and_enforce_b11_boundary() {
        let mods: mod_api::Mods =
            vec![mod_api::ModEntry::new("mekanism", Box::new(MachineBooks))].into();
        mod_api::testing::with_mods(mods.clone(), || {
            mod_api::testing::engine_platform::install_parts_fixture(&mods).expect("install books");

            let resolve_items = |host: &mut mod_api::testing::FakeHost| {
                let ids = [
                    "mekanism:crusher",
                    "mekanism:enrichment_chamber",
                    "mekanism:energized_smelter",
                    "mekanism:combiner",
                    "mekanism:precision_sawmill",
                    "minecraft:cracked_stone_bricks",
                    "mekanism:dirty_dust_copper",
                    "minecraft:prismarine_shard",
                    "mekanism:dust_emerald",
                    "minecraft:polished_blackstone_bricks",
                    "mekanism:enriched_diamond",
                    "mekanism:dust_iron",
                    "minecraft:magenta_dye",
                    "minecraft:flint",
                    "mekanism:hdpe_sheet",
                    "minecraft:porkchop",
                    "minecraft:stone",
                    "minecraft:lava_bucket",
                    "minecraft:emerald",
                    "minecraft:gold_ore",
                    "minecraft:purple_dye",
                    "minecraft:glow_ink_sac",
                    "minecraft:oak_planks",
                    "minecraft:stick",
                    "minecraft:clay",
                    "minecraft:clay_ball",
                    "minecraft:cobblestone",
                    "minecraft:gravel",
                ]
                .into_iter()
                .map(|id| mod_api::Identifier::parse(id).unwrap())
                .collect::<Vec<_>>();
                host.registries.resolve_items(ids).unwrap();
            };

            // Generation 1: enriching clay_ball (duplicated once to test duplicate refusal) +
            // crushing stone -> gravel + unsupported chemical separating recipe.
            let mut fake1 = mod_api::testing::FakeHost::new();
            resolve_items(&mut fake1);
            let clay_json = r##"{
                "type": "mekanism:enriching",
                "category": "misc",
                "input": { "count": 1, "ingredient": "minecraft:clay" },
                "output": { "count": 4, "id": "minecraft:clay_ball" }
            }"##;
            let gravel_json = r##"{
                "type": "mekanism:crushing",
                "category": "building",
                "input": { "count": 1, "ingredient": "minecraft:cobblestone" },
                "output": { "count": 1, "id": "minecraft:gravel" }
            }"##;
            fake1
                .recipes
                .recipe(
                    types::NAME_ENRICHING,
                    "mekanism:enriching/clay_ball",
                    clay_json,
                )
                .recipe(
                    types::NAME_ENRICHING,
                    "mekanism:enriching/clay_ball",
                    clay_json,
                )
                .recipe(
                    types::NAME_CRUSHING,
                    "mekanism:crushing/gravel",
                    gravel_json,
                );
            let gen1 = CatalogHost(fake1);

            let mut out1 = Vec::new();
            categories(&gen1, &mut out1);
            let enrich_misc = out1
                .iter()
                .find(|cat| cat.id == "mekanism:enriching_misc")
                .expect("enriching_misc tab");
            // #7773 stack tab icons: primary flint + secondary hdpe_sheet.
            assert!(enrich_misc.secondary_icon.is_some());
            assert_eq!(enrich_misc.target_menu, "mekanism:enrichment_chamber");
            // Duplicate recipe ID was refused so only one entry appears.
            assert_eq!(enrich_misc.displays.len(), 1);
            assert_eq!(
                enrich_misc.displays[0].recipe,
                "mekanism:enriching/clay_ball"
            );
            assert!(enrich_misc.displays[0].placement.is_some());

            let crush_building = out1
                .iter()
                .find(|cat| cat.id == "mekanism:crushing_building")
                .expect("crushing_building tab");
            assert_eq!(crush_building.displays.len(), 1);

            // Generation 2 (reload): crushing/gravel removed -> disappears with no stale entries.
            let mut fake2 = mod_api::testing::FakeHost::new();
            resolve_items(&mut fake2);
            fake2.recipes.recipe(
                types::NAME_ENRICHING,
                "mekanism:enriching/clay_ball",
                clay_json,
            );
            let mut gen2 = CatalogHost(fake2);
            let mut out2 = Vec::new();
            categories(&gen2, &mut out2);
            // Crushing now has zero recipes in `recipes_of_type`, so its tabs are omitted rather
            // than emitting an empty recipe type Sunrise's `ModBookIndex` refuses.
            assert!(
                out2.iter()
                    .all(|cat| cat.id != "mekanism:crushing_building"),
                "empty recipe type should not emit tabs"
            );
            assert!(
                out2.iter()
                    .any(|cat| cat.id == "mekanism:enriching_misc" && cat.displays.len() == 1),
                "remaining recipe type stays populated after reload"
            );

            // GAP(B11, #7566): non-item recipe types are refused by `entry` and absent from `BOOKS`.
            for non_item_kind in [
                types::NAME_SEPARATING,
                types::NAME_OXIDIZING,
                types::NAME_ENERGY_CONVERSION,
                types::NAME_CHEMICAL_INFUSING,
                types::NAME_METALLURGIC_INFUSING,
                types::NAME_DISSOLUTION,
                types::NAME_EVAPORATING,
                types::NAME_LIQUIFICATION,
                types::NAME_NUCLEOSYNTHESIZING,
                types::NAME_PAINTING,
                types::NAME_PURIFYING,
            ] {
                assert!(
                    hosted_books()
                        .iter()
                        .all(|(_, kind)| *kind != non_item_kind),
                    "{non_item_kind} must not be hosted in vanilla item-only books (B11)"
                );
                let recipe_id = format!("mekanism:test/{non_item_kind}");
                gen2.0.recipes.recipe(non_item_kind, &recipe_id, "{}");
                let fake_recipe = &gen2.recipes_of_type(non_item_kind)[0];
                let ctx = HostContext::new(&gen2);
                assert!(entry(&gen2, &ctx, "mekanism:enrichment_chamber", fake_recipe).is_err());
            }
        });
    }
}
