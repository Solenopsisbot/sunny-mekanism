// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Test-only extensions to Sunrise's FakeHost. Seed the fake's registries, level, players
//! and data maps normally. The additional tables script individual handle calls.

mod advancements;
mod entities;
mod laser;
mod services;
mod transactions;
mod world;

pub use advancements::{TestAdvancement, TestCriterion};
pub use entities::{
    EntitySimState, EntitySoundRecord, HurtRecord, SentParticleRecord, SpawnedEntityRecord,
    SpawnedItemRecord, fluid_state, player_abilities,
};
pub use world::{
    TestLevel, resolve_all_block_parts, resolve_block_keys, resolve_block_parts,
    resolve_living_entity_types,
};

use mod_api::__private::game::{BackendMutRefOf, ClientBackendMutRefOf};
use mod_api::prelude::*;
use mod_api::testing::{FakeHost, FakeJournal};
use mod_api::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use sunrise_mod_runtime::attachments::{AttachmentQueryScopes, index::AttachmentIndex};

type Ticket = (TicketController, TicketOwner, ChunkRef, bool);
type SlotAnswer = Result<Option<ItemStack>, BlockEntityItemError>;
/// The validity flags a `BlockCapabilityCache` keeps for push invalidation: the position's
/// and the mod session's.
pub type Listener = (Arc<AtomicBool>, Arc<AtomicBool>);
/// Recorded item entity spawned via `LevelRef::spawn_item` / `spawn_item_with_motion`:
/// `(level, position, motion, stack, pickup_delay)`.
pub type SpawnedItem = (LevelRef, [f64; 3], [f64; 3], ItemStack, i32);
/// Lookup key for scripted crafting-grid recipe matches: `(recipe_type, width, height, slots)`.
pub type CraftingRecipeKey = (String, u32, u32, Vec<Option<ItemKey>>);

#[derive(Default)]
pub struct TestHost {
    pub fake: FakeHost,
    pub slots: HashMap<(BlockEntityRef, u32), SlotAnswer>,
    pub signals: HashMap<(LevelRef, [i32; 3]), bool>,
    pub fluid_placement: HashMap<(LevelRef, [i32; 3], FluidKey), bool>,
    pub profiles: Vec<AccountProfile>,
    pub trackers: HashMap<EntityRef, Vec<PlayerRef>>,
    pub entity_positions: HashMap<EntityRef, [f64; 3]>,
    pub sound_scales: HashMap<SoundSource, f32>,
    pub notices: Vec<(LevelRef, [i32; 3])>,
    pub window_writes: Vec<usize>,
    pub forced: HashSet<Ticket>,
    /// Scripted block states and saved payloads for resident block-entity tests.
    pub block_states_at: HashMap<(LevelRef, [i32; 3]), BlockState>,
    pub block_entity_nbt: HashMap<BlockEntityRef, Compound>,
    pub block_entity_templates: HashMap<BlockKey, &'static str>,
    /// Container slot counts to initialize when `set_block` creates a replacement block entity.
    pub block_entity_slot_counts: HashMap<BlockKey, u32>,
    /// Positions where `level_set_block` refuses the write with `Ok(false)`.
    pub refuse_set_block: HashSet<(LevelRef, [i32; 3])>,
    pub state_properties: HashMap<BlockState, HashMap<String, String>>,
    /// Block states whose `BlockStates::replaceable` answers `Some(true)`.
    pub replaceable_states: HashSet<BlockState>,
    /// Scripted block tag memberships (`Tags::block_in_tag`).
    pub block_tag_members: HashMap<TagKey<BlockKey>, HashSet<BlockKey>>,
    pub dirty_entities: HashSet<BlockEntityRef>,
    /// The open world's folder for the tests that script it; unscripted, no world is open.
    pub world_dir: Option<std::path::PathBuf>,
    /// Distance advertised by the logical server player list, in chunks.
    pub view_distance: Option<i32>,
    index: Arc<Mutex<AttachmentIndex<AttachmentHolder>>>,
    scopes: AttachmentQueryScopes,
    /// Whether [`Self::index_attachments`] has been called, enabling per-holder maps for all
    /// holder kinds (including block entities) instead of sharing `fake.attachments`.
    indexed_attachments_active: bool,
    /// The clock of each fixture level; advances independently of transactions.
    pub level_game_times: HashMap<LevelRef, i64>,
    /// Scripted time-of-day ticks (`Level.getOverworldClockTime`) per fixture level.
    pub level_day_times: HashMap<LevelRef, i64>,
    /// Scripted `(rain, thunder)` strengths per fixture level.
    pub level_weather: HashMap<LevelRef, (f32, f32)>,
    /// Scripted sky-light reduction (`Level.getSkyDarken`) per fixture level.
    pub level_sky_darken: HashMap<LevelRef, i32>,
    /// Scripted open-sky visibility (`BlockAndLightGetter.canSeeSky`) per level position.
    pub level_can_see_sky: HashMap<(LevelRef, [i32; 3]), bool>,
    /// Scripted dimension type metadata (`Level.dimensionType`) per fixture level.
    pub level_dimension_types: HashMap<LevelRef, LevelDimensionType<'static>>,
    /// Scripted world fluid states (`Level.getFluidState`) per level position.
    pub level_fluid_states: HashMap<(LevelRef, [i32; 3]), FluidState>,
    /// Scripted cooking-fuel burn times (`FuelValues.burnDuration`) per item key.
    pub item_burn_times: HashMap<ItemKey, i32>,
    /// Scripted item data for `BlockStatesHost::item_crafting_remainder`.
    pub item_crafting_remainders: HashMap<ItemKey, ItemStack>,
    /// Registered entry ids by registry, with the merged tags each entry belongs to.
    pub registry_entry_tags: HashMap<String, HashMap<String, HashSet<String>>>,
    /// Biome id, height-adjusted temperature and precipitation at a scripted world position.
    pub biome_samples: HashMap<(LevelRef, [i32; 3]), (String, f32, Precipitation)>,
    /// Registered base climate for a biome in a level.
    pub biome_properties: HashMap<(LevelRef, String), BiomeProperties>,
    /// Explicit shift-key state of each scripted player.
    pub sneaking: HashMap<EntityRef, bool>,
    /// Successful saved-stack decodes keyed by the exact SNBT supplied to the host.
    pub snbt_items: HashMap<String, ItemStack>,
    /// Scripted item tags (`Tags::item_tags`): the names of the tags holding an item.
    pub item_tags: HashMap<ItemKey, Vec<Identifier>>,
    /// Scripted item tag members (`Tags::items`), in vanilla's order, by the tag's key.
    pub tag_members: HashMap<TagKey<ItemKey>, Vec<ItemKey>>,
    /// The riders of an entity (`Entity.getPassengers`), in boarding order. Unscripted, it rides
    /// nothing.
    pub entity_passengers: HashMap<EntityRef, Vec<EntityRef>>,
    /// The entities that are living entities (`LivingEntity`), each with its
    /// `Entity.canUsePortal` answer. Unscripted, an entity is not living (`Host::living` is None)
    /// and has no portal answer.
    pub living_can_use_portal: HashMap<EntityRef, bool>,
    /// Scripted entity type tags: a tag's id to the entity type ids it holds. Unscripted, a tag
    /// holds nothing.
    pub entity_type_tags: HashMap<String, HashSet<String>>,
    /// Scripted yaw and pitch in degrees (`Entity.getYRot`, `getXRot`). Unscripted, an entity's
    /// rotation is absent, as its position is.
    pub entity_rotations: HashMap<EntityRef, [f32; 2]>,
    /// Scripted `Entity.getSoundSource` per entity (`Neutral` for a pig). Unscripted, absent.
    pub entity_sound_sources: HashMap<EntityRef, SoundSource>,
    /// The datapack registries each fixture level publishes, by registry and lexically-ordered
    /// entry id. Replacing a level's map is a reload: entries the new map omits disappear.
    pub datapacks: HashMap<(LevelRef, String), std::collections::BTreeMap<String, DatapackEntry>>,
    /// Statistics awarded through `Player.awardStat`, summed per player, stat type and key
    /// (`ServerStatsCounter`). Unscripted, a player has counted nothing.
    pub player_stats: HashMap<(mod_api::PlayerRef, mod_api::StatType, String), i32>,
    /// Scripted watchers per chunk (`ChunkMap.getPlayers(pos, false)`), in the server's player
    /// order. Unscripted, nobody watches a chunk.
    pub chunk_watchers: HashMap<ChunkRef, Vec<PlayerRef>>,
    /// Loaded advancements for `PlayerRef::advancement_progress` / `trigger_criterion` fixtures.
    pub advancements: std::collections::BTreeMap<Identifier, TestAdvancement>,
    /// Granted criteria per `(player_uuid, advancement_id)`.
    pub advancement_grants: std::collections::BTreeMap<(u128, Identifier), HashSet<String>>,
    /// Every `PlayerRef::trigger_criterion` call that reached a live server player, in order.
    pub triggered_criteria: Vec<(u128, Identifier)>,
    /// System chat lines delivered via `PlayerRef::tell`, in order.
    pub player_messages: Vec<(u128, Text)>,
    /// Chat lines delivered via `PlayerRef::tell`, grouped by player.
    pub chat_messages: HashMap<PlayerRef, Vec<Text>>,
    /// Scripted vertical bounds `(min_y, height)` per level (`LevelRef::height`).
    pub level_heights: HashMap<LevelRef, (i32, i32)>,
    /// Scripted `Block.asItem` (`BlockStatesHost::block_item`).
    pub block_items: HashMap<BlockKey, ItemKey>,
    /// Scripted `Block.byItem` (`BlockStatesHost::item_block`).
    pub item_blocks: HashMap<ItemKey, BlockKey>,
    /// Scripted `BlockState.getFluidState` (`BlockStatesBackend::block_state_fluid_state`).
    pub state_fluids: HashMap<BlockState, FluidState>,
    /// Scripted `Level.getFluidState` (`LevelFluidsBackend::level_fluid_state`).
    pub fluid_states_at: HashMap<(LevelRef, [i32; 3]), FluidState>,
    /// Scripted `BucketItem.content` (`BlockStatesBackend::bucket_fluid`).
    pub bucket_fluids: HashMap<ItemKey, FluidKey>,
    /// Scripted block-entity types attached to a block (`KeysHost::block_entity_types_of`).
    pub block_entity_types: HashMap<BlockKey, Vec<BlockEntityTypeKey>>,
    /// Scripted block-entity type tags (`Tags::block_entity_type_tags`).
    pub block_entity_type_tags: HashMap<BlockEntityTypeKey, Vec<Identifier>>,
    /// Authoritative registry tag tables (`Tags::registry_tag_names` / `Tags::registry_tag`).
    /// Keyed by canonical registry id and tag id; an absent registry key reports unavailable
    /// (`None` / `TagMembers::Unavailable`).
    pub registry_tags: HashMap<String, HashMap<String, Vec<Identifier>>>,
    /// Scripted `Entity.pick` raycast hits (`EntitySightBackend::entity_pick`).
    pub entity_picks: HashMap<EntityRef, ClipHit>,
    /// Scripted living-entity attribute values (`LivingBackend::living_attribute_value`).
    pub living_attributes: HashMap<(EntityRef, String), f64>,
    /// Scripted client local player (`MenusClientHost::local_player`).
    pub client_local_player: Option<PlayerRef>,
    /// The local player in a client-side fixture (`MenusClientHost::local_player`).
    pub local_player: Option<PlayerRef>,
    /// Client pause state (`ClientViewClientHost::is_paused`).
    pub client_paused: bool,
    /// Client tick rate (`ClientViewClientHost::tick_rate`).
    pub client_tick_rate: Option<ClientTickRate>,
    /// Client particles submitted through `EffectsClientHost::add_particle`, in call order.
    pub particles: Vec<(ParticleOptions, [f64; 3], [f64; 3])>,
    /// Entities explicitly marked dead (`EntityLifetimeBackend::entity_is_alive` -> `Some(false)`).
    pub dead_entities: HashSet<EntityRef>,
    /// Per-level server random streams lent by `LevelRef::with_random`.
    pub server_level_randoms: HashMap<LevelRef, LegacyRandomSource>,
    /// Per-level client random streams lent by `LevelRef::with_random`.
    pub client_level_randoms: HashMap<LevelRef, LegacyRandomSource>,
    /// The active level for ticking and unqualified attachment access; defaults to `fake.level.level()`.
    pub active_level: Option<LevelRef>,
    /// Per-holder attachment maps for players and entities (`Holder::Player`, `Holder::Entity`),
    /// keeping multiple players/entities isolated rather than sharing `fake.attachments`.
    pub holder_attachments: HashMap<Holder, sunrise_mod_runtime::attachments::Attachments>,
    /// Scripted general-entity, projectile-hit, item-entity, fire, and living-use state.
    pub sim: EntitySimState,
    /// Positions whose block state acts as a redstone conductor (`LevelRef::is_redstone_conductor`).
    pub redstone_conductors: HashSet<(LevelRef, [i32; 3])>,
    /// Slot places backed on an open menu through `MenuRef::back_slots`.
    pub menu_slot_places: HashMap<MenuRef, Vec<MenuSlotPlace>>,
    /// Block-entity slot mappings for menus opened on a container block entity (`None` = native /
    /// provider-backed slot, `Some(handler)` = engine container slot on the block entity).
    pub menu_block_slots: HashMap<MenuRef, (BlockEntityRef, Vec<Option<usize>>)>,
    /// Block entity menus opened through `PlayerRef::open_menu`, keyed by player UUID.
    pub opened_block_menus: HashMap<u128, (BlockEntityRef, MenuRef)>,
    /// Scripted game modes (`PlayerRef::game_mode`, `is_creative`, `is_spectator`,
    /// `has_infinite_materials`). Unscripted, falls back to `fake`.
    pub player_game_modes: HashMap<PlayerRef, GameMode>,
    next_block_menu_gen: u64,
    /// Scripted single-input recipe matches for `LevelRef::recipe_for`, keyed by `(recipe_type, item)`.
    pub recipe_matches: HashMap<(String, ItemKey), RecipeMatch>,
    /// Scripted crafting-grid recipe matches for `LevelRef::recipe_for` (`RecipeInput::Crafting`),
    /// keyed by `(recipe_type, width, height, row-major item keys)`.
    pub crafting_recipes: HashMap<CraftingRecipeKey, RecipeMatch>,
    /// Live carried cursor stack per open menu (`MenuRef::carried`, `ItemPlace::PlayerCursor`).
    pub menu_carried: HashMap<MenuRef, Option<ItemStack>>,
    /// Starting menu slot index of the 36 appended player inventory slots for menus using
    /// `ViewerInventory` / `ItemPlace::MenuSlot`.
    pub menu_player_slot_base: HashMap<MenuRef, usize>,
    /// Recipes currently discovered in each player's recipe book (`PlayerRef::has_discovered_recipe`).
    pub discovered_recipes: HashMap<u128, HashSet<String>>,
    /// Scripted item hover names (`ItemsHost::hover_name`).
    pub item_hover_names: HashMap<ItemKey, Text>,
    /// Experience orbs awarded through `LevelRef::award_experience`, in order.
    pub awarded_experience: Vec<(LevelRef, [f64; 3], u32)>,
    /// Recipes awarded through `PlayerRef::award_recipes`, in order.
    pub awarded_recipes: Vec<(u128, Vec<String>)>,
    /// Velocities written through `EntityRef::set_delta_movement`.
    pub entity_velocities: HashMap<EntityRef, [f64; 3]>,
    /// Item stacks spawned via `EntityRef::spawn_at_location`, in order.
    pub spawned_drops: Vec<(EntityRef, ItemStack, f32)>,
    /// Entities discarded via `EntityRef::discard`.
    pub discarded_entities: HashSet<EntityRef>,
    /// Custom names stored on entities via `EntityRef::set_custom_name` / read by `custom_name`.
    pub entity_custom_names: HashMap<EntityRef, Option<Text>>,
    /// Per-entity tick counters read by `EntityRef::tick_count`.
    pub entity_tick_counts: HashMap<EntityRef, i32>,
    /// Scripted entity bounding boxes (`Entity.getBoundingBox`).
    pub entity_boxes: HashMap<EntityRef, [[f64; 3]; 2]>,
    /// Optional explicit clip outcome per level (overrides block-state scan in `level_clip`).
    pub clip_outcomes: HashMap<LevelRef, ClipOutcome>,
    /// Scripted `BlockState.getDestroySpeed` values.
    pub block_destroy_speeds: HashMap<BlockState, f32>,
    /// Scripted `(drops, xp)` for `level_collect_block_drops` and `level_destroy_block`.
    pub block_drops: HashMap<(LevelRef, [i32; 3]), (Vec<ItemStack>, u32)>,
    /// Live dropped `ItemEntity` stacks keyed by entity handle.
    pub item_entities: HashMap<EntityRef, ItemStack>,
    /// Item entities spawned via `LevelRef::spawn_item` / `spawn_item_with_motion`.
    pub spawned_items: Vec<SpawnedItem>,
    /// Living entity health (`LivingEntity.getHealth`).
    pub living_health: HashMap<EntityRef, f32>,
    /// Living entity equipment slots (`ItemPlace::Equipment`, `LivingRef::with_equipment`),
    /// keyed by `(entity_id, slot as usize)` since `EquipmentSlot` is `#[repr(usize)]` without `Hash`.
    pub living_equipment: HashMap<(u32, usize), ItemStack>,
    /// Scripted `LivingRef::resolve_blocked_damage` previews.
    pub shield_blocks: HashMap<EntityRef, BlockedHit>,
    /// Recorded `LivingRef::hurt_blocking_item` calls `(entity, blocked, shield_damage)`.
    pub shield_wear: Vec<(EntityRef, f32, i32)>,
    /// Entities immune to laser damage (`Entity.isInvulnerableTo`).
    pub invulnerable_entities: HashSet<EntityRef>,
    /// Entities immune to fire (`Entity.fireImmune`).
    pub entity_fire_immune: HashSet<EntityRef>,
    /// Remaining fire ticks (`Entity.getRemainingFireTicks`).
    pub entity_fire_ticks: HashMap<EntityRef, i32>,
    /// Ordered `EntityRef::hurt` calls `(entity, damage_type, amount)`.
    pub entity_hurt_log: Vec<(EntityRef, String, f32)>,
    /// Levels marked hardcore (`LevelRef::is_hardcore`).
    pub hardcore_levels: HashSet<LevelRef>,
    /// Recorded `LevelRef::block_break_effect` calls.
    pub break_effects: Vec<(LevelRef, [i32; 3], BlockState)>,
    /// Recorded `LevelRef::game_event` calls.
    pub game_events: Vec<(LevelRef, String, [f64; 3])>,
    /// Scripted online players per level (`LevelRef::visit_online_players`), in level order.
    pub online_players: HashMap<LevelRef, Vec<PlayerRef>>,
    /// Optional per-player stack count cap for `PlayerRef::give_stack`; once `given.len() >= cap`,
    /// `player_give_stack` returns `Ok(Some(stack))` (overflow could not be dropped) without
    /// mutating the player's inventory.
    pub give_stack_limit: HashMap<u128, usize>,
    /// Additional open server levels beyond `fake.level.level()` (for cross-dimension commands
    /// and `Levels::visit_levels`).
    pub extra_levels: Vec<LevelRef>,
    /// Resident chunks tracked for `/mek chunk flush` (`LevelRef::unload_unneeded_chunks`).
    /// Unforced chunks in this set are dropped into `unloaded_chunks` on flush.
    pub resident_chunks: HashSet<(LevelRef, [i32; 2])>,
    /// Chunks explicitly marked unloaded (`host.chunk` -> `None`, `level.is_loaded` -> `false`).
    pub unloaded_chunks: HashSet<(LevelRef, [i32; 2])>,
    /// Scripted clock markers (`LevelRef::clock_marker_time`), e.g. `"minecraft:noon" -> 6000`.
    pub clock_markers: HashMap<(LevelRef, String), i64>,
    /// Clock times written via `LevelRef::set_clock_time` (`LevelRef::clock_time`).
    pub level_clock_times: HashMap<LevelRef, i64>,
    /// Scripted fluid type properties (`HostFluidStates::type_properties`), keyed by [`FluidKey`].
    pub fluid_properties: HashMap<FluidKey, mod_api::FluidTypeProperties>,
    /// Scripted cursor stacks for open menus (`ItemPlace::PlayerCursor`).
    pub menu_cursors: HashMap<MenuRef, ItemStack>,
    /// Optional explicit `MenuRef::still_valid` answers per menu handle.
    pub menu_still_valid_overrides: HashMap<MenuRef, bool>,
    /// Positions where `level_set_placed_by` refuses placement with `Ok(false)`.
    pub refuse_set_placed_by: HashSet<(LevelRef, [i32; 3])>,
    /// Chunks brought in through `LevelChunksBackendMut::level_load_chunk`, in call order.
    pub loaded_chunks: Vec<(LevelRef, [i32; 2])>,
    /// Scripted world seeds per open level (`LevelWorldgenBackend::level_seed`).
    pub level_seeds: HashMap<LevelRef, i64>,
    /// Scripted outcomes for `LevelWorldgenBackendMut::level_place_placed_feature`, keyed by
    /// `(level, placed_feature_id)`. Unscripted pairs return `Err(PlaceFeatureRefusal::UnknownFeature)`.
    pub placed_feature_results: HashMap<(LevelRef, String), Result<bool, PlaceFeatureRefusal>>,
    /// Recorded successful `LevelWorldgenBackendMut::level_place_placed_feature` calls
    /// `(level, placed_feature, pos, top_feature)`, rolled back on transaction abort.
    pub placed_features: Vec<(LevelRef, String, [i32; 3], Option<String>)>,
}

impl From<FakeHost> for TestHost {
    fn from(fake: FakeHost) -> Self {
        Self {
            fake,
            ..Default::default()
        }
    }
}

impl TestHost {
    /// Whether `level` is an open server level in this fixture (the primary fake level or one
    /// registered in [`Self::extra_levels`]).
    pub(crate) fn is_open_level(&self, level: LevelRef) -> bool {
        level == self.fake.level.level() || self.extra_levels.contains(&level)
    }

    /// Publish `holder`'s attachment store in this fixture's query index. Multiple holders each
    /// keep their own independent attachment map.
    pub fn index_attachments(&mut self, holder: AttachmentHolder) {
        self.indexed_attachments_active = true;
        self.holder_attachments
            .entry(transactions::holder_key(holder))
            .or_default()
            .bind_index(&self.index, holder);
    }

    /// Loads one advancement JSON definition into this fixture under `id`.
    pub fn load_advancement_json(
        &mut self,
        id: &str,
        json: &mod_api::serde_json::Value,
    ) -> Result<(), String> {
        let adv = TestAdvancement::from_json(id, json)?;
        self.advancements.insert(adv.id.clone(), adv);
        Ok(())
    }
}

/// Server configuration supplied by the fixture.
impl ConfigServerHost for TestHost {
    fn server_view_distance(&self) -> Option<i32> {
        self.view_distance
    }
    fn world_dir(&self) -> Option<std::path::PathBuf> {
        self.world_dir.clone()
    }
}

impl Host for TestHost {
    fn backend(&self) -> Option<BackendRef<'_>> {
        Some(mod_api::__private::backend_ref(self))
    }
    fn is_client_side(&self) -> bool {
        self.fake.is_client_side()
    }
}
impl Backend for TestHost {}
impl BackendMut for TestHost {}
impl ClientHost for TestHost {
    fn client_backend_mut(&mut self) -> Option<ClientBackendMutRef<'_>> {
        Some(ClientBackendMutRef::of(self))
    }
}
impl ClientBackendMut for TestHost {}

mod_api::impl_host_areas!(
    TestHost,
    except(
        block_entities,
        block_states,
        config,
        entities,
        item_entities,
        items,
        keys,
        levels,
        living,
        mobs,
        mod_state,
        payload_tokens,
        players,
        recipes,
        tags
    )
);
mod_api::impl_backend_areas!(
    TestHost,
    except(
        block_entities,
        client_input,
        data_maps,
        effects,
        entities,
        entity_air_fluids,
        entity_damage,
        entity_fire_frost,
        entity_flags,
        entity_identity,
        entity_lifetime,
        entity_physics,
        entity_position,
        entity_riding,
        entity_sight,
        fluids_energy,
        item_entities,
        items,
        entity_stance,
        keys,
        level_blocks,
        level_collision,
        level_rules,
        living,
        block_states,
        level_chunks,
        level_datapacks,
        level_dimension,
        level_entities,
        level_fluids,
        level_light,
        level_signals,
        level_block_updates,
        level_ticking,
        level_time,
        level_weather,
        level_worldgen,
        menus,
        mobs,
        player_cooldowns,
        player_food,
        player_interaction,
        player_inventory,
        player_menus,
        player_modes,
        player_progress,
        player_recipes,
        player_session,
        player_world,
        projectiles,
        recipes
    )
);
mod_api::impl_server_host_areas!(
    TestHost,
    except(config, mod_state, payloads, projectiles, services)
);
mod_api::impl_backend_mut_areas!(
    TestHost,
    except(
        block_entities,
        entity_actions,
        entity_air_fluids,
        entity_damage,
        entity_fire_frost,
        entity_flags,
        entity_identity,
        entity_lifetime,
        entity_physics,
        entity_position,
        fluids_energy,
        item_entities,
        items,
        level_blocks,
        level_block_updates,
        level_chunks,
        level_effects,
        level_entities,
        level_rules,
        level_spawning,
        level_ticking,
        level_tickets,
        level_time,
        level_weather,
        level_worldgen,
        living,
        menus,
        mobs,
        mod_state,
        payloads,
        player_food,
        player_interaction,
        player_inventory,
        player_menus,
        player_messages,
        player_progress,
        player_recipes,
        projectiles
    )
);
mod_api::impl_client_host_areas!(TestHost, except(client_input, client_view, effects, menus));
mod_api::impl_client_backend_mut_areas!(TestHost, except(entity_physics, level_ticking));

#[cfg(test)]
mod tests;
