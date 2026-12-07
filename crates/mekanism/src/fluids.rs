// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismFluids`: the core mod's fluids, in Java's declaration order.
//!
//! Java's `FluidDeferredRegister` declares five things per fluid — the fluid type, the still and
//! flowing fluids, the liquid block and the bucket — so every fluid here is a world fluid
//! declared by its `world` entry in [`FLUID_DATA_DIR`]. Nutritional paste names its own bucket.
//!
//! | Upstream | Here |
//! |---|---|
//! | `MekanismFluids.java:24-56` (the thirteen liquid chemicals) | [`chemical`], each from its `ChemicalConstants` row |
//! | `MekanismFluids.java:58-66` (brine, steam, heavy water, nutritional paste) | [`own`] |
//! | `FluidDeferredRegister.registerLiquidChemical` (`:90-98`) | [`chemical`] |
//! | `FluidDeferredRegister.getMekBaseBuilder` (`:64-73`, lava's motion scale) | [`WorldFluid::default`](mod_api::WorldFluid) — Sunrise's flowing-fluid defaults (`tick_delay` 5, `drop_off` 1, `slope_find_distance` 4) |
//! | `MekanismFluidType`'s render properties and `FluidType.Properties` (`:113-133`) | [`FLUID_DATA_DIR`]'s one file per fluid (the still sprite, the tint and the four measures), and [`crate::client::register_fluid_models`]'s `FluidModel` per fluid (the flowing and overlay sprites) |
//!
//! # What is not here
//!
//! * **The bucket's dispenser behaviour.** `FluidDeferredRegister.BUCKET_DISPENSE_BEHAVIOR`
//!   (`:56-73`) empties a dispensed bucket and leaves the empty one behind; the mod API has no
//!   per-item dispense behaviour for the bucket the game registers itself (`docs/gaps/port-w21.md`
//!   row 5).

use mekanism_containers::MekanismFluidPart;
use mekanism_registration::NamedEntry;
use mekanism_registration::fluid::{
    DEFAULT_FLOWING_TEXTURE, DEFAULT_STILL_TEXTURE, FluidEntry, FluidPropertiesSpec, FluidRegister,
    FluidRenderSpec,
};
use mod_api::{Registrar, java_math};

/// The committed fluid declarations, from this crate's root (`data/mekanism/sunrise/fluid`).
///
/// Each file owns the world declaration, the client look and the fluid type's measures.
/// Sunrise expands `world` into the liquid block and optional bucket. `tools/carry_over.py`
/// ships these declarations alongside the carried data.
pub const FLUID_DATA_DIR: &str = "data/mekanism/sunrise/fluid";

/// One fluid `MekanismFluids` declares: its registry ids, its numbers and its client render spec.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FluidSpec {
    /// The still fluid's id (and its flowing, block and bucket ids, which derive from it).
    pub entry: FluidEntry,
    /// The fluid type's numbers and its block's simulation settings.
    pub properties: FluidPropertiesSpec,
    /// The still and flowing sprites, the overlay and the tint.
    pub render: FluidRenderSpec,
}

impl FluidSpec {
    /// The still fluid's registry id (`mekanism:hydrogen`).
    pub fn id(&self) -> String {
        self.entry.id_string()
    }
}

/// `registerLiquidChemical` (`MekanismFluids.java:24-56`, `FluidDeferredRegister.java:90-98`): a
/// chemical's liquid form, whose temperature and density are the `ChemicalConstants` row's rounded
/// the way Java's `Math.round(float)` rounds them, and whose tint is the chemical's colour.
fn chemical(
    entry: FluidEntry,
    light_level: u8,
    temperature: f32,
    density: f32,
    viscosity: u32,
    color: u32,
) -> FluidSpec {
    FluidSpec {
        entry,
        properties: FluidPropertiesSpec::new()
            .temperature(java_math::round_f32(temperature))
            .density(java_math::round_f32(density))
            .viscosity(viscosity)
            .light_level(light_level),
        render: FluidRenderSpec::builder()
            .texture(DEFAULT_STILL_TEXTURE, DEFAULT_FLOWING_TEXTURE)
            .tint(color),
    }
}

/// `FLUIDS.register(name, …)` (`MekanismFluids.java:58-66`): a fluid that is not a chemical, with
/// only the properties the file names.
fn own(entry: FluidEntry, properties: FluidPropertiesSpec, render: FluidRenderSpec) -> FluidSpec {
    FluidSpec {
        entry,
        properties,
        render,
    }
}

/// `MekanismFluids.java:24-66`: every fluid, in declaration order. Registration order is content
/// identity (a bucket's id, a block's id and every recipe that names the fluid), so the order is
/// the file's rather than the chemical table's.
pub fn all() -> Vec<FluidSpec> {
    vec![
        // The liquid chemicals, `ChemicalConstants.java:15-32`.
        chemical(
            FluidEntry::mekanism("hydrogen"),
            0,
            20.28,
            70.85,
            13,
            0xFFFF_FFFF,
        ),
        chemical(
            FluidEntry::mekanism("oxygen"),
            0,
            90.19,
            1_141.0,
            309,
            0xFF6C_E2FF,
        ),
        chemical(
            FluidEntry::mekanism("chlorine"),
            0,
            207.15,
            1_422.92,
            350,
            0xFFCF_E800,
        ),
        chemical(
            FluidEntry::mekanism("sulfur_dioxide"),
            0,
            263.05,
            1_400.0,
            304,
            0xFFA9_9D90,
        ),
        chemical(
            FluidEntry::mekanism("sulfur_trioxide"),
            0,
            318.0,
            1_920.0,
            1_280,
            0xFFCE_6C6C,
        ),
        chemical(
            FluidEntry::mekanism("sulfuric_acid"),
            0,
            300.0,
            1_840.0,
            25_400,
            0xFF82_802B,
        ),
        chemical(
            FluidEntry::mekanism("hydrogen_chloride"),
            0,
            188.1,
            821.43,
            405,
            0xFFA8_F1E9,
        ),
        chemical(
            FluidEntry::mekanism("hydrofluoric_acid"),
            0,
            189.6,
            1_150.0,
            981,
            0xFFC6_C7BD,
        ),
        // `Level.MAX_BRIGHTNESS` for the two that glow (15).
        chemical(
            FluidEntry::mekanism("uranium_oxide"),
            15,
            3_138.15,
            10_970.0,
            4_300,
            0xFFE1_F573,
        ),
        chemical(
            FluidEntry::mekanism("uranium_hexafluoride"),
            0,
            337.2,
            5_090.0,
            910,
            0xFF80_9960,
        ),
        // The internal gases (`MekanismFluids.java:49-54`).
        chemical(
            FluidEntry::mekanism("ethene"),
            0,
            169.45,
            577.0,
            690,
            0xFFEA_CCF9,
        ),
        chemical(
            FluidEntry::mekanism("sodium"),
            0,
            370.944,
            927.0,
            680,
            0xFFE9_FEF4,
        ),
        chemical(
            FluidEntry::mekanism("superheated_sodium"),
            15,
            2_000.0,
            927.0,
            1,
            0xFFD1_9469,
        ),
        // Brine: `properties.tint(0xFFFEEF9C)` and nothing else (`:54`).
        own(
            FluidEntry::mekanism("brine"),
            FluidPropertiesSpec::new(),
            FluidRenderSpec::builder().tint(0xFFFE_EF9C),
        ),
        chemical(
            FluidEntry::mekanism("lithium"),
            0,
            453.65,
            512.0,
            470,
            0xFFEB_A400,
        ),
        // Steam: `temperature(373).density(0)` and its own sprites (`:58-59`).
        own(
            FluidEntry::mekanism("steam"),
            FluidPropertiesSpec::new().temperature(373).density(0),
            FluidRenderSpec::builder().texture(
                "mekanism:mek_liquid/steam",
                "mekanism:mek_liquid/steam_flow",
            ),
        ),
        // Heavy water: vanilla water's sprites and a blue tint (`:60-62`).
        own(
            FluidEntry::mekanism("heavy_water"),
            FluidPropertiesSpec::new(),
            FluidRenderSpec::builder()
                .texture("minecraft:block/water_still", "minecraft:block/water_flow")
                .tint(0xFF0D_1455),
        ),
        // Nutritional paste: a pink tint and its own bucket (`:63-64`), which
        // `ItemNutritionalPasteBucket` declares in [`crate::items`].
        own(
            FluidEntry::mekanism("nutritional_paste"),
            FluidPropertiesSpec::new().custom_bucket("mekanism:nutritional_paste_bucket"),
            FluidRenderSpec::builder().tint(0xFFEB_6CA3),
        ),
    ]
}

/// Request the keys of the world fluids declared by the packaged data and attach their behavior.
pub fn register(registrar: &mut dyn Registrar) {
    for fluid in all() {
        fluid.entry.request(registrar);
        if let Some(contact) = MekanismFluidPart::for_temperature(fluid.properties.temperature) {
            // Sunrise dispatches both source and flowing contact under the declared fluid id.
            FluidRegister::attach_part(registrar, fluid.entry, contact);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The order and every number: the fluid sequence is `MekanismFluids.java:24-66`'s field
    /// order, and each chemical's temperature, density, viscosity and light level are its
    /// `ChemicalConstants` row (`ChemicalConstants.java:15-32`) as `FluidDeferredRegister
    /// .registerLiquidChemical` rounds them (`Math.round`), tinted the row's colour.
    #[test]
    fn the_table_is_mekanism_fluids_in_java_order_with_its_numbers() {
        let expected = [
            // (path, temperature, density, viscosity, light, tint)
            ("hydrogen", 20, 71, 13, 0, 0xFFFF_FFFF),
            ("oxygen", 90, 1_141, 309, 0, 0xFF6C_E2FF),
            ("chlorine", 207, 1_423, 350, 0, 0xFFCF_E800),
            ("sulfur_dioxide", 263, 1_400, 304, 0, 0xFFA9_9D90),
            ("sulfur_trioxide", 318, 1_920, 1_280, 0, 0xFFCE_6C6C),
            ("sulfuric_acid", 300, 1_840, 25_400, 0, 0xFF82_802B),
            ("hydrogen_chloride", 188, 821, 405, 0, 0xFFA8_F1E9),
            ("hydrofluoric_acid", 190, 1_150, 981, 0, 0xFFC6_C7BD),
            ("uranium_oxide", 3_138, 10_970, 4_300, 15, 0xFFE1_F573),
            ("uranium_hexafluoride", 337, 5_090, 910, 0, 0xFF80_9960),
            ("ethene", 169, 577, 690, 0, 0xFFEA_CCF9),
            ("sodium", 371, 927, 680, 0, 0xFFE9_FEF4),
            ("superheated_sodium", 2_000, 927, 1, 15, 0xFFD1_9469),
            // Brine and the three after it are not chemical rows: Java gives them only what the
            // template starts with, plus their tint (`MekanismFluids.java:54, 58-64`).
            ("brine", 300, 1_000, 1_000, 0, 0xFFFE_EF9C),
            ("lithium", 454, 512, 470, 0, 0xFFEB_A400),
            ("steam", 373, 0, 1_000, 0, 0xFFFF_FFFF),
            ("heavy_water", 300, 1_000, 1_000, 0, 0xFF0D_1455),
            ("nutritional_paste", 300, 1_000, 1_000, 0, 0xFFEB_6CA3),
        ];
        let fluids = all();
        assert_eq!(
            fluids.iter().map(FluidSpec::id).collect::<Vec<String>>(),
            expected
                .iter()
                .map(|(path, ..)| format!("mekanism:{path}"))
                .collect::<Vec<String>>()
        );
        for (fluid, (path, temperature, density, viscosity, light, tint)) in
            fluids.iter().zip(expected)
        {
            assert_eq!(
                fluid.properties.temperature, temperature,
                "{path} temperature"
            );
            assert_eq!(fluid.properties.density, density, "{path} density");
            assert_eq!(fluid.properties.viscosity, viscosity, "{path} viscosity");
            assert_eq!(fluid.properties.light_level, light, "{path} light level");
            assert_eq!(fluid.render.tint, tint, "{path} tint");
        }
    }

    /// `BaseFlowingFluid.Properties` (`FluidDeferredRegister.java:132-141`): every fluid is a still
    /// fluid, a `<path>` block and a bucket — its own `<path>_bucket`, or the one item it names.
    #[test]
    fn every_fluid_has_its_block_and_its_bucket() {
        for fluid in all() {
            let path = fluid.entry.registry_id().path_str().to_owned();
            assert!(fluid.entry.is_world_fluid(), "{path} is a world fluid");
            assert_eq!(fluid.entry.flowing_id(), format!("mekanism:flowing_{path}"));
            assert_eq!(
                fluid.entry.block_entry().id_string(),
                format!("mekanism:{path}")
            );
        }
        let paste = all()
            .into_iter()
            .find(|fluid| fluid.id() == "mekanism:nutritional_paste")
            .expect("nutritional paste is declared");
        assert_eq!(
            paste.properties.world_fluid.bucket_item.as_deref(),
            Some("mekanism:nutritional_paste_bucket"),
            "`MekanismFluids.java:63-64` gives it `ItemNutritionalPasteBucket`"
        );
        assert!(
            !paste.properties.world_fluid.bucket,
            "the game registers no bucket of its own for it"
        );
    }

    // Submit each packaged world id to the same registrar as the native hook. Its duplicate
    // check rejects a second declaration even when the names and settings agree.
    #[test]
    fn packaged_world_fluids_and_native_behavior_register_together() {
        struct CoreFluids;

        #[mod_api::__subscriptions]
        impl mod_api::Hooks for CoreFluids {
            fn register(&self, registrar: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                super::register(registrar);
                let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(FLUID_DATA_DIR);
                for file in std::fs::read_dir(dir).unwrap() {
                    let path = file.unwrap().path();
                    let data: serde_json::Value =
                        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                    let world = data["world"].as_object().expect("packaged world fluid");
                    let mut options = mod_api::WorldFluid::default();
                    options.bucket = world.get("bucket").is_none_or(|v| v.as_bool().unwrap());
                    options.bucket_item = data["bucket_item"].as_str().map(str::to_owned);
                    registrar
                        .declare_world_fluid(path.file_stem().unwrap().to_str().unwrap(), options);
                }
            }
        }

        mod_api::testing::run_parts(&[mod_api::ModEntry::new("mekanism", Box::new(CoreFluids))])
            .expect("one world declaration per fluid");
    }

    /// The look and the numbers the game reads come from one committed file per fluid
    /// (`data/mekanism/sunrise/fluid/<path>.json`, `sunrise-mod-package`'s `FluidFile`: `sprite`,
    /// `tint`, `world`, `bucket_item` and the four measures, and nothing else), so each file has to
    /// state its row of [`all`] — a file the table disagrees with is a fluid drawn or measured
    /// wrong in game.
    #[test]
    fn every_fluid_states_its_look_and_measures_in_data() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(FLUID_DATA_DIR);
        let read = |path: &str| -> serde_json::Value {
            let file = dir.join(format!("{path}.json"));
            let text = std::fs::read_to_string(&file)
                .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
        };
        for fluid in all() {
            let path = fluid.entry.registry_id().path_str();
            let file = read(path);
            let object = file.as_object().expect("a fluid declaration is an object");
            for key in object.keys() {
                assert!(
                    [
                        "sprite",
                        "tint",
                        "world",
                        "bucket_item",
                        "temperature",
                        "density",
                        "viscosity",
                        "light_level",
                    ]
                    .contains(&key.as_str()),
                    "{path}: {key} is not a key the engine reads"
                );
            }
            assert_eq!(
                object.get("sprite").and_then(|v| v.as_str()),
                Some(fluid.render.still_texture.as_str()),
                "{path} sprite"
            );
            assert_eq!(
                object.get("tint").and_then(|v| v.as_u64()),
                Some(u64::from(fluid.render.tint)),
                "{path} tint"
            );
            assert_eq!(
                object.get("temperature").and_then(|v| v.as_i64()),
                Some(i64::from(fluid.properties.temperature)),
                "{path} temperature"
            );
            assert_eq!(
                object.get("density").and_then(|v| v.as_i64()),
                Some(i64::from(fluid.properties.density)),
                "{path} density"
            );
            assert_eq!(
                object.get("viscosity").and_then(|v| v.as_u64()),
                Some(u64::from(fluid.properties.viscosity)),
                "{path} viscosity"
            );
            assert_eq!(
                object.get("light_level").and_then(|v| v.as_u64()),
                Some(u64::from(fluid.properties.light_level)),
                "{path} light level"
            );
            let world = object
                .get("world")
                .and_then(|value| value.as_object())
                .unwrap_or_else(|| panic!("{path} is a world fluid, so it states `world`"));
            match &fluid.properties.world_fluid.bucket_item {
                Some(bucket) => {
                    assert_eq!(
                        object.get("bucket_item").and_then(|v| v.as_str()),
                        Some(bucket.as_str()),
                        "{path}'s own bucket"
                    );
                    assert_eq!(
                        world.get("bucket").and_then(|v| v.as_bool()),
                        Some(false),
                        "{path} names its bucket, so the game generates none"
                    );
                }
                None => {
                    assert_eq!(
                        world.get("bucket").and_then(|v| v.as_bool()),
                        None,
                        "{path} takes the generated `<path>_bucket`"
                    );
                }
            }
        }
        // No stale file: every committed declaration is a fluid the table declares.
        let declared: Vec<String> = all()
            .iter()
            .map(|fluid| format!("{}.json", fluid.entry.registry_id().path_str()))
            .collect();
        let mut committed: Vec<String> = std::fs::read_dir(&dir)
            .expect("the fluid data folder")
            .map(|entry| {
                entry
                    .expect("a file")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        committed.sort();
        let mut declared = declared;
        declared.sort();
        assert_eq!(committed, declared);
    }
}
