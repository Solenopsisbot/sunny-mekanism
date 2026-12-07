// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Logistical transporter color-cycling, progress-position, and item-insertion helpers
//! (`mekanism.common.util.TransporterUtils`).
//!
//! Overloads inspecting `TileEntityTransmitter`, `IAdvancedTransportEjector`, and
//! `ISideConfiguration` depend on packages C3, E6, and E7 and are deferred there.

use mekanism_api::incremental_enum::IncrementalEnum;
use mekanism_api::text::EnumColor;
use mod_api::{
    Direction, HostTransaction, ITEMS, ItemResource, LevelRef, Overanswered, ResourceHandler,
    ServerHost, TransactionError,
};

/// Decodes a transporter color index (`< 0` -> `None`, `>= 0` -> `Some(EnumColor::by_id)`)
/// (`TransporterUtils.readColor`).
pub const fn read_color(input_color: i32) -> Option<EnumColor> {
    if input_color < 0 {
        None
    } else {
        Some(EnumColor::by_id(input_color as usize))
    }
}

/// Encodes an optional transporter color (`None` -> `-1`, `Some(c)` -> `c as i32`)
/// (`TransporterUtils.getColorIndex`).
pub const fn get_color_index(color: Option<EnumColor>) -> i32 {
    match color {
        None => -1,
        Some(c) => c as i32,
    }
}

/// Steps to the next transporter color, cycling `None -> Black -> ... -> BrightPink -> None`
/// (`TransporterUtils.increment`).
pub fn increment(color: Option<EnumColor>) -> Option<EnumColor> {
    match color {
        None => Some(EnumColor::ALL[0]),
        Some(c) if (c as usize) == EnumColor::ALL.len() - 1 => None,
        Some(c) => Some(c.next()),
    }
}

/// Steps to the previous transporter color, cycling `None -> BrightPink -> ... -> Black -> None`
/// (`TransporterUtils.decrement`).
pub fn decrement(color: Option<EnumColor>) -> Option<EnumColor> {
    match color {
        None => Some(EnumColor::ALL[EnumColor::ALL.len() - 1]),
        Some(c) if (c as usize) == 0 => None,
        Some(c) => Some(c.previous()),
    }
}

/// Computes the interpolated block-local render position `[x, y, z]` of a stack moving along `side`
/// at `progress` (`0..=100`) plus `partial` tick (`TransporterUtils.getStackPosition`).
pub fn stack_position(side: Direction, progress: i32, partial: f32) -> [f32; 3] {
    let [nx, ny, nz] = side.normal();
    let offset = ((progress as f32 + partial) / 100.0) - 0.5;
    [
        nx as f32 * offset + 0.5,
        ny as f32 * offset + 0.25,
        nz as f32 * offset + 0.5,
    ]
}

/// Checks whether at least one item of `item_type` (up to `item_amount`) can be inserted into the
/// [`ITEMS`] capability on `side.opposite()` at `pos` via a simulated transaction
/// (capability core of `TransporterUtils.canInsert`).
pub fn can_insert_into_items(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    item_type: &ItemResource,
    item_amount: u32,
    side: Direction,
) -> Result<bool, TransactionError<Overanswered>> {
    if item_amount == 0 {
        return Ok(true);
    }
    let Some(inventory) = level.capability(host, &ITEMS, pos, Some(side.opposite())) else {
        return Ok(false);
    };
    match host.transaction(|host, sim_tx| {
        let accepted = inventory
            .insert(host, sim_tx, item_type, item_amount)
            .map_err(Err)?;
        Err::<(), _>(Ok(accepted > 0))
    }) {
        Err(TransactionError::Aborted(Ok(can_accept))) => Ok(can_accept),
        Err(TransactionError::Aborted(Err(err))) => Err(err),
        Err(TransactionError::InvalidContext) => Err(TransactionError::InvalidContext),
        Err(TransactionError::Unavailable) => Err(TransactionError::Unavailable),
        Err(TransactionError::CommitRefused) => Err(TransactionError::CommitRefused),
        Ok(()) => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_roundtrip_and_cycling_match_mekanism() {
        assert_eq!(read_color(-1), None);
        assert_eq!(get_color_index(None), -1);
        assert_eq!(read_color(0), Some(EnumColor::Black));
        assert_eq!(get_color_index(Some(EnumColor::BrightPink)), 17);

        assert_eq!(increment(None), Some(EnumColor::Black));
        assert_eq!(increment(Some(EnumColor::Black)), Some(EnumColor::DarkBlue));
        assert_eq!(increment(Some(EnumColor::BrightPink)), None);

        assert_eq!(decrement(None), Some(EnumColor::BrightPink));
        assert_eq!(decrement(Some(EnumColor::Black)), None);
        assert_eq!(decrement(Some(EnumColor::DarkBlue)), Some(EnumColor::Black));
    }

    #[test]
    fn stack_position_interpolates_along_direction() {
        // At progress = 50, partial = 0 -> offset = 0 -> (0.5, 0.25, 0.5)
        assert_eq!(stack_position(Direction::East, 50, 0.0), [0.5, 0.25, 0.5]);
        // At progress = 100, partial = 0 along East (+X) -> offset = +0.5 -> (1.0, 0.25, 0.5)
        assert_eq!(stack_position(Direction::East, 100, 0.0), [1.0, 0.25, 0.5]);
        // At progress = 0, partial = 0 along Up (+Y) -> offset = -0.5 -> (0.5, -0.25, 0.5)
        assert_eq!(stack_position(Direction::Up, 0, 0.0), [0.5, -0.25, 0.5]);
    }
}
