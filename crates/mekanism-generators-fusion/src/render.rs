// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fusion reactor's renderer (`client/render/RenderFusionReactor`).
//!
//! A burning reactor draws three glowing cores inside it: a red one, a pink one and an orange one,
//! each an energy core model spinning on two axes, each pulsing with the plasma's temperature. The
//! temperature is quantised to 100 000 000 K (`SCALE`) first, so a reactor at 250 000 000 K pulses
//! with a `scaledTemp` of 3.
//!
//! | Core | Colour | Scale | Spin (Y, other axis) | Start (Y, other axis) |
//! |---|---|---|---|---|
//! | 1 | red | `1 + 0.7 · sin(3.14 · t + 135)` | `-6`, `-7` | `0`, `36` |
//! | 2 | pink | `1 + 0.8 · sin(3 · t)` | `4`, `4` | `0`, `36` |
//! | 3 | orange | `1 - 0.9 · sin(4 · t + 90)` | `5`, `-3` | `-35`, `106` |
//!
//! `t` is the scaled temperature, the spin is `animationTime · multiplier + start` where
//! `animationTime` is the level's game time plus the partial tick, and the cores are drawn at the
//! multiblock's origin offset by `(0.5, -1.5, 0.5)`.
//!
//! Nothing here reaches wgpu: what a renderer needs is the state it extracts and the three
//! transforms it submits, which is what this module states. Package E10's
//! `mekanism_render` draws it.

use crate::data::FusionReactorMultiblockData;
use mekanism_api::SupportsColorMap;
use mekanism_api::text::EnumColor;
use mekanism_multiblock::data::MultiblockData;
use mod_api::mth;

/// `RenderFusionReactor.SCALE`: the plasma temperature step the pulse follows.
pub const SCALE: f64 = 100_000_000.0;

/// `RenderFusionReactor`'s translate before the cores: `(0.5, -1.5, 0.5)`.
pub const ORIGIN: [f32; 3] = [0.5, -1.5, 0.5];

/// The axis the cores' second rotation uses (`RenderEnergyCube.coreVec`):
/// `(0, 1/√2, 1/√2)`.
pub const CORE_AXIS: [f32; 3] = [
    0.0,
    std::f32::consts::FRAC_1_SQRT_2,
    std::f32::consts::FRAC_1_SQRT_2,
];

/// One of the three cores.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Core {
    /// The colour the energy core model is tinted (`EnumColor.getPackedColor`).
    pub color: u32,
    /// The core's scale this frame.
    pub scale: f32,
    /// `animationTime`'s multiplier on the Y rotation.
    pub spin_y: f32,
    /// `animationTime`'s multiplier on the other axis' rotation.
    pub spin_axis: f32,
    /// The Y rotation's start, in degrees.
    pub start_y: f32,
    /// The other axis' start, in degrees.
    pub start_axis: f32,
}

/// What one frame of the reactor's renderer keeps (`FusionRenderState`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FusionRenderState {
    /// `Math.round(getLastPlasmaTemp() / SCALE)`.
    pub scaled_temp: i64,
    /// The level's game time plus the partial tick.
    pub animation_time: f32,
}

impl FusionRenderState {
    /// `extractRenderState`: the scaled temperature and the animation time.
    pub fn extract(reactor: &FusionReactorMultiblockData, animation_time: f32) -> Self {
        Self {
            scaled_temp: (reactor.last_plasma_temperature() / SCALE).round() as i64,
            animation_time,
        }
    }

    /// `submit`'s three cores, in reading order.
    ///
    /// The first core's pulse is `sinDegrees(3.14F · scaledTemp + 135)` — Mekanism writes `3.14F`,
    /// not `Math.PI`, so the literal stays and the lint that reads it as a rounded π is silenced.
    #[allow(clippy::approx_constant)]
    pub fn cores(self) -> [Core; 3] {
        let t = self.scaled_temp as f32;
        [
            Core {
                color: EnumColor::Red.packed_color(),
                scale: 1.0 + 0.7 * sin_degrees(3.14 * t + 135.0),
                spin_y: -6.0,
                spin_axis: -7.0,
                start_y: 0.0,
                start_axis: 36.0,
            },
            Core {
                color: EnumColor::Pink.packed_color(),
                scale: 1.0 + 0.8 * sin_degrees(3.0 * t),
                spin_y: 4.0,
                spin_axis: 4.0,
                start_y: 0.0,
                start_axis: 36.0,
            },
            Core {
                color: EnumColor::Orange.packed_color(),
                scale: 1.0 - 0.9 * sin_degrees(4.0 * t + 90.0),
                spin_y: 5.0,
                spin_axis: -3.0,
                start_y: -35.0,
                start_axis: 106.0,
            },
        ]
    }
}

/// One core's two rotations this frame, in degrees: `(y, other axis)`.
pub fn rotations(core: &Core, animation_time: f32) -> (f32, f32) {
    (
        animation_time * core.spin_y + core.start_y,
        animation_time * core.spin_axis + core.start_axis,
    )
}

/// `sinDegrees(degrees)`: `Mth.sin((degrees % 360) · DEG_TO_RAD)`, as Java's `float` arithmetic.
pub fn sin_degrees(degrees: f32) -> f32 {
    mth::sin(f64::from((degrees % 360.0) * mth::DEG_TO_RAD))
}

/// `shouldRender`: only a formed reactor that is burning has a core to draw.
pub fn should_render(reactor: &FusionReactorMultiblockData) -> bool {
    reactor.base().is_formed() && reactor.is_burning()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::FusionReactorMultiblockData;
    use mekanism_multiblock::data::MultiblockData;
    use mod_api::testing::FakeHost;
    use std::sync::Arc;

    fn reactor() -> FusionReactorMultiblockData {
        FusionReactorMultiblockData::new(
            std::sync::Arc::new(mekanism_generators::GeneratorsConfig::default()),
            crate::math::DEFAULT_TEMPERATURE,
            Arc::new(|_, _| true),
            crate::data::no_attributes(),
        )
    }

    #[test]
    fn the_scaled_temperature_is_the_plasma_in_hundred_millions() {
        // `extractRenderState` reads `getLastPlasmaTemp()`, the temperature the last tick ended
        // at, so each value is set and then published by `updateTemperatures`.
        let mut reactor = reactor();
        let mut host = FakeHost::new();
        let mut extract = |reactor: &mut FusionReactorMultiblockData, temperature: f64| {
            reactor.set_plasma_temperature(temperature);
            reactor.update_temperatures(&mut host);
            FusionRenderState::extract(reactor, 0.0)
        };
        // `Math.round(2.5e8 / 1e8)` = 3: Java's `Math.round` rounds half up.
        assert_eq!(extract(&mut reactor, 2.5e8).scaled_temp, 3);
        assert_eq!(extract(&mut reactor, 1.4e8).scaled_temp, 1);
        assert_eq!(extract(&mut reactor, 0.0).scaled_temp, 0);
        // The animation time is the level's game time plus the partial tick.
        let state = extract(&mut reactor, 0.0);
        assert_eq!(
            FusionRenderState {
                animation_time: 7.5,
                ..state
            }
            .animation_time,
            7.5
        );
        assert_eq!(
            FusionRenderState::extract(&reactor, 7.5).animation_time,
            7.5
        );
    }

    #[test]
    fn the_three_cores_are_red_pink_and_orange() {
        let state = FusionRenderState {
            scaled_temp: 0,
            animation_time: 0.0,
        };
        let cores = state.cores();
        assert_eq!(cores[0].color, EnumColor::Red.packed_color());
        assert_eq!(cores[1].color, EnumColor::Pink.packed_color());
        assert_eq!(cores[2].color, EnumColor::Orange.packed_color());
        // At a scaled temperature of 0: sin(135°), sin(0°), sin(90°).
        assert!((cores[0].scale - (1.0 + 0.7 * sin_degrees(135.0))).abs() < 1.0e-6);
        assert!((cores[1].scale - 1.0).abs() < 1.0e-6);
        assert!((cores[2].scale - (1.0 - 0.9)).abs() < 1.0e-6);
        // The spin multipliers and starts are Mekanism's.
        assert_eq!(
            rotations(&cores[2], 1.0),
            (1.0 * 5.0 - 35.0, 1.0 * -3.0 + 106.0)
        );
        assert_eq!(ORIGIN, [0.5, -1.5, 0.5]);
        assert_eq!(CORE_AXIS[1], std::f32::consts::FRAC_1_SQRT_2);
    }

    #[test]
    fn a_reactor_only_draws_while_it_burns() {
        let mut reactor = reactor();
        assert!(!should_render(&reactor));
        reactor.base_mut().set_formed_force(true);
        assert!(!should_render(&reactor));
        reactor.set_burning(true);
        assert!(should_render(&reactor));
    }
}
