// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The generators' own block attributes (`mekanism.generators.common.block.attribute`).
//!
//! The module adds one: `AttributeStateFissionPortMode`, the `mode` property a fission reactor
//! port carries (input, waste output or coolant output). Everything else it uses is the core
//! mod's (`mekanism_blocks::attribute`).
//!
//! The port mode is a plain enum with Mekanism's serialized names, its translation key and its
//! colour; the attribute tells the block's state container to declare a `mode` property whose
//! default is `input`, as the Java class does through `fillBlockStateContainer` and
//! `getDefaultState`.

use crate::lang::GeneratorsLang;
use mekanism_api::text::EnumColor;
use mekanism_blocks::attribute::Attribute;
use mekanism_blocks::attribute::state::{AttributeState, StatePropertyDecl};

/// `AttributeStateFissionPortMode.FissionPortMode`: what a fission reactor port does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FissionPortMode {
    /// `input`: the port pushes fuel and coolant in.
    #[default]
    Input,
    /// `output_waste`: the port ejects the reactor's waste.
    OutputWaste,
    /// `output_coolant`: the port ejects the heated coolant.
    OutputCoolant,
}

impl FissionPortMode {
    /// `VALUES`, in declaration order.
    pub const ALL: [Self; 3] = [Self::Input, Self::OutputWaste, Self::OutputCoolant];

    /// The serialized name (`StringRepresentable.getSerializedName`), which is also the state
    /// property's value.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::OutputWaste => "output_waste",
            Self::OutputCoolant => "output_coolant",
        }
    }

    /// The mode `index` names, wrapping like `ByIdMap.continuous(..., WRAP)`.
    pub fn by_index(index: i32) -> Self {
        let len = Self::ALL.len() as i32;
        Self::ALL[index.rem_euclid(len) as usize]
    }

    /// The mode's ordinal (`ordinal`), which the stream codec writes.
    pub const fn ordinal(self) -> i32 {
        match self {
            Self::Input => 0,
            Self::OutputWaste => 1,
            Self::OutputCoolant => 2,
        }
    }

    /// The mode's name key (`GeneratorsLang.FISSION_PORT_MODE_*`).
    pub const fn lang(self) -> GeneratorsLang {
        match self {
            Self::Input => GeneratorsLang::FissionPortModeInput,
            Self::OutputWaste => GeneratorsLang::FissionPortModeOutputWaste,
            Self::OutputCoolant => GeneratorsLang::FissionPortModeOutputCoolant,
        }
    }

    /// The colour the name is drawn in.
    pub const fn color(self) -> EnumColor {
        match self {
            Self::Input => EnumColor::BrightGreen,
            Self::OutputWaste => EnumColor::Brown,
            Self::OutputCoolant => EnumColor::DarkAqua,
        }
    }

    /// `next`, wrapping (`IIncrementalEnum`).
    pub const fn next(self) -> Self {
        match self {
            Self::Input => Self::OutputWaste,
            Self::OutputWaste => Self::OutputCoolant,
            Self::OutputCoolant => Self::Input,
        }
    }
}

/// The state property's name (`EnumProperty.create("mode", …)`'s property name).
pub const FISSION_PORT_MODE_PROPERTY: &str = "mode";

/// `AttributeStateFissionPortMode`: the `mode` property of a fission reactor port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AttributeStateFissionPortMode;

impl AttributeStateFissionPortMode {
    /// The block-state values, in declaration order.
    pub const VALUES: [&'static str; 3] = ["input", "output_waste", "output_coolant"];

    /// The mode a block state's `mode` value names, defaulting to `input` when the string is not
    /// one of the three (vanilla refuses such a state, so this is a safety net).
    pub fn mode_of(value: Option<&str>) -> FissionPortMode {
        match value {
            Some("output_waste") => FissionPortMode::OutputWaste,
            Some("output_coolant") => FissionPortMode::OutputCoolant,
            _ => FissionPortMode::Input,
        }
    }
}

impl Attribute for AttributeStateFissionPortMode {}

impl AttributeState for AttributeStateFissionPortMode {
    fn properties(&self) -> Vec<StatePropertyDecl> {
        vec![StatePropertyDecl::enumeration(
            FISSION_PORT_MODE_PROPERTY,
            &Self::VALUES,
            FissionPortMode::Input.serialized_name(),
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_property_is_declared_with_input_as_its_default() {
        let declarations = AttributeStateFissionPortMode.properties();
        assert_eq!(declarations.len(), 1);
        let declaration = declarations[0];
        assert_eq!(declaration.name, "mode");
        assert_eq!(
            declaration.values,
            &["input", "output_waste", "output_coolant"]
        );
        assert_eq!(declaration.default, "input");
        // The default is the attribute's first mode, as `getDefaultState` sets `INPUT`.
        assert_eq!(
            declaration.default,
            FissionPortMode::default().serialized_name()
        );
    }

    #[test]
    fn modes_wrap_by_index_and_next() {
        assert_eq!(FissionPortMode::by_index(0), FissionPortMode::Input);
        assert_eq!(FissionPortMode::by_index(2), FissionPortMode::OutputCoolant);
        // `ByIdMap.continuous(..., WRAP)` wraps both ways.
        assert_eq!(FissionPortMode::by_index(3), FissionPortMode::Input);
        assert_eq!(
            FissionPortMode::by_index(-1),
            FissionPortMode::OutputCoolant
        );
        assert_eq!(FissionPortMode::Input.next(), FissionPortMode::OutputWaste);
        assert_eq!(
            FissionPortMode::OutputCoolant.next(),
            FissionPortMode::Input
        );
        assert_eq!(FissionPortMode::by_index(7).ordinal(), 1);
    }

    #[test]
    fn each_mode_has_its_own_name_key_and_colour() {
        assert_eq!(
            FissionPortMode::Input.lang().key(),
            "fission.mekanismgenerators.port_mode_input"
        );
        assert_eq!(FissionPortMode::OutputWaste.color(), EnumColor::Brown);
        assert_eq!(FissionPortMode::OutputCoolant.color(), EnumColor::DarkAqua);
        assert_eq!(
            AttributeStateFissionPortMode::mode_of(Some("output_waste")),
            FissionPortMode::OutputWaste
        );
        assert_eq!(
            AttributeStateFissionPortMode::mode_of(None),
            FissionPortMode::Input
        );
    }
}
