// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Supercritical Phase Shifter (SPS) multiblock renderer (`RenderSPS.java:43-187`),
//! orbiting plasma sprites (`SPSOrbitEffect.java:11-62`), and animated billboard quads
//! (`BillboardingEffectFeatureRenderer.java:14-64`).

use std::collections::{HashMap, VecDeque};

use mekanism_helpers::effect::{BoltEffect, BoltRenderInfo, SpawnFunction, Vec3f};
use mekanism_helpers::math::Plane;
use mekanism_helpers::math::voxel::{CuboidSide, VoxelCuboid};
use mod_api::{BlockEntityDrawContext, BlockPos, Direction, RandomSource, WorldQuad};

use crate::colour;
use crate::lib_render::bolt::BoltRenderer;
use crate::lib_render::effect::Timestamp;
use crate::multiblock::MultiblockRenderMeta;

/// `RenderSPS.CORE_RENDER_TYPE` texture id (`assets/mekanism/textures/render/energy_effect.png`).
pub const CORE_TEXTURE: &str = "mekanism:render/energy_effect";
/// `SPSOrbitEffect.RENDER_TYPE` texture id (`assets/mekanism/textures/render/sps_orbit_effect.png`).
pub const ORBIT_TEXTURE: &str = "mekanism:render/sps_orbit_effect";
/// `RenderSPS.java:99`: core billboard colour (`0xF0FFFFFF`).
pub const CORE_COLOR: u32 = 0xF0FF_FFFF;
/// `RenderSPS.java:100`: 4×4 animated sprite grid for the SPS core.
pub const CORE_GRID_SIZE: i32 = 4;
/// `SPSOrbitEffect.COLOR` (`SPSOrbitEffect.java:14`).
pub const ORBIT_COLOR: u32 = 0xF066_D7ED;

/// Unit quad corners in `BillboardingEffectFeatureRenderer.render` (`:37-40`).
pub const BILLBOARD_UNIT_CORNERS: [[f32; 3]; 4] = [
    [1.0, -1.0, 0.0],
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [-1.0, -1.0, 0.0],
];

/// Animated camera-facing billboard sprite (`BillboardingEffectFeatureRenderer.BillboardingRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BillboardState {
    /// Straight-alpha `0xAARRGGBB` colour (`0xF0FFFFFF` for SPS core, `0xF066D7ED` for orbits).
    pub color: u32,
    /// Uniform scale in blocks (`lerpEnergy(0.1, 4.0)` for core; `0.01..0.05` for orbit).
    pub scale: f32,
    /// Sprite-sheet grid side length (`4` for the 4×4 energy core, `1` for orbit sprites).
    pub grid_size: i32,
    /// Offset in camera-aligned space (`RenderSPS.java:150`).
    pub pos: [f32; 3],
    /// Current animation tick (`game_time` for core, `effect.ticker` for orbit).
    pub render_tick: i32,
}

impl BillboardState {
    /// Computes the exact four UV corners for this frame (`BillboardingEffectFeatureRenderer.java:27-40`).
    pub fn uvs(&self) -> [[f32; 2]; 4] {
        let grid = self.grid_size.max(1);
        let tick = self.render_tick.rem_euclid(grid * grid);
        let x_index = tick % grid;
        let y_index = tick / grid;
        let sprite_size = 1.0 / grid as f32;

        let u0 = x_index as f32 * sprite_size;
        let u1 = u0 + sprite_size;
        let v0 = y_index as f32 * sprite_size;
        let v1 = v0 + sprite_size;

        [[u0, v1], [u1, v1], [u1, v0], [u0, v0]]
    }

    /// Submits this billboard through [`BlockEntityDrawContext::textured_quad_file`] under the
    /// current camera-aligned pose (`RenderSPS.submitBillboard`, `:148-154`).
    pub fn submit(&self, draw: &mut dyn BlockEntityDrawContext, texture: &str) -> bool {
        draw.push();
        draw.translate(self.pos);
        draw.scale([self.scale, self.scale, self.scale]);
        draw.set_light(colour::FULL_BRIGHT);
        draw.unlit(true);
        let ok = draw.textured_quad_file(
            texture,
            BILLBOARD_UNIT_CORNERS,
            self.uvs(),
            self.color & 0x00FF_FFFF,
        );
        draw.unlit(false);
        draw.pop();
        ok
    }
}

/// One orbiting plasma spark inside an active SPS (`mekanism.common.particle.SPSOrbitEffect`).
#[derive(Clone, Debug, PartialEq)]
pub struct SpsOrbitEffect {
    start: [f32; 3],
    axis: [f32; 3],
    scale: f32,
    speed: f32,
    ticker: i32,
}

impl SpsOrbitEffect {
    /// Creates a new orbit effect using `random` (`SPSOrbitEffect.java:26-31`).
    pub fn new(random: &mut dyn RandomSource) -> Self {
        let raw_start = rand_unit_vec(random);
        let radius = 1.0 + random.next_float();
        let start = [
            raw_start[0] * radius,
            raw_start[1] * radius,
            raw_start[2] * radius,
        ];
        let axis = rand_unit_vec(random);
        let scale = 0.01 + random.next_float() * 0.04;
        Self {
            start,
            axis,
            scale,
            speed: 0.5,
            ticker: 0,
        }
    }

    /// Deterministic constructor for tests.
    pub const fn from_parts(start: [f32; 3], axis: [f32; 3], scale: f32) -> Self {
        Self {
            start,
            axis,
            scale,
            speed: 0.5,
            ticker: 0,
        }
    }

    /// Advances one client tick (`SPSOrbitEffect.tick`, `:37-44`).
    /// Returns `true` when the SPS is no longer formed and the effect must be removed.
    pub fn tick(&mut self, formed: bool, last_received_energy: f64) -> bool {
        if !formed {
            return true;
        }
        self.ticker += 1;
        self.speed = if last_received_energy > 0.0 {
            last_received_energy.log10() as f32
        } else {
            f32::NEG_INFINITY
        };
        false
    }

    pub const fn tick_count(&self) -> i32 {
        self.ticker
    }

    pub const fn scale(&self) -> f32 {
        self.scale
    }

    pub const fn speed(&self) -> f32 {
        self.speed
    }

    /// Rotates `start` around `axis` by `(ticker + partial_tick) * speed` degrees
    /// (`SPSOrbitEffect.transformPos`, `:54-57`).
    pub fn transform_pos(&self, partial_tick: f32) -> [f32; 3] {
        if !self.speed.is_finite() {
            return self.start;
        }
        let angle = ((self.ticker as f32 + partial_tick) * self.speed).to_radians();
        rotate_around_unit_axis(self.start, self.axis, angle)
    }
}

fn rand_unit_vec(random: &mut dyn RandomSource) -> [f32; 3] {
    let x = random.next_float() - 0.5;
    let y = random.next_float() - 0.5;
    let z = random.next_float() - 0.5;
    let len = (x * x + y * y + z * z).sqrt();
    if len == 0.0 {
        [0.0, 1.0, 0.0]
    } else {
        [x / len, y / len, z / len]
    }
}

fn rotate_around_unit_axis(v: [f32; 3], k: [f32; 3], angle_rad: f32) -> [f32; 3] {
    let (sin_a, cos_a) = angle_rad.sin_cos();
    let dot = k[0] * v[0] + k[1] * v[1] + k[2] * v[2];
    let cross = [
        k[1] * v[2] - k[2] * v[1],
        k[2] * v[0] - k[0] * v[2],
        k[0] * v[1] - k[1] * v[0],
    ];
    let one_minus_cos = 1.0 - cos_a;
    [
        v[0] * cos_a + cross[0] * sin_a + k[0] * dot * one_minus_cos,
        v[1] * cos_a + cross[1] * sin_a + k[1] * dot * one_minus_cos,
        v[2] * cos_a + cross[2] * sin_a + k[2] * dot * one_minus_cos,
    ]
}

/// Active coil snapshot fed into [`SpsRenderState::extract`] (`SPSMultiblockData.CoilData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpsCoilSnapshot {
    pub coil_pos: [i32; 3],
    pub side: Direction,
    pub prev_level: i32,
}

/// Extracted frame state for a formed SPS master (`RenderSPS.SPSRenderState`).
#[derive(Clone, Debug, PartialEq)]
pub struct SpsRenderState {
    pub meta: MultiblockRenderMeta,
    pub center: [f64; 3],
    pub processed: f64,
    pub energy_scale: f32,
    pub core_state: Option<BillboardState>,
    pub orbit_effects: Vec<BillboardState>,
    /// World-space bolt quads collected from the SPS's [`BoltRenderer`] for translucent stage draw.
    pub bolt_quads: Vec<WorldQuad>,
}

/// Result of submitting an [`SpsRenderState`] to a [`BlockEntityDrawContext`].
#[derive(Clone, Debug, PartialEq)]
pub struct SpsSubmitOutcome {
    pub core_submitted: bool,
    pub orbits_submitted: usize,
    /// World-space bolt quads ready to queue into the translucent world stage
    /// (`RenderPhaseKeys.TRANSLUCENT_CUSTOM_GEOMETRY` → `AfterTranslucentFeatures` / `OitTranslucent`).
    pub bolt_quads: Vec<WorldQuad>,
}

/// Client-side store owning per-structure SPS [`BoltRenderer`]s (`RenderSPS.boltRendererMap`)
/// and per-master [`SpsOrbitEffect`] deques, with clean split/unload retirement.
#[derive(Default)]
pub struct SpsRendererStore {
    bolt_renderers: HashMap<u128, BoltRenderer>,
    orbit_effects: HashMap<[i32; 3], VecDeque<SpsOrbitEffect>>,
}

impl SpsRendererStore {
    /// Clears every bolt renderer and orbit queue (`RenderSPS.clearBoltRenderers`, `:48-50`).
    pub fn clear(&mut self) {
        self.bolt_renderers.clear();
        self.orbit_effects.clear();
    }

    /// Removes bolt state for a disassembled/split SPS structure (`inventory_id`).
    pub fn remove_structure(&mut self, inventory_id: u128) -> bool {
        self.bolt_renderers.remove(&inventory_id).is_some()
    }

    /// Removes orbit state for a removed/unloaded or demoted SPS master casing.
    pub fn remove_tile(&mut self, pos: [i32; 3]) -> bool {
        self.orbit_effects.remove(&pos).is_some()
    }

    /// Advances every stored orbit effect for `pos` (`TileEntitySPSCasing` client tick).
    pub fn tick_orbits(&mut self, pos: [i32; 3], formed: bool, last_received_energy: f64) {
        if let Some(queue) = self.orbit_effects.get_mut(&pos) {
            queue.retain_mut(|effect| !effect.tick(formed, last_received_energy));
            if queue.is_empty() {
                self.orbit_effects.remove(&pos);
            }
        }
    }

    pub fn bolt_renderer_count(&self) -> usize {
        self.bolt_renderers.len()
    }

    pub fn orbit_count(&self, pos: [i32; 3]) -> usize {
        self.orbit_effects.get(&pos).map_or(0, VecDeque::len)
    }

    /// Extracts one SPS frame (`RenderSPS.extractRenderState`, `:60-120`).
    /// Returns `None` for non-master casings or unformed structures.
    #[allow(clippy::too_many_arguments)]
    pub fn extract(
        &mut self,
        meta: MultiblockRenderMeta,
        processed: f64,
        last_received_energy: f64,
        coils: &[SpsCoilSnapshot],
        game_time: i64,
        partial_tick: f32,
        ticking_normally: bool,
        random: &mut dyn RandomSource,
    ) -> Option<SpsRenderState> {
        if !meta.should_render() {
            // Demoted or unformed: retire stale orbit effects immediately.
            self.orbit_effects.remove(&meta.block_pos);
            return None;
        }
        let energy_scale = sps_energy_scale(processed);
        let center = sps_center(meta.min_pos, meta.max_pos);
        let pos = meta.block_pos;
        let now = Timestamp::new(game_time, partial_tick);
        let inventory_id = meta.inventory_id.unwrap_or(0);
        let bolts = self.bolt_renderers.entry(inventory_id).or_default();

        let mut target_effect_count = 0usize;
        if ticking_normally {
            let render_center = Vec3f::new(
                (center[0] - f64::from(pos[0])) as f32,
                (center[1] - f64::from(pos[1])) as f32,
                (center[2] - f64::from(pos[2])) as f32,
            );
            for coil in coils {
                if coil.prev_level > 0 {
                    let effect = coil_bolt(*coil, pos, render_center);
                    let owner = block_pos_hash(coil.coil_pos);
                    bolts.update_effect_seeded(owner, &effect, now, random.next_long());
                }
            }
            if last_received_energy > 0.0 {
                if random.next_double() < f64::from(lerp_energy(energy_scale, 0.01, 0.4)) {
                    let (owner, effect) = inner_bolt(
                        meta.min_pos,
                        meta.max_pos,
                        pos,
                        render_center,
                        energy_scale,
                        random,
                    );
                    bolts.update_effect_seeded(owner, &effect, now, random.next_long());
                }
                target_effect_count = lerp_energy(energy_scale, 10.0, 120.0) as usize;
            }
        }

        let core_state = (processed > 0.0).then(|| BillboardState {
            color: CORE_COLOR,
            scale: lerp_energy(energy_scale, 0.1, 4.0),
            grid_size: CORE_GRID_SIZE,
            pos: [0.0, 0.0, 0.0],
            render_tick: game_time as i32,
        });

        let queue = self.orbit_effects.entry(pos).or_default();
        if queue.len() > target_effect_count {
            queue.pop_front();
        } else if queue.len() < target_effect_count && random.next_double() < 0.5 {
            queue.push_back(SpsOrbitEffect::new(random));
        }

        let orbit_effects = queue
            .iter()
            .map(|effect| BillboardState {
                color: ORBIT_COLOR,
                scale: effect.scale(),
                grid_size: 1,
                pos: effect.transform_pos(partial_tick),
                render_tick: effect.tick_count(),
            })
            .collect();

        let bolt_quads = bolts.collect_quads_offset(
            now,
            [f64::from(pos[0]), f64::from(pos[1]), f64::from(pos[2])],
        );

        Some(SpsRenderState {
            meta,
            center,
            processed,
            energy_scale,
            core_state,
            orbit_effects,
            bolt_quads,
        })
    }
}

impl SpsRenderState {
    /// Submits the SPS energy core and orbit billboards (`RenderSPS.submit`, `:123-146`), returning
    /// the collected world-space bolt quads to draw in the translucent world stage.
    pub fn submit(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        camera_rotation_deg: [f32; 3],
    ) -> SpsSubmitOutcome {
        if !self.meta.should_render() {
            return SpsSubmitOutcome {
                core_submitted: false,
                orbits_submitted: 0,
                bolt_quads: Vec::new(),
            };
        }
        let [yaw, pitch, roll] = camera_rotation_deg;
        draw.push();
        draw.translate([
            (self.center[0] - f64::from(self.meta.block_pos[0])) as f32,
            (self.center[1] - f64::from(self.meta.block_pos[1])) as f32,
            (self.center[2] - f64::from(self.meta.block_pos[2])) as f32,
        ]);
        // Match Camera.rotation (yaw around Y, pitch around X, roll around Z).
        if yaw != 0.0 {
            draw.rotate_about([0.0, 1.0, 0.0], -yaw, [0.0; 3]);
        }
        if pitch != 0.0 {
            draw.rotate_about([1.0, 0.0, 0.0], pitch, [0.0; 3]);
        }
        if roll != 0.0 {
            draw.rotate_about([0.0, 0.0, 1.0], roll, [0.0; 3]);
        }

        let core_submitted = self
            .core_state
            .is_some_and(|core| core.submit(draw, CORE_TEXTURE));
        let mut orbits_submitted = 0;
        for orbit in &self.orbit_effects {
            if orbit.submit(draw, ORBIT_TEXTURE) {
                orbits_submitted += 1;
            }
        }
        draw.pop();

        SpsSubmitOutcome {
            core_submitted,
            orbits_submitted,
            bolt_quads: self.bolt_quads.clone(),
        }
    }
}

/// `SPSRenderState.setProcessed` (`RenderSPS.java:178-181`).
pub fn sps_energy_scale(processed: f64) -> f32 {
    if processed <= 0.0 || !processed.is_finite() {
        return 0.0;
    }
    (((processed.log10() + 2.0) as f32) / 4.0).clamp(0.0, 1.0)
}

/// `SPSRenderState.lerpEnergy` (`RenderSPS.java:183-185`).
pub fn lerp_energy(energy_scale: f32, min: f32, max: f32) -> f32 {
    min + energy_scale * (max - min)
}

/// `RenderSPS.java:64-67`: `(min + max + 1) * 0.5`.
pub fn sps_center(min_pos: [i32; 3], max_pos: [i32; 3]) -> [f64; 3] {
    [
        f64::from(min_pos[0] + max_pos[0] + 1) * 0.5,
        f64::from(min_pos[1] + max_pos[1] + 1) * 0.5,
        f64::from(min_pos[2] + max_pos[2] + 1) * 0.5,
    ]
}

/// `RenderSPS.getBoltFromData` (`:156-165`).
pub fn coil_bolt(coil: SpsCoilSnapshot, master_pos: [i32; 3], render_center: Vec3f) -> BoltEffect {
    let normal = direction_unit(coil.side);
    let coil_pos = [
        coil.coil_pos[0] + normal[0] as i32,
        coil.coil_pos[1] + normal[1] as i32,
        coil.coil_pos[2] + normal[2] as i32,
    ];
    let start = Vec3f::new(
        coil_pos[0] as f32 + 0.5 + 0.5 * normal[0] - master_pos[0] as f32,
        coil_pos[1] as f32 + 0.5 + 0.5 * normal[1] - master_pos[1] as f32,
        coil_pos[2] as f32 + 0.5 + 0.5 * normal[2] - master_pos[2] as f32,
    );
    let count = 1 + (coil.prev_level - 1) / 2;
    let size = 0.01 * coil.prev_level as f32;
    BoltEffect::with_info(BoltRenderInfo::electricity(), start, render_center, 15)
        .count(count)
        .size(size)
        .lifespan(8)
        .spawn(SpawnFunction::delay(4.0))
}

/// `RenderSPS.java:84-91`: random inner spark from `render_center` to an inner cuboid plane.
pub fn inner_bolt(
    min_pos: [i32; 3],
    max_pos: [i32; 3],
    master_pos: [i32; 3],
    render_center: Vec3f,
    energy_scale: f32,
    random: &mut dyn RandomSource,
) -> (i32, BoltEffect) {
    const SIDES: [CuboidSide; 6] = [
        CuboidSide::Bottom,
        CuboidSide::Top,
        CuboidSide::North,
        CuboidSide::South,
        CuboidSide::West,
        CuboidSide::East,
    ];
    let side_idx = random.next_int_bound(SIDES.len() as i32) as usize;
    let side = SIDES[side_idx];
    let cuboid = VoxelCuboid::new(
        BlockPos::new(min_pos[0], min_pos[1], min_pos[2]),
        BlockPos::new(max_pos[0], max_pos[1], max_pos[2]),
    );
    let plane = Plane::inner_cuboid_plane(&cuboid, side);
    let p = plane.random_point(random);
    let end = Vec3f::new(
        p.x - master_pos[0] as f32,
        p.y - master_pos[1] as f32,
        p.z - master_pos[2] as f32,
    );
    let owner = 31_i32
        .wrapping_mul(side_idx as i32)
        .wrapping_add(end.x.to_bits() as i32)
        .wrapping_add(end.y.to_bits() as i32)
        .wrapping_add(end.z.to_bits() as i32);
    let effect = BoltEffect::with_info(BoltRenderInfo::electricity(), render_center, end, 15)
        .size(0.01 * lerp_energy(energy_scale, 0.5, 5.0))
        .lifespan(8)
        .spawn(SpawnFunction::NoDelay);
    (owner, effect)
}

const fn direction_unit(dir: Direction) -> [f32; 3] {
    match dir {
        Direction::Down => [0.0, -1.0, 0.0],
        Direction::Up => [0.0, 1.0, 0.0],
        Direction::North => [0.0, 0.0, -1.0],
        Direction::South => [0.0, 0.0, 1.0],
        Direction::West => [-1.0, 0.0, 0.0],
        Direction::East => [1.0, 0.0, 0.0],
    }
}

const fn block_pos_hash(pos: [i32; 3]) -> i32 {
    // Vanilla BlockPos.hashCode: (y + z * 31) * 31 + x
    pos[1]
        .wrapping_add(pos[2].wrapping_mul(31))
        .wrapping_mul(31)
        .wrapping_add(pos[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiblock::test_draw::RecordingDraw;
    use mod_api::LegacyRandomSource;

    #[test]
    fn billboard_grid_uvs_match_java_frame_order() {
        // 4x4 grid: frame 0 -> (0,0), frame 5 -> x=1, y=1 -> u=[0.25, 0.5], v=[0.25, 0.5]
        let frame5 = BillboardState {
            color: CORE_COLOR,
            scale: 1.0,
            grid_size: 4,
            pos: [0.0; 3],
            render_tick: 5,
        };
        assert_eq!(
            frame5.uvs(),
            [[0.25, 0.5], [0.5, 0.5], [0.5, 0.25], [0.25, 0.25]]
        );
        // Frame wraps at grid^2 = 16.
        let frame21 = BillboardState {
            render_tick: 21,
            ..frame5
        };
        assert_eq!(frame21.uvs(), frame5.uvs());
    }

    #[test]
    fn orbit_effect_rotates_and_retires_when_unformed() {
        let mut orbit = SpsOrbitEffect::from_parts([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.03);
        // At 100 FE -> log10(100) = 2 deg/tick; 45 ticks -> 90 deg rotation around +Y -> (0, 0, -1).
        for _ in 0..45 {
            assert!(!orbit.tick(true, 100.0));
        }
        assert_eq!(orbit.tick_count(), 45);
        let p = orbit.transform_pos(0.0);
        assert!(p[0].abs() < 1e-5);
        assert!(p[1].abs() < 1e-5);
        assert!((p[2] + 1.0).abs() < 1e-5);
        // Unformed structure signals immediate removal.
        assert!(orbit.tick(false, 100.0));
    }

    #[test]
    fn sps_energy_scale_and_lifecycle_retire_on_split() {
        assert_eq!(sps_energy_scale(0.0), 0.0);
        assert_eq!(sps_energy_scale(0.01), 0.0); // (log10(0.01)+2)/4 = 0
        assert_eq!(sps_energy_scale(1.0), 0.5); // (0 + 2)/4 = 0.5
        assert_eq!(sps_energy_scale(100.0), 1.0); // (2 + 2)/4 = 1.0

        let meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [0, 0, 0],
            min_pos: [0, 0, 0],
            max_pos: [6, 6, 6],
            render_location: Some([0, 1, 0]),
            inventory_id: Some(0x595),
        };
        let coils = [SpsCoilSnapshot {
            coil_pos: [0, 3, 3],
            side: Direction::East,
            prev_level: 3,
        }];
        let mut store = SpsRendererStore::default();
        let mut rng = LegacyRandomSource::new(42);
        // Run several ticks so orbit effects spawn and coil bolts emit.
        let mut last_state = None;
        for tick in 1..=10 {
            last_state = store.extract(meta, 1.0, 10_000.0, &coils, tick, 0.5, true, &mut rng);
        }
        let state = last_state.expect("formed SPS extracts");
        assert_eq!(state.center, [3.5, 3.5, 3.5]);
        assert_eq!(state.energy_scale, 0.5);
        assert!(state.core_state.is_some());
        assert!(!state.bolt_quads.is_empty());
        assert_eq!(store.bolt_renderer_count(), 1);

        let mut draw = RecordingDraw::new();
        let outcome = state.submit(&mut draw, [45.0, 15.0, 0.0]);
        assert!(outcome.core_submitted);
        assert!(!outcome.bolt_quads.is_empty());

        // Split/unload retires both bolt renderer and orbit effects cleanly.
        assert!(store.remove_structure(0x595));
        store.remove_tile(meta.block_pos);
        assert_eq!(store.bolt_renderer_count(), 0);
        assert_eq!(store.orbit_count(meta.block_pos), 0);
    }
}
