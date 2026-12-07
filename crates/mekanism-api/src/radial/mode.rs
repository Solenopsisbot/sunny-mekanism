// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Radial menu mode traits and basic/nested mode records (`mekanism.api.radial.mode`).

use crate::radial::AnyRadialData;
use crate::text::{EnumColor, LangEntry};
use mod_api::{Identifier, Text};
use std::fmt;
use std::sync::Arc;

/// Mode displayed as one slice in a radial menu (`mekanism.api.radial.mode.IRadialMode`).
pub trait RadialMode: Send + Sync {
    /// Display name for this slice.
    fn slice_name(&self) -> Text;

    /// Asset identifier of the icon on the GUI atlas for this slice.
    fn icon(&self) -> Identifier;

    /// Selection highlight color for this slice, if any.
    fn color(&self) -> Option<EnumColor> {
        None
    }
}

/// Extension of [`RadialMode`] for modes that may open a nested radial menu
/// (`mekanism.api.radial.mode.INestedRadialMode`).
pub trait INestedRadialMode: RadialMode {
    /// Nested radial data opened by selecting this slice, or `None` if this slice is a leaf.
    fn nested_data(&self) -> Option<&dyn AnyRadialData>;

    /// Returns `true` if [`Self::nested_data`] is `Some(_)`.
    fn has_nested_data(&self) -> bool {
        self.nested_data().is_some()
    }
}

/// Basic record implementation of [`RadialMode`] (`mekanism.api.radial.mode.BasicRadialMode`).
#[derive(Clone, Debug, PartialEq)]
pub struct BasicRadialMode {
    pub slice_name: Text,
    pub icon: Identifier,
    pub color: Option<EnumColor>,
}

impl BasicRadialMode {
    /// Creates a basic radial mode with optional selection color.
    pub fn new(slice_name: Text, icon: Identifier, color: Option<EnumColor>) -> Self {
        Self {
            slice_name,
            icon,
            color,
        }
    }

    /// Creates an uncolored basic radial mode.
    pub fn uncolored(slice_name: Text, icon: Identifier) -> Self {
        Self::new(slice_name, icon, None)
    }

    /// Creates a basic radial mode whose `slice_name` is translated and colored using `color`.
    pub fn from_lang(slice_name: &impl LangEntry, icon: Identifier, color: EnumColor) -> Self {
        Self::new(slice_name.translate_colored(color), icon, Some(color))
    }
}

impl RadialMode for BasicRadialMode {
    fn slice_name(&self) -> Text {
        self.slice_name.clone()
    }

    fn icon(&self) -> Identifier {
        self.icon.clone()
    }

    fn color(&self) -> Option<EnumColor> {
        self.color
    }
}

/// Record implementation of [`INestedRadialMode`] (`mekanism.api.radial.mode.NestedRadialMode`).
#[derive(Clone)]
pub struct NestedRadialMode {
    pub nested_data: Arc<dyn AnyRadialData>,
    pub slice_name: Text,
    pub icon: Identifier,
    pub color: Option<EnumColor>,
}

impl NestedRadialMode {
    /// Creates a nested radial mode with optional selection color.
    pub fn new(
        nested_data: Arc<dyn AnyRadialData>,
        slice_name: Text,
        icon: Identifier,
        color: Option<EnumColor>,
    ) -> Self {
        Self {
            nested_data,
            slice_name,
            icon,
            color,
        }
    }

    /// Creates an uncolored nested radial mode.
    pub fn uncolored(
        nested_data: Arc<dyn AnyRadialData>,
        slice_name: Text,
        icon: Identifier,
    ) -> Self {
        Self::new(nested_data, slice_name, icon, None)
    }

    /// Creates a nested radial mode whose `slice_name` is translated and colored using `color`.
    pub fn from_lang(
        nested_data: Arc<dyn AnyRadialData>,
        slice_name: &impl LangEntry,
        icon: Identifier,
        color: EnumColor,
    ) -> Self {
        Self::new(
            nested_data,
            slice_name.translate_colored(color),
            icon,
            Some(color),
        )
    }
}

impl RadialMode for NestedRadialMode {
    fn slice_name(&self) -> Text {
        self.slice_name.clone()
    }

    fn icon(&self) -> Identifier {
        self.icon.clone()
    }

    fn color(&self) -> Option<EnumColor> {
        self.color
    }
}

impl PartialEq for NestedRadialMode {
    fn eq(&self, other: &Self) -> bool {
        self.nested_data.identifier() == other.nested_data.identifier()
            && self.slice_name == other.slice_name
            && self.icon == other.icon
            && self.color == other.color
    }
}

impl fmt::Debug for NestedRadialMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NestedRadialMode")
            .field("nested_data", self.nested_data.identifier())
            .field("slice_name", &self.slice_name)
            .field("icon", &self.icon)
            .field("color", &self.color)
            .finish()
    }
}

impl INestedRadialMode for NestedRadialMode {
    fn nested_data(&self) -> Option<&dyn AnyRadialData> {
        Some(self.nested_data.as_ref())
    }

    fn has_nested_data(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radial::{EnumRadialData, RadialData};

    struct NestingRadial {
        id: Identifier,
        modes: Vec<NestedRadialMode>,
    }

    impl AnyRadialData for NestingRadial {
        fn identifier(&self) -> &Identifier {
            &self.id
        }
    }

    impl RadialData for NestingRadial {
        type Mode = NestedRadialMode;

        fn modes(&self) -> Vec<Self::Mode> {
            self.modes.clone()
        }
    }

    #[test]
    fn nested_radial_mode_partial_eq_and_radial_data_bound() {
        let icon_a = Identifier::parse("mekanism:icon_a").unwrap();
        let icon_b = Identifier::parse("mekanism:icon_b").unwrap();
        let child_a_id = Identifier::parse("mekanism:child_a").unwrap();
        let child_b_id = Identifier::parse("mekanism:child_b").unwrap();

        let leaf = BasicRadialMode::uncolored(Text::literal("leaf"), icon_a.clone());
        let child_a1: Arc<dyn AnyRadialData> = Arc::new(EnumRadialData::with_first_default(
            child_a_id.clone(),
            vec![leaf.clone()],
        ));
        let child_a2: Arc<dyn AnyRadialData> = Arc::new(EnumRadialData::with_first_default(
            child_a_id,
            vec![leaf.clone()],
        ));
        let child_b: Arc<dyn AnyRadialData> =
            Arc::new(EnumRadialData::with_first_default(child_b_id, vec![leaf]));

        let m1 = NestedRadialMode::new(
            child_a1,
            Text::literal("Sub"),
            icon_a.clone(),
            Some(EnumColor::Aqua),
        );
        let m2 = NestedRadialMode::new(
            child_a2,
            Text::literal("Sub"),
            icon_a.clone(),
            Some(EnumColor::Aqua),
        );
        let diff_id = NestedRadialMode::new(
            child_b,
            Text::literal("Sub"),
            icon_a.clone(),
            Some(EnumColor::Aqua),
        );
        let diff_name = NestedRadialMode::new(
            Arc::clone(&m1.nested_data),
            Text::literal("Other"),
            icon_a.clone(),
            Some(EnumColor::Aqua),
        );
        let diff_icon = NestedRadialMode::new(
            Arc::clone(&m1.nested_data),
            Text::literal("Sub"),
            icon_b,
            Some(EnumColor::Aqua),
        );
        let diff_color = NestedRadialMode::new(
            Arc::clone(&m1.nested_data),
            Text::literal("Sub"),
            icon_a,
            Some(EnumColor::Red),
        );

        assert_eq!(m1, m2);
        assert_ne!(m1, diff_id);
        assert_ne!(m1, diff_name);
        assert_ne!(m1, diff_icon);
        assert_ne!(m1, diff_color);

        let root = NestingRadial {
            id: Identifier::parse("mekanism:root").unwrap(),
            modes: vec![m1.clone(), diff_id.clone()],
        };
        let modes = root.modes();
        assert_eq!(root.index(&modes, &m2), Some(0));
        assert_eq!(root.index(&modes, &diff_id), Some(1));
    }
}
