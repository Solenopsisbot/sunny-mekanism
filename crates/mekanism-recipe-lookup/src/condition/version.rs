// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Maven's version ordering, as `org.apache.maven.artifact.versioning.ComparableVersion` reads it
//! (`ModVersionLoadedCondition` compares two of these).
//!
//! `neoforge:conditions` that name `mekanism:mod_version_loaded` gate Mekanism's compat recipes
//! (`datagen/generated/mekanism/biomeswevegone-compat/…/enriching/…json`), and Java compares the
//! named version with the installed mod's using Maven's rules — the same ones a `pom.xml` range
//! uses, not `strcmp` and not plain dotted-number comparison. The port keeps those rules so a
//! compat pack's threshold behaves as its author wrote it.
//!
//! The shape: a version is a list of items — integers, qualifiers (letters) and nested lists
//! opened by `-` — where trailing zeroes and release qualifiers do not count, `1.0` equals `1`,
//! and a qualifier orders before the release it qualifies (`1.0-rc1 < 1.0`) while a number orders
//! after it (`1.0-1 > 1.0`). The qualifier order is Maven's: `alpha < beta < milestone < rc <
//! snapshot < "" (release) < sp < anything else, alphabetically`.
//!
//! The tests are Maven's own documented pairs (`ComparableVersion`'s class javadoc).

/// `ComparableVersion.QUALIFIERS`: the qualifiers with a fixed order, then the empty release one.
const QUALIFIERS: [&str; 7] = ["alpha", "beta", "milestone", "rc", "snapshot", "", "sp"];

/// One item of a parsed version.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    /// A run of decimal digits without leading zeroes. The empty run represents zero.
    Number(String),
    /// A run of letters, compared by its qualifier rank.
    Text(String),
    /// A `-`-opened sub-list.
    List(Vec<Item>),
}

impl Item {
    /// `Item.isNull()`: a zero number, or a release qualifier (which normalisation drops).
    fn is_null(&self) -> bool {
        match self {
            Self::Number(number) => number.is_empty(),
            Self::Text(text) => qualifier_rank(text) == qualifier_rank(""),
            // `ListItem.isNull()`: an empty sub-list, which normalisation prunes too.
            Self::List(items) => items.is_empty(),
        }
    }

    /// `compareTo(null)`: how this item compares with the item a shorter list pads with.
    fn compare_null(&self) -> i32 {
        match self {
            Self::Number(number) => i32::from(!number.is_empty()),
            Self::Text(text) => cmp(qualifier_rank(text), qualifier_rank("")),
            Self::List(items) => match items.first() {
                Some(first) => first.compare_null(),
                None => 0,
            },
        }
    }

    /// `Item.compareTo(Item)`.
    fn compare(&self, other: &Self) -> i32 {
        match (self, other) {
            (Self::Number(left), Self::Number(right)) => {
                cmp((left.len(), left), (right.len(), right))
            }
            // A number is greater than a qualifier (`1.1 > 1.1-alpha`).
            (Self::Number(_), Self::Text(_)) | (Self::Number(_), Self::List(_)) => 1,
            // A qualifier is less than a number (`1.0-alpha < 1.0-1`).
            (Self::Text(_), Self::Number(_)) | (Self::Text(_), Self::List(_)) => -1,
            (Self::Text(left), Self::Text(right)) => {
                cmp(qualifier_rank(left), qualifier_rank(right))
            }
            // A list is greater than a qualifier (`1.1 > 1.1-alpha`) and less than a number
            // (`1.0-1 > 1.0`, read the other way round from the arm above).
            (Self::List(_), Self::Text(_)) => 1,
            (Self::List(_), Self::Number(_)) => -1,
            (Self::List(left), Self::List(right)) => {
                let mut left = left.iter();
                let mut right = right.iter();
                loop {
                    let l = left.next();
                    let r = right.next();
                    match (l, r) {
                        (None, None) => return 0,
                        // The shorter list pads with a null item, inverted as Maven does.
                        (None, Some(r)) => {
                            let result = -r.compare_null();
                            if result != 0 {
                                return sign(result);
                            }
                        }
                        (Some(l), None) => {
                            let result = l.compare_null();
                            if result != 0 {
                                return sign(result);
                            }
                        }
                        (Some(l), Some(r)) => {
                            let result = l.compare(r);
                            if result != 0 {
                                return sign(result);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `comparableQualifier(qualifier)`'s rank, with Maven's fallback: an unknown qualifier sorts
/// after `sp`, alphabetically among its peers.
fn qualifier_rank(qualifier: &str) -> QualifierRank<'_> {
    match QUALIFIERS.iter().position(|known| *known == qualifier) {
        Some(index) => QualifierRank::Known(index),
        None => QualifierRank::Unknown(qualifier),
    }
}

/// A qualifier's place in Maven's order: a known index, or an unknown name after all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QualifierRank<'a> {
    Known(usize),
    Unknown(&'a str),
}

impl PartialOrd for QualifierRank<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for QualifierRank<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Known(left), Self::Known(right)) => left.cmp(right),
            (Self::Known(_), Self::Unknown(_)) => std::cmp::Ordering::Less,
            (Self::Unknown(_), Self::Known(_)) => std::cmp::Ordering::Greater,
            (Self::Unknown(left), Self::Unknown(right)) => left.cmp(right),
        }
    }
}

fn cmp<T: Ord>(left: T, right: T) -> i32 {
    sign(match left.cmp(&right) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    })
}

/// Maven's comparisons are three-valued; nothing here needs the magnitude.
fn sign(value: i32) -> i32 {
    value.signum()
}

/// A version parsed for ordering (`ComparableVersion`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparableVersion {
    items: Vec<Item>,
}

impl ComparableVersion {
    /// Parses `version`; Maven lowercases it first, so `1.0-RC1` and `1.0-rc1` are the same.
    pub fn parse(version: &str) -> Self {
        let version = version.to_ascii_lowercase();
        let mut root: Vec<Item> = Vec::new();
        let mut list: Vec<Item> = Vec::new();
        // Each `-` opens a nested list; `stack` keeps the lists to fold back in at the end.
        let mut stack: Vec<Vec<Item>> = Vec::new();
        let mut is_digit = false;
        let mut start = 0usize;
        let bytes = version.as_bytes();
        for (index, byte) in bytes.iter().copied().enumerate() {
            match byte {
                b'.' => {
                    list.push(if index == start {
                        Item::Number(String::new())
                    } else {
                        parse_item(is_digit, &version[start..index])
                    });
                    start = index + 1;
                }
                b'-' => {
                    list.push(if index == start {
                        Item::Number(String::new())
                    } else {
                        parse_item(is_digit, &version[start..index])
                    });
                    start = index + 1;
                    stack.push(std::mem::take(&mut list));
                }
                b'0'..=b'9' => {
                    if !is_digit && index > start {
                        list.push(Item::Text(version[start..index].to_owned()));
                        start = index;
                    }
                    is_digit = true;
                }
                _ => {
                    if is_digit && index > start {
                        list.push(parse_item(true, &version[start..index]));
                        start = index;
                    }
                    is_digit = false;
                }
            }
        }
        if version.len() > start {
            list.push(parse_item(is_digit, &version[start..]));
        }
        // Fold the nested lists back: each `-` list becomes an item of the list above it.
        root.append(&mut list);
        while let Some(mut parent) = stack.pop() {
            normalize(&mut parent);
            parent.push(Item::List(std::mem::take(&mut root)));
            root = parent;
        }
        normalize(&mut root);
        Self { items: root }
    }

    /// How this version orders against `other`: `Less`, `Equal` or `Greater`, as Maven's
    /// `ComparableVersion.compareTo`.
    pub fn compare(&self, other: &Self) -> std::cmp::Ordering {
        let left = Item::List(self.items.clone());
        let right = Item::List(other.items.clone());
        match left.compare(&right) {
            value if value < 0 => std::cmp::Ordering::Less,
            0 => std::cmp::Ordering::Equal,
            _ => std::cmp::Ordering::Greater,
        }
    }
}

/// `LIBRARY_VERSION`'s item for one run: a number when it is all digits, a qualifier otherwise.
fn parse_item(is_digit: bool, text: &str) -> Item {
    if is_digit {
        Item::Number(text.trim_start_matches('0').to_owned())
    } else {
        Item::Text(text.to_owned())
    }
}

/// `ListItem.normalize`: drop trailing items that do not count (`1.0.0` is `1`).
fn normalize(items: &mut Vec<Item>) {
    let mut index = items.len();
    while index > 0 && items[index - 1].is_null() {
        index -= 1;
    }
    items.truncate(index);
}

impl PartialOrd for ComparableVersion {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.compare(other))
    }
}

#[cfg(test)]
mod tests {
    use super::ComparableVersion;
    use std::cmp::Ordering::{Equal, Greater, Less};

    #[test]
    fn numeric_components_compare_at_arbitrary_precision() {
        // ModVersionLoadedCondition.java:23 uses Maven's ComparableVersion (BigInteger items).
        let version = ComparableVersion::parse;
        let big = "340282366920938463463374607431768211456";
        assert_eq!(version(big).compare(&version("0")), Greater);
        assert_eq!(
            version(big).compare(&version("340282366920938463463374607431768211457")),
            Less
        );
        assert_eq!(version(big).compare(&version(&format!("00{big}"))), Equal);
    }

    /// Maven's `ComparableVersion` class javadoc: the pairs it pins, in its own order.
    #[test]
    fn maven_documented_orderings_hold() {
        let cases = [
            ("1", "1.1", Less),
            ("1.0", "1", Equal),
            ("1.0.0", "1", Equal),
            ("1.0.1", "1.0", Greater),
            ("1.1", "1.0.1", Greater),
            ("1.0-alpha-1", "1.0", Less),
            ("1.0-alpha-1", "1.0-alpha-2", Less),
            ("1.0-alpha-1", "1.0-beta-1", Less),
            ("1.0-beta-1", "1.0-SNAPSHOT", Less),
            ("1.0-SNAPSHOT", "1.0", Less),
            ("1.0-alpha-1-SNAPSHOT", "1.0-alpha-1", Less),
            ("1.0", "1.0-1", Less),
            ("1.0-1", "1.0-2", Less),
            ("2.0-1", "2.0.1", Less),
            ("2.0.1-klm", "2.0.1-lmn", Less),
            ("2.0.1", "2.0.1-xyz", Less),
            ("2.0.1", "2.0.1-123", Less),
            ("2.0.1-xyz", "2.0.1-123", Less),
            ("1.2.3-10000000000", "1.2.3-10000000001", Less),
            ("1.2.3-1", "1.2.3-10000000001", Less),
            ("2.3.0-v200706262000", "2.3.0-v200706262130", Less),
        ];
        for (left, right, expected) in cases {
            assert_eq!(
                ComparableVersion::parse(left).compare(&ComparableVersion::parse(right)),
                expected,
                "{left} vs {right}"
            );
            assert_eq!(
                ComparableVersion::parse(right).compare(&ComparableVersion::parse(left)),
                expected.reverse(),
                "{right} vs {left}"
            );
        }
    }

    #[test]
    fn a_compat_packs_threshold_reads_as_maven_reads_it() {
        // `mod_version_loaded` with `2.4.0` passes for a 2.4.0 or later install, and a
        // `2.4.0-beta1` install is below it — the shapes Mekanism's compat packs write.
        let threshold = ComparableVersion::parse("2.4.0");
        assert_eq!(ComparableVersion::parse("2.4.0").compare(&threshold), Equal);
        assert_eq!(ComparableVersion::parse("2.5").compare(&threshold), Greater);
        assert_eq!(
            ComparableVersion::parse("2.4.0-beta1").compare(&threshold),
            Less
        );
        assert_eq!(
            ComparableVersion::parse("2.4.0.1").compare(&threshold),
            Greater
        );
    }
}
