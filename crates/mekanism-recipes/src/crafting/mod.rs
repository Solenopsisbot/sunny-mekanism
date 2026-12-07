// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's crafting serializers: the four of vanilla's `crafting` recipe type that the mod
//! registers (`MekanismRecipeSerializersInternal.java:125-128`).
//!
//! | Java | Port |
//! |---|---|
//! | `MEK_DATA` (`WrappedShapedRecipe.serializer(MekanismShapedRecipe::new)`) | [`shaped::MekData`], `mekanism:mek_data` |
//! | `CLEAR_CONFIGURATION` (`MekanismRecipeSerializer.singleton`) | [`clear`], `mekanism:clear_configuration` |
//! | `BIN_INSERT`, `BIN_EXTRACT` (`MekanismRecipeSerializer.singleton`) | [`bin`], `mekanism:bin_insert`, `mekanism:bin_extract` |
//!
//! Each is a `CraftingRecipeKind`: the engine keeps the recipe file, and asks the kind to match
//! and assemble a grid. The kinds' facts come from the publication (`tags_updated`), where the
//! recipes and tags are final, so [`register`] and [`bind`] are the two halves of the one
//! installer the mod's recipe registration calls.
//!
//! `WRAPPED_SMELTER` (`MekanismRecipeSerializersInternal.java:129`) is not here: it is the
//! adapter that holds a vanilla smelting recipe as a Mekanism one, and no pack file names it.
//! `mekanism-recipe-lookup` folds vanilla's smelting recipes into `mekanism:smelting` with it.

pub mod bin;
pub mod clear;
pub mod shaped;
pub mod upgrade;

use mekanism_api::tier::BaseTier;
use mekanism_config::MekanismConfig;
use mod_api::{Registrar, ReloadContext, TagsUpdateCause};
use std::sync::LazyLock;

/// The `mekanism:mek_data` kind. One instance per process: registration and every publication
/// must hand the engine and the callbacks the same one.
static MEK_DATA: LazyLock<shaped::MekData> = LazyLock::new(shaped::MekData::default);

/// How many items a bin of `tier` holds (`TileComponentUpgrade`'s tier capacity, the config's
/// `tiers.bin`).
fn bin_capacity(tier: BaseTier) -> i64 {
    MekanismConfig::global().tiers.bin(tier).get()
}

/// `MekanismRecipeSerializersInternal`'s four crafting serializers, in Java's declaration order.
pub fn register(r: &mut dyn Registrar) {
    MEK_DATA.register(r);
    clear::register(r);
    bin::register(r, bin_capacity);
}

/// Rebinds every kind's facts from the data `cause` published on its side.
///
/// Called from the mod's `tags_updated` body: the initial load and every reload.
pub fn bind(context: &dyn ReloadContext, cause: TagsUpdateCause) {
    // No machine declares a detached transfer rule beyond the built-in item declarations: an
    // unknown patched machine refuses the craft (`upgrade::transfer`).
    MEK_DATA.bind(context, cause, |_| None);
    clear::bind(context, cause);
    bin::bind(context, cause);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::item;
    use mod_api::prelude::{KeysHost, TagsHost};
    use mod_api::testing::FakeHost;
    use mod_api::{
        CraftingGrid, CraftingRecipeKind, Host, Identifier, ItemKey, ItemStack, LoadedMods,
        LoopContext, LoopSide, ModEntry, RegistrationContext, ReloadContext, TagKey, Tags,
        testing::run_parts,
    };

    /// `MekanismRecipeSerializersInternal.java:125-128`: four serializers, all of the vanilla
    /// crafting type, where the machine serializers (P5, P6) are raw and of their own types.
    #[test]
    fn installs_the_four_crafting_serializers_on_the_vanilla_crafting_type() {
        struct Recipes;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for Recipes {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                register(r);
            }
        }
        let recorded = run_parts(&[ModEntry::new("mekanism", Box::new(Recipes))]).unwrap();
        assert_eq!(
            recorded.recipe_serializers(),
            [
                ("mekanism:bin_extract", "minecraft:crafting"),
                ("mekanism:bin_insert", "minecraft:crafting"),
                ("mekanism:clear_configuration", "minecraft:crafting"),
                ("mekanism:mek_data", "minecraft:crafting"),
            ]
        );
    }

    /// A client's publication: the item tag names of the load, as the game lends the hook.
    ///
    /// Only the reads a publication makes are scripted; every other host read keeps the
    /// generated no-answer default.
    struct ClientLoad(FakeHost);

    impl Host for ClientLoad {}
    mod_api::impl_host_areas!(ClientLoad, except(tags, keys));

    impl TagsHost for ClientLoad {
        fn tags(&self) -> &dyn Tags {
            self
        }
    }

    impl KeysHost for ClientLoad {
        fn item_keys(&self) -> Vec<ItemKey> {
            crate::test_support::TEST_ITEMS
                .iter()
                .map(|id| item(id, 1).item())
                .collect()
        }
    }

    impl Tags for ClientLoad {
        fn key(&self, id: &Identifier) -> Option<TagKey> {
            TagsHost::tags(&self.0).key(id)
        }

        fn item_tag_names(&self) -> Option<Vec<Identifier>> {
            Some(
                ["mekanism:alloys/basic", "c:circuits/basic", "c:ingots/iron"]
                    .map(|name| Identifier::parse(name).unwrap())
                    .to_vec(),
            )
        }
    }

    impl ReloadContext for ClientLoad {}

    /// A client crafting loop. A tag's members are whatever this lists under the key the
    /// publication bound the tag's name to.
    struct ClientLoop(Vec<(TagKey<ItemKey>, ItemKey)>);

    impl LoopContext for ClientLoop {
        fn side(&self) -> LoopSide {
            LoopSide::Client
        }
        fn is_in_tag(&self, item: ItemKey, tag: TagKey<ItemKey>) -> Option<bool> {
            Some(
                self.0
                    .iter()
                    .any(|(name, member)| *name == tag && *member == item),
            )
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
            unreachable!("no mod inventory read in this recipe")
        }
    }

    /// `datagen/generated/mekanism/data/mekanism/recipe/factory/basic/enriching.json`'s content,
    /// verbatim (keys: `#mekanism:alloys/basic`, `#c:circuits/basic`, `#c:ingots/iron`, the
    /// enrichment chamber; result: the basic enriching factory).
    const BASIC_ENRICHING_FACTORY: &str = r##"{"type":"mekanism:mek_data","group":"mekanism:enriching","key":{"A":"#mekanism:alloys/basic","C":"#c:circuits/basic","I":"#c:ingots/iron","P":"mekanism:enrichment_chamber"},"pattern":["ACA","IPI","ACA"],"result":{"id":"mekanism:basic_enriching_factory"}}"##;

    /// A publication through [`bind`] leaves the installed `mekanism:mek_data` kind matching its
    /// file and assembling the result (`MekanismShapedRecipe.assemble` with no patched input).
    ///
    /// The client cause is deliberate: it publishes the client sides, which no other test of
    /// this crate reads, so the process-wide facts do not cross between tests.
    #[test]
    fn a_publication_binds_the_installed_shaped_kind() {
        let load = ClientLoad(FakeHost::new());
        let tags = TagsHost::tags(&load.0);
        let key = |name: &str| {
            tags.key(&Identifier::parse(name).unwrap())
                .expect("the fake host allocates a tag key")
                .typed()
        };
        // The members the datagen tags hold: `alloys/basic` is redstone, `circuits/basic` the
        // basic control circuit, `c:ingots/iron` iron. Membership is the loop's to answer,
        // through the key the load gave the tag's name.
        let members = [
            (
                key("mekanism:alloys/basic"),
                item("minecraft:redstone", 1).item(),
            ),
            (
                key("c:circuits/basic"),
                item("mekanism:basic_control_circuit", 1).item(),
            ),
            (key("c:ingots/iron"), item("minecraft:iron_ingot", 1).item()),
        ];
        bind(
            &load,
            TagsUpdateCause::ClientPacketReceived {
                integrated_server: false,
            },
        );
        let recipe = MEK_DATA.decode(BASIC_ENRICHING_FACTORY).unwrap();
        assert_eq!(MEK_DATA.write(&recipe).unwrap(), BASIC_ENRICHING_FACTORY);
        let (alloy, circuit, iron) = (members[0].1, members[1].1, members[2].1);
        let cell = |key: ItemKey| Some(ItemStack::of(key));
        let mut cells = [
            cell(alloy),
            cell(circuit),
            cell(alloy),
            cell(iron),
            cell(item("mekanism:enrichment_chamber", 1).item()),
            cell(iron),
            cell(alloy),
            cell(circuit),
            cell(alloy),
        ];
        let factory = cell(item("mekanism:basic_enriching_factory", 1).item());
        let loop_ = ClientLoop(members.to_vec());
        // The centre cell is the chamber's item, not a member of a tag.
        cells[4] = cell(item("minecraft:iron_ingot", 1).item());
        let wrong = CraftingGrid::new(3, 3, cells.to_vec()).unwrap();
        assert!(!MEK_DATA.matches(&loop_, &recipe, wrong.clone()));
        assert_eq!(MEK_DATA.assemble(&loop_, &recipe, wrong), None);
        cells[4] = cell(item("mekanism:enrichment_chamber", 1).item());
        let grid = CraftingGrid::new(3, 3, cells.to_vec()).unwrap();
        assert!(MEK_DATA.matches(&loop_, &recipe, grid.clone()));
        assert_eq!(MEK_DATA.assemble(&loop_, &recipe, grid), factory);
    }
}
