// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The cells a machine uses to hand one container to another's predicate while both are built.
//!
//! Java builds its containers in an order where a tank's insert predicate can read a slot field
//! that `getInitialInventory` has not assigned yet; the field is `null` at that moment and Java
//! treats it as "nothing there". The port builds the same containers in a constructor, so a
//! predicate that needs a sibling takes the sibling through a `OnceLock` cell and reads nothing
//! until it is set — the same "not there yet" answer with no null.

use std::sync::{Arc, OnceLock};

use mekanism_api::chemical::BasicChemicalTank;
use mekanism_inventory::slot::BasicInventorySlot;

/// A chemical tank another container's predicate reads (`rightInputTank.resource()`).
pub type TankCell = Arc<OnceLock<Arc<BasicChemicalTank>>>;

/// An inventory slot another container's predicate reads (`inputSlot.resource()`).
pub type SlotCell = Arc<OnceLock<Arc<BasicInventorySlot>>>;
