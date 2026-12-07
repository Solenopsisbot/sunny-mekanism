// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism inventory slots (`mekanism.common.inventory.slot`).
//!
//! `BasicInventorySlot` is composed rather than subclassed: Java's overriding `onContentsChanged`
//! hooks become the [`ContentsChangedHook`] a kind installs when it is built, so the port keeps
//! every slot's rules without a class hierarchy.

pub mod basic;
pub mod resource;
pub mod special;

pub use basic::{
    ABSOLUTE_MAX_STACK_SIZE, AutomationPredicate, BasicInventorySlot, ContainerSlotType,
    ContentsChangedHook, EntangloporterInventorySlot, FormulaicCraftingSlot, FuelInventorySlot,
    HostAutomationPredicate, InputInventorySlot, InternalInventorySlot, LastDirectionJournal,
    LastTransferDirection, OutputInventorySlot, OutputTakeCheck, SlotHandle, SlotOverlay,
    SlotValidator, VanillaSlotAccess, always_true_automation,
};
pub use resource::{
    ChemicalConversion, ChemicalConversions, ChemicalInventorySlot, ContainerEditMode,
    EnergyConversion, EnergyConversions, EnergyInventorySlot, FluidInventorySlot,
    HybridInventorySlot, ResourceHandlerSlot, can_drain, can_drain_energy_item, can_drain_item,
    can_fill, can_fill_energy_item, can_fill_item, can_fill_or_convert, can_fill_or_convert_energy,
    can_input, can_input_item, can_rotary_insert, can_rotary_insert_item,
    drain_container_into_handler, drain_container_into_slot, drain_container_into_slot_in_place,
    fill_container_from_handler, fill_container_from_slot, fill_container_from_slot_in_place,
    handle_container, handler_is_full, simulate_can_insert,
};
pub use special::{
    BinInventorySlot, FactoryInputInventorySlot, FactorySlotRules, LockTypeJournal,
    SecurityInventorySlot, SecuritySlotLookup, SecuritySlotWriter, UpgradeInventorySlot,
    UpgradesLookup, can_insert_unlock,
};
