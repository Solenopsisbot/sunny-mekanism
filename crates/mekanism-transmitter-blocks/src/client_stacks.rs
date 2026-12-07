// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Client-side transporter transit. A replacement block entity starts with its own stack set.
use mekanism_transporter::{Transit, TransporterStack};
use mod_api::{BlockEntityRef, LevelRef};
use std::{cell::RefCell, collections::HashMap};

type Tiles = HashMap<BlockEntityRef, Transit>;
thread_local! { static LEVELS: RefCell<HashMap<LevelRef,Tiles>> = RefCell::default(); }

pub fn client_enter(
    level: LevelRef,
    tile: BlockEntityRef,
    id: i32,
    decode: impl FnOnce(&mut TransporterStack),
) {
    let mut stack = TransporterStack::new();
    decode(&mut stack);
    LEVELS.with_borrow_mut(|levels| {
        levels
            .entry(level)
            .or_default()
            .entry(tile)
            .or_default()
            .add(id, stack)
    });
}

pub fn client_delete(level: LevelRef, tile: BlockEntityRef, id: i32) {
    LEVELS.with_borrow_mut(|levels| {
        if let Some(tiles) = levels.get_mut(&level)
            && let Some(transit) = tiles.get_mut(&tile)
        {
            transit.remove(id);
            if transit.is_empty() {
                tiles.remove(&tile);
            }
        }
    });
}

pub fn advance_client(level: LevelRef, tile: BlockEntityRef, speed: i32) {
    LEVELS.with_borrow_mut(|levels| {
        if let Some(transit) = levels
            .get_mut(&level)
            .and_then(|tiles| tiles.get_mut(&tile))
        {
            transit.advance_client(speed);
        }
    });
}

/// Borrow the current stacks in place while extracting the frame.
pub fn client_stacks<R>(
    level: LevelRef,
    tile: BlockEntityRef,
    extract: impl FnOnce(&Transit) -> R,
) -> Option<R> {
    LEVELS.with_borrow(|levels| Some(extract(levels.get(&level)?.get(&tile)?)))
}

pub fn client_idle(level: LevelRef, tile: BlockEntityRef) -> bool {
    client_stacks(level, tile, Transit::is_empty).unwrap_or(true)
}

pub fn forget_tile(tile: BlockEntityRef) {
    mekanism_transmitters::client::forget_tile(tile);
    LEVELS.with_borrow_mut(|levels| {
        for tiles in levels.values_mut() {
            tiles.remove(&tile);
        }
    });
}

pub fn forget_level(level: LevelRef) {
    LEVELS.with_borrow_mut(|levels| {
        levels.remove(&level);
    });
}
