// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The `mekanism:module_container` data component: how a container and its modules are stored on
//! an item (`mekanism.common.content.gear.ModuleContainer`'s `CODEC`).
//!
//! Mekanism attaches a `Codec<ModuleContainer>` to a `DataComponentType`; Sunrise hands a mod a
//! raw NBT [`Tag`] for its own components, so this module is that codec written against the same
//! shape. It is therefore exactly what Mekanism's own data files and existing item stacks hold:
//!
//! ```text
//! mekanism:module_container: {
//!     modules: [ { type: "mekanism:jetpack_unit", amount: 3, config: [ {name: ..., value: ...} ] } ],
//!     enchantments: { levels: { "minecraft:soul_speed": 3 }, show_in_tooltip: 1b }
//! }
//! ```
//!
//! A module's `config` is positional, decoded against the *install count*: the tag carries the
//! count, the codec for that count says which configs it has and in what order, and a missing list
//! means the defaults for that count — which is why a one-unit module and a four-unit module of the
//! same type can round-trip through the same tag.

use crate::container::InstalledModules;
use crate::module::{AMOUNT_KEY, CONFIG_KEY, InstalledModuleData, Module, TYPE_KEY};
use mekanism_api::gear::AnyModule;
use mekanism_api::gear::config::ModuleConfigError;
use mekanism_components::HostComponentCodec;
use mod_api::{
    Compound, Host, Identifier, ItemEnchantments, ItemResource, ItemStack, JavaString, Tag,
};

/// The component's canonical id (`MekanismDataComponents.MODULE_CONTAINER`).
pub const MODULE_CONTAINER_ID: &str = mekanism_api::gear::MODULE_CONTAINER_COMPONENT_ID;

/// `SerializationConstants.MODULES`.
pub const MODULES_KEY: &str = "modules";

/// `SerializationConstants.ENCHANTMENTS`.
pub const ENCHANTMENTS_KEY: &str = "enchantments";

/// `ItemEnchantments`' own field (`ItemEnchantments.CODEC`'s `levels`).
pub const LEVELS_KEY: &str = "levels";

/// `ItemEnchantments`' own field (`ItemEnchantments.CODEC`'s `show_in_tooltip`).
pub const SHOW_IN_TOOLTIP_KEY: &str = "show_in_tooltip";

/// What a decode managed to read: the container, and the module tags it had to drop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModuleContainerDecode {
    /// The container that could be read.
    pub container: InstalledModules,
    /// Module tags that named no known type or did not decode, kept so a caller can log them.
    pub failed: Vec<Tag>,
}

/// The `mekanism:module_container` component (`ModuleContainer.CODEC`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModuleContainerCodec;

impl HostComponentCodec for ModuleContainerCodec {
    type Value = InstalledModules;

    fn id(&self) -> &'static str {
        MODULE_CONTAINER_ID
    }

    fn encode(&self, host: &dyn Host, value: &InstalledModules) -> Option<Tag> {
        self.encode_tag(host, value)
    }

    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<InstalledModules> {
        self.decode_tag(host, tag).map(|decoded| decoded.container)
    }
}

impl ModuleContainerCodec {
    /// Encodes `value` (`ModuleContainer.CODEC`): the modules in install order and the
    /// enchantments they grant.
    pub fn encode_tag(&self, _host: &dyn Host, value: &InstalledModules) -> Option<Tag> {
        let modules = value
            .module_list()
            .iter()
            .map(encode_module)
            .collect::<Option<Vec<Tag>>>()?;
        let mut tag = Compound::new();
        tag.insert(JavaString::from(MODULES_KEY), Tag::List(modules));
        tag.insert(
            JavaString::from(ENCHANTMENTS_KEY),
            encode_enchantments(value.enchantments()),
        );
        Some(Tag::Compound(tag))
    }

    /// Decodes a container, reporting the module tags it could not read.
    pub fn decode_tag(&self, host: &dyn Host, tag: &Tag) -> Option<ModuleContainerDecode> {
        if !matches!(tag, Tag::Compound(_)) {
            return None;
        }
        let mut failed = Vec::new();
        let mut modules = Vec::new();
        match tag.get(MODULES_KEY) {
            Some(Tag::List(entries)) => {
                for entry in entries {
                    match decode_module(host, entry) {
                        Ok(module) => modules.push(module),
                        Err(error) => {
                            log::error!(
                                "decoding installed module {:?}: {error}",
                                entry.get(TYPE_KEY)
                            );
                            failed.push(entry.clone());
                        }
                    }
                }
            }
            _ => return None,
        }
        let enchantments = decode_enchantments(tag.get(ENCHANTMENTS_KEY)?)?;
        Some(ModuleContainerDecode {
            container: InstalledModules::create(modules, enchantments),
            failed,
        })
    }

    /// The container stored on `stack`, or `None` when it carries none.
    pub fn read_from_stack(&self, host: &dyn Host, stack: &ItemStack) -> Option<InstalledModules> {
        HostComponentCodec::read_from_stack(self, host, stack)
    }

    /// Writes `value` into `stack`'s component patch.
    pub fn write_to_stack(
        &self,
        host: &dyn Host,
        stack: &mut ItemStack,
        value: &InstalledModules,
    ) -> Result<(), mekanism_components::ComponentCodecError> {
        HostComponentCodec::write_to_stack(self, host, stack, value)
    }

    /// The container on `resource`, or `None` when it carries none.
    pub fn read_from_resource(
        &self,
        host: &dyn Host,
        resource: &ItemResource,
    ) -> Option<InstalledModules> {
        HostComponentCodec::read_from_resource(self, host, resource)
    }
}

/// Encodes one module (`Module.CODEC`): its type, its count, and the config list for that count.
pub fn encode_module(module: &Module) -> Option<Tag> {
    let base = InstalledModuleData {
        data: module.data(),
        installed: module.installed_count(),
    };
    let mut compound = base.base_tag();
    let configs = module.configs();
    compound.insert(
        JavaString::from(CONFIG_KEY),
        Tag::List(configs.iter().map(|config| config.to_tag()).collect()),
    );
    Some(Tag::Compound(compound))
}

/// Decodes one module (`Module.CODEC`), resolving the type through the module registry.
pub fn decode_module(host: &dyn Host, tag: &Tag) -> Result<Module, ModuleConfigError> {
    let Some(Tag::String(raw)) = tag.get(TYPE_KEY) else {
        return Err(ModuleConfigError::InvalidData("missing module type".into()));
    };
    let raw = raw.to_string_lossy();
    let id = Identifier::parse(&raw)
        .map_err(|_| ModuleConfigError::InvalidData(format!("invalid module id {raw}")))?;
    let data = crate::registry::Modules::resolve(host, &id)
        .ok_or_else(|| ModuleConfigError::InvalidData(format!("unknown module {id}")))?;
    let amount = match tag.get(AMOUNT_KEY) {
        Some(Tag::Int(amount)) => *amount,
        Some(Tag::Byte(amount)) => i32::from(*amount),
        Some(Tag::Short(amount)) => i32::from(*amount),
        _ => {
            return Err(ModuleConfigError::InvalidData(
                "invalid module amount".into(),
            ));
        }
    };
    let installed = u32::try_from(amount)
        .map_err(|_| ModuleConfigError::InvalidData(format!("negative module amount {amount}")))?;
    let Some(tag) = tag.get(CONFIG_KEY) else {
        return Module::new(data, installed);
    };
    let decoded = Module::installed_codec(data, installed)?.decode_tag(tag)?;
    if !decoded.is_ok() {
        return Err(decoded.errors.into_iter().next().unwrap_or_else(|| {
            ModuleConfigError::InvalidData(format!("excess config entries on {id}"))
        }));
    }
    Module::with_configs(data, installed, decoded.configs)
}

/// Encodes `ItemEnchantments` the way vanilla's codec does: `levels` plus `show_in_tooltip`.
pub fn encode_enchantments(enchantments: &ItemEnchantments) -> Tag {
    let mut levels = Compound::new();
    for (id, level) in enchantments.iter() {
        levels.insert(JavaString::from(id.as_str()), Tag::Int(level as i32));
    }
    let mut compound = Compound::new();
    compound.insert(JavaString::from(LEVELS_KEY), Tag::Compound(levels));
    compound.insert(JavaString::from(SHOW_IN_TOOLTIP_KEY), Tag::Byte(1));
    Tag::Compound(compound)
}

/// Decodes vanilla's `ItemEnchantments` shape; a missing `show_in_tooltip` reads as `true`.
pub fn decode_enchantments(tag: &Tag) -> Option<ItemEnchantments> {
    if !matches!(tag, Tag::Compound(_)) {
        return None;
    }
    let mut enchantments = ItemEnchantments::default();
    if let Some(Tag::Compound(levels)) = tag.get(LEVELS_KEY) {
        for (id, level) in levels.iter() {
            let Ok(enchantment) = Identifier::parse(&id.to_string_lossy()) else {
                continue;
            };
            let level = match level {
                Tag::Int(level) => *level,
                Tag::Byte(level) => i32::from(*level),
                Tag::Short(level) => i32::from(*level),
                _ => continue,
            };
            if level > 0 {
                enchantments.set(enchantment, level as u32);
            }
        }
    }
    Some(enchantments)
}
