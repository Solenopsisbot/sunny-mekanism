// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Package P86 — combined four-module package contract, Java-oracle cross-checks, manifest &
//! shipped-resource resolution, and double load–reload–shutdown lifecycle verification.
//!
//! Exercises the production [`ModEntry`] + [`Hooks`] of all four native modules:
//! - `mekanism` ([`mekanism::Mekanism`])
//! - `mekanismgenerators` ([`mekanism_generators_mod::MekanismGenerators`])
//! - `mekanismtools` ([`mekanism_tools_mod::MekanismTools`])
//! - `mekanismadditions` ([`mekanism_additions_mod::Additions`])
//!
//! Set `P86_DUMP_SNAPSHOT=1` to print the exact per-combination counts for audit reporting.

use mekanism::GlobalBlockPos;
use mekanism::base::KeySync;
use mekanism_api::SupportsColorMap;
use mekanism_api::chemical::{self, ids as chemical_ids};
use mekanism_api::datamaps::chemical::attribute::ChemicalFuel;
use mekanism_api::datamaps::ids as map_ids;
use mekanism_api::registries::keys as datapack_keys;
use mekanism_api::text::EnumColor;
use mekanism_test_host::{TestHost, resolve_all_block_parts};
use mod_api::__private::game::{RegistrationContextNew, StandaloneModelRegistration};
use mod_api::prelude::{
    BlockStatesHost, DrawClientHost, EntitiesHost, ItemsHost, KeysHost, MenusClientHost,
    PlayersHost, RecipesClientHost, RecipesHost, ResourcesHost, ServicesClientHost, TagsHost,
};
use mod_api::testing::{self, FakeHost, with_mods};
use mod_api::{
    ArmorModelRef, ArmorTextureRef, Authority, BlockHit, BlockTransformPreview, ClientHost,
    ClientItemExtensions, ClientItemExtensionsRegistrar, ClientReloadHost, ClientSetupContext,
    DataMapsUpdateCause, DatapackCandidate, DatapackEntry, DatapackRegistrySet, GameMode,
    GuiLayerDraw, GuiLayerPlacement, GuiLayerRegistrar, GuiLayerWrapper, Hand, Host, HostSide,
    Identifier, ItemKey, ItemResource, ItemStack, LevelRef, LifecycleContext, MenuScreenOpen,
    ModEntry, ModelError, ModelPart, ModelRef, Mods, PackType, PanelStyle, PlayerRef, Recipe,
    RecipePage, RegistrationContext, ReloadContext, ServerTickPhase, Stack, Tags, TagsUpdateCause,
    Text, TickId, WorldEpoch,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Serializes tests that touch process-wide registration caches or global mod state so the suite
/// passes deterministically under both default parallel execution and `--test-threads=1`.
static CONTRACT_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModuleCombo {
    CoreOnly,
    CorePlusGenerators,
    CorePlusTools,
    CorePlusAdditions,
    AllFour,
}

impl ModuleCombo {
    const ALL: [Self; 5] = [
        Self::CoreOnly,
        Self::CorePlusGenerators,
        Self::CorePlusTools,
        Self::CorePlusAdditions,
        Self::AllFour,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::CoreOnly => "core_only",
            Self::CorePlusGenerators => "core_plus_generators",
            Self::CorePlusTools => "core_plus_tools",
            Self::CorePlusAdditions => "core_plus_additions",
            Self::AllFour => "all_four",
        }
    }

    fn has_generators(self) -> bool {
        matches!(self, Self::CorePlusGenerators | Self::AllFour)
    }

    fn has_tools(self) -> bool {
        matches!(self, Self::CorePlusTools | Self::AllFour)
    }

    fn has_additions(self) -> bool {
        matches!(self, Self::CorePlusAdditions | Self::AllFour)
    }

    fn module_dirs(self) -> Vec<(&'static str, &'static str)> {
        let mut out = vec![("mekanism", "mekanism")];
        if self.has_generators() {
            out.push(("mekanismgenerators", "mekanism-generators-mod"));
        }
        if self.has_tools() {
            out.push(("mekanismtools", "mekanism-tools-mod"));
        }
        if self.has_additions() {
            out.push(("mekanismadditions", "mekanism-additions-mod"));
        }
        out
    }

    fn mods(self) -> Mods {
        let mut entries = vec![ModEntry::new("mekanism", Box::new(mekanism::Mekanism))];
        if self.has_generators() {
            entries.push(ModEntry::new(
                mekanism_generators_mod::MODID,
                Box::new(mekanism_generators_mod::MekanismGenerators),
            ));
        }
        if self.has_tools() {
            entries.push(ModEntry::new(
                mekanism_tools_mod::MODID,
                Box::new(mekanism_tools_mod::MekanismTools),
            ));
        }
        if self.has_additions() {
            entries.push(ModEntry::new(
                mekanism_additions_mod::MODID,
                Box::new(mekanism_additions_mod::Additions),
            ));
        }
        entries.into()
    }
}

type Ids = BTreeSet<String>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PackageSnapshot {
    blocks: Ids,
    items: Ids,
    block_items: Ids,
    block_entities: BTreeMap<String, Vec<String>>,
    general_entities: Ids,
    living_entities: Ids,
    data_entities: Ids,
    shipped_menus: Ids,
    screens: Ids,
    recipe_types: Ids,
    recipe_serializers: BTreeMap<String, String>,
    crafting_serializers: Ids,
    components: Ids,
    criteria_triggers: Ids,
    payloads: Ids,
    commands: Ids,
    datapack_registries: Ids,
    data_maps: BTreeSet<(String, String)>,
    configs: Ids,
    standalone_models: Ids,
    gui_layers: Ids,
    item_extensions: Ids,
    fluid_models: Ids,
}

impl PackageSnapshot {
    fn all_entities(&self) -> Ids {
        self.general_entities
            .iter()
            .chain(self.living_entities.iter())
            .chain(self.data_entities.iter())
            .cloned()
            .collect()
    }

    fn any_namespace_id(&self, prefix: &str) -> Vec<(&'static str, String)> {
        fn push_matching(
            out: &mut Vec<(&'static str, String)>,
            prefix: &str,
            kind: &'static str,
            ids: &Ids,
        ) {
            for id in ids {
                if id.starts_with(prefix) {
                    out.push((kind, id.clone()));
                }
            }
        }
        let mut found = Vec::new();
        push_matching(&mut found, prefix, "block", &self.blocks);
        push_matching(&mut found, prefix, "item", &self.items);
        push_matching(&mut found, prefix, "block_item", &self.block_items);
        for id in self.block_entities.keys() {
            if id.starts_with(prefix) {
                found.push(("block_entity", id.clone()));
            }
        }
        push_matching(&mut found, prefix, "general_entity", &self.general_entities);
        push_matching(&mut found, prefix, "living_entity", &self.living_entities);
        push_matching(&mut found, prefix, "data_entity", &self.data_entities);
        push_matching(&mut found, prefix, "shipped_menu", &self.shipped_menus);
        push_matching(&mut found, prefix, "screen", &self.screens);
        push_matching(&mut found, prefix, "recipe_type", &self.recipe_types);
        for id in self.recipe_serializers.keys() {
            if id.starts_with(prefix) {
                found.push(("recipe_serializer", id.clone()));
            }
        }
        push_matching(
            &mut found,
            prefix,
            "crafting_serializer",
            &self.crafting_serializers,
        );
        push_matching(&mut found, prefix, "component", &self.components);
        push_matching(&mut found, prefix, "payload", &self.payloads);
        push_matching(
            &mut found,
            prefix,
            "datapack_registry",
            &self.datapack_registries,
        );
        for (reg, id) in &self.data_maps {
            if reg.starts_with(prefix) || id.starts_with(prefix) {
                found.push(("data_map", format!("{reg}->{id}")));
            }
        }
        push_matching(
            &mut found,
            prefix,
            "standalone_model",
            &self.standalone_models,
        );
        push_matching(&mut found, prefix, "gui_layer", &self.gui_layers);
        push_matching(&mut found, prefix, "item_extension", &self.item_extensions);
        push_matching(&mut found, prefix, "fluid_model", &self.fluid_models);
        found
    }

    fn dump_summary(&self, label: &str) {
        println!(
            "P86[{label}]: blocks={} items={} block_items={} block_entities={} entities={} \
             (gen={} living={} data={}) menus={} screens={} recipe_types={} \
             recipe_serializers={} crafting_serializers={} components={} triggers={} \
             payloads={} commands={} datapack_registries={} data_maps={} configs={} \
             standalone_models={} gui_layers={} item_extensions={} fluid_models={}",
            self.blocks.len(),
            self.items.len(),
            self.block_items.len(),
            self.block_entities.len(),
            self.all_entities().len(),
            self.general_entities.len(),
            self.living_entities.len(),
            self.data_entities.len(),
            self.shipped_menus.len(),
            self.screens.len(),
            self.recipe_types.len(),
            self.recipe_serializers.len(),
            self.crafting_serializers.len(),
            self.components.len(),
            self.criteria_triggers.len(),
            self.payloads.len(),
            self.commands.len(),
            self.datapack_registries.len(),
            self.data_maps.len(),
            self.configs.len(),
            self.standalone_models.len(),
            self.gui_layers.len(),
            self.item_extensions.len(),
            self.fluid_models.len(),
        );
    }
}

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/ directory")
        .to_path_buf()
}

fn collect_json_ids(ns: &str, kind: &str, crate_dir: &str) -> Ids {
    let root = crates_dir()
        .join(crate_dir)
        .join("data")
        .join(ns)
        .join("sunrise")
        .join(kind);
    let mut out = Ids::new();
    if !root.is_dir() {
        return out;
    }
    fn walk(ns: &str, root: &Path, dir: &Path, out: &mut Ids) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(ns, root, &path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("json") {
                let rel = path.strip_prefix(root).unwrap().with_extension("");
                let id = format!("{ns}:{}", rel.display());
                assert!(out.insert(id.clone()), "duplicate authored {id}");
            }
        }
    }
    walk(ns, &root, &root, &mut out);
    out
}

#[derive(Default)]
struct GuiLayerRecorder {
    ids: Vec<String>,
}

impl GuiLayerRegistrar for GuiLayerRecorder {
    fn register(
        &mut self,
        id: String,
        _placement: GuiLayerPlacement,
        _draw: Box<GuiLayerDraw>,
    ) -> bool {
        self.ids.push(id);
        true
    }

    fn replace_layer(&mut self, id: &str, _draw: Box<GuiLayerDraw>) -> bool {
        self.ids.push(id.to_owned());
        true
    }

    fn wrap_layer(&mut self, id: &str, _wrapper: Box<GuiLayerWrapper>) -> bool {
        self.ids.push(id.to_owned());
        true
    }
}

#[derive(Default)]
struct ItemExtRecorder {
    items: Vec<ItemKey>,
}

impl ClientItemExtensionsRegistrar for ItemExtRecorder {
    fn register_model(&mut self, _id: &str, _part: &ModelPart) -> Result<ArmorModelRef, String> {
        Ok(ArmorModelRef::VANILLA)
    }

    fn register_texture(&mut self, _id: &str) -> Result<ArmorTextureRef, String> {
        Ok(ArmorTextureRef::DEFAULT)
    }

    fn client_item_extensions(
        &mut self,
        item: ItemKey,
        _ext: Arc<dyn ClientItemExtensions>,
    ) -> Result<(), String> {
        self.items.push(item);
        Ok(())
    }
}

fn collect_snapshot(combo: ModuleCombo) -> PackageSnapshot {
    let mods = combo.mods();
    testing::initialize_platform();

    with_mods(mods.clone(), || {
        let recorded =
            testing::run_parts(&mods).expect("production Hooks::register must validate cleanly");
        mod_api::__private::part_tests::install_parts_fixture(&mods)
            .expect("production parts fixture must install cleanly");

        let _guard = mod_api::__private::RegistrationGuard::open();
        let ctx = RegistrationContext::new();

        // 1. Blocks & block items (`Hooks::blocks`)
        let mut blocks = Ids::new();
        let mut block_items = Ids::new();
        mod_api::dispatch_blocks(&ctx, &mut |listen| {
            assert!(listen(&mut |row| {
                let block = row.answer;
                assert!(
                    blocks.insert(block.id.clone()),
                    "duplicate block {}",
                    block.id
                );
                if block.item {
                    assert!(
                        block_items.insert(block.id.clone()),
                        "duplicate block item {}",
                        block.id
                    );
                }
                Ok(())
            }));
        });

        // 2. Standalone items (`Hooks::items`)
        let mut items = Ids::new();
        mod_api::dispatch_items(&ctx, &mut |listen| {
            assert!(listen(&mut |row| {
                let id = row.answer.id;
                assert!(items.insert(id.clone()), "duplicate item {id}");
                assert!(
                    !block_items.contains(&id),
                    "item {id} collides with a block item"
                );
                Ok(())
            }));
        });

        // 3. Block entity types (`Registrar::block_entity_type`)
        let mut block_entities = BTreeMap::new();
        for (_mod_id, decl) in mod_api::__private::block_entity_types() {
            assert!(
                block_entities
                    .insert(decl.id.clone(), decl.blocks.clone())
                    .is_none(),
                "duplicate block entity type {}",
                decl.id
            );
        }

        // 4. Entities (general + living + authored data JSONs)
        let mut general_entities = Ids::new();
        for decl in mod_api::__private::general_entity_type_declarations() {
            assert!(
                general_entities.insert(decl.id.clone()),
                "duplicate general entity {}",
                decl.id
            );
        }
        let mut living_entities = Ids::new();
        for decl in mod_api::__private::living_entity_type_declarations() {
            assert!(
                living_entities.insert(decl.id.clone()),
                "duplicate living entity {}",
                decl.id
            );
            assert!(
                !general_entities.contains(&decl.id),
                "entity {} declared as both general and living",
                decl.id
            );
        }
        let mut data_entities = Ids::new();
        let mut shipped_menus = Ids::new();
        for (ns, crate_dir) in combo.module_dirs() {
            for id in collect_json_ids(ns, "entity_type", crate_dir) {
                assert!(
                    !general_entities.contains(&id) && !living_entities.contains(&id),
                    "data entity {id} duplicates code entity"
                );
                assert!(
                    data_entities.insert(id.clone()),
                    "duplicate data entity {id}"
                );
            }
            for id in collect_json_ids(ns, "menu", crate_dir) {
                assert!(
                    shipped_menus.insert(id.clone()),
                    "duplicate shipped menu {id}"
                );
            }
            // Authored fluid/block JSONs (e.g. packaged world fluids)
            let fluid_dir = crates_dir()
                .join(crate_dir)
                .join("data")
                .join(ns)
                .join("sunrise/fluid");
            if fluid_dir.is_dir() {
                for entry in fs::read_dir(&fluid_dir).unwrap() {
                    let path = entry.unwrap().path();
                    if path.extension().and_then(|s| s.to_str()) != Some("json") {
                        continue;
                    }
                    let stem = path.file_stem().unwrap().to_str().unwrap();
                    let val: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                    if let Some(world) = val.get("world").and_then(Value::as_object) {
                        let qualify = |s: &str| {
                            if s.contains(':') {
                                s.to_owned()
                            } else {
                                format!("{ns}:{s}")
                            }
                        };
                        let block_id = world
                            .get("block")
                            .and_then(Value::as_str)
                            .map(qualify)
                            .unwrap_or_else(|| format!("{ns}:{stem}"));
                        assert!(
                            blocks.insert(block_id.clone()),
                            "duplicate fluid block {block_id}"
                        );
                        if world.get("bucket").and_then(Value::as_bool).unwrap_or(true) {
                            let bucket_id = val
                                .get("bucket_item")
                                .and_then(Value::as_str)
                                .map(qualify)
                                .unwrap_or_else(|| format!("{ns}:{stem}_bucket"));
                            assert!(
                                items.insert(bucket_id.clone()),
                                "duplicate fluid bucket {bucket_id}"
                            );
                        }
                    }
                }
            }
        }

        // 5. Components (`Hooks::component_types`)
        let mut raw_components = Vec::new();
        mod_api::dispatch_component_types(&ctx, &mut raw_components);
        let mut components = Ids::new();
        for entry in raw_components {
            assert!(
                components.insert(entry.answer.id.clone()),
                "duplicate component {}",
                entry.answer.id
            );
        }

        // 6. Recipe types, serializers & crafting serializers
        let recipe_types: Ids = recorded
            .recipe_types()
            .into_iter()
            .map(String::from)
            .collect();
        let recipe_serializers: BTreeMap<String, String> = recorded
            .recipe_serializers()
            .into_iter()
            .map(|(s, t)| (s.to_owned(), t.to_owned()))
            .collect();
        let crafting_serializers: Ids =
            mod_api::__private::parts_installation::crafting_recipe_kinds()
                .into_iter()
                .collect();

        // 7. Criteria triggers (bound directly from carried advancement data in Sunrise)
        let criteria_triggers: Ids = mekanism::criteria::TRIGGERS
            .iter()
            .map(|t| t.id().to_owned())
            .collect();

        // 8. Payloads
        let mut payloads = Ids::new();
        if let Some(installed) = mod_api::__private::game::installed_payloads() {
            for decl in installed.declarations() {
                assert!(
                    payloads.insert(decl.id.0.clone()),
                    "duplicate payload {}",
                    decl.id.0
                );
            }
        }

        // 9. Commands (`Hooks::register_commands`)
        let mut cmd_host = TestHost::default();
        let mut raw_commands = Vec::new();
        mod_api::dispatch_register_commands(&mut cmd_host, &mut raw_commands);
        let mut commands = Ids::new();
        for entry in raw_commands {
            let (desc, _) = mod_api::__private::split_command_registration(entry.answer);
            assert!(
                commands.insert(desc.usage.clone()),
                "duplicate command usage `{}`",
                desc.usage
            );
        }

        // 10. Datapack registries, data maps & configs
        let mut datapack_registries = Ids::new();
        for decl in mod_api::__private::datapack_registry_declarations() {
            assert!(
                datapack_registries.insert(decl.key.clone()),
                "duplicate datapack registry {}",
                decl.key
            );
        }
        let data_maps: BTreeSet<(String, String)> = recorded
            .data_maps()
            .into_iter()
            .map(|(r, id)| (r.to_owned(), id.to_owned()))
            .collect();
        let mut configs = Ids::new();
        for cfg in mod_api::__private::parts_installation::registered_configs() {
            let file = cfg.file.to_string_lossy().into_owned();
            assert!(configs.insert(file.clone()), "duplicate config {file}");
        }

        // 11. Client hooks: screens, standalone models, GUI layers, item extensions, fluid models
        let screens: Ids = recorded
            .menu_types()
            .into_iter()
            .map(String::from)
            .collect();

        let mut raw_standalone = Vec::new();
        mod_api::dispatch_standalone_models(&ctx, &mut raw_standalone);
        let mut standalone_models = Ids::new();
        for entry in raw_standalone {
            let id = match entry.answer {
                StandaloneModelRegistration::File(id) => id,
                StandaloneModelRegistration::Baker(baker) => baker.id,
            };
            assert!(
                standalone_models.insert(id.clone()),
                "duplicate standalone model {id}"
            );
        }

        let mut gui_recorder = GuiLayerRecorder::default();
        mod_api::dispatch_register_gui_layers(&ctx, |listen| {
            assert!(listen(&mut gui_recorder));
        });
        let mut gui_layers = Ids::new();
        for id in gui_recorder.ids {
            assert!(gui_layers.insert(id.clone()), "duplicate GUI layer {id}");
        }

        let mut ext_recorder = ItemExtRecorder::default();
        mod_api::dispatch_register_client_item_extensions(&ctx, |listen| {
            assert!(listen(&mut ext_recorder));
        });
        // Resolve every recorded item key back to its canonical namespaced ID.
        let mut item_extensions = Ids::new();
        for key in ext_recorder.items {
            let id = mod_api::__private::item_key_id(key)
                .unwrap_or_else(|| panic!("unknown ItemKey {key:?} in client item extensions"))
                .to_owned();
            assert!(
                item_extensions.insert(id.clone()),
                "duplicate client item extension for {id}"
            );
        }

        let mut raw_fluids = Vec::new();
        mod_api::dispatch_register_fluid_models(&ctx, &mut raw_fluids);
        let mut fluid_models = Ids::new();
        for model in raw_fluids {
            assert!(
                fluid_models.insert(model.fluid.clone()),
                "duplicate fluid model {}",
                model.fluid
            );
        }

        PackageSnapshot {
            blocks,
            items,
            block_items,
            block_entities,
            general_entities,
            living_entities,
            data_entities,
            shipped_menus,
            screens,
            recipe_types,
            recipe_serializers,
            crafting_serializers,
            components,
            criteria_triggers,
            payloads,
            commands,
            datapack_registries,
            data_maps,
            configs,
            standalone_models,
            gui_layers,
            item_extensions,
            fluid_models,
        }
    })
}

fn assert_disjoint_additive(
    label: &str,
    core: &Ids,
    generators: &Ids,
    tools: &Ids,
    additions: &Ids,
    all: &Ids,
) {
    assert!(
        core.is_subset(generators),
        "{label}: core must be subset of core+generators"
    );
    assert!(
        core.is_subset(tools),
        "{label}: core must be subset of core+tools"
    );
    assert!(
        core.is_subset(additions),
        "{label}: core must be subset of core+additions"
    );
    let d_gen: Ids = generators.difference(core).cloned().collect();
    let d_tools: Ids = tools.difference(core).cloned().collect();
    let d_add: Ids = additions.difference(core).cloned().collect();
    assert!(d_gen.is_disjoint(&d_tools), "{label}: gen & tools overlap");
    assert!(d_gen.is_disjoint(&d_add), "{label}: gen & add overlap");
    assert!(d_tools.is_disjoint(&d_add), "{label}: tools & add overlap");
    let mut union = core.clone();
    union.extend(d_gen);
    union.extend(d_tools);
    union.extend(d_add);
    assert_eq!(
        all, &union,
        "{label}: all_four must equal exact disjoint union of core + each addon delta"
    );
}

#[test]
fn all_five_module_combinations_snapshot_uniqueness_and_isolation() {
    let _lock = CONTRACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dump = std::env::var_os("P86_DUMP_SNAPSHOT").is_some();

    let mut snaps = Vec::new();
    for combo in ModuleCombo::ALL {
        let snap = collect_snapshot(combo);
        if dump {
            snap.dump_summary(combo.label());
        }
        // Core IDs are always present.
        assert!(
            snap.blocks.contains("mekanism:enrichment_chamber"),
            "{}: missing core block",
            combo.label()
        );
        assert!(
            snap.items.contains("mekanism:robit"),
            "{}: missing core item",
            combo.label()
        );
        assert_eq!(snap.criteria_triggers.len(), 12);

        // Strict addon isolation: each addon's namespace appears ONLY when that addon is loaded.
        for (present, prefix) in [
            (combo.has_generators(), "mekanismgenerators:"),
            (combo.has_tools(), "mekanismtools:"),
            (combo.has_additions(), "mekanismadditions:"),
        ] {
            let found = snap.any_namespace_id(prefix);
            if present {
                assert!(
                    !found.is_empty(),
                    "{}: expected {prefix} declarations when addon is enabled",
                    combo.label()
                );
            } else {
                assert!(
                    found.is_empty(),
                    "{}: unexpected {prefix} declarations while addon is omitted: {found:?}",
                    combo.label()
                );
            }
        }

        // Generator `/mek build` subcommands exist ONLY when Generators is enabled.
        for cmd in [
            "mek build turbine [start:block_pos]",
            "mek build turbine empty [start:block_pos]",
            "mek build turbine-mini [start:block_pos]",
            "mek build turbine-mini empty [start:block_pos]",
            "mek build fission [start:block_pos]",
            "mek build fission empty [start:block_pos]",
            "mek build fusion [start:block_pos]",
            "mek build fusion empty [start:block_pos]",
        ] {
            assert_eq!(
                snap.commands.contains(cmd),
                combo.has_generators(),
                "{}: command `{cmd}` presence mismatch",
                combo.label()
            );
        }

        // Every block entity's covered blocks resolve inside the active combination's blocks.
        for (be_id, covered) in &snap.block_entities {
            for block in covered {
                assert!(
                    snap.blocks.contains(block),
                    "{}: block entity `{be_id}` names unregistered block `{block}`",
                    combo.label()
                );
            }
        }

        // 100% screen factory coverage across every module combination (104 core, +16 generators).
        let expected_menus = if combo.has_generators() { 120 } else { 104 };
        assert_eq!(
            snap.shipped_menus.len(),
            expected_menus,
            "{}: shipped menu count mismatch",
            combo.label()
        );
        assert_eq!(
            snap.screens,
            snap.shipped_menus,
            "{}: registered menu screens must exactly match shipped menu JSONs",
            combo.label()
        );

        snaps.push(snap);
    }

    let [core, generators, tools, additions, all] = snaps.as_slice() else {
        unreachable!()
    };

    // Additive composition: all_four == disjoint union of core + each addon's exact delta.
    assert_disjoint_additive(
        "blocks",
        &core.blocks,
        &generators.blocks,
        &tools.blocks,
        &additions.blocks,
        &all.blocks,
    );
    assert_disjoint_additive(
        "items",
        &core.items,
        &generators.items,
        &tools.items,
        &additions.items,
        &all.items,
    );
    assert_disjoint_additive(
        "block_items",
        &core.block_items,
        &generators.block_items,
        &tools.block_items,
        &additions.block_items,
        &all.block_items,
    );
    assert_disjoint_additive(
        "entities",
        &core.all_entities(),
        &generators.all_entities(),
        &tools.all_entities(),
        &additions.all_entities(),
        &all.all_entities(),
    );
    assert_disjoint_additive(
        "shipped_menus",
        &core.shipped_menus,
        &generators.shipped_menus,
        &tools.shipped_menus,
        &additions.shipped_menus,
        &all.shipped_menus,
    );
    assert_disjoint_additive(
        "screens",
        &core.screens,
        &generators.screens,
        &tools.screens,
        &additions.screens,
        &all.screens,
    );
    assert_disjoint_additive(
        "recipe_types",
        &core.recipe_types,
        &generators.recipe_types,
        &tools.recipe_types,
        &additions.recipe_types,
        &all.recipe_types,
    );
    assert_disjoint_additive(
        "crafting_serializers",
        &core.crafting_serializers,
        &generators.crafting_serializers,
        &tools.crafting_serializers,
        &additions.crafting_serializers,
        &all.crafting_serializers,
    );
    assert_disjoint_additive(
        "components",
        &core.components,
        &generators.components,
        &tools.components,
        &additions.components,
        &all.components,
    );
    assert_disjoint_additive(
        "payloads",
        &core.payloads,
        &generators.payloads,
        &tools.payloads,
        &additions.payloads,
        &all.payloads,
    );
    assert_disjoint_additive(
        "commands",
        &core.commands,
        &generators.commands,
        &tools.commands,
        &additions.commands,
        &all.commands,
    );
    assert_disjoint_additive(
        "datapack_registries",
        &core.datapack_registries,
        &generators.datapack_registries,
        &tools.datapack_registries,
        &additions.datapack_registries,
        &all.datapack_registries,
    );
    assert_disjoint_additive(
        "configs",
        &core.configs,
        &generators.configs,
        &tools.configs,
        &additions.configs,
        &all.configs,
    );
    assert_disjoint_additive(
        "standalone_models",
        &core.standalone_models,
        &generators.standalone_models,
        &tools.standalone_models,
        &additions.standalone_models,
        &all.standalone_models,
    );
    assert_disjoint_additive(
        "gui_layers",
        &core.gui_layers,
        &generators.gui_layers,
        &tools.gui_layers,
        &additions.gui_layers,
        &all.gui_layers,
    );
    assert_disjoint_additive(
        "item_extensions",
        &core.item_extensions,
        &generators.item_extensions,
        &tools.item_extensions,
        &additions.item_extensions,
        &all.item_extensions,
    );
    assert_disjoint_additive(
        "fluid_models",
        &core.fluid_models,
        &generators.fluid_models,
        &tools.fluid_models,
        &additions.fluid_models,
        &all.fluid_models,
    );

    let be_keys = |s: &PackageSnapshot| -> Ids { s.block_entities.keys().cloned().collect() };
    assert_disjoint_additive(
        "block_entities",
        &be_keys(core),
        &be_keys(generators),
        &be_keys(tools),
        &be_keys(additions),
        &be_keys(all),
    );
}

#[test]
fn java_oracle_anchors_match_production_four_module_registration() {
    let _lock = CONTRACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let core = collect_snapshot(ModuleCombo::CoreOnly);
    let all = collect_snapshot(ModuleCombo::AllFour);

    // 1. MekanismBlocks.java:205-228 — factories (4 tiers x 9 types = 36), primary/raw resource
    // blocks, and 5 ore families x {stone, deepslate} = 10 ores.
    const TIERS: [&str; 4] = ["basic", "advanced", "elite", "ultimate"];
    const FACTORY_TYPES: [&str; 9] = [
        "smelting",
        "enriching",
        "crushing",
        "compressing",
        "combining",
        "purifying",
        "injecting",
        "infusing",
        "sawing",
    ];
    for tier in TIERS {
        for kind in FACTORY_TYPES {
            let id = format!("mekanism:{tier}_{kind}_factory");
            assert!(core.blocks.contains(&id), "missing factory block {id}");
            assert!(
                core.block_items.contains(&id),
                "missing factory block item {id}"
            );
            assert!(
                core.shipped_menus.contains(&id),
                "missing factory menu JSON {id}"
            );
            assert!(core.screens.contains(&id), "missing factory screen {id}");
        }
    }
    for res in ["osmium", "tin", "lead", "uranium"] {
        for id in [
            format!("mekanism:block_{res}"),
            format!("mekanism:block_raw_{res}"),
        ] {
            assert!(core.blocks.contains(&id), "missing resource block {id}");
            assert!(
                core.block_items.contains(&id),
                "missing resource block item {id}"
            );
        }
    }
    for ore in ["tin", "osmium", "uranium", "fluorite", "lead"] {
        for id in [
            format!("mekanism:{ore}_ore"),
            format!("mekanism:deepslate_{ore}_ore"),
        ] {
            assert!(core.blocks.contains(&id), "missing ore block {id}");
            assert!(
                core.block_items.contains(&id),
                "missing ore block item {id}"
            );
        }
    }

    // 2. MekanismEntityTypes.java:19-30 — `mekanism:flame` (general, 0.5x0.5, fire immune) and
    // `mekanism:robit` (living, 0.6x0.65, fire immune).
    assert!(core.general_entities.contains("mekanism:flame"));
    assert!(core.living_entities.contains("mekanism:robit"));
    with_mods(ModuleCombo::CoreOnly.mods(), || {
        mod_api::__private::part_tests::install_parts_fixture(&ModuleCombo::CoreOnly.mods())
            .unwrap();
        let flame = mod_api::__private::general_entity_type_declarations()
            .iter()
            .find(|d| d.id == "mekanism:flame")
            .expect("mekanism:flame declaration");
        assert_eq!(
            (flame.width, flame.height, flame.fire_immune),
            (0.5, 0.5, true)
        );
        let robit = mod_api::__private::living_entity_type_declarations()
            .iter()
            .find(|d| d.id == "mekanism:robit")
            .expect("mekanism:robit declaration");
        // MekanismEntityTypes.java:27–30 uses MISC and leaves eye height at the
        // vanilla default, computed in float before widening to the SDK's f64.
        assert_eq!(robit.declaration.category, mod_api::MobCategory::Misc);
        assert_eq!(robit.declaration.eye_height, f64::from(0.65_f32 * 0.85_f32));
        assert_eq!(
            (
                robit.declaration.width,
                robit.declaration.height,
                robit.declaration.fire_immune,
            ),
            (f64::from(0.6_f32), f64::from(0.65_f32), true)
        );
    });

    // 3. GeneratorsContainerTypes.java:25-42 — all 16 generator menus & screens present iff
    // `mekanismgenerators` is loaded.
    const GEN_MENUS: [&str; 16] = [
        "mekanismgenerators:bio_generator",
        "mekanismgenerators:gas_burning_generator",
        "mekanismgenerators:heat_generator",
        "mekanismgenerators:industrial_turbine",
        "mekanismgenerators:fission_reactor",
        "mekanismgenerators:fission_reactor_stats",
        "mekanismgenerators:fission_reactor_logic_adapter",
        "mekanismgenerators:fusion_reactor_controller",
        "mekanismgenerators:fusion_reactor_fuel",
        "mekanismgenerators:fusion_reactor_heat",
        "mekanismgenerators:fusion_reactor_logic_adapter",
        "mekanismgenerators:fusion_reactor_stats",
        "mekanismgenerators:solar_generator",
        "mekanismgenerators:advanced_solar_generator",
        "mekanismgenerators:turbine_stats",
        "mekanismgenerators:wind_generator",
    ];
    for menu in GEN_MENUS {
        assert!(!core.shipped_menus.contains(menu));
        assert!(!core.screens.contains(menu));
        assert!(
            all.shipped_menus.contains(menu),
            "missing generator menu JSON {menu}"
        );
        assert!(
            all.screens.contains(menu),
            "missing generator screen {menu}"
        );
    }

    // 4. ToolsItems.java:24-101 — 7 vanilla paxels + 6 Mekanism material families x 14 = 91 items,
    // plus live `PaxelItem::useOn` axe-first then shovel fallback (`ToolsItems.java:91-101`).
    let tools_items: Vec<&String> = all
        .items
        .iter()
        .filter(|id| id.starts_with("mekanismtools:"))
        .collect();
    assert_eq!(
        tools_items.len(),
        7 + 6 * 14,
        "ToolsItems declares 91 items"
    );
    for paxel in [
        "wood",
        "stone",
        "copper",
        "iron",
        "gold",
        "diamond",
        "netherite",
        "bronze",
        "lapis_lazuli",
        "osmium",
        "refined_glowstone",
        "refined_obsidian",
        "steel",
    ] {
        let id = format!("mekanismtools:{paxel}_paxel");
        assert!(all.items.contains(&id), "missing paxel {id}");
    }
    assert!(all.crafting_serializers.contains("mekanismtools:paxel"));
    assert!(all.components.contains("mekanismtools:hp"));

    // Exercise real `PaxelItem::useOn` (`ToolsItems.java:91-101`) through the installed 4-module set.
    let four = ModuleCombo::AllFour.mods();
    with_mods(four.clone(), || {
        let recorded = testing::run_parts(&four).unwrap();
        mod_api::__private::part_tests::install_parts_fixture(&four).unwrap();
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
            .chain(all.blocks.iter().map(String::as_str))
            .chain([
                "minecraft:oak_log",
                "minecraft:stripped_oak_log",
                "minecraft:grass_block",
                "minecraft:dirt_path",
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
        let log_pos = [2, 64, 2];
        let grass_pos = [3, 64, 2];
        let log_state = state_of(&host, "minecraft:oak_log");
        let stripped_state = state_of(&host, "minecraft:stripped_oak_log");
        let grass_state = state_of(&host, "minecraft:grass_block");
        let path_state = state_of(&host, "minecraft:dirt_path");
        host.block_states_at.insert((level, log_pos), log_state);
        host.block_states_at.insert((level, grass_pos), grass_state);
        host.sim.scripted_transforms.insert(
            ("minecraft:axe".to_owned(), log_state),
            BlockTransformPreview::new(
                stripped_state,
                "minecraft:item.axe.strip".to_owned(),
                None,
                1,
                String::new(),
            ),
        );
        host.sim.scripted_transforms.insert(
            ("minecraft:shovel".to_owned(), grass_state),
            BlockTransformPreview::new(
                path_state,
                "minecraft:item.shovel.flatten".to_owned(),
                None,
                1,
                String::new(),
            ),
        );
        let uuid = 77_u128;
        host.fake.join(uuid, 1);
        let player_ref = host.fake.player(uuid).unwrap();
        let player_entity = player_ref.body(&host).expect("joined player body").entity();
        host.player_game_modes
            .insert(player_ref, GameMode::Survival);
        let paxel_id = Identifier::parse("mekanismtools:iron_paxel").unwrap();
        let paxel_key = host.item_key(&paxel_id).unwrap();
        let paxel_stack = ItemStack::of(paxel_key);
        host.fake
            .players
            .get_mut(uuid)
            .unwrap()
            .slots
            .insert(0, paxel_stack.clone());

        let run_use_on = |host: &mut TestHost, pos: [i32; 3]| {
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
            mod_api::dispatch_use_on(
                HostSide::Server(host),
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

        assert!(
            run_use_on(&mut host, log_pos).is_some_and(|r| r.consumes_action()),
            "axe transform on oak_log consumes action"
        );
        assert_eq!(
            host.block_states_at.get(&(level, log_pos)),
            Some(&stripped_state)
        );
        assert!(
            run_use_on(&mut host, grass_pos).is_some_and(|r| r.consumes_action()),
            "shovel fallback on grass_block consumes action"
        );
        assert_eq!(
            host.block_states_at.get(&(level, grass_pos)),
            Some(&path_state)
        );
    });

    // 5. AdditionsItems.java:26-36 — 7 baby spawn eggs + walkie_talkie + 18 EnumColor balloons = 26
    // standalone items, plus 271 blocks (`15 * 18 + 1`) and 9 entities (2 general + 6 living + 1 data).
    let add_items: Vec<&String> = all
        .items
        .iter()
        .filter(|id| id.starts_with("mekanismadditions:"))
        .collect();
    assert_eq!(
        add_items.len(),
        7 + 1 + 18,
        "AdditionsItems declares 7 spawn eggs + walkie_talkie + 18 balloons"
    );
    for baby in [
        "baby_bogged",
        "baby_creeper",
        "baby_enderman",
        "baby_parched",
        "baby_skeleton",
        "baby_stray",
        "baby_wither_skeleton",
    ] {
        let egg = format!("mekanismadditions:{baby}_spawn_egg");
        assert!(all.items.contains(&egg), "missing spawn egg {egg}");
        let entity = format!("mekanismadditions:{baby}");
        assert!(
            all.all_entities().contains(&entity),
            "missing baby entity {entity}"
        );
    }
    assert!(all.items.contains("mekanismadditions:walkie_talkie"));
    for color in [
        "white",
        "orange",
        "magenta",
        "light_blue",
        "yellow",
        "lime",
        "pink",
        "gray",
        "light_gray",
        "cyan",
        "purple",
        "blue",
        "brown",
        "green",
        "red",
        "black",
        "dark_red",
        "aqua",
    ] {
        let balloon = format!("mekanismadditions:{color}_balloon");
        assert!(all.items.contains(&balloon), "missing balloon {balloon}");
    }
    let add_blocks = all
        .blocks
        .iter()
        .filter(|id| id.starts_with("mekanismadditions:"))
        .count();
    assert_eq!(add_blocks, 15 * 18 + 1);
    assert!(all.general_entities.contains("mekanismadditions:balloon"));
    assert!(
        all.general_entities
            .contains("mekanismadditions:obsidian_tnt")
    );
    assert!(all.components.contains("mekanismadditions:walkie_data"));
}

/// Minimal strict TOML key/section parser for `crates/*/sunrise-mod.toml` manifests.
fn parse_manifest_sections(text: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current = String::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current = rest.trim().to_owned();
            sections.entry(current.clone()).or_default();
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim().to_owned();
            let val = value.trim().trim_matches('"').to_owned();
            assert!(
                sections
                    .entry(current.clone())
                    .or_default()
                    .insert(key.clone(), val)
                    .is_none(),
                "duplicate key {key} in section [{current}]"
            );
        }
    }
    sections
}

#[test]
fn manifests_shipped_menus_and_supported_content_resolve_without_dangling_ids() {
    let _lock = CONTRACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // 1. All four `crates/*/sunrise-mod.toml` manifests match expected ID, version, side, [native],
    // and [dependencies].
    let expected_manifests = [
        ("mekanism", "mekanism", None),
        (
            "mekanismgenerators",
            "mekanism-generators-mod",
            Some("^10.8"),
        ),
        ("mekanismtools", "mekanism-tools-mod", Some("=10.8.0")),
        (
            "mekanismadditions",
            "mekanism-additions-mod",
            Some("=10.8.0"),
        ),
    ];
    for (id, crate_dir, expected_dep) in expected_manifests {
        let path = crates_dir().join(crate_dir).join("sunrise-mod.toml");
        let parsed = parse_manifest_sections(&fs::read_to_string(&path).unwrap());
        let root = &parsed[""];
        assert_eq!(root["id"], id, "manifest id mismatch in {}", path.display());
        assert_eq!(
            root["version"],
            "10.8.0",
            "manifest version mismatch in {}",
            path.display()
        );
        assert_eq!(
            root["side"],
            "both",
            "manifest side mismatch in {}",
            path.display()
        );
        let native = &parsed["native"];
        assert_eq!(native["game"], "26.3");
        let rev = &native["sunrise"];
        assert_eq!(rev.len(), 40, "sunrise pin must be 40 hex chars");
        assert!(
            rev.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "sunrise pin must be lowercase hex: {rev}"
        );
        match expected_dep {
            None => assert!(
                !parsed.contains_key("dependencies"),
                "core manifest must not list [dependencies]"
            ),
            Some(req) => assert_eq!(
                parsed["dependencies"]["mekanism"],
                req,
                "addon dependency mismatch in {}",
                path.display()
            ),
        }
    }

    // 2. Every shipped `data/<ns>/sunrise/menu/*.json` parses cleanly, specifies a valid `slots`
    // integer with in-range disjoint `inputs`/`results`, and every shipped menu has a registered
    // screen factory (`104` core + `16` generators = `120 / 120`) that instantiates cleanly
    // against the shipped menu layout. Held B5 Robit workstation menus remain strictly absent.
    let all = collect_snapshot(ModuleCombo::AllFour);
    let mut menu_layouts: BTreeMap<String, (String, usize, usize, usize, usize)> = BTreeMap::new();
    for (ns, crate_dir) in ModuleCombo::AllFour.module_dirs() {
        let menu_dir = crates_dir()
            .join(crate_dir)
            .join("data")
            .join(ns)
            .join("sunrise/menu");
        if !menu_dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&menu_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let stem = path.file_stem().unwrap().to_str().unwrap();
            let menu_id = format!("{ns}:{stem}");
            let value: Value = serde_json::from_slice(&fs::read(&path).unwrap())
                .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            let slots = value["slots"]
                .as_u64()
                .unwrap_or_else(|| panic!("{menu_id} must define integer `slots`"));
            let data_slots = value.get("data_slots").and_then(Value::as_u64).unwrap_or(0) as usize;
            let player_slots = if value
                .get("player_inventory")
                .and_then(Value::as_bool)
                .unwrap_or(true)
            {
                36
            } else {
                0
            };
            let declared_player_slots = value
                .get("player_slots")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let read_indices = |field: &str| -> Vec<u64> {
                value
                    .get(field)
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .map(|v| v.as_u64().expect("menu slot index"))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let inputs = read_indices("inputs");
            let results = read_indices("results");
            for slot in inputs.iter().chain(&results) {
                assert!(*slot < slots, "{menu_id}: slot {slot} >= slots ({slots})");
            }
            for slot in &results {
                assert!(
                    !inputs.contains(slot),
                    "{menu_id}: slot {slot} in both inputs and results"
                );
            }
            menu_layouts.insert(
                menu_id,
                (
                    ns.to_owned(),
                    slots as usize,
                    player_slots,
                    declared_player_slots,
                    data_slots,
                ),
            );
        }
    }
    assert_eq!(
        all.shipped_menus.len(),
        120,
        "104 core + 16 generator menus"
    );
    assert_eq!(
        all.screens, all.shipped_menus,
        "all 120 shipped menu JSONs must have registered menu screen factories"
    );
    for held_b5 in ["mekanism:crafting_robit", "mekanism:repair_robit"] {
        assert!(
            !all.shipped_menus.contains(held_b5),
            "B5 held menu {held_b5} must remain absent on disk"
        );
        assert!(
            !all.screens.contains(held_b5),
            "B5 held menu {held_b5} must remain unregistered"
        );
    }

    // Instantiate every single one of the 120 registered menu screens against its shipped menu
    // layout (`slots`, `player_inventory`, `player_slots`, `data_slots`).
    {
        let four = ModuleCombo::AllFour.mods();
        with_mods(four.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&four).unwrap();
            let host = TestHost::default();
            for (
                index,
                (menu_id, (ns, backing_slots, player_slots, declared_player_slots, data_slots)),
            ) in menu_layouts.iter().enumerate()
            {
                let title = Text::literal(menu_id.as_str());
                let (owner, created) = mod_api::__private::create_menu_screen(
                    &host,
                    MenuScreenOpen {
                        window: (index + 1) as i32,
                        menu: menu_id,
                        block: None,
                        pos: None,
                        title: Some(&title),
                        backing_slots: *backing_slots,
                        player_slots: *player_slots,
                        declared_player_slots: *declared_player_slots,
                        data_slots: *data_slots,
                        extra: &[],
                    },
                )
                .unwrap_or_else(|| panic!("menu screen factory missing for {menu_id}"));
                assert_eq!(
                    owner,
                    ns.as_str(),
                    "wrong screen factory owner for {menu_id}"
                );
                let screen = created
                    .unwrap_or_else(|err| panic!("screen factory panicked for {menu_id}: {err:?}"))
                    .unwrap_or_else(|| {
                        panic!("screen factory refused shipped menu layout for {menu_id}")
                    });
                assert!(
                    screen.layout().width > 0.0 && screen.layout().height > 0.0,
                    "{menu_id}: screen layout must have positive dimensions"
                );
                if menu_id == "mekanism:module_tweaker" {
                    assert_eq!(
                        (screen.layout().width, screen.layout().height),
                        (266.0, 186.0)
                    );
                }
            }
            for held_b5 in ["mekanism:crafting_robit", "mekanism:repair_robit"] {
                assert!(
                    mod_api::__private::create_menu_screen(
                        &host,
                        MenuScreenOpen {
                            window: 999,
                            menu: held_b5,
                            block: None,
                            pos: None,
                            title: None,
                            backing_slots: 0,
                            player_slots: 36,
                            declared_player_slots: 0,
                            data_slots: 0,
                            extra: &[],
                        },
                    )
                    .is_none(),
                    "B5 held menu {held_b5} must have no screen factory"
                );
            }
        });
    }

    // 3. Supported recipe serializers (27 machine types + 5 crafting serializers) & datapack
    // content resolve cleanly with zero dangling IDs.
    assert_eq!(
        all.recipe_types.len(),
        27,
        "27 Mekanism machine recipe types"
    );
    let machine_serializers: Vec<&String> = all
        .recipe_serializers
        .iter()
        .filter_map(|(ser, ty)| (ty != "minecraft:crafting").then_some(ser))
        .collect();
    assert_eq!(
        machine_serializers.len(),
        27,
        "27 Mekanism machine recipe serializers"
    );
    for (ser, ty) in &all.recipe_serializers {
        assert!(
            ty == "minecraft:crafting" || all.recipe_types.contains(ty),
            "serializer {ser} references undeclared recipe type {ty}"
        );
    }
    for kind in [
        "mekanism:mek_data",
        "mekanism:bin_extract",
        "mekanism:bin_insert",
        "mekanism:clear_configuration",
        "mekanismtools:paxel",
    ] {
        assert!(
            all.crafting_serializers.contains(kind),
            "missing crafting serializer {kind}"
        );
    }

    // Decode representative datapack files (`mekanism:chemical` + `mekanismgenerators:deuterium` +
    // `mekanism:robit_skin`) and a real `mekanismtools:paxel` recipe through the installed 4-mod set.
    let four = ModuleCombo::AllFour.mods();
    with_mods(four.clone(), || {
        mod_api::__private::part_tests::install_parts_fixture(&four).unwrap();
        let declarations = mod_api::__private::datapack_registry_declarations();
        let pack_files = vec![
            (
                "data/mekanism/mekanism/chemical/hydrogen.json".to_owned(),
                vec![(
                    "mekanism".to_owned(),
                    include_bytes!("fixtures/registry_reload/data/mekanism/mekanism/chemical/hydrogen.json")
                        .to_vec(),
                )],
            ),
            (
                "data/mekanismgenerators/mekanism/chemical/deuterium.json".to_owned(),
                vec![(
                    "mekanismgenerators".to_owned(),
                    include_bytes!(
                        "fixtures/registry_reload/data/mekanismgenerators/mekanism/chemical/deuterium.json"
                    )
                    .to_vec(),
                )],
            ),
            (
                "data/mekanism/mekanism/robit_skin/robit.json".to_owned(),
                vec![(
                    "mekanism".to_owned(),
                    include_bytes!("fixtures/registry_reload/data/mekanism/mekanism/robit_skin/robit.json")
                        .to_vec(),
                )],
            ),
        ];
        let candidate = DatapackCandidate::build(
            declarations,
            &pack_files,
            &mut mod_api::__private::NoVanillaValueDecoder,
        )
        .expect("four-module datapack fixtures decode cleanly");
        let set = DatapackRegistrySet::from_candidate(candidate);
        let chemicals: Vec<&str> = set.entries(datapack_keys::CHEMICAL).unwrap().collect();
        assert_eq!(
            chemicals,
            ["mekanism:hydrogen", "mekanismgenerators:deuterium"]
        );
        let skins: Vec<&str> = set.entries(datapack_keys::ROBIT_SKINS).unwrap().collect();
        assert_eq!(skins, ["mekanism:robit"]);

        // Decode a real `mekanismtools:paxel` recipe via the installed crafting serializer.
        let (_, paxel_ser) =
            mod_api::__private::parts_installation::recipe_serializer("mekanismtools:paxel")
                .expect("installed mekanismtools:paxel serializer");
        let paxel_json = r#"{
            "type": "mekanismtools:paxel",
            "category": "equipment",
            "key": {
                "A": "minecraft:iron_axe",
                "P": "minecraft:iron_pickaxe",
                "S": "minecraft:iron_shovel",
                "R": "minecraft:stick"
            },
            "pattern": ["APS", " R ", " R "],
            "result": { "count": 1, "id": "mekanismtools:iron_paxel" }
        }"#;
        paxel_ser
            .decode(paxel_json)
            .expect("mekanismtools:paxel recipe decodes cleanly");
    });
}

/// Thin reload + client lifecycle wrapper forwarding published registries, tags, levels, recipes,
/// and data maps to `TestHost` while supplying non-panicking client draw/recipe-panel hooks so
/// every hook across all four modules executes cleanly with zero hook panics.
struct LifecycleReloadHost<'a> {
    inner: &'a TestHost,
    config_dir: PathBuf,
    item_keys: Vec<ItemKey>,
    panel_pages: Vec<Option<RecipePage>>,
}

impl Host for LifecycleReloadHost<'_> {
    fn is_client_side(&self) -> bool {
        self.inner.is_client_side()
    }
}

mod_api::impl_host_areas!(
    LifecycleReloadHost<'_>,
    except(
        tags,
        keys,
        items,
        block_states,
        entities,
        recipes,
        resources
    )
);
mod_api::impl_client_host_areas!(
    LifecycleReloadHost<'_>,
    except(draw, menus, recipes, services)
);

impl TagsHost for LifecycleReloadHost<'_> {
    fn tags(&self) -> &dyn Tags {
        self
    }
}

impl Tags for LifecycleReloadHost<'_> {
    fn item_tag_names(&self) -> Option<Vec<Identifier>> {
        Some(Vec::new())
    }
}

impl KeysHost for LifecycleReloadHost<'_> {
    fn item_keys(&self) -> Vec<ItemKey> {
        self.item_keys.clone()
    }

    fn block_key(&self, id: &str) -> Option<mod_api::BlockKey> {
        self.inner.block_key(id)
    }
}

impl ItemsHost for LifecycleReloadHost<'_> {
    fn item_key(&self, id: &Identifier) -> Option<ItemKey> {
        self.inner.item_key(id)
    }

    fn max_stack_size(&self, key: ItemKey) -> Option<u32> {
        self.inner.max_stack_size(key)
    }

    fn max_damage(&self, key: ItemKey) -> Option<u32> {
        self.inner.max_damage(key)
    }
}

impl BlockStatesHost for LifecycleReloadHost<'_> {
    fn fluid_key(&self, id: &str) -> Option<mod_api::FluidKey> {
        self.inner.fluid_key(id)
    }
}

impl EntitiesHost for LifecycleReloadHost<'_> {
    fn level(&self, dimension: &str) -> Option<LevelRef> {
        self.inner.level(dimension)
    }
}

impl RecipesHost for LifecycleReloadHost<'_> {
    fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
        self.inner.recipes_of_type(kind)
    }
}

impl ResourcesHost for LifecycleReloadHost<'_> {
    fn list_resources(
        &self,
        _pack_type: PackType,
        _directory: &str,
        _suffix: &str,
    ) -> Vec<Identifier> {
        Vec::new()
    }
}

impl DrawClientHost for LifecycleReloadHost<'_> {
    fn bake_layer(&self, _id: &str) -> Option<ModelPart> {
        None
    }
}

impl MenusClientHost for LifecycleReloadHost<'_> {
    fn local_player(&self) -> Option<PlayerRef> {
        self.inner.local_player()
    }
}

impl RecipesClientHost for LifecycleReloadHost<'_> {
    fn panel_recipes(&mut self, _mod_id: &str, page: Option<RecipePage>) {
        self.panel_pages.push(page);
    }

    fn panel_items(&mut self, _mod_id: &str, _items: Vec<Stack>) {}

    fn panel_style(&mut self, _mod_id: &str, _style: PanelStyle) {}
}

impl ServicesClientHost for LifecycleReloadHost<'_> {
    fn render_assets(&self) -> &dyn mod_api::RenderAssets {
        &EmptyRenderAssets
    }
}

struct EmptyRenderAssets;
impl mod_api::RenderAssets for EmptyRenderAssets {
    fn model(&self, _id: &Identifier) -> Result<ModelRef, ModelError> {
        Err(ModelError::UnknownModel)
    }
}

impl ClientHost for LifecycleReloadHost<'_> {}
impl ReloadContext for LifecycleReloadHost<'_> {}
impl ClientReloadHost for LifecycleReloadHost<'_> {}

impl ClientSetupContext for LifecycleReloadHost<'_> {
    fn config_dir(&self) -> &Path {
        &self.config_dir
    }
}

fn publish_datapack_set(host: &mut TestHost, level: LevelRef, set: &DatapackRegistrySet) {
    for registry in [
        datapack_keys::CHEMICAL,
        datapack_keys::ROBIT_SKINS,
        datapack_keys::UPGRADES,
    ] {
        let mut entries = BTreeMap::new();
        for id in set.entries(registry).expect("registry present in set") {
            entries.insert(
                id.to_owned(),
                set.get(registry, id).expect("entry present").clone(),
            );
        }
        host.datapacks.insert((level, registry.to_owned()), entries);
    }
}

fn read_chemical_tint(host: &TestHost, level: LevelRef, id: &str) -> u32 {
    let mut tint = None;
    level
        .datapack_read(
            host,
            datapack_keys::CHEMICAL,
            id,
            &mut |entry: &DatapackEntry| {
                let chem = chemical::decode_chemical_datapack_entry(host, entry)
                    .unwrap_or_else(|e| panic!("decode {id}: {e:?}"));
                tint = Some(chem.tint());
            },
        )
        .unwrap_or_else(|e| panic!("read {id}: {e:?}"));
    tint.expect("chemical decoded")
}

#[test]
fn four_module_double_load_reload_shutdown_leaves_zero_stale_state() {
    let _lock = CONTRACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Capture identical full-registration snapshots across two independent startups first.
    let snap_cycle_1 = collect_snapshot(ModuleCombo::AllFour);
    let snap_cycle_2 = collect_snapshot(ModuleCombo::AllFour);
    assert_eq!(
        snap_cycle_1, snap_cycle_2,
        "repeated four-module startup registration must produce identical snapshots"
    );

    let four = ModuleCombo::AllFour.mods();
    with_mods(four.clone(), || {
        let recorded = testing::run_parts(&four).expect("four-module registration validates");
        mod_api::__private::part_tests::install_parts_fixture(&four)
            .expect("four-module parts install cleanly");
        let declarations = mod_api::__private::datapack_registry_declarations();
        let config_dir = std::env::temp_dir().join("p86_lifecycle_config");
        let resolved_items: Vec<Identifier> = recorded
            .item_keys()
            .into_iter()
            .chain(["minecraft:stone"])
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|id| Identifier::parse(id).unwrap())
            .collect();

        let hydrogen_base =
            include_str!("fixtures/registry_reload/data/mekanism/mekanism/chemical/hydrogen.json");
        let ethene_base =
            include_str!("fixtures/registry_reload/data/mekanism/mekanism/chemical/ethene.json");
        let deuterium_base = include_str!(
            "fixtures/registry_reload/data/mekanismgenerators/mekanism/chemical/deuterium.json"
        );
        let robit_skin =
            include_str!("fixtures/registry_reload/data/mekanism/mekanism/robit_skin/robit.json");

        let cycle_specs = [
            (1_u32, "#ff112233", 0xFF11_2233_u32, 6_i32, 0xA1_u128),
            (2_u32, "#ff445566", 0xFF44_5566_u32, 12_i32, 0xB2_u128),
        ];
        let mut tracked_qio_ids = Vec::new();
        let mut command_snapshots = Vec::new();

        for (cycle, reload_tint_hex, reload_tint_argb, reload_fuel_density, player_uuid) in
            cycle_specs
        {
            let mut fake = FakeHost::new();
            let stone_id = Identifier::parse("minecraft:stone").unwrap();
            fake.registries
                .resolve_items(resolved_items.iter().cloned())
                .unwrap();
            let mut host = TestHost::from(fake);
            host.view_distance = Some(10);
            let level = host.fake.level.level();
            let _player = host.fake.players.join(player_uuid, cycle, level);
            let resolved_item_keys: Vec<ItemKey> = resolved_items
                .iter()
                .filter_map(|id| host.item_key(id))
                .collect();
            let _ = mod_api::__private::take_hook_panics();

            // Clean pre-start assertions: zero residue from any prior cycle.
            assert!(
                mekanism::active_vibrators().read().unwrap().is_empty(),
                "cycle {cycle}: active_vibrators must start empty"
            );
            assert!(
                mekanism_generators_mod::server::registry().is_none(),
                "cycle {cycle}: generators multiblock registry must start unloaded"
            );
            assert_eq!(
                EnumColor::Aqua.packed_color(),
                0xFF00_0000 | EnumColor::Aqua.default_rgb(),
                "cycle {cycle}: EnumColor atlas must start at default RGB"
            );

            // 1. Server startup & level load
            mod_api::dispatch_server_started(&mut host, false);
            mod_api::dispatch_level_load(&mut host, "minecraft:overworld");
            assert_eq!(
                mekanism_generators_mod::server::registry()
                    .expect("generators multiblock registry built on server_started")
                    .kinds()
                    .len(),
                3,
                "cycle {cycle}: turbine, fission, and fusion multiblock kinds registered"
            );

            // Command registration snapshot per cycle (no duplicate commands).
            let mut raw_cmds = Vec::new();
            mod_api::dispatch_register_commands(&mut host, &mut raw_cmds);
            let mut cmds = Ids::new();
            for entry in raw_cmds {
                let (desc, _) = mod_api::__private::split_command_registration(entry.answer);
                assert!(
                    cmds.insert(desc.usage.clone()),
                    "cycle {cycle}: duplicate command `{}`",
                    desc.usage
                );
            }
            command_snapshots.push(cmds);

            // 2. Initial datapack, data-map, tag & default-component load
            let initial_files = vec![
                (
                    "data/mekanism/mekanism/chemical/hydrogen.json".to_owned(),
                    vec![("mekanism".to_owned(), hydrogen_base.as_bytes().to_vec())],
                ),
                (
                    "data/mekanism/mekanism/chemical/ethene.json".to_owned(),
                    vec![("mekanism".to_owned(), ethene_base.as_bytes().to_vec())],
                ),
                (
                    "data/mekanismgenerators/mekanism/chemical/deuterium.json".to_owned(),
                    vec![(
                        "mekanismgenerators".to_owned(),
                        deuterium_base.as_bytes().to_vec(),
                    )],
                ),
                (
                    "data/mekanism/mekanism/robit_skin/robit.json".to_owned(),
                    vec![("mekanism".to_owned(), robit_skin.as_bytes().to_vec())],
                ),
            ];
            let initial_set = DatapackRegistrySet::from_candidate(
                DatapackCandidate::build(
                    declarations,
                    &initial_files,
                    &mut mod_api::__private::NoVanillaValueDecoder,
                )
                .expect("initial datapack load decodes"),
            );
            publish_datapack_set(&mut host, level, &initial_set);
            host.fake.data_maps.set(
                "mekanism:chemical",
                map_ids::CHEMICAL_FUEL,
                &[
                    (
                        chemical_ids::HYDROGEN,
                        ChemicalFuel::new(1, 2).unwrap().to_tag(),
                    ),
                    (
                        chemical_ids::ETHENE,
                        ChemicalFuel::new(1, 8).unwrap().to_tag(),
                    ),
                ],
            );
            {
                let reload_ctx = LifecycleReloadHost {
                    inner: &host,
                    config_dir: config_dir.clone(),
                    item_keys: resolved_item_keys.clone(),
                    panel_pages: Vec::new(),
                };
                mod_api::dispatch_tags_updated(
                    &reload_ctx,
                    TagsUpdateCause::ServerDataLoad { reload: false },
                );
                mod_api::dispatch_data_maps_updated(
                    &reload_ctx,
                    "mekanism:chemical",
                    DataMapsUpdateCause::ServerReload,
                );
                mod_api::dispatch_data_maps_updated(
                    &reload_ctx,
                    "minecraft:item",
                    DataMapsUpdateCause::ServerReload,
                );
                mod_api::dispatch_default_components_bound(
                    &reload_ctx,
                    TagsUpdateCause::ServerDataLoad { reload: false },
                );
            }
            assert_eq!(
                read_chemical_tint(&host, level, chemical_ids::HYDROGEN),
                0xFFFF_FFFF
            );
            assert_eq!(
                ChemicalFuel::get(&host, chemical_ids::ETHENE)
                    .unwrap()
                    .unwrap()
                    .energy_density(),
                8
            );

            // 3. Live `/reload`: override hydrogen tint, drop ethene, update fuel density.
            let reloaded_hydrogen = hydrogen_base.replace("#ffffffff", reload_tint_hex);
            let reloaded_files = vec![
                (
                    "data/mekanism/mekanism/chemical/hydrogen.json".to_owned(),
                    vec![
                        ("mekanism".to_owned(), hydrogen_base.as_bytes().to_vec()),
                        ("overlay".to_owned(), reloaded_hydrogen.as_bytes().to_vec()),
                    ],
                ),
                (
                    "data/mekanismgenerators/mekanism/chemical/deuterium.json".to_owned(),
                    vec![(
                        "mekanismgenerators".to_owned(),
                        deuterium_base.as_bytes().to_vec(),
                    )],
                ),
                (
                    "data/mekanism/mekanism/robit_skin/robit.json".to_owned(),
                    vec![("mekanism".to_owned(), robit_skin.as_bytes().to_vec())],
                ),
            ];
            let reloaded_set = DatapackRegistrySet::from_candidate(
                DatapackCandidate::build(
                    declarations,
                    &reloaded_files,
                    &mut mod_api::__private::NoVanillaValueDecoder,
                )
                .expect("reloaded datapack decodes"),
            );
            let reloaded_chems: Vec<&str> = reloaded_set
                .entries(datapack_keys::CHEMICAL)
                .unwrap()
                .collect();
            assert_eq!(
                reloaded_chems,
                ["mekanism:hydrogen", "mekanismgenerators:deuterium"],
                "cycle {cycle}: reloaded chemical entries must have no duplicates or removed entries"
            );
            publish_datapack_set(&mut host, level, &reloaded_set);
            host.fake.data_maps.set(
                "mekanism:chemical",
                map_ids::CHEMICAL_FUEL,
                &[(
                    chemical_ids::HYDROGEN,
                    ChemicalFuel::new(1, reload_fuel_density).unwrap().to_tag(),
                )],
            );
            {
                let reload_ctx = LifecycleReloadHost {
                    inner: &host,
                    config_dir: config_dir.clone(),
                    item_keys: resolved_item_keys.clone(),
                    panel_pages: Vec::new(),
                };
                mod_api::dispatch_tags_updated(
                    &reload_ctx,
                    TagsUpdateCause::ServerDataLoad { reload: true },
                );
                mod_api::dispatch_data_maps_updated(
                    &reload_ctx,
                    "mekanism:chemical",
                    DataMapsUpdateCause::ServerReload,
                );
            }
            assert_eq!(
                read_chemical_tint(&host, level, chemical_ids::HYDROGEN),
                reload_tint_argb
            );
            assert!(matches!(
                level.datapack_read(
                    &host,
                    datapack_keys::CHEMICAL,
                    chemical_ids::ETHENE,
                    &mut |_| {}
                ),
                Err(mod_api::DatapackReadError::MissingEntry)
            ));
            assert_eq!(
                ChemicalFuel::get(&host, chemical_ids::HYDROGEN)
                    .unwrap()
                    .unwrap()
                    .energy_density(),
                reload_fuel_density
            );
            assert!(
                ChemicalFuel::get(&host, chemical_ids::ETHENE)
                    .unwrap()
                    .is_none()
            );

            // 4. Client setup / reload / world join + tick + per-world state mutations
            {
                let mut client_ctx = LifecycleReloadHost {
                    inner: &host,
                    config_dir: config_dir.clone(),
                    item_keys: resolved_item_keys.clone(),
                    panel_pages: Vec::new(),
                };
                if cycle == 1 {
                    mod_api::dispatch_client_setup(&mut client_ctx);
                }
                mod_api::dispatch_client_resources_reloaded(&client_ctx);
                mod_api::dispatch_client_player_logging_in(
                    &mut client_ctx,
                    cycle as i32,
                    player_uuid,
                );
                mod_api::dispatch_client_level_load(&mut client_ctx, "minecraft:overworld");
                mod_api::dispatch_model_baking_completed(|listen| {
                    listen(&mut client_ctx);
                });
            }

            let tick_ctx: LifecycleContext = mod_api::__private::built::LifecycleContext {
                authority: Authority::IntegratedServer,
                epoch: WorldEpoch::new(cycle as u64),
                tick: TickId::new(1),
            }
            .into();
            mod_api::dispatch_server_tick(
                &mut host,
                &tick_ctx,
                ServerTickPhase::ServerTickStart {
                    world_running: true,
                },
            );
            // Drive the real level hook between tile ticks. Calling tick_level directly
            // would hide a missing subscription and leave both cables as orphans in game.
            {
                use mekanism_api::tier::BaseTier;
                use mekanism_transmitter_blocks::networks::with_level_networks;
                use mekanism_transmitter_blocks::{TransmitterState, TransmitterType, tile};

                let a = [1, 64, 0];
                let b = [2, 64, 0];
                with_level_networks(level, |nets| {
                    for pos in [a, b] {
                        host.signals.insert((level, pos), false);
                        let cable =
                            TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic);
                        nets.join(pos, cable, None);
                    }
                    for pos in [a, b] {
                        nets.tick_tile(&mut host, pos);
                    }
                })
                .unwrap();
                mod_api::dispatch_level_tick_post(HostSide::Server(&mut host), level);
                tile::server_tick(&mut host, level, a).unwrap();
                with_level_networks(level, |nets| {
                    let network = nets.save(a).unwrap().1.network.expect("first cable joined");
                    assert_eq!(nets.save(b).unwrap().1.network, Some(network));
                })
                .unwrap();
            }
            mod_api::dispatch_server_tick(
                &mut host,
                &tick_ctx,
                ServerTickPhase::ServerTickEnd {
                    world_running: true,
                },
            );
            mod_api::dispatch_client_tick_pre(&mut host);
            mod_api::dispatch_client_tick_post(&mut host);

            // Mutate runtime state across core + addons and verify teardown clears every piece.
            mekanism::player_state().set_jetpack_state(player_uuid, true);
            mekanism::key_map().add(player_uuid, KeySync::ASCEND);
            mekanism::active_vibrators()
                .write()
                .unwrap()
                .insert(GlobalBlockPos::new(
                    "minecraft:overworld",
                    [cycle as i32, 64, 0],
                ));
            let stone_key = host.item_key(&stone_id).unwrap();
            let stone_res = ItemResource::of(&ItemStack::new(stone_key, 1).unwrap());
            let qio_uuid = mekanism_qio::global_lookup::instance()
                .get_or_track_uuid(&stone_res)
                .expect("track QIO item");
            tracked_qio_ids.push(qio_uuid);
            EnumColor::Aqua.set_color_from_atlas([10 + cycle as u8, 20, 30]);
            assert_eq!(EnumColor::Aqua.rgb_code(), [10 + cycle as u8, 20, 30]);

            // 5. Client unload + logout -> Additions::reset_client() resets atlas color.
            {
                let mut client_ctx = LifecycleReloadHost {
                    inner: &host,
                    config_dir: config_dir.clone(),
                    item_keys: resolved_item_keys.clone(),
                    panel_pages: Vec::new(),
                };
                mod_api::dispatch_client_level_unload(&mut client_ctx, "minecraft:overworld");
                mod_api::dispatch_client_player_logging_out(&mut client_ctx, None, None);
            }
            assert_eq!(
                EnumColor::Aqua.packed_color(),
                0xFF00_0000 | EnumColor::Aqua.default_rgb(),
                "cycle {cycle}: client logout must reset EnumColor atlas overrides"
            );

            // 6. Server level unload + shutdown -> zero stale state survives.
            mod_api::dispatch_level_unload(&mut host, "minecraft:overworld");
            mekanism_transmitter_blocks::networks::with_level_networks(level, |nets| {
                assert!(nets.save([1, 64, 0]).is_none());
                assert!(nets.save([2, 64, 0]).is_none());
            })
            .unwrap();
            mekanism_transmitter_blocks::networks::forget_level(level);
            mod_api::dispatch_server_stopped(&mut host, false);

            let panics = mod_api::__private::take_hook_panics();
            assert!(
                panics.is_empty(),
                "cycle {cycle}: lifecycle hooks must run without panicking: {panics:?}"
            );

            assert!(
                !mekanism::player_state().is_jetpack_on(player_uuid),
                "cycle {cycle}: player_state must clear on server_stopped"
            );
            assert!(
                !mekanism::key_map().has(player_uuid, KeySync::ASCEND),
                "cycle {cycle}: key_map must clear on server_stopped"
            );
            assert!(
                mekanism::active_vibrators().read().unwrap().is_empty(),
                "cycle {cycle}: active_vibrators must clear on server_stopped"
            );
            assert_eq!(
                mekanism_qio::global_lookup::instance().type_by_uuid(qio_uuid),
                None,
                "cycle {cycle}: QIOGlobalItemLookup must reset on server_stopped"
            );
            assert!(
                mekanism_generators_mod::server::registry().is_none(),
                "cycle {cycle}: generators multiblock registry must clear on server_stopped"
            );
        }

        // Cycle 1 and Cycle 2 registered identical command trees and left zero QIO tracking behind.
        assert_eq!(command_snapshots[0], command_snapshots[1]);
        for uuid in tracked_qio_ids {
            assert_eq!(
                mekanism_qio::global_lookup::instance().type_by_uuid(uuid),
                None
            );
        }
    });
}
