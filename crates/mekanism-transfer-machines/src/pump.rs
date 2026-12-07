// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityElectricPump`: pulling up fluid sources around and below the machine into its tank.
//!
//! The pump's operation is 19 ticks (`BASE_TICKS_REQUIRED`, which speed upgrades shorten). On the
//! tick it completes, it looks for a fluid source block to take: first the block directly below,
//! then each node it already found ("recurring nodes" — a node is a position a source was taken
//! from, so its neighbours are likely sources too), and then each recurring node's six neighbours
//! within `general.maxPumpRange`. A neighbour that turns out to be a source becomes a recurring
//! node; a node that has nothing left is dropped. **One operation visits at most `1 + 6n` blocks**,
//! where `n` is the number of recurring nodes, so the walk is bounded per tick and a pump can never
//! scan its surroundings in one go.
//!
//! Water with a filter upgrade becomes heavy water (`general.pumpHeavyWaterAmount` per block).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `BASE_TICKS_REQUIRED = 19` | [`BASE_TICKS_REQUIRED`] |
//! | `MAX_FLUID = 10 * BUCKET_VOLUME` | [`crate::tanks::MAX_FLUID`] |
//! | `BASE_OUTPUT_RATE = 256` | [`BASE_OUTPUT_RATE`] |
//! | `fluidTank` (`BasicFluidTank.output`) | [`ElectricPump::tank`] |
//! | `activeType`, `recurringNodes`, `operatingTicks` | the same fields |
//! | `fluidHandlerAbove` (`BlockCapabilityCache`) | [`ABOVE`]: the cache kept per level and position on the level's thread, like a transmitter's six |
//! | `suck`/`suck(level, fluidType, pos, addRecurring)` | `ElectricPump::suck` and friends |
//! | `isInfiniteSource` | [`infinite_source`] |
//! | `getOutput` | [`pump_output`] |
//! | `recalculateUpgrades` | [`ElectricPump::recalculate_upgrades`] |
//! | `reset` (the sneak-click) | [`ElectricPump::reset`] |
//! | `saveAdditional`/`loadAdditional` | [`ElectricPump::save`], [`ElectricPump::load`] |

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use mekanism_api::PreconditionError;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::{ResourceContainer, ResourceTagCodec};
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_config::MekanismConfig;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_inventory::slot::{BasicInventorySlot, EnergyInventorySlot, FluidInventorySlot};
use mekanism_machine_screens::MachineReadout;
use mekanism_machine_screens::readout::{TankKind, tracked_tank};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_screens::screen::MekanismScreen;
use mekanism_tile::menu_data::{BaseValues, MenuPlan, MenuScalar, MenuValues, TrackedList, track};
use mekanism_util::upgrade::get_ticks;
use mod_api::{
    BlockCapabilityCache, Direction, FluidKey, FluidResource, FluidStack, GameRuleValue, Host,
    HostBlockStates, HostTransaction, JavaString, LegacyRandomSource, LevelRef, ResourceHandler,
    ServerHost, Tag,
};

use crate::common::{TransferAbort, can_function, pos_tag, read_pos_tag, set_active, shuffle};
use crate::place::{DIRECTIONS, MachinePlace, distance_between, offset};
use crate::tanks;

/// `TileEntityElectricPump.BASE_TICKS_REQUIRED`: how many ticks one operation takes.
pub const BASE_TICKS_REQUIRED: i32 = 19;

/// `TileEntityElectricPump.BASE_OUTPUT_RATE`: how much fluid a tick pushes into the handler above,
/// per speed upgrade plus one.
pub const BASE_OUTPUT_RATE: i32 = 256;

/// The menu's name for `usedEnergy`, which the server tracks and the screen reads
/// (`MenuPlan::track_extra`).
pub const USED_ENERGY: &str = "used_energy";

/// The block this machine is declared as.
pub const BLOCK_ID: &str = "mekanism:electric_pump";

/// One pump's `fluidHandlerAbove`: the cache of the fluid handler above it, in the table keyed by
/// the level and position the pump stands at ([`ABOVE`]).
type AboveCache = BlockCapabilityCache<dyn ResourceHandler<FluidResource>>;

thread_local! {
    /// Every pump's `fluidHandlerAbove`, on the thread that owns its level.
    ///
    /// A `Capability<T>` is a boxed handler and the handler traits are not `Send`, so a cache can
    /// never live in a machine value, which must be `Send + Sync` to sit in a block entity's
    /// attachment map; the game polls it from the level's thread, which is where this table lives.
    /// A transmitter's six caches are kept the same way
    /// (`crates/mekanism-transmitter-blocks/src/networks.rs:113`).
    ///
    /// An entry is dropped when the handler above refuses the pump (`fluidHandlerAbove = null`), and
    /// when the pump goes: its block entity dropping its machine value is the removal moment the
    /// port has (`impl Drop for ElectricPump`, the same way
    /// `mekanism_utility_machines::driver::UtilityMachine` runs `setRemoved`), which covers a broken
    /// block, a chunk unload and a level closing.
    static ABOVE: RefCell<HashMap<(LevelRef, [i32; 3]), AboveCache>> = RefCell::new(HashMap::new());
}

/// The `fluidHandlerAbove` cache of the pump at `key`, taken out of [`ABOVE`] so a pass can hold it
/// across a host call.
fn take_above(key: (LevelRef, [i32; 3])) -> Option<AboveCache> {
    ABOVE.with_borrow_mut(|caches| caches.remove(&key))
}

/// Puts the pump at `key` back in [`ABOVE`].
fn put_above(key: (LevelRef, [i32; 3]), cache: AboveCache) {
    ABOVE.with_borrow_mut(|caches| {
        caches.insert(key, cache);
    });
}

/// Drops the cache of the pump at `key`: the pump is gone (`setRemoved`).///
/// Runs from the machine value's `Drop`, so it must not panic when the table is being torn down with
/// its thread: a thread-local being destroyed takes the entry with it either way.
fn drop_above(key: (LevelRef, [i32; 3])) {
    if ABOVE
        .try_with(|caches| {
            caches.borrow_mut().remove(&key);
        })
        .is_err()
    {
        log::trace!("Pump cache was already destroyed with its thread");
    }
}

/// How many pumps of `level` have a cache in [`ABOVE`], for a test and a diagnostic.
pub fn cached_pumps(level: LevelRef) -> usize {
    ABOVE.with_borrow(|caches| caches.keys().filter(|(at, _)| *at == level).count())
}

/// The pump (`TileEntityElectricPump`).
pub struct ElectricPump {
    /// The machine's state, energy buffer, upgrades and save keys.
    pub machine: Machine,
    /// The tank the pump fills (`fluidTank`).
    pub tank: Arc<BasicFluidTank>,
    /// The container that empties the tank (`inputSlot = FluidInventorySlot.drain`).
    pub input_slot: Arc<FluidInventorySlot>,
    /// The slot a filled container moves to (`outputSlot`).
    pub output_slot: Arc<BasicInventorySlot>,
    /// The charging slot (`energySlot`).
    pub energy_slot: Arc<EnergyInventorySlot>,
    /// The fluid it is pumping (`activeType`), `None` before the first source of an operation.
    active_type: Option<(FluidResource, Tag)>,
    /// `ticksRequired`: 19, shortened by speed upgrades.
    ticks_required: i32,
    /// `operatingTicks`.
    operating_ticks: i32,
    /// `usedEnergy`: whether the last tick spent any.
    used_energy: bool,
    /// `outputRate`: `BASE_OUTPUT_RATE * (speed + 1)`.
    output_rate: i32,
    /// `recurringNodes`: positions a source was taken from, whose neighbours the pump checks.
    recurring_nodes: Vec<[i32; 3]>,
    /// The order recurring nodes are visited in is Java's `Collections.shuffle`; the port keeps its
    /// own stream so the world's draw order is untouched.
    random: LegacyRandomSource,
    /// Where this pump's [`ABOVE`] entry is, once one exists: removed when the machine goes, so the
    /// table does not keep a handler for a pump that is no longer there (`setRemoved`).
    above: Mutex<Option<(LevelRef, [i32; 3])>>,
}

impl ElectricPump {
    /// The pump: its tank, the container slot that empties it (28, 20), the slot a filled container
    /// moves to (28, 51) and the charging slot (143, 35).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(BLOCK_ID).expect("a declared machine");
        let listener = MachineListener::new();
        let tank = tanks::output_fluid_tank(Some(listener.contents()));
        let output_slot =
            mekanism_inventory::slot::OutputInventorySlot::at(Some(listener.contents()), 28, 51);
        let input_slot = FluidInventorySlot::drain(
            Arc::clone(&tank) as Arc<dyn mekanism_api::fluid::FluidTank>,
            Some(listener.contents()),
            28,
            20,
        );
        let mut machine = Machine::with_recipes(
            block_type,
            &[],
            BASE_TICKS_REQUIRED,
            MachineSlots::of(
                Some(Arc::clone(input_slot.handler().base())),
                Some(Arc::clone(output_slot.base())),
            )
            // `getFluidTanks()`' order for the menu: the pump generates its tank's fluid rather
            // than filling it from a container, so the builder that takes a slot and a tank
            // (`with_fluid`) does not apply and the order is stated here
            // (`docs/gaps/port-w32.md`, "`MachineSlots` carries the tanks' order").
            .with_fluid_tank_order(vec![Arc::clone(&tank)]),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?;
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            machine.energy_container(),
            Arc::new(mekanism_machines::conversions::EnergyConversionTable::new(
                recipes,
            )),
            Some(listener.contents()),
            143,
            35,
        );
        machine.slots.energy = Some(Arc::clone(&energy_slot));
        let mut pump = Self {
            machine,
            tank,
            input_slot,
            output_slot: Arc::clone(output_slot.base()),
            energy_slot,
            active_type: None,
            ticks_required: BASE_TICKS_REQUIRED,
            operating_ticks: 0,
            used_energy: false,
            output_rate: BASE_OUTPUT_RATE,
            recurring_nodes: Vec::new(),
            random: LegacyRandomSource::new(0x5EED_1234),
            above: Mutex::new(None),
        };
        pump.recalculate_upgrades();
        Ok(pump)
    }

    /// `onUpdateServer`: the charging slot and the container slot move their fluid, then the
    /// operation takes one source block, then whatever is in the tank goes to the handler above.
    pub fn tick(&mut self, host: &mut dyn ServerHost, place: MachinePlace) -> bool {
        // `energySlot.fillContainerOrConvert(null)`, `inputSlot.drainTankIntoSlot(outputSlot, null)`.
        self.energy_slot.fill_container_or_convert(host);
        self.input_slot
            .drain_tank_into_slot(host, &self.output_slot);
        let mut client_energy_used = 0;
        let can_function = can_function(&self.machine);
        let estimate = self.estimate_increment_amount(host);
        let needed = self.tank.needed_as_long(host, None);
        if can_function && (self.tank.is_empty() || estimate <= needed) {
            let energy_per_tick = self.machine.energy.energy_per_tick();
            // `TileEntityElectricPump.java:152-173`: energy extraction and source pickup run in
            // one root transaction and only commit when `clientEnergyUsed > 0`. While
            // `active_type` is empty, ticks before the first successful pickup roll back the
            // energy draw; partial energy (< `energy_per_tick`) also rolls back.
            let outcome: Result<
                i32,
                mod_api::TransactionError<Option<mekanism_api::energy::EnergyTransferError>>,
            > = host.transaction(|host, tx| {
                let extracted = self
                    .machine
                    .energy
                    .inner()
                    .extract_energy(
                        energy_per_tick,
                        host,
                        tx,
                        mekanism_api::AutomationType::Internal,
                    )
                    .map_err(Some)?;
                if extracted != energy_per_tick {
                    return Err(None);
                }
                let mut used = if self.active_type.is_some() {
                    energy_per_tick
                } else {
                    0
                };
                self.operating_ticks += 1;
                if self.operating_ticks >= self.ticks_required {
                    self.operating_ticks = 0;
                    if self.suck(host, place) {
                        used = energy_per_tick;
                    } else {
                        self.reset();
                    }
                }
                if used > 0 { Ok(used) } else { Err(None) }
            });
            match outcome {
                Ok(used) => client_energy_used = used,
                Err(mod_api::TransactionError::Aborted(None)) => {}
                Err(mod_api::TransactionError::Aborted(Some(error))) => {
                    log::error!("Electric pump energy at {:?}: {error:?}", place.pos);
                }
                Err(error) => {
                    log::error!("Electric pump transaction at {:?}: {error:?}", place.pos);
                }
            }
        }
        self.used_energy = client_energy_used > 0;
        if !self.tank.is_empty() {
            self.emit_above(host, place);
        }
        set_active(&self.machine, client_energy_used > 0);
        false
    }

    /// `estimateIncrementAmount`: what one source block adds to the tank — heavy water's configured
    /// amount, or one bucket.
    pub fn estimate_increment_amount(&self, host: &dyn Host) -> i64 {
        if is_heavy_water(host, &self.tank) {
            i64::from(MekanismConfig::general().pump_heavy_water_amount.get())
        } else {
            tanks::BUCKET
        }
    }

    /// `reset()`: forget the fluid being pumped and every recurring node.
    pub fn reset(&mut self) {
        self.active_type = None;
        self.recurring_nodes.clear();
    }

    /// Whether the last tick spent energy (`usedEnergy`, which the screen shows).
    pub fn used_energy(&self) -> bool {
        self.used_energy
    }

    /// The machine's own tracked scalar, by the name the menu tracks it under: `usedEnergy`
    /// (`TileEntityElectricPump.java:427-433`).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        match name {
            USED_ENERGY => Some(MenuScalar::Bool(self.used_energy)),
            _ => None,
        }
    }

    /// The fluid the pump is pumping (`getActiveType`).
    pub fn active_type(&self) -> Option<&FluidResource> {
        self.active_type.as_ref().map(|(r, _)| r)
    }

    /// `getTicksRequired`: 19, shortened by speed upgrades.
    pub const fn ticks_required(&self) -> i32 {
        self.ticks_required
    }

    /// The nodes the pump found a source at and will look around again (`recurringNodes`), in
    /// insertion order.
    pub fn recurring_nodes(&self) -> &[[i32; 3]] {
        &self.recurring_nodes
    }

    /// `recalculateUpgrades`: the speed upgrade shortens the operation and raises the output rate
    /// (`BASE_OUTPUT_RATE * (installed + 1)`).
    pub fn recalculate_upgrades(&mut self) {
        self.machine.recalculate_upgrades();
        let speed = self
            .machine
            .upgrades
            .installed(upgrade_ids::SPEED)
            .min(i32::MAX as u32) as i32;
        let Some(speed_max) = self.machine.upgrades.max_lookup().speed_max else {
            self.ticks_required = BASE_TICKS_REQUIRED;
            self.output_rate = BASE_OUTPUT_RATE;
            return;
        };
        self.ticks_required = get_ticks(BASE_TICKS_REQUIRED, speed, speed_max);
        self.output_rate = BASE_OUTPUT_RATE.saturating_mul(speed.saturating_add(1));
    }

    /// The values the pump's menu tracks: the base tile's
    /// (`TileEntityMekanism.addContainerTrackers`), which is what its `TileEntityMekanism` parent
    /// tracks, since an electric pump is not a recipe machine.
    pub fn tracked_values(&self) -> BaseValues {
        self.machine.menu_values()
    }

    /// `TileEntityElectricPump.addContainerTrackers`
    /// (`TileEntityElectricPump.java:427-433`): the base list, then `usedEnergy`.
    ///
    /// `activeType` is a `SyncableResource` — a mod payload — so it stays out of the data slots
    /// (`docs/gaps/port-w35.md`).
    pub fn track_container(&self, tracked: &mut TrackedList) -> MenuPlan {
        let mut plan = track(tracked, &self.tracked_values());
        plan.track_machine(tracked, USED_ENERGY, self.used_energy);
        plan
    }

    /// The layout of the values [`Self::track_container`] tracks — the server's list and the
    /// client's decode are one layout (`docs/gaps/port-w35.md`).
    ///
    /// It is tracked into a throwaway list so the values' own getters state the layout once, in
    /// [`Self::track_container`].
    pub fn menu_plan(&self) -> MenuPlan {
        let mut tracked = TrackedList::new();
        self.track_container(&mut tracked)
    }

    /// `GuiElectricPump.addGuiElements`, over the values the menu tracks: the inner screen of the
    /// energy and the stored fluid, the down arrow, the power bar, the fluid gauge and the energy
    /// tab (`docs/gaps/port-w35.md` says what a gauge can and cannot read).
    pub fn add_elements(
        &self,
        screen: &mut MekanismScreen,
        read: &MachineReadout,
        values: &MenuValues,
    ) {
        let fluid = tracked_tank(values, 0, crate::tanks::MAX_FLUID, TankKind::Fluid);
        // The tank's type travels as a payload (`mekanism:update_container`, W39), but this
        // family does not supply one yet (`BaseValues::with_fluid_tank_types`), so the inner screen
        // still cannot name the fluid the pump would collect while the tank is empty: it reports
        // `NO_FLUID`.
        //
        // `estimateIncrementAmount` reads the tank's own resource (heavy water's configured amount
        // or a bucket), which the menu does not track either, so the gauge warns against a bucket.
        mekanism_machine_screens::simple::electric_pump(
            screen,
            read,
            &fluid,
            None,
            Arc::new(|| crate::tanks::BUCKET as i32),
        );
    }

    /// `saveAdditional`: the tile's own state, the operation's tick, the fluid being pumped and the
    /// recurring nodes.
    ///
    /// The active resource is encoded while the registry is available during pickup or load.
    pub fn save(&self, tag: &mut mod_api::Compound) {
        self.machine.save(tag);
        self.save_fields(tag);
    }

    /// Writes this tile's fields after the base machine has saved its state and upgrades.
    pub fn save_fields(&self, tag: &mut mod_api::Compound) {
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::PROGRESS),
            Tag::Int(self.operating_ticks),
        );
        tag.remove(&JavaString::from(
            mekanism_api::serialization_constants::FLUID,
        ));
        if let Some((_, encoded)) = &self.active_type {
            tag.insert(
                JavaString::from(mekanism_api::serialization_constants::FLUID),
                encoded.clone(),
            );
        }
        tag.remove(&JavaString::from(
            mekanism_api::serialization_constants::RECURRING_NODES,
        ));
        if !self.recurring_nodes.is_empty() {
            tag.insert(
                JavaString::from(mekanism_api::serialization_constants::RECURRING_NODES),
                Tag::List(
                    self.recurring_nodes
                        .iter()
                        .map(|pos| pos_tag(*pos))
                        .collect(),
                ),
            );
        }
    }

    /// `loadAdditional`.
    pub fn load(&mut self, host: &dyn Host, tag: &mod_api::Compound) {
        self.machine.load_with_host(host, tag);
        self.operating_ticks = match tag.get(&JavaString::from(
            mekanism_api::serialization_constants::PROGRESS,
        )) {
            Some(Tag::Int(value)) => *value,
            _ => 0,
        };
        self.active_type = tag
            .get(&JavaString::from(
                mekanism_api::serialization_constants::FLUID,
            ))
            .and_then(|stored| {
                let codec = mekanism_api::fluid::FluidResourceCodec;
                let resource = codec.decode_resource(host, stored)?;
                let encoded = codec.encode_resource(host, &resource)?;
                Some((resource, encoded))
            });
        self.recurring_nodes.clear();
        if let Some(Tag::List(entries)) = tag.get(&JavaString::from(
            mekanism_api::serialization_constants::RECURRING_NODES,
        )) {
            for entry in entries {
                if let Some(pos) = read_pos_tag(entry) {
                    self.recurring_nodes.push(pos);
                }
            }
        }
    }

    /// `suck`: a source below the pump first, then the recurring nodes in a shuffled order, each
    /// with its six neighbours inside `general.maxPumpRange`.
    ///
    /// One call visits at most `1 + 6n` blocks for `n` recurring nodes, which is the bounded walk
    /// the pump's one operation a tick is allowed.
    fn suck(&mut self, host: &mut dyn ServerHost, place: MachinePlace) -> bool {
        let has_filter = self.machine.upgrades.installed(upgrade_ids::FILTER) > 0;
        // `suck(level, worldPosition.relative(Direction.DOWN), hasFilter, true, transaction)`.
        let below = place.below();
        if self.suck_at(host, place, below, has_filter, true) {
            return true;
        }
        // `Collections.shuffle(tempPumpList)`: the nodes are visited in a random order so a pump
        // does not always start from the same one.
        let mut nodes = self.recurring_nodes.clone();
        if let Err(e) = shuffle(&mut nodes, &mut self.random) {
            log::error!("Pump node list exceeds Java list size: {e}");
            return false;
        }
        let max_range = f64::from(MekanismConfig::general().max_pump_range.get());
        for node in nodes {
            if self.suck_at(host, place, node, has_filter, false) {
                return true;
            }
            for direction in DIRECTIONS {
                let neighbour = offset(node, direction.normal());
                if distance_between(place.pos, neighbour) <= max_range
                    && self.suck_at(host, place, neighbour, has_filter, true)
                {
                    return true;
                }
            }
            self.recurring_nodes.retain(|existing| *existing != node);
        }
        false
    }

    /// `suck(level, pos, hasFilter, addRecurring, transaction)`: take the source block at `pos` if
    /// it is one, and note the node when `add_recurring`.
    ///
    /// The world read is [`source_at`]; the decision is [`pumpable`]; everything else is the move,
    /// which is one transaction: a tank that cannot take the whole block, or a world that cannot
    /// give it up, leaves both as they were.
    fn suck_at(
        &mut self,
        host: &mut dyn ServerHost,
        place: MachinePlace,
        pos: [i32; 3],
        has_filter: bool,
        add_recurring: bool,
    ) -> bool {
        let source = source_at(host, place, pos);
        self.suck_source(host, place, pos, source, has_filter, add_recurring)
    }

    /// The move half of `suck`, given what the world says about `pos` (`None` for nothing at all):
    /// the decision ([`pumpable`]) and the transaction.
    pub fn suck_source(
        &mut self,
        host: &mut dyn ServerHost,
        place: MachinePlace,
        pos: [i32; 3],
        source: Option<SourceBlock>,
        has_filter: bool,
        add_recurring: bool,
    ) -> bool {
        let Some(output) = self.pumpable(host, source.as_ref(), has_filter) else {
            return false;
        };
        let Some(source) = source else { return false };
        let target = place.level;
        let infinite = infinite_source(host, source.fluid, target);
        let result = host.transaction(|host, tx| {
            // A finite source may yield a different bucket. Probe the predicted yield without
            // keeping it (TileEntityElectricPump.java, suck), then store only the actual yield.
            let mut actual = output;
            let mut changed_fluid = false;
            if !infinite {
                let resource = FluidResource::of(&actual);
                let amount = actual.amount as i32;
                let probe = host.transaction(|host, sub| -> Result<(), _> {
                    Err(self.tank.insert(
                        &resource,
                        amount,
                        host,
                        sub,
                        mekanism_api::AutomationType::Internal,
                    ))
                });
                match probe {
                    Err(mod_api::TransactionError::Aborted(Ok(n))) if n == amount => {}
                    Err(mod_api::TransactionError::Aborted(Ok(_))) => {
                        return Err(TransferAbort::Refused);
                    }
                    error => return Err(TransferAbort::Failed(format!("tank probe: {error:?}"))),
                }
                let picked = target
                    .pickup_fluid(host, pos, None, tx)
                    .map_err(|e| TransferAbort::Failed(format!("picking up fluid: {e:?}")))?
                    .and_then(|stack| stack.fluid.key())
                    .ok_or(TransferAbort::Refused)?;
                if picked != source.fluid {
                    changed_fluid = true;
                    actual = pump_output(host, picked, has_filter).ok_or(TransferAbort::Refused)?;
                }
            }
            let resource = FluidResource::of(&actual);
            let amount = actual.amount as i32;
            let inserted = self
                .tank
                .insert(
                    &resource,
                    amount,
                    host,
                    tx,
                    mekanism_api::AutomationType::Internal,
                )
                .map_err(|e| TransferAbort::Failed(format!("inserting pumped fluid: {e}")))?;
            if inserted == 0 || (!changed_fluid && inserted != amount) {
                return Err(TransferAbort::Refused);
            }
            if inserted < amount {
                log::warn!("Pump at {pos:?} accepted {inserted} of {amount} after pickup");
            }
            let encoded = mekanism_api::fluid::FluidResourceCodec
                .encode_resource(host, &resource)
                .ok_or_else(|| {
                    TransferAbort::Failed(format!("cannot encode pumped fluid {resource:?}"))
                })?;
            target
                .play_fluid_effects(host, pos, source.fluid, true, None, tx)
                .map_err(|e| TransferAbort::Failed(format!("queuing pickup effects: {e:?}")))?;
            Ok((resource, encoded))
        });
        match result {
            Ok(active) => self.active_type = Some(active),
            Err(mod_api::TransactionError::Aborted(TransferAbort::Refused)) => return false,
            Err(error) => {
                log::error!("Electric pump pickup at {pos:?}: {error}");
                return false;
            }
        }
        if add_recurring && !self.recurring_nodes.contains(&pos) {
            self.recurring_nodes.push(pos);
        }
        true
    }

    /// `suck`'s decision: what the pump would put in its tank for the block the world reports at a
    /// position, or `None` when there is nothing to take.
    ///
    /// A source only (a flowing block has nothing to take), the fluid the machine is already
    /// pumping, and the block's whole output has to fit in the tank
    /// (`estimateIncrementAmount <= getNeeded`).
    pub fn pumpable(
        &self,
        host: &dyn Host,
        source: Option<&SourceBlock>,
        has_filter: bool,
    ) -> Option<FluidStack> {
        let source = source?;
        if !source.source {
            return None;
        }
        let output = pump_output(host, source.fluid, has_filter)?;
        if let Some(active) = self.active_type()
            && !active.matches(&output)
        {
            return None;
        }
        Some(output)
    }

    /// `ResourceUtils.emit(fluidHandlerAbove.getCapability(), fluidTank, outputRate, null)`: push
    /// up to `outputRate` units of the tank's fluid into the handler above the pump.
    ///
    /// The lookup is Java's `fluidHandlerAbove` cache, kept in [`ABOVE`] rather than on the machine
    /// (a handler is not `Send`, and a machine value is). As in Java, a handler that has gone or
    /// will not take the fluid is forgotten (`fluidHandlerAbove = null`), so the next push looks
    /// again.
    fn emit_above(&mut self, host: &mut dyn ServerHost, place: MachinePlace) {
        let held = self.tank.as_stack();
        let Some(stored) = held.resource() else {
            return;
        };
        let available = self.tank.amount_as_long().min(i64::from(self.output_rate));
        if available <= 0 {
            return;
        }
        let above = place.above();
        let key = (place.level, place.pos);
        // `Capabilities.FLUID.createCache(level, worldPosition.above(), Direction.DOWN)`.
        let mut cache = take_above(key).unwrap_or_else(|| {
            BlockCapabilityCache::new(&mod_api::FLUIDS, place.level, above, Some(Direction::Down))
        });
        let resource = FluidResource::of(&stored.to_stack(1));
        // One transaction, as `ResourceUtils.emit` runs the insert and the drain: an abort leaves
        // the tank as it was. The borrow of the cache ends with the block, so it goes back below.
        let inserted = {
            let Some(handler) = cache.get(host) else {
                self.remember_above(None);
                return;
            };
            let tank = Arc::clone(&self.tank);
            match host.transaction(|host, tx| {
                // available is positive and bounded by the i32 output rate.
                let inserted = handler
                    .insert(host, tx, &resource, available as u32)
                    .map_err(|e| format!("destination insert: {e:?}"))?;
                if i64::from(inserted) > available {
                    return Err(format!("destination accepted {inserted} of {available}"));
                }
                let drained = tank
                    .extract(
                        &resource,
                        inserted as i32,
                        host,
                        tx,
                        mekanism_api::AutomationType::Internal,
                    )
                    .map_err(|e| format!("pump drain: {e}"))?;
                if drained != inserted as i32 {
                    return Err(format!("pump drained {drained} of {inserted}"));
                }
                Ok(drained)
            }) {
                Ok(inserted) => inserted,
                Err(e) => {
                    log::error!("Pushing fluid above {:?}: {e:?}", place.pos);
                    return;
                }
            }
        };
        if inserted <= 0 {
            // A handler that will not take the fluid is forgotten, so the next tick looks again
            // (`fluidHandlerAbove = null`).
            self.remember_above(None);
            return;
        }
        put_above(key, cache);
        self.remember_above(Some(key));
    }

    /// Remembers where this pump's [`ABOVE`] entry is, or that it has none: the one place
    /// [`ElectricPump::forget_cache`] reads, so a dropped machine cannot leave a stale entry.
    fn remember_above(&self, key: Option<(LevelRef, [i32; 3])>) {
        *self
            .above
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = key;
    }

    /// `setRemoved`'s own half: the pump is gone, so its [`ABOVE`] entry is dropped rather than left
    /// for a handler that will never be polled again.
    pub fn forget_cache(&self) {
        let key = self
            .above
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(key) = key {
            drop_above(key);
        }
    }
}

/// The removal moment for [`ABOVE`]: the block entity's attachment drops its machine value when the
/// block breaks, its chunk unloads or its level closes, which is when Java's
/// `TileEntityMekanism.setRemoved` runs (`TileEntityTransmitter.java:165-171`'s counterpart for this
/// machine). The port has no removal hook on a machine value, so the value's own end is the moment,
/// as it is for `mekanism_utility_machines::driver::UtilityMachine`.
impl Drop for ElectricPump {
    fn drop(&mut self) {
        self.forget_cache();
    }
}

/// `getOutput`: water with a filter upgrade becomes heavy water; every other source is one bucket
/// of itself.
pub fn pump_output(host: &dyn Host, source: FluidKey, has_filter: bool) -> Option<FluidStack> {
    if has_filter && is_water(host, source) {
        let key = host.fluid_key("mekanism:heavy_water")?;
        let amount = MekanismConfig::general().pump_heavy_water_amount.get() as u32;
        return Some(FluidStack::new(key, amount));
    }
    Some(FluidStack::new(source, tanks::BUCKET as u32))
}

/// Whether `fluid` is `minecraft:water` (`sourceFluid == Fluids.WATER`).
pub fn is_water(host: &dyn Host, fluid: FluidKey) -> bool {
    host.fluid_key("minecraft:water")
        .is_some_and(|water| water == fluid)
}

/// One boolean game rule (`level.getGameRules().get(GameRules.WATER_SOURCE_CONVERSION)`).
fn game_rule(host: &dyn Host, level: LevelRef, rule: &str) -> bool {
    matches!(
        level.game_rule(host, rule),
        Ok(Some(GameRuleValue::Bool(true)))
    )
}

/// `isInfiniteSource`: whether taking this block leaves the source behind — the two vanilla
/// conversion game rules, unless `general.pumpInfiniteFluidSources` says every source is infinite.
pub fn infinite_source(host: &dyn Host, source: FluidKey, level: LevelRef) -> bool {
    if !MekanismConfig::general().pump_infinite_fluid_sources.get() {
        if is_water(host, source) {
            return game_rule(host, level, "minecraft:water_source_conversion");
        }
        if host
            .fluid_key("minecraft:lava")
            .is_some_and(|lava| lava == source)
        {
            return game_rule(host, level, "minecraft:lava_source_conversion");
        }
    }
    false
}

/// Whether the tank is holding heavy water (`fluidTank.resource().is(MekanismFluids.HEAVY_WATER)`).
pub fn is_heavy_water(host: &dyn Host, tank: &BasicFluidTank) -> bool {
    let held = tank.as_stack();
    let Some(resource) = held.resource() else {
        return false;
    };
    let Some(key) = resource.fluid().key() else {
        return false;
    };
    host.fluid_key("mekanism:heavy_water")
        .is_some_and(|heavy_water| heavy_water == key)
}

/// What the world says about one position (`WorldUtils.getBlockState` then
/// `BlockState.getFluidState`): the fluid there and whether it is a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceBlock {
    /// The fluid the block holds (`fluidState.getType`).
    pub fluid: FluidKey,
    /// Whether it is a source (`fluidState.isSource`); a flowing block is not.
    pub source: bool,
}

/// `WorldUtils.getBlockState` + `getFluidState`: the fluid at `pos`, or `None` where the chunk is
/// not loaded or the block holds none.
pub fn source_at(host: &dyn Host, place: MachinePlace, pos: [i32; 3]) -> Option<SourceBlock> {
    let state = place.block_state(host, pos)?;
    let fluid_state = state.fluid_state(&host.block_states())?;
    if fluid_state.is_empty() {
        return None;
    }
    Some(SourceBlock {
        fluid: fluid_state.fluid,
        source: fluid_state.is_source(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::AutomationType;
    use mekanism_api::energy::EnergyContainer;
    use mod_api::prelude::BlockStatesHost;
    use mod_api::{Compound, GameRuleValue};

    #[test]
    fn pump_rolls_back_energy_before_active_type_and_on_partial_energy() {
        let mut host = crate::test_support::host();
        let place = MachinePlace::new(host.level.level(), [0, 64, 0]);
        let mut pump = ElectricPump::new(Upgrades::none(&[]), 0, Recipes::installed()).unwrap();
        let per_tick = pump.machine.energy.energy_per_tick();
        assert!(per_tick > 1);

        // Partial energy must roll back completely without advancing operating_ticks.
        let partial = per_tick - 1;
        host.transaction(|host, tx| -> Result<(), ()> {
            pump.machine
                .energy
                .insert_energy(partial, host, tx, AutomationType::Internal)
                .unwrap();
            Ok(())
        })
        .unwrap();
        pump.tick(&mut host, place);
        assert_eq!(pump.machine.energy.amount_as_long(), i64::from(partial));
        assert!(!pump.used_energy());

        // Full energy with no active_type yet: ticks 1..18 must NOT consume energy (`Java:154-171`).
        host.transaction(|host, tx| -> Result<(), ()> {
            pump.machine
                .energy
                .insert_energy(per_tick * 10, host, tx, AutomationType::Internal)
                .unwrap();
            Ok(())
        })
        .unwrap();
        let before = pump.machine.energy.amount_as_long();
        pump.tick(&mut host, place);
        assert_eq!(pump.machine.energy.amount_as_long(), before);
        assert!(!pump.used_energy());
        assert_eq!(pump.operating_ticks, 1);
    }

    #[test]
    fn pump_restores_active_type_tank_and_energy_on_save_load_and_respects_water_conversion() {
        let mut host = crate::test_support::host();
        let water_key = host
            .fluid_key("minecraft:water")
            .expect("vanilla water key");
        host.level.game_rules.insert(
            "minecraft:water_source_conversion",
            GameRuleValue::Bool(true),
        );
        let place = MachinePlace::new(host.level.level(), [4, 64, 4]);
        let below = place.below();
        host.level.set_block(below, "minecraft:water");

        let mut pump = ElectricPump::new(Upgrades::none(&[]), 0, Recipes::installed()).unwrap();
        let inserted_energy = host
            .transaction(|host, tx| -> Result<i32, ()> {
                Ok(pump
                    .machine
                    .energy
                    .insert_energy(5_000, host, tx, AutomationType::Internal)
                    .unwrap())
            })
            .unwrap();
        assert!(inserted_energy > 0);

        let source = SourceBlock {
            fluid: water_key,
            source: true,
        };
        assert!(pump.suck_source(&mut host, place, below, Some(source), false, true));
        assert_eq!(pump.tank.amount_as_long(), tanks::BUCKET);
        assert!(pump.active_type().is_some());
        assert_eq!(pump.recurring_nodes(), &[below]);

        let mut tag = Compound::new();
        pump.save(&mut tag);

        let mut restored = ElectricPump::new(Upgrades::none(&[]), 0, Recipes::installed()).unwrap();
        restored.load(&host, &tag);
        assert_eq!(restored.active_type(), pump.active_type());
        assert_eq!(restored.tank.amount_as_long(), tanks::BUCKET);
        assert_eq!(
            restored.machine.energy.amount_as_long(),
            i64::from(inserted_energy)
        );
        assert_eq!(restored.recurring_nodes(), &[below]);

        // After reset(), saving clears stale fluid & recurring_nodes tags.
        restored.reset();
        restored.save(&mut tag);
        assert!(!tag.contains_key(&JavaString::from(
            mekanism_api::serialization_constants::FLUID
        )));
        assert!(!tag.contains_key(&JavaString::from(
            mekanism_api::serialization_constants::RECURRING_NODES
        )));
    }
}
