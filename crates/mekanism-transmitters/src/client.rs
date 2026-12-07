// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Client networks shared by the tiles whose reduced update tags name the same network.
use crate::{Kind, Res};
use mod_api::{BlockEntityRef, LevelRef};
use std::{cell::RefCell, collections::HashMap};

pub struct NetworkPicture {
    pub scale: f32,
    pub resource: Option<Res>,
    kind: Kind,
    members: usize,
}

#[derive(Default)]
struct Level {
    tiles: HashMap<BlockEntityRef, u128>,
    networks: HashMap<u128, NetworkPicture>,
}

impl Level {
    fn remove(&mut self, tile: BlockEntityRef) {
        if let Some(id) = self.tiles.remove(&tile) {
            let picture = self.networks.get_mut(&id).expect("tile belongs to network");
            picture.members -= 1;
            if picture.members == 0 {
                self.networks.remove(&id);
            }
        }
    }
}

thread_local! { static LEVELS: RefCell<HashMap<LevelRef,Level>> = RefCell::default(); }

/// Apply a tile's reduced update tag (Transmitter.java:460–483).
pub fn update_tile(
    level: LevelRef,
    tile: BlockEntityRef,
    id: Option<u32>,
    kind: Kind,
    scale: f32,
    resource: Option<Res>,
) {
    LEVELS.with_borrow_mut(|levels| {
        let table = levels.entry(level).or_default();
        let id = id.map(u128::from).filter(|_| kind.is_buffered());
        if table.tiles.get(&tile).copied() == id {
            return;
        }
        table.remove(tile);
        if let Some(id) = id {
            table.tiles.insert(tile, id);
            let picture = table.networks.entry(id).or_insert(NetworkPicture {
                scale,
                resource,
                kind,
                members: 0,
            });
            picture.members += 1;
        }
    });
}

pub fn forget_tile(tile: BlockEntityRef) {
    LEVELS.with_borrow_mut(|levels| {
        for table in levels.values_mut() {
            table.remove(tile);
        }
    });
}

pub fn forget_level(level: LevelRef) {
    LEVELS.with_borrow_mut(|levels| {
        levels.remove(&level);
    });
}

fn change(level: LevelRef, id: u128, f: impl FnOnce(&mut NetworkPicture)) {
    LEVELS.with_borrow_mut(|levels| {
        if let Some(picture) = levels
            .get_mut(&level)
            .and_then(|table| table.networks.get_mut(&id))
        {
            f(picture);
        }
    });
}

pub fn set_scale(level: LevelRef, id: u128, scale: f32) {
    change(level, id, |picture| picture.scale = scale);
}

pub fn set_resource(level: LevelRef, id: u128, kind: Kind, resource: Option<Res>) {
    change(level, id, |picture| {
        if picture.kind == kind {
            picture.resource = resource
        }
    });
}

/// Borrow this tile's current network during render-state extraction.
pub fn with_picture<R>(
    level: LevelRef,
    tile: BlockEntityRef,
    extract: impl FnOnce(&NetworkPicture) -> R,
) -> Option<R> {
    LEVELS.with_borrow(|levels| {
        let table = levels.get(&level)?;
        Some(extract(table.networks.get(table.tiles.get(&tile)?)?))
    })
}
