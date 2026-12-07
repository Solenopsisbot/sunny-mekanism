// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Registration framework for Mekanism on Sunrise's native mod API (`mod_api`).
//!
//! Covers package A8 of the Mekanism → Sunrise port (`mekanism.common.registration.*`).
//!
//! # Pattern for content packages
//!
//! Mekanism's Java codebase puts every content table in `common/registries/*` with `static final`
//! `DeferredRegister` fields, creating a circular dependency between registries and machines. In
//! Rust we break that cycle completely and avoid global mutable statics:
//!
//! 1. **Declare compile-time typed handles (`pub const`)** in the package that owns the content
//!    (or a shared key module): [`BlockEntry`], [`ItemEntry`], [`BlockEntityEntry`],
//!    [`MenuEntry`], [`FluidEntry`], [`ComponentEntry`], [`EntityEntry`], [`RecipeTypeEntry`],
//!    [`SoundEntry`], [`DamageTypeEntry`], [`ModuleEntry`], [`DatapackEntry`], [`DataMapSpec`],
//!    [`GameEventEntry`], [`CriterionEntry`], [`CreativeTabEntry`].
//! 2. **Implement [`ContentPackage`]** on a package struct. Store any startup-resolved Sunrise
//!    keys (`BlockKey`, `ItemKey`, `BlockEntityTypeKey`, `FluidKey`, `EntryKey<T>`, …) directly in
//!    the Parts you attach in `register`, or in a [`ResolvedSlot<T>`] field on the package struct
//!    itself — never in a global mutable static.
//! 3. **Register each package once** on the root mod's [`ModRegistry`] and forward Sunrise's
//!    registration hooks (`blocks`, `items`, `component_types`, `register`,
//!    `modify_default_components`, `build_creative_mode_tab_contents`) to `self.registry`.
//!
//! ## Example
//!
//! ```ignore
//! use mekanism_registration::{
//!     BlockEntityEntry, BlockEntityRegister, BlockEntry, BlockRegister, ContentPackage,
//!     ItemEntry, ItemRegister, ModRegistry, ResolvedBlock, ResolvedBlockEntity, ResolvedSlot,
//! };
//! use mod_api::{
//!     self, BlockEntityPart, BlockPart, BlocksEvent, Hooks, ItemsEvent, Registrar,
//!     RegistrationContext,
//! };
//!
//! // 1. Compile-time handles: any crate can reference these without cycles.
//! pub const ENRICHMENT_CHAMBER: BlockEntry = BlockEntry::mekanism("enrichment_chamber");
//! pub const ENRICHMENT_CHAMBER_BE: BlockEntityEntry =
//!     BlockEntityEntry::from_block(ENRICHMENT_CHAMBER);
//! pub const OSMIUM_INGOT: ItemEntry = ItemEntry::mekanism("ingot_osmium");
//!
//! #[derive(Default)]
//! struct ChamberPart;
//! #[mod_api::sunrise_part]
//! impl BlockPart for ChamberPart {}
//! #[mod_api::sunrise_part]
//! impl BlockEntityPart for ChamberPart {}
//!
//! struct ChamberHandles {
//!     block: ResolvedBlock,
//!     be: ResolvedBlockEntity,
//! }
//!
//! // 2. Package owns its declarations and any resolved handles (no global statics).
//! #[derive(Default)]
//! pub struct MachinesPackage {
//!     handles: ResolvedSlot<ChamberHandles>,
//! }
//!
//! impl ContentPackage for MachinesPackage {
//!     fn package_name(&self) -> &'static str {
//!         "machines"
//!     }
//!
//!     fn register_blocks(&self, _cx: &RegistrationContext, blocks: &mut BlockRegister<'_, '_>) {
//!         let _ = blocks.register_simple(ENRICHMENT_CHAMBER, "minecraft:iron_block");
//!     }
//!
//!     fn register_items(&self, _cx: &RegistrationContext, items: &mut ItemRegister<'_, '_>) {
//!         let _ = items.register_plain(OSMIUM_INGOT);
//!     }
//!
//!     fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
//!         let block = ENRICHMENT_CHAMBER.request(r);
//!         let be = BlockEntityRegister::for_block(r, ENRICHMENT_CHAMBER)
//!             .part(ChamberPart)
//!             .build()
//!             .expect("enrichment chamber BE registration");
//!         self.handles.set(ChamberHandles { block, be });
//!     }
//! }
//!
//! // 3. Root mod owns one ModRegistry and forwards hooks to it.
//! struct Mekanism {
//!     registry: ModRegistry,
//! }
//!
//! impl Default for Mekanism {
//!     fn default() -> Self {
//!         Self {
//!             registry: ModRegistry::new().with(MachinesPackage::default()),
//!         }
//!     }
//! }
//!
//! #[mod_api::sunrise_mod]
//! impl Hooks for Mekanism {
//!     fn blocks(&self, cx: &RegistrationContext, event: &mut BlocksEvent<'_>) {
//!         self.registry.dispatch_blocks(cx, event);
//!     }
//!     fn items(&self, cx: &RegistrationContext, event: &mut ItemsEvent<'_>) {
//!         self.registry.dispatch_items(cx, event);
//!     }
//!     fn register(&self, r: &mut dyn Registrar, cx: &RegistrationContext) {
//!         self.registry.dispatch_register(r, cx);
//!     }
//! }
//! ```

pub mod block;
pub mod block_entity;
pub mod component;
pub mod creative_tab;
pub mod criterion;
pub mod custom;
pub mod damage;
pub mod data_map;
pub mod datapack;
pub mod entity;
pub mod entry;
pub mod fluid;
pub mod game_event;
pub mod item;
pub mod menu;
pub mod package;
pub mod recipe;
pub mod sound;

pub use block::{
    BlockEntry, BlockRegister, MekanismBlockItemDefaults, ResolvedBlock,
    default_components as block_default_components,
};
pub use block_entity::{
    BlockEntityBuilder, BlockEntityEntry, BlockEntityRegister, ResolvedBlockEntity,
};
pub use component::{ComponentEntry, ComponentRegister};
pub use creative_tab::{
    CreativeTabEntry, CustomCreativeTabContents, add_blocks_to_display, add_custom_item_to_display,
    add_fluid_buckets_to_display, add_items_to_display, add_stack_to_display,
};
pub use criterion::CriterionEntry;
pub use custom::{
    CustomEntry, CustomRegistryRegister, ModuleEntry, ModuleRegister, ResolvedCustom,
};
pub use damage::{DamageEffects, DamageTypeEntry, ResolvedDamageType};
pub use data_map::{
    DataMapRegister, DataMapSpec, NamespaceMismatchError, merge_holder_set_tags,
    remove_holder_set_tags,
};
pub use datapack::{DatapackEntry, DatapackRegister};
pub use entity::{EntityEntry, EntityTypeRegister, GeneralEntitySpec, ResolvedEntity};
pub use entry::{MEKANISM_MODID, NamedEntry, PairedEntry, RegistryId, ResolvedSlot, registry_keys};
pub use fluid::{
    FluidEntry, FluidPropertiesSpec, FluidRegister, FluidRenderSpec, ResolvedFluid,
    closest_map_color,
};
pub use game_event::{DEFAULT_NOTIFICATION_RADIUS, GameEventEntry};
pub use item::{
    ItemEntry, ItemRegister, ResolvedItem, apply_item_name_color, apply_name_color_defaults,
};
pub use menu::{MenuEntry, MenuLayoutSpec};
pub use package::{ContentPackage, ModRegistry};
pub use recipe::{RecipeBookRegister, RecipeDisplayBuilder, RecipeTypeEntry};
pub use sound::SoundEntry;

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::testing::FakeHost;
    use mod_api::{
        AttachmentDescriptor, BlockEntityPart, BlockPart, BlocksEvent, ComponentTypesEvent,
        DatapackField, DatapackFieldKind, Hooks, HostRegistries, ItemsEvent, MenuPart, ModEntry,
        Mods, PackageInfo, PackageKind, Registrar, RegistrationContext, Side,
    };
    use std::sync::Arc;

    const TEST_ORE: BlockEntry = BlockEntry::mekanism("osmium_ore");
    const TEST_CHAMBER: BlockEntry = BlockEntry::mekanism("enrichment_chamber");
    const TEST_BOUNDING: BlockEntry = BlockEntry::mekanism_block_only("bounding_block");
    const TEST_INGOT: ItemEntry = ItemEntry::mekanism("ingot_osmium").with_name_color(0x55FFFF);
    const TEST_SECURITY: ComponentEntry = ComponentEntry::mekanism("security");
    const TEST_DRIVE_ID: ComponentEntry =
        ComponentEntry::mekanism("drive_instance").per_stack_instance_identity();
    const TEST_CHAMBER_MENU: MenuEntry = MenuEntry::from_block(TEST_CHAMBER);
    const TEST_BRINE: FluidEntry = FluidEntry::mekanism("brine");
    const TEST_TANK_FLUID: FluidEntry = FluidEntry::tank_only("mekanism", "liquid_oxygen");
    const TEST_JETPACK_MODULE: ModuleEntry = ModuleEntry::mekanism("jetpack_unit");
    const TEST_ENRICHING: RecipeTypeEntry = RecipeTypeEntry::mekanism("enriching");
    const TEST_FLAME: EntityEntry = EntityEntry::mekanism("flame");
    const TEST_RADIATION: DamageTypeEntry = DamageTypeEntry::mekanism("radiation");

    #[derive(Debug, PartialEq, Eq)]
    struct TestModuleData {
        max_stack: u8,
    }

    struct DummyChamberPart;
    #[mod_api::sunrise_part]
    impl BlockPart for DummyChamberPart {}
    #[mod_api::sunrise_part]
    impl BlockEntityPart for DummyChamberPart {}

    struct DummyMenuPart;
    #[mod_api::sunrise_part]
    impl MenuPart for DummyMenuPart {}

    #[derive(Clone, Copy)]
    struct ResolvedBundle {
        chamber_block: ResolvedBlock,
        chamber_be: ResolvedBlockEntity,
        ingot: ResolvedItem,
        brine: ResolvedFluid,
        tank_fluid: ResolvedFluid,
        jetpack_module: ResolvedCustom<TestModuleData>,
        flame: ResolvedEntity,
        radiation: ResolvedDamageType,
        namespace_mismatch_rejected: bool,
    }

    struct SpikeContentPackage {
        resolved: Arc<ResolvedSlot<ResolvedBundle>>,
    }

    impl ContentPackage for SpikeContentPackage {
        fn package_name(&self) -> &'static str {
            "spike_content"
        }

        fn register_blocks(&self, _cx: &RegistrationContext, blocks: &mut BlockRegister<'_, '_>) {
            blocks
                .register_simple(TEST_ORE, "minecraft:stone")
                .expect("osmium ore block");
            let defaults = MekanismBlockItemDefaults {
                security: true,
                redstone_control: true,
                upgrades: true,
                description_key: Some("description.mekanism.enrichment_chamber".into()),
            };
            blocks
                .register_mek(TEST_CHAMBER, "minecraft:iron_block", &defaults, |b| {
                    b.properties.hardness = Some(3.5);
                })
                .expect("enrichment chamber block");
            blocks
                .register_block_only(TEST_BOUNDING, "minecraft:barrier", |_| {})
                .expect("bounding block");
        }

        fn register_items(&self, _cx: &RegistrationContext, items: &mut ItemRegister<'_, '_>) {
            items.register_plain(TEST_INGOT).expect("osmium ingot item");
        }

        fn register_components(
            &self,
            _cx: &RegistrationContext,
            components: &mut ComponentRegister<'_, '_>,
        ) {
            components.register_all(&[TEST_SECURITY, TEST_DRIVE_ID]);
        }

        fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
            let chamber_block = TEST_CHAMBER.request(r);
            let ingot = TEST_INGOT.request(r);

            let chamber_be = BlockEntityRegister::for_block(r, TEST_CHAMBER)
                .part(DummyChamberPart)
                .with_capability_if(&mod_api::ENERGY, true, |_, _, _, _, _| {})
                .with_capability_if(&mod_api::FLUIDS, false, |_, _, _, _, _| {})
                .with_capability(&mod_api::ITEMS, |_, _, _, _, _| {})
                .without_capability(mod_api::ITEMS.name)
                .build()
                .expect("chamber block entity");

            TEST_CHAMBER_MENU.register_part(r, DummyMenuPart);

            let brine = FluidRegister::register_world(r, TEST_BRINE, &FluidPropertiesSpec::new());
            let tank_fluid = FluidRegister::register_tank_only(r, TEST_TANK_FLUID);

            let mut modules = ModuleRegister::<TestModuleData>::declare(r);
            let jetpack_module =
                modules.register(TEST_JETPACK_MODULE, TestModuleData { max_stack: 1 });

            let mut chem_serializers = DatapackRegister::declare_chemicals::<&'static str>(
                r,
                vec![DatapackField::required(
                    "tint",
                    DatapackFieldKind::Int {
                        min: i64::from(i32::MIN),
                        max: i64::from(i32::MAX),
                    },
                )],
            )
            .expect("chemical datapack registry");
            DatapackRegister::register_serializer(
                &mut chem_serializers,
                RegistryId::mekanism("chemical"),
                "basic_chemical",
            );

            let mut data_maps = DataMapRegister::new("mekanism", r);
            data_maps
                .register_simple(DataMapSpec::simple(
                    "minecraft:damage_type",
                    "mekanism",
                    "meka_suit_absorption",
                ))
                .expect("meka_suit_absorption data map");
            data_maps
                .register_simple_synced(DataMapSpec::synced(
                    "mekanism:chemical",
                    "mekanism",
                    "chemical_fuel",
                ))
                .expect("chemical_fuel data map");
            data_maps
                .register_synced_holder_set(DataMapSpec::synced(
                    "minecraft:item",
                    "mekanism",
                    "supported_modules",
                ))
                .expect("supported_modules data map");
            let namespace_mismatch_rejected = data_maps
                .register_simple(DataMapSpec::simple(
                    "minecraft:item",
                    "other_mod",
                    "forbidden",
                ))
                .is_err();

            TEST_ENRICHING.register_raw(r);
            RecipeBookRegister::register_book(r, "mekanism:enriching")
                .expect("enriching recipe book");

            let flame = EntityTypeRegister::declare_general(
                r,
                TEST_FLAME,
                &GeneralEntitySpec::sized(0.2, 0.2).no_save().fire_immune(),
            )
            .expect("flame general entity");
            EntityTypeRegister::register_synced_data(
                r,
                AttachmentDescriptor::new("mekanism:robit_skin_sync", || {
                    "mekanism:default".to_owned()
                }),
            )
            .expect("robit skin attachment");

            let radiation = TEST_RADIATION.request(r);

            self.resolved.set(ResolvedBundle {
                chamber_block,
                chamber_be,
                ingot,
                brine,
                tank_fluid,
                jetpack_module,
                flame,
                radiation,
                namespace_mismatch_rejected,
            });
        }
    }

    struct TestMekanismMod {
        registry: ModRegistry,
    }

    #[mod_api::__subscriptions]
    impl Hooks for TestMekanismMod {
        fn blocks(&self, cx: &RegistrationContext, event: &mut BlocksEvent<'_>) {
            self.registry.dispatch_blocks(cx, event);
        }

        fn items(&self, cx: &RegistrationContext, event: &mut ItemsEvent<'_>) {
            self.registry.dispatch_items(cx, event);
        }

        fn component_types(&self, cx: &RegistrationContext, event: &mut ComponentTypesEvent<'_>) {
            self.registry.dispatch_component_types(cx, event);
        }

        fn register(&self, r: &mut dyn Registrar, cx: &RegistrationContext) {
            self.registry.dispatch_register(r, cx);
        }
    }

    fn with_mekanism_package(f: impl FnOnce()) {
        mod_api::__private::with_test_package_inventory(
            vec![PackageInfo::new(
                "mekanism".into(),
                "10.8.0".into(),
                PackageKind::Code,
                Side::Both,
                vec!["mekanism".into()],
                vec![],
            )],
            f,
        );
    }

    #[test]
    fn blocks_items_and_component_types_dispatch_through_mod_registry() {
        with_mekanism_package(|| {
            let resolved = Arc::new(ResolvedSlot::new());
            let mod_impl = TestMekanismMod {
                registry: ModRegistry::new().with(SpikeContentPackage { resolved }),
            };
            assert_eq!(mod_impl.registry.package_names(), ["spike_content"]);

            let mods: Mods = vec![ModEntry::new("mekanism", Box::new(mod_impl))].into();
            mod_api::testing::with_mods(mods, || {
                let _guard = mod_api::__private::RegistrationGuard::open();
                let cx = RegistrationContext::new();

                let mut blocks = Vec::new();
                mod_api::dispatch_blocks(&cx, &mut |listen| {
                    assert!(listen(&mut |block| {
                        blocks.push(block);
                        Ok(())
                    }));
                });
                let block_ids: Vec<&str> = blocks.iter().map(|b| b.answer.id.as_str()).collect();
                assert_eq!(
                    block_ids,
                    [
                        "mekanism:osmium_ore",
                        "mekanism:enrichment_chamber",
                        "mekanism:bounding_block",
                    ]
                );
                assert!(blocks[0].answer.item);
                assert!(blocks[1].answer.item);
                assert_eq!(blocks[1].answer.components.len(), 4);
                assert!(!blocks[2].answer.item);

                let mut items = Vec::new();
                mod_api::dispatch_items(&cx, &mut |listen| {
                    assert!(listen(&mut |item| {
                        items.push(item);
                        Ok(())
                    }));
                });
                assert_eq!(
                    items
                        .iter()
                        .map(|i| i.answer.id.as_str())
                        .collect::<Vec<_>>(),
                    ["mekanism:ingot_osmium"]
                );

                let mut components = Vec::new();
                mod_api::dispatch_component_types(&cx, &mut components);
                assert_eq!(
                    components
                        .iter()
                        .map(|c| (c.answer.id.as_str(), c.answer.per_stack_instance_identity))
                        .collect::<Vec<_>>(),
                    [
                        ("mekanism:security", false),
                        ("mekanism:drive_instance", true),
                    ]
                );
            });
        });
    }

    #[test]
    fn registrar_hooks_install_and_freeze_through_install_parts_fixture() {
        with_mekanism_package(|| {
            let resolved = Arc::new(ResolvedSlot::new());
            let mod_impl = TestMekanismMod {
                registry: ModRegistry::new().with(SpikeContentPackage {
                    resolved: Arc::clone(&resolved),
                }),
            };
            let mods: Mods = vec![ModEntry::new("mekanism", Box::new(mod_impl))].into();
            mod_api::testing::with_mods(mods.clone(), || {
                mod_api::__private::part_tests::install_parts_fixture(&mods)
                    .expect("all Mekanism registrations must pass validation");

                let bundle = resolved.expect("register hook initialized ResolvedSlot");
                assert!(bundle.namespace_mismatch_rejected);
                assert_eq!(bundle.chamber_block.name(), "enrichment_chamber");
                assert!(bundle.chamber_block.item_key().is_some());
                assert_eq!(bundle.chamber_be.name(), "enrichment_chamber");
                assert_eq!(bundle.ingot.name(), "ingot_osmium");
                assert_eq!(bundle.ingot.as_single_stack().count(), 1);
                assert!(bundle.ingot.is_resource(&bundle.ingot.as_resource()));
                assert!(bundle.brine.flowing_key().is_some());
                assert!(bundle.brine.bucket_key().is_some());
                assert!(bundle.brine.block_key().is_some());
                assert_eq!(bundle.brine.as_stack(1000).amount, 1000);
                assert!(bundle.tank_fluid.flowing_key().is_none());
                assert_eq!(bundle.flame.name(), "flame");
                assert_eq!(bundle.radiation.name(), "radiation");

                // Verify frozen static custom registry is readable through FakeHost.
                let host = FakeHost::new();
                let module_reg = host
                    .registry(ModuleRegister::<TestModuleData>::registry_key())
                    .expect("mekanism:module registry frozen");
                assert_eq!(module_reg.len(), 1);
                assert_eq!(
                    bundle.jetpack_module.get(module_reg),
                    Some(&TestModuleData { max_stack: 1 })
                );
                assert_eq!(
                    bundle
                        .jetpack_module
                        .get_from_host(&host, ModuleRegister::<TestModuleData>::registry_key()),
                    Some(&TestModuleData { max_stack: 1 })
                );
            });
        });
    }
}
