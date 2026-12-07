// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The generators' sound events (`GeneratorsSounds`) and the `AttributeSound` each generator's
//! block type carries.
//!
//! Sunrise reads custom sounds from `assets/<namespace>/sounds.json`, so a sound needs no startup
//! registration: the handle is its [`SoundEventKey`], which is what a block type's
//! [`AttributeSound`] holds.

use crate::ids;
use mekanism_blocks::attribute::types::AttributeSound;
use mod_api::SoundEventKey;

/// The [`SoundEventKey`] of the sound `path` (`SoundEventDeferredRegister.register`).
pub fn sound_key(path: &str) -> SoundEventKey {
    SoundEventKey::parse(&ids::sound_id(path)).expect("a generators sound id is a valid key")
}

/// `GeneratorsSounds.HEAT_GENERATOR`.
pub fn heat_generator() -> SoundEventKey {
    sound_key(ids::HEAT_GENERATOR_SOUND)
}

/// `GeneratorsSounds.SOLAR_GENERATOR`.
pub fn solar_generator() -> SoundEventKey {
    sound_key(ids::SOLAR_GENERATOR_SOUND)
}

/// `GeneratorsSounds.WIND_GENERATOR`.
pub fn wind_generator() -> SoundEventKey {
    sound_key(ids::WIND_GENERATOR_SOUND)
}

/// `GeneratorsSounds.BIO_GENERATOR`.
pub fn bio_generator() -> SoundEventKey {
    sound_key(ids::BIO_GENERATOR_SOUND)
}

/// `GeneratorsSounds.GAS_BURNING_GENERATOR`.
pub fn gas_burning_generator() -> SoundEventKey {
    sound_key(ids::GAS_BURNING_GENERATOR_SOUND)
}

/// `GeneratorsSounds.FISSION_REACTOR`.
pub fn fission_reactor() -> SoundEventKey {
    sound_key(ids::FISSION_REACTOR_SOUND)
}

/// `GeneratorsSounds.FUSION_REACTOR`.
pub fn fusion_reactor() -> SoundEventKey {
    sound_key(ids::FUSION_REACTOR_SOUND)
}

/// The `sound_event.mekanismgenerators.<path>` subtitle key (`SoundEventRegistryObject`).
pub fn subtitle_key(path: &str) -> String {
    format!("sound_event.{}.{path}", ids::GENERATORS_MOD_ID)
}

/// A generator's sound attribute (`.withSound(GeneratorsSounds.X)`).
pub fn attribute(sound: SoundEventKey) -> AttributeSound {
    AttributeSound { sound }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generator_sounds_keep_mekanisms_paths() {
        assert_eq!(
            heat_generator().as_str(),
            "mekanismgenerators:tile.generator.heat"
        );
        assert_eq!(
            bio_generator().as_str(),
            "mekanismgenerators:tile.generator.bio"
        );
        assert_eq!(
            gas_burning_generator().as_str(),
            "mekanismgenerators:tile.generator.gas"
        );
        assert_eq!(
            solar_generator().as_str(),
            "mekanismgenerators:tile.generator.solar"
        );
        assert_eq!(
            wind_generator().as_str(),
            "mekanismgenerators:tile.generator.wind"
        );
        assert_eq!(
            fission_reactor().as_str(),
            "mekanismgenerators:tile.machine.fission_reactor"
        );
        assert_eq!(
            fusion_reactor().as_str(),
            "mekanismgenerators:tile.machine.fusion_reactor"
        );
        assert_eq!(
            subtitle_key("tile.generator.heat"),
            "sound_event.mekanismgenerators.tile.generator.heat"
        );
    }
}
