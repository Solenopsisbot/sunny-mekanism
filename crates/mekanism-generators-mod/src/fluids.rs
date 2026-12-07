// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The world declarations for `GeneratorsFluids` live in `data/mekanismgenerators/sunrise/fluid`.
//! Sunrise generates the flowing form, liquid block and filled bucket from each declaration.

use mekanism_containers::MekanismFluidPart;
use mekanism_generators::{chemical_constants::DEUTERIUM, ids};
use mekanism_registration::fluid::{FluidEntry, FluidRegister};
use mod_api::Registrar;

/// Request the packaged fluid families and attach deuterium's temperature effect.
/// The other three fluids use the default 300 K and have no contact effect.
pub fn register(registrar: &mut dyn Registrar) {
    let temperature = mod_api::java_math::round_f32(DEUTERIUM.temperature);
    for path in ids::FLUIDS {
        let entry = FluidEntry::new(crate::MODID, path);
        entry.request(registrar);
        if path == ids::DEUTERIUM_FLUID
            && let Some(part) = MekanismFluidPart::for_temperature(temperature)
        {
            FluidRegister::attach_part(registrar, entry, part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, path::Path};

    const FLUID_DIR: &str = "data/mekanismgenerators/sunrise/fluid";

    // GeneratorsFluids.java:21–28, GeneratorsChemicalConstants.java:13 and
    // FluidDeferredRegister.java:53–56,90–98. Java rounds 23.7F to 24 and 162.4F to 162.
    #[test]
    fn packaged_fluids_match_the_java_fluid_types() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(FLUID_DIR);
        let expected = [
            ("bioethanol", 0xFFCE_EB3D_u32, 300, 1000, 1000, 15),
            ("deuterium", 0xFFFF_3232, 24, 162, 1250, 0),
            ("fusion_fuel", 0xFF7E_007D, 300, 1000, 1000, 0),
            ("tritium", 0xFF64_FF70, 300, 1000, 1000, 0),
        ];
        assert_eq!(fs::read_dir(&dir).unwrap().count(), expected.len());
        for (path, tint, temperature, density, viscosity, light) in expected {
            let file = dir.join(format!("{path}.json"));
            let data: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
            assert_eq!(
                data,
                json!({
                    "sprite": "mekanism:mek_liquid/liquid",
                    "tint": tint,
                    "world": {},
                    "temperature": temperature,
                    "density": density,
                    "viscosity": viscosity,
                    "light_level": light,
                }),
                "{path}"
            );
        }
    }

    // FluidDeferredRegister.java:134–147 requests the four related IDs per family. Run both
    // paths against one registrar so a second native world declaration fails startup validation.
    #[test]
    fn packaged_world_fluids_and_native_behavior_register_together() {
        struct GeneratorFluids;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for GeneratorFluids {
            fn register(&self, registrar: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                super::register(registrar);
                let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(FLUID_DIR);
                for file in fs::read_dir(dir).unwrap() {
                    let path = file.unwrap().path();
                    let data: serde_json::Value =
                        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                    assert_eq!(data["world"], json!({}));
                    registrar.declare_world_fluid(
                        path.file_stem().unwrap().to_str().unwrap(),
                        mod_api::WorldFluid::default(),
                    );
                }
            }
        }

        let recorded = mod_api::testing::run_parts(&[mod_api::ModEntry::new(
            "mekanismgenerators",
            Box::new(GeneratorFluids),
        )])
        .expect("one packaged world declaration per generator fluid");
        let paths = ["bioethanol", "deuterium", "fusion_fuel", "tritium"];
        let fluids = paths.map(|p| format!("mekanismgenerators:{p}"));
        let buckets = paths.map(|p| format!("mekanismgenerators:{p}_bucket"));
        let source_and_flowing = paths.map(|p| {
            [
                format!("mekanismgenerators:{p}"),
                format!("mekanismgenerators:flowing_{p}"),
            ]
        });
        assert_eq!(recorded.block_keys(), fluids);
        assert_eq!(recorded.item_keys(), buckets);
        assert_eq!(recorded.fluid_keys(), source_and_flowing.as_flattened());
    }
}
