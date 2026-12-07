// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The translation keys these elements show, verbatim from `mekanism.common.MekanismLang`.
//!
//! Package A7's core-mod crate carries all of `MekanismLang` as an enum; a GUI package only needs
//! the keys it names, and keeping them as strings here lets the element framework be written
//! without depending on the core mod crate. Each constant names the enum variant it comes from.
//! Every visible string goes through a key: nothing here is English.

/// `MekanismLang.CLOSE`: the close button's tooltip.
pub const CLOSE: &str = "gui.mekanism.close";

/// `MekanismLang.PIN`: the pin button's tooltip while unpinned.
pub const PIN: &str = "gui.mekanism.pin";

/// `MekanismLang.UNPIN`: the pin button's tooltip while pinned.
pub const UNPIN: &str = "gui.mekanism.unpin";

/// `MekanismLang.BUTTON_CONFIRM`: a confirmation's confirm button.
pub const BUTTON_CONFIRM: &str = "button.mekanism.confirm";

/// `MekanismLang.BUTTON_CANCEL`: a confirmation's cancel button.
pub const BUTTON_CANCEL: &str = "button.mekanism.cancel";

/// `MekanismLang.TRANSPORTER_CONFIG`: the transporter configuration window's title.
pub const TRANSPORTER_CONFIG: &str = "configuration.mekanism.transporter";

/// `MekanismLang.CONFIG_TYPE`: the side configuration window's title.
pub const CONFIG_TYPE: &str = "configuration.mekanism.config_type";

/// `MekanismLang.SLOTS`: the side configuration window's "slots" label.
pub const SLOTS: &str = "configuration.mekanism.slots";

/// `MekanismLang.INPUT`: the transporter configuration window's input label.
pub const INPUT: &str = "boolean.mekanism.input";

/// `MekanismLang.OUTPUT`: the transporter configuration window's output label.
pub const OUTPUT: &str = "boolean.mekanism.output";

/// `MekanismLang.STRICT_INPUT`: the transporter configuration window's strict-input line.
pub const STRICT_INPUT_ENABLED: &str = "configuration.mekanism.strict_input";

/// `MekanismLang.UPGRADES`: the upgrade window's title.
pub const UPGRADES: &str = "gui.mekanism.upgrades";

/// `MekanismLang.UPGRADE_NO_SELECTION`: the upgrade window's empty selection text.
pub const UPGRADE_NO_SELECTION: &str = "gui.mekanism.upgrades.no_selection";

/// `MekanismLang.CRAFTING_WINDOW`: a QIO crafting window's title, with the window number as its
/// argument.
pub const CRAFTING_WINDOW: &str = "gui.mekanism.crafting.window";

/// `MekanismLang.ROBIT_RENAME`: the robit rename window's title.
pub const ROBIT_RENAME: &str = "robit.mekanism.rename";

/// `MekanismLang.ROBIT_SKIN_SELECT`: the robit skin window's title.
pub const ROBIT_SKIN_SELECT: &str = "robit.mekanism.skin.select";

/// `MekanismLang.HELMET_OPTIONS`: the MekaSuit helmet options window's title.
pub const HELMET_OPTIONS: &str = "gui.mekanism.helmet_options";

/// `MekanismLang.HUD_OVERLAY`: the helmet options' overlay heading.
pub const HUD_OVERLAY: &str = "gui.mekanism.hud_overlay";

/// `MekanismLang.OPACITY`: the helmet options' opacity slider label.
pub const OPACITY: &str = "gui.mekanism.opacity";

/// `MekanismLang.JITTER`: the helmet options' jitter slider label.
pub const JITTER: &str = "gui.mekanism.jitter";

/// `MekanismLang.DEFAULT`: the helmet options' default colour column.
pub const DEFAULT: &str = "gui.mekanism.default";

/// `MekanismLang.WARNING`: the helmet options' warning colour column.
pub const WARNING: &str = "gui.mekanism.warning";

/// `MekanismLang.DANGER`: the helmet options' danger colour column.
pub const DANGER: &str = "gui.mekanism.danger";

/// `MekanismLang.COMPASS`: the helmet options' compass check box.
pub const COMPASS: &str = "gui.mekanism.compass";

/// `MekanismLang.COLOR_PICKER`: the colour window's title.
pub const COLOR_PICKER: &str = "gui.mekanism.color_picker";

/// `MekanismLang.RGB`: the colour window's RGB fields' heading.
pub const RGB: &str = "gui.mekanism.rgb";

/// `MekanismLang.GENERIC_HEX`: the colour window's hex field's heading.
pub const GENERIC_HEX: &str = "generic.mekanism.hex";

/// `MekanismLang.RECIPE_BOOK`: the recipe book window's title.
pub const RECIPE_BOOK: &str = "gui.mekanism.recipe_book";

/// `MekanismLang.AUTO_SORT`: the factory sorting tab's tooltip.
pub const AUTO_SORT: &str = "auto.mekanism.sort";

/// `MekanismLang.VISUALS`: the visuals tab's tooltip, naming the current state.
pub const VISUALS: &str = "gui.mekanism.visuals";

/// `MekanismLang.VISUALS_TOO_BIG`: the visuals tab's "too big" warning line.
pub const VISUALS_TOO_BIG: &str = "gui.mekanism.visuals.too_big";

/// `MekanismLang.SET_FREQUENCY`: the QIO frequency tab's tooltip.
pub const SET_FREQUENCY: &str = "qio.mekanism.set_frequency";

/// `MekanismLang.XP_CONTAINMENT_TAB`: the experience tab's tooltip.
pub const XP_CONTAINMENT_TAB: &str = "tab.mekanism.xp_containment";

/// `MekanismLang.REDSTONE_CONTROL_DISABLED`: the redstone control tab's disabled state.
pub const REDSTONE_CONTROL_DISABLED: &str = "redstone_control.mekanism.disabled";

/// `MekanismLang.REDSTONE_CONTROL_HIGH`: the redstone control tab's high state.
pub const REDSTONE_CONTROL_HIGH: &str = "redstone_control.mekanism.high";

/// `MekanismLang.REDSTONE_CONTROL_LOW`: the redstone control tab's low state.
pub const REDSTONE_CONTROL_LOW: &str = "redstone_control.mekanism.low";

/// `MekanismLang.REDSTONE_CONTROL_PULSE`: the redstone control tab's pulse state.
pub const REDSTONE_CONTROL_PULSE: &str = "redstone_control.mekanism.pulse";

/// `MekanismLang.TRANSMISSION_TYPE_ENERGY`: the energy side-configuration tab.
pub const TRANSMISSION_TYPE_ENERGY: &str = "transmission.mekanism.energy";

/// `MekanismLang.TRANSMISSION_TYPE_FLUID`: the fluid side-configuration tab.
pub const TRANSMISSION_TYPE_FLUID: &str = "transmission.mekanism.fluids";

/// `MekanismLang.TRANSMISSION_TYPE_CHEMICALS`: the chemical side-configuration tab.
pub const TRANSMISSION_TYPE_CHEMICALS: &str = "transmission.mekanism.chemicals";

/// `MekanismLang.TRANSMISSION_TYPE_ITEM`: the item side-configuration tab.
pub const TRANSMISSION_TYPE_ITEM: &str = "transmission.mekanism.items";

/// `MekanismLang.TRANSMISSION_TYPE_HEAT`: the heat side-configuration tab.
pub const TRANSMISSION_TYPE_HEAT: &str = "transmission.mekanism.heat";

/// `MekanismLang.SECURITY`: the security tab's first tooltip line.
pub const SECURITY: &str = "tooltip.mekanism.security";

/// `MekanismLang.SECURITY_OVERRIDDEN`: the security tab's "overridden" line.
pub const SECURITY_OVERRIDDEN: &str = "security.mekanism.overridden";
