// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's loot functions (`mekanism.common.item.loot`).
//!
//! Mekanism has exactly one: a block of personal storage drops its contents into the item that
//! replaces it (`PersonalStorageContentsLootFunction.java:25-76`). Vanilla's loot system cannot
//! reach a block entity's personal-storage backing directly, so the function reads the block
//! entity's saved `Items` list from the loot context, stores the occupied slots (preserving exact
//! slot indices and item component patches) under the dropped item's owner and `mekanism:storage_id`,
//! and attaches `mekanism:storage_id` to the dropped stack.

use mekanism_components::nbt_codec::{decode_uuid_tag, encode_uuid_tag};
use mekanism_components::registry::descriptors::{OWNER, PERSONAL_STORAGE_ID};
use mod_api::{Component, Compound, JavaString, Tag};
use std::sync::{Arc, LazyLock, RwLock};

/// `MekanismLootFunctions.PERSONAL_STORAGE`: `mekanism:personal_storage_contents`.
pub const PERSONAL_STORAGE_CONTENTS: &str = "mekanism:personal_storage_contents";

/// Block entity ids recognised as `TileEntityPersonalStorage`
/// (`PersonalStorageContentsLootFunction.java:45`).
pub const PERSONAL_STORAGE_BLOCK_ENTITIES: [&str; 2] =
    ["mekanism:personal_barrel", "mekanism:personal_chest"];

/// Slot capacity of a personal storage inventory (`PersonalStorageManager.createSlots`: 6 × 9).
pub const PERSONAL_STORAGE_SLOTS: usize = 54;

/// Bridge installed by the core mod so `mekanism:personal_storage_contents` can generate storage
/// UUIDs and hand copied block-entity slots to `PersonalStorageManager` without adding a crate
/// dependency from `mekanism-items` to `mekanism-inventory` or `mekanism-qio`.
pub trait PersonalStorageLootSink: Send + Sync + 'static {
    /// Generates a fresh RFC 4122 UUIDv4 for a newly assigned `mekanism:storage_id`.
    fn next_storage_id(&self) -> Result<u128, String>;

    /// Stores the non-empty `(slot_index, item_nbt)` pairs copied from a broken personal storage
    /// block entity under `(owner, storage_id)`.
    fn store_slots(
        &self,
        owner: u128,
        storage_id: u128,
        slots: Vec<(usize, Compound)>,
    ) -> Result<(), String>;
}

static LOOT_SINK: LazyLock<RwLock<Option<Arc<dyn PersonalStorageLootSink>>>> =
    LazyLock::new(|| RwLock::new(None));

/// Installs the process-wide sink that receives copied personal storage slots from loot rolls.
pub fn install_loot_sink(sink: Arc<dyn PersonalStorageLootSink>) {
    *LOOT_SINK.write().unwrap_or_else(|e| e.into_inner()) = Some(sink);
}

fn current_loot_sink() -> Option<Arc<dyn PersonalStorageLootSink>> {
    LOOT_SINK.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The personal-storage loot function (`PersonalStorageContentsLootFunction`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PersonalStorageContentsLoot;

impl PersonalStorageContentsLoot {
    /// How many slots the copy visits: `min(block_slots, item_slots)` (`Math.min(tileSlots.size(),
    /// containers.size())`).
    ///
    /// Java copies only the first `min` of each, so a mismatch copies what lines up and leaves the
    /// rest alone rather than failing the drop.
    pub const fn copied_slots(block_slots: usize, item_slots: usize) -> usize {
        if block_slots < item_slots {
            block_slots
        } else {
            item_slots
        }
    }

    /// Whether the drop copies anything at all (`ContainerType.ITEM.areContainersEmpty(tileSlots)`
    /// inverted): an empty block of storage drops a plain item.
    pub fn copies_anything(slots: usize, any_occupied: impl Fn(usize) -> bool) -> bool {
        (0..slots).any(any_occupied)
    }

    /// The loot context the function reads (`MekanismLootFunctions.BLOCK_ENTITY_LOOT_CONTEXT`):
    /// vanilla's block entity parameter.
    pub const CONTEXT_PARAM: &str = "minecraft:block_entity";

    /// Executes `PersonalStorageContentsLootFunction.apply` (`PersonalStorageContentsLootFunction.java:43-69`)
    /// against an explicit `sink`.
    pub fn apply_with_sink(
        stack: &mut mod_api::LootStackEditor<'_>,
        context: &dyn mod_api::LootTypeContext,
        sink: &dyn PersonalStorageLootSink,
    ) -> Result<(), String> {
        let Some(block_entity) = context.params().block_entity() else {
            return Ok(());
        };
        let Some(copied) = extract_personal_storage_slots(block_entity) else {
            return Ok(());
        };
        // `if (!ContainerType.ITEM.areContainersEmpty(tileSlots))` (line 48): an empty storage
        // drops a plain item with no `mekanism:storage_id`.
        if copied.is_empty() {
            return Ok(());
        }
        let owner = last_component_uuid(stack.view().components(), OWNER.id()).ok_or_else(|| {
            String::from(
                "personal storage block entity dropped with contents has no mekanism:owner on the dropped stack",
            )
        })?;
        let storage_id =
            match last_component_uuid(stack.view().components(), PERSONAL_STORAGE_ID.id()) {
                Some(existing) => existing,
                None => {
                    let fresh = sink.next_storage_id()?;
                    stack
                        .push_component(PERSONAL_STORAGE_ID.id(), encode_uuid_tag(fresh))
                        .map_err(|error| {
                            format!("failed to attach mekanism:storage_id to loot stack: {error:?}")
                        })?;
                    fresh
                }
            };
        sink.store_slots(owner, storage_id, copied)
    }

    /// Executes the exact same copy rule over an explicit `(component_id, patch)` list, allowing
    /// tests and callers without a live evaluator `LootStackEditor` to exercise the full loot
    /// contract (including owner requirement, empty skip, UUID assignment and sink handoff).
    pub fn apply_to_patch_list(
        block_entity: Option<&Tag>,
        components: &mut Vec<(String, Option<Tag>)>,
        sink: &dyn PersonalStorageLootSink,
    ) -> Result<Option<u128>, String> {
        let Some(block_entity) = block_entity else {
            return Ok(None);
        };
        let Some(copied) = extract_personal_storage_slots(block_entity) else {
            return Ok(None);
        };
        if copied.is_empty() {
            return Ok(None);
        }
        let owner = last_component_uuid(
            components.iter().map(|(id, tag)| (id.as_str(), tag.as_ref())),
            OWNER.id(),
        )
        .ok_or_else(|| {
            String::from(
                "personal storage block entity dropped with contents has no mekanism:owner on the dropped stack",
            )
        })?;
        let storage_id = match last_component_uuid(
            components
                .iter()
                .map(|(id, tag)| (id.as_str(), tag.as_ref())),
            PERSONAL_STORAGE_ID.id(),
        ) {
            Some(existing) => existing,
            None => {
                let fresh = sink.next_storage_id()?;
                components.push((
                    PERSONAL_STORAGE_ID.id().to_owned(),
                    Some(encode_uuid_tag(fresh)),
                ));
                fresh
            }
        };
        sink.store_slots(owner, storage_id, copied)?;
        Ok(Some(storage_id))
    }
}

/// Reads the last effective UUID patch value for `component_id` from an ordered component patch list.
fn last_component_uuid<'a>(
    components: impl Iterator<Item = (&'a str, Option<&'a Tag>)>,
    component_id: &str,
) -> Option<u128> {
    let mut current: Option<&Tag> = None;
    for (id, value) in components {
        if id == component_id {
            current = value;
        }
    }
    current.and_then(decode_uuid_tag)
}

/// Extracts occupied `(slot_index, item_nbt)` pairs from a personal storage block entity's saved
/// tag (`PersonalStorageContentsLootFunction.java:45-64`).
///
/// Returns `None` when `block_entity` is not a `mekanism:personal_barrel` or
/// `mekanism:personal_chest`, `Some(vec![])` when it is empty, and otherwise each valid occupied
/// slot in `0..PERSONAL_STORAGE_SLOTS` with its `"Slot"` key stripped and `"id"`, `"count"`, and
/// `"components"` preserved verbatim.
pub fn extract_personal_storage_slots(block_entity: &Tag) -> Option<Vec<(usize, Compound)>> {
    let Tag::Compound(be) = block_entity else {
        return None;
    };
    let Some(Tag::String(id)) = be.get(&JavaString::from("id")) else {
        return None;
    };
    let id = id.to_string_lossy();
    if !PERSONAL_STORAGE_BLOCK_ENTITIES.contains(&id.as_str()) {
        return None;
    }
    let Some(Tag::List(items)) = be.get(&JavaString::from("Items")) else {
        return Some(Vec::new());
    };
    let mut out = Vec::new();
    for entry in items {
        let Tag::Compound(row) = entry else {
            continue;
        };
        let Some(slot) = parse_slot_index(row.get(&JavaString::from("Slot"))) else {
            continue;
        };
        if slot >= PERSONAL_STORAGE_SLOTS {
            continue;
        }
        let Some(Tag::String(item_id)) = row.get(&JavaString::from("id")) else {
            continue;
        };
        let item_id = item_id.to_string_lossy();
        if item_id.is_empty() || item_id == "minecraft:air" {
            continue;
        }
        let count = parse_count(row.get(&JavaString::from("count")));
        if count <= 0 {
            continue;
        }
        let mut item_nbt = row.clone();
        item_nbt.remove(&JavaString::from("Slot"));
        out.push((slot, item_nbt));
    }
    Some(out)
}

fn parse_slot_index(tag: Option<&Tag>) -> Option<usize> {
    match tag? {
        // Sunrise encodes mod block entity slots as unsigned bytes (0..=255 stored in Tag::Byte).
        Tag::Byte(v) => Some(usize::from(*v as u8)),
        Tag::Short(v) => usize::try_from(*v).ok(),
        Tag::Int(v) => usize::try_from(*v).ok(),
        Tag::Long(v) => usize::try_from(*v).ok(),
        _ => None,
    }
}

fn parse_count(tag: Option<&Tag>) -> i64 {
    match tag {
        None => 1,
        Some(Tag::Byte(v)) => i64::from(*v),
        Some(Tag::Short(v)) => i64::from(*v),
        Some(Tag::Int(v)) => i64::from(*v),
        Some(Tag::Long(v)) => *v,
        _ => 0,
    }
}

/// The map codec of `mekanism:personal_storage_contents` (`PersonalStorageContentsLootFunction.java:28`:
/// `MapCodec.unit(INSTANCE)`), a constant decoder: the object decodes to the one rule whatever
/// fields it carries, and encodes to an empty record.
#[derive(Clone, Copy, Debug, Default)]
pub struct PersonalStorageContentsCodec;

impl mod_api::ModLootFunctionCodec for PersonalStorageContentsCodec {
    fn decode(
        &self,
        _data: &mod_api::serde_json::Value,
    ) -> Result<Arc<dyn mod_api::ModLootFunction>, String> {
        Ok(Arc::new(PersonalStorageContentsLoot))
    }
}

impl mod_api::ModLootFunction for PersonalStorageContentsLoot {
    /// `MekanismLootFunctions.BLOCK_ENTITY_LOOT_CONTEXT`: the function reads the block entity.
    fn referenced_context_params(&self) -> Vec<mod_api::Identifier> {
        // A constant literal: it parses or the build is wrong, and the registration test reads it.
        vec![
            mod_api::Identifier::parse(Self::CONTEXT_PARAM)
                .expect("minecraft:block_entity is a valid identifier"),
        ]
    }

    /// `PersonalStorageContentsLootFunction.apply` (`PersonalStorageContentsLootFunction.java:43-69`):
    /// copies non-empty slots of a broken personal storage block entity into the dropped item's
    /// personal storage inventory and attaches `mekanism:storage_id`.
    fn apply(
        &self,
        stack: &mut mod_api::LootStackEditor<'_>,
        context: &mut dyn mod_api::LootTypeContext,
    ) -> Result<(), String> {
        let sink = current_loot_sink()
            .ok_or_else(|| String::from("personal storage loot sink is not installed"))?;
        Self::apply_with_sink(stack, context, sink.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::ModLootFunctionCodec;
    use std::sync::Mutex;

    /// The modifier exactly as Mekanism's data generator writes it
    /// (`src/datagen/generated/mekanism/data/mekanism/loot_table/blocks/personal_barrel.json`,
    /// third entry of `pools[0].entries[0].modifier`).
    const PACKAGED_MODIFIER: &str = r#"{"type": "mekanism:personal_storage_contents"}"#;

    /// `MapCodec.unit(INSTANCE)` (`PersonalStorageContentsLootFunction.java:28`): the packaged
    /// object decodes to the one rule, which reads vanilla's block entity parameter
    /// (`getReferencedContextParams`, lines 73-74, through `MekanismLootFunctions.java:16`).
    #[test]
    fn packaged_modifier_decodes_to_the_block_entity_rule() {
        let data: mod_api::serde_json::Value =
            mod_api::serde_json::from_str(PACKAGED_MODIFIER).unwrap();
        let rule = PersonalStorageContentsCodec
            .decode(&data)
            .expect("the unit codec never fails");
        assert_eq!(
            rule.referenced_context_params(),
            vec![mod_api::Identifier::parse(PersonalStorageContentsLoot::CONTEXT_PARAM).unwrap()]
        );
    }

    #[test]
    fn extract_personal_storage_slots_preserves_index_and_component_patch() {
        let mut custom = Compound::new();
        custom.insert(JavaString::from("note"), Tag::String("relic".into()));
        let mut comps = Compound::new();
        comps.insert(
            JavaString::from("minecraft:custom_data"),
            Tag::Compound(custom),
        );
        let mut row = Compound::new();
        row.insert(JavaString::from("Slot"), Tag::Byte(37));
        row.insert(
            JavaString::from("id"),
            Tag::String("minecraft:diamond_sword".into()),
        );
        row.insert(JavaString::from("count"), Tag::Int(1));
        row.insert(JavaString::from("components"), Tag::Compound(comps.clone()));

        let mut be = Compound::new();
        be.insert(
            JavaString::from("id"),
            Tag::String("mekanism:personal_chest".into()),
        );
        be.insert(
            JavaString::from("Items"),
            Tag::List(vec![Tag::Compound(row)]),
        );
        let extracted =
            extract_personal_storage_slots(&Tag::Compound(be)).expect("recognised personal chest");
        assert_eq!(extracted.len(), 1);
        assert_eq!(extracted[0].0, 37);
        assert!(extracted[0].1.get(&JavaString::from("Slot")).is_none());
        assert_eq!(
            extracted[0].1.get(&JavaString::from("components")),
            Some(&Tag::Compound(comps))
        );

        // Non-personal block entities are ignored (`instanceof TileEntityPersonalStorage`).
        let mut other = Compound::new();
        other.insert(
            JavaString::from("id"),
            Tag::String("minecraft:chest".into()),
        );
        assert_eq!(extract_personal_storage_slots(&Tag::Compound(other)), None);

        // Empty personal storage yields an empty list so no storage_id is attached.
        let mut empty = Compound::new();
        empty.insert(
            JavaString::from("id"),
            Tag::String("mekanism:personal_barrel".into()),
        );
        assert_eq!(
            extract_personal_storage_slots(&Tag::Compound(empty)),
            Some(Vec::new())
        );
    }

    type StoredLoot = (u128, u128, Vec<(usize, Compound)>);

    #[derive(Default)]
    struct TestSink {
        next: u128,
        stored: Mutex<Vec<StoredLoot>>,
    }

    impl PersonalStorageLootSink for TestSink {
        fn next_storage_id(&self) -> Result<u128, String> {
            Ok(self.next)
        }
        fn store_slots(
            &self,
            owner: u128,
            storage_id: u128,
            slots: Vec<(usize, Compound)>,
        ) -> Result<(), String> {
            self.stored.lock().unwrap().push((owner, storage_id, slots));
            Ok(())
        }
    }

    #[test]
    fn loot_apply_requires_owner_skips_empty_and_attaches_storage_id() {
        let sink = Arc::new(TestSink {
            next: 0xDEAD_BEEF_CAFE_BABE_0001_0002_0003_0004,
            stored: Mutex::default(),
        });
        let owner = 0x77_u128;

        // Occupied personal barrel at slot 19 with a custom component patch.
        let mut custom = Compound::new();
        custom.insert(JavaString::from("k"), Tag::Int(5));
        let mut comps = Compound::new();
        comps.insert(
            JavaString::from("minecraft:custom_data"),
            Tag::Compound(custom),
        );
        let mut row = Compound::new();
        row.insert(JavaString::from("Slot"), Tag::Byte(19));
        row.insert(
            JavaString::from("id"),
            Tag::String("minecraft:stone".into()),
        );
        row.insert(JavaString::from("count"), Tag::Int(8));
        row.insert(JavaString::from("components"), Tag::Compound(comps.clone()));
        let mut be = Compound::new();
        be.insert(
            JavaString::from("id"),
            Tag::String("mekanism:personal_barrel".into()),
        );
        be.insert(
            JavaString::from("Items"),
            Tag::List(vec![Tag::Compound(row)]),
        );
        let be_tag = Tag::Compound(be);

        // Missing owner fails explicitly (`PersonalStorageContentsLootFunction.java:54`).
        let mut no_owner = Vec::new();
        let err = PersonalStorageContentsLoot::apply_to_patch_list(
            Some(&be_tag),
            &mut no_owner,
            sink.as_ref(),
        )
        .expect_err("occupied drop without owner must error");
        assert!(err.contains("mekanism:owner"), "{err}");
        assert!(sink.stored.lock().unwrap().is_empty());

        // With owner present, assigns storage_id and stores the slot verbatim.
        let mut owned = vec![(OWNER.id().to_owned(), Some(encode_uuid_tag(owner)))];
        let assigned = PersonalStorageContentsLoot::apply_to_patch_list(
            Some(&be_tag),
            &mut owned,
            sink.as_ref(),
        )
        .unwrap();
        assert_eq!(assigned, Some(sink.next));
        assert_eq!(
            last_component_uuid(
                owned.iter().map(|(k, v)| (k.as_str(), v.as_ref())),
                PERSONAL_STORAGE_ID.id()
            ),
            Some(sink.next)
        );
        let stored = sink.stored.lock().unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].0, owner);
        assert_eq!(stored[0].1, sink.next);
        assert_eq!(stored[0].2.len(), 1);
        assert_eq!(stored[0].2[0].0, 19);
        assert_eq!(
            stored[0].2[0].1.get(&JavaString::from("components")),
            Some(&Tag::Compound(comps))
        );
        drop(stored);

        // Empty barrel drops without attaching storage_id (`areContainersEmpty`, line 48).
        let mut empty_be = Compound::new();
        empty_be.insert(
            JavaString::from("id"),
            Tag::String("mekanism:personal_barrel".into()),
        );
        let mut empty_drop = vec![(OWNER.id().to_owned(), Some(encode_uuid_tag(owner)))];
        assert_eq!(
            PersonalStorageContentsLoot::apply_to_patch_list(
                Some(&Tag::Compound(empty_be)),
                &mut empty_drop,
                sink.as_ref()
            )
            .unwrap(),
            None
        );
        assert_eq!(empty_drop.len(), 1);

        install_loot_sink(sink.clone());
        assert!(current_loot_sink().is_some());
    }
}
