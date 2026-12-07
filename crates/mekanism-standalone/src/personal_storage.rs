// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The personal storage (`TileEntityPersonalStorage`), its barrel and its chest.
//!
//! A personal storage is a 54-slot container whose contents live on the *item* (package B8's
//! `PersonalStorageManager`), not in the block: the block shows the slots a player carries and
//! writes them back to the item. What is left of the tile is the door:
//!
//! - **who may touch the slots**: a manual interaction always may (a player with the menu open is
//!   allowed, and is booted if the security mode changes under them), automation only while the
//!   block is public (`getEffectiveSecurityMode(...) == PUBLIC`).
//! - **the openers counter** (vanilla's `ContainerOpenersCounter`): the block opens and closes, the
//!   count goes to the client as a block event, and `recheckOpen` closes a menu whose owner walked
//!   away.
//! - **the sounds and the stat**: a barrel plays the barrel's open/close sound from the facing side
//!   and counts `minecraft:open_barrel`; the chest plays the chest's and counts
//!   `minecraft:open_chest`; opening either angers nearby piglins.
//! - **the chest's lid**: vanilla's `ChestLidController`, 0.1 degrees a tick toward open or closed.
//! - **the chest's ceiling**: a chest whose block above is a redstone conductor refuses to open.
//!
//! Both blocks refuse to write their item slots into the dropped item (`persistsToItem`), because
//! the item is where the slots are already.

use mekanism_api::AutomationType;
use mekanism_api::security::SecurityMode;
use mekanism_api::security::more_restrictive;
use mekanism_inventory::personal_storage::PERSONAL_STORAGE_SLOTS;
use mod_api::Direction;
use std::collections::HashSet;

/// The block event id vanilla uses for "the container's opener count changed"
/// (`ChestBlock.EVENT_SET_OPEN_COUNT`).
pub const EVENT_SET_OPEN_COUNT: i32 = 1;

/// The custom stat a barrel's menu counts (`Stats.OPEN_BARREL`).
pub const OPEN_BARREL_STAT: &str = "minecraft:open_barrel";
/// The custom stat a chest's menu counts (`Stats.OPEN_CHEST`).
pub const OPEN_CHEST_STAT: &str = "minecraft:open_chest";

/// How far the chest lid moves each tick (`ChestLidController`'s `0.1F`).
pub const LID_STEP: f32 = 0.1;

/// Whether a slot may be touched (`getInitialInventory`'s `canInteract`).
///
/// A manual interaction is always allowed, and automation only while the storage is public.
pub const fn can_interact(automation_type: AutomationType, mode: SecurityMode) -> bool {
    automation_type.is_manual() || matches!(mode, SecurityMode::Public)
}

/// Which personal storage a block is, for its sound, stat and shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PersonalStorageKind {
    /// `TileEntityPersonalBarrel`: barrel sounds, `BarrelBlock.OPEN`.
    Barrel,
    /// `TileEntityPersonalChest`: chest sounds and a lid.
    Chest,
}

impl PersonalStorageKind {
    /// Parses a personal storage block/item id (`MekanismBlocks.PERSONAL_BARREL` / `PERSONAL_CHEST`).
    pub fn from_block_id(id: &str) -> Option<Self> {
        match id {
            "mekanism:personal_barrel" => Some(Self::Barrel),
            "mekanism:personal_chest" => Some(Self::Chest),
            _ => None,
        }
    }

    /// The canonical block/item id for this kind.
    pub const fn block_id(self) -> &'static str {
        match self {
            Self::Barrel => "mekanism:personal_barrel",
            Self::Chest => "mekanism:personal_chest",
        }
    }

    /// The custom stat its menu counts (`getStat`).
    pub const fn stat(self) -> &'static str {
        match self {
            Self::Barrel => OPEN_BARREL_STAT,
            Self::Chest => OPEN_CHEST_STAT,
        }
    }

    /// The sound event of opening (`onOpen`).
    pub const fn open_sound(self) -> &'static str {
        match self {
            Self::Barrel => "minecraft:block.barrel.open",
            Self::Chest => "minecraft:block.chest.open",
        }
    }

    /// The sound event of closing (`onClose`).
    pub const fn close_sound(self) -> &'static str {
        match self {
            Self::Barrel => "minecraft:block.barrel.close",
            Self::Chest => "minecraft:block.chest.close",
        }
    }

    /// The sound origin, volume and pitch for this storage kind (`onOpen` / `onClose`).
    pub fn sound_at(self, pos: [i32; 3], facing: Direction, random: f32) -> ([f64; 3], f32, f32) {
        match self {
            Self::Barrel => barrel_sound(pos, facing, random),
            Self::Chest => chest_sound(pos, random),
        }
    }
}

/// Where a barrel's open sound is played, and at what pitch (`playSound`).
///
/// The barrel plays from the middle of the face it opens towards (`BarrelBlock.FACING`), at
/// `0.5F` volume and `level.random.nextFloat() * 0.1F + 0.9F` pitch. `random` is the draw from the
/// level's own stream, taken in vanilla's order by the caller.
pub fn barrel_sound(pos: [i32; 3], facing: Direction, random: f32) -> ([f64; 3], f32, f32) {
    let step = facing.normal();
    let x = f64::from(pos[0]) + 0.5 + f64::from(step[0]) / 2.0;
    let y = f64::from(pos[1]) + 0.5 + f64::from(step[1]) / 2.0;
    let z = f64::from(pos[2]) + 0.5 + f64::from(step[2]) / 2.0;
    ([x, y, z], 0.5, random * 0.1 + 0.9)
}

/// Where a chest's open/close sound is played, and at what pitch (`ChestBlockEntity.playSound`,
/// single chest: block centre at volume `0.5F`, pitch `random * 0.1F + 0.9F`).
pub fn chest_sound(pos: [i32; 3], random: f32) -> ([f64; 3], f32, f32) {
    (
        [
            f64::from(pos[0]) + 0.5,
            f64::from(pos[1]) + 0.5,
            f64::from(pos[2]) + 0.5,
        ],
        0.5,
        random * 0.1 + 0.9,
    )
}

/// Result of updating a personal storage block's [`OpenersCounter`]
/// (`ContainerOpenersCounter`, `TileEntityPersonalStorage.java:38-58`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenerChange {
    /// Count transitioned from `0` to `> 0` (`onOpen`).
    pub opened: bool,
    /// Count transitioned from `> 0` to `0` (`onClose`).
    pub closed: bool,
    /// New viewer count when the count changed (`openerCountChanged` -> `EVENT_SET_OPEN_COUNT`).
    pub new_count: Option<i32>,
}

/// Server-side viewer tracker for a placed personal storage block
/// (`TileEntityPersonalStorage.openersCounter`, `TileEntityPersonalStorage.java:38-58, 79-98`).
#[derive(Clone, Debug, Default)]
pub struct OpenersCounter {
    viewers: HashSet<u128>,
}

impl OpenersCounter {
    /// Creates an empty counter.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of non-spectator viewers currently looking into this block.
    pub fn count(&self) -> usize {
        self.viewers.len()
    }

    /// Snapshot of current viewer UUIDs, for security re-validation (`BlockSecurityUtils.securityChanged`).
    pub fn viewers(&self) -> Vec<u128> {
        self.viewers.iter().copied().collect()
    }

    /// Records `player` opening this block (`incrementOpeners`, `TileEntityPersonalStorage.java:82`).
    pub fn open(&mut self, player: u128) -> OpenerChange {
        let old = self.viewers.len();
        self.viewers.insert(player);
        self.transition(old)
    }

    /// Records `player` closing this block (`decrementOpeners`, `TileEntityPersonalStorage.java:90`).
    pub fn close(&mut self, player: u128) -> OpenerChange {
        let old = self.viewers.len();
        self.viewers.remove(&player);
        self.transition(old)
    }

    /// Drops any tracked viewer for whom `is_still_open` returns `false`
    /// (`recheckOpeners`, `TileEntityPersonalStorage.java:94-98`).
    pub fn recheck(&mut self, mut is_still_open: impl FnMut(u128) -> bool) -> OpenerChange {
        let old = self.viewers.len();
        self.viewers.retain(|&uuid| is_still_open(uuid));
        self.transition(old)
    }

    fn transition(&self, old: usize) -> OpenerChange {
        let new = self.viewers.len();
        if old == new {
            return OpenerChange::default();
        }
        OpenerChange {
            opened: old == 0 && new > 0,
            closed: old > 0 && new == 0,
            new_count: Some(new.min(i32::MAX as usize) as i32),
        }
    }
}

/// Vanilla's chest lid (`ChestLidController`): openness eases 0.1 a tick toward the target.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChestLid {
    openness: f32,
    previous: f32,
    open: bool,
}

impl ChestLid {
    /// A closed lid.
    pub fn new() -> Self {
        Self::default()
    }

    /// `shouldBeOpen`: the block event's `type > 0`.
    pub fn should_be_open(&mut self, open: bool) {
        self.open = open;
    }

    /// `tickLid`: move 0.1 toward the target, clamped to `0..=1`.
    pub fn tick(&mut self) {
        self.previous = self.openness;
        let step = if self.open { LID_STEP } else { -LID_STEP };
        self.openness = (self.openness + step).clamp(0.0, 1.0);
    }

    /// `getOpenness(partialTicks)`: the tick's two samples interpolated.
    pub fn openness(&self, partial: f32) -> f32 {
        self.previous + (self.openness - self.previous) * partial
    }

    /// Whether the lid is fully open.
    pub fn is_open(&self) -> bool {
        self.openness >= 1.0
    }
}

/// Whether a chest refuses to open because something solid is above it
/// (`getBlockState(above).isRedstoneConductor`).
pub const fn blocked_from_above(above_is_redstone_conductor: bool) -> bool {
    above_is_redstone_conductor
}

/// Whether the storage's item slots are saved into the dropped item (`persistsToItem`).
///
/// Never: the slots live in the item the storage was placed from, so a dropped storage must not
/// overwrite them with an empty block's contents.
pub const fn persists_item_slots() -> bool {
    false
}

/// The slot count of a personal storage (`PersonalStorageManager#createSlots`: six rows of nine).
pub const SLOT_COUNT: usize = PERSONAL_STORAGE_SLOTS;

/// Whether changing the security mode from `old` to `new` may lock someone out, so open menus have
/// to be re-checked (`ISecurityUtils.moreRestrictive`).
pub const fn should_validate_access(old: SecurityMode, new: SecurityMode) -> bool {
    more_restrictive(old, new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_personal_storage_has_fifty_four_slots() {
        assert_eq!(SLOT_COUNT, 54);
        assert!(!persists_item_slots());
    }

    #[test]
    fn automation_needs_a_public_storage_but_a_player_does_not() {
        // `automationType.isManual()` is the GUI; internal and external automation both need the
        // storage to be public (`TileEntityPersonalStorage.getInitialInventory`'s `canInteract`).
        assert!(can_interact(AutomationType::Manual, SecurityMode::Private));
        assert!(!can_interact(
            AutomationType::Internal,
            SecurityMode::Private
        ));
        assert!(!can_interact(
            AutomationType::External,
            SecurityMode::Private
        ));
        assert!(can_interact(AutomationType::Internal, SecurityMode::Public));
        assert!(can_interact(AutomationType::External, SecurityMode::Public));
    }

    #[test]
    fn the_kinds_carry_mekanisms_sounds_and_stats() {
        assert_eq!(PersonalStorageKind::Barrel.stat(), "minecraft:open_barrel");
        assert_eq!(PersonalStorageKind::Chest.stat(), "minecraft:open_chest");
        assert_eq!(
            PersonalStorageKind::Barrel.open_sound(),
            "minecraft:block.barrel.open"
        );
        assert_eq!(
            PersonalStorageKind::Chest.close_sound(),
            "minecraft:block.chest.close"
        );
    }

    #[test]
    fn a_barrel_speaks_from_the_face_it_opens_towards() {
        // Facing north: half a block towards -Z, at 0.5 volume; the pitch is the level draw's
        // `nextFloat() * 0.1 + 0.9`.
        let (pos, volume, pitch) = barrel_sound([10, 64, 10], Direction::North, 0.0);
        assert_eq!(pos, [10.5, 64.5, 10.0]);
        assert_eq!(volume, 0.5);
        assert!((pitch - 0.9).abs() < 1e-6);
        let (_, _, pitch) = barrel_sound([0, 0, 0], Direction::North, 0.999);
        assert!(pitch > 0.99 && pitch < 1.0);
    }

    #[test]
    fn the_chest_lid_opens_and_closes_a_tenth_a_tick() {
        let mut lid = ChestLid::new();
        lid.should_be_open(true);
        lid.tick();
        assert!(!lid.is_open());
        assert!((lid.openness(1.0) - 0.1).abs() < 1e-6);
        // Ten ticks to one, and no further.
        for _ in 0..12 {
            lid.tick();
        }
        assert!(lid.is_open());
        assert_eq!(lid.openness(1.0), 1.0);
        // Closing is symmetric, and the partial tick interpolates the two samples.
        lid.should_be_open(false);
        lid.tick();
        assert!((lid.openness(1.0) - 0.9).abs() < 1e-6);
        assert!((lid.openness(0.5) - 0.95).abs() < 1e-6);
    }

    #[test]
    fn a_chest_under_a_solid_block_refuses_to_open() {
        assert!(blocked_from_above(true));
        assert!(!blocked_from_above(false));
        // Becoming stricter re-checks every open menu; becoming looser does not.
        assert!(should_validate_access(
            SecurityMode::Public,
            SecurityMode::Private
        ));
        assert!(!should_validate_access(
            SecurityMode::Private,
            SecurityMode::Public
        ));
        assert!(!should_validate_access(
            SecurityMode::Private,
            SecurityMode::Private
        ));
    }

    #[test]
    fn openers_counter_tracks_transitions_and_rechecks_departed_viewers() {
        let mut counter = OpenersCounter::new();
        assert_eq!(counter.count(), 0);

        // First viewer opens -> opened + count 1 (`TileEntityPersonalStorage.java:38-58`).
        assert_eq!(
            counter.open(1),
            OpenerChange {
                opened: true,
                closed: false,
                new_count: Some(1)
            }
        );
        // Same viewer again -> no change.
        assert_eq!(counter.open(1), OpenerChange::default());
        // Second viewer -> count 2, not a 0->1 transition.
        assert_eq!(
            counter.open(2),
            OpenerChange {
                opened: false,
                closed: false,
                new_count: Some(2)
            }
        );
        // First viewer closes -> count 1, not yet closed.
        assert_eq!(
            counter.close(1),
            OpenerChange {
                opened: false,
                closed: false,
                new_count: Some(1)
            }
        );
        // Recheck drops departed viewer 2 -> closed + count 0.
        assert_eq!(
            counter.recheck(|_| false),
            OpenerChange {
                opened: false,
                closed: true,
                new_count: Some(0)
            }
        );
        assert_eq!(counter.count(), 0);
    }

    #[test]
    fn chest_sound_and_kind_lookup_match_upstream() {
        assert_eq!(
            PersonalStorageKind::from_block_id("mekanism:personal_barrel"),
            Some(PersonalStorageKind::Barrel)
        );
        assert_eq!(
            PersonalStorageKind::from_block_id("mekanism:personal_chest"),
            Some(PersonalStorageKind::Chest)
        );
        assert_eq!(PersonalStorageKind::from_block_id("minecraft:chest"), None);

        let (pos, volume, pitch) =
            PersonalStorageKind::Chest.sound_at([4, 64, -2], Direction::North, 0.5);
        assert_eq!(pos, [4.5, 64.5, -1.5]);
        assert_eq!(volume, 0.5);
        assert!((pitch - 0.95).abs() < 1e-6);
    }
}
