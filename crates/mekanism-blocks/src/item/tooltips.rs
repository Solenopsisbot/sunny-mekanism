// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The language keys a Mekanism block item's tooltip adds.
//!
//! A tooltip line is built from the item's components, so the key names *what* is shown and the
//! component supplies the amount: a fluid tank's line is `tooltip.mekanism.stored.fluid` with the
//! stack's `mekanism:fluids`, a bin's is `tooltip.mekanism.stored` with `mekanism:items`, and an
//! energy cube's is `tooltip.mekanism.stored_energy` with `mekanism:energy` (all package A9
//! descriptors). Keeping the keys here lets a client tooltip part stay a thin reader.

/// A kind of contents a Mekanism item stores and shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contents {
    /// Energy (`mekanism:energy`), shown as `tooltip.mekanism.stored_energy`.
    Energy,
    /// One chemical (`mekanism:chemicals`), shown as `tooltip.mekanism.stored.chemical`.
    Chemical,
    /// One fluid (`mekanism:fluids`), shown as `tooltip.mekanism.stored.fluid`.
    Fluid,
    /// Items (`mekanism:items`), shown as `tooltip.mekanism.stored`.
    Item,
}

impl Contents {
    /// The line's language key (`MekanismLang.STORED_ENERGY`, `STORED_CHEMICALS`, `STORED_FLUID`,
    /// `STORED`).
    pub const fn key(self) -> &'static str {
        match self {
            Self::Energy => STORED_ENERGY,
            Self::Chemical => STORED_CHEMICAL,
            Self::Fluid => STORED_FLUID,
            Self::Item => STORED,
        }
    }

    /// The component that carries these contents (`MekanismDataComponents.ATTACHED_*`).
    pub const fn component(self) -> &'static str {
        match self {
            Self::Energy => "mekanism:energy",
            Self::Chemical => "mekanism:chemicals",
            Self::Fluid => "mekanism:fluids",
            Self::Item => "mekanism:items",
        }
    }
}

/// `MekanismLang.STORED_ENERGY`.
pub const STORED_ENERGY: &str = "tooltip.mekanism.stored_energy";

/// `MekanismLang.STORED`: the amount a bin or another item-holding block holds.
pub const STORED: &str = "tooltip.mekanism.stored";

/// `MekanismLang.STORED_CHEMICALS`.
pub const STORED_CHEMICAL: &str = "tooltip.mekanism.stored.chemical";

/// `MekanismLang.STORED_FLUID`.
pub const STORED_FLUID: &str = "tooltip.mekanism.stored.fluid";

/// `MekanismLang.NO_FLUID_TOOLTIP`: an empty tank's line.
pub const NO_FLUID: &str = "tooltip.mekanism.no_fluid";

/// `MekanismLang.LOCKED`: a bin whose lock is set.
pub const LOCKED: &str = "tooltip.mekanism.locked";

/// `MekanismLang.BUCKET_MODE`: a fluid tank's bucket-mode line.
pub const BUCKET_MODE: &str = "tooltip.mekanism.bucket_mode";

/// `MekanismLang.FACTORY_TYPE`: the line naming a factory item's kind, formatted with
/// `FactoryType`'s own translation key (`factory.mekanism.<kind>`).
pub const FACTORY_TYPE: &str = "factory.mekanism.type";
