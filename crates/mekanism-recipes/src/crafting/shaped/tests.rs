// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;
use crate::crafting::upgrade::{Inventory, Prototype, Security};
use crate::test_support::item;
use mod_api::{Compound, LoadedMods, Tag, TagKey};

const MACHINE: &str = "mekanism:enrichment_chamber";
const FACTORY: &str = "mekanism:basic_enriching_factory";
const OWNER: &str = "mekanism:owner";
const MODE: &str = "mekanism:security";
const ITEMS: &str = "mekanism:items";
const ENERGY: &str = "mekanism:energy";
const UPGRADES: &str = "mekanism:upgrades";
const RECIPE: &str = r#"{"pattern":["MM"],"key":{"M":"mekanism:enrichment_chamber"},"result":{"id":"mekanism:basic_enriching_factory"}}"#;

struct Context;
impl LoopContext for Context {
    fn side(&self) -> LoopSide {
        LoopSide::Server
    }
    fn registry(&self, _: &str) -> Option<&[String]> {
        None
    }
    fn setting(&self, _: &str, _: &str) -> Option<&str> {
        None
    }
    fn mods(&self) -> &LoadedMods {
        unreachable!()
    }
    fn mod_recipe_property_contains(&self, _: &str, _: ItemKey) -> bool {
        false
    }
    fn items_in_tag(&self, _: TagKey<ItemKey>) -> Option<&[ItemKey]> {
        None
    }
    fn is_in_tag(&self, k: ItemKey, t: TagKey<ItemKey>) -> Option<bool> {
        Some(t == mod_api::tags::c::items::RODS_WOODEN && k == item("minecraft:stick", 1).item())
    }
}

#[test]
fn installs_the_crafting_serializer() {
    struct Mod(MekData);
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Mod {
        fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
            self.0.register(r);
        }
    }
    let recorded = mod_api::testing::run_parts(&[mod_api::ModEntry::new(
        "mekanism",
        Box::new(Mod(MekData::default())),
    )])
    .unwrap();
    assert_eq!(
        recorded.recipe_serializers(),
        [("mekanism:mek_data", "minecraft:crafting")]
    );
}

fn kind() -> MekData {
    let kind = MekData::default();
    let rules = TransferRules {
        security: Security::Mode,
        energy_capacity: Some(100),
        inventory: Inventory::Ordinary(1),
        sorting: true,
        upgrades: Some([(Identifier::parse("mekanism:speed").unwrap(), 8)].into()),
    };
    {
        let mut data = kind.server.write().unwrap();
        data.tags
            .insert("c:rods/wooden".into(), mod_api::tags::c::items::RODS_WOODEN);
        for id in [MACHINE, FACTORY, "minecraft:stone", "minecraft:stick"] {
            let mut defaults = Compound::new();
            defaults.insert("minecraft:max_stack_size".into(), Tag::Int(64));
            let transfer = if [MACHINE, FACTORY].contains(&id) {
                rules.clone()
            } else {
                TransferRules::default()
            };
            data.items.insert(
                item(id, 1).item(),
                Prototype {
                    rules: Some(transfer),
                    defaults,
                },
            );
        }
    }
    kind
}

fn patched(
    id: &str,
    count: u32,
    entries: impl IntoIterator<Item = (&'static str, Tag)>,
) -> ItemStack {
    let mut stack = item(id, count);
    stack
        .set_components(entries.into_iter().map(|(k, v)| (k.into(), v)).collect())
        .unwrap();
    stack
}
fn grid(a: ItemStack, b: ItemStack) -> CraftingGrid {
    CraftingGrid::new(2, 1, vec![Some(a), Some(b)]).unwrap()
}

#[test]
fn wrapped_pattern_trims_offsets_and_mirrors_without_turning() {
    // WrappedShapedRecipe.java:49–54 delegates orientation to vanilla ShapedRecipePattern.
    let kind = kind();
    let json = r##"{"pattern":["   "," AB"," A "],"key":{"A":"stone","B":"#c:rods/wooden"},"result":{"id":"stick","count":2}}"##;
    let recipe = kind.decode(json).unwrap();
    assert_eq!(kind.write(&recipe).unwrap(), json);
    for positions in [[4, 5, 7], [5, 4, 8], [0, 1, 3]] {
        let mut cells = vec![None; 9];
        for (index, id) in
            positions
                .into_iter()
                .zip(["minecraft:stone", "minecraft:stick", "minecraft:stone"])
        {
            cells[index] = Some(item(id, 1));
        }
        let grid = CraftingGrid::new(3, 3, cells).unwrap();
        assert_eq!(
            kind.assemble(&Context, &recipe, grid.clone()),
            Some(item("minecraft:stick", 2))
        );
        assert!(kind.matches(&Context, &recipe, grid));
    }
    let mut cells = vec![None; 9];
    for (i, id) in [
        (0, "minecraft:stone"),
        (1, "minecraft:stone"),
        (4, "minecraft:stick"),
    ] {
        cells[i] = Some(item(id, 1));
    }
    assert!(!kind.matches(&Context, &recipe, CraftingGrid::new(3, 3, cells).unwrap()));
}

fn stored(amount: i64) -> Tag {
    Tag::compound([
        ("amount", Tag::Long(amount)),
        (
            "type",
            Tag::compound([
                ("id", Tag::String("minecraft:stone".into())),
                ("count", Tag::Int(1)),
                (
                    "components",
                    Tag::compound([(
                        "minecraft:custom_data",
                        Tag::compound([("variant", Tag::Int(7))]),
                    )]),
                ),
            ]),
        ),
    ])
}
fn inventory(amount: i64) -> Tag {
    Tag::compound([("containers", Tag::List(vec![stored(amount)]))])
}
fn upgrades(n: i32) -> Tag {
    Tag::compound([
        ("upgrades", Tag::compound([("mekanism:speed", Tag::Int(n))])),
        ("input", Tag::Compound(Compound::new())),
        ("output", Tag::Compound(Compound::new())),
    ])
}

#[test]
fn compatible_inputs_merge_once_per_cell_and_preview_preserves_the_original_stacks() {
    // MekanismShapedRecipe.java:58–85; SecurityRecipeData.java:25–46; EnergyRecipeData.java:35–53;
    // ResourceRecipeData.java:83–109; UpgradesRecipeData.java:40–64 and SortingRecipeData.java:24.
    let kind = kind();
    let recipe = kind.decode(RECIPE).unwrap();
    let uuid = Tag::IntArray(vec![1, 2, 3, 4]);
    let cells = grid(
        patched(
            MACHINE,
            3,
            [
                (OWNER, uuid.clone()),
                (MODE, Tag::String("trusted".into())),
                (ENERGY, Tag::Long(75)),
                (ITEMS, inventory(14)),
                (UPGRADES, upgrades(3)),
                ("mekanism:sorting", Tag::Byte(1)),
            ],
        ),
        patched(
            MACHINE,
            1,
            [
                (OWNER, uuid.clone()),
                (MODE, Tag::String("private".into())),
                (ENERGY, Tag::Long(50)),
                (ITEMS, inventory(50)),
                (UPGRADES, upgrades(5)),
            ],
        ),
    );
    let original = cells.clone();
    let expected = patched(
        FACTORY,
        1,
        [
            (OWNER, uuid),
            (MODE, Tag::String("private".into())),
            (ENERGY, Tag::Long(100)),
            (ITEMS, inventory(64)),
            (UPGRADES, upgrades(8)),
            ("mekanism:sorting", Tag::Byte(1)),
        ],
    );
    assert!(kind.matches(&Context, &recipe, cells.clone()));
    assert_eq!(
        kind.preview(&Context, &recipe, &cells),
        Ok(expected.clone())
    );
    assert_eq!(
        kind.assemble(&Context, &recipe, cells.clone()),
        Some(expected)
    );
    assert_eq!(cells.cells, original.cells);
}

#[test]
fn conflict_overflow_and_unknown_addon_refuse_before_consumption() {
    // SecurityRecipeData.java:25–32; ResourceRecipeData.java:49–59; UpgradesRecipeData.java:47–58.
    let kind = kind();
    let recipe = kind.decode(RECIPE).unwrap();
    for (key, a, b, error) in [
        (
            OWNER,
            Tag::IntArray(vec![1, 2, 3, 4]),
            Tag::IntArray(vec![1, 2, 3, 5]),
            TransferError::Incompatible,
        ),
        (
            ITEMS,
            inventory(33),
            inventory(32),
            TransferError::Incompatible,
        ),
        (
            UPGRADES,
            upgrades(5),
            upgrades(4),
            TransferError::Incompatible,
        ),
        (
            "addon:storage",
            Tag::Long(10),
            Tag::Long(5),
            TransferError::UnsupportedComponent("addon:storage".into()),
        ),
    ] {
        let cells = grid(
            patched(MACHINE, 1, [(key, a)]),
            patched(MACHINE, 1, [(key, b)]),
        );
        let original = cells.clone();
        assert_eq!(kind.preview(&Context, &recipe, &cells), Err(error));
        assert!(!kind.matches(&Context, &recipe, cells.clone()));
        assert_eq!(kind.assemble(&Context, &recipe, cells.clone()), None);
        assert_eq!(cells.cells, original.cells);
    }
}

#[test]
fn effective_defaults_and_removals_do_not_reseed_a_removed_value() {
    // MekanismShapedRecipe.java:40–50 visits only patched stacks, then reads their effective data.
    let kind = kind();
    let recipe = kind.decode(RECIPE).unwrap();
    kind.server
        .write()
        .unwrap()
        .items
        .get_mut(&item(MACHINE, 1).item())
        .unwrap()
        .defaults
        .insert(ENERGY.into(), Tag::Long(17));
    let first = patched(MACHINE, 1, [("minecraft:custom_data", Tag::Int(1))]);
    for other in [
        item(MACHINE, 1),
        patched(
            MACHINE,
            1,
            [("!mekanism:energy", Tag::Compound(Compound::new()))],
        ),
    ] {
        assert_eq!(
            kind.assemble(&Context, &recipe, grid(first.clone(), other)),
            Some(patched(FACTORY, 1, [(ENERGY, Tag::Long(17))]))
        );
    }
}

#[test]
fn tiered_bin_preserves_large_item_amounts_and_rejects_conflicting_locks() {
    // MekanismBlocks.java:1005–1010; ComponentBackedBinInventorySlot.java:34–37;
    // ResourceRecipeData.java:80–109; LockRecipeData.java:20–27.
    let kind = kind();
    for (id, tier) in [
        ("mekanism:basic_bin", "basic"),
        ("mekanism:advanced_bin", "advanced"),
    ] {
        kind.server.write().unwrap().bind_item(
            item(id, 1).item(),
            Some(id),
            [("mekanism:tier/bin".into(), Tag::String(tier.into()))].into(),
            None,
        );
    }
    let recipe = kind.decode(r#"{"pattern":["BB"],"key":{"B":"mekanism:basic_bin"},"result":{"id":"mekanism:advanced_bin"}}"#).unwrap();
    let lock = |id: &str| {
        Tag::compound([(
            "output",
            Tag::compound([("id", Tag::String(id.into())), ("count", Tag::Int(1))]),
        )])
    };
    let bin = |amount, id| {
        patched(
            "mekanism:basic_bin",
            1,
            [(ITEMS, inventory(amount)), ("mekanism:lock", lock(id))],
        )
    };
    let input = grid(bin(512, "minecraft:stone"), bin(20, "minecraft:stone"));
    assert_eq!(
        kind.preview(&Context, &recipe, &input),
        Ok(patched(
            "mekanism:advanced_bin",
            1,
            [
                (ITEMS, inventory(532)),
                ("mekanism:lock", lock("minecraft:stone"))
            ]
        ))
    );
    assert_eq!(
        kind.preview(
            &Context,
            &recipe,
            &grid(bin(512, "minecraft:stone"), bin(20, "minecraft:stick"))
        ),
        Err(TransferError::Incompatible)
    );
}
