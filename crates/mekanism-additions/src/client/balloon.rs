// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The balloon's render state (`EntityBalloon`'s colour and latches, and `BalloonRenderer`'s
//! frame).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `EntityBalloon.getColor`/`isLatchedToPos`/`latchedEntity` | [`BalloonVisual::of`] |
//! | `BalloonRenderer.extractRenderState` | [`BalloonFrame::extract`] |
//! | `BalloonRenderer.submit` | [`crate::client::renderers::BalloonRenderer`] |
//!
//! Java's client learns a balloon's colour from its spawn data (`writeSpawnData`/`readSpawnData`,
//! `EntityBalloon.java:285-292`) and its two latches from `SynchedEntityData`
//! (`LATCHED_POS`/`LATCHED_ENTITY`, `EntityBalloon.java:259-262`); Sunrise has one client path for
//! the three, the synced `BalloonState` attachment (`crate::balloon::balloon_state_descriptor`),
//! which [`BalloonStateModifier`] reads into [`BALLOON_VISUAL`] before the renderer runs.

use crate::balloon::BalloonState;
use mekanism_api::SupportsColorMap;
use mod_api::{
    AttachmentKey, ClientHost, EntityRef, EntityRenderState, EntityRenderStateModifier, Identifier,
    RenderDataKey,
};
use std::sync::{LazyLock, OnceLock};

/// `BalloonRenderer.BalloonRenderState`'s `tint[0]` and the model it selects: the colour
/// (`EntityBalloon.getColor().getPackedColor()`, `0xAARRGGBB`) and whether the balloon hangs from a
/// block or follows an entity (`latchedEntity != null || isLatchedToPos()`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BalloonVisual {
    /// `enumColor.getPackedColor()`: the tint the model's tint-indexed faces take.
    pub color: u32,
    /// `latchedEntity() != null || isLatchedToPos()`: draw the latched model rather than the free
    /// one.
    pub latched: bool,
}

impl BalloonVisual {
    /// The frame `extractRenderState` takes from the balloon's synced state.
    pub fn of(state: &BalloonState) -> Self {
        Self {
            color: state.color.packed_color(),
            // `BalloonRenderer`: a latched entity and a latched block both select `BALLOON`; only
            // a free balloon draws `BALLOON_FREE`.
            latched: state.is_latched_to_pos() || state.latched_entity.is_some(),
        }
    }
}

impl Default for BalloonVisual {
    /// A balloon whose state has not reached the client yet draws as
    /// `EntityBalloon.DEFAULT_COLOR` (dark blue), free.
    fn default() -> Self {
        Self {
            color: crate::balloon::DEFAULT_COLOR.packed_color(),
            latched: false,
        }
    }
}

/// Where a balloon's frame keeps its visual, attached by [`BalloonStateModifier`].
pub static BALLOON_VISUAL: LazyLock<RenderDataKey<BalloonVisual>> = LazyLock::new(|| {
    RenderDataKey::new(
        Identifier::parse("mekanismadditions:balloon_visual")
            .expect("a constant identifier is valid"),
    )
});

/// Attaches [`BalloonVisual`] from a balloon's synced state (`EntityBalloon.defineSynchedData` and
/// its spawn data).
pub struct BalloonStateModifier {
    /// The balloon state's key, looked up lazily: the modifier is registered at client startup and
    /// the module's registration (`crate::AdditionsPackage::register`) may run after it.
    key: fn() -> Option<AttachmentKey<BalloonState>>,
    cached: OnceLock<AttachmentKey<BalloonState>>,
}

impl BalloonStateModifier {
    /// A modifier that reads the balloon state through `key`.
    pub const fn new(key: fn() -> Option<AttachmentKey<BalloonState>>) -> Self {
        Self {
            key,
            cached: OnceLock::new(),
        }
    }

    fn state_key(&self) -> Option<AttachmentKey<BalloonState>> {
        if let Some(cached) = self.cached.get() {
            return Some(cached.clone());
        }
        let key = (self.key)()?;
        match self.cached.set(key.clone()) {
            Ok(()) => Some(key),
            // Another thread stored a key first; both name the same attachment.
            Err(key) => Some(key),
        }
    }
}

impl EntityRenderStateModifier for BalloonStateModifier {
    fn modify(
        &self,
        _host: &dyn ClientHost,
        _entity: Option<EntityRef>,
        state: &mut EntityRenderState,
    ) {
        let Some(snapshot) = &state.attachments else {
            return;
        };
        let Some(key) = self.state_key() else {
            return;
        };
        match snapshot.get(&key) {
            Ok(Some(balloon)) => state.set_render_data(&BALLOON_VISUAL, BalloonVisual::of(balloon)),
            Ok(None) => {}
            Err(error) => {
                log::warn!("mekanismadditions: reading a balloon's synced state: {error:?}");
            }
        }
    }
}

/// `BalloonRenderer.submit`'s pose: `translate(-0.5, -1, -0.5)` under the entity's own position.
pub const MODEL_OFFSET: [f32; 3] = [-0.5, -1.0, -0.5];

/// `BalloonRenderer.getBlockLightLevel`: `Level.MAX_BRIGHTNESS` on the block channel; the sky
/// channel stays the entity's own.
pub const BLOCK_LIGHT: u32 = 15;

/// `Level.MAX_BRIGHTNESS` in `draw.light()`'s bits 8..16 (`16 * block light`).
pub const BLOCK_LIGHT_BITS: u32 = BLOCK_LIGHT << 12;

/// `BalloonRenderer.extractRenderState`'s model choice, as a plain frame: what the renderer reads
/// after the modifier ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BalloonFrame {
    /// The tint the model's tint-indexed faces take (`state.tint[0]`).
    pub tint: u32,
    /// Whether the latched model is drawn (`state.model`).
    pub latched: bool,
}

impl BalloonFrame {
    /// The frame of one balloon, from the visual the modifier attached.
    pub fn extract(visual: &BalloonVisual) -> Self {
        Self {
            tint: visual.color,
            latched: visual.latched,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::balloon::DEFAULT_COLOR;
    use mekanism_api::text::EnumColor;

    #[test]
    fn two_balloon_colours_select_two_different_tints() {
        // `BalloonRenderer.extractRenderState`: `state.tint[0] = balloon.getColor().getPackedColor()`.
        let red = BalloonFrame::extract(&BalloonVisual::of(&BalloonState::free(EnumColor::Red)));
        let green = BalloonFrame::extract(&BalloonVisual::of(&BalloonState::free(
            EnumColor::BrightGreen,
        )));
        assert_ne!(red.tint, green.tint);
        assert_eq!(red.tint, EnumColor::Red.packed_color());
        assert_eq!(green.tint, EnumColor::BrightGreen.packed_color());
        // Both are opaque ARGB, as `EnumColor`'s atlas holds them.
        assert_eq!(red.tint >> 24, 0xFF);
        assert_eq!(green.tint >> 24, 0xFF);
    }

    #[test]
    fn a_latched_balloon_draws_the_latched_model_and_a_free_one_the_free_model() {
        // `BalloonRenderer.extractRenderState`: a block latch and an entity latch both select
        // `BALLOON`; only an unlatched balloon selects `BALLOON_FREE`.
        let free = BalloonVisual::of(&BalloonState::free(EnumColor::White));
        assert!(!BalloonFrame::extract(&free).latched);
        let on_block = BalloonVisual::of(&BalloonState::on_block(EnumColor::White, [1, 2, 3]));
        assert!(BalloonFrame::extract(&on_block).latched);
        let on_entity = BalloonVisual::of(&BalloonState::on_entity(EnumColor::White, 42));
        assert!(BalloonFrame::extract(&on_entity).latched);
    }

    #[test]
    fn a_balloon_with_no_state_yet_draws_the_default_colour() {
        assert_eq!(BalloonVisual::default().color, DEFAULT_COLOR.packed_color());
        assert!(!BalloonVisual::default().latched);
    }

    #[test]
    fn the_model_hangs_one_block_below_the_entity_and_lights_its_block_side() {
        // `BalloonRenderer.submit`: `translate(-0.5, -1, -0.5)` before `submitBlockModel`.
        assert_eq!(MODEL_OFFSET, [-0.5, -1.0, -0.5]);
        // `getBlockLightLevel` -> `Level.MAX_BRIGHTNESS`; sky light 7 stays in the low byte.
        let light = 0x00_70 | (3 << 12);
        let lit = (light & 0x00FF) | BLOCK_LIGHT_BITS;
        assert_eq!(lit & 0x00FF, 0x70);
        assert_eq!((lit >> 12) & 0x0F, 15);
    }
}
