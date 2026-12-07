// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::Sorter;
use crate::stack::{direction_from_name, direction_name};
use mekanism_api::{serialization_constants as keys, text::EnumColor};
use mekanism_helpers::SidedBlockPos;
use mod_api::{Compound, Direction, ItemIdLookup, JavaString, Tag};

impl Sorter {
    /// The sustained settings plus the tile-only round-robin destination. Delay and active
    /// are transient. Preserve other components already serialized by the resident.
    pub fn save(&self, lookup: &(impl ItemIdLookup + ?Sized), output: &mut Compound) {
        for (key, value) in [
            (keys::EJECT, self.auto_eject),
            (keys::ROUND_ROBIN, self.round_robin),
            (keys::SINGLE_ITEM, self.single_item),
        ] {
            output.insert(key.into(), Tag::Byte(i8::from(value)));
        }
        for key in [keys::COLOR, keys::FILTERS, keys::ROUND_ROBIN_TARGET] {
            output.remove(&JavaString::from(key));
        }
        if let Some(color) = self.color {
            output.insert(
                keys::COLOR.into(),
                Tag::String(color.registry_prefix().into()),
            );
        }
        if let Some(target) = self.next_target {
            let mut data = Compound::new();
            data.insert(keys::POSITION.into(), Tag::Long(target.pos));
            data.insert(
                keys::SIDE.into(),
                Tag::String(direction_name(target.side).into()),
            );
            output.insert(keys::ROUND_ROBIN_TARGET.into(), Tag::Compound(data));
        }
        // `writeSustainedData` writes every filter; a filter whose item has no id cannot be
        // written, and the save goes on without the list, as the oredictionificator's does.
        if let Err(error) = self.lock_filters().serialize(lookup, output) {
            log::error!("mekanism: saving logistical sorter filters: {error}");
        }
    }

    pub fn load(&mut self, lookup: &(impl ItemIdLookup + ?Sized), input: &Compound) {
        let flag =
            |key: &str| matches!(input.get(&JavaString::from(key)), Some(Tag::Byte(v)) if *v != 0);
        self.auto_eject = flag(keys::EJECT);
        self.round_robin = flag(keys::ROUND_ROBIN);
        self.single_item = flag(keys::SINGLE_ITEM);
        self.color = match input.get(&JavaString::from(keys::COLOR)) {
            Some(Tag::String(name)) => EnumColor::from_serialized_name(&name.to_string_lossy()),
            _ => None,
        };
        self.next_target = read_target(input);
        self.lock_filters().deserialize(lookup, input);
        self.delay = 0;
        self.active = false;
    }
}

fn read_target(input: &Compound) -> Option<SidedBlockPos> {
    let Tag::Compound(data) = input.get(&JavaString::from(keys::ROUND_ROBIN_TARGET))? else {
        return None;
    };
    let Tag::Long(pos) = data.get(&JavaString::from(keys::POSITION))? else {
        return None;
    };
    let side = match data.get(&JavaString::from(keys::SIDE))? {
        Tag::String(name) => direction_from_name(&name.to_string_lossy())?,
        Tag::Int(id) => *Direction::ALL.get(usize::try_from(*id).ok()?)?,
        Tag::Byte(id) => *Direction::ALL.get(usize::try_from(*id).ok()?)?,
        _ => return None,
    };
    Some(SidedBlockPos::new(*pos, side))
}
