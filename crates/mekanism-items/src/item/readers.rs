// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The three items that read the world back to the player: the Dictionary, the Network Reader and
//! the Seismic Reader.
//!
//! All three answer by sending chat lines, so the rendering is pure and unit-tested: [`TagKind`]
//! and [`tag_lines`] build the Dictionary's blocks of lines, [`border_line`] and [`compile_list`]
//! build the Network Reader's. Gathering the values is the caller's job — the block a click hit,
//! the network under a transmitter, the vibration data of a chunk — because those belong to other
//! packages; what this module owns is what Mekanism's classes render once they have them.

use crate::item::{ComponentPatch, colored, declare, description};
use crate::lang;
use mekanism_api::text::EnumColor;
use mod_api::{Host, Identifier, Item, Rarity, TagMembers, Text};

/// The four kinds of tag the Dictionary names (`MekanismLang.DICTIONARY_*_TAGS_FOUND`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagKind {
    /// A block state's tags.
    Block,
    /// A fluid state's tags.
    Fluid,
    /// A block entity type's tags.
    BlockEntityType,
    /// An entity type's tags.
    EntityType,
}

impl TagKind {
    /// All four kinds, in `ItemDictionary`'s order of reading.
    pub const ALL: [Self; 4] = [
        Self::Block,
        Self::Fluid,
        Self::BlockEntityType,
        Self::EntityType,
    ];

    /// The heading key for the kind (`DICTIONARY_BLOCK_TAGS_FOUND`, …).
    pub const fn key(self) -> &'static str {
        match self {
            Self::Block => lang::DICTIONARY_BLOCK_TAGS_FOUND,
            Self::Fluid => lang::DICTIONARY_FLUID_TAGS_FOUND,
            Self::BlockEntityType => lang::DICTIONARY_BLOCK_ENTITY_TYPE_TAGS_FOUND,
            Self::EntityType => lang::DICTIONARY_ENTITY_TYPE_TAGS_FOUND,
        }
    }

    /// The registry whose tags the kind reads (`BuiltInRegistries.BLOCK`, `FLUID`, …).
    pub const fn registry(self) -> &'static str {
        match self {
            Self::Block => "minecraft:block",
            Self::Fluid => "minecraft:fluid",
            Self::BlockEntityType => "minecraft:block_entity_type",
            Self::EntityType => "minecraft:entity_type",
        }
    }
}

/// The lines `ItemDictionary.sendTagsToPlayer` sends for one kind: the heading, then one
/// dark-green line per tag; `None` when the target has no tags of that kind.
///
/// Java returns `false` from `sendTagsToPlayer` for an empty stream and lets the caller print
/// [`lang::DICTIONARY_NO_KEY`] when no kind found anything, so an empty list is `None` here.
pub fn tag_lines(kind: TagKind, tags: &[Identifier]) -> Option<Vec<Text>> {
    if tags.is_empty() {
        return None;
    }
    let mut lines = Vec::with_capacity(tags.len() + 1);
    lines.push(Text::translate(kind.key(), Vec::new()));
    for tag in tags {
        lines.push(colored(
            Text::translate(lang::DICTIONARY_KEY, vec![Text::literal(tag.to_string())]),
            EnumColor::DarkGreen,
        ));
    }
    Some(lines)
}

/// The names of the tags of `registry` that contain `member`.
///
/// Java streams the tags already bound to the holder (`Holder.tags()`); Sunrise's tag service
/// enumerates a registry's tags and reads each one's members, so this builds the same list from one
/// click's worth of lookups. A registry whose tags this side has not loaded yields nothing, which is
/// what vanilla shows for a holder with no tags.
pub fn tags_containing(
    host: &dyn Host,
    registry: &Identifier,
    member: &Identifier,
) -> Vec<Identifier> {
    let Some(names) = host.tags().registry_tag_names(registry) else {
        return Vec::new();
    };
    names
        .into_iter()
        .filter(|tag| {
            matches!(
                host.tags().registry_tag(registry, tag),
                TagMembers::Members(ref members) if members.iter().any(|entry| entry == member)
            )
        })
        .collect()
}

/// The Dictionary (`ItemDictionary`): reads a block, a fluid, a block entity or an entity's tags,
/// or opens its own search screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemDictionary;

impl ItemDictionary {
    /// The item declaration: one item, uncommon, with the Dictionary's description line.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Uncommon),
            vec![description(lang::DESCRIPTION_DICTIONARY)],
        )
    }

    /// Whether a click on a block reads its tags: Java reads them when there is a block entity *or*
    /// the player is not sneaking, which is what lets a sneak-click on a plain block do something
    /// else.
    pub const fn reads_block(has_block_entity: bool, sneaking: bool) -> bool {
        has_block_entity || !sneaking
    }

    /// Whether a click on an entity reads its type's tags (`interactLivingEntity`): only when not
    /// sneaking, so a sack or a name tag works.
    pub const fn reads_entity(sneaking: bool) -> bool {
        !sneaking
    }
}

/// The Network Reader (`ItemNetworkReader`): reads a transmitter network's size, buffers and
/// throughput.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemNetworkReader;

impl ItemNetworkReader {
    /// The item declaration: one item, uncommon, with no components of its own.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Uncommon),
            Vec::<ComponentPatch>::new(),
        )
    }

    /// The heading a network's block of lines opens with (`displayBorder(player,
    /// MekanismLang.MEKANISM, true)`): the mod's name in square brackets.
    pub fn network_heading() -> Text {
        Text::translate(lang::MEKANISM, Vec::new())
    }
}

/// The border line opening or closing a Network Reader block
/// (`ItemNetworkReader.displayBorder`/`displayEndBorder`).
///
/// With a heading the line is the border key with `[<heading>]` in it; the closing line passes the
/// literal `[=======]` instead.
pub fn border_line(heading: Option<Text>) -> Text {
    let inner = heading.unwrap_or_else(|| Text::literal("[=======]"));
    colored(
        Text::translate(lang::NETWORK_READER_BORDER, vec![inner]),
        EnumColor::Gray,
    )
}

/// The bracketed heading `displayBorder` uses for a named block (`GENERIC_SQUARE_BRACKET`).
pub fn bracketed(text: Text) -> Text {
    Text::translate(lang::GENERIC_SQUARE_BRACKET, vec![text])
}

/// `ItemNetworkReader.compileList`: the elements in one bracketed, comma-separated list, in the
/// order the set yields them.
///
/// Java folds the set with [`lang::GENERIC_WITH_COMMA`], left to right; an empty set renders as
/// `[]`.
pub fn compile_list(elements: &[&str]) -> Text {
    let mut built: Option<Text> = None;
    for element in elements {
        let current = Text::literal(*element);
        built = Some(match built {
            None => current,
            Some(built) => Text::translate(lang::GENERIC_WITH_COMMA, vec![built, current]),
        });
    }
    bracketed(built.unwrap_or_else(|| Text::literal("")))
}

/// The lines a Network Reader sends for one network, in Mekanism's order.
///
/// Java sends the transmitters and acceptors counts, then needed, buffer, throughput and capacity —
/// each only when the network has something to say about it — and closes with the border. A network
/// with no transmitter network at all gets [`lang::NO_NETWORK`] instead.
pub fn network_lines(info: &dyn NetworkInfo, advanced: bool) -> Vec<Text> {
    let mut lines = Vec::new();
    let count = |key: &str, value: usize| {
        colored(
            Text::translate(key, vec![Text::literal(value.to_string())]),
            EnumColor::Gray,
        )
    };
    lines.push(count(
        lang::NETWORK_READER_TRANSMITTERS,
        info.transmitters(),
    ));
    lines.push(count(lang::NETWORK_READER_ACCEPTORS, info.acceptors()));
    for (key, value) in [
        (lang::NETWORK_READER_NEEDED, info.needed_info(advanced)),
        (lang::NETWORK_READER_BUFFER, info.stored_info(advanced)),
        (lang::NETWORK_READER_THROUGHPUT, info.flow_info(advanced)),
        (lang::NETWORK_READER_CAPACITY, info.capacity()),
    ] {
        if let Some(value) = value {
            lines.push(colored(Text::translate(key, vec![value]), EnumColor::Gray));
        }
    }
    lines
}

/// A transmitter network as the Network Reader reads it (`DynamicNetwork`).
///
/// Package E5 owns the networks; the reader needs only these six values, each of which may be
/// absent when the network has nothing to say about it.
pub trait NetworkInfo {
    /// How many transmitters the network has (`transmittersSize`).
    fn transmitters(&self) -> usize;

    /// How many acceptors it has (`getAcceptorCount`).
    fn acceptors(&self) -> usize;

    /// What it still needs (`getNeededInfo`), `advanced` for the shift-held detail.
    fn needed_info(&self, advanced: bool) -> Option<Text>;

    /// What it stores (`getStoredInfo`).
    fn stored_info(&self, advanced: bool) -> Option<Text>;

    /// What it moves a tick (`getFlowInfo`).
    fn flow_info(&self, advanced: bool) -> Option<Text>;

    /// Its capacity (`getNetworkReaderCapacity`).
    fn capacity(&self) -> Option<Text>;
}

/// The Seismic Reader (`ItemSeismicReader`): shows what has rung the ground under the chunk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemSeismicReader;

impl ItemSeismicReader {
    /// The item declaration: one item, uncommon, with the Seismic Reader's description line.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Uncommon),
            vec![description(lang::DESCRIPTION_SEISMIC_READER)],
        )
    }

    /// The line a reader that has nothing to show sends (`MekanismLang.NO_VIBRATIONS`).
    pub fn no_vibrations() -> Text {
        colored(
            Text::translate(lang::NO_VIBRATIONS, Vec::new()),
            EnumColor::Red,
        )
    }

    /// Whether the reader opens its screen (`ItemSeismicReader.use`): only in a chunk that has been
    /// rung, and the ordinary screen is opened on both sides.
    ///
    /// `is_chunk_vibrated` is `WorldUtils.isChunkVibrated`; the vibration data belongs to the
    /// Seismic Vibrator (package E3).
    pub const fn opens_screen(is_chunk_vibrated: bool) -> bool {
        is_chunk_vibrated
    }
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for ItemDictionary {
    fn use_item(
        &self,
        side: mod_api::HostSide<'_>,
        event: &mut mod_api::UseItemEvent<'_>,
    ) -> Option<mod_api::InteractionResult> {
        match side {
            mod_api::HostSide::Client(host) => {
                let player = host.player(event.player)?;
                player
                    .body(host)?
                    .entity()
                    .is_shift_key_down(host)?
                    .then_some(mod_api::InteractionResult::SuccessServer)
            }
            mod_api::HostSide::Server(host) => {
                let player = host.player(event.player)?;
                // The scan or held-menu Part handles an unchanged hand.
                crate::parts::clicked_hand(host, player, event.hand, event.stack)
                    .is_none()
                    .then_some(mod_api::InteractionResult::Fail)
            }
        }
    }
}
