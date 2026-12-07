// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One loaded transmitter, as the network graph sees it
//! (`content/network/transmitter/Transmitter.java`'s network-facing half, plus the share
//! `BufferedTransmitter`/`UniversalCable` keep).
//!
//! A cell is per block entity and never outlives it: [`LevelNetworks`](crate::LevelNetworks)
//! builds one when the block entity loads or is placed, and drops it when the block entity
//! unloads or the block goes. Its modes, links, acceptor bits and contents are the tile's saved
//! state, mirrored here so the graph, the split and the emit loop never have to reach into a
//! block entity.
//!
//! # What belongs here, and what does not
//!
//! Here: everything the graph, the emit loop and the split read or write every tick — the six
//! modes, the two bitsets, the share (`amount` of energy/fluid/chemical, a temperature for a
//! conductor), the cell's own capacity and per-tick pull rate, and Mekanism's pull backoff.
//!
//! Not here: redstone sensitivity and power (the link bitset already encodes their effect, and
//! the tile owns the saved flag), the unit upgrades, the colour of a transporter (a block state
//! property, `docs/networks.md` §2.2) and the in-flight item stacks (package E7).

use mekanism_containers::heat::TileHeatHandler;

use crate::kind::{Kind, Mode, TransmissionType};
use crate::net::NetId;
use crate::registry::NONE;
use crate::res::Res;

/// An index into [`LevelNetworks::cells`](crate::LevelNetworks).
pub type CellId = u32;

/// How many sides a block has (`EnumUtils.DIRECTIONS.length`).
pub const SIX: usize = 6;

/// The bit of `side` in a connection or acceptor bitset (`1 << side.ordinal()`).
#[inline]
pub const fn side_bit(side: usize) -> u8 {
    1 << side
}

/// Whether `bits` contains `side` (`Transmitter.connectionMapContainsSide`).
#[inline]
pub const fn contains_side(bits: u8, side: usize) -> bool {
    bits & side_bit(side) != 0
}

/// The position next to `pos` on `side` (`BlockPos.relative(Direction)`).
///
/// `side` is a `Direction` ordinal, so `0..6` in vanilla's `DOWN, UP, NORTH, SOUTH, WEST, EAST`
/// order.
pub fn neighbour(pos: [i32; 3], side: usize) -> [i32; 3] {
    let step = crate::kind::DIRECTIONS[side].normal();
    [
        pos[0].wrapping_add(step[0]),
        pos[1].wrapping_add(step[1]),
        pos[2].wrapping_add(step[2]),
    ]
}

/// The `Direction` ordinal of the side opposite `side` (`Direction.opposite().ordinal()`).
pub const fn opposite_side(side: usize) -> usize {
    side ^ 1
}

/// Per-cell bits of the transient state `Transmitter` keeps in fields
/// (`forceUpdate`, `hasPullSide`, `pullBlocked`) plus the port's own "this cell is going away".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellFlags(u8);

impl CellFlags {
    /// Nothing set.
    pub const NONE: Self = Self(0);
    /// `Transmitter`'s `forceUpdate`: the next server tick runs a full `refreshConnections`, which
    /// is how a placed or reloaded segment connects on its first tick
    /// (`TileEntityTransmitter.onUpdateServer`).
    pub const FORCE_UPDATE: Self = Self(1 << 0);
    /// `hasPullSide`: at least one side is in [`Mode::Pull`], dodging the six-mode scan a PULL
    /// check would otherwise do every tick (`BufferedResourceTransmitter.pullFromAcceptors`).
    pub const HAS_PULL: Self = Self(1 << 1);
    /// `pullBlocked`/`delay`: the pull backoff a transporter sets after a failed pull.
    pub const PULL_BLOCKED: Self = Self(1 << 2);
    /// The cell's block entity is gone (removed, or its chunk unloaded): the registry forgets it
    /// at the next structural pass, which is `Transmitter.isValid()` returning false.
    pub const DEAD: Self = Self(1 << 3);
    /// The tile wants a client update queued (`Transmitter.requestsUpdate`).
    pub const NEEDS_SYNC: Self = Self(1 << 4);

    /// Whether every bit of `other` is set.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Sets the bits of `other`.
    #[inline]
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Clears the bits of `other`.
    #[inline]
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    /// Sets or clears the bits of `other`.
    #[inline]
    pub fn set(&mut self, other: Self, on: bool) {
        if on {
            self.insert(other);
        } else {
            self.remove(other);
        }
    }

    /// The raw bits, for a saved compound or an update tag.
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// From raw bits.
    #[inline]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }
}

/// What a block's type says about its cell, before the tile's own saved state is read into it.
///
/// One per family-tier, built from the block's attributes: the buffer size and pull rate from
/// `CableTier`/`PipeTier`/`TubeTier`. The tiers live in package A7 (`mekanism::tier`), above this
/// crate, so a cell carries the resolved numbers rather than an enum it cannot import.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellSpec {
    /// Its family.
    pub kind: Kind,
    /// The tier ordinal the block was built with, as the tile saves it.
    pub tier: u8,
    /// How much it can hold on its own (`getCapacity`); 0 for a family with no buffer.
    pub capacity: i64,
    /// How much one tick of a PULL side may take in (`getTransferRate`); 0 for no limit.
    pub pull_rate: i64,
}

impl CellSpec {
    /// A buffered family's cell: `capacity` room and `pull_rate` per tick.
    pub const fn buffered(kind: Kind, tier: u8, capacity: i64, pull_rate: i64) -> Self {
        Self {
            kind,
            tier,
            capacity,
            pull_rate,
        }
    }

    /// A thermodynamic conductor's cell: no buffer of its own, and no per-tick rate.
    pub const fn conductor(tier: u8) -> Self {
        Self::buffered(Kind::Heat, tier, 0, 0)
    }
}

/// One loaded transmitter's network-facing state.
pub struct Cell {
    pub(crate) pos: [i32; 3],
    pub(crate) kind: Kind,
    /// `BaseTier`-family ordinal the block was built with (`CableTier`/`PipeTier`/...), saved as
    /// the tier the tile reports.
    pub(crate) tier: u8,
    /// The network this cell is in, or [`NONE`] while it is an orphan (`Transmitter.theNetwork`).
    pub(crate) net: NetId,
    /// The six connection modes, by `Direction` ordinal (`Transmitter.connectionTypes`).
    pub(crate) mode: [Mode; SIX],
    /// The sides that reach another transmitter of the same family
    /// (`Transmitter.currentTransmitterConnections`).
    pub(crate) links: u8,
    /// The sides that reach an acceptor (`AcceptorCache.currentAcceptorConnections`).
    pub(crate) acceptors: u8,
    pub(crate) flags: CellFlags,
    /// This cell's part of the network's contents: joules, millibuckets of fluid, or millibuckets
    /// of chemical. Zero for a conductor or a transporter.
    pub(crate) amount: i64,
    /// The identity of [`amount`](Self::amount), set exactly while it is non-empty
    /// (`LargeResourceStack.resource()`), for a pipe or a tube.
    pub(crate) res: Option<Res>,
    /// A conductor's own heat step, which its tile owns (`ITileHeatHandler`, ported as
    /// [`TileHeatHandler`]): the capacitor, its tier's thermal constants, the ambient cache and
    /// the neighbours it exchanges heat with.
    pub(crate) conductor: Option<Box<dyn TileHeatHandler>>,
    /// What this cell alone can hold (`getCapacity` from the block's tier).
    pub(crate) capacity: i64,
    /// How much one tick of a PULL side may take in (`PipeTier.getTransferRate`/
    /// `TubeTier.getTransferRate`); 0 for a family with no per-tick limit (cables).
    pub(crate) pull_rate: i64,
    /// `Transmitter.pullDelay`/`delay`: ticks before a transporter tries pulling again.
    pub(crate) pull_delay: u8,
    /// `Transmitter.pullBackoff`: the exponential backoff a failed pull grows to at most 40 ticks.
    pub(crate) pull_backoff: u8,
    /// The block entity generation this cell was built from, so a cell that outlived its tile can
    /// be told apart from a fresh one at the same position.
    pub(crate) generation: u64,
}

impl Cell {
    /// A lone, empty cell of `spec`'s family and tier at `pos`, built from the block entity whose
    /// generation is `generation` — an orphan until the registry finds it a network.
    pub fn new(pos: [i32; 3], spec: CellSpec, generation: u64) -> Self {
        Self {
            pos,
            kind: spec.kind,
            tier: spec.tier,
            net: NONE,
            mode: [Mode::Normal; SIX],
            links: 0,
            acceptors: 0,
            flags: CellFlags::FORCE_UPDATE,
            amount: 0,
            res: None,
            conductor: None,
            capacity: spec.capacity,
            pull_rate: spec.pull_rate,
            pull_delay: 0,
            pull_backoff: 0,
            generation,
        }
    }

    /// Where it is.
    pub const fn pos(&self) -> [i32; 3] {
        self.pos
    }

    /// Its family.
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// The `TransmissionType` it carries.
    pub const fn transmission_type(&self) -> TransmissionType {
        self.kind.transmission_type()
    }

    /// Its tier ordinal, as the tile saves it.
    pub const fn tier(&self) -> u8 {
        self.tier
    }

    /// The network it is in, or [`NONE`] while orphaned.
    pub const fn net(&self) -> NetId {
        self.net
    }

    /// Whether it is an orphan (`Transmitter.isOrphan`): no network, or waiting to be adopted.
    pub const fn is_orphan(&self) -> bool {
        self.net == NONE
    }

    /// The block entity generation it was built from.
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// The mode of `side` (`Transmitter.getConnectionTypeRaw`).
    pub const fn mode(&self, side: usize) -> Mode {
        self.mode[side]
    }

    /// Sets one side's mode, keeping [`CellFlags::HAS_PULL`] right
    /// (`Transmitter.setConnectionTypeRaw`).
    pub fn set_mode(&mut self, side: usize, mode: Mode) {
        self.mode[side] = mode;
        let any_pull = self.mode.contains(&Mode::Pull);
        self.flags.set(CellFlags::HAS_PULL, any_pull);
    }

    /// The six modes in `Direction` order, as they are saved.
    pub const fn modes(&self) -> &[Mode; SIX] {
        &self.mode
    }

    /// The sides that link another transmitter of the same family.
    pub const fn links(&self) -> u8 {
        self.links
    }

    /// Sets the transmitter-link bitset, answering the sides that just became links
    /// (`Transmitter.refreshConnections`'s diff).
    pub fn set_links(&mut self, links: u8) -> u8 {
        let added = links & !self.links;
        self.links = links;
        added
    }

    /// The sides that reach an acceptor.
    pub const fn acceptors(&self) -> u8 {
        self.acceptors
    }

    /// Sets the acceptor bitset, answering the sides that changed.
    pub fn set_acceptors(&mut self, acceptors: u8) -> u8 {
        let changed = acceptors ^ self.acceptors;
        self.acceptors = acceptors;
        changed
    }

    /// `canConnect(side)`: the side is not [`Mode::None`], and a redstone-disabled transmitter is
    /// handled by the tile (which never sets a link bit for one).
    pub const fn can_connect(&self, side: usize) -> bool {
        self.mode[side].can_connect()
    }

    /// `canConnectToAcceptor(side)`: [`Mode::can_send_to`], the sides this transmitter offers to
    /// the world.
    pub const fn can_connect_to_acceptor(&self, side: usize) -> bool {
        self.mode[side].can_send_to()
    }

    /// Whether the side reaches an acceptor (`AcceptorCache.getCachedAcceptor`'s guard).
    pub const fn has_acceptor(&self, side: usize) -> bool {
        contains_side(self.acceptors, side)
    }

    /// The transient flags.
    pub const fn flags(&self) -> CellFlags {
        self.flags
    }

    /// Sets or clears transient flags.
    pub fn set_flag(&mut self, flag: CellFlags, on: bool) {
        self.flags.set(flag, on);
    }

    /// `Transmitter.setForceUpdate`: run a full connection pass on the next server tick.
    pub fn set_force_update(&mut self) {
        self.flags.insert(CellFlags::FORCE_UPDATE);
    }

    /// Whether a full connection pass is due (`Transmitter.forceUpdate`).
    pub fn take_force_update(&mut self) -> bool {
        let due = self.flags.contains(CellFlags::FORCE_UPDATE);
        self.flags.remove(CellFlags::FORCE_UPDATE);
        due
    }

    /// `hasPullSide`: whether any side pulls.
    pub const fn has_pull(&self) -> bool {
        self.flags.contains(CellFlags::HAS_PULL)
    }

    /// The sides in [`Mode::Pull`], in `Direction` order.
    pub fn pull_sides(&self) -> impl Iterator<Item = usize> + '_ {
        (0..SIX).filter(|side| self.mode[*side] == Mode::Pull)
    }

    /// Its share of the network's contents.
    pub const fn amount(&self) -> i64 {
        self.amount
    }

    /// The identity of its share, when it is non-empty.
    pub fn res(&self) -> Option<&Res> {
        if self.amount > 0 {
            self.res.as_ref()
        } else {
            None
        }
    }

    /// What it can hold on its own (`getCapacity`).
    pub const fn capacity(&self) -> i64 {
        self.capacity
    }

    /// How much room is left in it (`getCapacity() - getShare()`).
    pub const fn needed(&self) -> i64 {
        let room = self.capacity - self.amount;
        if room > 0 { room } else { 0 }
    }

    /// How much one tick of a PULL side may take in (`getTier().getTransferRate`), 0 when the
    /// family has no such limit.
    pub const fn pull_rate(&self) -> i64 {
        self.pull_rate
    }

    /// `getAvailablePull`: what this cell may pull this tick, capped by its own room and by the
    /// family's rate.
    pub fn available_pull(&self) -> i64 {
        let room = self.needed();
        if self.pull_rate <= 0 {
            room
        } else {
            room.min(self.pull_rate)
        }
    }

    /// The conductor's own heat step, for a thermodynamic conductor (`getHeatCapacitor` is the
    /// tile's, which keeps the capacitor and the tier's constants).
    pub fn conductor(&self) -> Option<&dyn TileHeatHandler> {
        self.conductor.as_deref()
    }

    /// Installs the conductor a heat transmitter's tile provides.
    pub fn set_conductor(&mut self, conductor: Box<dyn TileHeatHandler>) {
        self.conductor = Some(conductor);
    }

    /// The ticks left before the next pull attempt (`Transmitter.delay`).
    pub const fn pull_delay(&self) -> u8 {
        self.pull_delay
    }

    /// Sets the pull delay.
    pub fn set_pull_delay(&mut self, delay: u8) {
        self.pull_delay = delay;
    }

    /// The current exponential backoff cap (`Transmitter.pullBackoff`).
    pub const fn pull_backoff(&self) -> u8 {
        self.pull_backoff
    }

    /// Sets the backoff cap.
    pub fn set_pull_backoff(&mut self, backoff: u8) {
        self.pull_backoff = backoff;
    }

    /// Whether the cell's block entity is gone and it must be dropped at the next structural pass.
    pub const fn is_dead(&self) -> bool {
        self.flags.contains(CellFlags::DEAD)
    }

    /// Marks the cell's block entity gone (removal, or a chunk that unloaded).
    pub fn kill(&mut self) {
        self.flags.insert(CellFlags::DEAD);
    }

    /// Sets the share of a cell that has no identity of its own (energy), or takes an identity-less
    /// amount down. A resource cell's share is set with [`set_share`](Self::set_share), which sets
    /// the two together, as `LargeResourceStack` keeps them.
    pub(crate) fn set_amount(&mut self, amount: i64) {
        self.amount = amount.max(0);
        if self.amount == 0 {
            self.res = None;
        }
    }

    /// Sets the share and its identity together (a load or a transfer).
    pub(crate) fn set_share(&mut self, amount: i64, res: Option<Res>) {
        self.amount = amount.max(0);
        self.res = if self.amount > 0 { res } else { None };
    }
}

/// A cell prints its position, family and share; the conductor is a tile object it merely lends,
/// so it prints as present or absent.
impl std::fmt::Debug for Cell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cell")
            .field("pos", &self.pos)
            .field("kind", &self.kind)
            .field("tier", &self.tier)
            .field("net", &self.net)
            .field("mode", &self.mode)
            .field("links", &self.links)
            .field("acceptors", &self.acceptors)
            .field("flags", &self.flags)
            .field("amount", &self.amount)
            .field("res", &self.res)
            .field("capacity", &self.capacity)
            .field("pull_rate", &self.pull_rate)
            .field("conductor", &self.conductor.is_some())
            .field("generation", &self.generation)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cable() -> Cell {
        Cell::new([0, 64, 0], CellSpec::buffered(Kind::Energy, 0, 8_000, 0), 1)
    }

    #[test]
    fn neighbours_follow_vanilla_direction_order() {
        // `Direction.values()`: DOWN, UP, NORTH, SOUTH, WEST, EAST.
        let pos = [3, 64, -7];
        assert_eq!(neighbour(pos, 0), [3, 63, -7]);
        assert_eq!(neighbour(pos, 1), [3, 65, -7]);
        assert_eq!(neighbour(pos, 2), [3, 64, -8]);
        assert_eq!(neighbour(pos, 3), [3, 64, -6]);
        assert_eq!(neighbour(pos, 4), [2, 64, -7]);
        assert_eq!(neighbour(pos, 5), [4, 64, -7]);
    }

    #[test]
    fn a_fresh_cell_is_an_orphan_wanting_a_connection_pass() {
        let cell = cable();
        assert!(cell.is_orphan());
        assert_eq!(cell.net(), NONE);
        assert!(cell.flags().contains(CellFlags::FORCE_UPDATE));
        assert_eq!(cell.modes(), &[Mode::Normal; SIX]);
        assert_eq!(cell.capacity(), 8_000);
        assert_eq!(cell.needed(), 8_000);
    }

    /// `Transmitter.canConnectToAcceptor(side)` is `getConnectionTypeRaw(side).canSendTo()`
    /// (`Transmitter.java:376-378`), and `ConnectionType.canSendTo()` is `NORMAL || PUSH`
    /// (`ConnectionType.java:70-72`) while `canAccept()` is `NORMAL || PULL` (`:65-67`). So a PULL
    /// side is one the world may insert into and which offers nothing, and a PUSH side is the
    /// other way round.
    #[test]
    fn modes_track_has_pull_and_permissions() {
        let mut cell = cable();
        cell.set_mode(1, Mode::Pull);
        assert!(cell.has_pull());
        assert_eq!(cell.pull_sides().collect::<Vec<_>>(), vec![1]);
        assert!(cell.mode(1).can_accept(), "a PULL side accepts");
        assert!(
            !cell.can_connect_to_acceptor(1),
            "a PULL side sends nothing to the world"
        );
        assert!(cell.can_connect(1));

        cell.set_mode(1, Mode::Push);
        assert!(!cell.has_pull());
        assert!(!cell.mode(1).can_accept(), "a PUSH side takes nothing");
        assert!(
            cell.can_connect_to_acceptor(1),
            "a PUSH side offers itself to the world"
        );

        cell.set_mode(2, Mode::None);
        assert!(!cell.can_connect(2));
        assert!(!cell.can_connect_to_acceptor(2));
    }

    #[test]
    fn link_and_acceptor_bitsets_report_changes() {
        let mut cell = cable();
        assert_eq!(cell.set_links(0b000101), 0b000101);
        assert_eq!(cell.set_links(0b000111), 0b000010);
        assert_eq!(cell.links(), 0b000111);
        assert_eq!(cell.set_acceptors(0b100000), 0b100000);
        assert_eq!(cell.set_acceptors(0b100001), 0b000001);
        assert!(cell.has_acceptor(0));
        assert!(cell.has_acceptor(5));
        assert!(!cell.has_acceptor(1));
    }

    #[test]
    fn a_share_without_an_identity_is_empty() {
        let mut tube = Cell::new(
            [0, 64, 0],
            CellSpec::buffered(Kind::Chemical, 0, 4_000, 250),
            1,
        );
        tube.set_share(4_000, Some(crate::tests::chemical("mekanism:steam")));
        // Clearing the amount drops the identity, as `LargeResourceStack.resource()` does.
        tube.set_amount(0);
        assert_eq!(tube.amount(), 0);
        assert!(tube.res().is_none());
    }

    #[test]
    fn available_pull_is_the_rate_or_the_room_whichever_is_smaller() {
        let mut pipe = Cell::new(
            [0, 64, 0],
            CellSpec::buffered(Kind::Fluid, 0, 2_000, 250),
            1,
        );
        pipe.set_amount(1_900);
        assert_eq!(pipe.available_pull(), 100);
        pipe.set_amount(0);
        assert_eq!(pipe.available_pull(), 250);
        let mut cable = cable();
        cable.set_amount(7_000);
        assert_eq!(
            cable.available_pull(),
            1_000,
            "cables have no per-tick rate"
        );
    }
}
