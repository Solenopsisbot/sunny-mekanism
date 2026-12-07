// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The babies' layers (`AdditionsClientRegistration`'s `addLayer` calls):
//! [`CreeperPowerLayer`] (`BabyCreeperPowerLayer`), [`EndermanEyesLayer`]
//! (`BabyEndermanEyesLayer`) and [`EndermanCarriedBlockLayer`]
//! (`BabyEndermanCarriedBlockLayer`).
//!
//! Java adds them to the replacement renderers it registers, so they draw over the very model the
//! renderer posed. Sunrise's `register_entity_layers` layers run after the type's renderer and
//! receive `model: None` for a mod renderer, so each layer poses the same baked model (the shared
//! [`crate::client::models`] tree) with the same animation before it draws.
//!
//! The per-entity flags Java reads from the entity (`CreeperRenderState.isPowered`,
//! `EndermanRenderState.isCreepy` and its carried block) reach a host-less layer as typed render
//! data ([`CREEPER_VISUAL`], [`ENDERMAN_VISUAL`]). The port's baby types have no synced source for
//! them yet; `docs/gaps/port-p33.md` records what is missing and what it costs.

use crate::client::{models, pose, pose::PoseInput};
use mod_api::{
    BlockEntityDrawContext, BlockState, EntityRenderLayer, EntityRenderState, FrameModel,
    Identifier, RenderDataKey, StockLayerDraw,
};
use std::sync::LazyLock;

/// The transparent tint a model part draws with unchanged (`0xRRGGBB`).
pub const NO_TINT: u32 = 0xFF_FF_FF;

/// `AdditionsClientRegistration.java:118`: `textures/entity/baby/creeper/creeper_armor.png`.
pub const CREEPER_POWER_TEXTURE: &str = "mekanismadditions:entity/baby/creeper/creeper_armor";

/// `AdditionsClientRegistration.java:120`: `textures/entity/baby/enderman/enderman_eyes.png`.
pub const ENDERMAN_EYES_TEXTURE: &str = "mekanismadditions:entity/baby/enderman/enderman_eyes";

/// What a creeper's frame tells its power layer (`CreeperRenderState.isPowered`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BabyCreeperVisual {
    /// `EntityBabyCreeper.isPowered()`: draw the power shell.
    pub powered: bool,
}

/// What an enderman's frame tells its renderer and its two layers (`EndermanRenderState`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BabyEndermanVisual {
    /// `Enderman.getCarriedBlock()`: the block the arms hold, if any.
    pub carried: Option<BlockState>,
    /// `EntityBabyEnderman.isCreepy()`: the head opens and shakes.
    pub creepy: bool,
}

/// Where a creeper's frame keeps its visual, attached by a render-state modifier.
pub static CREEPER_VISUAL: LazyLock<RenderDataKey<BabyCreeperVisual>> = LazyLock::new(|| {
    RenderDataKey::new(
        Identifier::parse("mekanismadditions:baby_creeper_visual")
            .expect("a constant identifier is valid"),
    )
});

/// Where an enderman's frame keeps its visual, attached by a render-state modifier.
pub static ENDERMAN_VISUAL: LazyLock<RenderDataKey<BabyEndermanVisual>> = LazyLock::new(|| {
    RenderDataKey::new(
        Identifier::parse("mekanismadditions:baby_enderman_visual")
            .expect("a constant identifier is valid"),
    )
});

/// `BabyCreeperPowerLayer.extractRenderState`'s answer: the power shell's model is
/// `BabyModelLayers.BABY_CREEPER_ARMOR`, the baby creeper's own body grown one texel a side
/// (`new CubeDeformation(1)`, `AdditionsClientRegistration.java:94-95`: "Use 1 instead of 2 for
/// size"), drawn with the power texture. It is never the body model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreeperPowerFrame {
    /// The power shell's texture (`BabyCreeperPowerLayer.POWER_LOCATION`).
    pub texture: &'static str,
}

impl CreeperPowerFrame {
    /// `isPowered(state)`: a charged creeper draws the shell, an uncharged one nothing.
    pub fn of(powered: bool) -> Option<Self> {
        powered.then_some(Self {
            texture: CREEPER_POWER_TEXTURE,
        })
    }
}

/// `BabyCreeperPowerLayer.xOffset`: `t * 0.01F` texels of scroll, where `t` is the flame's age in
/// ticks. The mod API draws a model part from one fixed sprite, so the shell draws unscrolled
/// (`docs/gaps/port-p33.md`).
pub fn swirl_x_offset(age_in_ticks: f32) -> f32 {
    age_in_ticks * 0.01
}

/// `BabyEndermanEyesLayer`'s one texture (`RenderTypes.eyes(ENDERMAN_EYES)`).
pub const ENDERMAN_EYES: &str = ENDERMAN_EYES_TEXTURE;

/// `BabyEndermanCarriedBlockLayer.submit`'s model-space transform: the baby's own translation,
/// then vanilla's `CarriedBlockLayer.submit` chain.
///
/// `BabyEndermanCarriedBlockLayer` translates `(0, 0.3125, 0.25)` before calling `super.submit`,
/// which then translates `(0, 0.6875, -0.75)` ("Slightly shift the initial translation compared to
/// what vanilla does for the carried block layer").
pub const CARRIED_BLOCK_OFFSET: [f32; 3] = [0.0, 0.3125, 0.25];

/// Vanilla `CarriedBlockLayer`'s own translation, after the baby's.
pub const CARRIED_BLOCK_VANILLA_OFFSET: [f32; 3] = [0.0, 0.6875, -0.75];

/// Vanilla `CarriedBlockLayer`: the block's turn about x, in degrees, after the offset.
pub const CARRIED_BLOCK_X_ROT: f32 = 20.0;

/// Vanilla `CarriedBlockLayer`: the block's turn about y, in degrees.
pub const CARRIED_BLOCK_Y_ROT: f32 = 45.0;

/// Vanilla `CarriedBlockLayer`: the block's own inner offset, in blocks.
pub const CARRIED_BLOCK_INNER_OFFSET: [f32; 3] = [0.25, 0.1875, 0.25];

/// Vanilla `CarriedBlockLayer`: the block's half-size scale (the model is drawn at half size).
pub const CARRIED_BLOCK_SCALE: [f32; 3] = [-0.5, -0.5, 0.5];

/// Vanilla `CarriedBlockLayer`: the block's last quarter turn about y, in degrees.
pub const CARRIED_BLOCK_FINAL_Y_ROT: f32 = 90.0;

/// The block a carried-block layer draws, at the transform above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarriedBlockFrame {
    /// The carried block (`EndermanRenderState.carriedBlock`).
    pub block: BlockState,
}

impl CarriedBlockFrame {
    /// The frame of an enderman carrying `carried`, or none when it carries nothing.
    pub fn of(carried: Option<BlockState>) -> Option<Self> {
        carried.map(|block| Self { block })
    }
}

/// The frame's pose together with whether the enderman carries a block, as `setupAnim` reads them.
fn enderman_frame(entity: &EntityRenderState) -> Option<(BabyEndermanVisual, PoseInput)> {
    let living = entity.living?;
    let visual = entity
        .render_data(&ENDERMAN_VISUAL)
        .copied()
        .unwrap_or_default();
    Some((visual, PoseInput::of(&living, entity.age)))
}

/// `BabyCreeperPowerLayer` (`EnergySwirlLayer`): the power shell over a charged creeper.
pub struct CreeperPowerLayer;

impl EntityRenderLayer for CreeperPowerLayer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        _model: Option<&dyn FrameModel>,
        draw: &mut dyn BlockEntityDrawContext,
        _stock: &mut dyn StockLayerDraw,
    ) -> Result<(), String> {
        let powered = entity
            .render_data(&CREEPER_VISUAL)
            .is_some_and(|visual| visual.powered);
        let Some(frame) = CreeperPowerFrame::of(powered) else {
            return Ok(());
        };
        let Some(living) = entity.living else {
            return Ok(());
        };
        let input = PoseInput::of(&living, entity.age);
        let mut models = models::models();
        let Some(model) = models.creeper_armor() else {
            return Ok(());
        };
        draw.push();
        pose::layer_frame(draw, &input);
        pose::pose_creeper(model, &input);
        let drawn = draw.model_part(model, frame.texture, NO_TINT);
        draw.pop();
        if !drawn {
            return Err(format!(
                "mekanismadditions: creeper power texture {} has no sprite",
                frame.texture
            ));
        }
        Ok(())
    }
}

/// `BabyEndermanEyesLayer` (`EyesLayer`): the baby enderman's model again, in its eyes texture, at
/// full brightness.
pub struct EndermanEyesLayer;

impl EntityRenderLayer for EndermanEyesLayer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        _model: Option<&dyn FrameModel>,
        draw: &mut dyn BlockEntityDrawContext,
        _stock: &mut dyn StockLayerDraw,
    ) -> Result<(), String> {
        let Some((visual, input)) = enderman_frame(entity) else {
            return Ok(());
        };
        let mut models = models::models();
        let Some(model) = models.baby(crate::BabyType::Enderman) else {
            return Ok(());
        };
        draw.push();
        pose::layer_frame(draw, &input);
        pose::pose_enderman(model, &input, visual.carried.is_some(), visual.creepy);
        // `RenderType.eyes` is full bright.
        draw.unlit(true);
        let drawn = draw.model_part(model, ENDERMAN_EYES, NO_TINT);
        draw.unlit(false);
        draw.pop();
        if !drawn {
            return Err(format!(
                "mekanismadditions: enderman eyes texture {ENDERMAN_EYES} has no sprite"
            ));
        }
        Ok(())
    }
}

/// `BabyEndermanCarriedBlockLayer`: the block a baby enderman carries, at its own translation on
/// top of vanilla's `CarriedBlockLayer` chain.
pub struct EndermanCarriedBlockLayer;

impl EntityRenderLayer for EndermanCarriedBlockLayer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        _model: Option<&dyn FrameModel>,
        draw: &mut dyn BlockEntityDrawContext,
        _stock: &mut dyn StockLayerDraw,
    ) -> Result<(), String> {
        let Some((visual, input)) = enderman_frame(entity) else {
            return Ok(());
        };
        let Some(frame) = CarriedBlockFrame::of(visual.carried) else {
            return Ok(());
        };
        draw.push();
        pose::layer_frame(draw, &input);
        draw.translate(CARRIED_BLOCK_OFFSET);
        draw.translate(CARRIED_BLOCK_VANILLA_OFFSET);
        draw.rotate_about([1.0, 0.0, 0.0], CARRIED_BLOCK_X_ROT, [0.0; 3]);
        draw.rotate_about([0.0, 1.0, 0.0], CARRIED_BLOCK_Y_ROT, [0.0; 3]);
        draw.translate(CARRIED_BLOCK_INNER_OFFSET);
        draw.scale(CARRIED_BLOCK_SCALE);
        draw.rotate_about([0.0, 1.0, 0.0], CARRIED_BLOCK_FINAL_Y_ROT, [0.0; 3]);
        let drawn = draw.block(frame.block);
        draw.pop();
        if !drawn {
            return Err("mekanismadditions: the carried block has no model".into());
        }
        Ok(())
    }
}

/// One of the layers this module adds, with the baby it draws on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerPlan {
    /// `BabyCreeperPowerLayer`, on a baby creeper.
    CreeperPower,
    /// `BabyEndermanEyesLayer`, on a baby enderman.
    EndermanEyes,
    /// `BabyEndermanCarriedBlockLayer`, on a baby enderman.
    EndermanCarriedBlock,
}

impl LayerPlan {
    /// The Java class (`AdditionsClientRegistration.java:55-57`).
    pub const fn java_class(self) -> &'static str {
        match self {
            Self::CreeperPower => "BabyCreeperPowerLayer",
            Self::EndermanEyes => "BabyEndermanEyesLayer",
            Self::EndermanCarriedBlock => "BabyEndermanCarriedBlockLayer",
        }
    }

    /// The baby whose renderer the layer draws over.
    pub const fn baby(self) -> crate::BabyType {
        match self {
            Self::CreeperPower => crate::BabyType::Creeper,
            Self::EndermanEyes | Self::EndermanCarriedBlock => crate::BabyType::Enderman,
        }
    }

    /// The layer itself, for `register_entity_layers`.
    pub fn layer(self) -> std::sync::Arc<dyn EntityRenderLayer> {
        match self {
            Self::CreeperPower => std::sync::Arc::new(CreeperPowerLayer),
            Self::EndermanEyes => std::sync::Arc::new(EndermanEyesLayer),
            Self::EndermanCarriedBlock => std::sync::Arc::new(EndermanCarriedBlockLayer),
        }
    }
}

/// The layers `AdditionsClientRegistration.addLayer` adds, in Java's order.
pub fn layer_plans() -> [LayerPlan; 3] {
    [
        LayerPlan::CreeperPower,
        LayerPlan::EndermanEyes,
        LayerPlan::EndermanCarriedBlock,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_powered_creeper_draws_the_power_shell_and_an_unpowered_one_nothing() {
        assert_eq!(CreeperPowerFrame::of(false), None);
        let frame = CreeperPowerFrame::of(true).expect("a powered creeper draws the shell");
        assert_eq!(frame.texture, CREEPER_POWER_TEXTURE);
        assert_eq!(
            frame.texture,
            "mekanismadditions:entity/baby/creeper/creeper_armor"
        );
    }

    #[test]
    fn the_power_shells_texture_scrolls_a_hundredth_of_a_texel_a_tick() {
        // `BabyCreeperPowerLayer.xOffset`: `t * 0.01F`.
        assert_eq!(swirl_x_offset(0.0), 0.0);
        assert!((swirl_x_offset(100.0) - 1.0).abs() < 1e-6);
        assert!((swirl_x_offset(50.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_carried_block_sits_one_block_above_the_feet_and_half_a_block_forward() {
        // The baby's `(0, 0.3125, 0.25)` then vanilla's `(0, 0.6875, -0.75)`: the two translations
        // add up to `(0, 1.0, -0.5)` in the model's own frame.
        let net = [
            CARRIED_BLOCK_OFFSET[0] + CARRIED_BLOCK_VANILLA_OFFSET[0],
            CARRIED_BLOCK_OFFSET[1] + CARRIED_BLOCK_VANILLA_OFFSET[1],
            CARRIED_BLOCK_OFFSET[2] + CARRIED_BLOCK_VANILLA_OFFSET[2],
        ];
        assert_eq!(net, [0.0, 1.0, -0.5]);
        assert_eq!(CARRIED_BLOCK_X_ROT, 20.0);
        assert_eq!(CARRIED_BLOCK_Y_ROT, 45.0);
        assert_eq!(CARRIED_BLOCK_SCALE, [-0.5, -0.5, 0.5]);
        assert_eq!(CARRIED_BLOCK_FINAL_Y_ROT, 90.0);
    }

    #[test]
    fn a_carried_block_frame_needs_a_block_and_a_creepy_flag_alone_draws_no_block() {
        // `BabyEndermanCarriedBlockLayer.submit` returns early unless the frame carries a block,
        // whatever `isCreepy` says.
        assert_eq!(CarriedBlockFrame::of(None), None);
        assert_eq!(
            CarriedBlockFrame::of(BabyEndermanVisual::default().carried),
            None
        );
        assert!(
            BabyEndermanVisual {
                carried: None,
                creepy: true
            }
            .carried
            .is_none()
        );
    }

    #[test]
    fn the_enderman_layers_are_the_two_java_adds_and_the_creeper_one() {
        let plans = layer_plans();
        assert_eq!(
            plans.map(|plan| plan.java_class()),
            [
                "BabyCreeperPowerLayer",
                "BabyEndermanEyesLayer",
                "BabyEndermanCarriedBlockLayer",
            ]
        );
        assert_eq!(
            plans.map(|plan| plan.baby()),
            [
                crate::BabyType::Creeper,
                crate::BabyType::Enderman,
                crate::BabyType::Enderman,
            ]
        );
    }
}
