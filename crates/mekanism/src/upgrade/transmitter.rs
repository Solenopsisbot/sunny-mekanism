// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Transmitter tier-upgrade payloads (`mekanism.common.upgrade.transmitter`).
//!
//! A transmitter's side modes are [`Mode`] (Java's `ConnectionType`), one per [`Direction`] in the
//! transmitter crate's own order, and a buffer is the port's shared handle: `Arc<dyn EnergyContainer>`
//! for a cable, `Arc<dyn ResourceContainer<R>>` for a pipe (`FluidResource`) or a tube
//! (`ChemicalResource`). An in-flight item is a [`TransporterStack`], which is a value in the port
//! (Java keeps one object per stack), so the logistics maps hold it directly.

use super::UpgradeData;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::text::EnumColor;
use mekanism_transmitters::kind::Mode;
use mekanism_transporter::stack::TransporterStack;
use mod_api::Direction;
use std::collections::HashMap;
use std::sync::Arc;

/// A transmitter's connection modes indexed by [`Direction`]'s ordinal (`Direction.ordinal`:
/// `DOWN`, `UP`, `NORTH`, `SOUTH`, `WEST`, `EAST`), as Java's `ConnectionType[] ConnectionType.SIDES`
/// is.
pub fn side_index(direction: Direction) -> usize {
    match direction {
        Direction::Down => 0,
        Direction::Up => 1,
        Direction::North => 2,
        Direction::South => 3,
        Direction::West => 4,
        Direction::East => 5,
    }
}

/// Base transmitter upgrade payload (`mekanism.common.upgrade.transmitter.TransmitterUpgradeData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransmitterUpgradeData {
    pub redstone_reactive: bool,
    pub connection_types: [Mode; 6],
}

impl TransmitterUpgradeData {
    pub fn new(redstone_reactive: bool, connection_types: [Mode; 6]) -> Self {
        Self {
            redstone_reactive,
            connection_types,
        }
    }
}

impl UpgradeData for TransmitterUpgradeData {}

/// Logistical transporter upgrade payload
/// (`mekanism.common.upgrade.transmitter.LogisticalTransporterUpgradeData`).
#[derive(Clone, Debug, PartialEq)]
pub struct LogisticalTransporterUpgradeData {
    pub base: TransmitterUpgradeData,
    pub color: Option<EnumColor>,
    pub transit: HashMap<i32, TransporterStack>,
    pub needs_sync: HashMap<i32, TransporterStack>,
    pub next_id: i32,
    pub delay: i32,
    pub delay_count: i32,
}

impl LogisticalTransporterUpgradeData {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        redstone_reactive: bool,
        connection_types: [Mode; 6],
        color: Option<EnumColor>,
        transit: HashMap<i32, TransporterStack>,
        needs_sync: HashMap<i32, TransporterStack>,
        next_id: i32,
        delay: i32,
        delay_count: i32,
    ) -> Self {
        Self {
            base: TransmitterUpgradeData::new(redstone_reactive, connection_types),
            color,
            transit,
            needs_sync,
            next_id,
            delay,
            delay_count,
        }
    }
}

impl UpgradeData for LogisticalTransporterUpgradeData {}

/// Fluid pipe and pressurized tube upgrade payload
/// (`mekanism.common.upgrade.transmitter.ResourceTransmitterUpgradeData`), generic over the
/// resource the buffer carries (`FluidResource` for a pipe, `ChemicalResource` for a tube).
#[derive(Clone)]
pub struct ResourceTransmitterUpgradeData<R: Clone + PartialEq + Send + Sync + 'static> {
    pub base: TransmitterUpgradeData,
    pub buffer: Arc<dyn ResourceContainer<R>>,
}

impl<R: Clone + PartialEq + Send + Sync + 'static> ResourceTransmitterUpgradeData<R> {
    pub fn new(
        redstone_reactive: bool,
        connection_types: [Mode; 6],
        buffer: Arc<dyn ResourceContainer<R>>,
    ) -> Self {
        Self {
            base: TransmitterUpgradeData::new(redstone_reactive, connection_types),
            buffer,
        }
    }
}

impl<R: Clone + PartialEq + Send + Sync + 'static> UpgradeData
    for ResourceTransmitterUpgradeData<R>
{
}

/// Thermodynamic conductor upgrade payload
/// (`mekanism.common.upgrade.transmitter.ThermodynamicConductorUpgradeData`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThermodynamicConductorUpgradeData {
    pub base: TransmitterUpgradeData,
    pub heat: f64,
}

impl ThermodynamicConductorUpgradeData {
    pub fn new(redstone_reactive: bool, connection_types: [Mode; 6], heat: f64) -> Self {
        Self {
            base: TransmitterUpgradeData::new(redstone_reactive, connection_types),
            heat,
        }
    }
}

impl UpgradeData for ThermodynamicConductorUpgradeData {}

/// Universal cable upgrade payload
/// (`mekanism.common.upgrade.transmitter.UniversalCableUpgradeData`).
#[derive(Clone)]
pub struct UniversalCableUpgradeData {
    pub base: TransmitterUpgradeData,
    pub buffer: Arc<dyn EnergyContainer>,
}

impl UniversalCableUpgradeData {
    pub fn new(
        redstone_reactive: bool,
        connection_types: [Mode; 6],
        buffer: Arc<dyn EnergyContainer>,
    ) -> Self {
        Self {
            base: TransmitterUpgradeData::new(redstone_reactive, connection_types),
            buffer,
        }
    }
}

impl UpgradeData for UniversalCableUpgradeData {}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_capabilities::energy::BasicEnergyContainer;
    use mekanism_containers::fluid::BasicFluidTank;
    use mod_api::FluidResource;

    #[test]
    fn the_mode_array_is_indexed_by_direction_ordinal() {
        // `ConnectionType.SIDES` is Java's `ConnectionType[]` in `Direction.values()` order, which
        // is the order a transmitter saves and the order the client draws its contents in.
        for (index, direction) in Direction::ALL.into_iter().enumerate() {
            assert_eq!(side_index(direction), index);
        }
    }

    #[test]
    fn transmitter_payloads_carry_modes_heat_buffers_and_stacks() {
        let conns = [Mode::Normal; 6];
        let conductor = ThermodynamicConductorUpgradeData::new(true, conns, 425.5);
        assert!(conductor.base.redstone_reactive);
        assert_eq!(conductor.heat, 425.5);
        assert_eq!(conductor.base.connection_types, conns);

        let energy: Arc<dyn EnergyContainer> = Arc::new(
            BasicEnergyContainer::create(8_000, |_| true, |_| true, None)
                .expect("a non-negative capacity"),
        );
        let cable = UniversalCableUpgradeData::new(false, conns, Arc::clone(&energy));
        assert!(Arc::ptr_eq(&cable.buffer, &energy));

        let fluid: Arc<dyn ResourceContainer<FluidResource>> =
            Arc::new(BasicFluidTank::create(2_000, None).expect("a non-negative capacity"));
        let pipe = ResourceTransmitterUpgradeData::new(false, conns, Arc::clone(&fluid));
        assert!(!pipe.base.redstone_reactive);
        assert!(Arc::ptr_eq(&pipe.buffer, &fluid));

        let mut transit = HashMap::new();
        let stack = TransporterStack::default();
        transit.insert(1, stack.clone());
        let tp = LogisticalTransporterUpgradeData::new(
            false,
            conns,
            Some(EnumColor::DarkBlue),
            transit,
            HashMap::new(),
            2,
            5,
            3,
        );
        assert_eq!(tp.color, Some(EnumColor::DarkBlue));
        assert_eq!(tp.next_id, 2);
        assert_eq!(tp.delay, 5);
        assert_eq!(tp.delay_count, 3);
        assert_eq!(tp.transit.get(&1), Some(&stack));
    }
}
