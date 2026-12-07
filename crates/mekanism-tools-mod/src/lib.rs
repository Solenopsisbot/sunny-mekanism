// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism: Tools as a Sunrise native mod (`mekanismtools`, package W6 of the port).
//!
//! Upstream this module is a separate mod (`tools/java/mekanism/tools/common/MekanismTools.java`,
//! `MekanismAPI.TOOLS_MODID`) that depends on the core mod and calls `Mekanism.addModule(instance)`.
//! Its content is package F3 ([`mekanism_tools`]); this crate is only the wiring, one call per
//! Mojang/Sunrise lifecycle moment:
//!
//! | Moment | Here | Mekanism |
//! |---|---|---|
//! | `Hooks::register` | [`registration::register`], [`client::register`] | the constructor's config, item, component and creative registrations, `commonSetup` |
//! | `Hooks::items` | [`registration::register_items`] | `ToolsItems.ITEMS.register` |
//! | `Hooks::component_types` | [`registration::register_component_types`] | `ToolsDataComponents.register` |
//! | `Hooks::build_creative_mode_tab_contents` | [`registration::build_creative_mode_tab_contents`] | `ToolsCreativeTabs.addToExistingTabs` |
//! | `Hooks::register_special_model_renderer` | [`client::register_special_model_renderer`] | `ToolsClientRegistration.registerSpecialRenderer` |
//! | `Hooks::register_client_item_extensions` | [`client::register_client_item_extensions`] | `ToolsClientRegistration.registerClientExtensions` |
//! | `Hooks::register_entity_layers` | [`client::register_entity_layers`] | `GlowArmor` full-bright humanoid armour layer |
//! | `Hooks::model_baking_completed` | [`client::model_baking_completed`] | bakes humanoid armour layers for `GlowArmor` |
//! | the module list | [`MekanismTools`] | `Mekanism.addModule(instance = this)` |
//!
//! What cannot be wired yet is named in a `// GAP:` note at its place in [`registration`] and
//! tabled in `docs/gaps/port-w6.md` and `docs/gaps/port-p34.md`: the mob-gear spawn listener
//! (no random in `finalize_spawn`, B4 / F3 gap 4) and the module's own creative tab (no
//! `Registrar` surface to declare one).

pub mod client;
pub mod registration;

use mekanism::base::ModModule;
use mekanism_helpers::Version;
use mod_api::{
    BuildCreativeModeTabContentsEvent, ClientHost, ComponentTypesEvent, Hooks, HostSide,
    ItemsEvent, ModelBakingCompletedEvent, RegisterClientItemExtensionsEvent,
    RegisterEntityLayersEvent, RegisterSpecialModelRendererEvent, Registrar, RegistrationContext,
};

/// The mod's id (`MekanismAPI.TOOLS_MODID`), also the namespace of every id in this module.
pub const MODID: &str = mekanism_tools::items::NAMESPACE;

/// The mod's display name (`neoforge.mods.toml`'s `displayName`).
pub const MOD_NAME: &str = "Mekanism: Tools";

/// The module's name in the core mod's module list (`IModModule#getName`, without the
/// `"Mekanism"` prefix).
pub const MODULE_NAME: &str = "Tools";

/// Log prefix (`Mekanism.LOG_TAG`'s module form).
pub const LOG_TAG: &str = "[Mekanism: Tools]";

/// The module's parsed version (`MekanismTools#versionNumber`).
pub fn version_number() -> Version {
    const {
        Version::from_cargo(
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH"),
        )
    }
}

/// The module as the core mod's module list holds it (`IModModule`).
///
/// Java keeps one `MekanismTools` instance and hands it to `Mekanism.addModule`; this port has no
/// per-mod state to carry, so the handle answers the same version and name.
#[derive(Clone, Copy, Debug, Default)]
pub struct MekanismTools;

impl ModModule for MekanismTools {
    fn version(&self) -> Version {
        version_number()
    }

    fn name(&self) -> &str {
        MODULE_NAME
    }

    /// Java's `MekanismTools` overrides nothing here, so a return to the main menu does nothing.
    fn reset_client(&self) {}

    fn reset_client_dimension_changed(&self) {}

    fn launch_client(&self) {}
}

/// The module's entry point: one `impl Hooks` for the mod (`@Mod(MekanismTools.MODID)`).
#[mod_api::sunrise_mod]
impl Hooks for MekanismTools {
    /// Startup registration (`MekanismTools`' constructor and `commonSetup`).
    fn register(&self, registrar: &mut dyn Registrar, context: &RegistrationContext) {
        registration::register(registrar, context);
        client::register(registrar);
    }

    fn default_components_bound(
        &self,
        context: &dyn mod_api::ReloadContext,
        event: &mut mod_api::DefaultComponentsBoundEvent,
    ) {
        mekanism_tools::recipe::bind_defaults(context, event.cause);
    }

    /// The module's items (`ToolsItems.ITEMS.register`).
    fn items(&self, context: &RegistrationContext, event: &mut ItemsEvent<'_>) {
        registration::register_items(context, event);
    }

    /// The module's data component types (`ToolsDataComponents.register`).
    fn component_types(&self, context: &RegistrationContext, event: &mut ComponentTypesEvent<'_>) {
        registration::register_component_types(context, event);
    }

    /// The two vanilla tabs the module adds gear to (`ToolsCreativeTabs.addToExistingTabs`).
    fn build_creative_mode_tab_contents(
        &self,
        _host: HostSide<'_>,
        event: &mut BuildCreativeModeTabContentsEvent<'_>,
    ) {
        registration::build_creative_mode_tab_contents(
            event.tab,
            event.features,
            event.permissions,
            &mut *event.output,
        );
    }

    /// `ToolsClientRegistration.registerSpecialRenderer`: `mekanismtools:shield`.
    fn register_special_model_renderer(
        &self,
        context: &RegistrationContext,
        event: &mut RegisterSpecialModelRendererEvent<'_>,
    ) {
        client::register_special_model_renderer(context, event);
    }

    /// `ToolsClientRegistration.registerClientExtensions`: Refined Glowstone armour extensions.
    fn register_client_item_extensions(
        &self,
        context: &RegistrationContext,
        event: &mut RegisterClientItemExtensionsEvent<'_>,
    ) {
        client::register_client_item_extensions(context, event);
    }

    /// Humanoid armour render layer for Refined Glowstone full-bright rendering (`GlowArmor`).
    fn register_entity_layers(
        &self,
        context: &RegistrationContext,
        event: &mut RegisterEntityLayersEvent<'_>,
    ) {
        client::register_entity_layers(context, event);
    }

    /// Bakes vanilla humanoid armour layers for `GlowArmorLayer`.
    fn model_baking_completed(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ModelBakingCompletedEvent,
    ) {
        client::model_baking_completed(host, event);
    }
}
