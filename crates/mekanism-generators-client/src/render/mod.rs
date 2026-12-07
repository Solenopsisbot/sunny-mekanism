// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The generators' block entity renderers, as extract/submit pairs.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `client/render/RenderBioGenerator` (111 lines) | [`bio`]: the bio fuel's box, sized by the tank's fill and turned with the block |
//! | `client/render/RenderWindGenerator` (117) | [`wind`]: the blade pose, the light above the block and the culling box |
//! | `client/render/RenderIndustrialTurbine` (106) | [`turbine`]: the rotor states and the steam box |
//! | `client/render/RenderTurbineRotor` (104) | [`turbine`]: the two blades a rotor houses, and the speeds it turns them at |
//! | `client/render/item/RenderWindGeneratorItem` (121) | [`wind`]: the item's angle, and its submit as the block plus its blades |
//!
//! Mekanism splits every one in two on 26.3 — `extractRenderState` fills a per-frame state from the
//! tile, `submit` draws it — and the mod API's `block_entity_submit` hook has exactly that shape, so
//! each module here is a state struct with an `extract`/a `submit`.
//!
//! **What draws what.** A fluid box is `BlockEntityDrawContext::fluid_box` (the mod API supplies the
//! fluid's own animated still sprite, tint and light level); a standalone model is
//! [`GeneratorsModelCache::draw_blades`](crate::model::GeneratorsModelCache::draw_blades) under a
//! posed draw context. Two things have no API yet and are recorded in `docs/gaps/port-f1c.md`:
//!
//! - **A chemical's contents box.** The turbine draws its steam with
//!   `RenderResizableCuboid.renderObject` over a chemical's icon sprite; `fluid_box` takes a
//!   `FluidStack` and no chemical, and `quad`'s tint carries no alpha, so [`turbine`] computes the
//!   box, the tint and the light and leaves the geometry to the caller.
//! - **A face mask on a fluid box.** `RenderResizableCuboid.SideRender` picks which faces to draw
//!   (the bio generator draws the tank's top and the side facing away from the block's front);
//!   `FluidBoxOptions` has no face switch, so the mask is carried in the state
//!   ([`bio::BioGeneratorRenderState::faces`]) and every face draws.
//!
//! The fission and fusion renderers are packages F2a's and F2b's.

pub mod bio;
pub mod dispatch;
pub mod fission;
pub mod fusion;
pub mod turbine;
pub mod wind;

pub use bio::BioGeneratorRenderState;
pub use dispatch::{
    GeneratorsMultiblockEntry, GeneratorsRenderRegistry, GeneratorsSubmitOutcome,
    StandaloneRotorEntry,
};
pub use fission::{
    FissionAssemblyGlow, FissionCoolant, FissionCoolantInput, FissionHeatedCoolant,
    FissionHeatedInput, FissionMasterRenderState, FissionSubmitOutcome,
};
pub use fusion::{FusionCoreLayer, FusionMasterRenderState};
pub use turbine::{
    SteamContents, TurbineInterior, TurbineMasterRenderState, TurbineRenderState,
    TurbineRotorColumnEntry, TurbineRotorRenderState, TurbineSubmitOutcome,
};
pub use wind::{BLADE_OFFSET, WindGeneratorRenderState};

/// `MekanismTileEntityRenderer`'s view distance: 64 blocks
/// (`MekanismTileEntityRenderer.shouldRender`, vanilla's default).
///
/// `Hooks::block_entity_view_distance` answers it for a block whose renderer needs more.
pub const VIEW_DISTANCE: f64 = 64.0;

/// The six lowest bits of [`bio::BioGeneratorRenderState::faces`], one per vanilla direction in
/// ordinal order (`SideRender`'s flags).
pub mod faces {
    /// `SideRender.FACE_DOWN`.
    pub const DOWN: u8 = 1;
    /// `SideRender.FACE_UP`.
    pub const UP: u8 = 1 << 1;
    /// `SideRender.FACE_NORTH`.
    pub const NORTH: u8 = 1 << 2;
    /// `SideRender.FACE_SOUTH`.
    pub const SOUTH: u8 = 1 << 3;
    /// `SideRender.FACE_WEST`.
    pub const WEST: u8 = 1 << 4;
    /// `SideRender.FACE_EAST`.
    pub const EAST: u8 = 1 << 5;
    /// `SideRender.ALL_FACES`.
    pub const ALL: u8 = DOWN | UP | NORTH | SOUTH | WEST | EAST;

    /// `SideRender.of(direction)`: the flag for `direction`.
    pub fn of(direction: mod_api::Direction) -> u8 {
        match direction {
            mod_api::Direction::Down => DOWN,
            mod_api::Direction::Up => UP,
            mod_api::Direction::North => NORTH,
            mod_api::Direction::South => SOUTH,
            mod_api::Direction::West => WEST,
            mod_api::Direction::East => EAST,
        }
    }
}
