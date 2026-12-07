// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A machine's own menu value, read from the machine itself (`TileEntityMekanism`'s
//! `Syncable*.create(this::getX, value -> field = value)`).
//!
//! Java's tracker closes over a method reference on the tile. The port's machine lives behind the
//! block entity's lock, so a `Fn()` getter cannot borrow it; instead the list carries one reader
//! ([`TrackedList::attach`]) and each tracked value asks it by the name the menu tracks it under
//! (`docs/gaps/port-w35.md`'s "a tracked value whose getter reads the block entity's own field",
//! answered by W41's seam).
//!
//! The reader answers a value, not just a scalar (`MenuValue`, W45): a data-slot value is a
//! [`MenuScalar`] and a payload value is its own `Wire` bytes, so an item stack needs no shared cell
//! beside the machine either.
//!
//! With no reader — the client's `menu_plan()`, which tracks into a throwaway list — the value
//! answers the initial one it was created with: the layout is right and nothing reads it.

use mekanism_menus::sync::{MenuValue, SyncValue, Syncable, SyncablePayload};

use crate::menu_data::{ExtraSlot, MenuPlan, PayloadSlot, TrackedList};

impl MenuPlan {
    /// Tracks a value the machine's own class owns (`addContainerTrackers`' subclass half), read
    /// from the machine through the list's attached reader by `name`.
    ///
    /// `initial` is the machine's value when the list is built: Java's `defaultValue`, and what a
    /// list with no reader answers. The plan's slot and property assertions apply unchanged
    /// ([`MenuPlan::track_extra`]).
    pub fn track_machine<T: SyncValue>(
        &mut self,
        tracked: &mut TrackedList,
        name: &'static str,
        initial: T,
    ) -> ExtraSlot {
        let Some(owner) = tracked.owner() else {
            return self.track_extra(
                tracked,
                name,
                Syncable::create(initial.clone(), move || initial.clone(), |_| {}),
            );
        };
        let sample = tracked.track_sampled(move || match owner(name)? {
            MenuValue::Scalar(scalar) => T::from_scalar(scalar),
            MenuValue::Payload(_) => None,
        });
        self.record_extra(name, sample)
    }

    /// Tracks a value the machine's own class owns that needs a payload rather than data slots
    /// (`SyncableItemStack.create(this::getMissingStack, …)`), read from the machine through the
    /// list's attached reader by `name` (`docs/briefs/wiring-9.md`, W45).
    ///
    /// The reader answers the value's own `Wire` bytes ([`MenuValue::Payload`]), which the getter
    /// decodes as `T` and the tracker compares by value; `initial` is Java's `defaultValue` and what
    /// a list with no reader — the client's `menu_plan()` — answers. The plan's property assertion
    /// applies unchanged ([`MenuPlan::track_payload_extra`]).
    pub fn track_payload_machine<T>(
        &mut self,
        tracked: &mut TrackedList,
        name: &'static str,
        initial: T,
    ) -> PayloadSlot
    where
        T: Clone + PartialEq + Send + Sync + 'static + mod_api::wire::Wire,
    {
        let Some(owner) = tracked.owner() else {
            return self.track_payload_extra(
                tracked,
                name,
                SyncablePayload::create(move || initial.clone(), |_| {}),
            );
        };
        let sample = tracked.track_sampled_payload(move || {
            let MenuValue::Payload(bytes) = owner(name)? else {
                return None;
            };
            match mod_api::wire::Reader::decode::<T>(&bytes) {
                Ok(value) => Some(value),
                Err(error) => {
                    log::error!("Failed to read live menu payload {name}: {error:?}");
                    None
                }
            }
        });
        self.record_payload(name, sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::stack;
    use mekanism_menus::sync::MenuScalar;
    use mod_api::ItemStack;
    use std::sync::{Arc, Mutex};

    #[test]
    fn a_missing_sample_neither_publishes_nor_replaces_a_delivered_property() {
        use crate::menu_data::{DataSlotUpdate, MenuField, MenuValues};
        // MekanismContainer.java:647-690 sends delivered properties independently.
        // TileEntityDigitalMiner.java:1262 tracks the missing stack as a payload.
        let sample = Arc::new(Mutex::new(None::<(i64, Vec<u8>)>));
        let owner = Arc::clone(&sample);
        let mut tracked = TrackedList::new();
        tracked.attach(Arc::new(move |name| {
            let sample = owner.lock().expect("sample");
            let (number, bytes) = sample.as_ref()?;
            match name {
                "energy" => Some(MenuValue::Scalar(MenuScalar::Long(*number))),
                "payload" => Some(MenuValue::Payload(bytes.clone())),
                _ => None,
            }
        }));
        let mut plan = MenuPlan::default();
        plan.track_machine(&mut tracked, "energy", 0i64);
        plan.track_payload_machine(&mut tracked, "payload", 0i32);
        let delivery = Arc::new(Mutex::new(tracked.take_all()));
        assert!(delivery.lock().expect("initial").is_empty());
        let words = Arc::clone(&delivery);
        let bytes = Arc::clone(&delivery);
        let visible = MenuValues::with_payloads(
            plan,
            Arc::new(move |slot| {
                words
                    .lock()
                    .expect("slots")
                    .data
                    .iter()
                    .find(|update| update.slot as usize == slot)
                    .map(|update| update.value)
            }),
            Arc::new(move |property| {
                bytes
                    .lock()
                    .expect("payloads")
                    .payloads
                    .iter()
                    .find(|(index, _)| *index == property)
                    .map(|(_, bytes)| bytes.clone())
            }),
        );
        assert_eq!(visible.extra_field::<i64>("other"), MenuField::Absent);
        assert_eq!(visible.extra_field::<i64>("energy"), MenuField::Unavailable);
        assert_eq!(visible.payload_field::<i32>("other"), MenuField::Absent);
        assert_eq!(
            visible.payload_field::<i32>("payload"),
            MenuField::Unavailable
        );
        let payload = |n: i32| {
            let mut w = mod_api::wire::Writer::new();
            w.put(&n);
            w.into_bytes()
        };
        let publish = |sample_value, list: &mut TrackedList| {
            *sample.lock().expect("sample") = sample_value;
            *delivery.lock().expect("delivery") = list.take_dirty();
        };
        publish(Some((7, payload(7))), &mut tracked);
        assert_eq!(visible.i64_at("energy"), 7);
        assert_eq!(visible.payload::<i32>("payload"), Some(7));
        publish(None, &mut tracked);
        assert!(delivery.lock().expect("miss").is_empty());
        assert_eq!(visible.i64_at("energy"), 7);
        assert_eq!(visible.payload::<i32>("payload"), Some(7));
        // A truncated wide value and a malformed payload do not replace complete values.
        delivery
            .lock()
            .expect("partial")
            .data
            .push(DataSlotUpdate { slot: 0, value: 1 });
        delivery
            .lock()
            .expect("malformed")
            .payloads
            .push((1, vec![]));
        assert_eq!(visible.i64_at("energy"), 7);
        assert_eq!(visible.payload::<i32>("payload"), Some(7));
        publish(Some((0x1_0000_0007, vec![])), &mut tracked);
        assert!(delivery.lock().expect("malformed").payloads.is_empty());
        assert_eq!(visible.i64_at("energy"), 0x1_0000_0007);
        publish(Some((0, payload(0))), &mut tracked);
        assert_eq!(visible.extra_field::<i64>("energy"), MenuField::Value(0));
        assert_eq!(visible.payload_field::<i32>("payload"), MenuField::Value(0));
        assert!(tracked.take_dirty().is_empty());
    }

    /// The seam's new half: one reader answers a scalar and a payload, and the tracked list sends
    /// each where it belongs.
    ///
    /// Java tracks both through method references on the tile — the miner's `radius` as a
    /// `SyncableInt` (`TileEntityDigitalMiner.java:1267`, the first of
    /// `addConfigContainerTrackers`) and its missing stack as a `SyncableItemStack` (`:1262`) — so
    /// one reader over the machine must answer both by the names the menu tracks them under.
    #[test]
    fn one_reader_answers_a_scalar_and_a_payload() {
        let stone = stack("minecraft:stone", 1);
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&Some(stone.clone()));
        let with_stone = writer.into_bytes();
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&None::<ItemStack>);
        let cleared = writer.into_bytes();
        assert_ne!(with_stone, cleared, "`None` encodes differently");

        // The machine's live answer, which the reader reads on every call: the same cell a tile's
        // field is, so a test can change it between two broadcasts.
        let answer = Arc::new(Mutex::new(with_stone.clone()));
        let source = Arc::clone(&answer);
        let reader: mekanism_menus::sync::MenuOwner = Arc::new(move |name: &str| match name {
            "radius" => Some(MenuValue::Scalar(MenuScalar::Int(7))),
            "missing_stack" => Some(MenuValue::Payload(
                source
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .clone(),
            )),
            _ => None,
        });
        let mut list = TrackedList::new();
        list.attach(reader);
        let mut plan = MenuPlan::default();
        plan.track_machine(&mut list, "radius", 0);
        let slot =
            plan.track_payload_machine::<Option<ItemStack>>(&mut list, "missing_stack", None);

        let all = list.take_all();
        assert_eq!(
            all.data,
            vec![crate::menu_data::DataSlotUpdate {
                slot: plan.extra("radius").expect("radius").slot,
                value: 7,
            }],
            "the scalar arrives in its data slot"
        );
        assert_eq!(
            all.payloads,
            vec![(slot.property, with_stone)],
            "the payload arrives as its own bytes"
        );
        let mut reader = mod_api::wire::Reader::new(&all.payloads[0].1);
        assert_eq!(
            reader.take::<Option<ItemStack>>().expect("decodes"),
            Some(stone),
            "and decodes to the stack the machine holds"
        );

        // The value that moves alone dirties exactly its own entry: one payload, no data slot.
        *answer.lock().unwrap_or_else(|poison| poison.into_inner()) = cleared.clone();
        let dirty = list.take_dirty();
        assert!(
            dirty.data.is_empty(),
            "the scalar did not move, so no data slot does"
        );
        assert_eq!(dirty.payloads, vec![(slot.property, cleared)]);
    }
}
