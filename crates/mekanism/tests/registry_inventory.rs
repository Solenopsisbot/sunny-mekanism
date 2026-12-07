// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.
//! Run with `P10_INVENTORY=/path/to/report.json` to keep every comparison, including extras.

use mod_api::{Hooks, ModEntry, Mods, Registrar, RegistrationContext, testing};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

type Ids = BTreeSet<String>;
type Registries = BTreeMap<String, BTreeMap<String, Ids>>;

#[derive(Deserialize)]
struct Expected {
    registries: Registries,
    factory_layouts: Ids,
    block_menus: BTreeMap<String, BTreeMap<String, String>>,
}

const MODULES: [(&str, &str); 4] = [
    ("mekanism", "mekanism"),
    ("mekanismgenerators", "mekanism-generators-mod"),
    ("mekanismtools", "mekanism-tools-mod"),
    ("mekanismadditions", "mekanism-additions-mod"),
];

fn entries() -> Mods {
    vec![
        ModEntry::new("mekanism", Box::new(mekanism::Mekanism)),
        ModEntry::new(
            "mekanismgenerators",
            Box::new(mekanism_generators_mod::MekanismGenerators),
        ),
        ModEntry::new("mekanismtools", Box::new(mekanism_tools_mod::MekanismTools)),
        ModEntry::new(
            "mekanismadditions",
            Box::new(mekanism_additions_mod::Additions),
        ),
    ]
    .into()
}

#[derive(Default)]
struct Events {
    blocks: Ids,
    items: Ids,
    block_items: Ids,
    complete: bool,
}

// Borrow a real startup context and registration guard from run_parts. The active dispatch
// list contains only the production mods; this driver never supplies a content declaration.
struct ContentProbe(Arc<Mutex<Events>>);

#[mod_api::__subscriptions]
impl Hooks for ContentProbe {
    fn register(&self, _: &mut dyn Registrar, cx: &RegistrationContext) {
        let mut seen = self.0.lock().unwrap();
        mod_api::dispatch_blocks(cx, &mut |listen| {
            assert!(listen(&mut |row| {
                let block = row.answer;
                assert!(
                    seen.blocks.insert(block.id.clone()),
                    "duplicate block {}",
                    block.id
                );
                if block.item {
                    seen.block_items.insert(block.id);
                }
                Ok(())
            }));
        });
        mod_api::dispatch_items(cx, &mut |listen| {
            assert!(listen(&mut |row| {
                assert!(
                    seen.items.insert(row.answer.id.clone()),
                    "duplicate item {}",
                    row.answer.id
                );
                Ok(())
            }));
        });
        seen.complete = true;
    }
}

#[derive(Default)]
struct Evidence {
    events: Events,
    recipes: BTreeMap<String, String>,
    recipe_types: Ids,
    screens: Ids,
    keys: BTreeMap<&'static str, Ids>,
    data: BTreeMap<(&'static str, String), String>,
}

impl Evidence {
    fn collect() -> Self {
        let mods = entries();
        testing::initialize_platform();
        let captured = Arc::new(Mutex::new(Events::default()));
        let probe = ModEntry::new("inventory", Box::new(ContentProbe(captured.clone())));
        let recorded = testing::with_dispatch(mods.clone(), || {
            testing::run_parts(&[probe]).expect("content probe");
            testing::run_parts(&mods).expect("production Hooks::register")
        });
        let events = std::mem::take(&mut *captured.lock().unwrap());
        assert!(events.complete, "content callback was interrupted");
        let mut result = Self {
            events,
            recipes: recorded
                .recipe_serializers()
                .into_iter()
                .map(|(s, t)| (s.into(), t.into()))
                .collect(),
            recipe_types: recorded
                .recipe_types()
                .into_iter()
                .map(String::from)
                .collect(),
            screens: recorded
                .menu_types()
                .into_iter()
                .map(String::from)
                .collect(),
            keys: [
                ("block", recorded.block_keys()),
                ("item", recorded.item_keys()),
                ("fluid", recorded.fluid_keys()),
            ]
            .into_iter()
            .map(|(kind, keys)| (kind, keys.into_iter().map(String::from).collect()))
            .collect(),
            ..Self::default()
        };
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for (ns, module) in MODULES {
            let root = crates.join(module).join("data").join(ns).join("sunrise");
            for kind in [
                "block",
                "item",
                "entity_type",
                "menu",
                "fluid",
                "block_entity_type",
            ] {
                let directory = root.join(kind);
                if directory.try_exists().unwrap() {
                    result.read_data(ns, kind, &directory, &directory);
                }
            }
        }
        result
    }

    fn read_data(&mut self, ns: &str, kind: &'static str, root: &Path, dir: &Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                self.read_data(ns, kind, root, &path);
                continue;
            }
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let name = path.strip_prefix(root).unwrap().with_extension("");
            let id = format!("{ns}:{}", name.display());
            let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap())
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            assert!(value.is_object(), "{}", path.display());
            let source = format!("{kind}/{}.json", name.display());
            let mut record = |kind, id| {
                assert!(
                    self.data.insert((kind, id), source.clone()).is_none(),
                    "duplicate {source}"
                );
            };
            match kind {
                "menu" => {
                    assert!(
                        value["slots"].as_u64().is_some(),
                        "{id} layout must specify its slot count"
                    );
                    record("menu", id);
                }
                "entity_type" => record("entity", id),
                "block_entity_type" => record("block_entity", id),
                "fluid" => {
                    if let Some(world) = value["world"].as_object() {
                        let qualify = |s: &str| {
                            if s.contains(':') {
                                s.to_owned()
                            } else {
                                format!("{ns}:{s}")
                            }
                        };
                        let block = world
                            .get("block")
                            .map(|v| qualify(v.as_str().unwrap()))
                            .unwrap_or_else(|| id.clone());
                        record("block", block);
                        if world.get("bucket").is_none_or(|v| v.as_bool().unwrap()) {
                            let bucket = value
                                .get("bucket_item")
                                .map(|v| qualify(v.as_str().unwrap()))
                                .unwrap_or_else(|| format!("{id}_bucket"));
                            record("item", bucket);
                        }
                    }
                }
                "block" => {
                    if value.get("item").is_none_or(|v| v.as_bool().unwrap()) {
                        record("item", id.clone());
                    }
                    record("block", id);
                }
                "item" => record("item", id),
                _ => unreachable!(),
            }
        }
    }
}

#[derive(Debug, Serialize)]
struct Row {
    id: String,
    expected: bool,
    declared: &'static str,
    #[serde(rename = "type")]
    registered_type: Option<String>,
    part: &'static str,
    menu: &'static str,
    data: Option<String>,
    observation: &'static str,
    requested_key: bool,
}

impl Evidence {
    fn ids(&self, kind: &str) -> Ids {
        let mut ids: Ids = self
            .data
            .keys()
            .filter(|(k, _)| *k == kind)
            .map(|(_, id)| id.clone())
            .collect();
        match kind {
            "block" => ids.extend(self.events.blocks.iter().cloned()),
            "item" => {
                ids.extend(self.events.items.iter().cloned());
                ids.extend(self.events.block_items.iter().cloned());
            }
            "menu" => ids.extend(self.screens.iter().cloned()),
            "recipe_serializer" => ids.extend(self.recipes.keys().cloned()),
            _ => {}
        }
        ids
    }

    fn row(
        &self,
        kind: &'static str,
        id: String,
        expected: bool,
        block_item: bool,
        opener: Option<&str>,
    ) -> Row {
        let data = self.data.get(&(kind, id.clone())).cloned();
        let layout = kind == "menu" && data.is_some();
        let screen = kind == "menu" && self.screens.contains(&id);
        let registered_type = self
            .recipes
            .get(&id)
            .filter(|_| kind == "recipe_serializer")
            .cloned();
        let declared = match kind {
            "block" if self.events.blocks.contains(&id) => "BlocksEvent",
            "item" if self.events.items.contains(&id) => "ItemsEvent",
            "item" if self.events.block_items.contains(&id) => "BlocksEvent.item",
            _ if data.is_some() => "data",
            "block" | "item" | "menu" => "absent",
            "recipe_serializer" if registered_type.is_some() => "raw serializer",
            // The recorder has no general entity, block entity or crafting serializer accessor.
            _ => "unknown",
        };
        let no_opener = layout
            && opener.is_some_and(|block| {
                !self.events.blocks.contains(block)
                    && !self.data.contains_key(&("block", block.to_owned()))
            });
        let observation = match (kind, declared) {
            ("menu", _) if no_opener => "layout present, opener block absent",
            ("item", "absent") if block_item => "missing block item",
            (_, "absent") => "missing declaration",
            (_, "unknown") => "unknown",
            _ => "observed",
        };
        Row {
            requested_key: self.keys.get(kind).is_some_and(|keys| keys.contains(&id)),
            id,
            expected,
            declared,
            registered_type,
            part: "unknown",
            menu: match (layout, screen) {
                (true, true) => "layout and screen",
                (true, false) => "layout",
                (false, true) => "screen only",
                _ if kind == "menu" => "absent",
                _ => "n/a",
            },
            data,
            observation,
        }
    }
}

const KINDS: [&str; 6] = [
    "block",
    "item",
    "block_entity",
    "menu",
    "entity",
    "recipe_serializer",
];

#[derive(Serialize)]
struct Registry {
    java_registry: &'static str,
    rows: Vec<Row>,
}

#[test]
fn compare_the_four_production_modules_to_java() {
    let expected: Expected =
        serde_json::from_str(include_str!("fixtures/registry_inventory.json")).unwrap();
    let seen = Evidence::collect();
    let mut report = BTreeMap::new();
    for (ns, _) in MODULES {
        let java = &expected.registries[ns];
        let mut registries = BTreeMap::new();
        for kind in KINDS {
            let mut paths = java[kind].clone();
            if kind == "menu" && ns == "mekanism" {
                // Java opens one factory type. Each port layout has a concrete process and tier.
                assert!(paths.remove("factory"));
                paths.extend(expected.factory_layouts.iter().cloned());
            }
            let prefix = format!("{ns}:");
            let mut all = paths.clone();
            all.extend(
                seen.ids(kind)
                    .iter()
                    .filter_map(|id| id.strip_prefix(&prefix).map(str::to_owned)),
            );
            let rows: Vec<_> = all
                .into_iter()
                .map(|path| {
                    let opener = expected
                        .block_menus
                        .get(ns)
                        .and_then(|menus| menus.get(&path))
                        .or_else(|| {
                            (ns == "mekanism" && expected.factory_layouts.contains(&path))
                                .then_some(&path)
                        })
                        .map(|block| format!("{ns}:{block}"));
                    seen.row(
                        kind,
                        format!("{ns}:{path}"),
                        paths.contains(&path),
                        java["block"].contains(&path),
                        opener.as_deref(),
                    )
                })
                .collect();
            for row in &rows {
                if row.expected
                    && (row.declared == "absent"
                        || row.observation == "layout present, opener block absent")
                {
                    println!("{} {kind} {}", row.id, row.observation);
                }
                if !row.expected {
                    println!("{} {kind} port-only", row.id);
                }
            }
            registries.insert(
                kind,
                Registry {
                    java_registry: if paths.is_empty() {
                        "absent"
                    } else {
                        "present"
                    },
                    rows,
                },
            );
        }
        report.insert(ns, registries);
    }
    if let Some(path) = std::env::var_os("P10_INVENTORY") {
        serde_json::to_writer_pretty(fs::File::create(path).unwrap(), &report).unwrap();
    }
    // Every Tools and Additions item, including block items, comes from these two hooks. A
    // regression in a single generated material or colour is visible without sampling.
    for ns in ["mekanismtools", "mekanismadditions"] {
        for row in &report[ns]["item"].rows {
            assert!(row.expected && row.declared != "absent", "{row:?}");
        }
    }
    assert!(
        seen.events
            .blocks
            .contains("mekanismgenerators:heat_generator")
    );
    assert!(seen.events.blocks.contains("mekanism:enrichment_chamber"));
    assert!(seen.events.items.contains("mekanism:robit"));
    assert_eq!(seen.recipes["mekanism:crushing"], "mekanism:crushing");
    assert!(seen.recipe_types.contains("mekanism:crushing"));
    assert!(
        report["mekanism"]["menu"]
            .rows
            .iter()
            .filter(|r| r.id.ends_with("_factory"))
            .all(|r| r.data.is_some())
    );
    assert!(
        seen.data
            .contains_key(&("entity", "mekanismadditions:baby_skeleton".into()))
    );
}

#[test]
fn omitted_technical_block_missing_item_and_stranded_menu_have_distinct_results() {
    // MekanismBlocks.java: bounding_block is block-only. The sorter has an item and its
    // container uses MekanismBlocks.LOGISTICAL_SORTER (MekanismContainerTypes.java).
    let mut seen = Evidence::default();
    seen.events.blocks.insert("mekanism:steel_casing".into());
    seen.data.insert(
        ("menu", "mekanism:logistical_sorter".into()),
        "menu/logistical_sorter.json".into(),
    );
    assert_eq!(
        seen.row("block", "mekanism:bounding_block".into(), true, false, None)
            .observation,
        "missing declaration"
    );
    assert_eq!(
        seen.row("item", "mekanism:steel_casing".into(), true, true, None)
            .observation,
        "missing block item"
    );
    assert_eq!(
        seen.row(
            "menu",
            "mekanism:logistical_sorter".into(),
            true,
            false,
            Some("mekanism:logistical_sorter")
        )
        .observation,
        "layout present, opener block absent"
    );
}

struct ProbePart;
#[mod_api::sunrise_part]
impl mod_api::BlockPart for ProbePart {}

struct TypeProbe(bool);
#[mod_api::__subscriptions]
impl Hooks for TypeProbe {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        let block = registrar.block_key("probe:machine");
        if self.0 {
            registrar
                .block_entity_type("probe:machine")
                .blocks(&["probe:machine"])
                .build();
            registrar.block_part(block, ProbePart);
        }
    }
}

#[test]
fn requested_key_cannot_observe_a_type_or_part() {
    // Both calls validate. The public recorder's block-key projection is identical across
    // them even though only the second installs a block entity type and a block Part.
    for install in [false, true] {
        let rec =
            testing::run_parts(&[ModEntry::new("probe", Box::new(TypeProbe(install)))]).unwrap();
        assert_eq!(rec.block_keys(), ["probe:machine"]);
    }
}
