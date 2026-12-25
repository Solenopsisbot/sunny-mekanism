// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;
use mod_api::__private::game::Fields;
use mod_api::__private::{SnapshotEntry, SnapshotJournalId};
use mod_api::testing::{FakeLevel, FakeMenus, FakePayload, FakePlayers};
use sunrise_mod_runtime::attachments::{self, AttachmentAccess, Attachments};

pub(crate) fn holder_key(holder: AttachmentHolder) -> Holder {
    match holder {
        AttachmentHolder::Entity(entity) => Holder::Entity(entity.id().get()),
        AttachmentHolder::Player(player) => Holder::Player(player.uuid()),
        AttachmentHolder::BlockEntity(entity) => Holder::BlockEntity(entity.fields().position),
        AttachmentHolder::Chunk(chunk) => Holder::Chunk(chunk.pos()),
        AttachmentHolder::Level(_) => Holder::Level,
        AttachmentHolder::Menu(menu) => menu.holder(),
        _ => Holder::Level,
    }
}

/// The fixture's own tables, which the fake's journal knows nothing of: [`Unwind`] puts them
/// back when a transaction aborts.
struct Tables {
    slots: HashMap<(BlockEntityRef, u32), SlotAnswer>,
    block_states_at: HashMap<(LevelRef, [i32; 3]), BlockState>,
    block_entity_nbt: HashMap<BlockEntityRef, Compound>,
    dirty: HashSet<BlockEntityRef>,
    notices: Vec<(LevelRef, [i32; 3])>,
    window_writes: Vec<usize>,
    tickets: HashSet<Ticket>,
    advancement_grants: std::collections::BTreeMap<(u128, Identifier), HashSet<String>>,
    triggered_criteria: Vec<(u128, Identifier)>,
    player_messages: Vec<(u128, Text)>,
    chat_messages: HashMap<PlayerRef, Vec<Text>>,
    holder_attachments: HashMap<Holder, Attachments>,
    entity_positions: HashMap<EntityRef, [f64; 3]>,
    entity_rotations: HashMap<EntityRef, [f32; 2]>,
    entity_velocities: HashMap<EntityRef, [f64; 3]>,
    spawned_drops: Vec<(EntityRef, ItemStack, f32)>,
    entity_custom_names: HashMap<EntityRef, Option<Text>>,
    living_equipment: HashMap<(u32, usize), ItemStack>,
    sim: EntitySimState,
    item_entities: HashMap<EntityRef, ItemStack>,
    discarded_entities: HashSet<EntityRef>,
    spawned_items: Vec<SpawnedItem>,
    awarded_experience: Vec<(LevelRef, [f64; 3], u32)>,
    living_health: HashMap<EntityRef, f32>,
    shield_wear: Vec<(EntityRef, f32, i32)>,
    entity_fire_ticks: HashMap<EntityRef, i32>,
    entity_hurt_log: Vec<(EntityRef, String, f32)>,
    break_effects: Vec<(LevelRef, [i32; 3], BlockState)>,
    game_events: Vec<(LevelRef, String, [f64; 3])>,
    menu_cursors: HashMap<MenuRef, ItemStack>,
    menu_carried: HashMap<MenuRef, Option<ItemStack>>,
    menu_slot_places: HashMap<MenuRef, Vec<MenuSlotPlace>>,
    menu_block_slots: HashMap<MenuRef, (BlockEntityRef, Vec<Option<usize>>)>,
    menu_player_slot_base: HashMap<MenuRef, usize>,
    opened_block_menus: HashMap<u128, (BlockEntityRef, MenuRef)>,
    player_stats: HashMap<(mod_api::PlayerRef, mod_api::StatType, String), i32>,
    awarded_recipes: Vec<(u128, Vec<String>)>,
    discovered_recipes: HashMap<u128, HashSet<String>>,
    resident_chunks: HashSet<(LevelRef, [i32; 2])>,
    unloaded_chunks: HashSet<(LevelRef, [i32; 2])>,
    loaded_chunks: Vec<(LevelRef, [i32; 2])>,
    level_clock_times: HashMap<LevelRef, i64>,
    level_weather: HashMap<LevelRef, (f32, f32)>,
    placed_features: Vec<(LevelRef, String, [i32; 3], Option<String>)>,
}

impl Tables {
    fn capture(host: &TestHost) -> Self {
        Self {
            slots: host.slots.clone(),
            block_states_at: host.block_states_at.clone(),
            block_entity_nbt: host.block_entity_nbt.clone(),
            dirty: host.dirty_entities.clone(),
            notices: host.notices.clone(),
            window_writes: host.window_writes.clone(),
            tickets: host.forced.clone(),
            advancement_grants: host.advancement_grants.clone(),
            triggered_criteria: host.triggered_criteria.clone(),
            player_messages: host.player_messages.clone(),
            chat_messages: host.chat_messages.clone(),
            holder_attachments: host.holder_attachments.clone(),
            entity_positions: host.entity_positions.clone(),
            entity_rotations: host.entity_rotations.clone(),
            entity_velocities: host.entity_velocities.clone(),
            spawned_drops: host.spawned_drops.clone(),
            entity_custom_names: host.entity_custom_names.clone(),
            living_equipment: host.living_equipment.clone(),
            sim: host.sim.clone(),
            item_entities: host.item_entities.clone(),
            discarded_entities: host.discarded_entities.clone(),
            spawned_items: host.spawned_items.clone(),
            awarded_experience: host.awarded_experience.clone(),
            living_health: host.living_health.clone(),
            shield_wear: host.shield_wear.clone(),
            entity_fire_ticks: host.entity_fire_ticks.clone(),
            entity_hurt_log: host.entity_hurt_log.clone(),
            break_effects: host.break_effects.clone(),
            game_events: host.game_events.clone(),
            menu_cursors: host.menu_cursors.clone(),
            menu_carried: host.menu_carried.clone(),
            menu_slot_places: host.menu_slot_places.clone(),
            menu_block_slots: host.menu_block_slots.clone(),
            menu_player_slot_base: host.menu_player_slot_base.clone(),
            opened_block_menus: host.opened_block_menus.clone(),
            player_stats: host.player_stats.clone(),
            awarded_recipes: host.awarded_recipes.clone(),
            discovered_recipes: host.discovered_recipes.clone(),
            resident_chunks: host.resident_chunks.clone(),
            unloaded_chunks: host.unloaded_chunks.clone(),
            loaded_chunks: host.loaded_chunks.clone(),
            level_clock_times: host.level_clock_times.clone(),
            level_weather: host.level_weather.clone(),
            placed_features: host.placed_features.clone(),
        }
    }

    fn restore(host: &mut TestHost, saved: Self) {
        host.slots = saved.slots;
        host.block_states_at = saved.block_states_at;
        host.block_entity_nbt = saved.block_entity_nbt;
        host.dirty_entities = saved.dirty;
        host.notices = saved.notices;
        host.window_writes = saved.window_writes;
        host.forced = saved.tickets;
        host.advancement_grants = saved.advancement_grants;
        host.triggered_criteria = saved.triggered_criteria;
        host.player_messages = saved.player_messages;
        host.chat_messages = saved.chat_messages;
        // Restore existing holders in place so their `AttachmentIndex` registrations stay live.
        host.holder_attachments
            .retain(|key, _| saved.holder_attachments.contains_key(key));
        for (holder, contents) in saved.holder_attachments {
            host.holder_attachments
                .entry(holder)
                .or_default()
                .replace_contents(contents);
        }
        host.entity_positions = saved.entity_positions;
        host.entity_rotations = saved.entity_rotations;
        host.entity_velocities = saved.entity_velocities;
        host.spawned_drops = saved.spawned_drops;
        host.entity_custom_names = saved.entity_custom_names;
        host.living_equipment = saved.living_equipment;
        host.sim = saved.sim;
        host.item_entities = saved.item_entities;
        host.discarded_entities = saved.discarded_entities;
        host.spawned_items = saved.spawned_items;
        host.awarded_experience = saved.awarded_experience;
        host.living_health = saved.living_health;
        host.shield_wear = saved.shield_wear;
        host.entity_fire_ticks = saved.entity_fire_ticks;
        host.entity_hurt_log = saved.entity_hurt_log;
        host.break_effects = saved.break_effects;
        host.game_events = saved.game_events;
        host.menu_cursors = saved.menu_cursors;
        host.menu_carried = saved.menu_carried;
        host.menu_slot_places = saved.menu_slot_places;
        host.menu_block_slots = saved.menu_block_slots;
        host.menu_player_slot_base = saved.menu_player_slot_base;
        host.opened_block_menus = saved.opened_block_menus;
        host.player_stats = saved.player_stats;
        host.awarded_recipes = saved.awarded_recipes;
        host.discovered_recipes = saved.discovered_recipes;
        host.resident_chunks = saved.resident_chunks;
        host.unloaded_chunks = saved.unloaded_chunks;
        host.loaded_chunks = saved.loaded_chunks;
        host.level_clock_times = saved.level_clock_times;
        host.level_weather = saved.level_weather;
        host.placed_features = saved.placed_features;
    }
}

/// The fake's own state, as its journal snapshots it.
type FakeParts = (
    FakePlayers,
    FakeLevel,
    FakeMenus,
    Vec<FakePayload>,
    Attachments,
    HashMap<LevelRef, Attachments>,
);

fn fake_parts(host: &TestHost) -> FakeParts {
    (
        host.fake.players.clone(),
        host.fake.level.clone(),
        host.fake.menus.clone(),
        host.fake.payloads.clone(),
        host.fake.attachments.clone(),
        host.fake.level_attachments.clone(),
    )
}

fn restore_fake_parts(
    host: &mut TestHost,
    (players, level, menus, payloads, attachments, level_attachments): FakeParts,
) {
    host.fake.players = players;
    host.fake.level = level;
    host.fake.payloads = payloads;
    host.fake.menus = menus;
    host.fake.attachments.replace_contents(attachments);
    host.fake.level_attachments = level_attachments;
}

/// Puts the fixture's tables back unless the transaction committed, on a `false` return and
/// on a panic alike.
struct Unwind<'a> {
    host: &'a mut TestHost,
    tables: Option<Tables>,
    commit: bool,
}

impl Drop for Unwind<'_> {
    fn drop(&mut self) {
        if !self.commit {
            Tables::restore(self.host, self.tables.take().expect("captured once"));
        }
    }
}

impl attachments::AttachmentHost for TestHost {
    fn validate_attachment(
        &self,
        _namespace: &str,
        _name: &str,
        _sync: bool,
    ) -> Result<(), AttachmentError> {
        Ok(())
    }

    fn lent_attachments(
        &self,
        holder: Holder,
    ) -> Result<Option<&attachments::Attachments>, AttachmentError> {
        match holder {
            Holder::Player(_) | Holder::Entity(_) => Ok(self.holder_attachments.get(&holder)),
            Holder::Level => {
                if self.indexed_attachments_active && self.holder_attachments.contains_key(&holder)
                {
                    return Ok(self.holder_attachments.get(&holder));
                }
                let active = self.active_level.unwrap_or_else(|| self.fake.level.level());
                if active == self.fake.level.level() {
                    Ok(Some(&self.fake.attachments))
                } else {
                    Ok(self.fake.level_attachments.get(&active))
                }
            }
            _ if self.indexed_attachments_active => Ok(self.holder_attachments.get(&holder)),
            _ => Ok(Some(&self.fake.attachments)),
        }
    }

    fn attachments(
        &mut self,
        holder: Holder,
        _access: AttachmentAccess,
    ) -> Result<&mut attachments::Attachments, AttachmentError> {
        match holder {
            Holder::Player(_) | Holder::Entity(_) => {
                Ok(self.holder_attachments.entry(holder).or_default())
            }
            Holder::Level => {
                if self.indexed_attachments_active && self.holder_attachments.contains_key(&holder)
                {
                    return Ok(self.holder_attachments.entry(holder).or_default());
                }
                let active = self.active_level.unwrap_or_else(|| self.fake.level.level());
                if active == self.fake.level.level() {
                    Ok(&mut self.fake.attachments)
                } else {
                    Ok(self.fake.level_attachments.entry(active).or_default())
                }
            }
            _ if self.indexed_attachments_active => {
                Ok(self.holder_attachments.entry(holder).or_default())
            }
            _ => Ok(&mut self.fake.attachments),
        }
    }
}

impl ModStateHost for TestHost {
    fn attachments(&mut self) -> &mut dyn AttachmentStore {
        self
    }
    fn attachments_read(&self) -> &dyn AttachmentStoreRead {
        self
    }
    fn attachment_query(
        &self,
        key: &AttachmentCaptureKey<'_>,
    ) -> Result<AttachmentBatch, AttachmentError> {
        let (namespace, name) = key.id();
        let rows = self
            .index
            .lock()
            .expect("attachment index")
            .snapshot_named(namespace, name);
        Ok(attachments::AttachmentBatch::new(rows)
            .in_scope(&self.scopes)
            .into())
    }
    fn attachment_read_scope(&self) -> Result<AttachmentReadScope<'_>, AttachmentRowError> {
        Ok(mod_api::__private::game::attachment_read_scope(
            &self.scopes,
        ))
    }
}
impl ModStateBackendMut for TestHost {
    fn level_attachments(
        &mut self,
        level: LevelRef,
        visit: &mut dyn FnMut(&mut dyn AttachmentStore),
    ) -> Result<(), AttachmentError> {
        self.fake.level_attachments(level, visit)
    }
}
impl ModStateServerHost for TestHost {
    fn transaction_lifecycle(&self) -> TransactionLifecycle {
        if self.fake.journal.depth() == 0 {
            TransactionLifecycle::None
        } else {
            TransactionLifecycle::Open
        }
    }
}
impl ServerHost for TestHost {
    fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
        Some(BackendMutRef::of(self))
    }
    fn with_transaction_scope(
        &mut self,
        callback: &mut dyn for<'a> FnMut(&'a mut dyn ServerHost, &'a TransactionContext) -> bool,
    ) -> Result<bool, TransactionScopeError> {
        struct Frame<'a> {
            host: &'a mut TestHost,
            parent: u64,
        }
        impl Drop for Frame<'_> {
            fn drop(&mut self) {
                self.host.scopes.leave(self.parent);
            }
        }
        let parent = self.scopes.enter();
        let frame = Frame { host: self, parent };
        // One frame, the fake's journal's: the fake's writes are checked against its own
        // journal, so the frame the code under test is given has to be the one it checks. The
        // frame puts the fake back itself; the fixture's tables ride on [`Unwind`].
        let mut unwind = Unwind {
            host: frame.host,
            tables: None,
            commit: false,
        };
        unwind.tables = Some(Tables::capture(&*unwind.host));
        let committed = FakeJournal::with_scope(
            &mut *unwind.host,
            |h| &mut h.fake.journal,
            fake_parts,
            restore_fake_parts,
            callback,
        );
        unwind.commit = matches!(committed, Ok(true));
        // The shared journal restores queued work on abort, but only FakeHost's
        // outer scope publishes it. Let it settle the queues once the fixture's
        // last frame commits, with no further writes in the callback.
        if unwind.commit && unwind.host.fake.journal.depth() == 0 {
            return unwind.host.fake.with_transaction_scope(&mut |_, _| true);
        }
        committed
    }
    fn with_current_transaction_scope(
        &mut self,
        callback: &mut dyn for<'a> FnMut(&'a mut dyn ServerHost, &'a TransactionContext),
    ) -> Result<(), TransactionUnavailable> {
        FakeJournal::with_current_scope(self, |h| &h.fake.journal, callback)
    }
    fn with_scratch_stack_scope(
        &mut self,
        stack: ItemStack,
        callback: &mut dyn for<'loan> FnMut(
            &'loan mut dyn ServerHost,
            &'loan TransactionContext,
            &'loan ItemPlace,
        ) -> bool,
    ) -> Result<Option<Option<ItemStack>>, ScratchScopeError> {
        self.fake.with_scratch_stack_scope(stack, callback)
    }
    fn with_scratch_slots_scope(
        &mut self,
        stack: ItemStack,
        callback: &mut dyn for<'loan> FnMut(
            &'loan mut dyn ServerHost,
            &'loan TransactionContext,
            &'loan ItemPlace,
        ) -> bool,
    ) -> Result<Option<(Option<ItemStack>, Option<ItemStack>)>, ScratchScopeError> {
        self.fake.with_scratch_slots_scope(stack, callback)
    }
    fn transaction_matches(&self, tx: Option<&TransactionContext>) -> bool {
        self.fake.journal.matches(tx)
    }
    fn enlist_snapshot_journal(
        &mut self,
        tx: &TransactionContext,
        id: SnapshotJournalId,
        capture: &mut dyn FnMut() -> SnapshotEntry,
    ) -> Result<(), InvalidTransactionContext> {
        self.fake.journal.enlist_snapshot_journal(tx, id, capture)
    }
}

impl TestHost {
    /// Saves `holder`'s attachment store to canonical `sunrise:attachments` NBT using each
    /// registered attachment's persistence codec.
    pub fn save_holder_attachments(&self, holder: AttachmentHolder) -> Result<Compound, String> {
        let key = holder_key(holder);
        let Some(store) = self.holder_attachments.get(&key) else {
            return Ok(Compound::new());
        };
        store
            .try_to_nbt(attachments::CodecContext::empty())
            .map_err(|error| format!("{error:?}"))
    }

    /// Loads saved `sunrise:attachments` NBT into `holder`'s attachment store (replacing prior
    /// in-memory state, as reopening a saved entity or block entity does).
    pub fn load_holder_attachments(&mut self, holder: AttachmentHolder, saved: Compound) {
        let key = holder_key(holder);
        self.holder_attachments
            .insert(key, attachments::Attachments::from_nbt(saved));
    }

    /// Captures `EntityRenderAttachments` by applying synced `(namespace, name, compound)`
    /// payloads onto a client attachment store, matching the client sync boundary.
    pub fn capture_synced_entity_render_attachments(
        synced: &[(&str, &str, Compound)],
    ) -> EntityRenderAttachments {
        let mut client_store = attachments::Attachments::default();
        for (namespace, name, value) in synced {
            client_store.apply_sync(attachments::AttachmentSync {
                namespace: JavaString::from(*namespace),
                name: JavaString::from(*name),
                value: Some(value.clone()),
            });
        }
        mod_api::__private::game::capture_entity_render_attachments(&client_store)
    }
}
