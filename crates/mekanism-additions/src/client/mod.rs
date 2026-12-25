// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Additions client (`mekanism.additions.client`): the entity renderers, the model layers, the
//! layers over the babies and the balloon's render state.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `AdditionsClientRegistration.registerRenderers` | [`register_entity_renderers`] |
//! | `AdditionsClientRegistration.registerLayer` | [`register_layer_definitions`] |
//! | `AdditionsClientRegistration`'s `addLayer` calls | [`register_entity_layers`] |
//! | `AdditionsClientRegistration.registerAdditionalModels` | [`register_standalone_models`] |
//! | `AdditionsClientRegistration.onModelBake` | [`model_baking_completed`] |
//! | `AdditionsKeyHandler.registerKeybindings` | package P71's (the walkie-talkie's key) |
//! | `AdditionsClientRegistration.registerBlockColorHandlers` | package P54's (block tints) |
//! | `AdditionsClientRegistration.registerClientExtensions` | none (`AdditionsBlocks` carries no client extension) |
//!
//! `lib.rs`'s `Hooks` forwards here through `mekanism-additions-mod/src/client.rs`, one call per
//! moment. The models, their bones and the frame chains live in [`models`] and [`pose`]; the
//! renderers in [`renderers`], the layers in [`layers`] and the balloon's state in [`balloon`].

pub mod balloon;
pub mod layers;
pub mod models;
pub mod pose;
pub mod renderers;

use crate::BabyType;
use mod_api::{
    ClientHost, EntityRenderer, LayerTarget, ModelBakingCompletedEvent, RegisterEntityLayersEvent,
    RegisterEntityRenderersEvent, RegisterLayerDefinitionsEvent, RegistrationContext,
    StandaloneModelsEvent,
};
use std::sync::Arc;

/// `AdditionsClientRegistration.registerRenderers`: one renderer per entity type, in Java's order
/// (`AdditionsClientRegistration.java:48-58`).
pub fn register_entity_renderers(
    _context: &RegistrationContext,
    event: &mut RegisterEntityRenderersEvent<'_>,
    balloon_state_key: fn() -> Option<mod_api::AttachmentKey<crate::balloon::BalloonState>>,
) {
    for (id, plan) in renderers::render_plans() {
        let renderer: Arc<dyn EntityRenderer> = match plan {
            renderers::RendererPlan::Balloon => {
                Arc::new(renderers::BalloonRenderer::new(balloon_state_key))
            }
            renderers::RendererPlan::ObsidianTnt => Arc::new(renderers::ObsidianTntRenderer),
            renderers::RendererPlan::Baby(baby) => Arc::new(renderers::BabyRenderer::new(baby)),
        };
        event.renderers.register(id, renderer);
    }
}

/// `AdditionsClientRegistration.registerLayer`: `BabyModelLayers`' main layers and the creeper's
/// power shell.
pub fn register_layer_definitions(
    _context: &RegistrationContext,
    event: &mut RegisterLayerDefinitionsEvent<'_>,
) {
    for (id, definition) in models::layer_definitions() {
        event.register(id, move || definition.clone());
    }
}

/// `AdditionsClientRegistration`'s `addLayer` calls: the creeper's power shell and the enderman's
/// eyes and carried block, on the replacement renderers this module registers.
///
/// A refusal is logged with its target: the game refuses a type whose renderer is not a living
/// one, or a type it does not know.
pub fn register_entity_layers(
    _context: &RegistrationContext,
    event: &mut RegisterEntityLayersEvent<'_>,
) {
    for plan in layers::layer_plans() {
        let target = LayerTarget::Entity(plan.baby().id());
        if let Err(error) = event.layers.add(target.clone(), plan.layer()) {
            log::error!(
                "mekanismadditions: {0} was refused on {target:?}: {error}",
                plan.java_class()
            );
        }
    }
}

/// `AdditionsClientRegistration.registerAdditionalModels` (`AdditionsModelCache.setup`): the
/// balloon's latched and free models.
pub fn register_standalone_models(
    _context: &RegistrationContext,
    event: &mut StandaloneModelsEvent<'_>,
) {
    event.register_model(models::BALLOON_LATCHED);
    event.register_model(models::BALLOON_FREE);
}

/// `AdditionsClientRegistration.onModelBake` (`ModelEvent.BakingCompleted`): bake the baby models
/// and the creeper's power shell, and resolve the balloon's two models, once per resource load.
pub fn model_baking_completed(host: &mut dyn ClientHost, _event: &mut ModelBakingCompletedEvent) {
    models::models().bake(&*host);
}

/// The entity type ids this module registers a renderer for, for a reader and the fixture.
pub fn rendered_entity_ids() -> Vec<String> {
    renderers::render_plans()
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

/// The layer ids this module registers.
pub fn registered_layer_ids() -> Vec<String> {
    models::layer_definitions()
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

/// The babies whose renderer this module replaces (`AdditionsClientRegistration.java:52-58`).
pub const BABIES_WITH_RENDERERS: [BabyType; 7] = BabyType::ALL;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rendered_entity_ids_are_the_nine_java_registers() {
        // `AdditionsClientRegistration.java:48-58`: the obsidian TNT, the balloon and the seven
        // babies.
        let ids = rendered_entity_ids();
        assert_eq!(ids.len(), 9);
        assert_eq!(ids[0], "mekanismadditions:obsidian_tnt");
        assert_eq!(ids[1], "mekanismadditions:balloon");
        for (index, baby) in BABIES_WITH_RENDERERS.iter().enumerate() {
            assert_eq!(ids[index + 2], baby.id());
        }
    }

    #[test]
    fn the_registered_layer_ids_are_the_babies_and_the_creeper_shell() {
        let ids = registered_layer_ids();
        assert_eq!(ids.len(), 8);
        assert!(
            ids.iter()
                .any(|id| id == "mekanismadditions:baby_creeper#armor")
        );
    }
}
