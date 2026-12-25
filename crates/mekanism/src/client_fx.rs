// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Client FX, stage-correct world geometry, laser particle registration, fog modifiers, and core
//! multiblock / transmitter block-entity render dispatch (`RenderTickHandler`, `RenderSPS`,
//! `RenderDynamicTank`, `RenderThermoelectricBoiler`, `RenderThermalEvaporationPlant`, and the
//! five transmitter renderers).
//!
//! # Operating boundaries (`GAP(B11)`)
//! - **Per-fluid fog (`#5433`)**: Sunrise's `FogType` only covers `{Atmospheric, Water, Lava, PowderSnow}`
//!   with no custom fluid fog variant or submerged screen overlay; [`compute_fog_color`] and
//!   [`render_fog`] never fake Mekanism fluid fog onto `FogType::Water`.
//! - **Chemical volume alpha (`#5110`)**, **fluid box face masks (`#7785`)**, **transparent face
//!   coverage (`#1106`/`#935`)**, and **particle-group custom geometry / underwater phase (`#7791`)**
//!   are surfaced via checked outcomes without opaque/generic-item fallbacks.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, OnceLock};

use mekanism_client::particle::portal_bursts;
use mekanism_config::MekanismConfig;
use mekanism_network::{
    codec::LightningPreset,
    to_client::misc::{self, ClientSink, HitBlockEffect, LightningRender, PortalFx},
};
use mekanism_render::ber::boiler::{BoilerRenderState, BoilerSubmitOutcome};
use mekanism_render::ber::evaporation::{EvaporationRenderState, EvaporationSubmitOutcome};
use mekanism_render::ber::sps::{SpsRenderState, SpsRendererStore, SpsSubmitOutcome};
use mekanism_render::ber::tank::{DynamicTankMasterState, DynamicTankSubmitOutcome};
use mekanism_render::lib_render::bolt::{BoltRenderer, Preset};
use mekanism_render::lib_render::effect::Timestamp;
use mekanism_render::lib_render::particle::{
    LaserParticleData, register_laser_particle_group, register_laser_particle_provider,
    register_laser_particle_type,
};
use mekanism_render::lib_render::wireframe::{ConfiguratorOverlay, PreparedOutlineLines};
use mekanism_render::multiblock::{ClientMultiblockRenderStore, MultiblockRenderMeta};
use mekanism_render::transmitter::{
    self, ENERGY_ICON_SPRITE, HEAT_ICON_SPRITE, PipeRenderState, PipeSubmitOutcome, Tinted,
    TintedSubmitOutcome, TransporterRenderState, should_render_transmitter,
};
use mod_api::client::fog::{FogData, FogType};
use mod_api::{
    BlockEntityDrawContext, BlockEntityRef, BlockState, ClientHost, DrawError, FluidStack,
    LevelRef, ModelRef, OitStage, ParticleKey, ParticleProviders, ParticleType,
    PrepareRenderBuffersContext, PreparedWorldDraw, PreparedWorldDrawError,
    RegisterParticleGroupsEvent, Registrar, RenderLevelStage, RenderLevelStageContext, StagePass,
    WorldDrawContext, WorldQuad, WorldRenderView,
};

// ---------------------------------------------------------------------------------------------
// Block IDs routed through the core BER hub
// ---------------------------------------------------------------------------------------------

pub const DYNAMIC_TANK_ID: &str = "mekanism:dynamic_tank";
pub const DYNAMIC_VALVE_ID: &str = "mekanism:dynamic_valve";
pub const BOILER_CASING_ID: &str = "mekanism:boiler_casing";
pub const BOILER_VALVE_ID: &str = "mekanism:boiler_valve";
pub const EVAPORATION_CONTROLLER_ID: &str = "mekanism:thermal_evaporation_controller";
pub const SPS_CASING_ID: &str = "mekanism:sps_casing";
pub const SPS_PORT_ID: &str = "mekanism:sps_port";

// ---------------------------------------------------------------------------------------------
// Global client FX & render stores
// ---------------------------------------------------------------------------------------------

static BOLTS: LazyLock<Mutex<BoltRenderer>> = LazyLock::new(Default::default);
static SINK: OnceLock<Effects> = OnceLock::new();
static LASER_PARTICLE: OnceLock<ParticleType<LaserParticleData>> = OnceLock::new();
static STAGE_FX: LazyLock<Mutex<StageFxState>> = LazyLock::new(Default::default);
static CORE_RENDER: LazyLock<Mutex<CoreRenderRegistry>> = LazyLock::new(Default::default);
static VISION_FOG: LazyLock<Mutex<VisionFogState>> = LazyLock::new(Default::default);

#[derive(Default)]
struct StageFxState {
    pending_sps_bolts: Vec<WorldQuad>,
    pending_outlines: Vec<PreparedOutlineLines>,
    pending_overlays: Vec<(ConfiguratorOverlay, bool)>,
    prepared_batches: Vec<(RenderLevelStage, PreparedWorldDraw)>,
    active_highlight_cancel: HashMap<[i32; 3], bool>,
}

/// Client-side fog override state driven by MekaSuit Vision Enhancement / scuba sensors.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VisionFogState {
    /// Whether the local player's MekaSuit helmet has an active Vision Enhancement unit.
    pub vision_enhancement_active: bool,
    /// Optional render-distance fog push multiplier when underwater/in-lava with Vision Enhancement.
    pub clear_distance_scale: f32,
}

struct Effects {
    previous: &'static dyn ClientSink,
    portal: ParticleKey,
    complete: fn(i32, bool) -> bool,
}

/// Install after the ordinary client sink. The key comes from common registration and
/// the completion function removes a matching request from the viewer's own store.
pub fn install(portal: ParticleKey, complete: fn(i32, bool) -> bool) -> bool {
    let Some(previous) = misc::client_sink() else {
        return false;
    };
    let effects = SINK.get_or_init(|| Effects {
        previous,
        portal,
        complete,
    });
    misc::install_client_sink(effects);
    true
}

impl ClientSink for Effects {
    fn hit_block(&self, host: &mut dyn ClientHost, value: &HitBlockEffect) -> bool {
        self.previous.hit_block(host, value)
    }
    fn portal_fx(&self, host: &mut dyn ClientHost, value: &PortalFx) -> bool {
        portal_bursts(host, self.portal, value)
    }
    fn lightning(&self, host: &mut dyn ClientHost, value: &LightningRender) -> bool {
        let config = MekanismConfig::client();
        let (preset, enabled) = match value.preset {
            LightningPreset::MagneticAttraction => (
                Preset::MagneticAttraction,
                config.render_magnetic_attraction_particles.get(),
            ),
            LightningPreset::ToolAoe => (Preset::ToolAoe, config.render_tool_aoe_particles.get()),
        };
        let Some(ticks) = host
            .local_player()
            .and_then(|p| p.level(host))
            .and_then(|level| level.game_time(host))
        else {
            return false;
        };
        let now = Timestamp::new(ticks, host.camera().map_or(0.0, |c| c.partial_tick));
        BOLTS.lock().unwrap_or_else(|e| e.into_inner()).update(
            value.renderer,
            preset,
            [value.start, value.end],
            value.segments,
            now,
            enabled,
        )
    }
    fn complete_transfer(&self, id: i32, successful: bool) -> bool {
        (self.complete)(id, successful)
    }
}

// ---------------------------------------------------------------------------------------------
// Stage-correct world FX pipeline (`prepare_render_buffers` + `render_level_stage`)
// ---------------------------------------------------------------------------------------------

/// Target stage for translucent Mekanism FX (`RenderPhaseKeys.TRANSLUCENT_CUSTOM_GEOMETRY`):
/// `OitTranslucent(Accumulate)` when vanilla improved transparency is active, else
/// `AfterTranslucentFeatures`.
pub const fn fx_translucent_stage(improved_transparency: bool) -> RenderLevelStage {
    if improved_transparency {
        RenderLevelStage::OitTranslucent(OitStage::Accumulate)
    } else {
        RenderLevelStage::AfterTranslucentFeatures
    }
}

/// Queues world-space SPS bolt quads collected during `block_entity_submit` for the frame's
/// translucent FX stage.
pub fn queue_sps_bolts(quads: Vec<WorldQuad>) {
    if quads.is_empty() {
        return;
    }
    STAGE_FX
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pending_sps_bolts
        .extend(quads);
}

/// Queues prepared block/wireframe outline lines for their exact [`RenderLevelStage`].
pub fn queue_outline(pos: [i32; 3], cancel_vanilla: bool, lines: PreparedOutlineLines) {
    let mut state = STAGE_FX.lock().unwrap_or_else(|e| e.into_inner());
    state.active_highlight_cancel.insert(pos, cancel_vanilla);
    if !lines.lines.is_empty() {
        state.pending_outlines.push(lines);
    }
}

/// Queues a Configurator face overlay for `prepare_render_buffers` and registers its vanilla
/// outline suppression decision (`ConfiguratorOverlayHandler.render`, `:82`).
pub fn queue_overlay(overlay: ConfiguratorOverlay, block_is_translucent: bool) {
    let mut state = STAGE_FX.lock().unwrap_or_else(|e| e.into_inner());
    state
        .active_highlight_cancel
        .insert(overlay.pos, overlay.cancels_vanilla_outline());
    state.pending_overlays.push((overlay, block_is_translucent));
}

/// `Hooks::block_highlight` handler: cancels vanilla's default block outline when an active
/// Mekanism wireframe outline or non-diversion Configurator overlay owns `pos`.
pub fn block_highlight(pos: [i32; 3], _state: BlockState, _partial: f32, canceled: &mut bool) {
    let state = STAGE_FX.lock().unwrap_or_else(|e| e.into_inner());
    if state.active_highlight_cancel.get(&pos).copied() == Some(true) {
        *canceled = true;
    }
}

/// `Hooks::prepare_render_buffers` handler: uploads live lightning bolts, SPS bolts, custom
/// wireframe outlines, and Configurator face overlays into their exact [`RenderLevelStage`]s.
pub fn prepare_render_buffers(
    view: &WorldRenderView<'_>,
    context: &mut dyn PrepareRenderBuffersContext,
) -> Result<(), DrawError> {
    let now = Timestamp::new(view.game_time, view.partial_tick);
    let mut bolt_quads = BOLTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .collect_quads(now);

    let mut fx = STAGE_FX.lock().unwrap_or_else(|e| e.into_inner());
    fx.prepared_batches.clear();
    bolt_quads.append(&mut fx.pending_sps_bolts);

    let translucent_stage = fx_translucent_stage(view.improved_transparency);
    if !bolt_quads.is_empty() {
        let batch = context.quads(translucent_stage, &bolt_quads)?;
        fx.prepared_batches.push((translucent_stage, batch));
    }

    let outlines = std::mem::take(&mut fx.pending_outlines);
    for outline in outlines {
        if !outline.lines.is_empty() {
            let batch = context.lines(outline.stage, &outline.lines)?;
            fx.prepared_batches.push((outline.stage, batch));
        }
    }

    let overlays = std::mem::take(&mut fx.pending_overlays);
    if !overlays.is_empty() {
        let yaw = view.camera_rotation()[0];
        let mut by_stage: HashMap<RenderLevelStage, Vec<mod_api::WorldSpriteQuad>> = HashMap::new();
        for (overlay, block_is_translucent) in overlays {
            let stage = overlay.render_stage(block_is_translucent, view.improved_transparency);
            by_stage
                .entry(stage)
                .or_default()
                .push(overlay.build_world_sprite_quad(yaw));
        }
        for (stage, sprites) in by_stage {
            let batch = context.sprites(stage, &sprites)?;
            fx.prepared_batches.push((stage, batch));
        }
    }

    fx.active_highlight_cancel.clear();
    Ok(())
}

/// `Hooks::render_level_stage` handler: draws every prepared batch belonging to `stage`.
pub fn render_level_stage(
    stage: RenderLevelStage,
    _view: &WorldRenderView<'_>,
    context: &mut dyn RenderLevelStageContext,
) -> Result<(), PreparedWorldDrawError> {
    let matching: Vec<PreparedWorldDraw> = {
        let mut fx = STAGE_FX.lock().unwrap_or_else(|e| e.into_inner());
        let mut drawn = Vec::new();
        let mut remaining = Vec::new();
        for (batch_stage, handle) in fx.prepared_batches.drain(..) {
            if batch_stage == stage {
                drawn.push(handle);
            } else {
                remaining.push((batch_stage, handle));
            }
        }
        fx.prepared_batches = remaining;
        drawn
    };

    if matching.is_empty() {
        return Ok(());
    }

    match context.pass() {
        StagePass::None => Ok(()),
        StagePass::World(pass) => {
            for batch in matching {
                pass.draw(batch)?;
            }
            Ok(())
        }
        StagePass::Oit(_oit_stage, pass) => {
            for batch in matching {
                pass.draw(batch)?;
            }
            Ok(())
        }
    }
}

/// Submit live lightning during custom world geometry submission (`Hooks::submit_custom_geometry`).
/// Returns `Ok(())` when all visible batches were submitted, including an empty frame.
/// A rejected batch stops submission and returns the draw context's `DrawError`.
pub fn draw(view: &WorldRenderView<'_>, draw: &mut dyn WorldDrawContext) -> Result<(), DrawError> {
    BOLTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .draw(Timestamp::new(view.game_time, view.partial_tick), draw)
}

// ---------------------------------------------------------------------------------------------
// Laser particle installers (`LaserParticleType` / `LaserParticleGroup` / `LaserParticle.Factory`)
// ---------------------------------------------------------------------------------------------

/// Common registration installer replacing the legacy unit-typed `mekanism:laser` registration
/// with Mekanism's typed [`LaserParticleData`] (`LaserParticleType.java`).
pub fn register_laser_particle(registrar: &mut dyn Registrar) -> ParticleType<LaserParticleData> {
    let ty = register_laser_particle_type(registrar);
    let _ = LASER_PARTICLE.set(ty);
    ty
}

/// Returns the typed `mekanism:laser` handle if [`register_laser_particle`] has run.
pub fn laser_particle_type() -> Option<ParticleType<LaserParticleData>> {
    LASER_PARTICLE.get().copied()
}

/// Client `Hooks::register_particle_groups` installer (`LaserParticleGroup`).
pub fn register_particle_groups(event: &mut RegisterParticleGroupsEvent<'_>) {
    register_laser_particle_group(event);
}

/// Client `Hooks::register_particle_providers` installer (`LaserParticle.Factory`).
pub fn register_particle_providers(providers: &mut dyn ParticleProviders) {
    if let Some(ty) = laser_particle_type() {
        register_laser_particle_provider(providers, ty);
    }
}

// ---------------------------------------------------------------------------------------------
// Fog hooks (`compute_fog_color`, `render_fog`) & GAP(B11, #5433)
// ---------------------------------------------------------------------------------------------

/// Updates the active MekaSuit vision enhancement fog state.
pub fn set_vision_fog_state(state: VisionFogState) {
    *VISION_FOG.lock().unwrap_or_else(|e| e.into_inner()) = state;
}

/// `Hooks::compute_fog_color` handler.
///
/// GAP(B11, #5433): Sunrise's `FogType` enum only exposes `{Atmospheric, Water, Lava, PowderSnow}`.
/// Per-fluid fog colours for Mekanism fluids (`brine`, `chlorine`, `heavy_water`, `sodium`, etc.)
/// cannot be distinguished from vanilla water and are intentionally NOT faked onto `FogType::Water`.
pub fn compute_fog_color(
    _partial: f32,
    _camera: [f64; 3],
    _fog_type: FogType,
    _rgb: &mut [f32; 3],
) {
    // GAP(B11, #5433): no custom fluid FogType exists in Sunrise yet.
}

/// `Hooks::render_fog` handler: widens underwater/lava visibility when MekaSuit Vision Enhancement
/// is active (`ClientTickHandler` vision modifier); leaves custom Mekanism fluid fog untouched
/// under `GAP(B11, #5433)`.
pub fn render_fog(_partial: f32, _camera: [f64; 3], fog_type: FogType, fog: &mut FogData) {
    let state = *VISION_FOG.lock().unwrap_or_else(|e| e.into_inner());
    if state.vision_enhancement_active
        && state.clear_distance_scale > 1.0
        && state.clear_distance_scale.is_finite()
        && matches!(
            fog_type,
            FogType::Water | FogType::Lava | FogType::PowderSnow
        )
    {
        fog.environmental_end *= state.clear_distance_scale;
    }
}

// ---------------------------------------------------------------------------------------------
// Core multiblock + transmitter BER registry & dispatch
// ---------------------------------------------------------------------------------------------

/// One formed core Mekanism multiblock master render state.
///
/// Note: Induction Matrix has no BER in Mekanism Java (`ClientRegistration.java:289-319`).
#[derive(Clone, Debug, PartialEq)]
pub enum CoreMultiblockEntry {
    DynamicTank(DynamicTankMasterState),
    Boiler(BoilerRenderState),
    Evaporation(EvaporationRenderState),
    Sps(SpsRenderState),
}

impl CoreMultiblockEntry {
    pub const fn meta(&self) -> MultiblockRenderMeta {
        match self {
            Self::DynamicTank(t) => t.meta,
            Self::Boiler(b) => b.meta,
            Self::Evaporation(e) => e.meta,
            Self::Sps(s) => s.meta,
        }
    }
}

/// One client transmitter render entry for the five Mekanism transmitter families.
#[derive(Clone, Debug, PartialEq)]
pub enum CoreTransmitterEntry {
    Pipe {
        state: PipeRenderState,
        stack: FluidStack,
        stub_sprite: Option<String>,
    },
    Tube {
        state: Tinted,
        sprite: String,
    },
    Cable(Tinted),
    Conductor(Tinted),
    Transporter {
        state: TransporterRenderState,
        box_model: Option<ModelRef>,
    },
}

/// Result of [`submit_block_entity`] for core Mekanism block entities.
#[derive(Clone, Debug, PartialEq)]
pub enum CoreSubmitOutcome {
    None,
    DynamicTank(DynamicTankSubmitOutcome),
    Boiler(BoilerSubmitOutcome),
    Evaporation(EvaporationSubmitOutcome),
    Sps(SpsSubmitOutcome),
    Pipe(PipeSubmitOutcome),
    Tube(TintedSubmitOutcome),
    Cable(TintedSubmitOutcome),
    Conductor(TintedSubmitOutcome),
    Transporter { stacks_submitted: usize },
    TransporterModelError(mod_api::ModelError),
}

/// Thread-safe client registry for core multiblock and transmitter render states.
#[derive(Default)]
pub struct CoreRenderRegistry {
    pub multiblocks: ClientMultiblockRenderStore<CoreMultiblockEntry>,
    pub sps_store: SpsRendererStore,
    transmitters: HashMap<(LevelRef, [i32; 3]), CoreTransmitterEntry>,
}

impl CoreRenderRegistry {
    /// Updates or retires a multiblock master entry; demoted/unformed structures also retire
    /// their SPS bolt renderer & orbit effects immediately.
    pub fn update_multiblock(
        &mut self,
        level: LevelRef,
        meta: MultiblockRenderMeta,
        entry: Option<CoreMultiblockEntry>,
    ) {
        let prev_id = self.multiblocks.inventory_id(level, meta.block_pos);
        if !self.multiblocks.update(level, &meta, entry) {
            if let Some(retired_id) = prev_id {
                self.sps_store.remove_structure(retired_id);
            }
            self.sps_store.remove_tile(meta.block_pos);
        }
    }

    /// Removes a multiblock casing/master on split or unload.
    pub fn remove_multiblock_tile(&mut self, level: LevelRef, pos: [i32; 3]) {
        if let Some(retired_id) = self.multiblocks.inventory_id(level, pos) {
            self.sps_store.remove_structure(retired_id);
        }
        let _ = self.multiblocks.remove_tile(level, pos);
        self.sps_store.remove_tile(pos);
    }

    /// Removes every multiblock entry belonging to `inventory_id` (structure split/disband).
    pub fn remove_multiblock_structure(&mut self, inventory_id: u128) -> usize {
        self.sps_store.remove_structure(inventory_id);
        self.multiblocks.remove_structure_all(inventory_id)
    }

    /// Updates a transmitter's client render state at `(level, pos)`.
    pub fn update_transmitter(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        entry: Option<CoreTransmitterEntry>,
    ) {
        match entry {
            Some(e) => {
                self.transmitters.insert((level, pos), e);
            }
            None => {
                self.transmitters.remove(&(level, pos));
            }
        }
    }

    /// Removes a transmitter's cached render state and network/transit pictures on break/unload.
    pub fn remove_transmitter_tile(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        tile: Option<BlockEntityRef>,
    ) {
        self.transmitters.remove(&(level, pos));
        if let Some(tile) = tile {
            transmitter::forget_tile(tile);
        }
    }

    /// Retires every multiblock, SPS bolt renderer, and transmitter picture in `level`.
    pub fn unload_level(&mut self, level: LevelRef) {
        for retired_id in self.multiblocks.level_inventory_ids(level) {
            self.sps_store.remove_structure(retired_id);
        }
        let _ = self.multiblocks.unload_level(level);
        self.transmitters.retain(|&(lvl, _), _| lvl != level);
        transmitter::forget_level(level);
    }

    /// Clears every cached multiblock, SPS bolt renderer, and transmitter entry.
    pub fn clear(&mut self) {
        self.multiblocks.clear();
        self.sps_store.clear();
        self.transmitters.clear();
    }

    pub fn multiblock_count(&self) -> usize {
        self.multiblocks.len()
    }

    pub fn transmitter_count(&self) -> usize {
        self.transmitters.len()
    }

    /// Dispatches `block_entity_submit` for core multiblocks and transmitters.
    pub fn submit(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        block_id: &str,
        draw: &mut dyn BlockEntityDrawContext,
        cam_pos: Option<[f64; 3]>,
        camera_rotation_deg: [f32; 3],
    ) -> CoreSubmitOutcome {
        // 1. Core multiblocks (master-only).
        if matches!(
            block_id,
            DYNAMIC_TANK_ID
                | DYNAMIC_VALVE_ID
                | BOILER_CASING_ID
                | BOILER_VALVE_ID
                | EVAPORATION_CONTROLLER_ID
                | SPS_CASING_ID
                | SPS_PORT_ID
        ) {
            return match self.multiblocks.get(level, pos) {
                Some(CoreMultiblockEntry::DynamicTank(tank)) => {
                    CoreSubmitOutcome::DynamicTank(tank.submit(draw, cam_pos))
                }
                Some(CoreMultiblockEntry::Boiler(boiler)) => {
                    CoreSubmitOutcome::Boiler(boiler.submit(draw, cam_pos))
                }
                Some(CoreMultiblockEntry::Evaporation(evap)) => match evap.submit(draw) {
                    Some(out) => CoreSubmitOutcome::Evaporation(out),
                    None => CoreSubmitOutcome::None,
                },
                Some(CoreMultiblockEntry::Sps(sps)) => {
                    let out = sps.submit(draw, camera_rotation_deg);
                    if !out.bolt_quads.is_empty() {
                        queue_sps_bolts(out.bolt_quads.clone());
                    }
                    CoreSubmitOutcome::Sps(out)
                }
                None => CoreSubmitOutcome::None,
            };
        }

        // 2. Transmitters (honouring `MekanismConfig.client.opaqueTransmitters`).
        if !should_render_transmitter(MekanismConfig::client().opaque_transmitters.get()) {
            return CoreSubmitOutcome::None;
        }
        match self.transmitters.get(&(level, pos)) {
            Some(CoreTransmitterEntry::Pipe {
                state,
                stack,
                stub_sprite,
            }) => {
                CoreSubmitOutcome::Pipe(state.submit_checked(draw, stack, stub_sprite.as_deref()))
            }
            Some(CoreTransmitterEntry::Tube { state, sprite }) => {
                CoreSubmitOutcome::Tube(state.submit_checked(draw, sprite))
            }
            Some(CoreTransmitterEntry::Cable(state)) => {
                CoreSubmitOutcome::Cable(state.submit_checked(draw, ENERGY_ICON_SPRITE))
            }
            Some(CoreTransmitterEntry::Conductor(state)) => {
                CoreSubmitOutcome::Conductor(state.submit_checked(draw, HEAT_ICON_SPRITE))
            }
            Some(CoreTransmitterEntry::Transporter { state, box_model }) => {
                match state.submit(draw, *box_model) {
                    Ok(()) => CoreSubmitOutcome::Transporter {
                        stacks_submitted: state.stacks.len(),
                    },
                    Err(err) => CoreSubmitOutcome::TransporterModelError(err),
                }
            }
            None => CoreSubmitOutcome::None,
        }
    }

    /// Dispatches `block_entity_render_bounding_box` for formed core multiblock masters.
    pub fn render_bounding_box(&self, level: LevelRef, pos: [i32; 3]) -> Option<[f32; 6]> {
        self.multiblocks
            .get(level, pos)
            .and_then(|entry| entry.meta().render_bounding_box())
    }
}

/// Runs `f` with mutable access to the core client render registry.
pub fn with_core_render<R>(f: impl FnOnce(&mut CoreRenderRegistry) -> R) -> R {
    let mut guard = CORE_RENDER.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

/// Coordinator hook entry point for `Hooks::block_entity_submit` in `mekanism`.
pub fn submit_block_entity(
    level: LevelRef,
    pos: [i32; 3],
    block_id: &str,
    draw: &mut dyn BlockEntityDrawContext,
    cam_pos: Option<[f64; 3]>,
    camera_rotation_deg: [f32; 3],
) -> CoreSubmitOutcome {
    with_core_render(|reg| reg.submit(level, pos, block_id, draw, cam_pos, camera_rotation_deg))
}

/// Coordinator hook entry point for `Hooks::block_entity_render_bounding_box`.
pub fn render_bounding_box(level: LevelRef, pos: [i32; 3]) -> Option<[f32; 6]> {
    with_core_render(|reg| reg.render_bounding_box(level, pos))
}

/// Coordinator hook entry point for `Hooks::block_entity_view_distance`
/// (`MekanismConfig.client.berRange`).
pub fn view_distance() -> f64 {
    f64::from(MekanismConfig::client().ber_range.get().max(1))
}

/// Retires render state for a single unloaded level/dimension.
pub fn unload_level(level: LevelRef) {
    with_core_render(|reg| reg.unload_level(level));
}

/// Discard old world coordinates, bolts, stage batches, SPS renderers, multiblocks, and
/// transmitter pictures on client level unload or disconnect.
pub fn clear() {
    *BOLTS.lock().unwrap_or_else(|e| e.into_inner()) = BoltRenderer::default();
    *STAGE_FX.lock().unwrap_or_else(|e| e.into_inner()) = StageFxState::default();
    *VISION_FOG.lock().unwrap_or_else(|e| e.into_inner()) = VisionFogState::default();
    with_core_render(CoreRenderRegistry::clear);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_render::ber::sps::SpsCoilSnapshot;
    use mekanism_render::outline::Line;
    use mekanism_transmitter_blocks::shape::SIDES;
    use mekanism_transmitters::Mode;
    use mod_api::{
        Camera, DimensionKey, Direction, FluidBoxOptions, FluidIdentity, LegacyRandomSource,
        WorldEpoch, WorldLine, WorldOitPassDrawContext, WorldPassDrawContext, WorldSpriteQuad,
    };

    /// Global test lock so tests sharing static registries do not race across threads.
    static TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(Default::default);

    #[derive(Clone, Debug)]
    struct FluidBoxCall {
        bounds: [f32; 6],
    }

    #[derive(Default)]
    struct RecordingDraw {
        fluid_boxes: Vec<FluidBoxCall>,
        quads: usize,
        textured_quads: usize,
    }

    impl RecordingDraw {
        fn new() -> Self {
            Self::default()
        }
    }

    impl BlockEntityDrawContext for RecordingDraw {
        fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
            Err(mod_api::GuiEntityError::Unavailable)
        }
        fn push(&mut self) {}
        fn pop(&mut self) {}
        fn translate(&mut self, _: [f32; 3]) {}
        fn rotate_about(&mut self, _: [f32; 3], _: f32, _: [f32; 3]) {}
        fn scale(&mut self, _: [f32; 3]) {}
        fn set_light(&mut self, _: u32) {}
        fn unlit(&mut self, _: bool) {}
        fn quad_uv(&mut self, _: &str, _: [[f32; 3]; 4], _: [[f32; 2]; 4], _: u32) -> bool {
            self.quads += 1;
            true
        }
        fn textured_quad_file(
            &mut self,
            _: &str,
            _: [[f32; 3]; 4],
            _: [[f32; 2]; 4],
            _: u32,
        ) -> bool {
            self.textured_quads += 1;
            true
        }
        fn fluid_box(&mut self, _: &FluidStack, bounds: [f32; 6], _: FluidBoxOptions) {
            self.fluid_boxes.push(FluidBoxCall { bounds });
        }
    }

    fn test_fluid_stack(name: &str, amount: u32) -> FluidStack {
        FluidStack {
            fluid: FluidIdentity::of_name(name).expect("valid fluid name"),
            amount,
            components: None,
        }
    }

    fn test_camera(yaw: f32) -> Camera {
        Camera {
            position: [0.0, 64.0, 0.0],
            eye_height: 1.62,
            partial_tick: 0.5,
            yaw,
            pitch: 0.0,
            roll: 0.0,
            fov_degrees: 70.0,
            near: 0.05,
            far: 256.0,
            view: [0.0; 16],
            projection: [0.0; 16],
            dimension: "minecraft:overworld".to_owned(),
        }
    }

    #[derive(Default)]
    struct MockPrepareContext {
        lines: Vec<(RenderLevelStage, usize)>,
        quads: Vec<(RenderLevelStage, usize)>,
        sprites: Vec<(RenderLevelStage, usize)>,
        next_slot: usize,
    }

    impl PrepareRenderBuffersContext for MockPrepareContext {
        fn lines(
            &mut self,
            stage: RenderLevelStage,
            lines: &[WorldLine],
        ) -> Result<PreparedWorldDraw, DrawError> {
            let slot = self.next_slot;
            self.next_slot += 1;
            self.lines.push((stage, lines.len()));
            Ok(PreparedWorldDraw::__new(1, slot))
        }

        fn quads(
            &mut self,
            stage: RenderLevelStage,
            quads: &[WorldQuad],
        ) -> Result<PreparedWorldDraw, DrawError> {
            let slot = self.next_slot;
            self.next_slot += 1;
            self.quads.push((stage, quads.len()));
            Ok(PreparedWorldDraw::__new(1, slot))
        }

        fn sprites(
            &mut self,
            stage: RenderLevelStage,
            quads: &[WorldSpriteQuad],
        ) -> Result<PreparedWorldDraw, DrawError> {
            let slot = self.next_slot;
            self.next_slot += 1;
            self.sprites.push((stage, quads.len()));
            Ok(PreparedWorldDraw::__new(1, slot))
        }
    }

    #[derive(Default)]
    struct MockWorldPass {
        drawn: Vec<PreparedWorldDraw>,
    }

    impl WorldPassDrawContext for MockWorldPass {
        fn draw(&mut self, batch: PreparedWorldDraw) -> Result<(), PreparedWorldDrawError> {
            self.drawn.push(batch);
            Ok(())
        }
    }

    struct MockOitPass {
        oit_stage: OitStage,
        drawn: Vec<PreparedWorldDraw>,
    }

    impl WorldOitPassDrawContext for MockOitPass {
        fn oit_stage(&self) -> OitStage {
            self.oit_stage
        }

        fn draw(&mut self, batch: PreparedWorldDraw) -> Result<(), PreparedWorldDrawError> {
            self.drawn.push(batch);
            Ok(())
        }
    }

    enum MockStageCtx {
        World(MockWorldPass),
        Oit(MockOitPass),
    }

    impl RenderLevelStageContext for MockStageCtx {
        fn pass(&mut self) -> StagePass<'_> {
            match self {
                Self::World(pass) => StagePass::World(pass),
                Self::Oit(pass) => StagePass::Oit(pass.oit_stage, pass),
            }
        }

        fn has_render_pass(&self) -> bool {
            true
        }
    }

    #[test]
    fn stage_correct_fx_routes_bolts_outlines_and_overlays_for_classic_and_oit() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear();

        // Queue a lightning bolt, an opaque outline, and a translucent configurator overlay.
        assert!(BOLTS.lock().unwrap_or_else(|e| e.into_inner()).update(
            1,
            Preset::ToolAoe,
            [[0.0; 3], [0.0, 4.0, 0.0]],
            8,
            Timestamp::new(10, 0.0),
            true
        ));
        let line = Line::from([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        queue_outline(
            [5, 64, 5],
            true,
            PreparedOutlineLines {
                stage: RenderLevelStage::AfterOpaqueFeatures,
                lines: vec![line.world_line([5.0, 64.0, 5.0], 0x6600_0000, 1.0)],
            },
        );
        queue_overlay(
            ConfiguratorOverlay::transmission(
                [6, 64, 5],
                "mekanism:block/overlay/overlay_item",
                Direction::Up,
                0xFF00_FF00,
            ),
            true,
        );

        // block_highlight cancels vanilla outline at both [5,64,5] and [6,64,5], not elsewhere.
        let dummy_state = mod_api::__private::block_state_from_ordinal(
            mod_api::__private::parts_installation::block_key(1),
            0,
        );
        let mut canceled = false;
        block_highlight([5, 64, 5], dummy_state, 0.5, &mut canceled);
        assert!(canceled);
        let mut canceled_other = false;
        block_highlight([99, 64, 99], dummy_state, 0.5, &mut canceled_other);
        assert!(!canceled_other);

        // Classic transparency (improved_transparency = false): bolts + translucent overlay land in AfterTranslucentFeatures.
        let cam = test_camera(180.0);
        let view = WorldRenderView::new(&cam, None, 0.5, 14, 14.5, false, &[]);
        let mut prep = MockPrepareContext::default();
        prepare_render_buffers(&view, &mut prep).expect("prepare classic");
        assert_eq!(prep.quads.len(), 1);
        assert_eq!(prep.quads[0].0, RenderLevelStage::AfterTranslucentFeatures);
        assert_eq!(prep.lines, vec![(RenderLevelStage::AfterOpaqueFeatures, 1)]);
        assert_eq!(
            prep.sprites,
            vec![(RenderLevelStage::AfterTranslucentFeatures, 1)]
        );

        let mut opaque_ctx = MockStageCtx::World(MockWorldPass::default());
        render_level_stage(
            RenderLevelStage::AfterOpaqueFeatures,
            &view,
            &mut opaque_ctx,
        )
        .expect("render opaque");
        let mut trans_ctx = MockStageCtx::World(MockWorldPass::default());
        render_level_stage(
            RenderLevelStage::AfterTranslucentFeatures,
            &view,
            &mut trans_ctx,
        )
        .expect("render translucent");
        match opaque_ctx {
            MockStageCtx::World(p) => assert_eq!(p.drawn.len(), 1),
            _ => unreachable!(),
        }
        match trans_ctx {
            MockStageCtx::World(p) => assert_eq!(p.drawn.len(), 2), // bolts + sprite overlay
            _ => unreachable!(),
        }

        // Improved transparency (OIT): bolts route to OitTranslucent(Accumulate).
        let view_oit = WorldRenderView::new(&cam, None, 0.5, 15, 15.5, true, &[]);
        let mut prep_oit = MockPrepareContext::default();
        prepare_render_buffers(&view_oit, &mut prep_oit).expect("prepare oit");
        assert_eq!(
            prep_oit.quads[0].0,
            RenderLevelStage::OitTranslucent(OitStage::Accumulate)
        );
        let mut oit_ctx = MockStageCtx::Oit(MockOitPass {
            oit_stage: OitStage::Accumulate,
            drawn: Vec::new(),
        });
        render_level_stage(
            RenderLevelStage::OitTranslucent(OitStage::Accumulate),
            &view_oit,
            &mut oit_ctx,
        )
        .expect("render oit");
        match oit_ctx {
            MockStageCtx::Oit(p) => assert_eq!(p.drawn.len(), 1),
            _ => unreachable!(),
        }

        clear();
    }

    #[test]
    fn core_multiblock_and_transmitter_hub_submits_and_cleans_up_on_split_and_unload() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        let level = LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD);

        // 1. Dynamic Tank: formed master draws interior + valve; non-master casing draws nothing.
        let tank_meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [0, 64, 0],
            min_pos: [0, 64, 0],
            max_pos: [3, 68, 3],
            render_location: Some([0, 65, 0]),
            inventory_id: Some(0xD101),
        };
        let tank = DynamicTankMasterState::extract_fluid(
            tank_meta,
            test_fluid_stack("minecraft:water", 10_000),
            0.3,
            false,
            0xFF3F_76E4,
            0,
            0x00F0,
            "minecraft:block/water_still",
            "minecraft:block/water_flow",
            &[([1, 67, 0], Direction::North)],
        )
        .expect("tank");
        with_core_render(|r| {
            r.update_multiblock(
                level,
                tank_meta,
                Some(CoreMultiblockEntry::DynamicTank(tank)),
            );
        });
        let mut draw_tank = RecordingDraw::new();
        assert!(matches!(
            submit_block_entity(
                level,
                [0, 64, 0],
                DYNAMIC_TANK_ID,
                &mut draw_tank,
                None,
                [0.0; 3]
            ),
            CoreSubmitOutcome::DynamicTank(DynamicTankSubmitOutcome::Fluid {
                valves_drawn: 1,
                ..
            })
        ));
        assert_eq!(draw_tank.fluid_boxes.len(), 2);
        // Non-master casing at [1,64,0] produces zero draws.
        let mut draw_casing = RecordingDraw::new();
        assert_eq!(
            submit_block_entity(
                level,
                [1, 64, 0],
                DYNAMIC_TANK_ID,
                &mut draw_casing,
                None,
                [0.0; 3]
            ),
            CoreSubmitOutcome::None
        );
        assert!(draw_casing.fluid_boxes.is_empty());

        // 2. SPS extracts core + coil bolts, submits billboards, and queues bolts for stage FX.
        let sps_meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [20, 64, 0],
            min_pos: [20, 64, 0],
            max_pos: [26, 70, 6],
            render_location: Some([20, 65, 0]),
            inventory_id: Some(0x5951),
        };
        let mut rng = LegacyRandomSource::new(11);
        let sps_state = with_core_render(|r| {
            let mut last = None;
            for tick in 1..=6 {
                last = r.sps_store.extract(
                    sps_meta,
                    1.0,
                    10_000.0,
                    &[SpsCoilSnapshot {
                        coil_pos: [20, 67, 3],
                        side: Direction::East,
                        prev_level: 2,
                    }],
                    tick,
                    0.5,
                    true,
                    &mut rng,
                );
            }
            let state = last.expect("sps");
            r.update_multiblock(
                level,
                sps_meta,
                Some(CoreMultiblockEntry::Sps(state.clone())),
            );
            state
        });
        assert!(!sps_state.bolt_quads.is_empty());
        let mut draw_sps = RecordingDraw::new();
        assert!(matches!(
            submit_block_entity(
                level,
                [20, 64, 0],
                SPS_CASING_ID,
                &mut draw_sps,
                None,
                [30.0, 0.0, 0.0]
            ),
            CoreSubmitOutcome::Sps(SpsSubmitOutcome {
                core_submitted: true,
                ..
            })
        ));
        assert!(render_bounding_box(level, [20, 64, 0]).is_some());
        assert!(view_distance() >= 1.0);

        // 3. Pipe transmitter with two distinct network levels produces distinct fluid heights.
        let mut pipe_modes = [Mode::None; SIDES];
        pipe_modes[2] = Mode::Normal;
        let low = PipeRenderState::extract(pipe_modes, 0.2, false, 0, 0xFF3F_76E4, 0x00F0, true)
            .expect("low");
        let high = PipeRenderState::extract(pipe_modes, 0.9, false, 0, 0xFF3F_76E4, 0x00F0, true)
            .expect("high");
        with_core_render(|r| {
            r.update_transmitter(
                level,
                [40, 64, 0],
                Some(CoreTransmitterEntry::Pipe {
                    state: low,
                    stack: test_fluid_stack("minecraft:water", 1000),
                    stub_sprite: None,
                }),
            );
        });
        let mut draw_low = RecordingDraw::new();
        submit_block_entity(
            level,
            [40, 64, 0],
            "mekanism:basic_mechanical_pipe",
            &mut draw_low,
            None,
            [0.0; 3],
        );
        with_core_render(|r| {
            r.update_transmitter(
                level,
                [40, 64, 0],
                Some(CoreTransmitterEntry::Pipe {
                    state: high,
                    stack: test_fluid_stack("minecraft:water", 1000),
                    stub_sprite: None,
                }),
            );
        });
        let mut draw_high = RecordingDraw::new();
        submit_block_entity(
            level,
            [40, 64, 0],
            "mekanism:basic_mechanical_pipe",
            &mut draw_high,
            None,
            [0.0; 3],
        );
        assert!(draw_high.fluid_boxes[0].bounds[4] > draw_low.fluid_boxes[0].bounds[4]);

        // 4. Split & level unload remove all render state cleanly.
        with_core_render(|r| {
            assert_eq!(r.remove_multiblock_structure(0xD101), 1);
            assert_eq!(r.multiblock_count(), 1);
        });
        unload_level(level);
        with_core_render(|r| {
            assert_eq!(r.multiblock_count(), 0);
            assert_eq!(r.transmitter_count(), 0);
            assert_eq!(r.sps_store.bolt_renderer_count(), 0);
        });

        // 5. Fog hook widens water fog only when Vision Enhancement is active.
        let mut fog = FogData {
            color: [0.0, 0.2, 0.8, 1.0],
            environmental_start: 0.0,
            environmental_end: 16.0,
            render_distance_start: 64.0,
            render_distance_end: 128.0,
            sky_end: 128.0,
            cloud_end: 128.0,
        };
        let mut rgb = [0.0, 0.2, 0.8];
        compute_fog_color(0.0, [0.0; 3], FogType::Water, &mut rgb);
        assert_eq!(rgb, [0.0, 0.2, 0.8]);
        render_fog(0.0, [0.0; 3], FogType::Water, &mut fog);
        assert_eq!(fog.environmental_end, 16.0);
        set_vision_fog_state(VisionFogState {
            vision_enhancement_active: true,
            clear_distance_scale: 2.5,
        });
        render_fog(0.0, [0.0; 3], FogType::Water, &mut fog);
        assert_eq!(fog.environmental_end, 40.0);

        clear();
    }

    #[test]
    fn laser_particle_installers_register_typed_codec_group_and_provider() {
        use mod_api::{ModEntry, ParticleProviderRegistry, RegistrationContext};

        struct LaserOnlyMod;

        #[mod_api::__subscriptions]
        impl mod_api::Hooks for LaserOnlyMod {
            fn register(&self, registrar: &mut dyn Registrar, _context: &RegistrationContext) {
                let ty = register_laser_particle(registrar);
                assert_eq!(Some(ty.key()), laser_particle_type().map(ParticleType::key));
            }

            fn register_particle_groups(
                &self,
                _context: &RegistrationContext,
                event: &mut RegisterParticleGroupsEvent<'_>,
            ) {
                register_particle_groups(event);
            }

            fn register_particle_providers(
                &self,
                _context: &RegistrationContext,
                event: &mut mod_api::RegisterParticleProvidersEvent<'_>,
            ) {
                register_particle_providers(event.providers);
            }
        }

        mod_api::testing::run_parts(&[ModEntry::new("mekanism", Box::new(LaserOnlyMod))])
            .expect("laser particle registration succeeds");
        let laser_ty = laser_particle_type().expect("laser particle type registered");

        let mut registry = ParticleProviderRegistry::default();
        register_particle_providers(&mut registry);
        let table = registry.into_providers();
        assert!(table.providers().contains_key(&laser_ty.key()));
    }
}
