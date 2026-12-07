// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The QIO item viewer's search syntax (`mekanism.common.content.qio.SearchQueryParser`).
//!
//! A query is one or more `|`-separated groups; a group matches when **every** kind of clause in
//! it matches, and the clauses of one kind are alternatives. A clause is a prefix and then a key:
//!
//! | Prefix | Kind | Matches when |
//! |---|---|---|
//! | none | [`QueryType::Name`] | the item's name contains the key |
//! | `@` | [`QueryType::ModId`] | its namespace contains the key |
//! | `$` | [`QueryType::Tooltip`] | one of its tooltip lines contains the key |
//! | `#` | [`QueryType::Tag`] | one of its tags contains the key |
//!
//! A key is a bare word (ending at the next prefix, `|`, `(`, quote, or — for a prefixed clause —
//! a space), a `|`-separated parenthesised list, or a quoted string. The parser answers the same
//! structure Java's does, including its quirks: a name clause may contain spaces (trimmed), and an
//! unterminated quote or list is invalid.
//!
//! Matching itself needs the game's item name, tooltip and tags, so the port asks a
//! [`SearchTarget`] the caller fills in (the crate has no client-side tooltip read). Keys are
//! compared against lowercase text, as Java lowercases the query and the tooltip and relies on
//! tags being lowercase already.

use std::fmt;

/// The four clause kinds, in `QueryType`'s declaration (and `EnumMap` iteration) order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QueryType {
    /// `NAME`, whose prefix is the dummy `~` (it is never typed).
    Name,
    /// `MOD_ID`, prefix `@`.
    ModId,
    /// `TOOLTIP`, prefix `$`.
    Tooltip,
    /// `TAG`, prefix `#`.
    Tag,
}

impl QueryType {
    /// Every kind in declaration order (`QueryType.values`).
    pub const ALL: [Self; 4] = [Self::Name, Self::ModId, Self::Tooltip, Self::Tag];

    /// The kind `prefix` selects, if any (`QueryType.get`).
    ///
    /// `~` is NAME's dummy prefix, which the parser never has to consume because a clause with
    /// no prefix is a name clause.
    pub const fn from_prefix(prefix: char) -> Option<Self> {
        match prefix {
            '~' => Some(Self::Name),
            '@' => Some(Self::ModId),
            '$' => Some(Self::Tooltip),
            '#' => Some(Self::Tag),
            _ => None,
        }
    }

    /// The character that starts a clause of this kind (`prefix`).
    pub const fn prefix(self) -> char {
        match self {
            Self::Name => '~',
            Self::ModId => '@',
            Self::Tooltip => '$',
            Self::Tag => '#',
        }
    }

    /// Every prefix a query can use (`QueryType.getPrefixChars`).
    pub fn prefixes() -> impl Iterator<Item = char> {
        Self::ALL.into_iter().map(Self::prefix)
    }

    /// This kind's index in [`QueryType::ALL`], its `EnumMap` slot.
    pub const fn ordinal(self) -> usize {
        match self {
            Self::Name => 0,
            Self::ModId => 1,
            Self::Tooltip => 2,
            Self::Tag => 3,
        }
    }
}

/// What a query tests: the text a clause compares against.
///
/// The caller supplies lowercase fields: the item's display name, its namespace, its tooltip
/// lines and its tag names, exactly what Java reads off the stack at match time.
#[derive(Clone, Copy, Debug, Default)]
pub struct SearchTarget<'a> {
    /// The item's hover name (`stack.getHoverName().getString()`), lowercased.
    pub name: &'a str,
    /// The item's namespace (`MekanismUtils.getModId`), lowercased.
    pub mod_id: &'a str,
    /// The tooltip lines, lowercased, with the flag Java passes (all information, and creative
    /// only lines when the player is creative).
    pub tooltips: &'a [String],
    /// The item's tags, already lowercase.
    pub tags: &'a [String],
}

impl SearchTarget<'_> {
    /// Whether `key` appears in the field this kind compares (`QueryType#matches`).
    pub fn contains(&self, kind: QueryType, key: &str) -> bool {
        match kind {
            QueryType::Name => self.name.contains(key),
            QueryType::ModId => self.mod_id.contains(key),
            QueryType::Tooltip => self.tooltips.iter().any(|line| line.contains(key)),
            QueryType::Tag => self.tags.iter().any(|tag| tag.contains(key)),
        }
    }
}

/// One search group: the alternatives of each kind it constrains (`SearchQuery`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// One slot per kind, in [`QueryType::ALL`] order, as Java's `EnumMap` iterates.
    parts: [Option<Vec<String>>; 4],
}

impl Query {
    /// Whether the group constrains nothing (`SearchQuery#isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.parts.iter().all(Option::is_none)
    }

    /// The keys of `kind`, or an empty slice when the group does not constrain it.
    pub fn keys(&self, kind: QueryType) -> &[String] {
        self.parts[kind.ordinal()].as_deref().unwrap_or(&[])
    }

    /// Every `(kind, keys)` pair the group constrains, in kind order.
    pub fn entries(&self) -> impl Iterator<Item = (QueryType, &[String])> {
        QueryType::ALL.into_iter().filter_map(|kind| {
            self.parts[kind.ordinal()]
                .as_deref()
                .map(|keys| (kind, keys))
        })
    }

    fn set(&mut self, kind: QueryType, keys: Vec<String>) {
        if !keys.is_empty() {
            self.parts[kind.ordinal()] = Some(keys);
        }
    }

    /// Whether `target` matches every constrained kind (`SearchQuery#test`).
    pub fn test(&self, target: &SearchTarget<'_>) -> bool {
        self.entries()
            .all(|(kind, keys)| keys.iter().any(|key| target.contains(kind, key)))
    }
}

/// A parsed query: invalid, one group, or alternatives (`ISearchQuery`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SearchQuery {
    /// The query matches nothing (`ISearchQuery.INVALID`).
    #[default]
    Invalid,
    /// One group.
    Single(Query),
    /// Alternatives, matching when any group does (`SearchQuerySet`).
    Set(Vec<Query>),
}

impl SearchQuery {
    /// Whether this is [`SearchQuery::Invalid`] (`isInvalid`).
    pub const fn is_invalid(&self) -> bool {
        matches!(self, Self::Invalid)
    }

    /// Whether `target` passes (`ISearchQuery#test`).
    pub fn test(&self, target: &SearchTarget<'_>) -> bool {
        match self {
            Self::Invalid => false,
            Self::Single(query) => query.test(target),
            // An empty set matches everything (`SearchQuerySet#test`).
            Self::Set(queries) => queries.is_empty() || queries.iter().any(|q| q.test(target)),
        }
    }

    /// The groups, in order; empty for an invalid query.
    pub fn queries(&self) -> Vec<&Query> {
        match self {
            Self::Invalid => Vec::new(),
            Self::Single(query) => vec![query],
            Self::Set(queries) => queries.iter().collect(),
        }
    }
}

/// The characters a bare key stops at (`TERMINATORS`).
const TERMINATORS: [char; 4] = ['|', '(', '"', '\''];

/// Parses a player's query, which is expected lowercase (`parse`).
pub fn parse(query: Option<&str>) -> SearchQuery {
    match query {
        None | Some("") => SearchQuery::Invalid,
        Some(query) => parse_inner(query, Vec::new()),
    }
}

/// Parses a query after trimming and lowercasing it, keeping the order of `|`-separated groups
/// (`parseOrdered`, the form the port's tests and the client's config path use).
pub fn parse_ordered(query: Option<&str>) -> SearchQuery {
    match query {
        None => SearchQuery::Invalid,
        Some(query) => {
            let query = query.trim().to_lowercase();
            if query.is_empty() {
                return SearchQuery::Invalid;
            }
            parse_inner(&query, Vec::new())
        }
    }
}

fn parse_inner(query: &str, mut groups: Vec<Query>) -> SearchQuery {
    let chars: Vec<char> = query.chars().collect();
    let mut current = Query::default();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '|' {
            if !current.is_empty() {
                groups.push(current);
            }
            current = Query::default();
            i += 1;
            continue;
        } else if c == ' ' {
            // Always skip spaces.
            i += 1;
            continue;
        }
        let kind = match QueryType::from_prefix(c) {
            Some(kind) => {
                // Skip over the query prefix.
                i += 1;
                kind
            }
            // Default to the name kind: no prefix to skip.
            None => QueryType::Name,
        };
        match read_key_list(&chars, i, kind) {
            None => return SearchQuery::Invalid,
            Some((keys, next)) => {
                if let Some(keys) = keys {
                    current.set(kind, keys);
                }
                // Java assigns the last consumed index and the loop's `i++` moves past it: a
                // closing quote or parenthesis is consumed here, and a bare key's terminator is
                // left for the next iteration to read as a prefix, a space or a `|`.
                if next < chars.len() {
                    i = next + 1;
                } else {
                    i = chars.len();
                }
            }
        }
    }
    if !current.is_empty() {
        if groups.is_empty() {
            return SearchQuery::Single(current);
        }
        groups.push(current);
    } else if groups.len() == 1 {
        return SearchQuery::Single(groups.remove(0));
    }
    if groups.is_empty() {
        SearchQuery::Invalid
    } else {
        SearchQuery::Set(groups)
    }
}

/// Reads one clause's keys (`readKeyList`). The outer `None` is `KeyListResult.INVALID`; the
/// inner `None` means the clause was skipped (a prefix at the very end of the query).
fn read_key_list(
    chars: &[char],
    start: usize,
    kind: QueryType,
) -> Option<(Option<Vec<String>>, usize)> {
    if start >= chars.len() {
        // An incomplete query is still valid; this key list is just skipped.
        return Some((None, start));
    }
    let first = chars[start];
    let (keys, next) = if first == '(' {
        let (keys, index) = read_list(chars, start)?;
        (keys, index)
    } else if first == '"' || first == '\'' {
        let (key, index) = read_quote(chars, start)?;
        (vec![key], index)
    } else {
        let (key, index) = read_until_termination(chars, start, kind != QueryType::Name);
        (vec![key], index)
    };
    Some(((!keys.is_empty()).then_some(keys), next))
}

/// Reads a parenthesised `|`-separated list, from the `(` to its `)` (`readList`).
fn read_list(chars: &[char], start: usize) -> Option<(Vec<String>, usize)> {
    let mut keys = Vec::new();
    let mut text = String::new();
    let mut i = start + 1;
    while i < chars.len() {
        match chars[i] {
            ')' => {
                let key = text.trim();
                if !key.is_empty() {
                    keys.push(key.to_owned());
                }
                return Some((keys, i));
            }
            '|' => {
                let key = text.trim();
                if !key.is_empty() {
                    keys.push(key.to_owned());
                }
                text = String::new();
            }
            '"' | '\'' => {
                let (key, index) = read_quote(chars, i)?;
                keys.push(key);
                i = index;
            }
            c => text.push(c),
        }
        i += 1;
    }
    None
}

/// Reads a quoted key, from the opening quote to its pair (`readQuote`).
fn read_quote(chars: &[char], start: usize) -> Option<(String, usize)> {
    let quote = chars[start];
    let mut text = String::new();
    let mut i = start + 1;
    while i < chars.len() {
        if chars[i] == quote {
            return Some((text, i));
        }
        text.push(chars[i]);
        i += 1;
    }
    None
}

/// Reads a bare key, stopping at a terminator, a prefix or (for a prefixed clause) a space
/// (`readUntilTermination`).
fn read_until_termination(chars: &[char], start: usize, space_terminates: bool) -> (String, usize) {
    let mut text = String::new();
    let mut i = start;
    while i < chars.len() {
        let c = chars[i];
        if TERMINATORS.contains(&c)
            || QueryType::from_prefix(c).is_some()
            || (space_terminates && c == ' ')
        {
            // Back up so the terminating character is not consumed.
            return (text.trim().to_owned(), i.saturating_sub(1));
        }
        text.push(c);
        i += 1;
    }
    (text.trim().to_owned(), i)
}

impl fmt::Display for SearchQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => f.write_str("invalid"),
            Self::Single(query) => write!(f, "{query:?}"),
            Self::Set(queries) => write!(f, "{queries:?}"),
        }
    }
}
