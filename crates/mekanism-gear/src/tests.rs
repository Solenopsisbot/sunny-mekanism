// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tests for the module system's data: the container's codec, the module's immutability rules and
//! the registry's declarations.
//!
//! Expected values come from Mekanism's own code: `MekanismModules.java`'s builders for stack
//! sizes, exclusivity and config defaults, `Module.withReplacedConfig`/`withReplacedInstallCount`
//! for the swap rules, and `ModuleContainer.CODEC` for the tag shape.

use crate::component::ModuleContainerCodec;
use crate::container::InstalledModules;
use crate::mekasuit::{JetpackUnitMode, SprintBoost, ThrustMultiplier};
use crate::module::Module;
use crate::registry::Modules;
use mekanism_api::gear::AnyModule;
use mekanism_api::gear::config::ModuleBooleanConfig;
use mekanism_api::gear::config::enabled_key;
use mod_api::testing::FakeHost;
use mod_api::{Identifier, Tag};

/// The jetpack module's declaration.
fn jetpack() -> &'static mekanism_api::gear::ModuleData {
    Modules::module(&Identifier::parse("mekanism:jetpack_unit").unwrap()).expect("declared")
}

/// The locomotive boosting unit's declaration.
fn locomotive() -> &'static mekanism_api::gear::ModuleData {
    Modules::module(&Identifier::parse("mekanism:locomotive_boosting_unit").unwrap())
        .expect("declared")
}

/// A module config id.
fn id(name: &str) -> Identifier {
    Identifier::parse(name).unwrap()
}

#[test]
fn every_declared_module_has_mekanisms_stack_size_and_flags() {
    // `MekanismModules.java`: the jetpack stacks to four, handles mode changes, draws on the HUD
    // and claims the jump override channel.
    let jetpack = jetpack();
    assert_eq!(jetpack.max_stack_size(), 4);
    assert!(jetpack.is_exclusive(mekanism_api::gear::ExclusiveFlag::OverrideJump.mask()));
    assert!(!jetpack.is_no_disable());
    let module = Module::new(jetpack, 4).unwrap();
    assert!(module.boolean_config_or_false(&id("mekanism:enabled")));
    assert!(module.boolean_config_or_false(&id("mekanism:handle_mode_change")));
    assert!(module.boolean_config_or_false(&id("mekanism:render_hud")));

    // The energy unit stacks to eight and cannot be disabled.
    let energy = Modules::module(&id("mekanism:energy_unit")).expect("declared");
    assert_eq!(energy.max_stack_size(), 8);
    assert!(energy.is_no_disable());

    // The vision enhancement unit starts disabled and stacks to four.
    let vision = Modules::module(&id("mekanism:vision_enhancement_unit")).expect("declared");
    assert_eq!(vision.max_stack_size(), 4);
    let module = Module::new(vision, 1).unwrap();
    assert!(!module.boolean_config_or_false(&enabled_key()));

    // The elytra's mode handling starts off.
    let elytra = Modules::module(&id("mekanism:elytra_unit")).expect("declared");
    let module = Module::new(elytra, 1).unwrap();
    assert!(!module.boolean_config_or_false(&handles_key()));
}

/// `ModuleConfig.HANDLES_MODE_CHANGE_KEY`.
fn handles_key() -> Identifier {
    id("mekanism:handle_mode_change")
}

#[test]
fn the_jetpack_configs_default_as_mekanism_declares_them() {
    let module = Module::new(jetpack(), 4).unwrap();
    assert_eq!(module.installed_count(), 4);
    // `ModuleEnumConfig.create(JETPACK_MODE, JetpackMode.NORMAL)`.
    assert_eq!(
        crate::mekasuit::enum_config::<JetpackUnitMode>(&module, &id("mekanism:jetpack_mode")),
        Ok(JetpackUnitMode::Normal)
    );
    // Both thrust multipliers default to NORMAL and are bounded to installed + 2 variants.
    assert_eq!(
        crate::mekasuit::enum_config::<ThrustMultiplier>(&module, &id("mekanism:jetpack_mult")),
        Ok(ThrustMultiplier::Normal)
    );
    let config = module
        .config(&id("mekanism:jetpack_mult"))
        .and_then(|config| {
            config
                .as_any()
                .downcast_ref::<mekanism_api::gear::config::ModuleEnumConfig<ThrustMultiplier>>()
        })
        .expect("thrust config");
    // `ThrustMultiplier.NORMAL` with `installed + 1` = five selectable values at four units.
    assert_eq!(config.selectable_count(), 5);
}

#[test]
fn a_container_round_trips_through_its_component() {
    let host = FakeHost::new();
    let mut first = Module::new(jetpack(), 3).unwrap();
    // Change the mode the way a module tweak would, so the tag carries a non-default value.
    let config = first
        .config(&id("mekanism:jetpack_mode"))
        .and_then(|config| {
            config
                .as_any()
                .downcast_ref::<mekanism_api::gear::config::ModuleEnumConfig<JetpackUnitMode>>()
        })
        .expect("jetpack mode")
        .with(JetpackUnitMode::Disabled)
        .expect("valid");
    first = first.with_replaced_config(Box::new(config)).unwrap();
    let mut second = Module::new(locomotive(), 3).unwrap();
    let config = second
        .config(&id("mekanism:sprint_boost"))
        .and_then(|config| {
            config
                .as_any()
                .downcast_ref::<mekanism_api::gear::config::ModuleEnumConfig<SprintBoost>>()
        })
        .expect("sprint boost")
        .with(SprintBoost::High)
        .expect("valid");
    second = second.with_replaced_config(Box::new(config)).unwrap();
    let container =
        InstalledModules::create(vec![first.clone(), second.clone()], Default::default());

    let tag = ModuleContainerCodec
        .encode_tag(&host, &container)
        .expect("encodes");
    let decoded = ModuleContainerCodec
        .decode_tag(&host, &tag)
        .expect("decodes");
    assert!(decoded.failed.is_empty());
    assert_eq!(decoded.container.module_list(), [first, second].as_slice());
    // The default configs re-encode to the same tag, so the shape is stable.
    let again = ModuleContainerCodec
        .encode_tag(&host, &decoded.container)
        .expect("re-encodes");
    assert_eq!(tag, again);
}

#[test]
fn a_module_tag_carries_its_type_count_and_config_list() {
    let host = FakeHost::new();
    let module = Module::new(jetpack(), 2).unwrap();
    let container = InstalledModules::create(vec![module], Default::default());
    let tag = ModuleContainerCodec
        .encode_tag(&host, &container)
        .expect("encodes");
    let modules = match tag.get("modules") {
        Some(Tag::List(modules)) => modules,
        other => panic!("expected a module list, got {other:?}"),
    };
    assert_eq!(modules.len(), 1);
    assert_eq!(
        modules[0].get("type"),
        Some(&Tag::String(mod_api::JavaString::from(
            "mekanism:jetpack_unit"
        )))
    );
    assert_eq!(modules[0].get("amount"), Some(&Tag::Int(2)));
    let configs = match modules[0].get("config") {
        Some(Tag::List(configs)) => configs,
        other => panic!("expected a config list, got {other:?}"),
    };
    // enabled, handle_mode_change, render_hud, jetpack_mode, jetpack_mult, jetpack_mult.hover.
    assert_eq!(configs.len(), 6);
    assert_eq!(
        configs[0].get("name"),
        Some(&Tag::String(mod_api::JavaString::from("mekanism:enabled")))
    );
}

#[test]
fn an_unknown_module_type_is_reported_and_skipped() {
    let host = FakeHost::new();
    let mut compound = mod_api::Compound::new();
    compound.insert(
        mod_api::JavaString::from("type"),
        Tag::String(mod_api::JavaString::from("mekanism:not_a_module")),
    );
    compound.insert(mod_api::JavaString::from("amount"), Tag::Int(1));
    let mut container = mod_api::Compound::new();
    container.insert(
        mod_api::JavaString::from("modules"),
        Tag::List(vec![Tag::Compound(compound)]),
    );
    // ModuleContainer.java:49-50 requires both the module list and the enchantments.
    assert!(
        ModuleContainerCodec
            .decode_tag(&host, &Tag::Compound(container.clone()))
            .is_none()
    );
    container.insert(
        "enchantments".into(),
        crate::component::encode_enchantments(&Default::default()),
    );
    let decoded = ModuleContainerCodec
        .decode_tag(&host, &Tag::Compound(container))
        .expect("decodes");
    assert_eq!(decoded.container.module_list().len(), 0);
    assert_eq!(decoded.failed.len(), 1);
}

#[test]
fn changing_the_install_count_keeps_values_that_still_fit() {
    // A two-unit locomotive unit can select LOW and MED; four units can select up to ULTRA.
    let mut module = Module::new(locomotive(), 2).unwrap();
    let config = module
        .config(&id("mekanism:sprint_boost"))
        .and_then(|config| {
            config
                .as_any()
                .downcast_ref::<mekanism_api::gear::config::ModuleEnumConfig<SprintBoost>>()
        })
        .expect("sprint boost")
        .with(SprintBoost::Med)
        .expect("MED fits two units");
    module = module.with_replaced_config(Box::new(config)).unwrap();

    let four = module.with_replaced_install_count(4).unwrap();
    assert_eq!(four.installed_count(), 4);
    assert_eq!(
        crate::mekasuit::enum_config::<SprintBoost>(&four, &id("mekanism:sprint_boost")),
        Ok(SprintBoost::Med)
    );

    // Back down to one unit, where MED no longer fits: the default comes back.
    let one = four.with_replaced_install_count(1).unwrap();
    assert_eq!(one.installed_count(), 1);
    assert_eq!(
        crate::mekasuit::enum_config::<SprintBoost>(&one, &id("mekanism:sprint_boost")),
        Ok(SprintBoost::Low)
    );
}

#[test]
fn an_out_of_range_packet_config_is_refused() {
    let module = Module::new(locomotive(), 1).unwrap();
    // A client claiming ULTRA on a one-unit module.
    let forged = mekanism_api::gear::config::ModuleEnumConfig::create(
        id("mekanism:sprint_boost"),
        SprintBoost::Ultra,
    );
    let result = module.try_with_replaced_config(Box::new(forged), true);
    // Module.java:288 and ModuleEnumConfig.java:175-176 reject the out-of-range value.
    assert!(result.is_err());
}

#[test]
fn an_unknown_config_name_is_refused() {
    let module = Module::new(locomotive(), 1).unwrap();
    let config = ModuleBooleanConfig::create(id("mekanism:nonexistent"), true);
    assert!(
        module
            .try_with_replaced_config(Box::new(config), false)
            .is_err()
    );
}

#[test]
fn a_container_keeps_one_entry_per_type_with_the_last_value() {
    let two = Module::new(locomotive(), 2).unwrap();
    let four = Module::new(locomotive(), 4).unwrap();
    let container = InstalledModules::create(vec![two, four.clone()], Default::default());
    assert_eq!(container.module_list().len(), 1);
    assert_eq!(
        container.installed_count(&id("mekanism:locomotive_boosting_unit")),
        4
    );
    assert_eq!(container.module_list()[0], four);
}

#[test]
fn a_module_is_enabled_unless_it_started_disabled() {
    let enabled = Module::new(locomotive(), 1).unwrap();
    assert!(enabled.is_enabled());
    let disabled = Module::new(
        Modules::module(&id("mekanism:vision_enhancement_unit")).expect("declared"),
        1,
    )
    .unwrap();
    assert!(!disabled.is_enabled());
    // `Module.handlesModeChange` (`Module.java:316`) is
    // `handleModeChange && (isEnabled() || customModule.canChangeModeWhenDisabled(this))`, and the
    // vision enhancement unit answers `true` while off (`ModuleVisionEnhancementUnit.java:36`), so
    // a disabled one still answers the mode key.
    assert!(disabled.handles_mode_change());
    // The elytra's mode handling starts off (`modeChangeDisabledByDefault`), so it answers nothing
    // until it is switched on.
    let elytra = Module::new(
        Modules::module(&id("mekanism:elytra_unit")).expect("declared"),
        1,
    )
    .unwrap();
    assert!(elytra.is_enabled());
    assert!(!elytra.handles_mode_change_raw());
    assert!(!elytra.handles_mode_change());
}

#[test]
fn every_registered_module_id_is_unique_and_namespaced() {
    let mut ids = std::collections::BTreeSet::new();
    for entry in Modules::all() {
        let id = entry.data.id();
        assert_eq!(id.namespace(), "mekanism");
        assert!(ids.insert(id.to_string()), "duplicate module id {id}");
        assert_eq!(entry.entry.registry_id().to_string(), id.to_string());
    }
    assert!(ids.contains("mekanism:jetpack_unit"));
    assert!(ids.contains("mekanism:soul_surfer_unit"));
}

#[test]
fn missing_required_config_refuses_the_install_before_writing_the_stack() {
    use crate::{ColorModulationUnit, container::ContainerError};
    use mekanism_api::gear::{ModuleDataBuilder, config::ModuleConfigError};
    use mod_api::{HostTransaction, ItemStack, prelude::ItemsHost};

    // ModuleColorModulationUnit.java:16 reads COLOR via getConfigOrThrow in Module.java:106.
    let malformed = Box::leak(Box::new(
        ModuleDataBuilder::custom(|module| {
            Ok(std::sync::Arc::new(ColorModulationUnit::new(module)?))
        })
        .build(id("example:color"))
        .unwrap(),
    ));
    let mut host = FakeHost::new();
    let item = id("mekanism:mekasuit_helmet");
    host.registries.resolve_items([item.clone()]).unwrap();
    let original = ItemStack::new(host.item_key(&item).unwrap(), 1).unwrap();
    let ((), after) = host
        .scratch_stack(original.clone(), |host, tx, place| {
            let empty = InstalledModules::empty();
            assert_eq!(
                empty.add_module(host, tx, place, malformed, 1),
                Err(ContainerError::Config(ModuleConfigError::MissingConfig(
                    id("mekanism:color")
                )))
            );
            Ok::<_, ()>(())
        })
        .unwrap();
    assert_eq!(after, Some(original));
}

#[test]
fn construction_and_component_decode_refuse_invalid_counts() {
    use mekanism_api::gear::config::ModuleConfigError;
    // Module.java:51 requires a positive amount. MekanismModules.JETPACK_UNIT stacks to four.
    for installed in [0, 5] {
        let data = jetpack();
        let tag = Tag::compound([
            ("type", Tag::String("mekanism:jetpack_unit".into())),
            ("amount", Tag::Int(installed as i32)),
        ]);
        let error = ModuleConfigError::InvalidInstallCount {
            installed,
            maximum: 4,
        };
        assert_eq!(Module::new(data, installed).unwrap_err(), error);
        assert_eq!(
            crate::component::decode_module(&FakeHost::new(), &tag).unwrap_err(),
            error
        );
    }
}
