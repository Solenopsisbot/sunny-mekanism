// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The search aliases Mekanism registers with a viewer (`mekanism.client.recipe_viewer.alias`).
//!
//! JEI and EMI let a mod name an item something else, so a player who searches for "Backpack" finds
//! Mekanism's personal chest. `MekanismAliases` is the vocabulary: 110 lang keys and the words they
//! add, kept here with Mekanism's exact paths and spellings so its `alias.mekanism.*` translations
//! load unchanged.
//!
//! What is ported is the vocabulary. `MekanismAliasMapping`, `AdditionsAliases`,
//! `AdditionsAliasMapping`, `ToolsAliases`, `ToolsAliasMapping`, `GeneratorsAliases`,
//! `GeneratorsAliasMapping`, and `RVAliasHelper` — which item and tag gets which aliases — end in
//! JEI's and EMI's own alias sinks. Sunrise's panel search matches item names only and has no
//! third-party alias/viewer plugin registration (`GAP(B12)`, `docs/gaps/port-p69.md`). Optional
//! third-party integrations (JEI, EMI, CraftTweaker, ProjectE, FramedBlocks, Jade/TOP/WTHIT
//! `LookingAt*`, ComputerCraft/OpenComputers `Computer*`, Recipe Stages, Curios, and Additions
//! voice) are explicitly unimplemented under `GAP(B12)` rather than faked.

/// One alias: the path its lang key is built from and the word it adds
/// (`MekanismAliases`'s `path` and `alias`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alias {
    /// The path Java passes to `Mekanism.rl(path)` (`bin.drawer`, `transmission/…`).
    pub path: &'static str,
    /// The word the alias adds (`Backpack`).
    pub alias: &'static str,
}

impl Alias {
    /// An alias with this path and word.
    pub const fn new(path: &'static str, alias: &'static str) -> Self {
        Self { path, alias }
    }

    /// The alias's translation key: `Mekanism.rl(path).toLanguageKey("alias")`, which is
    /// `alias.mekanism.<path with '/' as '.'>` (`alias.mekanism.bin.drawer`).
    pub fn key(self) -> String {
        format!("alias.mekanism.{}", self.path.replace('/', "."))
    }
}

/// Every alias Mekanism declares, in its declaration order (`MekanismAliases`).
pub const ALIASES: [Alias; 110] = [
    Alias::new("bin.drawer", "Drawer"),
    Alias::new("chunk_loader", "Chunk Loader"),
    Alias::new("item_charger", "Item Charger"),
    Alias::new("personal_storage.backpack", "Backpack"),
    Alias::new("redstone_control", "Redstone Control"),
    Alias::new("round_robin", "Round-Robin"),
    Alias::new("tag_converter", "Tag Converter"),
    Alias::new("block.bronze", "Bronze Block"),
    Alias::new("block.charcoal", "Charcoal Block"),
    Alias::new("block.steel", "Steel Block"),
    Alias::new("block.fluorite", "Fluorite Block"),
    Alias::new("canteen.edible", "Edible"),
    Alias::new("canteen.storage", "Food Storage"),
    Alias::new("crafting.portable", "Portable Crafting Table"),
    Alias::new("crafting.pattern", "Crafting Pattern"),
    Alias::new("crafting.auto", "Auto-Crafter"),
    Alias::new("flight", "Flight"),
    Alias::new("flight.creative", "Creative Flight"),
    Alias::new("ethene.ethylene", "Ethylene"),
    Alias::new("machine.smelting", "Smelting"),
    Alias::new("machine.enriching", "Enriching"),
    Alias::new("machine.crushing", "Crushing"),
    Alias::new("machine.compressing", "Compressing"),
    Alias::new("machine.combining", "Combining"),
    Alias::new("machine.purifying", "Purifying"),
    Alias::new("machine.injecting", "Injecting"),
    Alias::new("machine.infusing", "Infusing"),
    Alias::new("machine.sawing", "Sawing"),
    Alias::new("plenisher.placer", "Fluid Placer"),
    Alias::new("plenisher.reverse", "Reverse Pump"),
    Alias::new("rotary.decondensentrator", "Rotary Decondensentrator"),
    Alias::new("rotary.chemical_to_fluid", "Chemical To Fluid"),
    Alias::new("rotary.gas_to_fluid", "Gas To Fluid"),
    Alias::new("rotary.fluid_to_chemical", "Fluid To Chemical"),
    Alias::new("rotary.fluid_to_gas", "Fluid To Gas"),
    Alias::new("qe.tesseract", "Tesseract"),
    Alias::new("qe.ender.tank", "Ender Tank"),
    Alias::new("free_runner.long_fall", "Long Fall Boots"),
    Alias::new("free_runner.fall_protection", "Fall Protection"),
    Alias::new("auto_step", "Auto-Step"),
    Alias::new("step_assist", "Step Assist"),
    Alias::new("radiation_protection", "Radiation Protection"),
    Alias::new("mekasuit", "Power Armor"),
    Alias::new("tool.multi", "Multi-Tool"),
    Alias::new("tool.axe", "Axe"),
    Alias::new("tool.hoe", "Hoe"),
    Alias::new("tool.pickaxe", "Pickaxe"),
    Alias::new("tool.shovel", "Shovel"),
    Alias::new("tool.sword", "Sword"),
    Alias::new("tool.weapon", "Weapon"),
    Alias::new("tool.hammer", "Hammer"),
    Alias::new("tool.diagnostic", "Diagnostic Tool"),
    Alias::new("tool.wrench", "Wrench"),
    Alias::new("storage.portable", "Portable Storage"),
    Alias::new("storage.energy", "Energy Storage"),
    Alias::new("storage.energy.battery", "Battery"),
    Alias::new("storage.fluid", "Fluid Storage"),
    Alias::new("storage.item", "Item Storage"),
    Alias::new("storage.chemical", "Chemical Storage"),
    Alias::new("storage.gas", "Gas Storage"),
    Alias::new("storage.infuse_type", "Infuse Type Storage"),
    Alias::new("storage.infusion", "Infusion Storage"),
    Alias::new("storage.pigment", "Pigment Storage"),
    Alias::new("storage.slurry", "Slurry Storage"),
    Alias::new("transfer.energy", "Energy Transfer"),
    Alias::new("transfer.energy.throughput", "Energy Throughput"),
    Alias::new("transfer.heat", "Heat Transfer"),
    Alias::new("transfer.fluid", "Fluid Transfer"),
    Alias::new("transfer.item", "Item Transfer"),
    Alias::new("transfer.chemical", "Chemical Transfer"),
    Alias::new("transfer.gas", "Gas Transfer"),
    Alias::new("transfer.infuse_type", "Infuse Type Transfer"),
    Alias::new("transfer.infusion", "Infusion Transfer"),
    Alias::new("transfer.pigment", "Pigment Transfer"),
    Alias::new("transfer.slurry", "Slurry Transfer"),
    Alias::new("transmitter", "Transmitter"),
    Alias::new("transmitter.conduit", "Conduit"),
    Alias::new("transmitter.pipe", "Pipe"),
    Alias::new("transmitter.tube", "Tube"),
    Alias::new("storage.trash", "Trashcan"),
    Alias::new("storage.void", "Void's Input"),
    Alias::new("qio.full", "Quantum Item Orchestration"),
    Alias::new("qio.drive.cell", "Item Cell"),
    Alias::new("qio.drive.disk", "Item Disk"),
    Alias::new("qio.adapter.emitter", "QIO Level Emitter"),
    Alias::new("qio.dashboard.terminal", "QIO Crafting Terminal"),
    Alias::new("qio.dashboard.grid", "QIO Crafting Grid"),
    Alias::new("qio.dashboard.wireless", "Wireless QIO Crafting Terminal"),
    Alias::new("qio.drive.bay", "QIO Drive Bay"),
    Alias::new("upgrade.augment", "Augment"),
    Alias::new("upgrade.overclock", "Overclocker"),
    Alias::new("upgrade.muffler", "Sound Muffler"),
    Alias::new("upgrade.hole_filler", "Hole Filler"),
    Alias::new("upgrade.experience", "Experience Gatherer"),
    Alias::new("installer.factory", "Factory Installer"),
    Alias::new("installer.upgrade", "Machine Upgrade"),
    Alias::new("unit.installer", "Unit Installer"),
    Alias::new("unit.installer.module", "Module Installer"),
    Alias::new("unit.damage", "Damage"),
    Alias::new("unit.feeder", "Auto-Feeder"),
    Alias::new("unit.aoe", "AOE"),
    Alias::new("unit.aoe.long", "Area of Effect"),
    Alias::new("unit.speed.dig", "Dig Speed"),
    Alias::new("unit.speed.hydrostatic", "Swim Speed"),
    Alias::new("multiblock.boiler", "Boiler Multiblock Component"),
    Alias::new(
        "multiblock.evaporation",
        "Thermal Evaporation Plant Multiblock Component",
    ),
    Alias::new("multiblock.matrix", "Induction Matrix Multiblock Component"),
    Alias::new("multiblock.sps", "SPS Multiblock Component"),
    Alias::new(
        "multiblock.sps.full",
        "Supercritical Phase Shifter Multiblock Component",
    ),
    Alias::new("multiblock.tank", "Dynamic Tank Multiblock Component"),
];

/// The alias with this path (`MekanismAliases.BIN_DRAWER`'s `bin.drawer`), if there is one.
pub fn by_path(path: &str) -> Option<&'static Alias> {
    ALIASES.iter().find(|alias| alias.path == path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `MekanismAliases` declares 110 aliases, and no path repeats.
    #[test]
    fn every_alias_is_declared_once() {
        assert_eq!(ALIASES.len(), 110);
        let mut paths: Vec<_> = ALIASES.iter().map(|alias| alias.path).collect();
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), ALIASES.len());
    }

    /// A path with dots stays dotted, so the key is `alias.mekanism.<path>` (`Mekanism.rl(path)`'s
    /// `toLanguageKey("alias")`).
    #[test]
    fn an_alias_key_is_the_path_under_the_alias_prefix() {
        assert_eq!(
            by_path("bin.drawer").unwrap().key(),
            "alias.mekanism.bin.drawer"
        );
        assert_eq!(
            by_path("qio.dashboard.wireless").unwrap().alias,
            "Wireless QIO Crafting Terminal"
        );
        assert_eq!(
            by_path("multiblock.evaporation").unwrap().key(),
            "alias.mekanism.multiblock.evaporation"
        );
        assert!(by_path("nothing").is_none());
    }

    /// The words are Mekanism's own: its `assets/mekanism/lang/en_us.json` carries them under the
    /// keys [`Alias::key`] builds.
    #[test]
    fn an_alias_adds_mekanisms_word() {
        assert_eq!(
            by_path("personal_storage.backpack").unwrap().alias,
            "Backpack"
        );
        assert_eq!(by_path("storage.void").unwrap().alias, "Void's Input");
        assert_eq!(by_path("mekasuit").unwrap().alias, "Power Armor");
    }
}
