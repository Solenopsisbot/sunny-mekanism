// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The laser tractor beam (`TileEntityLaserTractorBeam`): a receptor laser that pulls in what its
//! beam hits instead of hurting it.
//!
//! It is a receptor, so a beam aimed at it charges it (`can_lasers_dig` is false), and its own beam
//! collects:
//!
//! - **items**: each item entity the beam hits is inserted into the 27-slot inventory. All of it:
//!   the entity is discarded. Some of it: the stack is shrunk and the beam carries on to the next
//!   entity. None of it: the item is left alone.
//! - **blocks it breaks**: the drops go into the same inventory, and what does not fit is spawned
//!   at `pos + facing * 2` moving back towards the beam (so a full beam still appears to pull the
//!   item in);
//! - **experience**: with the `mekanism:xp_containment` upgrade installed, the experience a broken
//!   block would drop is stored (up to `i32::MAX`) instead; the GUI and `/` commands can then pop
//!   it into a player. Without the upgrade, or on the client before it is told, the experience is
//!   dropped as usual.
//!
//! A broken tractor beam drops its stored experience (`preRemoveSideEffects`).

use mekanism_api::serialization_constants;
use mod_api::{Compound, JavaString, Tag};

/// The number of slots a tractor beam collects into (`9 * 3`).
pub const SLOTS: usize = 27;

/// The stored experience and the containment flag (`storedExperience` and the client's copy of the
/// upgrade).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TractorBeamState {
    stored_experience: i32,
    client_has_containment: bool,
}

impl TractorBeamState {
    /// A tractor beam with no experience stored.
    pub fn new() -> Self {
        Self::default()
    }

    /// The experience it holds (`storedExperience`).
    pub const fn stored_experience(&self) -> i32 {
        self.stored_experience
    }

    /// `hasXpContainment`: on the client the synced flag, on the server whether the upgrade is
    /// installed (or the upgrade is not a loaded registry entry, which Java treats as "present").
    pub fn has_xp_containment(
        &self,
        client_side: bool,
        upgrade_entry_known: bool,
        installed: i32,
    ) -> bool {
        if client_side {
            return self.client_has_containment;
        }
        !upgrade_entry_known || installed > 0
    }

    /// `setClientHasContainment`: the menu sync's value.
    pub fn set_client_has_containment(&mut self, has: bool) {
        self.client_has_containment = has;
    }

    /// `handleBreakBlock`'s experience half: store the experience when it fits, and answer what is
    /// left to drop.
    ///
    /// `experience` is the block's drop experience and `has_containment` [`has_xp_containment`]'s
    /// answer. Answers the experience that still has to be given out (0 when all of it was stored).
    pub fn contain_experience(&mut self, experience: i32, has_containment: bool) -> i32 {
        if experience <= 0 || !has_containment {
            return experience;
        }
        // `int roomFor = Integer.MAX_VALUE - storedExperience;`
        let room = i32::MAX - self.stored_experience;
        if experience <= room {
            self.stored_experience += experience;
        } else {
            self.stored_experience = i32::MAX;
        }
        0
    }

    /// `popExperience`: take everything out, which a player receives.
    pub fn pop_experience(&mut self) -> i32 {
        std::mem::take(&mut self.stored_experience)
    }

    /// `loadAdditional`: the stored experience.
    pub fn read(&mut self, tag: &Compound) {
        self.stored_experience =
            match tag.get(&JavaString::from(serialization_constants::EXPERIENCE)) {
                Some(Tag::Int(experience)) => *experience,
                _ => 0,
            };
    }

    /// `saveAdditional`.
    pub fn write(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::EXPERIENCE),
            Tag::Int(self.stored_experience),
        );
    }
}

/// What collecting one item entity did (`handleHitItem`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemPickup {
    /// How many of the stack fit into the inventory.
    pub inserted: i32,
    /// The stack's count after the pickup.
    pub remaining: i32,
    /// Whether the entity is consumed (`inserted == count`).
    pub discard: bool,
}

/// `handleHitItem`: insert as much of `count` as fits and answer what is left.
///
/// `inserted` is the inventory's answer for `count` items; the shape of the answer is Java's:
/// a complete insert discards the entity, a partial one shrinks the stack and lets the beam carry
/// on, and none at all leaves the item for the beam to keep passing over.
pub fn pickup(count: i32, inserted: i32) -> ItemPickup {
    let inserted = inserted.clamp(0, count);
    ItemPickup {
        inserted,
        remaining: count - inserted,
        discard: inserted == count,
    }
}

/// Where a drop that did not fit is spawned: `pos + facing * 2`, pushed back along
/// `direction.getOpposite()`.
pub fn overflow_drop_pos(pos: [i32; 3], direction: mod_api::Direction) -> [i32; 3] {
    let [dx, dy, dz] = direction.normal();
    [pos[0] + 2 * dx, pos[1] + 2 * dy, pos[2] + 2 * dz]
}

/// Spawn position and momentum for an overflow drop (`TileEntityLaserTractorBeam.java:150-155`,
/// `Block.popResourceFromFace(level, worldPosition.relative(direction, 2), direction.getOpposite(), stack)`).
///
/// The opposite direction pulls the spilled item back toward the tractor beam's face.
pub fn overflow_drop_spawn(pos: [i32; 3], direction: mod_api::Direction) -> ([f64; 3], [f64; 3]) {
    let block = overflow_drop_pos(pos, direction);
    let opposite = direction.opposite();
    let [ox, oy, oz] = opposite.normal();
    let spawn_pos = [
        f64::from(block[0]) + 0.5 + f64::from(ox) * 0.5,
        f64::from(block[1]) + 0.5 + f64::from(oy) * 0.5 - 0.125,
        f64::from(block[2]) + 0.5 + f64::from(oz) * 0.5,
    ];
    let motion = [
        f64::from(ox) * 0.1,
        f64::from(oy) * 0.1 + 0.1,
        f64::from(oz) * 0.1,
    ];
    (spawn_pos, motion)
}

/// Inserts `count` of `resource` into the 27-slot collector inventory in Java's order:
/// first into slots already holding a matching resource, then into empty slots
/// (`IMekanismResourceHandler.insert`, `TileEntityLaserTractorBeam.java:145, 166`).
pub fn insert_into_collector(
    slots: &[std::sync::Arc<mekanism_inventory::slot::BasicInventorySlot>],
    resource: &mod_api::ItemResource,
    count: i32,
    host: &mut dyn mod_api::ServerHost,
    tx: &mod_api::TransactionContext,
) -> Result<i32, mekanism_api::resource::TransferError> {
    use mekanism_api::AutomationType;
    use mekanism_api::resource::ResourceContainer;

    if count <= 0 {
        return Ok(0);
    }
    let mut remaining = count;
    // Pass 1: merge into non-empty slots with the same resource (`IMekanismResourceHandler.insert`).
    for slot in slots {
        if remaining <= 0 {
            break;
        }
        if !slot.is_empty() {
            let moved = slot.insert(resource, remaining, host, tx, AutomationType::Internal)?;
            remaining -= moved;
        }
    }
    // Pass 2: fill empty slots.
    for slot in slots {
        if remaining <= 0 {
            break;
        }
        if slot.is_empty() {
            let moved = slot.insert(resource, remaining, host, tx, AutomationType::Internal)?;
            remaining -= moved;
        }
    }
    Ok(count - remaining)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installed_upgrade_contains_experience_and_a_missing_one_does_not() {
        let mut state = TractorBeamState::new();
        // No upgrade: the experience drops as usual.
        assert_eq!(state.contain_experience(7, false), 7);
        assert_eq!(state.stored_experience(), 0);
        // Installed: all of it is stored.
        assert_eq!(state.contain_experience(7, true), 0);
        assert_eq!(state.stored_experience(), 7);
        // The store saturates rather than overflowing.
        state = TractorBeamState::new();
        state.contain_experience(i32::MAX - 3, true);
        assert_eq!(state.stored_experience(), i32::MAX - 3);
        state.contain_experience(10, true);
        assert_eq!(state.stored_experience(), i32::MAX);
        // Nothing to contain is nothing to do.
        assert_eq!(state.contain_experience(0, true), 0);
    }

    #[test]
    fn the_containment_flag_is_synced_to_the_client() {
        let mut state = TractorBeamState::new();
        // Server: installed > 0, or the registry has no entry (Java's `xpContainmentUpgrade == null`).
        assert!(state.has_xp_containment(false, true, 1));
        assert!(!state.has_xp_containment(false, true, 0));
        assert!(state.has_xp_containment(false, false, 0));
        // Client: only the synced flag counts.
        assert!(!state.has_xp_containment(true, true, 5));
        state.set_client_has_containment(true);
        assert!(state.has_xp_containment(true, true, 0));
    }

    #[test]
    fn popping_the_experience_empties_the_store() {
        let mut state = TractorBeamState::new();
        state.contain_experience(30, true);
        assert_eq!(state.pop_experience(), 30);
        assert_eq!(state.stored_experience(), 0);
        assert_eq!(state.pop_experience(), 0);
    }

    #[test]
    fn an_item_is_consumed_only_when_all_of_it_fits() {
        assert_eq!(
            pickup(16, 16),
            ItemPickup {
                inserted: 16,
                remaining: 0,
                discard: true
            }
        );
        assert_eq!(
            pickup(16, 10),
            ItemPickup {
                inserted: 10,
                remaining: 6,
                discard: false
            }
        );
        assert_eq!(
            pickup(16, 0),
            ItemPickup {
                inserted: 0,
                remaining: 16,
                discard: false
            }
        );
        // A handler never answers more than it was given.
        assert_eq!(pickup(4, 9).inserted, 4);
    }

    #[test]
    fn an_overflowing_drop_appears_two_blocks_out() {
        assert_eq!(
            overflow_drop_pos([10, 64, 10], mod_api::Direction::East),
            [12, 64, 10]
        );
        assert_eq!(
            overflow_drop_pos([10, 64, 10], mod_api::Direction::Up),
            [10, 66, 10]
        );
        // `TileEntityLaserTractorBeam.java:152-155`: facing East -> block [12, 64, 10], opposite West
        // gives spawn x = 12.0 and motion vx = -0.1 pulling back toward the beam.
        let (spawn_pos, motion) = overflow_drop_spawn([10, 64, 10], mod_api::Direction::East);
        assert_eq!(spawn_pos, [12.0, 64.375, 10.5]);
        assert_eq!(motion, [-0.1, 0.1, 0.0]);
    }

    #[test]
    fn collector_merges_existing_stacks_before_empty_slots_and_caps_at_27_slots() {
        use mekanism_api::resource::ResourceContainer;
        use mekanism_inventory::slot::OutputInventorySlot;
        use mod_api::{HostTransaction, Identifier, ItemResource, ItemStack, prelude::ItemsHost};

        let mut host = mod_api::testing::FakeHost::new();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        host.registries.resolve_items([stone_id.clone()]).unwrap();
        let stone_key = host.item_key(&stone_id).unwrap();
        let stone = ItemResource::of(&ItemStack::new(stone_key, 1).unwrap());

        let slots: Vec<_> = (0..SLOTS)
            .map(|i| {
                OutputInventorySlot::at(None, 8 + (i % 9) as i32 * 18, 16 + (i / 9) as i32 * 18)
                    .base()
                    .clone()
            })
            .collect();
        // Put a partial stack in slot 1 so Pass 1 merges into slot 1 before touching empty slot 0.
        slots[1]
            .set_contents_parts(Some(stone.clone()), 60, None)
            .unwrap();

        host.transaction(|host, tx| -> Result<(), String> {
            let moved = insert_into_collector(&slots, &stone, 10, host, tx)
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(moved, 10);
            assert_eq!(
                slots[1].amount_as_int(),
                64,
                "merged into existing partial stack first"
            );
            assert_eq!(
                slots[0].amount_as_int(),
                6,
                "remainder spilled to first empty slot"
            );
            Ok(())
        })
        .unwrap();

        // Fill all 27 slots to capacity (27 * 64 = 1728); extra items are rejected cleanly.
        for slot in &slots {
            slot.set_contents_parts(Some(stone.clone()), 64, None)
                .unwrap();
        }
        host.transaction(|host, tx| -> Result<(), String> {
            let moved = insert_into_collector(&slots, &stone, 16, host, tx)
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(moved, 0, "full 27-slot collector rejects overflow");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn the_stored_experience_saves_and_loads() {
        let mut state = TractorBeamState::new();
        state.contain_experience(42, true);
        let mut tag = Compound::new();
        state.write(&mut tag);
        let mut read = TractorBeamState::new();
        read.read(&tag);
        assert_eq!(read.stored_experience(), 42);
        assert_eq!(TractorBeamState::new().stored_experience(), 0);
        assert_eq!(SLOTS, 27);
    }
}
