// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The paxel's crafting recipe (`mekanism.tools.common.recipe.PaxelRecipe`, serializer
//! `mekanismtools:paxel`).
//!
//! The recipe is vanilla shaped – the carried data's
//! `data/mekanismtools/recipe/<material>/tools/paxel.json` is an axe, a pickaxe and a shovel over
//! two rods – and all it changes is the result's durability: an axe, pickaxe and shovel that are
//! all new give a new paxel, and worn ones give a paxel worn by the same *fraction*,
//! `maxDurability * (totalRemaining / totalMaxDurability)`. A set so worn that the fraction is
//! less than one point of durability crafts nothing.

use crate::items::NAMESPACE;
use mod_api::{
    Compound, CraftingGrid, CraftingRecipeKind, Identifier, ItemIdLookup, ItemKey, ItemStack,
    JavaString, LoopContext, LoopSide, ReloadContext, Tag, TagKey, TagsUpdateCause,
    serde_json::{self, Value},
};
use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

#[derive(Default)]
struct RecipeFacts {
    durability: HashMap<ItemKey, Durability>,
    tags: HashMap<String, TagKey<ItemKey>>,
}

#[derive(Clone, Copy, Default)]
struct Durability {
    max: Option<u32>,
    damage: Option<u32>,
    unbreakable: bool,
}

static SERVER: LazyLock<RwLock<RecipeFacts>> = LazyLock::new(Default::default);
static CLIENT: LazyLock<RwLock<RecipeFacts>> = LazyLock::new(Default::default);

/// Rebind the side's item prototypes and tag names together after data publication.
/// Membership itself is read from the crafting loop that owns the grid.
pub fn bind_defaults(context: &dyn ReloadContext, cause: TagsUpdateCause) {
    let mut facts = RecipeFacts::default();
    for key in context.item_keys() {
        let max = context.max_damage(key).filter(|n| *n > 0);
        let damage = match context.item_default_component(key, "minecraft:damage") {
            Some(Tag::Int(n)) if n >= 0 => Some(n as u32),
            _ => None,
        };
        let unbreakable = context
            .item_default_component(key, "minecraft:unbreakable")
            .is_some();
        if max.is_some() || damage.is_some() || unbreakable {
            facts.durability.insert(
                key,
                Durability {
                    max,
                    damage,
                    unbreakable,
                },
            );
        }
    }
    let tags = context.tags();
    let Some(names) = tags.item_tag_names() else {
        log::error!("cannot rebuild paxel recipe facts without item tag names");
        return;
    };
    for id in names {
        if let Some(key) = tags.key(&id) {
            facts.tags.insert(id.to_string(), key.typed());
        }
    }
    let table = if matches!(cause, TagsUpdateCause::ServerDataLoad { .. }) {
        &SERVER
    } else {
        &CLIENT
    };
    *table.write().unwrap_or_else(|e| e.into_inner()) = facts;
}

impl RecipeFacts {
    fn durability(&self, stack: &ItemStack) -> Durability {
        let mut fact = self
            .durability
            .get(&stack.item())
            .copied()
            .unwrap_or_default();
        fact.damage = stack.damage_component().or(fact.damage);
        if let Some(patch) = stack.components().map(|c| c.as_nbt()) {
            if patch.contains_key(&JavaString::from("!minecraft:max_damage")) {
                fact.max = None;
            } else if let Some(Tag::Int(n)) = patch.get(&JavaString::from("minecraft:max_damage")) {
                fact.max = (*n > 0).then_some(*n as u32);
            }
            if patch.contains_key(&JavaString::from("!minecraft:damage")) {
                fact.damage = None;
            }
            if patch.contains_key(&JavaString::from("!minecraft:unbreakable")) {
                fact.unbreakable = false;
            } else if patch.contains_key(&JavaString::from("minecraft:unbreakable")) {
                fact.unbreakable = true;
            }
        }
        fact
    }
}

/// The serializer id the recipe files name (`ToolsRecipeSerializers.PAXEL`).
pub const SERIALIZER: &str = "mekanismtools:paxel";

/// What the recipe's `assemble` answers (`PaxelRecipe.assemble`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaxelCraft {
    /// The crafted stack is unchanged: the paxel is not damageable, is already damaged, or every
    /// input is at full durability.
    Unchanged,
    /// The inputs are worn enough that the paxel would have less than one point of durability, so
    /// the recipe does not match (`ItemStack.EMPTY`).
    Empty,
    /// The paxel is worn by this much.
    Damaged {
        /// The result's `minecraft:damage`.
        damage: u32,
    },
}

/// The paxel recipe (`PaxelRecipe`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaxelRecipe;

impl PaxelRecipe {
    /// `ToolsRecipeSerializers.PAXEL`'s id.
    pub const fn serializer() -> &'static str {
        SERIALIZER
    }

    /// The result's id for `material`'s paxel (`mekanismtools:paxel` recipes solve to
    /// `<material>_paxel`).
    pub fn result_id(prefix: &str) -> String {
        format!("{NAMESPACE}:{prefix}_paxel")
    }

    /// `PaxelRecipe.assemble`'s durability arithmetic.
    ///
    /// `max_damage` is the result's `minecraft:max_damage` (`None` when the result is not
    /// damageable), `already_damaged` is `toReturn.isDamaged()`, and `inputs` are the grid's
    /// damageable stacks as `(max_damage, damage)`.
    pub fn assemble(
        max_damage: Option<u32>,
        already_damaged: bool,
        inputs: &[(u32, u32)],
    ) -> PaxelCraft {
        let Some(max_damage) = max_damage else {
            return PaxelCraft::Unchanged;
        };
        if already_damaged {
            return PaxelCraft::Unchanged;
        }
        scale(max_damage, inputs.iter().copied())
    }
}

fn scale(max_damage: u32, inputs: impl Iterator<Item = (u32, u32)>) -> PaxelCraft {
    // Every damageable input contributes its remaining and its maximum durability; a stack
    // with the unbreakable component still counts (Java asks `stack.getItem().isDamageable`).
    let mut total_remaining: u64 = 0;
    let mut total_max: u64 = 0;
    for (max, damage) in inputs {
        total_remaining += u64::from(max.saturating_sub(damage));
        total_max += u64::from(max);
    }
    if total_remaining == total_max {
        return PaxelCraft::Unchanged;
    }
    let target = (f64::from(max_damage) * (total_remaining as f64 / total_max as f64)) as u32;
    if target == 0 {
        PaxelCraft::Empty
    } else if target < max_damage {
        PaxelCraft::Damaged {
            damage: max_damage - target,
        }
    } else {
        PaxelCraft::Unchanged
    }
}

/// Decoded shaped pattern and configured result, plus the original payload for client sync.
pub struct ShapedPaxel {
    json: String,
    pattern: Vec<Vec<char>>,
    ingredients: HashMap<char, Vec<IngredientMember>>,
    result: Compound,
}

enum IngredientMember {
    Item(Identifier),
    Tag(Identifier),
}

impl ShapedPaxel {
    fn fits(&self, facts: &RecipeFacts, context: &dyn LoopContext, grid: &CraftingGrid) -> bool {
        let width = grid.width as usize;
        let height = grid.height as usize;
        let w = self.pattern[0].len();
        let h = self.pattern.len();
        if width < w || height < h {
            return false;
        }
        (0..=height - h).any(|top| {
            (0..=width - w).any(|left| {
                [false, true].into_iter().any(|mirror| {
                    grid.cells.iter().enumerate().all(|(i, stack)| {
                        let (x, y) = (i % width, i / width);
                        let symbol = if (left..left + w).contains(&x) && (top..top + h).contains(&y)
                        {
                            let dx = x - left;
                            self.pattern[y - top][if mirror { w - 1 - dx } else { dx }]
                        } else {
                            ' '
                        };
                        match (self.ingredients.get(&symbol), stack) {
                            (None, None) => true,
                            (Some(members), Some(stack)) => {
                                members.iter().any(|member| match member {
                                    IngredientMember::Item(id) => {
                                        context.item_id_of(stack.item()) == Some(id.as_str())
                                    }
                                    IngredientMember::Tag(id) => {
                                        facts.tags.get(id.as_str()).is_some_and(|tag| {
                                            context.is_in_tag(stack.item(), *tag) == Some(true)
                                        })
                                    }
                                })
                            }
                            _ => false,
                        }
                    })
                })
            })
        })
    }

    fn craft(
        &self,
        facts: &RecipeFacts,
        context: &dyn LoopContext,
        grid: &CraftingGrid,
    ) -> Option<ItemStack> {
        let mut output = ItemStack::from_nbt(context, &self.result)?;
        let out = facts.durability(&output);
        if out.unbreakable || out.damage != Some(0) || out.max.is_none() {
            return Some(output);
        }
        let inputs = grid.cells.iter().flatten().filter_map(|stack| {
            let fact = facts.durability(stack);
            Some((fact.max?, fact.damage?))
        });
        match scale(out.max?, inputs) {
            PaxelCraft::Empty => return None,
            PaxelCraft::Damaged { damage } => output.set_damage(damage),
            PaxelCraft::Unchanged => {}
        }
        Some(output)
    }
}

impl CraftingRecipeKind for PaxelRecipe {
    type Value = ShapedPaxel;

    fn decode(&self, json: &str) -> Result<ShapedPaxel, String> {
        let payload: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let rows = payload["pattern"]
            .as_array()
            .ok_or("missing shaped pattern")?;
        let mut pattern: Vec<Vec<char>> = rows
            .iter()
            .map(|r| {
                r.as_str()
                    .map(|s| s.chars().collect())
                    .ok_or("invalid pattern row")
            })
            .collect::<Result<_, _>>()?;
        if !(1..=3).contains(&pattern.len())
            || !(1..=3).contains(&pattern[0].len())
            || pattern.iter().any(|r| r.len() != pattern[0].len())
        {
            return Err("invalid shaped dimensions".into());
        }
        let occupied = |r: &Vec<char>| r.iter().any(|c| *c != ' ');
        let top = pattern
            .iter()
            .position(occupied)
            .ok_or("empty shaped pattern")?;
        let bottom = pattern.iter().rposition(occupied).unwrap_or(top);
        pattern = pattern.drain(top..=bottom).collect();
        let left = pattern
            .iter()
            .filter_map(|r| r.iter().position(|c| *c != ' '))
            .min()
            .unwrap();
        let right = pattern
            .iter()
            .filter_map(|r| r.iter().rposition(|c| *c != ' '))
            .max()
            .unwrap();
        for row in &mut pattern {
            *row = row.drain(left..=right).collect();
        }
        let mut ingredients = HashMap::new();
        for (key, value) in payload["key"].as_object().ok_or("missing pattern key")? {
            let mut chars = key.chars();
            let symbol = chars.next().ok_or("empty key")?;
            if symbol == ' '
                || chars.next().is_some()
                || !pattern.iter().flatten().any(|c| *c == symbol)
            {
                return Err("invalid or unused pattern key".into());
            }
            let entries = value
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(std::slice::from_ref(value));
            let mut members = Vec::new();
            for entry in entries {
                let name = entry.as_str().ok_or("expected item id or item tag")?;
                let member = if let Some(tag) = name.strip_prefix('#') {
                    IngredientMember::Tag(Identifier::parse(tag).map_err(|e| e.to_string())?)
                } else {
                    IngredientMember::Item(Identifier::parse(name).map_err(|e| e.to_string())?)
                };
                members.push(member);
            }
            if members.is_empty() {
                return Err("empty ingredient".into());
            }
            ingredients.insert(symbol, members);
        }
        if pattern
            .iter()
            .flatten()
            .any(|c| *c != ' ' && !ingredients.contains_key(c))
        {
            return Err("undefined pattern symbol".into());
        }
        let result = &payload["result"];
        Identifier::parse(result["id"].as_str().ok_or("missing result item")?)
            .map_err(|e| e.to_string())?;
        if result
            .get("count")
            .is_some_and(|v| !v.as_u64().is_some_and(|n| (1..=99).contains(&n)))
            || result.get("components").is_some_and(|v| !v.is_object())
        {
            return Err("invalid result stack".into());
        }
        let Tag::Compound(result) = mekanism_components::json_to_nbt(result) else {
            return Err("invalid result stack".into());
        };
        Ok(ShapedPaxel {
            json: json.to_owned(),
            pattern,
            ingredients,
            result,
        })
    }

    fn write(&self, value: &ShapedPaxel) -> Result<String, String> {
        Ok(value.json.clone())
    }

    fn matches(&self, context: &dyn LoopContext, value: &ShapedPaxel, grid: CraftingGrid) -> bool {
        let facts = side_facts(context);
        value.fits(&facts, context, &grid) && value.craft(&facts, context, &grid).is_some()
    }

    fn assemble(
        &self,
        context: &dyn LoopContext,
        value: &ShapedPaxel,
        grid: CraftingGrid,
    ) -> Option<ItemStack> {
        value.craft(&side_facts(context), context, &grid)
    }
}

fn side_facts(context: &dyn LoopContext) -> std::sync::RwLockReadGuard<'static, RecipeFacts> {
    let table = if matches!(context.side(), LoopSide::Server) {
        &SERVER
    } else {
        &CLIENT
    };
    table.read().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaped_recipe_matches_the_grid_and_only_crafts_a_usable_result() {
        use mod_api::{LoadedMods, testing::FakeHost};
        struct GridContext {
            rods: [ItemKey; 1],
        }
        impl LoopContext for GridContext {
            fn items_in_tag(&self, tag: TagKey<ItemKey>) -> Option<&[ItemKey]> {
                (tag == mod_api::tags::c::items::RODS_WOODEN).then_some(&self.rods)
            }
            fn is_in_tag(&self, item: ItemKey, tag: TagKey<ItemKey>) -> Option<bool> {
                self.items_in_tag(tag).map(|items| items.contains(&item))
            }
            fn side(&self) -> LoopSide {
                LoopSide::Server
            }
            fn registry(&self, _: &str) -> Option<&[String]> {
                None
            }
            fn setting(&self, _: &str, _: &str) -> Option<&str> {
                None
            }
            fn mod_recipe_property_contains(&self, _: &str, _: ItemKey) -> bool {
                false
            }
            fn mods(&self) -> &LoadedMods {
                unreachable!("the recipe does not inspect loaded mods")
            }
        }
        // Generated iron_paxel.json and WrappedShapedRecipe.java:49–54.
        let mut json = serde_json::json!({
            "pattern": ["APS"," R "," R "],
            "key": {"A":"iron_axe","P":"iron_pickaxe","S":"iron_shovel","R":"#c:rods/wooden"},
            "result": {"id":"mekanismtools:iron_paxel"}
        });
        let ids = [
            "minecraft:iron_axe",
            "minecraft:iron_pickaxe",
            "minecraft:iron_shovel",
            "minecraft:stick",
            "mekanismtools:iron_paxel",
        ];
        let mut host = FakeHost::new();
        host.registries
            .resolve_items(ids.map(|id| Identifier::parse(id).unwrap()))
            .unwrap();
        let [axe, pick, shovel, rod, result] =
            ids.map(|id| host.item_key_of(&Identifier::parse(id).unwrap()).unwrap());
        let ctx: &dyn LoopContext = &GridContext { rods: [rod] };
        let mut facts = RecipeFacts::default();
        facts
            .tags
            .insert("c:rods/wooden".into(), mod_api::tags::c::items::RODS_WOODEN);
        for (item, max) in [(axe, 250), (pick, 250), (shovel, 250), (result, 500)] {
            facts.durability.insert(
                item,
                Durability {
                    max: Some(max),
                    damage: Some(0),
                    unbreakable: false,
                },
            );
        }
        *SERVER.write().unwrap() = facts;
        let stack = |key| Some(ItemStack::of(key));
        let mut grid = CraftingGrid::new(
            3,
            3,
            vec![
                stack(shovel),
                stack(pick),
                stack(axe),
                None,
                stack(rod),
                None,
                None,
                stack(rod),
                None,
            ],
        )
        .unwrap();
        let kind = PaxelRecipe;
        let value = kind.decode(&json.to_string()).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&kind.write(&value).unwrap()).unwrap(),
            json
        );
        assert!(kind.matches(ctx, &value, grid.clone()));
        assert_eq!(
            CraftingRecipeKind::assemble(&kind, ctx, &value, grid.clone()),
            stack(result)
        );
        grid.cells.swap(1, 4);
        assert!(!kind.matches(ctx, &value, grid.clone()));
        grid.cells.swap(1, 4);
        // PaxelRecipe.java:29–65. A half-worn shovel leaves 625/750 durability in
        // the inputs, giving floor(500 * 625/750) = 416 remaining.
        grid.cells[0].as_mut().unwrap().set_damage(125);
        assert_eq!(
            CraftingRecipeKind::assemble(&kind, ctx, &value, grid.clone())
                .unwrap()
                .damage(),
            84
        );
        for input in grid.cells[..3].iter_mut().flatten() {
            input.set_damage(250);
        }
        assert!(!kind.matches(ctx, &value, grid.clone()));
        assert!(CraftingRecipeKind::assemble(&kind, ctx, &value, grid.clone()).is_none());
        json["result"]["components"] = serde_json::json!({"minecraft:damage":7});
        let damaged = kind.decode(&json.to_string()).unwrap();
        assert!(kind.matches(ctx, &damaged, grid.clone()));
        assert_eq!(
            CraftingRecipeKind::assemble(&kind, ctx, &damaged, grid)
                .unwrap()
                .damage(),
            7
        );
    }

    #[test]
    fn new_tools_make_a_new_paxel() {
        // `totalDurability == totalMaxDurability` returns the crafted stack.
        assert_eq!(
            PaxelRecipe::assemble(Some(2_048), false, &[(1_024, 0), (1_024, 0), (1_024, 0)]),
            PaxelCraft::Unchanged
        );
    }

    #[test]
    fn a_worn_tool_wears_the_paxel_by_the_same_fraction() {
        // Osmium: 1024 durability a tool, 2048 the paxel. Two full tools and one at half:
        // 2560 of 3072 remaining, so 2048 * 0.83333… = 1706 damage 342.
        assert_eq!(
            PaxelRecipe::assemble(Some(2_048), false, &[(1_024, 0), (1_024, 512), (1_024, 0)]),
            PaxelCraft::Damaged { damage: 342 }
        );
        // A single point of wear on one input: 2048 * (3071/3072) = 2047.33 -> 2047.
        assert_eq!(
            PaxelRecipe::assemble(Some(2_048), false, &[(1_024, 1), (1_024, 0), (1_024, 0)]),
            PaxelCraft::Damaged { damage: 1 }
        );
    }

    #[test]
    fn too_worn_to_make_a_paxel_crafts_nothing() {
        // One point of durability left across the three inputs: 2048 * (1/3072) = 0.67, which
        // truncates to no durability at all.
        assert_eq!(
            PaxelRecipe::assemble(
                Some(2_048),
                false,
                &[(1_024, 1_023), (1_024, 1_024), (1_024, 1_024)]
            ),
            PaxelCraft::Empty
        );
        // Three points left across three mekanism tools is 2048 * (3/3072) = 2, so that crafts.
        assert_eq!(
            PaxelRecipe::assemble(
                Some(2_048),
                false,
                &[(1_024, 1_023), (1_024, 1_023), (1_024, 1_023)]
            ),
            PaxelCraft::Damaged { damage: 2_046 }
        );
    }

    #[test]
    fn a_damaged_or_undamageable_result_is_left_alone() {
        assert_eq!(
            PaxelRecipe::assemble(None, false, &[(1_024, 512)]),
            PaxelCraft::Unchanged
        );
        assert_eq!(
            PaxelRecipe::assemble(Some(2_048), true, &[(1_024, 512)]),
            PaxelCraft::Unchanged
        );
    }

    #[test]
    fn the_serializer_and_result_ids_are_mekanisms() {
        assert_eq!(PaxelRecipe::serializer(), "mekanismtools:paxel");
        assert_eq!(
            PaxelRecipe::result_id("osmium"),
            "mekanismtools:osmium_paxel"
        );
    }
}
