// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The ids Mekanism Additions registers, in its own namespace (`mekanism.additions.MekanismAdditions`).
//!
//! Java builds each id from `MekanismAdditions.rl(path)` and a registry prefix; this module is the
//! one place those strings live, so the content files, the parts and the tests all name the same
//! objects.
//!
//! | Registry | Ids |
//! |---|---|
//! | block | the plastic families per colour ([`crate::plastic::block_id`]) and `obsidian_tnt` |
//! | item | `walkie_talkie`, a `*_balloon` per colour, and a spawn egg per baby mob |
//! | entity type | `balloon`, `obsidian_tnt` and `baby_<parent>` |
//! | sound event | `entity.balloon.pop` |
//! | item component | `walkie_data` |
//! | advancement | `balloon`, `pop_pop`, `glow_in_the_dark`, `hurt_by_babies`, `not_the_babies` |

use mekanism_api::text::EnumColor;

/// The mod's id (`MekanismAPI.ADDITIONS_MODID`), which is also its resource namespace.
pub const ADDITIONS_MOD_ID: &str = "mekanismadditions";

/// The mod's display name (`constants.mekanismadditions.mod_name`).
pub const ADDITIONS_MOD_NAME: &str = "Mekanism: Additions";

/// `MekanismAdditions.rl(path)`: the id in this mod's namespace.
pub fn id(path: &str) -> String {
    format!("{ADDITIONS_MOD_ID}:{path}")
}

/// A block's registry id (`MekanismAdditions.rl` in `AdditionsBlocks`).
pub fn block_id(path: &str) -> String {
    id(path)
}

/// An item's registry id (`ItemDeferredRegister(MekanismAdditions.MODID)`).
pub fn item_id(path: &str) -> String {
    id(path)
}

/// An entity type's registry id (`EntityTypeDeferredRegister(MekanismAdditions.MODID)`).
pub fn entity_id(path: &str) -> String {
    id(path)
}

/// A sound event's registry id (`SoundEventDeferredRegister(MekanismAdditions.MODID)`).
pub fn sound_id(path: &str) -> String {
    id(path)
}

/// An advancement's id (`new MekanismAdvancement(parent, MekanismAdditions.rl(name))`).
pub fn advancement_id(path: &str) -> String {
    id(path)
}

/// The walkie-talkie item (`AdditionsItems.WALKIE_TALKIE`).
pub fn walkie_talkie_item_id() -> String {
    item_id("walkie_talkie")
}

/// The balloon item of one colour (`AdditionsItems.BALLOONS`, `color.getRegistryPrefix() +
/// "_balloon"`).
pub fn balloon_item_id(color: EnumColor) -> String {
    item_id(&format!("{}_balloon", color.registry_prefix()))
}

/// A baby mob's spawn egg (`ItemDeferredRegister.registerSpawnEgg`, `<entity path>_spawn_egg`).
pub fn spawn_egg_item_id(entity_path: &str) -> String {
    item_id(&format!("{entity_path}_spawn_egg"))
}

/// The balloon entity type (`AdditionsEntityTypes.BALLOON`, `mekanismadditions:balloon`).
pub const BALLOON_ENTITY_PATH: &str = "balloon";

/// The primed obsidian TNT entity type (`AdditionsEntityTypes.OBSIDIAN_TNT`).
pub const OBSIDIAN_TNT_ENTITY_PATH: &str = "obsidian_tnt";

/// The obsidian TNT block (`AdditionsBlocks.OBSIDIAN_TNT`).
pub const OBSIDIAN_TNT_BLOCK_PATH: &str = "obsidian_tnt";

/// The balloon's pop sound (`AdditionsSounds.POP`, `entity.balloon.pop`).
pub const BALLOON_POP_SOUND_PATH: &str = "entity.balloon.pop";

/// The pop sound's full registry id (`mekanismadditions:entity.balloon.pop`).
pub const BALLOON_POP_SOUND: &str = "mekanismadditions:entity.balloon.pop";

/// The walkie-talkie's data component (`AdditionsDataComponents.WALKIE_DATA`).
pub const WALKIE_DATA_COMPONENT_PATH: &str = "walkie_data";

/// The five advancements (`AdditionsAdvancements`), in declaration order.
pub const ADVANCEMENTS: [&str; 5] = [
    "balloon",
    "pop_pop",
    "glow_in_the_dark",
    "hurt_by_babies",
    "not_the_babies",
];

/// The `mekanismadditions:balloon_invulnerable` damage-type tag
/// (`AdditionsTags.DamageTypes.BALLOON_INVULNERABLE`).
pub const BALLOON_INVULNERABLE_TAG: &str = "mekanismadditions:balloon_invulnerable";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_carry_the_additions_namespace() {
        assert_eq!(id("balloon"), "mekanismadditions:balloon");
        assert_eq!(
            balloon_item_id(EnumColor::White),
            "mekanismadditions:white_balloon"
        );
        // DarkBlue's registry prefix is `blue`, as `EnumColor.getRegistryPrefix` maps it.
        assert_eq!(
            balloon_item_id(EnumColor::DarkBlue),
            "mekanismadditions:blue_balloon"
        );
        // BrightPink's is `pink`, and Pink's is `magenta`.
        assert_eq!(
            balloon_item_id(EnumColor::Pink),
            "mekanismadditions:magenta_balloon"
        );
        assert_eq!(
            balloon_item_id(EnumColor::BrightPink),
            "mekanismadditions:pink_balloon"
        );
        assert_eq!(
            spawn_egg_item_id("baby_creeper"),
            "mekanismadditions:baby_creeper_spawn_egg"
        );
        assert_eq!(
            sound_id(BALLOON_POP_SOUND_PATH),
            "mekanismadditions:entity.balloon.pop"
        );
    }

    #[test]
    fn there_is_a_balloon_for_every_colour() {
        let ids: Vec<String> = EnumColor::ALL.into_iter().map(balloon_item_id).collect();
        assert_eq!(ids.len(), 18);
        // `EnumColorCollection.VALUES` order: black first, bright pink last.
        assert_eq!(ids[0], "mekanismadditions:black_balloon");
        assert_eq!(ids[17], "mekanismadditions:pink_balloon");
    }
}
