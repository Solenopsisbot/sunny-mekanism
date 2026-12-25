// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P80 PA observer for `tools-core-only`, `tools-paxel-and-render`, and `tools-all-modules`.
//!
//! * Standalone `devrun` observer surface (`ToolsObserver`, depending only on `mod_api` + `std`):
//!   observes module presence/absence and records server (`first open` / `reopen`) and client
//!   (`synced`) markers for all three Tools PA cases.
//! * Embedded `#[cfg(test)]` sandbox suite over shared `TestHost` + production `mekanism::Mekanism`,
//!   `mekanism_tools_mod::MekanismTools`, `mekanism_generators_mod::MekanismGenerators`, and
//!   `mekanism_additions_mod::Additions`:
//!   1. Optional-module isolation & composition: verifies core-alone has zero addon IDs,
//!      core + Tools has all 91 `mekanismtools:*` items + `mekanismtools:paxel` + `mekanismtools:hp`
//!      with zero `mekanismadditions:*` / `mekanismgenerators:*` IDs, and all four modules compose
//!      cleanly without duplicate IDs or registration refusals.
//!   2. Damaged-input Paxel crafting (`PaxelRecipe.java:28-65`): exercises the real registered
//!      `mekanismtools:paxel` crafting serializer after `default_components_bound`, proving exact
//!      Java durability transfer for full, half-worn, asymmetric-worn, mirrored, unbreakable-worn,
//!      and near-broken (`ItemStack.EMPTY`) inputs.
//!   3. Paxel tool transforms & permitted denial (`ToolsItems.java:91-101`): exercises real
//!      `mod_api::dispatch_use_on` over `TestHost` for axe strip (`oak_log -> stripped_oak_log`),
//!      shovel flatten fallback (`grass_block -> dirt_path`), non-transformable block (`stone`),
//!      Adventure mode (`!may_build`), canceled place (`canceled_places`), and client preview.
//!   4. Selected item/equipment renderers (P34, `RenderMekanismShieldItem.java:28-83`,
//!      `GlowArmor.java:10-29`): dispatches real `MekanismTools` client hooks to bake and submit
//!      two distinct material shields (`bronze` and `refined_glowstone`) with banner patterns, plus
//!      `GlowArmorExtensions` and `GlowArmorLayer` full-bright lighting (`240 | (240 << 8)`).

use mod_api::{
    ClientHost, ClientTickPostEvent, Compound, Hooks, Host, HostTransaction, Identifier, ItemPlace,
    ItemResource, ItemStack, PlayerContainerOpenEvent, ServerHost, Tag, TransactionError,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

const POST_TRANSFORM_PAXEL_DAMAGE: i32 = 252;

fn stack(host: &dyn Host, id: &str, count: u32) -> ItemStack {
    let id = Identifier::parse(id).unwrap_or_else(|error| panic!("{id}: {error:?}"));
    let key = host
        .item_key(&id)
        .unwrap_or_else(|| panic!("{id:?} is not a registry item"));
    ItemStack::new(key, count).unwrap_or_else(|| panic!("{id:?} x {count}: an empty stack"))
}

fn expected_chest_rows(host: &dyn Host, kind: CaseKind) -> Vec<(u32, ItemStack)> {
    match kind {
        CaseKind::CoreOnly => vec![(0, stack(host, "mekanism:ingot_osmium", 1))],
        CaseKind::ToolsOnly | CaseKind::AllModules => {
            let mut paxel = stack(host, "mekanismtools:iron_paxel", 1);
            let patch = Compound::from([(
                "minecraft:damage".into(),
                Tag::Int(POST_TRANSFORM_PAXEL_DAMAGE),
            )]);
            paxel
                .apply_components(&patch)
                .unwrap_or_else(|error| panic!("apply iron_paxel damage patch: {error:?}"));
            vec![
                (0, paxel),
                (1, stack(host, "mekanismtools:bronze_shield", 1)),
                (2, stack(host, "mekanismtools:refined_glowstone_shield", 1)),
                (
                    3,
                    stack(host, "mekanismtools:refined_glowstone_chestplate", 1),
                ),
            ]
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaseKind {
    CoreOnly,
    ToolsOnly,
    AllModules,
}

impl CaseKind {
    fn from_env() -> Self {
        let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
        match name.as_str() {
            "tools-core-only" => Self::CoreOnly,
            "tools-paxel-and-render" => Self::ToolsOnly,
            "tools-all-modules" => Self::AllModules,
            other => panic!("{other} is not a tools PA case"),
        }
    }

    fn expects_tools(self) -> bool {
        matches!(self, Self::ToolsOnly | Self::AllModules)
    }

    fn expects_other_addons(self) -> bool {
        matches!(self, Self::AllModules)
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

#[derive(Default)]
pub struct ToolsObserver {
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl ToolsObserver {
    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("write server PA marker");
    }

    fn mark_client(&self) {
        let marker =
            PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(marker.with_extension("client"), b"synced").expect("write client PA marker");
        self.client_synced.store(true, Ordering::Relaxed);
    }

    fn check_registry_isolation(&self, host: &dyn ServerHost, kind: CaseKind) {
        let paxel = mod_api::Identifier::parse("mekanismtools:iron_paxel").expect("valid id");
        let balloon =
            mod_api::Identifier::parse("mekanismadditions:dark_red_balloon").expect("valid id");

        let has_tools = host.item_key(&paxel).is_some();
        let has_additions = host.item_key(&balloon).is_some();
        let has_generators = host.block_key("mekanismgenerators:bio_generator").is_some();

        assert_eq!(
            has_tools,
            kind.expects_tools(),
            "mekanismtools presence mismatch for PA case"
        );
        assert_eq!(
            has_additions,
            kind.expects_other_addons(),
            "mekanismadditions presence mismatch for PA case"
        );
        assert_eq!(
            has_generators,
            kind.expects_other_addons(),
            "mekanismgenerators presence mismatch for PA case"
        );
    }
}

#[mod_api::sunrise_mod]
impl Hooks for ToolsObserver {
    fn player_container_open(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerOpenEvent<'_>,
    ) {
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        let Some(pos) = event.pos else {
            return;
        };
        let Some(level) = host.level(event.dimension) else {
            return;
        };
        let Some(state) = level.block_state(host, pos) else {
            return;
        };
        if state.block().id(host) != Some("minecraft:chest") {
            return;
        }
        let kind = CaseKind::from_env();
        self.check_registry_isolation(host, kind);

        if kind.expects_tools() {
            let log_block = level
                .block_state(host, [pos[0] + 1, pos[1], pos[2]])
                .and_then(|s| s.block().id(host));
            let grass_block = level
                .block_state(host, [pos[0] + 2, pos[1], pos[2]])
                .and_then(|s| s.block().id(host));
            assert_eq!(
                log_block,
                Some("minecraft:stripped_oak_log"),
                "iron_paxel must strip oak_log at [{}, {}, {}]",
                pos[0] + 1,
                pos[1],
                pos[2]
            );
            assert_eq!(
                grass_block,
                Some("minecraft:dirt_path"),
                "iron_paxel must flatten grass_block at [{}, {}, {}]",
                pos[0] + 2,
                pos[1],
                pos[2]
            );
        }

        let Some(menu) = event.menu else {
            return;
        };
        let expected = expected_chest_rows(host, kind);

        if !reopen() {
            let first_slot = expected[0].0 as usize;
            let first_res = ItemResource::of(&expected[0].1);
            let first_count = expected[0].1.count();
            let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                let inserted = ItemPlace::MenuSlot {
                    menu,
                    slot: first_slot,
                }
                .insert(host, tx, &first_res, first_count)
                .expect("aborted chest write");
                assert_eq!(inserted, first_count);
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu,
                    slot: first_slot,
                }
                .amount(host),
                0
            );

            let resolved: Vec<(usize, ItemResource, u32)> = expected
                .iter()
                .map(|(slot, item)| (*slot as usize, ItemResource::of(item), item.count()))
                .collect();
            host.transaction(|host, tx| -> Result<(), ()> {
                for (slot, resource, count) in &resolved {
                    let inserted = ItemPlace::MenuSlot { menu, slot: *slot }
                        .insert(host, tx, resource, *count)
                        .unwrap_or_else(|error| {
                            panic!("tools witness chest slot {slot}: {error:?}")
                        });
                    assert_eq!(inserted, *count, "tools witness chest slot {slot}");
                }
                Ok(())
            })
            .expect("commit tools witness chest");
        } else {
            for (slot, item) in &expected {
                assert_eq!(
                    menu.slot(host, *slot as usize).flatten(),
                    Some(item.clone()),
                    "tools witness chest slot {slot} after reopen"
                );
            }
        }

        self.done.store(true, Ordering::Relaxed);
        self.mark(if reopen() { "reopen" } else { "first open" });
    }

    fn client_tick_post(&self, _host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Relaxed) || !self.done.load(Ordering::Relaxed) {
            return;
        }
        self.mark_client();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_test_host::{TestHost, player_abilities, resolve_all_block_parts};
    use mekanism_tools_mod::client::{
        GLOW_ARMOR_FULL_BRIGHT, GLOW_ARMOR_HUMANOID_TEXTURE, GLOW_ARMOR_LEGGINGS_TEXTURE,
        GlowArmorExtensions, GlowArmorModels, GlowArmorPose, MekanismShieldRenderer,
        SHIELD_RENDERER_ID, UnbakedShield, dye_argb, glow_armor_keys, submit_glow_armor,
    };
    use mod_api::__private::SpecialModelSubmission;
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::prelude::{ItemsHost, KeysHost, PlayersHost, TagsHost};
    use mod_api::testing::{FakeHost, with_mods};
    use mod_api::{
        ArmorLayerPass, ArmorLayerSlot, ArmorModelRef, ArmorTextureRef, BlockEntityDrawContext,
        BlockHit, BlockTransformPreview, ClientItemExtensions, ClientItemExtensionsRegistrar,
        CraftingGrid, CubeListBuilder, EntityLayers, EntityRenderLayer, EquipmentLayer,
        EquipmentLayerType, GameMode, Hand, HostSide, InteractionResult, ItemDisplayContext,
        ItemKey, ItemStackView, JavaString, LayerDefinition, LayerTarget, LoadedMods, LoopContext,
        LoopSide, MeshDefinition, ModEntry, ModelPart, Mods, PartPose, PlayerModel,
        RegistrationContext, ReloadContext, SpecialModelBakeContext, SpecialModelCollector,
        SpecialModelContext, SpecialModelGeometry, SpecialModelQuad, SpecialModelRenderer,
        SpecialModelRendererRegistry, SpecialModelStack, SpecialModelSubmitOptions,
        SpecialModelTints, StockLayer, TagKey, Tags, TagsUpdateCause,
    };
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::num::NonZeroU32;
    use std::sync::{Arc, Mutex};

    static P80_TOOLS_LOCK: Mutex<()> = Mutex::new(());

    fn core_only_mods() -> Mods {
        vec![ModEntry::new("mekanism", Box::new(mekanism::Mekanism))].into()
    }

    fn core_plus_tools_mods() -> Mods {
        vec![
            ModEntry::new("mekanism", Box::new(mekanism::Mekanism)),
            ModEntry::new(
                mekanism_tools_mod::MODID,
                Box::new(mekanism_tools_mod::MekanismTools),
            ),
        ]
        .into()
    }

    fn all_four_mods() -> Mods {
        vec![
            ModEntry::new("mekanism", Box::new(mekanism::Mekanism)),
            ModEntry::new(
                mekanism_generators_mod::MODID,
                Box::new(mekanism_generators_mod::MekanismGenerators),
            ),
            ModEntry::new(
                mekanism_tools_mod::MODID,
                Box::new(mekanism_tools_mod::MekanismTools),
            ),
            ModEntry::new(
                mekanism_additions_mod::MODID,
                Box::new(mekanism_additions_mod::Additions),
            ),
        ]
        .into()
    }

    struct CollectedSnapshot {
        blocks: BTreeSet<String>,
        items: BTreeSet<String>,
        components: BTreeSet<String>,
        crafting_serializers: BTreeSet<String>,
        item_keys: BTreeSet<String>,
        block_keys: BTreeSet<String>,
    }

    fn collect_snapshot(mods: Mods) -> CollectedSnapshot {
        with_mods(mods.clone(), || {
            let recorded = mod_api::testing::run_parts(&mods)
                .expect("production Hooks::register must validate cleanly");
            mod_api::__private::part_tests::install_parts_fixture(&mods)
                .expect("production parts must install cleanly");
            let _guard = mod_api::__private::RegistrationGuard::open();
            let context = RegistrationContext::new();
            let mut blocks = BTreeSet::new();
            let mut items = BTreeSet::new();
            let mut components = BTreeSet::new();

            mod_api::dispatch_blocks(&context, &mut |listen| {
                assert!(listen(&mut |block| {
                    assert!(
                        blocks.insert(block.answer.id.clone()),
                        "duplicate block {}",
                        block.answer.id
                    );
                    Ok(())
                }));
            });
            mod_api::dispatch_items(&context, &mut |listen| {
                assert!(listen(&mut |item| {
                    assert!(
                        items.insert(item.answer.id.clone()),
                        "duplicate item {}",
                        item.answer.id
                    );
                    Ok(())
                }));
            });
            let mut registered_components = Vec::new();
            mod_api::dispatch_component_types(&context, &mut registered_components);
            for ct in registered_components {
                assert!(
                    components.insert(ct.answer.id.clone()),
                    "duplicate component {}",
                    ct.answer.id
                );
            }

            CollectedSnapshot {
                blocks,
                items,
                components,
                crafting_serializers:
                    mod_api::__private::parts_installation::crafting_recipe_kinds()
                        .into_iter()
                        .collect(),
                item_keys: recorded.item_keys().into_iter().map(String::from).collect(),
                block_keys: recorded
                    .block_keys()
                    .into_iter()
                    .map(String::from)
                    .collect(),
            }
        })
    }

    /// 1. Optional-module isolation and composition:
    /// - Core alone: zero `mekanismtools:*`, `mekanismadditions:*`, `mekanismgenerators:*` IDs.
    /// - Core + Tools: all 91 `mekanismtools:*` items (`ToolsItems.java:24-101`),
    ///   `mekanismtools:paxel` crafting serializer, `mekanismtools:hp` component, and ZERO
    ///   `mekanismadditions:*` or `mekanismgenerators:*` IDs.
    /// - All four modules: all four namespaces present together with zero duplicates.
    #[test]
    fn p80_tools_optional_module_isolation_and_four_mod_composition() {
        let _lock = P80_TOOLS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // Core alone: no addon IDs anywhere.
        let core = collect_snapshot(core_only_mods());
        assert!(
            core.items.iter().any(|id| id.starts_with("mekanism:")),
            "core items present"
        );
        for forbidden in [
            "mekanismtools:",
            "mekanismadditions:",
            "mekanismgenerators:",
        ] {
            assert!(
                !core.items.iter().any(|id| id.starts_with(forbidden)),
                "core-alone must not declare {forbidden} items"
            );
            assert!(
                !core.blocks.iter().any(|id| id.starts_with(forbidden)),
                "core-alone must not declare {forbidden} blocks"
            );
            assert!(
                !core.components.iter().any(|id| id.starts_with(forbidden)),
                "core-alone must not declare {forbidden} components"
            );
            assert!(
                !core
                    .crafting_serializers
                    .iter()
                    .any(|id| id.starts_with(forbidden)),
                "core-alone must not register {forbidden} crafting serializers"
            );
        }

        // Core + Tools: Tools present, Additions and Generators completely absent.
        let core_tools = collect_snapshot(core_plus_tools_mods());
        let tools_items: Vec<&str> = core_tools
            .items
            .iter()
            .filter(|id| id.starts_with("mekanismtools:"))
            .map(String::as_str)
            .collect();
        assert_eq!(
            tools_items.len(),
            7 + 6 * 14,
            "ToolsItems.java:24-101 declares 91 items"
        );
        assert!(core_tools.items.contains("mekanismtools:iron_paxel"));
        assert!(core_tools.items.contains("mekanismtools:bronze_shield"));
        assert!(
            core_tools
                .items
                .contains("mekanismtools:refined_glowstone_chestplate")
        );
        assert!(core_tools.components.contains("mekanismtools:hp"));
        assert!(
            core_tools
                .crafting_serializers
                .contains("mekanismtools:paxel")
        );
        for forbidden in ["mekanismadditions:", "mekanismgenerators:"] {
            assert!(
                !core_tools.items.iter().any(|id| id.starts_with(forbidden)),
                "core+tools must not declare {forbidden} items"
            );
            assert!(
                !core_tools.blocks.iter().any(|id| id.starts_with(forbidden)),
                "core+tools must not declare {forbidden} blocks"
            );
            assert!(
                !core_tools
                    .components
                    .iter()
                    .any(|id| id.starts_with(forbidden)),
                "core+tools must not declare {forbidden} components"
            );
            assert!(
                !core_tools
                    .item_keys
                    .iter()
                    .any(|id| id.starts_with(forbidden)),
                "core+tools must not request {forbidden} item keys"
            );
            assert!(
                !core_tools
                    .block_keys
                    .iter()
                    .any(|id| id.starts_with(forbidden)),
                "core+tools must not request {forbidden} block keys"
            );
        }

        // All four modules together: every namespace present cleanly without duplicate IDs.
        let all = collect_snapshot(all_four_mods());
        assert_eq!(
            all.items
                .iter()
                .filter(|id| id.starts_with("mekanismtools:"))
                .count(),
            91
        );
        assert!(all.items.contains("mekanismadditions:dark_red_balloon"));
        assert!(all.blocks.contains("mekanismgenerators:bio_generator"));
        assert!(all.crafting_serializers.contains("mekanismtools:paxel"));
    }

    struct PaxelReloadHost {
        fake: FakeHost,
        keys: Vec<ItemKey>,
        max_damages: HashMap<ItemKey, u32>,
    }

    impl Host for PaxelReloadHost {}
    mod_api::impl_host_areas!(PaxelReloadHost, except(items, keys, tags));

    impl KeysHost for PaxelReloadHost {
        fn item_keys(&self) -> Vec<ItemKey> {
            self.keys.clone()
        }
    }

    impl ItemsHost for PaxelReloadHost {
        fn max_damage(&self, item: ItemKey) -> Option<u32> {
            self.max_damages.get(&item).copied()
        }

        fn item_default_component(&self, item: ItemKey, component: &str) -> Option<Tag> {
            if component == "minecraft:damage" && self.max_damages.contains_key(&item) {
                Some(Tag::Int(0))
            } else {
                None
            }
        }
    }

    impl Tags for PaxelReloadHost {
        fn key(&self, id: &Identifier) -> Option<TagKey> {
            TagsHost::tags(&self.fake).key(id)
        }

        fn item_tag_names(&self) -> Option<Vec<Identifier>> {
            Some(vec![Identifier::parse("c:rods/wooden").unwrap()])
        }
    }

    impl TagsHost for PaxelReloadHost {
        fn tags(&self) -> &dyn Tags {
            self
        }
    }

    impl ReloadContext for PaxelReloadHost {
        fn max_damage(&self, item: ItemKey) -> Option<u32> {
            self.max_damages.get(&item).copied()
        }

        fn item_default_component(&self, item: ItemKey, component: &str) -> Option<Tag> {
            if component == "minecraft:damage" && self.max_damages.contains_key(&item) {
                Some(Tag::Int(0))
            } else {
                None
            }
        }
    }

    struct PaxelLoop {
        rod_tag: TagKey<ItemKey>,
        rods: [ItemKey; 1],
    }

    impl LoopContext for PaxelLoop {
        fn items_in_tag(&self, tag: TagKey<ItemKey>) -> Option<&[ItemKey]> {
            (tag == self.rod_tag).then_some(&self.rods)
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
            unreachable!("PaxelRecipe does not read loaded mods")
        }
    }

    /// Damaged-input paxel crafting (`PaxelRecipe.java:28-65`):
    /// exercises the real registered `mekanismtools:paxel` crafting serializer after
    /// `default_components_bound` on core + Tools.
    #[test]
    fn p80_tools_damaged_input_paxel_recipe_matches_java_durability_transfer() {
        let _lock = P80_TOOLS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mods = core_plus_tools_mods();
        with_mods(mods.clone(), || {
            let recorded = mod_api::testing::run_parts(&mods).expect("core + tools register");
            mod_api::__private::part_tests::install_parts_fixture(&mods)
                .expect("core + tools install");

            let ids = [
                "minecraft:iron_axe",
                "minecraft:iron_pickaxe",
                "minecraft:iron_shovel",
                "minecraft:stick",
                "mekanismtools:iron_paxel",
            ];
            let all_item_ids: BTreeSet<&str> =
                recorded.item_keys().into_iter().chain(ids).collect();
            let mut fake = FakeHost::new();
            fake.registries
                .resolve_items(
                    all_item_ids
                        .into_iter()
                        .map(|id| Identifier::parse(id).unwrap()),
                )
                .unwrap();
            let [axe, pick, shovel, stick, paxel] =
                ids.map(|id| fake.item_key(&Identifier::parse(id).unwrap()).unwrap());
            let rod_tag = TagsHost::tags(&fake)
                .key(&Identifier::parse("c:rods/wooden").unwrap())
                .expect("rod tag key")
                .typed();

            let reload = PaxelReloadHost {
                fake,
                keys: vec![axe, pick, shovel, stick, paxel],
                // Vanilla iron tools: max_damage = 250; MekanismTools iron_paxel: max_damage = 500.
                max_damages: HashMap::from([(axe, 250), (pick, 250), (shovel, 250), (paxel, 500)]),
            };
            mod_api::dispatch_default_components_bound(
                &reload,
                TagsUpdateCause::ServerDataLoad { reload: false },
            );

            let (recipe_type, serializer) =
                mod_api::__private::parts_installation::recipe_serializer("mekanismtools:paxel")
                    .expect("MekanismTools registered mekanismtools:paxel");
            assert_eq!(recipe_type, "minecraft:crafting");

            // Generated `data/mekanismtools/recipe/iron/paxel.json` payload without `type`.
            let recipe_json = r##"{"pattern":["APS"," R "," R "],"key":{"A":"minecraft:iron_axe","P":"minecraft:iron_pickaxe","S":"minecraft:iron_shovel","R":"#c:rods/wooden"},"result":{"id":"mekanismtools:iron_paxel"}}"##;
            let loaded = serializer
                .decode(recipe_json)
                .expect("iron paxel recipe decodes");
            let loop_ctx = PaxelLoop {
                rod_tag,
                rods: [stick],
            };

            let make_grid = |a: ItemStack, p: ItemStack, s: ItemStack, mirrored: bool| {
                let row = if mirrored {
                    [Some(s), Some(p), Some(a)]
                } else {
                    [Some(a), Some(p), Some(s)]
                };
                CraftingGrid::new(
                    3,
                    3,
                    vec![
                        row[0].clone(),
                        row[1].clone(),
                        row[2].clone(),
                        None,
                        Some(ItemStack::of(stick)),
                        None,
                        None,
                        Some(ItemStack::of(stick)),
                        None,
                    ],
                )
                .unwrap()
            };

            // (a) Undamaged inputs -> undamaged iron_paxel (damage absent / 0).
            let full_grid = make_grid(
                ItemStack::of(axe),
                ItemStack::of(pick),
                ItemStack::of(shovel),
                false,
            );
            assert!(loaded.matches(&loop_ctx, full_grid.clone()));
            let full_out = loaded
                .assemble(&loop_ctx, full_grid)
                .expect("undamaged paxel assembles");
            assert_eq!(full_out.item(), paxel);
            assert_eq!(full_out.damage_component().unwrap_or(0), 0);

            // (b) Half-worn inputs (125 damage each on 250 max -> 375/750 = 0.5 -> target 250 -> damage 250).
            let mut half_axe = ItemStack::of(axe);
            let mut half_pick = ItemStack::of(pick);
            let mut half_shovel = ItemStack::of(shovel);
            half_axe.set_damage(125);
            half_pick.set_damage(125);
            half_shovel.set_damage(125);
            let half_grid = make_grid(half_axe, half_pick, half_shovel, false);
            assert!(loaded.matches(&loop_ctx, half_grid.clone()));
            let half_out = loaded
                .assemble(&loop_ctx, half_grid)
                .expect("half-worn paxel assembles");
            assert_eq!(half_out.item(), paxel);
            assert_eq!(half_out.damage_component(), Some(250));

            // (c) Asymmetric worn inputs + mirrored pattern (`SPA`):
            // axe dmg 150 (100 rem), pick dmg 50 (200 rem), shovel dmg 100 (150 rem)
            // => 450/750 = 0.6 => floor(500 * 0.6) = 300 => damage = 500 - 300 = 200.
            let mut asym_axe = ItemStack::of(axe);
            let mut asym_pick = ItemStack::of(pick);
            let mut asym_shovel = ItemStack::of(shovel);
            asym_axe.set_damage(150);
            asym_pick.set_damage(50);
            asym_shovel.set_damage(100);
            let asym_grid = make_grid(asym_axe, asym_pick, asym_shovel, true);
            assert!(loaded.matches(&loop_ctx, asym_grid.clone()));
            let asym_out = loaded
                .assemble(&loop_ctx, asym_grid)
                .expect("mirrored asymmetric paxel assembles");
            assert_eq!(asym_out.damage_component(), Some(200));

            // (d) Unbreakable flag on a worn input still counts its remaining durability
            // (`PaxelRecipe.java:38-41`).
            let mut unbreakable_axe = ItemStack::of(axe);
            unbreakable_axe.set_damage(200); // 50 remaining
            let mut unb_patch = unbreakable_axe
                .components()
                .map(|c| c.as_nbt().clone())
                .unwrap_or_default();
            unb_patch.insert(
                JavaString::from("minecraft:unbreakable"),
                Tag::Compound(mod_api::Compound::new()),
            );
            unbreakable_axe.set_components(unb_patch).unwrap();
            let mut worn_pick = ItemStack::of(pick);
            let mut worn_shovel = ItemStack::of(shovel);
            worn_pick.set_damage(200); // 50 remaining
            worn_shovel.set_damage(200); // 50 remaining
            // total = 150 / 750 = 0.2 -> target = 100 -> damage = 400.
            let unb_grid = make_grid(unbreakable_axe, worn_pick, worn_shovel, false);
            assert!(loaded.matches(&loop_ctx, unb_grid.clone()));
            let unb_out = loaded
                .assemble(&loop_ctx, unb_grid)
                .expect("unbreakable-input paxel assembles");
            assert_eq!(unb_out.damage_component(), Some(400));

            // (e) Near-broken inputs (total_remaining = 1 / 750 -> floor(500 / 750) = 0) => EMPTY.
            let mut dead_axe = ItemStack::of(axe);
            let mut dead_pick = ItemStack::of(pick);
            let mut dead_shovel = ItemStack::of(shovel);
            dead_axe.set_damage(249);
            dead_pick.set_damage(250);
            dead_shovel.set_damage(250);
            let dead_grid = make_grid(dead_axe, dead_pick, dead_shovel, false);
            assert!(
                !loaded.matches(&loop_ctx, dead_grid.clone()),
                "PaxelRecipe.java:57-60 refuses zero-target-durability craft"
            );
            assert_eq!(loaded.assemble(&loop_ctx, dead_grid), None);
        });
    }

    /// Tool transform & permitted denial (`ToolsItems.java:91-101`):
    /// exercises real `Paxel` `ItemPart::use_on` via `mod_api::dispatch_use_on` over `TestHost`
    /// for axe strip, shovel flatten fallback, non-transformable block, Adventure mode denial,
    /// canceled place denial, and client preview.
    #[test]
    fn p80_tools_paxel_transforms_and_permitted_denials_preserve_world_and_durability() {
        let _lock = P80_TOOLS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mods = core_plus_tools_mods();
        with_mods(mods.clone(), || {
            let recorded = mod_api::testing::run_parts(&mods).expect("core + tools register");
            mod_api::__private::part_tests::install_parts_fixture(&mods)
                .expect("core + tools parts");

            let mut declared_blocks = BTreeSet::new();
            {
                let _guard = mod_api::__private::RegistrationGuard::open();
                let ctx = RegistrationContext::new();
                mod_api::dispatch_blocks(&ctx, &mut |listen| {
                    assert!(listen(&mut |block| {
                        declared_blocks.insert(block.answer.id.clone());
                        Ok(())
                    }));
                });
            }
            let item_ids: Vec<&str> = recorded
                .item_keys()
                .into_iter()
                .chain(["mekanismtools:iron_paxel"])
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let block_ids: Vec<&str> = recorded
                .block_keys()
                .into_iter()
                .chain(declared_blocks.iter().map(String::as_str))
                .chain([
                    "minecraft:oak_log",
                    "minecraft:stripped_oak_log",
                    "minecraft:grass_block",
                    "minecraft:dirt_path",
                    "minecraft:stone",
                ])
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            resolve_all_block_parts(&block_ids);
            let mut host = TestHost::default();
            host.fake
                .registries
                .resolve_items(item_ids.iter().map(|id| Identifier::parse(id).unwrap()))
                .unwrap();

            let level = host.fake.level.level();
            let state_of = |host: &TestHost, id: &str| {
                mod_api::__private::block_state_from_ordinal(host.block_key(id).unwrap(), 0)
            };
            let oak_log = state_of(&host, "minecraft:oak_log");
            let stripped_oak_log = state_of(&host, "minecraft:stripped_oak_log");
            let grass_block = state_of(&host, "minecraft:grass_block");
            let dirt_path = state_of(&host, "minecraft:dirt_path");
            let stone = state_of(&host, "minecraft:stone");

            // Script vanilla BlockTransformers.AXE (log strip) and BlockTransformers.SHOVEL (flatten).
            host.sim.scripted_transforms.insert(
                ("minecraft:axe".to_owned(), oak_log),
                BlockTransformPreview::new(
                    stripped_oak_log,
                    "minecraft:item.axe.strip".to_owned(),
                    None,
                    1,
                    String::new(),
                ),
            );
            host.sim.scripted_transforms.insert(
                ("minecraft:shovel".to_owned(), grass_block),
                BlockTransformPreview::new(
                    dirt_path,
                    "minecraft:item.shovel.flatten".to_owned(),
                    None,
                    1,
                    String::new(),
                ),
            );

            let uuid = 0x8001_u128;
            host.fake.join(uuid, 80);
            let player = host.fake.player(uuid).unwrap();
            let player_entity = player.body(&host).expect("joined player body").entity();
            host.player_game_modes.insert(player, GameMode::Survival);

            // Start from the half-worn crafted paxel (damage 250).
            let paxel_key = host
                .item_key(&Identifier::parse("mekanismtools:iron_paxel").unwrap())
                .unwrap();
            let mut paxel = ItemStack::of(paxel_key);
            paxel.set_damage(250);
            host.fake
                .players
                .get_mut(uuid)
                .unwrap()
                .slots
                .insert(0, paxel.clone());

            let log_pos = [10, 64, 10];
            let grass_pos = [11, 64, 10];
            let stone_pos = [12, 64, 10];
            host.block_states_at.insert((level, log_pos), oak_log);
            host.block_states_at.insert((level, grass_pos), grass_block);
            host.block_states_at.insert((level, stone_pos), stone);

            let held_damage = |host: &TestHost| {
                host.fake
                    .players
                    .get(uuid)
                    .unwrap()
                    .slots
                    .get(&0)
                    .unwrap()
                    .damage_component()
            };

            let run_use_on = |host: &mut TestHost, pos: [i32; 3], client: bool| {
                let stack = host
                    .fake
                    .players
                    .get(uuid)
                    .unwrap()
                    .slots
                    .get(&0)
                    .unwrap()
                    .clone();
                let hit = BlockHit::new(
                    [
                        pos[0] as f64 + 0.5,
                        pos[1] as f64 + 1.0,
                        pos[2] as f64 + 0.5,
                    ],
                    [0, 1, 0],
                    false,
                );
                let mut result = None;
                let side = if client {
                    HostSide::Client(host)
                } else {
                    HostSide::Server(host)
                };
                mod_api::dispatch_use_on(
                    side,
                    mod_api::__private::UseOnCall {
                        stack: &stack,
                        pos,
                        face: [0, 1, 0],
                        hand: Hand::Main,
                        hit,
                        player: uuid,
                        player_entity_id: player_entity.id().get() as i32,
                        result: &mut result,
                    },
                );
                result
            };

            // (a) Permitted denial: Adventure mode (!may_build) denies axe strip & leaves block + durability untouched.
            host.player_game_modes.insert(player, GameMode::Adventure);
            assert_eq!(run_use_on(&mut host, log_pos, false), None);
            assert_eq!(host.block_states_at.get(&(level, log_pos)), Some(&oak_log));
            assert_eq!(held_damage(&host), Some(250));

            // (b) Permitted denial: Survival with canceled place denies shovel flatten & leaves block + durability untouched.
            host.player_game_modes.insert(player, GameMode::Survival);
            host.sim.canceled_places.insert((player, grass_pos));
            assert_eq!(run_use_on(&mut host, grass_pos, false), None);
            assert_eq!(
                host.block_states_at.get(&(level, grass_pos)),
                Some(&grass_block)
            );
            assert_eq!(held_damage(&host), Some(250));
            host.sim.canceled_places.remove(&(player, grass_pos));

            // (c) Non-transformable block (stone): neither axe nor shovel matches -> untouched.
            assert_eq!(run_use_on(&mut host, stone_pos, false), None);
            assert_eq!(host.block_states_at.get(&(level, stone_pos)), Some(&stone));
            assert_eq!(held_damage(&host), Some(250));

            // (d) Client preview on oak_log returns Success without mutating block or durability.
            assert_eq!(
                run_use_on(&mut host, log_pos, true),
                Some(InteractionResult::Success)
            );
            assert_eq!(host.block_states_at.get(&(level, log_pos)), Some(&oak_log));
            assert_eq!(held_damage(&host), Some(250));

            // (e) Permitted survival axe strip (`oak_log -> stripped_oak_log`): damage 250 -> 251.
            assert_eq!(
                run_use_on(&mut host, log_pos, false),
                Some(InteractionResult::Success)
            );
            assert_eq!(
                host.block_states_at.get(&(level, log_pos)),
                Some(&stripped_oak_log)
            );
            assert_eq!(held_damage(&host), Some(251));

            // (f) Permitted survival shovel flatten fallback (`grass_block -> dirt_path`): damage 251 -> 252.
            assert_eq!(
                run_use_on(&mut host, grass_pos, false),
                Some(InteractionResult::Success)
            );
            assert_eq!(
                host.block_states_at.get(&(level, grass_pos)),
                Some(&dirt_path)
            );
            assert_eq!(held_damage(&host), Some(252));

            // (g) Explicit Adventure ability override with may_build = false also denies even if mode map absent.
            let mut no_build = player_abilities(false, false);
            no_build.may_build = false;
            host.sim.player_abilities.insert(player, no_build);
            let log_pos_2 = [13, 64, 10];
            host.block_states_at.insert((level, log_pos_2), oak_log);
            assert_eq!(run_use_on(&mut host, log_pos_2, false), None);
            assert_eq!(
                host.block_states_at.get(&(level, log_pos_2)),
                Some(&oak_log)
            );
            assert_eq!(held_damage(&host), Some(252));
        });
    }

    #[derive(Default)]
    struct RecordingBaker {
        batches: Mutex<Vec<Vec<SpecialModelQuad>>>,
    }

    impl SpecialModelBakeContext for RecordingBaker {
        fn bake_model(&self, model: &str) -> Result<SpecialModelGeometry, String> {
            Err(format!("unexpected bake_model({model})"))
        }

        fn bake_geometry(
            &self,
            quads: &[SpecialModelQuad],
        ) -> Result<SpecialModelGeometry, String> {
            let mut batches = self.batches.lock().unwrap();
            let id = batches.len();
            batches.push(quads.to_vec());
            Ok(SpecialModelGeometry::new(id))
        }
    }

    struct SubmittedLayer {
        sprite: String,
        quad_count: usize,
        tint_argb: Option<u32>,
    }

    struct RecordingSubmission<'a> {
        baker: &'a RecordingBaker,
        submitted: Vec<SubmittedLayer>,
    }

    impl SpecialModelSubmission for RecordingSubmission<'_> {
        fn with_pose(
            &mut self,
            _transform: [f32; 12],
            draw: &mut dyn FnMut(&mut SpecialModelCollector<'_>) -> Result<(), String>,
        ) -> Result<(), String> {
            draw(&mut SpecialModelCollector::new(self))
        }

        fn submit_model(
            &mut self,
            geometry: &SpecialModelGeometry,
            tints: SpecialModelTints,
            _options: SpecialModelSubmitOptions,
        ) -> Result<(), String> {
            let id = *geometry
                .downcast_ref::<usize>()
                .ok_or_else(|| "unknown geometry".to_owned())?;
            let batches = self.baker.batches.lock().unwrap();
            let batch = &batches[id];
            let tint_argb = match tints {
                SpecialModelTints::Uniform(argb) => Some(argb),
                _ => None,
            };
            self.submitted.push(SubmittedLayer {
                sprite: batch[0].sprite.clone(),
                quad_count: batch.len(),
                tint_argb,
            });
            Ok(())
        }

        fn submit_stack(
            &mut self,
            _stack: &ItemStack,
            _display: ItemDisplayContext,
        ) -> Result<(), String> {
            Err("unexpected submit_stack".to_owned())
        }
    }

    struct RecordingDraw {
        light: u32,
        draws: Vec<(String, u32)>,
    }

    impl BlockEntityDrawContext for RecordingDraw {
        fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
            Err(mod_api::GuiEntityError::Unavailable)
        }
        fn push(&mut self) {}
        fn pop(&mut self) {}
        fn translate(&mut self, _: [f32; 3]) {}
        fn rotate_about(&mut self, _: [f32; 3], _: f32, _: [f32; 3]) {}
        fn scale(&mut self, _: [f32; 3]) {}
        fn light(&self) -> u32 {
            self.light
        }
        fn set_light(&mut self, light: u32) {
            self.light = light;
        }
        fn model_part(&mut self, _: &ModelPart, sprite: &str, _: u32) -> bool {
            self.draws.push((sprite.to_owned(), self.light));
            true
        }
    }

    fn dummy_humanoid_armor() -> GlowArmorModels {
        let make = || {
            let mut mesh = MeshDefinition::new();
            let root = mesh.root();
            for bone in [
                "head",
                "body",
                "right_arm",
                "left_arm",
                "right_leg",
                "left_leg",
            ] {
                mesh.add_or_replace_child(
                    root,
                    bone,
                    CubeListBuilder::create().add_box([0.0, 0.0, 0.0], [4.0, 4.0, 4.0]),
                    PartPose::ZERO,
                );
            }
            LayerDefinition::create(mesh, 64, 32).bake_root()
        };
        GlowArmorModels {
            helmet: make(),
            chestplate: make(),
            leggings: make(),
            boots: make(),
        }
    }

    /// 4. Selected item/equipment renderers (P34):
    /// - `mekanismtools:shield` special model renderer with two distinct material shields
    ///   (`bronze` and `refined_glowstone`), distinct textures, 12-quad `ShieldModel`, and banner
    ///   pattern layers (`RenderMekanismShieldItem.java:28-83`).
    /// - Refined Glowstone `GlowArmorExtensions` + `GlowArmorLayer` full-bright lighting
    ///   (`GLOW_ARMOR_FULL_BRIGHT = 240 | (240 << 8)`) without hiding `StockLayer::Armor`
    ///   (`ToolsClientRegistration.java:25-32`, `GlowArmor.java:10-29`).
    #[test]
    fn p80_tools_two_material_shields_and_refined_glowstone_armor_lighting() {
        let _lock = P80_TOOLS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mods = all_four_mods();
        with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods)
                .expect("all four mods install");

            // (a) Special model renderer registration via real hook dispatch.
            let mut registry = SpecialModelRendererRegistry::default();
            mod_api::dispatch_register_special_model_renderer(
                &RegistrationContext::new(),
                |listen| registry.register_listener(listen),
            );
            let (renderers, replaced) = registry.into_renderers();
            assert!(replaced.is_empty());
            let shield_id = Identifier::parse(SHIELD_RENDERER_ID).unwrap();
            let (owner, _) = renderers
                .get(&shield_id)
                .expect("mekanismtools:shield registered");
            assert_eq!(*owner, Some(mekanism_tools_mod::MODID));

            // (b) Two distinct material shields: bronze (unpatterned) vs refined_glowstone (patterned).
            let baker = RecordingBaker::default();
            let bronze = MekanismShieldRenderer::bake(
                UnbakedShield::decode_fields(BTreeMap::from([(
                    "texture".to_owned(),
                    "mekanismtools:bronze".to_owned(),
                )]))
                .unwrap(),
                &baker,
            )
            .unwrap();
            let glow = MekanismShieldRenderer::bake(
                UnbakedShield::decode_fields(BTreeMap::from([(
                    "texture".to_owned(),
                    "mekanismtools:refined_glowstone".to_owned(),
                )]))
                .unwrap(),
                &baker,
            )
            .unwrap();
            assert_ne!(bronze.sprite(), glow.sprite());
            assert_eq!(bronze.sprite(), "mekanismtools:entity/shield/bronze");
            assert_eq!(
                glow.sprite(),
                "mekanismtools:entity/shield/refined_glowstone"
            );

            let host = FakeHost::new();
            let one = NonZeroU32::new(1).unwrap();
            let ctx = SpecialModelContext::new(
                ItemDisplayContext::ThirdPersonRightHand,
                Some(10),
                0.5,
                None,
            );
            let tabs = mekanism_tools_mod::registration::tab_items().expect("tab items resolved");
            let bronze_key = tabs.combat[0];
            let glow_key = tabs.combat[1];

            let no_components = |_: &str| None;
            let plain_stack = SpecialModelStack::new(bronze_key, one, &no_components);
            let plain_arg = bronze.extract_argument(&host, &plain_stack, &ctx);
            assert!(!plain_arg.has_patterns());
            let mut plain_sink = RecordingSubmission {
                baker: &baker,
                submitted: Vec::new(),
            };
            bronze
                .submit(
                    &plain_arg,
                    &ctx,
                    &mut SpecialModelCollector::new(&mut plain_sink),
                )
                .unwrap();
            assert_eq!(plain_sink.submitted.len(), 1);
            assert_eq!(
                plain_sink.submitted[0].sprite,
                "mekanismtools:entity/shield/bronze"
            );
            assert_eq!(plain_sink.submitted[0].quad_count, 12);

            let banner_tag = Tag::List(vec![Tag::compound([
                ("pattern", Tag::String("minecraft:creeper".into())),
                ("color", Tag::String("black".into())),
            ])]);
            let patterned_lookup = |id: &str| {
                if id == "minecraft:banner_patterns" {
                    Some(banner_tag.clone())
                } else {
                    None
                }
            };
            let pat_stack = SpecialModelStack::new(glow_key, one, &patterned_lookup);
            let pat_arg = glow.extract_argument(&host, &pat_stack, &ctx);
            assert!(pat_arg.has_patterns());
            let mut pat_sink = RecordingSubmission {
                baker: &baker,
                submitted: Vec::new(),
            };
            glow.submit(
                &pat_arg,
                &ctx,
                &mut SpecialModelCollector::new(&mut pat_sink),
            )
            .unwrap();
            assert_eq!(pat_sink.submitted.len(), 3);
            assert_eq!(
                pat_sink.submitted[0].sprite,
                "mekanismtools:entity/shield/refined_glowstone"
            );
            assert_eq!(pat_sink.submitted[1].sprite, "minecraft:entity/shield/base");
            assert_eq!(pat_sink.submitted[1].tint_argb, Some(dye_argb("white")));
            assert_eq!(
                pat_sink.submitted[2].sprite,
                "minecraft:entity/shield/creeper"
            );
            assert_eq!(pat_sink.submitted[2].tint_argb, Some(dye_argb("black")));

            // (c) Refined Glowstone armour client item extensions & full-bright layer lighting.
            let keys = glow_armor_keys().expect("glow armor keys resolved");
            #[derive(Default)]
            struct RecordedExt {
                items: Vec<ItemKey>,
            }
            impl ClientItemExtensionsRegistrar for RecordedExt {
                fn register_model(
                    &mut self,
                    _: &str,
                    _: &ModelPart,
                ) -> Result<ArmorModelRef, String> {
                    Ok(ArmorModelRef::VANILLA)
                }
                fn register_texture(&mut self, _: &str) -> Result<ArmorTextureRef, String> {
                    Ok(ArmorTextureRef::DEFAULT)
                }
                fn client_item_extensions(
                    &mut self,
                    item: ItemKey,
                    _: Arc<dyn ClientItemExtensions>,
                ) -> Result<(), String> {
                    self.items.push(item);
                    Ok(())
                }
            }
            let mut ext = RecordedExt::default();
            mod_api::dispatch_register_client_item_extensions(
                &RegistrationContext::new(),
                |listen| {
                    assert!(listen(&mut ext));
                },
            );
            for key in keys.all() {
                assert!(
                    ext.items.contains(&key),
                    "missing GlowArmor extension for key {key:?}"
                );
            }

            #[derive(Default)]
            struct RecordedLayers {
                entities: Vec<String>,
                added: Vec<LayerTarget>,
                hidden: Vec<(LayerTarget, StockLayer)>,
            }
            const MODELS: [PlayerModel; 2] = [PlayerModel::Wide, PlayerModel::Slim];
            const ARMOR_STOCK: [StockLayer; 1] = [StockLayer::Armor(
                ArmorLayerSlot::Head,
                ArmorLayerPass::Base,
            )];
            impl EntityLayers for RecordedLayers {
                fn entity_types(&self) -> &[String] {
                    &self.entities
                }
                fn is_living(&self, id: &str) -> bool {
                    matches!(id, "minecraft:zombie" | "minecraft:armor_stand")
                }
                fn player_models(&self) -> &[PlayerModel] {
                    &MODELS
                }
                fn has_mod_renderer(&self, _: &str) -> bool {
                    false
                }
                fn stock_layers(&self, _: &LayerTarget) -> &[StockLayer] {
                    &ARMOR_STOCK
                }
                fn hide(&mut self, target: LayerTarget, layer: StockLayer) -> Result<(), String> {
                    self.hidden.push((target, layer));
                    Ok(())
                }
                fn add(
                    &mut self,
                    target: LayerTarget,
                    _: Arc<dyn EntityRenderLayer>,
                ) -> Result<(), String> {
                    self.added.push(target);
                    Ok(())
                }
            }
            let mut layers = RecordedLayers {
                entities: vec!["minecraft:zombie".into(), "minecraft:armor_stand".into()],
                ..Default::default()
            };
            mod_api::dispatch_register_entity_layers(&RegistrationContext::new(), |listen| {
                assert!(listen(&mut layers));
            });
            assert!(
                layers.hidden.is_empty(),
                "GlowArmorLayer must not hide StockLayer::Armor"
            );
            assert!(
                layers
                    .added
                    .contains(&LayerTarget::Player(PlayerModel::Wide))
            );
            assert!(
                layers
                    .added
                    .contains(&LayerTarget::Entity("minecraft:zombie".into()))
            );

            // GlowArmorLayer draws worn Refined Glowstone pieces at GLOW_ARMOR_FULL_BRIGHT and
            // restores prior draw light afterwards, while skipping non-glowstone pieces.
            let armor_models = dummy_humanoid_armor();
            let mut draw = RecordingDraw {
                light: 0x0000_0040,
                draws: Vec::new(),
            };
            let drawn = submit_glow_armor(
                keys,
                &armor_models,
                [None, Some(keys.chestplate), Some(keys.leggings), None],
                GlowArmorPose::default(),
                None,
                &mut draw,
            );
            assert_eq!(drawn, 2);
            assert_eq!(draw.draws.len(), 2);
            assert_eq!(
                draw.draws[0],
                (
                    GLOW_ARMOR_HUMANOID_TEXTURE.to_owned(),
                    GLOW_ARMOR_FULL_BRIGHT
                )
            );
            assert_eq!(
                draw.draws[1],
                (
                    GLOW_ARMOR_LEGGINGS_TEXTURE.to_owned(),
                    GLOW_ARMOR_FULL_BRIGHT
                )
            );
            assert_eq!(
                draw.light, 0x0000_0040,
                "GlowArmorLayer restores prior draw light after full-bright submit"
            );

            // GlowArmorExtensions returns None (keeps vanilla model/texture) when humanoid armor
            // models have not been baked via model_baking_completed, and does not override non-glowstone.
            let ext_impl = GlowArmorExtensions;
            let chest_stack = ItemStack::of(keys.chestplate);
            let humanoid_layer =
                EquipmentLayer::__new("mekanismtools:refined_glowstone", false, None, false);
            assert_eq!(
                ext_impl.armor_layer_model(
                    &host,
                    &ItemStackView::from_stack(&chest_stack),
                    EquipmentLayerType::Humanoid,
                    &humanoid_layer,
                    0,
                ),
                ArmorModelRef::VANILLA
            );
        });
    }
}
