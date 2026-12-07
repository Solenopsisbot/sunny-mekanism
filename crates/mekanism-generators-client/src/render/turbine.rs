// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The industrial turbine's rotors and steam (`RenderIndustrialTurbine`, 106 Java lines) and one
//! rotor's two blades (`RenderTurbineRotor`, 104).
//!
//! A rotor is a shaft below the turbine's rotational complex that houses one or two blades; the
//! turbine turns them all from its own tick so that every rotor on a multiblock shares one flow
//! ratio, and draws them itself so the whole structure has one light level. That is why
//! `RenderTurbineRotor.shouldRender` refuses a rotor inside a multiblock: the turbine draws it.
//!
//! | Java | Here |
//! |---|---|
//! | `RenderTurbineRotor.BASE_SPEED` (512) | [`BASE_SPEED`] |
//! | `extractRenderState`'s two blade states | [`TurbineRotorRenderState::extract`] |
//! | `submit`'s two poses | [`submit_rotor`] |
//! | `getRenderBoundingBox` | [`rotor_bounding_box`] |
//! | `RenderIndustrialTurbine`'s rotation advance | [`advance_rotor`] |
//! | its steam box | [`TurbineRenderState::extract`] and [`steam_bounds`] |
//!
//! **The steam's box is computed here, not drawn.** Mekanism draws it with a chemical's icon
//! sprite; the mod API's `fluid_box` takes a `FluidStack` and `quad`'s tint has no alpha, so the
//! geometry waits on a chemical contents box (`docs/gaps/port-f1c.md`). The state carries the
//! numbers the draw needs.

use mod_api::BlockEntityDrawContext;

use crate::model::{TurbineAnim, TurbineBladeRenderState};
use mekanism_render::data::ALL_FACES;
use mekanism_render::multiblock::{
    CuboidSubmitOutcome, FaceDisplay, MultiblockRenderMeta, cuboid_quads, face_display,
    submit_cuboid_checked,
};
use mekanism_render::stage;

/// `RenderTurbineRotor.shouldRender` (`:83-86`): a standalone rotor only renders when it houses at
/// least one blade AND does not belong to a formed turbine multiblock (whose master renders the
/// whole rotor column under the multiblock's light level).
pub const fn should_render_standalone_rotor(
    housed_blades: i32,
    multiblock_uuid: Option<u128>,
) -> bool {
    housed_blades > 0 && multiblock_uuid.is_none()
}

/// `RenderTurbineRotor.BASE_SPEED`: the degrees a tick a fully flowing turbine's rotors turn at.
pub const BASE_SPEED: f32 = 512.0;

/// How far a rotor's blades have turned (`TileEntityTurbineRotor.rotationLower`/`rotationUpper`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TurbineRotorSpeeds {
    /// The lower blade's angle, in degrees.
    pub lower: f32,
    /// The upper blade's angle, in degrees.
    pub upper: f32,
}

/// One frame of a rotor (`TurbineRotorRenderState`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TurbineRotorRenderState {
    /// How many blades the rotor houses: 0, 1 or 2 (`rotor.getHousedBlades()`).
    pub housed_blades: i32,
    /// The lower blade.
    pub lower: TurbineBladeRenderState,
    /// The upper blade.
    pub upper: TurbineBladeRenderState,
}

impl TurbineRotorRenderState {
    /// Reads one frame (`extractRenderState`): the rotor's position in the turbine, its two angles
    /// and how many blades it houses.
    pub fn extract(position: i32, speeds: TurbineRotorSpeeds, housed_blades: i32) -> Self {
        if housed_blades == 0 {
            return Self {
                housed_blades,
                ..Self::default()
            };
        }
        let base_index = position * 2;
        Self {
            housed_blades,
            lower: TurbineBladeRenderState {
                rotation: speeds.lower,
                index: base_index,
            },
            upper: TurbineBladeRenderState {
                rotation: speeds.upper,
                index: base_index + 1,
            },
        }
    }
}

/// The angle advance `RenderIndustrialTurbine` gives one rotor on a tick: the turbine's flow ratio
/// times [`BASE_SPEED`], shared out by the blade's index, both wrapped to a turn.
///
/// `rotor.rotationLower += rotateSpeed / (baseIndex + 1)`;
/// `rotor.rotationUpper += rotateSpeed / (baseIndex + 2)`; each `% 360`.
pub fn advance_rotor(
    speeds: TurbineRotorSpeeds,
    position: i32,
    client_flow_ratio: f32,
) -> TurbineRotorSpeeds {
    let base_index = position * 2;
    let rotate_speed = client_flow_ratio * BASE_SPEED;
    TurbineRotorSpeeds {
        lower: (speeds.lower + rotate_speed / (base_index + 1) as f32) % 360.0,
        upper: (speeds.upper + rotate_speed / (base_index + 2) as f32) % 360.0,
    }
}

/// Draws one rotor's blades (`RenderTurbineRotor.submit`): the lower blade a block down and the
/// upper half a block down, each turned about y by its angle.
///
/// The caller resets the model's poses first, then [`TurbineAnim`] poses the blades for each index.
pub fn submit_rotor(
    state: &TurbineRotorRenderState,
    draw: &mut dyn BlockEntityDrawContext,
    model: &mut mod_api::ModelPart,
) {
    if state.housed_blades == 0 {
        return;
    }
    draw_blade(state.lower, -1.0, draw, model);
    if state.housed_blades == 2 {
        draw_blade(state.upper, -0.5, draw, model);
    }
}

fn draw_blade(
    blade: TurbineBladeRenderState,
    y: f32,
    draw: &mut dyn BlockEntityDrawContext,
    model: &mut mod_api::ModelPart,
) {
    draw.push();
    draw.translate([0.5, y, 0.5]);
    draw.rotate_about([0.0, 1.0, 0.0], blade.rotation, [0.0, 0.0, 0.0]);
    model.reset_all_poses();
    TurbineAnim::of(blade.index).apply(model);
    // An unavailable model is a no-op in this draw pass.
    draw.model_part(model, crate::model::TURBINE_TEXTURE, 0xFFFF_FFFF);
    draw.pop();
}

/// `getRenderBoundingBox`: the blades reach `radius` blocks out, or the block itself while the
/// rotor houses none (Java answers the renderer's own box, which is the block plus a block of
/// margin: `[-1, -1, -1]` to `[2, 2, 2]`).
pub fn rotor_bounding_box(radius: i32, blades: i32) -> [f32; 6] {
    if blades == 0 || radius < 0 {
        return [-1.0, -1.0, -1.0, 2.0, 2.0, 2.0];
    }
    let r = radius as f32;
    [-r, 0.0, -r, r + 1.0, 1.0, r + 1.0]
}

/// The turbine's contents box: `RenderResizableCuboid.renderObject(..., 0.01F, 0.01F, 0.01F,
/// state.length - 0.02F, state.steamMaxY, state.width - 0.02F, ...)`.
pub fn steam_bounds(length: i32, width: i32, steam_max_y: f32) -> [f32; 6] {
    [
        0.01,
        0.01,
        0.01,
        length as f32 - 0.02,
        steam_max_y,
        width as f32 - 0.02,
    ]
}

/// One frame of the turbine's steam (`TurbineRenderState`'s steam half).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurbineSteamState {
    /// The steam's height, in blocks (`ModelRenderer.getMaxY`).
    pub max_y: f32,
    /// The steam's straight-alpha ARGB tint at its scale.
    pub colour: u32,
    /// The light it draws at: the multiblock's light raised to the chemical's emission.
    pub light: u32,
    /// The interior's length and width, which the box spans.
    pub length: i32,
    /// The interior's width.
    pub width: i32,
}

/// The turbine's interior, which the steam box spans: `state.length` and `state.width`, and the
/// volume below the rotational complex that gives the cavity its height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurbineInterior {
    /// `multiblock.lowerVolume`.
    pub lower_volume: i32,
    /// `state.length`: the interior's length along x.
    pub length: i32,
    /// `state.width`: the interior's width along z.
    pub width: i32,
}

impl TurbineInterior {
    /// `lowerVolume / ((length + 2) * (width + 2))`: the blocks of steam cavity, whose stage is what
    /// `ModelRenderer.getMaxY` scales by.
    pub fn height(&self) -> i32 {
        let interior = ((self.length + 2) * (self.width + 2)).max(1);
        self.lower_volume / interior
    }
}

/// The turbine's steam as the world sees it: how full it is, what it looks like and the light it
/// draws under.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SteamContents {
    /// `multiblock.prevSteamScale`: how full the tank is, 0 to 1.
    pub scale: f32,
    /// Whether the chemical is a gas, which fills the cavity whatever the scale.
    pub gaseous: bool,
    /// The chemical's packed ARGB.
    pub tint: u32,
    /// The chemical's light level.
    pub light: u8,
    /// The light of the block the steam is drawn from (the multiblock's own; the caller samples it).
    pub block_light: u32,
}

impl TurbineSteamState {
    /// Reads one frame (`extractRenderState`'s steam half): the interior it spans and the steam it
    /// holds.
    pub fn extract(interior: TurbineInterior, steam: SteamContents) -> Self {
        Self {
            max_y: stage::max_y(interior.height(), f64::from(steam.scale), steam.gaseous),
            colour: mekanism_render::colour::chemical_tint(steam.gaseous, steam.scale, steam.tint),
            light: mekanism_render::colour::light_with_emission(steam.block_light, steam.light),
            length: interior.length,
            width: interior.width,
        }
    }

    /// The boxes the steam fills, in blocks from the turbine's lower north-west corner.
    pub fn bounds(&self) -> [f32; 6] {
        steam_bounds(self.length, self.width, self.max_y)
    }

    /// Checked cuboid submission (`GAP(B11, #5110)` defers translucent gaseous steam rather than
    /// faking it with an opaque box).
    pub fn submit_checked(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        sprite: &str,
        render_origin: [i32; 3],
        cam_pos: Option<[f64; 3]>,
    ) -> CuboidSubmitOutcome {
        let display = cam_pos.map_or(FaceDisplay::Front, |cam| {
            face_display(cam, render_origin, self.length, self.width, self.max_y)
        });
        let quads = cuboid_quads(
            ALL_FACES,
            self.bounds(),
            display,
            cam_pos,
            Some([
                f64::from(render_origin[0]),
                f64::from(render_origin[1]),
                f64::from(render_origin[2]),
            ]),
            self.colour,
            self.light,
            |_| Some(sprite.to_owned()),
        );
        submit_cuboid_checked(draw, quads, self.colour, self.light)
    }
}

/// One frame of the whole turbine (`TurbineRenderState`): its rotors and its steam.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurbineRenderState {
    /// The rotors the turbine draws, from its rotational complex downwards.
    pub rotors: Vec<TurbineRotorRenderState>,
    /// The steam, when the turbine holds any.
    pub steam: Option<TurbineSteamState>,
}

impl TurbineRenderState {
    /// Draws every rotor (`submit`'s first half), each translated by its own `offsets` entry — the
    /// rotor's block position minus the casing's, which is what Java computes from the two
    /// `blockPos`es.
    pub fn submit_rotors(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        offsets: &[[i32; 3]],
        model: &mut mod_api::ModelPart,
    ) {
        for (rotor, offset) in self.rotors.iter().zip(offsets.iter()) {
            draw.push();
            draw.translate([offset[0] as f32, offset[1] as f32, offset[2] as f32]);
            submit_rotor(rotor, draw, model);
            draw.pop();
        }
    }
}

/// One rotor entry in a formed turbine's column (`RenderIndustrialTurbine.java:48-70`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurbineRotorColumnEntry {
    /// Rotor block position relative to the turbine master casing (`rotorPos - masterPos`).
    pub offset: [i32; 3],
    /// Extracted rotor blade state (`housed_blades` 0, 1 or 2).
    pub state: TurbineRotorRenderState,
}

/// Result of submitting a formed [`TurbineMasterRenderState`].
#[derive(Clone, Debug, PartialEq)]
pub struct TurbineSubmitOutcome {
    /// Total blade `model_part` calls submitted (`0`, `1`, or `2` per rotor shaft).
    pub blades_submitted: usize,
    /// Steam cuboid outcome (`None` when turbine has no steam or zero lower height).
    pub steam: Option<CuboidSubmitOutcome>,
}

/// Master-only formed Industrial Turbine render state (`RenderIndustrialTurbine.java:39-98`).
#[derive(Clone, Debug, PartialEq)]
pub struct TurbineMasterRenderState {
    pub meta: MultiblockRenderMeta,
    pub light: u32,
    pub rotors: Vec<TurbineRotorColumnEntry>,
    pub steam: Option<(TurbineSteamState, String)>,
}

impl TurbineMasterRenderState {
    /// Extracts a formed turbine's rotors and steam from the sole master casing.
    /// Returns `None` for non-master casings or unformed structures.
    #[allow(clippy::too_many_arguments)]
    pub fn extract(
        meta: MultiblockRenderMeta,
        lower_volume: i32,
        base_light: u32,
        rotors: &[([i32; 3], i32, TurbineRotorSpeeds, i32)],
        steam: Option<(SteamContents, &str)>,
    ) -> Option<Self> {
        if !meta.should_render() {
            return None;
        }
        let [length, width, _] = meta.interior_dims()?;
        let interior = TurbineInterior {
            lower_volume,
            length,
            width,
        };
        let mut column = Vec::new();
        for &(rotor_pos, position, speeds, housed_blades) in rotors {
            if housed_blades > 0 {
                column.push(TurbineRotorColumnEntry {
                    offset: [
                        rotor_pos[0] - meta.block_pos[0],
                        rotor_pos[1] - meta.block_pos[1],
                        rotor_pos[2] - meta.block_pos[2],
                    ],
                    state: TurbineRotorRenderState::extract(position, speeds, housed_blades),
                });
            }
        }
        let steam_state = steam.and_then(|(contents, sprite)| {
            if interior.height() > 0 && contents.scale > 0.0 {
                let mut s = contents;
                s.block_light = base_light;
                Some((TurbineSteamState::extract(interior, s), sprite.to_owned()))
            } else {
                None
            }
        });
        Some(Self {
            meta,
            light: base_light,
            rotors: column,
            steam: steam_state,
        })
    }

    /// Submits the turbine's rotor column and steam from the sole master (`RenderIndustrialTurbine.submit`).
    pub fn submit(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        model: &mut mod_api::ModelPart,
        cam_pos: Option<[f64; 3]>,
    ) -> Option<TurbineSubmitOutcome> {
        if !self.meta.should_render() {
            return None;
        }
        draw.set_light(self.light);
        let mut blades_submitted = 0;
        for entry in &self.rotors {
            draw.push();
            draw.translate([
                entry.offset[0] as f32,
                entry.offset[1] as f32,
                entry.offset[2] as f32,
            ]);
            submit_rotor(&entry.state, draw, model);
            blades_submitted += entry.state.housed_blades.clamp(0, 2) as usize;
            draw.pop();
        }
        let steam = if let (Some((steam_state, sprite)), Some(offset), Some(render_origin)) = (
            &self.steam,
            self.meta.render_offset(),
            self.meta.render_origin(),
        ) {
            draw.push();
            draw.translate(offset);
            let outcome = steam_state.submit_checked(draw, sprite, render_origin, cam_pos);
            draw.pop();
            Some(outcome)
        } else {
            None
        };
        Some(TurbineSubmitOutcome {
            blades_submitted,
            steam,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::dispatch::test_draw::RecordingDraw;

    #[test]
    fn turbine_rotor_differs_cleanly_at_zero_one_and_two_blades() {
        let mut model = crate::model::create_layer_definition().bake_root();
        let speeds = TurbineRotorSpeeds {
            lower: 30.0,
            upper: 75.0,
        };

        let zero = TurbineRotorRenderState::extract(0, speeds, 0);
        let one = TurbineRotorRenderState::extract(0, speeds, 1);
        let two = TurbineRotorRenderState::extract(0, speeds, 2);

        let mut draw0 = RecordingDraw::new();
        submit_rotor(&zero, &mut draw0, &mut model);
        assert_eq!(draw0.model_parts, 0);

        let mut draw1 = RecordingDraw::new();
        submit_rotor(&one, &mut draw1, &mut model);
        assert_eq!(draw1.model_parts, 1);

        let mut draw2 = RecordingDraw::new();
        submit_rotor(&two, &mut draw2, &mut model);
        assert_eq!(draw2.model_parts, 2);

        // Bounding boxes also differ cleanly between 0 and 2 blades.
        assert_ne!(rotor_bounding_box(2, 0), rotor_bounding_box(2, 2));
        // Standalone rotor draws only when unformed (no multiblock UUID).
        assert!(!should_render_standalone_rotor(0, None));
        assert!(should_render_standalone_rotor(2, None));
        assert!(!should_render_standalone_rotor(2, Some(0x1234)));
    }

    #[test]
    fn turbine_master_draws_rotors_and_defers_translucent_steam_from_one_master() {
        let meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [0, 0, 0],
            min_pos: [0, 0, 0],
            max_pos: [4, 6, 4],
            render_location: Some([0, 1, 0]),
            inventory_id: Some(0x70B1),
        };
        let non_master = MultiblockRenderMeta {
            is_master: false,
            ..meta
        };
        let rotors = [
            (
                [2, 1, 2],
                0,
                TurbineRotorSpeeds {
                    lower: 10.0,
                    upper: 20.0,
                },
                2,
            ),
            (
                [2, 2, 2],
                1,
                TurbineRotorSpeeds {
                    lower: 5.0,
                    upper: 0.0,
                },
                0,
            ),
        ];
        let steam_in = SteamContents {
            scale: 0.3,
            gaseous: true,
            tint: 0x00FF_FFFF,
            light: 0,
            block_light: 0x00F0,
        };
        assert!(
            TurbineMasterRenderState::extract(
                non_master,
                75,
                0x00F0,
                &rotors,
                Some((steam_in, "mekanism:liquid/liquid")),
            )
            .is_none()
        );

        let master = TurbineMasterRenderState::extract(
            meta,
            75,
            0x00F0,
            &rotors,
            Some((steam_in, "mekanism:liquid/liquid")),
        )
        .expect("master extracts");
        // Only the rotor with 2 blades is queued; the 0-blade shaft is skipped.
        assert_eq!(master.rotors.len(), 1);

        let mut draw = RecordingDraw::new();
        let mut model = crate::model::create_layer_definition().bake_root();
        let outcome = master.submit(&mut draw, &mut model, None).expect("submits");
        assert_eq!(outcome.blades_submitted, 2);
        assert_eq!(draw.model_parts, 2);
        // Translucent gaseous steam defers under GAP(B11, #5110) without faking an opaque box.
        assert!(matches!(
            outcome.steam,
            Some(CuboidSubmitOutcome::DeferredTranslucentAlpha { .. })
        ));
    }
}
