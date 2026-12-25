// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;
use mod_api::__private::game::Fields;
use std::ops::ControlFlow;

impl ServicesServerHost for TestHost {
    fn commands(&mut self) -> &mut dyn Commands {
        self.fake.commands()
    }
    fn levels(&self) -> &dyn Levels {
        self
    }
    fn messages(&self) -> &dyn Messages {
        self.fake.messages()
    }
    fn players(&self) -> &dyn Players {
        &self.fake.players
    }
    fn profiles(&self) -> &dyn Profiles {
        self
    }
}
impl Levels for TestHost {
    fn visit_levels(
        &self,
        visit: &mut dyn FnMut(LevelRef) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, ServerReadError> {
        let primary = self.fake.level.level();
        if visit(primary).is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut seen = vec![primary];
        for &level in &self.extra_levels {
            if seen.contains(&level) {
                continue;
            }
            seen.push(level);
            if visit(level).is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}
impl Profiles for TestHost {
    fn resolve_name(&self, name: &str) -> ProfileResolution {
        ProfileResolution::Done(
            self.profiles
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(name))
                .cloned(),
        )
    }
    fn resolve_id(&self, uuid: u128) -> ProfileResolution {
        ProfileResolution::Done(self.profiles.iter().find(|p| p.uuid == uuid).cloned())
    }
}
impl EntitiesBackend for TestHost {
    fn player_body(&self, player: PlayerRef) -> Option<PlayerBodyRef> {
        player.body(&self.fake)
    }
}
impl PlayersHost for TestHost {
    fn player(&self, uuid: u128) -> Option<PlayerRef> {
        self.fake.player(uuid)
    }
}
impl PlayerWorldBackend for TestHost {
    fn player_level(&self, player: PlayerRef) -> Option<LevelRef> {
        player.level(&self.fake)
    }
}
impl PlayerInventoryBackend for TestHost {
    fn player_selected_slot(&self, player: PlayerRef) -> Option<usize> {
        player.selected_slot(&self.fake)
    }
}
impl PlayerInventoryBackendMut for TestHost {
    fn player_set_inventory_slot(
        &mut self,
        player: PlayerRef,
        slot: u32,
        stack: Option<ItemStack>,
    ) -> Result<(), PlayerDataRefusal> {
        if slot > 42 {
            return Err(PlayerDataRefusal::SlotOutOfRange { slot, last: 42 });
        }
        let online = self
            .fake
            .players
            .get_mut(player.uuid())
            .ok_or(PlayerDataRefusal::Stale)?;
        let key = if slot == 40 { -106 } else { slot as i32 };
        match stack {
            Some(stack) => {
                online.slots.insert(key, stack);
            }
            None => {
                online.slots.remove(&key);
            }
        }
        Ok(())
    }

    fn player_set_ender_chest_slot(
        &mut self,
        player: PlayerRef,
        slot: u32,
        _stack: Option<ItemStack>,
    ) -> Result<(), PlayerDataRefusal> {
        if slot > 26 {
            return Err(PlayerDataRefusal::SlotOutOfRange { slot, last: 26 });
        }
        self.fake
            .players
            .get(player.uuid())
            .ok_or(PlayerDataRefusal::Stale)?;
        Ok(())
    }

    fn player_give_stack(
        &mut self,
        player: PlayerRef,
        stack: ItemStack,
    ) -> Result<Option<ItemStack>, PlayerDataRefusal> {
        let limit = self.give_stack_limit.get(&player.uuid()).copied();
        let online = self
            .fake
            .players
            .get_mut(player.uuid())
            .ok_or(PlayerDataRefusal::Stale)?;
        if limit.is_some_and(|cap| online.given.len() >= cap) {
            return Ok(Some(stack));
        }
        online.given.push(stack);
        Ok(None)
    }
}
impl PlayerSessionBackend for TestHost {
    fn player_name(&self, player: PlayerRef) -> Option<&str> {
        player.name(&self.fake)
    }
    fn player_permission_level(&self, player: PlayerRef) -> Option<u8> {
        player.permission_level(&self.fake)
    }
}
impl PlayerMessagesBackendMut for TestHost {
    fn player_tell(&mut self, player: PlayerRef, line: Text) -> Result<bool, TextFormError> {
        line.validate_depth()?;
        if !crate::advancements::live_player(self, player) {
            return Ok(false);
        }
        self.player_messages.push((player.uuid(), line.clone()));
        self.chat_messages.entry(player).or_default().push(line);
        Ok(true)
    }
    fn player_action_bar(&mut self, player: PlayerRef, line: Text) -> Result<bool, TextFormError> {
        <FakeHost as PlayerMessagesBackendMut>::player_action_bar(&mut self.fake, player, line)
    }
}
impl EntityIdentityBackend for TestHost {
    /// The scripted `Entity.getSoundSource`; unscripted, absent.
    fn entity_sound_source(&self, entity: EntityRef) -> Option<SoundSource> {
        self.entity_sound_sources.get(&entity).copied()
    }
    fn entity_visit_trackers(
        &self,
        entity: EntityRef,
        visit: &mut dyn FnMut(PlayerRef) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, EntityReadError> {
        if self.is_client_side() {
            return Err(EntityReadError::Unavailable);
        }
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return Err(EntityReadError::Stale);
        }
        Ok(self
            .trackers
            .get(&entity)
            .ok_or(EntityReadError::Stale)?
            .iter()
            .copied()
            .try_for_each(visit))
    }

    /// The fake's own kind table, so a test that declares `minecraft:pig` sees it here.
    fn entity_kind(&self, entity: EntityRef) -> Option<EntityTypeKey> {
        entity.kind(&self.fake)
    }

    fn entity_level(&self, entity: EntityRef) -> Option<LevelRef> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        entity.level(&self.fake)
    }

    fn entity_owner(&self, entity: EntityRef) -> Option<EntityRef> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        self.sim.owners.get(&entity).copied()
    }

    /// The fixture's general rows are whole entities: none is one hitbox of a multipart body.
    fn entity_is_part(&self, _: EntityRef) -> Option<bool> {
        Some(false)
    }

    fn entity_custom_name(&self, entity: EntityRef) -> Result<Option<Text>, TextFormError> {
        Ok(self.entity_custom_names.get(&entity).cloned().flatten())
    }

    fn entity_custom_name_visible(&self, entity: EntityRef) -> Option<bool> {
        self.sim.entity_name_visible.get(&entity).copied()
    }
}
impl LevelEntitiesBackend for TestHost {
    fn level_entity_by_network_id(&self, level: LevelRef, id: u32) -> Option<EntityRef> {
        let entity = self.fake.entity(id)?;
        if self.discarded_entities.contains(&entity) {
            return None;
        }
        (self.entity_level(entity) == Some(level)).then_some(entity)
    }

    /// Visits the entities a test positioned with [`TestHost::entity_positions`], in id order, so
    /// a query is deterministic and an entity outside the box is not visited.
    fn level_visit_entities_in(
        &self,
        level: LevelRef,
        min: [f64; 3],
        max: [f64; 3],
        visit: &mut dyn FnMut(EntityRef) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, LevelReadError> {
        let mut entities: Vec<(u32, EntityRef)> = self
            .entity_positions
            .keys()
            .filter(|entity| {
                !self.sim.discarded.contains(entity)
                    && !self.discarded_entities.contains(*entity)
                    && self.entity_level(**entity) == Some(level)
            })
            .map(|entity| (entity.id().get(), *entity))
            .collect();
        entities.sort_unstable_by_key(|(id, _)| *id);
        for (_, entity) in entities {
            let intersects = if let Some([bb_min, bb_max]) = self.entity_boxes.get(&entity) {
                (0..3).all(|axis| bb_min[axis] < max[axis] && bb_max[axis] > min[axis])
            } else if let Some(pos) = self.entity_positions.get(&entity) {
                (0..3).all(|axis| pos[axis] >= min[axis] && pos[axis] <= max[axis])
            } else {
                false
            };
            if intersects && visit(entity).is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn level_visit_online_players(
        &self,
        level: LevelRef,
        visit: &mut dyn FnMut(PlayerRef) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, LevelReadError> {
        if let Some(players) = self.online_players.get(&level) {
            for &player in players {
                if visit(player).is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
            return Ok(ControlFlow::Continue(()));
        }
        if self.is_open_level(level) {
            return Ok(ControlFlow::Continue(()));
        }
        Err(LevelReadError::Stale)
    }

    fn level_ray_trace_nearest_entity(
        &self,
        level: LevelRef,
        from: [f64; 3],
        to: [f64; 3],
        margin: f64,
        exclude: Option<EntityRef>,
        accept: &mut dyn FnMut(EntityRef) -> bool,
    ) -> Result<Option<EntityRayHit>, LevelReadError> {
        entities::ray_trace_nearest(self, level, from, to, margin, exclude, accept)
    }
}
impl EntityRidingBackend for TestHost {
    /// Whether `entity` is in any scripted passenger list, which is the fixture's whole notion of
    /// riding.
    fn entity_is_passenger(&self, entity: EntityRef) -> Option<bool> {
        Some(
            self.entity_passengers
                .values()
                .any(|riders| riders.contains(&entity)),
        )
    }

    /// The scripted direct riders; an entity nothing rides has none, as a real one does.
    fn entity_visit_passengers(
        &self,
        entity: EntityRef,
        visit: &mut dyn FnMut(EntityRef) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, EntityReadError> {
        let Some(riders) = self.entity_passengers.get(&entity) else {
            return Ok(ControlFlow::Continue(()));
        };
        for &rider in riders {
            if visit(rider).is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn entity_is_passenger_of_same_vehicle(
        &self,
        entity: EntityRef,
        other: EntityRef,
    ) -> Option<bool> {
        if entity == other {
            return Some(true);
        }
        let shared = self.entity_passengers.iter().any(|(&vehicle, riders)| {
            (vehicle == entity || riders.contains(&entity))
                && (vehicle == other || riders.contains(&other))
        });
        Some(shared)
    }
}
impl EntityLifetimeBackend for TestHost {
    /// Every online player or entity the test put in the world is alive unless marked dead in
    /// [`TestHost::dead_entities`] or discarded.
    fn entity_is_alive(&self, entity: EntityRef) -> Option<bool> {
        if self.dead_entities.contains(&entity)
            || self.sim.discarded.contains(&entity)
            || self.discarded_entities.contains(&entity)
        {
            return Some(false);
        }
        let is_player = self
            .fake
            .players
            .server_players()
            .into_iter()
            .any(|player| {
                player
                    .body(self)
                    .is_some_and(|body| body.entity() == entity)
            });
        Some(
            is_player
                || self.entity_positions.contains_key(&entity)
                || EntityIdentityBackend::entity_kind(self, entity).is_some(),
        )
    }

    fn entity_tick_count(&self, entity: EntityRef) -> Option<i32> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        self.sim
            .tick_counts
            .get(&entity)
            .copied()
            .or_else(|| self.entity_tick_counts.get(&entity).copied())
            .or(Some(0))
    }
}
impl EntityIdentityBackendMut for TestHost {
    fn entity_set_custom_name(
        &mut self,
        entity: EntityRef,
        name: Option<Text>,
    ) -> Result<bool, TextFormError> {
        if let Some(ref text) = name {
            text.validate_depth()?;
        }
        self.entity_custom_names.insert(entity, name);
        Ok(true)
    }

    fn entity_set_custom_name_visible(&mut self, entity: EntityRef, visible: bool) -> bool {
        self.sim.entity_name_visible.insert(entity, visible);
        true
    }

    /// The fake's own UUID: its entity id until a test sets another.
    fn entity_uuid(&mut self, entity: EntityRef) -> Option<u128> {
        EntityIdentityBackendMut::entity_uuid(&mut self.fake, entity)
    }
}
impl PlayerRecipesBackend for TestHost {
    fn player_has_discovered_recipe(&self, player: PlayerRef, recipe: &str) -> Option<bool> {
        if !crate::advancements::live_player(self, player) {
            return None;
        }
        Some(
            self.discovered_recipes
                .get(&player.uuid())
                .is_some_and(|known| known.contains(recipe)),
        )
    }
}
impl PlayerRecipesBackendMut for TestHost {
    fn player_award_recipes(&mut self, player: PlayerRef, recipes: &[&str]) -> Option<i32> {
        let known = self.discovered_recipes.entry(player.uuid()).or_default();
        let mut added = 0;
        for &id in recipes {
            if known.insert(id.to_owned()) {
                added += 1;
            }
        }
        self.awarded_recipes.push((
            player.uuid(),
            recipes.iter().map(|id| (*id).to_owned()).collect(),
        ));
        Some(added)
    }

    fn player_reset_recipes(&mut self, player: PlayerRef, recipes: &[&str]) -> Option<i32> {
        let Some(known) = self.discovered_recipes.get_mut(&player.uuid()) else {
            return Some(0);
        };
        let mut removed = 0;
        for &id in recipes {
            if known.remove(id) {
                removed += 1;
            }
        }
        Some(removed)
    }
}
impl RecipesHost for TestHost {
    fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
        self.fake.recipes_of_type(kind)
    }
    fn recipe_ingredient(&self, json: &str) -> Result<Option<Ingredient>, RecipeJsonError> {
        self.fake.recipe_ingredient(json)
    }
    fn recipe_fluid_ingredient(
        &self,
        json: &str,
    ) -> Result<Option<SizedFluidIngredient>, RecipeJsonError> {
        self.fake.recipe_fluid_ingredient(json)
    }
    fn recipe_result(&self, json: &str) -> Result<Option<ItemStack>, RecipeJsonError> {
        self.fake.recipe_result(json)
    }
    fn known_recipes(&mut self) -> Arc<[i32]> {
        self.fake.known_recipes()
    }
    fn recipe_book_category(&mut self, kind: &str) -> Option<RecipeBookCategory> {
        self.fake.recipe_book_category(kind)
    }
}
impl RecipesBackend for TestHost {
    fn recipe_ingredient_item_keys(
        &self,
        ingredient: &Ingredient,
    ) -> Result<Arc<[ItemKey]>, IngredientKeysError> {
        <FakeHost as RecipesBackend>::recipe_ingredient_item_keys(&self.fake, ingredient)
    }
    fn recipe_ingredient_test(&self, ingredient: &Ingredient, stack: &ItemStack) -> bool {
        <FakeHost as RecipesBackend>::recipe_ingredient_test(&self.fake, ingredient, stack)
    }
}
impl EntityPositionBackendMut for TestHost {
    fn entity_move_by(
        &mut self,
        entity: EntityRef,
        delta: [f64; 3],
        _cause: MoveCause,
    ) -> Result<[f64; 3], MoveWriteError> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return Err(MoveWriteError::Stale);
        }
        if !delta.iter().all(|v| v.is_finite()) {
            return Err(MoveWriteError::NotFinite);
        }
        let pos = self.entity_positions.entry(entity).or_insert([0.0; 3]);
        for i in 0..3 {
            pos[i] += delta[i];
        }
        Ok(delta)
    }
    fn entity_set_pos(&mut self, entity: EntityRef, pos: [f64; 3]) -> Result<(), MoveWriteError> {
        if self.sim.discarded.contains(&entity) {
            return Err(MoveWriteError::Stale);
        }
        if !pos.iter().all(|v| v.is_finite()) {
            return Err(MoveWriteError::NotFinite);
        }
        self.entity_positions.insert(entity, pos);
        Ok(())
    }
    /// Moves the scripted position. The fixture keeps no level per entity beyond the fake's own
    /// kind row, so a same-level move is the only one it records.
    fn entity_teleport_to(
        &mut self,
        entity: EntityRef,
        pos: [f64; 3],
        rotation: Option<[f32; 2]>,
    ) -> bool {
        self.move_entity(entity, pos, rotation)
    }

    /// A cross-level move is recorded only into the level the fixture already has the entity in;
    /// anything else answers false rather than pretending the entity went somewhere it cannot be.
    fn entity_teleport_to_level(
        &mut self,
        entity: EntityRef,
        dimension: &str,
        pos: [f64; 3],
        rotation: Option<[f32; 2]>,
    ) -> bool {
        let Some(level) = EntityIdentityBackend::entity_level(self, entity) else {
            return false;
        };
        if level.dimension().id(&self.fake) != Some(dimension) {
            return false;
        }
        self.move_entity(entity, pos, rotation)
    }
}
impl TestHost {
    /// Record a teleport: the new position, and the rotation when the move carries one. True
    /// when the entity had a scripted position to move from.
    fn move_entity(
        &mut self,
        entity: EntityRef,
        pos: [f64; 3],
        rotation: Option<[f32; 2]>,
    ) -> bool {
        if let Some(rotation) = rotation {
            self.entity_rotations.insert(entity, rotation);
        }
        self.entity_positions.insert(entity, pos).is_some()
    }
}
impl EntityStanceBackend for TestHost {
    fn entity_spectator(&self, entity: EntityRef) -> Option<bool> {
        let spectator = self
            .fake
            .players
            .server_players()
            .into_iter()
            .find(|p| p.body(self).is_some_and(|body| body.entity() == entity))
            .and_then(|p| self.player_game_modes.get(&p).copied())
            .is_some_and(|mode| mode == GameMode::Spectator);
        Some(spectator)
    }
    fn entity_is_shift_key_down(&self, entity: EntityRef) -> Option<bool> {
        self.sneaking.get(&entity).copied()
    }
    fn entity_is_sprinting(&self, entity: EntityRef) -> Option<bool> {
        Some(self.sim.sprinting.contains(&entity))
    }
    fn entity_main_arm(&self, entity: EntityRef) -> Option<MainHand> {
        Some(
            self.sim
                .main_arms
                .get(&entity)
                .copied()
                .unwrap_or(MainHand::Right),
        )
    }
}
impl EntityPositionBackend for TestHost {
    fn entity_position(&self, entity: EntityRef) -> Option<[f64; 3]> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        self.entity_positions.get(&entity).copied()
    }
    fn entity_block_position(&self, entity: EntityRef) -> Option<[i32; 3]> {
        let [x, y, z] = self.entity_position(entity)?;
        Some([x.floor() as i32, y.floor() as i32, z.floor() as i32])
    }
    fn entity_distance_to_sqr(&self, entity: EntityRef, pos: [f64; 3]) -> Option<f64> {
        let p = self.entity_positions.get(&entity)?;
        let dx = p[0] - pos[0];
        let dy = p[1] - pos[1];
        let dz = p[2] - pos[2];
        Some(dx * dx + dy * dy + dz * dz)
    }
    /// The scripted yaw and pitch, which a teleport that carries a rotation replaces.
    fn entity_rotation(&self, entity: EntityRef) -> Option<[f32; 2]> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        self.entity_rotations.get(&entity).copied()
    }
    fn entity_body_yaw(&self, entity: EntityRef) -> Option<f32> {
        self.entity_rotation(entity).map(|[yaw, _]| yaw)
    }
    fn entity_on_ground(&self, entity: EntityRef) -> Option<bool> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        self.sim.on_ground.get(&entity).copied()
    }
}
impl EffectsClientHost for TestHost {
    fn sound_source_scale(&self, source: SoundSource) -> f32 {
        self.sound_scales.get(&source).copied().unwrap_or(1.0)
    }
    fn play_local_sound(&self, sound: &SoundPlay, after: u32) -> Option<SoundRef> {
        self.fake.play_local_sound(sound, after)
    }
    fn add_particle(
        &mut self,
        options: &ParticleOptions,
        at: [f64; 3],
        velocity: [f64; 3],
    ) -> bool {
        self.particles.push((options.clone(), at, velocity));
        true
    }
}
impl EffectsClientBackend for TestHost {
    fn sound_state(&self, sound: SoundRef) -> Option<SoundState> {
        <FakeHost as EffectsClientBackend>::sound_state(&self.fake, sound)
    }
    fn sound_stop(&self, sound: SoundRef) -> bool {
        <FakeHost as EffectsClientBackend>::sound_stop(&self.fake, sound)
    }
    fn sound_fade(&self, sound: SoundRef, volume: f32, ticks: u32) -> bool {
        <FakeHost as EffectsClientBackend>::sound_fade(&self.fake, sound, volume, ticks)
    }
    fn sound_move_to(&self, sound: SoundRef, position: [f64; 3]) -> bool {
        <FakeHost as EffectsClientBackend>::sound_move_to(&self.fake, sound, position)
    }
    fn sound_set_pitch(&self, sound: SoundRef, pitch: f32) -> bool {
        <FakeHost as EffectsClientBackend>::sound_set_pitch(&self.fake, sound, pitch)
    }
}
impl MenusClientHost for TestHost {
    fn local_player(&self) -> Option<PlayerRef> {
        self.client_local_player.or(self.local_player)
    }
}
impl ClientViewClientHost for TestHost {
    fn gui_ticks(&self) -> i32 {
        self.sim.client_gui_ticks
    }
    fn gui_status_heights(&self) -> Option<[i32; 2]> {
        self.sim.client_status_heights.get()
    }
    fn set_gui_status_heights(&self, heights: [i32; 2]) -> bool {
        if self.sim.client_status_heights.get().is_none() {
            return false;
        }
        self.sim.client_status_heights.set(Some(heights));
        true
    }
    fn hud_mode(&self) -> HudMode {
        self.sim.client_hud_mode
    }
    fn set_hud_mode(&mut self, mode: HudMode) {
        self.sim.client_hud_mode = mode;
    }
    fn is_paused(&self) -> bool {
        self.client_paused
    }
    fn clock(&self) -> Option<Clock> {
        self.sim.client_clock
    }
    fn tick_rate(&self) -> Option<ClientTickRate> {
        self.client_tick_rate
    }
    fn local_item_use(&self) -> Option<ItemUse> {
        self.sim.client_local_item_use
    }
}
impl LevelTickingBackendMut for TestHost {
    fn with_level_random(&mut self, level: LevelRef, draw: RandomDraw<'_>) {
        if let Some(rng) = self.server_level_randoms.get_mut(&level) {
            draw.run(rng);
        }
    }
}
impl LevelTickingClientBackendMut for TestHost {
    fn with_level_random(&mut self, level: LevelRef, draw: RandomDraw<'_>) {
        if let Some(rng) = self.client_level_randoms.get_mut(&level) {
            draw.run(rng);
        }
    }
}
impl KeysHost for TestHost {
    fn registry_entry(&self, registry: &str, id: &str) -> Option<RegistryEntry> {
        self.registry_entry_tags.get(registry)?.get(id)?;
        Some(RegistryEntry::new(
            Identifier::parse(registry).expect("fixture registry id"),
            Identifier::parse(id).expect("fixture entry id"),
        ))
    }
    fn registry_entry_in_tag(&self, entry: &RegistryEntry, tag: &str) -> Option<bool> {
        Some(
            self.registry_entry_tags
                .get(entry.registry.as_str())?
                .get(entry.id.as_str())?
                .contains(tag),
        )
    }
    fn menu_keys(&self) -> Vec<MenuKey> {
        self.fake.menu_keys()
    }
    /// The fake keeps the generated default (it panics), so the key comes from the block keys
    /// this process resolved: the fixture's `resolve_block_parts` or a fixture mod's
    /// `Registrar::block_key`. None for a name nothing resolved, as the game answers.
    fn block_key(&self, id: &str) -> Option<mod_api::BlockKey> {
        mod_api::CodecContext::empty().block_key(id)
    }
    fn block_entity_types_of(&self, block: BlockKey) -> Vec<BlockEntityTypeKey> {
        self.block_entity_types
            .get(&block)
            .cloned()
            .unwrap_or_default()
    }
}
impl KeysBackend for TestHost {
    fn block_key_id(&self, key: BlockKey) -> Option<&str> {
        mod_api::__private::parts_installation::block_id(key)
    }
    /// The fake's answer: the entity type table this process resolved.
    fn entity_type_key_id(&self, key: EntityTypeKey) -> Option<RegistryName> {
        self.fake.entity_type_key_id(key)
    }
    fn menu_key_id(&self, key: MenuKey) -> Option<RegistryName> {
        key.id(&self.fake)
    }
    fn item_key_id(&self, key: ItemKey) -> Option<&str> {
        key.id(&self.fake)
    }
    /// The fake has no answer here (Sunrise's default backend panics), so the name comes from the
    /// installed Parts' block entity type table, the same table `FakeBlockEntity::of_type` reads.
    fn block_entity_type_key_id(&self, key: mod_api::BlockEntityTypeKey) -> Option<&str> {
        mod_api::__private::block_entity_type_name(key)
    }
    /// A fluid's id comes from the fake's resolved fluid table (`host.fake.registries`).
    fn fluid_key_id(&self, key: mod_api::FluidKey) -> Option<&str> {
        KeysBackend::fluid_key_id(&self.fake, key)
    }
    fn effect_key_id(&self, key: EffectKey) -> Option<&str> {
        mod_api::__private::effect_key_id(key)
            .or_else(|| KeysBackend::effect_key_id(&self.fake, key))
    }
    fn effect_category(&self, key: EffectKey) -> Option<EffectCategory> {
        self.sim.effect_categories.get(&key).copied()
    }
}
impl ItemsHost for TestHost {
    /// `EntityType.is(TagKey)` over the scripted `entity_type_tags`; an unscripted tag holds
    /// no entity type.
    fn entity_type_in_tag(&self, entity_type: &str, tag: &str) -> bool {
        self.entity_type_tags
            .get(tag)
            .is_some_and(|members| members.contains(entity_type))
    }
    fn item_from_snbt(&self, snbt: &str) -> Option<ItemStack> {
        self.snbt_items.get(snbt).cloned()
    }
    fn item_key(&self, id: &Identifier) -> Option<ItemKey> {
        self.fake.item_key(id)
    }
    /// An item's prototype facts come from the resolved item report; an unresolved item has none.
    fn item_default_component(&self, item: ItemKey, component: &str) -> Option<Tag> {
        self.fake.item_default_component(item, component)
    }
    fn max_stack_size(&self, item: ItemKey) -> Option<u32> {
        self.fake.max_stack_size(item)
    }
    fn max_damage(&self, item: ItemKey) -> Option<u32> {
        self.fake.max_damage(item)
    }
    fn item_burn_time(&self, item: ItemKey) -> Option<i32> {
        self.item_burn_times.get(&item).copied()
    }
    fn hover_name(&self, stack: &ItemStack) -> Result<Text, TextFormError> {
        if let Some(name) = self.item_hover_names.get(&stack.item()) {
            return Ok(name.clone());
        }
        Ok(Text::literal(
            stack
                .item()
                .id(&self.fake)
                .expect("fixture item is registered"),
        ))
    }
}
/// Item reads are the fake's: its item table, containers and stacks answer them, so a Part that
/// reads a neighbouring container (`container_size`, its slots) sees what the test scripted there.
impl ItemsBackend for TestHost {
    fn creative_stack_key(&self, stack: &ItemStack) -> Option<ItemStack> {
        <FakeHost as ItemsBackend>::creative_stack_key(&self.fake, stack)
    }
    fn item_resource_damageable(&self, stack: &ItemStack) -> bool {
        <FakeHost as ItemsBackend>::item_resource_damageable(&self.fake, stack)
    }
    fn item_resource_foil(&self, stack: &ItemStack) -> bool {
        <FakeHost as ItemsBackend>::item_resource_foil(&self.fake, stack)
    }
    fn item_resource_repairable(&self, stack: &ItemStack, material: ItemKey) -> bool {
        <FakeHost as ItemsBackend>::item_resource_repairable(&self.fake, stack, material)
    }
    fn item_resource_use_duration(&self, stack: &ItemStack) -> Option<i32> {
        <FakeHost as ItemsBackend>::item_resource_use_duration(&self.fake, stack)
    }
    fn item_stack_use_animation(&self, stack: &ItemStack) -> Option<UseAnimation> {
        <FakeHost as ItemsBackend>::item_stack_use_animation(&self.fake, stack)
    }
    fn item_resource_creator_mod_id(&self, stack: &ItemStack) -> Option<String> {
        <FakeHost as ItemsBackend>::item_resource_creator_mod_id(&self.fake, stack)
    }
    fn item_resource_bar(&self, stack: &ItemStack) -> Option<ItemBar> {
        <FakeHost as ItemsBackend>::item_resource_bar(&self.fake, stack)
    }
    fn item_resource_entity_attack_range(
        &self,
        stack: &ItemStack,
        attacker: LivingRef,
    ) -> Option<ItemAttackRange> {
        <FakeHost as ItemsBackend>::item_resource_entity_attack_range(&self.fake, stack, attacker)
    }
    fn item_resource_damage_source(
        &self,
        stack: &ItemStack,
        attacker: LivingRef,
    ) -> Option<ItemDamageSource> {
        <FakeHost as ItemsBackend>::item_resource_damage_source(&self.fake, stack, attacker)
    }
    fn item_resource_can_be_hurt_by(
        &self,
        stack: &ItemStack,
        source: &ItemDamageSource,
    ) -> Option<bool> {
        <FakeHost as ItemsBackend>::item_resource_can_be_hurt_by(&self.fake, stack, source)
    }
    fn item_resource_attack_damage_bonus(
        &self,
        stack: &ItemStack,
        attacker: LivingRef,
        target: EntityRef,
        base_damage: f32,
    ) -> Option<f32> {
        <FakeHost as ItemsBackend>::item_resource_attack_damage_bonus(
            &self.fake,
            stack,
            attacker,
            target,
            base_damage,
        )
    }
    fn item_resource_modify_knockback(
        &self,
        stack: &ItemStack,
        victim: EntityRef,
        damage_type: &str,
        direct: Option<EntityRef>,
        causing: Option<EntityRef>,
        base: f32,
    ) -> Option<f32> {
        <FakeHost as ItemsBackend>::item_resource_modify_knockback(
            &self.fake,
            stack,
            victim,
            damage_type,
            direct,
            causing,
            base,
        )
    }
    fn item_resource_tooltip(
        &self,
        stack: &ItemStack,
        advanced: bool,
        creative: bool,
    ) -> Option<Vec<TooltipElement>> {
        <FakeHost as ItemsBackend>::item_resource_tooltip(&self.fake, stack, advanced, creative)
    }
    fn container_size(&self, at: BlockSide) -> Option<usize> {
        <FakeHost as ItemsBackend>::container_size(&self.fake, at)
    }
    fn lend_container_stack(
        &self,
        at: BlockSide,
        slot: usize,
        read: &mut dyn for<'a> FnMut(ItemStackView<'a>),
    ) {
        <FakeHost as ItemsBackend>::lend_container_stack(&self.fake, at, slot, read)
    }
    fn container_slot_backing(&self, at: BlockSide, slot: usize) -> Option<StorageSlot> {
        <FakeHost as ItemsBackend>::container_slot_backing(&self.fake, at, slot)
    }
    fn container_capacity(&self, at: BlockSide, slot: usize, stack: Option<&ItemStack>) -> u32 {
        <FakeHost as ItemsBackend>::container_capacity(&self.fake, at, slot, stack)
    }
    fn container_kind_amount(&self, at: BlockSide, resource: &ItemResource) -> Option<u64> {
        <FakeHost as ItemsBackend>::container_kind_amount(&self.fake, at, resource)
    }
    fn container_kind_space(&self, at: BlockSide, resource: &ItemResource) -> Option<u64> {
        <FakeHost as ItemsBackend>::container_kind_space(&self.fake, at, resource)
    }
    fn container_visit_entries(
        &self,
        at: BlockSide,
        visitor: &mut dyn FnMut(&ItemResource, u64) -> std::ops::ControlFlow<()>,
    ) -> Result<(), LevelReadError> {
        <FakeHost as ItemsBackend>::container_visit_entries(&self.fake, at, visitor)
    }
    fn item_has_enchantment_effect(&self, _stack: &ItemStack, _effect: &str) -> bool {
        false
    }
    fn item_equippable_slot(&self, stack: &ItemStack) -> Option<String> {
        <FakeHost as ItemsBackend>::item_equippable_slot(&self.fake, stack)
    }
    fn item_container_slots(&self, stack: &ItemStack) -> Option<Vec<Option<ItemStack>>> {
        <FakeHost as ItemsBackend>::item_container_slots(&self.fake, stack)
    }
    fn item_container_insert(
        &self,
        stack: &ItemStack,
        item: &ItemStack,
    ) -> Option<(u32, ItemStack)> {
        <FakeHost as ItemsBackend>::item_container_insert(&self.fake, stack, item)
    }
    fn item_container_extract(
        &self,
        stack: &ItemStack,
        slot: usize,
        max: u32,
    ) -> Option<(Option<ItemStack>, ItemStack)> {
        <FakeHost as ItemsBackend>::item_container_extract(&self.fake, stack, slot, max)
    }
    fn item_container_insert_slot(
        &self,
        stack: &ItemStack,
        slot: usize,
        item: &ItemStack,
    ) -> Option<(u32, ItemStack)> {
        <FakeHost as ItemsBackend>::item_container_insert_slot(&self.fake, stack, slot, item)
    }
    fn item_container_capacity(&self, stack: &ItemStack, slot: usize, item: &ItemStack) -> u32 {
        <FakeHost as ItemsBackend>::item_container_capacity(&self.fake, stack, slot, item)
    }
    fn bundle_slots(
        &self,
        stack: &ItemStack,
        config: &BundleConfig,
    ) -> Result<Option<Vec<Option<ItemStack>>>, BundleReadError> {
        <FakeHost as ItemsBackend>::bundle_slots(&self.fake, stack, config)
    }
    fn bundle_capacity(
        &self,
        stack: &ItemStack,
        slot: usize,
        item: &ItemStack,
        config: &BundleConfig,
    ) -> Result<u32, BundleReadError> {
        <FakeHost as ItemsBackend>::bundle_capacity(&self.fake, stack, slot, item, config)
    }
    fn bundle_insert_slot(
        &self,
        stack: &ItemStack,
        slot: usize,
        item: &ItemStack,
        config: &BundleConfig,
    ) -> Result<Option<(u32, ItemStack)>, BundleReadError> {
        <FakeHost as ItemsBackend>::bundle_insert_slot(&self.fake, stack, slot, item, config)
    }
    fn bundle_extract(
        &self,
        stack: &ItemStack,
        slot: usize,
        max: u32,
        config: &BundleConfig,
    ) -> Result<Option<(Option<ItemStack>, ItemStack)>, BundleReadError> {
        <FakeHost as ItemsBackend>::bundle_extract(&self.fake, stack, slot, max, config)
    }
    fn bundle_metrics(
        &self,
        stack: &ItemStack,
        config: &BundleConfig,
    ) -> Result<Option<BundleMetrics>, BundleReadError> {
        <FakeHost as ItemsBackend>::bundle_metrics(&self.fake, stack, config)
    }
    fn entity_container_size(&self, entity: u32) -> Option<usize> {
        <FakeHost as ItemsBackend>::entity_container_size(&self.fake, entity)
    }
    fn entity_automation_size(&self, entity: u32) -> Option<usize> {
        <FakeHost as ItemsBackend>::entity_automation_size(&self.fake, entity)
    }
    fn entity_equipment_size(&self, entity: u32) -> Option<usize> {
        <FakeHost as ItemsBackend>::entity_equipment_size(&self.fake, entity)
    }
}

impl TestHost {
    fn test_menu_live(&self, menu: MenuRef) -> bool {
        if !crate::advancements::live_player(self, menu.fields().player) {
            return false;
        }
        self.fake.menus.get(menu).is_some()
            || self
                .opened_block_menus
                .values()
                .any(|&(_, open)| open == menu)
    }

    fn bound_block_entity(&self, menu: MenuRef) -> Option<BlockEntityRef> {
        if let Some(&(entity, _)) = self.menu_block_slots.get(&menu) {
            return Some(entity);
        }
        self.opened_block_menus
            .values()
            .find_map(|&(entity, open)| (open == menu).then_some(entity))
    }

    fn block_entity_live_and_loaded(&self, entity: BlockEntityRef) -> bool {
        let fields = entity.fields();
        entity.position(self).is_some() && self.level_is_loaded(fields.level, fields.position)
    }

    fn cursor_stack(&self, menu: MenuRef) -> Option<&ItemStack> {
        self.menu_cursors
            .get(&menu)
            .or_else(|| self.menu_carried.get(&menu).and_then(Option::as_ref))
    }

    fn set_cursor_stack(&mut self, menu: MenuRef, stack: Option<ItemStack>) {
        match stack {
            Some(stack) => {
                if self.menu_cursors.contains_key(&menu) {
                    self.menu_cursors.insert(menu, stack.clone());
                }
                self.menu_carried.insert(menu, Some(stack));
            }
            None => {
                self.menu_cursors.remove(&menu);
                self.menu_carried.insert(menu, None);
            }
        }
    }

    fn test_max_stack(&self, resource: &ItemResource) -> u32 {
        static KEY: std::sync::OnceLock<Option<ComponentId>> = std::sync::OnceLock::new();
        let value = KEY
            .get_or_init(|| ComponentId::new("minecraft:max_stack_size"))
            .as_ref()
            .and_then(|key| resource.value(&self.fake, key));
        match value {
            Some(Tag::Int(size)) if (1..=99).contains(&size) => size as u32,
            None => 1,
            _ => 0,
        }
    }

    fn menu_player_place(&self, menu: MenuRef, slot: usize) -> Option<ItemPlace> {
        if !self.test_menu_live(menu) {
            return None;
        }
        let &base = self.menu_player_slot_base.get(&menu)?;
        if slot >= base && slot < base + 36 {
            Some(ItemPlace::PlayerSlot {
                player: menu.fields().player.uuid(),
                slot: (slot - base) as i32,
            })
        } else {
            None
        }
    }
}

impl ItemsBackendMut for TestHost {
    fn game_stack(
        &mut self,
        place: &ItemPlace,
        read: &mut dyn for<'a> FnMut(ItemStackView<'a>),
    ) -> Option<()> {
        match *place {
            ItemPlace::Equipment { entity, slot } => {
                let stack = self.living_equipment.get(&(entity, slot as usize))?;
                read(ItemStackView::from_stack(stack));
                return Some(());
            }
            ItemPlace::PlayerCursor { menu } => {
                if !self.test_menu_live(menu) {
                    return None;
                }
                if let Some(stack) = self.cursor_stack(menu) {
                    read(ItemStackView::from_stack(stack));
                }
                return Some(());
            }
            ItemPlace::MenuSlot { menu, slot } => {
                if let Some(mapped) = self.menu_player_place(menu, slot) {
                    return self.fake.game_stack(&mapped, read);
                }
            }
            _ => {}
        }
        self.fake.game_stack(place, read)
    }
    // The rest of the area's writes are the fake's: its containers take and give the stacks.
    fn container_set_stack_limit(
        &mut self,
        at: BlockSide,
        limit: u32,
        tx: &TransactionContext,
    ) -> bool {
        <FakeHost as ItemsBackendMut>::container_set_stack_limit(&mut self.fake, at, limit, tx)
    }
    fn item_stack_hurt_and_break(
        &mut self,
        stack: &ItemStack,
        level: LevelRef,
        amount: i32,
        player: Option<PlayerRef>,
    ) -> Result<Option<ItemStack>, StackWriteError> {
        <FakeHost as ItemsBackendMut>::item_stack_hurt_and_break(
            &mut self.fake,
            stack,
            level,
            amount,
            player,
        )
    }
    fn item_resource_enchant_randomly(
        &mut self,
        stack: &ItemStack,
        level: LevelRef,
        power: i32,
        pool: &Identifier,
    ) -> Result<Option<ItemStack>, StackWriteError> {
        <FakeHost as ItemsBackendMut>::item_resource_enchant_randomly(
            &mut self.fake,
            stack,
            level,
            power,
            pool,
        )
    }
    fn item_resource_durability_to_repair_from_xp(
        &mut self,
        stack: &ItemStack,
        points: i32,
    ) -> u32 {
        <FakeHost as ItemsBackendMut>::item_resource_durability_to_repair_from_xp(
            &mut self.fake,
            stack,
            points,
        )
    }
    fn container_insert(
        &mut self,
        at: BlockSide,
        slot: usize,
        resource: &ItemResource,
        amount: u32,
        hopper_ticked: Option<i64>,
        tx: &TransactionContext,
    ) -> Result<Option<ItemStack>, StackWriteError> {
        <FakeHost as ItemsBackendMut>::container_insert(
            &mut self.fake,
            at,
            slot,
            resource,
            amount,
            hopper_ticked,
            tx,
        )
    }
    fn container_extract(
        &mut self,
        at: BlockSide,
        slot: usize,
        max: u32,
        tx: &TransactionContext,
    ) -> Option<ItemStack> {
        <FakeHost as ItemsBackendMut>::container_extract(&mut self.fake, at, slot, max, tx)
    }
    fn container_insert_kind(
        &mut self,
        at: BlockSide,
        resource: &ItemResource,
        amount: u64,
        hopper_ticked: Option<i64>,
        tx: &TransactionContext,
    ) -> u64 {
        <FakeHost as ItemsBackendMut>::container_insert_kind(
            &mut self.fake,
            at,
            resource,
            amount,
            hopper_ticked,
            tx,
        )
    }
    fn container_extract_kind(
        &mut self,
        at: BlockSide,
        resource: &ItemResource,
        amount: u64,
        tx: &TransactionContext,
    ) -> u64 {
        <FakeHost as ItemsBackendMut>::container_extract_kind(
            &mut self.fake,
            at,
            resource,
            amount,
            tx,
        )
    }
    fn game_edit_stack(
        &mut self,
        place: &ItemPlace,
        tx: &TransactionContext,
        edit: &mut dyn for<'a> FnMut(&mut ItemComponentEditor<'a>),
    ) -> Result<(), ItemPlaceEditError> {
        if let ItemPlace::PlayerCursor { menu } = place {
            if !self.transaction_matches(Some(tx)) {
                return Err(ItemPlaceEditError::InvalidContext);
            }
            if !self.test_menu_live(*menu) {
                return Err(ItemPlaceEditError::NotHeld);
            }
            let cursor = self
                .cursor_stack(*menu)
                .cloned()
                .ok_or(ItemPlaceEditError::NotHeld)?;
            let player_uuid = menu.fields().player.uuid();
            const CURSOR_EDIT_SLOT: i32 = i32::MIN;
            let previous = self
                .fake
                .players
                .get_mut(player_uuid)
                .ok_or(ItemPlaceEditError::NotHeld)?
                .slots
                .insert(CURSOR_EDIT_SLOT, cursor);
            let temp_place = ItemPlace::PlayerSlot {
                player: player_uuid,
                slot: CURSOR_EDIT_SLOT,
            };
            let result = <FakeHost as ItemsBackendMut>::game_edit_stack(
                &mut self.fake,
                &temp_place,
                tx,
                edit,
            );
            let updated = self
                .fake
                .players
                .get_mut(player_uuid)
                .and_then(|p| match previous {
                    Some(prev) => p.slots.insert(CURSOR_EDIT_SLOT, prev),
                    None => p.slots.remove(&CURSOR_EDIT_SLOT),
                });
            if result.is_ok()
                && let Some(stack) = updated
            {
                self.set_cursor_stack(*menu, Some(stack));
            }
            return result;
        }
        <FakeHost as ItemsBackendMut>::game_edit_stack(&mut self.fake, place, tx, edit)
    }
    fn game_on_crafted_by(
        &mut self,
        place: &ItemPlace,
        tx: &TransactionContext,
        amount: i32,
    ) -> Result<(), CraftedByError> {
        if !self.fake.journal.matches(Some(tx)) {
            return Err(CraftedByError::InvalidContext);
        }
        let (menu, stack) = match *place {
            ItemPlace::PlayerCursor { menu } => {
                if !self.test_menu_live(menu) {
                    return Err(CraftedByError::NotHeld);
                }
                let stack = self
                    .cursor_stack(menu)
                    .cloned()
                    .ok_or(CraftedByError::NotHeld)?;
                (menu, stack)
            }
            ItemPlace::MenuSlot { menu, slot } => {
                let Some(mapped) = self.menu_player_place(menu, slot) else {
                    return Err(CraftedByError::NotHeld);
                };
                let mut found = None;
                self.fake.game_stack(&mapped, &mut |view| {
                    found = view.project();
                });
                let stack = found.ok_or(CraftedByError::NotHeld)?;
                (menu, stack)
            }
            _ => return Err(CraftedByError::NotHeld),
        };
        let item_id = stack
            .item()
            .id(&self.fake)
            .ok_or(CraftedByError::Unavailable)?
            .to_owned();
        if amount > 0 {
            let count = self
                .player_stats
                .entry((menu.fields().player, StatType::Crafted, item_id))
                .or_insert(0);
            *count = count.saturating_add(amount);
        }
        Ok(())
    }
    fn game_insert(
        &mut self,
        place: &ItemPlace,
        resource: &ItemResource,
        amount: u32,
        tx: &TransactionContext,
    ) -> Result<u32, StackWriteError> {
        if !self.transaction_matches(Some(tx)) {
            return Ok(0);
        }
        match *place {
            ItemPlace::PlayerCursor { menu } => {
                if !self.test_menu_live(menu) {
                    return Ok(0);
                }
                let max_stack = self.test_max_stack(resource);
                if max_stack == 0 {
                    return Err(StackWriteError::InvalidMaximum);
                }
                let current = self.cursor_stack(menu).cloned();
                match current {
                    Some(mut existing) if resource.matches(&existing) => {
                        let room = max_stack.saturating_sub(existing.count());
                        let moved = amount.min(room);
                        if moved > 0 {
                            existing
                                .grow(moved)
                                .map_err(|_| StackWriteError::InvalidMaximum)?;
                            self.set_cursor_stack(menu, Some(existing));
                        }
                        Ok(moved)
                    }
                    Some(_) => Ok(0),
                    None => {
                        let moved = amount.min(max_stack);
                        if moved > 0 {
                            self.set_cursor_stack(menu, resource.to_stack(moved));
                        }
                        Ok(moved)
                    }
                }
            }
            ItemPlace::MenuSlot { menu, slot } => {
                if !self.test_menu_live(menu) {
                    return Ok(0);
                }
                if let Some(&(entity, ref mapping)) = self.menu_block_slots.get(&menu)
                    && let Some(&Some(handler)) = mapping.get(slot)
                {
                    if entity.position(self).is_none() {
                        return Ok(0);
                    }
                    let max_stack = self.max_stack_size(resource.item()).unwrap_or(64);
                    if max_stack == 0 {
                        return Err(StackWriteError::InvalidMaximum);
                    }
                    let Some(Ok(current)) = self.slots.get_mut(&(entity, handler as u32)) else {
                        return Ok(0);
                    };
                    let moved = match current {
                        None => {
                            let moved = amount.min(max_stack);
                            if moved > 0 {
                                *current = resource.to_stack(moved);
                            }
                            moved
                        }
                        Some(stack) if resource.matches(stack) => {
                            let room = max_stack.saturating_sub(stack.count());
                            let moved = amount.min(room);
                            if moved > 0 {
                                *stack = resource
                                    .to_stack(stack.count() + moved)
                                    .expect("positive merged stack");
                            }
                            moved
                        }
                        Some(_) => 0,
                    };
                    return Ok(moved);
                }
                if let Some(mapped) = self.menu_player_place(menu, slot) {
                    return <FakeHost as ItemsBackendMut>::game_insert(
                        &mut self.fake,
                        &mapped,
                        resource,
                        amount,
                        tx,
                    );
                }
                <FakeHost as ItemsBackendMut>::game_insert(
                    &mut self.fake,
                    place,
                    resource,
                    amount,
                    tx,
                )
            }
            _ => <FakeHost as ItemsBackendMut>::game_insert(
                &mut self.fake,
                place,
                resource,
                amount,
                tx,
            ),
        }
    }
    fn game_extract(
        &mut self,
        place: &ItemPlace,
        resource: &ItemResource,
        amount: u32,
        tx: &TransactionContext,
    ) -> Result<u32, StackWriteError> {
        if !self.transaction_matches(Some(tx)) {
            return Ok(0);
        }
        match *place {
            ItemPlace::PlayerCursor { menu } => {
                if !self.test_menu_live(menu) {
                    return Ok(0);
                }
                let Some(existing) = self.cursor_stack(menu).cloned() else {
                    return Ok(0);
                };
                if !resource.matches(&existing) {
                    return Ok(0);
                }
                let moved = amount.min(existing.count());
                if moved > 0 {
                    let remaining = existing.shrink(moved);
                    self.set_cursor_stack(menu, remaining);
                }
                Ok(moved)
            }
            ItemPlace::MenuSlot { menu, slot } => {
                if !self.test_menu_live(menu) {
                    return Ok(0);
                }
                if let Some(&(entity, ref mapping)) = self.menu_block_slots.get(&menu)
                    && let Some(&Some(handler)) = mapping.get(slot)
                {
                    if entity.position(self).is_none() {
                        return Ok(0);
                    }
                    let Some(Ok(current)) = self.slots.get_mut(&(entity, handler as u32)) else {
                        return Ok(0);
                    };
                    let Some(stack) = current.as_mut() else {
                        return Ok(0);
                    };
                    if !resource.matches(stack) {
                        return Ok(0);
                    }
                    let moved = amount.min(stack.count());
                    let left = stack.count() - moved;
                    if left == 0 {
                        *current = None;
                    } else {
                        *stack = resource.to_stack(left).expect("nonzero remaining stack");
                    }
                    return Ok(moved);
                }
                if let Some(mapped) = self.menu_player_place(menu, slot) {
                    return <FakeHost as ItemsBackendMut>::game_extract(
                        &mut self.fake,
                        &mapped,
                        resource,
                        amount,
                        tx,
                    );
                }
                <FakeHost as ItemsBackendMut>::game_extract(
                    &mut self.fake,
                    place,
                    resource,
                    amount,
                    tx,
                )
            }
            _ => <FakeHost as ItemsBackendMut>::game_extract(
                &mut self.fake,
                place,
                resource,
                amount,
                tx,
            ),
        }
    }
    fn drop_at(&mut self, pos: [i32; 3], stack: ItemStack) -> Result<(), StackWriteError> {
        <FakeHost as ItemsBackendMut>::drop_at(&mut self.fake, pos, stack)
    }
    fn dispense_add_remainder(
        &mut self,
        dimension: &str,
        pos: [i32; 3],
        facing: Direction,
        remainder: ItemStack,
    ) -> Result<(), LevelWriteError> {
        <FakeHost as ItemsBackendMut>::dispense_add_remainder(
            &mut self.fake,
            dimension,
            pos,
            facing,
            remainder,
        )
    }
}
/// Fluid tanks and energy buffers are the fake's: its residents' tanks and batteries answer the
/// level's capabilities, so a Part that pushes into a neighbour fills what the test scripted
/// there. The fake checks the writes against its own journal, the frame a `TestHost`
/// transaction opens.
impl FluidsEnergyBackend for TestHost {
    fn fluid_tank_count(&self, at: BlockSide) -> Option<usize> {
        // `FakeHost::fluid_tank_count` (`sunrise-mod-vocab/src/testing.rs:1101`) answers `Some(0)`
        // for any resident whose `tanks` vec is empty, which causes `FLUIDS`'s default game
        // handler to claim every tankless block entity instead of yielding to mod providers. Match
        // the real game (`native_fluids.rs:295`) and `FakeHost::energy_amount` (`testing.rs:1114`)
        // by answering `None` when the fake resident has no built-in tanks.
        <FakeHost as FluidsEnergyBackend>::fluid_tank_count(&self.fake, at)
            .filter(|&count| count > 0)
    }
    fn fluid_tank(&self, at: BlockSide, tank: usize) -> Option<FluidStack> {
        <FakeHost as FluidsEnergyBackend>::fluid_tank(&self.fake, at, tank)
    }
    fn fluid_tank_capacity(&self, at: BlockSide, tank: usize, fluid: Option<&FluidStack>) -> i64 {
        <FakeHost as FluidsEnergyBackend>::fluid_tank_capacity(&self.fake, at, tank, fluid)
    }
    fn energy_amount(&self, at: BlockSide) -> Option<u32> {
        <FakeHost as FluidsEnergyBackend>::energy_amount(&self.fake, at)
    }
    fn energy_capacity(&self, at: BlockSide) -> u32 {
        <FakeHost as FluidsEnergyBackend>::energy_capacity(&self.fake, at)
    }
}

impl FluidsEnergyBackendMut for TestHost {
    fn energy_insert(&mut self, at: BlockSide, amount: u32, tx: &TransactionContext) -> u32 {
        <FakeHost as FluidsEnergyBackendMut>::energy_insert(&mut self.fake, at, amount, tx)
    }
    fn energy_extract(&mut self, at: BlockSide, amount: u32, tx: &TransactionContext) -> u32 {
        <FakeHost as FluidsEnergyBackendMut>::energy_extract(&mut self.fake, at, amount, tx)
    }
    fn fluid_tank_insert(
        &mut self,
        at: BlockSide,
        tank: usize,
        fluid: FluidStack,
        tx: &TransactionContext,
    ) -> Option<FluidStack> {
        <FakeHost as FluidsEnergyBackendMut>::fluid_tank_insert(&mut self.fake, at, tank, fluid, tx)
    }
    fn fluid_tank_extract(
        &mut self,
        at: BlockSide,
        tank: usize,
        max: u32,
        tx: &TransactionContext,
    ) -> Option<FluidStack> {
        <FakeHost as FluidsEnergyBackendMut>::fluid_tank_extract(&mut self.fake, at, tank, max, tx)
    }
    fn level_pickup_fluid(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        player: Option<PlayerRef>,
        tx: &TransactionContext,
    ) -> Result<Option<FluidStack>, TransactionError<()>> {
        <FakeHost as FluidsEnergyBackendMut>::level_pickup_fluid(
            &mut self.fake,
            level,
            pos,
            player,
            tx,
        )
    }
    fn level_place_fluid(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        fluid: FluidKey,
        player: Option<PlayerRef>,
        validate: bool,
        tx: &TransactionContext,
    ) -> Result<bool, TransactionError<()>> {
        <FakeHost as FluidsEnergyBackendMut>::level_place_fluid(
            &mut self.fake,
            level,
            pos,
            fluid,
            player,
            validate,
            tx,
        )
    }
    fn level_play_fluid_effects(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        fluid: FluidKey,
        pickup: bool,
        player: Option<PlayerRef>,
        tx: &TransactionContext,
    ) -> Result<bool, TransactionError<()>> {
        <FakeHost as FluidsEnergyBackendMut>::level_play_fluid_effects(
            &mut self.fake,
            level,
            pos,
            fluid,
            pickup,
            player,
            tx,
        )
    }
}
impl DataMapsBackend for TestHost {
    fn data_map_value(
        &self,
        registry: &str,
        entry: &str,
        map: &str,
    ) -> Result<Option<&Tag>, DataMapError> {
        self.fake.data_map_value(registry, entry, map)
    }
    fn data_map_entries(
        &self,
        registry: &str,
        map: &str,
    ) -> Result<&[(String, Tag)], DataMapError> {
        self.fake.data_map_entries(registry, map)
    }
}
const TEST_MOD_KEY_IDS: [&str; 10] = [
    "mode_switch",
    "head_mode",
    "chest_mode",
    "legs_mode",
    "feet_mode",
    "details",
    "description",
    "module_tweaker",
    "key_boost",
    "key_hud",
];

impl ClientInputClientHost for TestHost {
    fn millis(&self) -> u64 {
        self.fake.millis()
    }
    fn modifiers(&self) -> ClientModifiers {
        self.sim.client_modifiers
    }
    fn playing(&self) -> bool {
        self.sim.client_playing
    }
    fn mod_key_mapping(&self, owner: &str, id: &str) -> Result<ModKeyMappingRef, ModKeyRefusal> {
        let generation = std::num::NonZeroU64::new(1).expect("non-zero");
        if owner == "mekanism"
            && let Some(slot) = TEST_MOD_KEY_IDS.iter().position(|&known| known == id)
        {
            return Ok(mod_api::__private::mod_key_mapping_ref(generation, slot));
        }
        Err(ModKeyRefusal::NotRegistered)
    }
    fn vanilla_key_mapping(&self, name: &str) -> Result<VanillaKeyMappingRef, MappingError> {
        let generation = std::num::NonZeroU64::new(1).expect("non-zero");
        match name {
            "key.jump" => Ok(mod_api::__private::vanilla_key_mapping_ref(generation, 0)),
            "key.sneak" => Ok(mod_api::__private::vanilla_key_mapping_ref(generation, 1)),
            _ => Err(MappingError::Unknown {
                key: name.to_owned(),
            }),
        }
    }
}
impl ClientInputClientBackend for TestHost {
    fn vanilla_key_mapping_is_down(
        &self,
        mapping: VanillaKeyMappingRef,
    ) -> Result<bool, MappingError> {
        let (_, slot) = mod_api::__private::vanilla_key_mapping_parts(mapping);
        match slot {
            0 => Ok(self.sim.vanilla_keys_down.contains("key.jump")),
            1 => Ok(self.sim.vanilla_keys_down.contains("key.sneak")),
            _ => Err(MappingError::Stale),
        }
    }
    fn mod_key_mapping_is_down(&self, mapping: ModKeyMappingRef) -> Result<bool, ModKeyRefusal> {
        let (_, slot) = mod_api::__private::mod_key_mapping_parts(mapping);
        let Some(&id) = TEST_MOD_KEY_IDS.get(slot) else {
            return Err(ModKeyRefusal::Stale);
        };
        Ok(self
            .sim
            .mod_keys_down
            .contains(&("mekanism".to_owned(), id.to_owned())))
    }
}
impl MenusClientBackend for TestHost {}
impl MenusBackend for TestHost {
    fn menu_container_id(&self, menu: MenuRef) -> Option<i32> {
        self.test_menu_live(menu).then(|| menu.fields().window)
    }
    fn menu_opening(&self, menu: MenuRef) -> Option<MenuOpening> {
        if !self.test_menu_live(menu) {
            return None;
        }
        if let Some(entity) = self.bound_block_entity(menu)
            && !self.block_entity_live_and_loaded(entity)
        {
            return None;
        }
        let fields = menu.fields();
        Some(mod_api::__private::game::menu_opening(
            fields.window,
            fields.generation,
        ))
    }
    fn menu_carried(&self, menu: MenuRef) -> Option<Option<ItemStack>> {
        self.test_menu_live(menu)
            .then(|| self.cursor_stack(menu).cloned())
    }
    fn menu_slot_count(&self, menu: MenuRef) -> Option<usize> {
        if !self.test_menu_live(menu) {
            return None;
        }
        let mut count: Option<usize> = None;
        if let Some((_, mapping)) = self.menu_block_slots.get(&menu) {
            count = Some(count.map_or(mapping.len(), |c| c.max(mapping.len())));
        }
        if let Some(places) = self.menu_slot_places.get(&menu) {
            count = Some(count.map_or(places.len(), |c| c.max(places.len())));
        }
        if let Some(&base) = self.menu_player_slot_base.get(&menu) {
            count = Some(count.map_or(base + 36, |c| c.max(base + 36)));
        }
        count
    }
    fn menu_slot(&self, menu: MenuRef, slot: usize) -> Option<Option<ItemStack>> {
        if !self.test_menu_live(menu) {
            return None;
        }
        if let Some(&(entity, ref mapping)) = self.menu_block_slots.get(&menu)
            && slot < mapping.len()
        {
            let handler = mapping[slot]?;
            entity.position(self)?;
            return self
                .slots
                .get(&(entity, handler as u32))?
                .as_ref()
                .ok()
                .cloned();
        }
        let &base = self.menu_player_slot_base.get(&menu)?;
        if slot >= base && slot < base + 36 {
            let player = self.fake.players.get(menu.fields().player.uuid())?;
            return Some(player.slots.get(&((slot - base) as i32)).cloned());
        }
        None
    }
    fn menu_slot_backing(&self, menu: MenuRef, slot: usize) -> Option<MenuSlotBacking> {
        if !self.test_menu_live(menu) {
            return None;
        }
        if let Some(&(entity, ref mapping)) = self.menu_block_slots.get(&menu)
            && slot < mapping.len()
        {
            return match mapping[slot] {
                Some(handler) => {
                    let fields = entity.fields();
                    Some(MenuSlotBacking::BlockEntity {
                        level: fields.level,
                        pos: fields.position,
                        slot: handler,
                    })
                }
                None => {
                    let ordinal = mapping[..slot].iter().filter(|s| s.is_none()).count();
                    match self
                        .menu_slot_places
                        .get(&menu)
                        .and_then(|places| places.get(ordinal).copied())
                    {
                        Some(place) => Some(MenuSlotBacking::Place(place)),
                        None => Some(MenuSlotBacking::Native(slot)),
                    }
                }
            };
        }
        if let Some(place) = self
            .menu_slot_places
            .get(&menu)
            .and_then(|places| places.get(slot))
            .copied()
        {
            return Some(MenuSlotBacking::Place(place));
        }
        if let Some(&base) = self.menu_player_slot_base.get(&menu)
            && slot >= base
            && slot < base + 36
        {
            return Some(MenuSlotBacking::Player(slot - base));
        }
        None
    }
    fn menu_slot_holds(&self, menu: MenuRef, slot: usize, stack: &ItemStack) -> Option<u32> {
        if !self.test_menu_live(menu) {
            return None;
        }
        if let Some((_, mapping)) = self.menu_block_slots.get(&menu)
            && slot < mapping.len()
        {
            return Some(self.max_stack_size(stack.item()).unwrap_or(64));
        }
        let &base = self.menu_player_slot_base.get(&menu)?;
        (slot >= base && slot < base + 36).then(|| self.test_max_stack(&ItemResource::of(stack)))
    }
    fn menu_slot_gives(&self, menu: MenuRef, slot: usize) -> Option<bool> {
        if !self.test_menu_live(menu) {
            return None;
        }
        if let Some((_, mapping)) = self.menu_block_slots.get(&menu)
            && slot < mapping.len()
        {
            return Some(true);
        }
        let &base = self.menu_player_slot_base.get(&menu)?;
        (slot >= base && slot < base + 36).then_some(true)
    }
    fn menu_slot_holds_with_stack(
        &self,
        menu: MenuRef,
        slot: usize,
        stack: &ItemStack,
    ) -> Option<u32> {
        if !self.test_menu_live(menu) {
            return None;
        }
        let valid = self
            .menu_block_slots
            .get(&menu)
            .is_some_and(|(_, mapping)| slot < mapping.len())
            || self
                .menu_slot_places
                .get(&menu)
                .is_some_and(|places| slot < places.len());
        valid.then(|| self.max_stack_size(stack.item()).unwrap_or(64))
    }
    fn menu_slot_gives_with_stack(
        &self,
        menu: MenuRef,
        slot: usize,
        _stack: &ItemStack,
    ) -> Option<bool> {
        if !self.test_menu_live(menu) {
            return None;
        }
        let valid = self
            .menu_block_slots
            .get(&menu)
            .is_some_and(|(_, mapping)| slot < mapping.len())
            || self
                .menu_slot_places
                .get(&menu)
                .is_some_and(|places| slot < places.len());
        valid.then_some(true)
    }
    fn menu_kind(&self, menu: MenuRef) -> Option<Option<String>> {
        let open = self.fake.menus.get(menu)?;
        Some(open.kind.id(&self.fake).map(|id| id.as_str().to_owned()))
    }
    fn menu_still_valid(&self, menu: MenuRef) -> Option<bool> {
        if let Some(&valid) = self.menu_still_valid_overrides.get(&menu) {
            return Some(valid);
        }
        if !self.test_menu_live(menu) {
            return Some(false);
        }
        if let Some(entity) = self.bound_block_entity(menu)
            && !self.block_entity_live_and_loaded(entity)
        {
            return Some(false);
        }
        Some(true)
    }
}
impl MenusBackendMut for TestHost {
    fn menu_close_container(&mut self, menu: MenuRef) -> bool {
        if self
            .opened_block_menus
            .get(&menu.fields().player.uuid())
            .is_some_and(|&(_, open)| open == menu)
        {
            self.opened_block_menus.remove(&menu.fields().player.uuid());
            self.menu_slot_places.remove(&menu);
            self.menu_block_slots.remove(&menu);
            self.menu_carried.remove(&menu);
            self.menu_cursors.remove(&menu);
            self.menu_player_slot_base.remove(&menu);
            return true;
        }
        let closed = <FakeHost as MenusBackendMut>::menu_close_container(&mut self.fake, menu);
        if closed {
            self.menu_slot_places.remove(&menu);
            self.menu_block_slots.remove(&menu);
            self.menu_carried.remove(&menu);
            self.menu_cursors.remove(&menu);
            self.menu_player_slot_base.remove(&menu);
        }
        closed
    }
    fn menu_set_data_slot(
        &mut self,
        menu: MenuRef,
        index: usize,
        value: i32,
    ) -> Result<bool, MenuDataRefusal> {
        // Record attempts, including writes refused for exceeding the declared window.
        self.window_writes.push(index);
        menu.set_data_slot(&mut self.fake, index, value)
    }
    fn menu_back_slots(
        &mut self,
        menu: MenuRef,
        places: Vec<MenuSlotPlace>,
    ) -> Result<(), MenuSlotBackRefusal> {
        let live = self.fake.menus.get(menu).is_some()
            || self
                .opened_block_menus
                .values()
                .any(|&(_, open)| open == menu);
        if !live {
            return Err(MenuSlotBackRefusal::NoPlayerOrWindow);
        }
        let player = menu.fields().player;
        for (index, place) in places.iter().copied().enumerate() {
            if !place.resolves(self, player) {
                return Err(MenuSlotBackRefusal::PlaceUnresolved { index });
            }
        }
        self.menu_slot_places.insert(menu, places);
        Ok(())
    }
}
impl PlayerMenusBackend for TestHost {
    fn player_container_menu(&self, player: PlayerRef) -> Option<MenuRef> {
        if let Some(&(_, menu)) = self.opened_block_menus.get(&player.uuid()) {
            return Some(menu);
        }
        <FakeHost as PlayerMenusBackend>::player_container_menu(&self.fake, player)
    }
}
impl PlayerMenusBackendMut for TestHost {
    fn player_open_menu(
        &mut self,
        player: PlayerRef,
        entity: BlockEntityRef,
    ) -> Result<bool, BlockEntityError> {
        if entity.position(self).is_none() {
            return Err(BlockEntityError::Stale);
        }
        if mod_api::prelude::PlayersHost::player(&self.fake, player.uuid()) != Some(player) {
            return Ok(false);
        }
        self.next_block_menu_gen += 1;
        let window = ((self.next_block_menu_gen - 1) % 100 + 1) as i32;
        let menu = mod_api::__private::game::menu_ref(player, window, self.next_block_menu_gen);
        self.opened_block_menus
            .insert(player.uuid(), (entity, menu));
        Ok(true)
    }
    fn player_open_mod_menu(
        &mut self,
        player: PlayerRef,
        request: ModMenuOpen,
    ) -> Result<Option<MenuRef>, OpenMenuError> {
        self.opened_block_menus.remove(&player.uuid());
        player.open_mod_menu(&mut self.fake, request)
    }
}
/// The scripted item tags. An item or tag nobody scripted gets the trait's absent answer.
impl TagsHost for TestHost {
    fn tags(&self) -> &dyn Tags {
        self
    }
}
impl Tags for TestHost {
    fn key(&self, id: &Identifier) -> Option<TagKey> {
        mod_api::prelude::TagsHost::tags(&self.fake).key(id)
    }
    fn is_in_tag(&self, item: ItemKey, tag: TagKey<ItemKey>) -> Option<bool> {
        Some(
            self.tag_members
                .get(&tag)
                .is_some_and(|members| members.contains(&item)),
        )
    }
    fn item_tags(&self, item: ItemKey) -> Option<Vec<Identifier>> {
        self.item_tags.get(&item).cloned()
    }
    fn block_entity_type_tags(&self, kind: BlockEntityTypeKey) -> Option<Vec<Identifier>> {
        self.block_entity_type_tags.get(&kind).cloned()
    }
    fn items(&self, tag: TagKey<ItemKey>) -> TagMembers<ItemKey> {
        match self.tag_members.get(&tag) {
            Some(members) => TagMembers::Members(members.clone()),
            None => TagMembers::Missing,
        }
    }
    fn registry_tag_names(&self, registry: &Identifier) -> Option<Vec<Identifier>> {
        self.registry_tags.get(registry.as_str()).map(|table| {
            table
                .keys()
                .map(|tag| Identifier::parse(tag).expect("fixture registry tag id"))
                .collect()
        })
    }
    fn registry_tag(&self, registry: &Identifier, tag: &Identifier) -> TagMembers<Identifier> {
        let Some(table) = self.registry_tags.get(registry.as_str()) else {
            return TagMembers::Unavailable;
        };
        match table.get(tag.as_str()) {
            Some(members) => TagMembers::Members(members.clone()),
            None => TagMembers::Missing,
        }
    }
    fn block_in_tag(&self, block: BlockKey, tag: TagKey<BlockKey>) -> Option<bool> {
        if let Some(members) = self.block_tag_members.get(&tag) {
            return Some(members.contains(&block));
        }
        if let Some(members) = self.sim.block_tags.get(&tag) {
            return Some(members.contains(&block));
        }
        mod_api::prelude::TagsHost::tags(&self.fake)
            .block_in_tag(block, tag)
            .or(Some(false))
    }
    fn damage_type_in_tag(&self, damage_type: &str, tag: TagKey<DamageTypeKey>) -> Option<bool> {
        Some(
            self.sim
                .damage_type_tags
                .get(&tag)
                .is_some_and(|members| members.contains(damage_type)),
        )
    }
}
impl PayloadTokensHost for TestHost {
    fn check_payload_token(&self, token: &PayloadToken) -> Result<(), PayloadSendError> {
        self.fake.check_payload_token(token)
    }
}
impl PayloadsBackendMut for TestHost {
    fn player_send_payload(
        &mut self,
        player: PlayerRef,
        id: &PayloadId,
        bytes: PayloadBytes,
    ) -> Result<PayloadAccepted, PayloadSendError> {
        player.send_payload(&mut self.fake, id, bytes)
    }
}
impl PayloadsServerHost for TestHost {
    fn players_send_payload(
        &mut self,
        players: &[PlayerRef],
        id: &PayloadId,
        bytes: PayloadBytes,
    ) -> u32 {
        self.fake.players_send_payload(players, id, bytes)
    }
    fn send_bundled_payloads(
        &mut self,
        players: &[PlayerRef],
        bundle: &PayloadBundle,
    ) -> Result<u32, PayloadSendError> {
        self.fake.send_bundled_payloads(players, bundle)
    }
}

/// A scripted entity in `living_can_use_portal`, `sim.living_entities`, `living_health`,
/// `shield_blocks`, or an online player is a living entity; any other is not, as the game answers
/// for an item, a projectile or a stale handle.
impl LivingHost for TestHost {
    fn living(&self, entity: EntityRef) -> Option<LivingRef> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        let is_player = self
            .fake
            .players
            .server_players()
            .into_iter()
            .any(|player| {
                player
                    .body(self)
                    .is_some_and(|body| body.entity() == entity)
            });
        (is_player
            || self.living_can_use_portal.contains_key(&entity)
            || self.sim.living_entities.contains(&entity)
            || self.living_health.contains_key(&entity)
            || self.shield_blocks.contains_key(&entity))
        .then(|| LivingRef::new(entity))
    }
}
/// Living reads: portal gate, attributes, health, shield preview, equipment, player narrowing,
/// liveness, and active item-use hand.
impl LivingBackend for TestHost {
    fn living_visit_effects(
        &self,
        living: LivingRef,
        visit: &mut dyn FnMut(ActiveEffect) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, EntityReadError> {
        if self.sim.discarded.contains(&living.entity()) {
            return Err(EntityReadError::Stale);
        }
        if let Some(effects) = self.sim.active_effects.get(&living.entity()) {
            for effect in effects {
                if visit(effect.clone()).is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
        }
        Ok(ControlFlow::Continue(()))
    }
    fn living_is_gliding(&self, living: LivingRef) -> Option<bool> {
        Some(self.sim.gliding.contains(&living.entity()))
    }
    fn living_is_sleeping(&self, living: LivingRef) -> Option<bool> {
        Some(self.sim.sleeping.contains(&living.entity()))
    }
    fn living_equipment(
        &self,
        living: LivingRef,
        slot: EquipmentSlot,
        read: &mut dyn for<'a> FnMut(ItemStackView<'a>),
    ) -> Option<()> {
        if let Some(stack) = self
            .living_equipment
            .get(&(living.entity().id().get(), slot as usize))
        {
            read(ItemStackView::from_stack(stack));
            return Some(());
        }
        let player = self.living_player(living).or_else(|| {
            self.client_local_player.or(self.local_player).filter(|p| {
                p.body(self)
                    .is_some_and(|body| body.entity() == living.entity())
            })
        })?;
        let online = self.fake.players.get(player.uuid())?;
        let key = match slot {
            EquipmentSlot::Feet => 100,
            EquipmentSlot::Legs => 101,
            EquipmentSlot::Chest => 102,
            EquipmentSlot::Head => 103,
            EquipmentSlot::OffHand => -106,
            EquipmentSlot::MainHand => player.selected_slot(&self.fake).unwrap_or(0) as i32,
            _ => return None,
        };
        let stack = online.slots.get(&key)?;
        read(ItemStackView::from_stack(stack));
        Some(())
    }
    fn living_hand_item(
        &self,
        living: LivingRef,
        hand: Hand,
        read: &mut dyn for<'a> FnMut(ItemStackView<'a>),
    ) -> Option<()> {
        let slot = match hand {
            Hand::Main => EquipmentSlot::MainHand,
            Hand::Off => EquipmentSlot::OffHand,
        };
        self.living_equipment(living, slot, read)
    }
    fn living_can_use_portal(&self, living: LivingRef) -> Option<bool> {
        self.living_can_use_portal.get(&living.entity()).copied()
    }
    fn living_attribute_value(&self, living: LivingRef, id: &str) -> Option<f64> {
        let base = *self
            .living_attributes
            .get(&(living.entity(), id.to_owned()))?;
        let Some(mods) = self
            .sim
            .living_attribute_modifiers
            .get(&(living.entity(), id.to_owned()))
        else {
            return Some(base);
        };
        let mut value = base;
        for modifier in mods {
            if modifier.operation == AttributeOperation::AddValue {
                value += modifier.amount;
            }
        }
        let base_after_add = value;
        for modifier in mods {
            if modifier.operation == AttributeOperation::AddMultipliedBase {
                value += base_after_add * modifier.amount;
            }
        }
        for modifier in mods {
            if modifier.operation == AttributeOperation::AddMultipliedTotal {
                value *= 1.0 + modifier.amount;
            }
        }
        Some(value)
    }
    fn living_health(&self, living: LivingRef) -> Option<f32> {
        self.living_health.get(&living.entity()).copied()
    }
    fn living_max_health(&self, living: LivingRef) -> Option<f32> {
        self.living_attribute_value(living, "minecraft:max_health")
            .map(|value| value as f32)
    }
    fn living_player(&self, living: LivingRef) -> Option<PlayerRef> {
        let target = living.entity();
        self.fake
            .players
            .server_players()
            .into_iter()
            .find(|p| p.body(self).is_some_and(|body| body.entity() == target))
    }
    fn living_alive(&self, living: LivingRef) -> Option<bool> {
        self.entity_is_alive(living.entity())
    }
    fn living_used_item_hand(&self, living: LivingRef) -> Option<Hand> {
        self.sim.living_using_hand.get(&living.entity()).copied()
    }
    fn living_is_blocking(&self, living: LivingRef) -> Option<bool> {
        Some(self.shield_blocks.contains_key(&living.entity()))
    }
    fn living_resolve_blocked_damage(
        &self,
        living: LivingRef,
        _damage_type: &str,
        _damage: f32,
        _direct: Option<EntityRef>,
        _from: Option<[f64; 3]>,
    ) -> Option<BlockedHit> {
        self.shield_blocks.get(&living.entity()).copied()
    }
}
/// Excluding the `living` area from the generated backend impls also drops its client half;
/// the client reads keep their absent answers.
impl LivingClientBackend for TestHost {}
/// Level sounds, particles, break effects and game events are recorded for assertions.
impl LevelEffectsBackendMut for TestHost {
    fn level_play_sound(
        &mut self,
        level: LevelRef,
        sound: &str,
        at: [f64; 3],
        source: SoundSource,
        volume: f32,
        pitch: f32,
        except: Option<PlayerRef>,
    ) -> bool {
        self.fake
            .level_play_sound(level, sound, at, source, volume, pitch, except)
    }
    fn level_send_particles(
        &mut self,
        level: LevelRef,
        options: &ParticleOptions,
        _state: Option<BlockState>,
        at: [f64; 3],
        _spread: [f64; 3],
        _speed: f64,
        count: i32,
    ) -> bool {
        self.sim.sent_particles.push(SentParticleRecord {
            level,
            particle: options.key(),
            at,
            count,
        });
        true
    }
    fn level_block_break_effect(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> bool {
        self.sim.break_effects.push((level, pos, state));
        self.break_effects.push((level, pos, state));
        true
    }
    fn level_game_event(
        &mut self,
        level: LevelRef,
        event: &str,
        at: [f64; 3],
        context: GameEventContext,
    ) -> bool {
        self.sim.game_events.push((level, event.to_owned(), at));
        self.game_events.push((level, event.to_owned(), at));
        // Forward to FakeHost as well; secondary levels scripted in `sim` still succeed.
        let _forwarded = self.fake.level_game_event(level, event, at, context);
        true
    }
}
/// Live statistics and advancement progress reads (`PlayerProgressBackend`).
impl PlayerProgressBackend for TestHost {
    fn player_stat(
        &self,
        player: mod_api::PlayerRef,
        stat_type: mod_api::StatType,
        key: &str,
    ) -> Option<i32> {
        if self.is_client_side() || !crate::advancements::live_player(self, player) {
            return None;
        }
        Some(
            self.player_stats
                .get(&(player, stat_type, key.to_owned()))
                .copied()
                .unwrap_or(0),
        )
    }

    fn player_advancement_progress(
        &self,
        player: mod_api::PlayerRef,
        id: &Identifier,
    ) -> Option<AdvancementProgress> {
        if self.is_client_side() || !crate::advancements::live_player(self, player) {
            return None;
        }
        let adv = self.advancements.get(id)?;
        let granted = self.advancement_grants.get(&(player.uuid(), id.clone()));
        Some(adv.progress(granted))
    }
}
/// Awarded statistics sum into `host.player_stats`, as `ServerStatsCounter.increment` does;
/// advancement grants, revokes and custom criterion triggers operate on `host.advancements`
/// and `host.advancement_grants`.
impl PlayerProgressBackendMut for TestHost {
    fn player_award_advancement(
        &mut self,
        player: mod_api::PlayerRef,
        id: &Identifier,
        criterion: Option<&str>,
    ) -> Result<bool, AdvancementError> {
        crate::advancements::award(self, player, id, criterion)
    }

    fn player_revoke_advancement(
        &mut self,
        player: mod_api::PlayerRef,
        id: &Identifier,
        criterion: Option<&str>,
    ) -> Result<bool, AdvancementError> {
        crate::advancements::revoke(self, player, id, criterion)
    }

    fn player_trigger_criterion(
        &mut self,
        player: mod_api::PlayerRef,
        trigger: &Identifier,
        test: &mut dyn CriterionTest,
    ) -> Result<(), TriggerCriterionError> {
        crate::advancements::trigger_criterion(self, player, trigger, test)
    }

    fn player_award_stat(
        &mut self,
        player: mod_api::PlayerRef,
        stat_type: mod_api::StatType,
        key: &str,
        amount: i32,
    ) -> bool {
        let count = self
            .player_stats
            .entry((player, stat_type, key.to_owned()))
            .or_insert(0);
        *count = count.saturating_add(amount);
        true
    }
}
