// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Character-level text-field validators (`mekanism.common.util.text.InputValidator`).

/// Character predicate matching `InputValidator.ALL` (accepts every Unicode scalar value).
pub const fn all(_c: char) -> bool {
    true
}

/// ASCII digits `'0'..='9'` (`InputValidator.DIGIT`).
pub const fn digit(c: char) -> bool {
    c.is_ascii_digit()
}

/// ASCII digits or `'-'` (`InputValidator.DIGIT_OR_NEGATIVE`).
pub const fn digit_or_negative(c: char) -> bool {
    digit(c) || c == '-'
}

/// ASCII letters `'a'..='z'` or `'A'..='Z'` (`InputValidator.LETTER`).
pub const fn letter(c: char) -> bool {
    c.is_ascii_alphabetic()
}

/// ASCII letters or digits (`InputValidator.LETTER_OR_DIGIT`).
pub const fn letter_or_digit(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// Minecraft username characters (`a-z`, `A-Z`, `0-9`, `_`) (`InputValidator.USERNAME`).
pub const fn username(c: char) -> bool {
    letter_or_digit(c) || c == '_'
}

/// Valid `Identifier` namespace character (`a-z`, `0-9`, `_`, `-`, `.`)
/// (`InputValidator.RL_NAMESPACE` / `Identifier.validNamespaceChar`).
pub const fn rl_namespace(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.')
}

/// Valid `Identifier` path character (`a-z`, `0-9`, `_`, `-`, `.`, `/`)
/// (`InputValidator.RL_PATH` / `Identifier.validPathChar`).
pub const fn rl_path(c: char) -> bool {
    rl_namespace(c) || c == '/'
}

/// Valid `Identifier` character (`a-z`, `0-9`, `_`, `-`, `.`, `/`, `:`)
/// (`InputValidator.RESOURCE_LOCATION` / `Identifier.isAllowedInIdentifier`).
pub const fn resource_location(c: char) -> bool {
    rl_path(c) || c == ':'
}

/// ASCII digits or `'.'` (`InputValidator.DECIMAL`).
pub const fn decimal(c: char) -> bool {
    digit(c) || c == '.'
}

/// Mekanism filter wildcard characters (`'*'`, `'#'`, `'?'`) (`InputValidator.WILDCARD_CHARS`).
pub const fn wildcard_char(c: char) -> bool {
    matches!(c, '*' | '#' | '?')
}

/// Punctuation characters allowed in Mekanism frequency names (`InputValidator.FREQUENCY_CHARS`).
pub const fn frequency_char(c: char) -> bool {
    matches!(
        c,
        '-' | ' '
            | '|'
            | '\''
            | '"'
            | '_'
            | '+'
            | ':'
            | '('
            | ')'
            | '?'
            | '!'
            | '/'
            | '@'
            | '$'
            | '`'
            | '~'
            | ','
            | '.'
            | '#'
    )
}

/// Builds a predicate matching a single character (`InputValidator.from(char)`).
pub fn from_char(target: char) -> impl Fn(char) -> bool {
    move |c| c == target
}

/// Builds a predicate matching any character in `chars` (`InputValidator.from(char...)`).
pub fn from_chars(chars: &'static [char]) -> impl Fn(char) -> bool {
    move |c| chars.contains(&c)
}

/// Combines multiple character predicates with logical OR (`InputValidator.or`).
pub fn any_of<'a>(validators: &'a [fn(char) -> bool]) -> impl Fn(char) -> bool + 'a {
    move |c| validators.iter().any(|v| v(c))
}

/// Returns `true` if every character in `s` satisfies `predicate` (`InputValidator.test`).
pub fn test(s: &str, predicate: impl Fn(char) -> bool) -> bool {
    s.chars().all(predicate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validators_match_mekanism_rules() {
        assert!(test("12345", digit));
        assert!(!test("-123", digit));
        assert!(test("-123", digit_or_negative));
        assert!(test("3.14", decimal));
        assert!(test("Steve_123", username));
        assert!(!test("Steve-123", username));
        assert!(test("mekanism", rl_namespace));
        assert!(!test("mekanism/sub", rl_namespace));
        assert!(test("blocks/osmium_ore", rl_path));
        assert!(test("mekanism:blocks/osmium_ore", resource_location));
        assert!(!test("Mekanism:Ore", resource_location));
        assert!(test("*#?", wildcard_char));
        assert!(test(
            "Base #1 (Main)",
            any_of(&[letter_or_digit, frequency_char])
        ));
        assert!(!test(
            "Base\nLine",
            any_of(&[letter_or_digit, frequency_char])
        ));
    }
}
