// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.additions.common.MekanismAdditions`' wiring: the module's startup registration, its
//! block declarations and its data component type.
//!
//! `lib.rs`'s `Hooks` forwards here, one call per moment, so the call and the note on what cannot
//! be wired yet sit beside each other:
//!
//! | Hook | Body |
//! |---|---|
//! | [`register`] | `MekanismAdditionsConfig.registerConfigs`, `AdditionsEntityTypes`' two general entities, their attachments and parts (package F4's [`AdditionsPackage::register`]), then `Mekanism.addModule(instance)` |
//! | [`register_blocks`] | `AdditionsBlocks.BLOCKS.register`: 270 plastic blocks, 18 glow panels and obsidian TNT |
//! | [`register_component_types`] | `AdditionsDataComponents.register` (`mekanismadditions:walkie_data`) |
//!
//! Everything a startup call cannot reach yet is marked `// GAP(...)` here and carries a row in
//! `docs/gaps/port-w6.md`; the rows package F4 already filed are named by number.

use crate::{Additions, LOG_TAG};
use mekanism_additions::walkie_talkie::{WALKIE_DATA_COMPONENT, WalkieDataComponent};
use mekanism_additions::{AdditionsPackage, BabyType, ids, obsidian_tnt, plastic};
use mekanism_api::text::{EnumColor, EnumColorCollection};
use mod_api::{
    Block, BlocksEvent, Component, ComponentType, ComponentTypesEvent, Item, ItemsEvent, Registrar,
    RegistrationContext,
};
use std::sync::OnceLock;

/// The module's package (`MekanismAdditions.instance`'s counterpart and what
/// `AdditionsPackage::register` resolved).
static PACKAGE: OnceLock<AdditionsPackage> = OnceLock::new();

/// The module's package, once [`register`] ran.
pub fn package() -> Option<&'static AdditionsPackage> {
    PACKAGE.get()
}

/// `MekanismAdditions`' constructor: the package's registrations, the module registration, and
/// `commonSetup`'s log line.
pub fn register(registrar: &mut dyn Registrar, _context: &RegistrationContext) {
    log::info!(
        "{LOG_TAG} Version {} initializing...",
        crate::version_number()
    );

    let package = PACKAGE.get_or_init(AdditionsPackage::new);
    let water = registrar.fluid_key("minecraft:water");
    let lava = registrar.fluid_key("minecraft:lava");
    let tnt_item = registrar.item_key(obsidian_tnt::OBSIDIAN_TNT_ID);
    let sulfur_cube = registrar.entity_type_key("minecraft:sulfur_cube");

    if let Some(installed) = package.register(registrar) {
        for color in EnumColor::ALL {
            let key = registrar.item_key(&ids::balloon_item_id(color));
            registrar.item_part(
                key,
                mekanism_additions::balloon::BalloonItemPart {
                    color,
                    state: installed.balloon.clone(),
                    kind: installed.balloon_type,
                },
            );
        }
        let tnt_block = registrar.block_key(obsidian_tnt::OBSIDIAN_TNT_ID);
        registrar.block_part(
            tnt_block,
            obsidian_tnt::ObsidianTntBlockPart::new(
                installed.obsidian_tnt.clone(),
                obsidian_tnt::ObsidianTntConfig::Live(package.config()),
                water,
            ),
        );
        registrar.item_part(
            tnt_item,
            obsidian_tnt::ObsidianTntDispenser::new(
                sulfur_cube,
                Some(installed.obsidian_tnt.clone()),
                obsidian_tnt::ObsidianTntConfig::Live(package.config()),
            ),
        );
    } else {
        log::error!("{LOG_TAG} a startup declaration was refused");
    }

    // Transparent and fluid-loggable plastic blocks (stairs, slabs, fences, fence gates, and
    // transparent variants) attach `PlasticPart` here; `PlasticRoad` and `GlowPanel` are already
    // registered inside `AdditionsPackage::register`.
    for block in plastic::plastic_blocks() {
        if block.kind != plastic::PlasticBlockKind::PlasticRoad && block.kind.needs_part() {
            let key = registrar.block_key(&block.id());
            registrar.block_part(
                key,
                plastic::PlasticPart::with_fluids(block.kind, block.color, water, lava),
            );
        }
    }

    let walkie = registrar.item_key(&ids::walkie_talkie_item_id());
    registrar.item_part(walkie, mekanism_additions::walkie_talkie::WalkieTalkiePart);

    crate::babies::register(registrar);

    // `Mekanism.addModule(instance = this)`.
    mekanism::add_module(std::sync::Arc::new(Additions));

    log::info!("{LOG_TAG} Loaded 'Mekanism: Additions' module.");

    // GAP(B12): `NeoForge.EVENT_BUS.addListener(ServerStartingEvent.class, …)` builds the
    // walkie-talkie voice server's `ServerSocket` and threads, and `ServerStoppingEvent` stops it.
    // The mod API exposes no voice socket or listener threads; `additions/.../voice/
    // VoiceServerManager.java:22-53` is recorded in `docs/gaps/port-p71.md` and `docs/gaps/port-f4.md` row 19.
    //
    // GAP(B4): structure monster overrides still need a structure modifier. Baby
    // biome spawners ship in data/mekanismadditions/neoforge/biome_modifier.
    //
    // GAP(B10): `AdditionsCreativeTabs` registers the module's own tab; a mod cannot declare one
    // (A8's row). Nothing here adds to a vanilla tab, as Java's module adds to none.
    //
}

/// `AdditionsBlocks.BLOCKS.register`: every block package F4 declares, in `AdditionsBlocks`'
/// order.
///
/// The blocks' items come with their declarations (`Block::with_item`): plastic blocks, the glow
/// panels and obsidian TNT each declare a block item, which is what Java's `AdditionsItems` names
/// for them.
pub fn register_blocks(_context: &RegistrationContext, event: &mut BlocksEvent<'_>) {
    let mut count = 0usize;
    for block in plastic::plastic_blocks() {
        declare(event, plastic::plastic_declaration(&block), &mut count);
    }
    declare(event, obsidian_tnt::obsidian_tnt_declaration(), &mut count);
    log::debug!("{LOG_TAG} declared {count} blocks");
}

/// Declares one block and counts it, so a refusal is reported beside the id that caused it.
fn declare(event: &mut BlocksEvent<'_>, block: Block, count: &mut usize) {
    if let Err(error) = event.register(block) {
        log::error!("{LOG_TAG} block declaration refused: {error:?}");
        return;
    }
    *count += 1;
}

/// Standalone items in the order of AdditionsItems.java:26–36.
pub fn register_items(event: &mut ItemsEvent<'_>) {
    let mut declare = |item: Item| {
        if let Err(error) = event.register(item) {
            log::error!("{LOG_TAG} item declaration refused: {error:?}");
        }
    };

    for baby in BabyType::ALL {
        let mut egg = Item::new(
            ids::spawn_egg_item_id(baby.serialized_name()),
            format!("{}_spawn_egg", baby.parent_id()),
        );
        egg.components.push((
            "minecraft:entity_data".into(),
            Some(mod_api::Tag::compound([(
                "id",
                mod_api::Tag::String(baby.id().as_str().into()),
            )])),
        ));
        declare(egg);
    }
    let mut walkie = Item::new(ids::walkie_talkie_item_id(), "minecraft:stick");
    walkie.max_stack_size = Some(1);
    walkie.components.push((
        WALKIE_DATA_COMPONENT.into(),
        Some(WalkieDataComponent.encode(Default::default())),
    ));
    declare(walkie);
    for &color in EnumColorCollection::VALUES.as_array() {
        declare(Item::new(ids::balloon_item_id(color), "minecraft:stick"));
    }
}

/// `AdditionsDataComponents.register`: the walkie-talkie's `mekanismadditions:walkie_data`.
///
/// The component carries a channel (1-9) and whether the walkie-talkie is on
/// (`mekanism_additions::walkie_talkie::WalkieData`).
pub fn register_component_types(
    _context: &RegistrationContext,
    event: &mut ComponentTypesEvent<'_>,
) {
    let component = WalkieDataComponent;
    debug_assert_eq!(Component::id(&component), WALKIE_DATA_COMPONENT);
    event.register(ComponentType::new(Component::id(&component)));
}

/// The ids the module declares, for the tests and for a reader checking the carried data:
/// plastic block ids, glow panel ids and obsidian TNT.
pub fn declared_block_ids() -> Vec<String> {
    let mut blocks: Vec<String> = plastic::plastic_blocks()
        .iter()
        .map(|block| block.id())
        .collect();
    blocks.push(String::from(obsidian_tnt::OBSIDIAN_TNT_ID));
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::testing::with_mods;
    use mod_api::{ModEntry, Mods};

    fn entries() -> Vec<ModEntry> {
        vec![ModEntry::new(crate::MODID, Box::new(Additions))]
    }

    fn mods() -> Mods {
        entries().into()
    }

    /// `MekanismAdditionsConfig.registerConfigs`: the client file, then the server one.
    #[test]
    fn register_declares_the_client_and_server_configs() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let configs = mod_api::__private::parts_installation::registered_configs();
            let mine: Vec<String> = configs
                .iter()
                .filter(|config| config.mod_id() == crate::MODID)
                .map(|config| config.file.to_string_lossy().into_owned())
                .collect();
            assert_eq!(
                mine,
                ["Mekanism/additions-client.toml", "Mekanism/additions.toml",]
            );
        });
    }

    /// `AdditionsBlocks`: one block per colour of each family, including glow panels, then obsidian TNT.
    #[test]
    fn the_blocks_hook_declares_every_plastic_panel_and_obsidian_tnt() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let _guard = mod_api::__private::RegistrationGuard::open();
            let context = mod_api::RegistrationContext::new();
            let mut declared = Vec::new();
            mod_api::dispatch_blocks(&context, &mut |listen| {
                assert!(listen(&mut |block| {
                    if block.answer.id.ends_with("_glow_panel") {
                        assert!(block.answer.state_properties.contains_key("facing"));
                        assert!(block.answer.shapes.is_some());
                    }
                    declared.push(block.answer.id.clone());
                    Ok(())
                }));
            });
            assert_eq!(declared.len(), 15 * 18 + 1);
            assert!(declared.contains(&String::from("mekanismadditions:white_plastic")));
            assert!(declared.contains(&String::from("mekanismadditions:black_glow_panel")));
            assert_eq!(
                declared.last().map(String::as_str),
                Some("mekanismadditions:obsidian_tnt")
            );
            assert_eq!(declared, declared_block_ids());
        });
    }

    /// `AdditionsEntityTypes`' two general entities and their attachments, as the package
    /// resolves them (`balloon`, `obsidian_tnt`).
    #[test]
    fn registration_resolves_the_packages_two_entities() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let installed = package()
                .expect("Hooks::register built the package")
                .installed()
                .expect("AdditionsPackage::register resolved its declarations");
            assert_eq!(installed.pop_sound, ids::BALLOON_POP_SOUND);
            assert!(installed.balloon_type != installed.obsidian_tnt_type);
            // AdditionsEntityTypes.java:90,97 and EntityObsidianTNT.java:62–65.
            let declarations = mod_api::__private::general_entity_type_declarations();
            let balloon = declarations
                .iter()
                .find(|d| d.id == "mekanismadditions:balloon")
                .unwrap();
            assert_eq!(balloon.eye_height, Some(f64::from(0.45_f32 - -0.275_f32)));
            assert_eq!(balloon.pick_item, None);
            let tnt = declarations
                .iter()
                .find(|d| d.id == "mekanismadditions:obsidian_tnt")
                .unwrap();
            assert_eq!(tnt.eye_height, Some(f64::from(0.15_f32)));
            assert_eq!(
                tnt.pick_item.as_deref(),
                Some("mekanismadditions:obsidian_tnt")
            );
        });
    }

    #[test]
    fn standalone_items_match_the_carried_colours_and_target_the_baby_types() {
        // AdditionsItems.java:26–36 and EnumColorCollection.java:18–36.
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let _guard = mod_api::__private::RegistrationGuard::open();
            let mut items = std::collections::BTreeMap::new();
            mod_api::dispatch_items(&RegistrationContext::new(), &mut |listen| {
                assert!(listen(&mut |declaration| {
                    let item = declaration.answer.clone();
                    assert!(items.insert(item.id.clone(), item).is_none());
                    Ok(())
                }));
            });
            for colour in [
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
                assert!(
                    items
                        .remove(&format!("mekanismadditions:{colour}_balloon"))
                        .is_some()
                );
            }
            for name in [
                "bogged",
                "creeper",
                "enderman",
                "parched",
                "skeleton",
                "stray",
                "wither_skeleton",
            ] {
                let baby = format!("mekanismadditions:baby_{name}");
                let egg = items.remove(&format!("{baby}_spawn_egg")).unwrap();
                assert_eq!(egg.template, format!("minecraft:{name}_spawn_egg"));
                assert!(egg.components.contains(&(
                    "minecraft:entity_data".into(),
                    Some(mod_api::Tag::compound([(
                        "id",
                        mod_api::Tag::String(baby.as_str().into())
                    )]))
                )));
            }
            let walkie = items.remove("mekanismadditions:walkie_talkie").unwrap();
            assert_eq!(walkie.max_stack_size, Some(1));
            assert_eq!(
                walkie.components,
                [(
                    String::from(WALKIE_DATA_COMPONENT),
                    Some(mod_api::Tag::compound([
                        ("channel", mod_api::Tag::Int(1)),
                        ("running", mod_api::Tag::Byte(0))
                    ]))
                )]
            );
            assert!(items.is_empty());
        });
    }

    /// `AdditionsDataComponents.WALKIE_DATA` is one component, in the module's namespace.
    #[test]
    fn the_walkie_talkie_component_is_registered() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let component = WalkieDataComponent;
            assert_eq!(Component::id(&component), "mekanismadditions:walkie_data");
        });
    }

    /// The module list is how the core mod reaches an addon's client callbacks
    /// (`Mekanism.addModule`), and Additions' version and name are its own.
    #[test]
    fn registration_adds_the_module_to_the_core_mods_list() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let module = mekanism::modules_loaded()
                .into_iter()
                .find(|module| module.name() == crate::MODULE_NAME)
                .expect("Additions registered itself with the core mod");
            assert_eq!(module.version(), crate::version_number());
        });
    }

    /// P71: verifies that all live block/item/entity Parts register cleanly with no duplicate
    /// attachments, and that alternate colours (`dark_red`, `aqua`), fence-gate `fluid_logged`,
    /// transparent `skip_rendering`, and obsidian TNT are all wired.
    #[test]
    fn registration_wires_all_p71_parts_and_alternate_colour_declarations_without_duplicates() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries())
                .expect("all P71 block, item, and entity parts install without duplicate attach");
            let _guard = mod_api::__private::RegistrationGuard::open();
            let context = mod_api::RegistrationContext::new();
            let mut blocks = std::collections::BTreeMap::new();
            mod_api::dispatch_blocks(&context, &mut |listen| {
                assert!(listen(&mut |block| {
                    assert!(
                        blocks
                            .insert(block.answer.id.clone(), block.answer.clone())
                            .is_none(),
                        "duplicate block {}",
                        block.answer.id
                    );
                    Ok(())
                }));
            });

            // Alternate colours (dark_red and aqua) carry exact properties.
            let dark_red_transparent = blocks
                .get("mekanismadditions:dark_red_plastic_transparent")
                .expect("dark_red transparent plastic declared");
            assert_eq!(dark_red_transparent.properties.occludes, Some(false));
            assert!(dark_red_transparent.properties.skip_rendering.is_some());

            let aqua_gate = blocks
                .get("mekanismadditions:aqua_plastic_fence_gate")
                .expect("aqua plastic fence gate declared");
            assert!(
                aqua_gate
                    .state_properties
                    .contains_key(plastic::FLUID_LOGGED)
            );
            assert_eq!(
                aqua_gate
                    .state_light
                    .as_ref()
                    .and_then(|l| l.values.get("lava")),
                Some(&15)
            );

            let dark_red_panel = blocks
                .get("mekanismadditions:dark_red_glow_panel")
                .expect("dark_red glow panel declared");
            assert_eq!(dark_red_panel.properties.light, Some(15));

            let tnt = blocks
                .get(obsidian_tnt::OBSIDIAN_TNT_ID)
                .expect("obsidian TNT declared");
            assert_eq!(tnt.properties.ignited_by_lava, Some(true));
            assert!(tnt.state_properties.contains_key("waterlogged"));
        });
    }
}
