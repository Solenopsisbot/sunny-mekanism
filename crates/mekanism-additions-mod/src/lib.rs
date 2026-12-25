// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism: Additions as a Sunrise native mod (`mekanismadditions`, package W6 of the port).
//!
//! Upstream this module is a separate mod (`additions/java/mekanism/additions/common/MekanismAdditions.java`,
//! `MekanismAPI.ADDITIONS_MODID`) that depends on the core mod and calls
//! `Mekanism.addModule(instance)`. Its content is package F4 ([`mekanism_additions`]); this crate is
//! only the wiring, one call per lifecycle moment:
//!
//! | Moment | Here | Mekanism |
//! |---|---|---|
//! | `Hooks::register` | [`registration::register`] | the constructor's config, attachment, entity and part registrations, and `Mekanism.addModule(instance = this)` |
//! | `Hooks::blocks` | [`registration::register_blocks`] | `AdditionsBlocks.BLOCKS.register` (plastic, glow panels, obsidian TNT) |
//! | `Hooks::component_types` | [`registration::register_component_types`] | `AdditionsDataComponents.register` (`mekanismadditions:walkie_data`) |
//! | `Hooks::items` | [`registration::register_items`] | `AdditionsItems.ITEMS.register` |
//! | `ModModule::reset_client` | [`Additions`] | discard the previous client palette |
//!
//! The outstanding voice transport, structure modifier and creative tab are recorded in
//! `docs/gaps/port-w6.md` and `docs/gaps/port-n15.md`.

pub mod babies;
pub mod client;
pub mod registration;

use mekanism::base::ModModule;
use mekanism_additions::ids;
use mekanism_helpers::Version;
use mod_api::{
    BlocksEvent, ComponentTypesEvent, Hooks, ItemsEvent, Registrar, RegistrationContext,
};

/// The mod's id (`MekanismAPI.ADDITIONS_MODID`), also the namespace of every id in this module.
pub const MODID: &str = ids::ADDITIONS_MOD_ID;

/// The mod's display name (`neoforge.mods.toml`'s `displayName`).
pub const MOD_NAME: &str = "Mekanism: Additions";

/// The module's name in the core mod's module list (`IModModule#getName`, without the
/// `"Mekanism"` prefix).
pub const MODULE_NAME: &str = "Additions";

/// Log prefix (`Mekanism.LOG_TAG`'s module form).
pub const LOG_TAG: &str = "[Mekanism: Additions]";

/// The module's parsed version (`MekanismAdditions#versionNumber`).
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
/// Java's `MekanismAdditions` hands its client half the connection on launch and resets it when the
/// player leaves; the core mod's list carries those two moments without a connection, which is all
/// [`registration`] needs (`AdditionsClient` is not ported, see its `GAP` notes).
#[derive(Clone, Copy, Debug, Default)]
pub struct Additions;

impl ModModule for Additions {
    fn version(&self) -> Version {
        version_number()
    }

    fn name(&self) -> &str {
        MODULE_NAME
    }

    fn reset_client(&self) {
        mekanism_api::text::EnumColor::reset_atlas_colors();
    }
}

/// The module's entry point: one `impl Hooks` for the mod (`@Mod(MekanismAdditions.MODID)`).
#[mod_api::sunrise_mod]
impl Hooks for Additions {
    /// Startup registration (`MekanismAdditions`' constructor and `commonSetup`).
    fn register(&self, registrar: &mut dyn Registrar, context: &RegistrationContext) {
        registration::register(registrar, context);
    }

    fn entity_constructing(
        &self,
        side: mod_api::HostSide<'_>,
        event: &mut mod_api::EntityConstructingEvent<'_>,
    ) {
        use mekanism_additions::obsidian_tnt::{
            OBSIDIAN_TNT_ENTITY_ID, ObsidianTntDefaults, ObsidianTntState,
        };
        if event.kind == OBSIDIAN_TNT_ENTITY_ID
            && let mod_api::HostSide::Server(host) = side
            && let Some(package) = registration::package()
            && let Some(installed) = package.installed()
        {
            // PrimedTnt's constructor reads the current config. Saved fields load over it.
            let state =
                ObsidianTntState::primed(ObsidianTntDefaults::from_config(package.config()));
            if let Err(error) = installed.obsidian_tnt.set(host, event.holder, state) {
                log::error!("{LOG_TAG} could not initialize obsidian TNT: {error:?}");
            }
        }
    }

    /// `AdditionsEntityTypes.setupBabyModifiers` before `Mob.finalizeSpawn`.
    fn finalize_spawn(
        &self,
        host: &dyn mod_api::Host,
        event: &mut mod_api::FinalizeSpawnEvent<'_>,
    ) -> mod_api::Flow {
        babies::finalize_spawn(host, event)
    }

    /// Species-specific join-time setup: maluses, fallback baby modifiers, armour stripping,
    /// and baby arrow damage scaling.
    fn entity_join_level(
        &self,
        host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::EntityJoinLevelEvent<'_>,
    ) -> mod_api::Flow {
        babies::entity_join_level(host, event)
    }

    /// `EntityBaby*.getDefaultDimensions`: baby scaled hitboxes and eye heights.
    fn entity_size(&self, host: &dyn mod_api::Host, event: &mut mod_api::EntitySizeEvent<'_>) {
        babies::entity_size(host, event);
    }

    /// `EntityBaby*`: 2.5x monster experience drop (`5 -> 12`).
    fn living_experience_drop(
        &self,
        host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::LivingExperienceDropEvent<'_>,
    ) -> mod_api::Flow {
        babies::living_experience_drop(host, event)
    }

    /// `EntityBabySkeleton` powder-snow freezing to `baby_stray` instead of adult `stray`.
    fn living_conversion_pre(
        &self,
        host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::LivingConversionPreEvent<'_>,
    ) -> mod_api::Flow {
        babies::living_conversion_pre(host, event)
    }

    /// Live `AdditionsConfig` baby spawn derivation and `#mekanismadditions:blacklist/baby_*`.
    fn potential_spawns(
        &self,
        host: &dyn mod_api::Host,
        event: &mut mod_api::PotentialSpawnsEvent<'_>,
    ) -> mod_api::Flow {
        babies::potential_spawns(host, event)
    }

    /// The module's blocks (`AdditionsBlocks.BLOCKS.register`).
    fn blocks(&self, context: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        registration::register_blocks(context, event);
    }

    fn items(&self, _context: &RegistrationContext, event: &mut ItemsEvent<'_>) {
        registration::register_items(event);
    }

    /// The module's data component types (`AdditionsDataComponents.register`).
    fn component_types(&self, context: &RegistrationContext, event: &mut ComponentTypesEvent<'_>) {
        registration::register_component_types(context, event);
    }

    /// Select the channel model using the same codec as the live walkie-talkie stack.
    fn register_select_item_model_property(
        &self,
        _context: &RegistrationContext,
        event: &mut mod_api::RegisterSelectItemModelPropertyEvent<'_>,
    ) {
        use mekanism_additions::walkie_talkie::{WALKIE_DATA_COMPONENT, WalkieDataComponent};
        use mod_api::Component as _;
        event.register(
            mod_api::Identifier::parse(WALKIE_DATA_COMPONENT).expect("valid walkie component id"),
            |_config| {
                Ok((
                    |when: &mod_api::Tag| {
                        WalkieDataComponent
                            .decode(when)
                            .ok_or_else(|| "invalid walkie channel or running flag".to_owned())
                    },
                    |_host: &dyn mod_api::ClientHost,
                     input: &mod_api::ItemModelPropertyInput<'_>| {
                        input.stack.get(&WalkieDataComponent)
                    },
                ))
            },
        );
    }

    /// `AdditionsClientRegistration.registerRenderers`: the babies', the balloon's and the TNT's.
    fn register_entity_renderers(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterEntityRenderersEvent<'_>,
    ) {
        client::register_entity_renderers(context, event);
    }

    /// `AdditionsClientRegistration.registerLayer`: `BabyModelLayers`.
    fn register_layer_definitions(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterLayerDefinitionsEvent<'_>,
    ) {
        client::register_layer_definitions(context, event);
    }

    /// `AdditionsClientRegistration`'s `addLayer` calls.
    fn register_entity_layers(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterEntityLayersEvent<'_>,
    ) {
        client::register_entity_layers(context, event);
    }

    /// `AdditionsClientRegistration.registerAdditionalModels` (`AdditionsModelCache`).
    fn standalone_models(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::StandaloneModelsEvent<'_>,
    ) {
        client::register_standalone_models(context, event);
    }

    /// `AdditionsClientRegistration.onModelBake` (`ModelEvent.BakingCompleted`).
    fn model_baking_completed(
        &self,
        host: &mut dyn mod_api::ClientHost,
        event: &mut mod_api::ModelBakingCompletedEvent,
    ) {
        client::model_baking_completed(host, event);
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use mekanism_api::{SupportsColorMap, text::EnumColor};

    #[test]
    fn leaving_a_world_clears_its_palette_override() {
        let color = EnumColor::Aqua;
        color.set_color_from_atlas([13, 14, 15]);
        assert_eq!(color.rgb_code(), [13, 14, 15]);
        Additions.reset_client();
        assert_eq!(color.packed_color(), 0xff00_0000 | color.default_rgb());
    }
}
