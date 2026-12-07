// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.common.block.BlockOre`: an ore block that names its description and drops
//! experience.

use mod_api::{BlockPart, ExpDropEvent, LevelHost, RandomSource};

/// The description key a resource's ore block uses (`BlockOre.getDescription`):
/// `<resource>_ore`'s language key, `description.mekanism.<resource>_ore`.
pub fn description_key(resource_suffix: &str) -> String {
    format!("description.mekanism.{resource_suffix}_ore")
}

/// `BlockOre`'s part: the description key and the ore's experience range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OreBlockPart {
    /// The ore's description key.
    pub description: String,
    /// The least experience one ore drops (`OreType.getMinExp`).
    pub min_exp: i32,
    /// The most experience one ore drops (`OreType.getMaxExp`).
    pub max_exp: i32,
}

impl OreBlockPart {
    /// The part for `resource_suffix`'s ore with the given experience range.
    pub fn new(resource_suffix: &str, min_exp: i32, max_exp: i32) -> Self {
        Self {
            description: description_key(resource_suffix),
            min_exp,
            max_exp,
        }
    }

    fn experience(&self, random: &mut dyn RandomSource) -> i32 {
        // Mth.nextInt skips the draw altogether for equal bounds.
        if self.min_exp >= self.max_exp {
            self.min_exp
        } else {
            random.next_int_between_inclusive(self.min_exp, self.max_exp)
        }
    }
}

#[mod_api::sunrise_part]
impl BlockPart for OreBlockPart {
    fn exp_drop(&self, _: &dyn LevelHost, event: &mut ExpDropEvent<'_>) -> Option<i32> {
        Some(self.experience(event.random))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BlockOre.java:37–40 and OreType.java:29. Values from java.util.Random(7),
    /// calling 1 + nextInt(4) eight times, then nextInt().
    #[test]
    fn only_fluorite_consumes_a_level_random_draw() {
        let mut random = mod_api::LegacyRandomSource::new(7);
        let metal = OreBlockPart::new("tin", 0, 0);
        let fluorite = OreBlockPart::new("fluorite", 1, 4);
        for expected in [3, 3, 3, 1, 2, 2, 4, 3] {
            assert_eq!(metal.experience(&mut random), 0);
            assert_eq!(fluorite.experience(&mut random), expected);
        }
        assert_eq!(random.next_int(), -1_253_369_595);
    }
}
