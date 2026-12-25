// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a transmitter network tells the client: its scale, the chemical or fluid it carries, and the
//! items in transit through a logistical transporter.
//!
//! Transmitters are package E10's (`common/content/network`, `common/content/transporter`); the
//! payloads are the network registry's only way of updating a client's copy, so they carry the
//! state and nothing else.

use crate::transporter::TransporterStackWire;
use crate::utils;
use mekanism_api::chemical::ChemicalResource;
use mekanism_helpers::math::range3d::Range3D;
use mod_api::{
    BlockPos, IPayloadContext, Identifier, PayloadId, PayloadRegistrar, PayloadSendError,
    ServerHost, ToClient,
};

/// A buffered network's current scale, for its transmitters' flow animation
/// (`PacketNetworkScale`).
#[derive(Clone, Copy, Debug, PartialEq, mod_api::Wire)]
pub struct NetworkScale {
    /// The network's identity (`networkID`).
    pub network_id: u128,
    /// Its current scale (`scale`).
    pub scale: f32,
}

/// The payload's channel (`PacketNetworkScale.TYPE`).
pub const NETWORK_SCALE_ID: &str = "mekanism:network_scale";

/// The chemical a chemical network is carrying (`PacketChemicalNetworkContents`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct ChemicalNetworkContents {
    /// The network's identity (`networkID`).
    pub network_id: u128,
    /// What it now carries (`chemical`).
    pub chemical: Option<ChemicalResource>,
}

/// The payload's channel (`PacketChemicalNetworkContents.TYPE`).
pub const CHEMICAL_NETWORK_ID: &str = "mekanism:chemical_network";

/// The fluid a fluid network is carrying (`PacketFluidNetworkContents`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct FluidNetworkContents {
    /// The network's identity (`networkID`).
    pub network_id: u128,
    /// What it now carries: the fluid's registry id (`fluid`, a `FluidResource`).
    pub fluid: Identifier,
}

/// The payload's channel (`PacketFluidNetworkContents.TYPE`).
pub const FLUID_NETWORK_ID: &str = "mekanism:fluid_network";

/// One transporter's whole set of in-transit stacks at once (`PacketTransporterBatch`).
///
/// The transporter tile is named by its packed position, so a batch that covers every stack is one
/// payload instead of one per stack.
#[derive(Clone, Debug, PartialEq, mod_api::Wire)]
pub struct TransporterBatch {
    /// The transporter's packed block position (`pos`).
    pub pos: i64,
    /// The stack ids that are gone (`deletes`).
    pub deletes: Vec<i32>,
    /// The stacks to add or replace, by id (`updates`).
    pub updates: Vec<(i32, TransporterStackWire)>,
}

/// The payload's channel (`PacketTransporterBatch.TYPE`).
pub const TRANSPORTER_BATCH_ID: &str = "mekanism:transporter_batch";

/// One transporter stack added or replaced (`PacketTransporterSync`).
#[derive(Clone, Debug, PartialEq, mod_api::Wire)]
pub struct TransporterSync {
    /// The transporter's packed block position (`pos`).
    pub pos: i64,
    /// The stack's id (`stackId`).
    pub stack_id: i32,
    /// The stack itself (`stack`).
    pub stack: TransporterStackWire,
}

/// The payload's channel (`PacketTransporterSync.TYPE`).
pub const TRANSPORTER_SYNC_ID: &str = "mekanism:transporter_sync";

payload_token!(
    NETWORK_SCALE_CHANNEL,
    network_scale_channel,
    NetworkScale,
    ToClient
);
payload_token!(
    CHEMICAL_NETWORK_CHANNEL,
    chemical_network_contents_channel,
    ChemicalNetworkContents,
    ToClient
);
payload_token!(
    FLUID_NETWORK_CHANNEL,
    fluid_network_contents_channel,
    FluidNetworkContents,
    ToClient
);
payload_token!(
    TRANSPORTER_BATCH_CHANNEL,
    transporter_batch_channel,
    TransporterBatch,
    ToClient
);
payload_token!(
    TRANSPORTER_SYNC_CHANNEL,
    transporter_sync_channel,
    TransporterSync,
    ToClient
);

/// Registers the five transmitter payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_client_typed::<NetworkScale>(
        PayloadId(NETWORK_SCALE_ID.to_owned()),
        |value, context| dispatch(context, TransmitterUpdate::NetworkScale(value)),
    );
    install_once!(NETWORK_SCALE_CHANNEL, channel);
    let channel = view.play_to_client_typed::<ChemicalNetworkContents>(
        PayloadId(CHEMICAL_NETWORK_ID.to_owned()),
        |value, context| dispatch(context, TransmitterUpdate::ChemicalNetworkContents(value)),
    );
    install_once!(CHEMICAL_NETWORK_CHANNEL, channel);
    let channel = view.play_to_client_typed::<FluidNetworkContents>(
        PayloadId(FLUID_NETWORK_ID.to_owned()),
        |value, context| dispatch(context, TransmitterUpdate::FluidNetworkContents(value)),
    );
    install_once!(FLUID_NETWORK_CHANNEL, channel);
    let channel = view.play_to_client_typed::<TransporterBatch>(
        PayloadId(TRANSPORTER_BATCH_ID.to_owned()),
        |value, context| dispatch(context, TransmitterUpdate::TransporterBatch(value)),
    );
    install_once!(TRANSPORTER_BATCH_CHANNEL, channel);
    let channel = view.play_to_client_typed::<TransporterSync>(
        PayloadId(TRANSPORTER_SYNC_ID.to_owned()),
        |value, context| dispatch(context, TransmitterUpdate::TransporterSync(value)),
    );
    install_once!(TRANSPORTER_SYNC_CHANNEL, channel);
}

/// Sends a transmitter update to the players watching the block entity's chunk
/// (`PacketUtils.sendToAllTracking(message, tile)`).
pub fn send_to_tracking<T>(
    channel: &ToClient<T>,
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    pos: BlockPos,
    value: &T,
) -> Result<u32, PayloadSendError>
where
    T: mod_api::wire::Wire,
{
    utils::send_to_all_tracking(channel, host, level, pos, value)
}

/// Sends one network's fill scale to the players inside its packet range
/// (`Mekanism.onEnergyTransferred` → `PacketUtils.sendToAllTracking(event.network, new
/// PacketNetworkScale(event.network))`, `Mekanism.java:395-398`).
///
/// `range` is the network's `getPacketRange()` as `[x min, z min, x max, z max]` and `view_distance`
/// the server's `PlayerList.getViewDistance()` in chunks, which widens the comparison by that many
/// blocks (`PacketUtils.java:167-173`).
pub fn send_network_scale(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    network_id: u128,
    scale: f32,
    range: [i32; 4],
    view_distance: i32,
) -> Result<u32, PayloadSendError> {
    let Some(channel) = network_scale_channel() else {
        return Ok(0);
    };
    let Some(range) = network_range(level, range) else {
        return Ok(0);
    };
    utils::send_to_network_range(
        channel,
        host,
        &range,
        view_distance,
        &NetworkScale { network_id, scale },
    )
}

/// Sends a chemical network's contents beside its scale (`Mekanism.onChemicalTransferred`:
/// `PacketChemicalNetworkContents(networkID, event.transferType)`, `Mekanism.java:400-406`).
pub fn send_network_chemical(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    network_id: u128,
    chemical: &str,
    range: [i32; 4],
    view_distance: i32,
) -> Result<u32, PayloadSendError> {
    let Some(chemical) = ChemicalResource::parse(chemical) else {
        log::warn!("mekanism: network {network_id} names an unreadable chemical {chemical}");
        return Ok(0);
    };
    let Some(channel) = chemical_network_contents_channel() else {
        return Ok(0);
    };
    let Some(range) = network_range(level, range) else {
        return Ok(0);
    };
    utils::send_to_network_range(
        channel,
        host,
        &range,
        view_distance,
        &ChemicalNetworkContents {
            network_id,
            chemical: Some(chemical),
        },
    )
}

/// Sends a fluid network's contents beside its scale (`Mekanism.onLiquidTransferred`:
/// `PacketFluidNetworkContents(networkID, event.fluidType)`, `Mekanism.java:408-414`).
///
/// The payload carries the fluid's registry id: a `FluidResource` is process-local
/// (`docs/gaps/port-c5.md`). A fluid that is not one id at this position therefore travels as no id
/// at all, which is the one place the payload is narrower than Java's.
pub fn send_network_fluid(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    network_id: u128,
    fluid: &str,
    range: [i32; 4],
    view_distance: i32,
) -> Result<u32, PayloadSendError> {
    let fluid = match Identifier::parse(fluid) {
        Ok(fluid) => fluid,
        Err(error) => {
            log::warn!("mekanism: network {network_id} names an unreadable fluid: {error}");
            return Ok(0);
        }
    };
    let Some(channel) = fluid_network_contents_channel() else {
        return Ok(0);
    };
    let Some(range) = network_range(level, range) else {
        return Ok(0);
    };
    utils::send_to_network_range(
        channel,
        host,
        &range,
        view_distance,
        &FluidNetworkContents { network_id, fluid },
    )
}

/// One network's `getPacketRange()` in the range type the broadcast compares against
/// (`Range3D(minX, minZ, maxX, maxZ, dimension)`), or `None` when the level's dimension cannot be
/// named, in which case nothing is in range.
fn network_range(
    level: mod_api::LevelRef,
    [x_min, z_min, x_max, z_max]: [i32; 4],
) -> Option<Range3D> {
    match Identifier::parse(level.dimension_id()) {
        Ok(dimension) => Some(Range3D::new(x_min, z_min, x_max, z_max, dimension)),
        Err(error) => {
            log::warn!("mekanism: a network in an unnamed dimension: {error}");
            None
        }
    }
}

/// Sends one transporter tile's batch of moved and removed stacks
/// (`LogisticalTransporterBase.onUpdateServer`: `PacketUtils.sendToAllTracking(
/// PacketTransporterBatch.create(pos, deletes, needsSync), getTransmitterTile())`, `:170-184`).
///
/// The batch goes to the players tracking the tile's chunk, as the tile's own update packets do.
pub fn send_transporter_batch(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    pos: i64,
    deletes: Vec<i32>,
    updates: Vec<(i32, TransporterStackWire)>,
) -> Result<u32, PayloadSendError> {
    let Some(channel) = transporter_batch_channel() else {
        return Ok(0);
    };
    send_to_tracking(
        channel,
        host,
        level,
        BlockPos::unpack(pos),
        &TransporterBatch {
            pos,
            deletes,
            updates,
        },
    )
}

/// Sends one stack a transporter emitted (`LogisticalTransporterBase.emitStack`:
/// `PacketUtils.sendToAllTracking(PacketTransporterSync.create(getWorldPositionLong(), stackId,
/// stack), getTransmitterTile())`, `:537-541`).
pub fn send_transporter_sync(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    pos: i64,
    stack_id: i32,
    stack: TransporterStackWire,
) -> Result<u32, PayloadSendError> {
    let Some(channel) = transporter_sync_channel() else {
        return Ok(0);
    };
    send_to_tracking(
        channel,
        host,
        level,
        BlockPos::unpack(pos),
        &TransporterSync {
            pos,
            stack_id,
            stack,
        },
    )
}

/// A decoded update for the client's transmitter registry.
pub enum TransmitterUpdate {
    NetworkScale(NetworkScale),
    ChemicalNetworkContents(ChemicalNetworkContents),
    FluidNetworkContents(FluidNetworkContents),
    TransporterBatch(TransporterBatch),
    TransporterSync(TransporterSync),
}

/// The client consumer installed at setup.
pub trait TransmitterSink: Send + Sync {
    fn apply(
        &self,
        host: &dyn mod_api::ClientHost,
        level: mod_api::LevelRef,
        update: TransmitterUpdate,
    );
}

static SINK: std::sync::OnceLock<&'static dyn TransmitterSink> = std::sync::OnceLock::new();

pub fn install_transmitter_sink(sink: &'static dyn TransmitterSink) -> bool {
    SINK.set(sink).is_ok()
}

fn dispatch(context: &mut dyn IPayloadContext, update: TransmitterUpdate) -> Result<(), String> {
    let player = context.player().map_err(|error| format!("{error:?}"))?;
    let host = context
        .client_host()
        .map_err(|error| format!("{error:?}"))?;
    if let Some(sink) = SINK.get()
        && let Some(level) = player.level(host)
    {
        sink.apply(host, level, update);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `PacketUtils.sendToAllTracking(DynamicBufferedNetwork, ...)` reaches a player whose position
    /// is inside the network's range widened by the server's view distance, and no further
    /// (`PacketUtils.java:167-173`):
    ///
    /// ```java
    /// int radius = playerList.getViewDistance() * 16;
    /// if (playerX + radius + 1.99999 > range.xMin() && range.xMax() + 0.99999 > playerX - radius
    ///     && playerZ + radius + 1.99999 > range.zMin() && range.zMax() + 0.99999 > playerZ - radius)
    /// ```
    ///
    /// A server's `PlayerList` reports 10 chunks by default (`server.properties`'
    /// `view-distance`), so the radius is 160 blocks. A network spanning -8..8 therefore reaches a
    /// player 168 blocks east of 0, because `8 + 0.99999 > 168 - 160`, and not 169; westwards it
    /// reaches -169, because `-169 + 160 + 1.99999 > -8`, and not -170. `z` is the same comparison.
    #[test]
    fn a_networks_range_reaches_one_view_distance_from_its_edges() {
        let range = Range3D::new(
            -8,
            -8,
            8,
            8,
            Identifier::parse("minecraft:overworld").expect("a valid dimension id"),
        );
        let view_distance = 10;
        assert!(utils::in_network_range(&range, view_distance, 0, 0));

        // East: `x_max + 0.99999 > playerX - radius`, so `playerX < 168.99999`.
        assert!(utils::in_network_range(&range, view_distance, 168, 0));
        assert!(!utils::in_network_range(&range, view_distance, 169, 0));
        // West: `playerX + radius + 1.99999 > x_min`, so `playerX > -169.99999`.
        assert!(utils::in_network_range(&range, view_distance, -169, 0));
        assert!(!utils::in_network_range(&range, view_distance, -170, 0));

        // South: the same on z.
        assert!(utils::in_network_range(&range, view_distance, 0, 168));
        assert!(!utils::in_network_range(&range, view_distance, 0, 169));
        // North.
        assert!(utils::in_network_range(&range, view_distance, 0, -169));
        assert!(!utils::in_network_range(&range, view_distance, 0, -170));
    }

    /// Runs `f` with Mekanism's transmitter payloads registered for this test's load.
    ///
    /// A test's registration is its own load with its own token (`payload_token!`'s test half is
    /// per thread), so each test opens its own scope; `register` is the same call the mod's
    /// `Hooks::register` makes.
    fn with_channels<R>(f: impl FnOnce() -> R) -> R {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
        struct Channels;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for Channels {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                register(&mut r.payload_handlers().registrar("1"));
            }
        }
        let mods = || vec![mod_api::ModEntry::new("mekanism", Box::new(Channels))];
        mod_api::testing::with_mods(mods().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods()).unwrap();
            f()
        })
    }

    /// A host with `count` players at the given positions, joined to one level.
    fn host_with(positions: &[(f64, f64)]) -> mekanism_test_host::TestHost {
        use mod_api::prelude::PlayersHost;
        let mut fake = mod_api::testing::FakeHost::new();
        for id in 1..=positions.len() as u32 {
            fake.join(u128::from(id), id);
        }
        let mut host = mekanism_test_host::TestHost::from(fake);
        for (id, (x, z)) in positions.iter().enumerate() {
            let player = host.player(u128::from(id as u32) + 1).expect("a player");
            let entity = player.body(&host).unwrap().entity();
            host.entity_positions.insert(entity, [*x, 64.0, *z]);
        }
        host
    }

    /// `Mekanism.onEnergyTransferred` (`Mekanism.java:395-398`): one `PacketNetworkScale` to every
    /// player in the network's packet range, and nobody outside it.
    ///
    /// The recipients are `a_networks_range_reaches_one_view_distance_from_its_edges`'s: 168 blocks
    /// east is inside, 169 is not; 169 west is inside, 170 is not.
    #[test]
    fn a_network_scale_reaches_the_players_inside_its_packet_range() {
        use mod_api::wire::Reader;
        with_channels(|| {
            let mut host = host_with(&[(0.0, 0.0), (168.0, 0.0), (169.0, 0.0), (-169.0, 0.0)]);
            let level = host.fake.level.level();
            let sent = send_network_scale(&mut host, level, 5, 0.5, [-8, -8, 8, 8], 10);
            assert_eq!(sent, Ok(3), "three of the four players are in range");
            let got: Vec<u128> = host
                .fake
                .payloads
                .iter()
                .map(|record| record.player.uuid())
                .collect();
            assert_eq!(got, vec![1u128, 2, 4]);
            for record in &host.fake.payloads {
                assert_eq!(record.id.0, NETWORK_SCALE_ID);
                assert_eq!(
                    Reader::decode::<NetworkScale>(&record.bytes).expect("the payload decodes"),
                    NetworkScale {
                        network_id: 5,
                        scale: 0.5
                    }
                );
            }
        });
    }

    /// `Mekanism.onChemicalTransferred`/`onLiquidTransferred` (`Mekanism.java:400-414`): the
    /// contents payload names the network and the resource. A resource the payload cannot name
    /// sends nothing.
    #[test]
    fn a_resource_networks_contents_travel_beside_its_scale() {
        use mod_api::wire::Reader;
        with_channels(|| {
            let mut host = host_with(&[(0.0, 0.0)]);
            let level = host.fake.level.level();
            assert_eq!(
                send_network_chemical(&mut host, level, 7, "mekanism:steam", [-8, -8, 8, 8], 10),
                Ok(1)
            );
            assert_eq!(
                send_network_fluid(&mut host, level, 8, "minecraft:water", [-8, -8, 8, 8], 10),
                Ok(1)
            );
            assert_eq!(host.fake.payloads.len(), 2, "one payload each");
            let chemical = &host.fake.payloads[0];
            assert_eq!(chemical.id.0, CHEMICAL_NETWORK_ID);
            assert_eq!(
                Reader::decode::<ChemicalNetworkContents>(&chemical.bytes)
                    .expect("the payload decodes"),
                ChemicalNetworkContents {
                    network_id: 7,
                    chemical: Some(
                        mekanism_api::chemical::ChemicalResource::parse("mekanism:steam")
                            .expect("a chemical")
                    ),
                }
            );
            let fluid = &host.fake.payloads[1];
            assert_eq!(fluid.id.0, FLUID_NETWORK_ID);
            assert_eq!(
                Reader::decode::<FluidNetworkContents>(&fluid.bytes).expect("the payload decodes"),
                FluidNetworkContents {
                    network_id: 8,
                    fluid: Identifier::parse("minecraft:water").expect("a fluid id"),
                }
            );
            // A resource id that does not parse is not a payload: Java's `FluidResource` and
            // `ChemicalResource` cannot hold one, so the event could never have named it.
            host.fake.payloads.clear();
            assert_eq!(
                send_network_chemical(&mut host, level, 9, "not an id", [-8, -8, 8, 8], 10),
                Ok(0)
            );
            assert!(host.fake.payloads.is_empty());
        });
    }

    /// `LogisticalTransporterBase.onUpdateServer` (`:170-184`) sends one batch to the players
    /// tracking the tile's chunk, with the ids that left and the stacks that moved at once.
    #[test]
    fn a_transporter_batch_reaches_the_tiles_chunk_trackers() {
        use crate::transporter::{ItemAndCount, Path};
        use mod_api::ChunkRef;
        use mod_api::prelude::PlayersHost;
        use mod_api::wire::Reader;
        with_channels(|| {
            let mut host = host_with(&[(0.0, 0.0), (40.0, 0.0)]);
            let level = host.fake.level.level();
            let pos = [1, 64, 1];
            host.fake.level.block_entity(pos);
            // `ChunkMap.getPlayers(pos, false)`: the second player watches the tile's chunk.
            let watcher = host.player(2).expect("the tracking player");
            host.chunk_watchers.insert(
                ChunkRef::new(level, [pos[0] >> 4, pos[2] >> 4]),
                vec![watcher],
            );
            let pack = BlockPos::new(pos[0], pos[1], pos[2]).pack();
            let stack = TransporterStackWire {
                color: None,
                progress: 63,
                original_location: pack,
                path_type: Path::Dest,
                client_next: None,
                client_prev: None,
                item: ItemAndCount::empty(),
            };
            let sent =
                send_transporter_batch(&mut host, level, pack, vec![11], vec![(23, stack.clone())]);
            assert_eq!(sent, Ok(1));
            assert_eq!(host.fake.payloads.len(), 1, "one payload");
            let record = &host.fake.payloads[0];
            assert_eq!(record.player, watcher);
            assert_eq!(record.id.0, TRANSPORTER_BATCH_ID);
            assert_eq!(
                Reader::decode::<TransporterBatch>(&record.bytes).expect("the payload decodes"),
                TransporterBatch {
                    pos: pack,
                    deletes: vec![11],
                    updates: vec![(23, stack)],
                }
            );
        });
    }
}
