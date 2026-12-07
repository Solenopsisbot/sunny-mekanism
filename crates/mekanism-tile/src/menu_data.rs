// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A machine's menu values: one layout, tracked on the server and read back on the client.
//!
//! Java's `TileEntityMekanism.addContainerTrackers` (`TileEntityMekanism.java:925-968`) walks the
//! tile's pieces in one fixed order and every subclass appends its own after it:
//!
//! | Java | Values | Menu data slots |
//! |---|---|---|
//! | `:929-931` the components (`TileComponentSecurity.trackForMainContainer`) | the security mode | — not tracked yet (see below) |
//! | `:932-936` redstone | `controlType`, `isPowered`, `wasPowered` | 3 |
//! | `:937-941` chemicals | one `SyncableLargeResourceStack` per tank | 2 per tank (the amount) |
//! | `:942-946` fluids | the same | 2 per tank |
//! | `:947-953` heat | `getHeat`, `getHeatCapacity` | 2 + 2 |
//! | `:955,970-974` last energy received | the previous tick’s accepted input, when the tile has a tracker | 2 |
//! | `:956-967` energy | the capacity and the per-tick rate (for a machine that supports upgrades or has adjustable rates), then the amount | 2 + 1 + 2 |
//! | `TileEntityRecipeMachine.java:172-178` | `trackedErrors`, `hasXpContainment` | one per error, then 1 |
//! | `TileEntityProgressMachine.java:80-84` | the operating ticks, the ticks required | 1 + 1 |
//!
//! The remaining differences are recorded in `docs/gaps/port-w32.md`:
//!
//! - **the security mode is not tracked**, because no machine builds a `TileComponentSecurity` yet
//!   (`docs/gaps/port-w27.md`'s `upgrades` row is the same absence for `TileComponentUpgrade`);
//! - **`getActive` is tracked after the progress pair**, which Java instead carries in the block
//!   entity's update tag: Sunrise's client holds no copy of a machine (`MachinePart` does not sync
//!   the machine value), so a screen that reads `tile::getActive` (`GuiEnergyTab`, `GuiProgress`'s
//!   boolean form) needs it in the menu's data.
//!
//! # One layout, both halves
//!
//! [`MenuPlan::of`] turns a [`MenuShape`] — what a machine has, not what it holds — into the first
//! data slot of every value, from each value's [`SyncValue::WIDTH`], and the property index of
//! every entry (a payload takes one and no slot). The server tracks its `TrackedList` through that
//! plan ([`track`]) and a client reads [`MenuValues`] back through the same plan, so the two halves
//! cannot disagree about a slot or a property. A machine that appends its own values appends them
//! to the plan too ([`MenuPlan::track_extra`], [`MenuPlan::track_payload_extra`]), by the name its
//! crate gives them.
//!
//! A value too wide for an `i32` slot — an item stack, a tank's *resource type*, a filter list —
//! is tracked as a **payload** entry: it takes a property index and travels in the menu's own
//! payload (`mekanism:update_container`, W39's channel), which the client decodes as the type its
//! call site names ([`MenuValues::payload`]). The tank types are laid out with their amounts
//! because Java's one `SyncableLargeResourceStack` sits beside one tank; the port splits it into
//! the amount's two slots and the type's payload (W32's deviation, `docs/gaps/port-w32.md`).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use mekanism_api::energy::EnergyContainer;
use mekanism_api::incremental_enum::IncrementalEnum;
use mod_api::Identifier;

pub use mekanism_menus::container::RecipeContainers;
pub use mekanism_menus::sync::{
    DataSlotUpdate, DoubleBits, MenuScalar, MenuValue, PayloadSyncable, ResourceAmount,
    SyncOrdinal, SyncUpdate, SyncValue, Syncable, SyncableData, SyncableEnum, SyncablePayload,
    Tracked, TrackedList,
};

use crate::facts::TileFacts;
use crate::redstone::RedstoneControl;
use crate::state::SharedState;

/// A value read every broadcast, from wherever the machine keeps it.
pub type ValueSource<T> = Arc<dyn Fn() -> T + Send + Sync>;

/// A tank's amount, which is the half of a `SyncableLargeResourceStack` that travels.
pub type AmountSource = ValueSource<i64>;

/// One menu data slot's value, as the client last received it (`MenuData::get`).
pub type SlotSource = Arc<dyn Fn(usize) -> Option<i32> + Send + Sync>;

/// One payload value's bytes, as the client last received them, by property index
/// (`menus::client::MenuPayloads::get`).
///
/// A value too wide for a data slot travels in the menu's own payload
/// (`mekanism:update_container`), so the client reads it by the property index the plan gives it.
pub type PayloadSource = Arc<dyn Fn(i32) -> Option<Vec<u8>> + Send + Sync>;

/// `getControlType`'s encoding: the mode's ordinal, and anything out of range is `DISABLED`
/// (`ByIdMap.continuous(RedstoneControl::ordinal, values(), OutOfBoundsStrategy.ZERO)`).
impl SyncOrdinal for RedstoneControl {
    fn ordinal(self) -> i32 {
        self as i32
    }

    fn from_ordinal(ordinal: i32) -> Option<Self> {
        // Java's decoder answers a value for every id, so the client never refuses one.
        Some(usize::try_from(ordinal).map_or(Self::Disabled, Self::by_index))
    }
}

/// The three redstone values' slots (`TileEntityMekanism.java:932-936`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RedstoneSlots {
    /// `controlType`.
    pub mode: i32,
    /// `isPowered`.
    pub powered: i32,
    /// `wasPowered`.
    pub was_powered: i32,
}

/// The heat capacitor's slots (`TileEntityMekanism.java:947-953`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeatSlots {
    /// `getHeat`, a `double`.
    pub heat: i32,
    /// `getHeatCapacity`, a `double`.
    pub capacity: i32,
}

/// The energy container's slots (`TileEntityMekanism.java:954-967`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnergySlots {
    /// `getCapacityAsLong`, which Java tracks only for a machine that supports upgrades or has
    /// adjustable rates.
    pub capacity: Option<i32>,
    /// `getEnergyPerTick`, tracked beside the capacity and for the same machines.
    pub per_tick: Option<i32>,
    /// The amount `amountAsLong` reads.
    pub amount: i32,
}

/// The tracked error lamps (`TileEntityRecipeMachine.java:172-178`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ErrorSlots {
    /// The first lamp's slot; one lamp per error follows it.
    pub first: i32,
    /// How many lamps the machine tracks.
    pub count: usize,
}

/// The progress machine's two values (`TileEntityProgressMachine.java:80-84`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgressSlots {
    /// The operating ticks (`getRecipeProgress`).
    pub operating_ticks: i32,
    /// The ticks one operation takes (`getTicksRequired`).
    pub ticks_required: i32,
}

/// A value a machine's own class tracks, after the base list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtraSlot {
    /// The name the machine's crate gives it, which the client's layout names too.
    pub name: &'static str,
    /// Its first data slot.
    pub slot: i32,
    /// How many slots it occupies.
    pub width: usize,
}

/// A payload value the machine tracks: it takes a property index and no data slot.
///
/// The base list's tank types are anonymous (the client asks by tank index); a machine's own
/// payload carries the name both halves give it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PayloadSlot {
    /// The name the machine's crate gives it, or `None` for a tank's type (asked by index).
    pub name: Option<&'static str>,
    /// Its property index in the tracked list (`TrackedList`'s entry position).
    pub property: i32,
}

/// What a machine tracks, without its values: the shape of the list.
///
/// Both halves of a value come from this — the server tracks it and the client decodes it — so a
/// machine states its order once, here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuShape {
    /// The tile components' own values, tracked before the base tile's
    /// (`TileEntityMekanism.addContainerTrackers`'s `for (ITileComponent component : components)`):
    /// a name and its width. Java's security mode is the first (`TileComponentSecurity`).
    pub leading: Vec<(&'static str, usize)>,
    /// `supportsRedstone`: the mode, the current power and the last tick's.
    pub redstone: bool,
    /// One amount per chemical tank, in `getChemicalTanks()` order.
    pub chemical_tanks: usize,
    /// One amount per fluid tank, in `getFluidTanks()` order.
    pub fluid_tanks: usize,
    /// The heat capacitor's heat and capacity.
    pub heat: bool,
    /// The energy values, and whether the capacity and the per-tick rate go with them
    /// (`supportsUpgrades() || machineEnergy.adjustableRates()`).
    pub energy: Option<bool>,
    /// The tile has a received-energy tracker (`trackLastEnergy`).
    pub last_energy_received: bool,
    /// One lamp per tracked error (`TileEntityRecipeMachine.trackedErrors`).
    pub errors: usize,
    /// `hasXpContainment`.
    pub xp_containment: bool,
    /// The progress machine's operating ticks and ticks required.
    pub progress: bool,
    /// `getActive`, which the port tracks here because it has no client-side tile.
    pub active: bool,
    /// A machine's own values, in the order it appends them.
    pub extras: Vec<(&'static str, usize)>,
    /// A machine's own payload values, in the order it appends them: each takes a property index
    /// and no data slot (W39's channel; Java's `SyncableItemStack` and friends).
    pub payloads: Vec<&'static str>,
}

/// Where every value of a [`MenuShape`] sits in the menu's data slots.
///
/// The plan is the port's answer to `MekanismContainer.trackedData`'s property indices: the server
/// builds its [`TrackedList`] from it and the client reads the slots back through it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuPlan {
    /// The tile components' values, before the base tile's, in the components' own order.
    pub leading: Vec<ExtraSlot>,
    /// The redstone values.
    pub redstone: Option<RedstoneSlots>,
    /// The first slot of each chemical tank's amount.
    pub chemical_tanks: Vec<i32>,
    /// The first slot of each fluid tank's amount.
    pub fluid_tanks: Vec<i32>,
    /// The heat capacitor's values.
    pub heat: Option<HeatSlots>,
    /// The energy container's values.
    pub energy: Option<EnergySlots>,
    /// First word of the previous tick’s accepted energy.
    pub last_energy_received: Option<i32>,
    /// The tracked error lamps.
    pub errors: Option<ErrorSlots>,
    /// `hasXpContainment`.
    pub xp_containment: Option<i32>,
    /// The progress machine's values.
    pub progress: Option<ProgressSlots>,
    /// `getActive`.
    pub active: Option<i32>,
    /// One payload per chemical tank: its resource type, in `getChemicalTanks()` order.
    pub chemical_types: Vec<PayloadSlot>,
    /// One payload per fluid tank: its resource type, in `getFluidTanks()` order.
    pub fluid_types: Vec<PayloadSlot>,
    /// The machine's own payload values.
    pub payloads: Vec<PayloadSlot>,
    /// The machine's own values.
    pub extras: Vec<ExtraSlot>,
    /// The list's width: the next free data slot.
    pub width: i32,
    /// The next free property index (`TrackedList::len()` after tracking the same values).
    pub next_property: i32,
}

/// Hands out the next data slot and the next property index, one value at a time.
///
/// Java's property index is the entry's position in `MekanismContainer.trackedData`, and the port
/// keeps it beside each entry's first data slot: a payload entry takes a property and no slot, a
/// fixed-width entry takes both.
struct Cursor {
    slot: i32,
    property: i32,
}

impl Cursor {
    /// One fixed-width entry of `width` data slots: one property, then its first slot.
    fn take(&mut self, width: usize) -> i32 {
        let slot = self.slot;
        self.slot += width as i32;
        self.property += 1;
        slot
    }

    /// `count` fixed-width entries of one slot each (a machine's tracked error lamps).
    fn take_each(&mut self, count: usize, width: usize) -> i32 {
        let first = self.slot;
        self.slot += (count * width) as i32;
        self.property += count as i32;
        first
    }

    /// One payload entry: a property index and no data slot.
    fn payload(&mut self) -> i32 {
        let property = self.property;
        self.property += 1;
        property
    }
}

impl MenuPlan {
    /// The plan for `shape`: every value's first slot, from its [`SyncValue::WIDTH`], and every
    /// entry's property index (a payload takes one and no slot).
    ///
    /// The tank types interleave with their amounts — amount, type, amount, type — because Java's
    /// single `SyncableLargeResourceStack` (`TileEntityMekanism.java:937-946`) sits beside one tank,
    /// and the port's split of it takes two entries.
    pub fn of(shape: &MenuShape) -> Self {
        let mut cursor = Cursor {
            slot: 0,
            property: 0,
        };
        let mut leading = Vec::with_capacity(shape.leading.len());
        for &(name, width) in &shape.leading {
            leading.push(ExtraSlot {
                name,
                slot: cursor.take(width),
                width,
            });
        }
        let redstone = shape.redstone.then(|| RedstoneSlots {
            mode: cursor.take(<i32 as SyncValue>::WIDTH),
            powered: cursor.take(<bool as SyncValue>::WIDTH),
            was_powered: cursor.take(<bool as SyncValue>::WIDTH),
        });
        let mut chemical_types = Vec::with_capacity(shape.chemical_tanks);
        let chemical_tanks = (0..shape.chemical_tanks)
            .map(|_| {
                let amount = cursor.take(<ResourceAmount as SyncValue>::WIDTH);
                chemical_types.push(PayloadSlot {
                    name: None,
                    property: cursor.payload(),
                });
                amount
            })
            .collect();
        let mut fluid_types = Vec::with_capacity(shape.fluid_tanks);
        let fluid_tanks = (0..shape.fluid_tanks)
            .map(|_| {
                let amount = cursor.take(<ResourceAmount as SyncValue>::WIDTH);
                fluid_types.push(PayloadSlot {
                    name: None,
                    property: cursor.payload(),
                });
                amount
            })
            .collect();
        let heat = shape.heat.then(|| HeatSlots {
            heat: cursor.take(<DoubleBits as SyncValue>::WIDTH),
            capacity: cursor.take(<DoubleBits as SyncValue>::WIDTH),
        });
        let last_energy_received = (shape.energy.is_some() && shape.last_energy_received)
            .then(|| cursor.take(<i64 as SyncValue>::WIDTH));
        let energy = shape.energy.map(|adjustable| EnergySlots {
            capacity: adjustable.then(|| cursor.take(<i64 as SyncValue>::WIDTH)),
            per_tick: adjustable.then(|| cursor.take(<i32 as SyncValue>::WIDTH)),
            amount: cursor.take(<i64 as SyncValue>::WIDTH),
        });
        let errors = (shape.errors > 0).then(|| ErrorSlots {
            first: cursor.take_each(shape.errors, <bool as SyncValue>::WIDTH),
            count: shape.errors,
        });
        let xp_containment = shape
            .xp_containment
            .then(|| cursor.take(<bool as SyncValue>::WIDTH));
        let progress = shape.progress.then(|| ProgressSlots {
            operating_ticks: cursor.take(<i32 as SyncValue>::WIDTH),
            ticks_required: cursor.take(<i32 as SyncValue>::WIDTH),
        });
        let active = shape
            .active
            .then(|| cursor.take(<bool as SyncValue>::WIDTH));
        let mut extras = Vec::with_capacity(shape.extras.len());
        for &(name, width) in &shape.extras {
            extras.push(ExtraSlot {
                name,
                slot: cursor.take(width),
                width,
            });
        }
        let payloads = shape
            .payloads
            .iter()
            .map(|name| PayloadSlot {
                name: Some(name),
                property: cursor.payload(),
            })
            .collect();
        Self {
            leading,
            redstone,
            chemical_tanks,
            fluid_tanks,
            heat,
            last_energy_received,
            energy,
            errors,
            xp_containment,
            progress,
            active,
            chemical_types,
            fluid_types,
            payloads,
            extras,
            width: cursor.slot,
            next_property: cursor.property,
        }
    }

    /// The shape this plan lays out, so a plan can be handed to a client and read back.
    pub fn shape(&self) -> MenuShape {
        MenuShape {
            leading: self
                .leading
                .iter()
                .map(|extra| (extra.name, extra.width))
                .collect(),
            redstone: self.redstone.is_some(),
            chemical_tanks: self.chemical_tanks.len(),
            fluid_tanks: self.fluid_tanks.len(),
            heat: self.heat.is_some(),
            last_energy_received: self.last_energy_received.is_some(),
            energy: self
                .energy
                .map(|energy| energy.capacity.is_some() && energy.per_tick.is_some()),
            errors: self.errors.map_or(0, |errors| errors.count),
            xp_containment: self.xp_containment.is_some(),
            progress: self.progress.is_some(),
            active: self.active.is_some(),
            extras: self
                .extras
                .iter()
                .map(|extra| (extra.name, extra.width))
                .collect(),
            payloads: self
                .payloads
                .iter()
                .map(|payload| {
                    payload
                        .name
                        .expect("a named payload in the plan's own list")
                })
                .collect(),
        }
    }

    /// The list's width, which is the menu file's `data_slots`
    /// (`TrackedList::next_slot()`).
    pub fn width(&self) -> i32 {
        self.width
    }

    /// The next free property index (`TrackedList::len()` after tracking this plan's values).
    ///
    /// A payload takes a property index and no data slot, so this is the count of entries, not
    /// [`Self::width`].
    pub fn next_property(&self) -> i32 {
        self.next_property
    }

    /// The first slot of the extra value `name`.
    pub fn extra(&self, name: &str) -> Option<ExtraSlot> {
        self.extras.iter().copied().find(|extra| extra.name == name)
    }

    /// The first slot of the chemical tank at `index`, in `getChemicalTanks()` order.
    pub fn chemical_tank(&self, index: usize) -> Option<i32> {
        self.chemical_tanks.get(index).copied()
    }

    /// The first slot of the fluid tank at `index`, in `getFluidTanks()` order.
    pub fn fluid_tank(&self, index: usize) -> Option<i32> {
        self.fluid_tanks.get(index).copied()
    }

    /// Tracks a value the machine's own class adds after the base list, and records where it went.
    ///
    /// The client's layout names the same value in its [`MenuShape::extras`] with the same width.
    pub fn track_extra<T: SyncValue>(
        &mut self,
        list: &mut TrackedList,
        name: &'static str,
        sync: Syncable<T>,
    ) -> ExtraSlot {
        self.record_extra(name, list.track(sync))
    }

    pub(crate) fn record_extra(&mut self, name: &'static str, tracked: Tracked) -> ExtraSlot {
        let slot = ExtraSlot {
            name,
            slot: tracked.slot.unwrap_or(self.width),
            width: tracked.width,
        };
        debug_assert_eq!(
            slot.slot, self.width,
            "a value appended after the base list takes the next free slot"
        );
        debug_assert_eq!(
            tracked.property, self.next_property,
            "a value appended after the base list takes the next property index"
        );
        self.width = slot.slot + slot.width as i32;
        self.next_property = tracked.property + 1;
        self.extras.push(slot);
        slot
    }

    /// Tracks a payload value the machine's own class adds after the base list, and records where
    /// it went (W39's channel: an item stack, a resource type, a filter list).
    ///
    /// The client's layout names the same value in its [`MenuShape::payloads`]. A payload takes a
    /// property index and no data slot, so the plan's slot counter does not move.
    pub fn track_payload_extra(
        &mut self,
        list: &mut TrackedList,
        name: &'static str,
        sync: impl PayloadSyncable + 'static,
    ) -> PayloadSlot {
        self.record_payload(name, list.track_payload(sync))
    }

    pub(crate) fn record_payload(&mut self, name: &'static str, tracked: Tracked) -> PayloadSlot {
        let slot = PayloadSlot {
            name: Some(name),
            property: tracked.property,
        };
        debug_assert_eq!(
            slot.property, self.next_property,
            "a payload appended after the base list takes the next property index"
        );
        self.next_property = slot.property + 1;
        self.payloads.push(slot);
        slot
    }
}

/// The base tile's values, as the machine reads them (`TileEntityMekanism`'s own getters).
///
/// A present piece is a tracked piece: Java tracks the redstone values for a machine that supports
/// redstone, one amount per tank it has, the heat pair for one that handles heat, and so on. The
/// plan is built from which pieces are here ([`Self::shape`]).
#[derive(Clone, Default)]
pub struct BaseValues {
    /// `getBlockType`'s support flags, which decide whether redstone is tracked.
    pub facts: TileFacts,
    /// The tile components' own values, which their `TileComponent::track` registers before this
    /// list (`TileEntityMekanism.addContainerTrackers`): each a name and its width. A caller that
    /// sets one tracks it first (see [`MenuPlan::track_base`]).
    pub leading: Vec<(&'static str, usize)>,
    /// `getControlType`, `isPowered`, `wasPowered`, `getActive`.
    pub state: SharedState,
    /// One per chemical tank, in `getChemicalTanks()` order.
    pub chemical_tanks: Vec<AmountSource>,
    /// One per chemical tank's resource type, in the same order: the payload half of Java's
    /// `SyncableLargeResourceStack` (the amount is [`Self::chemical_tanks`]). A family that has not
    /// landed its tanks' types leaves this empty, and the tracker reports the type as `None`.
    pub chemical_types: Vec<ValueSource<Option<Identifier>>>,
    /// One per fluid tank, in `getFluidTanks()` order.
    pub fluid_tanks: Vec<AmountSource>,
    /// One per fluid tank's resource type, in the same order.
    pub fluid_types: Vec<ValueSource<Option<Identifier>>>,
    /// `getHeat` and `getHeatCapacity`.
    pub heat: Option<HeatValues>,
    /// The energy container, its per-tick rate and whether Java tracks the pair.
    pub energy: Option<EnergyValues>,
    /// Reads a complete i64 from the resident once per broadcast.
    pub last_energy_received: Option<ValueSource<Option<i64>>>,
    /// `errorTypes`/`trackedErrors`.
    pub errors: Option<Arc<crate::prefab::Errors>>,
    /// `hasXpContainment`.
    pub xp_containment: Option<ValueSource<bool>>,
    /// `getRecipeProgress` and `getTicksRequired`.
    pub progress: Option<ProgressValues>,
    /// Whether `getActive` travels
    /// (`TileEntityMekanism.java:932-936`'s `active_state`, tracked after the base list because
    /// the port has no client-side copy of the machine).
    pub active: bool,
}

/// A heat capacitor's two values (`TileEntityMekanism.java:947-953`).
#[derive(Clone)]
pub struct HeatValues {
    /// `getHeat`.
    pub heat: ValueSource<f64>,
    /// `getHeatCapacity`.
    pub capacity: ValueSource<f64>,
}

/// The energy container's values (`TileEntityMekanism.java:954-967`).
#[derive(Clone)]
pub struct EnergyValues {
    /// `amountAsLong` and `capacityAsLong`.
    pub container: Arc<dyn EnergyContainer>,
    /// `getEnergyPerTick`.
    pub per_tick: ValueSource<i32>,
    /// `supportsUpgrades() || adjustableRates()`: whether the capacity and the rate travel at all.
    pub adjustable: bool,
}

/// A progress machine's two values (`TileEntityProgressMachine.java:80-84`).
#[derive(Clone)]
pub struct ProgressValues {
    /// `getRecipeProgress`, the ticks the current operation has spent.
    pub operating_ticks: ValueSource<i32>,
    /// `getTicksRequired`, the ticks it takes.
    pub ticks_required: ValueSource<i32>,
}

impl BaseValues {
    /// The values a tile with `facts` and `state` tracks: the redstone set and `getActive`, and
    /// whatever the caller adds.
    pub fn new(facts: TileFacts, state: &SharedState) -> Self {
        Self {
            facts,
            state: state.clone_handle(),
            active: true,
            ..Self::default()
        }
    }

    /// With one amount per chemical tank, in `getChemicalTanks()` order.
    pub fn with_chemical_tanks(mut self, tanks: impl IntoIterator<Item = AmountSource>) -> Self {
        self.chemical_tanks = tanks.into_iter().collect();
        self
    }

    /// With one resource type per chemical tank, in `getChemicalTanks()` order
    /// (the payload half of a `SyncableLargeResourceStack`).
    pub fn with_chemical_tank_types(
        mut self,
        types: impl IntoIterator<Item = ValueSource<Option<Identifier>>>,
    ) -> Self {
        self.chemical_types = types.into_iter().collect();
        self
    }

    /// With one amount per fluid tank, in `getFluidTanks()` order.
    pub fn with_fluid_tanks(mut self, tanks: impl IntoIterator<Item = AmountSource>) -> Self {
        self.fluid_tanks = tanks.into_iter().collect();
        self
    }

    /// With one resource type per fluid tank, in `getFluidTanks()` order.
    pub fn with_fluid_tank_types(
        mut self,
        types: impl IntoIterator<Item = ValueSource<Option<Identifier>>>,
    ) -> Self {
        self.fluid_types = types.into_iter().collect();
        self
    }

    /// With the heat capacitor's two values.
    pub fn with_heat(mut self, heat: ValueSource<f64>, capacity: ValueSource<f64>) -> Self {
        self.heat = Some(HeatValues { heat, capacity });
        self
    }

    /// With the energy container, its per-tick rate and whether Java tracks the pair with it.
    pub fn with_energy(
        mut self,
        container: Arc<dyn EnergyContainer>,
        per_tick: ValueSource<i32>,
        adjustable: bool,
    ) -> Self {
        self.energy = Some(EnergyValues {
            container,
            per_tick,
            adjustable,
        });
        self
    }

    /// With the machine's tracked errors (`TileEntityRecipeMachine.trackedErrors`).
    pub fn with_errors(mut self, errors: Arc<crate::prefab::Errors>) -> Self {
        self.errors = Some(errors);
        self
    }

    /// With `hasXpContainment`.
    pub fn with_xp_containment(mut self, source: ValueSource<bool>) -> Self {
        self.xp_containment = Some(source);
        self
    }

    /// With the progress machine's operating ticks and ticks required.
    pub fn with_progress(
        mut self,
        operating_ticks: ValueSource<i32>,
        ticks_required: ValueSource<i32>,
    ) -> Self {
        self.progress = Some(ProgressValues {
            operating_ticks,
            ticks_required,
        });
        self
    }

    /// What this machine tracks: the plan's shape, both halves of one layout.
    pub fn shape(&self) -> MenuShape {
        MenuShape {
            leading: self.leading.clone(),
            redstone: self.facts.supports_redstone,
            chemical_tanks: self.chemical_tanks.len(),
            fluid_tanks: self.fluid_tanks.len(),
            heat: self.heat.is_some(),
            last_energy_received: self.last_energy_received.is_some(),
            energy: self.energy.as_ref().map(|energy| energy.adjustable),
            errors: self.errors.as_ref().map_or(0, |errors| errors.len()),
            xp_containment: self.xp_containment.is_some(),
            progress: self.progress.is_some(),
            active: self.active,
            extras: Vec::new(),
            payloads: Vec::new(),
        }
    }

    /// Closes a value over the shared state it reads from.
    fn state_source<T: Send + 'static>(
        &self,
        read: impl Fn(&crate::state::TileState) -> T + Send + Sync + 'static,
    ) -> impl Fn() -> T + Send + Sync + 'static {
        let state = self.state.clone_handle();
        move || read(&state.lock())
    }
}

/// Tracks a machine's base values (`TileEntityMekanism.addContainerTrackers`) and says where each
/// one landed.
///
/// The plan is built from the same pieces that are tracked, so the server's slots and a client's
/// [`MenuPlan::of`] over [`BaseValues::shape`] are one layout.
pub fn track(list: &mut TrackedList, values: &BaseValues) -> MenuPlan {
    let plan = MenuPlan::of(&values.shape());
    plan.track_base(list, values);
    debug_assert_eq!(
        plan.next_property,
        list.len() as i32,
        "the plan's property indices are the tracked list's entries"
    );
    plan
}

impl MenuPlan {
    /// Tracks every base value this plan names, reading it from `values`, in Java's order.
    ///
    /// A plan whose [`MenuShape::leading`] is not empty expects the caller to have tracked those
    /// values first (a component's own `TileComponent::track`, which is what Java's
    /// `for (ITileComponent component : components)` runs before the base tile's list); this then
    /// registers the redstone set and `getActive` after them.
    pub fn track_base(&self, list: &mut TrackedList, values: &BaseValues) {
        debug_assert_eq!(
            self.shape(),
            values.shape(),
            "a plan tracks the values it was laid out for"
        );
        if let Some(slots) = self.redstone {
            let mode = values.state.clone_handle();
            list.track(SyncableEnum::create(
                RedstoneControl::Disabled,
                move || mode.lock().redstone.control_type(),
                |_| {},
            ));
            list.track(Syncable::create(
                values.state.lock().redstone.is_powered(true),
                values.state_source(|state| state.redstone.is_powered(true)),
                |_| {},
            ));
            list.track(Syncable::create(
                values.state.lock().redstone.was_powered(true),
                values.state_source(|state| state.redstone.was_powered(true)),
                |_| {},
            ));
            debug_assert_eq!(
                slots.mode as usize,
                self.leading.iter().map(|extra| extra.width).sum::<usize>(),
                "the plan's first redstone slot follows the components' values"
            );
        }
        for (index, source) in values.chemical_tanks.iter().enumerate() {
            let source = Arc::clone(source);
            list.track(Syncable::create(
                ResourceAmount(source()),
                move || ResourceAmount(source()),
                |_| {},
            ));
            let kind = values.chemical_types.get(index).cloned();
            list.track_payload(SyncablePayload::create(
                move || kind.as_ref().and_then(|source| source()),
                |_| {},
            ));
        }
        for (index, source) in values.fluid_tanks.iter().enumerate() {
            let source = Arc::clone(source);
            list.track(Syncable::create(
                ResourceAmount(source()),
                move || ResourceAmount(source()),
                |_| {},
            ));
            let kind = values.fluid_types.get(index).cloned();
            list.track_payload(SyncablePayload::create(
                move || kind.as_ref().and_then(|source| source()),
                |_| {},
            ));
        }
        if self.heat.is_some() {
            let heat = values.heat.as_ref().expect("the plan's heat values");
            let source = Arc::clone(&heat.heat);
            list.track(Syncable::create(
                DoubleBits(source()),
                move || DoubleBits(source()),
                |_| {},
            ));
            let source = Arc::clone(&heat.capacity);
            list.track(Syncable::create(
                DoubleBits(source()),
                move || DoubleBits(source()),
                |_| {},
            ));
        }
        // TileEntityMekanism.java:954–966 tracks the previous tick before the adjustable rates.
        if self.last_energy_received.is_some() {
            let source = Arc::clone(
                values
                    .last_energy_received
                    .as_ref()
                    .expect("planned energy tracker"),
            );
            list.track_sampled(move || source());
        }
        if let Some(slots) = self.energy {
            let energy = values.energy.as_ref().expect("the plan's energy values");
            if slots.capacity.is_some() {
                let container = Arc::clone(&energy.container);
                list.track(Syncable::create(
                    container.capacity_as_long(),
                    move || container.capacity_as_long(),
                    |_| {},
                ));
                let per_tick = Arc::clone(&energy.per_tick);
                list.track(Syncable::create(per_tick(), move || per_tick(), |_| {}));
            }
            let container = Arc::clone(&energy.container);
            list.track(Syncable::create(
                container.amount_as_long(),
                move || container.amount_as_long(),
                |_| {},
            ));
        }
        if let Some(slots) = self.errors {
            let errors = values.errors.as_ref().expect("the plan's tracked errors");
            for index in 0..slots.count {
                let errors = Arc::clone(errors);
                list.track(Syncable::create(
                    errors.tracked_at(index),
                    move || errors.tracked_at(index),
                    |_| {},
                ));
            }
        }
        if self.xp_containment.is_some() {
            let source = Arc::clone(
                values
                    .xp_containment
                    .as_ref()
                    .expect("the plan's xp containment"),
            );
            list.track(Syncable::create(source(), move || source(), |_| {}));
        }
        if self.progress.is_some() {
            let progress = values.progress.as_ref().expect("the plan's progress");
            let source = Arc::clone(&progress.operating_ticks);
            list.track(Syncable::create(source(), move || source(), |_| {}));
            let source = Arc::clone(&progress.ticks_required);
            list.track(Syncable::create(source(), move || source(), |_| {}));
        }
        if self.active.is_some() {
            list.track(Syncable::create(
                values.state.lock().active.current(),
                values.state_source(|state| state.active.current()),
                |_| {},
            ));
        }
    }
}

/// The state of a field in one menu opening. A delivered value stays visible across missed updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuField<T> {
    /// This menu's layout does not declare the field.
    Absent,
    /// The layout declares it, but no complete, decodable value has arrived.
    Unavailable,
    /// The most recent complete value, including zero or an explicitly empty payload.
    Value(T),
}

impl<T> MenuField<T> {
    fn into_value(self) -> Option<T> {
        match self {
            Self::Value(value) => Some(value),
            Self::Absent | Self::Unavailable => None,
        }
    }
}

// SyncBlockPos is the widest scalar in the menu layout.
const MAX_WORDS: usize = 4;

#[derive(Default)]
struct ReceivedFields {
    words: BTreeMap<(i32, usize), [i32; MAX_WORDS]>,
    payloads: BTreeMap<i32, Vec<u8>>,
}

/// The client's read of a machine's menu values, through the same plan the server tracked them.
///
/// A screen opens with [`MenuValues`]: every value it draws is one of the plan's slots, so the
/// client never needs the tile Java's screen reads (`tile.energyContainer()`,
/// `tile.getScaledProgress()`, `tile.getWarningCheck(…)`).
#[derive(Clone)]
pub struct MenuValues {
    plan: MenuPlan,
    slots: SlotSource,
    received: Arc<Mutex<ReceivedFields>>,
    /// The opening's payload bytes, by property index; `None` for a value read through
    /// [`MenuValues::new`] (slots only, as the tests and the pre-W39 call sites build it).
    payloads: Option<PayloadSource>,
}

impl std::fmt::Debug for MenuValues {
    /// The layout and not the closure: a `dyn Fn` has no identity to print, as
    /// `ScreenKind`'s builder does not (`meantime-screens`' own `Debug`).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MenuValues")
            .field("plan", &self.plan)
            .finish_non_exhaustive()
    }
}

impl MenuValues {
    /// The values of `plan`, read from the menu's live data slots.
    pub fn new(plan: MenuPlan, slots: SlotSource) -> Self {
        Self {
            plan,
            slots,
            received: Arc::default(),
            payloads: None,
        }
    }

    /// The values of `plan`, read from the menu's live data slots and its payload store.
    ///
    /// `payloads` is the opening's store (`menus::client::MenuPayloads`): a value too wide for a
    /// data slot is decoded from the bytes the plan's property index holds.
    pub fn with_payloads(plan: MenuPlan, slots: SlotSource, payloads: PayloadSource) -> Self {
        Self {
            plan,
            slots,
            received: Arc::default(),
            payloads: Some(payloads),
        }
    }

    /// The layout the values are read through.
    pub const fn plan(&self) -> &MenuPlan {
        &self.plan
    }

    /// One value the menu has in `slot`, as it stands now.
    pub fn slot(&self, slot: i32) -> Option<i32> {
        self.value(slot)
    }

    /// Reads a scalar at its planned slot, retaining the last complete value on a missed read.
    pub fn value<T: SyncValue>(&self, slot: i32) -> Option<T> {
        self.field(Some(slot)).into_value()
    }

    /// Reads a planned field without treating an absent field or a missing first delivery as zero.
    pub fn field<T: SyncValue>(&self, slot: Option<i32>) -> MenuField<T> {
        let Some(slot) = slot else {
            return MenuField::Absent;
        };
        let Ok(first) = usize::try_from(slot) else {
            return MenuField::Unavailable;
        };
        if T::WIDTH > MAX_WORDS {
            return MenuField::Unavailable;
        }
        let sample = || {
            let mut words = [0; MAX_WORDS];
            for (offset, word) in words.iter_mut().enumerate().take(T::WIDTH) {
                *word = (self.slots)(first + offset)?;
            }
            Some((T::decode(&words[..T::WIDTH])?, words))
        };
        let current = sample();
        let key = (slot, T::WIDTH);
        let mut received = self.received.lock().expect("menu fields poisoned");
        if let Some((value, words)) = current {
            received.words.insert(key, words);
            return MenuField::Value(value);
        }
        received
            .words
            .get(&key)
            .and_then(|words| T::decode(&words[..T::WIDTH]))
            .map_or(MenuField::Unavailable, MenuField::Value)
    }

    /// Reads a machine's named scalar using the width declared in this opening's layout.
    pub fn extra_field<T: SyncValue>(&self, name: &str) -> MenuField<T> {
        let Some(extra) = self.extra(name) else {
            return MenuField::Absent;
        };
        if extra.width != T::WIDTH {
            return MenuField::Unavailable;
        }
        self.field(Some(extra.slot))
    }

    /// `getControlType`, as the mode the server sent.
    pub fn redstone_mode(&self) -> Option<RedstoneControl> {
        let redstone = self.plan.redstone?;
        let ordinal: i32 = self.value(redstone.mode)?;
        RedstoneControl::from_ordinal(ordinal)
    }

    /// `isPowered`.
    pub fn powered(&self) -> bool {
        self.plan
            .redstone
            .and_then(|redstone| self.value(redstone.powered))
            .unwrap_or(false)
    }

    /// `wasPowered`.
    pub fn was_powered(&self) -> bool {
        self.plan
            .redstone
            .and_then(|redstone| self.value(redstone.was_powered))
            .unwrap_or(false)
    }

    /// How many chemical tanks the machine has, in `getChemicalTanks()` order.
    pub fn chemical_tanks(&self) -> usize {
        self.plan.chemical_tanks.len()
    }

    /// The amount in the chemical tank at `index` (`chemicalTank.getChemicalScale`'s numerator).
    pub fn chemical_amount(&self, index: usize) -> i64 {
        self.plan
            .chemical_tank(index)
            .and_then(|slot| self.value(slot))
            .map_or(0, |amount: ResourceAmount| amount.0)
    }

    /// How many fluid tanks the machine has, in `getFluidTanks()` order.
    pub fn fluid_tanks(&self) -> usize {
        self.plan.fluid_tanks.len()
    }

    /// The amount in the fluid tank at `index`.
    pub fn fluid_amount(&self, index: usize) -> i64 {
        self.plan
            .fluid_tank(index)
            .and_then(|slot| self.value(slot))
            .map_or(0, |amount: ResourceAmount| amount.0)
    }

    /// `heatCapacitor.getHeat`.
    pub fn heat(&self) -> f64 {
        self.plan
            .heat
            .and_then(|heat| self.value(heat.heat))
            .map_or(0.0, |heat: DoubleBits| heat.0)
    }

    /// `heatCapacitor.getHeatCapacity`.
    pub fn heat_capacity(&self) -> f64 {
        self.plan
            .heat
            .and_then(|heat| self.value(heat.capacity))
            .map_or(0.0, |heat: DoubleBits| heat.0)
    }

    /// The last completed tick’s received energy, including a real zero after an idle tick.
    pub fn last_energy_received(&self) -> MenuField<i64> {
        self.field(self.plan.last_energy_received)
    }

    /// `energyContainer().getTemperature` is a heat value; this is the stored energy.
    pub fn energy_amount(&self) -> i64 {
        self.plan
            .energy
            .and_then(|energy| self.value(energy.amount))
            .unwrap_or(0)
    }

    /// `energyContainer().getCapacityAsLong`; `0` for a machine that does not track it.
    pub fn energy_capacity(&self) -> i64 {
        self.plan
            .energy
            .and_then(|energy| energy.capacity)
            .and_then(|slot| self.value(slot))
            .unwrap_or(0)
    }

    /// `energyContainer().getEnergyPerTick`; `0` for a machine that does not track it.
    pub fn energy_per_tick(&self) -> i32 {
        self.plan
            .energy
            .and_then(|energy| energy.per_tick)
            .and_then(|slot| self.value(slot))
            .unwrap_or(0)
    }

    /// `trackedErrors`: one lamp per tracked error, in the machine's declaration order.
    pub fn errors(&self) -> Vec<bool> {
        let Some(errors) = self.plan.errors else {
            return Vec::new();
        };
        (0..errors.count).map(|index| self.warning(index)).collect()
    }

    /// `getWarningCheck` for the tracked error at `index`.
    pub fn warning(&self, index: usize) -> bool {
        let Some(errors) = self.plan.errors else {
            return false;
        };
        if index >= errors.count {
            return false;
        }
        self.value(errors.first + index as i32).unwrap_or(false)
    }

    /// `hasXpContainment`.
    pub fn xp_containment(&self) -> bool {
        self.plan
            .xp_containment
            .and_then(|slot| self.value(slot))
            .unwrap_or(false)
    }

    /// `getRecipeProgress`, the ticks the current operation has spent.
    pub fn operating_ticks(&self) -> i32 {
        self.plan
            .progress
            .and_then(|progress| self.value(progress.operating_ticks))
            .unwrap_or(0)
    }

    /// `getTicksRequired`, the ticks one operation takes.
    pub fn ticks_required(&self) -> i32 {
        self.plan
            .progress
            .and_then(|progress| self.value(progress.ticks_required))
            .unwrap_or(0)
    }

    /// `getScaledProgress`: the fraction the progress arrow fills to.
    pub fn scaled_progress(&self) -> f32 {
        crate::prefab::scaled_progress(self.operating_ticks(), self.ticks_required())
    }

    /// `getActive`.
    pub fn active(&self) -> bool {
        self.plan
            .active
            .and_then(|slot| self.value(slot))
            .unwrap_or(false)
    }

    /// Where the extra value `name` sits, if the machine tracks one.
    pub fn extra(&self, name: &str) -> Option<ExtraSlot> {
        self.plan.extra(name)
    }

    /// The bytes of the payload `name`, as the server last sent them.
    pub fn payload_bytes(&self, name: &str) -> Option<Vec<u8>> {
        let slot = self
            .plan
            .payloads
            .iter()
            .find(|slot| slot.name == Some(name))?;
        self.payload_at(slot.property)
    }

    /// The payload `name`, decoded as `T`: the type the call site names, which is what the tracked
    /// value's [`PayloadSyncable::payload`] wrote.
    pub fn payload<T: mod_api::wire::Wire>(&self, name: &str) -> Option<T> {
        self.payload_field(name).into_value()
    }

    /// An explicitly empty payload is a delivered value, even when its decoded type is optional.
    pub fn payload_field<T: mod_api::wire::Wire>(&self, name: &str) -> MenuField<T> {
        self.read_payload(
            self.plan
                .payloads
                .iter()
                .find(|slot| slot.name == Some(name)),
        )
    }

    fn read_payload<T: mod_api::wire::Wire>(&self, slot: Option<&PayloadSlot>) -> MenuField<T> {
        let Some(slot) = slot else {
            return MenuField::Absent;
        };
        let sample = self.payload_at(slot.property);
        let mut received = self.received.lock().expect("menu fields poisoned");
        if let Some(bytes) = sample {
            match mod_api::wire::Reader::decode::<T>(&bytes) {
                Ok(value) => {
                    received.payloads.insert(slot.property, bytes);
                    return MenuField::Value(value);
                }
                Err(error) => log::error!("Invalid menu payload {slot:?}: {error:?}"),
            }
        }
        match received
            .payloads
            .get(&slot.property)
            .map(|bytes| mod_api::wire::Reader::decode(bytes))
        {
            Some(Ok(value)) => MenuField::Value(value),
            Some(Err(error)) => {
                log::error!("Invalid retained menu payload {slot:?}: {error:?}");
                MenuField::Unavailable
            }
            None => MenuField::Unavailable,
        }
    }

    /// The resource type of the chemical tank at `index`.
    pub fn chemical_type(&self, index: usize) -> Option<Identifier> {
        self.read_payload(self.plan.chemical_types.get(index))
            .into_value()
            .flatten()
    }

    /// The resource type of the fluid tank at `index`.
    pub fn fluid_type(&self, index: usize) -> Option<Identifier> {
        self.read_payload(self.plan.fluid_types.get(index))
            .into_value()
            .flatten()
    }

    fn payload_at(&self, property: i32) -> Option<Vec<u8>> {
        (self.payloads.as_ref()?)(property)
    }

    /// The extra value `name` as an `int`.
    pub fn i32_at(&self, name: &str) -> i32 {
        self.extra_field(name).into_value().unwrap_or(0)
    }

    /// The extra value `name` as a `bool`.
    pub fn bool_at(&self, name: &str) -> bool {
        self.extra_field(name).into_value().unwrap_or(false)
    }

    /// The extra value `name` as a `long`.
    pub fn i64_at(&self, name: &str) -> i64 {
        self.extra_field(name).into_value().unwrap_or(0)
    }

    /// The extra value `name` as a `double`.
    pub fn f64_at(&self, name: &str) -> f64 {
        self.extra_field(name)
            .into_value()
            .map_or(0.0, |value: DoubleBits| value.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefab::{Errors, Machines};
    use mekanism_api::AutomationType;
    use mekanism_api::energy::EnergyTransferError;
    use mekanism_blocks::content::blocktype::types::block_type;
    use mod_api::{ServerHost, TransactionContext};
    use std::sync::atomic::{AtomicI64, Ordering};

    /// A machine's energy buffer, for a plan that reads one.
    struct Battery {
        stored: AtomicI64,
        capacity: i64,
    }

    impl Battery {
        fn new(stored: i64, capacity: i64) -> Self {
            Self {
                stored: AtomicI64::new(stored),
                capacity,
            }
        }
    }

    impl EnergyContainer for Battery {
        fn amount_as_long(&self) -> i64 {
            self.stored.load(Ordering::Relaxed)
        }

        fn capacity_as_long(&self) -> i64 {
            self.capacity
        }

        fn set_energy(
            &self,
            energy: i64,
            _tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
        ) -> Result<(), EnergyTransferError> {
            self.stored.store(energy, Ordering::Relaxed);
            Ok(())
        }

        fn insert_energy(
            &self,
            _amount: i32,
            _host: &mut dyn ServerHost,
            _tx: &TransactionContext,
            _automation_type: AutomationType,
        ) -> Result<i32, EnergyTransferError> {
            Err(EnergyTransferError::InvalidTransaction)
        }

        fn extract_energy(
            &self,
            _amount: i32,
            _host: &mut dyn ServerHost,
            _tx: &TransactionContext,
            _automation_type: AutomationType,
        ) -> Result<i32, EnergyTransferError> {
            Err(EnergyTransferError::InvalidTransaction)
        }
    }

    fn facts(id: &str) -> TileFacts {
        TileFacts::of(block_type(id).expect("a declared machine"), true)
    }

    /// The values of an enrichment chamber: redstone, energy with the upgrade pair, four tracked
    /// errors, the xp containment flag and the progress pair.
    fn enrichment_chamber(battery: Arc<Battery>) -> BaseValues {
        let state = SharedState::empty();
        state.lock().active.request(true, true, true, 0);
        let ticks_required = state.clone_handle();
        let energy: Arc<dyn EnergyContainer> = battery;
        BaseValues::new(facts("mekanism:enrichment_chamber"), &state)
            .with_energy(energy, Arc::new(|| 400), true)
            .with_errors(Arc::new(Errors::new(Machines::ELECTRIC_ERRORS)))
            .with_xp_containment(Arc::new(|| false))
            .with_progress(
                Arc::new(move || ticks_required.lock().progress),
                Arc::new(|| 200),
            )
    }

    /// Every slot a plan hands out, in the order Java tracks them, for three shapes: a machine
    /// with no tank, one with a chemical tank, and one with a heat capacitor as well.
    ///
    /// The widths are `crates/mekanism-menus/PORTING.md`'s (an `int` and a `bool` one slot, a
    /// `long` and a `double` two, a resource stack's amount two), and the counts are the enrichment
    /// chamber's (`docs/gaps/port-w22.md:24-31`): `TileEntityMekanism.addContainerTrackers`' walk
    /// over a machine that supports upgrades.
    #[test]
    fn the_plan_lays_out_java_s_values_by_width() {
        // The enrichment chamber: `TileEntityElectricMachine` with the seven values Java sums to
        // 15 properties, whose `long`s spell out as 18 data slots — less the security mode (no
        // `TileComponentSecurity` yet), less `lastEnergyReceived` (no `LastEnergyTracker`), plus
        // `getActive` (the port has no client-side copy of the machine).
        let plan = MenuPlan::of(&MenuShape {
            redstone: true,
            energy: Some(true),
            errors: 4,
            xp_containment: true,
            progress: true,
            active: true,
            ..MenuShape::default()
        });
        assert_eq!(
            plan.redstone,
            Some(RedstoneSlots {
                mode: 0,
                powered: 1,
                was_powered: 2
            })
        );
        // `getCapacityAsLong` is a `long`, `getEnergyPerTick` an `int`, `amountAsLong` a `long`.
        assert_eq!(
            plan.energy,
            Some(EnergySlots {
                capacity: Some(3),
                per_tick: Some(5),
                amount: 6
            })
        );
        assert_eq!(plan.errors, Some(ErrorSlots { first: 8, count: 4 }));
        assert_eq!(plan.xp_containment, Some(12));
        assert_eq!(
            plan.progress,
            Some(ProgressSlots {
                operating_ticks: 13,
                ticks_required: 14
            })
        );
        assert_eq!(plan.active, Some(15));
        assert_eq!(plan.width, 16);
        // `docs/gaps/port-w22.md`'s 18 slots for the same machine, before this round's three
        // differences: -1 the security mode, -2 `lastEnergyReceived`, +1 `getActive`.
        assert_eq!(18 - 1 - 2 + 1, plan.width);

        // One chemical tank after the redstone set: its amount is two slots
        // (`TileEntityMekanism.java:937-941`).
        let one_tank = MenuPlan::of(&MenuShape {
            redstone: true,
            chemical_tanks: 1,
            active: true,
            ..MenuShape::default()
        });
        assert_eq!(one_tank.chemical_tanks, vec![3]);
        assert_eq!(one_tank.active, Some(5));
        assert_eq!(one_tank.width, 6);

        // A heat capacitor: `getHeat` and `getHeatCapacity`, two slots each
        // (`TileEntityMekanism.java:947-953`), before the chemical tanks follow it in Java's order.
        let heat = MenuPlan::of(&MenuShape {
            redstone: true,
            chemical_tanks: 1,
            heat: true,
            energy: Some(true),
            active: true,
            ..MenuShape::default()
        });
        assert_eq!(heat.chemical_tanks, vec![3]);
        assert_eq!(
            heat.heat,
            Some(HeatSlots {
                heat: 5,
                capacity: 7
            })
        );
        assert_eq!(
            heat.energy,
            Some(EnergySlots {
                capacity: Some(9),
                per_tick: Some(11),
                amount: 12
            })
        );
        assert_eq!(heat.active, Some(14));
        assert_eq!(heat.width, 15);
        // A machine that does not support upgrades tracks only the amount
        // (`TileEntityMekanism.java:957-966`).
        let plain = MenuPlan::of(&MenuShape {
            energy: Some(false),
            active: true,
            ..MenuShape::default()
        });
        assert_eq!(
            plain.energy,
            Some(EnergySlots {
                capacity: None,
                per_tick: None,
                amount: 0
            })
        );
        assert_eq!(plain.width, 3);
    }

    /// A machine's values survive the trip: the server tracks them, `take_all` spells them out as
    /// data slots, and a client decodes the same numbers Java's screen reads.
    #[test]
    fn a_tracked_list_round_trips_through_the_client_decode() {
        let battery = Arc::new(Battery::new(5_000_000, 20_000_000));
        let values = enrichment_chamber(Arc::clone(&battery));
        values.state.lock().progress = 100;
        values
            .state
            .lock()
            .redstone
            .set_control_type_raw(RedstoneControl::Low);
        let mut list = TrackedList::new();
        let plan = track(&mut list, &values);
        // The plan the server tracked is the shape the client lays out for itself.
        assert_eq!(plan, MenuPlan::of(&values.shape()));

        let update = list.take_all();
        let mut slots = slot_vec(&plan, &update);
        // Java's reads: `getControlType` LOW (ordinal 2), the stored energy, the capacity, the
        // energy per tick, the ticks the operation has spent and the ticks it takes.
        let client = MenuValues::new(plan.clone(), slot_source(slots.clone()));
        assert_eq!(client.redstone_mode(), Some(RedstoneControl::Low));
        assert_eq!(client.energy_amount(), 5_000_000);
        assert_eq!(client.energy_capacity(), 20_000_000);
        assert_eq!(client.energy_per_tick(), 400);
        assert_eq!(client.operating_ticks(), 100);
        assert_eq!(client.ticks_required(), 200);
        // `getScaledProgress` is `operatingTicks / ticksRequired` (`TileEntityProgressMachine
        // .java:40-42`), the fraction the arrow fills to.
        assert_eq!(client.scaled_progress(), 0.5);
        assert_eq!(client.errors(), vec![false; 4]);
        assert!(!client.xp_containment());
        assert!(client.active(), "the machine is running");
        assert_eq!(client.chemical_tanks(), 0);

        // A change on the server reaches the client through one more broadcast, which carries only
        // the slots that moved: the client keeps the rest, as `AbstractContainerMenu.setData`
        // overwrites one slot at a time.
        values.state.lock().progress = 150;
        let update = list.take_dirty();
        assert_eq!(
            update.data,
            vec![DataSlotUpdate {
                slot: plan
                    .progress
                    .expect("the chamber's progress")
                    .operating_ticks,
                value: 150
            },],
            "only the operating ticks moved"
        );
        slots = apply(&slots, &update);
        let client = MenuValues::new(plan, slot_source(slots));
        assert_eq!(client.operating_ticks(), 150);
        assert_eq!(
            client.ticks_required(),
            200,
            "the slots that did not move are kept"
        );
        assert_eq!(client.scaled_progress(), 0.75);
    }

    /// A broadcast carries what moved and nothing else: the energy amount's two slots, and not the
    /// values beside them.
    #[test]
    fn a_broadcast_sends_only_what_moved() {
        let battery = Arc::new(Battery::new(1_000, 20_000_000));
        let values = enrichment_chamber(Arc::clone(&battery));
        let mut list = TrackedList::new();
        let plan = track(&mut list, &values);
        assert!(!list.take_all().is_empty());
        assert!(
            list.take_dirty().is_empty(),
            "nothing moved since the first send"
        );

        let energy = plan.energy.expect("the chamber's energy values");
        battery.stored.store(1_234, Ordering::Relaxed);
        assert_eq!(
            list.take_dirty().data,
            vec![
                DataSlotUpdate {
                    slot: energy.amount,
                    value: 0
                },
                DataSlotUpdate {
                    slot: energy.amount + 1,
                    value: 1_234
                },
            ]
        );
        assert!(list.take_dirty().is_empty());
    }

    /// A lamp is a tracked value: the error the machine recorded lights its own slot, and clearing
    /// puts it out.
    #[test]
    fn a_tracked_error_lights_its_own_lamp() {
        let battery = Arc::new(Battery::new(0, 1));
        let values = enrichment_chamber(battery);
        let errors = Arc::clone(values.errors.as_ref().expect("the chamber's errors"));
        let mut list = TrackedList::new();
        let plan = track(&mut list, &values);
        list.take_all();
        errors.record(&[RecipeError::NOT_ENOUGH_OUTPUT_SPACE]);
        let update = list.take_dirty();
        let first = plan.errors.expect("the chamber's lamps").first;
        // `Machines::ELECTRIC_ERRORS` order: energy, input, output space, input produces nothing.
        assert_eq!(
            update.data,
            vec![DataSlotUpdate {
                slot: first + 2,
                value: 1
            }]
        );
        let client = MenuValues::new(plan.clone(), slot_source(slot_vec(&plan, &update)));
        assert_eq!(client.errors(), vec![false, false, true, false]);
        errors.clear();
        let update = list.take_dirty();
        let slots = slot_vec(&plan, &update);
        let client = MenuValues::new(plan, slot_source(slots));
        assert_eq!(client.errors(), vec![false; 4]);
    }

    /// A machine's own value is appended after the base list, and the client finds it by the name
    /// both sides give it.
    #[test]
    fn an_extra_value_follows_the_base_list() {
        let battery = Arc::new(Battery::new(0, 1));
        let values = enrichment_chamber(battery);
        let mut list = TrackedList::new();
        let mut plan = track(&mut list, &values);
        let used = Arc::new(std::sync::atomic::AtomicI64::new(3_000));
        let read = Arc::clone(&used);
        let extra = plan.track_extra(
            &mut list,
            "used_energy",
            Syncable::create(0i64, move || read.load(Ordering::Relaxed), |_| {}),
        );
        assert_eq!(extra.slot, 16);
        assert_eq!(extra.width, 2, "a long takes two slots");
        assert_eq!(plan.width, 18);
        assert_eq!(plan.shape().extras, vec![("used_energy", 2)]);

        used.store(2_048, Ordering::Relaxed);
        let slots = slot_vec(&plan, &list.take_all());
        let client = MenuValues::new(plan, slot_source(slots));
        assert_eq!(client.i64_at("used_energy"), 2_048);
        assert_eq!(
            client.extra("used_energy").map(|extra| extra.width),
            Some(2)
        );
    }

    /// A payload takes a property index and no data slot: a machine with two chemical tanks lays
    /// out amount, type, amount, type — Java's one `SyncableLargeResourceStack` beside each tank
    /// (`TileEntityMekanism.java:937-946`), split into the amount's two slots and the type's payload.
    #[test]
    fn a_tanks_type_takes_a_property_index_beside_its_amount() {
        let plan = MenuPlan::of(&MenuShape {
            chemical_tanks: 2,
            active: true,
            ..MenuShape::default()
        });
        assert_eq!(plan.chemical_tanks, vec![0, 2], "two slots per amount");
        assert_eq!(
            plan.chemical_types
                .iter()
                .map(|slot| slot.property)
                .collect::<Vec<_>>(),
            vec![1, 3],
            "each tank's type follows its amount"
        );
        assert_eq!(plan.active, Some(4));
        assert_eq!(plan.width, 5, "the types take no slot");
        assert_eq!(
            plan.next_property(),
            5,
            "the types are entries of the tracked list"
        );
    }

    /// A tank's type travels as its payload and the amount stays in its slots: the server tracks
    /// both, `take_all` spells the types out as payloads, and the client decodes them back with the
    /// amounts unchanged.
    #[test]
    fn a_tanks_type_round_trips_through_its_payload() {
        let hydrogen = Identifier::parse("mekanism:hydrogen").expect("a key");
        let oxygen = Identifier::parse("mekanism:oxygen").expect("a key");
        let first: Arc<std::sync::Mutex<Option<Identifier>>> =
            Arc::new(std::sync::Mutex::new(Some(hydrogen.clone())));
        let second = Arc::new(std::sync::Mutex::new(Some(oxygen.clone())));
        let state = SharedState::empty();
        let mut values = BaseValues::new(TileFacts::PLAIN, &state)
            .with_chemical_tanks(vec![amount_source(400), amount_source(150)])
            .with_chemical_tank_types(vec![
                type_source(Arc::clone(&first)),
                type_source(Arc::clone(&second)),
            ]);
        values.active = false;
        let mut list = TrackedList::new();
        let plan = track(&mut list, &values);
        assert_eq!(
            plan.next_property(),
            list.len() as i32,
            "the plan's property indices are the tracked list's"
        );

        let update = list.take_all();
        assert_eq!(update.payloads.len(), 2, "one payload per tank's type");
        let client = MenuValues::with_payloads(
            plan.clone(),
            slot_source(slot_vec(&plan, &update)),
            payload_source(&update),
        );
        assert_eq!(client.chemical_type(0), Some(hydrogen.clone()));
        assert_eq!(client.chemical_type(1), Some(oxygen.clone()));
        assert_eq!(client.chemical_amount(0), 400);
        assert_eq!(client.chemical_amount(1), 150);
        // The plan's base list is the client's, so the amount's slot is Java's pair of slots.
        assert_eq!(client.chemical_tanks(), 2);

        // A type change dirties only that tank's payload: the amounts did not move.
        *first.lock().expect("the first tank") =
            Some(Identifier::parse("mekanism:deuterium").expect("a key"));
        let dirty = list.take_dirty();
        assert!(dirty.data.is_empty(), "the amounts did not move");
        assert_eq!(dirty.payloads.len(), 1);
        assert_eq!(dirty.payloads[0].0, plan.chemical_types[0].property);
        let slots = slot_vec(&plan, &update);
        let client = MenuValues::with_payloads(plan, slot_source(slots), payload_source(&dirty));
        assert_eq!(
            client.chemical_type(0),
            Some(Identifier::parse("mekanism:deuterium").expect("a key"))
        );
        assert_eq!(
            client.chemical_type(1),
            None,
            "the tank whose payload did not move has none in this update"
        );
    }

    /// The client's read of a payload is the type its call site names: the same bytes decode as the
    /// type the caller asks for, and a name the plan does not lay out has nothing.
    #[test]
    fn a_payload_decodes_as_the_type_the_caller_names() {
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&"mekanism:hydrogen".to_owned());
        let bytes = writer.into_bytes();
        let plan = MenuPlan::of(&MenuShape {
            payloads: vec!["filter"],
            ..MenuShape::default()
        });
        let stored: Vec<(i32, Vec<u8>)> = vec![(plan.payloads[0].property, bytes)];
        let source: PayloadSource = Arc::new(move |property| {
            stored
                .iter()
                .find(|(index, _)| *index == property)
                .map(|(_, bytes)| bytes.clone())
        });
        let client = MenuValues::with_payloads(plan, Arc::new(|_| None), source);
        assert_eq!(
            client.payload::<String>("filter"),
            Some("mekanism:hydrogen".to_owned())
        );
        assert_eq!(client.payload::<String>("other"), None);
        assert!(client.payload_bytes("filter").is_some());
    }

    /// A plan laid out from a shape and a plan built by tracking are one layout: the shape names
    /// every value the server tracked, and no slot is written down twice.
    #[test]
    fn a_plan_and_its_shape_are_one_layout() {
        let battery = Arc::new(Battery::new(0, 1));
        let values = enrichment_chamber(battery);
        let mut list = TrackedList::new();
        let plan = track(&mut list, &values);
        assert_eq!(values.shape().redstone, plan.shape().redstone);
        assert_eq!(values.shape().energy, plan.shape().energy);
        assert_eq!(values.shape().errors, plan.shape().errors);
        assert_eq!(values.shape().progress, plan.shape().progress);
        assert_eq!(MenuPlan::of(&values.shape()), plan);
        // The list the server tracked is exactly the plan's width.
        assert_eq!(list.next_slot(), plan.width);
    }

    /// A tile with nothing tracked says so: a machine whose block supports no redstone and whose
    /// crate adds nothing has no list, and the part writes nothing for it.
    #[test]
    fn a_machine_that_tracks_nothing_has_no_list() {
        let state = SharedState::empty();
        let mut values = BaseValues::new(TileFacts::PLAIN, &state);
        values.active = false;
        let mut list = TrackedList::new();
        let plan = track(&mut list, &values);
        assert!(list.is_empty());
        assert_eq!(list.next_slot(), 0);
        assert_eq!(plan.width, 0);
    }

    /// The redstone rule: the state's mode travels as its ordinal, in `RedstoneControl`'s
    /// declaration order, and an ordinal above the four modes is `DISABLED` on the client
    /// (`ByIdMap.continuous`'s `OutOfBoundsStrategy.ZERO`).
    #[test]
    fn a_redstone_mode_travels_as_its_ordinal() {
        for (expected, mode) in RedstoneControl::ALL.into_iter().enumerate() {
            assert_eq!(
                SyncOrdinal::ordinal(mode),
                expected as i32,
                "`{mode:?}` is Java's property `{expected}`"
            );
            assert_eq!(
                RedstoneControl::from_ordinal(expected as i32),
                Some(mode),
                "{mode:?}"
            );
        }
        assert_eq!(
            RedstoneControl::from_ordinal(4),
            Some(RedstoneControl::Disabled)
        );
        assert_eq!(
            RedstoneControl::from_ordinal(-1),
            Some(RedstoneControl::Disabled)
        );
    }

    /// The slots a broadcast spells out, in a vector the client reads (its `MenuData`).
    fn slot_vec(plan: &MenuPlan, update: &SyncUpdate) -> Vec<i32> {
        apply(&vec![0; plan.width as usize], update)
    }

    /// A tank's amount as the machine reads it.
    fn amount_source(amount: i64) -> AmountSource {
        Arc::new(move || amount)
    }

    /// A tank's type as the machine reads it, from a cell a test can change.
    fn type_source(
        cell: Arc<std::sync::Mutex<Option<Identifier>>>,
    ) -> ValueSource<Option<Identifier>> {
        Arc::new(move || {
            cell.lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .clone()
        })
    }

    /// The payloads one broadcast carried, as the opening's store
    /// (`menus::client::MenuPayloads::get`).
    fn payload_source(update: &SyncUpdate) -> PayloadSource {
        let values: Vec<(i32, Vec<u8>)> = update.payloads.clone();
        Arc::new(move |property| {
            values
                .iter()
                .find(|(index, _)| *index == property)
                .map(|(_, bytes)| bytes.clone())
        })
    }

    /// One broadcast applied to the client's slots, which keeps what it had and overwrites only
    /// the slots the broadcast carried (`AbstractContainerMenu.setData`).
    fn apply(slots: &[i32], update: &SyncUpdate) -> Vec<i32> {
        let mut slots = slots.to_vec();
        for value in &update.data {
            slots[value.slot as usize] = value.value;
        }
        slots
    }

    fn slot_source(slots: Vec<i32>) -> SlotSource {
        Arc::new(move |slot: usize| slots.get(slot).copied())
    }

    use mekanism_recipes::cache::RecipeError;
}
