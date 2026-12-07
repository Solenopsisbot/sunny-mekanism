// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's item interfaces (`mekanism.common.item.interfaces`).
//!
//! Java expresses these as marker interfaces an item class implements, with `default` methods the
//! game calls back through `instanceof`. A Sunrise item is data plus an [`ItemPart`], and a part
//! asks for the item by key, so the interface becomes a plain trait the item's declaration
//! carries. A trait here says *what* the item answers; the part that runs the moment lives in the
//! package that owns the moment.
//!
//! Three of them already exist for block items (package C2) and are reused rather than restated:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `IDroppableContents` | [`DroppableContents`] |
//! | `IGuiItem` | [`GuiItem`] |
//! | `IAttachmentBasedModeItem` | [`ModeItem`], with [`ModeChange`] for the mode-change moment |
//!
//! `IColoredItem`, `IItemHUDProvider` and `IHasConditionalAttributes` are here in full;
//! `IChemicalItem` and `IFluidItem` only say which resource a new stack is filled with, because the
//! container machinery they use is package A9's ([`mekanism_components`]).

pub mod attributes;
pub mod chemical;
pub mod colored;
pub mod fluid;
pub mod free_runner;
pub mod hud;
pub mod jetpack;
pub mod mode;

pub use attributes::ConditionalAttributes;
pub use chemical::ChemicalItem;
pub use colored::{ColoredItem, sync_color_with_frequency};
pub use fluid::FluidItem;
pub use free_runner::{FreeRunnerItem, FreeRunnerMode};
pub use hud::HudProvider;
pub use jetpack::{
    JetpackItem, JetpackMode, JetpackMotion, JetpackMotionResult, get_player_jetpack_mode,
    handle_jetpack_motion, vertical_coefficient,
};
pub use mekanism_blocks::item::behaviour::{DroppableContents, GuiItem, ModeItem};
pub use mode::{DisplayChange, ModeChange, ModeComponent, SerializedMode};
