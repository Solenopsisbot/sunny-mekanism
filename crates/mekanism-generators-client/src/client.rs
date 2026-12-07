// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The generators mod's own client entry point (`GeneratorsClient`, 19 Java lines) and its colour
//! atlas (`GeneratorsSpecialColors`, 14).
//!
//! `GeneratorsClient` registers two things with NeoForge's mod container: a configuration screen
//! (`IConfigScreenFactory` → vanilla's `ConfigurationScreen`) and the mod list's display info
//! (`ModDisplayInfo` → `MekanismModDisplayInfo`). Neither is a mod API hook: a Sunrise mod's config
//! screen is its `settings` Part's, and the mod list reads the mod's own name. What survives is the
//! data: the name key, and the pack description the mod's `neoforge.mods.toml` carries.
//!
//! `GeneratorsSpecialColors` is the generators' own `ColorAtlas`: the atlas image
//! (`textures/colormap/gui_objects.png` inside the generators assets, parsed at the block atlas'
//! stitch) and the two entries it registers. Package F2b's fusion reactor draws both; nothing in this
//! package's screens does.

/// The mod's id (`MekanismGenerators.MODID`).
pub const MOD_ID: &str = "mekanismgenerators";

/// The mod list's name (`GeneratorsLang.MEKANISM_GENERATORS`,
/// `constants.mekanismgenerators.mod_name`).
pub const DISPLAY_NAME_KEY: &str = "constants.mekanismgenerators.mod_name";

/// The mod's description (`GeneratorsLang.PACK_DESCRIPTION`,
/// `constants.mekanismgenerators.pack_description`).
pub const PACK_DESCRIPTION_KEY: &str = "constants.mekanismgenerators.pack_description";

/// The generators' colour atlas (`GeneratorsSpecialColors.GUI_OBJECTS`, `new ColorAtlas("generators_gui_objects")`).
///
/// Java parses it from `MekanismGenerators.rl("textures/colormap/gui_objects.png")` when the block
/// atlas is stitched; a Sunrise mod declares its atlas through the client's atlas parts, so what this
/// crate keeps is the name and the entries.
pub const GUI_OBJECTS_ATLAS: &str = "generators_gui_objects";

/// One entry of the generators' colour atlas (`ColorRegistryObject`), in registration order: the
/// entry's pixel is its ordinal in this list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialColour {
    /// `GeneratorsSpecialColors.TAB_MULTIBLOCK_HEAT`: the fusion reactor's heat tab.
    TabMultiblockHeat,
    /// `GeneratorsSpecialColors.TAB_MULTIBLOCK_FUEL`: the fusion reactor's fuel tab.
    TabMultiblockFuel,
}

impl SpecialColour {
    /// Every entry, in declaration order.
    pub const ALL: [Self; 2] = [Self::TabMultiblockHeat, Self::TabMultiblockFuel];

    /// The entry's pixel in `gui_objects.png` (`ColorAtlas`'s registration order).
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The entry's colour before the atlas overrides it: `ColorAtlas.register()` with no colour, so
    /// vanilla's white.
    pub const fn default_argb(self) -> u32 {
        0xFFFF_FFFF
    }
}
