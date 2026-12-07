// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The block part every prefab block attaches (`BlockMekanism`, `BlockBase`, `BlockTile`,
//! `BlockTileGlass`, `BlockBasicMultiblock`, `BlockFactoryMachine`).
//!
//! One part stands for the Java class hierarchy: the attributes answer the facts (shapes,
//! facing, light, custom resistance), [`PrefabKind`] decides which interactions a class overrode,
//! and the [`TileBehaviour`] answers the moments `BlockTile` forwards to its tile.

use super::PrefabKind;
use crate::attribute::AttributeSet;
use crate::attribute::bounding::BoundingTiles;
use crate::attribute::features::AttributeComparator;
use crate::attribute::features::{AttributeCustomPathType, AttributeRedstoneEmitter};
use crate::attribute::state::AttributeStateFacing;
use crate::attribute::types::{AttributeCustomResistance, AttributeGui, AttributeParticleFX};
use crate::tile::{NoTile, TileBehaviour};
use mekanism_api::radiation::is_radiation_enabled;
use mod_api::{
    AffectNeighborsAfterRemovalEvent, AnalogOutputEvent, AnimateTickEvent, BlockPart,
    BlockPathTypeEvent, BlockPos, BlockSignalEvent, BlockState, CanPlaceLiquidEvent, ClientHost,
    CloneItemStackEvent, DestroyProgressEvent, Direction, ExplosionResistanceEvent,
    HasAnalogOutputEvent, Host, HostSide, InteractionResult, IsPathfindableEvent,
    IsSignalSourceEvent, ItemStack, LevelHost, LevelRandomHost, LevelRef, LevelSide,
    LevelWriteHost, MirrorEvent, NeighborChangedEvent, NeighbourUpdate, OnBlockExplodedEvent,
    PlaceLiquidEvent, RotateEvent, ServerHost, SetPlacedByEvent, ShouldDisplayFluidOverlayEvent,
    ShouldRedstoneWireConnectToEvent, StateForPlacementEvent, UseItemOnEvent, UseWithoutItemEvent,
    WorldgenHost,
};
use std::sync::Arc;

/// The block part a Mekanism prefab block attaches (`BlockBase` and its subclasses).
pub struct MekanismBlockPart {
    /// The block type's attributes (`BlockBase.type`).
    pub attributes: Arc<AttributeSet>,
    /// Which prefab class this part stands for.
    pub kind: PrefabKind,
    /// The tile the block's moments go to, when it has one.
    pub tile: Arc<dyn TileBehaviour>,
    /// The bounding cells' owner, when the block has an `AttributeHasBounding`.
    pub bounding_tiles: Option<Arc<dyn BoundingTiles>>,
    /// The block's fluid logging, when it is fluid-loggable.
    pub fluid: Option<crate::states::FluidLog>,
    /// Whether the block is a multiblock controller, whose explosion can melt the multiblock.
    pub multiblock: bool,
    /// The particle a radioactive tile shows (`MekanismParticleTypes.RADIATION`), set by the mod
    /// root, which owns the particle declaration.
    pub radiation_particle: Option<mod_api::ParticleOptions>,
    /// `MekanismUtils.canUseAsWrench` for a held stack. Package A6 cannot answer it from the API
    /// yet (no host query asks an item's `can_perform_action`), so the mod root supplies it when
    /// it registers the parts; unattached, no stack counts as a wrench.
    pub wrench_check: WrenchCheck,
}

/// Whether a held stack works as a Mekanism wrench (`MekanismUtils.canUseAsWrench`).
pub type WrenchCheck = Arc<dyn Fn(&dyn Host, &ItemStack) -> bool + Send + Sync>;

impl MekanismBlockPart {
    /// A part for `kind` with `attributes` and no tile.
    pub fn new(attributes: Arc<AttributeSet>, kind: PrefabKind) -> Self {
        Self {
            attributes,
            kind,
            tile: Arc::new(NoTile),
            bounding_tiles: None,
            fluid: kind
                .is_fluid_loggable()
                .then(crate::states::FluidLog::water_and_lava),
            multiblock: matches!(kind, PrefabKind::BasicMultiblock),
            radiation_particle: None,
            wrench_check: Arc::new(|_, _| false),
        }
    }

    /// The same part drawing `particle` for the radiation its tile holds.
    pub fn with_radiation_particle(mut self, particle: mod_api::ParticleOptions) -> Self {
        self.radiation_particle = Some(particle);
        self
    }

    /// The same part answering wrenches through the mod root's check.
    pub fn with_wrench_check(mut self, check: WrenchCheck) -> Self {
        self.wrench_check = check;
        self
    }

    /// The same part with a tile (`BlockTile`'s `TILE`).
    pub fn with_tile(mut self, tile: Arc<dyn TileBehaviour>) -> Self {
        self.tile = tile;
        self
    }

    /// The same part with the bounding blocks' owner (`AttributeHasBounding` support).
    pub fn with_bounding(mut self, bounding: Arc<dyn BoundingTiles>) -> Self {
        self.bounding_tiles = Some(bounding);
        self
    }

    /// The same part with another fluid logging set (`IStateFluidLoggable`'s override).
    pub fn with_fluid(mut self, fluid: crate::states::FluidLog) -> Self {
        self.fluid = Some(fluid);
        self
    }

    /// The attributes (`BlockBase.getType()`'s attribute map).
    pub fn attributes(&self) -> &AttributeSet {
        &self.attributes
    }

    /// The facing attribute, when the block has one.
    fn facing(&self) -> Option<&AttributeStateFacing> {
        self.attributes.get()
    }

    /// The GUI attribute, when the block opens a menu.
    fn gui(&self) -> Option<&AttributeGui> {
        self.attributes.get()
    }

    /// `BlockMekanism.genericClientActivated`: a client predicts a wrench swing on a block
    /// without a GUI, and refuses a radioactive one.
    fn generic_client_activated(
        &self,
        host: &dyn Host,
        level: LevelRef,
        pos: [i32; 3],
        stack: &ItemStack,
    ) -> InteractionResult {
        if self.gui().is_none() && self.is_wrench(host, stack) {
            return if self.tile.radiation_scale(host, level, pos) > 0.0 {
                InteractionResult::Fail
            } else {
                InteractionResult::Success
            };
        }
        InteractionResult::TryWithEmptyHand
    }

    /// `MekanismUtils.canUseAsWrench` for this part's block.
    fn is_wrench(&self, host: &dyn Host, stack: &ItemStack) -> bool {
        (self.wrench_check)(host, stack)
    }
}

fn dismantle_with_wrench(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    clicked_state: BlockState,
    player: mod_api::PlayerRef,
    stack: &ItemStack,
) -> InteractionResult {
    // WorldUtils.dismantleBlock computes drops from the clicked state. Sunrise's
    // drop_resources reads by position, so verify the same state is still there.
    if level.block_state(host, pos) != Some(clicked_state) {
        return InteractionResult::Fail;
    }
    if mekanism_util::world::dismantle_block(host, level, pos, Some(player), None, Some(stack)) {
        InteractionResult::Success
    } else {
        InteractionResult::Fail
    }
}

#[mod_api::sunrise_part]
impl BlockPart for MekanismBlockPart {
    /// `BlockBase.useItemOn` and `BlockTile.useItemOn`: a shift-click with a wrench dismantles a
    /// decorative block; a machine hands the item to its tile first.
    fn use_item_on(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        match host {
            HostSide::Client(client) => {
                let player = client.player(click.player)?;
                Some(match self.kind {
                    PrefabKind::Base | PrefabKind::BaseModel => {
                        let stack = click.stack?;
                        if !player.is_secondary_use_active(client)?
                            || !self.is_wrench(client, stack)
                        {
                            return Some(InteractionResult::TryWithEmptyHand);
                        }
                        InteractionResult::Success
                    }
                    PrefabKind::Tile
                    | PrefabKind::TileModel
                    | PrefabKind::Glass
                    | PrefabKind::FactoryMachine => {
                        let stack = click.stack?;
                        if stack.count() == 0 {
                            return Some(InteractionResult::TryWithEmptyHand);
                        }
                        let level = player.level(client)?;
                        self.generic_client_activated(client, level, click.pos, stack)
                    }
                    PrefabKind::BasicMultiblock => {
                        if !click
                            .stack
                            .is_some_and(|stack| self.is_wrench(client, stack))
                            && !(self.tile.has_gui() && self.tile.multiblock_formed(client))
                        {
                            return Some(InteractionResult::TryWithEmptyHand);
                        }
                        InteractionResult::Success
                    }
                })
            }
            HostSide::Server(server) => {
                let player = server.player(click.player)?;
                let level = player.level(server)?;
                Some(match self.kind {
                    PrefabKind::Base | PrefabKind::BaseModel => {
                        let stack = click.stack?;
                        if !player.is_secondary_use_active(server)?
                            || !self.is_wrench(server, stack)
                        {
                            return Some(InteractionResult::TryWithEmptyHand);
                        }
                        dismantle_with_wrench(server, level, click.pos, event.state, player, stack)
                    }
                    PrefabKind::Tile
                    | PrefabKind::TileModel
                    | PrefabKind::Glass
                    | PrefabKind::FactoryMachine => {
                        let stack = click.stack?;
                        if stack.count() == 0 {
                            return Some(InteractionResult::TryWithEmptyHand);
                        }
                        let wrench = self.tile.try_wrench(
                            server,
                            level,
                            click.pos,
                            event.state,
                            player,
                            stack,
                        );
                        if wrench == InteractionResult::Pass {
                            InteractionResult::TryWithEmptyHand
                        } else {
                            wrench
                        }
                    }
                    PrefabKind::BasicMultiblock => {
                        if let Some(stack) = click.stack {
                            let wrench = self.tile.try_wrench(
                                server,
                                level,
                                click.pos,
                                event.state,
                                player,
                                stack,
                            );
                            if wrench != InteractionResult::Pass {
                                return Some(wrench);
                            }
                        }
                        self.tile
                            .on_activate(server, level, click.pos, player, click.hand)
                    }
                })
            }
        }
    }

    /// `BlockTile.useWithoutItem`: open the machine's GUI; a multiblock frame handles its GUI in
    /// `use_item_on`.
    fn use_without_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        if !self.kind.is_tile() || matches!(self.kind, PrefabKind::BasicMultiblock) {
            return Some(InteractionResult::Pass);
        }
        let click = event.click;
        let HostSide::Server(server) = host else {
            return Some(if self.gui().is_some() {
                InteractionResult::Success
            } else {
                InteractionResult::Pass
            });
        };
        let player = server.player(click.player)?;
        let level = player.level(server)?;
        Some(self.tile.open_gui(server, level, click.pos, player))
    }

    /// `BlockTile.neighborChanged`: hand the change to the tile.
    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        if !self.kind.has_block_entity() {
            return;
        }
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        self.tile
            .neighbor_changed(level, pos, event.state, event.changed, event.moved);
    }

    /// `BlockBase.getExplosionResistance`: a block's custom resistence replaces the game's.
    fn explosion_resistance(
        &self,
        _level: &dyn LevelHost,
        _event: &mut ExplosionResistanceEvent<'_>,
    ) -> Option<f32> {
        self.attributes
            .get::<AttributeCustomResistance>()
            .map(|custom| custom.resistance)
    }

    /// `BlockBase.isPathfindable`: a block with a custom shape is not passable.
    fn is_pathfindable(&self, _host: &dyn Host, event: &mut IsPathfindableEvent) {
        if self
            .attributes
            .has::<crate::attribute::types::AttributeCustomShape>()
        {
            event.pathfindable = false;
        }
    }

    /// `BlockBase.getBlockPathType`: the attribute's own classification, when it has one.
    fn block_path_type(
        &self,
        level: &dyn LevelHost,
        event: &mut BlockPathTypeEvent,
    ) -> Option<mod_api::PathType> {
        let custom = self.attributes.get::<AttributeCustomPathType>()?;
        custom
            .check
            .path_type(level, [event.pos.x, event.pos.y, event.pos.z], event.state)
    }

    /// `BlockMekanism.rotate(BlockState, Rotation)`: turn the facing attribute's value.
    fn rotate(&self, context: &dyn WorldgenHost, event: &mut RotateEvent<'_>) {
        let Some(facing) = self.facing() else {
            return;
        };
        if !facing.can_rotate {
            return;
        }
        let Some(value) = context.state_property(event.state, facing.property) else {
            return;
        };
        let Some(rotated) = facing.rotated_value(&value, event.rotation) else {
            return;
        };
        if let Some(state) = context.state_with_property(event.state, facing.property, rotated) {
            *event.rotated = state;
        }
    }

    /// `BlockMekanism.mirror`: turn the facing attribute's value the mirror's way.
    fn mirror(&self, context: &dyn WorldgenHost, event: &mut MirrorEvent<'_>) {
        let Some(facing) = self.facing() else {
            return;
        };
        if !facing.can_rotate {
            return;
        }
        let Some(value) = context.state_property(event.state, facing.property) else {
            return;
        };
        let Some(mirrored) = facing.mirrored_value(&value, event.mirror) else {
            return;
        };
        if let Some(state) = context.state_with_property(event.state, facing.property, mirrored) {
            *event.mirrored = state;
        }
    }

    /// `BlockTileGlass.shouldDisplayFluidOverlay`: glass shows the fluid it holds over itself.
    fn should_display_fluid_overlay(
        &self,
        _host: &dyn ClientHost,
        event: &mut ShouldDisplayFluidOverlayEvent,
    ) {
        if matches!(self.kind, PrefabKind::Glass) {
            event.overlay = true;
        }
    }

    /// `IStateFluidLoggable.canPlaceLiquid`: a fluid-loggable block accepts water or lava while
    /// its fluid value is empty.
    fn can_place_liquid(
        &self,
        level: LevelSide<'_>,
        event: &mut CanPlaceLiquidEvent,
    ) -> Option<bool> {
        let fluid = self.fluid.as_ref()?;
        let host: &dyn LevelHost = match &level {
            LevelSide::Client(client) => *client,
            LevelSide::Server(server) => *server,
        };
        let states = host.block_states();
        let value = event
            .state
            .property(&states, fluid.property)
            .inspect_err(|error| log::error!("reading fluid property: {error:?}"))
            .ok()?;
        Some(fluid.can_place_liquid(value, event.fluid))
    }

    /// `IStateFluidLoggable.placeLiquid`: write the fluid value and schedule its tick.
    fn place_liquid(
        &self,
        level: &mut dyn LevelWriteHost,
        event: &mut PlaceLiquidEvent,
    ) -> Option<bool> {
        let fluid = self.fluid.as_ref()?;
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let value = fluid.value_for(event.fluid.fluid)?;
        let states = level.block_states();
        if !fluid.can_place_liquid(
            event
                .state
                .property(&states, fluid.property)
                .inspect_err(|error| log::error!("reading placed fluid property: {error:?}"))
                .ok()?,
            event.fluid.fluid,
        ) {
            return Some(false);
        }
        level
            .set_block_property(
                pos,
                fluid.property,
                value,
                mod_api::BlockUpdateFlags::NEIGHBORS | mod_api::BlockUpdateFlags::CLIENTS,
            )
            .then_some(true)
    }

    /// `BlockMekanism.hasAnalogOutputSignal`: only a comparator block has one.
    fn has_analog_output(&self, _level: &dyn LevelHost, event: &mut HasAnalogOutputEvent) {
        if self.attributes.has::<AttributeComparator>() {
            event.output = true;
        }
    }

    /// `BlockMekanism.getAnalogOutputSignal`: the tile's own comparator level.
    fn analog_output(&self, level: &mut dyn LevelRandomHost, event: &mut AnalogOutputEvent) {
        if !self.attributes.has::<AttributeComparator>() {
            return;
        }
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        if !self.tile.supports_comparator() {
            return;
        }
        if let Some(output) = self.tile.comparator_output(level, pos) {
            event.output = output;
        }
    }

    /// `BlockTile.getSignal` and `getDirectSignal`: the tile's own level when its class answers one
    /// (`TileEntityQIORedstoneAdapter.getRedstoneLevel`), else the block's redstone emitter.
    fn block_signal(&self, level: &dyn LevelHost, event: &mut BlockSignalEvent) {
        // `BlockTile.getSignal` only consults a block that declares an emitter.
        let Some(emitter) = self.attributes.get::<AttributeRedstoneEmitter>() else {
            return;
        };
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let side = if event.direct {
            None
        } else {
            Some(event.face.opposite())
        };
        // A tile whose class answers a signal of its own comes first
        // (`TileEntityQIORedstoneAdapter.getRedstoneLevel`); the attribute's closure is the
        // fallback for a tile that is not loaded or has none.
        if let Some(signal) = self.tile.redstone_level(level, pos, side) {
            event.signal = signal;
            return;
        }
        let Some(tile) = level.block_entity(pos) else {
            return;
        };
        event.signal = (emitter.redstone_level)(level, tile, side);
    }

    /// `BlockTile.isSignalSource`: a block with a redstone emitter is one.
    fn is_signal_source(&self, _level: &dyn LevelHost, event: &mut IsSignalSourceEvent) {
        if self.attributes.has::<AttributeRedstoneEmitter>() {
            event.source = true;
        }
    }

    /// `BlockTile.shouldRedstoneWireConnectTo`: the emitter's own rule, which reads the state's
    /// facing through the level it is handed.
    fn should_redstone_wire_connect_to(
        &self,
        level: &dyn LevelHost,
        event: &mut ShouldRedstoneWireConnectToEvent,
    ) {
        if let Some(emitter) = self.attributes.get::<AttributeRedstoneEmitter>() {
            event.connected = (emitter.can_wire_connect)(level, event.state, event.direction);
        }
    }

    /// `BlockMekanism.getDestroyProgress`: a player who may not access the block cannot break it,
    /// and a radioactive one takes five times as long.
    fn destroy_progress(
        &self,
        host: HostSide<'_>,
        event: &mut DestroyProgressEvent,
    ) -> Option<f32> {
        let HostSide::Server(server) = host else {
            return None;
        };
        let player = event.player;
        let level = player.level(server)?;
        let pos = BlockPos::new(event.pos[0], event.pos[1], event.pos[2]);
        if !mekanism_security::security::block::can_access(server, player, level, pos) {
            return Some(0.0);
        }
        if is_radiation_enabled() && self.tile.radiation_scale(server, level, event.pos) > 0.0 {
            // The tile holds something radioactive: slow the dig down by five.
            let base = player.destroy_progress(server, level, event.pos, event.state)?;
            return Some(base / 5.0);
        }
        None
    }

    /// `BlockMekanism.setPlacedBy`: place the bounding cells and claim an unowned machine for the
    /// player who placed it.
    fn set_placed_by(&self, host: &mut dyn ServerHost, event: &mut SetPlacedByEvent<'_>) {
        let pos = BlockPos::new(event.pos[0], event.pos[1], event.pos[2]);
        if let (Some(bounding), Some(tiles)) = (self.attributes.bounding(), &self.bounding_tiles) {
            bounding.place_bounding_blocks(host, event.level, pos, event.state, tiles.as_ref());
        }
        if let Some(placer) = event.placer
            && let Some(owner) = placer.uuid(host)
            && self.tile.owner(host, event.level, event.pos).is_none()
        {
            self.tile.set_owner(host, event.level, event.pos, owner);
        }
    }

    /// `BlockMekanism.onBlockExploded`: a multiblock controller's blast melts the multiblock.
    fn on_block_exploded(&self, host: &mut dyn ServerHost, event: &mut OnBlockExplodedEvent<'_>) {
        if !self.multiblock {
            return;
        }
        let Some(dimension) = mod_api::__private::dimension_id(event.explosion.dimension) else {
            return;
        };
        let Some(level) = host.level(dimension) else {
            return;
        };
        self.tile
            .multiblock_meltdown(host, level, [event.pos.x, event.pos.y, event.pos.z]);
    }

    /// `BlockMekanism.affectNeighborsAfterRemoval`: remove the machine's bounding cells and
    /// notify comparators.
    fn affect_neighbors_after_removal(
        &self,
        _level: &dyn LevelHost,
        event: &mut AffectNeighborsAfterRemovalEvent<'_>,
    ) {
        // Removing the bounding cells needs a level writer, which this collect hook does not
        // lend; C3 removes them from the block entity's removal (see docs/gaps/port-c1.md).
        if self.attributes.has::<AttributeComparator>() {
            event.updates.push(NeighbourUpdate::OutputSignal);
        }
    }

    /// `BlockMekanism.getCloneItemStack`: copy the machine's components onto the picked block.
    fn clone_item_stack(
        &self,
        host: &dyn Host,
        event: &mut CloneItemStackEvent<'_>,
    ) -> Option<ItemStack> {
        if !event.include_data
            && !mekanism_config::MekanismConfig::local()
                .copy_block_data
                .get_or_default()
        {
            return None;
        }
        let item = host.block_item(event.state.block())?;
        let mut stack = ItemStack::of(item);
        let level = host.level(&event.dimension.key().to_string())?;
        self.tile
            .copy_components(
                host,
                level,
                [event.pos.x, event.pos.y, event.pos.z],
                &mut stack,
            )
            .then_some(stack)
    }

    /// `BlockMekanism.animateTick`: the machine's particle effect while active, and the ambient
    /// radiation of a radioactive tile.
    fn animate_tick(&self, host: &mut dyn ClientHost, event: &mut AnimateTickEvent<'_>) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        if let (Some(particle), true) = (&self.radiation_particle, is_radiation_enabled()) {
            let count = self.tile.radiation_particle_count(host, event.level, pos);
            if count > 0 {
                let count = event.random.next_int_bound(count);
                for _ in 0..count {
                    let rand_x = f64::from(event.pos.x) - 0.1 + event.random.next_double() * 1.2;
                    let rand_y = f64::from(event.pos.y) - 0.1 + event.random.next_double() * 1.2;
                    let rand_z = f64::from(event.pos.z) - 0.1 + event.random.next_double() * 1.2;
                    host.add_particle(particle, [rand_x, rand_y, rand_z], [0.0, 0.0, 0.0]);
                }
            }
        }
        if !mekanism_config::MekanismConfig::client()
            .machine_effects
            .get_or_default()
        {
            return;
        }
        let Some(effects) = self.attributes.get::<AttributeParticleFX>() else {
            return;
        };
        if !self.attributes.is_active(&*host, event.state) {
            return;
        }
        let facing = self.attributes.facing(&*host, event.state);
        let center = [
            f64::from(event.pos.x) + 0.5,
            f64::from(event.pos.y) + 0.5,
            f64::from(event.pos.z) + 0.5,
        ];
        for function in effects.particle_functions() {
            let particle = function(event.random);
            let offset = match facing {
                Some(Direction::West) => {
                    crate::shapes::rotate_y(particle.pos, std::f64::consts::FRAC_PI_2)
                }
                Some(Direction::East) => {
                    crate::shapes::rotate_y(particle.pos, -std::f64::consts::FRAC_PI_2)
                }
                Some(Direction::North) => {
                    crate::shapes::rotate_y(particle.pos, std::f64::consts::PI)
                }
                _ => particle.pos,
            };
            let at = [
                offset[0] + center[0],
                offset[1] + center[1],
                offset[2] + center[2],
            ];
            host.add_particle(&particle.kind, at, [0.0, 0.0, 0.0]);
        }
    }

    /// `BlockMekanism.getStateForPlacement`: each state attribute's placement answer, then the
    /// fluid in the placement cell.
    fn state_for_placement(
        &self,
        level: LevelSide<'_>,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let host: &dyn LevelHost = match &level {
            LevelSide::Client(client) => *client,
            LevelSide::Server(server) => *server,
        };
        let values = crate::states::placement_values(
            &self.attributes,
            host,
            event.context,
            self.fluid.as_ref(),
            false,
        );
        if values.is_empty() {
            return None;
        }
        Some(crate::states::apply_values(host, event.state, &values))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::{ItemsHost, PlayersHost};
    use mod_api::{Identifier, testing::FakeHost};

    #[test]
    fn unavailable_clicked_block_refuses_dismantling_without_drops_or_message() {
        let mut host = FakeHost::new();
        let level = host.level.level();
        host.players.join(7, 1, level);
        let player = host.player(7).unwrap();
        let wrench = Identifier::parse("mekanism:configurator").unwrap();
        host.registries.resolve_items([wrench.clone()]).unwrap();
        let stack = ItemStack::of(host.item_key(&wrench).unwrap());
        let clicked_state = LevelHost::block_state(&host, [0; 3]).unwrap();
        let pos = [4, 0, 0];
        assert_eq!(level.block_state(&host, pos), None);
        assert_eq!(
            dismantle_with_wrench(&mut host, level, pos, clicked_state, player, &stack),
            InteractionResult::Fail
        );
        let player = host.players.get(7).unwrap();
        assert!(player.action_bar.is_empty());
        assert!(player.given.is_empty());
        assert!(player.slots.is_empty());
    }
}
