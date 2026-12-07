// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The saved progress of one process (`ProgressRecipeCacheLookupMonitor`, one per cache index).
//!
//! A simple machine's monitor is package C3's `ProgressMonitor`, which keeps the counter in the
//! tile state's single `progress` field. A factory has one per process and saves each under its own
//! `cache<i>.progress`, so the counter cannot live in one shared field: this is the same monitor,
//! indexed.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `ProgressRecipeCacheLookupMonitor.operatingTicks` | [`ProcessMonitor::saved_operating_ticks`] |
//! | `setOperatingTicksChanged(operatingTicks -> this.operatingTicks = …)` | [`ProcessMonitor::apply`] |
//! | `inheritSavedOperatingTicks` | [`ProcessMonitor::inherit_saved_operating_ticks`] |
//! | `saveAdditional` inside `output.child("cache" + i)` | [`ProcessMonitor::save`] |

use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::cache::CachedRecipe;
use mekanism_tile::prefab::recipe::{
    OperatingTicks, operating_ticks, read_operating_ticks, store_operating_ticks,
};
use mod_api::{Compound, JavaString, Tag};

/// The saved operating ticks of one recipe cache (`ProgressRecipeCacheLookupMonitor`).
pub struct ProcessMonitor {
    /// `operatingTicks`: what the save reads, kept current by [`Self::persist`].
    saved: i32,
    /// The live counter the cached recipe writes, so a menu can read it without a lock.
    counter: OperatingTicks,
}

impl ProcessMonitor {
    /// A monitor that has run nothing.
    pub fn new() -> Self {
        Self {
            saved: 0,
            counter: operating_ticks(),
        }
    }

    /// `getSavedOperatingTicks(cacheIndex)`.
    pub const fn saved_operating_ticks(&self) -> i32 {
        self.saved
    }

    /// `inheritSavedOperatingTicks`: the value a load read.
    pub fn inherit_saved_operating_ticks(&mut self, operating_ticks: i32) {
        self.saved = operating_ticks;
        store_operating_ticks(&self.counter, operating_ticks);
    }

    /// Sets what `setOperatingTicksChanged` runs: the counter the menu reads.
    pub fn apply<R: MekanismRecipe + 'static>(&self, recipe: &mut dyn CachedRecipe<R>) {
        let counter = self.counter.clone();
        recipe
            .core_mut()
            .set_operating_ticks_changed(move |ticks| store_operating_ticks(&counter, ticks));
    }

    /// The live counter (`operatingTicksAsSyncable`).
    pub fn read(&self) -> i32 {
        read_operating_ticks(&self.counter)
    }

    /// The live counter as a handle a `'static` closure can read, for a screen's progress arrow
    /// (`operatingTicksAsSyncable`'s supplier).
    pub fn handle(&self) -> OperatingTicks {
        self.counter.clone()
    }

    /// Copies the live counter into the saved field, before a save or a sync.
    pub fn persist(&mut self) {
        self.saved = self.read();
    }

    /// `saveAdditional`: `progress` inside this cache's compound.
    pub fn save(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::PROGRESS),
            Tag::Int(self.saved),
        );
    }

    /// `loadAdditional`: `progress`, defaulting to zero when the key is missing (`getIntOr`).
    pub fn load(&mut self, tag: &Compound) {
        let progress = match tag.get(&JavaString::from(
            mekanism_api::serialization_constants::PROGRESS,
        )) {
            Some(Tag::Int(progress)) => *progress,
            _ => 0,
        };
        self.inherit_saved_operating_ticks(progress);
    }
}

impl Default for ProcessMonitor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saved_progress_round_trips_through_a_cache_compound() {
        let mut monitor = ProcessMonitor::new();
        monitor.inherit_saved_operating_ticks(77);
        assert_eq!(monitor.saved_operating_ticks(), 77);
        assert_eq!(monitor.read(), 77);

        // What the cached recipe reports is what a save keeps, once the tick persists it.
        store_operating_ticks(&monitor.counter, 90);
        monitor.persist();
        let mut tag = Compound::new();
        monitor.save(&mut tag);
        assert!(matches!(
            tag.get(&JavaString::from("progress")),
            Some(Tag::Int(90))
        ));

        let mut loaded = ProcessMonitor::new();
        loaded.load(&tag);
        assert_eq!(loaded.saved_operating_ticks(), 90);
        // A compound without `progress` reads zero (`getIntOr(.., 0)`).
        let mut empty = ProcessMonitor::new();
        empty.inherit_saved_operating_ticks(12);
        empty.load(&Compound::new());
        assert_eq!(empty.saved_operating_ticks(), 0);
    }
}
