// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Resource blocks, their generated items, and ore decoration from `MekanismBlocks`.

use mekanism_api::MekanismLang;
use mekanism_blocks::block::ore::{OreBlockPart, description_key};
use mekanism_registration::{BlockRegister, MekanismBlockItemDefaults};
use mekanism_worldgen::resource::{BlockResourceInfo, IResource, OreType, vein_name};
use mod_api::{
    BiomeModifier, BiomeModifierOperation, Block, BlocksEvent, NoteInstrument, Registrar, Tag,
};

/// The two states targeted by the generated features. Each ID also selects its own block loot
/// table, including the distinct Silk Touch drops of the stone and deepslate variants.
fn ore_blocks(ore: OreType) -> [(String, &'static str); 2] {
    let name = ore.resource().registry_suffix();
    [
        (format!("mekanism:{name}_ore"), "minecraft:iron_ore"),
        (
            format!("mekanism:deepslate_{name}_ore"),
            "minecraft:deepslate_iron_ore",
        ),
    ]
}

fn describe(block: &mut Block, key: String) {
    MekanismBlockItemDefaults {
        description_key: Some(key),
        ..Default::default()
    }
    .apply_to(block);
}

/// Item.Properties.cookingFuel(ResourceKey) leaves both values pack-overridable.
fn cooking_fuel(block: &mut Block, burn_time: &str) {
    block.components.push((
        "minecraft:cooking_fuel".into(),
        Some(Tag::compound([
            ("burn_time", Tag::String(burn_time.into())),
            (
                "speed_multiplier",
                Tag::String("minecraft:cooking/speed_default".into()),
            ),
        ])),
    ));
}

pub fn register_blocks(event: &mut BlocksEvent<'_>) {
    let mut blocks = BlockRegister::new(event);
    let mut submit = |block: Block| {
        let id = block.id.clone();
        if let Err(error) = blocks.register_decl(block) {
            log::error!("{} {id} declaration refused: {error:?}", crate::LOG_TAG);
        }
    };

    for resource in BlockResourceInfo::ALL {
        let mut block = Block::new(
            format!("mekanism:block_{}", resource.registry_suffix()),
            "minecraft:stone",
        );
        // Properties.of() starts at HARP; the stone template has BASEDRUM.
        block.properties.instrument = Some(NoteInstrument::Harp);
        resource.apply_to(&mut block.properties);
        let item = resource.item_properties(None);
        if item.fire_resistant {
            block.components.push(mekanism_gear::item::fire_resistant());
        }
        if let Some(provider) = item.cooking_fuel {
            cooking_fuel(&mut block, provider);
        }
        submit(block);
    }

    for ore in OreType::ALL {
        for (id, template) in ore_blocks(ore) {
            let mut block = Block::new(id, template);
            describe(
                &mut block,
                description_key(ore.resource().registry_suffix()),
            );
            submit(block);
        }
    }

    for (path, hardness, resistance, light, description) in [
        (
            "teleporter_frame",
            5.0,
            6.0,
            3,
            MekanismLang::DescriptionTeleporterFrame,
        ),
        (
            "steel_casing",
            3.5,
            9.0,
            0,
            MekanismLang::DescriptionSteelCasing,
        ),
    ] {
        let mut block = Block::new(format!("mekanism:{path}"), "minecraft:stone");
        block.properties.hardness = Some(hardness);
        block.properties.explosion_resistance = Some(resistance);
        block.properties.requires_tool = Some(true);
        block.properties.map_color = Some(BlockResourceInfo::Steel.map_color());
        block.properties.light = Some(light);
        block.properties.instrument = Some(NoteInstrument::Harp);
        describe(&mut block, description.key().into());
        submit(block);
    }

    // Both are plain, non-falling blocks. Only the sound is taken from sand/grass.
    for (path, sounds, instrument, color) in [
        ("block_salt", "minecraft:sand", NoteInstrument::Snare, 0),
        (
            "block_bio_fuel",
            "minecraft:grass_block",
            NoteInstrument::Banjo,
            26,
        ),
    ] {
        let mut block = Block::new(format!("mekanism:{path}"), "minecraft:stone");
        block.properties.hardness = Some(0.5);
        block.properties.explosion_resistance = Some(0.5);
        block.properties.requires_tool = Some(false);
        block.properties.map_color = Some(color);
        block.properties.sounds = Some(sounds.into());
        block.properties.instrument = Some(instrument);
        if path == "block_bio_fuel" {
            cooking_fuel(&mut block, "mekanism:cooking/time_bio_fuel_block");
        }
        submit(block);
    }
}

fn biome_modifier(ore: OreType) -> BiomeModifier {
    let features = ore
        .veins()
        .map(|vein| format!("mekanism:{}", vein_name(vein)))
        .collect();
    BiomeModifier {
        biomes: vec!["#mekanism:spawn_ores".into()],
        operation: BiomeModifierOperation::AddFeatures {
            features,
            step: "underground_ores".into(),
        },
    }
}

pub(super) fn register(registrar: &mut dyn Registrar) {
    for ore in OreType::ALL {
        for (id, _) in ore_blocks(ore) {
            let key = registrar.block_key(&id);
            registrar.block_part(
                key,
                OreBlockPart::new(
                    ore.resource().registry_suffix(),
                    ore.min_exp(),
                    ore.max_exp(),
                ),
            );
        }
    }

    // Only osmium's configured and placed features are in the shipped pack.
    if let Err(error) = registrar.declare_biome_modifier("osmium", biome_modifier(OreType::Osmium))
    {
        log::error!(
            "{} osmium biome modifier refused: {error:?}",
            crate::LOG_TAG
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::testing::with_mods;
    use mod_api::{ModEntry, Mods, RegistrationContext};
    use std::collections::BTreeMap;

    /// MekanismBlocks.java:205–245, 997–1003, 1212–1225; MekanismBlockTypes.java:779–786.
    #[test]
    fn core_declares_resource_blocks_with_their_block_items() {
        let mods: Mods = vec![ModEntry::new(crate::MODID, Box::new(crate::Mekanism))].into();
        with_mods(mods, || {
            let _guard = mod_api::__private::RegistrationGuard::open();
            let mut declared = BTreeMap::new();
            mod_api::dispatch_blocks(&RegistrationContext::new(), &mut |listen| {
                assert!(listen(&mut |declaration| {
                    let block = declaration.answer;
                    assert!(declared.insert(block.id.clone(), block).is_none());
                    Ok(())
                }));
            });
            let block = |path: &str| {
                let b = &declared[&format!("mekanism:{path}")];
                assert!(b.item && b.use_block_description_prefix, "{path}");
                b
            };
            for path in [
                "block_osmium",
                "block_raw_osmium",
                "block_tin",
                "block_raw_tin",
                "block_lead",
                "block_raw_lead",
                "block_uranium",
                "block_raw_uranium",
                "block_charcoal",
                "block_bronze",
                "block_steel",
                "block_fluorite",
                "block_refined_glowstone",
                "block_refined_obsidian",
            ] {
                assert_eq!(block(path).properties.requires_tool, Some(true), "{path}");
            }
            for name in ["osmium", "tin", "uranium", "lead", "fluorite"] {
                for prefix in ["", "deepslate_"] {
                    let ore = block(&format!("{prefix}{name}_ore"));
                    assert_eq!(ore.template, format!("minecraft:{prefix}iron_ore"));
                    assert_eq!(
                        ore.components,
                        [(
                            "mekanism:description".into(),
                            Some(Tag::compound([(
                                "translate",
                                Tag::String(
                                    format!("description.mekanism.{name}_ore").as_str().into()
                                )
                            )]))
                        )]
                    );
                }
            }

            let obsidian = block("block_refined_obsidian");
            assert_eq!(obsidian.properties.hardness, Some(50.0));
            assert_eq!(obsidian.properties.explosion_resistance, Some(2400.0));
            assert_eq!(obsidian.properties.light, Some(8));
            assert_eq!(
                obsidian.components,
                [(
                    "minecraft:damage_resistant".into(),
                    Some(Tag::compound([(
                        "types",
                        Tag::String("#minecraft:is_fire".into())
                    )]))
                )]
            );
            assert_eq!(block("block_refined_glowstone").properties.light, Some(15));
            assert_eq!(
                block("steel_casing").properties.explosion_resistance,
                Some(9.0)
            );
            assert_eq!(block("teleporter_frame").properties.light, Some(3));
            let salt = block("block_salt");
            assert_eq!(salt.properties.sounds.as_deref(), Some("minecraft:sand"));
            assert_eq!(salt.properties.requires_tool, Some(false));
            for (path, provider) in [
                ("block_charcoal", "mekanism:cooking/time_charcoal_block"),
                ("block_bio_fuel", "mekanism:cooking/time_bio_fuel_block"),
            ] {
                assert_eq!(
                    block(path).components,
                    [(
                        "minecraft:cooking_fuel".into(),
                        Some(Tag::compound([
                            ("burn_time", Tag::String(provider.into())),
                            (
                                "speed_multiplier",
                                Tag::String("minecraft:cooking/speed_default".into())
                            ),
                        ]))
                    )]
                );
            }
        });
    }

    /// datagen/generated/mekanism/data/mekanism/neoforge/biome_modifier/osmium.json.
    /// Salt's block can ship independently of the unsupported disk feature.
    #[test]
    fn only_packaged_ores_are_installed_for_underground_decoration() {
        let mods: Mods = vec![ModEntry::new(crate::MODID, Box::new(crate::Mekanism))].into();
        with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods).unwrap();
            let modifiers = mod_api::__private::biome_modifier_declarations();
            let ours: Vec<_> = modifiers
                .iter()
                .filter(|m| m.mod_id == crate::MODID)
                .collect();
            assert_eq!(ours.len(), 1);
            assert_eq!(ours[0].id, "mekanism:osmium");
            let actual: serde_json::Value = serde_json::from_str(&ours[0].modifier.json()).unwrap();
            assert_eq!(
                actual,
                serde_json::json!({
                    "type": "neoforge:add_features",
                    "biomes": "#mekanism:spawn_ores",
                    "features": [
                        "mekanism:ore_osmium_upper",
                        "mekanism:ore_osmium_middle",
                        "mekanism:ore_osmium_small"
                    ],
                    "step": "underground_ores"
                })
            );
        });
    }
}
