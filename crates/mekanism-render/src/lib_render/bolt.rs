// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! PacketLightningRender's two electricity presets and BoltRenderer's live owner table.

use super::effect::{MAX_OWNER_TRACK_TIME, Timestamp, bolt_expired, life_scale, should_refresh};
use mekanism_helpers::effect::{BoltEffect, BoltRenderInfo, FadeFunction, SpawnFunction, Vec3f};
use mod_api::{
    DrawError, LegacyRandomSource, RandomSource, WorldDepth, WorldDrawContext, WorldQuad,
    WorldgenRandom,
};
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub enum Preset {
    MagneticAttraction,
    ToolAoe,
}

struct Bolt {
    quads: Vec<WorldQuad>,
    created: Timestamp,
    life: i32,
    fade: FadeFunction,
}

#[derive(Default)]
struct Owner {
    live: Vec<Bolt>,
    last_spawn: Timestamp,
    last_update: Timestamp,
    delay: f64,
}

#[derive(Default)]
pub struct BoltRenderer {
    owners: HashMap<i32, Owner>,
    refresh: Option<Timestamp>,
    delay_random: Option<LegacyRandomSource>,
}

impl BoltRenderer {
    /// Clears every tracked owner and live bolt (`BoltRenderer` reset on unload/disconnect).
    pub fn clear(&mut self) {
        self.owners.clear();
        self.refresh = None;
    }

    /// Number of currently tracked owners (for lifecycle tests).
    pub fn owner_count(&self) -> usize {
        self.owners.len()
    }

    /// Whether any owner currently holds at least one live bolt.
    pub fn has_live_bolts(&self) -> bool {
        self.owners.values().any(|o| !o.live.is_empty())
    }

    pub fn update(
        &mut self,
        owner: i32,
        preset: Preset,
        [start, end]: [[f32; 3]; 2],
        segments: i32,
        now: Timestamp,
        enabled: bool,
    ) -> bool {
        if !enabled {
            return false;
        }
        let vector = |[x, y, z]: [f32; 3]| Vec3f::new(x, y, z);
        let effect = BoltEffect::with_info(
            BoltRenderInfo::electricity(),
            vector(start),
            vector(end),
            segments,
        );
        let effect = match preset {
            Preset::MagneticAttraction => effect
                .size(0.04)
                .lifespan(8)
                .spawn(SpawnFunction::noise(8.0, 4.0)),
            Preset::ToolAoe => effect
                .size(0.015)
                .lifespan(12)
                .spawn(SpawnFunction::NoDelay),
        };
        self.update_effect(owner, &effect, now)
    }

    /// Updates `owner` with a full [`BoltEffect`] (`BoltRenderer.update`, used by SPS coils,
    /// SPS inner sparks, laser-tractor / tool presets, and custom bolts).
    pub fn update_effect(&mut self, owner: i32, effect: &BoltEffect, now: Timestamp) -> bool {
        let seed = WorldgenRandom::unique().next_long();
        self.update_effect_seeded(owner, effect, now, seed)
    }

    /// Deterministic variant of [`Self::update_effect`] for reproducible tests.
    pub fn update_effect_seeded(
        &mut self,
        owner: i32,
        effect: &BoltEffect,
        now: Timestamp,
        seed: i64,
    ) -> bool {
        let start = effect.start().to_array();
        let end = effect.end().to_array();
        if !(1..=4096).contains(&effect.segments())
            || start == end
            || !start.into_iter().chain(end).all(f32::is_finite)
        {
            return false;
        }
        let owner = self.owners.entry(owner).or_default();
        owner.last_update = now;
        let should_spawn = if effect.spawn_function().is_consecutive() {
            owner.live.is_empty()
        } else {
            now.is_passed(owner.last_spawn, owner.delay)
        };
        if !should_spawn {
            return false;
        }
        let mut quads = Vec::new();
        for segment in effect.generate(seed) {
            // Each forward face is followed by its reverse; WorldQuad is two-sided.
            for pair in segment.vecs().as_chunks::<8>().0 {
                let corners = std::array::from_fn(|i| pair[i].to_array().map(f64::from));
                quads.push(WorldQuad::new(
                    corners,
                    effect.color().argb() as u32,
                    WorldDepth::Tested,
                ));
            }
        }
        owner.live.push(Bolt {
            quads,
            created: now,
            life: effect.get_lifespan(),
            fade: effect.fade_function().clone(),
        });
        owner.last_spawn = now;
        let random = self
            .delay_random
            .get_or_insert_with(|| LegacyRandomSource::new(seed ^ 0x5DEECE66D));
        owner.delay = f64::from(effect.spawn_function().spawn_delay(random));
        true
    }

    fn prune(&mut self, now: Timestamp) {
        if should_refresh(now, self.refresh) {
            self.refresh = Some(now);
            self.owners.retain(|_, owner| {
                owner.live.retain(|b| !bolt_expired(now, b.created, b.life));
                !owner.live.is_empty()
                    || !now.is_passed(owner.last_update, MAX_OWNER_TRACK_TIME as f64)
            });
        }
    }

    /// Collects every currently visible bolt quad at `now`, translated by `origin` into world space.
    pub fn collect_quads_offset(&mut self, now: Timestamp, origin: [f64; 3]) -> Vec<WorldQuad> {
        self.prune(now);
        let mut out = Vec::new();
        for owner in self.owners.values() {
            for b in &owner.live {
                let seg_count = (b.quads.len() / 2) as i32;
                let bounds = b
                    .fade
                    .render_bounds(seg_count, life_scale(now, b.created, b.life));
                let start = bounds.start.clamp(0, seg_count) as usize;
                let end = bounds.end.clamp(start as i32, seg_count) as usize;
                if start < end {
                    for q in &b.quads[2 * start..2 * end] {
                        if origin == [0.0, 0.0, 0.0] {
                            out.push(*q);
                        } else {
                            let corners = q
                                .corners
                                .map(|[x, y, z]| [x + origin[0], y + origin[1], z + origin[2]]);
                            out.push(WorldQuad::new(corners, q.color, q.depth));
                        }
                    }
                }
            }
        }
        out
    }

    /// Collects every currently visible bolt quad at `now` with no origin shift.
    pub fn collect_quads(&mut self, now: Timestamp) -> Vec<WorldQuad> {
        self.collect_quads_offset(now, [0.0, 0.0, 0.0])
    }

    pub fn draw(
        &mut self,
        now: Timestamp,
        draw: &mut dyn WorldDrawContext,
    ) -> Result<(), DrawError> {
        self.prune(now);
        for owner in self.owners.values() {
            for b in &owner.live {
                let seg_count = (b.quads.len() / 2) as i32;
                let bounds = b
                    .fade
                    .render_bounds(seg_count, life_scale(now, b.created, b.life));
                let start = bounds.start.clamp(0, seg_count) as usize;
                let end = bounds.end.clamp(start as i32, seg_count) as usize;
                if start < end {
                    draw.quads(&b.quads[2 * start..2 * end])?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_preset_never_queues_geometry() {
        // PacketLightningRender.java:44–46 gates even the renderer update.
        let mut renderer = BoltRenderer::default();
        let now = Timestamp::new(20, 0.0);
        for preset in [Preset::ToolAoe, Preset::MagneticAttraction] {
            assert!(!renderer.update(42, preset, [[0.; 3], [4., 0., 0.]], 4, now, false));
        }
        assert!(renderer.owners.is_empty());
        assert!(renderer.update(42, Preset::ToolAoe, [[0.; 3], [4., 0., 0.]], 4, now, true));
        assert!(!renderer.owners[&42].live[0].quads.is_empty());
    }

    #[test]
    fn custom_bolt_effect_collects_offset_quads_and_clears() {
        let mut renderer = BoltRenderer::default();
        let effect = BoltEffect::with_info(
            BoltRenderInfo::electricity(),
            Vec3f::new(0.0, 0.0, 0.0),
            Vec3f::new(0.0, 3.0, 0.0),
            15,
        )
        .count(2)
        .size(0.02)
        .lifespan(8)
        .spawn(SpawnFunction::delay(4.0));
        let t0 = Timestamp::new(10, 0.0);
        assert!(renderer.update_effect_seeded(7, &effect, t0, 1234));
        // Before the 4-tick delay passes, no second spawn fires.
        assert!(!renderer.update_effect_seeded(7, &effect, Timestamp::new(12, 0.0), 5678));
        // Mid-lifespan (t = 14) shows full bolt segments shifted to world origin.
        let quads = renderer.collect_quads_offset(Timestamp::new(14, 0.0), [10.0, 64.0, -20.0]);
        assert!(!quads.is_empty());
        assert!(quads.iter().all(|q| q.corners[0][1] >= 60.0));
        renderer.clear();
        assert!(!renderer.has_live_bolts());
        assert_eq!(renderer.owner_count(), 0);
    }
}
