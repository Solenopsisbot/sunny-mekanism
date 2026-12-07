// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `QIODriveArrayItemModel` (`client/model/item/QIODriveArrayItemModel.java`) and
//! `QIODriveArrayBlockStateModel` (`client/model/blockstate/QIODriveArrayBlockStateModel.java`):
//! drive-bay LED variant selection, 12-slot placement offsets, and packed drive-status calculation.

use crate::entity::{BakedElementQuad, CuboidElement};
use std::collections::BTreeMap;

/// `ClientRegistration.registerItemModels` (`ClientRegistration.java:420`): `"mekanism:qio_drive_item"`.
pub const QIO_DRIVE_ITEM_MODEL_ID: &str = "mekanism:qio_drive_item";

/// `ClientRegistration.registerModels` (`ClientRegistration.java:521`): `"mekanism:qio_drive"`.
pub const QIO_DRIVE_BLOCKSTATE_MODEL_ID: &str = "mekanism:qio_drive";

/// `TileEntityQIODriveArray.DRIVE_SLOTS`: 12 drive bays (two rows of 6).
pub const QIO_DRIVE_SLOTS: usize = 12;

/// `QIODriveArrayBlockStateModel.Unbaked.DRIVE_PLACEMENTS`
/// (`QIODriveArrayBlockStateModel.java:66-84`): per-slot `(x/16, y/16, 0)` block-unit translations.
pub const DRIVE_PLACEMENTS: [[f32; 3]; QIO_DRIVE_SLOTS] = [
    [0.0 / 16.0, 6.0 / 16.0, 0.0],
    [-2.0 / 16.0, 6.0 / 16.0, 0.0],
    [-4.0 / 16.0, 6.0 / 16.0, 0.0],
    [-7.0 / 16.0, 6.0 / 16.0, 0.0],
    [-9.0 / 16.0, 6.0 / 16.0, 0.0],
    [-11.0 / 16.0, 6.0 / 16.0, 0.0],
    [0.0 / 16.0, 0.0 / 16.0, 0.0],
    [-2.0 / 16.0, 0.0 / 16.0, 0.0],
    [-4.0 / 16.0, 0.0 / 16.0, 0.0],
    [-7.0 / 16.0, 0.0 / 16.0, 0.0],
    [-9.0 / 16.0, 0.0 / 16.0, 0.0],
    [-11.0 / 16.0, 0.0 / 16.0, 0.0],
];

/// `TileEntityQIODriveArray.DriveStatus` (`TileEntityQIODriveArray.java:217-249`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum QioDriveLedStatus {
    #[default]
    None = 0,
    Offline = 1,
    Ready = 2,
    NearFull = 3,
    Full = 4,
}

impl QioDriveLedStatus {
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::Offline,
        Self::Ready,
        Self::NearFull,
        Self::Full,
    ];

    /// Model path matching `DriveStatus.getModel()` (`TileEntityQIODriveArray.java:218-222`).
    pub const fn model_id(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Offline => Some("mekanism:block/qio_drive/qio_drive_offline"),
            Self::Ready => Some("mekanism:block/qio_drive/qio_drive_empty"),
            Self::NearFull => Some("mekanism:block/qio_drive/qio_drive_partial"),
            Self::Full => Some("mekanism:block/qio_drive/qio_drive_full"),
        }
    }

    /// Child layer key used in `Hooks::register_item_models` for `"mekanism:qio_drive_item"`.
    pub const fn layer_key(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Offline => Some("drive_offline"),
            Self::Ready => Some("drive_ready"),
            Self::NearFull => Some("drive_near_full"),
            Self::Full => Some("drive_full"),
        }
    }

    /// `DriveStatus.ledIndex()` (`ordinal() - READY.ordinal()`).
    pub const fn led_index(self) -> i32 {
        (self as i32) - (Self::Ready as i32)
    }

    pub const fn from_ordinal(ordinal: u8) -> Self {
        match ordinal {
            1 => Self::Offline,
            2 => Self::Ready,
            3 => Self::NearFull,
            4 => Self::Full,
            _ => Self::None,
        }
    }
}

/// Bit width per slot in `TileEntityQIODriveArray.updateStatus` / `getStatusOrdinal`: 3 bits.
const STATUS_BITS: u32 = 3;
const STATUS_MASK: u64 = 0b111;

/// `TileEntityQIODriveArray.updateStatus(slot, status, packed)` (3 bits per slot).
pub const fn pack_drive_status(slot: usize, status: QioDriveLedStatus, packed: u64) -> u64 {
    let shift = (slot as u32) * STATUS_BITS;
    let cleared = packed & !(STATUS_MASK << shift);
    cleared | ((status as u64) << shift)
}

/// `TileEntityQIODriveArray.getStatusOrdinal(slot, packed)` decoded into [`QioDriveLedStatus`].
pub const fn unpack_drive_status(slot: usize, packed: u64) -> QioDriveLedStatus {
    let shift = (slot as u32) * STATUS_BITS;
    let ordinal = ((packed >> shift) & STATUS_MASK) as u8;
    QioDriveLedStatus::from_ordinal(ordinal)
}

/// Decoded `mekanism:drive_metadata` fields read by `QIODriveArrayItemModel.getDriveStatus`
/// (`QIODriveArrayItemModel.java:120-139`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QioDriveSlotMetadata {
    pub count: i64,
    pub types: i32,
    pub max_count: i64,
    pub max_types: i32,
}

impl QioDriveSlotMetadata {
    /// Classifies one drive bay's LED status (`QIODriveArrayItemModel.java:124-139`):
    ///
    /// - No frequency -> `Offline`
    /// - `count == max_count` -> `Full`
    /// - `types == max_types || (count as f64) >= (max_count as f64) * 0.75` -> `NearFull`
    /// - Otherwise -> `Ready`
    pub fn led_status(self, has_frequency: bool) -> QioDriveLedStatus {
        if !has_frequency {
            return QioDriveLedStatus::Offline;
        }
        if self.count == self.max_count {
            QioDriveLedStatus::Full
        } else if self.types == self.max_types
            || (self.count as f64) >= (self.max_count as f64) * 0.75
        {
            QioDriveLedStatus::NearFull
        } else {
            QioDriveLedStatus::Ready
        }
    }
}

/// `QIODriveArrayItemModel.getDriveStatus` (`QIODriveArrayItemModel.java:107-144`): packs up to
/// 12 drive bay LED statuses into one `u64` bitmask.
pub fn compute_drive_status(has_frequency: bool, slots: &[Option<QioDriveSlotMetadata>]) -> u64 {
    let mut packed = 0u64;
    for (slot, meta) in slots.iter().take(QIO_DRIVE_SLOTS).enumerate() {
        if let Some(meta) = meta {
            packed = pack_drive_status(slot, meta.led_status(has_frequency), packed);
        }
    }
    packed
}

/// One parsed QIO drive status model (`models/block/qio_drive/qio_drive_*.json`).
#[derive(Clone, Debug, PartialEq)]
pub struct QioDriveVariantModel {
    pub status: QioDriveLedStatus,
    pub textures: BTreeMap<String, String>,
    pub elements: Vec<CuboidElement>,
}

impl QioDriveVariantModel {
    /// Bakes this drive variant's elements at origin.
    pub fn bake(&self) -> Vec<BakedElementQuad> {
        let resolve = |raw: &str| -> String {
            if let Some(slot) = raw.strip_prefix('#')
                && let Some(mapped) = self.textures.get(slot)
            {
                return mapped.clone();
            }
            raw.to_owned()
        };
        let mut out = Vec::new();
        for element in &self.elements {
            out.extend(element.bake_quads(&resolve));
        }
        out
    }
}

/// Reloadable collection of the four QIO drive LED variant models
/// (`offline`, `empty`=`Ready`, `partial`=`NearFull`, `full`=`Full`).
#[derive(Clone, Debug, Default)]
pub struct QioDriveVariantSet {
    pub offline: Option<QioDriveVariantModel>,
    pub ready: Option<QioDriveVariantModel>,
    pub near_full: Option<QioDriveVariantModel>,
    pub full: Option<QioDriveVariantModel>,
}

impl QioDriveVariantSet {
    /// Borrows the variant model for `status`, or `None` for [`QioDriveLedStatus::None`] / unloaded.
    pub fn for_status(&self, status: QioDriveLedStatus) -> Option<&QioDriveVariantModel> {
        match status {
            QioDriveLedStatus::None => None,
            QioDriveLedStatus::Offline => self.offline.as_ref(),
            QioDriveLedStatus::Ready => self.ready.as_ref(),
            QioDriveLedStatus::NearFull => self.near_full.as_ref(),
            QioDriveLedStatus::Full => self.full.as_ref(),
        }
    }

    /// Bakes every occupied bay's drive model translated to `DRIVE_PLACEMENTS[slot]`
    /// (`QIODriveArrayBlockStateModel.collectDriveParts`, `QIODriveArrayItemModel.java:91-99`).
    pub fn bake_placed_drives(&self, drive_status: u64) -> Vec<BakedElementQuad> {
        let mut out = Vec::new();
        for (slot, &offset) in DRIVE_PLACEMENTS.iter().enumerate() {
            let status = unpack_drive_status(slot, drive_status);
            if let Some(variant) = self.for_status(status) {
                for quad in variant.bake() {
                    out.push(quad.translated(offset));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_status_thresholds_match_java_qio_drive_array_item_model() {
        let ready = QioDriveSlotMetadata {
            count: 100,
            types: 10,
            max_count: 16_000,
            max_types: 128,
        };
        let near_by_count = QioDriveSlotMetadata {
            count: 12_000, // exact 75% of 16,000
            types: 1,
            max_count: 16_000,
            max_types: 128,
        };
        let near_by_types = QioDriveSlotMetadata {
            count: 128,
            types: 128, // max types
            max_count: 16_000,
            max_types: 128,
        };
        let full = QioDriveSlotMetadata {
            count: 16_000,
            types: 1,
            max_count: 16_000,
            max_types: 128,
        };

        assert_eq!(ready.led_status(false), QioDriveLedStatus::Offline);
        assert_eq!(ready.led_status(true), QioDriveLedStatus::Ready);
        assert_eq!(near_by_count.led_status(true), QioDriveLedStatus::NearFull);
        assert_eq!(near_by_types.led_status(true), QioDriveLedStatus::NearFull);
        assert_eq!(full.led_status(true), QioDriveLedStatus::Full);

        let slots = [Some(ready), None, Some(near_by_count), Some(full)];
        let packed = compute_drive_status(true, &slots);
        assert_eq!(unpack_drive_status(0, packed), QioDriveLedStatus::Ready);
        assert_eq!(unpack_drive_status(1, packed), QioDriveLedStatus::None);
        assert_eq!(unpack_drive_status(2, packed), QioDriveLedStatus::NearFull);
        assert_eq!(unpack_drive_status(3, packed), QioDriveLedStatus::Full);
        assert_eq!(unpack_drive_status(11, packed), QioDriveLedStatus::None);
    }

    #[test]
    fn drive_model_ids_and_placements_match_java_constants() {
        assert_eq!(QioDriveLedStatus::None.model_id(), None);
        assert_eq!(
            QioDriveLedStatus::Offline.model_id(),
            Some("mekanism:block/qio_drive/qio_drive_offline")
        );
        assert_eq!(
            QioDriveLedStatus::Ready.model_id(),
            Some("mekanism:block/qio_drive/qio_drive_empty")
        );
        assert_eq!(
            QioDriveLedStatus::NearFull.model_id(),
            Some("mekanism:block/qio_drive/qio_drive_partial")
        );
        assert_eq!(
            QioDriveLedStatus::Full.model_id(),
            Some("mekanism:block/qio_drive/qio_drive_full")
        );
        assert_eq!(DRIVE_PLACEMENTS[0], [0.0, 6.0 / 16.0, 0.0]);
        assert_eq!(DRIVE_PLACEMENTS[5], [-11.0 / 16.0, 6.0 / 16.0, 0.0]);
        assert_eq!(DRIVE_PLACEMENTS[6], [0.0, 0.0, 0.0]);
        assert_eq!(DRIVE_PLACEMENTS[11], [-11.0 / 16.0, 0.0, 0.0]);
    }
}
