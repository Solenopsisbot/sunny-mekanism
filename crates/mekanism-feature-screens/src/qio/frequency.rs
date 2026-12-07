// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The QIO frequency line and its tooltip, as `GuiQIOFilterHandler` and `GuiQIOItemViewer` draw
//! them.
//!
//! Both screens show the same two things: a line naming the frequency the block or item is on —
//! or the red "no frequency" line — and a tooltip with the network's stored item and type counts
//! against their capacities (`GuiQIOFilterHandler.java:50-79`, `GuiQIOItemViewer.java:100-118`).
//! Java's two static helpers take an `IQIOFrequencyHolder`; here the counts come from
//! [`FrequencyView`], because the frequency object itself is package E16's.

use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mod_api::Text;

use crate::format;
use crate::lang;

/// What the frequency line and its tooltip need: the frequency's name, if there is one, and the
/// network's counts.
pub trait FrequencyView: Send + Sync {
    /// The frequency's name (`QIOFrequency#getKey`), or `None` while there is no frequency.
    fn frequency_name(&self) -> Option<String>;

    /// How many items the network holds (`getTotalItemCount`).
    fn total_items(&self) -> i64;

    /// How many items it can hold (`getTotalItemCountCapacity`).
    fn item_capacity(&self) -> i64;

    /// How many distinct types it holds, ignoring empty ones (`getTotalItemTypes(true)`).
    fn total_types(&self) -> i32;

    /// How many distinct types it can hold (`getTotalItemTypeCapacity`).
    fn type_capacity(&self) -> i32;
}

/// `GuiQIOFilterHandler.getFrequencyText`: the line inside the screen's inner screen.
pub fn frequency_text(view: &dyn FrequencyView) -> Vec<Text> {
    match view.frequency_name() {
        None => vec![Text::translate(lang::NO_FREQUENCY, Vec::new())],
        Some(name) => vec![Text::translate(lang::FREQUENCY, vec![Text::literal(name)])],
    }
}

/// `GuiQIOFilterHandler.getFrequencyTooltip`: the stored counts, or nothing while there is no
/// frequency.
///
/// Java's `translateColored(EnumColor.GRAY, EnumColor.INDIGO, …)` draws the format grey and its
/// arguments indigo (the two are the colour atlas's text colours of the same names), which is
/// [`MekanismLang`]'s coloured translation with an indigo argument style.
pub fn frequency_tooltip(view: &dyn FrequencyView) -> Vec<Text> {
    if view.frequency_name().is_none() {
        return Vec::new();
    }
    // `MekanismLang.QIO_ITEMS_DETAIL` is `%1$s/%2$s`; both numbers are indigo.
    let counts = |entry: MekanismLang, first: String, second: String| {
        entry.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::from(EnumColor::Indigo),
                TextArg::from(first),
                TextArg::from(EnumColor::Indigo),
                TextArg::from(second),
            ],
        )
    };
    vec![
        counts(
            MekanismLang::QioItemsDetail,
            format::count(view.total_items()),
            format::count(view.item_capacity()),
        ),
        counts(
            MekanismLang::QioTypesDetail,
            format::count(i64::from(view.total_types())),
            format::count(i64::from(view.type_capacity())),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view with Mekanism's numbers filled in by a test.
    struct Fake {
        name: Option<&'static str>,
        items: i64,
        item_capacity: i64,
        types: i32,
        type_capacity: i32,
    }

    impl FrequencyView for Fake {
        fn frequency_name(&self) -> Option<String> {
            self.name.map(str::to_owned)
        }
        fn total_items(&self) -> i64 {
            self.items
        }
        fn item_capacity(&self) -> i64 {
            self.item_capacity
        }
        fn total_types(&self) -> i32 {
            self.types
        }
        fn type_capacity(&self) -> i32 {
            self.type_capacity
        }
    }

    fn empty() -> Fake {
        Fake {
            name: None,
            items: 0,
            item_capacity: 0,
            types: 0,
            type_capacity: 0,
        }
    }

    #[test]
    fn no_frequency_is_the_red_none_line_and_no_tooltip() {
        // `getFrequencyText` returns `List.of(NO_FREQUENCY)`; `getFrequencyTooltip` returns an
        // empty list, not a tooltip with zero counts.
        let view = empty();
        let text = frequency_text(&view);
        assert_eq!(text.len(), 1);
        assert!(frequency_tooltip(&view).is_empty());
    }

    #[test]
    fn a_frequency_line_names_it_and_the_tooltip_counts_the_network() {
        let view = Fake {
            name: Some("main"),
            items: 12_345,
            item_capacity: 1_000_000,
            types: 42,
            type_capacity: 1000,
        };
        assert_eq!(frequency_text(&view).len(), 1);
        // Two lines: items then types, each with both numbers formatted (`TextUtils.format`).
        let tooltip = frequency_tooltip(&view);
        assert_eq!(tooltip.len(), 2);
        assert_eq!(lang::QIO_ITEMS_DETAIL, "qio.mekanism.items_detail");
        assert_eq!(lang::QIO_TYPES_DETAIL, "qio.mekanism.types_detail");
    }

    #[test]
    fn the_tooltips_format_is_grey_and_its_numbers_are_indigo() {
        // `translateColored(EnumColor.GRAY, EnumColor.INDIGO, a, b)`: `EnumColor.java:37`'s GRAY
        // is 0xCFCFCF and its INDIGO 0x559EFF, and the colour applies to the whole translation,
        // the argument styles to the two numbers inside it.
        let view = Fake {
            name: Some("main"),
            items: 12_345,
            item_capacity: 1_000_000,
            types: 42,
            type_capacity: 1000,
        };
        let tooltip = frequency_tooltip(&view);
        let items = &tooltip[0];
        assert_eq!(items.style.color.as_deref(), Some("#CFCFCF"));
        let mod_api::text::TextContent::Translatable { key, arguments, .. } = &items.content else {
            panic!("the item line is a translation: {items:?}");
        };
        assert_eq!(key, lang::QIO_ITEMS_DETAIL);
        assert_eq!(arguments.len(), 2);
        for argument in arguments {
            assert_eq!(argument.style.color.as_deref(), Some("#559EFF"));
        }
        // `TextUtils.format`: 12,345 of 1,000,000 or 1M — the count is formatted, not raw.
        assert_ne!(
            arguments[0].content,
            mod_api::text::TextContent::Literal(String::from("12345"))
        );
        let types = &tooltip[1];
        assert_eq!(types.style.color.as_deref(), Some("#CFCFCF"));
    }
}
