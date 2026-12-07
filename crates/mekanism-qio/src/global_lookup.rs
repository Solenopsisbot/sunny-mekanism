// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The global item identifier map (`mekanism.common.content.qio.QIOGlobalItemLookup`).
//!
//! A QIO network stores items under the form (item plus component patch) it was given, but the
//! wire and the drive files carry a **UUID** for each form instead: `PacketUpdateItemViewer` sends
//! `UUIDItemResource`, and `DriveContents` is a compact `[msb, lsb, count]` triple list keyed by
//! UUID. This type is the one table that maps between the two, so a drive written by one network
//! reads in another and a viewer packet names the item a server-side store has.
//!
//! Java keeps it as a `SavedData` singleton (`QIOGlobalItemLookup.instance()`). The port keeps the
//! same *shape* — one instance shared by a server's frequencies — as a value the server wiring
//! owns and hands to each [`QioStore`](crate::frequency::QioStore); nothing here is a static, so a
//! test can have one per host.
//!
//! Conflicts (two UUIDs saved for one form, which a buggy or hand-edited world can produce) become
//! **aliases**: the first-loaded UUID wins, the later one maps to it, and
//! [`QioGlobalItemLookup::winning_id`] resolves it while [`DriveContents`] reads.

use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::resource::ResourceTagCodec;
use mekanism_api::serialization_constants as keys;
use mekanism_components::nbt_codec::{decode_uuid_tag, format_uuid, parse_uuid_str};
use mekanism_components::qio::DriveContents;
use mod_api::{Compound, Host, ItemResource, JavaString, Tag};
use std::collections::HashMap;
use std::sync::Mutex;

/// The identifier map: one UUID per item form, plus the aliases of merged duplicates
/// (`QIOGlobalItemLookup.QIOGlobalItemLookupDataHandler`).
#[derive(Debug, Default)]
pub struct QioGlobalItemLookup {
    state: Mutex<LookupState>,
}

#[derive(Debug, Default)]
struct LookupState {
    /// Insertion-ordered `(uuid, form)` pairs; the inverse of the `BiMap` Java keeps.
    entries: Vec<(u128, ItemResource)>,
    by_uuid: HashMap<u128, usize>,
    by_item: HashMap<ItemResource, usize>,
    /// "no longer valid" UUID to the UUID that won (`mergedIds`).
    aliases: HashMap<u128, u128>,
}

impl QioGlobalItemLookup {
    /// An empty map (`new QIOGlobalItemLookupDataHandler()`).
    pub fn new() -> Self {
        Self::default()
    }

    /// A map loaded from `items` and `aliases`, merging forms that appear under two UUIDs into an
    /// alias of the first (`QIOGlobalItemLookupDataHandler(Map, Map)`).
    ///
    /// Java logs the conflict and keeps the first UUID; so does this, through `log::warn`.
    pub fn from_saved(
        items: impl IntoIterator<Item = (u128, ItemResource)>,
        aliases: impl IntoIterator<Item = (u128, u128)>,
    ) -> Self {
        let lookup = Self::new();
        {
            let mut state = lookup.state.lock().expect("lookup poisoned");
            state.aliases.extend(aliases);
            for (uuid, item) in items {
                if let Some(&existing) = state.by_item.get(&item) {
                    let winning = state.entries[existing].0;
                    log::warn!(
                        "mekanism: adding alias between UUID ({}) and ({}) for a stored QIO item: {:?}",
                        format_uuid(uuid),
                        format_uuid(winning),
                        item.item()
                    );
                    state.aliases.insert(uuid, winning);
                } else {
                    let position = state.entries.len();
                    state.by_uuid.insert(uuid, position);
                    state.by_item.insert(item.clone(), position);
                    state.entries.push((uuid, item));
                }
            }
        }
        lookup
    }

    /// Whether any saved UUID was merged into another (`hasAliases`).
    pub fn has_aliases(&self) -> bool {
        !self
            .state
            .lock()
            .expect("lookup poisoned")
            .aliases
            .is_empty()
    }

    /// The UUID `uuid` was merged into, or itself (`getWinningId`).
    pub fn winning_id(&self, uuid: u128) -> u128 {
        self.state
            .lock()
            .expect("lookup poisoned")
            .aliases
            .get(&uuid)
            .copied()
            .unwrap_or(uuid)
    }

    /// The UUID `item` is stored under, when it is tracked (`getUUIDForType`).
    pub fn uuid_for_type(&self, item: &ItemResource) -> Option<u128> {
        let state = self.state.lock().expect("lookup poisoned");
        state.by_item.get(item).map(|&index| state.entries[index].0)
    }

    /// The item form `uuid` names, or `None` for an unknown or aliased UUID
    /// (`getTypeByUUID`; call [`Self::winning_id`] first for a saved UUID).
    pub fn type_by_uuid(&self, uuid: u128) -> Option<ItemResource> {
        let state = self.state.lock().expect("lookup poisoned");
        state
            .by_uuid
            .get(&uuid)
            .map(|&index| state.entries[index].1.clone())
    }

    /// The item form `uuid` names after alias resolution, which is what a drive load needs
    /// (`DriveContents.loadItemMap` through `QIOGlobalItemLookup.instance()`).
    pub fn resolved_type_by_uuid(&self, uuid: u128) -> Option<ItemResource> {
        self.resolved_entry(uuid).map(|(_, item)| item)
    }

    pub(crate) fn resolved_entry(&self, uuid: u128) -> Option<(u128, ItemResource)> {
        let state = self.state.lock().expect("lookup poisoned");
        let winner = state.aliases.get(&uuid).copied().unwrap_or(uuid);
        state
            .by_uuid
            .get(&winner)
            .map(|&index| state.entries[index].clone())
    }

    /// The UUID of `item`, inventing and remembering one when it is unknown
    /// (`getOrTrackUUID`).
    ///
    /// The caller marks the world data dirty; this map has no dirty flag of its own.
    pub fn get_or_track_uuid(&self, item: &ItemResource) -> Result<u128, QioUuidError> {
        self.get_or_track_uuid_with(item, getrandom::getrandom)
    }

    fn get_or_track_uuid_with(
        &self,
        item: &ItemResource,
        fill: impl FnOnce(&mut [u8]) -> Result<(), getrandom::Error>,
    ) -> Result<u128, QioUuidError> {
        let mut state = self.state.lock().expect("lookup poisoned");
        if let Some(&index) = state.by_item.get(item) {
            return Ok(state.entries[index].0);
        }
        let uuid = random_uuid_with(fill).map_err(QioUuidError::Entropy)?;
        if state.by_uuid.contains_key(&uuid) || state.aliases.contains_key(&uuid) {
            return Err(QioUuidError::Collision(uuid));
        }
        let position = state.entries.len();
        state.by_uuid.insert(uuid, position);
        state.by_item.insert(item.clone(), position);
        state.entries.push((uuid, item.clone()));
        Ok(uuid)
    }

    /// Every `(uuid, form)` the map holds, in load order (`itemCache`).
    pub fn entries(&self) -> Vec<(u128, ItemResource)> {
        self.state.lock().expect("lookup poisoned").entries.clone()
    }

    /// Every alias `(merged, winner)` (`mergedIds`).
    pub fn aliases(&self) -> Vec<(u128, u128)> {
        self.state
            .lock()
            .expect("lookup poisoned")
            .aliases
            .iter()
            .map(|(&from, &to)| (from, to))
            .collect()
    }

    /// Fills `contents` with a drive's entries resolved through this map, which is
    /// `DriveContents#loadItemMap` with the global lookup in place.
    pub fn load_drive_contents(
        &self,
        contents: &DriveContents,
        consumer: impl FnMut(ItemResource, i64),
    ) {
        contents.load_item_map(|uuid| self.resolved_type_by_uuid(uuid), consumer);
    }

    /// Saves a drive's item map under this map's UUIDs, tracking forms that are not yet
    /// (`DriveContents.create`).
    pub fn drive_contents(&self, drive: &dyn DriveItemMap) -> Result<DriveContents, QioUuidError> {
        let mut entries = Vec::with_capacity(drive.item_type_count());
        drive.for_drive_contents(&mut |item, amount| {
            entries.push((self.get_or_track_uuid(item)?, amount));
            Ok(())
        })?;
        Ok(DriveContents::from_entries(entries))
    }

    /// The saved-data form (`QIOGlobalItemLookup.CODEC`): `items` maps a UUID string to the item's
    /// stack form, `aliases` maps a merged UUID string to the winner's.
    pub fn encode(&self, host: &dyn Host) -> Compound {
        let codec = ItemResourceCodec;
        let mut items = Compound::new();
        let mut aliases = Compound::new();
        {
            let state = self.state.lock().expect("lookup poisoned");
            for (uuid, item) in &state.entries {
                if let Some(tag) = codec.encode_resource(host, item) {
                    items.insert(JavaString::from(format_uuid(*uuid).as_str()), tag);
                }
            }
            for (from, to) in &state.aliases {
                let from = format_uuid(*from);
                let to = format_uuid(*to);
                aliases.insert(
                    JavaString::from(from.as_str()),
                    Tag::String(JavaString::from(to.as_str())),
                );
            }
        }
        let mut out = Compound::new();
        out.insert(JavaString::from(keys::ITEMS), Tag::Compound(items));
        out.insert(JavaString::from(keys::ALIASES), Tag::Compound(aliases));
        out
    }

    /// Reads the saved-data form, dropping entries that fail to decode as
    /// `Codec#promotePartial` does, with a log line for each (`QIOGlobalItemLookup.CODEC`).
    pub fn decode(host: &dyn Host, input: &Compound) -> Self {
        let codec = ItemResourceCodec;
        let mut items = Vec::new();
        let mut aliases = Vec::new();
        if let Some(Tag::Compound(map)) = input.get(&JavaString::from(keys::ITEMS)) {
            for (key, value) in map {
                let key_text = key.to_string_lossy();
                let Some(uuid) = parse_uuid_str(&key_text) else {
                    log::error!("mekanism: some QIO item data failed to load: bad UUID {key_text}");
                    continue;
                };
                match codec.decode_resource(host, value) {
                    Some(item) => items.push((uuid, item)),
                    None => log::error!(
                        "mekanism: some QIO item data failed to load: unusable item for {key_text}"
                    ),
                }
            }
        }
        if let Some(Tag::Compound(map)) = input.get(&JavaString::from(keys::ALIASES)) {
            for (key, value) in map {
                let key_text = key.to_string_lossy();
                if let (Some(from), Some(to)) = (parse_uuid_str(&key_text), decode_uuid_tag(value))
                {
                    aliases.push((from, to));
                } else {
                    log::warn!(
                        "mekanism: some QIO alias data failed to load: bad pair for {key_text}"
                    );
                }
            }
        }
        Self::from_saved(items, aliases)
    }
}

/// What [`QioGlobalItemLookup::drive_contents`] reads: a drive's item map
/// (`QIODriveData#forDriveContents`).
pub trait DriveItemMap {
    /// The number of types with a positive count.
    fn item_type_count(&self) -> usize;

    /// Calls `consumer` for each stored type and its positive count.
    fn for_drive_contents(
        &self,
        consumer: &mut dyn FnMut(&ItemResource, i64) -> Result<(), QioUuidError>,
    ) -> Result<(), QioUuidError>;
}

/// Why a new QIO item form could not be assigned a UUID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QioUuidError {
    /// The operating system could not supply random bytes.
    Entropy(getrandom::Error),
    /// The generated UUID already identifies a saved form or alias.
    Collision(u128),
}

impl std::fmt::Display for QioUuidError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Entropy(error) => write!(f, "UUID entropy unavailable: {error}"),
            Self::Collision(uuid) => write!(f, "UUID {} already in use", format_uuid(*uuid)),
        }
    }
}

impl std::error::Error for QioUuidError {}

/// An OS-backed UUIDv4 (`UUID.randomUUID()`).
pub fn random_uuid() -> Result<u128, getrandom::Error> {
    random_uuid_with(getrandom::getrandom)
}

fn random_uuid_with(
    fill: impl FnOnce(&mut [u8]) -> Result<(), getrandom::Error>,
) -> Result<u128, getrandom::Error> {
    let mut bytes = [0; 16];
    fill(&mut bytes)?;
    // RFC 9562 §5.4: version in octet 6, variant in octet 8, network byte order.
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(u128::from_be_bytes(bytes))
}

/// The server's shared identifier map (`QIOGlobalItemLookup.instance()`).
///
/// Java keeps one static `SavedData` handler per server; the port keeps one process-wide
/// [`Arc`](std::sync::Arc) here, replaced by the content crate when the world's saved table loads and reset when
/// the server stops. A test that needs a table of its own builds a [`QioGlobalItemLookup`] and a
/// [`QioStore`](crate::frequency::QioStore) with it, never through this static.
static INSTANCE: Mutex<Option<std::sync::Arc<QioGlobalItemLookup>>> = Mutex::new(None);

/// The shared map, creating an empty one the first time it is asked for
/// (`QIOGlobalItemLookup.instance()`).
pub fn instance() -> std::sync::Arc<QioGlobalItemLookup> {
    let mut guard = INSTANCE.lock().expect("global QIO lookup poisoned");
    guard
        .get_or_insert_with(|| std::sync::Arc::new(QioGlobalItemLookup::new()))
        .clone()
}

/// Installs the map loaded from the world's saved data (`QIOGlobalItemLookup.serverLoad`).
pub fn server_load(lookup: QioGlobalItemLookup) {
    *INSTANCE.lock().expect("global QIO lookup poisoned") = Some(std::sync::Arc::new(lookup));
}

/// Drops the shared map (`QIOGlobalItemLookup.reset`).
pub fn reset() {
    *INSTANCE.lock().expect("global QIO lookup poisoned") = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::lookup_fixture;

    fn patched(item: &ItemResource, value: i32) -> ItemResource {
        let mut stack = item.as_stack().clone();
        stack
            .set_components(Compound::from([(
                JavaString::from("minecraft:repair_cost"),
                Tag::Int(value),
            )]))
            .expect("repair cost patch");
        ItemResource::of(&stack)
    }

    #[test]
    fn patched_forms_keep_their_v4_ids_across_save_and_reload() {
        // QIOGlobalItemLookup.java:46–55,114–125 (ae01d09a2753). RFC 9562 §5.4
        // fixes only the version and variant bits of the supplied random bytes.
        let (host, item) = lookup_fixture();
        let lookup = QioGlobalItemLookup::new();
        let first = patched(&item, 2);
        let second = patched(&item, 3);
        const FIRST: u128 = 0x00010203_0405_4607_8809_0a0b0c0d0e0f;
        const SECOND: u128 = 0xffffffff_ffff_4fff_bfff_ffffffffffff;
        assert_eq!(
            lookup.get_or_track_uuid_with(&first, |out| {
                out.copy_from_slice(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
                Ok(())
            }),
            Ok(FIRST)
        );
        assert_eq!(
            lookup.get_or_track_uuid_with(&second, |out| {
                out.fill(0xff);
                Ok(())
            }),
            Ok(SECOND)
        );

        let loaded = QioGlobalItemLookup::decode(&host, &lookup.encode(&host));
        for (form, uuid) in [(first, FIRST), (second, SECOND)] {
            assert_eq!(loaded.type_by_uuid(uuid), Some(form.clone()));
            assert_eq!(
                loaded.get_or_track_uuid_with(&form, |_| panic!("known form drew entropy")),
                Ok(uuid)
            );
        }
    }

    #[test]
    fn refusing_entropy_or_a_reserved_uuid_preserves_the_lookup() {
        let (_, known) = lookup_fixture();
        let candidate = patched(&known, 1);
        const LIVE: u128 = 0x00000000_0000_4000_8000_000000000000;
        const ALIAS: u128 = 0xffffffff_ffff_4fff_bfff_ffffffffffff;
        let lookup = QioGlobalItemLookup::from_saved([(LIVE, known.clone())], [(ALIAS, LIVE)]);
        for (byte, expected) in [(0, LIVE), (0xff, ALIAS)] {
            assert_eq!(
                lookup.get_or_track_uuid_with(&candidate, |out| {
                    out.fill(byte);
                    Ok(())
                }),
                Err(QioUuidError::Collision(expected))
            );
        }
        assert_eq!(
            lookup.get_or_track_uuid_with(&candidate, |_| Err(getrandom::Error::UNEXPECTED)),
            Err(QioUuidError::Entropy(getrandom::Error::UNEXPECTED))
        );
        assert_eq!(lookup.uuid_for_type(&candidate), None);
        assert_eq!(lookup.resolved_type_by_uuid(ALIAS), Some(known.clone()));
        assert_eq!(lookup.entries(), [(LIVE, known)]);
    }
}
