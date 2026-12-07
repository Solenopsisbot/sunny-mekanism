// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The translation keys these items show, verbatim from `mekanism.common.MekanismLang`.
//!
//! Package A7's [`mekanism`](https://github.com/mekanism/Mekanism) crate carries all 808 keys as
//! an enum; an item package only needs the handful it names, and keeping them as strings here
//! lets a tooltip part or an `InteractionResult` message be written without depending on the core
//! mod crate. Each constant names the enum variant it comes from.

/// `MekanismLang.MODE`: the line naming an item's current mode.
pub const MODE: &str = "tooltip.mekanism.mode";

/// `MekanismLang.STATE`: a mode's own tooltip line.
pub const STATE: &str = "configurator.mekanism.state";

/// `MekanismLang.MEKANISM`: the mod's own name, which the Network Reader heads a block with.
pub const MEKANISM: &str = "constants.mekanism.mod_name";

/// `MekanismLang.CONFIGURATOR_CONFIGURATE`.
pub const CONFIGURATOR_CONFIGURATE: &str = "configurator.mekanism.configurate";

/// `MekanismLang.CONFIGURATOR_EMPTY`.
pub const CONFIGURATOR_EMPTY: &str = "configurator.mekanism.empty";

/// `MekanismLang.CONFIGURATOR_ROTATE`.
pub const CONFIGURATOR_ROTATE: &str = "configurator.mekanism.rotate";

/// `MekanismLang.CONFIGURATOR_WRENCH`.
pub const CONFIGURATOR_WRENCH: &str = "configurator.mekanism.wrench";

/// `MekanismLang.CONFIGURATOR_TOGGLE_MODE`.
pub const CONFIGURATOR_TOGGLE_MODE: &str = "configurator.mekanism.toggle_mode";

/// `MekanismLang.CONFIGURATOR_VIEW_MODE`.
pub const CONFIGURATOR_VIEW_MODE: &str = "configurator.mekanism.view_mode";

/// `MekanismLang.CONFIGURE_STATE`: the overlay a mode change shows.
pub const CONFIGURE_STATE: &str = "configurator.mekanism.configure_state";

/// `MekanismLang.GENERIC_SQUARE_BRACKET`: `[<arg>]`.
pub const GENERIC_SQUARE_BRACKET: &str = "generic.mekanism.square_bracket";

/// `MekanismLang.GENERIC_WITH_COMMA`: `<arg1>, <arg2>`.
pub const GENERIC_WITH_COMMA: &str = "generic.mekanism.with_comma";

/// `MekanismLang.NONE`: `none`, for a configuration card with no stored name.
pub const NONE: &str = "gui.mekanism.none";

/// `MekanismLang.INVALID`: a crafting formula that a recipe change invalidated.
pub const INVALID: &str = "tooltip.mekanism.invalid";

/// `MekanismLang.ENCODED`: a crafting formula that stores a valid recipe.
pub const ENCODED: &str = "crafting_formula.mekanism.encoded";

/// `MekanismLang.DESCRIPTION_DICTIONARY`: the Dictionary's description line.
pub const DESCRIPTION_DICTIONARY: &str = "description.mekanism.dictionary";

/// `MekanismLang.DESCRIPTION_SEISMIC_READER`: the Seismic Reader's description line.
pub const DESCRIPTION_SEISMIC_READER: &str = "description.mekanism.seismic_reader";

/// `MekanismLang.DICTIONARY_BLOCK_TAGS_FOUND`.
pub const DICTIONARY_BLOCK_TAGS_FOUND: &str = "dictionary.mekanism.tags_found.block";

/// `MekanismLang.DICTIONARY_FLUID_TAGS_FOUND`.
pub const DICTIONARY_FLUID_TAGS_FOUND: &str = "dictionary.mekanism.tags_found.fluid";

/// `MekanismLang.DICTIONARY_BLOCK_ENTITY_TYPE_TAGS_FOUND`.
pub const DICTIONARY_BLOCK_ENTITY_TYPE_TAGS_FOUND: &str =
    "dictionary.mekanism.tags_found.block_entity_type";

/// `MekanismLang.DICTIONARY_ENTITY_TYPE_TAGS_FOUND`.
pub const DICTIONARY_ENTITY_TYPE_TAGS_FOUND: &str = "dictionary.mekanism.tags_found.entity_type";

/// `MekanismLang.DICTIONARY_NO_KEY`: nothing on the target carried a tag.
pub const DICTIONARY_NO_KEY: &str = "dictionary.mekanism.no_key";

/// `MekanismLang.DICTIONARY_KEY`: one tag's identifier.
pub const DICTIONARY_KEY: &str = "dictionary.mekanism.key";

/// `MekanismLang.NO_VIBRATIONS`: a Seismic Reader used where nothing has rung the ground.
pub const NO_VIBRATIONS: &str = "seismic_reader.mekanism.no_vibrations";

/// `MekanismLang.RADIATION_EXPOSURE`.
pub const RADIATION_EXPOSURE: &str = "gui.mekanism.radiation_exposure";

/// `MekanismLang.RADIATION_EXPOSURE_ENTITY`.
pub const RADIATION_EXPOSURE_ENTITY: &str = "gui.mekanism.radiation_exposure.entity";

/// `MekanismLang.RADIATION_DECAY_TIME`.
pub const RADIATION_DECAY_TIME: &str = "gui.mekanism.radiation_decay_time";

/// `MekanismLang.NETWORK_READER_BORDER`.
pub const NETWORK_READER_BORDER: &str = "network_reader.mekanism.border";

/// `MekanismLang.NETWORK_READER_TRANSMITTERS`.
pub const NETWORK_READER_TRANSMITTERS: &str = "network_reader.mekanism.transmitters";

/// `MekanismLang.NETWORK_READER_ACCEPTORS`.
pub const NETWORK_READER_ACCEPTORS: &str = "network_reader.mekanism.acceptors";

/// `MekanismLang.NETWORK_READER_NEEDED`.
pub const NETWORK_READER_NEEDED: &str = "network_reader.mekanism.needed";

/// `MekanismLang.NETWORK_READER_BUFFER`.
pub const NETWORK_READER_BUFFER: &str = "network_reader.mekanism.buffer";

/// `MekanismLang.NETWORK_READER_THROUGHPUT`.
pub const NETWORK_READER_THROUGHPUT: &str = "network_reader.mekanism.throughput";

/// `MekanismLang.NETWORK_READER_CAPACITY`.
pub const NETWORK_READER_CAPACITY: &str = "network_reader.mekanism.capacity";

/// `MekanismLang.NETWORK_READER_TEMPERATURE`.
pub const NETWORK_READER_TEMPERATURE: &str = "network_reader.mekanism.temperature";

/// `MekanismLang.NETWORK_READER_CONNECTED_SIDES`.
pub const NETWORK_READER_CONNECTED_SIDES: &str = "network_reader.mekanism.connected";

/// `MekanismLang.NO_NETWORK`.
pub const NO_NETWORK: &str = "network.mekanism.no_network";

/// `MekanismLang.CONFIG_CARD_GOT`: the card copied a block's settings.
pub const CONFIG_CARD_GOT: &str = "configuration_card.mekanism.got";

/// `MekanismLang.CONFIG_CARD_SET`: the card applied its settings.
pub const CONFIG_CARD_SET: &str = "configuration_card.mekanism.set";

/// `MekanismLang.CONFIG_CARD_UNEQUAL`: the card's settings are for another block.
pub const CONFIG_CARD_UNEQUAL: &str = "configuration_card.mekanism.unequal";

/// `MekanismLang.CONFIG_CARD_CLEARED`: sneak-use wiped the card.
pub const CONFIG_CARD_CLEARED: &str = "configuration_card.mekanism.cleared";

/// `MekanismLang.ROBIT`: a Robit's default name.
pub const ROBIT: &str = "robit.mekanism.robit";

/// `MekanismLang.FREE_RUNNER_NORMAL`.
pub const FREE_RUNNER_NORMAL: &str = "free_runner.mekanism.normal";

/// `MekanismLang.FREE_RUNNER_SAFETY`.
pub const FREE_RUNNER_SAFETY: &str = "free_runner.mekanism.safety";

/// `MekanismLang.FREE_RUNNER_DISABLED`.
pub const FREE_RUNNER_DISABLED: &str = "free_runner.mekanism.disabled";

/// `MekanismLang.JETPACK_NORMAL`.
pub const JETPACK_NORMAL: &str = "jetpack.mekanism.normal";

/// `MekanismLang.JETPACK_HOVER`.
pub const JETPACK_HOVER: &str = "jetpack.mekanism.hover";

/// `MekanismLang.JETPACK_VECTOR`.
pub const JETPACK_VECTOR: &str = "jetpack.mekanism.vector";

/// `MekanismLang.JETPACK_DISABLED`.
pub const JETPACK_DISABLED: &str = "jetpack.mekanism.disabled";

/// `MekanismLang.DEBUG_TITLE`.
pub const DEBUG_TITLE: &str = "constants.mekanism.debug_title";
