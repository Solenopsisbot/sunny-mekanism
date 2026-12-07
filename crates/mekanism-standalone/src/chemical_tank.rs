// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The chemical tank (`TileEntityChemicalTank`): a tiered chemical buffer with a fill slot, a
//! drain slot and a dump mode.
//!
//! The tank is package B2's [`ChemicalTankChemicalTank`] over [`ChemicalTankTile`], which this
//! module implements (capacity, internal transfer rate, creative and the level clock). What is
//! left of the Java class is the **dump mode**:
//!
//! - `IDLE` keeps everything,
//! - `DUMPING_EXCESS` empties the tank down to `dumpExcessKeepRatio` of its capacity, at most the
//!   tank's transfer rate a tick,
//! - `DUMPING` voids `capacity / 400` a tick (Java: `ChemicalUtils.dump(chemicalTank, dumping,
//!   tier.getCapacity() / 400, tier.getTransferRate())`).
//!
//! A creative tank never dumps (its contents are not a real buffer), and the mode is saved under
//! `SerializationConstants.DUMP_MODE` (`"dumping"`) with the enum's serialized name.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use mekanism_api::lang::MekanismLang;
use mekanism_api::resource::ResourceContainer;
use mekanism_containers::chemical::{ChemicalTankChemicalTank, ChemicalTankTile};
use mekanism_util::chemical::{DumpMode, dump};
use mod_api::{Compound, JavaString, ServerHost, Tag, TransactionContext};

use crate::tier::StorageTier;

/// The tank's dump mode (`TileEntityChemicalTank.GasMode`).
///
/// It is package A6's [`DumpMode`] (the port of the same enum, used by `ChemicalUtils.dump`); this
/// module adds the two things a Java enum carries that a Rust one does not: the serialized names
/// and the wrapping index walk.
pub type GasMode = DumpMode;

/// Every mode in ordinal order (`GasMode.VALUES`).
pub const GAS_MODES: [GasMode; 3] = [GasMode::Idle, GasMode::DumpingExcess, GasMode::Dumping];

/// The mode saved under `name` (`GasMode.getSerializedName`).
pub const fn serialized_name(mode: GasMode) -> &'static str {
    match mode {
        GasMode::Idle => "idle",
        GasMode::DumpingExcess => "dumping_excess",
        GasMode::Dumping => "dumping",
    }
}

/// The mode `name` names, if any (`StringRepresentable.fromEnum`).
pub fn by_name(name: &str) -> Option<GasMode> {
    GAS_MODES
        .into_iter()
        .find(|mode| serialized_name(*mode) == name)
}

/// The mode at `index`, with `ByIdMap.continuous`'s out-of-range fallback to ordinal 0
/// (`GasMode.BY_ID`).
pub fn by_id(index: i32) -> GasMode {
    usize::try_from(index)
        .ok()
        .and_then(|index| GAS_MODES.get(index).copied())
        .unwrap_or(GasMode::Idle)
}

/// The mode's ordinal (`GasMode.ordinal`).
pub const fn ordinal(mode: GasMode) -> usize {
    match mode {
        GasMode::Idle => 0,
        GasMode::DumpingExcess => 1,
        GasMode::Dumping => 2,
    }
}

/// The next mode, wrapping (`IIncrementalEnum#getNext`).
pub const fn next(mode: GasMode) -> GasMode {
    match mode {
        GasMode::Idle => GasMode::DumpingExcess,
        GasMode::DumpingExcess => GasMode::Dumping,
        GasMode::Dumping => GasMode::Idle,
    }
}

/// The previous mode, wrapping (`IIncrementalEnum#getPrevious`).
pub const fn previous(mode: GasMode) -> GasMode {
    match mode {
        GasMode::Idle => GasMode::Dumping,
        GasMode::DumpingExcess => GasMode::Idle,
        GasMode::Dumping => GasMode::DumpingExcess,
    }
}

/// The mode's translation key (`GasMode.getTextComponent`).
pub const fn translation_key(mode: GasMode) -> MekanismLang {
    match mode {
        GasMode::Idle => MekanismLang::Idle,
        GasMode::DumpingExcess => MekanismLang::DumpingExcess,
        GasMode::Dumping => MekanismLang::Dumping,
    }
}

/// How much a `DUMPING` tank voids per tick (`tier.getCapacity() / 400`).
pub fn dumping_amount(
    container: &dyn ResourceContainer<mekanism_api::chemical::ChemicalResource>,
    host: &dyn mod_api::Host,
) -> i64 {
    container.capacity_as_long(host, container.resource().as_ref()) / 400
}

/// Whether the tank dumps this tick (`dumping != IDLE && !tier.isCreative() && !chemicalTank.isEmpty()`).
pub fn should_dump(mode: GasMode, creative: bool, empty: bool) -> bool {
    mode != GasMode::Idle && !creative && !empty
}

/// Dumps this tick (`ChemicalUtils.dump`), answering how much left the tank.
///
/// `dumping_amount` is [`dumping_amount`] and `excess_rate` the tier's transfer rate.
pub fn dump_tick(
    host: &mut dyn ServerHost,
    tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    container: &dyn ResourceContainer<mekanism_api::chemical::ChemicalResource>,
    mode: GasMode,
    dumping_amount: i64,
    excess_rate: i64,
) -> i64 {
    dump(host, tx, container, mode, dumping_amount, excess_rate)
}

/// The tank's tile contract for package B2's tank (`ChemicalTankTile`).
pub struct ChemicalTankTileState {
    tier: StorageTier,
    game_time: Arc<AtomicI64>,
}

impl ChemicalTankTileState {
    /// A tank of `tier` reading `game_time`, which the part advances each tick.
    pub fn new(tier: StorageTier, game_time: Arc<AtomicI64>) -> Self {
        Self { tier, game_time }
    }

    /// The tank's tier (`getTier`).
    pub const fn storage_tier(&self) -> &StorageTier {
        &self.tier
    }

    /// Creates the tank's chemical container (`ChemicalTankChemicalTank.create`).
    pub fn chemical_tank(self: &Arc<Self>) -> ChemicalTankChemicalTank {
        let tile: Arc<dyn ChemicalTankTile> = self.clone();
        ChemicalTankChemicalTank::create(tile, None)
    }
}

impl ChemicalTankTile for ChemicalTankTileState {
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
}

/// The tank's `mekanism:chemicals` component (`ContainerType.CHEMICAL`'s attachment): what a
/// broken tank's item carries through the loot table's `copy_components` and what placing it merges
/// back (`sunrise-sim`'s `block_entity_item::place`). `None` for an empty tank.
pub fn component(
    tank: &dyn ResourceContainer<mekanism_api::chemical::ChemicalResource>,
) -> Option<Tag> {
    let stack = tank.as_stack();
    let resource = stack.resource()?;
    Some(Tag::compound([(
        mekanism_api::serialization_constants::CONTAINERS,
        Tag::List(vec![Tag::compound([
            (
                mekanism_api::serialization_constants::TYPE,
                Tag::String(JavaString::from(resource.id().as_str())),
            ),
            (
                mekanism_api::serialization_constants::AMOUNT,
                Tag::Long(stack.amount()),
            ),
        ])]),
    )]))
}

/// The `mekanism:chemicals` component back into the tank.
pub fn read_component(
    tank: &dyn ResourceContainer<mekanism_api::chemical::ChemicalResource>,
    tag: &Tag,
) {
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
    let Some(Tag::String(id)) = slot.get(&JavaString::from(
        mekanism_api::serialization_constants::TYPE,
    )) else {
        return;
    };
    let Some(resource) = mekanism_api::chemical::ChemicalResource::parse(&id.to_string_lossy())
    else {
        return;
    };
    if let Err(error) = tank.set_contents_parts(Some(resource), amount, None) {
        log::error!("mekanism: chemical tank contents refused: {error}");
    }
}

/// The tank's comparator signal (`TileEntityChemicalTank.getRedstoneLevel`,
/// `TileEntityChemicalTank.java:138-140`): `ContainerType.CHEMICAL.getRedstoneSignalFromContainer`,
/// the chemical's share of the tank's capacity in the vanilla 0..=15 scale.
pub fn redstone_level(
    host: &dyn mod_api::Host,
    tank: &dyn ResourceContainer<mekanism_api::chemical::ChemicalResource>,
) -> i32 {
    mekanism_components::ChemicalContainerType::redstone_signal_from_container(host, tank)
}

/// `writeSustainedData`: the dump mode under [`mekanism_api::serialization_constants::DUMP_MODE`].
pub fn write_dump_mode(tag: &mut Compound, mode: GasMode) {
    tag.insert(
        JavaString::from(mekanism_api::serialization_constants::DUMP_MODE),
        Tag::String(JavaString::from(serialized_name(mode))),
    );
}

/// `readSustainedData`: the saved dump mode, `IDLE` when it is missing or unknown.
pub fn read_dump_mode(tag: &Compound) -> GasMode {
    match tag.get(&JavaString::from(
        mekanism_api::serialization_constants::DUMP_MODE,
    )) {
        Some(Tag::String(name)) => by_name(&name.to_string_lossy()).unwrap_or(GasMode::Idle),
        _ => GasMode::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::tier::BaseTier;
    use mekanism_config::tier::BUCKET_VOLUME;
    use mekanism_util::chemical::compute_dumped_amount;

    #[test]
    fn gas_modes_keep_their_names_and_ordinals() {
        assert_eq!(
            GAS_MODES.map(serialized_name),
            ["idle", "dumping_excess", "dumping"]
        );
        for (index, mode) in GAS_MODES.into_iter().enumerate() {
            assert_eq!(ordinal(mode), index);
            assert_eq!(by_id(index as i32), mode);
            assert_eq!(by_name(serialized_name(mode)), Some(mode));
        }
        // `ByIdMap.continuous(…, OutOfBoundsStrategy.ZERO)` answers IDLE outside the range.
        assert_eq!(by_id(3), GasMode::Idle);
        assert_eq!(by_id(-1), GasMode::Idle);
        assert_eq!(by_name("dump"), None);
    }

    #[test]
    fn the_mode_walks_both_ways() {
        assert_eq!(next(GasMode::Idle), GasMode::DumpingExcess);
        assert_eq!(next(GasMode::Dumping), GasMode::Idle);
        assert_eq!(previous(GasMode::Idle), GasMode::Dumping);
        assert_eq!(previous(GasMode::DumpingExcess), GasMode::Idle);
    }

    #[test]
    fn the_modes_translation_keys_are_mekanisms() {
        assert_eq!(
            translation_key(GasMode::Idle).key(),
            "chemical_mode.mekanism.idle"
        );
        assert_eq!(
            translation_key(GasMode::DumpingExcess).key(),
            "chemical_mode.mekanism.dumping_excess"
        );
        assert_eq!(
            translation_key(GasMode::Dumping).key(),
            "chemical_mode.mekanism.dumping"
        );
    }

    #[test]
    fn a_basic_tank_dumps_a_four_hundredth_of_its_capacity() {
        // `tier.getCapacity() / 400` for the basic chemical tank: 64 buckets / 400 = 160 mB.
        let tier = StorageTier::chemical_tank(BaseTier::Basic);
        assert_eq!(tier.capacity(), 64 * BUCKET_VOLUME);
        assert_eq!(tier.capacity() / 400, 160);
        // The creative tank has the creative capacity and never dumps.
        assert!(should_dump(GasMode::Dumping, false, false));
        assert!(!should_dump(GasMode::Dumping, true, false));
        assert!(!should_dump(GasMode::Idle, false, false));
        assert!(!should_dump(GasMode::DumpingExcess, false, true));
    }

    #[test]
    fn dumping_excess_keeps_the_configured_share() {
        // 64,000 mB in a 64,000 mB tank with a 1,000 mB transfer rate: `DUMPING_EXCESS` aims for
        // 85% of capacity (54,400) but `ChemicalUtils.dumpExcess` caps one tick's dump at
        // `dumpExcessRate` — the tier's transfer rate, 1,000 mB — so the first tick leaves 63,000.
        let capacity = 64 * BUCKET_VOLUME;
        let rate = BUCKET_VOLUME;
        assert_eq!(
            compute_dumped_amount(GasMode::DumpingExcess, capacity, capacity, 160, rate, 0.85),
            Some(63_000)
        );
        // It converges on the next ticks, and once at the target it stops.
        assert_eq!(
            compute_dumped_amount(GasMode::DumpingExcess, 54_800, capacity, 160, rate, 0.85),
            Some(54_400)
        );
        assert_eq!(
            compute_dumped_amount(GasMode::DumpingExcess, 54_400, capacity, 160, rate, 0.85),
            None
        );
        assert_eq!(
            compute_dumped_amount(GasMode::Dumping, 1_000, capacity, 160, BUCKET_VOLUME, 0.85),
            Some(840)
        );
        // Idle and an empty tank dump nothing.
        assert_eq!(
            compute_dumped_amount(GasMode::Idle, 1_000, capacity, 160, BUCKET_VOLUME, 0.85),
            None
        );
        assert_eq!(
            compute_dumped_amount(GasMode::Dumping, 0, capacity, 160, BUCKET_VOLUME, 0.85),
            None
        );
        // The tank's own resource type only exists to name the container's contents.
    }

    #[test]
    fn the_comparator_reads_the_chemical_share_of_the_capacity() {
        // `TileEntityChemicalTank.getRedstoneLevel` (`TileEntityChemicalTank.java:138-140`):
        // `ContainerType.CHEMICAL.getRedstoneSignalFromContainer` over the basic tank's 64,000 mB.
        let state = Arc::new(ChemicalTankTileState::new(
            StorageTier::chemical_tank(BaseTier::Basic),
            Arc::new(AtomicI64::new(0)),
        ));
        let tank = state.chemical_tank();
        let hydrogen = mekanism_api::chemical::ChemicalResource::of(
            mod_api::Identifier::parse("mekanism:hydrogen").expect("a valid chemical id"),
        )
        .expect("hydrogen is a chemical");
        let host = mod_api::testing::FakeHost::new();
        assert_eq!(redstone_level(&host, &tank), 0);
        for (amount, signal) in [(1_i64, 1), (32_000, 8), (64_000, 15)] {
            tank.set_contents_parts(Some(hydrogen.clone()), amount, None)
                .expect("the tank takes a stored amount");
            assert_eq!(
                redstone_level(&host, &tank),
                signal,
                "{amount} mB of 64,000"
            );
        }
    }

    #[test]
    fn the_contents_ride_in_the_chemicals_component() {
        let state = Arc::new(ChemicalTankTileState::new(
            StorageTier::chemical_tank(BaseTier::Basic),
            Arc::new(AtomicI64::new(0)),
        ));
        let hydrogen = mekanism_api::chemical::ChemicalResource::of(
            mod_api::Identifier::parse("mekanism:hydrogen").expect("a valid chemical id"),
        )
        .expect("hydrogen is a chemical");
        let tank = state.chemical_tank();
        assert_eq!(component(&tank), None, "an empty tank adds no component");
        tank.set_contents_parts(Some(hydrogen.clone()), 9_000, None)
            .expect("the tank takes a stored amount");
        let encoded = component(&tank).expect("a filled tank adds the component");
        let fresh = state.chemical_tank();
        read_component(&fresh, &encoded);
        assert_eq!(fresh.resource(), Some(hydrogen));
        assert_eq!(fresh.amount_as_long(), 9_000);
    }

    #[test]
    fn the_dump_mode_saves_and_reads_back() {
        let mut tag = Compound::new();
        write_dump_mode(&mut tag, GasMode::DumpingExcess);
        assert_eq!(read_dump_mode(&tag), GasMode::DumpingExcess);
        // A missing or unknown mode is IDLE, as Java's `orElse(GasMode.IDLE)`.
        assert_eq!(read_dump_mode(&Compound::new()), GasMode::Idle);
        let mut unknown = Compound::new();
        unknown.insert(
            JavaString::from(mekanism_api::serialization_constants::DUMP_MODE),
            Tag::String(JavaString::from("dump_everything")),
        );
        assert_eq!(read_dump_mode(&unknown), GasMode::Idle);
    }
}
