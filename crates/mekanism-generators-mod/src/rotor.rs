// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Turbine rotor block-entity state, client visualization state, blade interactions, and the
//! mod-level turbine valve/vent capability & production tick bridge.
//!
//! | Upstream | Here |
//! |---|---|
//! | `TileEntityTurbineRotor` (`:40-220`) | [`RotorState`], [`RotorPart`], [`CLIENT_VISUALS`] |
//! | `BlockTurbineRotor` (`:33-72`) | [`RotorInteractions`] |
//! | `TileEntityTurbineValve` (`:23-63`) | [`attach_turbine_capabilities`] (`CHEMICALS`, `ENERGY`) |
//! | `TileEntityTurbineVent` (`:22-52`) | [`attach_turbine_capabilities`] (`FLUIDS`) |
//! | `TileEntityTurbineCasing` / `TurbineMultiblockData.tick` (`:146-202`) | [`turbine_tick`], [`turbine_removed`] |

use mekanism_api::chemical::CHEMICALS;
use mekanism_api::serialization_constants::{BLADES, POSITION};
use mekanism_generators::ids;
use mekanism_generators_turbine::TURBINE;
use mekanism_generators_turbine::io::{
    TurbineTickOutcome, TurbineValveChemicalHandler, TurbineValveEnergyHandler,
    TurbineVentFluidHandler, clear_all_outputs, invalidate_turbine_outputs, tick_formed_turbine,
};
use mekanism_generators_turbine::tiles::{
    DEFAULT_BLADES, DEFAULT_POSITION, RotorColumn, RotorVisualizationState, add_blade, radius_for,
    remove_blade, update_rotors,
};
use mekanism_generators_turbine::turbine::{RotorBlades, TurbineMultiblockData};
use mekanism_multiblock::MultiblockData;
use mekanism_multiblock::data::SharedData;
use mekanism_multiblock::world::{StructureWorld, from_array, to_array};
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockEntityPartState, BlockEntityRef, BlockKey, BlockPos,
    Compound, ENERGY, FLUIDS, Hand, Host, HostSide, HostTransaction, InteractionResult, ItemKey,
    ItemStack, LevelHost, LevelRef, LevelWriteHost, NeighbourUpdate, Registrar, ServerHost, Tag,
    TagKey, UseItemOnEvent, UseWithoutItemEvent,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, RwLock};

// ============================================================================================
// Authoritative server-side rotor state (`TileEntityTurbineRotor.java:24-30,183-196`)
// ============================================================================================

/// Authoritative server-side rotor state persisted per rotor block entity.
///
/// Client render angles live separately in [`CLIENT_VISUALS`] (`RotorVisualizationState`) so the
/// installed blade count is completely independent of render state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RotorState {
    blades: i32,
    position: i32,
}

impl Default for RotorState {
    fn default() -> Self {
        Self {
            blades: DEFAULT_BLADES,
            position: DEFAULT_POSITION,
        }
    }
}

impl RotorState {
    /// Creates a rotor state with explicit blade count and column index.
    pub const fn new(blades: i32, position: i32) -> Self {
        Self { blades, position }
    }

    /// Number of blades housed on this rotor (`getHousedBlades`).
    pub const fn blades(self) -> i32 {
        self.blades
    }

    /// Column index relative to the bottom rotor (`getPosition`), or `-1` before scanning.
    pub const fn position(self) -> i32 {
        self.position
    }

    /// Blade sweep radius derived from `position` (`getRadius`: `position < 0 ? -1 : 1 + position / 4`).
    pub const fn radius(self) -> i32 {
        radius_for(self.position)
    }

    fn load(tag: &Compound) -> Self {
        let int = |key: &str, fallback| match tag.get(&key.into()) {
            Some(Tag::Int(value)) => *value,
            _ => fallback,
        };
        Self {
            blades: int(BLADES, DEFAULT_BLADES),
            position: int(POSITION, DEFAULT_POSITION),
        }
    }

    fn save(self, tag: &mut Compound) {
        tag.insert(BLADES.into(), Tag::Int(self.blades));
        tag.insert(POSITION.into(), Tag::Int(self.position));
    }
}

// ============================================================================================
// Client-side rotor visualization state (independent of authoritative server `RotorState`)
// ============================================================================================

static CLIENT_VISUALS: LazyLock<Mutex<HashMap<BlockEntityRef, RotorVisualizationState>>> =
    LazyLock::new(Mutex::default);

/// Returns the client-side visualization state recorded for `entity`, if synchronized.
pub fn client_visualization(entity: BlockEntityRef) -> Option<RotorVisualizationState> {
    CLIENT_VISUALS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&entity)
        .copied()
}

/// Applies a synchronized update tag into `entity`'s client-side visualization state
/// (`TileEntityTurbineRotor.handleUpdateTag`, `:206-219`).
pub fn sync_client_visualization(
    entity: BlockEntityRef,
    tag: &Compound,
) -> RotorVisualizationState {
    let mut visuals = CLIENT_VISUALS.lock().unwrap_or_else(|e| e.into_inner());
    let entry = visuals.entry(entity).or_default();
    entry.apply_update_tag(tag);
    *entry
}

/// Advances client-side blade spin angles for `entity` (`RenderIndustrialTurbine.java:55-62`).
///
/// Only mutates client visualization state; never touches authoritative server [`RotorState`].
pub fn advance_client_visualization(
    entity: BlockEntityRef,
    client_flow_ratio: f32,
) -> Option<RotorVisualizationState> {
    let mut visuals = CLIENT_VISUALS.lock().unwrap_or_else(|e| e.into_inner());
    let entry = visuals.get_mut(&entity)?;
    entry.advance_rotation(client_flow_ratio);
    Some(*entry)
}

/// Resets transient spin angles on `entity`'s client visualization state without changing blades.
pub fn reset_client_visualization(entity: BlockEntityRef) {
    if let Some(entry) = CLIENT_VISUALS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(&entity)
    {
        entry.reset_rotation();
    }
}

/// Removes any client-side visualization entry for `entity` (block removed / chunk unloaded).
pub fn drop_client_visualization(entity: BlockEntityRef) {
    CLIENT_VISUALS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&entity);
}

// ============================================================================================
// Rotor Part & validation seam (`InstalledRotors`)
// ============================================================================================

#[derive(Clone, Debug)]
pub struct RotorPart {
    key: AttachmentKey<RotorState>,
    block: BlockKey,
    blade: ItemKey,
    structure_tag: TagKey<ItemKey>,
}

static PART: RwLock<Option<RotorPart>> = RwLock::new(None);

#[cfg(test)]
thread_local! {
    /// Per-thread `RotorPart` for parallel unit tests, where each thread runs its own
    /// `install_parts_fixture` generation and `AttachmentKey`s are thread-local to that generation.
    static THREAD_PART: std::cell::RefCell<Option<RotorPart>> = const { std::cell::RefCell::new(None) };
}

fn store_active_part(part: RotorPart) {
    #[cfg(test)]
    THREAD_PART.with(|slot| *slot.borrow_mut() = Some(part.clone()));
    *PART.write().unwrap_or_else(|e| e.into_inner()) = Some(part);
}

fn active_part() -> Option<RotorPart> {
    #[cfg(test)]
    if let Some(part) = THREAD_PART.with(|slot| slot.borrow().clone()) {
        return Some(part);
    }
    PART.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `GeneratorsBuilders.java:40`: initializes each freshly placed rotor with two blades and rescans
/// its column so stacked built rotors receive their `0, 1, ...` indices.
pub(crate) fn initialize_built_rotor(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
) -> Result<(), Box<mod_api::Text>> {
    let failed = || Box::new(mod_api::Text::translate("command.failed", Vec::new()));
    let part = active_part().ok_or_else(failed)?;
    let rotor = host.block_entity(level, pos).ok_or_else(failed)?;
    let state = part
        .edit_state(host, rotor, |_, _, state| {
            state.blades = mekanism_generators::builders::BUILT_ROTOR_BLADES;
            *state
        })
        .map_err(|err| {
            log::error!("Unable to initialize turbine rotor at {pos:?}: {err:?}");
            failed()
        })?;
    sync_rotor_nbt(host, level, from_array(pos), rotor, state, true).map_err(|err| {
        log::error!("Unable to synchronize built rotor at {pos:?}: {err}");
        failed()
    })?;
    let mut column = Column {
        host,
        level,
        part: &part,
        failed: None,
    };
    update_rotors(&mut column, from_array(pos));
    if let Some(err) = column.failed {
        log::error!("Unable to scan built rotor column at {pos:?}: {err}");
        return Err(failed());
    }
    Ok(())
}

fn sync_rotor_nbt(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    state: RotorState,
    send_packet: bool,
) -> Result<(), String> {
    let mut tag = Compound::new();
    state.save(&mut tag);
    // Merge returns whether any NBT field changed; unchanged merges still leave the tag up to date.
    let _changed = entity
        .merge_data(host, tag)
        .map_err(|e| format!("merge rotor data: {e:?}"))?;
    // set_changed returns whether the chunk transitioned from clean to dirty.
    let _dirty = entity
        .set_changed(host)
        .map_err(|e| format!("mark rotor dirty: {e:?}"))?;
    if send_packet {
        // send_block_updated returns whether the chunk at `pos` is currently loaded.
        let _loaded = level.send_block_updated(host, to_array(pos));
    }
    Ok(())
}

impl RotorPart {
    /// Registers the attachment and keys shared by rotor interactions and the block entity.
    pub fn register(r: &mut dyn Registrar) -> Result<Self, String> {
        let key = r.register_attachment_type(AttachmentDescriptor::new(
            "mekanismgenerators:turbine_rotor",
            RotorState::default,
        ))?;
        let block = r.block_key(&ids::block_id(
            mekanism_generators_turbine::blocks::TurbineBlock::Rotor
                .id()
                .1,
        ));
        let blade = r.item_key(&ids::item_id(ids::TURBINE_BLADE_ITEM));
        let structure_tag = r
            .tag_key("mekanismgenerators:structures/turbine")
            .typed::<ItemKey>();
        let part = Self {
            key,
            block,
            blade,
            structure_tag,
        };
        store_active_part(part.clone());
        Ok(part)
    }

    fn read_entity(&self, host: &dyn Host, entity: BlockEntityRef) -> Result<RotorState, String> {
        match mod_api::read_state(host, entity, &self.key, |s| s.copied()) {
            Ok(Some(state)) => Ok(state),
            Ok(None) => Ok(RotorState::default()),
            Err(error) => Err(format!("reading turbine rotor attachment: {error:?}")),
        }
    }

    /// Reads the rotor state at `(level, pos)` only if the block there is a `turbine_rotor` with a
    /// live block entity. A freshly placed rotor whose attachment has not yet been written answers
    /// `Some(RotorState::default())` (`blades = 0, position = -1`).
    fn read_at(&self, host: &dyn Host, level: LevelRef, pos: BlockPos) -> Option<RotorState> {
        let at = to_array(pos);
        let state = level.block_state(host, at)?;
        if state.block() != self.block {
            return None;
        }
        let entity = host.block_entity(level, at)?;
        match self.read_entity(host, entity) {
            Ok(rotor) => Some(rotor),
            Err(error) => {
                log::error!("{error}");
                None
            }
        }
    }
}

pub(super) struct InstalledRotors;

impl RotorBlades for InstalledRotors {
    fn housed_blades(&self, world: &dyn StructureWorld, pos: BlockPos) -> Option<i32> {
        let part = active_part()?;
        let block_state = world.block_state(pos)?;
        if block_state.block() != part.block {
            return None;
        }
        let entity = world.block_entity(pos)?;
        match part.read_entity(world.host(), entity) {
            Ok(state) => Some(state.blades),
            Err(error) => {
                log::error!("{error}");
                None
            }
        }
    }
}

impl BlockEntityPartState for RotorPart {
    type Data = RotorState;
    fn state_key(&self) -> &AttachmentKey<RotorState> {
        &self.key
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for RotorPart {
    fn block_entity_on_load(&self, event: &mut mod_api::BlockEntityOnLoadEvent<'_>) {
        match &mut event.subject {
            mod_api::BlockEntitySideScope::Server(scope) => {
                if let Some((entity, saved)) =
                    scope.with_view(|v| (v.handle(), RotorState::load(v.nbt())))
                    && let Err(e) =
                        self.edit_state(scope.host(), entity, |_, _, state| *state = saved)
                {
                    log::warn!("{} rotor load: {e:?}", crate::LOG_TAG);
                }
            }
            mod_api::BlockEntitySideScope::Client(scope) => {
                scope.with_view(|v| {
                    sync_client_visualization(v.handle(), v.nbt());
                });
            }
        }
    }

    fn block_entity_save_additional(
        &self,
        host: &dyn LevelHost,
        event: &mut mod_api::BlockEntitySaveAdditionalEvent<'_>,
    ) {
        let Some(entity) = host.block_entity(event.pos) else {
            return;
        };
        match self.state_existing_in(host, entity, |s| s.copied()) {
            Ok(Some(state)) => state.save(event.tag),
            Ok(None) => RotorState::default().save(event.tag),
            Err(error) => {
                log::error!(
                    "{} saving rotor state at {:?}: {error:?}",
                    crate::LOG_TAG,
                    event.pos
                );
            }
        }
    }

    /// `TileEntityTurbineRotor.writeReducedUpdatedTag` (`:199-203`).
    fn block_entity_update_tag(
        &self,
        _host: &dyn mod_api::Host,
        event: &mut mod_api::BlockEntityUpdateTagEvent<'_>,
    ) -> Option<Compound> {
        let state = RotorState::load(event.entity.nbt());
        let mut tag = Compound::new();
        RotorVisualizationState::write_update_tag(state.blades, state.position, &mut tag);
        Some(tag)
    }

    /// `TileEntityTurbineRotor.handleUpdateTag` (`:206-219`): updates client visualization state
    /// without touching server blade state.
    fn block_entity_data_received(&self, event: &mut mod_api::BlockEntityDataReceivedEvent<'_>) {
        event.subject.with_view(|view| {
            sync_client_visualization(view.handle(), view.nbt());
        });
    }

    /// `RenderTurbineRotor.getRenderBoundingBox` (`:89-97`).
    fn block_entity_render_bounding_box(
        &self,
        _host: &dyn mod_api::ClientHost,
        event: &mut mod_api::BlockEntityRenderBoundingBoxEvent<'_>,
    ) {
        let visual = RotorVisualizationState::from_update_tag(event.entity.nbt());
        *event.bounds = visual.render_bounding_box();
    }

    /// `TileEntityTurbineRotor.preRemoveSideEffects` (`:173-181`): drop every installed blade.
    fn pre_remove_side_effects(
        &self,
        host: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::PreRemoveSideEffectsEvent<'_>,
    ) {
        let pos = to_array(event.pos);
        let blades = if let Some(entity) = host.block_entity(pos) {
            match self.state_existing_in(host, entity, |s| s.copied()) {
                Ok(Some(state)) => state.blades,
                Ok(None) => RotorState::load(event.entity.nbt()).blades,
                Err(error) => {
                    log::error!(
                        "{} reading rotor blades during removal at {pos:?}: {error:?}",
                        crate::LOG_TAG
                    );
                    RotorState::load(event.entity.nbt()).blades
                }
            }
        } else {
            RotorState::load(event.entity.nbt()).blades
        };
        if blades > 0
            && let Some(stack) = ItemStack::new(self.blade, blades as u32)
            && let Err(error) = event.effects.spawn_item(
                stack,
                [
                    f64::from(pos[0]) + 0.5,
                    f64::from(pos[1]) + 0.5,
                    f64::from(pos[2]) + 0.5,
                ],
                None,
            )
        {
            log::error!(
                "{} spawning {blades} dropped turbine blades at {pos:?}: {error:?}",
                crate::LOG_TAG
            );
        }
    }

    fn set_removed(
        &self,
        _host: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::SetRemovedEvent,
    ) {
        drop_client_visualization(event.block_entity);
    }

    fn on_chunk_unloaded(&self, host: HostSide<'_>, event: &mut mod_api::OnChunkUnloadedEvent<'_>) {
        if matches!(host, HostSide::Client(_)) {
            drop_client_visualization(event.block_entity);
            mekanism_generators_client::render::dispatch::with_registry(|registry| {
                registry.remove_tile(event.block_entity.level(), event.pos);
            });
        }
    }
}

// ============================================================================================
// ServerHost & LevelWriteHost `RotorColumn` adapters
// ============================================================================================

struct Column<'a> {
    host: &'a mut dyn ServerHost,
    level: LevelRef,
    part: &'a RotorPart,
    failed: Option<String>,
}

impl Column<'_> {
    fn state(&self, pos: BlockPos) -> Option<RotorState> {
        self.part.read_at(self.host, self.level, pos)
    }

    fn update_rotor(
        &mut self,
        pos: BlockPos,
        send_if: impl FnOnce(RotorState, RotorState) -> bool,
        change: impl FnOnce(&mut RotorState),
    ) -> Option<(RotorState, RotorState)> {
        let Some(entity) = self.host.block_entity(self.level, to_array(pos)) else {
            self.failed = Some(format!("missing rotor block entity at {pos:?}"));
            return None;
        };
        let edited = self.part.edit_state(self.host, entity, |_, _, state| {
            let before = *state;
            change(state);
            (before, *state)
        });
        let (before, after) = match edited {
            Ok(pair) => pair,
            Err(error) => {
                self.failed = Some(format!("edit rotor state at {pos:?}: {error:?}"));
                return None;
            }
        };
        let send_packet = send_if(before, after);
        if let Err(error) = sync_rotor_nbt(self.host, self.level, pos, entity, after, send_packet) {
            self.failed = Some(error);
            return None;
        }
        Some((before, after))
    }
}

impl RotorColumn for Column<'_> {
    fn blades(&self, pos: BlockPos) -> Option<i32> {
        Some(self.state(pos)?.blades)
    }

    fn position(&self, pos: BlockPos) -> Option<i32> {
        Some(self.state(pos)?.position)
    }

    fn set_blades(&mut self, pos: BlockPos, blades: i32, delta: i32) {
        if self
            .update_rotor(pos, |_, _| true, |state| state.blades = blades)
            .is_some()
            && delta != 0
            && let Some(shared) = formed_turbine_containing_rotor(self.level, pos)
        {
            // `TileEntityTurbineRotor.java:100-104,125-129`: update a running turbine's blade count.
            let mut guard = shared.lock().expect("turbine multiblock lock");
            if let Some(turbine) = guard.as_any_mut().downcast_mut::<TurbineMultiblockData>()
                && turbine.base().is_formed()
            {
                let next = (turbine.blades() + delta).max(0);
                turbine.set_blades(next);
            }
        }
    }

    fn set_position(&mut self, pos: BlockPos, position: i32) {
        // `TileEntityTurbineRotor.scanRotors` (`:68-73`): only push an update packet when blades > 0.
        self.update_rotor(
            pos,
            |before, after| before.position != after.position && after.blades > 0,
            |state| state.position = position,
        );
    }
}

/// `LevelWriteHost` column adapter used from `BlockPart::neighbor_changed`
/// (`TileEntityTurbineRotor.java:40-46`).
struct NeighborColumn<'a> {
    level: &'a mut dyn LevelWriteHost,
    part: &'a RotorPart,
}

impl NeighborColumn<'_> {
    fn state(&self, pos: BlockPos) -> Option<RotorState> {
        let at = to_array(pos);
        let block_state = self.level.block_state(at)?;
        if block_state.block() != self.part.block {
            return None;
        }
        let entity = self.level.block_entity(at)?;
        match self
            .part
            .state_existing_in(self.level, entity, |s| s.copied())
        {
            Ok(Some(state)) => Some(state),
            Ok(None) => Some(RotorState::default()),
            Err(error) => {
                log::error!("reading rotor state in neighbor_changed at {pos:?}: {error:?}");
                None
            }
        }
    }
}

impl RotorColumn for NeighborColumn<'_> {
    fn blades(&self, pos: BlockPos) -> Option<i32> {
        Some(self.state(pos)?.blades)
    }

    fn position(&self, pos: BlockPos) -> Option<i32> {
        Some(self.state(pos)?.position)
    }

    fn set_blades(&mut self, pos: BlockPos, blades: i32, _delta: i32) {
        if let Some(entity) = self.level.block_entity(to_array(pos))
            && let Err(error) = self
                .part
                .edit_state_in(self.level, entity, |state| state.blades = blades)
        {
            log::error!("updating rotor blades in neighbor_changed at {pos:?}: {error:?}");
        }
    }

    fn set_position(&mut self, pos: BlockPos, position: i32) {
        if let Some(entity) = self.level.block_entity(to_array(pos))
            && let Err(error) = self
                .part
                .edit_state_in(self.level, entity, |state| state.position = position)
        {
            log::error!("updating rotor position in neighbor_changed at {pos:?}: {error:?}");
        }
    }
}

// ============================================================================================
// Block interactions (`BlockTurbineRotor.java:33-72`, `TileEntityTurbineRotor.java:40-46`)
// ============================================================================================

#[mod_api::sunrise_part]
impl mod_api::BlockPart for RotorPart {}

pub(crate) struct RotorInteractions(pub(crate) RotorPart);

#[mod_api::sunrise_part]
impl mod_api::BlockPart for RotorInteractions {
    fn use_item_on(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let stack = click.stack?;
        let read: &dyn Host = match &host {
            HostSide::Client(h) => &**h,
            HostSide::Server(h) => &**h,
        };
        if stack.item() != self.0.blade {
            // `BlockTurbineRotor.java:49-52`: allow placing turbine structure blocks onto the
            // top or bottom of the shaft without falling through to `useWithoutItem`.
            if click.hit.face[1] != 0
                && read.tags().is_in_tag(stack.item(), self.0.structure_tag) == Some(true)
            {
                return Some(InteractionResult::Pass);
            }
            return None;
        }
        if click.sneaking {
            return (stack.count() < read.max_stack_size(self.0.blade)?)
                .then_some(InteractionResult::TryWithEmptyHand);
        }
        let player = read.player(click.player)?;
        let level = player.level(read)?;
        if read.block_entity(level, click.pos).is_none() {
            return Some(InteractionResult::Pass);
        }
        if let HostSide::Server(host) = host {
            let result = host.transaction(|host, _| -> Result<bool, String> {
                let mut column = Column {
                    host,
                    level,
                    part: &self.0,
                    failed: None,
                };
                let installed = add_blade(&mut column, from_array(click.pos), true);
                if let Some(error) = column.failed {
                    return Err(error);
                }
                if installed
                    && !player
                        .is_creative(host)
                        .ok_or("missing creative mode state")?
                {
                    let slot = match click.hand {
                        Hand::Main => player
                            .selected_slot(host)
                            .ok_or("missing player selected slot")?
                            as u32,
                        Hand::Off => 40,
                    };
                    player
                        .set_inventory_slot(host, slot, stack.clone().shrink(1))
                        .map_err(|e| format!("consume turbine blade: {e:?}"))?;
                }
                Ok(installed)
            });
            match result {
                Ok(true) => {
                    // `award_stat` returns whether the player was online and received the stat.
                    let _awarded = player.award_stat(
                        host,
                        mod_api::StatType::Used,
                        "mekanismgenerators:turbine_blade",
                        1,
                    );
                }
                Ok(false) => {}
                Err(error) => {
                    log::error!(
                        "{} adding turbine blade at {:?}: {error:?}",
                        crate::LOG_TAG,
                        click.pos
                    );
                }
            }
        }
        Some(InteractionResult::Success)
    }

    fn use_without_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let HostSide::Server(host) = host else {
            let HostSide::Client(client) = host else {
                return None;
            };
            let player = client.player(click.player)?;
            let level = player.level(client)?;
            let entity = client.block_entity(level, click.pos)?;
            let blades = client_visualization(entity)
                .map(|v| v.blades)
                .or_else(|| {
                    self.0
                        .read_at(client, level, from_array(click.pos))
                        .map(|s| s.blades)
                })
                .unwrap_or(DEFAULT_BLADES);
            return (blades > 0).then_some(InteractionResult::Success);
        };
        let player = host.player(click.player)?;
        let level = player.level(host)?;
        let entity = player.body(host)?.entity();
        let pos = from_array(click.pos);
        let removed = host.transaction(|host, _| -> Result<bool, String> {
            let mut column = Column {
                host,
                level,
                part: &self.0,
                failed: None,
            };
            if column.blades(pos).unwrap_or(DEFAULT_BLADES) <= 0 {
                return Ok(false);
            }
            if !remove_blade(&mut column, pos) {
                return Ok(false);
            }
            if let Some(error) = column.failed {
                return Err(error);
            }
            match player.give_stack(host, ItemStack::of(self.0.blade)) {
                Ok(None) => Ok(true),
                Ok(Some(remainder)) => {
                    // `BlockTurbineRotor.java:63-65`: drop the blade if player inventory is full.
                    let drop_at = entity
                        .position(host)
                        .unwrap_or_else(|| click.pos.map(|v| f64::from(v) + 0.5));
                    level
                        .spawn_item(host, drop_at[0], drop_at[1], drop_at[2], remainder, 0)
                        .map_err(|e| format!("drop removed turbine blade: {e:?}"))?
                        .ok_or_else(|| "spawning removed turbine blade refused".to_owned())?;
                    Ok(true)
                }
                Err(error) => Err(format!("give removed turbine blade: {error:?}")),
            }
        });
        match removed {
            Ok(true) => {
                let context = mod_api::GameEventContext {
                    source_entity: Some(entity),
                    affected_state: None,
                };
                // `game_event` returns whether the event was accepted by a loaded level.
                let _emitted = level.game_event(
                    host,
                    "minecraft:block_change",
                    click.pos.map(|v| f64::from(v) + 0.5),
                    context,
                );
                Some(InteractionResult::Success)
            }
            Ok(false) => None,
            Err(error) => {
                log::error!(
                    "{} removing turbine blade at {:?}: {error:?}",
                    crate::LOG_TAG,
                    click.pos
                );
                None
            }
        }
    }

    fn neighbor_changed(
        &self,
        level: &mut dyn LevelWriteHost,
        event: &mut mod_api::NeighborChangedEvent,
    ) {
        let mut column = NeighborColumn {
            level,
            part: &self.0,
        };
        update_rotors(&mut column, event.pos);
    }
}

// ============================================================================================
// Turbine valve/vent capabilities and host-side production tick bridge
// ============================================================================================

type TurbinePortMap = HashMap<(LevelRef, BlockPos), (BlockEntityRef, SharedData)>;

/// Live formed turbine valves and vents indexed by `(level, pos)` so capability providers can
/// answer without a `&dyn Host` loan while still verifying live identity and formed state.
static LIVE_TURBINE_PORTS: LazyLock<Mutex<TurbinePortMap>> = LazyLock::new(Mutex::default);

/// Formed turbines whose rotor column has already been scanned after formation
/// (`TileEntityRotationalComplex.multiblockChanged`, `:19-27`).
static SCANNED_TURBINES: LazyLock<Mutex<HashSet<usize>>> = LazyLock::new(Mutex::default);

/// Records all live valves and vents of a formed turbine so capability lookups on those positions
/// resolve to `shared`. Also prunes stale/unformed entries for the same positions.
pub(crate) fn register_turbine_ports(host: &dyn Host, level: LevelRef, shared: &SharedData) {
    let (formed, valve_positions, vent_positions) = {
        let guard = shared.lock().expect("turbine multiblock lock");
        let Some(turbine) = guard.as_any().downcast_ref::<TurbineMultiblockData>() else {
            return;
        };
        turbine.sync_form();
        let formed = turbine.base().is_formed();
        let valves: Vec<BlockPos> = mekanism_multiblock::data::valves_of(turbine.base())
            .keys()
            .copied()
            .collect();
        let vents: Vec<BlockPos> = turbine.vent_data().iter().map(|v| v.location).collect();
        (formed, valves, vents)
    };
    let mut ports = LIVE_TURBINE_PORTS.lock().unwrap_or_else(|e| e.into_inner());
    if !formed {
        ports.retain(|_, (_, data)| !Arc::ptr_eq(data, shared));
        return;
    }
    for pos in valve_positions.into_iter().chain(vent_positions) {
        if let Some(entity) = host.block_entity(level, to_array(pos)) {
            ports.insert((level, pos), (entity, Arc::clone(shared)));
        }
    }
}

fn formed_turbine_containing_rotor(level: LevelRef, rotor_pos: BlockPos) -> Option<SharedData> {
    let ports = LIVE_TURBINE_PORTS.lock().unwrap_or_else(|e| e.into_inner());
    for ((entry_level, _), (_, data)) in ports.iter() {
        if *entry_level != level {
            continue;
        }
        let guard = data.lock().expect("turbine multiblock lock");
        if guard.base().is_formed() && guard.base().internal_locations.contains(&rotor_pos) {
            return Some(Arc::clone(data));
        }
    }
    None
}

fn lookup_registered_port(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
) -> Option<SharedData> {
    let ports = LIVE_TURBINE_PORTS.lock().unwrap_or_else(|e| e.into_inner());
    let (resident, data) = ports.get(&(level, pos))?;
    if *resident != entity {
        return None;
    }
    let formed = data
        .lock()
        .expect("turbine multiblock lock")
        .base()
        .is_formed();
    formed.then(|| Arc::clone(data))
}

/// Live lookup callback passed to [`TurbineValveChemicalHandler`], [`TurbineValveEnergyHandler`],
/// [`TurbineVentFluidHandler`], and [`tick_formed_turbine`].
pub(crate) fn resolve_live_turbine(
    host: &dyn Host,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    expected: &SharedData,
) -> Option<SharedData> {
    if host.block_entity(level, to_array(pos)) != Some(entity) {
        return None;
    }
    if let Some(live) = mekanism::multiblocks::formed_data(host, level, pos, TURBINE) {
        return Arc::ptr_eq(&live, expected).then_some(live);
    }
    let registered = lookup_registered_port(level, pos, entity)?;
    Arc::ptr_eq(&registered, expected).then_some(registered)
}

/// Registers `CHEMICALS` + `ENERGY` capabilities on `turbine_valve` (`TileEntityTurbineValve.java`)
/// and `FLUIDS` capability on `turbine_vent` (`TileEntityTurbineVent.java`).
pub(crate) fn attach_turbine_capabilities(registrar: &mut dyn Registrar, block_name: &'static str) {
    match block_name {
        "turbine_valve" => {
            let kind = registrar.block_entity_type_key(&ids::block_id(block_name));
            registrar.block_entity_capability(
                &CHEMICALS,
                &kind,
                |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_port(at.level, pos, entity) else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(TurbineValveChemicalHandler {
                            level: at.level,
                            pos,
                            entity,
                            data,
                            resolve_live: resolve_live_turbine,
                        })
                    });
                },
            );
            registrar.block_entity_capability(
                &ENERGY,
                &kind,
                |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_port(at.level, pos, entity) else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(TurbineValveEnergyHandler {
                            level: at.level,
                            pos,
                            entity,
                            data,
                            resolve_live: resolve_live_turbine,
                        })
                    });
                },
            );
        }
        "turbine_vent" => {
            let kind = registrar.block_entity_type_key(&ids::block_id(block_name));
            registrar.block_entity_capability(
                &FLUIDS,
                &kind,
                |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_port(at.level, pos, entity) else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(TurbineVentFluidHandler {
                            level: at.level,
                            pos,
                            entity,
                            data,
                            resolve_live: resolve_live_turbine,
                        })
                    });
                },
            );
        }
        _ => {}
    }
}

/// Scans the rotor column below `complex` once when a newly formed turbine first ticks
/// (`TileEntityRotationalComplex.multiblockChanged`, `:19-27`).
fn scan_formed_rotors_once(host: &mut dyn ServerHost, level: LevelRef, shared: &SharedData) {
    let key = Arc::as_ptr(shared) as *const () as usize;
    let first_scan = SCANNED_TURBINES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key);
    if !first_scan {
        return;
    }
    let complex = {
        let guard = shared.lock().expect("turbine multiblock lock");
        guard
            .as_any()
            .downcast_ref::<TurbineMultiblockData>()
            .and_then(|t| t.complex)
    };
    let Some(complex) = complex else {
        return;
    };
    let Some(part) = active_part() else {
        return;
    };
    let below = complex.offset(0, -1, 0);
    let mut column = Column {
        host,
        level,
        part: &part,
        failed: None,
    };
    if column.blades(below).is_some() {
        update_rotors(&mut column, below);
        if let Some(error) = column.failed {
            log::error!(
                "{} scanning formed turbine rotors below {complex:?}: {error}",
                crate::LOG_TAG
            );
        }
    }
}

/// Drives one formed turbine's production tick and side effects (called from `turbine_tick` and
/// unit tests).
pub(crate) fn drive_formed_turbine_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    shared: &SharedData,
    now: i64,
) -> TurbineTickOutcome {
    register_turbine_ports(host, level, shared);
    scan_formed_rotors_once(host, level, shared);
    let outcome = tick_formed_turbine(host, level, shared, now, resolve_live_turbine);
    if outcome.needs_packet {
        // send_block_updated returns whether the chunk is loaded.
        let _loaded = level.send_block_updated(host, to_array(pos));
        if let Err(error) = entity.set_changed(host) {
            log::error!(
                "{} mark turbine casing changed at {pos:?}: {error:?}",
                crate::LOG_TAG
            );
        }
    }
    if outcome.redstone_changed {
        for &valve_pos in &outcome.valve_positions {
            let at = to_array(valve_pos);
            if let Some(source) = level.block_state(host, at)
                && let Err(error) =
                    level.update_neighbors(host, at, source, NeighbourUpdate::OutputSignal)
            {
                log::error!(
                    "{} update turbine valve comparator at {valve_pos:?}: {error:?}",
                    crate::LOG_TAG
                );
            }
        }
    }
    outcome
}

/// Per-tick callback hooked into `ModuleCasings::with_adapter_lifecycle` for turbine casings,
/// valves, vents, and the rotational complex.
pub(crate) fn turbine_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
) {
    let Some(shared) = mekanism::multiblocks::formed_data(host, level, pos, TURBINE) else {
        retire_port(level, pos, entity);
        return;
    };
    let Some(now) = level.game_time(host) else {
        return;
    };
    let _outcome = drive_formed_turbine_tick(host, level, pos, entity, &shared, now);
}

fn retire_port(level: LevelRef, pos: BlockPos, entity: BlockEntityRef) {
    let removed = {
        let mut ports = LIVE_TURBINE_PORTS.lock().unwrap_or_else(|e| e.into_inner());
        let entry = ports
            .get(&(level, pos))
            .and_then(|(resident, data)| (*resident == entity).then(|| Arc::clone(data)));
        if entry.is_some() {
            ports.remove(&(level, pos));
        }
        entry
    };
    if let Some(data) = removed {
        let formed = data
            .lock()
            .expect("turbine multiblock lock")
            .base()
            .is_formed();
        if !formed {
            retire_turbine_data(&data);
        }
    }
}

fn retire_turbine_data(shared: &SharedData) {
    invalidate_turbine_outputs(shared);
    let key = Arc::as_ptr(shared) as *const () as usize;
    SCANNED_TURBINES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
    LIVE_TURBINE_PORTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|_, (_, data)| !Arc::ptr_eq(data, shared));
}

/// Retirement callback hooked into `ModuleCasings::with_adapter_lifecycle` for turbine tiles.
pub(crate) fn turbine_removed(entity: BlockEntityRef) {
    let mut unformed = Vec::new();
    {
        let mut ports = LIVE_TURBINE_PORTS.lock().unwrap_or_else(|e| e.into_inner());
        ports.retain(|_, (resident, data)| {
            let still_formed = data
                .lock()
                .expect("turbine multiblock lock")
                .base()
                .is_formed();
            if !still_formed {
                unformed.push(Arc::clone(data));
                return false;
            }
            *resident != entity
        });
    }
    for data in unformed {
        retire_turbine_data(&data);
    }
}

/// Clears all runtime turbine port bindings, cached outputs, and client visualizations on server
/// stop.
pub(crate) fn clear_turbine_runtime() {
    LIVE_TURBINE_PORTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    SCANNED_TURBINES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    CLIENT_VISUALS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    clear_all_outputs();
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::{ChemicalResource, ids as chem_ids};
    use mekanism_api::energy::EnergyContainer;
    use mekanism_api::resource::ResourceContainer;
    use mekanism_generators::GeneratorsConfig;
    use mekanism_generators_turbine::blocks::{TurbineBlock, TurbineBlocks};
    use mekanism_generators_turbine::turbine::TurbineKind;
    use mekanism_multiblock::tiles::LevelCasings;
    use mekanism_multiblock::{FormationResult, MultiblockKind, MultiblockManager, NodeInfo};
    use mekanism_test_host::TestHost;
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::{FakeBattery, FakeHost, FakeTank};
    use mod_api::{
        BlockHit, BlockState, Direction, Identifier, LevelDimension, LogicalSide, TransactionError,
        move_energy,
    };

    #[test]
    fn rotor_load_and_save_use_mekanism_blade_and_position_fields() {
        // TileEntityTurbineRotor.java:186-197. Old saves can omit either field.
        let mut saved = Compound::new();
        saved.insert("blades".into(), Tag::Int(2));
        let mut state = RotorState::load(&saved);
        assert_eq!((state.blades, state.position), (2, -1));
        state.position = 3;
        state.save(&mut saved);
        assert_eq!(saved.get(&"position".into()), Some(&Tag::Int(3)));
        saved.remove(&"blades".into());
        assert_eq!(
            RotorState::load(&saved),
            RotorState {
                blades: 0,
                position: 3
            }
        );
    }

    #[test]
    fn two_adjacent_rotors_fill_bottom_blades_0_1_2_before_upper_and_keep_blades_independent_of_render_state()
     {
        let _serial = crate::server::RUNTIME_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        clear_turbine_runtime();
        // Oracle: TileEntityTurbineRotor.java:83-148,199-219; BlockTurbineRotor.java:33-71;
        // RenderIndustrialTurbine.java:55-62.
        struct RotorFixture;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for RotorFixture {
            fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                for block in TurbineBlock::ALL {
                    let (ns, path) = block.id();
                    r.block_key(&format!("{ns}:{path}"));
                }
                r.item_key(&ids::item_id(ids::TURBINE_BLADE_ITEM));
                r.item_key(&ids::block_id(TurbineBlock::Rotor.id().1));
                let part = RotorPart::register(r).expect("register rotor part");
                let rotor_key = r.block_key(&ids::block_id(TurbineBlock::Rotor.id().1));
                r.block_part(rotor_key, RotorInteractions(part));
            }
        }

        let entries = || vec![mod_api::ModEntry::new(crate::MODID, Box::new(RotorFixture))];
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let block_ids: Vec<String> = TurbineBlock::ALL
                .into_iter()
                .map(|b| {
                    let (ns, path) = b.id();
                    format!("{ns}:{path}")
                })
                .collect();
            let block_refs: Vec<&str> = block_ids.iter().map(String::as_str).collect();
            let blade_id_str = ids::item_id(ids::TURBINE_BLADE_ITEM);
            let rotor_item_str = ids::block_id(TurbineBlock::Rotor.id().1);
            mekanism_test_host::resolve_block_parts(&block_refs, &[&blade_id_str, &rotor_item_str]);

            let part = active_part().expect("installed rotor part");

            let mut host = TestHost::from(FakeHost::new());
            let blade_id = Identifier::parse(&blade_id_str).unwrap();
            let rotor_item_id = Identifier::parse(&rotor_item_str).unwrap();
            host.fake
                .registries
                .resolve_items([blade_id.clone(), rotor_item_id.clone()])
                .unwrap();
            let blade_key = host.item_key(&blade_id).unwrap();
            let rotor_item_key = host.item_key(&rotor_item_id).unwrap();
            assert_eq!(blade_key, part.blade);
            host.tag_members
                .insert(part.structure_tag, vec![rotor_item_key]);

            let level = host.fake.level.level();
            let bottom_pos = [2, 1, 2];
            let upper_pos = [2, 2, 2];
            host.fake
                .level
                .set_block([2, 0, 2], &ids::block_id(TurbineBlock::Casing.id().1));
            host.fake.level.set_block(bottom_pos, &rotor_item_str);
            host.fake.level.set_block(upper_pos, &rotor_item_str);
            host.fake.level.set_block(
                [2, 3, 2],
                &ids::block_id(TurbineBlock::RotationalComplex.id().1),
            );

            host.fake.level.block_entity(bottom_pos);
            host.fake.level.block_entity(upper_pos);
            let bottom_entity = LevelHost::block_entity(&host.fake, bottom_pos).unwrap();
            let upper_entity = LevelHost::block_entity(&host.fake, upper_pos).unwrap();
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(bottom_entity));
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(upper_entity));

            // Use the resolved block state for dispatching registered `RotorInteractions`.
            let rotor_state = mod_api::__private::block_state_from_ordinal(part.block, 0);
            host.block_states_at
                .insert((level, bottom_pos), rotor_state);
            host.block_states_at.insert((level, upper_pos), rotor_state);
            let casing_state = LevelHost::block_state(&host.fake, [2, 0, 2]).unwrap();
            let complex_state = LevelHost::block_state(&host.fake, [2, 3, 2]).unwrap();
            host.block_states_at
                .insert((level, [2, 0, 2]), casing_state);
            host.block_states_at
                .insert((level, [2, 3, 2]), complex_state);

            let player_id = 77_u128;
            host.fake.players.join(player_id, 77, level);
            host.fake.players.get_mut(player_id).unwrap().selected_slot = 0;
            host.fake
                .players
                .get_mut(player_id)
                .unwrap()
                .slots
                .insert(0, ItemStack::new(blade_key, 5).unwrap());

            let click_on = |host: &mut TestHost,
                            pos: [i32; 3],
                            stack: Option<ItemStack>,
                            face: [i32; 3]|
             -> Option<InteractionResult> {
                let click = mod_api::__private::parts_installation::block_click(
                    LogicalSide::Server,
                    LevelDimension::Overworld,
                    pos,
                    BlockHit::new(
                        [
                            pos[0] as f64 + 0.5,
                            pos[1] as f64 + 0.5,
                            pos[2] as f64 + 0.5,
                        ],
                        face,
                        false,
                    ),
                    Hand::Main,
                    stack.as_ref(),
                    (player_id, 77),
                    false,
                );
                let mut answer = None;
                mod_api::dispatch_use_item_on(
                    HostSide::Server(host),
                    rotor_state,
                    &click,
                    &mut answer,
                );
                answer
            };

            let counts = |host: &TestHost| {
                let b = part.read_at(host, level, from_array(bottom_pos)).unwrap();
                let u = part.read_at(host, level, from_array(upper_pos)).unwrap();
                ((b.blades(), b.position()), (u.blades(), u.position()))
            };

            // Fresh rotors start at 0 blades and unscanned position -1.
            assert_eq!(counts(&host), ((0, -1), (0, -1)));

            // Clicking the UPPER rotor fills the BOTTOM rotor 0 -> 1 -> 2 before the upper rotor.
            for expected in [
                (((1, 0), (0, 1)), 4_u32),
                (((2, 0), (0, 1)), 3_u32),
                (((2, 0), (1, 1)), 2_u32),
                (((2, 0), (2, 1)), 1_u32),
            ] {
                let held = host
                    .fake
                    .players
                    .get(player_id)
                    .unwrap()
                    .slots
                    .get(&0)
                    .cloned();
                assert_eq!(
                    click_on(&mut host, upper_pos, held, [0, 0, -1]),
                    Some(InteractionResult::Success)
                );
                assert_eq!(counts(&host), expected.0);
                assert_eq!(
                    host.fake
                        .players
                        .get(player_id)
                        .unwrap()
                        .slots
                        .get(&0)
                        .map(ItemStack::count),
                    Some(expected.1)
                );
            }

            // A 5th click on the full 2-rotor column installs nothing and consumes no blade.
            let held = host
                .fake
                .players
                .get(player_id)
                .unwrap()
                .slots
                .get(&0)
                .cloned();
            assert_eq!(
                click_on(&mut host, upper_pos, held, [0, 0, -1]),
                Some(InteractionResult::Success)
            );
            assert_eq!(counts(&host), ((2, 0), (2, 1)));
            assert_eq!(
                host.fake
                    .players
                    .get(player_id)
                    .unwrap()
                    .slots
                    .get(&0)
                    .map(ItemStack::count),
                Some(1)
            );

            // Clicking top/bottom face with a `#mekanismgenerators:structures/turbine` block passes
            // directly to block placement without triggering empty-hand blade removal.
            assert_eq!(
                click_on(
                    &mut host,
                    upper_pos,
                    Some(ItemStack::of(rotor_item_key)),
                    [0, 1, 0]
                ),
                Some(InteractionResult::Pass)
            );
            assert_eq!(counts(&host), ((2, 0), (2, 1)));

            // Client visualization state advances, resets, and drops independently of server blades.
            let bottom_nbt = host.block_entity_nbt.get(&bottom_entity).unwrap().clone();
            let vis = sync_client_visualization(bottom_entity, &bottom_nbt);
            assert_eq!((vis.blades, vis.position, vis.radius), (2, 0, 1));
            let spun = advance_client_visualization(bottom_entity, 0.5).unwrap();
            assert_eq!((spun.rotation_lower, spun.rotation_upper), (256.0, 128.0));
            reset_client_visualization(bottom_entity);
            assert_eq!(
                client_visualization(bottom_entity).map(|v| (v.rotation_lower, v.rotation_upper)),
                Some((0.0, 0.0))
            );
            drop_client_visualization(bottom_entity);
            assert!(client_visualization(bottom_entity).is_none());
            // Authoritative server blade count is completely unaffected by render state changes.
            assert_eq!(counts(&host), ((2, 0), (2, 1)));

            // Empty-hand click on the BOTTOM rotor drains top-down: upper 2 -> 1, bottom stays 2.
            let empty_click = mod_api::__private::parts_installation::block_click(
                LogicalSide::Server,
                LevelDimension::Overworld,
                bottom_pos,
                BlockHit::new([2.5, 1.5, 2.5], [0, 0, -1], false),
                Hand::Main,
                None,
                (player_id, 77),
                false,
            );
            let mut answer = None;
            mod_api::dispatch_use_without_item(
                HostSide::Server(&mut host),
                rotor_state,
                &empty_click,
                &mut answer,
            );
            assert_eq!(answer, Some(InteractionResult::Success));
            assert_eq!(counts(&host), ((2, 0), (1, 1)));
        });
    }

    #[test]
    fn formed_turbine_valve_capabilities_exchange_configured_steam_and_energy_limit_recipient_and_stop_on_split()
     {
        let _serial = crate::server::RUNTIME_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        clear_turbine_runtime();
        // Oracle: TurbineValidator.java:57-102,156-165; TurbineMultiblockData.java:146-202,209-288;
        // TileEntityTurbineValve.java:32-39; TileEntityTurbineVent.java:31-33.
        // 5×6×5 turbine, 2 stacked rotors (2 + 1 = 3 blades), 1 coil, 1 condenser, 1 valve, 1 vent.
        // Configured rates: energy_per_coil = 200, chemical_per_tank = 1_000, disperser_flow = 100,
        // vent_flow = 10_000, condenser_rate = 5_000.
        // lower_volume = 5 * 5 * 2 = 50 -> steam_capacity = 50_000, max_flow = min(40_000, 10_000) = 10_000.
        // Insert 25_000 mB steam (half full) -> flow = 5_000 mB, ratio = 0.5 (>= 0.1 + 3*0.015 = 0.145),
        // energy_produced = floor(200 * 0.5) = 100 J, water_produced = min(5_000, 5_000) = 5_000 mB.
        // Recipient battery (cap 50 J) takes 50 J, leaving 50 J remainder in turbine.
        // Recipient tank (cap 1_500 mB) takes 1_500 mB, leaving 3_500 mB remainder in turbine.
        struct TurbineCapFixture;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for TurbineCapFixture {
            fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                r.block_key("minecraft:air");
                r.block_key("minecraft:stone");
                for block in TurbineBlock::ALL {
                    let (ns, path) = block.id();
                    let id = format!("{ns}:{path}");
                    r.block_key(&id);
                    if ns == crate::MODID {
                        let _key = r.block_entity_type(&id).blocks(&[id.as_str()]).build();
                        attach_turbine_capabilities(r, path);
                    }
                }
                RotorPart::register(r).expect("register rotor part");
            }
        }

        struct TurbineGrid {
            host: TestHost,
            blocks: TurbineBlocks,
            air: BlockState,
        }

        impl StructureWorld for TurbineGrid {
            fn host(&self) -> &dyn Host {
                &self.host
            }
            fn block_state(&self, pos: BlockPos) -> Option<BlockState> {
                LevelHost::block_state(&self.host.fake, to_array(pos))
            }
            fn is_air(&self, state: BlockState) -> bool {
                state == self.air
            }
            fn block_entity(&self, pos: BlockPos) -> Option<BlockEntityRef> {
                LevelHost::block_entity(&self.host.fake, to_array(pos))
            }
            fn node(&self, pos: BlockPos) -> Option<NodeInfo> {
                self.block_entity(pos)?;
                let state = self.block_state(pos)?;
                self.blocks.block_of(state).map(|b| b.node_info(None))
            }
        }

        let entries = || {
            vec![mod_api::ModEntry::new(
                crate::MODID,
                Box::new(TurbineCapFixture),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut all_ids: Vec<&'static str> = vec!["minecraft:air", "minecraft:stone"];
            let block_ids: Vec<String> = TurbineBlock::ALL
                .into_iter()
                .map(|b| {
                    let (ns, path) = b.id();
                    format!("{ns}:{path}")
                })
                .collect();
            let id_refs: Vec<&str> = all_ids
                .drain(..)
                .chain(block_ids.iter().map(String::as_str))
                .collect();
            let blade_id_str = ids::item_id(ids::TURBINE_BLADE_ITEM);
            mekanism_test_host::resolve_block_parts(&id_refs, &[&blade_id_str]);

            let mut host = TestHost::from(FakeHost::new());
            let level = host.fake.level.level();
            let mut keys = TurbineBlocks::new();
            for block in TurbineBlock::ALL {
                let (ns, path) = block.id();
                let id = format!("{ns}:{path}");
                host.fake.level.set_block([0, 0, 0], &id);
                let key = LevelHost::block_state(&host.fake, [0, 0, 0])
                    .unwrap()
                    .block();
                keys.set(block, key);
            }
            host.fake.level.set_block([0, 0, 0], "minecraft:air");
            let air = LevelHost::block_state(&host.fake, [0, 0, 0]).unwrap();

            // Bind this thread's active RotorPart to the FakeHost-resolved rotor key.
            let mut part = active_part().expect("installed rotor part");
            part.block = keys.key(TurbineBlock::Rotor).unwrap();
            store_active_part(part.clone());

            let mut residents = LevelCasings::default();
            let valve_pos = BlockPos::new(0, 1, 2); // West wall
            let vent_pos = BlockPos::new(4, 4, 2); // East wall
            let bottom_rotor = BlockPos::new(2, 1, 2);
            let upper_rotor = BlockPos::new(2, 2, 2);
            let break_pos = BlockPos::new(0, 2, 2);

            for x in 0..5 {
                for z in 0..5 {
                    for y in 0..6 {
                        let pos = BlockPos::new(x, y, z);
                        let boundary = [x == 0 || x == 4, y == 0 || y == 5, z == 0 || z == 4]
                            .into_iter()
                            .filter(|b| *b)
                            .count();
                        let block = if pos == valve_pos {
                            TurbineBlock::Valve
                        } else if pos == vent_pos {
                            TurbineBlock::Vent
                        } else if boundary >= 1 {
                            TurbineBlock::Casing
                        } else if x == 2 && z == 2 {
                            match y {
                                1 | 2 => TurbineBlock::Rotor,
                                3 => TurbineBlock::RotationalComplex,
                                4 => TurbineBlock::ElectromagneticCoil,
                                _ => {
                                    host.fake.level.set_block([x, y, z], "minecraft:air");
                                    continue;
                                }
                            }
                        } else if y == 3 {
                            TurbineBlock::PressureDisperser
                        } else if x == 1 && y == 4 && z == 2 {
                            TurbineBlock::SaturatingCondenser
                        } else {
                            host.fake.level.set_block([x, y, z], "minecraft:air");
                            continue;
                        };
                        let (ns, path) = block.id();
                        let id = format!("{ns}:{path}");
                        host.fake.level.set_block([x, y, z], &id);
                        let be = host.fake.level.block_entity([x, y, z]);
                        if matches!(block, TurbineBlock::Valve | TurbineBlock::Vent) {
                            be.of_type(&id);
                        }
                        let handle = LevelHost::block_entity(&host.fake, [x, y, z]).unwrap();
                        residents.load(handle, pos, block.node_info(None), |_| true);
                    }
                }
            }

            // Place capacity-limited battery outside the West valve and tank outside the East vent.
            let battery_pos = [-1, 1, 2];
            let tank_pos = [5, 4, 2];
            host.fake.level.set_block(battery_pos, "minecraft:stone");
            host.fake.level.block_entity(battery_pos).energy = Some(FakeBattery::new(0, 50));
            host.fake.level.set_block(tank_pos, "minecraft:stone");
            host.fake
                .level
                .block_entity(tank_pos)
                .tanks
                .push(FakeTank::new(1_500));

            // Install 3 blades onto the 2 stacked rotors: bottom 2, upper 1.
            let bottom_entity =
                LevelHost::block_entity(&host.fake, to_array(bottom_rotor)).unwrap();
            let upper_entity = LevelHost::block_entity(&host.fake, to_array(upper_rotor)).unwrap();
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(bottom_entity));
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(upper_entity));
            for _ in 0..3 {
                let mut col = Column {
                    host: &mut host,
                    level,
                    part: &part,
                    failed: None,
                };
                assert!(add_blade(&mut col, upper_rotor, true));
                assert!(col.failed.is_none());
            }

            // Configure custom turbine parameters and form the multiblock.
            let cfg = Arc::new(GeneratorsConfig::new());
            cfg.turbine_energy_per_coil.set(200);
            cfg.turbine_chemical_per_tank.set(1_000);
            cfg.turbine_disperser_chemical_flow.set(100.0);
            cfg.turbine_vent_chemical_flow.set(10_000.0);
            cfg.condenser_rate.set(5_000);

            let grid = TurbineGrid {
                host,
                blocks: keys,
                air,
            };
            assert_eq!(InstalledRotors.housed_blades(&grid, bottom_rotor), Some(2));
            assert_eq!(InstalledRotors.housed_blades(&grid, upper_rotor), Some(1));

            let kind = TurbineKind::new(keys, Arc::clone(&cfg), Arc::new(InstalledRotors));
            let corner = BlockPos::new(0, 0, 0);
            let store = &mut residents.multiblocks.structures;
            let id = kind.multiblock_type();
            store.validate(&grid, 1, corner, Some(id));
            let structure = store.node_structure(corner, Some(id)).unwrap();
            let manager = residents
                .multiblocks
                .managers
                .entry(id)
                .or_insert_with(|| MultiblockManager::new(id));
            let formed_result = FakeHost::new()
                .transaction(|h, tx| -> Result<_, ()> {
                    Ok(store.run_update(&grid, &kind, manager, h, tx, structure).1)
                })
                .unwrap();
            assert_eq!(formed_result, FormationResult::SUCCESS);

            let mut host = grid.host;
            let corner_entity = LevelHost::block_entity(&host.fake, to_array(corner)).unwrap();
            let shared = residents.formed(corner_entity, corner, id).unwrap();
            register_turbine_ports(&host, level, &shared);

            {
                let guard = shared.lock().unwrap();
                let t = guard
                    .as_any()
                    .downcast_ref::<TurbineMultiblockData>()
                    .unwrap();
                assert_eq!(t.blades(), 3);
                assert_eq!(t.lower_volume(), 50);
                assert_eq!(t.coils, 1);
                assert_eq!(t.condensers(), 1);
                assert_eq!(t.vents, 1);
            }

            // Acquire live registered capabilities on the turbine valve and vent via `level.capability`!
            let valve_chem = level
                .capability(
                    &mut host,
                    &CHEMICALS,
                    to_array(valve_pos),
                    Some(Direction::West),
                )
                .expect("formed turbine valve offers CHEMICALS");
            let valve_energy = level
                .capability(
                    &mut host,
                    &ENERGY,
                    to_array(valve_pos),
                    Some(Direction::West),
                )
                .expect("formed turbine valve offers ENERGY");
            let vent_fluid = level
                .capability(
                    &mut host,
                    &FLUIDS,
                    to_array(vent_pos),
                    Some(Direction::East),
                )
                .expect("formed turbine vent offers FLUIDS");
            let steam = ChemicalResource::parse(chem_ids::STEAM).unwrap();
            host.transaction(|h, tx| -> Result<(), ()> {
                assert_eq!(valve_chem.insert(h, tx, &steam, 25_000).unwrap(), 25_000);
                Ok(())
            })
            .unwrap();

            // Run production tick at tick 1.
            let outcome =
                drive_formed_turbine_tick(&mut host, level, corner, corner_entity, &shared, 1);
            assert!(outcome.ticked);
            assert!(outcome.needs_packet);

            // Recipient battery (cap 50 J) received 50 J; turbine persists 50 J remainder.
            assert_eq!(
                host.fake
                    .level
                    .block_entity_at(battery_pos)
                    .and_then(|e| e.energy.as_ref())
                    .map(|b| b.amount),
                Some(50)
            );
            // Recipient tank (cap 1_500 mB) received 1_500 mB; turbine persists 3_500 mB remainder.
            assert_eq!(
                host.fake
                    .level
                    .block_entity_at(tank_pos)
                    .and_then(|e| e.tanks.first())
                    .map(|t| t.amount()),
                Some(1_500)
            );
            assert_eq!(valve_energy.amount(&mut host), 50);
            assert_eq!(vent_fluid.amount(&mut host, 0), 3_500);
            assert_eq!(valve_chem.amount(&mut host, 0), 20_000);

            // Transfer 20 J of the persisted energy remainder through `move_energy`
            // (`EnergyEndpoint`) to a second battery; 30 J remains.
            let pull_pos = [-2, 1, 2];
            host.fake.level.set_block(pull_pos, "minecraft:stone");
            host.fake.level.block_entity(pull_pos).energy = Some(FakeBattery::new(0, 20));
            let pull_cap = level
                .capability(&mut host, &ENERGY, pull_pos, None)
                .expect("pull battery");
            let pulled = host
                .transaction(|h, tx| move_energy(h, &valve_energy, &pull_cap, 50, tx))
                .unwrap();
            assert_eq!(pulled, 20);
            assert_eq!(valve_energy.amount(&mut host), 30);

            // Break a frame block to split the turbine: production stops, new capability lookups
            // return None, and stale handles refuse transfers with Unavailable.
            let break_entity = LevelHost::block_entity(&host.fake, to_array(break_pos)).unwrap();
            assert!(residents.remove(break_entity, break_pos));
            turbine_removed(break_entity);
            assert!(!shared.lock().unwrap().base().is_formed());
            assert!(
                level
                    .capability(
                        &mut host,
                        &ENERGY,
                        to_array(valve_pos),
                        Some(Direction::West)
                    )
                    .is_none()
            );
            assert!(
                level
                    .capability(
                        &mut host,
                        &CHEMICALS,
                        to_array(valve_pos),
                        Some(Direction::West)
                    )
                    .is_none()
            );
            assert!(
                level
                    .capability(
                        &mut host,
                        &FLUIDS,
                        to_array(vent_pos),
                        Some(Direction::East)
                    )
                    .is_none()
            );

            let after_split =
                drive_formed_turbine_tick(&mut host, level, corner, corner_entity, &shared, 2);
            assert!(!after_split.ticked);
            host.transaction(|h, tx| -> Result<(), ()> {
                assert_eq!(
                    valve_chem.insert(h, tx, &steam, 1_000),
                    Err(TransactionError::Unavailable)
                );
                assert_eq!(
                    valve_energy.extract(h, tx, 10),
                    Err(TransactionError::Unavailable)
                );
                Ok(())
            })
            .unwrap();
            // Remaining steam, energy, and water are untouched by the post-split tick.
            let guard = shared.lock().unwrap();
            let t = guard
                .as_any()
                .downcast_ref::<TurbineMultiblockData>()
                .unwrap();
            assert_eq!(t.chemical_tank.amount_as_long(), 20_000);
            assert_eq!(t.energy_container.amount_as_long(), 30);
            assert_eq!(t.vent_tank.amount_as_long(), 3_500);
            drop(guard);
            retire_turbine_data(&shared);
        });
    }
}
