// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Case-insensitive wildcard matcher supporting `*`, `?`, and `#` (digit)
//! (`mekanism.common.lib.WildcardMatcher`).

use mekanism_api::tags::TagId;
use mod_api::Identifier;

/// Case-insensitive wildcard matcher (`mekanism.common.lib.WildcardMatcher`).
///
/// Wildcard tokens:
/// - `*`: matches zero or more characters
/// - `?`: matches any single character
/// - `#`: matches any ASCII/Unicode decimal digit
pub struct WildcardMatcher;

impl WildcardMatcher {
    /// Matches `wildcard` against a namespaced [`Identifier`].
    pub fn matches_identifier(wildcard: &str, id: &Identifier) -> bool {
        Self::matches(wildcard, id.as_str())
    }

    /// Matches `wildcard` against a [`TagId`]'s canonical `"namespace:path"` string.
    pub fn matches_tag_id<K>(wildcard: &str, tag: TagId<K>) -> bool {
        Self::matches(wildcard, tag.id())
    }

    /// Matches `wildcard` against `text` case-insensitively (`WildcardMatcher.matches`).
    ///
    /// Uses an O(N + M) two-pointer backtracking scan (no exponential blowup on repeated `*`),
    /// which also cleanly handles overlapping prefixes such as `matches("*ab", "aab")`.
    pub fn matches(wildcard: &str, text: &str) -> bool {
        let pattern: Vec<char> = wildcard.to_lowercase().chars().collect();
        let input: Vec<char> = text.to_lowercase().chars().collect();

        let (mut p, mut t) = (0usize, 0usize);
        let mut star_idx: Option<usize> = None;
        let mut match_idx: usize = 0;

        while t < input.len() {
            if p < pattern.len() && pattern[p] == '*' {
                star_idx = Some(p);
                match_idx = t;
                p += 1;
            } else if p < pattern.len() && char_matches(pattern[p], input[t]) {
                p += 1;
                t += 1;
            } else if let Some(star) = star_idx {
                p = star + 1;
                match_idx += 1;
                t = match_idx;
            } else {
                return false;
            }
        }

        while p < pattern.len() && pattern[p] == '*' {
            p += 1;
        }
        p == pattern.len()
    }
}

#[inline]
fn char_matches(wc: char, ch: char) -> bool {
    match wc {
        '?' => true,
        '#' => ch.is_ascii_digit(),
        other => other == ch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported verbatim from mekanism/common/lib/WildcardMatcherTest.java
    #[test]
    fn universal_wildcard() {
        assert!(WildcardMatcher::matches("*", "test"));
        assert!(WildcardMatcher::matches("*", ""));
    }

    #[test]
    fn exact_match() {
        assert!(WildcardMatcher::matches("", ""));
        assert!(WildcardMatcher::matches("hello", "hello"));
        assert!(!WildcardMatcher::matches("hell", "hello"));
        assert!(!WildcardMatcher::matches("hello", "hell"));
        assert!(!WildcardMatcher::matches("", "hello"));
        assert!(!WildcardMatcher::matches("hello", ""));
    }

    #[test]
    fn character_specific_wildcards() {
        assert!(WildcardMatcher::matches("he?lo", "hello"));
        assert!(WildcardMatcher::matches("#23#", "1234"));
        assert!(WildcardMatcher::matches("?###?", "h329o"));
        assert!(!WildcardMatcher::matches("??#?", "AAAA"));
        assert!(!WildcardMatcher::matches("?????", "AAAA"));
    }

    #[test]
    fn wildcard_groupings() {
        assert!(WildcardMatcher::matches("*******", "test"));
        assert!(WildcardMatcher::matches("*test*", "12341234test23523"));
        assert!(WildcardMatcher::matches("test*", "test23423424"));
        assert!(WildcardMatcher::matches("*test", "234234test"));
        assert!(WildcardMatcher::matches(
            "*test*another*",
            "23234test2342389another23423"
        ));
        assert!(WildcardMatcher::matches("*#*", "asudnfai3asifa"));
        assert!(!WildcardMatcher::matches("*#*", "asudnfaiasifa"));
        assert!(!WildcardMatcher::matches(
            "*test*tester",
            "29342398test289289tester3"
        ));
    }

    #[test]
    fn case_insensitive_and_identifier_and_overlap() {
        assert!(WildcardMatcher::matches("C:INGOTS/*", "c:ingots/osmium"));
        assert!(WildcardMatcher::matches("*ab", "aab"));
        let id = Identifier::parse("c:ores/uranium").unwrap();
        assert!(WildcardMatcher::matches_identifier("c:ores/*", &id));
        assert!(WildcardMatcher::matches_tag_id(
            "mekanism:*",
            mekanism_api::tags::items::MODULE_CONTAINERS
        ));
    }
}
