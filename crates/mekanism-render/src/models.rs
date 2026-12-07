// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The models the block entity renderers draw (`client/model`): the cache that holds one resolved
//! model per id, resolved once per resource load.
//!
//! Mekanism's `BaseModelCache` registers each JSON model as a standalone model at startup and hands
//! back its baked parts after the bake (`MekanismModelCache.ENERGY_CORE`,
//! `MekanismModelCache.TRANSPORTER_BOX`, …). Sunrise's model API has the same two steps under its
//! own names: a mod declares its standalone models in `Hooks::standalone_models`, and resolves the
//! published handles through [`RenderAssets::model`] in `client_setup` and again in
//! `client_resources_reloaded`.
//!
//! So [`ModelCache`] is Mekanism's map, keyed by [the slots this package draws][Slot]: a
//! `Vec`-free fixed array of handles. A slot that failed to resolve, or a handle a reload made
//! stale, draws nothing and says so once, instead of panicking every frame.
//!
//! # Why the ids are here and the files are not
//!
//! Mekanism's models are data files under `assets/mekanism/models/block/`, carried into the port by
//! `tools/carry_over.py` rather than committed. This module owns the ids and the slots; the mod
//! crate owns the packaging (`docs/carry-over.md`).

use mod_api::{Identifier, ModelError, ModelRef, RenderAssets};

/// A model this package draws: Mekanism's `MekanismModelCache` registrations that E10's renderers
/// use, in a fixed order so a [`ModelCache`] is one array.
///
/// The rest of `MekanismModelCache` is E11's (the MekaSuit and MekaTool OBJ models) or the QIO
/// drives' (E16): an item or block model, not a block entity's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// `block/energy_core`: the spinning core of an energy cube
    /// (`MekanismModelCache.ENERGY_CORE`).
    EnergyCore,
    /// `block/transporter_box`: the coloured box drawn around a stack in a logistical transporter
    /// (`MekanismModelCache.TRANSPORTER_BOX`).
    TransporterBox,
    /// `block/industrial_alarm_active_bulb`: the alarm's lit bulb
    /// (`MekanismModelCache.ALARM_BULB`).
    AlarmBulb,
    /// `block/vibrator_shaft`: a seismic vibrator's shaft (`MekanismModelCache.VIBRATOR_SHAFT`).
    VibratorShaft,
    /// `block/pigment_mixer_shaft`: a pigment mixer's mixer shaft
    /// (`MekanismModelCache.PIGMENT_MIXER_SHAFT`).
    PigmentMixerShaft,
    /// `block/liquifier_blade`: a nutritional liquifier's blade
    /// (`MekanismModelCache.LIQUIFIER_BLADE`).
    LiquifierBlade,
}

impl Slot {
    /// Every slot, in the cache's order.
    pub const ALL: [Self; 6] = [
        Self::EnergyCore,
        Self::TransporterBox,
        Self::AlarmBulb,
        Self::VibratorShaft,
        Self::PigmentMixerShaft,
        Self::LiquifierBlade,
    ];

    /// Its index in [`ModelCache::refs`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The model's path inside `mekanism`, as `MekanismModelCache` registers it
    /// (`Mekanism.rl("block/energy_core")`).
    pub const fn path(self) -> &'static str {
        match self {
            Self::EnergyCore => "block/energy_core",
            Self::TransporterBox => "block/transporter_box",
            Self::AlarmBulb => "block/industrial_alarm_active_bulb",
            Self::VibratorShaft => "block/vibrator_shaft",
            Self::PigmentMixerShaft => "block/pigment_mixer_shaft",
            Self::LiquifierBlade => "block/liquifier_blade",
        }
    }

    /// The model's id, `mekanism:<path>`.
    pub const fn id(self) -> &'static str {
        match self {
            Self::EnergyCore => "mekanism:block/energy_core",
            Self::TransporterBox => "mekanism:block/transporter_box",
            Self::AlarmBulb => "mekanism:block/industrial_alarm_active_bulb",
            Self::VibratorShaft => "mekanism:block/vibrator_shaft",
            Self::PigmentMixerShaft => "mekanism:block/pigment_mixer_shaft",
            Self::LiquifierBlade => "mekanism:block/liquifier_blade",
        }
    }
}

/// One resolved model per [`Slot`], or `None` while it is unresolved.
///
/// The cache is the renderer's own state, so a renderer holds one and reads it each frame: a read
/// is an array index and a `Copy`, never a lookup or a parse.
#[derive(Clone, Debug, Default)]
pub struct ModelCache {
    refs: [Option<ModelRef>; Slot::ALL.len()],
}

impl ModelCache {
    /// An empty cache: every slot unresolved until [`Self::resolve`] runs.
    pub const fn new() -> Self {
        Self {
            refs: [None; Slot::ALL.len()],
        }
    }

    /// Resolves every slot through `host`'s published models.
    ///
    /// Call it in `client_setup` and again in `client_resources_reloaded`, never in a frame: a
    /// resource reload invalidates the old handles. A slot that fails to resolve is cleared, so the
    /// renderer draws nothing rather than a stale model, and the failure is logged with its id.
    pub fn resolve(&mut self, assets: &dyn RenderAssets) {
        for slot in Slot::ALL {
            let id = Identifier::parse(slot.id());
            let resolved = match &id {
                Ok(id) => match assets.model(id) {
                    Ok(model) => Some(model),
                    Err(error) => {
                        log_unresolved(slot, &error);
                        None
                    }
                },
                Err(_) => {
                    log_bad_id(slot);
                    None
                }
            };
            self.refs[slot.index()] = resolved;
        }
    }

    /// The resolved model for `slot`, or `None` when it did not resolve in this resource load.
    pub fn get(&self, slot: Slot) -> Option<ModelRef> {
        self.refs[slot.index()]
    }

    /// How many slots resolved, for a test or a diagnostic.
    pub fn resolved_count(&self) -> usize {
        self.refs.iter().filter(|slot| slot.is_some()).count()
    }

    /// Draws `slot` with `tint` under `draw`'s pose, or nothing when it is unresolved.
    pub fn draw(&self, draw: &mut dyn mod_api::BlockEntityDrawContext, slot: Slot, tint: u32) {
        if let Some(model) = self.get(slot)
            && let Err(error) = draw.model(model, tint)
        {
            log_draw_failure(slot, &error);
        }
    }
}

fn log_unresolved(slot: Slot, error: &ModelError) {
    log::warn!(
        "mekanism: model {} did not resolve ({error:?}); its renderer draws nothing this load",
        slot.id()
    );
}

fn log_bad_id(slot: Slot) {
    log::warn!("mekanism: model id {} is not a valid identifier", slot.id());
}

fn log_draw_failure(slot: Slot, error: &ModelError) {
    log::debug!(
        "mekanism: model {} could not be drawn ({error:?})",
        slot.id()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_slot_has_a_mekanism_block_model_id() {
        for slot in Slot::ALL {
            assert!(slot.id().starts_with("mekanism:"));
            assert_eq!(slot.id(), format!("mekanism:{}", slot.path()));
            // `MekanismModelCache` registers every one of these as `block/...`.
            assert!(slot.path().starts_with("block/"));
        }
        // The order is the array's, so an index is stable across builds.
        for (index, slot) in Slot::ALL.iter().enumerate() {
            assert_eq!(slot.index(), index);
        }
    }

    #[test]
    fn a_fresh_cache_holds_nothing() {
        let cache = ModelCache::new();
        assert_eq!(cache.resolved_count(), 0);
        for slot in Slot::ALL {
            assert!(cache.get(slot).is_none());
        }
    }
}
