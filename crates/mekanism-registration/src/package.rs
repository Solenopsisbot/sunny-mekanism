// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Decentralized content-package registration and fan-out (`ContentPackage` and `ModRegistry`).
//!
//! Breaks Mekanism's Java static-init cycle (`registries/*` ↔ content packages): each content
//! package declares its own `pub const` handles and implements [`ContentPackage`], and the mod's
//! root `impl Hooks` owns one [`ModRegistry`] that dispatches Sunrise's registration hooks in
//! deterministic package order with zero global mutable statics.

use crate::block::BlockRegister;
use crate::component::ComponentRegister;
use crate::item::ItemRegister;
use mod_api::{
    BlocksEvent, BuildCreativeModeTabContentsEvent, ComponentTypesEvent, DataLoadContext, HostSide,
    ItemsEvent, ModifyDefaultComponentsEvent, Registrar, RegistrationContext,
};

/// Registration slice implemented by each Mekanism content package.
///
/// Every method defaults to a no-op so a package implements only the Sunrise registration hooks it
/// actually uses:
///
/// 1. [`register_blocks`](Self::register_blocks) — `Hooks::blocks`
/// 2. [`register_items`](Self::register_items) — `Hooks::items`
/// 3. [`register_components`](Self::register_components) — `Hooks::component_types`
/// 4. [`register`](Self::register) — `Hooks::register` (keys, Parts, block entities, fluids,
///    custom registries, datapack registries, data maps, recipe types, entity types, menus,
///    capabilities, attachments)
/// 5. [`modify_default_components`](Self::modify_default_components) — `Hooks::modify_default_components`
/// 6. [`build_creative_tab`](Self::build_creative_tab) — `Hooks::build_creative_mode_tab_contents`
///
/// Store any resolved keys needed outside `register` inside a [`crate::ResolvedSlot`] field on
/// `Self` rather than in a global static.
pub trait ContentPackage: Send + Sync + 'static {
    /// Diagnostic name of this content package (for example `"osmium_ore"` or `"machines"`).
    fn package_name(&self) -> &'static str;

    /// Declare blocks (and their paired block items) during `Hooks::blocks`.
    fn register_blocks(&self, _cx: &RegistrationContext, _blocks: &mut BlockRegister<'_, '_>) {}

    /// Declare standalone items during `Hooks::items`.
    fn register_items(&self, _cx: &RegistrationContext, _items: &mut ItemRegister<'_, '_>) {}

    /// Declare custom NBT data component types during `Hooks::component_types`.
    fn register_components(
        &self,
        _cx: &RegistrationContext,
        _components: &mut ComponentRegister<'_, '_>,
    ) {
    }

    /// Declare registry entries, request keys, attach Parts, and register capabilities during
    /// `Hooks::register`.
    fn register(&self, _r: &mut dyn Registrar, _cx: &RegistrationContext) {}

    /// Adjust item default component maps during `Hooks::modify_default_components`
    /// (for example colored item names or default container components).
    fn modify_default_components(
        &self,
        _cx: &dyn DataLoadContext,
        _event: &mut ModifyDefaultComponentsEvent<'_>,
    ) {
    }

    /// Append or edit creative tab entries during `Hooks::build_creative_mode_tab_contents`.
    fn build_creative_tab(
        &self,
        _host: &mut HostSide<'_>,
        _event: &mut BuildCreativeModeTabContentsEvent<'_>,
    ) {
    }
}

/// Ordered collection of [`ContentPackage`]s owned by the mod's root `Hooks` struct.
///
/// Construct once in `Mekanism::default()` (or a test mod struct) and forward each Sunrise
/// registration hook directly to the matching `dispatch_*` method.
#[derive(Default)]
pub struct ModRegistry {
    packages: Vec<Box<dyn ContentPackage>>,
}

impl ModRegistry {
    /// Creates an empty registry with no packages.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a [`ContentPackage`] in deterministic registration order.
    pub fn add<P: ContentPackage>(&mut self, package: P) -> &mut Self {
        self.packages.push(Box::new(package));
        self
    }

    /// Builder-style variant of [`add`](Self::add).
    pub fn with<P: ContentPackage>(mut self, package: P) -> Self {
        self.add(package);
        self
    }

    /// Number of registered packages.
    pub fn len(&self) -> usize {
        self.packages.len()
    }

    /// Whether no packages have been added.
    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    /// Returns the package names in registration order.
    pub fn package_names(&self) -> Vec<&'static str> {
        self.packages.iter().map(|p| p.package_name()).collect()
    }

    /// Forwards `Hooks::blocks` to every package in registration order.
    pub fn dispatch_blocks(&self, cx: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        let mut register = BlockRegister::new(event);
        for package in &self.packages {
            package.register_blocks(cx, &mut register);
        }
    }

    /// Forwards `Hooks::items` to every package in registration order.
    pub fn dispatch_items(&self, cx: &RegistrationContext, event: &mut ItemsEvent<'_>) {
        let mut register = ItemRegister::new(event);
        for package in &self.packages {
            package.register_items(cx, &mut register);
        }
    }

    /// Forwards `Hooks::component_types` to every package in registration order.
    pub fn dispatch_component_types(
        &self,
        cx: &RegistrationContext,
        event: &mut ComponentTypesEvent<'_>,
    ) {
        let mut register = ComponentRegister::new(event);
        for package in &self.packages {
            package.register_components(cx, &mut register);
        }
    }

    /// Forwards `Hooks::register` to every package in registration order.
    pub fn dispatch_register(&self, r: &mut dyn Registrar, cx: &RegistrationContext) {
        for package in &self.packages {
            package.register(r, cx);
        }
    }

    /// Forwards `Hooks::modify_default_components` to every package in registration order.
    pub fn dispatch_modify_default_components(
        &self,
        cx: &dyn DataLoadContext,
        event: &mut ModifyDefaultComponentsEvent<'_>,
    ) {
        for package in &self.packages {
            package.modify_default_components(cx, event);
        }
    }

    /// Forwards `Hooks::build_creative_mode_tab_contents` to every package in registration order.
    pub fn dispatch_build_creative_tab(
        &self,
        mut host: HostSide<'_>,
        event: &mut BuildCreativeModeTabContentsEvent<'_>,
    ) {
        for package in &self.packages {
            package.build_creative_tab(&mut host, event);
        }
    }
}
