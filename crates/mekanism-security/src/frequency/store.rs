// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Where and how a lookup is saved (`FrequencyLookup` as a `SavedData`).
//!
//! NeoForge gives Mekanism `ServerLevel.getDataStorage().computeIfAbsent(SavedDataType)`: one file
//! per lookup under the world's `data/` folder, written by the level's save pass. Sunrise has no
//! mod-facing world data storage yet (Sunrise #4793), so this is the narrowest stand-in: the file
//! lives under the world folder at
//! `sunrise-mod-data/mekanism/frequency/<type>/[<owner-uuid>/]<security-mode>.json` — the save's
//! own copy, backup and deletion carry it — and the manager writes the dirty lookups when the
//! world saves (`world_save_start`).
//!
//! The file body is Mekanism's `FrequencyLookup.baseCodec` shape
//! (`{ "owner"?: <uuid>, "freq_list": [ ... ] }`) in JSON rather than NBT, because the mod API
//! hands a mod a folder (`ServerHost::world_dir`) but no NBT file writer. Each entry's keys are
//! Mekanism's, so a frequency reads the same fields it does upstream.

use super::lookup::FrequencyLookup;
use super::{Frequency, FrequencyType};
use mekanism_api::security::SecurityMode;
use mekanism_components::nbt_codec::{format_uuid, parse_uuid_str};
use mod_api::ServerHost;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The folder a mod keeps its world-scoped files in, beside the world's own data
/// (`docs/modding/src/how-to/mod-settings.md`).
pub const MOD_DATA_FOLDER: &str = "sunrise-mod-data";

/// This mod's folder inside [`MOD_DATA_FOLDER`].
pub const MOD_FOLDER: &str = "mekanism";

/// The folder a frequency lookup is saved in, under the world folder; `None` before a world is
/// open (`ServerHost::world_dir`).
pub fn world_root(host: &dyn ServerHost) -> Option<PathBuf> {
    host.world_dir()
        .map(|dir| dir.join(MOD_DATA_FOLDER).join(MOD_FOLDER))
}

/// The file of the lookup with id `id_path`, under `root`
/// (`FrequencyLookup#getId`, with the `mekanism:` namespace replaced by the mod's folder).
pub fn lookup_file(root: &Path, id_path: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for segment in id_path.split('/') {
        path.push(segment);
    }
    path.set_extension("json");
    path
}

/// A lookup's file body (`FrequencyLookup.baseCodec`).
#[derive(Debug, Deserialize, Serialize)]
struct LookupFile {
    /// The lookup's owner, absent for a public lookup (`SerializationConstants.OWNER_UUID`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    /// The lookup's frequencies (`SerializationConstants.FREQUENCY_LIST`), decoded one by one so
    /// one bad entry does not lose the rest (`Codec#promotePartial`).
    #[serde(default)]
    freq_list: Vec<Value>,
}

/// Reads the lookup of `kind`, `owner` and `security_mode` from `root`, or an empty one when it
/// has no file yet (`dataStorage.computeIfAbsent`).
pub fn load_lookup<F: Frequency>(
    host: &dyn ServerHost,
    root: &Path,
    kind: FrequencyType,
    owner: Option<u128>,
    security_mode: SecurityMode,
) -> FrequencyLookup<F> {
    let id_path = lookup_path(kind, owner, security_mode);
    let path = lookup_file(root, &id_path);
    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return FrequencyLookup::new(kind, owner, security_mode);
        }
        Err(error) => {
            log::error!("mekanism: could not read {id_path}: {error}");
            return FrequencyLookup::new(kind, owner, security_mode);
        }
    };
    let file: LookupFile = match serde_json::from_str(&body) {
        Ok(file) => file,
        Err(error) => {
            log::error!("mekanism: could not parse {id_path}: {error}");
            return FrequencyLookup::new(kind, owner, security_mode);
        }
    };
    // FrequencyLookup.codec takes the owner from the file, so a lookup whose owner moved is read
    // with the owner it was written with.
    let stored_owner = file.owner.as_deref().and_then(parse_uuid_str).or(owner);
    FrequencyLookup::from_stored(kind, stored_owner, security_mode, host, file.freq_list)
}

/// Writes a lookup's file under `root`, creating its folders
/// (`SavedData#save` / `DimensionDataStorage.writeIfDirty`).
pub fn save_lookup<F: Frequency>(
    lookup: &FrequencyLookup<F>,
    root: &Path,
    host: &dyn ServerHost,
) -> std::io::Result<()> {
    let id_path = lookup.id_path();
    let path = lookup_file(root, &id_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = LookupFile {
        owner: lookup.owner_uuid().map(format_uuid),
        freq_list: lookup.encode_entries(host)?,
    };
    let body = serde_json::to_string_pretty(&file).map_err(std::io::Error::other)?;
    // Write beside the file and rename over it, as the world's own data storage does, so a crash
    // mid-write leaves the previous file intact.
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, body)?;
    std::fs::rename(&temporary, &path)
}

/// The `SavedData` id of a lookup (`FrequencyLookup#getId`):
/// `frequency/<type>/[<owner-uuid>/]<security-mode>`.
pub fn lookup_path(
    kind: FrequencyType,
    owner: Option<u128>,
    security_mode: SecurityMode,
) -> String {
    let mut path = String::from("frequency/");
    path.push_str(kind.name());
    path.push('/');
    if let Some(owner) = owner {
        path.push_str(&format_uuid(owner));
        path.push('/');
    }
    path.push_str(security_mode.serialized_name());
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frequency::FrequencyKey;
    use crate::test_support::{Counted, scratch_dir};
    use mod_api::testing::FakeHost;

    #[test]
    fn lookup_files_round_trip_through_the_world_folder() {
        let root = scratch_dir("store-round-trip");
        let host = FakeHost::default();
        let mut lookup: FrequencyLookup<Counted> = FrequencyLookup::new(
            FrequencyType::Teleporter,
            Some(0x0123_4567_89ab_cdef_0011_2233_4455_6677),
            SecurityMode::Trusted,
        );
        let mut first = Counted::new(
            "storage",
            Some(0x0123_4567_89ab_cdef_0011_2233_4455_6677),
            SecurityMode::Trusted,
        );
        first.value = 7;
        lookup.add_frequency(first);
        lookup.add_frequency(Counted::new("backup", Some(7), SecurityMode::Trusted));
        assert!(lookup.is_dirty());

        save_lookup(&lookup, &root, &host).expect("the lookup saves");
        // FrequencyLookup.getId is the file path under the mod's world folder.
        assert!(
            lookup_file(&root, &lookup.id_path()).ends_with(
                "frequency/teleporter/01234567-89ab-cdef-0011-223344556677/trusted.json"
            )
        );

        // FrequencyLookup.java:166 uses the frequency codec for every entry.
        lookup
            .get_mut(&FrequencyKey::Name("storage".into()))
            .unwrap()
            .refuse_save = true;
        let err =
            save_lookup(&lookup, &root, &host).expect_err("codec refusal reaches the save caller");
        assert!(err.to_string().contains("refused test frequency"));
        let loaded: FrequencyLookup<Counted> = load_lookup(
            &host,
            &root,
            FrequencyType::Teleporter,
            Some(0x0123_4567_89ab_cdef_0011_2233_4455_6677),
            SecurityMode::Trusted,
        );
        assert_eq!(loaded.frequencies().len(), 2);
        assert_eq!(
            loaded.frequencies()[0].base().key(),
            &FrequencyKey::Name("storage".to_owned())
        );
        assert_eq!(loaded.frequencies()[0].value, 7);
        assert_eq!(loaded.frequencies()[1].base().name(), "backup");
        assert_eq!(
            loaded.owner_uuid(),
            Some(0x0123_4567_89ab_cdef_0011_2233_4455_6677)
        );
        // A fresh load is not dirty: the file is what was just read.
        assert!(!loaded.is_dirty());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_absent_file_loads_as_an_empty_lookup() {
        let root = scratch_dir("store-absent");
        let host = FakeHost::default();
        let lookup: FrequencyLookup<Counted> =
            load_lookup(&host, &root, FrequencyType::Qio, None, SecurityMode::Public);
        assert!(lookup.frequencies().is_empty());
        assert!(!lookup.is_dirty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_damaged_entry_does_not_lose_the_rest_of_the_list() {
        let root = scratch_dir("store-partial");
        let host = FakeHost::default();
        let path = lookup_file(&root, "frequency/qio/public");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // The middle entry has no name; Codec#promotePartial logs it and keeps its siblings.
        std::fs::write(
            &path,
            r#"{"freq_list":[{"value":1,"name":"first","security_mode":"public"},
                             {"value":2,"security_mode":"public"},
                             {"value":3,"name":"third","security_mode":"public"}]}"#,
        )
        .unwrap();
        let lookup: FrequencyLookup<Counted> =
            load_lookup(&host, &root, FrequencyType::Qio, None, SecurityMode::Public);
        assert_eq!(lookup.frequencies().len(), 2);
        assert_eq!(lookup.frequencies()[0].base().name(), "first");
        assert_eq!(lookup.frequencies()[1].base().name(), "third");
        std::fs::remove_dir_all(&root).ok();
    }
}
