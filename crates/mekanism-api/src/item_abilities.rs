// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Item ability names created by Mekanism, for use with `mod_api::ItemPart::can_perform_action`.

/// Exposed by wrenches that can currently configure a block (distinct from dismantle, empty, or rotate).
pub const WRENCH_CONFIGURE: &str = "wrench_configure";
/// Exposed by wrenches that can currently configure chemical properties for a block.
pub const WRENCH_CONFIGURE_CHEMICALS: &str = "wrench_configure_chemicals";
/// Exposed by wrenches that can currently configure energy properties for a block.
pub const WRENCH_CONFIGURE_ENERGY: &str = "wrench_configure_energy";
/// Exposed by wrenches that can currently configure fluid properties for a block.
pub const WRENCH_CONFIGURE_FLUIDS: &str = "wrench_configure_fluids";
/// Exposed by wrenches that can currently configure heat properties for a block.
pub const WRENCH_CONFIGURE_HEAT: &str = "wrench_configure_heat";
/// Exposed by wrenches that can currently configure item properties for a block.
pub const WRENCH_CONFIGURE_ITEMS: &str = "wrench_configure_items";
/// Exposed by wrenches that can currently dismantle blocks.
pub const WRENCH_DISMANTLE: &str = "wrench_dismantle";
/// Exposed by wrenches that can currently empty the contents of blocks.
pub const WRENCH_EMPTY: &str = "wrench_empty";
/// Exposed by wrenches that can currently rotate blocks.
pub const WRENCH_ROTATE: &str = "wrench_rotate";

/// All Mekanism wrench item ability names.
pub const ALL: [&str; 9] = [
    WRENCH_CONFIGURE,
    WRENCH_CONFIGURE_CHEMICALS,
    WRENCH_CONFIGURE_ENERGY,
    WRENCH_CONFIGURE_FLUIDS,
    WRENCH_CONFIGURE_HEAT,
    WRENCH_CONFIGURE_ITEMS,
    WRENCH_DISMANTLE,
    WRENCH_EMPTY,
    WRENCH_ROTATE,
];
