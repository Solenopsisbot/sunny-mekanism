// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's client half (`mekanism.additions.client`, `AdditionsClientRegistration` and
//! `AdditionsClient`): one call per client moment, forwarded to package F4's content
//! (`mekanism_additions::client`).
//!
//! | Mekanism event | Here | Hook |
//! |---|---|---|
//! | `EntityRenderersEvent.RegisterRenderers` | [`register_entity_renderers`]: three babies' and four more renderers, the balloon's and the TNT's | `Hooks::register_entity_renderers` |
//! | `EntityRenderersEvent.RegisterLayerDefinitions` | [`register_layer_definitions`]: `BabyModelLayers`' seven main layers and the creeper's power shell | `Hooks::register_layer_definitions` |
//! | `EntityRenderersEvent.AddLayers` | [`register_entity_layers`]: the creeper's power shell, the enderman's eyes and carried block | `Hooks::register_entity_layers` |
//! | `RegisterRenderStateModifiersEvent` | [`register_render_state_modifiers`]: the balloon's colour and latches | `Hooks::register_render_state_modifiers` |
//! | `ModelEvent.RegisterStandalone` | [`register_standalone_models`]: `AdditionsModelCache`'s two balloon models | `Hooks::standalone_models` |
//! | `ModelEvent.BakingCompleted` | [`model_baking_completed`]: bake the babies' models, resolve the balloon's | `Hooks::model_baking_completed` |
//! | `AdditionsKeyHandler.registerKeybindings` | package P71's | — |
//! | `AdditionsClientRegistration`'s block colours and client extensions | package P54's | — |
//! | `AdditionsClient` (mod list entry, config screen) | nothing: a mod's display info and config screen are the launcher's | — |
//!
//! The entity data the two conditional layers and the balloon's colour ride on is the port's own
//! yet: `docs/gaps/port-p33.md` records which synced fields the port still lacks.

use crate::LOG_TAG;
use mekanism_additions::balloon::BalloonState;
use mekanism_additions::client::balloon::BalloonStateModifier;
use mekanism_additions::{client, ids};
use mod_api::{
    ClientHost, EntityRenderStateModifier, LayerTarget, ModelBakingCompletedEvent,
    RegisterEntityLayersEvent, RegisterEntityRenderersEvent, RegisterLayerDefinitionsEvent,
    RegisterRenderStateModifiersEvent, RegistrationContext, StandaloneModelsEvent,
};
use std::sync::Arc;

/// `AdditionsClientRegistration.registerRenderers`.
pub fn register_entity_renderers(
    context: &RegistrationContext,
    event: &mut RegisterEntityRenderersEvent<'_>,
) {
    client::register_entity_renderers(context, event);
}

/// `AdditionsClientRegistration.registerLayer`.
pub fn register_layer_definitions(
    context: &RegistrationContext,
    event: &mut RegisterLayerDefinitionsEvent<'_>,
) {
    client::register_layer_definitions(context, event);
}

/// `AdditionsClientRegistration`'s `AddLayer` calls (`registerLayer`'s companion event).
pub fn register_entity_layers(
    context: &RegistrationContext,
    event: &mut RegisterEntityLayersEvent<'_>,
) {
    client::register_entity_layers(context, event);
}

/// `AdditionsClientRegistration.registerAdditionalModels` (`AdditionsModelCache.setup`).
pub fn register_standalone_models(
    context: &RegistrationContext,
    event: &mut StandaloneModelsEvent<'_>,
) {
    client::register_standalone_models(context, event);
}

/// `AdditionsClientRegistration.onModelBake` (`ModelEvent.BakingCompleted`).
pub fn model_baking_completed(host: &mut dyn ClientHost, event: &mut ModelBakingCompletedEvent) {
    client::model_baking_completed(host, event);
}

/// `EntityBalloon`'s colour and latches for its renderer: Java has no
/// `RegisterRenderStateModifiersEvent` listener for it (its colour rides the spawn data and its
/// latches `SynchedEntityData`), so this is the port's one path from the synced attachment to the
/// host-less renderer.
pub fn register_render_state_modifiers(
    _context: &RegistrationContext,
    event: &mut RegisterRenderStateModifiersEvent<'_>,
) {
    let target = LayerTarget::Entity(ids::entity_id(ids::BALLOON_ENTITY_PATH));
    let modifier: Arc<dyn EntityRenderStateModifier> =
        Arc::new(BalloonStateModifier::new(balloon_state_key));
    if let Err(error) = event.modifiers.register(target.clone(), modifier) {
        log::error!(
            "{LOG_TAG} the balloon render-state modifier was refused on {target:?}: {error}"
        );
    }
}

/// The balloon state's key, read lazily: the render-state modifier is registered at client startup
/// and the module's registration (`crate::registration::register`) may run after it.
fn balloon_state_key() -> Option<mod_api::AttachmentKey<BalloonState>> {
    crate::registration::package()
        .and_then(|package| package.installed())
        .map(|installed| installed.balloon)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::testing::with_mods;
    use mod_api::{
        EntityLayers, EntityRenderLayer, EntityRenderStateModifier, EntityRendererRegistry,
        ModEntry, StockLayer,
    };

    fn mods() -> mod_api::Mods {
        vec![ModEntry::new(crate::MODID, Box::new(crate::Additions))].into()
    }

    /// The layers `register_entity_layers` adds, recorded instead of installed.
    #[derive(Default)]
    struct RecordedLayers {
        added: Vec<(LayerTarget, Arc<dyn EntityRenderLayer>)>,
    }

    const PLAYER_MODELS: [mod_api::PlayerModel; 2] =
        [mod_api::PlayerModel::Wide, mod_api::PlayerModel::Slim];

    impl RecordedLayers {
        fn register_listener(&mut self, listen: &mut dyn FnMut(&mut dyn EntityLayers) -> bool) {
            let mut pending = RecordedLayers::default();
            if listen(&mut pending) {
                self.added.extend(pending.added);
            }
        }
    }

    impl EntityLayers for RecordedLayers {
        fn entity_types(&self) -> &[String] {
            &[]
        }

        fn is_living(&self, _: &str) -> bool {
            true
        }

        fn player_models(&self) -> &[mod_api::PlayerModel] {
            &PLAYER_MODELS
        }

        fn has_mod_renderer(&self, _: &str) -> bool {
            true
        }

        fn stock_layers(&self, _: &LayerTarget) -> &[StockLayer] {
            &[]
        }

        fn hide(&mut self, target: LayerTarget, layer: StockLayer) -> Result<(), String> {
            Err(format!(
                "nothing is hidden in this fixture ({target:?}, {layer:?})"
            ))
        }

        fn add(
            &mut self,
            target: LayerTarget,
            layer: Arc<dyn EntityRenderLayer>,
        ) -> Result<(), String> {
            self.added.push((target, layer));
            Ok(())
        }
    }

    /// The render-state modifiers `register_render_state_modifiers` registers.
    #[derive(Default)]
    struct RecordedModifiers {
        targets: Vec<LayerTarget>,
    }

    impl RecordedModifiers {
        fn register_listener(
            &mut self,
            listen: &mut dyn FnMut(&mut dyn mod_api::RenderStateModifiers) -> bool,
        ) {
            let mut pending = RecordedModifiers::default();
            if listen(&mut pending) {
                self.targets.extend(pending.targets);
            }
        }
    }

    impl mod_api::RenderStateModifiers for RecordedModifiers {
        fn register(
            &mut self,
            target: LayerTarget,
            _: Arc<dyn EntityRenderStateModifier>,
        ) -> Result<(), String> {
            self.targets.push(target);
            Ok(())
        }
    }

    #[test]
    fn the_render_list_is_the_nine_renderers_java_registers() {
        with_mods(mods(), || {
            let mut registry = EntityRendererRegistry::default();
            mod_api::dispatch_register_entity_renderers(&RegistrationContext::new(), |listen| {
                registry.register_listener(listen)
            });
            let renderers = registry.into_renderers();
            let ids: Vec<&str> = renderers.keys().map(String::as_str).collect();
            assert_eq!(
                ids,
                [
                    "mekanismadditions:baby_bogged",
                    "mekanismadditions:baby_creeper",
                    "mekanismadditions:baby_enderman",
                    "mekanismadditions:baby_parched",
                    "mekanismadditions:baby_skeleton",
                    "mekanismadditions:baby_stray",
                    "mekanismadditions:baby_wither_skeleton",
                    "mekanismadditions:balloon",
                    "mekanismadditions:obsidian_tnt",
                ]
            );
            for (id, (owner, _)) in &renderers {
                assert_eq!(*owner, Some(crate::MODID), "{id}");
            }
        });
    }

    #[test]
    fn the_layer_definitions_are_the_babies_models_and_the_creeper_shell() {
        with_mods(mods(), || {
            let mut layers = Vec::new();
            mod_api::dispatch_register_layer_definitions(&RegistrationContext::new(), &mut layers);
            let ids: Vec<&str> = layers
                .iter()
                .map(|layer| layer.answer.id.as_str())
                .collect();
            assert_eq!(
                ids,
                [
                    "mekanismadditions:baby_bogged#main",
                    "mekanismadditions:baby_creeper#main",
                    "mekanismadditions:baby_enderman#main",
                    "mekanismadditions:baby_parched#main",
                    "mekanismadditions:baby_skeleton#main",
                    "mekanismadditions:baby_stray#main",
                    "mekanismadditions:baby_wither_skeleton#main",
                    "mekanismadditions:baby_creeper#armor",
                ]
            );
            for layer in &layers {
                let definition = layer
                    .answer
                    .build(layer.mod_id)
                    .unwrap_or_else(|| panic!("{} builds", layer.answer.id));
                assert!(definition.texture_width > 0 && definition.texture_height > 0);
            }
        });
    }

    #[test]
    fn the_three_layers_attach_to_the_baby_creeper_and_enderman() {
        with_mods(mods(), || {
            let mut layers = RecordedLayers::default();
            mod_api::dispatch_register_entity_layers(&RegistrationContext::new(), |listen| {
                layers.register_listener(listen)
            });
            let targets: Vec<String> = layers
                .added
                .iter()
                .map(|(target, _)| match target {
                    LayerTarget::Entity(id) => id.clone(),
                    LayerTarget::Player(model) => format!("player:{model:?}"),
                })
                .collect();
            // `AdditionsClientRegistration.java:55-57`: the creeper's power shell, then the
            // enderman's eyes and carried block.
            assert_eq!(
                targets,
                [
                    "mekanismadditions:baby_creeper",
                    "mekanismadditions:baby_enderman",
                    "mekanismadditions:baby_enderman",
                ]
            );
        });
    }

    #[test]
    fn the_balloon_models_are_the_two_standalone_files() {
        with_mods(mods(), || {
            let mut models = Vec::new();
            mod_api::dispatch_standalone_models(&RegistrationContext::new(), &mut models);
            let ids: Vec<&str> = models
                .iter()
                .map(|entry| match &entry.answer {
                    mod_api::__private::game::StandaloneModelRegistration::File(id) => id.as_str(),
                    mod_api::__private::game::StandaloneModelRegistration::Baker(_) => {
                        panic!("the balloons are plain model files, not bakers")
                    }
                })
                .collect();
            assert_eq!(
                ids,
                [
                    "mekanismadditions:item/balloon_latched",
                    "mekanismadditions:item/balloon_free",
                ]
            );
        });
    }

    #[test]
    fn the_balloons_render_state_modifier_is_registered_on_its_type() {
        with_mods(mods(), || {
            let mut modifiers = RecordedModifiers::default();
            mod_api::dispatch_register_render_state_modifiers(
                &RegistrationContext::new(),
                |listen| modifiers.register_listener(listen),
            );
            assert_eq!(
                modifiers.targets,
                [LayerTarget::Entity("mekanismadditions:balloon".to_string())]
            );
        });
    }
}
