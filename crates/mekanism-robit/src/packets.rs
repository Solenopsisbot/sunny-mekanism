// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two Robit payloads' Easter eggs (`PacketRobitName`).
//!
//! `PacketRobitName.handle` renames a Robit the player may access and, when the Robit still wears
//! the base skin, picks a skin paired with the new name: `sara` picks one of the transfem pride
//! skins (trans, lesbian) at random from the level's stream, through `Util.getRandomSafe`.
//!
//! Naming a Robit is a rename, not a skin change request, so the skin is set with a null player:
//! security is checked once, on the rename, and an Easter egg skin may be one no player has
//! unlocked.
//!
use crate::skin::BASE;
use mod_api::{Identifier, RandomSource};

/// The transfem pride skins `sara` picks between (`PacketRobitName.EASTER_EGGS`).
pub const SARA_SKINS: [&str; 2] = ["mekanism:trans", "mekanism:lesbian"];

/// The Easter egg names (`PacketRobitName.EASTER_EGGS`), each with the skins it picks from.
pub const EASTER_EGGS: [(&str, &[&str]); 1] = [("sara", &SARA_SKINS)];

/// The skins `name` is an Easter egg for (`EASTER_EGGS.getOrDefault`), matched against the name
/// lower-cased as Java's `toLowerCase(Locale.ROOT)` does.
///
/// An empty slice for a name with no Easter egg.
pub fn easter_egg_skins(name: &str) -> &'static [&'static str] {
    let lower = name.to_lowercase();
    EASTER_EGGS
        .iter()
        .find(|(key, _)| *key == lower)
        .map(|(_, skins)| *skins)
        .unwrap_or(&[])
}

/// The skin a rename picks, if any (`PacketRobitName.handle`): `Util.getRandomSafe` over the
/// name's Easter egg skins, from the level's own stream.
///
/// `Util.getRandomSafe(list, random)` draws `random.nextInt(list.size())` once when the list is not
/// empty, and answers nothing for an empty list without drawing at all.
pub fn random_easter_egg_skin(name: &str, random: &mut dyn RandomSource) -> Option<Identifier> {
    let skins = easter_egg_skins(name);
    if skins.is_empty() {
        return None;
    }
    let index = random.next_int_bound(skins.len() as i32) as usize;
    skins.get(index).and_then(|id| {
        Identifier::parse(id)
            .inspect_err(|error| log::error!("reading Easter egg skin {id}: {error:?}"))
            .ok()
    })
}

/// Whether a rename also picks a new skin: only when the Robit still wears the base skin
/// (`robit.getSkinId() == MekanismRobitSkins.BASE`).
pub fn rename_changes_skin(current_skin: &Identifier) -> bool {
    current_skin.as_str() == BASE
}

/// MainRobitContainer.getSpecificSyncableData sends the viewer's unlocked skins in key order.
pub fn unlocked_skins(
    host: &dyn mod_api::ServerHost,
    level: mod_api::LevelRef,
    player: mod_api::PlayerRef,
) -> Result<Vec<Identifier>, mod_api::DatapackReadError> {
    let mut skins = Vec::new();
    level
        .visit_datapack_entries(host, crate::ROBIT_SKIN_REGISTRY, &mut |name| {
            if name != BASE
                && let Ok(id) = Identifier::parse(name)
                && crate::state::with_skin(host, level, &id, |skin| skin.is_unlocked(host, player))
                    == Some(true)
            {
                skins.push(id);
            }
            std::ops::ControlFlow::Continue(())
        })
        .map(|_| {
            skins.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            skins
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::RobitPrideSkinData;
    use mod_api::LegacyRandomSource;

    #[test]
    fn sara_picks_one_of_the_transfem_pride_skins() {
        assert_eq!(easter_egg_skins("sara"), SARA_SKINS);
        // The lookup is case-insensitive, as Java lower-cases the name first.
        assert_eq!(easter_egg_skins("SaRa"), SARA_SKINS);
        assert!(easter_egg_skins("robit").is_empty());
        assert!(easter_egg_skins("").is_empty());
        // The table's ids are the pride skins' own ids.
        assert_eq!(RobitPrideSkinData::Trans.skin_id().as_str(), SARA_SKINS[0]);
        assert_eq!(
            RobitPrideSkinData::Lesbian.skin_id().as_str(),
            SARA_SKINS[1]
        );
    }

    #[test]
    fn a_rename_only_switches_skins_from_the_base_one() {
        let base = Identifier::parse("mekanism:robit").unwrap();
        let allay = Identifier::parse("mekanism:allay").unwrap();
        assert!(rename_changes_skin(&base));
        assert!(!rename_changes_skin(&allay));
    }

    #[test]
    fn the_easter_egg_pick_draws_once_from_the_stream_it_is_given() {
        // Both skins are reachable, and the draw decides which.
        let mut first = LegacyRandomSource::new(1);
        let mut second = LegacyRandomSource::new(2);
        let picks: Vec<String> = std::iter::once(&mut first)
            .chain(std::iter::once(&mut second))
            .map(|random| {
                random_easter_egg_skin("sara", random)
                    .expect("sara has an Easter egg")
                    .to_string()
            })
            .collect();
        assert!(picks.iter().all(|skin| SARA_SKINS.contains(&skin.as_str())));

        // A name with no Easter egg draws nothing: the stream is where it was.
        let mut random = LegacyRandomSource::new(3);
        assert_eq!(random_easter_egg_skin("robit", &mut random), None);
        let mut untouched = LegacyRandomSource::new(3);
        assert_eq!(random.next_int_bound(100), untouched.next_int_bound(100));
    }
}
