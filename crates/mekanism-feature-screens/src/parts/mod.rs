// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The elements package D3b left to this package because they are these screens' own contents:
//! the frequency selector and the dictionary's target, which are `element/custom` classes whose
//! only callers are the QIO and item screens, and three tabs (`GuiTargetDirectionTab`,
//! `GuiToggleClientConfigTab`, `GuiCraftingWindowTab`) that belong to the QIO viewer and the Robit
//! screens.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `GuiInsetToggleElement`'s toggle semantics (`tab/GuiInsetToggleElement.java`) + `GuiToggleClientConfigTab` (44), `GuiTargetDirectionTab` (38) | [`ToggleTab`] |
//! | `GuiCraftingWindowTab` (110) | [`CraftingWindowTab`]: the three windows' bookkeeping and its tab |
//! | `GuiFrequencySelector` (348) and its three host interfaces | [`FrequencySelector`] |
//! | `GuiDictionaryTarget` (254) | [`DictionaryTarget`] |
//!
//! D1's [`Tab`](mekanism_gui::tab::Tab) draws the same frame as a [`ToggleTab`], but a `Tab`'s icon
//! comes from its `TabKind` and its stripe colour from that kind alone, and none of these three
//! tabs is a kind. A generic "tab with a caller's icon and colour" on `Tab` would remove this
//! module's copy of its art; see `PORTING.md` §4.

pub mod crafting_window_tab;
pub mod dictionary_target;
pub mod frequency_selector;
pub mod toggle_tab;

pub use crafting_window_tab::{CraftingWindowTab, CraftingWindowTabState};
pub use dictionary_target::DictionaryTarget;
pub use frequency_selector::{
    FrequencyEntry, FrequencyHost, FrequencySelectorButtons, FrequencySelectorGeometry,
};
pub use toggle_tab::ToggleTab;
