// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Package P32: the datapack registries Mekanism installs, read through the game's loader and
//! published set, and reconciled on reload.
//!
//! The fixtures are the real generated files (`fixtures/registry_reload/SOURCE.md`); this test
//! decodes them through the schemas the branch actually installs, then reads them back through the
//! same level handles a machine or the Robit uses. A reload is a second candidate built from the
//! changed and removed files and published into the fixture level: the changed tint and fuel are
//! visible, the removed file is absent, and the entry list holds each id once.
//!
//! The two Java behaviours this cannot reproduce are refused with a typed error instead of a wrong
//! value (B7): a third-party chemical or skin serializer's root-level fields are not in the union
//! schema, so the entry never loads; and a holder-set removal this load cannot resolve is refused
//! before anything replaces the prior value.

use mekanism_api::chemical::{self, Chemical, ids as chemical_ids};
use mekanism_api::datamaps::chemical::attribute::ChemicalFuel;
use mekanism_api::datamaps::holderset::{self, HolderSetSpec, SupportedModulesDataMap};
use mekanism_api::datamaps::ids as map_ids;
use mekanism_api::registries::keys;
use mekanism_api::robit::{self, AdvancementBasedRobitSkin};
use mekanism_api::text::EnumColor;
use mekanism_api::upgrade::{self, Upgrade, UpgradeColor};
use mekanism_test_host::TestHost;
use mod_api::prelude::KeysHost;
use mod_api::testing;
use mod_api::{
    DataMap, DatapackCandidate, DatapackDecodeError, DatapackEntry, DatapackLoadReason,
    DatapackRegistryDeclaration, DatapackRegistrySet, DatapackValue, DatapackVanillaValue, Hooks,
    Identifier, JavaString, LevelRef, ModEntry, Mods, Registrar, RegistrationContext, Tag,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

const MOD_ID: &str = "mekanism";

fn fixture(path: &str) -> &'static str {
    macro_rules! data {
        ($path:literal) => {
            include_str!(concat!("fixtures/registry_reload/", $path))
        };
    }
    match path {
        "chemical/hydrogen.json" => data!("data/mekanism/mekanism/chemical/hydrogen.json"),
        "chemical/ethene.json" => data!("data/mekanism/mekanism/chemical/ethene.json"),
        "chemical/red.json" => data!("data/mekanism/mekanism/chemical/red.json"),
        "generators/deuterium.json" => {
            data!("data/mekanismgenerators/mekanism/chemical/deuterium.json")
        }
        "robit_skin/robit.json" => data!("data/mekanism/mekanism/robit_skin/robit.json"),
        "robit_skin/allay.json" => data!("data/mekanism/mekanism/robit_skin/allay.json"),
        "upgrade/energy.json" => data!("data/mekanism/mekanism/upgrade/energy.json"),
        "upgrade/speed.json" => data!("data/mekanism/mekanism/upgrade/speed.json"),
        "upgrade/muffling.json" => data!("data/mekanism/mekanism/upgrade/muffling.json"),
        "tag/simple_machine.json" => {
            data!("data/mekanism/tags/mekanism/upgrade/upgrade_support/simple_machine.json")
        }
        "tag/default_machine.json" => {
            data!("data/mekanism/tags/mekanism/upgrade/upgrade_support/default_machine.json")
        }
        "data_map/fuel.json" => {
            data!("data/mekanism/data_maps/mekanism/chemical/chemical_attribute_fuel.json")
        }
        "data_map/radioactivity.json" => {
            data!("data/mekanism/data_maps/mekanism/chemical/chemical_attribute_radioactivity.json")
        }
        "data_map/supported_modules.json" => {
            data!("data/mekanism/data_maps/item/supported_modules.json")
        }
        other => panic!("no fixture {other}"),
    }
}

/// A data pack path for one of the fixture files.
fn pack_path(namespace: &str, registry_dir: &str, file: &str) -> String {
    format!("data/{namespace}/{registry_dir}/{file}")
}

/// The registration the core mod performs (`crates/mekanism/src/registration.rs:108-125`):
/// the chemical and skin serializers, the three datapack registry schemas, and the six data maps.
struct Registries;

#[mod_api::__subscriptions]
impl Hooks for Registries {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        mekanism_api::registries::declare_serializers(
            r,
            mekanism_containers::chemical::enum_color_pigment_serializer(),
        );
        mekanism_api::chemical::declare_chemical_datapack_registry(r)
            .expect("mekanism:chemical schema");
        mekanism_api::robit::declare_robit_skin_datapack_registry(r)
            .expect("mekanism:robit_skin schema");
        mekanism_api::upgrade::declare_upgrade_datapack_registry(r)
            .expect("mekanism:upgrade schema");
        mekanism_api::datamaps::register_mekanism_data_maps(r);
    }
}

/// Run `f` with the production schemas and serializer registry installed, as startup does.
fn with_registries<R>(f: impl FnOnce(&[DatapackRegistryDeclaration]) -> R) -> R {
    let mods: Mods = vec![ModEntry::new(MOD_ID, Box::new(Registries))].into();
    testing::with_mods(mods.clone(), || {
        mod_api::__private::part_tests::install_parts_fixture(&mods)
            .expect("the fixture registration installs");
        let declarations = mod_api::__private::datapack_registry_declarations();
        for key in [keys::CHEMICAL, keys::ROBIT_SKINS, keys::UPGRADES] {
            assert!(
                declarations
                    .iter()
                    .any(|declaration| declaration.key == key),
                "the branch declares {key}"
            );
        }
        f(declarations)
    })
}

fn declaration<'a>(
    declarations: &'a [DatapackRegistryDeclaration],
    key: &str,
) -> &'a DatapackRegistryDeclaration {
    declarations
        .iter()
        .find(|declaration| declaration.key == key)
        .unwrap_or_else(|| panic!("no declaration for {key}"))
}

/// Field names in schema order, the contract the carry owner may ship.
fn field_names(declaration: &DatapackRegistryDeclaration) -> Vec<&str> {
    declaration
        .fields
        .iter()
        .map(|field| field.name.as_str())
        .collect()
}

/// One version of every fixture file, the first load's pack.
/// One pack's files: the pack id and its `(path, bytes)` entries.
type PackFiles = (String, Vec<(String, Vec<u8>)>);

fn first_load_files() -> Vec<PackFiles> {
    let files = [
        (
            "mekanism",
            "mekanism/chemical",
            "hydrogen.json",
            fixture("chemical/hydrogen.json"),
        ),
        (
            "mekanism",
            "mekanism/chemical",
            "ethene.json",
            fixture("chemical/ethene.json"),
        ),
        (
            "mekanism",
            "mekanism/chemical",
            "red.json",
            fixture("chemical/red.json"),
        ),
        (
            "mekanismgenerators",
            "mekanism/chemical",
            "deuterium.json",
            fixture("generators/deuterium.json"),
        ),
        (
            "mekanism",
            "mekanism/robit_skin",
            "robit.json",
            fixture("robit_skin/robit.json"),
        ),
        (
            "mekanism",
            "mekanism/robit_skin",
            "allay.json",
            fixture("robit_skin/allay.json"),
        ),
    ];
    files
        .into_iter()
        .map(|(namespace, registry_dir, file, text)| {
            (
                pack_path(namespace, registry_dir, file),
                vec![(MOD_ID.to_owned(), text.as_bytes().to_vec())],
            )
        })
        .collect()
}

/// The three built-in upgrade files. Their `display_name`/`description` are text components, a
/// vanilla value kind the engine decodes; [`NoVanillaValueDecoder`](mod_api::__private::NoVanillaValueDecoder)
/// refuses them (see `docs/gaps/port-p32.md`), so they are not part of the fixture load.
fn upgrade_files() -> Vec<PackFiles> {
    [
        ("energy.json", fixture("upgrade/energy.json")),
        ("speed.json", fixture("upgrade/speed.json")),
        ("muffling.json", fixture("upgrade/muffling.json")),
    ]
    .into_iter()
    .map(|(file, text)| {
        (
            pack_path("mekanism", "mekanism/upgrade", file),
            vec![(MOD_ID.to_owned(), text.as_bytes().to_vec())],
        )
    })
    .collect()
}

fn build(files: &[PackFiles]) -> DatapackRegistrySet {
    let declarations = mod_api::__private::datapack_registry_declarations();
    let candidate = DatapackCandidate::build(
        declarations,
        files,
        &mut mod_api::__private::NoVanillaValueDecoder,
    )
    .unwrap_or_else(|error| panic!("the fixture files decode: {error:?}"));
    DatapackRegistrySet::from_candidate(candidate)
}

/// Publish `set` into `host`'s fixture level, as a load or a `/reload` publishes it.
fn publish(host: &mut TestHost, level: LevelRef, set: &DatapackRegistrySet) {
    for registry in [keys::CHEMICAL, keys::ROBIT_SKINS, keys::UPGRADES] {
        let mut entries = BTreeMap::new();
        for id in set
            .entries(registry)
            .unwrap_or_else(|error| panic!("{registry} is in the set: {error:?}"))
        {
            entries.insert(
                id.to_owned(),
                set.get(registry, id)
                    .unwrap_or_else(|error| panic!("{registry}/{id}: {error:?}"))
                    .clone(),
            );
        }
        host.datapacks.insert((level, registry.to_owned()), entries);
    }
}

fn chemical_ids(set: &DatapackRegistrySet) -> Vec<String> {
    set.entries(keys::CHEMICAL)
        .expect("the chemical registry is in the set")
        .map(str::to_owned)
        .collect()
}

/// Read `id` from the level's published `mekanism:chemical` registry.
fn read_chemical(host: &TestHost, level: LevelRef, id: &str) -> Box<dyn Chemical> {
    let mut decoded = None;
    level
        .datapack_read(host, keys::CHEMICAL, id, &mut |entry: &DatapackEntry| {
            decoded = Some(
                chemical::decode_chemical_datapack_entry(host, entry)
                    .unwrap_or_else(|error| panic!("decoding {id}: {error:?}")),
            );
        })
        .unwrap_or_else(|error| panic!("reading {id}: {error:?}"));
    decoded.unwrap_or_else(|| panic!("{id} decoded"))
}

/// Parse a `data_maps` file's `values` object into the fuel map's NBT rows.
fn fuel_rows(text: &str) -> Vec<(String, Tag)> {
    let document: Value = serde_json::from_str(text).expect("fuel fixture is JSON");
    document["values"]
        .as_object()
        .expect("a values object")
        .iter()
        .map(|(entry, value)| {
            let fuel: ChemicalFuel = serde_json::from_value(value.clone()).expect("a fuel entry");
            (entry.clone(), fuel.to_tag())
        })
        .collect()
}

fn set_fuel(host: &mut TestHost, rows: &[(String, Tag)]) {
    let rows: Vec<(&str, Tag)> = rows
        .iter()
        .map(|(entry, value)| (entry.as_str(), value.clone()))
        .collect();
    host.fake
        .data_maps
        .set("mekanism:chemical", map_ids::CHEMICAL_FUEL, &rows);
}

fn tag_values(text: &str) -> Vec<String> {
    let document: Value = serde_json::from_str(text).expect("tag fixture is JSON");
    document["values"]
        .as_array()
        .expect("a values list")
        .iter()
        .map(|value| value.as_str().expect("a tag member").to_owned())
        .collect()
}

/// Resolve a tag file's `#` references through `files`, as the loader does.
fn resolve_tag(files: &HashMap<&str, Vec<String>>, name: &str) -> Vec<String> {
    let mut resolved = Vec::new();
    for member in files.get(name).into_iter().flatten() {
        match member.strip_prefix('#') {
            Some(reference) => resolved.extend(resolve_tag(files, reference)),
            None => resolved.push(member.clone()),
        }
    }
    resolved
}

#[test]
fn built_in_registry_files_decode_through_the_installed_schemas() {
    with_registries(|declarations| {
        // Exactly the fields the branch installs decide which carried files load. The carry's
        // `CHEMICAL_FIELDS` table must match this list for the basic and pigment serializers.
        assert_eq!(
            field_names(declaration(declarations, keys::CHEMICAL)),
            [
                "type",
                "icon",
                "tint",
                "color_representation",
                "light_level",
                "color"
            ]
        );
        assert_eq!(
            field_names(declaration(declarations, keys::ROBIT_SKINS)),
            ["type", "textures", "custom_model", "advancement"]
        );
        assert_eq!(
            field_names(declaration(declarations, keys::UPGRADES)),
            ["display_name", "description", "color", "max"]
        );

        let set = build(&first_load_files());
        assert_eq!(
            chemical_ids(&set),
            [
                "mekanism:ethene",
                "mekanism:hydrogen",
                "mekanism:red",
                "mekanismgenerators:deuterium"
            ]
        );

        let mut host = TestHost::default();
        let level = host.fake.level.level();
        publish(&mut host, level, &set);

        // `hydrogen.json`: basic, `mekanism:mek_liquid/liquid`, `#ffffffff`, no light.
        let hydrogen = read_chemical(&host, level, "mekanism:hydrogen");
        assert_eq!(
            hydrogen.icon().as_str(),
            "mekanism:mek_liquid/liquid",
            "ChemicalSerializationHelper.java:25-40 decodes the basic fields"
        );
        assert_eq!(hydrogen.tint(), 0xFFFF_FFFF);
        assert_eq!(hydrogen.light_level(), 0);
        assert_eq!(
            hydrogen.serializer_id().as_str(),
            chemical::BASIC_SERIALIZER_ID
        );
        // `ethene.json`'s tint is `#ffeaccf9`; the color representation defaults to it.
        let ethene = read_chemical(&host, level, "mekanism:ethene");
        assert_eq!(ethene.tint(), 0xFFEA_CCF9);
        assert_eq!(ethene.color_representation(), ethene.tint());
        // `red.json` dispatches to the pigment serializer: `color: "red"` and the default icon.
        let red = read_chemical(&host, level, "mekanism:red");
        assert_eq!(
            red.serializer_id().as_str(),
            chemical::ENUM_COLOR_PIGMENT_SERIALIZER_ID
        );
        assert_eq!(red.tint(), 0xFF00_0000 | EnumColor::Red.default_rgb());
        assert_eq!(red.icon().as_str(), "mekanism:mek_chemical/pigment/base");

        // RobitSkinSerializationHelper.java:25-40: the basic and advancement-based skins.
        let mut robit = None;
        level
            .datapack_read(&host, keys::ROBIT_SKINS, "mekanism:robit", &mut |entry| {
                robit = Some(robit::decode_registered_robit_skin(&host, entry).unwrap());
            })
            .expect("mekanism:robit is published");
        let robit = robit.expect("the basic skin decodes");
        assert_eq!(
            robit
                .textures()
                .iter()
                .map(Identifier::as_str)
                .collect::<Vec<_>>(),
            ["mekanism:robit", "mekanism:robit2"]
        );
        assert!(robit.custom_model().is_none());

        let mut allay = None;
        level
            .datapack_read(&host, keys::ROBIT_SKINS, "mekanism:allay", &mut |entry| {
                allay = Some(robit::decode_registered_robit_skin(&host, entry).unwrap());
            })
            .expect("mekanism:allay is published");
        let allay = allay.expect("the advancement-based skin decodes");
        assert_eq!(
            allay.custom_model().map(Identifier::as_str),
            Some("mekanism:robit/robit_allay")
        );
        assert_eq!(
            allay
                .as_any()
                .downcast_ref::<AdvancementBasedRobitSkin>()
                .expect("an advancement-based skin")
                .advancement()
                .as_str(),
            "minecraft:husbandry/allay_deliver_item_to_player"
        );

        // `upgrade/*.json`, in the shape the engine hands a decoded entry: the two text
        // components arrive as `Vanilla(TextComponent)` (the file load itself needs the engine's
        // decoder; the separate test below asserts that refusal).
        let upgrade = |name: &str, color: &str, max: i64, expected_key: &str| {
            let text = mod_api::Text::translate(expected_key, Vec::new());
            let entry = DatapackEntry {
                values: vec![
                    (
                        "display_name".to_owned(),
                        DatapackValue::Vanilla(Box::new(DatapackVanillaValue::TextComponent {
                            text: Box::new(text.clone()),
                        })),
                    ),
                    (
                        "description".to_owned(),
                        DatapackValue::Vanilla(Box::new(DatapackVanillaValue::TextComponent {
                            text: Box::new(mod_api::Text::translate(
                                format!("{expected_key}.description"),
                                Vec::new(),
                            )),
                        })),
                    ),
                    ("color".to_owned(), DatapackValue::Text(color.to_owned())),
                    ("max".to_owned(), DatapackValue::Int(max)),
                ],
            };
            let upgrade = Upgrade::from_datapack_entry(&entry)
                .unwrap_or_else(|error| panic!("decoding {name}: {error:?}"));
            assert_eq!(
                &upgrade.display_name().content,
                &mod_api::text::TextContent::Translatable {
                    key: expected_key.to_owned(),
                    fallback: None,
                    arguments: Vec::new(),
                },
                "{name}"
            );
            upgrade
        };
        let energy = upgrade("mekanism:energy", "lime", 8, "upgrade.mekanism.energy");
        assert_eq!(energy.max(), 8);
        assert_eq!(energy.color(), UpgradeColor::Enum(EnumColor::BrightGreen));
        assert_eq!(
            upgrade("mekanism:speed", "red", 8, "upgrade.mekanism.speed").max(),
            8
        );
        let muffling = upgrade(
            "mekanism:muffling",
            "light_blue",
            1,
            "upgrade.mekanism.muffling",
        );
        assert_eq!(muffling.max(), 1);
        assert_eq!(muffling.color(), UpgradeColor::Enum(EnumColor::Indigo));
    });
}

#[test]
fn the_upgrade_registry_waits_for_the_engines_text_component_decoder() {
    // A text component is a vanilla value kind the engine decodes when a world loads
    // (`native_datapack_values_common.rs:385,452`). No engine decoder is reachable from a mod
    // test (`VanillaValueDecoder` is `mod_api::__private`; its only test implementation is the
    // crate-internal stub), so the built-in upgrade files cannot load here. Assert the exact
    // refusal instead of silently leaving the registry out (`docs/gaps/port-p32.md`).
    with_registries(|declarations| {
        let error = DatapackCandidate::build(
            declarations,
            &upgrade_files(),
            &mut mod_api::__private::NoVanillaValueDecoder,
        )
        .expect_err("a text-component field keeps the upgrade registry out of a mod-side load");
        assert_eq!(error.registry, keys::UPGRADES);
        assert_eq!(error.entry, "mekanism:energy");
        assert_eq!(
            error.reason,
            DatapackLoadReason::Decode(DatapackDecodeError::InvalidVanillaValue {
                field: "display_name".into(),
                reason: "vanilla value kinds require an engine decoder".into(),
            })
        );
    });
}

#[test]
fn reload_sees_a_changed_tint_a_changed_fuel_and_a_removed_file() {
    with_registries(|_| {
        let mut host = TestHost::default();
        let level = host.fake.level.level();
        let first = build(&first_load_files());
        publish(&mut host, level, &first);
        set_fuel(&mut host, &fuel_rows(fixture("data_map/fuel.json")));

        assert_eq!(
            read_chemical(&host, level, "mekanism:hydrogen").tint(),
            0xFFFF_FFFF
        );
        // `chemical_attribute_fuel.json`: ethene 8/mB, hydrogen 2/mB.
        assert_eq!(
            ChemicalFuel::get(&host, chemical_ids::ETHENE)
                .expect("the fuel map is readable")
                .expect("ethene is a fuel")
                .energy_density(),
            8
        );

        // The reload: a higher pack changes hydrogen's tint, ethene's file is gone, and the fuel
        // map changes ethene's density and drops hydrogen's entry.
        let changed_hydrogen = fixture("chemical/hydrogen.json").replace("#ffffffff", "#ff123456");
        let mut files = first_load_files();
        files.retain(|(path, _)| !path.ends_with("chemical/ethene.json"));
        let hydrogen_path = pack_path("mekanism", "mekanism/chemical", "hydrogen.json");
        for (path, versions) in &mut files {
            if *path == hydrogen_path {
                versions.push(("addon".to_owned(), changed_hydrogen.as_bytes().to_vec()));
            }
        }
        let reloaded = build(&files);

        // The override wins: one hydrogen entry, not two, and it carries the addon's tint.
        assert_eq!(
            chemical_ids(&reloaded),
            [
                "mekanism:hydrogen",
                "mekanism:red",
                "mekanismgenerators:deuterium"
            ]
        );
        publish(&mut host, level, &reloaded);
        assert_eq!(
            read_chemical(&host, level, "mekanism:hydrogen").tint(),
            0xFF12_3456
        );
        // The removed file is gone: the entry does not resolve and the resource read refuses.
        assert!(matches!(
            level.datapack_read(&host, keys::CHEMICAL, "mekanism:ethene", &mut |_| {}),
            Err(mod_api::DatapackReadError::MissingEntry)
        ));
        assert_eq!(
            mekanism_util::chemical::get_resource(
                &host,
                level,
                &Identifier::parse(chemical_ids::ETHENE).unwrap(),
            )
            .expect("the registry is readable"),
            None
        );

        let mut fuel = fuel_rows(fixture("data_map/fuel.json"));
        fuel.retain(|(entry, _)| entry.as_str() != chemical_ids::HYDROGEN);
        for (entry, value) in &mut fuel {
            if entry.as_str() == chemical_ids::ETHENE {
                *value = ChemicalFuel::new(10, 4).unwrap().to_tag();
            }
        }
        set_fuel(&mut host, &fuel);
        assert_eq!(
            ChemicalFuel::get(&host, chemical_ids::ETHENE)
                .expect("the replaced fuel map is readable")
                .expect("ethene is still a fuel")
                .energy_density(),
            4
        );
        assert!(
            ChemicalFuel::get(&host, chemical_ids::HYDROGEN)
                .expect("the replaced fuel map is readable")
                .is_none(),
            "the removed fuel entry disappears"
        );
    });
}

#[test]
fn an_addon_serializers_root_level_fields_are_refused_before_dispatch() {
    with_registries(|declarations| {
        // A built-in entry decodes (the schema check the integrated checker runs first).
        let chemical = declaration(declarations, keys::CHEMICAL);
        assert!(
            chemical
                .decode_entry(fixture("chemical/hydrogen.json"))
                .is_ok()
        );

        // ChemicalSerializationHelper.java:25 dispatches a chemical's `type`; a serializer's own
        // root-level fields are not in the union schema, so the file fails to load at all rather
        // than silently losing the field.
        let extra = chemical
            .decode_entry(
                r##"{"type":"addon:gas","icon":"addon:gas","tint":"#ffabcdef","density":5}"##,
            )
            .expect_err("an undeclared root field is refused");
        assert_eq!(
            extra,
            DatapackDecodeError::UnknownField {
                field: "density".into()
            }
        );

        // Same for RobitSkinSerializationHelper.java:25.
        let skins = declaration(declarations, keys::ROBIT_SKINS);
        assert!(skins.decode_entry(fixture("robit_skin/robit.json")).is_ok());
        let extra = skins
            .decode_entry(r#"{"type":"addon:skin","textures":["addon:idle"],"glow":true}"#)
            .expect_err("an undeclared root field is refused");
        assert_eq!(
            extra,
            DatapackDecodeError::UnknownField {
                field: "glow".into()
            }
        );

        // An entry whose fields fit the union but whose `type` names no installed serializer is a
        // typed decode refusal, not a fallback to a built-in chemical.
        let entry = chemical
            .decode_entry(r##"{"type":"addon:gas","icon":"addon:gas","tint":"#ffabcdef"}"##)
            .expect("the union schema accepts the fields");
        let host = TestHost::default();
        let error = match chemical::decode_chemical_datapack_entry(&host, &entry) {
            Ok(_) => panic!("no addon serializer is installed"),
            Err(error) => error,
        };
        assert!(
            matches!(error, chemical::ChemicalError::InvalidData(ref message)
                if message.contains("unknown serializer addon:gas")),
            "{error:?}"
        );
    });
}

#[test]
fn supported_module_layers_merge_and_unresolved_partial_removal_is_refused() {
    let document: Value = serde_json::from_str(fixture("data_map/supported_modules.json"))
        .expect("the supported modules fixture is JSON");
    let values = document["values"].as_object().expect("a values object");

    // A data map merges the *values* two packs give the same item entry. `DataMapHolderSetMerger
    // .java:31-40` unions two immediately resolvable values as a direct set, in first-seen order.
    let energy = "mekanism:energy_unit";
    let first = Tag::String(JavaString::from(energy));
    let armor = Tag::List(
        values["#mekanism:module_containers/armor"]
            .as_array()
            .expect("the armor value is a list")
            .iter()
            .map(|member| Tag::String(JavaString::from(member.as_str().unwrap())))
            .collect(),
    );
    let merged = holderset::merge_holder_set_tags(&first, &armor).expect("the values merge");
    assert_eq!(
        HolderSetSpec::from_tag(&merged),
        Some(HolderSetSpec::Direct(vec![
            "mekanism:energy_unit".into(),
            "mekanism:laser_dissipation_unit".into(),
            "mekanism:radiation_shielding_unit".into(),
        ]))
    );

    // A tag-valued layer is not immediately resolvable, so the union becomes an `OrHolderSet`
    // (line 35): the direct layer plus the pack's module tag, with no duplicated member.
    let pack = Tag::String(JavaString::from("#mekanism:extra_modules"));
    let union = holderset::merge_holder_set_tags(&merged, &pack).expect("the tag layer merges");
    assert!(
        matches!(HolderSetSpec::from_tag(&union), Some(HolderSetSpec::Or(ref parts)) if parts.len() == 2)
    );
    let members = HolderSetSpec::from_tag(&union)
        .unwrap()
        .members(&mut |name| {
            (name.as_str() == "mekanism:extra_modules").then(|| {
                vec![
                    Identifier::parse("mekanism:laser_dissipation_unit").unwrap(),
                    Identifier::parse("mekanism:radiation_shielding_unit").unwrap(),
                ]
            })
        })
        .expect("the tag layer resolves");
    assert_eq!(
        members.iter().map(Identifier::as_str).collect::<Vec<_>>(),
        [
            "mekanism:energy_unit",
            "mekanism:laser_dissipation_unit",
            "mekanism:radiation_shielding_unit"
        ]
    );

    // Java's DataMapHolderSetRemover.java:31-39 iterates the resolved value and drops one member.
    let context = MapTags(
        Identifier::parse("minecraft:item").unwrap(),
        HashMap::from([(
            "mekanism:extra_modules".to_owned(),
            vec![
                "mekanism:laser_dissipation_unit".to_owned(),
                "mekanism:radiation_shielding_unit".to_owned(),
            ],
        )]),
    );
    let removed = SupportedModulesDataMap
        .remove_partial(
            &context,
            &Identifier::parse("minecraft:netherite_helmet").unwrap(),
            &pack,
            &Tag::String(JavaString::from("mekanism:radiation_shielding_unit")),
        )
        .expect("the resolved removal applies")
        .expect("one member remains");
    assert_eq!(
        HolderSetSpec::from_tag(&removed),
        Some(HolderSetSpec::Direct(vec![
            "mekanism:laser_dissipation_unit".into(),
        ]))
    );

    // A tag the load cannot resolve is refused, so the engine keeps the prior value (B7).
    let unresolved = Tag::String("#addon:absent".into());
    let error = SupportedModulesDataMap
        .remove_partial(
            &context,
            &Identifier::parse("minecraft:netherite_helmet").unwrap(),
            &unresolved,
            &first,
        )
        .expect_err("an unresolvable removal is refused");
    assert!(error.contains("addon:absent"), "{error}");

    // A merged `neoforge:or` value is a compound the context cannot iterate, so the removal is
    // refused rather than stored as a difference the load would later mis-evaluate.
    let error = SupportedModulesDataMap
        .remove_partial(
            &context,
            &Identifier::parse("minecraft:netherite_helmet").unwrap(),
            &union,
            &first,
        )
        .expect_err("a compound value is refused");
    assert!(error.contains("resolve"), "{error}");
}

/// The tags one load resolves, for [`mod_api::DataMapContext`]'s removal reads.
struct MapTags(Identifier, HashMap<String, Vec<String>>);

impl mod_api::DataMapContext for MapTags {
    fn registry(&self) -> &Identifier {
        &self.0
    }
    fn contains_entry(&self, registry: &Identifier, entry: &Identifier) -> bool {
        match registry.as_str() {
            "minecraft:item" => entry.as_str() == "minecraft:netherite_helmet",
            keys::MODULES => matches!(
                entry.as_str(),
                "mekanism:energy_unit"
                    | "mekanism:laser_dissipation_unit"
                    | "mekanism:radiation_shielding_unit"
            ),
            _ => false,
        }
    }
    fn tag_members(&self, registry: &Identifier, tag: &Identifier) -> Option<Vec<Identifier>> {
        if registry.as_str() != keys::MODULES {
            return None;
        }
        self.1.get(tag.as_str()).map(|members| {
            members
                .iter()
                .map(|member| Identifier::parse(member).expect("fixture tag member"))
                .collect()
        })
    }
}

#[test]
fn upgrade_support_tags_match_the_shipped_files_and_follow_a_reload() {
    // The eleven tags are compiled in until a machine can read the registry tag per lookup
    // (`docs/gaps/port-p32.md`); assert the table against the files it was written from.
    let simple = tag_values(fixture("tag/simple_machine.json"));
    let compiled = |tag: &str| {
        upgrade::tag_members(tag).map(|members| {
            members
                .iter()
                .map(|member| member.to_string())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(
        compiled("mekanism:upgrade_support/simple_machine"),
        Some(simple.clone())
    );

    let mut files: HashMap<&str, Vec<String>> = HashMap::new();
    files.insert("mekanism:upgrade_support/simple_machine", simple.clone());
    files.insert(
        "mekanism:upgrade_support/default_machine",
        tag_values(fixture("tag/default_machine.json")),
    );
    let default = resolve_tag(&files, "mekanism:upgrade_support/default_machine");
    assert_eq!(
        default,
        [
            "mekanism:energy",
            "mekanism:speed",
            "mekanism:muffling",
            "mekanism:xp_containment"
        ]
    );
    assert_eq!(
        compiled("mekanism:upgrade_support/default_machine"),
        Some(default.clone())
    );
    // A pack's own tag is not in the table, so a caller keeps its behaviour.
    assert_eq!(compiled("addon:own_tag"), None);

    // The live read a reload reconciles (`Holder#is(TagKey)`): the membership follows the
    // published tag set, and an entry the new set does not register is unknown.
    let mut host = TestHost::default();
    let energy = Identifier::parse("mekanism:energy").unwrap();
    host.registry_entry_tags
        .entry(keys::UPGRADES.to_owned())
        .or_default()
        .entry(energy.to_string())
        .or_default()
        .insert("mekanism:upgrade_support/simple_machine".into());
    let entry = host
        .registry_entry(keys::UPGRADES, energy.as_str())
        .expect("the energy entry is registered");
    assert_eq!(
        host.registry_entry_in_tag(&entry, "mekanism:upgrade_support/simple_machine"),
        Some(true)
    );
    assert_eq!(
        host.registry_entry_in_tag(&entry, "mekanism:upgrade_support/default_machine"),
        Some(false)
    );
    host.registry_entry_tags
        .get_mut(keys::UPGRADES)
        .unwrap()
        .get_mut(energy.as_str())
        .unwrap()
        .clear();
    host.registry_entry_tags
        .get_mut(keys::UPGRADES)
        .unwrap()
        .get_mut(energy.as_str())
        .unwrap()
        .insert("mekanism:upgrade_support/default_machine".into());
    assert_eq!(
        host.registry_entry_in_tag(&entry, "mekanism:upgrade_support/simple_machine"),
        Some(false)
    );
    assert_eq!(
        host.registry_entry_in_tag(&entry, "mekanism:upgrade_support/default_machine"),
        Some(true)
    );
}

#[test]
fn chemical_attribute_maps_decode_the_shipped_rows() {
    // The carried files are the schema's own tests: every row deserializes and re-encodes.
    let fuel = fuel_rows(fixture("data_map/fuel.json"));
    assert_eq!(fuel.len(), 2);
    let ethene = fuel
        .iter()
        .find(|(entry, _)| entry.as_str() == chemical_ids::ETHENE)
        .expect("ethene is in the file")
        .1
        .clone();
    assert_eq!(
        ChemicalFuel::from_tag(&ethene),
        Some(ChemicalFuel::new(10, 8).unwrap())
    );

    let document: Value =
        serde_json::from_str(fixture("data_map/radioactivity.json")).expect("JSON");
    let plutonium = &document["values"]["mekanism:plutonium"];
    let radioactivity: mekanism_api::datamaps::chemical::attribute::ChemicalRadioactivity =
        serde_json::from_value(plutonium.clone()).expect("a radioactivity entry");
    assert_eq!(radioactivity.radioactivity(), 0.02);
}

#[test]
fn a_machines_upgrade_support_follows_the_published_tag_set() {
    // `TileComponentUpgrade.java:213` asks `Holder#is(TagKey<Upgrade>)` on every call. The
    // machine's component reads the host's current `mekanism:upgrade` tags, so an entry the pack
    // moves out of the machine's support tag stops being accepted at the next check.
    let machine = mekanism_tile::component::MachineUpgrades::new(
        mekanism_blocks::content::blocktype::block_type("mekanism:enrichment_chamber")
            .expect("the chamber is declared"),
    )
    .expect("the chamber supports upgrades");
    let component = machine.component();
    let support = machine.supported_tag();
    let energy = Identifier::parse("mekanism:energy").unwrap();

    let mut host = TestHost::default();
    host.registry_entry_tags
        .entry(keys::UPGRADES.to_owned())
        .or_default()
        .entry(energy.to_string())
        .or_default()
        .insert("mekanism:upgrade_support/simple_machine".into());
    assert!(
        !component.supports(&host, &energy),
        "the chamber's own tag does not hold energy until the pack says so"
    );

    // A `/reload` publishes the merged tag set; the next call sees it.
    host.registry_entry_tags
        .get_mut(keys::UPGRADES)
        .unwrap()
        .get_mut(energy.as_str())
        .unwrap()
        .insert(support.to_owned());
    assert!(
        component.supports(&host, &energy),
        "the chamber accepts energy once its support tag holds it"
    );
    host.registry_entry_tags
        .get_mut(keys::UPGRADES)
        .unwrap()
        .get_mut(energy.as_str())
        .unwrap()
        .clear();
    assert!(
        !component.supports(&host, &energy),
        "the next check follows the tag that no longer holds energy"
    );
}
