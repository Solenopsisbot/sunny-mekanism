// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One teleporter block entity's resident: the frame and opening state, the selection, the energy
//! buffer and charging slot, and the tick that moves what stands in the opening.
//!
//! Java's `TileEntityTeleporter` is a `TileEntityMekanism` with a frequency component, a security
//! component, a chunk loader, a variable-capacity energy buffer and one `EnergyInventorySlot`. Its
//! `onUpdateServer` (`:205-243`) runs, in order:
//!
//! 1. re-measure the opening when a saved frame direction has no bounds yet;
//! 2. the frequency component's own tick (`super.onUpdateServer` in Java's `tileServer`);
//! 3. [`travel::tick`] — `canTeleport`'s four outcomes and, while the block may function, the trip
//!    itself, in one root transaction;
//! 4. `cleanTeleportCache` while the cooldown is zero;
//! 5. the render flag (and the network's colour) for the client;
//! 6. the cooldown's decrement;
//! 7. `energySlot.fillContainerOrConvert(null)`;
//! 8. `redstoneLastTick = redstone`, from `TileEntityMekanism.tickServer`'s end.
//!
//! [`TeleporterTile`] owns everything but the registration, the attachment and the capability
//! offers, which belong to the block's Part in the core mod (`mekanism::travel_tile`). The travel
//! checks themselves stay in [`travel`]; this file builds their inputs and stores their outcomes.
//!
//! # The network view
//!
//! Java holds the selected `TeleporterFrequency` and reads it during the trip. Reading the port's
//! frequency holds the process-wide manager's lock, and a trip runs block entity callbacks, a
//! mod event and the game's teleport path inside its transaction. So the resident copies the two
//! things the trip reads — the destination the network would take and every block on it — into a
//! [`NetworkView`] before it calls [`travel::tick`], and the manager's lock is not held while an
//! entity moves (`Frequency.java:60`'s owner-name lookup is the only thing the view needs).

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use mekanism_api::IncrementalEnum;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::serialization_constants as sc;
use mekanism_capabilities::energy::BasicEnergyContainer;
use mekanism_inventory::slot::{EnergyConversions, EnergyInventorySlot};
use mekanism_security::FrequencyType;
use mekanism_security::frequency::FrequencyIdentity;
use mekanism_tile::component::{
    ComponentHost, MachineUpgrades, TileComponent, TileComponentFrequency, Track,
    security::PlacedSecurity,
};
use mekanism_tile::redstone::{RedstoneControl, RedstoneState, default_supports_mode};
use mod_api::{
    BlockEntityRef, BlockKey, Compound, Direction, GlobalPos, LevelRef, ServerHost, Tag,
};

use crate::binding::ManagerBinding;

use super::frequency::{self, TeleporterFrequency, global_pos};
use super::registry::{self, TeleporterKey};
use super::tile::{
    TeleportCosts, TeleporterState, TeleporterStatus, read_update_tag, write_update_tag,
};
use super::travel::{self, FRAME_BLOCK, TeleporterPort};

/// The teleporter's own container slot coordinates (`EnergyInventorySlot.fillOrConvert(…, 153, 7)`).
pub const ENERGY_SLOT_X: i32 = 153;
/// The slot's other coordinate.
pub const ENERGY_SLOT_Y: i32 = 7;

/// The component host a teleporter's components see: no facing (the block has none), and the
/// dirty flag the tick turns into a save.
#[derive(Clone)]
struct Changes {
    dirty: Arc<AtomicBool>,
}

impl ComponentHost for Changes {
    fn facing(&self) -> Direction {
        Direction::North
    }

    fn mark_for_save(&self) {
        self.dirty.store(true, Ordering::Release);
    }
}

/// What one server tick changed, in the order `TileEntityMekanism.addContainerTrackers` and
/// `TileEntityTeleporter.addContainerTrackers` track it: the security mode, the three redstone
/// words, the buffer's charge and the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TeleporterTick {
    /// `TileComponentSecurity`'s mode ordinal.
    pub security_mode: i32,
    /// `controlType`, `redstone`, `redstoneLastTick`.
    pub redstone: [i32; 3],
    /// The buffer's charge in joules.
    pub energy: i64,
    /// The reported status (`getStatus`, `:797-801`).
    pub status: TeleporterStatus,
}

/// One teleporter block entity's resident.
pub struct TeleporterTile {
    /// The frame, opening, cooldown and teleport cache shared with the destination teleporter.
    state: Arc<Mutex<TeleporterState>>,
    frequency: TileComponentFrequency,
    security: PlacedSecurity,
    energy: BasicEnergyContainer,
    energy_slot: Arc<EnergyInventorySlot>,
    upgrades: Option<Arc<MachineUpgrades>>,
    redstone: Mutex<RedstoneState>,
    changes: Arc<Changes>,
    coords: GlobalPos,
    frame_block: BlockKey,
    /// Set once the block left; a stale destination's state is never written again.
    loaded: Arc<AtomicBool>,
}

fn child<'a>(saved: &'a Compound, key: &str) -> Option<&'a Compound> {
    match saved.get(&mod_api::JavaString::from(key))? {
        Tag::Compound(child) => Some(child),
        _ => None,
    }
}

impl TeleporterTile {
    /// `TileEntityTeleporter`'s constructor and `loadAdditional` over the saved compound.
    ///
    /// `energy` is built by the owner from the block type's `AttributeEnergyStorage` (the teleporter
    /// stores energy, it does not use it per tick), and `conversions` is the energy-conversion table
    /// `fillOrConvert` reads. `upgrades` is the block's upgrade component, `None` for a block whose
    /// type declares no `AttributeUpgradeSupport`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        host: &mut dyn ServerHost,
        level: LevelRef,
        entity: BlockEntityRef,
        pos: [i32; 3],
        saved: &Compound,
        energy: BasicEnergyContainer,
        conversions: Arc<dyn EnergyConversions>,
        upgrades: Option<Arc<MachineUpgrades>>,
    ) -> Option<Self> {
        let coords = global_pos(host, level, pos)?;
        let changes = Arc::new(Changes {
            dirty: Arc::new(AtomicBool::new(false)),
        });
        let security = PlacedSecurity::new(changes.clone());
        security.set_place(level, entity);
        let owner = security.component.clone();
        let binding =
            ManagerBinding::<TeleporterFrequency>::new(Arc::new(move || owner.owner_uuid()));
        binding.set_place(level, entity);
        let frequency = TileComponentFrequency::new(changes.clone(), binding);
        // `TileEntityTeleporter`'s constructor: `frequencyComponent.track(TELEPORTER, true, true, false)`.
        frequency.track(FrequencyType::Teleporter, Track::new(true, true, false));

        let dirty = changes.clone();
        let listener = Arc::new(move || dirty.mark_for_save());
        let stored = Arc::new(energy.clone());
        let slot = EnergyInventorySlot::fill_or_convert(
            stored,
            conversions,
            Some(listener),
            ENERGY_SLOT_X,
            ENERGY_SLOT_Y,
        );

        let mut redstone = RedstoneState::default();
        if let Some(Tag::String(mode)) = saved.get(&sc::CONTROL_TYPE.into())
            && let Some(mode) = RedstoneControl::by_name(&mode.to_string_lossy())
        {
            redstone.set_control_type(mode, true, default_supports_mode);
        }

        let frame_block = host.block_key(FRAME_BLOCK)?;
        let tile = Self {
            state: Arc::new(Mutex::new(TeleporterState::new())),
            frequency,
            security,
            energy,
            energy_slot: slot,
            upgrades,
            redstone: Mutex::new(redstone),
            changes,
            coords: coords.clone(),
            frame_block,
            loaded: Arc::new(AtomicBool::new(true)),
        };
        tile.read_saved(&*host, saved);
        // `TileComponentFrequency.applyImplicitComponents`/the load path rejoin the manager even
        // when its frequency was loaded from disk first (`TileComponentFrequency.java:268-274`).
        if let Some(selected) = tile.identity() {
            let owner = tile
                .security
                .component
                .owner_uuid()
                .or(selected.owner_uuid());
            tile.frequency.set_frequency_from_data(
                host,
                FrequencyType::Teleporter,
                &selected,
                owner,
            );
        }
        registry::register(
            TeleporterKey::new(coords.dimension().to_string(), pos),
            &tile.state,
        );
        Some(tile)
    }

    /// `loadAdditional`'s component walk: each component reads its own child compound.
    fn read_saved(&self, host: &dyn mod_api::Host, saved: &Compound) {
        if let Some(tag) = child(saved, self.security.component.component_key()) {
            self.security.component.deserialize(tag);
        }
        if let Some(tag) = child(saved, self.frequency.component_key()) {
            self.frequency.deserialize(tag);
        }
        if let Some(tag) = child(saved, sc::ENERGY_CONTAINER) {
            self.energy.deserialize_tag(tag);
        }
        if let Some(component) = &self.upgrades {
            component.load_with_host(host, saved);
        }
    }

    /// The selection (`getFrequency(FrequencyTypes.TELEPORTER).getIdentity`).
    pub fn identity(&self) -> Option<FrequencyIdentity> {
        self.frequency.identity(FrequencyType::Teleporter)
    }

    /// The current status (`TeleporterStatus`; `getStatus` reports `NO_FREQUENCY` without one).
    pub fn status(&self) -> TeleporterStatus {
        let status = self.raw_status();
        if self.identity().is_some() {
            status
        } else {
            TeleporterStatus::NoFrequency
        }
    }

    /// The status field itself (`status`), which the menu tracks; `getStatus` masks it.
    pub fn raw_status(&self) -> TeleporterStatus {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .status
    }

    /// The opening's current frame direction (`frameDirection`), if a frame was found.
    pub fn frame_direction(&self) -> Option<Direction> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .frame_direction
    }

    /// The energy buffer (`energyContainer`).
    pub fn energy(&self) -> &BasicEnergyContainer {
        &self.energy
    }

    /// The charging slot (`energySlot`).
    pub fn energy_slot(&self) -> &Arc<EnergyInventorySlot> {
        &self.energy_slot
    }

    /// The upgrade component (`IUpgradeTile.getComponent`).
    pub fn upgrades(&self) -> Option<&Arc<MachineUpgrades>> {
        self.upgrades.as_ref()
    }

    /// The security component, for the owner and security capability offers.
    pub fn security(&self) -> &PlacedSecurity {
        &self.security
    }

    /// The frequency component (`IFrequencyHandler`'s handler).
    pub fn frequency(&self) -> &TileComponentFrequency {
        &self.frequency
    }

    /// Steps the redstone mode (`setControlType(getControlType().getNext(supportsMode))`) and marks
    /// the tile dirty when it moved.
    pub fn step_redstone_control(&self, forward: bool) {
        let mut redstone = self
            .redstone
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let next = if forward {
            redstone.control_type().next_matching(default_supports_mode)
        } else {
            redstone
                .control_type()
                .previous_matching(default_supports_mode)
        };
        if redstone.set_control_type(next, true, default_supports_mode) {
            self.changes.mark_for_save();
        }
    }

    /// The tracked values as they stand, without running a tick: what a fresh menu is seeded with.
    pub fn peek_words(&self) -> TeleporterTick {
        let redstone = self
            .redstone
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        TeleporterTick {
            security_mode: self.security.component.mode().ordinal() as i32,
            redstone: [
                redstone.control_type().ordinal() as i32,
                redstone.is_powered(true) as i32,
                redstone.was_powered(true) as i32,
            ],
            energy: self.energy.amount_as_long(),
            status: self.raw_status(),
        }
    }

    /// The shared state, for the destination teleporter's arrival record.
    pub fn state(&self) -> &Arc<Mutex<TeleporterState>> {
        &self.state
    }

    /// Selects `identity` for the block (`setFrequency(FrequencyTypes.TELEPORTER, …)`).
    pub fn select(&self, host: &mut dyn ServerHost, identity: &FrequencyIdentity) {
        let owner = self
            .security
            .component
            .owner_uuid()
            .or(identity.owner_uuid());
        self.frequency
            .set_frequency_from_data(host, FrequencyType::Teleporter, identity, owner);
    }

    /// `onUpdateServer`: the tick described in the module docs. Answers the tracked menu words and
    /// whether the client needs an update (the status or the render flag changed).
    pub fn tick(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        powered: bool,
    ) -> (TeleporterTick, bool) {
        // `super.onUpdateServer`'s component step: the selection is re-validated every five ticks.
        if let Some(time) = level.game_time(host) {
            self.frequency.tick_server(host, time);
            self.security.component.frequency().tick_server(host, time);
        }
        let mut redstone = self
            .redstone
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        redstone.update_power(true, powered);
        let can_function = redstone.is_redstone_activated(true);
        drop(redstone);

        let network = self.identity().and_then(|identity| {
            let source = global_pos(host, level, pos)?;
            frequency::network_view(&identity, &source)
        });
        let port = TeleporterPort {
            level,
            pos,
            frame_block: self.frame_block,
            energy: &self.energy,
            costs: TeleportCosts::block(),
        };
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let needs_update = travel::tick(host, &port, &mut state, network.as_ref(), can_function);
        drop(state);
        // `energySlot.fillContainerOrConvert(null)`: fill from a chargeable item or convert it.
        // A `bool` here is changed/no-op, which the buffer's own contents show.
        self.energy_slot.fill_container_or_convert(host);

        let mut redstone = self
            .redstone
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let words = [
            redstone.control_type().ordinal() as i32,
            redstone.is_powered(true) as i32,
            redstone.was_powered(true) as i32,
        ];
        redstone.end_tick(true);
        drop(redstone);

        (
            TeleporterTick {
                security_mode: self.security.component.mode().ordinal() as i32,
                redstone: words,
                energy: self.energy.amount_as_long(),
                status: self.raw_status(),
            },
            needs_update,
        )
    }

    /// `TileEntityTeleporter.saveAdditional`'s own pieces over the components.
    pub fn save(&self, host: &dyn mod_api::LevelHost, tag: &mut Compound) {
        let mut components = mekanism_tile::component::ComponentList::new();
        components.add(Box::new(self.security.component.clone()));
        components.add(Box::new(self.frequency.clone()));
        components.write(tag);
        tag.insert(
            sc::CONTROL_TYPE.into(),
            Tag::String(
                self.redstone
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .control_type()
                    .serialized_name()
                    .into(),
            ),
        );
        let mut energy = Compound::new();
        self.energy.serialize_tag(&mut energy);
        tag.insert(sc::ENERGY_CONTAINER.into(), Tag::Compound(energy));
        if let Some(component) = &self.upgrades {
            component.save_with_host(host, tag);
        }
    }

    /// The reduced update tag (`writeReducedUpdatedTag`): the render flag and the network colour.
    ///
    /// The colour is the selected network's; reading it needs the manager, so a block with no
    /// selection sends no colour, and the caller adds it through [`Self::color`].
    pub fn write_update_tag(&self, tag: &mut Compound) {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        write_update_tag(&state, tag);
    }

    /// `handleUpdateTag`.
    pub fn read_update_tag(&self, tag: &Compound) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        read_update_tag(&mut state, tag);
    }

    /// The selected network's colour (`TeleporterFrequency.getColor`), for the client's portal.
    pub fn color(&self) -> Option<mekanism_api::text::EnumColor> {
        let identity = self.identity()?;
        frequency::with_selected(&identity, |network| network.color())
    }

    /// This teleporter as a [`registry`] key.
    fn registry_key(&self) -> TeleporterKey {
        let pos = self.coords.pos();
        TeleporterKey::new(self.coords.dimension().to_string(), [pos.x, pos.y, pos.z])
    }

    /// `TileEntityMekanism.setRemoved`'s component walk (`TileEntityMekanism.java:680-684`):
    /// `TileComponentFrequency.invalidate` (`TileComponentFrequency.java:244-252`) deactivates the
    /// selected frequency, and `TeleporterFrequency.onDeactivate` removes this block from the
    /// network's `activeCoords`. The chunk unload and a block's removal both reach this when the
    /// hook lends a server host.
    pub fn unload(&self, host: &mut dyn ServerHost) {
        if !self.loaded.swap(false, Ordering::AcqRel) {
            return;
        }
        self.frequency.invalidate(host);
        registry::unregister(&self.registry_key());
    }

    /// `set_removed`'s host is the level's, not a [`ServerHost`], so the manager cannot be told
    /// (`TileEntityMekanism.java:680-684` runs `ITileComponent.invalidate` with the tile only).
    /// The resident forgets its state here; [`frequency::network_view`] does not route to a
    /// coordinate whose teleporter is no longer resident, so the stale entry is unreachable.
    pub fn retire(&self) {
        if !self.loaded.swap(false, Ordering::AcqRel) {
            return;
        }
        registry::unregister(&self.registry_key());
    }

    /// Whether a save is pending: the buffer or a component changed.
    pub fn take_dirty(&self) -> bool {
        self.changes.dirty.swap(false, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests {
    //! The resident's travel, against Java's four `canTeleport` outcomes (`TileEntityTeleporter.java:264-320`).
    //!
    //! One test holds the crate's world guard for its whole body: the frequency manager is
    //! process-wide, and the fixture install and block/entity tables are once per process. The
    //! scenarios share one teleporter network so each refusal is the one it claims to be.

    use super::*;
    use crate::teleporter::tile::TELEPORT_DELAY;
    use crate::tests::world;
    use mekanism_capabilities::energy::{BasicEnergyContainer, VariableCapacityEnergyContainer};
    use mekanism_components::data::SecurityModeName;
    use mekanism_inventory::slot::resource::EnergyConversion;
    use mekanism_security::frequency::manager;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::{BlockEntitiesHost, EntitiesHost, KeysHost, LevelBlocksBackend};
    use mod_api::{BlockUpdateFlags, Host, ItemStack};

    const OWNER: u128 = 7;
    const CAPACITY: i64 = 10_000;
    /// The teleporter's block, block entity type and menu id (`MekanismBlocks.TELEPORTER`).
    const ID: &str = "mekanism:teleporter";
    /// Three teleporters: the framed source, the destination and one with no frame.
    const A: [i32; 3] = [0, 64, 0];
    const B: [i32; 3] = [5, 64, 0];
    const N: [i32; 3] = [10, 64, 0];

    /// The nine frame cells of a north-facing frame around a teleporter at the origin
    /// (`TileEntityTeleporter.java:568-586`): the ring around the two-cell opening at z = -1, -2.
    const FRAME: [[i32; 3]; 9] = [
        [0, -1, 0],
        [0, 1, 0],
        [0, -1, -1],
        [0, 1, -1],
        [0, -1, -2],
        [0, 1, -2],
        [0, -1, -3],
        [0, 1, -3],
        [0, 0, -3],
    ];

    /// No energy-conversion recipe exists in the fixture: the charging slot stays empty, so only
    /// the trips below move the buffer.
    struct NoConversions;
    impl EnergyConversions for NoConversions {
        fn find(&self, _: &dyn Host, _: &ItemStack) -> Option<EnergyConversion> {
            None
        }
    }

    struct Fixture;
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Fixture {
        fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
            // The frame block's key is what the resident resolves to answer `isFrame`, and the
            // teleporter's type is what the fake resolves a placed resident's kind through.
            r.block_key(FRAME_BLOCK);
            r.block_entity_type_key(ID);
        }
    }

    /// One loaded teleporter with the buffer it pays from.
    fn install(
        host: &mut TestHost,
        level: LevelRef,
        pos: [i32; 3],
    ) -> (TeleporterTile, BasicEnergyContainer) {
        // A placed teleporter's resident, of the type the fixture registered above.
        host.fake.level.block_entity(pos).of_type(ID);
        let entity = host
            .block_entity(level, pos)
            .expect("the fixture's block entity stands");
        let energy = VariableCapacityEnergyContainer::input(|| CAPACITY, None)
            .expect("a variable-capacity teleporter buffer");
        let tile = TeleporterTile::new(
            host,
            level,
            entity,
            pos,
            &Compound::new(),
            energy.clone(),
            Arc::new(NoConversions),
            None,
        )
        .expect("the teleporter loads");
        (tile, energy)
    }

    #[test]
    fn the_teleporter_reports_each_outcome_and_moves_an_eligible_entity_once() {
        let _world = world();
        let entries = || vec![mod_api::ModEntry::new("mekanism", Box::new(Fixture))];
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries())
                .expect("the fixture installs");
            mekanism_test_host::resolve_block_parts(&[FRAME_BLOCK], &[]);
            let mut host = TestHost::default();
            let level = host.fake.level.level();
            host.set_level_game_time(level, 1);
            // The pig in A's opening, and one chicken riding it: Java charges the passenger too
            // (`fillIndirectPassengers`, `TileEntityTeleporter.java:404-414,537-543`).
            host.fake.level.entity(1, "minecraft:pig");
            host.fake.level.entity(2, "minecraft:chicken");
            host.fake
                .resolve_entity_types()
                .expect("the entity kinds resolve");
            let root = host.entity(1).expect("the pig");
            let rider = host.entity(2).expect("the chicken");
            let inside = [0.5, 64.0, -1.5];
            host.entity_positions.insert(root, inside);
            host.entity_positions.insert(rider, inside);
            host.entity_passengers.insert(root, vec![rider]);
            // `Entity.canUsePortal(false)` is `(allowPassengers || !isPassenger()) && isAlive()`:
            // the pig may enter, the chicken riding it may not (and is refused as a passenger
            // before this gate at `travel.rs`'s `can_teleport_entity`).
            host.living_can_use_portal.insert(root, true);
            host.living_can_use_portal.insert(rider, false);
            // A non-player keeps its yaw and pitch through `Entity.teleportTo`
            // (`TileEntityTeleporter.java:419-421`); `travel::move_entity` carries the same pair.
            host.entity_rotations.insert(root, [37.0, -15.0]);
            // `Entity.getSoundSource`: a pig is the fallback enderman sound
            // (`TileEntityTeleporter.java:443-451`).
            host.entity_sound_sources
                .insert(root, mod_api::SoundSource::Neutral);
            manager::server_load(&host);
            assert!(
                crate::binding::register_frequencies(&host),
                "the teleporter frequency type registers"
            );
            // A north-facing frame through the host's own block write, so the frame cells are
            // real block states rather than the fake's name-only table.
            let frame_key = host
                .block_key(FRAME_BLOCK)
                .expect("the fixture resolved the frame block");
            let frame_state = mod_api::__private::block_state_from_ordinal(frame_key, 0);
            for offset in FRAME {
                let at = std::array::from_fn(|axis| A[axis] + offset[axis]);
                assert_eq!(
                    level.set_block(&mut host, at, frame_state, BlockUpdateFlags::CLIENTS),
                    Ok(true),
                    "the frame cell at {at:?} is placed"
                );
                // Read the cell back through the same host path the frame scan uses.
                assert_eq!(
                    LevelBlocksBackend::level_block(&host, level, at),
                    Some(frame_key),
                    "the frame cell at {at:?} is in the fixture's state table"
                );
                assert_eq!(
                    level.block(&host, at),
                    Some(frame_key),
                    "the frame cell at {at:?} reads back as the frame block through the handle"
                );
            }
            // The frame scan itself, with the same reads the tick uses: a north ring around A. The
            // closure receives absolute positions (`find_frame` adds A), as `travel::is_frame` does.
            let found = crate::teleporter::tile::find_frame(A, |at| {
                level.block(&host, at) == Some(frame_key)
            });
            assert_eq!(
                found,
                Some((Direction::North, false)),
                "the fixture's ring around A is a north-facing frame"
            );
            let (a, energy_a) = install(&mut host, level, A);
            let (b, _energy_b) = install(&mut host, level, B);
            let (n, energy_n) = install(&mut host, level, N);
            energy_n.set_energy(500, None).expect("500 J");
            let identity = FrequencyIdentity::named("net", SecurityModeName::Public, Some(OWNER))
                .expect("a valid identity");
            a.select(&mut host, &identity);
            assert_eq!(a.identity(), Some(identity.clone()));

            // 1. No frame: N has no ring, and the frame is checked before the frequency
            //    (TileEntityTeleporter.java:264-271). Coordinates and energy stay put.
            let (words, _) = n.tick(&mut host, level, N, false);
            assert_eq!(words.status, TeleporterStatus::NoFrame);
            assert_eq!(energy_n.amount_as_long(), 500);
            assert_eq!(host.entity_positions[&root], inside);

            // 2. No destination: A's frame is complete, but the network holds only A
            //    (`:272-276`).
            let (words, _) = a.tick(&mut host, level, A, false);
            assert_eq!(words.status, TeleporterStatus::NoDestination);
            assert_eq!(energy_a.amount_as_long(), 0);
            assert_eq!(host.entity_positions[&root], inside);

            // 3. Not enough energy: B is on the network now, and A's empty buffer cannot pay the
            //    simulated extraction (`:304-314`).
            b.select(&mut host, &identity);
            let (words, _) = a.tick(&mut host, level, A, false);
            assert_eq!(words.status, TeleporterStatus::NotEnoughEnergy);
            assert_eq!(energy_a.amount_as_long(), 0);
            assert_eq!(host.entity_positions[&root], inside);

            // 4. Enough energy: one trip moves both, and the passenger doubles the cost.
            //
            // Java's cost (`:491-543`): 100 base + round(2 * sqrt(dx² + dy² + dz²)) where the
            // entity is at (0.5, 64, -1.5) and B's block corner at (5, 64, 0):
            // sqrt(4.5² + 0² + 1.5²) = sqrt(22.5) = 4.743…, so 100 + 9 = 109; one passenger
            // multiplies by (1 + 1), giving 218.
            //
            // The target is the bottom centre of B's `above()` block
            // (`MekanismTeleportEvent.java:185-186`: `x + 0.5, y, z + 0.5`).
            energy_a.set_energy(1_000, None).expect("1 kJ");
            let (words, _) = a.tick(&mut host, level, A, false);
            assert_eq!(words.status, TeleporterStatus::Ready);
            assert_eq!(
                host.entity_positions[&root],
                [5.5, 65.0, 0.5],
                "the destination teleporter has no frame, so Java's target is above it, centred"
            );
            assert_eq!(energy_a.amount_as_long(), 1_000 - 218);
            assert_eq!(
                host.entity_rotations[&root],
                [37.0, -15.0],
                "a non-player keeps its yaw and pitch"
            );
            let played = &host.fake.sounds;
            assert_eq!(
                played.len(),
                2,
                "the source and destination each play a sound"
            );
            assert!(
                played.iter().all(|sound| {
                    sound.sound == "minecraft:entity.enderman.teleport"
                        && sound.source == mod_api::SoundSource::Neutral
                }),
                "the pig's fallback sound plays under its own channel"
            );
            assert_eq!(played[0].at, inside, "the first sound is at the source");
            assert_eq!(played[1].at, [5.5, 65.0, 0.5], "the second at the target");
            let uuid = root.uuid(&mut host).expect("the pig's UUID");
            let rider_uuid = rider.uuid(&mut host).expect("the chicken's UUID");
            {
                let state = b
                    .state()
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                assert_eq!(state.tele_delay, TELEPORT_DELAY);
                assert!(
                    state.has_teleported(uuid) && state.has_teleported(rider_uuid),
                    "the destination records the entity and its passenger"
                );
            }

            // The eligible entity moved once: the next tick finds only the rider, which is refused as a
            // passenger, and pays nothing more.
            let (words, _) = a.tick(&mut host, level, A, false);
            assert_eq!(words.status, TeleporterStatus::Ready);
            assert_eq!(energy_a.amount_as_long(), 1_000 - 218);
            assert_eq!(host.entity_positions[&root], [5.5, 65.0, 0.5]);
        });
    }
}
