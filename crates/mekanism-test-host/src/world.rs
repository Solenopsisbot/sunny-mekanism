// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;
use mod_api::__private::game::Fields;

impl BlockStatesHost for TestHost {
    fn block_state_id(&self, name: &str) -> Option<BlockState> {
        self.sim.named_block_states.get(name).copied()
    }
    fn block_state_string(&self, state: BlockState) -> Option<String> {
        self.sim
            .named_block_states
            .iter()
            .find_map(|(name, &known)| (known == state).then(|| name.clone()))
            .or_else(|| state.block().id(self).map(str::to_owned))
    }
    fn block_state_default(&self, block: BlockKey) -> Option<BlockState> {
        self.sim
            .default_block_states
            .get(&block)
            .copied()
            .or_else(|| {
                self.block_entity_templates
                    .contains_key(&block)
                    .then(|| mod_api::__private::block_state_from_ordinal(block, 0))
            })
            .or_else(|| {
                block
                    .id(self)
                    .map(|_| mod_api::__private::block_state_from_ordinal(block, 0))
            })
    }
    fn item_crafting_remainder(&self, stack: &ItemStack) -> Option<ItemStack> {
        self.item_crafting_remainders.get(&stack.item()).cloned()
    }
    fn block_item(&self, block: BlockKey) -> Option<ItemKey> {
        self.block_items
            .get(&block)
            .copied()
            .or_else(|| self.sim.block_to_item.get(&block).copied())
    }
    fn item_block(&self, item: ItemKey) -> Option<BlockKey> {
        self.item_blocks
            .get(&item)
            .copied()
            .or_else(|| self.sim.item_to_block.get(&item).copied())
    }
    fn fluid_key(&self, id: &str) -> Option<FluidKey> {
        BlockStatesHost::fluid_key(&self.fake, id)
    }
}
impl ConfigHost for TestHost {
    fn dimension(&self) -> &'static str {
        self.fake.level.level().dimension_id()
    }
}
impl EntitiesHost for TestHost {
    fn level(&self, dimension: &str) -> Option<LevelRef> {
        EntitiesHost::level(&self.fake, dimension).or_else(|| {
            self.extra_levels
                .iter()
                .copied()
                .find(|level| level.dimension().id(&self.fake) == Some(dimension))
        })
    }
    fn entity(&self, id: u32) -> Option<EntityRef> {
        let entity = EntitiesHost::entity(&self.fake, id)?;
        (!self.sim.discarded.contains(&entity)).then_some(entity)
    }
}
impl LevelDimensionBackend for TestHost {
    fn dimension_key_id(&self, key: DimensionKey) -> Option<&str> {
        key.id(&self.fake)
    }
    fn level_height(&self, level: LevelRef) -> Option<(i32, i32)> {
        self.level_heights
            .get(&level)
            .copied()
            .or_else(|| level.height(&self.fake))
    }
    fn level_in_world_bounds(&self, level: LevelRef, pos: [i32; 3]) -> Option<bool> {
        let (min_y, height) = self.level_height(level)?;
        Some(
            (-30_000_000..30_000_000).contains(&pos[0])
                && (-30_000_000..30_000_000).contains(&pos[2])
                && (min_y..min_y.saturating_add(height)).contains(&pos[1]),
        )
    }
    fn level_dimension_type(&self, level: LevelRef) -> Option<LevelDimensionType<'_>> {
        self.level_dimension_types.get(&level).cloned()
    }
}
impl BlockEntitiesHost for TestHost {
    fn block_entity(&self, level: LevelRef, pos: [i32; 3]) -> Option<BlockEntityRef> {
        BlockEntitiesHost::block_entity(&self.fake, level, pos)
    }
    fn block_entity_identity(&self, level: LevelRef, pos: [i32; 3]) -> Option<BlockEntityRef> {
        self.block_entity(level, pos)
    }
}
impl BlockEntitiesBackend for TestHost {
    fn block_entity_kind(&self, entity: BlockEntityRef) -> Option<BlockEntityTypeKey> {
        entity.kind(&self.fake)
    }
    fn block_entity_data(&self, entity: BlockEntityRef) -> Option<Compound> {
        entity.position(self)?;
        Some(
            self.block_entity_nbt
                .get(&entity)
                .cloned()
                .unwrap_or_default(),
        )
    }
    fn block_entity_position(&self, tile: BlockEntityRef) -> Option<[i32; 3]> {
        let fields = tile.fields();
        (self.block_entity(fields.level, fields.position) == Some(tile)).then_some(fields.position)
    }
    fn block_entity_data_slots(&self, tile: BlockEntityRef) -> Option<Vec<i32>> {
        tile.data_slots(&self.fake)
    }
    fn block_entity_item_slot(&self, tile: BlockEntityRef, slot: u32) -> SlotAnswer {
        if tile.position(self).is_none() {
            return Err(BlockEntityItemError::Stale);
        }
        self.slots[&(tile, slot)].clone()
    }
}
impl BlockEntitiesBackendMut for TestHost {
    fn block_entity_set_item_slot(
        &mut self,
        entity: BlockEntityRef,
        tx: &TransactionContext,
        slot: u32,
        stack: Option<ItemStack>,
    ) -> Result<bool, BlockEntityItemError> {
        if !self.transaction_matches(Some(tx)) {
            return Err(BlockEntityItemError::InvalidContext);
        }
        entity.position(self).ok_or(BlockEntityItemError::Stale)?;
        let entry = self
            .slots
            .get_mut(&(entity, slot))
            .ok_or(BlockEntityItemError::Unavailable)?;
        let current = entry.as_mut().map_err(|err| err.clone())?;
        let changed = *current != stack;
        *current = stack;
        Ok(changed)
    }

    fn block_entity_merge_data(
        &mut self,
        entity: BlockEntityRef,
        data: Compound,
    ) -> Result<bool, BlockEntityError> {
        entity.position(self).ok_or(BlockEntityError::Stale)?;
        let current = self.block_entity_nbt.entry(entity).or_default();
        fn merge(current: &mut Compound, source: Compound) -> bool {
            let mut changed = false;
            for (key, value) in source {
                if let (Some(Tag::Compound(old)), Tag::Compound(new)) =
                    (current.get_mut(&key), &value)
                {
                    changed |= merge(old, new.clone());
                } else if current.get(&key) != Some(&value) {
                    current.insert(key, value);
                    changed = true;
                }
            }
            changed
        }
        Ok(merge(current, data))
    }
    fn block_entity_merge_data_quiet(
        &mut self,
        entity: BlockEntityRef,
        data: Compound,
    ) -> Result<bool, BlockEntityError> {
        self.block_entity_merge_data(entity, data)
    }
    fn block_entity_remove(&mut self, entity: BlockEntityRef) -> Result<(), BlockEntityError> {
        let pos = entity.position(self).ok_or(BlockEntityError::Stale)?;
        self.fake.level.remove_block_entity(pos);
        self.block_entity_nbt.remove(&entity);
        Ok(())
    }
    fn block_entity_set_data_slot(
        &mut self,
        tile: BlockEntityRef,
        slot: u32,
        value: i32,
    ) -> Result<bool, BlockEntityError> {
        tile.set_data_slot(&mut self.fake, slot, value)
    }
    fn block_entity_set_data_slots(
        &mut self,
        tile: BlockEntityRef,
        values: Vec<i32>,
    ) -> Result<bool, BlockEntityDataError> {
        tile.set_data_slots(&mut self.fake, values)
    }
    fn block_entity_set_changed(&mut self, tile: BlockEntityRef) -> Result<bool, BlockEntityError> {
        tile.position(self).ok_or(BlockEntityError::Stale)?;
        Ok(self.dirty_entities.insert(tile))
    }
}
impl LevelSignalsBackend for TestHost {
    fn level_has_neighbor_signal(&self, level: LevelRef, pos: [i32; 3]) -> bool {
        self.signals[&(level, pos)]
    }
    fn level_is_redstone_conductor(&self, level: LevelRef, pos: [i32; 3]) -> Option<bool> {
        self.is_open_level(level)
            .then(|| self.redstone_conductors.contains(&(level, pos)))
    }
}
impl LevelFluidsBackend for TestHost {
    fn level_fluid_state(&self, level: LevelRef, pos: [i32; 3]) -> Option<FluidState> {
        self.level_fluid_states
            .get(&(level, pos))
            .copied()
            .or_else(|| self.fluid_states_at.get(&(level, pos)).copied())
            .or_else(|| self.sim.fluid_states_at.get(&(level, pos)).copied())
            .or_else(|| {
                self.block_states_at
                    .get(&(level, pos))
                    .and_then(|state| self.state_fluids.get(state).copied())
            })
            .or_else(|| {
                let empty = BlockStatesHost::fluid_key(&self.fake, "minecraft:empty")?;
                Some(fluid_state(empty, 0, false, false))
            })
    }
    fn level_fluid_placeable(
        &self,
        level: LevelRef,
        pos: [i32; 3],
        fluid: FluidKey,
    ) -> Option<bool> {
        if !self.is_open_level(level) {
            return None;
        }
        self.fluid_placement.get(&(level, pos, fluid)).copied()
    }
}
impl LevelLightBackend for TestHost {
    fn level_get_sky_darken(&self, level: LevelRef) -> Option<i32> {
        self.level_sky_darken.get(&level).copied()
    }
    fn level_can_see_sky(&self, level: LevelRef, pos: [i32; 3]) -> Option<bool> {
        self.level_can_see_sky.get(&(level, pos)).copied()
    }
}
impl LevelWeatherBackend for TestHost {
    fn level_weather(&self, level: LevelRef) -> Option<(f32, f32)> {
        self.level_weather.get(&level).copied()
    }
}
impl LevelBlockUpdatesBackend for TestHost {
    fn transaction_abort_epoch(&self) -> u64 {
        <FakeHost as LevelBlockUpdatesBackend>::transaction_abort_epoch(&self.fake)
    }

    fn level_capability_generation(&self, level: LevelRef, pos: [i32; 3]) -> Option<u64> {
        <FakeHost as LevelBlockUpdatesBackend>::level_capability_generation(&self.fake, level, pos)
    }
}
impl LevelBlockUpdatesBackendMut for TestHost {
    /// The fixture has no push invalidation, so a `BlockCapabilityCache` gets no listener and
    /// polls the level's facts at every `get`, as the trait's document says of a mock backend.
    fn level_register_capability_listener(&mut self, at: BlockSide) -> Option<Listener> {
        <FakeHost as LevelBlockUpdatesBackendMut>::level_register_capability_listener(
            &mut self.fake,
            at,
        )
    }
    fn level_invalidate_capabilities(&mut self, level: LevelRef, pos: [i32; 3]) -> bool {
        <FakeHost as LevelBlockUpdatesBackendMut>::level_invalidate_capabilities(
            &mut self.fake,
            level,
            pos,
        )
    }
    fn level_set_break_progress(
        &mut self,
        level: LevelRef,
        breaker: i32,
        pos: [i32; 3],
        progress: i32,
    ) -> bool {
        <FakeHost as LevelBlockUpdatesBackendMut>::level_set_break_progress(
            &mut self.fake,
            level,
            breaker,
            pos,
            progress,
        )
    }
    fn level_send_block_updated(&mut self, level: LevelRef, pos: [i32; 3]) -> bool {
        <FakeHost as LevelBlockUpdatesBackendMut>::level_send_block_updated(
            &mut self.fake,
            level,
            pos,
        )
    }
    fn level_block_event(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        block: BlockKey,
        a: i32,
        b: i32,
    ) -> bool {
        <FakeHost as LevelBlockUpdatesBackendMut>::level_block_event(
            &mut self.fake,
            level,
            pos,
            block,
            a,
            b,
        )
    }
    fn level_update_neighbors(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        source: BlockState,
        update: NeighbourUpdate,
    ) -> Result<bool, LevelWriteError> {
        <FakeHost as LevelBlockUpdatesBackendMut>::level_update_neighbors(
            &mut self.fake,
            level,
            pos,
            source,
            update,
        )
    }
    fn level_neighbor_changed(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        source: BlockState,
    ) -> Result<bool, LevelWriteError> {
        <FakeHost as LevelBlockUpdatesBackendMut>::level_neighbor_changed(
            &mut self.fake,
            level,
            pos,
            source,
        )
    }
    fn level_notify_tile_change(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
    ) -> Result<bool, LevelWriteError> {
        if !self.is_open_level(level) {
            return Err(LevelWriteError::Stale);
        }
        self.notices.push((level, pos));
        Ok(self.block_entity(level, pos).is_some())
    }
}
/// The fixture has no ticket system or pending entity loads.
impl LevelTickingBackend for TestHost {
    fn level_entity_ticking(&self, level: LevelRef, pos: [i32; 3]) -> Option<bool> {
        if self.is_client_side()
            || !self.is_open_level(level)
            || level != self.active_level.unwrap_or_else(|| self.fake.level.level())
        {
            return None;
        }
        Some(self.level_is_loaded(level, pos) && self.level_in_world_bounds(level, pos)?)
    }
    fn level_should_tick_blocks_at(&self, level: LevelRef, pos: [i32; 3]) -> Option<bool> {
        self.level_entity_ticking(level, pos)
    }
}
/// Every chunk of the fixture's open levels is loaded unless listed in `unloaded_chunks`, as
/// `level_chunk_ref` answers; `is_loaded` forwards to the embedded fake's loaded registries.
impl LevelsHost for TestHost {
    fn is_loaded(&self, id: &str) -> bool {
        LevelsHost::is_loaded(&self.fake, id)
    }
    fn chunk(&self, level: LevelRef, pos: [i32; 2]) -> Option<ChunkRef> {
        LevelChunksBackend::level_chunk_ref(self, level, pos)
    }
}
impl LevelChunksBackend for TestHost {
    fn level_chunk_ref(&self, level: LevelRef, pos: [i32; 2]) -> Option<ChunkRef> {
        (self.is_open_level(level) && !self.unloaded_chunks.contains(&(level, pos)))
            .then(|| ChunkRef::new(level, pos))
    }
    fn chunk_loaded(&self, chunk: ChunkRef) -> bool {
        let level = chunk.level();
        self.is_open_level(level) && !self.unloaded_chunks.contains(&(level, chunk.pos()))
    }
    fn level_is_loaded(&self, level: LevelRef, pos: [i32; 3]) -> bool {
        self.is_open_level(level)
            && !self
                .unloaded_chunks
                .contains(&(level, [pos[0] >> 4, pos[2] >> 4]))
    }
    /// Visits `host.chunk_watchers` for the chunk, in their scripted order; a chunk of an
    /// unknown/closed level is stale.
    fn chunk_visit_watchers(
        &self,
        chunk: ChunkRef,
        visit: &mut dyn FnMut(PlayerRef) -> std::ops::ControlFlow<()>,
    ) -> Result<std::ops::ControlFlow<()>, LevelReadError> {
        if self.is_client_side() {
            return Err(LevelReadError::Unavailable);
        }
        if !self.is_open_level(chunk.level()) {
            return Err(LevelReadError::Stale);
        }
        for &player in self.chunk_watchers.get(&chunk).into_iter().flatten() {
            if visit(player).is_break() {
                return Ok(std::ops::ControlFlow::Break(()));
            }
        }
        Ok(std::ops::ControlFlow::Continue(()))
    }
}
impl LevelChunksBackendMut for TestHost {
    fn level_unload_unneeded_chunks(&mut self, level: LevelRef) -> Result<u32, LevelReadError> {
        if !self.is_open_level(level) {
            return Err(LevelReadError::Stale);
        }
        let to_drop: Vec<[i32; 2]> = self
            .resident_chunks
            .iter()
            .filter_map(|&(lvl, pos)| {
                if lvl != level {
                    return None;
                }
                let chunk = ChunkRef::new(level, pos);
                let is_forced = self.forced.iter().any(|(_, _, held, _)| *held == chunk);
                (!is_forced).then_some(pos)
            })
            .collect();
        for pos in &to_drop {
            self.resident_chunks.remove(&(level, *pos));
            self.unloaded_chunks.insert((level, *pos));
        }
        Ok(to_drop.len() as u32)
    }

    fn level_load_chunk(&mut self, level: LevelRef, pos: [i32; 2]) -> Result<(), ChunkLoadError> {
        if !self.is_open_level(level) {
            return Err(ChunkLoadError::Unloaded);
        }
        self.unloaded_chunks.remove(&(level, pos));
        self.loaded_chunks.push((level, pos));
        Ok(())
    }

    fn level_request_chunk(
        &mut self,
        level: LevelRef,
        pos: [i32; 2],
    ) -> Result<ChunkRequestRef, ChunkLoadError> {
        LevelChunksBackendMut::level_request_chunk(&mut self.fake, level, pos)
    }

    fn level_drain_chunk_requests(
        &mut self,
        level: LevelRef,
    ) -> Option<Vec<CompletedChunkRequest>> {
        LevelChunksBackendMut::level_drain_chunk_requests(&mut self.fake, level)
    }

    fn chunk_request_cancel(&mut self, request: ChunkRequestRef) -> bool {
        LevelChunksBackendMut::chunk_request_cancel(&mut self.fake, request)
    }
}
impl LevelTicketsBackendMut for TestHost {
    fn chunk_set_mod_forced(
        &mut self,
        chunk: ChunkRef,
        controller: TicketController,
        owner: TicketOwner,
        forced: bool,
        natural_spawning: bool,
    ) -> bool {
        if controller.id().is_empty() {
            return false;
        }
        let ticket = (controller, owner, chunk, natural_spawning);
        if forced {
            self.forced.insert(ticket)
        } else {
            self.forced.remove(&ticket)
        }
    }
}

impl BlockStatesBackend for TestHost {
    fn block_metadata_of(
        &self,
        block: BlockKey,
        properties: &[StateConstraint],
    ) -> Result<BlockState, BlockStateError> {
        if properties.is_empty() {
            return self
                .block_state_default(block)
                .ok_or(BlockStateError::UnknownBlock);
        }
        Err(BlockStateError::UnknownProperty(0))
    }
    fn block_metadata_property(
        &self,
        state: BlockState,
        name: &str,
    ) -> Result<Option<&str>, BlockStateError> {
        let properties = self
            .state_properties
            .get(&state)
            .ok_or(BlockStateError::UnknownState)?;
        Ok(properties.get(name).map(String::as_str))
    }
    fn block_state_fluid_state(
        &self,
        state: BlockState,
    ) -> Result<Option<FluidState>, LevelReadError> {
        Ok(self.state_fluids.get(&state).copied())
    }
    fn bucket_fluid(&self, bucket: ItemKey) -> Result<Option<FluidKey>, LevelReadError> {
        if let Some(fluid) = self.bucket_fluids.get(&bucket).copied() {
            return Ok(Some(fluid));
        }
        <FakeHost as BlockStatesBackend>::bucket_fluid(&self.fake, bucket)
    }
    fn fluid_bucket(&self, fluid: FluidKey) -> Result<Option<ItemKey>, LevelReadError> {
        if let Some((&bucket, _)) = self
            .bucket_fluids
            .iter()
            .find(|&(_, &mapped)| mapped == fluid)
        {
            return Ok(Some(bucket));
        }
        <FakeHost as BlockStatesBackend>::fluid_bucket(&self.fake, fluid)
    }
    fn block_state_is_air(&self, state: BlockState) -> Option<bool> {
        Some(self.sim.air_states.contains(&state))
    }
    fn fluid_pickup_sound(&self, fluid: FluidKey) -> Result<Option<&'static str>, LevelReadError> {
        <FakeHost as BlockStatesBackend>::fluid_pickup_sound(&self.fake, fluid)
    }
    fn fluid_empty_sound(&self, fluid: FluidKey) -> Result<Option<&'static str>, LevelReadError> {
        <FakeHost as BlockStatesBackend>::fluid_empty_sound(&self.fake, fluid)
    }
    fn block_metadata_with(
        &self,
        state: BlockState,
        name: &str,
        value: &str,
    ) -> Result<BlockState, BlockStateError> {
        let properties = self
            .state_properties
            .get(&state)
            .ok_or(BlockStateError::UnknownState)?;
        if !properties.contains_key(name) {
            return Err(BlockStateError::UnknownProperty(0));
        }
        let mut wanted = properties.clone();
        wanted.insert(name.to_owned(), value.to_owned());
        self.state_properties
            .iter()
            .find_map(|(candidate, values)| {
                (candidate.block() == state.block() && *values == wanted).then_some(*candidate)
            })
            .ok_or(BlockStateError::InvalidValue(0))
    }
    fn block_metadata_snapshot(&self) -> Option<Arc<dyn BlockMetadata + Send + Sync>> {
        <FakeHost as BlockStatesBackend>::block_metadata_snapshot(&self.fake)
    }
    fn block_state_replaceable(&self, state: BlockState) -> Option<bool> {
        Some(self.replaceable_states.contains(&state))
    }
    fn block_state_destroy_speed(&self, state: BlockState) -> Option<f32> {
        self.block_destroy_speeds
            .get(&state)
            .or_else(|| self.sim.destroy_speeds.get(&state))
            .copied()
    }
    fn fluid_type_properties(&self, fluid: FluidKey) -> Option<mod_api::FluidTypeProperties> {
        self.fluid_properties.get(&fluid).cloned()
    }
}
/// The level a hook's `LevelHost` is lent from, as the game lends its own level type rather than
/// its host (`GameLevel` in `sunrise-gameplay-common/src/game/modding/mod_api_host.rs`). It is a
/// separate type because a `block_entity` method on the host itself would be ambiguous with the
/// host's own for every test that calls it. The methods the fake answers are forwarded to it
/// unchanged; the others keep the trait's absent answers.
pub struct TestLevel<'a>(&'a TestHost);

impl TestHost {
    /// The level a hook takes its `LevelHost` from.
    pub fn level_host(&self) -> TestLevel<'_> {
        TestLevel(self)
    }
}

impl LevelHost for TestLevel<'_> {
    fn dimension(&self) -> Option<mod_api::DimensionKey> {
        Some(self.0.fake.level.level().dimension())
    }
    fn block_entity_data(&self, entity: BlockEntityRef) -> Option<Compound> {
        LevelHost::block_entity_data(&self.0.fake, entity)
    }
    fn block_entity(&self, pos: [i32; 3]) -> Option<BlockEntityRef> {
        LevelHost::block_entity(&self.0.fake, pos)
    }
    fn block_state(&self, pos: [i32; 3]) -> Option<BlockState> {
        LevelHost::block_state(&self.0.fake, pos)
    }
    fn has_item_capability(&self, pos: [i32; 3], side: Option<Direction>) -> Option<bool> {
        LevelHost::has_item_capability(&self.0.fake, pos, side)
    }
    fn has_energy_capability(&self, pos: [i32; 3], side: Option<Direction>) -> Option<bool> {
        LevelHost::has_energy_capability(&self.0.fake, pos, side)
    }
    fn block_states(&self) -> mod_api::BlockStates<'_> {
        mod_api::BlockStates::of(self.0)
    }
    fn attachment_read_scope(&self) -> mod_api::AttachmentReadScope<'_> {
        mod_api::__private::game::attachment_read_scope(&self.0.scopes)
    }

    /// Lends a block entity's Part state from the fake's own attachment store, as the game's
    /// reader does (`native_block_entity_read::part_snapshot` in
    /// `sunrise-gameplay-common/src/game/modding/native_block_entity_read.rs`): a handle of
    /// another level is `OtherLevel`, one that is no longer the block entity at its position is
    /// `Stale`, the key is validated, and the rows come from the index bound for the holder in
    /// the host's current query scope.
    fn block_entity_part_snapshot(
        &self,
        entity: BlockEntityRef,
        namespace: &str,
        name: &str,
    ) -> Result<AttachmentBatch, PartStateError> {
        use sunrise_mod_runtime::attachments::AttachmentBatch as RuntimeBatch;

        let fields = entity.fields();
        if fields.level != self.0.fake.level.level() {
            return Err(PartStateError::OtherLevel);
        }
        if self.0.block_entity(fields.level, fields.position) != Some(entity) {
            return Err(PartStateError::Stale);
        }
        mod_api::__private::validate_attachment_use(namespace, name, false).map_err(|error| {
            PartStateError::Attachment {
                namespace: "",
                name: "",
                error,
            }
        })?;
        let snapshot = self.0.index.lock().unwrap().snapshot_named(namespace, name);
        Ok(RuntimeBatch::new(snapshot).in_scope(&self.0.scopes).into())
    }
}

impl LevelBlocksBackend for TestHost {
    fn level_block_transform_preview_with(
        &self,
        level: LevelRef,
        player: PlayerRef,
        _hand: Hand,
        _stack: &ItemStack,
        pos: [i32; 3],
        _hit: BlockHit,
        transformer: &str,
    ) -> Result<Option<BlockTransformPreview>, TransformError> {
        if self
            .player_abilities(player)
            .is_some_and(|abilities| !abilities.may_build)
            || self.sim.canceled_places.contains(&(player, pos))
        {
            return Ok(None);
        }
        let Some(state) = self.level_block_state(level, pos) else {
            return Ok(None);
        };
        Ok(self
            .sim
            .scripted_transforms
            .get(&(transformer.to_owned(), state))
            .cloned())
    }
    /// A capability query visits this host's level, as the game's query visits the game's: the
    /// block state is the one a test set with `set_block` or, where none stands, the fake's
    /// own, the resident is the host's block entity and its kind, and the visitor's view is the [`TestLevel`], which lends a block
    /// entity's Part state and the state properties a test scripted. The fake still answers the
    /// reads it owns, such as its containers.
    fn level_with_capability_site(
        &self,
        at: BlockSide,
        visit: &mut dyn FnMut(&dyn LevelHost, BlockCapabilitySite),
    ) -> Result<(), LevelReadError> {
        if at.level != self.fake.level.level() {
            return Err(LevelReadError::Unavailable);
        }
        // As the fake answers it: the block a test set, else the fake's own state, which is air
        // where nothing stands. A block entity without a block still offers its items.
        let Some(state) = self
            .block_states_at
            .get(&(at.level, at.pos))
            .copied()
            .or_else(|| LevelHost::block_state(&self.fake, at.pos))
        else {
            return Err(LevelReadError::Unavailable);
        };
        let resident = self.block_entity(at.level, at.pos).map(|entity| {
            (
                entity,
                BlockEntitiesBackend::block_entity_kind(self, entity),
            )
        });
        let builtin_items = ItemsBackend::container_size(&self.fake, at).is_some();
        visit(
            &self.level_host(),
            mod_api::BlockCapabilitySite::new(at, state, resident, builtin_items),
        );
        Ok(())
    }
    /// The block of the state a test set with `set_block`, else the fake's own answer, as
    /// [`Self::level_block_state`] reads them. Without this the generated default panics.
    fn level_block(&self, level: LevelRef, pos: [i32; 3]) -> Option<mod_api::BlockKey> {
        if !self.level_is_loaded(level, pos) {
            return None;
        }
        match self.block_states_at.get(&(level, pos)) {
            Some(state) => Some(state.block()),
            None => LevelBlocksBackend::level_block(&self.fake, level, pos),
        }
    }
    fn level_block_state(&self, level: LevelRef, pos: [i32; 3]) -> Option<BlockState> {
        if !self.level_is_loaded(level, pos) {
            return None;
        }
        self.block_states_at
            .get(&(level, pos))
            .copied()
            .or_else(|| level.block_state(&self.fake, pos))
    }
    fn level_state_for_placement(
        &self,
        level: LevelRef,
        block: BlockKey,
        context: &PlacementContext,
    ) -> Result<Option<BlockState>, PlacementStateError> {
        if !self.is_open_level(level) {
            return Err(PlacementStateError::Stale);
        }
        let pos = [context.pos.x, context.pos.y, context.pos.z];
        if !self.level_is_loaded(level, pos) {
            return Ok(None);
        }
        Ok(self.block_state_default(block))
    }
    fn level_can_survive(
        &self,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> Result<bool, LevelReadError> {
        if !self.is_open_level(level) {
            return Err(LevelReadError::Stale);
        }
        Ok(self
            .sim
            .can_survive_at
            .get(&(level, pos, state))
            .copied()
            .unwrap_or(false))
    }
    fn level_fire_odds(
        &self,
        level: LevelRef,
        pos: [i32; 3],
        _state: BlockState,
        _face: Direction,
    ) -> Result<(i32, i32), LevelReadError> {
        if !self.is_open_level(level) {
            return Err(LevelReadError::Stale);
        }
        Ok(self
            .sim
            .fire_odds_at
            .get(&(level, pos))
            .copied()
            .unwrap_or((0, 0)))
    }
}
impl LevelBlocksBackendMut for TestHost {
    fn level_block_transform_with(
        &mut self,
        level: LevelRef,
        player: PlayerRef,
        hand: Hand,
        stack: &ItemStack,
        pos: [i32; 3],
        _hit: BlockHit,
        transformer: &str,
    ) -> Result<Option<BlockTransformOutcome>, TransformError> {
        if self
            .player_abilities(player)
            .is_some_and(|abilities| !abilities.may_build)
            || self.sim.canceled_places.contains(&(player, pos))
            || self.refuse_set_block.contains(&(level, pos))
        {
            return Ok(None);
        }
        let Some(state) = self.level_block_state(level, pos) else {
            return Ok(None);
        };
        let Some(preview) = self
            .sim
            .scripted_transforms
            .get(&(transformer.to_owned(), state))
            .cloned()
        else {
            return Ok(None);
        };
        let slot_key = match hand {
            Hand::Main => player.selected_slot(&self.fake).unwrap_or(0) as i32,
            Hand::Off => -106,
        };
        if self
            .fake
            .players
            .get(player.uuid())
            .and_then(|online| online.slots.get(&slot_key))
            != Some(stack)
        {
            return Err(TransformError::Unavailable);
        }
        self.block_states_at.insert((level, pos), preview.state);
        if preview.durability > 0
            && !self.player_has_infinite_materials(player).unwrap_or(false)
            && let Some(online) = self.fake.players.get_mut(player.uuid())
            && let Some(held) = online.slots.get_mut(&slot_key)
            && let Some(current_damage) = held.damage_component()
        {
            held.set_damage(current_damage.saturating_add(preview.durability));
        }
        Ok(Some(BlockTransformOutcome::new(
            preview.state,
            preview.sound,
            preview.loot,
            preview.durability,
            preview.particle,
        )))
    }
    fn level_set_block(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
        _flags: BlockUpdateFlags,
    ) -> Result<bool, LevelWriteError> {
        if !self.is_open_level(level) {
            return Err(LevelWriteError::Stale);
        }
        if self.refuse_set_block.contains(&(level, pos)) {
            return Ok(false);
        }
        let previous = self.block_states_at.insert((level, pos), state);
        if previous == Some(state) {
            return Ok(false);
        }
        if level == self.fake.level.level()
            && previous.is_none_or(|previous| previous.block() != state.block())
        {
            if let Some(old) = self.block_entity(level, pos) {
                self.block_entity_nbt.remove(&old);
                self.fake.level.remove_block_entity(pos);
            }
            if let Some(id) = self.block_entity_templates.get(&state.block()) {
                self.fake.level.block_entity(pos).of_type(id);
                if let (Some(&count), Some(created)) = (
                    self.block_entity_slot_counts.get(&state.block()),
                    self.block_entity(level, pos),
                ) {
                    for slot in 0..count {
                        self.slots.insert((created, slot), Ok(None));
                    }
                }
            }
        }
        Ok(true)
    }
    /// `Level.setBlock(pos, state.setValue(key, value), flags)` over the scripted states: the
    /// scripted state of the same block whose properties are the current ones with `key`
    /// changed. `Ok(false)` when the block's state has no such property, already has the value,
    /// or no scripted state carries the change. The block entity stays.
    fn level_set_block_property(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        key: &str,
        value: &str,
        _flags: BlockUpdateFlags,
    ) -> Result<bool, LevelWriteError> {
        if !self.is_open_level(level) {
            return Err(LevelWriteError::Stale);
        }
        let Some(current) = self
            .block_states_at
            .get(&(level, pos))
            .copied()
            .or_else(|| level.block_state(&self.fake, pos))
        else {
            return Ok(false);
        };
        let Some(properties) = self.state_properties.get(&current) else {
            return Ok(false);
        };
        if properties.get(key).is_none_or(|previous| previous == value) {
            return Ok(false);
        }
        let mut wanted = properties.clone();
        wanted.insert(key.to_owned(), value.to_owned());
        let Some((next, _)) = self
            .state_properties
            .iter()
            .find(|(state, values)| state.block() == current.block() && **values == wanted)
        else {
            return Ok(false);
        };
        self.block_states_at.insert((level, pos), *next);
        Ok(true)
    }
    fn level_set_placed_by(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        _stack: Option<&ItemStack>,
    ) -> Result<bool, LevelWriteError> {
        if !self.is_open_level(level) {
            return Err(LevelWriteError::Stale);
        }
        if !self.level_is_loaded(level, pos) || self.refuse_set_placed_by.contains(&(level, pos)) {
            return Ok(false);
        }
        Ok(true)
    }
    fn level_remove_block(&mut self, level: LevelRef, pos: [i32; 3], _moved: bool) -> bool {
        if !self.is_open_level(level) || self.block_states_at.remove(&(level, pos)).is_none() {
            return false;
        }
        if level == self.fake.level.level()
            && let Some(old) = self.block_entity(level, pos)
        {
            self.block_entity_nbt.remove(&old);
            self.fake.level.remove_block_entity(pos);
        }
        true
    }
    fn level_update_from_neighbour_shapes(
        &mut self,
        level: LevelRef,
        _pos: [i32; 3],
        state: BlockState,
    ) -> Result<BlockState, LevelWriteError> {
        if !self.is_open_level(level) {
            return Err(LevelWriteError::Stale);
        }
        Ok(state)
    }
    fn level_collect_block_drops(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        _tool: Option<&ItemStack>,
        _breaker: Option<EntityRef>,
        _ignore_do_tile_drops: bool,
    ) -> Result<Option<(Vec<ItemStack>, u32)>, StackWriteError> {
        if !self.is_open_level(level) || !self.block_states_at.contains_key(&(level, pos)) {
            return Ok(None);
        }
        let drops = self
            .block_drops
            .get(&(level, pos))
            .cloned()
            .unwrap_or_default();
        Ok(Some(drops))
    }
    fn level_destroy_block(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        drop: bool,
        _tool: Option<&ItemStack>,
        _breaker: Option<EntityRef>,
        collect: bool,
    ) -> Result<Option<Vec<ItemStack>>, StackWriteError> {
        if !self.is_open_level(level) {
            return Ok(None);
        }
        let Some(state) = self.block_states_at.get(&(level, pos)).copied() else {
            return Ok(None);
        };
        let (drops, xp) = if drop {
            self.block_drops
                .get(&(level, pos))
                .cloned()
                .unwrap_or_default()
        } else {
            (Vec::new(), 0)
        };
        let _ = self.level_remove_block(level, pos, false);
        let center = [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]) + 0.5,
            f64::from(pos[2]) + 0.5,
        ];
        if xp > 0 {
            self.awarded_experience.push((level, center, xp));
        }
        self.break_effects.push((level, pos, state));
        self.game_events
            .push((level, "minecraft:block_destroy".to_owned(), center));
        if collect {
            Ok(Some(drops))
        } else {
            for stack in drops {
                self.spawned_items
                    .push((level, center, [0.0, 0.2, 0.0], stack, 10));
            }
            Ok(Some(Vec::new()))
        }
    }
}

/// Resolves block keys on the game thread without republishing Part dispatch tables.
pub fn resolve_block_keys(ids: &[&str]) {
    use mod_api::__private::{mark_game_thread, resolve_block_keys as resolve};
    use sunrise_mod_runtime::block_definitions::BlockDefinition;

    mark_game_thread();
    resolve(ids.iter().copied(), |_| {
        BlockDefinition::new(&[&Default::default()], 0).map_err(|error| format!("{error:?}"))
    })
    .expect("resolve fixture block keys");
}

/// Complete a fixture's block registry and publish its block-keyed Part dispatch tables.
/// Each listed block has a single default state. Tests script property reads separately.
/// `items` names the item ids the fixture's Parts are the items of; a Part whose item is not
/// named there is unknown to the published tables.
pub fn resolve_block_parts(ids: &[&str], items: &[&str]) {
    use mod_api::__private::{KnownIds, mark_game_thread, resolve_block_keys, resolve_parts};
    use sunrise_mod_runtime::block_definitions::BlockDefinition;

    mark_game_thread();
    resolve_block_keys(ids.iter().copied(), |_| {
        BlockDefinition::new(&[&Default::default()], 0).map_err(|error| format!("{error:?}"))
    })
    .expect("resolve fixture block keys");
    resolve_parts(
        &HashMap::new(),
        &HashMap::new(),
        KnownIds {
            block: &|id| ids.contains(&id),
            item: &|id| items.contains(&id),
        },
    )
    .expect("publish fixture block Parts");
}

/// Complete the fixture's entity-type registry, marking each listed id as living so
/// [`mod_api::LIVING_ENTITY_FAMILY`] capability providers (such as `RADIATION_ENTITY`) dispatch
/// in tests. `FakeHost::resolve_entity_types` passes `|_| None` for `is_living`.
pub fn resolve_living_entity_types(living_ids: &[&str]) {
    // Registry completion keeps the first occurrence, so listed vanilla types retain their slots.
    let ids = mod_api::__private::entity_types::VANILLA_NAMES
        .iter()
        .copied()
        .chain(living_ids.iter().copied());
    mod_api::__private::resolve_entity_types(ids, |id| Some(living_ids.contains(&id)))
        .expect("resolve fixture living entity types");
}

/// Variant of [`resolve_block_parts`] for tests that install the full `Mekanism` mod: accepts
/// every block and item id the mod registered while resolving block keys for `ids`.
pub fn resolve_all_block_parts(ids: &[&str]) {
    use mod_api::__private::{KnownIds, mark_game_thread, resolve_block_keys, resolve_parts};
    use sunrise_mod_runtime::block_definitions::BlockDefinition;

    mark_game_thread();
    resolve_block_keys(ids.iter().copied(), |_| {
        BlockDefinition::new(&[&Default::default()], 0).map_err(|error| format!("{error:?}"))
    })
    .expect("resolve fixture block keys");
    resolve_parts(
        &HashMap::new(),
        &HashMap::new(),
        KnownIds {
            block: &|_| true,
            item: &|_| true,
        },
    )
    .expect("publish full mod Parts");
}

impl TestHost {
    /// Set the level clock observed by subsequent ticks and transfers.
    pub fn set_level_game_time(&mut self, level: LevelRef, ticks: i64) {
        self.level_game_times.insert(level, ticks);
    }

    /// Empty world fluid state (`FluidState::is_empty() == true`) for air/non-fluid cells.
    pub fn empty_fluid_state(fluid: FluidKey) -> FluidState {
        mod_api::__private::fluid_state(fluid, 0, false, false)
    }

    /// Standard overworld dimension type for sunlight and wind fixtures.
    pub fn overworld_dimension_type() -> LevelDimensionType<'static> {
        LevelDimensionType {
            id: "minecraft:overworld",
            min_y: -64,
            height: 384,
            logical_height: 384,
            has_skylight: true,
            has_ceiling: false,
            has_fixed_time: false,
            has_ender_dragon_fight: false,
            coordinate_scale: 1.0,
            ambient_light: 0.0,
            infiniburn: "#minecraft:infiniburn_overworld",
            monster_spawn_light_level: Some((0, 7)),
            monster_spawn_block_light_limit: 0,
            skybox: "overworld",
            cardinal_light: "default",
            water_evaporates: false,
            fast_lava: false,
            respawn_anchor_works: false,
            nether_portal_spawns_piglin: false,
            piglins_zombify: true,
            snow_golem_melts: false,
            can_start_raid: true,
            sky_light_level: 15.0,
            timelines: &[],
            default_clock: Some("minecraft:overworld"),
            bed_can_sleep: "when_dark",
            bed_can_set_spawn: "always",
            bed_destroy_on_use: false,
            bed_destroy_on_leave: false,
            straw_bed_can_sleep: "when_dark",
            straw_bed_can_set_spawn: "always",
            straw_bed_destroy_on_use: false,
            straw_bed_destroy_on_leave: false,
        }
    }
}

impl LevelTimeBackend for TestHost {
    fn level_game_time(&self, level: LevelRef) -> Option<i64> {
        self.level_game_times.get(&level).copied()
    }
    fn level_day_time(&self, level: LevelRef) -> Option<i64> {
        self.level_day_times.get(&level).copied()
    }
    fn level_clock_time(&self, level: LevelRef) -> Option<i64> {
        self.level_clock_times.get(&level).copied()
    }
    fn level_clock_marker_time(&self, level: LevelRef, marker: &Identifier) -> Option<i64> {
        self.clock_markers
            .get(&(level, marker.as_str().to_owned()))
            .copied()
    }
}

impl LevelTimeBackendMut for TestHost {
    fn level_set_clock_time(&mut self, level: LevelRef, time: i64) -> bool {
        if !self.is_open_level(level) || time < 0 {
            return false;
        }
        self.level_clock_times.insert(level, time);
        true
    }
}

impl LevelWeatherBackendMut for TestHost {
    fn level_set_weather(
        &mut self,
        level: LevelRef,
        _clear_ticks: i32,
        _weather_ticks: i32,
        raining: bool,
        thundering: bool,
    ) -> bool {
        if !self.is_open_level(level) {
            return false;
        }
        let rain = if raining { 1.0 } else { 0.0 };
        let thunder = if thundering { 1.0 } else { 0.0 };
        self.level_weather.insert(level, (rain, thunder));
        true
    }
}

impl LevelRulesBackendMut for TestHost {
    fn level_set_game_rule(&mut self, level: LevelRef, rule: &str, value: GameRuleValue) -> bool {
        <FakeHost as LevelRulesBackendMut>::level_set_game_rule(&mut self.fake, level, rule, value)
    }
}

impl LevelWorldgenBackend for TestHost {
    fn level_biome_at(&self, level: LevelRef, pos: [i32; 3]) -> Option<String> {
        Some(self.biome_samples.get(&(level, pos))?.0.clone())
    }
    fn level_biome_properties(&self, level: LevelRef, biome: &str) -> Option<BiomeProperties> {
        self.biome_properties
            .get(&(level, biome.to_owned()))
            .copied()
    }
    fn level_biome_temperature_at(&self, level: LevelRef, pos: [i32; 3]) -> Option<f32> {
        Some(self.biome_samples.get(&(level, pos))?.1)
    }
    fn level_biome_precipitation_at(
        &self,
        level: LevelRef,
        pos: [i32; 3],
    ) -> Option<Precipitation> {
        Some(self.biome_samples.get(&(level, pos))?.2)
    }
    fn level_seed(&self, level: LevelRef) -> Option<i64> {
        if self.is_client_side() || !self.is_open_level(level) {
            return None;
        }
        self.level_seeds.get(&level).copied()
    }
}

impl LevelWorldgenBackendMut for TestHost {
    fn level_place_placed_feature(
        &mut self,
        level: LevelRef,
        placed_feature: &str,
        pos: [i32; 3],
        placement: PlacedFeaturePlacement<'_>,
    ) -> Result<bool, PlaceFeatureRefusal> {
        if self.is_client_side() {
            return Err(PlaceFeatureRefusal::Client);
        }
        if !self.is_open_level(level) {
            return Err(PlaceFeatureRefusal::Stale);
        }
        if !self.level_is_loaded(level, pos) {
            return Err(PlaceFeatureRefusal::NotLoaded);
        }
        let outcome = self
            .placed_feature_results
            .get(&(level, placed_feature.to_owned()))
            .cloned()
            .ok_or(PlaceFeatureRefusal::UnknownFeature)?;
        if let Ok(placed) = outcome {
            self.placed_features.push((
                level,
                placed_feature.to_owned(),
                pos,
                placement.top_feature.map(str::to_owned),
            ));
            Ok(placed)
        } else {
            outcome
        }
    }
}

/// The datapack registries a test publishes with `datapacks`. A level and registry with no map
/// is unknown; a map without the entry is a missing entry. Replacing the map is a reload.
impl LevelDatapacksBackend for TestHost {
    fn level_visit_datapack_entries(
        &self,
        level: LevelRef,
        registry: &str,
        visit: &mut dyn FnMut(&str) -> core::ops::ControlFlow<()>,
    ) -> Result<core::ops::ControlFlow<()>, DatapackReadError> {
        let entries = self
            .datapacks
            .get(&(level, registry.to_owned()))
            .ok_or(DatapackReadError::UnknownRegistry)?;
        for id in entries.keys() {
            if visit(id).is_break() {
                return Ok(core::ops::ControlFlow::Break(()));
            }
        }
        Ok(core::ops::ControlFlow::Continue(()))
    }
    fn level_datapack_read(
        &self,
        level: LevelRef,
        registry: &str,
        entry: &str,
        visit: &mut dyn FnMut(&DatapackEntry),
    ) -> Result<(), DatapackReadError> {
        let entries = self
            .datapacks
            .get(&(level, registry.to_owned()))
            .ok_or(DatapackReadError::UnknownRegistry)?;
        visit(entries.get(entry).ok_or(DatapackReadError::MissingEntry)?);
        Ok(())
    }
    fn level_recipe_for(
        &self,
        level: LevelRef,
        recipe_type: &Identifier,
        inputs: &RecipeInput,
    ) -> Result<Option<RecipeMatch>, RecipeLookupError> {
        let type_id = recipe_type.as_str();
        if !self.is_open_level(level) {
            return Err(RecipeLookupError::UnavailableLevel);
        }
        let supported = type_id == "minecraft:smelting"
            || type_id == "minecraft:crafting"
            || self
                .sim
                .single_recipes
                .keys()
                .any(|(kind, _)| kind == type_id)
            || self.recipe_matches.keys().any(|(kind, _)| kind == type_id)
            || self
                .crafting_recipes
                .keys()
                .any(|(kind, _, _, _)| kind == type_id);
        if !supported {
            return Err(RecipeLookupError::NotMatchable);
        }
        match inputs {
            RecipeInput::Single(stack) => Ok(self
                .recipe_matches
                .get(&(type_id.to_owned(), stack.item()))
                .or_else(|| {
                    self.sim
                        .single_recipes
                        .get(&(type_id.to_owned(), stack.item()))
                })
                .cloned()),
            RecipeInput::Crafting {
                width,
                height,
                slots,
            } => {
                let keys: Vec<Option<ItemKey>> = slots
                    .iter()
                    .map(|slot| slot.as_ref().map(ItemStack::item))
                    .collect();
                Ok(self
                    .crafting_recipes
                    .get(&(type_id.to_owned(), *width, *height, keys))
                    .cloned())
            }
            _ => Err(RecipeLookupError::InvalidInput),
        }
    }
}
