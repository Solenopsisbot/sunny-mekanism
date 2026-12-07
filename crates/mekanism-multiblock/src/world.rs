// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the framework reads of the level and of the other block entities.
//!
//! Java's formation protocol runs against a `BlockGetter` plus a `Long2ObjectMap<ChunkAccess>`
//! (the chunk cache it fills while it walks), and against the block entities themselves through
//! `WorldUtils.getTileEntity`. The port keeps the same information behind one trait so that the
//! framework never reaches into the game, and so that a test can hand it a grid:
//!
//! ```ignore
//! let world = GridWorld::new("minecraft:air")
//!     .with_block((1, 0, 1), CASING)
//!     .with_controller((0, 0, 0), TANK);
//! let mut store = StructureStore::new();
//! store.reset(&world, BlockPos::new(0, 0, 0), Some(TANK));
//! ```
//!
//! Every read is a loaded-chunk read that never loads or generates: a position in an unloaded
//! chunk answers `None`, exactly as `WorldUtils.getBlockState` answers an empty `Optional` for one.
//! The chunk map Java threads through validation is therefore not needed: the port's
//! [`StructureWorld`] answers `None` for what Java's map would have left empty, and validation is
//! `O(volume)` reads either way.

use mod_api::{
    BlockEntityRef, BlockPos, BlockState, Direction, Host, HostBlockStates, LevelRef, Text,
};

/// One of Mekanism's multiblock type ids (`mekanism:dynamic_tank`, `mekanism:induction_matrix`, …).
///
/// Java's `MultiblockType` holds the id plus three factories; the port keeps the id (it is what
/// [`MultiblockManager`](crate::manager::MultiblockManager) is keyed by and what the attachment
/// name is built from) and takes the factories from
/// [`MultiblockKind`](crate::manager::MultiblockKind), which package E9 implements once per type.
/// A pair of static strings, so it is `Copy` and costs nothing to pass on a tick path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MultiblockType {
    namespace: &'static str,
    path: &'static str,
}

impl MultiblockType {
    /// The type id `namespace:path` (`MekanismMultiblocks`'s `Identifier.fromNamespaceAndPath`).
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self { namespace, path }
    }

    /// The namespace half of the id.
    pub const fn namespace(self) -> &'static str {
        self.namespace
    }

    /// The path half of the id (`dynamic_tank`, `induction_matrix`, …).
    pub const fn path(self) -> &'static str {
        self.path
    }

    /// The id as `namespace:path`.
    pub fn id(self) -> String {
        format!("{}:{}", self.namespace, self.path)
    }

    /// The attachment name the manager is saved under (`"multiblock/" + id.getPath()`,
    /// `MekanismMultiblockRegistry.registerMultiblock`).
    pub fn attachment_name(self) -> String {
        format!("multiblock/{}", self.path)
    }
}

/// What kind of multiblock node a block entity is (`IMultiblock`, `IStructuralMultiblock`, or one
/// of the two kinds of inner block).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// `IMultiblock` / `TileEntityMultiblock`: a controller that can form and master the structure.
    Controller,
    /// `IStructuralMultiblock` / `TileEntityStructuralMultiblock`: joins a structure without being
    /// its controller (structural glass).
    Structural,
    /// `IInternalMultiblock` / `TileEntityInternalMultiblock`: the structure's parts (induction
    /// cells and providers, superheating elements, SPS coils). Not a node in the merge sense.
    Internal,
}

/// What [`StructureWorld::node`] answers about one position: the part of a block entity the
/// framework needs, read without borrowing the entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeInfo {
    /// Which of the three kinds the block entity is.
    pub kind: NodeKind,
    /// A controller's multiblock type (`IMultiblock.getMultiblockType`); `None` for a structural or
    /// inner node.
    pub multiblock_type: Option<MultiblockType>,
    /// `IMultiblock.canBeMaster`: only the thermal evaporation controller may master its plant, so
    /// its casings answer `false`.
    pub can_be_master: bool,
    /// `IMultiblock.getCacheID`: the multiblock cache id this block entity remembers, so a
    /// re-forming structure can pick its saved contents back up.
    pub cache_id: Option<u128>,
}

impl NodeInfo {
    /// A controller node of `multiblock_type`.
    pub const fn controller(multiblock_type: MultiblockType, can_be_master: bool) -> Self {
        Self {
            kind: NodeKind::Controller,
            multiblock_type: Some(multiblock_type),
            can_be_master,
            cache_id: None,
        }
    }

    /// A structural node.
    pub const fn structural() -> Self {
        Self {
            kind: NodeKind::Structural,
            multiblock_type: None,
            can_be_master: false,
            cache_id: None,
        }
    }

    /// An inner node.
    pub const fn internal() -> Self {
        Self {
            kind: NodeKind::Internal,
            multiblock_type: None,
            can_be_master: false,
            cache_id: None,
        }
    }

    /// The controller's multiblock type, for a controller node.
    pub const fn multiblock_type(&self) -> Option<MultiblockType> {
        self.multiblock_type
    }

    /// Whether this node is a controller (`IMultiblock`).
    pub const fn is_controller(&self) -> bool {
        matches!(self.kind, NodeKind::Controller)
    }

    /// Whether this node is structural (`IStructuralMultiblock`).
    pub const fn is_structural(&self) -> bool {
        matches!(self.kind, NodeKind::Structural)
    }
}

/// The framework's read of the level and its block entities.
///
/// Package E9 implements it over `&dyn Host`/`&dyn ServerHost` plus its Parts; this crate's tests
/// implement it over a grid of positions. All reads are of loaded chunks and never load one.
pub trait StructureWorld {
    /// The host that owns the block entities returned by this world.
    fn host(&self) -> &dyn mod_api::Host;

    /// The block state at `pos` (`WorldUtils.getBlockState`): `None` for an unloaded chunk or a `y`
    /// outside the world.
    fn block_state(&self, pos: BlockPos) -> Option<BlockState>;

    /// Whether `state` is air (`BlockState.isAir`).
    fn is_air(&self, state: BlockState) -> bool;

    /// The block entity at `pos`, as an opaque handle (`WorldUtils.getTileEntity`).
    fn block_entity(&self, pos: BlockPos) -> Option<BlockEntityRef>;

    /// What kind of multiblock node the block entity at `pos` is, or `None` when it is not one.
    fn node(&self, pos: BlockPos) -> Option<NodeInfo>;

    /// The block's name, as the invalid-frame message shows it (`state.getBlock().getName()`).
    ///
    /// E9 answers it from the block registry, so a Mekanism block's own translation key is used;
    /// the default names a vanilla state from its block id.
    fn block_name(&self, state: BlockState) -> Option<Text> {
        Some(Text::literal(format!("{:?}", state)))
    }

    /// `IStructuralMultiblock.canInterface(multiblockType)`: whether the structural block entity at
    /// `pos` accepts a structure of that type (`TileEntityStructuralGlass` refuses reactor types).
    fn can_interface(&self, _pos: BlockPos, _multiblock_type: Option<MultiblockType>) -> bool {
        true
    }
}

/// Lends the world only during reads. Cache updates can then use the same server host mutably.
pub trait WorldSource {
    fn read<R>(&self, host: &dyn Host, read: impl FnOnce(&dyn StructureWorld) -> R) -> R;
}

impl<W: StructureWorld> WorldSource for W {
    fn read<R>(&self, _: &dyn Host, read: impl FnOnce(&dyn StructureWorld) -> R) -> R {
        read(self)
    }
}

/// The level and its participating block entities. The same adapter serves core and generator kinds.
pub struct LevelWorld<'a> {
    pub level: LevelRef,
    pub nodes: &'a dyn NodeLookup,
}

pub trait NodeLookup {
    fn node(&self, entity: BlockEntityRef) -> Option<NodeInfo>;
    fn can_interface(&self, entity: BlockEntityRef, kind: Option<MultiblockType>) -> bool;
}

struct LiveWorld<'a> {
    source: &'a LevelWorld<'a>,
    host: &'a dyn Host,
}

impl WorldSource for LevelWorld<'_> {
    fn read<R>(&self, host: &dyn Host, read: impl FnOnce(&dyn StructureWorld) -> R) -> R {
        read(&LiveWorld { source: self, host })
    }
}

impl StructureWorld for LiveWorld<'_> {
    fn host(&self) -> &dyn Host {
        self.host
    }

    fn block_state(&self, pos: BlockPos) -> Option<BlockState> {
        self.source.level.block_state(self.host, to_array(pos))
    }

    fn is_air(&self, state: BlockState) -> bool {
        self.host.block_states().is_air(state) == Some(true)
    }

    fn block_entity(&self, pos: BlockPos) -> Option<BlockEntityRef> {
        self.host.block_entity(self.source.level, to_array(pos))
    }

    fn node(&self, pos: BlockPos) -> Option<NodeInfo> {
        self.source.nodes.node(self.block_entity(pos)?)
    }

    fn can_interface(&self, pos: BlockPos, kind: Option<MultiblockType>) -> bool {
        self.block_entity(pos)
            .is_some_and(|entity| self.source.nodes.can_interface(entity, kind))
    }

    fn block_name(&self, state: BlockState) -> Option<Text> {
        let id = state.block().id(self.host)?;
        Some(Text::translate(
            format!("block.{}", id.replace([':', '/'], ".")),
            Vec::new(),
        ))
    }
}

/// `pos.relative(direction)`, as `BlockPos` carries it.
pub fn offset(pos: BlockPos, direction: Direction) -> BlockPos {
    let [x, y, z] = direction.normal();
    pos.offset(x, y, z)
}

/// `BlockPos.immutable()`: the port's positions are values, so this is the identity and exists so
/// ported code reads like Mekanism's.
pub const fn immutable(pos: BlockPos) -> BlockPos {
    pos
}

/// A [`BlockPos`] as the mod API's host calls take it.
pub const fn to_array(pos: BlockPos) -> [i32; 3] {
    [pos.x, pos.y, pos.z]
}

/// A host call's `[i32; 3]` as a [`BlockPos`].
pub const fn from_array(pos: [i32; 3]) -> BlockPos {
    BlockPos::new(pos[0], pos[1], pos[2])
}
