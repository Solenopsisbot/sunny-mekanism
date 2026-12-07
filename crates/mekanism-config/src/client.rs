// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Client configuration (`mekanism.common.config.ClientConfig`, `Mekanism/client.toml`).

use crate::spec::{BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType};
use crate::translation::MekanismConfigTranslations as T;
use crate::types::{
    ListSortType, QIO_SLOTS_X_MAX, QIO_SLOTS_X_MIN, QIO_SLOTS_Y_MAX, QIO_SLOTS_Y_MIN,
    SortDirection, WindowPosition, WindowType,
};
use crate::value::{CachedBooleanValue, CachedEnumValue, CachedFloatValue, CachedIntValue};
use std::collections::HashMap;

/// Persisted cached position for one popup window (`SelectedWindowData.CachedWindowPosition`).
#[derive(Clone, Debug)]
pub struct CachedWindowPosition {
    pub x: CachedIntValue,
    pub y: CachedIntValue,
    pub pinned: Option<CachedBooleanValue>,
}

impl CachedWindowPosition {
    /// Returns the current [`WindowPosition`] snapshot.
    pub fn snapshot(&self) -> WindowPosition {
        WindowPosition {
            x: self.x.get(),
            y: self.y.get(),
            pinned: self.pinned.as_ref().is_some_and(CachedBooleanValue::get),
        }
    }
}

/// Client-only configuration (`Mekanism/client.toml`, `ConfigKind::Client`).
pub struct ClientConfig {
    spec: BuiltConfigSpec,

    pub white_radial_text: CachedBooleanValue,
    pub energy_color: CachedIntValue,
    pub allow_mode_scroll: CachedBooleanValue,

    pub opaque_transmitters: CachedBooleanValue,
    pub ber_range: CachedIntValue,

    pub base_sound_volume: CachedFloatValue,
    pub enable_player_sounds: CachedBooleanValue,
    pub enable_machine_sounds: CachedBooleanValue,

    pub enable_multiblock_formation_particles: CachedBooleanValue,
    pub machine_effects: CachedBooleanValue,
    pub radiation_particle_radius: CachedIntValue,
    pub radiation_particle_count: CachedIntValue,
    pub render_magnetic_attraction_particles: CachedBooleanValue,
    pub render_tool_aoe_particles: CachedBooleanValue,

    pub enable_hud: CachedBooleanValue,
    pub hud_scale: CachedFloatValue,
    pub reverse_hud: CachedBooleanValue,
    pub hud_opacity: CachedFloatValue,
    pub hud_color: CachedIntValue,
    pub hud_warning_color: CachedIntValue,
    pub hud_danger_color: CachedIntValue,
    pub hud_jitter: CachedFloatValue,
    pub hud_compass_enabled: CachedBooleanValue,
    pub hud_avoid_sound_subtitle_overlay: CachedBooleanValue,
    pub hud_render_meka_suit_energy_bar: CachedBooleanValue,

    pub qio_item_viewer_sort_type: CachedEnumValue<ListSortType>,
    pub qio_item_viewer_sort_direction: CachedEnumValue<SortDirection>,
    pub qio_item_viewer_slots_x: CachedIntValue,
    pub qio_item_viewer_slots_y: CachedIntValue,
    pub qio_auto_focus_search_bar: CachedBooleanValue,
    pub qio_rejects_to_inventory: CachedBooleanValue,

    pub last_window_positions: HashMap<String, CachedWindowPosition>,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientConfig {
    /// Builds a fresh `ClientConfig` with all Mekanism defaults.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        builder.push(&T::ClientAccessibility, "accessibility");
        let white_radial_text =
            builder.define_bool(&T::ClientWhiteRadialText, "whiteRadialText", false);
        let opaque_transmitters = builder.game_restart().define_bool(
            &T::ClientOpaqueTransmitters,
            "opaqueTransmitters",
            false,
        );
        let allow_mode_scroll =
            builder.define_bool(&T::ClientScrollModeChange, "allowModeScroll", true);
        builder.pop();

        builder.push(&T::ClientSounds, "sounds");
        let base_sound_volume =
            builder.define_float_in_range(&T::ClientBaseSoundVolume, "baseVolume", 1.0, 0.0, 10.0);
        let enable_player_sounds =
            builder.define_bool(&T::ClientPlayerSoundsEnabled, "enablePlayer", true);
        let enable_machine_sounds =
            builder.define_bool(&T::ClientMachineSoundsEnabled, "enableMachine", true);
        builder.pop();

        builder.push(&T::ClientRendering, "rendering");
        let energy_color = builder.define_int(&T::ClientEnergyColor, "energyColor", 0x3CFE9A);
        let ber_range =
            builder.define_int_in_range(&T::ClientBeRenderRange, "berRange", 256, 1, 1_024);

        builder.push(&T::ClientParticle, "particle");
        let enable_multiblock_formation_particles = builder.define_bool(
            &T::ClientParticleMultiblockFormation,
            "multiblockFormation",
            true,
        );
        let machine_effects =
            builder.define_bool(&T::ClientParticleMachineEffects, "machineEffects", true);
        let radiation_particle_radius = builder.define_int_in_range(
            &T::ClientParticleRadiationRadius,
            "radiationParticleRadius",
            30,
            2,
            64,
        );
        let radiation_particle_count = builder.define_int_in_range(
            &T::ClientParticleRadiationCount,
            "radiationParticleCount",
            100,
            0,
            1_000,
        );
        let render_magnetic_attraction_particles = builder.define_bool(
            &T::ClientParticleMagneticAttraction,
            "magneticAttraction",
            true,
        );
        let render_tool_aoe_particles =
            builder.define_bool(&T::ClientParticleToolAoe, "toolAOE", true);
        builder.pop();
        builder.pop(); // pop rendering

        builder.push(&T::ClientHud, "hud");
        let enable_hud = builder.define_bool(&T::ClientHudEnabled, "enabled", true);
        let hud_scale = builder.define_float_in_range(&T::ClientHudScale, "scale", 0.6, 0.25, 1.0);
        let reverse_hud = builder.define_bool(&T::ClientHudReverse, "reverse", false);
        let hud_opacity =
            builder.define_float_in_range(&T::ClientHudOpacity, "opacity", 0.4, 0.0, 1.0);
        let hud_color =
            builder.define_int_in_range(&T::ClientHudColor, "color", 0x40F5F0, 0, 0xFFFFFF);
        let hud_warning_color = builder.define_int_in_range(
            &T::ClientHudColorWarning,
            "warningColor",
            0xFFDD4F,
            0,
            0xFFFFFF,
        );
        let hud_danger_color = builder.define_int_in_range(
            &T::ClientHudColorDanger,
            "dangerColor",
            0xFF383C,
            0,
            0xFFFFFF,
        );
        let hud_jitter =
            builder.define_float_in_range(&T::ClientHudJitter, "jitter", 6.0, 1.0, 100.0);
        let hud_compass_enabled =
            builder.define_bool(&T::ClientHudCompass, "mekaSuitHelmetCompass", true);
        let hud_avoid_sound_subtitle_overlay = builder.define_bool(
            &T::ClientHudSubtitleAvoid,
            "avoidSoundSubtitleOverlap",
            true,
        );
        let hud_render_meka_suit_energy_bar = builder.define_bool(
            &T::ClientHudMekaSuitEnergyBar,
            "renderMekaSuitEnergyBar",
            true,
        );
        builder.pop();

        builder.push(&T::ClientQio, "qio");
        let qio_item_viewer_sort_type =
            builder.define_enum(&T::ClientQioSortType, "sortType", ListSortType::Name);
        let qio_item_viewer_sort_direction = builder.define_enum(
            &T::ClientQioSortDirection,
            "sortDirection",
            SortDirection::Ascending,
        );
        let qio_item_viewer_slots_x = builder.define_int_in_range(
            &T::ClientQioSlotsX,
            "slotsWide",
            8,
            QIO_SLOTS_X_MIN,
            QIO_SLOTS_X_MAX,
        );
        let qio_item_viewer_slots_y = builder.define_int_in_range(
            &T::ClientQioSlotsY,
            "slotsTall",
            4,
            QIO_SLOTS_Y_MIN,
            QIO_SLOTS_Y_MAX,
        );
        let qio_auto_focus_search_bar =
            builder.define_bool(&T::ClientQioAutoFocus, "autoFocusSearchBar", true);
        let qio_rejects_to_inventory =
            builder.define_bool(&T::ClientQioRejectsDestination, "rejectsToInventory", false);
        builder.pop();

        let mut last_window_positions = HashMap::new();
        builder.push(&T::ClientLastWindowPositions, "window");
        for window_type in WindowType::ALL {
            for save_data in window_type.save_paths() {
                builder.push(&save_data, save_data.save_path.clone());
                let x = builder.define_int(&T::ClientLastWindowPositionsX, "x", i32::MAX);
                let y = builder.define_int(&T::ClientLastWindowPositionsY, "y", i32::MAX);
                let pinned = if window_type.can_pin() {
                    Some(builder.define_bool(&T::ClientLastWindowPositionsPinned, "pinned", false))
                } else {
                    None
                };
                last_window_positions
                    .insert(save_data.save_path, CachedWindowPosition { x, y, pinned });
                builder.pop();
            }
        }
        builder.pop();

        Self {
            spec: builder.build(),
            white_radial_text,
            energy_color,
            allow_mode_scroll,
            opaque_transmitters,
            ber_range,
            base_sound_volume,
            enable_player_sounds,
            enable_machine_sounds,
            enable_multiblock_formation_particles,
            machine_effects,
            radiation_particle_radius,
            radiation_particle_count,
            render_magnetic_attraction_particles,
            render_tool_aoe_particles,
            enable_hud,
            hud_scale,
            reverse_hud,
            hud_opacity,
            hud_color,
            hud_warning_color,
            hud_danger_color,
            hud_jitter,
            hud_compass_enabled,
            hud_avoid_sound_subtitle_overlay,
            hud_render_meka_suit_energy_bar,
            qio_item_viewer_sort_type,
            qio_item_viewer_sort_direction,
            qio_item_viewer_slots_x,
            qio_item_viewer_slots_y,
            qio_auto_focus_search_bar,
            qio_rejects_to_inventory,
            last_window_positions,
        }
    }

    /// Updates a persisted window position and returns `true` if any value changed
    /// (`SelectedWindowData#updateLastPosition`). Call [`MekanismConfigFile::save`] after a change.
    pub fn update_window_position(
        &self,
        window_type: WindowType,
        extra_data: u8,
        x: i32,
        y: i32,
        pinned: bool,
    ) -> bool {
        let Some(save_name) = window_type.save_name(extra_data) else {
            return false;
        };
        let Some(pos) = self.last_window_positions.get(&save_name) else {
            return false;
        };
        let mut changed = false;
        if pos.x.get() != x {
            pos.x.set(x);
            changed = true;
        }
        if pos.y.get() != y {
            pos.y.set(y);
            changed = true;
        }
        if let Some(cached_pinned) = &pos.pinned
            && cached_pinned.get() != pinned
        {
            cached_pinned.set(pinned);
            changed = true;
        }
        changed
    }

    /// Reads the last saved [`WindowPosition`] for `(window_type, extra_data)`
    /// (`SelectedWindowData#getLastPosition`).
    pub fn last_window_position(&self, window_type: WindowType, extra_data: u8) -> WindowPosition {
        window_type
            .save_name(extra_data)
            .and_then(|name| self.last_window_positions.get(&name))
            .map(CachedWindowPosition::snapshot)
            .unwrap_or_default()
    }
}

impl MekanismConfigFile for ClientConfig {
    fn file_name(&self) -> &'static str {
        "client"
    }

    fn translation(&self) -> &'static str {
        "Client Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Client
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}
