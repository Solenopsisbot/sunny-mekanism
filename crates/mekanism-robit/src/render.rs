// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Client-side Robit skin resolution and render-state extraction (`RenderRobit.extractRenderState`
//! and `EntityRobit.getModelTexture`, `EntityRobit.java:762-808`).
//!
//! `EntityRenderer::submit` is host-less, so Sunrise's `EntityRenderStateModifier` extracts the
//! resident Robit's synced [`RobitState`] skin, resolves it through the level's `mekanism:robit_skin`
//! datapack registry, advances the every-three-ticks movement animation (`AnimatedTextures`), and
//! attaches [`RobitRenderData`] onto `EntityRenderState` under [`robit_render_data_key`].

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use crate::skin::{AnimatedTextures, BASE, BASE_SKIN_TEXTURE, RobitSkinLookup, base_skin};
use crate::state::{RobitState, resolve_skin};
use mod_api::{
    AttachmentKey, ClientHost, EntityRef, EntityRenderState, EntityRenderStateModifier, Holder,
    Identifier, LevelRef, RenderDataKey,
};

/// Per-frame render inputs extracted from a resident Robit (`RenderRobit.RobitRenderState`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RobitRenderData {
    /// The resolved skin registry id (the requested skin, or `mekanism:robit` after fallback).
    pub skin: Identifier,
    /// The active texture frame for this tick (`EntityRobit.getModelTexture`).
    pub texture: Identifier,
    /// The skin's optional custom block model (`RobitSkin.customModel`).
    pub custom_model: Option<Identifier>,
    /// All texture frames declared by the resolved skin.
    pub textures: Vec<Identifier>,
}

/// Shared typed render-data key under which [`RobitRenderStateModifier`] publishes
/// [`RobitRenderData`] on each Robit's [`EntityRenderState`].
pub fn robit_render_data_key() -> &'static RenderDataKey<RobitRenderData> {
    static KEY: LazyLock<RenderDataKey<RobitRenderData>> = LazyLock::new(|| {
        RenderDataKey::new(
            Identifier::parse("mekanism:robit_render_data").expect("valid render data key"),
        )
    });
    &KEY
}

#[derive(Clone, Debug)]
struct EntityAnimation {
    skin: Identifier,
    cycle: AnimatedTextures,
    last_tick: Option<i32>,
    last_pos: Option<[f64; 3]>,
}

impl EntityAnimation {
    fn new(skin: Identifier) -> Self {
        Self {
            skin,
            cycle: AnimatedTextures::new(),
            last_tick: None,
            last_pos: None,
        }
    }
}

/// Extracts resident Robit skin and animated texture frame into [`EntityRenderState`]
/// (`RenderRobit.java:52-55`, `EntityRobit.java:762-808`).
pub struct RobitRenderStateModifier {
    state_key: fn() -> Option<AttachmentKey<RobitState>>,
    animations: Mutex<HashMap<u32, EntityAnimation>>,
}

impl RobitRenderStateModifier {
    /// Creates a modifier reading synced [`RobitState`] through `state_key`.
    pub fn new(state_key: fn() -> Option<AttachmentKey<RobitState>>) -> Self {
        Self {
            state_key,
            animations: Mutex::new(HashMap::new()),
        }
    }

    /// Resolves `requested` in `level`'s `mekanism:robit_skin` datapack registry, falling back to
    /// `mekanism:robit` when unknown or when a non-base skin declares no textures
    /// (`EntityRobit.java:763-788`).
    pub fn resolve_lookup(
        host: &dyn ClientHost,
        level: Option<LevelRef>,
        requested: &Identifier,
    ) -> RobitSkinLookup {
        let fallback_texture =
            Identifier::parse(BASE_SKIN_TEXTURE).expect("mekanism:robit is a valid identifier");
        let Some(level) = level else {
            return RobitSkinLookup::base(vec![fallback_texture]);
        };
        let mut lookup = resolve_skin(host, level, requested);
        if lookup.fell_back(requested) {
            log::error!(
                "Unknown Robit Skin: {}; resetting skin to base.",
                requested.as_str()
            );
        }
        if lookup.has_no_textures() {
            if lookup.name.as_str() != BASE {
                log::error!(
                    "Robit Skin: {}, has no textures; resetting skin to base.",
                    lookup.name.as_str()
                );
                lookup = resolve_skin(host, level, &base_skin());
            }
            if lookup.has_no_textures() {
                log::error!("Base robit skin has no textures defined; using fallback texture.");
                lookup.textures.push(fallback_texture);
            }
        }
        lookup
    }

    /// Extracts [`RobitRenderData`] for one Robit frame from its synced attachment and the level's
    /// `mekanism:robit_skin` registry (`RenderRobit.java:52-55`, `EntityRobit.java:762-808`).
    pub fn extract(
        &self,
        host: &dyn ClientHost,
        entity: Option<EntityRef>,
        entity_id: u32,
        tick_count: i32,
        position: [f64; 3],
    ) -> RobitRenderData {
        let requested = entity
            .and_then(|ent| {
                let key = (self.state_key)()?;
                match key.read(host, Holder::Entity(ent.id().get()), |s| {
                    s.map(|s| s.skin.clone())
                }) {
                    Ok(skin) => skin,
                    Err(err) => {
                        log::error!("reading synced Robit skin: {err:?}");
                        None
                    }
                }
            })
            .unwrap_or_else(base_skin);
        let level = entity
            .and_then(|ent| ent.level(host))
            .or_else(|| host.local_player().and_then(|player| player.level(host)));
        let lookup = Self::resolve_lookup(host, level, &requested);
        self.advance_frame(entity_id, tick_count, position, lookup)
    }

    /// Advances the per-entity animation cycle for `lookup` and returns the extracted frame data.
    pub fn advance_frame(
        &self,
        entity_id: u32,
        tick_count: i32,
        position: [f64; 3],
        lookup: RobitSkinLookup,
    ) -> RobitRenderData {
        let texture = {
            let mut map = self.animations.lock().unwrap_or_else(|e| e.into_inner());
            let entry = map
                .entry(entity_id)
                .or_insert_with(|| EntityAnimation::new(lookup.name.clone()));
            if entry.skin != lookup.name {
                entry.skin = lookup.name.clone();
                entry.cycle = AnimatedTextures::new();
                entry.last_tick = None;
                entry.last_pos = None;
            }
            let moved = entry.last_pos.is_some_and(|prev| {
                AnimatedTextures::moved(position[0] - prev[0], position[2] - prev[2])
            });
            if entry.last_tick != Some(tick_count) {
                entry.last_tick = Some(tick_count);
                entry.last_pos = Some(position);
            }
            lookup
                .model_texture(&mut entry.cycle, tick_count, moved)
                .unwrap_or_else(base_skin)
        };

        RobitRenderData {
            skin: lookup.name,
            texture,
            custom_model: lookup.custom_model,
            textures: lookup.textures,
        }
    }

    /// Drops cached animation state (for example on client level unload).
    pub fn clear(&self) {
        self.animations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

impl EntityRenderStateModifier for RobitRenderStateModifier {
    fn modify(
        &self,
        host: &dyn ClientHost,
        entity: Option<EntityRef>,
        state: &mut EntityRenderState,
    ) {
        let data = self.extract(
            host,
            entity,
            state.id,
            state.age.floor() as i32,
            state.position,
        );
        state.set_render_data(robit_render_data_key(), data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: &str) -> Identifier {
        Identifier::parse(value).expect("valid test identifier")
    }

    #[test]
    fn movement_advances_frame_every_third_tick_and_skin_swap_resets_texture() {
        // EntityRobit.java:789-807: multi-texture skins advance when moved > 0.001 on tickCount % 3 == 0;
        // swapping skins switches immediately to the new skin's first texture.
        let modifier = RobitRenderStateModifier::new(|| None);
        let base_lookup = RobitSkinLookup {
            name: base_skin(),
            textures: vec![id("mekanism:robit"), id("mekanism:robit2")],
            custom_model: None,
        };
        let frame0 = modifier.advance_frame(7, 0, [0.0, 64.0, 0.0], base_lookup.clone());
        assert_eq!(frame0.skin, base_skin());
        assert_eq!(frame0.texture, id("mekanism:robit"));

        // Stationary on tick 3: texture holds.
        let still = modifier.advance_frame(7, 3, [0.0, 64.0, 0.0], base_lookup.clone());
        assert_eq!(still.texture, id("mekanism:robit"));

        // Moved > 0.001 on tick 6: advances to second frame.
        let moved = modifier.advance_frame(7, 6, [0.25, 64.0, 0.0], base_lookup.clone());
        assert_eq!(moved.texture, id("mekanism:robit2"));

        // Swapping to an alternate skin with a custom model immediately updates texture and model.
        let allay_lookup = RobitSkinLookup {
            name: id("mekanism:allay"),
            textures: vec![id("mekanism:allay"), id("mekanism:allay2")],
            custom_model: Some(id("mekanism:entity/robit_allay")),
        };
        let swapped = modifier.advance_frame(7, 6, [0.25, 64.0, 0.0], allay_lookup);
        assert_eq!(swapped.skin, id("mekanism:allay"));
        assert_eq!(swapped.texture, id("mekanism:allay"));
        assert_eq!(
            swapped.custom_model,
            Some(id("mekanism:entity/robit_allay"))
        );
    }

    #[test]
    fn shared_render_data_key_has_stable_identity_and_name() {
        let a = robit_render_data_key();
        let b = robit_render_data_key();
        assert_eq!(a, b);
        assert_eq!(a.id().as_str(), "mekanism:robit_render_data");
    }
}
