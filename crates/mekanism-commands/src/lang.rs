// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The translation keys `mekanism.common.command` and `mekanism.common.advancements` use
//! (`MekanismLang`'s command entries plus the generic and structure keys they pass).
//!
//! Every key is exactly the one in `assets/mekanism/lang/en_us.json` (10.8.0), so Mekanism's own
//! language files translate these commands unchanged. Package A7 owns the complete
//! `MekanismLang` table; this crate keeps the subset its own strings need, as the other port
//! crates do.

use mekanism_api::text::{HasTranslationKey, LangEntry};

/// One `MekanismLang` entry this crate translates (`MekanismLang.java:186-224`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CmdLang {
    // Chunk watching
    ChunkWatch,
    ChunkWatchNamed,
    ChunkUnwatch,
    ChunkUnwatchNamed,
    ChunkClear,
    ChunkFlush,
    ChunkLoaded,
    ChunkLoadedNamed,
    ChunkUnloaded,
    ChunkUnloadedNamed,
    ChunkTicketLevelChanged,
    ChunkTicketLevelChangedNamed,
    ErrorNotWatched,
    // Debug and test setup
    Debug,
    TestRules,
    // Give gear
    GiveGearSuccessSingle,
    GiveGearSuccessMultiple,
    ErrorGearNoContainers,
    // Teleport
    Tp,
    Tpop,
    ErrorTpopEmpty,
    // Structure building
    BuildRemoved,
    BuildBuilt,
    BuildBuiltEmpty,
    ErrorBuildMiss,
    // Radiation
    RadiationAdd,
    RadiationAddEntity,
    RadiationAddEntityTarget,
    RadiationAddEntityTargetMultiple,
    RadiationGet,
    RadiationClear,
    RadiationClearEntity,
    RadiationClearEntityMultiple,
    RadiationReduce,
    RadiationReduceTarget,
    RadiationRemoveAll,
    // Retrogen
    RetrogenChunkQueued,
    ErrorRetrogenDisabled,
    ErrorRetrogenFailure,
    // Generic formatting the feedback above passes through
    GenericWithComma,
    GenericBlockPos,
    // Names of the multiblocks `/mek build` places (`Mekanism.java:313-317`)
    Boiler,
    Matrix,
    DynamicTank,
    EvaporationPlant,
    Sps,
}

impl CmdLang {
    /// Every entry, in declaration order.
    pub const ALL: [Self; 46] = [
        Self::ChunkWatch,
        Self::ChunkWatchNamed,
        Self::ChunkUnwatch,
        Self::ChunkUnwatchNamed,
        Self::ChunkClear,
        Self::ChunkFlush,
        Self::ChunkLoaded,
        Self::ChunkLoadedNamed,
        Self::ChunkUnloaded,
        Self::ChunkUnloadedNamed,
        Self::ChunkTicketLevelChanged,
        Self::ChunkTicketLevelChangedNamed,
        Self::ErrorNotWatched,
        Self::Debug,
        Self::TestRules,
        Self::GiveGearSuccessSingle,
        Self::GiveGearSuccessMultiple,
        Self::ErrorGearNoContainers,
        Self::Tp,
        Self::Tpop,
        Self::ErrorTpopEmpty,
        Self::BuildRemoved,
        Self::BuildBuilt,
        Self::BuildBuiltEmpty,
        Self::ErrorBuildMiss,
        Self::RadiationAdd,
        Self::RadiationAddEntity,
        Self::RadiationAddEntityTarget,
        Self::RadiationAddEntityTargetMultiple,
        Self::RadiationGet,
        Self::RadiationClear,
        Self::RadiationClearEntity,
        Self::RadiationClearEntityMultiple,
        Self::RadiationReduce,
        Self::RadiationReduceTarget,
        Self::RadiationRemoveAll,
        Self::RetrogenChunkQueued,
        Self::ErrorRetrogenDisabled,
        Self::ErrorRetrogenFailure,
        Self::GenericWithComma,
        Self::GenericBlockPos,
        Self::Boiler,
        Self::Matrix,
        Self::DynamicTank,
        Self::EvaporationPlant,
        Self::Sps,
    ];

    /// Exact Minecraft language key (`{type}.mekanism.{path}`).
    pub const fn key(self) -> &'static str {
        match self {
            Self::ChunkWatch => "command.mekanism.chunk.watch",
            Self::ChunkWatchNamed => "command.mekanism.chunk.watch.named",
            Self::ChunkUnwatch => "command.mekanism.chunk.unwatch",
            Self::ChunkUnwatchNamed => "command.mekanism.chunk.unwatch.named",
            Self::ChunkClear => "command.mekanism.chunk.clear",
            Self::ChunkFlush => "command.mekanism.chunk.flush",
            Self::ChunkLoaded => "command.mekanism.chunk.loaded",
            Self::ChunkLoadedNamed => "command.mekanism.chunk.loaded.named",
            Self::ChunkUnloaded => "command.mekanism.chunk.unloaded",
            Self::ChunkUnloadedNamed => "command.mekanism.chunk.unloaded.named",
            Self::ChunkTicketLevelChanged => "command.mekanism.chunk.ticket_level_changed",
            Self::ChunkTicketLevelChangedNamed => {
                "command.mekanism.chunk.ticket_level_changed.named"
            }
            Self::ErrorNotWatched => "command.mekanism.error.watch.not_watched",
            Self::Debug => "command.mekanism.debug",
            Self::TestRules => "command.mekanism.testrules",
            Self::GiveGearSuccessSingle => "command.mekanism.give_gear.success.single",
            Self::GiveGearSuccessMultiple => "command.mekanism.give_gear.success.multiple",
            Self::ErrorGearNoContainers => "command.mekanism.give_gear.no_containers",
            Self::Tp => "command.mekanism.tp",
            Self::Tpop => "command.mekanism.tpop",
            Self::ErrorTpopEmpty => "command.mekanism.error.tpop.empty",
            Self::BuildRemoved => "command.mekanism.build.removed",
            Self::BuildBuilt => "command.mekanism.build.built",
            Self::BuildBuiltEmpty => "command.mekanism.build.built.empty",
            Self::ErrorBuildMiss => "command.mekanism.error.build.miss",
            Self::RadiationAdd => "command.mekanism.radiation.add",
            Self::RadiationAddEntity => "command.mekanism.radiation.add_entity",
            Self::RadiationAddEntityTarget => "command.mekanism.radiation.add_entity.target",
            Self::RadiationAddEntityTargetMultiple => {
                "command.mekanism.radiation.add_entity.target.multiple"
            }
            Self::RadiationGet => "command.mekanism.radiation.get",
            Self::RadiationClear => "command.mekanism.radiation.clear",
            Self::RadiationClearEntity => "command.mekanism.radiation.clear.entity",
            Self::RadiationClearEntityMultiple => {
                "command.mekanism.radiation.clear.entity.multiple"
            }
            Self::RadiationReduce => "command.mekanism.radiation.reduce",
            Self::RadiationReduceTarget => "command.mekanism.radiation.reduce.target",
            Self::RadiationRemoveAll => "command.mekanism.radiation.remove_all",
            Self::RetrogenChunkQueued => "command.mekanism.retrogen.chunk_queued",
            Self::ErrorRetrogenDisabled => "command.mekanism.error.retrogen.disabled",
            Self::ErrorRetrogenFailure => "command.mekanism.error.retrogen.failure",
            Self::GenericWithComma => "generic.mekanism.with_comma",
            Self::GenericBlockPos => "generic.mekanism.block_pos",
            Self::Boiler => "boiler.mekanism.thermoelectric_boiler",
            Self::Matrix => "matrix.mekanism.induction_matrix",
            Self::DynamicTank => "gui.mekanism.dynamic_tank",
            Self::EvaporationPlant => "evaporation.mekanism.evaporation_plant",
            Self::Sps => "sps.mekanism.sps",
        }
    }
}

impl HasTranslationKey for CmdLang {
    fn translation_key(&self) -> &str {
        self.key()
    }
}

impl LangEntry for CmdLang {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// The keys this crate needs, as `assets/mekanism/lang/en_us.json` spells them.
    const EN_US: [&str; 41] = [
        "command.mekanism.chunk.watch",
        "command.mekanism.chunk.watch.named",
        "command.mekanism.chunk.unwatch",
        "command.mekanism.chunk.unwatch.named",
        "command.mekanism.chunk.clear",
        "command.mekanism.chunk.flush",
        "command.mekanism.chunk.loaded",
        "command.mekanism.chunk.loaded.named",
        "command.mekanism.chunk.unloaded",
        "command.mekanism.chunk.unloaded.named",
        "command.mekanism.chunk.ticket_level_changed",
        "command.mekanism.chunk.ticket_level_changed.named",
        "command.mekanism.error.watch.not_watched",
        "command.mekanism.debug",
        "command.mekanism.testrules",
        "command.mekanism.give_gear.success.single",
        "command.mekanism.give_gear.success.multiple",
        "command.mekanism.give_gear.no_containers",
        "command.mekanism.tp",
        "command.mekanism.tpop",
        "command.mekanism.error.tpop.empty",
        "command.mekanism.build.removed",
        "command.mekanism.build.built",
        "command.mekanism.build.built.empty",
        "command.mekanism.error.build.miss",
        "command.mekanism.radiation.add",
        "command.mekanism.radiation.add_entity",
        "command.mekanism.radiation.add_entity.target",
        "command.mekanism.radiation.add_entity.target.multiple",
        "command.mekanism.radiation.get",
        "command.mekanism.radiation.clear",
        "command.mekanism.radiation.clear.entity",
        "command.mekanism.radiation.clear.entity.multiple",
        "command.mekanism.radiation.reduce",
        "command.mekanism.radiation.reduce.target",
        "command.mekanism.radiation.remove_all",
        "command.mekanism.retrogen.chunk_queued",
        "command.mekanism.error.retrogen.disabled",
        "command.mekanism.error.retrogen.failure",
        "generic.mekanism.with_comma",
        "generic.mekanism.block_pos",
    ];

    #[test]
    fn every_command_key_matches_mekanisms_language_file() {
        let fixture: HashSet<&str> = EN_US.into_iter().collect();
        let mut checked = 0;
        for entry in CmdLang::ALL {
            let key = entry.key();
            if key.starts_with("command.") || key.starts_with("generic.") {
                assert!(fixture.contains(key), "{key} is not in en_us.json");
                checked += 1;
            }
        }
        assert_eq!(checked, EN_US.len(), "a command key went unchecked");
    }

    #[test]
    fn every_entry_has_its_own_key_and_the_structure_names_are_mekanisms() {
        let keys: HashSet<&str> = CmdLang::ALL.into_iter().map(CmdLang::key).collect();
        assert_eq!(keys.len(), CmdLang::ALL.len(), "two entries share a key");
        // `MekanismLang.java`: `BOILER("boiler", "thermoelectric_boiler")`, `MATRIX("matrix",
        // "induction_matrix")`, `DYNAMIC_TANK("gui", "dynamic_tank")`,
        // `EVAPORATION_PLANT("evaporation", "evaporation_plant")`, `SPS("sps", "sps")`.
        assert_eq!(
            CmdLang::Boiler.key(),
            "boiler.mekanism.thermoelectric_boiler"
        );
        assert_eq!(CmdLang::Matrix.key(), "matrix.mekanism.induction_matrix");
        assert_eq!(CmdLang::DynamicTank.key(), "gui.mekanism.dynamic_tank");
        assert_eq!(
            CmdLang::EvaporationPlant.key(),
            "evaporation.mekanism.evaporation_plant"
        );
        assert_eq!(CmdLang::Sps.key(), "sps.mekanism.sps");
    }
}
