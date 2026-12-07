// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's client rendering: the block entity renderers (`client/render/tileentity`), the
//! transmitter contents renderers (`client/render/transmitter`) and the model caches
//! (`client/model`).
//!
//! # How this package relates to E6
//!
//! Package E6 (`mekanism-transmitter-blocks`) owns what a transmitter *is*: its six connection
//! types, its shape table ([`mekanism_transmitter_blocks::shape::shape_for`]), its tier numbers and
//! its saved state. This package owns what it *looks like*: which of its boxes are filled with a
//! fluid, a chemical, energy or heat, in what colour, and how the block entity renderers pose and
//! draw their models.
//!
//! # The shape of the port
//!
//! Mekanism's renderers are split in two on 26.3: `extractRenderState` fills a per-frame render
//! state from the tile, and `submit` draws it. That split matches the mod API exactly, so this
//! package keeps it:
//!
//! * a `*RenderState` struct per renderer, filled by an `extract` function from values the caller
//!   reads (the tile's data, the network's fill), with no drawing and no allocation;
//! * a `submit` function taking `&mut dyn BlockEntityDrawContext`, which is the only way anything
//!   here draws ([`mod_api::BlockEntityDrawContext`]).
//!
//! Rendering runs once per frame for every visible block entity, so the state structs are plain
//! data, the geometry tables are built once per process ([`contents`]) and `extract` never
//! allocates.
//!
//! # What draws what
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TransmitterContentsManager` (an OBJ with named parts) | [`contents`]: the union of E6's shape boxes with the faces between them culled, cached per shape key |
//! | `RenderMechanicalPipe` | [`transmitter::pipe`] |
//! | `RenderUniversalCable`, `RenderPressurizedTube`, `RenderThermodynamicConductor` | [`transmitter::tinted`] |
//! | `RenderLogisticalTransporter` | [`transmitter::transporter`] |
//! | `RenderEnergyCube` | [`ber::energy_cube`] |
//! | `RenderFluidTank`, `RenderDynamicTank` | [`ber::tank`] |
//! | `RenderBin` | [`ber::bin`] |
//! | `MekanismRenderer` colour and texture picking | [`colour`] |
//! | `ModelRenderer` fill stages and heights | [`stage`] |
//! | `BaseModelCache`, `MekanismModelCache` | [`models`] |
//!
//! # Colour and light
//!
//! Every tint is a straight-alpha `0xAARRGGBB` multiplier, as
//! [`BlockEntityDrawContext::model`](mod_api::BlockEntityDrawContext::model) takes it. Light is the
//! block entity's own, raised by a fluid's or a chemical's light level the way Mekanism's
//! `lightCoordsWithEmission` raises it, and full bright where Mekanism draws an unlit icon
//! (`LightCoordsUtil.FULL_BRIGHT` on the energy cube's core and the cable's contents).
//!
//! # The rest of the client's rendering (E11)
//!
//! Mekanism's other client renderers, which are not block entities' and draw through the mod API's
//! other surfaces:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MekaSuitArmor` (which pieces each armour slot draws, and where) | [`armor`] |
//! | `ChestArmor`, `FreeRunnerArmor`, `MekanismArmorLayer` | [`armor::draw_chest_item`], [`armor::draw_free_runner`], [`armor::ARMOUR_LAYER_ORDER`] |
//! | `GenericBarDecorator`, `MekaSuitBarDecorator`, `TransmitterTypeDecorator`, `RenderEnergyCubeItem` | [`item`] |
//! | `ScrollIncrementer`, `ColorAtlas`, the bolt clock | [`lib_render`] |
//! | `Outlines`, `MekanismOutlineRenderer`, `ProxyOutlineRenderer` | [`outline`] |
//! | `MekanismHUD`, `HUDRenderer`, `MekanismStatusOverlay`, `RadiationOverlay`, `MekaSuitEnergyLevel` | [`hud`] |
//! | `RenderFlame`, `FlameModel`, `RenderRobit` | [`entity`] |
//! | `ValveRenderData`, `RenderResizableCuboid.SideRender` | [`data`] |
//! | `MultiblockContentsRenderState` | [`multiblock`] |
//! | `RenderPropertiesProvider` (hit and break particles) | [`properties`] |
//! | `IFancyFontRenderer` (alignment and scrolling) | [`fancy_font`] |
//!
//! `crates/mekanism-render/PORTING.md` holds both packages' ledgers and
//! `docs/gaps/port-e11.md` what the API cannot yet express.

pub mod armor;
pub mod ber;
pub mod colour;
pub mod contents;
pub mod data;
pub mod entity;
pub mod fancy_font;
pub mod hud;
pub mod item;
pub mod lib_render;
pub mod models;
pub mod multiblock;
pub mod outline;
pub mod properties;
pub mod stage;
pub mod transmitter;

/// Vanilla's six `Direction`s in ordinal order (`EnumUtils.DIRECTIONS`): down, up, north, south,
/// west, east. Every side-indexed array in this package is in this order.
pub use mekanism_transmitter_blocks::shape::SIDES;
