// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Reset only overrides named by the current generation's config/clearable component-type tag.

use mod_api::{
    CraftingGrid, CraftingRecipeKind, Identifier, ItemKey, ItemStack, LoopContext, LoopSide,
    Registrar, ReloadContext, TagMembers, TagsUpdateCause,
};
use std::collections::HashSet;
use std::sync::{LazyLock, RwLock, RwLockReadGuard};

/// Each logical side publishes a replacement snapshot, including when a reload loses its tags.
#[derive(Default)]
pub(super) struct Sides<T> {
    server: RwLock<T>,
    client: RwLock<T>,
}

impl<T> Sides<T> {
    pub(super) fn publish(&self, cause: TagsUpdateCause, facts: T) {
        let side = if matches!(cause, TagsUpdateCause::ServerDataLoad { .. }) {
            &self.server
        } else {
            &self.client
        };
        *side
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = facts;
    }

    pub(super) fn read(&self, ctx: &dyn LoopContext) -> RwLockReadGuard<'_, T> {
        let side = if matches!(ctx.side(), LoopSide::Server) {
            &self.server
        } else {
            &self.client
        };
        side.read().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// All three upstream serializers use a unit map codec. Hold unfamiliar custom data.
pub(super) fn decode_unit(json: &str) -> Result<(), String> {
    let fields: mod_api::serde_json::Map<String, mod_api::serde_json::Value> =
        mod_api::serde_json::from_str(json).map_err(|e| e.to_string())?;
    if fields.is_empty() {
        Ok(())
    } else {
        Err("unsupported fields in a Mekanism special crafting recipe".into())
    }
}

#[derive(Default)]
struct ClearFacts {
    items: HashSet<ItemKey>,
    clearable: Option<Vec<Identifier>>,
}

static FACTS: LazyLock<Sides<ClearFacts>> = LazyLock::new(Default::default);

pub fn bind(context: &dyn ReloadContext, cause: TagsUpdateCause) {
    let registry = Identifier::parse("minecraft:data_component_type").expect("registry id");
    let tag = Identifier::parse("mekanism:config/clearable").expect("component tag id");
    let members = context.tags().registry_tag(&registry, &tag);
    FACTS.publish(
        cause,
        ClearFacts {
            items: context.item_keys().into_iter().collect(),
            clearable: match members {
                TagMembers::Members(ids) => Some(ids),
                TagMembers::Missing => Some(Vec::new()),
                _ => None,
            },
        },
    );
}

#[derive(Debug, PartialEq, Eq)]
enum ClearRefusal {
    ComponentTagUnavailable,
    UnknownPrototype,
}

impl ClearFacts {
    fn result(&self, grid: CraftingGrid) -> Result<Option<ItemStack>, ClearRefusal> {
        let mut inputs = grid.cells.into_iter().flatten();
        let Some(mut target) = inputs.next() else {
            return Ok(None);
        };
        if inputs.next().is_some() {
            return Ok(None);
        }
        // GAP(B14): never use a baked-in membership list when the authoritative tag is unavailable.
        let ids = self
            .clearable
            .as_ref()
            .ok_or(ClearRefusal::ComponentTagUnavailable)?;
        if !self.items.contains(&target.item()) {
            return Err(ClearRefusal::UnknownPrototype);
        }
        let original = target.clone();
        let prototype = ItemStack::of(target.item());
        for id in ids {
            // Inherit removes both a value override and an explicit removal, including scalar damage.
            // On this same item key it restores exactly the generation's prototype value or absence.
            target.copy_component_from(&prototype, id.as_str());
        }
        if original.same_components(&target) {
            return Ok(None);
        }
        target.set_count(1).expect("one item");
        Ok(Some(target))
    }
}

struct ClearConfiguration;

impl CraftingRecipeKind for ClearConfiguration {
    type Value = ();

    fn decode(&self, json: &str) -> Result<(), String> {
        decode_unit(json)
    }

    fn write(&self, _: &()) -> Result<String, String> {
        Ok("{}".into())
    }

    // Mekanism inherits CustomRecipe.isSpecial for this serializer.
    fn is_special(&self, _: &()) -> bool {
        true
    }

    fn matches(&self, context: &dyn LoopContext, _: &(), grid: CraftingGrid) -> bool {
        matches!(FACTS.read(context).result(grid), Ok(Some(_)))
    }

    fn assemble(&self, context: &dyn LoopContext, _: &(), grid: CraftingGrid) -> Option<ItemStack> {
        // A refused clear is no craft, as `ClearConfigurationRecipe.assemble` returns
        // `ItemStack.EMPTY` when the grid doesn't match. The match stays exhaustive so a new
        // refusal has to be classified here.
        FACTS
            .read(context)
            .result(grid)
            .unwrap_or_else(|refusal| match refusal {
                ClearRefusal::UnknownPrototype | ClearRefusal::ComponentTagUnavailable => None,
            })
    }
}

pub fn register(r: &mut dyn Registrar) {
    r.register_crafting_recipe_serializer("mekanism:clear_configuration", ClearConfiguration);
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::test_support::stone;
    use mod_api::{
        CraftingRemainders, LoadedMods, ModEntry, RegistrationContext, Tag, TagKey,
        testing::run_parts,
    };

    pub(in crate::crafting) struct GridView;
    impl LoopContext for GridView {
        fn side(&self) -> LoopSide {
            LoopSide::Server
        }
        fn is_in_tag(&self, _: ItemKey, _: TagKey<ItemKey>) -> Option<bool> {
            None
        }
        fn items_in_tag(&self, _: TagKey<ItemKey>) -> Option<&[ItemKey]> {
            None
        }
        fn mod_recipe_property_contains(&self, _: &str, _: ItemKey) -> bool {
            false
        }
        fn registry(&self, _: &str) -> Option<&[String]> {
            None
        }
        fn setting(&self, _: &str, _: &str) -> Option<&str> {
            None
        }
        fn mods(&self) -> &LoadedMods {
            unreachable!("no mod inventory read in these recipes")
        }
    }
    impl CraftingRemainders for GridView {
        fn default_remainder(&self, _: u32) -> Option<ItemStack> {
            panic!("bin recipes supply their own per-cell remainders")
        }
    }
    pub(in crate::crafting) fn grid(cells: Vec<Option<ItemStack>>) -> CraftingGrid {
        CraftingGrid::new(cells.len() as u32, 1, cells).unwrap()
    }

    #[test]
    fn registers_three_special_serializers_for_the_vanilla_crafting_grid() {
        struct Recipes;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for Recipes {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                register(r);
                crate::crafting::bin::register(r, |_| 4096);
            }
        }
        let recorded = run_parts(&[ModEntry::new("mekanism", Box::new(Recipes))]).unwrap();
        assert_eq!(
            recorded.recipe_serializers(),
            [
                ("mekanism:bin_extract", "minecraft:crafting"),
                ("mekanism:bin_insert", "minecraft:crafting"),
                ("mekanism:clear_configuration", "minecraft:crafting"),
            ]
        );
    }

    #[test]
    fn clear_restores_only_tagged_edits_and_refuses_an_unpublished_generation() {
        // ClearConfigurationRecipe.java:24–85: test the patch's keys, including removals.
        let mut target = stone(7);
        target
            .apply_components(
                &[
                    ("mekanism:edit_mode".into(), Tag::Int(2)),
                    (
                        "!mekanism:side_config".into(),
                        Tag::Compound(mod_api::Compound::new()),
                    ),
                    ("addon:keep".into(), Tag::Long(123)),
                ]
                .into(),
            )
            .unwrap();
        target.set_damage(3);
        let mut expected = stone(1);
        expected
            .apply_components(&[("addon:keep".into(), Tag::Long(123))].into())
            .unwrap();
        let single = grid(vec![None, Some(target.clone())]);
        let side = TagsUpdateCause::ServerDataLoad { reload: true };
        FACTS.publish(
            side,
            ClearFacts {
                items: [target.item()].into(),
                clearable: Some(
                    [
                        "mekanism:edit_mode",
                        "mekanism:side_config",
                        "minecraft:damage",
                    ]
                    .map(|s| Identifier::parse(s).unwrap())
                    .into(),
                ),
            },
        );
        let recipe = ClearConfiguration;
        recipe.decode("{}").unwrap();
        assert!(recipe.is_special(&()));
        assert_eq!(recipe.write(&()).unwrap(), "{}");
        assert!(recipe.matches(&GridView, &(), single.clone()));
        assert_eq!(
            recipe.assemble(&GridView, &(), single.clone()),
            Some(expected.clone())
        );
        assert!(!recipe.matches(&GridView, &(), grid(vec![Some(expected)])));
        let two = grid(vec![Some(target.clone()), Some(target.clone())]);
        assert!(!recipe.matches(&GridView, &(), two.clone()));
        assert_eq!(recipe.assemble(&GridView, &(), two), None);

        FACTS.publish(side, ClearFacts::default());
        assert_eq!(
            FACTS.read(&GridView).result(single.clone()),
            Err(ClearRefusal::ComponentTagUnavailable)
        );
        assert!(!recipe.matches(&GridView, &(), single.clone()));
        assert_eq!(recipe.assemble(&GridView, &(), single.clone()), None);
        assert_eq!(single.cells[1], Some(target));
    }
}
