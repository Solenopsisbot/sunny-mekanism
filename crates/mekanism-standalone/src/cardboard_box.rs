// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The cardboard box (`TileEntityCardboardBox`, `BlockCardboardBox`, `ItemBlockCardboardBox`,
//! `BlockData`): packages a block and its full block-entity NBT into a portable cardboard box
//! atomically inside a single transaction, and unboxes it back into the world with relocated
//! coordinates while retaining old state on any rejected load or aborted transaction.
//!
//! Oracle anchors:
//! - `TileEntityCardboardBox.java:18-41`: remaps `mekanism:block_data` and syncs `components` in
//!   the reduced update tag whenever the box holds block data.
//! - `ItemBlockCardboardBox.java:39-102`: validates blacklist tag (`mekanism:cardboard_blacklist`),
//!   relocation tag (`c:relocation_not_supported`), mod namespace blacklist, destroy speed
//!   (`!= -1.0`), player interaction/break permissions, and block security before replacing the
//!   block with `mekanism:cardboard_box[storage=true]` under `UPDATE_SUPPRESS_DROPS |
//!   SKIP_BLOCK_ENTITY_SIDE_EFFECTS` and storing `BlockData`.
//! - `BlockCardboardBox.java:37-80` & `BlockData.java:87-134`: sneak-use restores the adjusted
//!   block state and relocated BE NBT (`x`/`y`/`z`), checks ultrawarm water vaporization
//!   (`strictUnboxing` vs `BucketPickup`), drops an empty cardboard box, and fires the unbox
//!   advancement trigger.

use mekanism_api::security::BlockSecurityUtils as _;
use mekanism_api::serialization_constants;
use mekanism_components::data::{BlockData, BlockDataComponent, SavedBlockState};
use mekanism_config::MekanismConfig;
use mekanism_security::security::block::BlockSecurityUtils;
use mod_api::{
    AttachmentKey, BlockEntityError, BlockEntityPartState, BlockFace, BlockKey, BlockPos,
    BlockState, BlockStateError, BlockUpdateFlags, Compound, Hand, Host, HostBlockStates, HostSide,
    HostTransaction, Identifier, InteractionResult, ItemPlace, ItemResource, ItemStack, JavaString,
    LevelRef, LevelWriteError, PlayerRef, ServerHost, StateConstraint, Tag, TransactionError,
};

use crate::part::{StandaloneHandle, StandaloneKind, StandalonePart, lock_tile};

/// The block data component's key (`MekanismDataComponents.BLOCK_DATA`).
pub const BLOCK_DATA: &str = "mekanism:block_data";

/// The key the component map is written under (`SerializationConstants.COMPONENTS`).
pub const COMPONENTS_KEY: &str = serialization_constants::COMPONENTS;

/// The cardboard box's block and item id (`MekanismBlocks.CARDBOARD_BOX`).
pub const CARDBOARD_BOX_ID: &str = "mekanism:cardboard_box";

/// The block tag preventing blocks from being boxed (`MekanismTags.Blocks.CARDBOARD_BLACKLIST`).
pub const CARDBOARD_BLACKLIST_TAG: &str = "mekanism:cardboard_blacklist";

/// Convention block tag marking blocks that must not be relocated (`c:relocation_not_supported`).
pub const RELOCATION_NOT_SUPPORTED_TAG: &str = "c:relocation_not_supported";

/// The cardboard box's `storage` boolean block-state property (`BlockStateHelper.storageProperty`).
pub const STORAGE_PROPERTY: &str = "storage";

/// Vanilla `Block.INDESTRUCTIBLE` destroy speed (`-1.0F`).
pub const INDESTRUCTIBLE_SPEED: f32 = -1.0;

/// The component types a box remaps (`getRemapEntries`): the base tile's, plus the block data
/// (`TileEntityCardboardBox.java:23-31`).
///
/// `base` is whatever the base tile answers — for a box it is empty in practice, which is why
/// Java re-checks before adding.
pub fn remap_entries<'a>(base: &[&'a str]) -> Vec<&'a str> {
    let mut entries: Vec<&str> = base.to_vec();
    if !entries.contains(&BLOCK_DATA) {
        entries.push(BLOCK_DATA);
    }
    entries
}

/// Whether the box's reduced update tag carries the whole component map
/// (`writeReducedUpdatedTag`: `BlockData.hasData(components())`, `TileEntityCardboardBox.java:36`).
pub const fn writes_components(has_block_data: bool) -> bool {
    has_block_data
}

/// Error returned when loading a cardboard box's saved `BlockData` rejects malformed NBT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardboardLoadError {
    /// The `components` key was present with a non-compound tag.
    InvalidComponentsTag,
    /// `components.mekanism:block_data` failed [`BlockData::from_tag`] decoding.
    InvalidBlockDataTag,
}

/// Live server-side state of a [`TileEntityCardboardBox`]: holds its [`BlockData`] component and
/// serializes it under `components.mekanism:block_data`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardboardBoxState {
    data: Option<BlockData>,
}

impl CardboardBoxState {
    /// An empty cardboard box holding no block data.
    pub const fn new() -> Self {
        Self { data: None }
    }

    /// Borrows the stored [`BlockData`], if non-empty.
    pub fn data(&self) -> Option<&BlockData> {
        self.data.as_ref().filter(|d| d.has_data())
    }

    /// Whether this box holds a non-air stored block (`BlockData.hasData`).
    pub fn has_data(&self) -> bool {
        self.data().is_some()
    }

    /// Replaces the stored [`BlockData`], normalizing air/empty data to `None`.
    pub fn set_data(&mut self, data: Option<BlockData>) {
        self.data = data.filter(BlockData::has_data);
    }

    /// Writes `mekanism:block_data` into `components` when the box holds data.
    pub fn write_component(&self, components: &mut Compound) {
        if let Some(data) = self.data() {
            components.insert(JavaString::from(BLOCK_DATA), data.to_tag());
        }
    }

    /// Reads `components.mekanism:block_data` from `tag`. If `mekanism:block_data` is present
    /// and malformed, returns `Err` and retains the previous [`BlockData`] untouched.
    pub fn try_load(&mut self, tag: &Compound) -> Result<(), CardboardLoadError> {
        let Some(raw_components) = tag.get(&JavaString::from(COMPONENTS_KEY)) else {
            return Ok(());
        };
        let Tag::Compound(components) = raw_components else {
            return Err(CardboardLoadError::InvalidComponentsTag);
        };
        let Some(raw_data) = components.get(&JavaString::from(BLOCK_DATA)) else {
            return Ok(());
        };
        let parsed =
            BlockData::from_tag(raw_data).ok_or(CardboardLoadError::InvalidBlockDataTag)?;
        self.set_data(Some(parsed));
        Ok(())
    }

    /// Builds `TileEntityCardboardBox.writeReducedUpdatedTag` (`TileEntityCardboardBox.java:34-41`)
    /// from the block entity's saved NBT: returns `{ "components": ... }` only when
    /// `components.mekanism:block_data` holds non-air data.
    pub fn build_update_tag(saved_nbt: &Compound) -> Option<Compound> {
        let Tag::Compound(components) = saved_nbt.get(&JavaString::from(COMPONENTS_KEY))? else {
            return None;
        };
        let raw_data = components.get(&JavaString::from(BLOCK_DATA))?;
        let data = BlockData::from_tag(raw_data)?;
        if !writes_components(data.has_data()) {
            return None;
        }
        let mut out = Compound::new();
        out.insert(
            JavaString::from(COMPONENTS_KEY),
            Tag::Compound(components.clone()),
        );
        Some(out)
    }
}

/// Reason a cardboard box refused to package a block (`ItemBlockCardboardBox.onItemUseFirst`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoxError {
    /// Held stack was empty or already held packaged `BlockData`, or player was sneaking.
    NotApplicable,
    /// Target block could not be read or was air.
    AirOrUnloaded,
    /// Target block is indestructible (`destroy_speed == -1.0`).
    Indestructible,
    /// Target block is in `#mekanism:cardboard_blacklist`.
    BlacklistedTag,
    /// Target block is in `#c:relocation_not_supported`.
    NotRelocatable,
    /// Target block's mod namespace is in `MekanismConfig.general.cardboardModBlacklist`.
    BlacklistedMod(String),
    /// Player may not use the item at this position or the break event was canceled.
    CannotReplace,
    /// Player is denied by Mekanism block security (`IBlockSecurityUtils.canAccessOrDisplayError`).
    SecurityDenied,
    /// Target block state could not be encoded into a `SavedBlockState`.
    EncodeState(BlockStateError),
    /// Target block entity was present, but its NBT snapshot could not be read.
    ReadBlockEntity,
    /// `mekanism:cardboard_box[storage=true]` could not be resolved in the block registry.
    MissingCardboardBoxState,
    /// Consuming one cardboard box from the player's hand failed.
    ConsumeItem,
    /// Writing the cardboard box block into the level failed or was refused.
    SetBlock(LevelWriteError),
    /// The newly placed cardboard box block entity was absent or refused its `BlockData` write.
    WriteBoxEntity(BlockEntityError),
    /// The enclosing transaction failed or was refused.
    Transaction(String),
}

/// Reason a cardboard box refused to unbox its stored block (`BlockCardboardBox.useWithoutItem` /
/// `BlockData.tryPlaceIntoWorld`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnboxError {
    /// Box held no stored `BlockData` (air).
    Empty,
    /// Player break check was canceled (`canReplace` returned false).
    CannotReplace,
    /// Stored `SavedBlockState` could not be resolved into a registered `BlockState`.
    ResolveState(BlockStateError),
    /// `Block.updateFromNeighbourShapes` failed or yielded air (cannot survive here).
    InvalidPlacement,
    /// Stored block carries a fluid that vaporizes in this dimension and cannot be picked up
    /// (or `general.strictUnboxing` is enabled).
    FluidVaporizes,
    /// Replacing the cardboard box with the stored block failed.
    SetBlock(LevelWriteError),
    /// Restoring the saved block entity payload was rejected (`replace_data` returned `Ok(false)`
    /// or `Err`), or the expected block entity did not exist after placement.
    RestoreBlockEntity,
    /// Draining a vaporized fluid via `level.pickup_fluid` failed.
    FluidPickup,
    /// Dropping the empty cardboard box item failed.
    DropCardboardBox,
    /// The enclosing transaction failed or was refused.
    Transaction(String),
}

/// Converts a unit face normal `[dx, dy, dz]` (`BlockHit::face`) to a [`BlockFace`].
pub const fn face_from_normal(normal: [i32; 3]) -> Option<BlockFace> {
    match normal {
        [0, -1, 0] => Some(BlockFace::Down),
        [0, 1, 0] => Some(BlockFace::Up),
        [0, 0, -1] => Some(BlockFace::North),
        [0, 0, 1] => Some(BlockFace::South),
        [-1, 0, 0] => Some(BlockFace::West),
        [1, 0, 0] => Some(BlockFace::East),
        _ => None,
    }
}

/// Validates whether `player` holding `stack` may box `state` at `pos`
/// (`ItemBlockCardboardBox.onItemUseFirst`, `ItemBlockCardboardBox.java:53-80`).
pub fn can_box_block(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    state: BlockState,
    clicked_face: BlockFace,
    stack: &ItemStack,
    player: PlayerRef,
) -> Result<(), BoxError> {
    if stack.count() == 0 || BlockData::has_data_on_stack(stack) {
        return Err(BoxError::NotApplicable);
    }
    let block = state.block();
    if is_block_in_tag(host as &dyn Host, block, CARDBOARD_BLACKLIST_TAG) {
        return Err(BoxError::BlacklistedTag);
    }
    let states = host.block_states();
    if states.is_air(state) == Some(true) {
        return Err(BoxError::AirOrUnloaded);
    }
    if states.destroy_speed(state) == Some(INDESTRUCTIBLE_SPEED) {
        return Err(BoxError::Indestructible);
    }
    // NeoForge `BlockRelocability` covers `#c:relocation_not_supported` (`ItemBlockCardboardBox.java:66-69`).
    // Multi-block relocability (doors/beds/double chests) has no dedicated Sunrise query; single-block
    // relocation tag checks run here.
    if is_block_in_tag(host as &dyn Host, block, RELOCATION_NOT_SUPPORTED_TAG) {
        return Err(BoxError::NotRelocatable);
    }
    let block_id = block.id(host as &dyn Host).ok_or(BoxError::AirOrUnloaded)?;
    let parsed_id = Identifier::parse(block_id).map_err(|_| BoxError::AirOrUnloaded)?;
    let namespace = parsed_id.namespace().to_owned();
    let mod_blacklist = MekanismConfig::general()
        .cardboard_mod_blacklist
        .get_or_default();
    if mod_blacklist.iter().any(|entry| entry == &namespace) {
        return Err(BoxError::BlacklistedMod(namespace));
    }
    let adjacent = offset_by_face(pos, clicked_face);
    if player.may_use_item_at(host as &dyn Host, adjacent, clicked_face, stack) == Some(false) {
        return Err(BoxError::CannotReplace);
    }
    if player.break_canceled(host, pos) != Some(false) {
        return Err(BoxError::CannotReplace);
    }
    if !BlockSecurityUtils::get().can_access_or_display_error(
        host,
        player,
        level,
        BlockPos::new(pos[0], pos[1], pos[2]),
    ) {
        return Err(BoxError::SecurityDenied);
    }
    Ok(())
}

/// Packages the block (and any resident block entity's full NBT payload) at `pos` into a
/// `mekanism:cardboard_box[storage=true]` atomically inside a single server transaction
/// (`ItemBlockCardboardBox.onItemUseFirst`, `ItemBlockCardboardBox.java:81-98`).
///
/// Any failure (state encoding, hand consumption, block replacement, or box BE data write)
/// aborts the transaction so the original block, its block entity, and the player's stack remain
/// completely untouched.
#[allow(clippy::too_many_arguments)]
pub fn box_block(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    clicked_face: BlockFace,
    hand: Hand,
    stack: &ItemStack,
    player: PlayerRef,
    part_key: Option<&AttachmentKey<StandaloneHandle>>,
) -> Result<BlockData, BoxError> {
    let state = level
        .block_state(host as &dyn Host, pos)
        .ok_or(BoxError::AirOrUnloaded)?;
    can_box_block(host, level, pos, state, clicked_face, stack, player)?;

    let saved_state =
        SavedBlockState::from_block_state(host as &dyn Host, &host.block_states(), state)
            .map_err(BoxError::EncodeState)?;
    let block_entity_tag = if let Some(be) = host.block_entity(level, pos) {
        let mut tag = be
            .data(host as &dyn Host)
            .ok_or(BoxError::ReadBlockEntity)?;
        // Match `BlockEntity.saveWithFullMetadata`: preserve `id`, `x`, `y`, `z`.
        if let Some(kind_id) = be
            .kind(host as &dyn Host)
            .and_then(|kind| kind.id(host as &dyn Host))
        {
            tag.insert(
                JavaString::from(serialization_constants::ID),
                Tag::String(JavaString::from(kind_id)),
            );
        }
        tag.insert(
            JavaString::from(serialization_constants::X),
            Tag::Int(pos[0]),
        );
        tag.insert(
            JavaString::from(serialization_constants::Y),
            Tag::Int(pos[1]),
        );
        tag.insert(
            JavaString::from(serialization_constants::Z),
            Tag::Int(pos[2]),
        );
        Some(tag)
    } else {
        None
    };
    let data = BlockData::new(saved_state, block_entity_tag);

    let box_state = resolve_cardboard_box_state(host as &dyn Host, true)
        .ok_or(BoxError::MissingCardboardBoxState)?;
    let infinite = player.has_infinite_materials(host as &dyn Host) == Some(true);
    let hand_place = ItemPlace::PlayerHand {
        player: player.uuid(),
        hand,
    };
    let box_resource = ItemResource::of(stack);

    let result = host.transaction(|host, tx| -> Result<BlockData, BoxError> {
        if !infinite {
            let taken = hand_place
                .extract(host, tx, &box_resource, 1)
                .map_err(|_| BoxError::ConsumeItem)?;
            if taken != 1 {
                return Err(BoxError::ConsumeItem);
            }
        }
        // `UPDATE_ALL | UPDATE_SUPPRESS_DROPS | SKIP_BLOCK_ENTITY_SIDE_EFFECTS` suppresses
        // container spills and radiation dumps while replacing the block with the box
        // (`ItemBlockCardboardBox.java:88`).
        let flags = BlockUpdateFlags::NEIGHBORS
            | BlockUpdateFlags::CLIENTS
            | BlockUpdateFlags::SUPPRESS_DROPS
            | BlockUpdateFlags::SKIP_BLOCK_ENTITY_SIDE_EFFECTS;
        let placed = level
            .set_block(host, pos, box_state, flags)
            .map_err(BoxError::SetBlock)?;
        if !placed {
            return Err(BoxError::SetBlock(LevelWriteError::Unavailable));
        }
        let box_be = host
            .block_entity(level, pos)
            .ok_or(BoxError::WriteBoxEntity(BlockEntityError::Stale))?;
        let mut components = Compound::new();
        components.insert(JavaString::from(BLOCK_DATA), data.to_tag());
        let mut payload = Compound::new();
        payload.insert(JavaString::from(COMPONENTS_KEY), Tag::Compound(components));
        let merged = box_be
            .merge_data(host, payload)
            .map_err(BoxError::WriteBoxEntity)?;
        if !merged {
            return Err(BoxError::WriteBoxEntity(BlockEntityError::Stale));
        }
        if let Some(key) = part_key
            && let Err(error) = mod_api::read_state(host as &dyn Host, box_be, key, |slot| {
                if let Some(handle) = slot {
                    lock_tile(handle)
                        .cardboard_mut()
                        .set_data(Some(data.clone()));
                }
            })
        {
            log::warn!("mekanism-standalone: updating live cardboard box state: {error:?}");
        }
        Ok(data.clone())
    });

    match result {
        Ok(saved) => Ok(saved),
        Err(TransactionError::Aborted(err)) => Err(err),
        Err(other) => Err(BoxError::Transaction(format!("{other:?}"))),
    }
}

/// Unboxes `data` back into `level` at `pos` inside a single server transaction
/// (`BlockCardboardBox.useWithoutItem`, `BlockCardboardBox.java:37-57`, `BlockData.java:87-134`).
///
/// If resolving the saved state fails, neighbor-shape adjustment produces air, fluid vaporization
/// is disallowed under `strictUnboxing`, or restoring the block entity's NBT payload is rejected
/// (`replace_data` returns `Ok(false)` or `Err`), the transaction **aborts**, retaining the
/// cardboard box and its original `BlockData` untouched.
pub fn unbox_block(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    player: PlayerRef,
    data: &BlockData,
    on_unbox: Option<fn(&mut dyn ServerHost, PlayerRef)>,
) -> Result<BlockState, UnboxError> {
    if !data.has_data() {
        return Err(UnboxError::Empty);
    }
    if player.break_canceled(host, pos) != Some(false) {
        return Err(UnboxError::CannotReplace);
    }

    let box_item_id = Identifier::parse(CARDBOARD_BOX_ID).expect("cardboard box id is valid");
    let box_item_key = host
        .item_key(&box_item_id)
        .ok_or(UnboxError::DropCardboardBox)?;
    let drop_stack = ItemStack::new(box_item_key, 1).ok_or(UnboxError::DropCardboardBox)?;

    let outcome = host.transaction(|host, tx| -> Result<BlockState, UnboxError> {
        let target = data
            .block_state
            .resolve(host as &dyn Host, &host.block_states())
            .map_err(UnboxError::ResolveState)?;
        let adjusted = level
            .update_from_neighbour_shapes(host, pos, target)
            .map_err(|_| UnboxError::InvalidPlacement)?;
        if host.block_states().is_air(adjusted) == Some(true) {
            return Err(UnboxError::InvalidPlacement);
        }

        let try_pickup = check_fluid_vaporization(host as &dyn Host, level, adjusted)?;

        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        let replaced = level
            .set_block(host, pos, adjusted, flags)
            .map_err(UnboxError::SetBlock)?;
        if !replaced {
            return Err(UnboxError::InvalidPlacement);
        }

        if let Some(relocated) = data.relocated_block_entity_tag(pos[0], pos[1], pos[2]) {
            let restored = host
                .block_entity(level, pos)
                .ok_or(UnboxError::RestoreBlockEntity)?;
            match restored.replace_data(host, relocated) {
                Ok(true) => {}
                Ok(false) | Err(_) => return Err(UnboxError::RestoreBlockEntity),
            }
        }

        if try_pickup {
            let picked = level
                .pickup_fluid(host, pos, Some(player), tx)
                .map_err(|_| UnboxError::FluidPickup)?;
            if picked.is_none() {
                return Err(UnboxError::FluidPickup);
            }
        }

        level
            .pop_resource(host, pos, drop_stack.clone())
            .map_err(|_| UnboxError::DropCardboardBox)?;

        Ok(adjusted)
    });

    match outcome {
        Ok(restored_state) => {
            if let Some(trigger) = on_unbox {
                trigger(host, player);
            }
            Ok(restored_state)
        }
        Err(TransactionError::Aborted(err)) => Err(err),
        Err(other) => Err(UnboxError::Transaction(format!("{other:?}"))),
    }
}

/// Checks `BlockData.java:97-110`: if the level evaporates water (`water_evaporates`) and
/// `state` carries water, either rejects unboxing (when `strictUnboxing` is on or the block is
/// not a `BucketPickup`) or returns `Ok(true)` so the caller drains the fluid via `pickup_fluid`.
fn check_fluid_vaporization(
    host: &dyn Host,
    level: LevelRef,
    state: BlockState,
) -> Result<bool, UnboxError> {
    let water_evaporates = level
        .dimension_type(host)
        .is_some_and(|dt| dt.water_evaporates);
    if !water_evaporates {
        return Ok(false);
    }
    let states = host.block_states();
    let Some(fluid_state) = state.fluid_state(&states) else {
        return Ok(false);
    };
    if fluid_state.is_empty() {
        return Ok(false);
    }
    let is_water = fluid_state
        .fluid
        .id(host)
        .is_some_and(|id| id == "minecraft:water" || id == "minecraft:flowing_water");
    if !is_water {
        return Ok(false);
    }
    let strict = MekanismConfig::general().strict_unboxing.get_or_default();
    if !strict && states.is_bucket_pickup(state) == Some(true) {
        Ok(true)
    } else {
        Err(UnboxError::FluidVaporizes)
    }
}

/// Resolves `mekanism:cardboard_box[storage=<storage>]` (falling back to the default state if the
/// block declaration has no `storage` property).
fn resolve_cardboard_box_state(host: &dyn Host, storage: bool) -> Option<BlockState> {
    let block = host.block_key(CARDBOARD_BOX_ID)?;
    let states = host.block_states();
    let value = if storage { "true" } else { "false" };
    match BlockState::of(
        &states,
        block,
        &[StateConstraint::new(STORAGE_PROPERTY, value)],
    ) {
        Ok(state) => Some(state),
        Err(error) => {
            log::warn!(
                "mekanism-standalone: resolving {CARDBOARD_BOX_ID}[{STORAGE_PROPERTY}={value}] failed ({error:?}); falling back to default state"
            );
            host.block_state_default(block)
        }
    }
}

fn is_block_in_tag(host: &dyn Host, block: BlockKey, tag_id: &str) -> bool {
    let Ok(parsed) = Identifier::parse(tag_id) else {
        return false;
    };
    let tags = host.tags();
    let Some(key) = tags.key(&parsed) else {
        return false;
    };
    tags.block_in_tag(block, key.typed()) == Some(true)
}

const fn offset_by_face(pos: [i32; 3], face: BlockFace) -> [i32; 3] {
    match face {
        BlockFace::Down => [pos[0], pos[1] - 1, pos[2]],
        BlockFace::Up => [pos[0], pos[1] + 1, pos[2]],
        BlockFace::North => [pos[0], pos[1], pos[2] - 1],
        BlockFace::South => [pos[0], pos[1], pos[2] + 1],
        BlockFace::West => [pos[0] - 1, pos[1], pos[2]],
        BlockFace::East => [pos[0] + 1, pos[1], pos[2]],
        _ => pos,
    }
}

/// Combined Item & Block Part for `mekanism:cardboard_box`:
/// - `ItemPart::on_item_use_first` (`ItemBlockCardboardBox.java:53-102`): boxes a clicked block.
/// - `ItemPart::on_block_placed_by`: sets `storage=true` and writes `BlockData` when placing a
///   filled cardboard box item (compensating for `BlockPart::state_for_placement` carrying only
///   `ItemKey` rather than stack components).
/// - `BlockPart::use_without_item` (`BlockCardboardBox.java:37-57`): shift-right-click unboxes.
#[derive(Clone)]
pub struct CardboardBoxPart {
    part: StandalonePart,
    on_unbox: Option<fn(&mut dyn ServerHost, PlayerRef)>,
}

impl std::fmt::Debug for CardboardBoxPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CardboardBoxPart")
            .field("part", &self.part)
            .finish()
    }
}

impl CardboardBoxPart {
    /// Builds the cardboard box Part over `part` (the `StandalonePart` for `mekanism:cardboard_box`).
    pub const fn new(part: StandalonePart) -> Self {
        Self {
            part,
            on_unbox: None,
        }
    }

    /// Installs the advancement trigger callback invoked after a committed unbox
    /// (`MekanismCriteriaTriggers.UNBOX_CARDBOARD_BOX`, `BlockCardboardBox.java:53`).
    pub const fn with_on_unbox(mut self, hook: fn(&mut dyn ServerHost, PlayerRef)) -> Self {
        self.on_unbox = Some(hook);
        self
    }

    fn read_box_data(&self, host: &dyn Host, entity: mod_api::BlockEntityRef) -> Option<BlockData> {
        if let Some(handle) = self.part.value(host, entity) {
            let guard = lock_tile(&handle);
            if guard.kind() == StandaloneKind::CardboardBox
                && let Some(data) = guard.cardboard().data()
            {
                return Some(data.clone());
            }
        }
        let nbt = entity.data(host)?;
        let Tag::Compound(components) = nbt.get(&JavaString::from(COMPONENTS_KEY))? else {
            return None;
        };
        let raw = components.get(&JavaString::from(BLOCK_DATA))?;
        BlockData::from_tag(raw).filter(BlockData::has_data)
    }
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for CardboardBoxPart {
    fn on_item_use_first(
        &self,
        host: HostSide<'_>,
        event: &mut mod_api::OnItemUseFirstEvent<'_>,
    ) -> Option<InteractionResult> {
        if event.stack.count() == 0
            || event.click.sneaking
            || BlockData::has_data_on_stack(event.stack)
        {
            return Some(InteractionResult::Pass);
        }
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let Some(player) = host.player(event.click.player) else {
            return Some(InteractionResult::Pass);
        };
        let Some(level) = player.level(host) else {
            return Some(InteractionResult::Pass);
        };
        let Some(face) = face_from_normal(event.click.hit.face) else {
            return Some(InteractionResult::Fail);
        };
        match box_block(
            host,
            level,
            event.click.pos,
            face,
            event.click.hand,
            event.stack,
            player,
            Some(self.part.state_key()),
        ) {
            Ok(_) => Some(InteractionResult::Success),
            Err(BoxError::NotApplicable) => Some(InteractionResult::Pass),
            Err(error) => {
                log::debug!(
                    "mekanism-standalone: cardboard box refused at {:?}: {error:?}",
                    event.click.pos
                );
                Some(InteractionResult::Fail)
            }
        }
    }

    fn on_block_placed_by(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::OnBlockPlacedByEvent<'_>,
    ) {
        let Some(data) = event
            .stack
            .get(&BlockDataComponent)
            .filter(BlockData::has_data)
        else {
            return;
        };
        if let Err(error) = event.level.set_block_property(
            host,
            event.pos,
            STORAGE_PROPERTY,
            "true",
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
        ) {
            log::warn!(
                "mekanism-standalone: setting cardboard box storage=true at {:?}: {error:?}",
                event.pos
            );
        }
        if let Some(entity) = host.block_entity(event.level, event.pos) {
            let mut components = Compound::new();
            components.insert(JavaString::from(BLOCK_DATA), data.to_tag());
            let mut payload = Compound::new();
            payload.insert(JavaString::from(COMPONENTS_KEY), Tag::Compound(components));
            if let Err(error) = entity.merge_data(host, payload) {
                log::warn!(
                    "mekanism-standalone: writing placed cardboard box data at {:?}: {error:?}",
                    event.pos
                );
            }
            if let Some(handle) = self.part.value(host as &dyn Host, entity) {
                lock_tile(&handle).cardboard_mut().set_data(Some(data));
            }
        }
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for CardboardBoxPart {
    fn use_without_item(
        &self,
        host: HostSide<'_>,
        event: &mut mod_api::UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        if !event.click.sneaking {
            return Some(InteractionResult::Pass);
        }
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::SuccessServer);
        };
        let Some(player) = host.player(event.click.player) else {
            return Some(InteractionResult::Fail);
        };
        let Some(level) = player.level(host) else {
            return Some(InteractionResult::Fail);
        };
        let Some(entity) = host.block_entity(level, event.click.pos) else {
            return Some(InteractionResult::SuccessServer);
        };
        let Some(data) = self.read_box_data(host as &dyn Host, entity) else {
            return Some(InteractionResult::SuccessServer);
        };
        match unbox_block(host, level, event.click.pos, player, &data, self.on_unbox) {
            Ok(_) => Some(InteractionResult::SuccessServer),
            Err(UnboxError::CannotReplace) => Some(InteractionResult::Fail),
            Err(
                UnboxError::InvalidPlacement
                | UnboxError::FluidVaporizes
                | UnboxError::RestoreBlockEntity
                | UnboxError::ResolveState(_),
            ) => Some(InteractionResult::Pass),
            Err(error) => {
                log::warn!(
                    "mekanism-standalone: cardboard box unbox failed at {:?}: {error:?}",
                    event.click.pos
                );
                Some(InteractionResult::Fail)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, HashMap, HashSet};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use mod_api::__private::game::{BackendMutRefOf, Fields};
    use mod_api::prelude::{
        BlockEntitiesBackend, BlockEntitiesHost, BlockStatesHost, EntitiesHost, ItemsHost,
        PlayersHost, TagsHost,
    };
    use mod_api::testing::{FakeHost, FakeJournal};
    use mod_api::{
        Backend, BackendMut, BackendMutRef, BackendRef, BlockEntityRef, BlockEntityTypeKey,
        BlockKey, EntityRef, FluidKey, FluidState, GameMode, LevelDimensionType, LevelRef,
        StateConstraint, TagKey, Tags, TransactionScopeError,
    };

    fn make_fluid_state(fluid: FluidKey, amount: u8, falling: bool, source: bool) -> FluidState {
        let mut w = mod_api::wire::Writer::new();
        w.put(&fluid);
        w.put(&amount);
        w.put(&falling);
        w.put(&source);
        mod_api::wire::Reader::decode(w.bytes()).expect("fluid state")
    }

    /// Self-contained transactional `ServerHost` over `FakeHost` for testing cardboard box
    /// boxing, unboxing, tag/mod blacklists, security checks, and full rollback on rejected
    /// loads or aborted transactions.
    type StateSpec<'a> = (u16, &'a [(&'a str, &'a str)], f32);

    #[derive(Clone)]
    struct WorldSnapshot {
        blocks: HashMap<[i32; 3], BlockState>,
        be_nbt: HashMap<BlockEntityRef, Compound>,
        be_types: HashMap<BlockEntityRef, &'static str>,
        popped: Vec<([i32; 3], ItemStack)>,
        picked_up_fluids: Vec<[i32; 3]>,
    }

    struct CardboardTestHost {
        fake: FakeHost,
        block_ids: HashMap<BlockKey, &'static str>,
        id_to_block: HashMap<&'static str, BlockKey>,
        state_props: HashMap<BlockState, BTreeMap<String, String>>,
        destroy_speeds: HashMap<BlockState, f32>,
        air_states: HashSet<BlockState>,
        bucket_pickups: HashSet<BlockState>,
        state_fluids: HashMap<BlockState, FluidState>,
        fluid_names: HashMap<FluidKey, &'static str>,
        block_tags: HashMap<TagKey<BlockKey>, HashSet<BlockKey>>,
        block_be_templates: HashMap<BlockKey, &'static str>,
        blocks: HashMap<[i32; 3], BlockState>,
        be_nbt: HashMap<BlockEntityRef, Compound>,
        be_types: HashMap<BlockEntityRef, &'static str>,
        break_canceled_positions: HashSet<[i32; 3]>,
        may_use_denied: bool,
        refuse_replace_data: bool,
        neighbor_adjust_to_air: bool,
        water_evaporates: bool,
        popped: Vec<([i32; 3], ItemStack)>,
        picked_up_fluids: Vec<[i32; 3]>,
    }

    impl CardboardTestHost {
        fn new() -> Self {
            Self {
                fake: FakeHost::new(),
                block_ids: HashMap::new(),
                id_to_block: HashMap::new(),
                state_props: HashMap::new(),
                destroy_speeds: HashMap::new(),
                air_states: HashSet::new(),
                bucket_pickups: HashSet::new(),
                state_fluids: HashMap::new(),
                fluid_names: HashMap::new(),
                block_tags: HashMap::new(),
                block_be_templates: HashMap::new(),
                blocks: HashMap::new(),
                be_nbt: HashMap::new(),
                be_types: HashMap::new(),
                break_canceled_positions: HashSet::new(),
                may_use_denied: false,
                refuse_replace_data: false,
                neighbor_adjust_to_air: false,
                water_evaporates: false,
                popped: Vec::new(),
                picked_up_fluids: Vec::new(),
            }
        }

        fn register_block(
            &mut self,
            slot: u32,
            id: &'static str,
            be_type: Option<&'static str>,
            states: &[StateSpec<'_>],
        ) -> BlockKey {
            let key = mod_api::__private::parts_installation::block_key(slot);
            self.block_ids.insert(key, id);
            self.id_to_block.insert(id, key);
            if let Some(be) = be_type {
                self.block_be_templates.insert(key, be);
            }
            for &(ordinal, props, speed) in states {
                let st = mod_api::__private::block_state_from_ordinal(key, ordinal);
                let map = props
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect();
                self.state_props.insert(st, map);
                self.destroy_speeds.insert(st, speed);
                if id == "minecraft:air" {
                    self.air_states.insert(st);
                }
            }
            key
        }

        fn state_of(&self, block: BlockKey, ordinal: u16) -> BlockState {
            mod_api::__private::block_state_from_ordinal(block, ordinal)
        }

        fn place_block(&mut self, pos: [i32; 3], state: BlockState, nbt: Option<Compound>) {
            self.blocks.insert(pos, state);
            let level = self.fake.level.level();
            if let Some(old) = self.fake.block_entity(level, pos) {
                self.be_nbt.remove(&old);
                self.be_types.remove(&old);
                self.fake.level.remove_block_entity(pos);
            }
            if let Some(&be_id) = self.block_be_templates.get(&state.block()) {
                self.fake.level.block_entity(pos).of_type(be_id);
                let handle = self.fake.block_entity(level, pos).expect("placed BE");
                self.be_types.insert(handle, be_id);
                self.be_nbt.insert(handle, nbt.unwrap_or_default());
            }
        }

        fn snapshot(&self) -> WorldSnapshot {
            WorldSnapshot {
                blocks: self.blocks.clone(),
                be_nbt: self.be_nbt.clone(),
                be_types: self.be_types.clone(),
                popped: self.popped.clone(),
                picked_up_fluids: self.picked_up_fluids.clone(),
            }
        }

        fn restore(&mut self, snap: WorldSnapshot) {
            self.blocks = snap.blocks;
            self.be_nbt = snap.be_nbt;
            self.be_types = snap.be_types;
            self.popped = snap.popped;
            self.picked_up_fluids = snap.picked_up_fluids;
        }
    }

    impl Tags for CardboardTestHost {
        fn key(&self, id: &Identifier) -> Option<TagKey> {
            self.fake.tags().key(id)
        }
        fn block_in_tag(&self, block: BlockKey, tag: TagKey<BlockKey>) -> Option<bool> {
            Some(
                self.block_tags
                    .get(&tag)
                    .is_some_and(|s| s.contains(&block)),
            )
        }
    }

    impl Host for CardboardTestHost {
        fn is_client_side(&self) -> bool {
            false
        }
        fn backend(&self) -> Option<BackendRef<'_>> {
            Some(mod_api::__private::backend_ref(self))
        }
    }
    impl Backend for CardboardTestHost {}
    impl BackendMut for CardboardTestHost {}
    mod_api::impl_host_areas!(
        CardboardTestHost,
        except(
            block_entities,
            block_states,
            entities,
            items,
            keys,
            players,
            tags
        )
    );
    mod_api::impl_backend_areas!(
        CardboardTestHost,
        except(
            block_entities,
            block_states,
            keys,
            level_blocks,
            level_dimension,
            level_ticking,
            player_interaction,
            player_modes
        )
    );
    mod_api::impl_server_host_areas!(CardboardTestHost, except(services));
    mod_api::impl_backend_mut_areas!(
        CardboardTestHost,
        except(
            block_entities,
            fluids_energy,
            items,
            level_blocks,
            level_entities,
            player_interaction
        )
    );

    impl TagsHost for CardboardTestHost {
        fn tags(&self) -> &dyn Tags {
            self
        }
    }
    impl EntitiesHost for CardboardTestHost {
        fn entity(&self, id: u32) -> Option<EntityRef> {
            self.fake.entity(id)
        }
        fn level(&self, dimension: &str) -> Option<LevelRef> {
            self.fake.level(dimension)
        }
    }
    impl PlayersHost for CardboardTestHost {
        fn item_cooldown_group(&self, stack: &ItemStack) -> String {
            self.fake.item_cooldown_group(stack)
        }
        fn player(&self, uuid: u128) -> Option<PlayerRef> {
            self.fake.player(uuid)
        }
    }
    impl ItemsHost for CardboardTestHost {
        fn item_key(&self, id: &Identifier) -> Option<mod_api::ItemKey> {
            self.fake.item_key(id)
        }
        fn max_stack_size(&self, key: mod_api::ItemKey) -> Option<u32> {
            self.fake.max_stack_size(key)
        }
    }
    impl BlockStatesHost for CardboardTestHost {
        fn block_state_default(&self, block: BlockKey) -> Option<BlockState> {
            self.block_ids
                .contains_key(&block)
                .then(|| mod_api::__private::block_state_from_ordinal(block, 0))
        }
    }
    impl mod_api::prelude::KeysHost for CardboardTestHost {
        fn block_key(&self, id: &str) -> Option<BlockKey> {
            self.id_to_block.get(id).copied()
        }
    }
    impl mod_api::prelude::KeysBackend for CardboardTestHost {
        fn block_key_id(&self, key: BlockKey) -> Option<&str> {
            self.block_ids.get(&key).copied()
        }
        fn fluid_key_id(&self, key: FluidKey) -> Option<&str> {
            self.fluid_names.get(&key).copied()
        }
        fn block_entity_type_key_id(&self, key: BlockEntityTypeKey) -> Option<&str> {
            key.id(&self.fake)
        }
    }
    impl mod_api::prelude::ServicesServerHost for CardboardTestHost {
        fn players(&self) -> &dyn mod_api::Players {
            self.fake.players()
        }
        fn commands(&mut self) -> &mut dyn mod_api::Commands {
            self.fake.commands()
        }
        fn messages(&self) -> &dyn mod_api::Messages {
            self.fake.messages()
        }
    }
    impl mod_api::prelude::LevelTickingBackend for CardboardTestHost {
        fn level_in_place(&self, level: LevelRef) -> bool {
            level.in_place(&self.fake)
        }
    }
    impl mod_api::prelude::LevelDimensionBackend for CardboardTestHost {
        fn level_dimension_type(&self, _level: LevelRef) -> Option<LevelDimensionType<'_>> {
            Some(LevelDimensionType {
                id: if self.water_evaporates {
                    "minecraft:the_nether"
                } else {
                    "minecraft:overworld"
                },
                min_y: -64,
                height: 384,
                logical_height: 384,
                has_skylight: !self.water_evaporates,
                has_ceiling: self.water_evaporates,
                has_fixed_time: self.water_evaporates,
                has_ender_dragon_fight: false,
                coordinate_scale: 1.0,
                ambient_light: 0.0,
                infiniburn: "#minecraft:infiniburn_overworld",
                monster_spawn_light_level: Some((0, 7)),
                monster_spawn_block_light_limit: 0,
                skybox: "overworld",
                cardinal_light: "default",
                water_evaporates: self.water_evaporates,
                fast_lava: self.water_evaporates,
                respawn_anchor_works: self.water_evaporates,
                nether_portal_spawns_piglin: true,
                piglins_zombify: !self.water_evaporates,
                snow_golem_melts: self.water_evaporates,
                can_start_raid: !self.water_evaporates,
                sky_light_level: 15.0,
                timelines: &[],
                default_clock: None,
                bed_can_sleep: "always",
                bed_can_set_spawn: "always",
                bed_destroy_on_use: false,
                bed_destroy_on_leave: false,
                straw_bed_can_sleep: "always",
                straw_bed_can_set_spawn: "always",
                straw_bed_destroy_on_use: false,
                straw_bed_destroy_on_leave: false,
            })
        }
    }
    impl mod_api::prelude::BlockEntitiesHost for CardboardTestHost {
        fn block_entity(&self, level: LevelRef, pos: [i32; 3]) -> Option<BlockEntityRef> {
            self.fake.block_entity(level, pos)
        }
        fn block_entity_identity(&self, level: LevelRef, pos: [i32; 3]) -> Option<BlockEntityRef> {
            self.fake.block_entity(level, pos)
        }
    }
    impl mod_api::prelude::BlockEntitiesBackend for CardboardTestHost {
        fn block_entity_kind(&self, entity: BlockEntityRef) -> Option<BlockEntityTypeKey> {
            entity.kind(&self.fake)
        }
        fn block_entity_position(&self, entity: BlockEntityRef) -> Option<[i32; 3]> {
            let f = entity.fields();
            (self.fake.block_entity(f.level, f.position) == Some(entity)).then_some(f.position)
        }
        fn block_entity_data(&self, entity: BlockEntityRef) -> Option<Compound> {
            self.block_entity_position(entity)?;
            Some(self.be_nbt.get(&entity).cloned().unwrap_or_default())
        }
    }
    impl mod_api::prelude::BlockEntitiesBackendMut for CardboardTestHost {
        fn block_entity_merge_data(
            &mut self,
            entity: BlockEntityRef,
            data: Compound,
        ) -> Result<bool, BlockEntityError> {
            self.block_entity_position(entity)
                .ok_or(BlockEntityError::Stale)?;
            let entry = self.be_nbt.entry(entity).or_default();
            for (k, v) in data {
                entry.insert(k, v);
            }
            Ok(true)
        }
        fn block_entity_replace_data(
            &mut self,
            entity: BlockEntityRef,
            data: Compound,
        ) -> Result<bool, BlockEntityError> {
            self.block_entity_position(entity)
                .ok_or(BlockEntityError::Stale)?;
            if self.refuse_replace_data {
                return Ok(false);
            }
            self.be_nbt.insert(entity, data);
            Ok(true)
        }
    }
    impl mod_api::prelude::BlockStatesBackend for CardboardTestHost {
        fn block_state_is_air(&self, state: BlockState) -> Option<bool> {
            Some(self.air_states.contains(&state))
        }
        fn block_state_destroy_speed(&self, state: BlockState) -> Option<f32> {
            self.destroy_speeds.get(&state).copied()
        }
        fn block_state_is_bucket_pickup(&self, state: BlockState) -> Option<bool> {
            Some(self.bucket_pickups.contains(&state))
        }
        fn block_state_fluid_state(
            &self,
            state: BlockState,
        ) -> Result<Option<FluidState>, mod_api::LevelReadError> {
            Ok(self.state_fluids.get(&state).copied())
        }
        fn block_metadata_visit_properties(
            &self,
            state: BlockState,
            visit: &mut dyn FnMut(&str, &str),
        ) -> Result<(), BlockStateError> {
            let props = self
                .state_props
                .get(&state)
                .ok_or(BlockStateError::UnknownState)?;
            for (k, v) in props {
                visit(k, v);
            }
            Ok(())
        }
        fn block_metadata_of(
            &self,
            block: BlockKey,
            constraints: &[StateConstraint],
        ) -> Result<BlockState, BlockStateError> {
            if !self.block_ids.contains_key(&block) {
                return Err(BlockStateError::UnknownBlock);
            }
            self.state_props
                .iter()
                .find(|(st, props)| {
                    st.block() == block
                        && constraints
                            .iter()
                            .all(|c| props.get(c.name.as_str()).is_some_and(|v| v == &c.value))
                })
                .map(|(st, _)| *st)
                .ok_or(BlockStateError::UnknownState)
        }
    }
    impl mod_api::prelude::LevelBlocksBackend for CardboardTestHost {
        fn level_block_state(&self, _level: LevelRef, pos: [i32; 3]) -> Option<BlockState> {
            self.blocks.get(&pos).copied()
        }
        fn level_with_capability_site(
            &self,
            at: mod_api::BlockSide,
            visit: &mut dyn FnMut(&dyn mod_api::LevelHost, mod_api::BlockCapabilitySite),
        ) -> Result<(), mod_api::LevelReadError> {
            <FakeHost as mod_api::prelude::LevelBlocksBackend>::level_with_capability_site(
                &self.fake, at, visit,
            )
        }
    }
    impl mod_api::prelude::LevelBlocksBackendMut for CardboardTestHost {
        fn level_set_block(
            &mut self,
            _level: LevelRef,
            pos: [i32; 3],
            state: BlockState,
            _flags: BlockUpdateFlags,
        ) -> Result<bool, LevelWriteError> {
            let prev = self.blocks.insert(pos, state);
            if prev.is_none_or(|p| p.block() != state.block()) {
                let level = self.fake.level.level();
                if let Some(old) = self.fake.block_entity(level, pos) {
                    self.be_nbt.remove(&old);
                    self.be_types.remove(&old);
                    self.fake.level.remove_block_entity(pos);
                }
                if let Some(&be_id) = self.block_be_templates.get(&state.block()) {
                    self.fake.level.block_entity(pos).of_type(be_id);
                    let handle = self.fake.block_entity(level, pos).expect("new BE");
                    self.be_types.insert(handle, be_id);
                    self.be_nbt.insert(handle, Compound::new());
                }
            }
            Ok(true)
        }
        fn level_update_from_neighbour_shapes(
            &mut self,
            _level: LevelRef,
            _pos: [i32; 3],
            state: BlockState,
        ) -> Result<BlockState, LevelWriteError> {
            if self.neighbor_adjust_to_air
                && let Some(&air_block) = self.id_to_block.get("minecraft:air")
            {
                return Ok(self.state_of(air_block, 0));
            }
            Ok(state)
        }
    }
    impl mod_api::prelude::LevelEntitiesBackendMut for CardboardTestHost {
        fn level_pop_resource(
            &mut self,
            _level: LevelRef,
            pos: [i32; 3],
            stack: ItemStack,
        ) -> Result<Option<mod_api::EntityRef>, mod_api::StackWriteError> {
            self.popped.push((pos, stack));
            Ok(None)
        }
    }
    impl mod_api::prelude::FluidsEnergyBackendMut for CardboardTestHost {
        fn level_pickup_fluid(
            &mut self,
            _level: LevelRef,
            pos: [i32; 3],
            _player: Option<PlayerRef>,
            tx: &mod_api::TransactionContext,
        ) -> Result<Option<mod_api::FluidStack>, TransactionError<()>> {
            if !self.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            self.picked_up_fluids.push(pos);
            let water = mod_api::FluidIdentity::of_name("minecraft:water").unwrap();
            Ok(Some(mod_api::FluidStack {
                fluid: water,
                amount: 1_000,
                components: None,
            }))
        }
    }
    impl mod_api::prelude::PlayerModesBackend for CardboardTestHost {
        fn player_game_mode(&self, player: PlayerRef) -> Option<GameMode> {
            player.game_mode(&self.fake)
        }
        fn player_has_infinite_materials(&self, player: PlayerRef) -> Option<bool> {
            player.has_infinite_materials(&self.fake)
        }
    }
    impl mod_api::prelude::PlayerInteractionBackend for CardboardTestHost {
        fn player_may_use_item_at(
            &self,
            _player: PlayerRef,
            _pos: [i32; 3],
            _face: BlockFace,
            _stack: &ItemStack,
        ) -> Option<bool> {
            Some(!self.may_use_denied)
        }
    }
    impl mod_api::prelude::PlayerInteractionBackendMut for CardboardTestHost {
        fn player_break_canceled(&mut self, _player: PlayerRef, pos: [i32; 3]) -> Option<bool> {
            Some(self.break_canceled_positions.contains(&pos))
        }
    }
    impl mod_api::prelude::ItemsBackendMut for CardboardTestHost {
        fn game_stack(
            &mut self,
            place: &ItemPlace,
            read: &mut dyn for<'a> FnMut(mod_api::ItemStackView<'a>),
        ) -> Option<()> {
            <FakeHost as mod_api::prelude::ItemsBackendMut>::game_stack(&mut self.fake, place, read)
        }
        fn game_insert(
            &mut self,
            place: &ItemPlace,
            resource: &ItemResource,
            amount: u32,
            tx: &mod_api::TransactionContext,
        ) -> Result<u32, mod_api::StackWriteError> {
            <FakeHost as mod_api::prelude::ItemsBackendMut>::game_insert(
                &mut self.fake,
                place,
                resource,
                amount,
                tx,
            )
        }
        fn game_extract(
            &mut self,
            place: &ItemPlace,
            resource: &ItemResource,
            amount: u32,
            tx: &mod_api::TransactionContext,
        ) -> Result<u32, mod_api::StackWriteError> {
            <FakeHost as mod_api::prelude::ItemsBackendMut>::game_extract(
                &mut self.fake,
                place,
                resource,
                amount,
                tx,
            )
        }
    }
    impl ServerHost for CardboardTestHost {
        fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
            Some(BackendMutRef::of(self))
        }
        fn with_current_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn ServerHost,
                &'loan mod_api::TransactionContext,
            ),
        ) -> Result<(), mod_api::TransactionUnavailable> {
            FakeJournal::with_current_scope(self, |h| &h.fake.journal, callback)
        }
        fn with_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn ServerHost,
                &'loan mod_api::TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            let snap = self.snapshot();
            let res = FakeJournal::with_scope(
                self,
                |h| &mut h.fake.journal,
                |h| {
                    (
                        h.fake.players.clone(),
                        h.fake.level.clone(),
                        h.fake.payloads.clone(),
                        h.fake.menus.clone(),
                        h.fake.attachments.clone(),
                    )
                },
                |h, (players, level, payloads, menus, attachments)| {
                    h.fake.players = players;
                    h.fake.level = level;
                    h.fake.payloads = payloads;
                    h.fake.menus = menus;
                    h.fake.attachments = attachments;
                },
                callback,
            );
            if matches!(res, Ok(false)) {
                self.restore(snap);
            }
            res
        }
        fn transaction_matches(&self, tx: Option<&mod_api::TransactionContext>) -> bool {
            self.fake.transaction_matches(tx)
        }
        fn enlist_snapshot_journal(
            &mut self,
            tx: &mod_api::TransactionContext,
            id: mod_api::__private::SnapshotJournalId,
            capture: &mut dyn FnMut() -> mod_api::__private::SnapshotEntry,
        ) -> Result<(), mod_api::InvalidTransactionContext> {
            self.fake.enlist_snapshot_journal(tx, id, capture)
        }
    }

    fn setup_host() -> (CardboardTestHost, PlayerRef, ItemStack, BlockKey, BlockKey) {
        let mut host = CardboardTestHost::new();
        let box_id = Identifier::parse(CARDBOARD_BOX_ID).unwrap();
        host.fake
            .registries
            .resolve_items([box_id.clone()])
            .unwrap();
        let box_item_key = host.fake.item_key(&box_id).unwrap();

        let _air = host.register_block(1, "minecraft:air", None, &[(0, &[], 0.0)]);
        let cardboard = host.register_block(
            2,
            CARDBOARD_BOX_ID,
            Some(CARDBOARD_BOX_ID),
            &[
                (0, &[("storage", "false")], 0.5),
                (1, &[("storage", "true")], 0.5),
            ],
        );
        let chest = host.register_block(
            3,
            "minecraft:chest",
            Some("minecraft:chest"),
            &[
                (0, &[("facing", "north")], 2.5),
                (1, &[("facing", "east")], 2.5),
            ],
        );
        let level = host.fake.level.level();
        let stack = ItemStack::new(box_item_key, 4).unwrap();
        let player = host.fake.players.join(0x55, 1, level);
        player.slots.insert(0, stack.clone());
        let player_ref = host.fake.player(0x55).expect("joined player");
        (host, player_ref, stack, cardboard, chest)
    }

    #[test]
    fn the_box_remaps_its_block_data_without_duplicating_it() {
        assert_eq!(remap_entries(&[]), [BLOCK_DATA]);
        assert_eq!(remap_entries(&[BLOCK_DATA]), [BLOCK_DATA]);
        assert_eq!(
            remap_entries(&["mekanism:owner"]),
            ["mekanism:owner", BLOCK_DATA]
        );
    }

    #[test]
    fn only_a_box_holding_block_data_syncs_its_components() {
        assert!(writes_components(true));
        assert!(!writes_components(false));
        assert_eq!(COMPONENTS_KEY, "components");
        assert_eq!(BLOCK_DATA, "mekanism:block_data");
    }

    /// `ItemBlockCardboardBox.java:53-99` + `BlockCardboardBox.java:37-56` + `BlockData.java:87-134`:
    /// boxing preserves block state properties + full BE NBT and consumes 1 box; unboxing at a new
    /// position restores the state + relocated BE NBT (`x`/`y`/`z`), drops 1 empty box, and fires
    /// the unbox callback.
    #[test]
    fn boxing_and_unboxing_retains_block_state_and_relocated_be_payload() {
        let (mut host, player, stack, cardboard, chest) = setup_host();
        let level = host.fake.level.level();
        let src = [10, 64, -4];
        let chest_east = host.state_of(chest, 1);

        let mut chest_nbt = Compound::new();
        chest_nbt.insert(
            JavaString::from("CustomName"),
            Tag::String(JavaString::from("Stash")),
        );
        chest_nbt.insert(JavaString::from("SecretCount"), Tag::Int(99));
        host.place_block(src, chest_east, Some(chest_nbt));

        let boxed = box_block(
            &mut host,
            level,
            src,
            BlockFace::Up,
            Hand::Main,
            &stack,
            player,
            None,
        )
        .expect("boxing succeeds");

        // Block at src is now cardboard_box[storage=true], hand consumed 1 -> 3 left.
        assert_eq!(host.blocks.get(&src), Some(&host.state_of(cardboard, 1)));
        assert_eq!(host.fake.players.get(0x55).unwrap().slots[&0].count(), 3);
        let be_tag = boxed.block_entity_tag.as_ref().expect("be tag captured");
        assert_eq!(
            be_tag.get(&JavaString::from("SecretCount")),
            Some(&Tag::Int(99))
        );

        // Box BE carries components.mekanism:block_data and emits reduced update tag.
        let box_be = host.block_entity(level, src).expect("box BE present");
        let saved_nbt = box_be.data(&host).expect("box BE data");
        assert!(CardboardBoxState::build_update_tag(&saved_nbt).is_some());

        // Move box to a new coordinate and unbox.
        static UNBOX_COUNT: AtomicUsize = AtomicUsize::new(0);
        fn count_unbox(_: &mut dyn ServerHost, _: PlayerRef) {
            UNBOX_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        UNBOX_COUNT.store(0, Ordering::Relaxed);

        let dst = [20, 70, 8];
        host.place_block(dst, host.state_of(cardboard, 1), Some(saved_nbt));
        let restored_state = unbox_block(&mut host, level, dst, player, &boxed, Some(count_unbox))
            .expect("unbox succeeds");
        assert_eq!(restored_state, chest_east);
        assert_eq!(host.blocks.get(&dst), Some(&chest_east));
        assert_eq!(UNBOX_COUNT.load(Ordering::Relaxed), 1);

        let restored_be = host.block_entity(level, dst).expect("restored chest BE");
        let restored_nbt = restored_be.data(&host).expect("restored NBT");
        assert_eq!(
            restored_nbt.get(&JavaString::from("SecretCount")),
            Some(&Tag::Int(99))
        );
        assert_eq!(
            restored_nbt.get(&JavaString::from("x")),
            Some(&Tag::Int(20))
        );
        assert_eq!(
            restored_nbt.get(&JavaString::from("y")),
            Some(&Tag::Int(70))
        );
        assert_eq!(restored_nbt.get(&JavaString::from("z")), Some(&Tag::Int(8)));
        assert_eq!(host.popped.len(), 1);
        assert_eq!(host.popped[0].0, dst);
        assert_eq!(host.popped[0].1.count(), 1);
    }

    /// `ItemBlockCardboardBox.java:61-74`: blacklist tag, relocation tag, indestructible block,
    /// mod blacklist, and canceled break each refuse with zero world or inventory mutation.
    #[test]
    fn blacklist_tags_indestructible_and_canceled_break_refuse_without_mutation() {
        let (mut host, player, stack, _cardboard, chest) = setup_host();
        let level = host.fake.level.level();
        let pos = [1, 64, 1];

        let bedrock = host.register_block(10, "minecraft:bedrock", None, &[(0, &[], -1.0)]);
        host.place_block(pos, host.state_of(bedrock, 0), None);
        assert_eq!(
            box_block(
                &mut host,
                level,
                pos,
                BlockFace::Up,
                Hand::Main,
                &stack,
                player,
                None
            ),
            Err(BoxError::Indestructible)
        );
        assert_eq!(host.fake.players.get(0x55).unwrap().slots[&0].count(), 4);

        // Cardboard blacklist tag.
        let spawner = host.register_block(11, "minecraft:spawner", None, &[(0, &[], 5.0)]);
        let blacklist_key = host
            .fake
            .tags()
            .key(&Identifier::parse(CARDBOARD_BLACKLIST_TAG).unwrap())
            .unwrap()
            .typed();
        host.block_tags
            .entry(blacklist_key)
            .or_default()
            .insert(spawner);
        host.place_block(pos, host.state_of(spawner, 0), None);
        assert_eq!(
            box_block(
                &mut host,
                level,
                pos,
                BlockFace::Up,
                Hand::Main,
                &stack,
                player,
                None
            ),
            Err(BoxError::BlacklistedTag)
        );

        // Relocation-not-supported tag.
        let chest_state = host.state_of(chest, 0);
        let no_relocate_key = host
            .fake
            .tags()
            .key(&Identifier::parse(RELOCATION_NOT_SUPPORTED_TAG).unwrap())
            .unwrap()
            .typed();
        host.block_tags
            .entry(no_relocate_key)
            .or_default()
            .insert(chest);
        host.place_block(pos, chest_state, None);
        assert_eq!(
            box_block(
                &mut host,
                level,
                pos,
                BlockFace::Up,
                Hand::Main,
                &stack,
                player,
                None
            ),
            Err(BoxError::NotRelocatable)
        );
        host.block_tags.clear();

        // Break canceled.
        host.break_canceled_positions.insert(pos);
        assert_eq!(
            box_block(
                &mut host,
                level,
                pos,
                BlockFace::Up,
                Hand::Main,
                &stack,
                player,
                None
            ),
            Err(BoxError::CannotReplace)
        );
        assert_eq!(host.blocks.get(&pos), Some(&chest_state));
        assert_eq!(host.fake.players.get(0x55).unwrap().slots[&0].count(), 4);
    }

    /// When restoring the BE payload is rejected (`replace_data` returns `Ok(false)`), the entire
    /// unbox transaction rolls back: the cardboard box and its original `BlockData` stay intact
    /// and no empty cardboard box is dropped.
    #[test]
    fn rejected_be_load_during_unbox_rolls_back_and_retains_cardboard_box() {
        let (mut host, player, stack, cardboard, chest) = setup_host();
        let level = host.fake.level.level();
        let pos = [5, 64, 5];
        let mut chest_nbt = Compound::new();
        chest_nbt.insert(JavaString::from("Valuable"), Tag::Int(777));
        host.place_block(pos, host.state_of(chest, 0), Some(chest_nbt));

        let boxed = box_block(
            &mut host,
            level,
            pos,
            BlockFace::Up,
            Hand::Main,
            &stack,
            player,
            None,
        )
        .expect("boxed");

        host.refuse_replace_data = true;
        let err = unbox_block(&mut host, level, pos, player, &boxed, None)
            .expect_err("rejected BE load must fail unbox");
        assert_eq!(err, UnboxError::RestoreBlockEntity);
        assert_eq!(
            host.blocks.get(&pos),
            Some(&host.state_of(cardboard, 1)),
            "cardboard box restored on abort"
        );
        assert!(host.popped.is_empty(), "no empty cardboard box dropped");
    }

    /// Malformed `mekanism:block_data` NBT on load returns an error and retains the box's
    /// previous valid `BlockData`.
    #[test]
    fn rejected_cardboard_load_retains_previous_block_data() {
        let mut state = CardboardBoxState::new();
        let saved = SavedBlockState::of(Identifier::parse("minecraft:chest").unwrap());
        let valid = BlockData::new(saved, None);
        state.set_data(Some(valid.clone()));

        let mut bad_components = Compound::new();
        bad_components.insert(JavaString::from(BLOCK_DATA), Tag::Int(42));
        let mut bad_tag = Compound::new();
        bad_tag.insert(
            JavaString::from(COMPONENTS_KEY),
            Tag::Compound(bad_components),
        );
        assert_eq!(
            state.try_load(&bad_tag),
            Err(CardboardLoadError::InvalidBlockDataTag)
        );
        assert_eq!(state.data(), Some(&valid));
    }

    /// `BlockData.java:97-132`: unboxing a waterlogged block in an ultrawarm (`water_evaporates`)
    /// dimension drains the water when `strictUnboxing` is false and the block is `BucketPickup`,
    /// or refuses unboxing when it is not `BucketPickup`.
    #[test]
    fn ultrawarm_unbox_handles_water_vaporization_and_bucket_pickup() {
        let (mut host, player, _stack, cardboard, _chest) = setup_host();
        let level = host.fake.level.level();
        let pos = [0, 64, 0];
        let slab = host.register_block(
            20,
            "minecraft:oak_slab",
            None,
            &[(0, &[("waterlogged", "true")], 2.0)],
        );
        let slab_state = host.state_of(slab, 0);
        host.fake
            .registries
            .resolve_fluids(["minecraft:water"])
            .unwrap();
        let water_key = host.fake.fluid_key("minecraft:water").unwrap();
        host.fluid_names.insert(water_key, "minecraft:water");
        host.state_fluids
            .insert(slab_state, make_fluid_state(water_key, 8, false, true));
        host.water_evaporates = true;
        host.place_block(pos, host.state_of(cardboard, 1), None);

        let mut props = BTreeMap::new();
        props.insert("waterlogged".to_owned(), "true".to_owned());
        let data = BlockData::new(
            SavedBlockState::with_properties(
                Identifier::parse("minecraft:oak_slab").unwrap(),
                props,
            ),
            None,
        );

        // Not a BucketPickup -> refused, cardboard box stays.
        assert_eq!(
            unbox_block(&mut host, level, pos, player, &data, None),
            Err(UnboxError::FluidVaporizes)
        );
        assert_eq!(host.blocks.get(&pos), Some(&host.state_of(cardboard, 1)));

        // Marking as BucketPickup with strictUnboxing=false (default) succeeds and drains fluid.
        host.bucket_pickups.insert(slab_state);
        assert_eq!(
            unbox_block(&mut host, level, pos, player, &data, None),
            Ok(slab_state)
        );
        assert_eq!(host.picked_up_fluids, vec![pos]);
    }
}
