// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TooltipUtils` (68 lines): the helper every Mekanism screen builds its tooltips with.
//!
//! Java's `Tooltip` wraps a list of components; `TooltipUtils.create` turns one, several or no
//! messages into one: none is no tooltip at all, one is that message, and several are joined with
//! vanilla's newline separator (`ComponentUtils.formatList(messages,
//! CommonComponents.NEW_LINE)`, `TooltipUtils.java:46-53`).
//!
//! A tooltip here is already a list of lines ([`Tooltip`]), so several messages need no join to
//! be drawn: the join only matters to a caller that wants one string, which is what
//! [`joined_lines`] is for.

use mekanism_gui::geometry::Tooltip;
use mod_api::Text;
use mod_api::text::TextContent;

use crate::lang;

/// Vanilla's tooltip line separator (`CommonComponents.NEW_LINE`).
pub const NEW_LINE: &str = "\n";

/// `TooltipUtils.BACK`: the back button's tooltip.
pub fn back() -> Option<Tooltip> {
    create(lang::BACK)
}

/// `TooltipUtils.create(ILangEntry)`: the tooltip for one language entry.
pub fn create(entry: &str) -> Option<Tooltip> {
    create_one(Some(Text::translate(entry, Vec::new())))
}

/// `TooltipUtils.create(@Nullable Component)`: no message is no tooltip.
pub fn create_one(message: Option<Text>) -> Option<Tooltip> {
    message.map(Tooltip::line)
}

/// `TooltipUtils.create(List<Component>)`: an empty list is no tooltip, one message is a one-line
/// tooltip, and several are a tooltip of those lines — which is what
/// `ComponentUtils.formatList`'s newline join amounts to once a tooltip is drawn.
pub fn create_lines(messages: Vec<Text>) -> Option<Tooltip> {
    if messages.is_empty() {
        return None;
    }
    Some(Tooltip::new(messages))
}

/// The join `ComponentUtils.formatList` performs, for a caller that needs one piece of text.
///
/// A translatable line contributes its key, because a mod cannot resolve a key: the game
/// translates the tooltip's lines when it draws them, and this string is only ever compared or
/// logged.
pub fn joined_lines(lines: &[Text]) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            out.push_str(NEW_LINE);
        }
        out.push_str(&match &line.content {
            TextContent::Literal(value) => value.clone(),
            TextContent::Translatable { key, .. } => key.clone(),
            // Everything else (a keybind, a score, a selector) is resolved by the game, never a
            // message a tooltip carries here.
            _ => String::new(),
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_message_is_no_tooltip_and_one_is_one_line() {
        // `TooltipUtils.create(@Nullable Component)` is `@Contract("null -> null")`.
        assert!(create_one(None).is_none());
        assert!(create_lines(Vec::new()).is_none());
        let tip = create_one(Some(Text::literal("hello"))).expect("one message");
        assert_eq!(tip.lines.len(), 1);
    }

    #[test]
    fn several_messages_are_several_lines_joined_by_a_newline() {
        // `TooltipUtils.create(List)` with two messages: `formatList` puts `NEW_LINE` between them.
        let tip = create_lines(vec![Text::literal("a"), Text::literal("b")]).expect("two messages");
        assert_eq!(tip.lines.len(), 2);
        assert_eq!(joined_lines(&tip.lines).as_deref(), Some("a\nb"));
        assert_eq!(joined_lines(&[]), None);
    }

    #[test]
    fn the_back_tooltip_uses_meis_back_key() {
        let tip = back().expect("a back tooltip");
        assert_eq!(tip.lines.len(), 1);
        assert_eq!(joined_lines(&tip.lines).as_deref(), Some(lang::BACK));
        assert_eq!(lang::BACK, "gui.mekanism.back");
    }
}
