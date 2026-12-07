// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The filter holder (`tile/interfaces/ITileFilterHolder`): a tile that owns a filter list.
//!
//! A machine with a filter — a digital miner's ore filter, a logistical sorter's — implements this
//! so a filter payload can reach the list it edits (`PacketUtils.filterManager`,
//! `PacketUtils.java:104-110`). Java answers its `FilterManager<FILTER>` by reference and binds the
//! filter type as a type parameter; the port's manager owns the filter type inside it, so the trait
//! names one concrete manager and hands out a shared handle to it.
//!
//! It lives here, beside [`FilterManager`](super::FilterManager), because the crate that holds the
//! manager is the one a tile can depend on: `mekanism-tile` owns the component seam and must not
//! gain a `mekanism-content` edge for a trait whose only job is naming that manager.

use super::FilterManager;
use std::sync::{Arc, Mutex};

/// A tile whose filters are managed by a manager (`ITileFilterHolder<FILTER>`, `:6-9`).
pub trait TileFilterHolder {
    /// The tile's filter list (`getFilterManager`), `None` for a tile that keeps no list.
    fn filter_manager(&self) -> Option<Arc<Mutex<FilterManager>>>;
}
