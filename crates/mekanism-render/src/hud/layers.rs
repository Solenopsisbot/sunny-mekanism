// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Live Sunrise HUD layer registration and drawing for Mekanism's four overlays
//! (`ClientRegistration.registerOverlays`, `ClientRegistration.java:274-281`):
//!
//! 1. `mekanism:radiation_overlay` (`BelowAll`, `RadiationOverlay.java:15-53`)
//! 2. `mekanism:energy_level` (`Above("minecraft:armor_level")`, `MekaSuitEnergyLevel.java:21-56`)
//! 3. `mekanism:status_overlay` (`Above("minecraft:selected_item_name")`, `MekanismStatusOverlay.java:17-69`)
//! 4. `mekanism:hud` (`Above("minecraft:subtitle_overlay")`, `MekanismHUD.java:30-153` + `HUDRenderer.java:35-180`)

use crate::hud::{
    ARMOUR_ICONS, ENERGY_ICON_ADVANCE, HUD_OPACITY_HIDE, HudColours, ICON_ORIGIN, JitterTracker,
    MODULE_TEXT_DROP, MODULE_TEXT_INSET, ModuleElementPlacement, STATUS_TIMER, TOOL_ICON,
    draw_energy_bar, draw_hud_element_on_canvas, draw_radiation_wash, draw_status_overlay,
    draw_text_hud, energy_bar, module_element_placement, percent_colour, percent_text_rounded,
    radiation_severity, step_radiation,
};
use mekanism_api::gear::HudColor;
use mod_api::client::hud_layout::PoseOp;
use mod_api::{ClientHost, DrawContext, GuiLayerPlacement, GuiLayerRegistrar, HudMode, Text};
use std::sync::{Arc, Mutex, MutexGuard};

/// Registered layer id for `RadiationOverlay` (`ClientRegistration.java:276`).
pub const LAYER_RADIATION_OVERLAY: &str = "mekanism:radiation_overlay";
/// Registered layer id for `MekaSuitEnergyLevel` (`ClientRegistration.java:277`).
pub const LAYER_ENERGY_LEVEL: &str = "mekanism:energy_level";
/// Registered layer id for `MekanismStatusOverlay` (`ClientRegistration.java:279`).
pub const LAYER_STATUS_OVERLAY: &str = "mekanism:status_overlay";
/// Registered layer id for `MekanismHUD` (`ClientRegistration.java:280`).
pub const LAYER_HUD: &str = "mekanism:hud";

/// Vanilla GUI layer anchors matching `VanillaGuiLayers` (`ClientRegistration.java:277-280`).
pub const ANCHOR_ARMOR_LEVEL: &str = "minecraft:armor_level";
pub const ANCHOR_SELECTED_ITEM_NAME: &str = "minecraft:selected_item_name";
pub const ANCHOR_SUBTITLE_OVERLAY: &str = "minecraft:subtitle_overlay";

/// One module HUD element snapshot ready to paint (`IHUDElement`, `HUDRenderer.java:137-146`).
#[derive(Clone, Debug, PartialEq)]
pub struct ModuleHudEntry {
    /// GUI sprite id (e.g. `mekanism:hud/jetpack_normal`).
    pub icon: String,
    /// Label rendered beside the icon.
    pub text: Text,
    /// Semantic HUD colour resolved against live configured [`HudColours`].
    pub color: HudColor,
}

/// Snapshot of `RadiationOverlay`'s per-frame inputs (`RadiationOverlay.java:30-51`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RadiationOverlaySnapshot {
    /// `RadiationManager.isGlobalRadiationEnabled()`.
    pub radiation_enabled: bool,
    /// `MekanismUtils.isPlayingMode(player)` (survival / adventure).
    pub playing_mode: bool,
    /// `RadiationScale.getScaledDoseSeverity(dose)`.
    pub scaled_dose_severity: f64,
    /// `IRadiationManager.INSTANCE.baselineRadiation()`.
    pub baseline_radiation: f64,
}

/// Snapshot of `MekaSuitEnergyLevel`'s per-frame inputs (`MekaSuitEnergyLevel.java:29-55`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnergyBarSnapshot {
    /// `minecraft.gameMode.canHurtPlayer()` (survival / adventure).
    pub can_hurt_player: bool,
    /// `MekanismConfig.client.hudRenderMekaSuitEnergyBar`.
    pub enabled: bool,
    /// Clamped sum of stored energy across worn `#mekanism:module_containers/armor` pieces.
    pub stored: i64,
    /// Clamped sum of energy capacity across worn `#mekanism:module_containers/armor` pieces.
    pub capacity: i64,
}

/// Snapshot of `MekanismStatusOverlay`'s per-frame inputs (`MekanismStatusOverlay.java:33-68`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusOverlaySnapshot {
    /// `player != null && !player.isSpectator()`.
    pub eligible: bool,
    /// `minecraft.gameMode.canHurtPlayer()`.
    pub can_hurt_player: bool,
    /// Whether the vanilla action-bar overlay message is visible.
    pub overlay_message_visible: bool,
    /// `IModeItem.getScrollTextComponent(mainHand)` when the main hand holds a mode item.
    pub scroll_text: Option<Text>,
}

/// Snapshot of `MekanismHUD` + `HUDRenderer`'s per-frame inputs (`MekanismHUD.java:60-135`,
/// `HUDRenderer.java:51-180`).
#[derive(Clone, Debug, PartialEq)]
pub struct HudSnapshot {
    /// `player != null && !player.isSpectator() && MekanismConfig.client.enableHUD`.
    pub visible: bool,
    /// `MekanismConfig.client.hudScale`.
    pub hud_scale: f32,
    /// `MekanismConfig.client.reverseHUD`.
    pub reverse_hud: bool,
    /// Groups of HUD text lines collected in `MekanismHUD.EQUIPMENT_ORDER`
    /// (`OffHand, MainHand, Head, Chest, Legs, Feet`).
    pub text_groups: Vec<Vec<Text>>,
    /// Whether the head slot holds an item in `#mekanism:mekasuit_hud_renderer`.
    pub mekasuit_helmet_worn: bool,
    /// `MekanismConfig.client.hudOpacity`.
    pub hud_opacity: f32,
    /// `MekanismConfig.client.hudJitter`.
    pub hud_jitter: f32,
    /// Live configured HUD colours (`hudColor`, `hudWarningColor`, `hudDangerColor`, `hudOpacity`).
    pub hud_colours: HudColours,
    /// `(slot_index_in_EQUIPMENT_ICON_ORDER, energy_ratio)` for worn MekaSuit armor (`0..=3`)
    /// and held Meka-Tools (`4..=5`).
    pub energy_icons: Vec<(usize, f64)>,
    /// Module HUD elements collected in `HUDRenderer.EQUIPMENT_ORDER`
    /// (`Head, Chest, Legs, Feet, MainHand, OffHand`).
    pub module_elements: Vec<ModuleHudEntry>,
    /// Width reserved for audible subtitles when `hudAvoidSoundSubtitleOverlay` is enabled.
    pub subtitles_width: f32,
    /// Local player head yaw (`yHeadRot`, degrees) and pitch (`xRot`, degrees) for jitter tracking.
    pub head_yaw: f32,
    pub pitch: f32,
    /// Current client level game time (`level.getGameTime()`) and normal-ticking flag.
    pub game_time: i64,
    pub runs_normally: bool,
}

impl Default for HudSnapshot {
    fn default() -> Self {
        Self {
            visible: false,
            hud_scale: crate::hud::HUD_SCALE_DEFAULT,
            reverse_hud: false,
            text_groups: Vec::new(),
            mekasuit_helmet_worn: false,
            hud_opacity: crate::hud::HUD_OPACITY_DEFAULT,
            hud_jitter: crate::hud::HUD_JITTER_DEFAULT,
            hud_colours: HudColours::DEFAULT,
            energy_icons: Vec::new(),
            module_elements: Vec::new(),
            subtitles_width: 0.0,
            head_yaw: 0.0,
            pitch: 0.0,
            game_time: 0,
            runs_normally: true,
        }
    }
}

/// Core-mod data source queried once per frame by each registered HUD layer.
///
/// Keeps `mekanism-render` decoupled from `mekanism-config`, `mekanism-gear`, `mekanism-tools-gear`,
/// and `mekanism-radiation` while allowing the core mod (`crates/mekanism`) to feed live player
/// equipment, oxygen/scuba/jetpack/energy values, and live reloadable colours into the actual
/// registered Sunrise HUD layers.
pub trait HudDataSource: Send + Sync + 'static {
    fn radiation_overlay(&self, host: &dyn ClientHost) -> Option<RadiationOverlaySnapshot>;
    fn energy_bar(&self, host: &dyn ClientHost) -> Option<EnergyBarSnapshot>;
    fn status_overlay(&self, host: &dyn ClientHost) -> Option<StatusOverlaySnapshot>;
    fn mekanism_hud(&self, host: &dyn ClientHost) -> Option<HudSnapshot>;
}

#[derive(Clone, Copy, Debug)]
struct JitterState {
    tracker: JitterTracker,
    last_tick: i64,
}

impl Default for JitterState {
    fn default() -> Self {
        Self {
            tracker: JitterTracker::default(),
            last_tick: -1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct StatusState {
    timer: i32,
    last_tick: i32,
}

#[derive(Clone, Copy, Debug, Default)]
struct RadiationState {
    prev_radiation: f64,
    last_tick: i32,
}

/// Mutable client-session state owned by the four HUD overlays (`HUDRenderer`,
/// `MekanismStatusOverlay`, `RadiationOverlay`).
#[derive(Debug, Default)]
pub struct HudLayersState {
    jitter: Mutex<JitterState>,
    status: Mutex<StatusState>,
    radiation: Mutex<RadiationState>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl HudLayersState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `MekanismStatusOverlay.INSTANCE.setTimer()` (`MekanismStatusOverlay.java:28-30`).
    pub fn set_status_timer(&self) {
        lock(&self.status).timer = STATUS_TIMER;
    }

    /// Current remaining mode-switch overlay timer ticks.
    pub fn status_timer(&self) -> i32 {
        lock(&self.status).timer
    }

    /// `RadiationOverlay.INSTANCE.resetRadiation()` (`RadiationOverlay.java:25-27`,
    /// called from `RenderTickHandler.clearQueued()` on dimension change and logout).
    pub fn reset_radiation(&self) {
        let mut rad = lock(&self.radiation);
        rad.prev_radiation = 0.0;
    }

    /// Current smoothed radiation wash strength (`prevRadiation`).
    pub fn prev_radiation(&self) -> f64 {
        lock(&self.radiation).prev_radiation
    }

    /// Resets all HUD overlay state on disconnect / logout (`MekanismClient.reset()`).
    pub fn reset_all(&self) {
        *lock(&self.jitter) = JitterState::default();
        *lock(&self.status) = StatusState::default();
        *lock(&self.radiation) = RadiationState::default();
    }
}

/// Registers Mekanism's four HUD layers in `Hooks::register_gui_layers`
/// (`ClientRegistration.registerOverlays`, `ClientRegistration.java:274-281`).
///
/// Returns `true` iff all four layers registered cleanly.
pub fn register_gui_layers(
    layers: &mut dyn GuiLayerRegistrar,
    source: Arc<dyn HudDataSource>,
    state: Arc<HudLayersState>,
) -> bool {
    let rad_source = Arc::clone(&source);
    let rad_state = Arc::clone(&state);
    let ok_rad = layers.register(
        LAYER_RADIATION_OVERLAY.to_owned(),
        GuiLayerPlacement::BelowAll,
        Box::new(move |host, draw| {
            draw_radiation_overlay_layer(host, draw, rad_source.as_ref(), rad_state.as_ref());
        }),
    );

    let energy_source = Arc::clone(&source);
    let ok_energy = layers.register(
        LAYER_ENERGY_LEVEL.to_owned(),
        GuiLayerPlacement::Above(ANCHOR_ARMOR_LEVEL.to_owned()),
        Box::new(move |host, draw| {
            draw_energy_level_layer(host, draw, energy_source.as_ref());
        }),
    );

    let status_source = Arc::clone(&source);
    let status_state = Arc::clone(&state);
    let ok_status = layers.register(
        LAYER_STATUS_OVERLAY.to_owned(),
        GuiLayerPlacement::Above(ANCHOR_SELECTED_ITEM_NAME.to_owned()),
        Box::new(move |host, draw| {
            draw_status_overlay_layer(host, draw, status_source.as_ref(), status_state.as_ref());
        }),
    );

    let ok_hud = layers.register(
        LAYER_HUD.to_owned(),
        GuiLayerPlacement::Above(ANCHOR_SUBTITLE_OVERLAY.to_owned()),
        Box::new(move |host, draw| {
            draw_mekanism_hud_layer(host, draw, source.as_ref(), state.as_ref());
        }),
    );

    ok_rad && ok_energy && ok_status && ok_hud
}

/// Executes `mekanism:radiation_overlay` (`RadiationOverlay.java:30-52`).
pub fn draw_radiation_overlay_layer(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    source: &dyn HudDataSource,
    state: &HudLayersState,
) {
    let Some(snap) = source.radiation_overlay(host) else {
        return;
    };
    if !snap.radiation_enabled || !snap.playing_mode {
        return;
    }
    let severity = radiation_severity(snap.scaled_dose_severity);
    let gui_ticks = host.gui_ticks();
    let prev = {
        let mut rad = lock(&state.radiation);
        if rad.last_tick != gui_ticks {
            rad.last_tick = gui_ticks;
            rad.prev_radiation = step_radiation(rad.prev_radiation, severity);
        }
        rad.prev_radiation
    };
    if severity > snap.baseline_radiation {
        draw_radiation_wash(draw, prev);
    }
}

/// Executes `mekanism:energy_level` (`MekaSuitEnergyLevel.java:29-55`).
pub fn draw_energy_level_layer(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    source: &dyn HudDataSource,
) {
    if host.hud_mode() != HudMode::AllVisible {
        return;
    }
    let Some(snap) = source.energy_bar(host) else {
        return;
    };
    if !snap.can_hurt_player || !snap.enabled || snap.capacity <= 0 {
        return;
    }
    let Some([left_height, right_height]) = host.gui_status_heights() else {
        return;
    };
    let bar = energy_bar(
        draw.size(),
        left_height,
        snap.stored.max(0) as f64,
        snap.capacity as f64,
    );
    draw_energy_bar(draw, &bar);
    // `set_gui_status_heights` returns bool (updated vs outside HUD pass); ignore no-op outside pass.
    let _ = host.set_gui_status_heights([bar.left_height, right_height]);
}

/// Executes `mekanism:status_overlay` (`MekanismStatusOverlay.java:33-68`).
pub fn draw_status_overlay_layer(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    source: &dyn HudDataSource,
    state: &HudLayersState,
) {
    if host.hud_mode() != HudMode::AllVisible {
        return;
    }
    let timer = lock(&state.status).timer;
    if timer <= 1 {
        return;
    }
    let Some(snap) = source.status_overlay(host) else {
        return;
    };
    if !snap.eligible {
        return;
    }
    if let Some(scroll_text) = &snap.scroll_text
        && let Some([left_height, right_height]) = host.gui_status_heights()
    {
        draw_status_overlay(
            draw,
            scroll_text,
            timer,
            left_height as f32,
            right_height as f32,
            snap.can_hurt_player,
            snap.overlay_message_visible,
        );
    }
    let gui_ticks = host.gui_ticks();
    let mut status = lock(&state.status);
    if status.last_tick != gui_ticks {
        status.last_tick = gui_ticks;
        status.timer -= 1;
    }
}

/// Executes `mekanism:hud` (`MekanismHUD.java:60-135` + `HUDRenderer.java:51-180`).
pub fn draw_mekanism_hud_layer(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    source: &dyn HudDataSource,
    state: &HudLayersState,
) {
    if host.hud_mode() != HudMode::AllVisible {
        return;
    }
    let Some(snap) = source.mekanism_hud(host) else {
        return;
    };
    if !snap.visible {
        return;
    }
    let gui = draw.size();
    let _max_text_height = if !snap.text_groups.is_empty() {
        draw_text_hud(draw, &snap.text_groups, snap.hud_scale, snap.reverse_hud).bottom
    } else {
        gui[1]
    };

    if !snap.mekasuit_helmet_worn {
        return;
    }
    let jitter = {
        let mut js = lock(&state.jitter);
        if js.last_tick == -1 || snap.game_time - js.last_tick > 1 || !snap.runs_normally {
            js.tracker.reset(snap.head_yaw, snap.pitch);
        }
        js.last_tick = snap.game_time;
        js.tracker
            .update(snap.head_yaw, snap.pitch, snap.hud_jitter)
    };
    if snap.hud_opacity < HUD_OPACITY_HIDE {
        return;
    }

    // Measure styled module texts before entering the canvas borrow (`HUDRenderer.java:144, 177`).
    let energy_labels: Vec<(usize, f64, Text, u32)> = snap
        .energy_icons
        .iter()
        .map(|&(slot, ratio)| {
            let text = Text::literal(percent_text_rounded(ratio));
            let colour = percent_colour(ratio, &snap.hud_colours);
            (slot, ratio, text, colour)
        })
        .collect();
    let module_placements: Vec<(&ModuleHudEntry, ModuleElementPlacement, u32)> = snap
        .module_elements
        .iter()
        .enumerate()
        .map(|(row, entry)| {
            let text_width = draw.text_width_styled(&entry.text);
            let placement = module_element_placement(
                row,
                gui,
                text_width,
                snap.subtitles_width,
                snap.reverse_hud,
            );
            let colour = snap.hud_colours.of(entry.color);
            (entry, placement, colour)
        })
        .collect();

    if let Err(error) = draw.draw_gui(&mut |canvas| {
        canvas.scope(
            &[PoseOp::Translate(jitter[0], jitter[1])],
            None,
            &mut |moved| {
                // Energy icons: `HUDRenderer.renderMekaSuitEnergyIcons` (`HUDRenderer.java:103-126`).
                for (column, (slot, _ratio, text, colour)) in energy_labels.iter().enumerate() {
                    let x = ICON_ORIGIN[0] + ENERGY_ICON_ADVANCE * column as f32;
                    let y = ICON_ORIGIN[1];
                    let icon = match *slot {
                        0..=3 => ARMOUR_ICONS[*slot],
                        _ => TOOL_ICON,
                    };
                    draw_hud_element_on_canvas(
                        moved,
                        ModuleElementPlacement {
                            icon: [x, y],
                            text: [x + MODULE_TEXT_INSET, y + MODULE_TEXT_DROP],
                        },
                        icon,
                        text,
                        *colour,
                    )?;
                }
                // Module HUD elements: `HUDRenderer.renderMekaSuitModuleIcons` (`HUDRenderer.java:128-150`).
                for (entry, placement, colour) in &module_placements {
                    draw_hud_element_on_canvas(
                        moved,
                        *placement,
                        &entry.icon,
                        &entry.text,
                        *colour,
                    )?;
                }
                Ok(())
            },
        )
    }) {
        log::error!("mekanism: draw MekaSuit HUD: {error:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::{ENERGY_BAR_SPRITE, ENERGY_FILL_SPRITE};
    use mod_api::client::hud_layout::Blend;
    use mod_api::{
        FluidStack, GuiBlitRegion, GuiCanvas, GuiDrawError, GuiEntity, GuiEntityView, GuiLayerDraw,
        GuiLayerWrapper, GuiSpriteRegion, GuiVertex, Identifier, ItemStack, TextLayoutSize,
        TextLayoutSpec, TextMeshRef,
    };
    use std::cell::Cell;
    use std::sync::Mutex as StdMutex;

    /// Recording `GuiLayerRegistrar` verifying exact IDs, placements, and execution of installed layers.
    #[derive(Default)]
    struct RecordingLayerRegistrar {
        layers: Vec<(String, GuiLayerPlacement, Box<GuiLayerDraw>)>,
    }

    impl GuiLayerRegistrar for RecordingLayerRegistrar {
        fn register(
            &mut self,
            id: String,
            placement: GuiLayerPlacement,
            draw: Box<GuiLayerDraw>,
        ) -> bool {
            self.layers.push((id, placement, draw));
            true
        }
        fn replace_layer(&mut self, _id: &str, _draw: Box<GuiLayerDraw>) -> bool {
            false
        }
        fn wrap_layer(&mut self, _id: &str, _wrap: Box<GuiLayerWrapper>) -> bool {
            false
        }
    }

    #[derive(Clone, Debug, PartialEq)]
    enum DrawOp {
        Fill([f32; 4], u32),
        SpriteWhole(String, [f32; 4], Option<u32>),
        CanvasScope(Vec<PoseOp>),
        CanvasSprite(String, [f32; 4], u32, Blend),
        CanvasText(Box<Text>, [f32; 2], u32, bool),
    }

    struct RecordingDraw {
        size: [f32; 2],
        ops: Vec<DrawOp>,
    }

    impl RecordingDraw {
        fn new(width: f32, height: f32) -> Self {
            Self {
                size: [width, height],
                ops: Vec::new(),
            }
        }
    }

    struct RecordingCanvas<'a> {
        size: [f32; 2],
        ops: &'a mut Vec<DrawOp>,
    }

    impl GuiCanvas for RecordingCanvas<'_> {
        fn end_portal(&mut self, _: [f32; 4]) -> Result<(), GuiDrawError> {
            Err(GuiDrawError::Unavailable)
        }
        fn size(&self) -> [f32; 2] {
            self.size
        }
        fn scope(
            &mut self,
            ops: &[PoseOp],
            _scissor: Option<[f32; 4]>,
            draw: &mut dyn FnMut(&mut dyn GuiCanvas) -> Result<(), GuiDrawError>,
        ) -> Result<(), GuiDrawError> {
            self.ops.push(DrawOp::CanvasScope(ops.to_vec()));
            draw(self)
        }
        fn fill(&mut self, rect: [f32; 4], argb: u32) -> Result<(), GuiDrawError> {
            self.ops.push(DrawOp::Fill(rect, argb));
            Ok(())
        }
        fn fill_gradient(&mut self, _: [f32; 4], _: u32, _: u32) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn triangles(&mut self, _: &[[GuiVertex; 3]]) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn text(
            &mut self,
            text: &Text,
            at: [f32; 2],
            argb: u32,
            shadow: bool,
        ) -> Result<(), GuiDrawError> {
            self.ops
                .push(DrawOp::CanvasText(Box::new(text.clone()), at, argb, shadow));
            Ok(())
        }
        fn text_with_word_wrap(
            &mut self,
            _: &Text,
            _: [f32; 2],
            _: TextLayoutSpec,
            _: u32,
            _: bool,
        ) -> Result<TextLayoutSize, GuiDrawError> {
            Err(GuiDrawError::Unavailable)
        }
        fn draw_text_mesh(&mut self, _: TextMeshRef, _: u32) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn item(&mut self, _: &ItemStack, _: [f32; 2], _: i32) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn item_tinted(
            &mut self,
            _: &ItemStack,
            _: [f32; 2],
            _: i32,
            _: u32,
        ) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn item_decorations(
            &mut self,
            _: &ItemStack,
            _: [f32; 2],
            _: Option<&str>,
        ) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn blit_sprite(
            &mut self,
            name: &str,
            dst: [f32; 4],
            _region: Option<GuiSpriteRegion>,
            argb: u32,
            blend: Blend,
        ) -> Result<(), GuiDrawError> {
            self.ops
                .push(DrawOp::CanvasSprite(name.to_owned(), dst, argb, blend));
            Ok(())
        }
        fn atlas_sprite(&mut self, _: &str, _: [f32; 4], _: u32) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn fluid(&mut self, _: &FluidStack, _: [f32; 4]) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn blit(
            &mut self,
            _: &str,
            _: [f32; 4],
            _: GuiBlitRegion,
            _: u32,
            _: Blend,
        ) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn texture(
            &mut self,
            _: &Identifier,
            _: [f32; 4],
            _: GuiBlitRegion,
            _: u32,
        ) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn entity(&mut self, _: &GuiEntity, _: GuiEntityView) -> Result<(), GuiDrawError> {
            Ok(())
        }
        fn player_face(
            &mut self,
            _: u128,
            _: [f32; 2],
            _: f32,
            _: bool,
            _: bool,
            _: u32,
        ) -> Result<(), GuiDrawError> {
            Ok(())
        }
    }

    impl DrawContext for RecordingDraw {
        fn size(&self) -> [f32; 2] {
            self.size
        }
        fn fill(&mut self, rect: [f32; 4], argb: u32) {
            self.ops.push(DrawOp::Fill(rect, argb));
        }
        fn sprite_whole(&mut self, name: &str, dst: [f32; 4], tint: Option<u32>) -> bool {
            self.ops
                .push(DrawOp::SpriteWhole(name.to_owned(), dst, tint));
            true
        }
        fn text_width_styled(&self, _text: &Text) -> f32 {
            24.0
        }
        fn draw_gui(
            &mut self,
            draw: &mut dyn FnMut(&mut dyn GuiCanvas) -> Result<(), GuiDrawError>,
        ) -> Result<(), GuiDrawError> {
            let mut canvas = RecordingCanvas {
                size: self.size,
                ops: &mut self.ops,
            };
            draw(&mut canvas)
        }
    }

    struct HudClientHost {
        hud_mode: HudMode,
        gui_ticks: i32,
        status_heights: Cell<[i32; 2]>,
    }

    impl HudClientHost {
        fn new() -> Self {
            Self {
                hud_mode: HudMode::AllVisible,
                gui_ticks: 1,
                status_heights: Cell::new([39, 39]),
            }
        }
    }

    impl mod_api::Host for HudClientHost {}
    impl mod_api::Backend for HudClientHost {}
    impl mod_api::ClientHost for HudClientHost {}
    mod_api::impl_host_areas!(HudClientHost);
    mod_api::impl_backend_areas!(HudClientHost);
    mod_api::impl_client_host_areas!(HudClientHost, except(client_view));
    impl mod_api::prelude::ClientViewClientHost for HudClientHost {
        fn hud_mode(&self) -> HudMode {
            self.hud_mode
        }
        fn gui_ticks(&self) -> i32 {
            self.gui_ticks
        }
        fn gui_status_heights(&self) -> Option<[i32; 2]> {
            Some(self.status_heights.get())
        }
        fn set_gui_status_heights(&self, heights: [i32; 2]) -> bool {
            self.status_heights.set(heights);
            true
        }
    }

    #[derive(Default)]
    struct ScriptedHudSource {
        rad: StdMutex<Option<RadiationOverlaySnapshot>>,
        energy: StdMutex<Option<EnergyBarSnapshot>>,
        status: StdMutex<Option<StatusOverlaySnapshot>>,
        hud: StdMutex<Option<HudSnapshot>>,
    }

    impl HudDataSource for ScriptedHudSource {
        fn radiation_overlay(&self, _: &dyn ClientHost) -> Option<RadiationOverlaySnapshot> {
            *self.rad.lock().unwrap()
        }
        fn energy_bar(&self, _: &dyn ClientHost) -> Option<EnergyBarSnapshot> {
            *self.energy.lock().unwrap()
        }
        fn status_overlay(&self, _: &dyn ClientHost) -> Option<StatusOverlaySnapshot> {
            self.status.lock().unwrap().clone()
        }
        fn mekanism_hud(&self, _: &dyn ClientHost) -> Option<HudSnapshot> {
            self.hud.lock().unwrap().clone()
        }
    }

    // ClientRegistration.java:274-281, GuiBar.java:22, GuiHorizontalPowerBar.java:15, HUDRenderer.java:35-180.
    #[test]
    fn register_gui_layers_installs_all_four_layers_and_draws_configured_sprites_and_colours() {
        let source = Arc::new(ScriptedHudSource::default());
        let state = Arc::new(HudLayersState::new());
        let mut reg = RecordingLayerRegistrar::default();
        assert!(register_gui_layers(
            &mut reg,
            Arc::clone(&source) as Arc<dyn HudDataSource>,
            Arc::clone(&state),
        ));

        let registered: Vec<(&str, &GuiLayerPlacement)> = reg
            .layers
            .iter()
            .map(|(id, placement, _)| (id.as_str(), placement))
            .collect();
        assert_eq!(
            registered,
            vec![
                (LAYER_RADIATION_OVERLAY, &GuiLayerPlacement::BelowAll),
                (
                    LAYER_ENERGY_LEVEL,
                    &GuiLayerPlacement::Above(ANCHOR_ARMOR_LEVEL.to_owned())
                ),
                (
                    LAYER_STATUS_OVERLAY,
                    &GuiLayerPlacement::Above(ANCHOR_SELECTED_ITEM_NAME.to_owned())
                ),
                (
                    LAYER_HUD,
                    &GuiLayerPlacement::Above(ANCHOR_SUBTITLE_OVERLAY.to_owned())
                ),
            ]
        );

        let host = HudClientHost::new();

        // 1. Energy level bar uses actual `mekanism:bar/base` + `mekanism:bar/horizontal_power`
        //    and shifts `leftHeight` from 39 to 47 (`MekaSuitEnergyLevel.java:47-54`).
        *source.energy.lock().unwrap() = Some(EnergyBarSnapshot {
            can_hurt_player: true,
            enabled: true,
            stored: 50_000,
            capacity: 100_000,
        });
        let mut draw = RecordingDraw::new(320.0, 240.0);
        (reg.layers[1].2)(&host, &mut draw);
        assert_eq!(
            draw.ops,
            vec![
                DrawOp::SpriteWhole(ENERGY_BAR_SPRITE.to_owned(), [69.0, 203.0, 81.0, 6.0], None),
                DrawOp::SpriteWhole(
                    ENERGY_FILL_SPRITE.to_owned(),
                    [70.0, 204.0, 40.0, 4.0],
                    None
                ),
            ]
        );
        assert_eq!(host.status_heights.get(), [47, 39]);

        // Removing armor (capacity == 0) draws nothing and leaves status heights untouched.
        *source.energy.lock().unwrap() = Some(EnergyBarSnapshot {
            can_hurt_player: true,
            enabled: true,
            stored: 0,
            capacity: 0,
        });
        let mut empty_draw = RecordingDraw::new(320.0, 240.0);
        (reg.layers[1].2)(&host, &mut empty_draw);
        assert!(empty_draw.ops.is_empty());
        assert_eq!(host.status_heights.get(), [47, 39]);

        // 2. MekaSuit HUD draws worn equipment text (scaled) + energy icons + module elements
        //    using live configured HUD colours & opacity (`HUDElement.java:41-59`).
        let custom_colours = HudColours::from_config(0x112233, 0x445566, 0x778899, 0.5);
        assert_eq!(custom_colours.regular, 0x8011_2233);
        assert_eq!(custom_colours.warning, 0x8044_5566);
        assert_eq!(custom_colours.danger, 0x8077_8899);

        *source.hud.lock().unwrap() = Some(HudSnapshot {
            visible: true,
            hud_scale: 0.6,
            reverse_hud: false,
            text_groups: vec![vec![Text::literal("Scuba Tank: 100%")]],
            mekasuit_helmet_worn: true,
            hud_opacity: 0.5,
            hud_jitter: 6.0,
            hud_colours: custom_colours,
            energy_icons: vec![(0, 0.75), (1, 0.15), (4, 0.05)],
            module_elements: vec![ModuleHudEntry {
                icon: "mekanism:hud/jetpack_normal".to_owned(),
                text: Text::literal("50%"),
                color: HudColor::Regular,
            }],
            subtitles_width: 0.0,
            head_yaw: 0.0,
            pitch: 0.0,
            game_time: 10,
            runs_normally: true,
        });
        let mut hud_draw = RecordingDraw::new(320.0, 240.0);
        (reg.layers[3].2)(&host, &mut hud_draw);

        // Text HUD applied `PoseOp::Scale(0.6, 0.6)` before drawing the scuba line.
        assert!(
            hud_draw
                .ops
                .contains(&DrawOp::CanvasScope(vec![PoseOp::Scale(0.6, 0.6)]))
        );
        // Helmet icon at 75% uses regular colour, chest at 15% warning, tool at 5% danger.
        assert!(hud_draw.ops.contains(&DrawOp::CanvasSprite(
            "mekanism:hud/mekasuit_helmet".to_owned(),
            [10.0, 10.0, 16.0, 16.0],
            0x8011_2233,
            Blend::Textured,
        )));
        assert!(hud_draw.ops.contains(&DrawOp::CanvasSprite(
            "mekanism:hud/mekasuit_chest".to_owned(),
            [58.0, 10.0, 16.0, 16.0],
            0x8044_5566,
            Blend::Textured,
        )));
        assert!(hud_draw.ops.contains(&DrawOp::CanvasSprite(
            "mekanism:hud/mekatool".to_owned(),
            [106.0, 10.0, 16.0, 16.0],
            0x8077_8899,
            Blend::Textured,
        )));
        assert!(hud_draw.ops.contains(&DrawOp::CanvasSprite(
            "mekanism:hud/jetpack_normal".to_owned(),
            [288.0, 230.0, 16.0, 16.0],
            0x8011_2233,
            Blend::Textured,
        )));

        // 3. Removing the helmet suppresses energy/module HUD icons while keeping text HUD.
        source
            .hud
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .mekasuit_helmet_worn = false;
        let mut no_helmet_draw = RecordingDraw::new(320.0, 240.0);
        (reg.layers[3].2)(&host, &mut no_helmet_draw);
        assert!(
            !no_helmet_draw
                .ops
                .iter()
                .any(|op| matches!(op, DrawOp::CanvasSprite(..)))
        );
        assert!(
            no_helmet_draw
                .ops
                .iter()
                .any(|op| matches!(op, DrawOp::CanvasText(..)))
        );

        // 4. Opacity below 0.05 hides MekaSuit HUD icons (`HUDRenderer.java:54-56`).
        {
            let mut guard = source.hud.lock().unwrap();
            let snap = guard.as_mut().unwrap();
            snap.mekasuit_helmet_worn = true;
            snap.hud_opacity = 0.04;
        }
        let mut hidden_draw = RecordingDraw::new(320.0, 240.0);
        (reg.layers[3].2)(&host, &mut hidden_draw);
        assert!(
            !hidden_draw
                .ops
                .iter()
                .any(|op| matches!(op, DrawOp::CanvasSprite(..)))
        );
    }

    // RadiationOverlay.java:25-52, MekanismStatusOverlay.java:28-68.
    #[test]
    fn radiation_and_status_overlays_step_once_per_gui_tick_and_reset_cleanly() {
        let source = Arc::new(ScriptedHudSource::default());
        let state = Arc::new(HudLayersState::new());
        *source.rad.lock().unwrap() = Some(RadiationOverlaySnapshot {
            radiation_enabled: true,
            playing_mode: true,
            scaled_dose_severity: 1.0,
            baseline_radiation: 0.000_000_1,
        });
        *source.status.lock().unwrap() = Some(StatusOverlaySnapshot {
            eligible: true,
            can_hurt_player: true,
            overlay_message_visible: false,
            scroll_text: Some(Text::literal("Mode: Normal")),
        });
        state.set_status_timer();
        assert_eq!(state.status_timer(), STATUS_TIMER);

        let mut host = HudClientHost::new();
        host.gui_ticks = 5;
        let mut draw = RecordingDraw::new(320.0, 240.0);
        draw_radiation_overlay_layer(&host, &mut draw, source.as_ref(), &state);
        assert_eq!(state.prev_radiation(), 0.01);
        assert_eq!(draw.ops.len(), 1);
        // Same gui_tick does not advance prev_radiation a second time.
        draw_radiation_overlay_layer(&host, &mut draw, source.as_ref(), &state);
        assert_eq!(state.prev_radiation(), 0.01);
        // Next gui_tick advances by another 0.01.
        host.gui_ticks = 6;
        draw_radiation_overlay_layer(&host, &mut draw, source.as_ref(), &state);
        assert!((state.prev_radiation() - 0.02).abs() < 1e-12);
        // Reset returns prev_radiation to 0.
        state.reset_radiation();
        assert_eq!(state.prev_radiation(), 0.0);

        // Status overlay decrements once per gui_tick.
        let mut status_draw = RecordingDraw::new(320.0, 240.0);
        draw_status_overlay_layer(&host, &mut status_draw, source.as_ref(), &state);
        assert_eq!(state.status_timer(), STATUS_TIMER - 1);
        assert_eq!(status_draw.ops.len(), 1);
        draw_status_overlay_layer(&host, &mut status_draw, source.as_ref(), &state);
        assert_eq!(state.status_timer(), STATUS_TIMER - 1);
        host.gui_ticks = 7;
        draw_status_overlay_layer(&host, &mut status_draw, source.as_ref(), &state);
        assert_eq!(state.status_timer(), STATUS_TIMER - 2);
    }
}
