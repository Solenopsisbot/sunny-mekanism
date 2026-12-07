// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The block entity renderers (`client/render/tileentity`): the ones that draw a model in a pose.
//!
//! Each renderer is a pair, as Mekanism's are: a `*RenderState` struct and an `extract` function
//! that fills it from the tile's data once a frame, then a `submit` that draws it through
//! [`BlockEntityDrawContext`](mod_api::BlockEntityDrawContext). Nothing here allocates, and nothing
//! draws outside `submit`.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `RenderEnergyCube` | [`energy_cube`] |
//! | `RenderIndustrialAlarm` | [`alarm`] |
//! | `RenderSeismicVibrator` | [`vibrator`] |
//! | `RenderPigmentMixer` | [`pigment_mixer`] |
//! | `RenderFluidTank`, `RenderDynamicTank` | [`tank`] |
//! | `RenderThermoelectricBoiler` | [`boiler`] |
//! | `RenderThermalEvaporationPlant` | [`evaporation`] |
//! | `RenderSPS`, `SPSOrbitEffect`, `BillboardingEffectFeatureRenderer` | [`sps`] |
//! | `RenderBin` | [`bin`] |
//! | `MekanismTileEntityRenderer`'s frame clock and view distance | [`pose`] |
//!
//! Note: Induction Matrix has no block entity renderer in Mekanism Java (`ClientRegistration.java:289-319`);
//! its appearance comes solely from block models.

pub mod alarm;
pub mod bin;
pub mod boiler;
pub mod energy_cube;
pub mod evaporation;
pub mod pigment_mixer;
pub mod pose;
pub mod sps;
pub mod tank;
pub mod vibrator;
