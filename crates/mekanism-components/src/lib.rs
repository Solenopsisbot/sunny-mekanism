// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism data components and component-backed item containers ported to Sunrise's native mod
//! API (`mod_api`).
//!
//! Covers package A9 of the Mekanism → Sunrise port (`mekanism/common/component/*` — 73 Java files
//! plus `MekanismDataComponents.java`'s 84 `DataComponentType` declarations):
//! - [`registry`] — all 84 `mekanism:*` `ComponentEntry` declarations, [`ComponentsPackage`] for
//!   A8's [`mekanism_registration::ModRegistry`], `register_components`, and typed descriptors.
//! - [`data`] — root item components (`BlockData`, `ConfigurationData`, `FilterAware`,
//!   `FormulaComponent`, `FrequencyAware`, `LockData`, `OverflowAware`, `PasteBucketConsumption`,
//!   `SpecializedTransporter`, `StabilizedChunks`).
//! - [`side_config`] — `AttachedSideConfig` (with all 19 machine presets), `LightConfigInfo`,
//!   `AttachedEjector`, `UpgradeAware`, `TransmissionType`, `DataType`.
//! - [`predicate`] — `UpgradeTypeComponentPredicate`.
//! - [`qio`] — `DriveContents`, `DriveMetadata`, `DriveCapacity`, `PortableDashboardContents`.
//! - [`containers`] — `AttachedResources`, `HeatCapacitorData`, `ComponentBacked*` containers and
//!   stack-scaling handlers (`mod_api::ResourceHandler`, `mod_api::EnergyHandler`), builders
//!   (`ItemSlotsBuilder`, `ChemicalTanksBuilder`, `FluidTanksBuilder`, `EnergyContainerBuilder`,
//!   `HeatCapacitorBuilder`), and `ContainerTypes` / `ResourceContainerType`.

pub mod containers;
pub mod data;
pub mod nbt_codec;
pub mod predicate;
pub mod qio;
pub mod registry;
pub mod side_config;

pub use containers::chemical::{
    ChemicalTanksBuilder, ComponentBackedChemicalTank, ComponentBackedChemicalTankTank,
};
pub use containers::container_type::{
    ChemicalContainerType, ContainerTypeRegistry, ContainerTypes, EnergyContainerType,
    FluidContainerType, HeatContainerType, ItemContainerType, LAVA_DURABILITY_ARGB, MAX_BAR_WIDTH,
    ResourceContainerType, WHITE_ARGB, copy_chemicals_filtering_radioactive, lerp_discrete,
    read_list_from_nbt, read_single_from_nbt, save_list_to_nbt, save_single_to_nbt,
    storage_bar_width,
};
pub use containers::energy::{
    ComponentBackedEnergyContainer, ComponentBackedEnergyCubeContainer,
    ComponentBackedEnergyHandler, ComponentBackedResistiveEnergyContainer, EnergyContainerBuilder,
    MachineEnergyParams, STORAGE_MULTIPLIER, always_allow_energy, calculate_charge_rate,
    manual_only_energy, stabilizer_storage, upgrade_scaled_energy_per_tick, upgrade_scaled_storage,
};
pub use containers::fluid::{
    ComponentBackedFluidTank, ComponentBackedFluidTankFluidTank, FluidTanksBuilder,
};
pub use containers::heat::{
    ComponentBackedHeatCapacitor, HeatCapacitorBuilder, HeatCapacitorData,
    HeatCapacitorDataComponent,
};
pub use containers::item::{
    ABSOLUTE_MAX_STACK_SIZE, ComponentBackedBinInventorySlot, ComponentBackedInventorySlot,
    ItemSlotsBuilder,
};
pub use containers::resource::{
    AttachedChemicalsCodec, AttachedChemicalsComponent, AttachedFluidsCodec, AttachedItemsCodec,
    AttachedResources, ComponentBackedResourceContainer, ComponentBackedResourceHandler,
    ResourceContainersBuilder,
};
pub use containers::{
    AttachedContainers, BaseContainerCreator, BasicContainerCreator, ComponentBackedAccess,
    ComponentBackedListHandler, ContainerCreator, ContainsRecipe, exchange_all,
};
pub use data::{
    BlockData, BlockDataComponent, ConfigurationData, ConfigurationDataComponent, FORMULA_SLOTS,
    FilterAware, FilterAwareComponent, FilterEntry, FormulaComponent, FormulaComponentCodec,
    FrequencyAware, FrequencyAwareComponent, FrequencyIdentityData, InvalidChunkArrayLen, LockData,
    LockDataCodec, OverflowAware, OverflowAwareCodec, PasteBucketConsumption,
    PasteBucketConsumptionComponent, STABILIZER_ARRAY_SIZE, STABILIZER_MAX_LOAD_DIAMETER,
    STABILIZER_MAX_LOAD_RADIUS, SavedBlockState, SecurityModeName, SpecializedTransporter,
    SpecializedTransporterComponent, StabilizedChunks, StabilizedChunksComponent,
};
pub use nbt_codec::{ComponentCodecError, HostComponentCodec, json_to_nbt, nbt_to_json};
pub use predicate::UpgradeTypeComponentPredicate;
pub use qio::{
    DriveCapacity, DriveContents, DriveContentsComponent, DriveMetadata, DriveMetadataComponent,
    MAX_CRAFTING_WINDOWS, PORTABLE_DASHBOARD_TOTAL_SLOTS, PortableDashboardContents,
    PortableDashboardContentsCodec, SLOTS_PER_WINDOW,
};
pub use registry::{
    ComponentsPackage, FrequencyComponentKind, descriptors, frequency_component,
    register_component_types, register_components,
};
pub use side_config::{
    AttachedEjector, AttachedEjectorComponent, AttachedSideConfig, AttachedSideConfigComponent,
    DataType, LightConfigInfo, PersistentConfigInfo, TransmissionType, UpgradeAmount, UpgradeAware,
    UpgradeAwareCodec,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt_codec::{decode_uuid_tag, encode_uuid_tag};
    use mekanism_api::chemical::{ChemicalResource, ids as chem_ids};
    use mekanism_api::fluid::FluidResource;
    use mekanism_api::heat::{AMBIENT_TEMP, DEFAULT_HEAT_CAPACITY};
    use mekanism_api::relative_side::RelativeSide;
    use mekanism_api::resource::{BasicResourceContainer, LargeResourceStack, ResourceContainer};
    use mekanism_api::serialization_constants;
    use mekanism_api::text::EnumColor;
    use mekanism_api::tier::BaseTier;
    use mekanism_config::MekanismConfig;
    use mekanism_registration::{ModRegistry, NamedEntry};
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::FakeHost;
    use mod_api::{
        Component, ComponentId, ComponentTypesEvent, Compound, EnergyHandler, FluidIdentity,
        FluidStack, Hooks, HostTransaction, Identifier, ItemResource, ItemStack, JavaString,
        ModEntry, Mods, PackageInfo, PackageKind, RegistrationContext, Side, Tag, Text,
    };
    use serde_json::json;
    use std::collections::{BTreeMap, HashSet};
    use std::sync::Arc;

    fn host_with_items(items: &[&str]) -> (FakeHost, Vec<ItemResource>) {
        let mut host = FakeHost::new();
        let ids: Vec<_> = items
            .iter()
            .map(|id| Identifier::parse(id).unwrap())
            .collect();
        host.registries.resolve_items(ids.clone()).unwrap();
        for &id in items {
            host.registries
                .item_component(id, "minecraft:max_stack_size", Tag::Int(64));
        }
        let resources = ids
            .iter()
            .map(|id| ItemResource::of(&ItemStack::new(host.item_key(id).unwrap(), 1).unwrap()))
            .collect();
        (host, resources)
    }

    struct TestComponentsMod {
        registry: ModRegistry,
    }

    #[mod_api::__subscriptions]
    impl Hooks for TestComponentsMod {
        fn component_types(&self, cx: &RegistrationContext, event: &mut ComponentTypesEvent<'_>) {
            self.registry.dispatch_component_types(cx, event);
        }
    }

    #[test]
    fn all_84_component_ids_are_unique_valid_and_register_via_a8_mod_registry() {
        assert_eq!(registry::ALL.len(), 84);
        assert_eq!(registry::ALL_SPECS.len(), 84);

        let mut seen = HashSet::new();
        for (entry, spec) in registry::ALL.iter().zip(registry::ALL_SPECS.iter()) {
            assert_eq!(*entry, spec.entry);
            let id = entry.id_string();
            assert!(
                ComponentId::new(&id).is_some(),
                "invalid component id: {id}"
            );
            assert!(seen.insert(id.clone()), "duplicate component id: {id}");
        }

        // Verify subtle upstream Mekanism IDs carried in loot tables / recipes.
        assert_eq!(
            registry::STABILIZER_CHUNKS.id_string(),
            "mekanism:stabilzer_chunks"
        );
        assert_eq!(registry::SINGLE_ITEM.id_string(), "mekanism:single");
        assert_eq!(
            registry::INVERSE_REQUIRES_REPLACE.id_string(),
            "mekanism:inverse_replace"
        );
        assert_eq!(
            registry::PERSONAL_STORAGE_ID.id_string(),
            "mekanism:storage_id"
        );
        assert_eq!(registry::OVERFLOW_AWARE.id_string(), "mekanism:overflow");
        assert_eq!(registry::FILTER_AWARE.id_string(), "mekanism:filters");
        assert_eq!(registry::FORMULA_HOLDER.id_string(), "mekanism:formula");
        assert_eq!(
            frequency_component(FrequencyComponentKind::Teleporter),
            registry::TELEPORTER_FREQUENCY
        );
        assert_eq!(
            frequency_component(FrequencyComponentKind::Inventory),
            registry::INVENTORY_FREQUENCY
        );
        assert_eq!(
            frequency_component(FrequencyComponentKind::Qio),
            registry::QIO_FREQUENCY
        );

        // Dispatch through A8's ModRegistry + ComponentsPackage into Sunrise's component_types hook.
        mod_api::__private::with_test_package_inventory(
            vec![PackageInfo::new(
                "mekanism".into(),
                "10.8.0".into(),
                PackageKind::Code,
                Side::Both,
                vec!["mekanism".into()],
                vec![],
            )],
            || {
                let mod_impl = TestComponentsMod {
                    registry: ModRegistry::new().with(ComponentsPackage),
                };
                let mods: Mods = vec![ModEntry::new("mekanism", Box::new(mod_impl))].into();
                mod_api::testing::with_mods(mods, || {
                    let _guard = mod_api::__private::RegistrationGuard::open();
                    let cx = RegistrationContext::new();
                    let mut registered = Vec::new();
                    mod_api::dispatch_component_types(&cx, &mut registered);
                    assert_eq!(registered.len(), 84);
                    assert_eq!(registered[0].answer.id, "mekanism:description");
                    assert_eq!(registered[83].answer.id, "mekanism:qio_dashboard");
                });
            },
        );
    }

    #[test]
    fn attached_side_config_roundtrips_mekanism_json_nbt_and_presets() {
        let json_val = json!({
            "config": {
                "items": {
                    "side": {
                        "front": "input",
                        "left": "input",
                        "right": "output",
                        "back": "energy",
                        "top": "input",
                        "bottom": "input"
                    }
                },
                "fluids": {
                    "side": {
                        "right": "output"
                    },
                    "eject": true
                },
                "chemicals": {
                    "side": {
                        "left": "input_1",
                        "right": "input_2",
                        "front": "output"
                    },
                    "eject": true
                }
            }
        });

        let parsed: AttachedSideConfig = serde_json::from_value(json_val.clone()).unwrap();
        assert_eq!(
            parsed.config(TransmissionType::Item),
            Some(&LightConfigInfo::machine())
        );
        assert_eq!(
            parsed.config(TransmissionType::Fluid),
            Some(&LightConfigInfo::right_output())
        );
        assert_eq!(
            parsed.config(TransmissionType::Chemical),
            Some(&LightConfigInfo::two_input_and_out())
        );

        let nbt = parsed.to_tag();
        assert_eq!(AttachedSideConfig::from_tag(&nbt), Some(parsed.clone()));
        assert_eq!(
            AttachedSideConfig::from_tag(&json_to_nbt(&json_val)),
            Some(parsed.clone())
        );

        let (_, items) = host_with_items(&["minecraft:stone"]);
        let mut stack = items[0].to_stack(1).unwrap();
        stack
            .set(&descriptors::SIDE_CONFIG, parsed.clone())
            .unwrap();
        assert_eq!(stack.get(&descriptors::SIDE_CONFIG), Some(parsed.clone()));

        // Verify create_filtering_none strips DataType::None entries.
        let filtered = AttachedSideConfig::create_filtering_none([(
            TransmissionType::Chemical,
            &LightConfigInfo::right_output() as &dyn PersistentConfigInfo,
        )]);
        assert_eq!(
            filtered
                .config(TransmissionType::Chemical)
                .unwrap()
                .entries()
                .collect::<Vec<_>>(),
            vec![(RelativeSide::Right, DataType::Output)]
        );

        // Spot-check complex presets.
        let entanglo = AttachedSideConfig::entangloporter();
        assert_eq!(entanglo.config.len(), 5);
        assert_eq!(
            entanglo
                .config(TransmissionType::Heat)
                .unwrap()
                .data_type(RelativeSide::Top),
            DataType::InputOutput
        );
        let rotary = AttachedSideConfig::rotary();
        assert_eq!(
            rotary
                .config(TransmissionType::Chemical)
                .unwrap()
                .data_type(RelativeSide::Left),
            DataType::Output
        );
        assert!(
            rotary
                .config(TransmissionType::Chemical)
                .unwrap()
                .is_ejecting()
        );
    }

    #[test]
    fn attached_ejector_preserves_input_color_empty_maps_and_types_field() {
        let json_val = json!({
            "input_color": [{}, "dark_red", {}, "light_blue", {}, {}],
            "strict_input": true,
            "types": "orange"
        });
        let ejector: AttachedEjector = serde_json::from_value(json_val.clone()).unwrap();
        assert_eq!(
            ejector.input_colors,
            [
                None,
                Some(EnumColor::DarkRed),
                None,
                Some(EnumColor::Indigo),
                None,
                None
            ]
        );
        assert!(ejector.strict_input);
        assert_eq!(ejector.output_color, Some(EnumColor::Orange));
        assert_eq!(serde_json::to_value(ejector).unwrap(), json_val);

        let nbt = ejector.to_tag();
        assert_eq!(AttachedEjector::from_tag(&nbt), Some(ejector));
        assert_eq!(
            AttachedEjector::from_tag(&json_to_nbt(&json_val)),
            Some(ejector)
        );

        // Wrong input_color length must be rejected.
        let bad = json!({ "input_color": [{}], "strict_input": false });
        assert!(serde_json::from_value::<AttachedEjector>(bad).is_err());
    }

    #[test]
    fn upgrade_aware_roundtrips_and_skips_malformed_upgrades_partially() {
        let (host, items) = host_with_items(&["minecraft:iron_ingot", "minecraft:diamond"]);
        let mut upgrades = BTreeMap::new();
        upgrades.insert(Identifier::parse("mekanism:speed").unwrap(), 8);
        upgrades.insert(Identifier::parse("mekanism:energy").unwrap(), 4);

        let aware = UpgradeAware::new(
            upgrades,
            LargeResourceStack::of(items[0].clone(), 2).unwrap(),
            LargeResourceStack::empty(),
        );
        assert_eq!(
            aware.upgrade_count("mekanism:speed", 8),
            UpgradeAmount::new(8, 8)
        );
        assert_eq!(aware.upgrade_count("mekanism:energy", 8).fraction(), 0.5);
        assert_eq!(
            aware.upgrade_count("mekanism:muffling", 4),
            UpgradeAmount::EMPTY
        );

        let encoded = descriptors::UPGRADES.encode(&host, &aware).unwrap();
        let decoded = descriptors::UPGRADES.decode(&host, &encoded).unwrap();
        assert_eq!(decoded, aware);

        // Malformed upgrade entry (count 0) is skipped rather than failing the whole map.
        let raw_json = json!({
            "upgrades": {
                "mekanism:speed": 3,
                "mekanism:energy": 0,
                "not a valid id": 2
            },
            "input": {},
            "output": {}
        });
        let partial = descriptors::UPGRADES
            .decode(&host, &json_to_nbt(&raw_json))
            .unwrap();
        assert_eq!(partial.upgrades.len(), 1);
        assert_eq!(partial.upgrade_count("mekanism:speed", 8).stored, 3);
    }

    #[test]
    fn attached_resources_roundtrip_items_fluids_and_chemicals() {
        let (host, items) = host_with_items(&["minecraft:stone", "minecraft:cobblestone"]);

        // Items
        let attached_items = AttachedResources::new(vec![
            LargeResourceStack::of(items[0].clone(), 12_345).unwrap(),
            LargeResourceStack::empty(),
            LargeResourceStack::of(items[1].clone(), 1).unwrap(),
        ]);
        assert!(attached_items.has_non_empty_contents());
        let encoded = descriptors::ATTACHED_ITEMS
            .encode(&host, &attached_items)
            .unwrap();
        let decoded = descriptors::ATTACHED_ITEMS.decode(&host, &encoded).unwrap();
        assert_eq!(decoded, attached_items);

        // Fluids
        let water = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 1,
            components: None,
        });
        let attached_fluids = AttachedResources::new(vec![
            LargeResourceStack::of(water, 64_000).unwrap(),
            LargeResourceStack::empty(),
        ]);
        let f_encoded = descriptors::ATTACHED_FLUIDS
            .encode(&host, &attached_fluids)
            .unwrap();
        let f_decoded = descriptors::ATTACHED_FLUIDS
            .decode(&host, &f_encoded)
            .unwrap();
        assert_eq!(f_decoded, attached_fluids);

        // Chemicals (both HostComponentCodec and host-free mod_api::Component)
        let hydrogen = ChemicalResource::parse(chem_ids::HYDROGEN).unwrap();
        let attached_chems = AttachedResources::new(vec![
            LargeResourceStack::empty(),
            LargeResourceStack::of(hydrogen, 500_000).unwrap(),
        ]);
        let c_nbt = descriptors::ATTACHED_CHEMICALS.encode(attached_chems.clone());
        assert_eq!(
            descriptors::ATTACHED_CHEMICALS.decode(&c_nbt),
            Some(attached_chems.clone())
        );

        // Invalid entry in containers list falls back to empty (orEmptyCodec).
        let broken = json!({
            "containers": [
                {},
                { "type": "mekanism:hydrogen", "amount": 250 },
                { "type": "mekanism:empty", "amount": 100 }
            ]
        });
        let decoded_chems = descriptors::ATTACHED_CHEMICALS
            .decode(&json_to_nbt(&broken))
            .unwrap();
        assert_eq!(decoded_chems.len(), 3);
        assert!(decoded_chems.get(0).unwrap().is_empty());
        assert_eq!(decoded_chems.get(1).unwrap().amount(), 250);
        assert!(decoded_chems.get(2).unwrap().is_empty());
    }

    #[test]
    fn heat_capacitor_data_roundtrips_ambient_and_explicit_values() {
        let ambient = HeatCapacitorData::ambient(10.0).unwrap();
        assert!(ambient.is_ambient());
        assert_eq!(ambient.temperature(), AMBIENT_TEMP);
        assert_eq!(ambient.heat_or_ambient(), AMBIENT_TEMP * 10.0);

        let tag = ambient.to_tag();
        assert_eq!(HeatCapacitorData::from_tag(&tag), Some(ambient));

        // Empty JSON object decodes to ambient with default heat_capacity = 1.0.
        let default_from_json: HeatCapacitorData = serde_json::from_value(json!({})).unwrap();
        assert_eq!(
            default_from_json,
            HeatCapacitorData::ambient(DEFAULT_HEAT_CAPACITY).unwrap()
        );

        let heated = ambient.with_heat(4_500.0).unwrap();
        assert!(!heated.is_ambient());
        assert_eq!(heated.temperature(), 450.0);
        let json_val = serde_json::to_value(heated).unwrap();
        assert_eq!(json_val, json!({ "heat": 4500.0, "heat_capacity": 10.0 }));
        assert_eq!(
            serde_json::from_value::<HeatCapacitorData>(json_val).unwrap(),
            heated
        );

        // Invalid heat (< 0) or capacity (< 1) rejected.
        assert!(HeatCapacitorData::from_tag(&json_to_nbt(&json!({ "heat": -1.0 }))).is_none());
        assert!(
            HeatCapacitorData::from_tag(&json_to_nbt(&json!({ "heat_capacity": 0.5 }))).is_none()
        );
    }

    #[test]
    fn root_components_roundtrip_exact_mekanism_formats() {
        let (host, items) =
            host_with_items(&["minecraft:chest", "minecraft:oak_planks", "minecraft:stick"]);

        // BlockData
        let mut props = BTreeMap::new();
        props.insert("facing".into(), "north".into());
        let mut be = Compound::new();
        be.insert(
            JavaString::from("id"),
            Tag::String("minecraft:chest".into()),
        );
        let block_data = BlockData::new(
            SavedBlockState::with_properties(Identifier::parse("minecraft:chest").unwrap(), props),
            Some(be),
        );
        assert!(block_data.has_data());
        assert!(!BlockData::none().has_data());
        let bd_tag = block_data.to_tag();
        assert_eq!(BlockData::from_tag(&bd_tag), Some(block_data.clone()));
        let relocated = block_data.relocated_block_entity_tag(10, 64, -5).unwrap();
        assert_eq!(relocated.get(&JavaString::from("x")), Some(&Tag::Int(10)));
        assert_eq!(relocated.get(&JavaString::from("y")), Some(&Tag::Int(64)));
        assert_eq!(relocated.get(&JavaString::from("z")), Some(&Tag::Int(-5)));

        // ConfigurationData
        assert!(ConfigurationData::new(Some(Compound::new())).is_empty());
        let mut cfg = Compound::new();
        cfg.insert(
            JavaString::from(serialization_constants::DATA_NAME),
            Tag::String("block.mekanism.enrichment_chamber".into()),
        );
        let cfg_data = ConfigurationData::new(Some(cfg));
        assert_eq!(
            cfg_data.data_name_key().as_deref(),
            Some("block.mekanism.enrichment_chamber")
        );
        assert_eq!(
            ConfigurationData::from_tag(&cfg_data.to_tag()),
            Some(cfg_data)
        );
        assert_eq!(
            ConfigurationData::from_tag(&ConfigurationData::NONE.to_tag()),
            Some(ConfigurationData::NONE)
        );

        // FilterAware (promotePartial skips non-compound entries)
        let filter_tag = json_to_nbt(&json!({
            "filters": [
                { "type": "mekanism:itemstack", "enabled": 1 },
                "corrupted_entry",
                { "type": "mekanism:tag", "enabled": 0 }
            ]
        }));
        let filter_aware = FilterAware::from_tag(&filter_tag).unwrap();
        assert_eq!(filter_aware.filters.len(), 2);
        assert_eq!(
            FilterAware::from_tag(&filter_aware.to_tag()),
            Some(filter_aware)
        );

        // FormulaComponent (9 slots, ingredient aggregation, orElse fallback)
        let mut grid: [Option<ItemResource>; 9] = std::array::from_fn(|_| None);
        grid[0] = Some(items[1].clone());
        grid[1] = Some(items[1].clone());
        grid[4] = Some(items[2].clone());
        let formula = FormulaComponent::new(grid, false).as_invalid();
        assert!(formula.has_items());
        assert!(formula.invalid);
        assert_eq!(
            formula.ingredient_counts(),
            vec![(items[1].clone(), 2), (items[2].clone(), 1)]
        );
        let f_tag = descriptors::FORMULA_HOLDER.encode(&host, &formula).unwrap();
        assert_eq!(
            descriptors::FORMULA_HOLDER.decode(&host, &f_tag),
            Some(formula)
        );
        // Wrong slot count falls back to EMPTY via orElse.
        let bad_formula = descriptors::FORMULA_HOLDER
            .decode(&host, &json_to_nbt(&json!({ "items": [] })))
            .unwrap();
        assert!(bad_formula.is_empty());

        // FrequencyAware
        let owner = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210u128;
        let identity =
            FrequencyIdentityData::named("main-grid", SecurityModeName::Trusted, Some(owner))
                .unwrap();
        let freq: FrequencyAware<()> = FrequencyAware::from_identity(identity);
        assert_eq!(freq.owner(), Some(owner));
        let freq_tag = freq.to_tag();
        assert_eq!(
            FrequencyAware::<()>::from_tag(&freq_tag),
            Some(freq.clone())
        );
        let freq_json = serde_json::to_value(&freq).unwrap();
        assert_eq!(
            serde_json::from_value::<FrequencyAware<()>>(freq_json).unwrap(),
            freq
        );
        assert_eq!(
            FrequencyAware::<()>::from_tag(&Tag::Compound(Compound::new())),
            Some(FrequencyAware::none())
        );

        // LockData
        let lock = LockData::create(Some(items[0].clone()));
        let lock_tag = descriptors::LOCK.encode(&host, &lock).unwrap();
        assert_eq!(descriptors::LOCK.decode(&host, &lock_tag), Some(lock));
        let empty_lock = descriptors::LOCK
            .decode(&host, &json_to_nbt(&json!({ "output": {} })))
            .unwrap();
        assert!(empty_lock.is_empty());

        // OverflowAware (merges duplicates in order, skips count <= 0)
        let overflow = OverflowAware::from_entries([
            (items[1].clone(), 10),
            (items[2].clone(), 3),
            (items[1].clone(), 5),
        ]);
        assert_eq!(
            overflow.entries(),
            &[(items[1].clone(), 15), (items[2].clone(), 3)]
        );
        let ov_tag = descriptors::OVERFLOW_AWARE
            .encode(&host, &overflow)
            .unwrap();
        assert_eq!(
            descriptors::OVERFLOW_AWARE.decode(&host, &ov_tag),
            Some(overflow)
        );

        // PasteBucketConsumption
        let paste_json = serde_json::to_value(PasteBucketConsumption::INSTANCE).unwrap();
        assert_eq!(paste_json, json!({}));
        assert_eq!(
            PasteBucketConsumption::from_tag(&PasteBucketConsumption::INSTANCE.to_tag()),
            Some(PasteBucketConsumption::INSTANCE)
        );
        let (nutrition, sat) =
            PasteBucketConsumption::nutrition_and_saturation(&MekanismConfig::new().general);
        assert!(nutrition > 0);
        assert!(sat > 0.0);

        // SpecializedTransporter
        let st = SpecializedTransporter::new(
            BaseTier::Basic,
            Text::translate("description.mekanism.restrictive_transporter", Vec::new()),
        );
        let st_tag = st.to_tag();
        // Default tier Basic is omitted in NBT.
        assert!(st_tag.get(serialization_constants::TIER).is_none());
        assert_eq!(SpecializedTransporter::from_tag(&st_tag), Some(st));
        let bad_st = json_to_nbt(&json!({ "tier": "creative", "details": "x" }));
        assert!(SpecializedTransporter::from_tag(&bad_st).is_none());

        // StabilizedChunks (25 bytes, wrong length -> NONE)
        let chunks = StabilizedChunks::from_grid(|x, z| x == 2 && z == 2);
        assert!(chunks.loaded_at(2, 2));
        assert!(!chunks.loaded_at(0, 0));
        assert_eq!(StabilizedChunks::from_tag(&chunks.to_tag()), Some(chunks));
        let wrong_len = Tag::ByteArray(vec![1, 0, 1]);
        assert_eq!(
            StabilizedChunks::from_tag(&wrong_len),
            Some(StabilizedChunks::NONE)
        );

        // UUID roundtrip
        assert_eq!(decode_uuid_tag(&encode_uuid_tag(owner)), Some(owner));
    }

    #[test]
    fn qio_components_and_upgrade_predicate_roundtrip() {
        let (host, items) = host_with_items(&["minecraft:stone", "mekanism:upgrade_speed"]);

        // DriveContents with alias merging
        let u1 = 0x1111_2222_3333_4444_5555_6666_7777_8888u128;
        let u2 = 0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_1111u128;
        let drive = DriveContents::from_entries([(u1, 1_000), (u2, 250)]);
        let raw_longs = drive.serialize_item_map();
        assert_eq!(raw_longs.len(), 6);
        assert_eq!(DriveContents::read_serialized_item_map(&raw_longs), drive);
        assert_eq!(
            DriveContents::from_tag(&drive.to_tag()),
            Some(drive.clone())
        );

        // Alias remapping merges u2 into u1.
        let merged = DriveContents::read_serialized_item_map_with_aliases(&raw_longs, |id| {
            if id == u2 { u1 } else { id }
        });
        assert_eq!(merged.len(), 1);
        assert_eq!(merged.get(u1), Some(1_250));
        // Invalid triple length decodes to EMPTY.
        assert_eq!(
            DriveContents::read_serialized_item_map(&[1, 2]),
            DriveContents::EMPTY
        );

        // DriveMetadata
        let meta = DriveMetadata::new(1_250, 2, DriveCapacity::new(16_000, 128).unwrap()).unwrap();
        assert!(!meta.is_empty());
        let meta_json = serde_json::to_value(meta).unwrap();
        assert_eq!(
            meta_json,
            json!({
                "count": 1250,
                "types": 2,
                "capacity": { "count": 16000, "types": 128 }
            })
        );
        assert_eq!(DriveMetadata::from_tag(&meta.to_tag()), Some(meta));
        assert!(
            DriveMetadata::from_tag(&json_to_nbt(&json!({
                "count": -1,
                "types": 0,
                "capacity": { "count": 1, "types": 1 }
            })))
            .is_none()
        );

        // PortableDashboardContents (27 slots)
        let dash = PortableDashboardContents::empty()
            .with_item(2, 8, Some(items[0].clone()), 64)
            .unwrap()
            .unwrap();
        assert!(matches!(
            dash.with_item(2, 8, Some(items[0].clone()), -1),
            Err(mekanism_api::preconditions::PreconditionError::NegativeI64(
                -1
            ))
        ));
        assert_eq!(dash.slot_contents(2, 8).unwrap().amount(), 64);
        assert!(dash.slot_contents(3, 0).is_none());
        let dash_tag = descriptors::QIO_DASHBOARD.encode(&host, &dash).unwrap();
        assert_eq!(
            descriptors::QIO_DASHBOARD.decode(&host, &dash_tag),
            Some(dash)
        );

        // UpgradeTypeComponentPredicate
        let pred = UpgradeTypeComponentPredicate::parse("mekanism:speed").unwrap();
        assert_eq!(
            serde_json::to_value(&pred).unwrap(),
            json!("mekanism:speed")
        );
        assert_eq!(
            serde_json::from_value::<UpgradeTypeComponentPredicate>(json!("mekanism:speed"))
                .unwrap(),
            pred
        );
        let mut upgrade_stack = items[1].to_stack(1).unwrap();
        upgrade_stack
            .set(
                &descriptors::UPGRADE_TYPE,
                Identifier::parse("mekanism:speed").unwrap(),
            )
            .unwrap();
        assert!(pred.matches_stack(&host, &upgrade_stack));
    }

    #[test]
    fn container_types_nbt_redstone_bars_and_builders() {
        let (mut host, items) =
            host_with_items(&["minecraft:stone", "mekanism:enrichment_chamber"]);
        let chamber_key = items[1].item();

        // ItemSlotsBuilder + ContainerTypes
        let slot_creator = ItemSlotsBuilder::builder()
            .add_basic_factory_slots(3, Arc::new(|_, _| true), true)
            .add_qio_dashboard_slots()
            .build();
        // 3 * 3 factory slots + 3 * 10 QIO dashboard slots = 39 slots.
        assert_eq!(slot_creator.total_containers(), 39);
        assert_eq!(slot_creator.init_storage().len(), 39);

        let types = ContainerTypes::new();
        assert!(!types.any_supports(chamber_key));
        types
            .item
            .registry()
            .add_default_creator(chamber_key, Arc::new(slot_creator));
        assert!(types.any_supports(chamber_key));
        assert_eq!(types.item.registry().container_count(chamber_key), 39);

        // Tile list NBT save/read ("container" byte index)
        let s0 = BasicResourceContainer::<ItemResource>::new(
            64,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
        )
        .unwrap();
        let s1 = BasicResourceContainer::<ItemResource>::new(
            64,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
        )
        .unwrap();
        s1.set_contents(LargeResourceStack::of(items[0].clone(), 32).unwrap(), None)
            .unwrap();

        let mut tile_nbt = Compound::new();
        save_list_to_nbt(
            &mut tile_nbt,
            types.item.registry().tag(),
            &[&s0, &s1],
            |slot, out| slot.serialize_tag(&host, &mekanism_api::inventory::ItemResourceCodec, out),
        );
        // Only slot 1 (non-empty) was saved with container byte 1.
        let Tag::List(saved_entries) = tile_nbt
            .get(&JavaString::from(serialization_constants::ITEMS))
            .unwrap()
        else {
            panic!("expected items list");
        };
        assert_eq!(saved_entries.len(), 1);
        assert_eq!(
            saved_entries[0].get(serialization_constants::CONTAINER),
            Some(&Tag::Byte(1))
        );

        let r0 = BasicResourceContainer::<ItemResource>::new(
            64,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
        )
        .unwrap();
        let r1 = BasicResourceContainer::<ItemResource>::new(
            64,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
        )
        .unwrap();
        read_list_from_nbt(
            &tile_nbt,
            types.item.registry().tag(),
            &[&r0, &r1],
            |slot, inp| {
                slot.deserialize_tag(&host, &mekanism_api::inventory::ItemResourceCodec, inp);
            },
        );
        assert!(r0.is_empty());
        assert_eq!(r1.amount_as_long(), 32);

        // Comparator redstone signal (half-full single slot -> floor(0.5 * 14) + 1 = 8)
        assert_eq!(
            ItemContainerType::redstone_signal_from_container(&host, &s1),
            8
        );
        assert_eq!(
            ItemContainerType::redstone_signal_from_containers(&host, &[&s0, &s1]),
            4
        );
        assert_eq!(storage_bar_width(0.0), 0);
        assert_eq!(storage_bar_width(0.5), 7);
        assert_eq!(storage_bar_width(1.0), 13);

        // Upgrade-scaled storage math, with a plain enrichment chamber's `AttributeEnergy`
        // (usage 5 J/t, `TileEntityElectricMachine.BASE_TICKS_REQUIRED` 200, multiplier 1) and
        // `general.maxUpgradeMultiplier` 10.
        let params = MachineEnergyParams {
            base_usage: 5,
            base_ticks_required: 200,
            base_multiplier: 1,
            max_upgrades: 8,
        };
        // `getStorage()` = usage * max(ticks, 4) * multiplier = 5 * 200.
        assert_eq!(params.base_storage(), 1_000);
        assert_eq!(
            upgrade_scaled_storage(
                params,
                UpgradeAmount::new(0, 8),
                UpgradeAmount::new(0, 8),
                10,
                false,
            ),
            1_000
        );
        // Speed 8/8: ceil(5 * 10^2) = 500 J/t, ticks 200 * 10^-1 = 20 -> 500 * 20.
        assert_eq!(
            upgrade_scaled_storage(
                params,
                UpgradeAmount::new(8, 8),
                UpgradeAmount::new(0, 8),
                10,
                false,
            ),
            10_000
        );
        // Energy 8/8, no speed: ceil(5 * 10^-1) = 1 J/t, ticks 200 -> 1 * 200.
        assert_eq!(
            upgrade_scaled_storage(
                params,
                UpgradeAmount::new(0, 8),
                UpgradeAmount::new(8, 8),
                10,
                false,
            ),
            200
        );
        // An elite factory (5 processes) scales its multiplier, so storage is 5 * 200 * 5.
        let factory = MachineEnergyParams {
            base_multiplier: 5,
            ..params
        };
        assert_eq!(factory.base_storage(), 5_000);
        // Storage multiplier floors at `AttributeEnergy.STORAGE_MULTIPLIER`.
        assert_eq!(params.multiplier(1), 4);

        // Transactional component-backed energy + stack-count scaling via FakeHost::scratch_stack
        let battery_stack = items[1].to_stack(2).unwrap();
        let committed = host
            .scratch_stack(battery_stack, |host, tx, place| -> Result<(), ()> {
                let handler = ComponentBackedEnergyHandler::new(
                    ComponentBackedAccess::captured(place.clone(), host, true),
                    |p| {
                        Arc::new(ComponentBackedEnergyContainer::new(
                            p,
                            always_allow_energy(),
                            always_allow_energy(),
                            Arc::new(|_| 1_000),
                            None,
                            None,
                        ))
                    },
                );
                // 2 stacked batteries -> 2000 total capacity.
                assert_eq!(handler.capacity(host), 2_000);
                let inserted = handler.insert(host, tx, 500).unwrap();
                assert_eq!(inserted, 500);
                assert_eq!(handler.amount(host), 500);
                let extracted = handler.extract(host, tx, 100).unwrap();
                assert_eq!(extracted, 100);
                assert_eq!(handler.amount(host), 400);
                Ok(())
            })
            .unwrap();
        // Each of the 2 stacked items now stores 200 FE in `mekanism:energy`.
        let ((), final_stack) = committed;
        let final_stack = final_stack.unwrap();
        assert_eq!(final_stack.count(), 2);
        assert_eq!(final_stack.get(&descriptors::ATTACHED_ENERGY), Some(200));
    }

    /// `ResourceContainerType#dumpContents` (`ResourceContainerType.java:240-248`): the tank's
    /// stack, then `clearContents`. Java's subclasses add their world side effect around it
    /// (`ChemicalContainerType.java:83-88`); the port answers what left the tank so the caller can.
    #[test]
    fn dumping_a_tank_answers_its_stack_and_clears_it() {
        let (_host, items) = host_with_items(&["minecraft:stone"]);
        let tank = BasicResourceContainer::<ItemResource>::new(
            64,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            ItemContainerType::dump_contents(&tank),
            None,
            "an empty tank has nothing to dump"
        );

        tank.set_contents(LargeResourceStack::of(items[0].clone(), 32).unwrap(), None)
            .unwrap();
        let dumped = ItemContainerType::dump_contents(&tank).expect("the tank held something");
        assert_eq!(dumped.resource(), Some(&items[0]));
        assert_eq!(dumped.amount(), 32);
        assert!(tank.is_empty(), "the dump cleared the tank");
    }
}
