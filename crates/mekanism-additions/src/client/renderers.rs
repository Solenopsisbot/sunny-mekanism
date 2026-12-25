// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Additions client's entity renderers (`AdditionsClientRegistration.registerRenderers`,
//! `AdditionsClientRegistration.java:48-58`): the seven babies, the balloon and the primed obsidian
//! TNT.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `BabyBoggedRenderer` (42) | [`BabyRenderer`] with [`baby_texture`] |
//! | `BabyCreeperRenderer` (56) | the same; its power shell is [`crate::client::layers::CreeperPowerLayer`] |
//! | `BabyEndermanRenderer` (66) | the same; its eyes and carried block are layers |
//! | `BabyParchedRenderer` (26), `BabySkeletonRenderer` (26), `BabyStrayRenderer` (26), `BabyWitherSkeletonRenderer` (26) | the same |
//! | `BalloonRenderer` (90) | [`BalloonRenderer`] |
//! | `TntRenderer` (vanilla) | [`ObsidianTntRenderer`] |
//!
//! A baby draws its own baked model at [`crate::client::models::main_layer`], posed by
//! [`crate::client::pose`], in the frame `LivingEntityRenderer.render` builds ([`entity_frame`]).
//! The vanilla `MobRenderer` shadow radius Java passes (`0.5F`) is the engine's own for a living
//! draw, so the renderer sets nothing.
//!
//! [`entity_frame`]: crate::client::pose::entity_frame

use crate::{
    BabyType,
    balloon::BalloonState,
    client::{
        balloon::{BLOCK_LIGHT_BITS, BalloonVisual, MODEL_OFFSET},
        layers::NO_TINT,
        models, pose,
    },
};
use mod_api::{BlockEntityDrawContext, EntityRenderState, EntityRenderer};

/// The texture of `baby`'s replacement renderer (`MekanismAdditions.rl("textures/entity/baby/…")`,
/// passed to `RenderType.entityCutout*` by vanilla's renderer).
pub const fn baby_texture(baby: BabyType) -> &'static str {
    match baby {
        BabyType::Bogged => "mekanismadditions:entity/baby/skeleton/bogged",
        BabyType::Creeper => "mekanismadditions:entity/baby/creeper/creeper",
        BabyType::Enderman => "mekanismadditions:entity/baby/enderman/enderman",
        BabyType::Parched => "mekanismadditions:entity/baby/skeleton/parched",
        BabyType::Skeleton => "mekanismadditions:entity/baby/skeleton/skeleton",
        BabyType::Stray => "mekanismadditions:entity/baby/skeleton/stray",
        BabyType::WitherSkeleton => "mekanismadditions:entity/baby/skeleton/wither_skeleton",
    }
}

/// The Java class of `baby`'s renderer (`AdditionsClientRegistration.java:52-58`), for the
/// render-list fixture and the port's own reader.
pub const fn baby_renderer_class(baby: BabyType) -> &'static str {
    match baby {
        BabyType::Bogged => "BabyBoggedRenderer",
        BabyType::Creeper => "BabyCreeperRenderer",
        BabyType::Enderman => "BabyEndermanRenderer",
        BabyType::Parched => "BabyParchedRenderer",
        BabyType::Skeleton => "BabySkeletonRenderer",
        BabyType::Stray => "BabyStrayRenderer",
        BabyType::WitherSkeleton => "BabyWitherSkeletonRenderer",
    }
}

/// A baby's replacement renderer: its type's own model instead of the parent's (`MobRenderer` with
/// `BabyModelLayers`), drawn every frame in the frame `LivingEntityRenderer.render` builds.
pub struct BabyRenderer {
    baby: BabyType,
}

impl BabyRenderer {
    /// The renderer of `baby` (`new BabyXRenderer(context)`).
    pub const fn new(baby: BabyType) -> Self {
        Self { baby }
    }

    /// The baby it draws.
    pub const fn baby(&self) -> BabyType {
        self.baby
    }
}

impl EntityRenderer for BabyRenderer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        draw: &mut dyn BlockEntityDrawContext,
    ) -> Result<(), String> {
        let Some(living) = entity.living else {
            return Ok(());
        };
        let input = pose::PoseInput::of(&living, entity.age);
        let mut models = models::models();
        let Some(model) = models.baby(self.baby) else {
            return Ok(());
        };
        let texture = baby_texture(self.baby);
        draw.push();
        pose::entity_frame(draw, &input);
        match self.baby {
            BabyType::Creeper => pose::pose_creeper(model, &input),
            BabyType::Enderman => {
                let visual = entity
                    .render_data(&crate::client::layers::ENDERMAN_VISUAL)
                    .copied()
                    .unwrap_or_default();
                pose::pose_enderman(model, &input, visual.carried.is_some(), visual.creepy);
            }
            // The four skeletons (and the wither skeleton) share vanilla's humanoid animation.
            BabyType::Bogged
            | BabyType::Parched
            | BabyType::Skeleton
            | BabyType::Stray
            | BabyType::WitherSkeleton => pose::pose_humanoid(model, &input),
        }
        let drawn = draw.model_part(model, texture, NO_TINT);
        draw.pop();
        if !drawn {
            return Err(format!(
                "mekanismadditions: {texture} has no sprite for {:?}",
                self.baby
            ));
        }
        Ok(())
    }
}

/// `BalloonRenderer`: the balloon's standalone model at the entity's position, tinted by its
/// colour.
pub struct BalloonRenderer {
    key: fn() -> Option<mod_api::AttachmentKey<BalloonState>>,
    cached: std::sync::OnceLock<mod_api::AttachmentKey<BalloonState>>,
}

impl BalloonRenderer {
    /// Renderer registration can precede attachment registration. Cache only a resolved key.
    pub fn new(key: fn() -> Option<mod_api::AttachmentKey<BalloonState>>) -> Self {
        Self {
            key,
            cached: std::sync::OnceLock::new(),
        }
    }

    fn visual(&self, entity: &EntityRenderState) -> Result<BalloonVisual, String> {
        let Some(snapshot) = &entity.attachments else {
            return Ok(BalloonVisual::default());
        };
        let key = match self.cached.get() {
            Some(key) => key,
            None => {
                let Some(key) = (self.key)() else {
                    return Ok(BalloonVisual::default());
                };
                self.cached.get_or_init(|| key)
            }
        };
        snapshot
            .get(key)
            .map(|state| state.map(BalloonVisual::of).unwrap_or_default())
            .map_err(|error| {
                format!("mekanismadditions: reading a balloon's synced state: {error:?}")
            })
    }
}

impl EntityRenderer for BalloonRenderer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        draw: &mut dyn BlockEntityDrawContext,
    ) -> Result<(), String> {
        let visual = self.visual(entity)?;
        let frame = crate::client::balloon::BalloonFrame::extract(&visual);
        let models = models::models();
        let Some(model) = models.balloon(frame.latched) else {
            return Ok(());
        };
        let model_id = if frame.latched {
            models::BALLOON_LATCHED
        } else {
            models::BALLOON_FREE
        };
        draw.push();
        draw.translate(MODEL_OFFSET);
        // `getBlockLightLevel` -> `Level.MAX_BRIGHTNESS`; the sky light stays the entity's.
        draw.set_light((draw.light() & 0x00FF) | BLOCK_LIGHT_BITS);
        let drawn = draw.model(model, frame.tint);
        draw.pop();
        if let Err(error) = drawn {
            return Err(format!(
                "mekanismadditions: balloon model {model_id} could not be drawn ({error:?})"
            ));
        }
        Ok(())
    }
}

/// Vanilla's `TntRenderer` for the mod's primed obsidian TNT: the TNT block at the entity's
/// position, in the block light the renderer's `getBlockLightLevel` gives it. The flash the fuse
/// drives (`TntRenderState.fuse`) has no synced source in the port; see `docs/gaps/port-p33.md`.
pub struct ObsidianTntRenderer;

impl EntityRenderer for ObsidianTntRenderer {
    fn submit(
        &self,
        _entity: &EntityRenderState,
        draw: &mut dyn BlockEntityDrawContext,
    ) -> Result<(), String> {
        let models = models::models();
        let Some(state) = models.primed_block() else {
            return Ok(());
        };
        draw.push();
        // `TntRenderer.submit`: `translate(-0.5, 0, -0.5)`; the entity's own yaw does not turn it.
        draw.translate([-0.5, 0.0, -0.5]);
        // `getBlockLightLevel` -> 15, the sky light stays the entity's.
        draw.set_light((draw.light() & 0x00FF) | BLOCK_LIGHT_BITS);
        let drawn = draw.block(state);
        draw.pop();
        if !drawn {
            return Err("mekanismadditions: minecraft:tnt has no model".into());
        }
        Ok(())
    }
}

/// A renderer this module registers, for the render-list fixture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RendererPlan {
    /// One of the seven babies.
    Baby(BabyType),
    /// `EntityBalloon`.
    Balloon,
    /// `EntityObsidianTNT`.
    ObsidianTnt,
}

impl RendererPlan {
    /// The Java class this renderer stands for (`AdditionsClientRegistration.java:48-58`).
    pub const fn java_class(self) -> &'static str {
        match self {
            Self::Baby(baby) => baby_renderer_class(baby),
            Self::Balloon => "BalloonRenderer",
            Self::ObsidianTnt => "TntRenderer",
        }
    }
}

/// The renderers `AdditionsClientRegistration.registerRenderers` registers, in Java's order.
pub fn render_plans() -> Vec<(String, RendererPlan)> {
    let mut plans = Vec::new();
    plans.push((
        crate::ids::entity_id(crate::ids::OBSIDIAN_TNT_ENTITY_PATH),
        RendererPlan::ObsidianTnt,
    ));
    plans.push((
        crate::ids::entity_id(crate::ids::BALLOON_ENTITY_PATH),
        RendererPlan::Balloon,
    ));
    for baby in BabyType::ALL {
        plans.push((baby.id(), RendererPlan::Baby(baby)));
    }
    plans
}

/// The Java class name of every registered renderer, written out for a report.
pub fn render_list_report() -> String {
    let mut out = String::new();
    for (id, plan) in render_plans() {
        out.push_str(&format!("{id} <- {}\n", plan.java_class()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_render_list_is_java_registration_order() {
        let plans: Vec<(String, &'static str)> = render_plans()
            .into_iter()
            .map(|(id, plan)| (id, plan.java_class()))
            .collect();
        assert_eq!(
            plans,
            [
                ("mekanismadditions:obsidian_tnt".into(), "TntRenderer"),
                ("mekanismadditions:balloon".into(), "BalloonRenderer"),
                ("mekanismadditions:baby_bogged".into(), "BabyBoggedRenderer"),
                (
                    "mekanismadditions:baby_creeper".into(),
                    "BabyCreeperRenderer"
                ),
                (
                    "mekanismadditions:baby_enderman".into(),
                    "BabyEndermanRenderer"
                ),
                (
                    "mekanismadditions:baby_parched".into(),
                    "BabyParchedRenderer"
                ),
                (
                    "mekanismadditions:baby_skeleton".into(),
                    "BabySkeletonRenderer"
                ),
                ("mekanismadditions:baby_stray".into(), "BabyStrayRenderer"),
                (
                    "mekanismadditions:baby_wither_skeleton".into(),
                    "BabyWitherSkeletonRenderer"
                ),
            ]
        );
    }

    #[test]
    fn every_baby_draws_its_own_texture_under_textures_entity_baby() {
        let textures: Vec<&'static str> = BabyType::ALL.iter().map(|b| baby_texture(*b)).collect();
        assert_eq!(
            textures,
            [
                "mekanismadditions:entity/baby/skeleton/bogged",
                "mekanismadditions:entity/baby/creeper/creeper",
                "mekanismadditions:entity/baby/enderman/enderman",
                "mekanismadditions:entity/baby/skeleton/parched",
                "mekanismadditions:entity/baby/skeleton/skeleton",
                "mekanismadditions:entity/baby/skeleton/stray",
                "mekanismadditions:entity/baby/skeleton/wither_skeleton",
            ]
        );
        for texture in textures {
            assert!(texture.starts_with("mekanismadditions:entity/baby/"));
        }
    }

    #[test]
    fn the_render_list_report_names_every_entry() {
        let report = render_list_report();
        let lines: Vec<&str> = report.lines().collect();
        assert_eq!(lines.len(), 9);
        assert_eq!(lines[0], "mekanismadditions:obsidian_tnt <- TntRenderer");
        assert_eq!(lines[1], "mekanismadditions:balloon <- BalloonRenderer");
    }
}
