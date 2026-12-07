// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The translation keys these screens show, verbatim from `mekanism.common.MekanismLang`.
//!
//! `MekanismLang`'s two-argument constructor builds the key as `"<path>.<namespace>.<type>"`
//! (`MekanismLang.java:900-902`, `Identifier#toLanguageKey`), which is why a key here reads
//! `qio.mekanism.import_without_filter` for the enum's `QIO_IMPORT_WITHOUT_FILTER("qio",
//! "import_without_filter")`. The one-argument entries are vanilla keys, used unchanged.
//!
//! Package A7's core-mod crate carries all of `MekanismLang` as an enum; a GUI package only names
//! the keys it draws, and keeping them as strings lets this crate be written without the core mod.
//! Nothing here is English: every visible string is a key.

// ---- QIO item viewer (`GuiQIOItemViewer`) ----

/// `MekanismLang.LIST_SEARCH`: the label left of the search field.
pub const LIST_SEARCH: &str = "qio.mekanism.list_search";
/// `MekanismLang.LIST_SORT`: the label right of the sort drop-down.
pub const LIST_SORT: &str = "qio.mekanism.list_sort";
/// `MekanismLang.QIO_ITEMS_DETAIL`: the viewer's item-count tooltip line.
pub const QIO_ITEMS_DETAIL: &str = "qio.mekanism.items_detail";
/// `MekanismLang.QIO_TYPES_DETAIL`: the viewer's type-count tooltip line.
pub const QIO_TYPES_DETAIL: &str = "qio.mekanism.types_detail";
/// `MekanismLang.FREQUENCY`: the frequency line's format, `name`.
pub const FREQUENCY: &str = "frequency.mekanism.format";
/// `MekanismLang.NO_FREQUENCY`: the line shown while no frequency is set.
pub const NO_FREQUENCY: &str = "frequency.mekanism.none";
/// `MekanismLang.QIO_REJECTS_TO_INVENTORY`: the toggle tab's tooltip while it rejects to the
/// player's inventory.
pub const QIO_REJECTS_TO_INVENTORY: &str = "qio.mekanism.recipe_viewer.to_inventory";
/// `MekanismLang.QIO_REJECTS_TO_FREQUENCY`: the same tab's other tooltip.
pub const QIO_REJECTS_TO_FREQUENCY: &str = "qio.mekanism.recipe_viewer.to_frequency";
/// `MekanismLang.QIO_SEARCH_MANUAL_FOCUS`: the search-focus tab's tooltip while the field needs a
/// click.
pub const QIO_SEARCH_MANUAL_FOCUS: &str = "qio.mekanism.search.focus.manual";
/// `MekanismLang.QIO_SEARCH_AUTO_FOCUS`: the same tab's other tooltip.
pub const QIO_SEARCH_AUTO_FOCUS: &str = "qio.mekanism.search.focus.auto";
/// `MekanismLang.QIO_TRANSFER_TO_FREQUENCY`: the target-direction tab's tooltip while shift-clicks
/// go to the frequency.
pub const QIO_TRANSFER_TO_FREQUENCY: &str = "qio.mekanism.transfer.to_frequency";
/// `MekanismLang.QIO_TRANSFER_TO_WINDOW`: the same tab's other tooltip.
pub const QIO_TRANSFER_TO_WINDOW: &str = "qio.mekanism.transfer.to_window";
/// `MekanismLang.SET_FREQUENCY`: the QIO frequency tab's tooltip.
pub const SET_FREQUENCY: &str = "qio.mekanism.set_frequency";
/// `MekanismLang.CRAFTING_TAB`: the crafting-window tab's tooltip, `open` of `max`.
pub const CRAFTING_TAB: &str = "gui.mekanism.crafting.tab";

// ---- QIO filter handlers (`GuiQIOFilterHandler`) ----

/// `MekanismLang.BUTTON_NEW_FILTER`: the new-filter button.
pub const BUTTON_NEW_FILTER: &str = "button.mekanism.new_filter";
/// `MekanismLang.QIO_IMPORT_WITHOUT_FILTER`: the importer's toggle.
pub const QIO_IMPORT_WITHOUT_FILTER: &str = "qio.mekanism.import_without_filter";
/// `MekanismLang.QIO_EXPORT_WITHOUT_FILTER`: the exporter's first toggle.
pub const QIO_EXPORT_WITHOUT_FILTER: &str = "qio.mekanism.export_without_filter";
/// `MekanismLang.QIO_EXPORTER_ROUND_ROBIN`: the exporter's second toggle.
pub const QIO_EXPORTER_ROUND_ROBIN: &str = "qio.mekanism.exporter.round_robin";
/// `MekanismLang.QIO_EXPORTER_ROUND_ROBIN_DESCRIPTION`: that toggle's tooltip.
pub const QIO_EXPORTER_ROUND_ROBIN_DESCRIPTION: &str =
    "qio.mekanism.exporter.round_robin.description";

// ---- QIO redstone adapter (`GuiQIORedstoneAdapter`) ----

/// `MekanismLang.REDSTONE_ADAPTER_TOGGLE_SIGNAL`: the invert toggle's tooltip.
pub const REDSTONE_ADAPTER_TOGGLE_SIGNAL: &str = "redstone_adapter.mekanism.toggle_signal";
/// `MekanismLang.FUZZY_MODE`: the fuzzy toggle's tooltip.
pub const FUZZY_MODE: &str = "filter.mekanism.fuzzy_mode";
/// `MekanismLang.QIO_ITEM_TYPE_UNDEFINED`: the screen's first line while no item is set.
pub const QIO_ITEM_TYPE_UNDEFINED: &str = "qio.mekanism.item_type_undefined";
/// `MekanismLang.GENERIC_LESS_THAN`: the inverted match prefix.
pub const GENERIC_LESS_THAN: &str = "generic.mekanism.less_than";
/// `MekanismLang.GENERIC_GREATER_EQUAL`: the normal match prefix.
pub const GENERIC_GREATER_EQUAL: &str = "generic.mekanism.greater_equal";
/// `MekanismLang.QIO_TRIGGER_COUNT`: the count line inside that prefix.
pub const QIO_TRIGGER_COUNT: &str = "qio.mekanism.trigger_count";
/// `MekanismLang.QIO_STORED_COUNT`: the stored-count line.
pub const QIO_STORED_COUNT: &str = "qio.mekanism.stored_count";
/// `MekanismLang.QIO_FUZZY_MODE`: the fuzzy line.
pub const QIO_FUZZY_MODE: &str = "qio.mekanism.fuzzy_mode";

// ---- Frequency selector (`GuiFrequencySelector`) ----

/// `MekanismLang.PUBLIC_MODE`: the public-security button's tooltip.
pub const PUBLIC_MODE: &str = "security.mekanism.public.mode";
/// `MekanismLang.TRUSTED_MODE`: the trusted-security button's tooltip.
pub const TRUSTED_MODE: &str = "security.mekanism.trusted.mode";
/// `MekanismLang.PRIVATE_MODE`: the private-security button's tooltip.
pub const PRIVATE_MODE: &str = "security.mekanism.private.mode";
/// `MekanismLang.BUTTON_SET`: the set button.
pub const BUTTON_SET: &str = "button.mekanism.set";
/// `MekanismLang.BUTTON_DELETE`: the delete button.
pub const BUTTON_DELETE: &str = "button.mekanism.delete";
/// `MekanismLang.FREQUENCY_DELETE_CONFIRM`: the delete confirmation's message.
pub const FREQUENCY_DELETE_CONFIRM: &str = "frequency.mekanism.delete_confirm";
/// `MekanismLang.OWNER`: the owner line's format, `owner`.
pub const OWNER: &str = "owner.mekanism.format";
/// `MekanismLang.SECURITY`: the security line's format, `mode`.
pub const SECURITY: &str = "tooltip.mekanism.security";
/// `MekanismLang.SET`: the "set" label left of the name field.
pub const SET: &str = "gui.mekanism.set";
/// `MekanismLang.NONE`: the red "none" the selector shows without a frequency.
pub const NONE: &str = "gui.mekanism.none";
/// `MekanismLang.BACK`: the frequency-select screens' back button.
pub const BACK: &str = "gui.mekanism.back";

// ---- Robit (`gui/robit`) ----

/// `MekanismLang.ROBIT`: the main button's tooltip and the main screen's title.
pub const ROBIT: &str = "robit.mekanism.robit";
/// `MekanismLang.ROBIT_CRAFTING`: the crafting button.
pub const ROBIT_CRAFTING: &str = "robit.mekanism.crafting";
/// `MekanismLang.ROBIT_INVENTORY`: the inventory button.
pub const ROBIT_INVENTORY: &str = "robit.mekanism.inventory";
/// `MekanismLang.ROBIT_SMELTING`: the smelting button.
pub const ROBIT_SMELTING: &str = "robit.mekanism.smelting";
/// `MekanismLang.ROBIT_REPAIR`: the repair button.
pub const ROBIT_REPAIR: &str = "robit.mekanism.repair";
/// `MekanismLang.ROBIT_TELEPORT`: the home button.
pub const ROBIT_TELEPORT: &str = "robit.mekanism.teleport";
/// `MekanismLang.ROBIT_TOGGLE_PICKUP`: the drop-pickup button.
pub const ROBIT_TOGGLE_PICKUP: &str = "robit.mekanism.toggle_pickup";
/// `MekanismLang.ROBIT_TOGGLE_FOLLOW`: the follow button.
pub const ROBIT_TOGGLE_FOLLOW: &str = "robit.mekanism.toggle_follow";
/// `MekanismLang.ROBIT_RENAME`: the rename button and the rename window's title.
pub const ROBIT_RENAME: &str = "robit.mekanism.rename";
/// `MekanismLang.ROBIT_SKIN_SELECT`: the skin button and the skin window's title.
pub const ROBIT_SKIN_SELECT: &str = "robit.mekanism.skin.select";
/// `MekanismLang.ROBIT_GREETING`: the main screen's greeting, `name`.
pub const ROBIT_GREETING: &str = "robit.mekanism.greeting";
/// `MekanismLang.ROBIT_OWNER`: the main screen's owner line, `owner`.
pub const ROBIT_OWNER: &str = "robit.mekanism.owner";
/// `MekanismLang.ROBIT_FOLLOWING`: the main screen's following line, `yes`/`no`.
pub const ROBIT_FOLLOWING: &str = "robit.mekanism.following";
/// `MekanismLang.ROBIT_DROP_PICKUP`: the main screen's drop-pickup line, `yes`/`no`.
pub const ROBIT_DROP_PICKUP: &str = "robit.mekanism.drop_pickup";
/// `MekanismLang.ENERGY`: the main screen's energy line, `energy`.
pub const ENERGY: &str = "gui.mekanism.energy";
/// `MekanismLang.REPAIR_COST`: vanilla's anvil cost line, `cost`.
pub const REPAIR_COST: &str = "container.repair.cost";

// ---- Item screens (`gui/item`) ----

/// `MekanismLang.DICTIONARY_TAG_TYPE`: the dictionary's tag-type label.
pub const DICTIONARY_TAG_TYPE: &str = "dictionary.mekanism.tag_type";
/// `MekanismLang.DICTIONARY_ITEM`: the item tag type.
pub const DICTIONARY_ITEM: &str = "dictionary.mekanism.item";
/// `MekanismLang.DICTIONARY_ITEM_DESC`: its tooltip.
pub const DICTIONARY_ITEM_DESC: &str = "dictionary.mekanism.item.desc";
/// `MekanismLang.DICTIONARY_BLOCK`: the block tag type.
pub const DICTIONARY_BLOCK: &str = "dictionary.mekanism.block";
/// `MekanismLang.DICTIONARY_BLOCK_DESC`: its tooltip.
pub const DICTIONARY_BLOCK_DESC: &str = "dictionary.mekanism.block.desc";
/// `MekanismLang.DICTIONARY_BLOCK_ENTITY_TYPE`: the block-entity tag type.
pub const DICTIONARY_BLOCK_ENTITY_TYPE: &str = "dictionary.mekanism.block_entity_type";
/// `MekanismLang.DICTIONARY_BLOCK_ENTITY_TYPE_DESC`: its tooltip.
pub const DICTIONARY_BLOCK_ENTITY_TYPE_DESC: &str = "dictionary.mekanism.block_entity_type.desc";
/// `MekanismLang.DICTIONARY_FLUID`: the fluid tag type.
pub const DICTIONARY_FLUID: &str = "dictionary.mekanism.fluid";
/// `MekanismLang.DICTIONARY_FLUID_DESC`: its tooltip.
pub const DICTIONARY_FLUID_DESC: &str = "dictionary.mekanism.fluid.desc";
/// `MekanismLang.DICTIONARY_ENTITY_TYPE`: the entity-type tag type.
pub const DICTIONARY_ENTITY_TYPE: &str = "dictionary.mekanism.entity_type";
/// `MekanismLang.DICTIONARY_ENTITY_TYPE_DESC`: its tooltip.
pub const DICTIONARY_ENTITY_TYPE_DESC: &str = "dictionary.mekanism.entity_type.desc";
/// `MekanismLang.DICTIONARY_ATTRIBUTE`: the attribute tag type.
pub const DICTIONARY_ATTRIBUTE: &str = "dictionary.mekanism.attribute";
/// `MekanismLang.DICTIONARY_ATTRIBUTE_DESC`: its tooltip.
pub const DICTIONARY_ATTRIBUTE_DESC: &str = "dictionary.mekanism.attribute.desc";
/// `MekanismLang.DICTIONARY_POTION`: the potion tag type.
pub const DICTIONARY_POTION: &str = "dictionary.mekanism.potion";
/// `MekanismLang.DICTIONARY_POTION_DESC`: its tooltip.
pub const DICTIONARY_POTION_DESC: &str = "dictionary.mekanism.potion.desc";
/// `MekanismLang.DICTIONARY_MOB_EFFECT`: the mob-effect tag type.
pub const DICTIONARY_MOB_EFFECT: &str = "dictionary.mekanism.mob_effect";
/// `MekanismLang.DICTIONARY_MOB_EFFECT_DESC`: its tooltip.
pub const DICTIONARY_MOB_EFFECT_DESC: &str = "dictionary.mekanism.mob_effect.desc";
/// `MekanismLang.DICTIONARY_ENCHANTMENT`: the enchantment tag type.
pub const DICTIONARY_ENCHANTMENT: &str = "dictionary.mekanism.enchantment";
/// `MekanismLang.DICTIONARY_ENCHANTMENT_DESC`: its tooltip.
pub const DICTIONARY_ENCHANTMENT_DESC: &str = "dictionary.mekanism.enchantment.desc";
/// `MekanismLang.DICTIONARY_CHEMICAL`: the chemical tag type.
pub const DICTIONARY_CHEMICAL: &str = "dictionary.mekanism.chemical";
/// `MekanismLang.DICTIONARY_CHEMICAL_DESC`: its tooltip.
pub const DICTIONARY_CHEMICAL_DESC: &str = "dictionary.mekanism.chemical.desc";
/// `MekanismLang.BUTTON_TELEPORT`: the portable teleporter's button.
pub const BUTTON_TELEPORT: &str = "button.mekanism.teleport";
/// `MekanismLang.ABUNDANCY`: the seismic reader's count line, `count`.
pub const ABUNDANCY: &str = "seismic_reader.mekanism.abundancy";
/// Vanilla's anvil title key, which the Robit's repair screen uses for its name field
/// (`GuiRobitRepair.java:47`).
pub const CONTAINER_REPAIR: &str = "container.repair";
