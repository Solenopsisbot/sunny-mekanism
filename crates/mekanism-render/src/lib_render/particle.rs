// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Laser beam particle type, wire/map codecs, custom crossed-quad provider, and render group
//! (`LaserParticleData.java`, `LaserParticleType.java`, `LaserParticle.java`,
//! `LaserParticleGroup.java`, `LaserFeatureRenderer.java`).
//!
//! # Operating boundary (`GAP(B11, #7791)`)
//!
//! Sunrise's `ParticleQuad` supports rectangular `half_extent: [f32; 2]` and arbitrary XYZW
//! quaternions, so [`LaserBeamParticle`] emits Mekanism's exact two crossed beam quads rotated by
//! `direction.rotation * rotY(45°)` and `rotY(135°)` with colour `0x1AFF_0000` and full-bright
//! light (`0x00F0_00F0`), registered in a dedicated `ParticleBlend::Translucent` particle group
//! (`mekanism:laser`).
//!
//! Two Java `LaserParticleGroup` behaviours remain unsupported by Sunrise's particle group API
//! (`GAP(B11, #7791)`):
//! 1. Custom `RenderPhaseKeys.TRANSLUCENT_CUSTOM_GEOMETRY` pass routing (used in Java so laser
//!    beams stay visible underwater instead of drawing in the standard particle pass).
//! 2. Per-particle directional bar-AABB frustum culling (`LaserParticle.setPos` computes the exact
//!    bar AABB via [`LaserParticleData::bounding_box`], while Sunrise's quad particle pass culls
//!    against the particle's point/size bounds).

use std::f32::consts::FRAC_PI_4;

use mod_api::{
    Compound, CustomParticle, Direction, Identifier, JavaString, ParticleBlend,
    ParticleExtractView, ParticleGroup, ParticleMapCodec, ParticleProvider, ParticleProviders,
    ParticleQuad, ParticleRegistryView, ParticleSpawn, ParticleSpriteSet, ParticleStreamCodec,
    ParticleTickView, ParticleType, ParticleView, QuadParticleRenderState,
    RegisterParticleGroupsEvent, Registrar, Tag, Wire,
};

/// `MekanismParticleTypes.LASER` registry id (`mekanism:laser`).
pub const LASER_PARTICLE_ID: &str = "mekanism:laser";

/// Particle group identifier (`LaserParticleGroup.TYPE` = `MEKANISM_LASER`).
pub const LASER_PARTICLE_GROUP_ID: &str = "mekanism:laser";

/// `LaserParticle` lifetime in ticks (`LaserParticle.java:31`).
pub const LASER_PARTICLE_LIFETIME: i32 = 5;

/// `LaserFeatureRenderer.java:119`: red beam with lowest alpha above vanilla's 0.1 discard.
pub const LASER_BEAM_COLOR: u32 = 0x1AFF_0000;

/// Vanilla `LightCoordsUtil.FULL_BRIGHT` in `ParticleQuad.light_coords` bit layout
/// (`(15 << 20) | (15 << 4)`).
pub const PARTICLE_FULL_BRIGHT: u32 = 0x00F0_00F0;

/// Typed payload for Mekanism's laser beam particle (`mekanism.common.particle.LaserParticleData`).
#[derive(Clone, Copy, Debug, PartialEq, Wire)]
pub struct LaserParticleData {
    pub direction: Direction,
    pub distance: f32,
    pub energy_scale: f32,
}

impl LaserParticleData {
    pub const fn new(direction: Direction, distance: f32, energy_scale: f32) -> Self {
        Self {
            direction,
            distance,
            energy_scale,
        }
    }

    /// Structured NBT/command codec matching `LaserParticleData.CODEC` (`:17-21`):
    /// `"direction"`, `"distance"`, `"energy"`.
    pub fn map_codec() -> ParticleMapCodec<Self> {
        ParticleMapCodec::new(Self::decode_compound, Self::encode_compound)
    }

    /// Play-stream codec matching `LaserParticleData.STREAM_CODEC` (`:22-27`).
    pub fn stream_codec() -> ParticleStreamCodec<Self> {
        ParticleStreamCodec::wire()
    }

    /// Encodes `self` into a [`Compound`] with Mekanism's exact keys (`"direction"`, `"distance"`,
    /// `"energy"`).
    pub fn to_compound(&self) -> Result<Compound, String> {
        if !self.distance.is_finite() || !self.energy_scale.is_finite() {
            return Err("LaserParticleData distance and energy must be finite".to_owned());
        }
        let mut tag = Compound::new();
        tag.insert(
            JavaString::from("direction"),
            Tag::String(JavaString::from(direction_name(self.direction))),
        );
        tag.insert(
            JavaString::from("distance"),
            Tag::Float(self.distance.to_bits()),
        );
        tag.insert(
            JavaString::from("energy"),
            Tag::Float(self.energy_scale.to_bits()),
        );
        Ok(tag)
    }

    /// Decodes a [`Compound`] into [`LaserParticleData`].
    pub fn from_compound(tag: &Compound) -> Result<Self, String> {
        let dir_name = match tag.get(&JavaString::from("direction")) {
            Some(Tag::String(s)) => s.to_string_lossy(),
            _ => return Err("LaserParticleData missing string field 'direction'".to_owned()),
        };
        let direction = parse_direction(&dir_name)
            .ok_or_else(|| format!("LaserParticleData unknown direction '{dir_name}'"))?;
        let distance = match tag.get(&JavaString::from("distance")) {
            Some(Tag::Float(bits)) => f32::from_bits(*bits),
            _ => return Err("LaserParticleData missing float field 'distance'".to_owned()),
        };
        let energy_scale = match tag.get(&JavaString::from("energy")) {
            Some(Tag::Float(bits)) => f32::from_bits(*bits),
            _ => return Err("LaserParticleData missing float field 'energy'".to_owned()),
        };
        if !distance.is_finite() || !energy_scale.is_finite() {
            return Err("LaserParticleData distance and energy must be finite".to_owned());
        }
        Ok(Self {
            direction,
            distance,
            energy_scale,
        })
    }

    /// Map-codec encoder adapter for [`ParticleMapCodec::new`].
    pub fn encode_compound(
        data: &Self,
        _registries: &ParticleRegistryView<'_>,
    ) -> Result<Compound, String> {
        data.to_compound()
    }

    /// Map-codec decoder adapter for [`ParticleMapCodec::new`].
    pub fn decode_compound(
        tag: &Compound,
        _registries: &ParticleRegistryView<'_>,
    ) -> Result<Self, String> {
        Self::from_compound(tag)
    }

    /// Beam midpoint (`start + direction * (distance / 2)`, `LaserParticle.java:29-30`).
    pub fn midpoint(&self, start: [f64; 3]) -> [f64; 3] {
        let half = f64::from(self.distance) * 0.5;
        let step = direction_step_f64(self.direction);
        [
            start[0] + step[0] * half,
            start[1] + step[1] * half,
            start[2] + step[2] * half,
        ]
    }

    /// Axis-aligned beam bounding box centred at `center` (`LaserParticle.setPos`, `:77-87`).
    pub fn bounding_box(&self, center: [f64; 3]) -> [f64; 6] {
        let half_diameter = f64::from(self.energy_scale) * 0.5;
        let half_length = f64::from(self.distance) * 0.5;
        let [x, y, z] = center;
        match self.direction {
            Direction::Down | Direction::Up => [
                x - half_diameter,
                y - half_length,
                z - half_diameter,
                x + half_diameter,
                y + half_length,
                z + half_diameter,
            ],
            Direction::North | Direction::South => [
                x - half_diameter,
                y - half_diameter,
                z - half_length,
                x + half_diameter,
                y + half_diameter,
                z + half_length,
            ],
            Direction::West | Direction::East => [
                x - half_length,
                y - half_diameter,
                z - half_diameter,
                x + half_length,
                y + half_diameter,
                z + half_diameter,
            ],
        }
    }
}

/// Registers `mekanism:laser` with its typed [`LaserParticleData`] map and stream codecs
/// (`LaserParticleType.java`: `super(false)`).
pub fn register_laser_particle_type(
    registrar: &mut dyn Registrar,
) -> ParticleType<LaserParticleData> {
    registrar.register_particle_type(
        LASER_PARTICLE_ID,
        false,
        LaserParticleData::map_codec(),
        LaserParticleData::stream_codec(),
    )
}

/// Definition of Mekanism's laser particle group (`LaserParticleGroup.java:23`).
pub fn laser_particle_group() -> ParticleGroup {
    ParticleGroup {
        blend: ParticleBlend::Translucent,
        particles: vec![LASER_PARTICLE_ID.to_owned()],
    }
}

/// Registers the `mekanism:laser` particle group on `RegisterParticleGroupsEvent`
/// (`ClientRegistration.registerParticleGroups`).
pub fn register_laser_particle_group(event: &mut RegisterParticleGroupsEvent<'_>) {
    let id = Identifier::parse(LASER_PARTICLE_GROUP_ID)
        .expect("LASER_PARTICLE_GROUP_ID is a valid namespaced identifier");
    event.register(id, laser_particle_group);
}

/// Binds [`LaserParticleProvider`] to the registered `mekanism:laser` [`ParticleType`].
pub fn register_laser_particle_provider(
    providers: &mut dyn ParticleProviders,
    laser_type: ParticleType<LaserParticleData>,
) {
    providers.register_sprite_set(laser_type, LaserParticleProvider::new);
}

/// Live client-side laser beam particle (`LaserParticle.java` + `LaserFeatureRenderer.java`).
pub struct LaserBeamParticle {
    direction: Direction,
    half_length: f32,
    energy_scale: f32,
    frame: u32,
}

impl LaserBeamParticle {
    pub const fn new(direction: Direction, distance: f32, energy_scale: f32, frame: u32) -> Self {
        Self {
            direction,
            half_length: distance * 0.5,
            energy_scale,
            frame,
        }
    }

    /// Computes the two crossed XYZW rotations (`direction.rotation * rotY(45°)` and `+90°`,
    /// `LaserParticleGroup.java:38-45`).
    pub fn crossed_rotations(direction: Direction) -> [[f32; 4]; 2] {
        let base = direction_rotation_quat(direction);
        let q45 = quat_y(FRAC_PI_4);
        let q135 = quat_y(3.0 * FRAC_PI_4);
        [quat_mul(base, q45), quat_mul(base, q135)]
    }
}

impl CustomParticle for LaserBeamParticle {
    fn tick(
        &mut self,
        particle: &mut dyn ParticleTickView,
        _level: &dyn mod_api::ParticleLevelView,
    ) {
        // LaserParticle.move is a no-op; only advance age toward lifetime (5 ticks).
        particle.advance_age();
    }

    fn extract(
        &self,
        particle: &dyn ParticleView,
        view: &ParticleExtractView,
        output: &mut dyn QuadParticleRenderState,
    ) {
        let pos = particle.position();
        let center = [
            (pos[0] - view.camera[0]) as f32,
            (pos[1] - view.camera[1]) as f32,
            (pos[2] - view.camera[2]) as f32,
        ];
        for rotation in Self::crossed_rotations(self.direction) {
            let mut quad = ParticleQuad::default();
            quad.layer = ParticleBlend::Translucent;
            quad.center = center;
            quad.rotation = rotation;
            quad.half_extent = [self.energy_scale, self.half_length];
            quad.frame = self.frame;
            quad.uv = [0.0, 0.0, 1.0, 1.0];
            quad.color = LASER_BEAM_COLOR;
            quad.light_coords = PARTICLE_FULL_BRIGHT;
            output.add(quad);
        }
    }
}

/// Sprite-set factory for [`LaserBeamParticle`] (`LaserParticle.Factory`, `:94-106`).
pub struct LaserParticleProvider {
    sprites: ParticleSpriteSet,
}

impl LaserParticleProvider {
    pub const fn new(sprites: ParticleSpriteSet) -> Self {
        Self { sprites }
    }
}

impl ParticleProvider<LaserParticleData> for LaserParticleProvider {
    fn create_particle(
        &self,
        spawn: &mut ParticleSpawn<'_, LaserParticleData>,
        particle: &mut dyn ParticleTickView,
    ) -> Option<Box<dyn CustomParticle>> {
        let data = *spawn.options;
        if !data.distance.is_finite()
            || !data.energy_scale.is_finite()
            || data.distance <= 0.0
            || data.energy_scale <= 0.0
        {
            return None;
        }
        let midpoint = data.midpoint(spawn.position);
        particle.set_position(midpoint);
        particle.set_previous_position(midpoint);
        particle.set_velocity([0.0, 0.0, 0.0]);
        particle.set_gravity(0.0);
        particle.set_has_physics(false);
        particle.set_lifetime(LASER_PARTICLE_LIFETIME);
        particle.set_size(data.energy_scale.max(data.distance * 0.5));

        let frame = if self.sprites.frame_count() > 1 {
            spawn
                .random
                .next_int_bound(self.sprites.frame_count() as i32) as u32
        } else {
            0
        };
        let _ = particle.set_sprite_index(frame as usize);

        Some(Box::new(LaserBeamParticle::new(
            data.direction,
            data.distance,
            data.energy_scale,
            frame,
        )))
    }
}

const fn direction_name(dir: Direction) -> &'static str {
    match dir {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

fn parse_direction(name: &str) -> Option<Direction> {
    match name {
        "down" => Some(Direction::Down),
        "up" => Some(Direction::Up),
        "north" => Some(Direction::North),
        "south" => Some(Direction::South),
        "west" => Some(Direction::West),
        "east" => Some(Direction::East),
        _ => None,
    }
}

const fn direction_step_f64(dir: Direction) -> [f64; 3] {
    match dir {
        Direction::Down => [0.0, -1.0, 0.0],
        Direction::Up => [0.0, 1.0, 0.0],
        Direction::North => [0.0, 0.0, -1.0],
        Direction::South => [0.0, 0.0, 1.0],
        Direction::West => [-1.0, 0.0, 0.0],
        Direction::East => [1.0, 0.0, 0.0],
    }
}

/// Vanilla `Direction.getRotation()` as an XYZW unit quaternion.
fn direction_rotation_quat(dir: Direction) -> [f32; 4] {
    use std::f32::consts::{FRAC_PI_2, PI};
    match dir {
        Direction::Down => quat_x(PI),
        Direction::Up => [0.0, 0.0, 0.0, 1.0],
        Direction::North => quat_mul(quat_x(FRAC_PI_2), quat_z(PI)),
        Direction::South => quat_x(FRAC_PI_2),
        Direction::West => quat_mul(quat_x(FRAC_PI_2), quat_z(FRAC_PI_2)),
        Direction::East => quat_mul(quat_x(FRAC_PI_2), quat_z(-FRAC_PI_2)),
    }
}

fn quat_x(rad: f32) -> [f32; 4] {
    let (s, c) = (rad * 0.5).sin_cos();
    [s, 0.0, 0.0, c]
}

fn quat_y(rad: f32) -> [f32; 4] {
    let (s, c) = (rad * 0.5).sin_cos();
    [0.0, s, 0.0, c]
}

fn quat_z(rad: f32) -> [f32; 4] {
    let (s, c) = (rad * 0.5).sin_cos();
    [0.0, 0.0, s, c]
}

fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::ParticleFacing;

    struct FakeParticleView {
        pos: [f64; 3],
    }

    impl ParticleView for FakeParticleView {
        fn position(&self) -> [f64; 3] {
            self.pos
        }
        fn previous_position(&self) -> [f64; 3] {
            self.pos
        }
        fn velocity(&self) -> [f64; 3] {
            [0.0; 3]
        }
        fn age(&self) -> i32 {
            0
        }
        fn lifetime(&self) -> i32 {
            LASER_PARTICLE_LIFETIME
        }
        fn on_ground(&self) -> bool {
            false
        }
        fn is_alive(&self) -> bool {
            true
        }
        fn size(&self) -> f32 {
            1.0
        }
        fn rgba(&self) -> [f32; 4] {
            [1.0; 4]
        }
        fn sprite_index(&self) -> usize {
            0
        }
        fn facing(&self) -> ParticleFacing {
            ParticleFacing::Camera
        }
        fn roll(&self) -> f32 {
            0.0
        }
        fn previous_roll(&self) -> f32 {
            0.0
        }
    }

    #[derive(Default)]
    struct QuadRecorder {
        quads: Vec<ParticleQuad>,
    }

    impl QuadParticleRenderState for QuadRecorder {
        fn add(&mut self, quad: ParticleQuad) {
            self.quads.push(quad);
        }
        fn add_default(&mut self) {}
    }

    #[test]
    fn laser_particle_data_round_trips_compound_and_bounds() {
        let data = LaserParticleData::new(Direction::East, 12.0, 0.3);
        let tag = data.to_compound().expect("encodes");
        assert_eq!(
            tag.get(&JavaString::from("direction")),
            Some(&Tag::String(JavaString::from("east")))
        );
        assert_eq!(
            tag.get(&JavaString::from("distance")),
            Some(&Tag::Float(12.0_f32.to_bits()))
        );
        assert_eq!(
            tag.get(&JavaString::from("energy")),
            Some(&Tag::Float(0.3_f32.to_bits()))
        );
        assert_eq!(
            LaserParticleData::from_compound(&tag).expect("decodes"),
            data
        );

        // Missing or non-finite fields return an error rather than fabricating values.
        assert!(LaserParticleData::from_compound(&Compound::new()).is_err());
        assert!(
            LaserParticleData::new(Direction::Up, f32::NAN, 0.2)
                .to_compound()
                .is_err()
        );

        // Verify midpoint and bar-AABB along East (+X).
        let mid = data.midpoint([10.0, 64.5, -4.5]);
        assert_eq!(mid, [16.0, 64.5, -4.5]);
        let aabb = data.bounding_box(mid);
        assert_eq!(aabb[0], 10.0);
        assert_eq!(aabb[3], 22.0);
        assert!((aabb[4] - aabb[1] - 0.3).abs() < 1e-6);
        assert!((aabb[5] - aabb[2] - 0.3).abs() < 1e-6);

        // Particle group binds `mekanism:laser` to Translucent blend.
        let group = laser_particle_group();
        assert_eq!(group.blend, ParticleBlend::Translucent);
        assert_eq!(group.particles, vec![LASER_PARTICLE_ID]);
    }

    #[test]
    fn laser_beam_emits_two_crossed_rectangular_quads() {
        let beam = LaserBeamParticle::new(Direction::East, 10.0, 0.25, 0);
        let pview = FakeParticleView {
            pos: [15.0, 65.0, 0.0],
        };
        let view = ParticleExtractView::new([10.0, 64.0, 0.0], [0.0, 0.0, 0.0, 1.0], 0.5, 0.0, 0);
        let mut recorder = QuadRecorder::default();
        beam.extract(&pview, &view, &mut recorder);

        assert_eq!(recorder.quads.len(), 2);
        for quad in &recorder.quads {
            assert_eq!(quad.layer, ParticleBlend::Translucent);
            assert_eq!(quad.center, [5.0, 1.0, 0.0]);
            assert_eq!(quad.half_extent, [0.25, 5.0]);
            assert_eq!(quad.color, LASER_BEAM_COLOR);
            assert_eq!(quad.light_coords, PARTICLE_FULL_BRIGHT);
        }
        assert_ne!(recorder.quads[0].rotation, recorder.quads[1].rotation);
    }
}
