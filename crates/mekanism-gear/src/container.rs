// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The container an item carries its modules in (`mekanism.common.content.gear.ModuleContainer`).
//!
//! Mekanism's record is an ordered map from module type to [`Module`] plus the enchantments those
//! modules grant, and — unlike a record — the whole of the editing API: install, remove, toggle,
//! replace a config, and the exclusivity rules that disable one module when another that claims
//! the same channel is switched on.
//!
//! Every edit builds a *new* container and writes it back with one item exchange, so a refused or
//! aborted transaction leaves the item exactly as it was. That is what lets the damage-absorption
//! path and the module tweaker share one code path with no rollback logic of their own.

use crate::helper::Helper;
use crate::module::Module;
use mekanism_api::gear::config::{
    AnyModuleConfig, ModuleBooleanConfig, ModuleConfigError, enabled_key, handles_mode_change_key,
};
use mekanism_api::gear::{AnyModule, ModuleContainer, ModuleData, ModuleHelper};
use mod_api::{
    ComponentId, Host, HostTransaction, Identifier, ItemEnchantments, ItemPlace, ItemResource,
    ItemStack, PlayerRef, ServerHost, StackError, Text, TransactionContext, TransactionError,
};

/// Why a container edit did not happen.
#[derive(Clone, Debug, PartialEq)]
pub enum ContainerError {
    /// The container holds no module of that type (`IllegalArgumentException` in Java).
    NoSuchModule(Identifier),
    /// The container holds no config of that name on that module.
    NoSuchConfig(Identifier),
    /// The item refused the component write (`ItemAccessUtils.exchange` returning false).
    WriteRefused,
    /// The item stack at the place refused the new resource.
    Stack(StackError),
    /// The config value could not be re-validated for the install count.
    Config(ModuleConfigError),
    /// The host refused the transaction.
    Transaction(TransactionError<()>),
}

impl std::fmt::Display for ContainerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSuchModule(id) => write!(
                f,
                "Module container does not contain any modules of type {id}"
            ),
            Self::NoSuchConfig(id) => write!(f, "No config named {id} on the installed module"),
            Self::WriteRefused => f.write_str("the item refused the module container write"),
            Self::Stack(err) => write!(f, "stack write error: {err:?}"),
            Self::Config(err) => write!(f, "{err}"),
            Self::Transaction(err) => write!(f, "{err:?}"),
        }
    }
}

impl std::error::Error for ContainerError {}

/// A module container as stored on one item (`ModuleContainer`'s record).
///
/// Java names it `ModuleContainer`; the A3 view trait of that name is already taken, so the value
/// is `InstalledModules` here and answers that trait.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstalledModules {
    modules: Vec<Module>,
    enchantments: ItemEnchantments,
}

impl InstalledModules {
    /// The container with no modules and no enchantments (`ModuleContainer.EMPTY`).
    pub fn empty() -> Self {
        Self::default()
    }

    /// The container holding `modules` and `enchantments`, the enchantments being the ones the
    /// modules grant.
    pub fn new(modules: Vec<Module>, enchantments: ItemEnchantments) -> Self {
        Self::create(modules, enchantments)
    }

    /// `ModuleContainer.create`: one entry per module type, the last value winning and keeping the
    /// first position, as Java's `LinkedHashMap.put` does.
    pub fn create(modules: Vec<Module>, enchantments: ItemEnchantments) -> Self {
        let mut unique: Vec<Module> = Vec::with_capacity(modules.len());
        for module in modules {
            match unique
                .iter_mut()
                .find(|existing| existing.data().id() == module.data().id())
            {
                Some(existing) => *existing = module,
                None => unique.push(module),
            }
        }
        Self {
            modules: unique,
            enchantments,
        }
    }

    /// The installed modules, in install order.
    pub fn module_list(&self) -> &[Module] {
        &self.modules
    }

    /// The installed module of type `id` (`get(Holder)`).
    pub fn module(&self, id: &Identifier) -> Option<&Module> {
        self.modules.iter().find(|module| module.data().id() == id)
    }

    /// How many units of `id` are installed, `0` when none (`installedCount`).
    pub fn installed_count(&self, id: &Identifier) -> u32 {
        self.module(id).map_or(0, AnyModule::installed_count)
    }

    /// Whether `id` is installed and enabled.
    pub fn has_enabled(&self, id: &Identifier) -> bool {
        self.module(id).is_some_and(AnyModule::is_enabled)
    }

    /// Whether `id` is installed, whether enabled or not.
    pub fn has(&self, id: &Identifier) -> bool {
        self.module(id).is_some()
    }

    /// The enchantments the modules grant (`moduleBasedEnchantments`).
    pub const fn enchantments(&self) -> &ItemEnchantments {
        &self.enchantments
    }

    /// Whether `type_` may still be installed on `item` (`canInstall`).
    ///
    /// The item has to support the module (`#mekanism:supported_modules`) and the module has to
    /// have room left below its maximum stack size.
    pub fn can_install(&self, host: &dyn Host, item: ItemResource, data: &ModuleData) -> bool {
        if !Helper::global().supports(host, item.item(), data.id()) {
            return false;
        }
        self.installed_count(data.id()) < data.max_stack_size() as u32
    }

    /// Installs up to `to_install` units of `data`, returning how many went in
    /// (`ModuleContainer.addModule`).
    ///
    /// Returns `Ok(0)` when the item has no room for any, which is the caller's cue to abort its
    /// transaction (Java returns zero "so that the transaction gets rolled back").
    pub fn add_module(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        place: &ItemPlace,
        data: &'static ModuleData,
        to_install: u32,
    ) -> Result<u32, ContainerError> {
        let existing = self.module(data.id());
        let was_first = existing.is_none();
        let max = data.max_stack_size() as u32;
        let (module, to_install) = match existing {
            None => {
                let to_install = to_install.min(max);
                (
                    Module::new(data, to_install).map_err(ContainerError::Config)?,
                    to_install,
                )
            }
            Some(module) => {
                let to_install = to_install.min(max - module.installed_count());
                if to_install == 0 {
                    return Ok(0);
                }
                (
                    module
                        .with_replaced_install_count(module.installed_count() + to_install)
                        .map_err(ContainerError::Config)?,
                    to_install,
                )
            }
        };
        let mut copied = self.modules.clone();
        copied.retain(|other| other.data().id() != data.id());
        copied.push(module.clone());
        let adjusted = self.update_enchantment(&module, None);
        let (copied, adjusted) = self.disable_other_exclusives(data, &module, copied, adjusted)?;
        if !self.write(host, Some(tx), place, &copied, adjusted)? {
            return Ok(0);
        }
        // The added hook runs with the new container in place, as Java's does.
        module
            .custom_instance()
            .on_added(&module, place, was_first, host, tx);
        Ok(to_install)
    }

    /// Removes up to `to_remove` units of `data`, returning whether the container changed
    /// (`ModuleContainer.removeModule`).
    pub fn remove_module(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        place: &ItemPlace,
        data: &'static ModuleData,
        to_remove: u32,
    ) -> Result<bool, ContainerError> {
        let Some(module) = self.module(data.id()) else {
            return Ok(false);
        };
        let to_remove = to_remove.min(data.max_stack_size() as u32);
        let installed = module.installed_count().saturating_sub(to_remove);
        let was_last = installed == 0;
        let mut copied = self.modules.clone();
        let adjusted;
        let affected;
        if was_last {
            copied.retain(|other| other.data().id() != data.id());
            affected = module.clone();
            adjusted = self.remove_enchantment(module);
        } else {
            affected = module
                .with_replaced_install_count(installed)
                .map_err(ContainerError::Config)?;
            copied.retain(|other| other.data().id() != data.id());
            copied.push(affected.clone());
            keep_order(&mut copied, &self.modules, data.id());
            adjusted = self.update_enchantment(&affected, None);
        }
        if !self.write(host, Some(tx), place, &copied, adjusted)? {
            return Ok(false);
        }
        affected
            .custom_instance()
            .on_removed(&affected, place, was_last, host, tx);
        Ok(true)
    }

    /// Replaces one config of the module of type `data_id` (`ModuleContainer.replaceModuleConfig`).
    ///
    /// The enabled and mode-change configs are special: changing them has side effects on the
    /// other installed modules, so they go through [`Self::toggle_enabled`] and
    /// [`Self::toggle_handles_mode_change`] instead of a plain value swap.
    pub fn replace_module_config(
        &self,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
        place: &ItemPlace,
        data_id: &Identifier,
        config: Box<dyn AnyModuleConfig>,
        from_packet: bool,
    ) -> Result<(), ContainerError> {
        let Some(module) = self.module(data_id) else {
            return Err(ContainerError::NoSuchModule(data_id.clone()));
        };
        if config.name() == &enabled_key() {
            let wanted = boolean_value(config.as_ref());
            if module.is_enabled() != wanted {
                return self.toggle_enabled(host, tx, place, data_id);
            }
            return Ok(());
        }
        if config.name() == &handles_mode_change_key() {
            let wanted = boolean_value(config.as_ref());
            if module.handles_mode_change_raw() == wanted {
                return Ok(());
            }
            if from_packet && module.config(&handles_mode_change_key()).is_none() {
                // The module does not support mode changes at all; a packet claiming otherwise is
                // simply ignored.
                return Ok(());
            }
            return self.toggle_handles_mode_change(host, tx, place, data_id, module.clone());
        }
        let replaced = module
            .try_with_replaced_config(config, from_packet)
            .map_err(ContainerError::Config)?;
        if replaced == *module {
            return Ok(());
        }
        let copied: Vec<_> = self
            .modules
            .iter()
            .map(|other| {
                if other.data().id() == data_id {
                    replaced.clone()
                } else {
                    other.clone()
                }
            })
            .collect();
        self.write(host, tx, place, &copied, None)?;
        Ok(())
    }

    /// Flips the module's `enabled` config, with the exclusivity side effects
    /// (`ModuleContainer.toggleEnabled`).
    pub fn toggle_enabled(
        &self,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
        place: &ItemPlace,
        data_id: &Identifier,
    ) -> Result<(), ContainerError> {
        let Some(module) = self.module(data_id) else {
            return Err(ContainerError::NoSuchModule(data_id.clone()));
        };
        let set_enabled = !module.is_enabled();
        let config = module
            .config(&enabled_key())
            .and_then(|config| config.as_any().downcast_ref::<ModuleBooleanConfig>())
            .ok_or_else(|| ContainerError::NoSuchConfig(enabled_key()))?
            .with(set_enabled);
        let module = module
            .with_replaced_config(Box::new(config))
            .map_err(ContainerError::Config)?;
        let mut adjusted = self.update_enchantment(&module, None);
        let mut copied = self.modules.clone();
        copied.retain(|other| other.data().id() != data_id);
        copied.push(module.clone());
        let mut copied = copied;
        keep_order(&mut copied, &self.modules, data_id);
        if set_enabled {
            let (next, enchantments) =
                self.disable_other_exclusives(module.data(), &module, copied, adjusted)?;
            copied = next;
            adjusted = enchantments;
        }
        self.write(host, tx, place, &copied, adjusted)?;
        Ok(())
    }

    /// Flips a module's `handles_mode_change` config and clears it on every other module that had
    /// it, so only one module of a suit answers the mode key (`ModuleContainer.toggleHandlesModeChange`).
    fn toggle_handles_mode_change(
        &self,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
        place: &ItemPlace,
        data_id: &Identifier,
        module: Module,
    ) -> Result<(), ContainerError> {
        let set_handles = !module.handles_mode_change();
        let config = module
            .config(&handles_mode_change_key())
            .and_then(|config| config.as_any().downcast_ref::<ModuleBooleanConfig>())
            .ok_or_else(|| ContainerError::NoSuchConfig(handles_mode_change_key()))?
            .with(set_handles);
        let module = module
            .with_replaced_config(Box::new(config))
            .map_err(ContainerError::Config)?;
        let mut copied = self.modules.clone();
        copied.retain(|other| other.data().id() != data_id);
        copied.push(module.clone());
        let mut copied = copied;
        keep_order(&mut copied, &self.modules, data_id);
        if set_handles && module.handles_mode_change() {
            for other in copied.iter_mut() {
                if other.data().id() == data_id || !other.handles_mode_change() {
                    continue;
                }
                let Some(config) = other
                    .config(&handles_mode_change_key())
                    .and_then(|config| config.as_any().downcast_ref::<ModuleBooleanConfig>())
                else {
                    continue;
                };
                *other = other
                    .with_replaced_config(Box::new(config.with(false)))
                    .map_err(ContainerError::Config)?;
            }
        }
        self.write(host, tx, place, &copied, None)?;
        Ok(())
    }

    /// Disables every installed module that shares an exclusivity channel with `module`
    /// (`ModuleContainer.disableOtherExclusives`), and hands back the enchantment update.
    fn disable_other_exclusives(
        &self,
        data: &ModuleData,
        module: &Module,
        mut copied: Vec<Module>,
        mut adjusted: Option<ItemEnchantments>,
    ) -> Result<(Vec<Module>, Option<ItemEnchantments>), ContainerError> {
        let handles_mode_change = module.handles_mode_change();
        let exclusive_flags = data.exclusive_flags();
        if !handles_mode_change && exclusive_flags == 0 {
            return Ok((copied, adjusted));
        }
        for other in self.modules.clone() {
            if other.data().id() == data.id() {
                continue;
            }
            let mut changed = false;
            let mut current = other.clone();
            if current.data().is_exclusive(exclusive_flags)
                && current.is_enabled()
                && let Some(config) = current
                    .config(&enabled_key())
                    .and_then(|config| config.as_any().downcast_ref::<ModuleBooleanConfig>())
            {
                current = current
                    .with_replaced_config(Box::new(config.with(false)))
                    .map_err(ContainerError::Config)?;
                adjusted = self.update_enchantment(&current, adjusted);
                changed = true;
            }
            if handles_mode_change
                && current.handles_mode_change()
                && let Some(config) = current
                    .config(&handles_mode_change_key())
                    .and_then(|config| config.as_any().downcast_ref::<ModuleBooleanConfig>())
            {
                current = current
                    .with_replaced_config(Box::new(config.with(false)))
                    .map_err(ContainerError::Config)?;
                changed = true;
            }
            if changed {
                let id = current.data().id().clone();
                copied.retain(|installed| installed.data().id() != &id);
                copied.push(current);
                keep_order(&mut copied, &self.modules, &id);
            }
        }
        Ok((copied, adjusted))
    }

    /// The enchantment the module grants, added to `adjusted` when it differs
    /// (`ModuleContainer.updateEnchantment`).
    fn update_enchantment(
        &self,
        module: &Module,
        adjusted: Option<ItemEnchantments>,
    ) -> Option<ItemEnchantments> {
        let Some(enchantment) = module.custom_instance().as_enchantment_aware() else {
            return adjusted;
        };
        let level = enchantment.level_for(module);
        let id = enchantment.enchantment();
        if self.enchantments.level(&id) == level {
            return adjusted;
        }
        let mut enchantments = adjusted.unwrap_or_else(|| self.enchantments.clone());
        enchantments.set(id, level);
        Some(enchantments)
    }

    /// The enchantments with the module's removed (`ModuleContainer.removeModule`'s last-unit
    /// branch).
    fn remove_enchantment(&self, module: &Module) -> Option<ItemEnchantments> {
        let enchantment = module.custom_instance().as_enchantment_aware()?;
        let id = enchantment.enchantment();
        if self.enchantments.level(&id) == 0 {
            return None;
        }
        let mut enchantments = self.enchantments.clone();
        enchantments.set(id, 0);
        Some(enchantments)
    }

    /// Writes the container into the item at `place` (`ModuleContainer.updateContainer`): one item
    /// exchange of the whole component, in `tx`.
    fn write(
        &self,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
        place: &ItemPlace,
        modules: &[Module],
        enchantments: Option<ItemEnchantments>,
    ) -> Result<bool, ContainerError> {
        let replaced = InstalledModules::create(
            modules.to_vec(),
            enchantments.unwrap_or_else(|| self.enchantments.clone()),
        );
        let Some(current) = place.resource(host) else {
            return Ok(false);
        };
        let Some(tag) = crate::component::ModuleContainerCodec.encode_tag(host, &replaced) else {
            return Err(ContainerError::WriteRefused);
        };
        let id = ComponentId::new(crate::component::MODULE_CONTAINER_ID)
            .expect("static component id must be valid");
        let resource = current
            .with_component(host, &id, tag)
            .map_err(ContainerError::Stack)?;
        let written: Result<u32, TransactionError<()>> = match tx {
            Some(tx) => place
                .exchange(host, tx, &resource, 1)
                .map_err(flatten_abort),
            None => {
                host.transaction(|host, tx| place.exchange(host, tx, &resource, 1).map_err(|_| ()))
            }
        };
        match written {
            Ok(1) => Ok(true),
            Ok(_) => Ok(false),
            // An aborted exchange is the item refusing the write, which Java reports as a failed
            // `ItemAccessUtils.exchange` rather than an error.
            Err(TransactionError::Aborted(())) => Ok(false),
            Err(error) => Err(ContainerError::Transaction(error)),
        }
    }
}

/// Drops the over-answer payload of an aborted exchange, keeping which kind of refusal it was.
fn flatten_abort(error: TransactionError<mod_api::Overanswered>) -> TransactionError<()> {
    match error {
        TransactionError::InvalidContext => TransactionError::InvalidContext,
        TransactionError::Unavailable => TransactionError::Unavailable,
        TransactionError::CommitRefused => TransactionError::CommitRefused,
        TransactionError::Aborted(_) => TransactionError::Aborted(()),
    }
}

/// Puts the module whose id is `id` back where it was, so install order stays the declaration order
/// Java's `LinkedHashMap` keeps.
fn keep_order(copied: &mut Vec<Module>, original: &[Module], id: &Identifier) {
    let Some(target) = original.iter().position(|module| module.data().id() == id) else {
        return;
    };
    if let Some(index) = copied.iter().position(|module| module.data().id() == id)
        && index != target.min(copied.len().saturating_sub(1))
    {
        let module = copied.remove(index);
        let target = target.min(copied.len());
        copied.insert(target, module);
    }
}

/// The boolean a config holds, `false` for a non-boolean one.
fn boolean_value(config: &dyn AnyModuleConfig) -> bool {
    config
        .as_any()
        .downcast_ref::<ModuleBooleanConfig>()
        .is_some_and(ModuleBooleanConfig::get)
}

impl ModuleContainer for InstalledModules {
    fn modules(&self) -> Vec<&dyn AnyModule> {
        self.modules
            .iter()
            .map(|module| module as &dyn AnyModule)
            .collect()
    }

    fn module_based_enchantments(&self) -> &ItemEnchantments {
        &self.enchantments
    }

    fn get(&self, module_id: &Identifier) -> Option<&dyn AnyModule> {
        self.module(module_id)
            .map(|module| module as &dyn AnyModule)
    }

    fn hud_elements(
        &self,
        host: &dyn Host,
        player: PlayerRef,
        stack: &ItemStack,
    ) -> Vec<Box<dyn mekanism_api::gear::HudElement>> {
        if self.modules.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for module in &self.modules {
            module.add_hud_elements(module, self, stack, player, host, &mut out);
        }
        out
    }

    fn hud_strings(&self, host: &dyn Host, player: PlayerRef, stack: &ItemStack) -> Vec<Text> {
        if self.modules.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for module in &self.modules {
            module.add_hud_strings(module, self, stack, player, host, &mut out);
        }
        out
    }
}
