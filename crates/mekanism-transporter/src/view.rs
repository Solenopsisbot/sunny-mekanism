// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the pathfinder asks of the world, as traits package E6 implements.
//!
//! Mekanism's `TransporterPathfinder` reads four things it does not own: a
//! `LogisticalTransporterBase`'s path-facing answers (`getColor`, `getConnectionType`,
//! `canConnect`, `canEmitTo`, `canConnectMutual`, `getCost`), the `InventoryNetwork`'s
//! transmitter lookup and acceptor list, the level's item handlers, and `TransporterUtils.canInsert`.
//! The first is [`Transporter`], the second [`TransporterNetwork`], the third arrives through it as
//! [`AcceptorSite`], and the fourth is [`DestChecker`].
//!
//! Keeping them traits is what lets this crate hold the search and hold no tiles: package E6's
//! block entity and network implement them, and the whole pathfinder is unit-tested against small
//! hand-built implementations.

use mekanism_api::text::EnumColor;
use mekanism_inventory::transit::AdvancedTransportEjector;
use mekanism_transmitters::Mode;
use mod_api::{Direction, HostTransaction, ItemResource, LevelRef, ResourceHandler, ServerHost};
use std::sync::OnceLock;

/// One logistical transporter's answers to the path search
/// (`LogisticalTransporterBase` + `Transmitter`, the half a path reads).
pub trait Transporter {
    /// Its packed world position (`Transmitter#getWorldPositionLong`).
    fn world_position_long(&self) -> i64;

    /// Its colour, `None` for uncoloured (`LogisticalTransporter.getColor`).
    fn color(&self) -> Option<EnumColor>;

    /// The mode of one side (`Transmitter.getConnectionTypeRaw`, as [`Mode`]).
    fn connection_type(&self, side: Direction) -> Mode;

    /// `Transmitter.canConnect`: the side is not `NONE`.
    fn can_connect(&self, side: Direction) -> bool {
        self.connection_type(side).can_connect()
    }

    /// `LogisticalTransporterBase.canEmitTo`: connected, and the side may send.
    fn can_emit_to(&self, side: Direction) -> bool {
        self.can_connect(side) && self.connection_type(side).can_send_to()
    }

    /// `Transmitter.canConnectMutual(side, other)`: this side accepts, and the other transmitter
    /// (when there is one) accepts the opposite side.
    fn can_connect_mutual(&self, side: Direction, other: Option<&dyn Transporter>) -> bool {
        self.can_connect(side) && other.is_none_or(|other| other.can_connect(side.opposite()))
    }

    /// `LogisticalTransporterBase.getCost`: the A\* cost of stepping through this transmitter,
    /// `TransporterTier.ULTIMATE.getSpeed() / getSpeed()`, or 1000 for a restrictive one.
    fn cost(&self) -> f64;
}

/// One item acceptor of a network, as the path search sees it: the handler one side of one
/// position exposes (`InventoryNetwork`'s acceptor cache entry, one `Direction` of the map).
pub struct AcceptorSite<'a> {
    /// The packed position of the acceptor (`AcceptorData.location`).
    pub pos: i64,
    /// The side of it the network connects on (`Map.Entry<Direction, ResourceHandler>`'s key).
    pub side: Direction,
    /// Its item handler on that side.
    pub handler: &'a dyn ResourceHandler<ItemResource>,
}

/// A transmitter network, as the path search walks it (`InventoryNetwork`).
pub trait TransporterNetwork {
    /// The transmitter at a packed position, if the network has one there
    /// (`InventoryNetwork.getTransmitter(long)`).
    fn transmitter(&self, pos: i64) -> Option<&dyn Transporter>;

    /// The level the network lives in (`DynamicNetwork.getWorld`).
    fn level(&self) -> LevelRef;

    /// Offers every item acceptor of the network, side by side, to `visit`
    /// (`InventoryNetwork.calculateAcceptors`'s walk of `acceptorCache.getAcceptorFastIterator`).
    ///
    /// `color` is the colour of the stack that is being routed: an acceptor whose own side
    /// configuration has a strict input colour that does not match it must not be offered
    /// (`InventoryNetwork.calculateAcceptors`, the `ISideConfiguration` check). The caller applies
    /// no other acceptor rule, so an implementation is free to skip sites it knows are useless.
    fn visit_acceptors(
        &mut self,
        host: &mut dyn ServerHost,
        color: Option<EnumColor>,
        visit: &mut dyn FnMut(&mut dyn ServerHost, AcceptorSite<'_>),
    );

    /// The item handler the acceptor at `pos` exposes on `side`, when the network's acceptor cache
    /// still has one (`InventoryNetwork.getCachedAcceptor`), for inserting into a destination that
    /// a stack has reached.
    fn acceptor(
        &mut self,
        host: &mut dyn ServerHost,
        pos: i64,
        side: Direction,
    ) -> Option<&dyn ResourceHandler<ItemResource>>;

    /// This network's id, the key its cached paths are kept under (`InventoryNetwork.getUUID`,
    /// which the path cache keys on; here the network's [`NetId`](mekanism_transmitters::NetId)).
    fn id(&self) -> mekanism_transmitters::NetId;
}

/// `TransporterUtils.canInsert`: whether `amount` of `item` would go into the item handler on
/// `side` of the block at `pos` right now.
///
/// The default implementation is the part that needs no tile: the [`mod_api::ITEMS`] capability on
/// `side.opposite()`, simulated. Package E6 overrides it to add the two tile-shaped branches —
/// `force` and an `IAdvancedTransportEjector` (`canSendHome`), and a strict input colour on an
/// `ISideConfiguration`.
pub trait DestChecker {
    /// Mekanism's `TransporterUtils.canInsert(level, pos, tile, color, itemType, itemAmount, side, force, tx)`.
    #[allow(clippy::too_many_arguments)]
    fn can_insert(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: i64,
        side: Direction,
        color: Option<EnumColor>,
        item: Option<&ItemResource>,
        amount: i32,
        force: bool,
        tx: &mod_api::TransactionContext,
    ) -> bool;
}

/// The tile-free half of [`DestChecker`]: a simulated insert into the neighbour's item handler.
///
/// `item_amount == 0` is "nothing to insert", which Mekanism answers `true`
/// (`TransporterUtils.canInsert`).
pub fn can_insert_into_handler(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: i64,
    side: Direction,
    item: Option<&ItemResource>,
    amount: i32,
    tx: &mod_api::TransactionContext,
) -> bool {
    if amount == 0 {
        return true;
    }
    let Some(item) = item else {
        return false;
    };
    if amount < 0 {
        return false;
    }
    let at = mod_api::BlockPos::unpack(pos);
    let target = [at.x, at.y, at.z];
    let Some(handler) = level.capability(host, &mod_api::ITEMS, target, Some(side.opposite()))
    else {
        return false;
    };
    // The simulation must roll back whether or not it fits, so the answer is carried out as an
    // aborted transaction: nothing the handler wrote survives. `tx` is the caller's transaction
    // the probe joins, exactly as `Transaction.open(transaction)` does in Mekanism.
    if !host.transaction_matches(Some(tx)) {
        log::error!("Invalid transporter insertion probe transaction");
        return false;
    }
    let asked = amount as u32;
    match host.transaction(|host, sim| {
        Err::<(), _>(
            handler
                .insert(host, sim, item, asked)
                .map(|inserted| inserted > 0),
        )
    }) {
        Err(mod_api::TransactionError::Aborted(Ok(accepts))) => accepts,
        Err(error) => {
            log::error!("Transporter insertion probe failed: {error:?}");
            false
        }
        Ok(()) => false,
    }
}

/// What an acceptor's block entity says that its item handler does not.
///
/// Mekanism reads two tile-shaped facts of a destination before it routes to it, and both are
/// properties of the block entity rather than of its item handler:
///
/// - `TransporterUtils.canInsert`'s strict-input colour (`TransporterUtils.java:91-97`):
///   `ISideConfiguration.getEjector().hasStrictInput()` and the face's `getInputColor`, which
///   `InventoryNetwork.calculateAcceptors` (`InventoryNetwork.java:88-96`) applies before it even
///   asks the handler what fits.
/// - `TransporterUtils.canInsert`'s forced branch (`:88-89`) and `TransitRequest.addToInventory`'s
///   (`TransitRequest.java:100-102`): `IAdvancedTransportEjector.canSendHome`/`sendHome`, which a
///   logistical sorter answers from the inventory behind it
///   (`TileEntityLogisticalSorter.java:269-282`).
///
/// This crate may ask both of any block, but only the core knows what a machine's side
/// configuration and a sorter are, so the core installs one of these at startup.
pub trait AcceptorProbe: Send + Sync {
    /// The strict input colour of the face `side` of the block at `pos`, in the stack's colour
    /// terms (`EnumColor`), or `None` when the block has no strict input on that face or that face
    /// takes any colour (`TransporterUtils.java:91-97`).
    ///
    /// `side` is the face of the acceptor the network connects on, the side
    /// [`crate::view::AcceptorSite::side`]'s opposite.
    fn strict_input_colour(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: i64,
        side: Direction,
    ) -> Option<EnumColor>;

    /// The block at `pos` as an `IAdvancedTransportEjector`, when it is one
    /// (`WorldUtils.getTileEntity(level, pos) instanceof IAdvancedTransportEjector`).
    fn ejector(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: i64,
    ) -> Option<Box<dyn AdvancedTransportEjector>>;
}

/// The installed [`AcceptorProbe`], read by every search and delivery.
static PROBE: OnceLock<&'static dyn AcceptorProbe> = OnceLock::new();

/// Installs the core's probe, once, at startup. Answers whether this call installed it.
pub fn install_acceptor_probe(probe: &'static dyn AcceptorProbe) -> bool {
    match PROBE.set(probe) {
        Ok(()) => true,
        Err(_) => {
            log::error!("An acceptor probe is already installed");
            false
        }
    }
}

/// The installed probe, if the core installed one.
pub fn acceptor_probe() -> Option<&'static dyn AcceptorProbe> {
    PROBE.get().copied()
}
