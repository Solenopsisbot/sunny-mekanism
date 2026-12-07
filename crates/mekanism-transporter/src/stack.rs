// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TransporterStack`: one item in flight through a logistical transporter.
//!
//! The stack is pure data plus the geometry of its path — where it is heading, how far it has
//! come, which way it idles when it has nowhere to go, and the home position it goes back to when
//! its destination rejects it. The items in transit are savable
//! (`SerializationConstants.ITEMS`'s child list) and synced to the client as
//! [`TransporterStackWire`], which is package C5's type: this module converts to and from it.
//!
//! Path recalculation, idling and the in-flight ledger that the stack's Java methods call live
//! beside it, in [`crate::pathfinder`] and [`crate::manager`].

use mekanism_api::resource::LargeResourceStack;
use mekanism_api::serialization_constants as keys;
use mekanism_api::text::EnumColor;
use mekanism_network::transporter::{ItemAndCount, TransporterStackWire};
use mod_api::{
    BlockPos, Compound, Direction, Host, Identifier, ItemIdLookup, ItemResource, ItemStack,
    JavaString, Tag, TransactionContext,
};

pub use mekanism_network::transporter::Path;

use crate::manager::TransporterManager;
use crate::view::Transporter;

/// Item-id reads for a save or a load that has no host: the published item registry, which is the
/// same table `ItemIdLookup`'s default methods read (`crates/mekanism-miner/src/save.rs`'s and
/// `crates/mekanism/src/sorter.rs`'s own copies are the same value).
pub struct RegistryItems;
impl ItemIdLookup for RegistryItems {}

/// `Long.MAX_VALUE`: the "no position" sentinel Mekanism stores in `originalLocation`,
/// `homeLocation`, `clientNext` and `clientPrev`, and returns from `getNext`.
pub const NO_POS: i64 = i64::MAX;

/// Whether the packed position means "no position" (`== Long.MAX_VALUE`).
pub const fn is_no_pos(pos: i64) -> bool {
    pos == NO_POS
}

/// One item in flight (`TransporterStack`).
#[derive(Clone, Debug, PartialEq)]
pub struct TransporterStack {
    /// How far along its current leg it is, `0..=100` (`progress`).
    pub progress: i32,
    /// The colour it was inserted with, `None` for uncoloured (`color`).
    pub color: Option<EnumColor>,
    /// Whether it has been given a path since it was created (`initiatedPath`).
    pub initiated_path: bool,
    /// The direction it idles towards while it has nowhere to go (`idleDir`).
    pub idle_dir: Option<Direction>,
    /// The packed position it came from (`originalLocation`).
    pub original_location: i64,
    /// The packed home position it returns to (`homeLocation`).
    pub home_location: i64,
    /// The client's copy of the next position (`clientNext`).
    client_next: i64,
    /// The client's copy of the previous position (`clientPrev`).
    client_prev: i64,
    /// The side of the home block the stack is from (`homeSide`).
    pub home_side: Option<Direction>,
    /// Where the path leads (`pathType`), `None` while unset (`Path.NONE` when read).
    path_type: Option<Path>,
    /// The packed positions the stack walks, destination first (`pathToTarget`).
    path_to_target: Vec<i64>,
    /// What it carries (`itemStack`).
    item: LargeResourceStack<ItemResource>,
    /// This in-flight stack's identity, so the ledger can take it out again after its amount
    /// changed (`TransporterManager` keeps the stack object itself in Java, whose identity is the
    /// reference). A moved or cloned stack keeps it; a stack read from disk or the wire gets a new
    /// one.
    flow_id: u64,
}

/// The next in-flight identity. Only ever compared for equality, never exposed.
static NEXT_FLOW_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_flow_id() -> u64 {
    NEXT_FLOW_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Default for TransporterStack {
    /// An empty, unpathed stack (`new TransporterStack()`): every position unset.
    fn default() -> Self {
        Self {
            progress: 0,
            color: None,
            initiated_path: false,
            idle_dir: None,
            original_location: NO_POS,
            home_location: NO_POS,
            client_next: NO_POS,
            client_prev: NO_POS,
            home_side: None,
            path_type: None,
            path_to_target: Vec::new(),
            item: LargeResourceStack::empty(),
            flow_id: next_flow_id(),
        }
    }
}

impl TransporterStack {
    /// An empty, unpathed stack (`new TransporterStack()`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether it carries nothing (`isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.item.resource().is_none()
    }

    /// The ledger's identity for this stack (`TransporterManager`'s set membership).
    pub(crate) const fn flow_id(&self) -> u64 {
        self.flow_id
    }

    /// The item it carries, without its count (`getItemType`).
    pub fn item_type(&self) -> Option<&ItemResource> {
        self.item.resource()
    }

    /// The item it carries as a stack (`asItemStack`).
    pub fn as_item_stack(&self) -> Option<ItemStack> {
        self.item.resource()?.to_stack(self.size().max(0) as u32)
    }

    /// How many it carries (`size`).
    pub fn size(&self) -> i32 {
        self.item.amount_as_int()
    }

    /// Sets what it carries (`setStack`), collapsing a non-positive count to empty
    /// (`LargeResourceStack.ITEM_HELPER.createStack`).
    pub fn set_stack(&mut self, item_type: ItemResource, amount: i32) {
        self.item =
            LargeResourceStack::of_opt((amount > 0).then_some(item_type), i64::from(amount.max(0)))
                .expect("a non-negative count is a valid stack");
    }

    /// The path it walks, destination first (`getPath`).
    pub fn path(&self) -> &[i64] {
        &self.path_to_target
    }

    /// Whether it has a real path, at least the destination and one transmitter (`hasPath`).
    pub fn has_path(&self) -> bool {
        self.path_to_target.len() >= 2
    }

    /// Where it is heading (`getPathType`), `Path.NONE` while unset.
    pub fn path_type(&self) -> Path {
        self.path_type.unwrap_or(Path::None)
    }

    /// The raw path type, `None` while unset (`pathType`, which `write` stores nullable).
    pub const fn raw_path_type(&self) -> Option<Path> {
        self.path_type
    }

    /// Gives it `path` towards `kind` (`TransporterStack#setPath`), telling the in-flight ledger:
    /// a path that had a target is taken out, and one that has a target is put in
    /// (`TransporterManager.remove`/`add`).
    pub fn set_path(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        manager: &mut TransporterManager,
        level: mod_api::LevelRef,
        path: Vec<i64>,
        kind: Path,
        tx: Option<&TransactionContext>,
    ) {
        // Make sure the old path isn't null: only update the flowing stacks when we are changing
        // more than our own stack.
        if self.path_type.is_none() || self.path_type.is_some_and(Path::has_target) {
            manager.remove(host, level, self, tx);
        }
        self.path_to_target = path;
        self.path_type = Some(kind);
        if kind.has_target() {
            manager.add(host, level, self, tx);
        }
    }

    /// The packed position of the destination (`getDest`).
    pub fn dest(&self) -> Option<i64> {
        self.path_to_target.first().copied()
    }

    /// Sets the path without telling the in-flight ledger, for a test that builds a stack by hand.
    #[cfg(test)]
    pub(crate) fn set_raw_path(&mut self, path: Vec<i64>) {
        self.path_to_target = path;
    }

    /// Sets the path type without telling the in-flight ledger, for a test.
    #[cfg(test)]
    pub(crate) fn set_raw_path_type(&mut self, kind: Option<Path>) {
        self.path_type = kind;
    }

    /// The side of the destination the last transmitter emits on (`getSideOfDest`):
    /// `WorldUtils.sideDifference(lastTransporter, dest)`.
    pub fn side_of_dest(&self) -> Option<Direction> {
        if !self.has_path() {
            return None;
        }
        let last_transporter = self.path_to_target[1];
        side_difference(last_transporter, self.path_to_target[0])
    }

    /// Whether `transporter` is where its path ends (`isFinal`): the destination when it has a
    /// target, else the first entry of an idle path.
    pub fn is_final(&self, transporter: &dyn Transporter) -> bool {
        let index = usize::from(self.path_type().has_target());
        self.path_to_target
            .get(index)
            .is_some_and(|pos| *pos == transporter.world_position_long())
    }

    /// Records the client's neighbours for its position (`updateForPos`, server side).
    pub fn update_for_pos(&mut self, pos: i64) {
        self.client_next = self.next_at(pos);
        self.client_prev = self.prev_at(pos);
    }

    /// The next position on the path, from `transporter` (`getNext`): the client's copy on the
    /// client, the path's own answer on the server.
    pub fn next(&self, transporter: &dyn Transporter, client_side: bool) -> i64 {
        if client_side {
            self.client_next
        } else {
            self.next_at(transporter.world_position_long())
        }
    }

    /// The previous position on the path, from `transporter` (`getPrev`).
    pub fn prev(&self, transporter: &dyn Transporter, client_side: bool) -> i64 {
        if client_side {
            self.client_prev
        } else {
            self.prev_at(transporter.world_position_long())
        }
    }

    /// `getNext(long pos)`: the entry one before `pos`, or [`NO_POS`].
    pub fn next_at(&self, pos: i64) -> i64 {
        match self.path_to_target.iter().position(|entry| *entry == pos) {
            Some(0) | None => NO_POS,
            Some(index) => self.path_to_target[index - 1],
        }
    }

    /// `getPrev(long pos)`: the entry one after `pos`, or — `indexOf(pos) + 1` being `0` when
    /// `pos` is not on the path — the first entry, and the original location past the end.
    pub fn prev_at(&self, pos: i64) -> i64 {
        let index = self
            .path_to_target
            .iter()
            .position(|entry| *entry == pos)
            .map_or(0, |index| index + 1);
        self.path_to_target
            .get(index)
            .copied()
            .unwrap_or(self.original_location)
    }

    /// The side the stack is crossing at `transporter` (`getSide`): below half way it faces the
    /// position it came from, at or above it the one it is going to, and [`Direction::Down`] when
    /// Mekanism's `sideDifference` answers null.
    pub fn side(&self, transporter: &dyn Transporter, client_side: bool) -> Direction {
        let here = transporter.world_position_long();
        if client_side {
            self.side_client(here)
        } else {
            self.side_server(here)
        }
    }

    /// The direction of travel from the neighbours in the client update.
    pub fn side_client(&self, here: i64) -> Direction {
        self.side_between(here, self.client_prev, self.client_next)
    }

    /// The server's [`getSide`](Self::side), from the path alone: no client copies involved.
    pub fn side_server(&self, here: i64) -> Direction {
        self.side_between(here, self.prev_at(here), self.next_at(here))
    }

    /// `side_between`, the body of `getSide`.
    fn side_between(&self, here: i64, prev: i64, next: i64) -> Direction {
        if self.progress < 50 {
            if is_no_pos(prev) {
                return Direction::Down;
            }
            side_difference(here, prev).unwrap_or(Direction::Down)
        } else {
            if is_no_pos(next) {
                return Direction::Down;
            }
            side_difference(next, here).unwrap_or(Direction::Down)
        }
    }

    /// [`is_final`](Self::is_final) from the position alone.
    pub fn is_final_at(&self, pos: i64) -> bool {
        let index = usize::from(self.path_type().has_target());
        self.path_to_target.get(index) == Some(&pos)
    }

    /// The direction from `pos` towards `target` (`getSide(pos, target)`).
    pub fn side_to(pos: i64, target: i64) -> Direction {
        if is_no_pos(target) {
            return Direction::Down;
        }
        side_difference(target, pos).unwrap_or(Direction::Down)
    }

    /// Whether the stack may enter `transporter` from `from`
    /// (`canInsertToTransporter(transporter, from, transporterFrom)`): the transporter's colour is
    /// unset or matches the stack's, and it connects both ways.
    pub fn can_insert_to_transporter(
        &self,
        transporter: Option<&dyn Transporter>,
        from: Direction,
        transporter_from: Option<&dyn Transporter>,
    ) -> bool {
        let Some(transporter) = transporter else {
            return false;
        };
        let color = transporter.color();
        (color.is_none() || color == self.color)
            && transporter.can_connect_mutual(from.opposite(), transporter_from)
    }

    /// The client's view of this stack (`TransporterStack.STREAM_CODEC`'s fields).
    ///
    /// `clientNext`/`clientPrev` are the ones the sender recorded with
    /// [`update_for_pos`](Self::update_for_pos), exactly as `writeToUpdateTag` reads them back
    /// from `getNext`/`getPrev`.
    pub fn to_wire(&self, host: &dyn Host) -> TransporterStackWire {
        let (next, prev) = (self.client_next, self.client_prev);
        TransporterStackWire {
            color: self.color,
            progress: self.progress,
            original_location: self.original_location,
            path_type: self.path_type(),
            client_next: (!is_no_pos(next)).then_some(next),
            client_prev: (!is_no_pos(prev)).then_some(prev),
            item: match self.item.resource() {
                Some(item) => match item_identifier(host, item) {
                    Some(id) => ItemAndCount::new(id, self.item.amount()),
                    None => ItemAndCount::empty(),
                },
                None => ItemAndCount::empty(),
            },
        }
    }

    /// Fills this stack from the wire form, keeping what the codec does not carry — the path
    /// itself, `initiatedPath`, `idleDir`, the home position and side. Mirrors
    /// `TransporterStack.STREAM_CODEC`'s constructor, including its `progress == 0` → `5`
    /// correction, which the sender relies on to make a fresh stack start mid-block.
    pub fn apply_wire(&mut self, host: &dyn Host, wire: &TransporterStackWire) {
        self.color = wire.color;
        self.progress = if wire.progress == 0 { 5 } else { wire.progress };
        self.original_location = wire.original_location;
        self.path_type = Some(wire.path_type);
        self.client_next = wire.client_next.unwrap_or(NO_POS);
        self.client_prev = wire.client_prev.unwrap_or(NO_POS);
        self.item = match &wire.item.item {
            Some(id) => match resource_from_identifier(host, id) {
                Some(resource) => {
                    LargeResourceStack::of_opt(Some(resource), wire.item.amount.max(0))
                        .expect("a non-negative count is a valid stack")
                }
                None => LargeResourceStack::empty(),
            },
            None => LargeResourceStack::empty(),
        };
    }

    /// `writeToUpdateTag`: the common fields plus the path type and the two neighbours, which the
    /// update tag writes only when they are set.
    pub fn write_to_update_tag(
        &self,
        lookup: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) {
        self.write_common(lookup, output);
        output.insert(
            JavaString::from(keys::PATH_TYPE),
            Tag::String(path_name(self.path_type()).into()),
        );
        if !is_no_pos(self.client_next) {
            output.insert(JavaString::from(keys::NEXT), Tag::Long(self.client_next));
        }
        if !is_no_pos(self.client_prev) {
            output.insert(
                JavaString::from(keys::PREVIOUS),
                Tag::Long(self.client_prev),
            );
        }
    }

    /// `write`: the common fields, the path type and idle direction, the home position when set,
    /// and the home side.
    pub fn write(&self, lookup: &(impl ItemIdLookup + ?Sized), output: &mut Compound) {
        self.write_common(lookup, output);
        if let Some(kind) = self.path_type {
            output.insert(
                JavaString::from(keys::PATH_TYPE),
                Tag::String(path_name(kind).into()),
            );
        }
        if let Some(side) = self.idle_dir {
            output.insert(
                JavaString::from(keys::IDLE_DIR),
                Tag::String(direction_name(side).into()),
            );
        }
        if !is_no_pos(self.home_location) {
            output.insert(
                JavaString::from(keys::HOME_LOCATION),
                Tag::Long(self.home_location),
            );
        }
        if let Some(side) = self.home_side {
            output.insert(
                JavaString::from(keys::HOME_SIDE),
                Tag::String(direction_name(side).into()),
            );
        }
    }

    /// `writeCommon`: the colour, the progress, the original location and the item.
    fn write_common(&self, lookup: &(impl ItemIdLookup + ?Sized), output: &mut Compound) {
        if let Some(color) = self.color {
            output.insert(
                JavaString::from(keys::COLOR),
                Tag::String(color.registry_prefix().into()),
            );
        }
        output.insert(JavaString::from(keys::PROGRESS), Tag::Int(self.progress));
        output.insert(
            JavaString::from(keys::ORIGINAL_LOCATION),
            Tag::Long(self.original_location),
        );
        // `LargeResourceStack.ITEM_HELPER.storeNonEmpty`: the stack helper's codec, which is
        // `{type: <the item, one of it>, amount: <the count as a long>}`.
        if let Some(item) = self.item.resource() {
            output.insert(
                JavaString::from(keys::ITEM),
                Tag::Compound(large_stack_nbt(lookup, item, self.item.amount())),
            );
        }
    }

    /// `TransporterStack.read`: the fields the tile's saved compound carries.
    pub fn read(lookup: &(impl ItemIdLookup + ?Sized), input: &Compound) -> Self {
        let mut stack = Self::read_from_update(lookup, input);
        stack.idle_dir = read_direction(input, keys::IDLE_DIR);
        stack.home_location = read_long(input, keys::HOME_LOCATION, NO_POS);
        stack.home_side = read_direction(input, keys::HOME_SIDE);
        stack
    }

    /// `TransporterStack.readFromUpdate`: the fields the update tag carries.
    pub fn read_from_update(lookup: &(impl ItemIdLookup + ?Sized), input: &Compound) -> Self {
        let mut stack = Self::new();
        stack.color = read_color(input);
        stack.progress = read_int(input, keys::PROGRESS, 0);
        stack.original_location = read_long(input, keys::ORIGINAL_LOCATION, NO_POS);
        stack.path_type = read_path(input);
        stack.item = read_item(lookup, input);
        stack
    }
}

/// `WorldUtils.sideDifference(long, long)`: the direction from `other` to `pos`, when they are
/// exactly one block apart.
pub fn side_difference(pos: i64, other: i64) -> Option<Direction> {
    mekanism_helpers::side_difference(pos, other)
}

/// `WorldUtils.relativePos(long, Direction)`.
pub fn relative_pos(pos: i64, side: Direction) -> i64 {
    let p = BlockPos::unpack(pos);
    let [dx, dy, dz] = side.normal();
    BlockPos::new(p.x + dx, p.y + dy, p.z + dz).pack()
}

/// `Path.getSerializedName`: the name the codec and the save file use.
pub const fn path_name(path: Path) -> &'static str {
    match path {
        Path::Dest => "dest",
        Path::Home => "home",
        Path::None => "none",
    }
}

/// `StringRepresentable.fromEnum(Path::values)`'s decode.
pub fn path_from_name(name: &str) -> Option<Path> {
    match name {
        "dest" => Some(Path::Dest),
        "home" => Some(Path::Home),
        "none" => Some(Path::None),
        _ => None,
    }
}

/// `Direction.CODEC`'s value: vanilla's serialized name.
pub const fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

/// `Direction.CODEC`'s decode.
pub fn direction_from_name(name: &str) -> Option<Direction> {
    match name {
        "down" => Some(Direction::Down),
        "up" => Some(Direction::Up),
        "north" => Some(Direction::North),
        "south" => Some(Direction::South),
        "west" => Some(Direction::West),
        "east" => Some(Direction::East),
        _ => None,
    }
}

/// The item's registry id, as the wire form carries it (`ItemResource`'s stack-to-codec).
///
/// The mod API names an item from its one-item NBT compound (`ItemStack.to_nbt`'s `id`) rather than
/// from a bare key; see `docs/gaps/port-e7.md`.
pub fn item_identifier(host: &dyn Host, item: &ItemResource) -> Option<Identifier> {
    let stack = item.to_stack(1)?;
    let nbt = stack.to_nbt(host)?;
    let Tag::String(id) = nbt.get(&JavaString::from("id"))? else {
        return None;
    };
    Identifier::parse(&id.to_string_lossy())
        .inspect_err(|error| log::error!("Reading saved transporter item identifier: {error:?}"))
        .ok()
}

/// The item a wire id names, through the host's registry (`ItemStack.CODEC`'s decode).
pub fn resource_from_identifier(host: &dyn Host, id: &Identifier) -> Option<ItemResource> {
    let key = host.item_key(id)?;
    Some(ItemResource::of(&ItemStack::new(key, 1)?))
}

fn read_color(input: &Compound) -> Option<EnumColor> {
    match input.get(&JavaString::from(keys::COLOR)) {
        Some(Tag::String(name)) => EnumColor::from_serialized_name(&name.to_string_lossy()),
        _ => None,
    }
}

fn read_path(input: &Compound) -> Option<Path> {
    match input.get(&JavaString::from(keys::PATH_TYPE)) {
        Some(Tag::String(name)) => path_from_name(&name.to_string_lossy()),
        _ => None,
    }
}

pub(crate) fn read_direction(input: &Compound, key: &str) -> Option<Direction> {
    match input.get(&JavaString::from(key)) {
        Some(Tag::String(name)) => direction_from_name(&name.to_string_lossy()),
        _ => None,
    }
}

pub(crate) fn read_long(input: &Compound, key: &str, default: i64) -> i64 {
    match input.get(&JavaString::from(key)) {
        Some(Tag::Long(value)) => *value,
        Some(Tag::Int(value)) => i64::from(*value),
        _ => default,
    }
}

pub(crate) fn read_int(input: &Compound, key: &str, default: i32) -> i32 {
    match input.get(&JavaString::from(key)) {
        Some(Tag::Int(value)) => *value,
        Some(Tag::Byte(value)) => i32::from(*value),
        Some(Tag::Short(value)) => i32::from(*value),
        _ => default,
    }
}

/// `LargeResourceStack.ITEM_HELPER.readOrEmpty(input, ITEM)`.
fn read_item(
    lookup: &(impl ItemIdLookup + ?Sized),
    input: &Compound,
) -> LargeResourceStack<ItemResource> {
    let Some(Tag::Compound(saved)) = input.get(&JavaString::from(keys::ITEM)) else {
        return LargeResourceStack::empty();
    };
    let Some(Tag::Compound(kind)) = saved.get(&JavaString::from(keys::TYPE)) else {
        return LargeResourceStack::empty();
    };
    let Some(stack) = ItemStack::from_nbt(lookup, kind) else {
        return LargeResourceStack::empty();
    };
    let amount = read_long(saved, keys::AMOUNT, 0);
    LargeResourceStack::of_opt(Some(ItemResource::of(&stack)), amount.max(0))
        .expect("a non-negative count is a valid stack")
}

/// `LargeResourceStack.ITEM_HELPER.codec`: `{type: <one item>, amount: <long>}`
/// (`RecordCodecBuilder` over `SerializationConstants.TYPE` and `AMOUNT`), which collapses an empty
/// resource or a zero amount to the empty stack.
pub fn large_stack_nbt(
    lookup: &(impl ItemIdLookup + ?Sized),
    item: &ItemResource,
    amount: i64,
) -> Compound {
    let mut saved = Compound::new();
    if let Some(kind) = item.to_stack(1)
        && let Some(tag) = kind.to_nbt(lookup)
    {
        saved.insert(JavaString::from(keys::TYPE), Tag::Compound(tag));
    }
    saved.insert(JavaString::from(keys::AMOUNT), Tag::Long(amount.max(0)));
    saved
}
