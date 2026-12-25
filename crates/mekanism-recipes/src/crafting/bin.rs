// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Bin crafting runs against the pre-take grid and the bound bin item prototypes.

use super::clear::{Sides, decode_unit};
use mekanism_api::tier::BaseTier;
use mod_api::{
    Compound, CraftingGrid, CraftingRecipeKind, CraftingRemainders, Identifier, ItemKey, ItemStack,
    JavaString, LoopContext, Registrar, ReloadContext, Tag, TagsUpdateCause,
};
use std::collections::HashMap;
use std::sync::LazyLock;

const ITEMS: &str = "mekanism:items";
const TIER: &str = "mekanism:tier/bin";
const LOCK: &str = "mekanism:lock";
const MARKER: &str = "mekanism:from_recipe";

#[derive(Default)]
struct BinDefaults {
    tier: Option<Tag>,
    items: Option<Tag>,
    lock: Option<Tag>,
}

struct ItemFacts {
    max: Option<u32>,
    bin: Option<BinDefaults>,
    foreign_bin: bool,
}

type Facts = HashMap<ItemKey, ItemFacts>;
static FACTS: LazyLock<Sides<Facts>> = LazyLock::new(Default::default);

pub fn bind(context: &dyn ReloadContext, cause: TagsUpdateCause) {
    let bins: Vec<ItemKey> = BaseTier::ALL
        .into_iter()
        .filter_map(|t| {
            let name = format!("mekanism:{}_bin", t.serialized_name());
            context.item_key(&Identifier::parse(&name).expect("bin id"))
        })
        .collect();
    let facts = context
        .item_keys()
        .into_iter()
        .map(|key| {
            let tier = context.item_default_component(key, TIER);
            let known_bin = bins.contains(&key);
            (
                key,
                ItemFacts {
                    max: context.max_stack_size(key),
                    foreign_bin: !known_bin && tier.is_some(),
                    bin: known_bin.then(|| BinDefaults {
                        tier,
                        items: context.item_default_component(key, ITEMS),
                        lock: context.item_default_component(key, LOCK),
                    }),
                },
            )
        })
        .collect();
    FACTS.publish(cause, facts);
}

fn effective<'a>(stack: &'a ItemStack, id: &str, default: Option<&'a Tag>) -> Option<&'a Tag> {
    let Some(patch) = stack.components().map(|p| p.as_nbt()) else {
        return default;
    };
    if patch.contains_key(&JavaString::from(format!("!{id}").as_str())) {
        None
    } else {
        patch.get(&JavaString::from(id)).or(default)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    Grid,
    Prototype,
    Container,
    Stack,
}

type Checked<T> = Result<T, Refusal>;

fn resource(ctx: &dyn LoopContext, tag: &Tag) -> Checked<ItemStack> {
    let Tag::Compound(data) = tag else {
        return Err(Refusal::Container);
    };
    if data
        .iter()
        .any(|(k, _)| !matches!(k.to_string_lossy().as_str(), "id" | "count" | "components"))
    {
        return Err(Refusal::Container);
    }
    let stack = ItemStack::from_nbt(ctx, data).ok_or(Refusal::Container)?;
    if stack.count() != 1 {
        return Err(Refusal::Container);
    }
    Ok(stack)
}

#[derive(Clone)]
struct Bin {
    tier: BaseTier,
    stored: Option<ItemStack>,
    amount: i64,
}

impl Bin {
    fn read(ctx: &dyn LoopContext, stack: &ItemStack, defaults: &BinDefaults) -> Checked<Self> {
        let Some(Tag::String(tier)) = effective(stack, TIER, defaults.tier.as_ref()) else {
            return Err(Refusal::Prototype);
        };
        let tier =
            BaseTier::from_serialized_name(&tier.to_string_lossy()).ok_or(Refusal::Prototype)?;
        let mut bin = Self {
            tier,
            stored: None,
            amount: 0,
        };
        let Some(items) = effective(stack, ITEMS, defaults.items.as_ref()) else {
            return Ok(bin);
        };
        let Tag::Compound(attachment) = items else {
            return Err(Refusal::Container);
        };
        if attachment.len() != 1 {
            return Err(Refusal::Container);
        }
        let Some(Tag::List(slots)) = items.get("containers") else {
            return Err(Refusal::Container);
        };
        // GAP(B14): only the native one-slot bin has a detached transfer contract.
        let slot = match slots.as_slice() {
            [] => return Ok(bin),
            [Tag::Compound(slot)] if slot.is_empty() => return Ok(bin),
            [slot @ Tag::Compound(row)] if row.len() == 2 => slot,
            _ => return Err(Refusal::Container),
        };
        bin.amount = match slot.get("amount") {
            Some(Tag::Long(n)) => *n,
            Some(Tag::Int(n)) => i64::from(*n),
            Some(Tag::Short(n)) => i64::from(*n),
            Some(Tag::Byte(n)) => i64::from(*n),
            _ => return Err(Refusal::Container),
        };
        if bin.amount <= 0 {
            return Err(Refusal::Container);
        }
        bin.stored = Some(resource(ctx, slot.get("type").ok_or(Refusal::Container)?)?);
        Ok(bin)
    }

    fn write(
        &self,
        ctx: &dyn LoopContext,
        stack: &mut ItemStack,
        defaults: &BinDefaults,
    ) -> Checked<()> {
        let slot = if self.amount == 0 {
            Tag::Compound(Compound::new())
        } else {
            let data = self
                .stored
                .as_ref()
                .and_then(|s| s.to_nbt(ctx))
                .ok_or(Refusal::Stack)?;
            Tag::compound([
                ("type", Tag::Compound(data)),
                ("amount", Tag::Long(self.amount)),
            ])
        };
        let items = Tag::compound([("containers", Tag::List(vec![slot]))]);
        if defaults.items.as_ref() == Some(&items) {
            stack.copy_component_from(&ItemStack::of(stack.item()), ITEMS);
            Ok(())
        } else {
            stack
                .apply_components(&[(ITEMS.into(), items)].into())
                .map_err(|_| Refusal::Stack)
        }
    }

    /// Manual insertion on a detached copy (ComponentBackedBinInventorySlot.java:43–73).
    fn insert(&mut self, input: &ItemStack, wanted: i64, capacity: i64) -> i64 {
        if self
            .stored
            .as_ref()
            .is_some_and(|s| !s.is_stackable_with(input))
            || capacity <= self.amount
        {
            return 0;
        }
        let accepted = wanted.min(capacity - self.amount);
        if self.tier == BaseTier::Creative {
            if self.stored.is_none() {
                self.stored = Some(input.clone());
                self.amount = capacity;
                return wanted;
            }
        } else {
            self.stored = Some(input.clone());
            self.amount += accepted;
        }
        accepted
    }
}

fn unlocked_for(ctx: &dyn LoopContext, lock: Option<&Tag>, input: &ItemStack) -> Checked<bool> {
    let Some(lock) = lock else { return Ok(true) };
    match lock.get("output") {
        Some(Tag::Compound(c)) if c.is_empty() => Ok(true),
        Some(tag) => Ok(resource(ctx, tag)?.is_stackable_with(input)),
        None => Err(Refusal::Container),
    }
}

fn extract_size(input: &ItemStack, facts: &Facts) -> Checked<u32> {
    let max = facts.get(&input.item()).ok_or(Refusal::Prototype)?.max;
    let key = "minecraft:max_stack_size";
    let size = match effective(input, key, None) {
        Some(Tag::Int(n)) => u32::try_from(*n).map_err(|_| Refusal::Stack)?,
        Some(_) => return Err(Refusal::Stack),
        None if input
            .components()
            .is_some_and(|p| p.as_nbt().contains_key(&"!minecraft:max_stack_size".into())) =>
        {
            1
        }
        None => max.ok_or(Refusal::Prototype)?,
    };
    (1..=99)
        .contains(&size)
        .then_some(size)
        .ok_or(Refusal::Stack)
}

#[derive(Clone, Copy)]
enum BinRecipe {
    Extract,
    Insert(fn(BaseTier) -> i64),
}

struct Craft {
    output: ItemStack,
    remainders: Vec<Option<ItemStack>>,
}

impl BinRecipe {
    fn craft(self, ctx: &dyn LoopContext, grid: CraftingGrid, facts: &Facts) -> Checked<Craft> {
        let mut bin_slot = None;
        let mut input: Option<ItemStack> = None;
        let mut slots = Vec::new();
        let mut remainders = vec![None; grid.cells.len()];
        for (index, cell) in grid.cells.into_iter().enumerate() {
            let Some(mut stack) = cell else { continue };
            let item = facts.get(&stack.item()).ok_or(Refusal::Prototype)?;
            if let Some(defaults) = &item.bin {
                if bin_slot.is_some() || stack.count() != 1 {
                    return Err(Refusal::Grid);
                }
                bin_slot = Some((index, stack, defaults));
            } else {
                if item.foreign_bin || effective(&stack, TIER, None).is_some() {
                    return Err(Refusal::Container);
                }
                if matches!(self, Self::Extract)
                    || input.as_ref().is_some_and(|s| !s.is_stackable_with(&stack))
                {
                    return Err(Refusal::Grid);
                }
                if input.is_none() {
                    stack.set_count(1).expect("one item per cell");
                    input = Some(stack);
                }
                slots.push(index);
            }
        }
        let (index, mut stack, defaults) = bin_slot.ok_or(Refusal::Grid)?;
        let mut bin = Bin::read(ctx, &stack, defaults)?;
        let output = match self {
            Self::Extract => {
                let mut output = bin.stored.clone().ok_or(Refusal::Grid)?;
                let count = bin.amount.min(i64::from(extract_size(&output, facts)?)) as u32;
                output.set_count(count).map_err(|_| Refusal::Stack)?;
                if bin.tier != BaseTier::Creative {
                    bin.amount -= i64::from(count);
                    bin.write(ctx, &mut stack, defaults)?;
                }
                remainders[index] = Some(stack);
                output
            }
            Self::Insert(capacity) => {
                let input = input.ok_or(Refusal::Grid)?;
                if bin.stored.is_none()
                    && !unlocked_for(ctx, effective(&stack, LOCK, defaults.lock.as_ref()), &input)?
                {
                    return Err(Refusal::Grid);
                }
                let capacity = capacity(bin.tier);
                let wanted = i64::try_from(slots.len()).map_err(|_| Refusal::Grid)?;
                // Assembly offers the batch. Remainders simulate one insertion per occupied cell.
                // They differ for an empty creative bin: the first single offer sets it to capacity.
                let mut single = bin.clone();
                let accepted = bin.insert(&input, wanted, capacity);
                if accepted == 0 {
                    return Err(Refusal::Grid);
                }
                if bin.amount != single.amount {
                    bin.write(ctx, &mut stack, defaults)?;
                }
                if accepted == wanted {
                    stack
                        .apply_components(&[(MARKER.into(), Tag::Compound(Compound::new()))].into())
                        .map_err(|_| Refusal::Stack)?;
                }
                for slot in slots {
                    if single.insert(&input, 1, capacity) == 0 {
                        remainders[slot] = Some(input.clone());
                    }
                }
                stack
            }
        };
        Ok(Craft { output, remainders })
    }
}

impl CraftingRecipeKind for BinRecipe {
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

    fn matches(&self, ctx: &dyn LoopContext, _: &(), grid: CraftingGrid) -> bool {
        self.craft(ctx, grid, &FACTS.read(ctx)).is_ok()
    }
    fn assemble(&self, ctx: &dyn LoopContext, _: &(), grid: CraftingGrid) -> Option<ItemStack> {
        match self.craft(ctx, grid, &FACTS.read(ctx)) {
            Ok(craft) => Some(craft.output),
            Err(_) => None,
        }
    }
    fn remaining_items(
        &self,
        ctx: &dyn CraftingRemainders,
        _: &(),
        grid: CraftingGrid,
    ) -> Option<Vec<Option<ItemStack>>> {
        let size = grid.cells.len();
        Some(match self.craft(ctx, grid, &FACTS.read(ctx)) {
            Ok(craft) => craft.remainders,
            Err(_) => vec![None; size],
        })
    }
}

pub fn register(r: &mut dyn Registrar, capacity: fn(BaseTier) -> i64) {
    r.register_crafting_recipe_serializer("mekanism:bin_extract", BinRecipe::Extract);
    // The writable player-crafted event (BinInsertRecipe.onCrafting) still gates pack admission.
    r.register_crafting_recipe_serializer("mekanism:bin_insert", BinRecipe::Insert(capacity));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crafting::clear::tests::{GridView, grid};
    use crate::test_support::{item, stone};

    fn publish() {
        let mut facts = Facts::new();
        for (id, tier, max) in [
            ("mekanism:basic_bin", Some("basic"), 1),
            ("mekanism:creative_bin", Some("creative"), 1),
            ("minecraft:stone", None, 64),
            ("minecraft:dirt", None, 64),
        ] {
            facts.insert(
                item(id, 1).item(),
                ItemFacts {
                    max: Some(max),
                    foreign_bin: false,
                    bin: tier.map(|name| BinDefaults {
                        tier: Some(Tag::String(name.into())),
                        lock: Some(Tag::compound([("output", Tag::Compound(Compound::new()))])),
                        items: None,
                    }),
                },
            );
        }
        FACTS.publish(TagsUpdateCause::ServerDataLoad { reload: true }, facts);
    }

    fn attachment(amount: i64, patch: Compound) -> Tag {
        let mut resource = Compound::from([
            ("id".into(), Tag::String("minecraft:stone".into())),
            ("count".into(), Tag::Int(1)),
        ]);
        if !patch.is_empty() {
            resource.insert("components".into(), Tag::Compound(patch));
        }
        Tag::compound([(
            "containers",
            Tag::List(vec![Tag::compound([
                ("type", Tag::Compound(resource)),
                ("amount", Tag::Long(amount)),
            ])]),
        )])
    }

    fn with(stack: &ItemStack, id: &str, tag: Tag) -> ItemStack {
        let mut copy = stack.clone();
        copy.apply_components(&[(id.into(), tag)].into()).unwrap();
        copy
    }

    #[test]
    fn extract_uses_the_pre_take_bin_and_the_stored_stacks_effective_limit() {
        // BinExtractRecipe.java:40–53,75–101; ComponentBackedBinInventorySlot.java:78–88.
        publish();
        let basic = item("mekanism:basic_bin", 1);
        let recipe = BinRecipe::Extract;
        recipe.decode("{}").unwrap();
        assert!(recipe.is_special(&()));
        for (patch, size) in [
            (Compound::new(), 64),
            (
                [
                    ("minecraft:max_stack_size".into(), Tag::Int(16)),
                    ("addon:serial".into(), Tag::Int(9)),
                ]
                .into(),
                16,
            ),
            (
                [(
                    "!minecraft:max_stack_size".into(),
                    Tag::Compound(Compound::new()),
                )]
                .into(),
                1,
            ),
        ] {
            let bin = with(&basic, ITEMS, attachment(65, patch.clone()));
            let cells = grid(vec![None, Some(bin.clone()), None]);
            let mut output = stone(size);
            output.apply_components(&patch).unwrap();
            assert!(recipe.matches(&GridView, &(), cells.clone()));
            assert_eq!(recipe.assemble(&GridView, &(), cells.clone()), Some(output));
            let expected = with(&basic, ITEMS, attachment(65 - i64::from(size), patch));
            assert_eq!(
                recipe.remaining_items(&GridView, &(), cells.clone()),
                Some(vec![None, Some(expected), None])
            );
            assert_eq!(cells.cells[1], Some(bin));
        }
        let creative = with(
            &item("mekanism:creative_bin", 1),
            ITEMS,
            attachment(i64::MAX, Compound::new()),
        );
        let cells = grid(vec![Some(creative.clone())]);
        assert_eq!(
            recipe.assemble(&GridView, &(), cells.clone()),
            Some(stone(64))
        );
        assert_eq!(
            recipe.remaining_items(&GridView, &(), cells),
            Some(vec![Some(creative)])
        );
        assert!(!recipe.matches(&GridView, &(), grid(vec![Some(basic)])));
    }

    #[test]
    fn insert_counts_cells_and_preserves_unaccepted_items_in_grid_order() {
        // BinInsertRecipe.java:69–155: even a stack of 40 contributes one to the preview.
        publish();
        let recipe = BinRecipe::Insert(|_| 4096);
        recipe.decode("{}").unwrap();
        assert!(recipe.is_special(&()));
        let basic = item("mekanism:basic_bin", 1);
        let nearly_full = with(&basic, ITEMS, attachment(4095, Compound::new()));
        let cells = grid(vec![
            Some(stone(40)),
            None,
            Some(nearly_full.clone()),
            Some(stone(2)),
        ]);
        assert!(recipe.matches(&GridView, &(), cells.clone()));
        assert_eq!(
            recipe.assemble(&GridView, &(), cells.clone()),
            Some(with(&basic, ITEMS, attachment(4096, Compound::new())))
        );
        assert_eq!(
            recipe.remaining_items(&GridView, &(), cells),
            Some(vec![None, None, None, Some(stone(1))])
        );

        let input = with(&stone(20), "addon:serial", Tag::Int(8));
        let patch = [("addon:serial".into(), Tag::Int(8))].into();
        let marked = with(
            &with(&basic, ITEMS, attachment(2, patch)),
            MARKER,
            Tag::Compound(Compound::new()),
        );
        let accepted = grid(vec![
            Some(input.clone()),
            Some(basic.clone()),
            Some(input.clone()),
        ]);
        assert_eq!(
            recipe.assemble(&GridView, &(), accepted.clone()),
            Some(marked)
        );
        assert_eq!(
            recipe.remaining_items(&GridView, &(), accepted),
            Some(vec![None; 3])
        );

        for cells in [
            vec![
                Some(basic.clone()),
                Some(stone(1)),
                Some(item("minecraft:dirt", 1)),
            ],
            vec![Some(basic.clone()), Some(stone(1)), Some(input.clone())],
            vec![Some(nearly_full), Some(input)],
            vec![Some(item("mekanism:basic_bin", 2)), Some(stone(1))],
            vec![Some(basic.clone()), Some(basic.clone())],
            vec![
                Some(with(&basic, ITEMS, attachment(4096, Compound::new()))),
                Some(stone(1)),
            ],
        ] {
            let cells = grid(cells);
            assert!(!recipe.matches(&GridView, &(), cells.clone()));
            assert_eq!(recipe.assemble(&GridView, &(), cells), None);
        }
    }

    #[test]
    fn insertion_obeys_the_empty_bins_lock_and_creative_manual_initialization() {
        // ComponentBackedBinInventorySlot.java:43–73 checks lock before creative initialization.
        publish();
        let recipe = BinRecipe::Insert(|tier| {
            if tier == BaseTier::Creative {
                i64::MAX
            } else {
                4096
            }
        });
        let creative = item("mekanism:creative_bin", 1);
        let locked = with(
            &creative,
            LOCK,
            Tag::compound([(
                "output",
                Tag::compound([("id", Tag::String("minecraft:stone".into()))]),
            )]),
        );
        let cells = grid(vec![Some(locked.clone()), Some(stone(1)), Some(stone(1))]);
        let expected = with(
            &with(&locked, ITEMS, attachment(i64::MAX, Compound::new())),
            MARKER,
            Tag::Compound(Compound::new()),
        );
        assert_eq!(
            recipe.assemble(&GridView, &(), cells.clone()),
            Some(expected)
        );
        assert_eq!(
            recipe.remaining_items(&GridView, &(), cells),
            Some(vec![None, None, Some(stone(1))])
        );
        assert!(!recipe.matches(
            &GridView,
            &(),
            grid(vec![Some(locked), Some(item("minecraft:dirt", 1))])
        ));
    }

    #[test]
    fn unknown_container_shapes_and_unresolved_stored_items_refuse_before_take() {
        publish();
        let basic = item("mekanism:basic_bin", 1);
        for value in [
            Tag::compound([("addon:slots", Tag::Int(4))]),
            Tag::compound([(
                "containers",
                Tag::List(vec![Tag::compound([
                    (
                        "type",
                        Tag::compound([("id", Tag::String("addon:unbound".into()))]),
                    ),
                    ("amount", Tag::Long(5)),
                ])]),
            )]),
        ] {
            let bin = with(&basic, ITEMS, value);
            let before = grid(vec![Some(bin.clone())]);
            assert!(matches!(
                BinRecipe::Extract.craft(&GridView, before.clone(), &FACTS.read(&GridView)),
                Err(Refusal::Container)
            ));
            assert!(!BinRecipe::Extract.matches(&GridView, &(), before.clone()));
            assert_eq!(
                BinRecipe::Extract.assemble(&GridView, &(), before.clone()),
                None
            );
            assert_eq!(before.cells, vec![Some(bin)]);
        }
    }
}
