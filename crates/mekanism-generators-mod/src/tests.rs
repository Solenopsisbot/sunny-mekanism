// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! This crate's wiring: what the module declares, and what it hands the four generator crates.
//!
//! Every expectation is Mekanism's own — the id tables in [`mekanism_generators::ids`], the three
//! config files' names, the three crates' own `Default` configs — not this crate's restatement of
//! them.

use super::*;
use mekanism_generators::{ids, menus};
use mod_api::__private::game::RegistrationContextNew;
use mod_api::testing::with_mods;
use mod_api::{
    DependencyKind, DependencyOrder, ModEntry, Mods, PackageDependency, PackageInfo, PackageKind,
    Side,
};

struct CoreModules;

#[mod_api::__subscriptions]
impl mod_api::Hooks for CoreModules {
    fn register(&self, registrar: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        mekanism_gear::Modules::declare_all(registrar);
    }
}

/// The module, as the game installs it. A fresh list each call: `ModEntry` owns its `Hooks`
/// object, so the list is moved into `with_mods` and into the fixture, never cloned.
fn entries() -> Vec<ModEntry> {
    vec![
        ModEntry::new("mekanism", Box::new(CoreModules)),
        ModEntry::new(MODID, Box::new(MekanismGenerators)),
    ]
}

/// Mirrors the core and addon manifests so synced registry validation sees both package sides.
fn with_module(f: impl FnOnce()) {
    let mods: Mods = entries().into();
    let package = |id: &str, dependencies| {
        PackageInfo::new(
            id.into(),
            env!("CARGO_PKG_VERSION").into(),
            PackageKind::Code,
            Side::Both,
            vec![id.into()],
            dependencies,
        )
    };
    let core_dependency = PackageDependency::new(
        "mekanism".into(),
        "^10.8".into(),
        DependencyKind::Required,
        DependencyOrder::After,
        Side::Both,
        None,
        None,
    );
    let packages = vec![
        package("mekanism", vec![]),
        package(MODID, vec![core_dependency]),
    ];
    mod_api::__private::with_test_package_inventory(packages, || with_mods(mods, f));
}

/// The registration pass uses `register`'s own declarations: three config files, the 24 block
/// entity types, and nothing refused.
#[test]
fn the_module_registers_cleanly_with_three_config_files() {
    with_module(|| {
        let entries: Mods = entries().into();
        mod_api::__private::part_tests::install_parts_fixture(&entries)
            .expect("every declaration of the generators module must pass validation");
        let configs = mod_api::__private::parts_installation::registered_configs();
        let files: Vec<&str> = configs
            .iter()
            .filter_map(|config| config.file.to_str())
            .collect();
        assert_eq!(
            files,
            [
                "Mekanism/generators.toml",
                "Mekanism/generators-gear.toml",
                "Mekanism/generator-storage.toml",
            ]
        );

        let declared: Vec<&str> = mod_api::__private::block_entity_types()
            .iter()
            .map(|(owner, decl)| {
                assert_eq!(*owner, MODID, "{} is this mod's", decl.id);
                decl.id.as_str()
            })
            .collect();
        for path in ids::TILE_TYPES {
            let id = ids::tile_type_id(path);
            assert!(declared.contains(&id.as_str()), "{id} is declared");
        }
        assert_eq!(
            declared.len(),
            ids::TILE_TYPES.len(),
            "one type per tile block, and none twice: {declared:?}"
        );

        assert!(
            config::live().is_some(),
            "the live config is installed by `Hooks::register`"
        );
        assert!(
            mekanism::modules_loaded()
                .iter()
                .any(|module| module.name() == "Generators"),
            "Mekanism.addModule registered the module"
        );
    });
}

/// `GeneratorsBlocks.BLOCKS.register` and `GeneratorsItems.ITEMS.register`: every block and the
/// three standalone items, with the Hohlraum's stack size and marker.
#[test]
fn every_block_and_the_three_items_are_declared() {
    with_module(|| {
        let _guard = mod_api::__private::RegistrationGuard::open();
        let cx = mod_api::RegistrationContext::new();

        let mut blocks = Vec::new();
        mod_api::dispatch_blocks(&cx, &mut |listen| {
            assert!(listen(&mut |block| {
                blocks.push(block);
                Ok(())
            }));
        });
        let block_ids: Vec<&str> = blocks.iter().map(|b| b.answer.id.as_str()).collect();
        let expected: Vec<String> = ids::BLOCKS.iter().map(|path| ids::block_id(path)).collect();
        assert_eq!(block_ids, expected);
        assert!(
            blocks.iter().all(|block| block.answer.item),
            "each has an item"
        );

        let mut items = Vec::new();
        mod_api::dispatch_items(&cx, &mut |listen| {
            assert!(listen(&mut |item| {
                items.push(item);
                Ok(())
            }));
        });
        let item_ids: Vec<&str> = items.iter().map(|i| i.answer.id.as_str()).collect();
        let expected: Vec<String> = ids::ITEMS.iter().map(|path| ids::item_id(path)).collect();
        assert_eq!(item_ids, expected);

        let hohlraum = items
            .iter()
            .find(|item| item.answer.id == ids::item_id(ids::HOHLRAUM_ITEM))
            .expect("the Hohlraum is declared");
        assert_eq!(hohlraum.answer.max_stack_size, Some(1));
        assert_eq!(
            hohlraum.answer.components,
            [(
                ids::id(mekanism_generators::components::REACTION_STARTER_COMPONENT),
                Some(registration::reaction_starter_tag())
            )]
        );
        let solar_panel = items
            .iter()
            .find(|item| item.answer.id == ids::item_id(ids::SOLAR_PANEL_ITEM))
            .expect("the solar panel is declared");
        assert_eq!(solar_panel.answer.max_stack_size, None);
        assert!(solar_panel.answer.components.is_empty());
    });
}

/// `GeneratorsDataComponents.register`: the four components, in declaration order.
#[test]
fn the_four_item_components_are_declared() {
    with_module(|| {
        let _guard = mod_api::__private::RegistrationGuard::open();
        let cx = mod_api::RegistrationContext::new();
        let mut components = Vec::new();
        mod_api::dispatch_component_types(&cx, &mut components);
        let declared: Vec<&str> = components.iter().map(|c| c.answer.id.as_str()).collect();
        let expected: Vec<String> = ids::COMPONENTS.iter().map(|path| ids::id(path)).collect();
        assert_eq!(declared, expected);
    });
}

/// `MekanismGeneratorsMultiblocks.register`: the three types, each with the kind its crate owns.
#[test]
fn the_three_multiblocks_are_declared_in_the_modules_order() {
    let config = config::LiveConfig::new();
    let registry = server::build_registry(server::GeneratorBlocks::default(), &config);
    let kinds: Vec<String> = registry
        .kinds()
        .iter()
        .map(|kind| kind.multiblock_type().id())
        .collect();
    let expected: Vec<String> = ids::MULTIBLOCKS.iter().map(|path| ids::id(path)).collect();
    assert_eq!(kinds, expected);
    assert_eq!(
        kinds,
        [
            "mekanismgenerators:industrial_turbine",
            "mekanismgenerators:fission_reactor",
            "mekanismgenerators:fusion_reactor",
        ]
    );
}

/// `GeneratorsClientRegistration.registerScreens`: F1c's eight, F2a's two and F2b's five, and
/// nothing for a menu the module does not draw.
#[test]
fn every_screen_is_one_of_the_modules_menus() {
    let catalog = client::screens();
    assert_eq!(
        catalog.kinds().len(),
        menus::ALL.len(),
        "{:?}",
        catalog.kinds()
    );
    let menu_ids: Vec<String> = ids::MENUS.iter().map(|path| ids::menu_id(path)).collect();
    for kind in catalog.kinds() {
        assert!(menu_ids.contains(&kind.menu), "{} is a menu", kind.menu);
    }
    // The reactor screen and the turbine's two are the wide ones.
    for (menu, kind) in menus::ALL.iter().map(|decl| (decl.id(), decl.kind)) {
        let drawn = catalog.kind(&menu).is_some();
        assert!(drawn, "{menu} ({kind:?})");
    }
}
