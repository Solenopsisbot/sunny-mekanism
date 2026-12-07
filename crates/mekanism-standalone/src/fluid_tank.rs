// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fluid tank (`TileEntityFluidTank`): a tiered fluid buffer with a fill slot, an output slot,
//! an edit mode that decides which way the slot works, a valve animation and a lighting delay.
//!
//! The tank is package B2's [`FluidTankFluidTank`] over [`FluidTankTile`], which this module
//! implements. What is left of Java's class is the bookkeeping around it:
//!
//! - **the valve** (a `SnapshotJournal` in Java): when fluid enters through the top face, the
//!   tank shows that fluid on its valve for twenty ticks (`TICKS_PER_SECOND`), so the model can
//!   draw it; the first tick after a change is what asks for a client packet.
//! - **the lighting delay**: when the tank becomes empty or stops being empty, the block's light
//!   level may change (some fluids glow), so the tank waits one tick to re-check when it filled
//!   and `blockDeactivationDelay` ticks when it emptied.
//! - **the edit mode** (`IFluidContainerManager`), default `BOTH`, saved under
//!   `SerializationConstants.EDIT_MODE` (`"edit_mode"`).
//! - **the downward push**: while active, the tank gives the tank below it at most its transfer
//!   rate a tick, and no more than that tank can take.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use mekanism_api::fluid::FluidResource;
use mekanism_api::resource::ResourceContainer;
use mekanism_containers::fluid::{FluidTankFluidTank, FluidTankTile};
use mekanism_tile::interfaces::ContainerEditMode;
use mekanism_util::mekanism::get_scale_of_resource;
use mod_api::{Compound, Host, JavaString, ServerHost, Tag};

use crate::tier::StorageTier;

/// Ticks a shown valve fluid stays on the tank (`SharedConstants.TICKS_PER_SECOND`).
pub const TICKS_PER_SECOND: i32 = 20;

/// The tank's valve journal (`ValveJournal`).
///
/// Java's is a `SnapshotJournal`, so a rolled-back transfer also rolls the valve back. The port's
/// transfers are the containers' own transactions (B2's tank rolls its contents back), and the
/// valve is a display: a transfer that is rolled back leaves a valve that shows fluid for twenty
/// ticks and then clears, which is what a player sees anyway.
#[derive(Debug, Default)]
pub struct ValveJournal {
    fluid: Option<FluidResource>,
    ticks: i32,
}

impl ValveJournal {
    /// Records that `resource` entered through the valve (`onTransfer`), showing it for twenty
    /// ticks.
    pub fn on_transfer(&mut self, resource: &FluidResource) {
        self.ticks = TICKS_PER_SECOND;
        self.fluid = Some(resource.clone());
    }

    /// One tick (`tick`): `true` on the tick the valve empties, which asks for a client packet.
    pub fn tick(&mut self) -> bool {
        if self.ticks > 0 {
            self.ticks -= 1;
            if self.ticks == 0 {
                self.fluid = None;
                return true;
            }
        }
        false
    }

    /// The fluid the valve shows (`getValveFluid`).
    pub fn fluid(&self) -> Option<&FluidResource> {
        self.fluid.as_ref()
    }

    /// Ticks left of the animation.
    pub const fn ticks(&self) -> i32 {
        self.ticks
    }

    /// `writeReducedUpdatedTag`: the valve fluid when there is one.
    pub fn write(&self, host: &dyn Host, tag: &mut Compound) {
        use mekanism_api::resource::ResourceTagCodec;
        if let Some(fluid) = &self.fluid
            && let Some(encoded) =
                mekanism_api::fluid::FluidResourceCodec.encode_resource(host, fluid)
        {
            tag.insert(
                JavaString::from(mekanism_api::serialization_constants::VALVE),
                encoded,
            );
        }
    }
}

/// The tank's own tick state (`TileEntityFluidTank`'s fields).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FluidTankState {
    /// The container edit mode (`editMode`), `BOTH` by default.
    pub edit_mode: ContainerEditMode,
    /// Ticks until the block's light level is re-checked (`lightUpdateDelay`).
    pub light_update_delay: i32,
    /// The light level the client last saw (`lastLightLevel`).
    pub last_light_level: i32,
    /// The last scale sent to the client (`prevScale`).
    pub prev_scale: f32,
    /// A client packet is owed (`needsPacket`).
    pub needs_packet: bool,
}

impl FluidTankState {
    /// A fresh tank: `BOTH`, no pending light check, no packet owed (`TileEntityFluidTank`'s field
    /// initialisers).
    pub fn new() -> Self {
        Self::default()
    }

    /// `nextMode` / `previousMode` and `editModeChanged`: the mode and the save it asks for.
    pub fn set_edit_mode(&mut self, mode: ContainerEditMode) -> bool {
        if self.edit_mode == mode {
            return false;
        }
        self.edit_mode = mode;
        // `editModeChanged` resets the input slot's last transfer direction; that is the slot's
        // (`FluidInventorySlot::reset_last_transfer_direction`), which the part calls.
        true
    }

    /// One tick of the light re-check (`checkLight`).
    ///
    /// `light_emission` is the block's current light level. Answers `Some(level)` when the light
    /// engine has to be told the level changed.
    pub fn tick_light(&mut self, light_emission: impl FnOnce() -> i32) -> Option<i32> {
        if self.light_update_delay > 0 {
            self.light_update_delay -= 1;
            if self.light_update_delay == 0 {
                let level = light_emission();
                if level != self.last_light_level {
                    self.last_light_level = level;
                    return Some(level);
                }
            }
        }
        None
    }

    /// `onUpdateServer`'s scale half: send a packet when the fill changed, and arm the light
    /// re-check when the tank became or stopped being empty.
    ///
    /// `block_deactivation_delay` is `general.blockDeactivationDelay` (60 by default).
    pub fn update_scale(&mut self, scale: f32, block_deactivation_delay: i32) -> bool {
        if !mekanism_util::mekanism::scale_changed(scale, self.prev_scale) {
            return false;
        }
        if self.prev_scale == 0.0 || scale == 0.0 {
            // If it was empty and no longer is, or wasn't empty and now is, the block's light level
            // may have changed with the fluid.
            if self.light_update_delay == 0 {
                self.light_update_delay = if self.prev_scale == 0.0 {
                    1
                } else {
                    block_deactivation_delay
                };
            }
        }
        self.prev_scale = scale;
        true
    }

    /// `handleUpdateTag`'s scale half on the client: the same light arming, from the tag.
    pub fn accept_scale(&mut self, scale: f32, block_deactivation_delay: i32) {
        if self.light_update_delay == 0
            && mekanism_util::mekanism::scale_changed(self.prev_scale, scale)
            && (self.prev_scale == 0.0 || scale == 0.0)
        {
            self.light_update_delay = if self.prev_scale == 0.0 {
                1
            } else {
                block_deactivation_delay
            };
        }
        self.prev_scale = scale;
    }

    /// The tank's saved state (`writeSustainedData` and `saveAdditional`).
    pub fn write(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::EDIT_MODE),
            Tag::String(JavaString::from(self.edit_mode.serialized_name())),
        );
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::DELAY),
            Tag::Int(self.light_update_delay),
        );
    }

    /// Loads the tank's saved state, with Java's defaults for what is missing.
    pub fn read(&mut self, tag: &Compound) {
        self.edit_mode = match tag.get(&JavaString::from(
            mekanism_api::serialization_constants::EDIT_MODE,
        )) {
            Some(Tag::String(name)) => {
                ContainerEditMode::by_name(&name.to_string_lossy()).unwrap_or_default()
            }
            _ => ContainerEditMode::Both,
        };
        self.light_update_delay = match tag.get(&JavaString::from(
            mekanism_api::serialization_constants::DELAY,
        )) {
            Some(Tag::Int(delay)) => *delay,
            _ => 0,
        };
    }
}

/// How much the active tank gives the tank below it (`onUpdateServer`'s emit half).
///
/// `None` for `below_needed` (nothing below) means the tier's transfer rate; a tank below caps it
/// at what that tank can still take, so the fluid cannot bounce back up the stack.
pub fn to_emit(transfer_rate: i32, below_needed: Option<i32>) -> i32 {
    match below_needed {
        Some(needed) => needed.min(transfer_rate),
        None => transfer_rate,
    }
}

/// The lookup a tank uses for the tank above it (`WorldUtils.getTileEntity` on `pos.above()`).
pub type TankAboveLookup =
    dyn Fn(&mut dyn ServerHost) -> Option<Arc<dyn mekanism_api::fluid::FluidTank>> + Send + Sync;

/// The tank's tile contract for package B2's tank (`FluidTankTile`).
pub struct FluidTankTileState {
    tier: StorageTier,
    game_time: Arc<AtomicI64>,
    above: Box<TankAboveLookup>,
}

impl FluidTankTileState {
    /// A tank of `tier`; `above` answers the tank directly above it (`pos.above()`).
    pub fn new(
        tier: StorageTier,
        game_time: Arc<AtomicI64>,
        above: impl Fn(&mut dyn ServerHost) -> Option<Arc<dyn mekanism_api::fluid::FluidTank>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            tier,
            game_time,
            above: Box::new(above),
        }
    }

    /// The tank's tier.
    pub const fn storage_tier(&self) -> &StorageTier {
        &self.tier
    }

    /// Creates the tank's fluid container (`FluidTankFluidTank.create`).
    pub fn fluid_tank(self: &Arc<Self>) -> FluidTankFluidTank {
        let tile: Arc<dyn FluidTankTile> = self.clone();
        FluidTankFluidTank::create(tile, None)
    }
}

impl FluidTankTile for FluidTankTileState {
    fn capacity(&self) -> i64 {
        self.tier.capacity()
    }

    fn transfer_rate(&self) -> i32 {
        self.tier.transfer_rate()
    }

    fn is_creative(&self) -> bool {
        self.tier.is_creative()
    }

    fn game_time(&self) -> i64 {
        self.game_time.load(Ordering::Relaxed)
    }

    fn tank_above(
        &self,
        host: &mut dyn ServerHost,
    ) -> Option<Arc<dyn mekanism_api::fluid::FluidTank>> {
        (self.above)(host)
    }
}

/// The tank's comparator signal (`TileEntityFluidTank.getRedstoneLevel`,
/// `TileEntityFluidTank.java:224-226`): `ContainerType.FLUID.getRedstoneSignalFromContainer`, the
/// fluid's share of the tank's capacity in the vanilla 0..=15 scale.
pub fn redstone_level(host: &dyn Host, tank: &dyn ResourceContainer<FluidResource>) -> i32 {
    mekanism_components::FluidContainerType::redstone_signal_from_container(host, tank)
}

/// The tank's `mekanism:fluids` component (`ContainerType.FLUID`'s attachment,
/// `{containers: [{type, amount}]}`): what a broken tank's item carries through the loot table's
/// `copy_components` and what placing that item merges back into the block entity's `components`
/// (`sunrise-sim`'s `block_entity_item::{collected_components, place}`).
///
/// `None` for an empty tank, as Java's `shouldAddAttachment` adds nothing then. The id is read
/// from the process-wide fluid table (`CodecContext`), because the save hook is a level view.
pub fn component(tank: &dyn ResourceContainer<FluidResource>) -> Option<Tag> {
    let stack = tank.as_stack();
    let resource = stack.resource()?;
    let ctx = mod_api::CodecContext::empty();
    let id = match resource.fluid() {
        mod_api::FluidIdentity::Resolved(key) => ctx.fluid_key_id(*key),
        mod_api::FluidIdentity::Unresolved(unresolved) => Some(unresolved.id().as_str()),
        _ => None,
    }?;
    let mut encoded = Compound::new();
    encoded.insert(
        JavaString::from(mekanism_api::serialization_constants::ID),
        Tag::String(JavaString::from(id)),
    );
    if let Some(components) = resource.to_stack(1).components
        && !components.as_nbt().is_empty()
    {
        encoded.insert(
            JavaString::from(mekanism_api::serialization_constants::COMPONENTS),
            Tag::Compound(components.as_nbt().clone()),
        );
    }
    Some(Tag::compound([(
        mekanism_api::serialization_constants::CONTAINERS,
        Tag::List(vec![Tag::compound([
            (
                mekanism_api::serialization_constants::TYPE,
                Tag::Compound(encoded),
            ),
            (
                mekanism_api::serialization_constants::AMOUNT,
                Tag::Long(stack.amount()),
            ),
        ])]),
    )]))
}

/// The `mekanism:fluids` component back into the tank (`ContainerType.FLUID`'s attachment).
pub fn read_component(tank: &dyn ResourceContainer<FluidResource>, tag: &Tag) {
    let Tag::Compound(map) = tag else {
        return;
    };
    let Some(Tag::List(slots)) = map.get(&JavaString::from(
        mekanism_api::serialization_constants::CONTAINERS,
    )) else {
        return;
    };
    let Some(Tag::Compound(slot)) = slots.first() else {
        return;
    };
    let amount = match slot.get(&JavaString::from(
        mekanism_api::serialization_constants::AMOUNT,
    )) {
        Some(Tag::Long(v)) => *v,
        Some(Tag::Int(v)) => i64::from(*v),
        Some(Tag::Short(v)) => i64::from(*v),
        Some(Tag::Byte(v)) => i64::from(*v),
        _ => return,
    };
    let Some(Tag::Compound(encoded)) = slot.get(&JavaString::from(
        mekanism_api::serialization_constants::TYPE,
    )) else {
        return;
    };
    let id = match encoded.get(&JavaString::from(mekanism_api::serialization_constants::ID)) {
        Some(Tag::String(id)) => id.to_string_lossy(),
        _ => return,
    };
    let Some(fluid) = mod_api::FluidIdentity::of_name(&id) else {
        return;
    };
    let components = match encoded.get(&JavaString::from(
        mekanism_api::serialization_constants::COMPONENTS,
    )) {
        Some(Tag::Compound(patch)) if !patch.is_empty() => {
            Some(Box::new(mod_api::Components::from(patch.clone())))
        }
        _ => None,
    };
    let stack = mod_api::FluidStack {
        fluid,
        amount: 1,
        components,
    };
    let resource = FluidResource::of(&stack);
    if let Err(error) = tank.set_contents_parts(Some(resource), amount, None) {
        log::error!("mekanism: fluid tank contents refused: {error}");
    }
}

/// The tank's visual scale (`MekanismUtils.getScale` over the fluid tank).
pub fn fluid_scale(
    prev_scale: f32,
    host: &dyn Host,
    tank: &dyn ResourceContainer<FluidResource>,
) -> f32 {
    get_scale_of_resource(prev_scale, host, tank)
}

/// A mutex-guarded valve journal, as a part holds one.
pub type SharedValve = Arc<Mutex<ValveJournal>>;

/// A shared valve journal.
pub fn shared_valve() -> SharedValve {
    Arc::new(Mutex::new(ValveJournal::default()))
}

impl ValveJournal {
    /// Locks `valve`, ignoring a poison (a valve is display state, never a rule).
    pub fn lock(valve: &SharedValve) -> MutexGuard<'_, Self> {
        valve.lock().unwrap_or_else(|poison| poison.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::tier::BaseTier;
    use mekanism_config::tier::BUCKET_VOLUME;

    fn fluid(id: &str) -> FluidResource {
        // A fluid resource is the fluid and its components, without a count.
        FluidResource::of(&mod_api::FluidStack {
            fluid: mod_api::FluidIdentity::of_name(id).expect("a named fluid"),
            amount: 1,
            components: None,
        })
    }

    #[test]
    fn the_valve_shows_a_fluid_for_twenty_ticks() {
        let mut valve = ValveJournal::default();
        assert!(!valve.tick());
        valve.on_transfer(&fluid("minecraft:water"));
        assert_eq!(valve.fluid(), Some(&fluid("minecraft:water")));
        for _ in 1..TICKS_PER_SECOND {
            assert!(!valve.tick(), "the valve is still lit");
        }
        // The twentieth tick clears it and asks for a packet.
        assert!(valve.tick());
        assert_eq!(valve.fluid(), None);
        assert!(!valve.tick());
    }

    #[test]
    fn the_edit_mode_saves_and_defaults_to_both() {
        let mut state = FluidTankState::new();
        assert_eq!(state.edit_mode, ContainerEditMode::Both);
        assert!(state.set_edit_mode(ContainerEditMode::Fill));
        assert!(!state.set_edit_mode(ContainerEditMode::Fill));
        let mut tag = Compound::new();
        state.light_update_delay = 7;
        state.write(&mut tag);
        let mut read = FluidTankState::new();
        read.read(&tag);
        assert_eq!(read.edit_mode, ContainerEditMode::Fill);
        assert_eq!(read.light_update_delay, 7);
        // A missing or unknown mode is BOTH, Java's `orElse(DEFAULT_EDIT_MODE)`.
        let mut missing = FluidTankState::new();
        missing.read(&Compound::new());
        assert_eq!(missing.edit_mode, ContainerEditMode::Both);
        let mut unknown = Compound::new();
        unknown.insert(
            JavaString::from(mekanism_api::serialization_constants::EDIT_MODE),
            Tag::String(JavaString::from("sideways")),
        );
        let mut fresh = FluidTankState::new();
        fresh.read(&unknown);
        assert_eq!(fresh.edit_mode, ContainerEditMode::Both);
    }

    #[test]
    fn becoming_empty_arms_the_long_light_delay() {
        // Filling: one tick, so the glow is on in the next client tick.
        let mut state = FluidTankState::new();
        assert!(state.update_scale(0.5, 60));
        assert_eq!(state.light_update_delay, 1);
        // Emptying waits the block deactivation delay (60).
        state.light_update_delay = 0;
        assert!(state.update_scale(0.0, 60));
        assert_eq!(state.light_update_delay, 60);
        // An unchanged scale changes nothing.
        assert!(!state.update_scale(0.0, 60));
        assert_eq!(state.light_update_delay, 60);
    }

    #[test]
    fn the_light_recheck_runs_once_the_delay_ends() {
        let mut state = FluidTankState::new();
        state.light_update_delay = 1;
        state.last_light_level = 15;
        assert_eq!(state.tick_light(|| 0), Some(0));
        assert_eq!(state.last_light_level, 0);
        // A delay that ends with the same level tells nobody.
        state.light_update_delay = 1;
        assert_eq!(state.tick_light(|| 0), None);
        // No delay, no check.
        assert_eq!(state.tick_light(|| 15), None);
    }

    #[test]
    fn the_client_scale_also_arms_the_light() {
        let mut state = FluidTankState::new();
        state.accept_scale(1.0, 60);
        assert_eq!(state.light_update_delay, 1, "filled from empty");
        state.light_update_delay = 0;
        state.accept_scale(0.0, 60);
        assert_eq!(state.light_update_delay, 60, "emptied");
    }

    #[test]
    fn the_comparator_reads_the_fluid_share_of_the_capacity() {
        // `TileEntityFluidTank.getRedstoneLevel` (`TileEntityFluidTank.java:224-226`):
        // `ContainerType.FLUID.getRedstoneSignalFromContainer` over the basic tank's 32 buckets.
        let state = Arc::new(FluidTankTileState::new(
            StorageTier::fluid_tank(BaseTier::Basic),
            Arc::new(AtomicI64::new(0)),
            |_| None,
        ));
        let tank = state.fluid_tank();
        let host = mod_api::testing::FakeHost::new();
        assert_eq!(redstone_level(&host, &tank), 0);
        for (amount, signal) in [(1_i64, 1), (16_000, 8), (32_000, 15)] {
            tank.set_contents_parts(Some(fluid("minecraft:water")), amount, None)
                .expect("the tank takes a stored amount");
            assert_eq!(
                redstone_level(&host, &tank),
                signal,
                "{amount} mB of 32,000"
            );
        }
    }

    #[test]
    fn the_contents_ride_in_the_fluids_component() {
        // `ContainerType.FLUID`'s attachment and the loot table's `copy_components`: the tank's
        // contents are a `mekanism:fluids` component, not a separate NBT list.
        let state = Arc::new(FluidTankTileState::new(
            StorageTier::fluid_tank(BaseTier::Basic),
            Arc::new(AtomicI64::new(0)),
            |_| None,
        ));
        let tank = state.fluid_tank();
        assert_eq!(component(&tank), None, "an empty tank adds no component");
        tank.set_contents_parts(Some(fluid("minecraft:water")), 7_000, None)
            .expect("the tank takes a stored amount");
        let encoded = component(&tank).expect("a filled tank adds the component");
        let fresh = state.fluid_tank();
        read_component(&fresh, &encoded);
        assert_eq!(fresh.resource(), Some(fluid("minecraft:water")));
        assert_eq!(fresh.amount_as_long(), 7_000);
    }

    #[test]
    fn the_push_is_capped_by_the_tank_below_and_the_tier() {
        let rate = 1_000;
        // No tank below: the tier's rate.
        assert_eq!(to_emit(rate, None), rate);
        // A tank that can take 400 caps it at 400; one that can take 4,000 does not raise it.
        assert_eq!(to_emit(rate, Some(400)), 400);
        assert_eq!(to_emit(rate, Some(4_000)), rate);
        assert_eq!(to_emit(rate, Some(0)), 0);
        // The basic tank's transfer rate is one bucket a tick.
        let tier = StorageTier::fluid_tank(BaseTier::Basic);
        assert_eq!(tier.transfer_rate(), BUCKET_VOLUME as i32);
        assert_eq!(tier.capacity(), 32 * BUCKET_VOLUME);
    }
}
