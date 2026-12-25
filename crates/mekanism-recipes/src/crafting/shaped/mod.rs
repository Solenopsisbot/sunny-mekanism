// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use crate::crafting::upgrade::{Generation, TransferError, TransferRules, transfer};
use mod_api::serde_json::Value;
use mod_api::{
    CraftingGrid, CraftingRecipeKind, Identifier, ItemIdLookup, ItemKey, ItemStack, LoopContext,
    LoopSide, Registrar, ReloadContext, TagsUpdateCause,
};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// One instance per mod load. Registration and reload must use the same instance.
#[derive(Clone, Default)]
pub struct MekData {
    server: Arc<RwLock<Generation>>,
    client: Arc<RwLock<Generation>>,
}

impl MekData {
    pub fn register(&self, registrar: &mut dyn Registrar) {
        registrar.register_crafting_recipe_serializer("mekanism:mek_data", self.clone());
    }

    /// Replace all defaults and tag keys together. The caller can supply authoritative machine
    /// rules for this generation; missing rules fall back only to the built-in item declarations.
    pub fn bind(
        &self,
        ctx: &dyn ReloadContext,
        cause: TagsUpdateCause,
        rules: impl FnMut(ItemKey) -> Option<TransferRules>,
    ) {
        let side = match cause {
            TagsUpdateCause::ServerDataLoad { .. } => &self.server,
            _ => &self.client,
        };
        *side.write().expect("recipe generation poisoned") = Generation::bind(ctx, rules);
    }

    /// Reports the B14 refusal separately from a wrong shape or incompatible contents.
    pub fn preview(
        &self,
        ctx: &dyn LoopContext,
        recipe: &ShapedRecipe,
        grid: &CraftingGrid,
    ) -> Result<ItemStack, TransferError> {
        let side = if matches!(ctx.side(), LoopSide::Server) {
            &self.server
        } else {
            &self.client
        };
        let generation = side.read().expect("recipe generation poisoned");
        if !recipe.fits(ctx, &generation, grid) {
            return Err(TransferError::WrongShape);
        }
        let result = ctx
            .item_key_of(&recipe.result)
            .and_then(|key| ItemStack::new(key, recipe.count))
            .ok_or(TransferError::UnresolvedPrototype)?;
        transfer(ctx, &generation, grid, result)
    }
}

pub struct ShapedRecipe {
    json: String,
    rows: Vec<Vec<char>>,
    key: HashMap<char, Vec<Member>>,
    result: Identifier,
    count: u32,
}

enum Member {
    Item(Identifier),
    Tag(Identifier),
}

impl ShapedRecipe {
    fn fits(&self, ctx: &dyn LoopContext, gen_data: &Generation, grid: &CraftingGrid) -> bool {
        let width = grid.width as usize;
        if width == 0 || width.checked_mul(grid.height as usize) != Some(grid.cells.len()) {
            return false;
        }
        let (mut left, mut top) = (width, grid.height as usize);
        let (mut right, mut bottom) = (0, 0);
        for (i, _) in grid.cells.iter().enumerate().filter(|(_, c)| c.is_some()) {
            left = left.min(i % width);
            right = right.max(i % width);
            top = top.min(i / width);
            bottom = bottom.max(i / width);
        }
        let w = self.rows[0].len();
        if left + w != right + 1 || top + self.rows.len() != bottom + 1 || left == width {
            return false;
        }
        [false, true].into_iter().any(|mirror| {
            self.rows.iter().enumerate().all(|(y, row)| {
                row.iter().enumerate().all(|(x, symbol)| {
                    let dx = if mirror { w - 1 - x } else { x };
                    match &grid.cells[(top + y) * width + left + dx] {
                        None => *symbol == ' ',
                        Some(stack) => self.key.get(symbol).is_some_and(|members| {
                            members.iter().any(|member| match member {
                                Member::Item(id) => {
                                    ctx.item_id_of(stack.item()) == Some(id.as_str())
                                }
                                Member::Tag(id) => {
                                    gen_data.tags.get(id.as_str()).is_some_and(|key| {
                                        ctx.is_in_tag(stack.item(), *key) == Some(true)
                                    })
                                }
                            })
                        }),
                    }
                })
            })
        })
    }
}

impl CraftingRecipeKind for MekData {
    type Value = ShapedRecipe;

    fn decode(&self, json: &str) -> Result<ShapedRecipe, String> {
        let doc: Value = mod_api::serde_json::from_str(json).map_err(|e| e.to_string())?;
        let mut rows: Vec<Vec<char>> = doc["pattern"]
            .as_array()
            .ok_or("missing pattern")?
            .iter()
            .map(|v| {
                v.as_str()
                    .map(|s| s.chars().collect())
                    .ok_or("invalid pattern row")
            })
            .collect::<Result<_, _>>()?;
        if !(1..=3).contains(&rows.len())
            || !(1..=3).contains(&rows[0].len())
            || rows.iter().any(|r| r.len() != rows[0].len())
        {
            return Err("invalid shaped dimensions".into());
        }
        let mut key = HashMap::new();
        for (symbol, v) in doc["key"].as_object().ok_or("missing key")? {
            let mut chars = symbol.chars();
            let symbol = chars.next().ok_or("empty key")?;
            if symbol == ' '
                || symbol.len_utf16() != 1
                || chars.next().is_some()
                || !rows.iter().flatten().any(|c| *c == symbol)
            {
                return Err("invalid or unused pattern key".into());
            }
            let entries = v
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(std::slice::from_ref(v));
            if entries.is_empty() {
                return Err("empty ingredient".into());
            }
            let mut members = Vec::with_capacity(entries.len());
            for entry in entries {
                let name = entry.as_str().ok_or("unsupported shaped ingredient")?;
                let member = match name.strip_prefix('#') {
                    Some(tag) if v.is_string() => {
                        Member::Tag(Identifier::parse(tag).map_err(|e| e.to_string())?)
                    }
                    Some(_) => return Err("a holder list cannot contain a tag".into()),
                    None => Member::Item(Identifier::parse(name).map_err(|e| e.to_string())?),
                };
                members.push(member);
            }
            key.insert(symbol, members);
        }
        if rows
            .iter()
            .flatten()
            .any(|c| *c != ' ' && !key.contains_key(c))
        {
            return Err("undefined pattern symbol".into());
        }
        let occupied = |row: &Vec<char>| row.iter().any(|c| *c != ' ');
        let top = rows.iter().position(occupied).ok_or("empty pattern")?;
        let bottom = rows.iter().rposition(occupied).expect("occupied pattern");
        let left = rows
            .iter()
            .filter_map(|r| r.iter().position(|c| *c != ' '))
            .min()
            .expect("occupied pattern");
        let right = rows
            .iter()
            .filter_map(|r| r.iter().rposition(|c| *c != ' '))
            .max()
            .expect("occupied pattern");
        let rows = rows
            .drain(top..=bottom)
            .map(|r| r[left..=right].to_vec())
            .collect();
        let result = &doc["result"];
        let count = match result.get("count") {
            Some(v) => v
                .as_u64()
                .filter(|n| (1..=99).contains(n))
                .ok_or("invalid result count")? as u32,
            None => 1,
        };
        // The generated mek_data results are plain templates. Raw JSON is not a component codec.
        if result
            .get("components")
            .is_some_and(|v| !v.as_object().is_some_and(|m| m.is_empty()))
        {
            return Err("B14: unsupported result component codec".into());
        }
        Ok(ShapedRecipe {
            json: json.to_owned(),
            rows,
            key,
            count,
            result: Identifier::parse(result["id"].as_str().ok_or("missing result id")?)
                .map_err(|e| e.to_string())?,
        })
    }

    fn write(&self, recipe: &ShapedRecipe) -> Result<String, String> {
        Ok(recipe.json.clone())
    }

    fn matches(&self, ctx: &dyn LoopContext, recipe: &ShapedRecipe, grid: CraftingGrid) -> bool {
        self.preview(ctx, recipe, &grid).is_ok()
    }

    fn assemble(
        &self,
        ctx: &dyn LoopContext,
        recipe: &ShapedRecipe,
        grid: CraftingGrid,
    ) -> Option<ItemStack> {
        self.preview(ctx, recipe, &grid).ok()
    }
}

#[cfg(test)]
mod tests;
