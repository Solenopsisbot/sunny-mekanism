// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism inventory slots, item handlers, transit requests and warning tracking ported to
//! Sunrise's native mod API.
//!
//! Covers package B8 of the Mekanism → Sunrise port:
//! - [`slot`]: `inventory/slot` — `BasicInventorySlot` and its kinds (`InputInventorySlot`,
//!   `OutputInventorySlot`, `InternalInventorySlot`, `FuelInventorySlot`, `BinInventorySlot`,
//!   `SecurityInventorySlot`, `UpgradeInventorySlot`, `FormulaicCraftingSlot`,
//!   `FactoryInputInventorySlot`, `EntangloporterInventorySlot`, `VanillaSlotAccess`,
//!   `LastTransferDirection`) and the item-container handlers (`ResourceHandlerSlot`,
//!   `FluidInventorySlot`, `ChemicalInventorySlot`, `EnergyInventorySlot`,
//!   `HybridInventorySlot`)
//! - [`warning`]: `inventory/warning` — [`WarningTracker`], [`WarningType`], [`SupportsWarning`]
//! - [`transit`]: `lib/inventory` — [`TransitRequest`] and its item data, [`Finder`],
//!   [`UUIDItemResource`], [`AdvancedTransportEjector`]
//! - [`personal_storage`]: `lib/inventory/personalstorage` — the 54-slot personal storage
//!   inventory and its saved slot list
//!
//! `capabilities/item` (`TransporterItemHandler`, `TransporterCapabilityResolver`) was already
//! ported by package B2 into `mekanism_containers::item`; it is reused, not duplicated here.
//! See `PORTING.md` for the per-file ledger and `docs/gaps/port-b8.md` for the API gaps.

pub mod personal_storage;
pub mod slot;
pub mod transit;
pub mod warning;

pub use personal_storage::{
    AbstractPersonalStorageItemInventory, ClientSidePersonalStorageInventory,
    PERSONAL_STORAGE_SLOTS, PersonalStorageItemInventory, PersonalStorageSlotData,
    create_personal_storage_slots,
};
pub use slot::{
    ABSOLUTE_MAX_STACK_SIZE, AutomationPredicate, BasicInventorySlot, BinInventorySlot,
    ChemicalConversion, ChemicalConversions, ChemicalInventorySlot, ContainerEditMode,
    ContainerSlotType, ContentsChangedHook, EnergyConversion, EnergyConversions,
    EnergyInventorySlot, EntangloporterInventorySlot, FactoryInputInventorySlot, FactorySlotRules,
    FluidInventorySlot, FormulaicCraftingSlot, FuelInventorySlot, HostAutomationPredicate,
    HybridInventorySlot, InputInventorySlot, InternalInventorySlot, LastDirectionJournal,
    LastTransferDirection, LockTypeJournal, OutputInventorySlot, OutputTakeCheck,
    ResourceHandlerSlot, SecurityInventorySlot, SecuritySlotLookup, SecuritySlotWriter, SlotHandle,
    SlotOverlay, SlotValidator, UpgradeInventorySlot, UpgradesLookup, VanillaSlotAccess, can_drain,
    can_drain_energy_item, can_drain_item, can_fill, can_fill_energy_item, can_fill_item,
    can_fill_or_convert, can_fill_or_convert_energy, can_input, can_input_item, can_rotary_insert,
    can_rotary_insert_item, drain_container_into_handler, drain_container_into_slot,
    drain_container_into_slot_in_place, fill_container_from_handler, fill_container_from_slot,
    fill_container_from_slot_in_place, handle_container, handler_is_full, simulate_can_insert,
};
pub use transit::{
    AdvancedTransportEjector, Finder, FinderLookup, HandlerItemData, HandlerTransitRequest,
    SimpleItemData, TransitItemData, TransitRequest, TransitResponse, UUIDItemResource,
};
pub use warning::{
    SupportsWarning, WarningAdder, WarningSupplier, WarningTracker, WarningTrackerApi, WarningType,
    compound_warning,
};
