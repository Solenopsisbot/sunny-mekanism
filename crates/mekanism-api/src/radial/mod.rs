// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Radial menu data abstractions and built-in enum/boolean implementations (`mekanism.api.radial`).

pub mod mode;

use crate::math::get_by_index_mod;
use mod_api::Identifier;
use mode::{BasicRadialMode, INestedRadialMode, RadialMode};
use std::any::Any;
use std::fmt;

/// Object-safe view of a [`RadialData`] tree node, used where Java uses `RadialData<?>`.
pub trait AnyRadialData: Send + Sync {
    /// Unique identifier for this radial data node within its radial tree level.
    fn identifier(&self) -> &Identifier;

    /// Tries to encode an erased mode to its integer network representation, returning `-1` if the
    /// type does not match or has no network representation.
    fn try_network_representation(&self, mode: &dyn Any) -> i32 {
        let _ = mode;
        -1
    }

    /// Looks up a child nested radial data node by its identifier.
    fn child_by_identifier(&self, identifier: &Identifier) -> Option<&dyn AnyRadialData> {
        let _ = identifier;
        None
    }
}

/// Typed abstraction providing modes, default selection, and network encoding for a radial menu
/// (`mekanism.api.radial.RadialData`).
pub trait RadialData: AnyRadialData {
    /// Concrete mode type exposed by this radial menu.
    type Mode: RadialMode + PartialEq + 'static;

    /// Returns the list of currently available modes.
    fn modes(&self) -> Vec<Self::Mode>;

    /// Returns the default fallback mode from `modes`, or `None` if there is no default.
    fn default_mode(&self, _modes: &[Self::Mode]) -> Option<Self::Mode> {
        None
    }

    /// Returns the index of `mode` in `modes`, or `None` if absent.
    fn index(&self, modes: &[Self::Mode], mode: &Self::Mode) -> Option<usize> {
        modes.iter().position(|m| m == mode)
    }

    /// Helper matching `RadialData#indexNullable` (returns `None` when `mode` is `None`).
    fn index_option(&self, modes: &[Self::Mode], mode: Option<&Self::Mode>) -> Option<usize> {
        mode.and_then(|m| self.index(modes, m))
    }

    /// Encodes `mode` as an integer network representation, or `-1` if unsupported.
    fn network_representation(&self, _mode: &Self::Mode) -> i32 {
        -1
    }

    /// Decodes a mode from its integer network representation.
    fn mode_from_network_representation(&self, _repr: i32) -> Option<Self::Mode> {
        None
    }
}

/// Pairing of two radial modes representing `false` and `true`
/// (`IRadialDataHelper.BooleanRadialModes`).
#[derive(Clone, Debug, PartialEq)]
pub struct BooleanRadialModes<M = BasicRadialMode> {
    pub false_mode: M,
    pub true_mode: M,
}

impl<M> BooleanRadialModes<M> {
    /// Creates a boolean radial mode pair.
    pub fn new(false_mode: M, true_mode: M) -> Self {
        Self {
            false_mode,
            true_mode,
        }
    }

    /// Returns `true_mode` when `value` is `true`, otherwise `false_mode`.
    pub fn get(&self, value: bool) -> &M {
        if value {
            &self.true_mode
        } else {
            &self.false_mode
        }
    }
}

/// Enum-backed [`RadialData`] (`EnumRadialData` / `IRadialDataHelper#dataForEnum`).
#[derive(Clone, Debug)]
pub struct EnumRadialData<M> {
    identifier: Identifier,
    modes: Vec<M>,
    default_mode: Option<M>,
}

impl<M: RadialMode + Clone + PartialEq + 'static> EnumRadialData<M> {
    /// Creates enum radial data with an explicit `default_mode`.
    pub fn new(identifier: Identifier, modes: Vec<M>, default_mode: M) -> Self {
        Self {
            identifier,
            modes,
            default_mode: Some(default_mode),
        }
    }

    /// Creates enum radial data defaulting to the first mode in `modes`.
    pub fn with_first_default(identifier: Identifier, modes: Vec<M>) -> Self {
        let default_mode = modes.first().cloned();
        Self {
            identifier,
            modes,
            default_mode,
        }
    }
}

impl<M: PartialEq> PartialEq for EnumRadialData<M> {
    fn eq(&self, other: &Self) -> bool {
        self.identifier == other.identifier
    }
}

impl<M: PartialEq> Eq for EnumRadialData<M> {}

impl<M: RadialMode + Clone + PartialEq + 'static> AnyRadialData for EnumRadialData<M> {
    fn identifier(&self) -> &Identifier {
        &self.identifier
    }

    fn try_network_representation(&self, mode: &dyn Any) -> i32 {
        match mode.downcast_ref::<M>() {
            Some(m) => self.network_representation(m),
            None => 0,
        }
    }
}

impl<M: RadialMode + Clone + PartialEq + 'static> RadialData for EnumRadialData<M> {
    type Mode = M;

    fn modes(&self) -> Vec<Self::Mode> {
        self.modes.clone()
    }

    fn default_mode(&self, _modes: &[Self::Mode]) -> Option<Self::Mode> {
        self.default_mode.clone()
    }

    fn network_representation(&self, mode: &Self::Mode) -> i32 {
        self.modes
            .iter()
            .position(|m| m == mode)
            .map_or(-1, |idx| idx as i32)
    }

    fn mode_from_network_representation(&self, repr: i32) -> Option<Self::Mode> {
        if self.modes.is_empty() {
            None
        } else {
            Some(get_by_index_mod(&self.modes, repr).clone())
        }
    }
}

/// Error returned when building [`TruncatedEnumRadialData`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TruncatedRadialError {
    ZeroAccessibleValues,
    AccessibleExceedsTotal {
        accessible: usize,
        total: usize,
    },
    DefaultOutOfRange {
        default_index: usize,
        accessible: usize,
    },
}

impl fmt::Display for TruncatedRadialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroAccessibleValues => f.write_str(
                "Invalid accessible_values, there must be at least one mode that is accessible.",
            ),
            Self::AccessibleExceedsTotal { accessible, total } => write!(
                f,
                "accessible_values ({accessible}) exceeds total modes ({total})"
            ),
            Self::DefaultOutOfRange {
                default_index,
                accessible,
            } => write!(
                f,
                "Invalid default index {default_index} for {accessible} accessible values"
            ),
        }
    }
}

impl std::error::Error for TruncatedRadialError {}

/// Truncated prefix of an enum's modes (`TruncatedEnumRadialData` / `IRadialDataHelper#dataForTruncated`).
#[derive(Clone, Debug)]
pub struct TruncatedEnumRadialData<M> {
    identifier: Identifier,
    modes: Vec<M>,
    default_mode: M,
}

impl<M: RadialMode + Clone + PartialEq + 'static> TruncatedEnumRadialData<M> {
    /// Builds truncated radial data over the first `accessible_values` elements of `all_modes`.
    pub fn new(
        identifier: Identifier,
        all_modes: &[M],
        accessible_values: usize,
        default_mode: M,
    ) -> Result<Self, TruncatedRadialError> {
        if accessible_values == 0 {
            return Err(TruncatedRadialError::ZeroAccessibleValues);
        }
        if all_modes.len() < accessible_values {
            return Err(TruncatedRadialError::AccessibleExceedsTotal {
                accessible: accessible_values,
                total: all_modes.len(),
            });
        }
        let default_index = all_modes
            .iter()
            .position(|m| m == &default_mode)
            .unwrap_or(usize::MAX);
        if default_index >= accessible_values {
            return Err(TruncatedRadialError::DefaultOutOfRange {
                default_index,
                accessible: accessible_values,
            });
        }
        Ok(Self {
            identifier,
            modes: all_modes[..accessible_values].to_vec(),
            default_mode,
        })
    }
}

impl<M: RadialMode + Clone + PartialEq + 'static> AnyRadialData for TruncatedEnumRadialData<M> {
    fn identifier(&self) -> &Identifier {
        &self.identifier
    }

    fn try_network_representation(&self, mode: &dyn Any) -> i32 {
        match mode.downcast_ref::<M>() {
            Some(m) => self.network_representation(m),
            None => 0,
        }
    }
}

impl<M: RadialMode + Clone + PartialEq + 'static> RadialData for TruncatedEnumRadialData<M> {
    type Mode = M;

    fn modes(&self) -> Vec<Self::Mode> {
        self.modes.clone()
    }

    fn default_mode(&self, _modes: &[Self::Mode]) -> Option<Self::Mode> {
        Some(self.default_mode.clone())
    }

    fn network_representation(&self, mode: &Self::Mode) -> i32 {
        self.modes
            .iter()
            .position(|m| m == mode)
            .map_or(-1, |idx| idx as i32)
    }

    fn mode_from_network_representation(&self, repr: i32) -> Option<Self::Mode> {
        usize::try_from(repr)
            .ok()
            .and_then(|idx| self.modes.get(idx).cloned())
    }
}

/// Boolean-backed [`RadialData`] (`BooleanRadialData` / `IRadialDataHelper#booleanBasedData`).
#[derive(Clone, Debug)]
pub struct BooleanRadialData<M = BasicRadialMode> {
    identifier: Identifier,
    raw_modes: BooleanRadialModes<M>,
    default_value: bool,
}

impl<M: RadialMode + Clone + PartialEq + 'static> BooleanRadialData<M> {
    /// Creates boolean radial data with `default_value`.
    pub fn new(
        identifier: Identifier,
        raw_modes: BooleanRadialModes<M>,
        default_value: bool,
    ) -> Self {
        Self {
            identifier,
            raw_modes,
            default_value,
        }
    }

    /// Creates boolean radial data defaulting to `false`.
    pub fn default_false(identifier: Identifier, raw_modes: BooleanRadialModes<M>) -> Self {
        Self::new(identifier, raw_modes, false)
    }
}

impl<M: RadialMode + Clone + PartialEq + 'static> AnyRadialData for BooleanRadialData<M> {
    fn identifier(&self) -> &Identifier {
        &self.identifier
    }

    fn try_network_representation(&self, mode: &dyn Any) -> i32 {
        match mode.downcast_ref::<M>() {
            Some(m) => self.network_representation(m),
            None => -1,
        }
    }
}

impl<M: RadialMode + Clone + PartialEq + 'static> RadialData for BooleanRadialData<M> {
    type Mode = M;

    fn modes(&self) -> Vec<Self::Mode> {
        vec![
            self.raw_modes.false_mode.clone(),
            self.raw_modes.true_mode.clone(),
        ]
    }

    fn default_mode(&self, _modes: &[Self::Mode]) -> Option<Self::Mode> {
        Some(self.raw_modes.get(self.default_value).clone())
    }

    fn network_representation(&self, mode: &Self::Mode) -> i32 {
        if mode == &self.raw_modes.false_mode {
            0
        } else if mode == &self.raw_modes.true_mode {
            1
        } else {
            -1
        }
    }

    fn mode_from_network_representation(&self, repr: i32) -> Option<Self::Mode> {
        match repr {
            0 => Some(self.raw_modes.false_mode.clone()),
            1 => Some(self.raw_modes.true_mode.clone()),
            _ => None,
        }
    }
}

/// Finds a nested radial mode whose child [`AnyRadialData`] matches `identifier`
/// (`RadialData#fromIdentifier`).
pub fn find_nested_by_identifier<'a, M: INestedRadialMode>(
    modes: &'a [M],
    identifier: &Identifier,
) -> Option<&'a M> {
    modes.iter().find(|mode| {
        mode.has_nested_data()
            && mode
                .nested_data()
                .is_some_and(|nested| nested.identifier() == identifier)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{ApiLang, EnumColor};
    use mode::NestedRadialMode;
    use std::sync::Arc;

    #[test]
    fn boolean_and_truncated_radial_data() {
        let off = BasicRadialMode::from_lang(
            &ApiLang::FalseLower,
            Identifier::parse("mekanism:textures/gui/radial/off.png").unwrap(),
            EnumColor::Red,
        );
        let on = BasicRadialMode::from_lang(
            &ApiLang::TrueLower,
            Identifier::parse("mekanism:textures/gui/radial/on.png").unwrap(),
            EnumColor::BrightGreen,
        );
        let id = Identifier::parse("mekanism:toggle").unwrap();
        let data = BooleanRadialData::default_false(
            id.clone(),
            BooleanRadialModes::new(off.clone(), on.clone()),
        );

        let modes = data.modes();
        assert_eq!(modes.len(), 2);
        assert_eq!(data.default_mode(&modes), Some(off.clone()));
        assert_eq!(data.network_representation(&off), 0);
        assert_eq!(data.network_representation(&on), 1);
        assert_eq!(data.mode_from_network_representation(0), Some(off.clone()));
        assert_eq!(data.mode_from_network_representation(1), Some(on.clone()));
        assert_eq!(data.mode_from_network_representation(2), None);

        // Truncated enum radial data
        let third = BasicRadialMode::uncolored(
            mod_api::Text::literal("Third"),
            Identifier::parse("mekanism:textures/gui/radial/third.png").unwrap(),
        );
        let all = vec![off.clone(), on.clone(), third.clone()];
        let trunc = TruncatedEnumRadialData::new(id.clone(), &all, 2, on.clone()).unwrap();
        assert_eq!(trunc.modes().len(), 2);
        assert_eq!(trunc.network_representation(&third), -1);
        assert_eq!(trunc.mode_from_network_representation(2), None);
        assert!(TruncatedEnumRadialData::new(id, &all, 2, third).is_err());

        // Nested lookup
        let nested_id = Identifier::parse("mekanism:nested_toggle").unwrap();
        let child = Arc::new(BooleanRadialData::default_false(
            nested_id.clone(),
            BooleanRadialModes::new(off, on),
        ));
        let nested_mode = NestedRadialMode::uncolored(
            child,
            mod_api::Text::literal("Submenu"),
            Identifier::parse("mekanism:textures/gui/radial/sub.png").unwrap(),
        );
        assert!(nested_mode.has_nested_data());
        assert!(find_nested_by_identifier(&[nested_mode], &nested_id).is_some());
    }
}
