// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiSeismicReader` (185 lines): the seismic reader's column of blocks.
//!
//! The panel is 26 pixels narrower and 16 taller than a vanilla one (`GuiSeismicReader.java:56`),
//! and the screen is a vertical slice of the world under the player. The elements:
//!
//! | Element | Place |
//! |---|---|
//! | the read-out (`GuiInnerScreen`) | `(5, 11)`, 69 by 50, padding 3 |
//! | the column's frame (`GuiInnerScreen`) | `(77, 11)`, 51 by 160 |
//! | the scroll bar | `(129, 25)`, 132 tall, one row a page |
//! | the layer arrow | `(79, 81)` |
//! | the up button | `(129, 11)`, 14 square |
//! | the down button | `(129, 157)`, 14 square |
//!
//! and its foreground draws up to nine layer icons at `(95, 146 - 16 * i)`, the middle one at full
//! size and the rest at 0.8 scale with a 1.7/2.5 (above) or 1.5/0 (below) pixel shift
//! (`:118-146`).
//!
//! The column is counted when the screen opens: every block from the world's bottom to the
//! player's feet, an empty stack counting as air, a liquid or a bubble column counting as its fluid
//! (`:60-99`). That walk reads the level, so it happens in [`SeismicColumn::of`] over a
//! [`ColumnSource`] or [`SeismicColumn::scan_level`] over a live [`mod_api::Host`], and the screen
//! keeps only the counts.

use std::sync::{Arc, Mutex, MutexGuard};

use mekanism_gui::button::MekanismImageButton;
use mekanism_gui::element::{
    ClickEvent, DragEvent, DrawCtx, Element, ElementState, InputCtx, ScrollEvent,
};
use mekanism_gui::scroll::{ScrollBar, ScrollPersistence, Scrollable};
use mekanism_gui::widgets::{InnerScreen, controls::ArrowSelection};
use mekanism_menus::container_type::{ContainerTarget, ids::SEISMIC_READER};
use mekanism_screens::screen::registry::{ElementSources, ScreenCatalog, ScreenKind};
use mekanism_screens::screen::{Blueprint, MekanismScreen};
use mod_api::{Host, HostBlockStates, Identifier, LevelRef, MenusRegistrar, PlayerRef, Text};

use crate::frames::feature_screen;
use crate::lang;

/// How many layers the column draws at once (`for (int i = 0; i < 9; i++)`).
pub const VISIBLE_LAYERS: i32 = 9;

/// The middle layer's index: the one drawn at full size (`i == 4`).
pub const FOCUSED_LAYER: i32 = 4;

/// Binary payload version written by [`SeismicColumn::encode`].
const COLUMN_WIRE_VERSION: u8 = 1;

/// Where each element of the seismic reader goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeismicReaderGeometry;

impl SeismicReaderGeometry {
    /// The read-out: `(5, 11)`, 69 by 50.
    pub const fn readout() -> [i32; 4] {
        [5, 11, 69, 50]
    }

    /// The column's frame: `(77, 11)`, 51 by 160.
    pub const fn column_frame() -> [i32; 4] {
        [77, 11, 51, 160]
    }

    /// The scroll bar: `(129, 25)`, 132 tall.
    pub const fn scroll_bar() -> [i32; 4] {
        [129, 25, 14, 132]
    }

    /// The layer arrow: `(79, 81)`.
    pub const fn layer_arrow() -> [i32; 2] {
        [79, 81]
    }

    /// The up and down buttons: `(129, 11)` and `(129, 157)`, 14 square.
    pub const fn up_button() -> [i32; 4] {
        [129, 11, 14, 14]
    }

    /// The down button's rectangle.
    pub const fn down_button() -> [i32; 4] {
        [129, 157, 14, 14]
    }

    /// Layer icon `index`'s top-left corner and scale (`:131-142`): `(95, 146 - 16 * i)`, the
    /// middle one unscaled and the others at 0.8 with their shift.
    pub const fn layer_icon(index: i32) -> ([i32; 2], f32, [f32; 2]) {
        let x = 95;
        let y = 146 - 16 * index;
        if index == FOCUSED_LAYER {
            ([x, y], 1.0, [0.0, 0.0])
        } else if index < FOCUSED_LAYER {
            ([x, y], 0.8, [1.7, 2.5])
        } else {
            ([x, y], 0.8, [1.5, 0.0])
        }
    }

    /// The read-out's layer for a scroll selection: `size - selection - 1`
    /// (`getCurrentLayer`).
    pub const fn current_layer(size: i32, selection: i32) -> i32 {
        size - selection - 1
    }
}

/// One block of the column: the state's name, the fluid it is, and how many of each the column
/// holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockInfo {
    /// The block's name (`block.getName()`), or `None` for a liquid, whose name the fluid gives.
    pub block_name: Option<String>,
    /// The block's own count in the column (`blockFrequencies`).
    pub block_count: i32,
    /// The fluid it is or contains, with the column's count of that fluid.
    pub fluid: Option<(String, i32)>,
}

/// What one column entry contributes: the block and, when it is not a plain block, its fluid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnEntry {
    /// A block with a name and no fluid.
    Block {
        /// The block's name.
        name: String,
    },
    /// A liquid (or a bubble column), named by its fluid.
    Fluid {
        /// The fluid's name.
        fluid: String,
    },
    /// A block with a clone stack, which may also be fluid-logged.
    BlockWithFluid {
        /// The block's name.
        name: String,
        /// The fluid it is logged with.
        fluid: String,
    },
}

/// What the screen reads of the world to build the column.
pub trait ColumnSource {
    /// The lowest Y the level has (`level.getMinY()`).
    fn min_y(&self) -> i32;

    /// The player's own Y.
    fn player_y(&self) -> i32;

    /// The column's entries, bottom first, one per block from `min_y` to the player's Y
    /// (`BlockPos.betweenClosed`).
    fn entries(&self) -> Vec<ColumnEntry>;
}

/// Why scanning a live level column failed instead of inventing placeholder air.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeismicScanError {
    /// `LevelRef::height` returned `None` (stale handle or unavailable dimension height).
    HeightUnavailable,
    /// A block inside the level's vertical bounds was not loaded (`LevelRef::block_state` returned
    /// `None`).
    UnloadedPosition {
        /// The unloaded world position.
        pos: [i32; 3],
    },
    /// A block state at `pos` carried a key whose registry name could not be resolved.
    UnknownBlock {
        /// Position whose block key had no id.
        pos: [i32; 3],
    },
    /// A non-empty fluid state at `pos` carried a key whose registry name could not be resolved.
    UnknownFluid {
        /// Position whose fluid key had no id.
        pos: [i32; 3],
    },
}

/// Why decoding a serialized [`SeismicColumn`] from menu opening extra bytes failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeismicColumnDecodeError {
    /// Unsupported encoding version byte.
    UnsupportedVersion(u8),
    /// Buffer ended before the expected field completed.
    Truncated,
    /// A serialized identifier was not valid UTF-8.
    InvalidUtf8,
    /// Palette entry kind byte was outside `0..=2`.
    InvalidKind(u8),
    /// Layer palette index was out of range for the decoded palette.
    InvalidPaletteIndex {
        /// The out-of-range index.
        index: u16,
        /// The decoded palette length.
        palette_len: usize,
    },
    /// Extra unread bytes remained after the declared layer table.
    TrailingBytes(usize),
}

/// The column the seismic reader shows: its entries bottom first and its per-block and per-fluid
/// counts (`GuiSeismicReader`'s three maps).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeismicColumn {
    /// The column, bottom first.
    pub blocks: Vec<BlockInfo>,
    /// The lowest Y, which the layer arrow shows as `minHeight + layer`.
    pub min_height: i32,
}

impl SeismicColumn {
    /// Counts `source`'s column (`GuiSeismicReader`'s constructor loop).
    ///
    /// Java counts every block, then every fluid it also finds — so a fluid-logged block adds to
    /// both counts, and a liquid block adds to the fluid's alone.
    pub fn of(source: &dyn ColumnSource) -> Self {
        Self::from_entries(source.min_y(), source.entries())
    }

    /// Builds a counted column from `min_height` and bottom-up `entries`.
    pub fn from_entries(min_height: i32, entries: Vec<ColumnEntry>) -> Self {
        let mut names: Vec<(Option<String>, Option<String>)> = Vec::with_capacity(entries.len());
        let mut block_counts: Vec<(String, i32)> = Vec::new();
        let mut fluid_counts: Vec<(String, i32)> = Vec::new();
        for entry in entries {
            match entry {
                ColumnEntry::Block { name } => {
                    *count_of(&mut block_counts, &name) += 1;
                    names.push((Some(name), None));
                }
                ColumnEntry::Fluid { fluid } => {
                    *count_of(&mut fluid_counts, &fluid) += 1;
                    names.push((None, Some(fluid)));
                }
                ColumnEntry::BlockWithFluid { name, fluid } => {
                    *count_of(&mut block_counts, &name) += 1;
                    *count_of(&mut fluid_counts, &fluid) += 1;
                    names.push((Some(name), Some(fluid)));
                }
            }
        }
        let blocks = names
            .into_iter()
            .map(|(block, fluid)| BlockInfo {
                block_count: block
                    .as_deref()
                    .map(|name| lookup(&block_counts, name))
                    .unwrap_or(0),
                fluid: fluid.map(|name| {
                    let count = lookup(&fluid_counts, &name);
                    (name, count)
                }),
                block_name: block,
            })
            .collect();
        Self { blocks, min_height }
    }

    /// Scans the live vertical column from `level.height().min_y` up to `pos[1]` inclusive
    /// (`GuiSeismicReader.java:52-89`).
    ///
    /// Collapses air variants (`minecraft:air`, `minecraft:cave_air`, `minecraft:void_air`) to
    /// `minecraft:air`, classifies liquid blocks as fluid-only, bubble columns and fluid-logged
    /// blocks as both block and fluid, and returns a typed error if the level height or an
    /// in-bounds block state is unavailable.
    pub fn scan_level(
        host: &dyn Host,
        level: LevelRef,
        pos: [i32; 3],
        player: Option<PlayerRef>,
    ) -> Result<Self, SeismicScanError> {
        let (min_y, height) = level
            .height(host)
            .ok_or(SeismicScanError::HeightUnavailable)?;
        if pos[1] < min_y {
            return Ok(Self {
                blocks: Vec::new(),
                min_height: min_y,
            });
        }
        let max_y_exclusive = min_y.saturating_add(height);
        let len = (pos[1] - min_y + 1) as usize;
        let mut entries = Vec::with_capacity(len);
        for y in min_y..=pos[1] {
            if y >= max_y_exclusive {
                // Vanilla `Level.getBlockState` above build height returns `VOID_AIR`, which
                // `GuiSeismicReader.java:57-59` collapses to `Blocks.AIR`.
                entries.push(ColumnEntry::Block {
                    name: String::from("minecraft:air"),
                });
                continue;
            }
            let cell = [pos[0], y, pos[2]];
            let state = level
                .block_state(host, cell)
                .ok_or(SeismicScanError::UnloadedPosition { pos: cell })?;
            let block_id = state
                .block()
                .id(host)
                .ok_or(SeismicScanError::UnknownBlock { pos: cell })?;
            if is_air_block(block_id) {
                entries.push(ColumnEntry::Block {
                    name: String::from("minecraft:air"),
                });
                continue;
            }
            let fluid_state = state
                .fluid_state(&host.block_states())
                .or_else(|| level.fluid_state(host, cell));
            let fluid_id = match fluid_state {
                Some(fs) if !fs.is_empty() => Some(
                    fs.fluid
                        .id(host)
                        .ok_or(SeismicScanError::UnknownFluid { pos: cell })?
                        .to_owned(),
                ),
                _ => None,
            };
            let has_clone_item = player
                .and_then(|p| p.clone_item_stack(host, level, cell, false))
                .is_some()
                || host
                    .block_item(state.block())
                    .and_then(|item| item.id(host))
                    .is_some_and(|id| id != "minecraft:air");
            if has_clone_item {
                if let Some(fluid) = fluid_id {
                    entries.push(ColumnEntry::BlockWithFluid {
                        name: block_id.to_owned(),
                        fluid,
                    });
                } else {
                    entries.push(ColumnEntry::Block {
                        name: block_id.to_owned(),
                    });
                }
            } else if block_id == "minecraft:bubble_column" {
                // `GuiSeismicReader.java:68-70, 103-114`: bubble columns count both as a block
                // and as their fluid.
                if let Some(fluid) = fluid_id {
                    entries.push(ColumnEntry::BlockWithFluid {
                        name: block_id.to_owned(),
                        fluid,
                    });
                } else {
                    entries.push(ColumnEntry::Block {
                        name: block_id.to_owned(),
                    });
                }
            } else if let Some(fluid) = fluid_id {
                // `GuiSeismicReader.java:66-67, 74-79, 103-114`: liquid blocks display only their
                // fluid name and abundance.
                entries.push(ColumnEntry::Fluid { fluid });
            } else {
                entries.push(ColumnEntry::Block {
                    name: block_id.to_owned(),
                });
            }
        }
        Ok(Self::from_entries(min_y, entries))
    }

    /// Encodes the column into compact palette-indexed bytes for `ModMenuOpen::extra`.
    pub fn encode(&self) -> Vec<u8> {
        let mut palette: Vec<ColumnEntry> = Vec::new();
        let mut indices: Vec<u16> = Vec::with_capacity(self.blocks.len());
        for info in &self.blocks {
            let entry = match (&info.block_name, &info.fluid) {
                (Some(name), None) => ColumnEntry::Block { name: name.clone() },
                (None, Some((fluid, _))) => ColumnEntry::Fluid {
                    fluid: fluid.clone(),
                },
                (Some(name), Some((fluid, _))) => ColumnEntry::BlockWithFluid {
                    name: name.clone(),
                    fluid: fluid.clone(),
                },
                (None, None) => ColumnEntry::Block {
                    name: String::from("minecraft:air"),
                },
            };
            let idx = if let Some(existing) = palette.iter().position(|e| e == &entry) {
                existing as u16
            } else {
                let next = palette.len() as u16;
                palette.push(entry);
                next
            };
            indices.push(idx);
        }
        let mut out = Vec::new();
        out.push(COLUMN_WIRE_VERSION);
        out.extend_from_slice(&self.min_height.to_be_bytes());
        out.extend_from_slice(&(palette.len() as u16).to_be_bytes());
        for entry in &palette {
            match entry {
                ColumnEntry::Block { name } => {
                    out.push(0);
                    write_string(&mut out, name);
                }
                ColumnEntry::Fluid { fluid } => {
                    out.push(1);
                    write_string(&mut out, fluid);
                }
                ColumnEntry::BlockWithFluid { name, fluid } => {
                    out.push(2);
                    write_string(&mut out, name);
                    write_string(&mut out, fluid);
                }
            }
        }
        out.extend_from_slice(&(indices.len() as u16).to_be_bytes());
        for index in indices {
            out.extend_from_slice(&index.to_be_bytes());
        }
        out
    }

    /// Decodes a column produced by [`Self::encode`] and recomputes all block/fluid abundances.
    pub fn decode(bytes: &[u8]) -> Result<Self, SeismicColumnDecodeError> {
        let mut cursor = Cursor::new(bytes);
        let version = cursor.read_u8()?;
        if version != COLUMN_WIRE_VERSION {
            return Err(SeismicColumnDecodeError::UnsupportedVersion(version));
        }
        let min_height = cursor.read_i32()?;
        let palette_len = usize::from(cursor.read_u16()?);
        let mut palette = Vec::with_capacity(palette_len);
        for _ in 0..palette_len {
            let kind = cursor.read_u8()?;
            let entry = match kind {
                0 => ColumnEntry::Block {
                    name: cursor.read_string()?,
                },
                1 => ColumnEntry::Fluid {
                    fluid: cursor.read_string()?,
                },
                2 => ColumnEntry::BlockWithFluid {
                    name: cursor.read_string()?,
                    fluid: cursor.read_string()?,
                },
                other => return Err(SeismicColumnDecodeError::InvalidKind(other)),
            };
            palette.push(entry);
        }
        let layer_len = usize::from(cursor.read_u16()?);
        let mut entries = Vec::with_capacity(layer_len);
        for _ in 0..layer_len {
            let index = cursor.read_u16()?;
            let entry = palette
                .get(usize::from(index))
                .ok_or(SeismicColumnDecodeError::InvalidPaletteIndex { index, palette_len })?;
            entries.push(entry.clone());
        }
        if !cursor.is_empty() {
            return Err(SeismicColumnDecodeError::TrailingBytes(cursor.remaining()));
        }
        Ok(Self::from_entries(min_height, entries))
    }

    /// How many of `block` the column holds (`blockFrequencies.getInt(block)`).
    pub fn block_count(&self, block: &str) -> i32 {
        self.blocks
            .iter()
            .filter(|info| info.block_name.as_deref() == Some(block))
            .map(|info| info.block_count)
            .next()
            .unwrap_or(0)
    }

    /// How many of `fluid` the column holds (`fluidFrequencies.getInt(fluid)`).
    pub fn fluid_count(&self, fluid: &str) -> i32 {
        self.blocks
            .iter()
            .filter_map(|info| info.fluid.as_ref())
            .find(|(name, _)| name == fluid)
            .map(|(_, count)| *count)
            .unwrap_or(0)
    }

    /// How many entries the column has (`blockList.size()`).
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// Whether the column is empty.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// The layer a scroll selection shows (`getCurrentLayer`).
    pub fn current_layer(&self, selection: i32) -> i32 {
        SeismicReaderGeometry::current_layer(self.blocks.len() as i32, selection)
    }

    /// The Y the layer arrow shows: `minHeight + layer` (`TextComponentUtil.build(minHeight +
    /// getCurrentLayer())`).
    pub fn layer_y(&self, selection: i32) -> i32 {
        self.min_height + self.current_layer(selection)
    }

    /// The read-out's lines for `selection` (`GuiSeismicReader.addGuiElements`'s supplier).
    ///
    /// A liquid shows its fluid's name and count only; a block shows its name and count, and a
    /// fluid-logged one adds its fluid's count after them.
    pub fn readout(&self, selection: i32) -> Vec<i32> {
        let layer = self.current_layer(selection);
        if layer < 0 {
            return Vec::new();
        }
        let Some(info) = self.blocks.get(layer as usize) else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        if let Some(_name) = info.block_name.as_ref() {
            lines.push(1);
            lines.push(info.block_count);
        }
        if let Some((_, count)) = info.fluid.as_ref() {
            lines.push(1);
            lines.push(*count);
        }
        lines
    }

    /// The translated text lines for the read-out inner screen (`GuiSeismicReader.java:95-118`).
    pub fn readout_lines(&self, selection: i32) -> Vec<Text> {
        let layer = self.current_layer(selection);
        if layer < 0 {
            return Vec::new();
        }
        let Some(info) = self.blocks.get(layer as usize) else {
            return Vec::new();
        };
        let mut lines = Vec::with_capacity(4);
        if let Some(name) = info.block_name.as_ref() {
            lines.push(block_display_text(name));
            lines.push(Text::translate(
                lang::ABUNDANCY,
                vec![Text::literal(info.block_count.to_string())],
            ));
        }
        if let Some((fluid, count)) = info.fluid.as_ref() {
            lines.push(fluid_display_text(fluid));
            lines.push(Text::translate(
                lang::ABUNDANCY,
                vec![Text::literal(count.to_string())],
            ));
        }
        lines
    }
}

/// The blueprint of `GuiSeismicReader` (`GuiSeismicReader.java:49, 134`,
/// `SeismicReaderContainer.java:11`): 150×182, `IEmptyContainer` (no player inventory, no title or
/// inventory labels).
pub fn seismic_reader_blueprint() -> Blueprint {
    let mut blueprint = feature_screen(SEISMIC_READER)
        .expect("mekanism:seismic_reader is declared in FEATURE_SCREENS")
        .blueprint();
    blueprint.inventory = None;
    blueprint.draw_title = false;
    blueprint.draw_inventory = false;
    blueprint
}

/// Live state shared between the seismic reader's readout, column frame, scroll bar, layer arrow
/// and up/down buttons.
struct SeismicReaderState {
    column: SeismicColumn,
    /// When opened without pre-encoded column bytes, scan the client level on the first render.
    needs_client_scan: bool,
    scroll: ScrollPersistence,
}

impl SeismicReaderState {
    fn selection(&self) -> i32 {
        let max_elements = self.column.len() as i32;
        if max_elements > 1 {
            let elements = max_elements - 1;
            ((f64::from(elements) + 0.5) * self.scroll.scroll()) as i32
        } else {
            0
        }
    }

    fn current_layer(&self) -> i32 {
        self.column.current_layer(self.selection())
    }

    fn adjust_scroll(&self, delta: f64) -> bool {
        let max_elements = self.column.len() as i32;
        if delta != 0.0 && max_elements > 1 {
            let elements = max_elements - 1;
            let step = if delta > 0.0 { 1.0 } else { -1.0 };
            let next = (self.scroll.scroll() - step / f64::from(elements)) as f32;
            self.scroll.set_scroll(f64::from(next.clamp(0.0, 1.0)));
            return true;
        }
        false
    }
}

fn lock_state(state: &Mutex<SeismicReaderState>) -> MutexGuard<'_, SeismicReaderState> {
    state.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Handle to inspect or drive a mounted seismic reader screen in tests.
#[derive(Clone)]
pub struct SeismicReaderController {
    state: Arc<Mutex<SeismicReaderState>>,
}

impl SeismicReaderController {
    /// Snapshot of the scanned column currently displayed.
    pub fn column(&self) -> SeismicColumn {
        lock_state(&self.state).column.clone()
    }

    /// Current scroll selection index (`scrollBar.getCurrentSelection()`).
    pub fn selection(&self) -> i32 {
        lock_state(&self.state).selection()
    }

    /// Current layer index (`getCurrentLayer()`).
    pub fn current_layer(&self) -> i32 {
        lock_state(&self.state).current_layer()
    }

    /// Current world Y shown by the layer arrow (`minHeight + getCurrentLayer()`).
    pub fn layer_y(&self) -> i32 {
        let state = lock_state(&self.state);
        state.column.layer_y(state.selection())
    }

    /// Current read-out text lines (`GuiSeismicReader.java:95-118`).
    pub fn readout_lines(&self) -> Vec<Text> {
        let state = lock_state(&self.state);
        state.column.readout_lines(state.selection())
    }

    /// Adjusts the scroll bar by `delta` (`+1.0` up, `-1.0` down).
    pub fn adjust_scroll(&self, delta: f64) -> bool {
        lock_state(&self.state).adjust_scroll(delta)
    }
}

/// Draws the 9-layer vertical slice inside the column frame (`GuiSeismicReader.java:134-165`),
/// handles panel-wide mouse wheel scrolling (`:168-170`), and performs a one-shot client scan if
/// the menu opened without a server-supplied column snapshot.
struct SeismicColumnView {
    frame: InnerScreen,
    state: Arc<Mutex<SeismicReaderState>>,
}

impl SeismicColumnView {
    fn new(state: Arc<Mutex<SeismicReaderState>>) -> Self {
        let [x, y, w, h] = SeismicReaderGeometry::column_frame();
        Self {
            frame: InnerScreen::new(x, y, w, h),
            state,
        }
    }

    fn ensure_scanned(&self, host: Option<&dyn mod_api::ClientHost>) {
        let Some(host) = host else {
            return;
        };
        let needs_scan = lock_state(&self.state).needs_client_scan;
        if !needs_scan {
            return;
        }
        let Some(player) = host.local_player() else {
            return;
        };
        let Some(level) = player.level(host) else {
            return;
        };
        let Some(body) = player.body(host) else {
            return;
        };
        let Some(pos) = body.entity().block_position(host) else {
            return;
        };
        match SeismicColumn::scan_level(host, level, pos, Some(player)) {
            Ok(column) => {
                let mut state = lock_state(&self.state);
                state.column = column;
                state.needs_client_scan = false;
            }
            Err(error) => {
                log::warn!("seismic reader client column scan refused: {error:?}");
                lock_state(&self.state).needs_client_scan = false;
            }
        }
    }
}

impl Element for SeismicColumnView {
    fn state(&self) -> &ElementState {
        self.frame.state()
    }

    fn state_mut(&mut self) -> &mut ElementState {
        self.frame.state_mut()
    }

    fn element_type(&self) -> &'static str {
        "seismic_column_view"
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        self.ensure_scanned(ctx.host);
        self.frame.render_background_overlay(ctx);
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        self.ensure_scanned(ctx.host);
        let (column, current_layer) = {
            let state = lock_state(&self.state);
            (state.column.clone(), state.current_layer())
        };
        let Some(host) = ctx.host else {
            return;
        };
        for i in 0..VISIBLE_LAYERS {
            let layer = current_layer + (i - FOCUSED_LAYER);
            if layer < 0 || layer as usize >= column.blocks.len() {
                continue;
            }
            let info = &column.blocks[layer as usize];
            let ([rx, ry], scale, [sx, sy]) = SeismicReaderGeometry::layer_icon(i);
            let at = [rx as f32 + sx, ry as f32 + sy];
            let size = 16.0 * scale;
            if let Some(block_name) = info.block_name.as_deref()
                && !is_air_block(block_name)
                && let Some(item_key) = block_item_key(host, block_name)
            {
                if !ctx.draw.item(item_key, at, size) {
                    log::debug!("mekanism: seismic reader block icon draw refused");
                }
            } else if let Some((fluid_name, _)) = info.fluid.as_ref() {
                let sprite = fluid_still_sprite(fluid_name);
                if !ctx.draw.sprite(
                    &sprite,
                    [0.0, 0.0, 16.0, 16.0],
                    [at[0], at[1], size, size],
                    None,
                ) {
                    log::debug!("mekanism: seismic reader fluid icon draw refused");
                }
            }
        }
    }

    fn mouse_scrolled(&mut self, _ctx: &mut InputCtx<'_>, scroll: &ScrollEvent) -> bool {
        // `GuiSeismicReader.mouseScrolled` (`GuiSeismicReader.java:168-170`).
        lock_state(&self.state).adjust_scroll(scroll.scroll[1])
    }
}

/// Interactive wrapper around [`ScrollBar`] that keeps its scroll position synced with the shared
/// [`ScrollPersistence`] used by the up/down buttons and wheel handler.
struct SeismicScrollBar {
    bar: ScrollBar,
    persistence: ScrollPersistence,
}

impl SeismicScrollBar {
    fn new(state: Arc<Mutex<SeismicReaderState>>) -> Self {
        let persistence = lock_state(&state).scroll.clone();
        let [x, y, _w, h] = SeismicReaderGeometry::scroll_bar();
        let len_state = Arc::clone(&state);
        let mut bar = ScrollBar::with_persistence(
            x,
            y,
            h,
            move || lock_state(&len_state).column.len() as i32,
            || 1,
            persistence.clone(),
        );
        bar.state_mut().active = true;
        Self { bar, persistence }
    }

    fn sync_from_persistence(&mut self) {
        self.bar.scroll_state_mut().scroll = self.persistence.scroll();
    }
}

impl Element for SeismicScrollBar {
    fn state(&self) -> &ElementState {
        self.bar.state()
    }

    fn state_mut(&mut self) -> &mut ElementState {
        self.bar.state_mut()
    }

    fn element_type(&self) -> &'static str {
        self.bar.element_type()
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        self.sync_from_persistence();
        self.bar.render_background_overlay(ctx);
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.sync_from_persistence();
        self.bar.on_click(ctx, click);
    }

    fn mouse_dragged(&mut self, _ctx: &mut InputCtx<'_>, drag: &DragEvent) -> bool {
        self.sync_from_persistence();
        let rect = self.bar.rect();
        self.bar.on_bar_drag(drag, rect);
        self.bar.is_dragging()
    }

    fn mouse_released(&mut self, _ctx: &mut InputCtx<'_>, _click: &ClickEvent) -> bool {
        let was_dragging = self.bar.is_dragging();
        self.bar.set_dragging(false);
        self.bar.on_bar_release();
        was_dragging
    }

    fn mouse_scrolled(&mut self, _ctx: &mut InputCtx<'_>, scroll: &ScrollEvent) -> bool {
        self.sync_from_persistence();
        self.bar.adjust_scroll(scroll.scroll[1])
    }
}

/// Adds all six `GuiSeismicReader` elements (`GuiSeismicReader.java:93-126`) backed by `column`.
pub fn add_seismic_reader(
    screen: &mut MekanismScreen,
    column: SeismicColumn,
) -> SeismicReaderController {
    mount_seismic_reader(screen, column, false)
}

fn mount_seismic_reader(
    screen: &mut MekanismScreen,
    column: SeismicColumn,
    needs_client_scan: bool,
) -> SeismicReaderController {
    let state = Arc::new(Mutex::new(SeismicReaderState {
        column,
        needs_client_scan,
        scroll: ScrollPersistence::new(),
    }));

    // Read-out inner screen `(5, 11, 69, 50)`, padding 3 (`GuiSeismicReader.java:95-118`).
    let [rx, ry, rw, rh] = SeismicReaderGeometry::readout();
    let readout_state = Arc::clone(&state);
    screen.add_element(Box::new(
        InnerScreen::with_text(rx, ry, rw, rh, move || {
            let guard = lock_state(&readout_state);
            guard.column.readout_lines(guard.selection())
        })
        .padding(3),
    ));

    // Column frame + 9-layer renderer `(77, 11, 51, 160)` (`:119, :134-165`).
    screen.add_element(Box::new(SeismicColumnView::new(Arc::clone(&state))));

    // Scroll bar `(129, 25, 14, 132)` (`:120`).
    screen.add_element(Box::new(SeismicScrollBar::new(Arc::clone(&state))));

    // Layer Y arrow `(79, 81)` (`:121`).
    let [ax, ay] = SeismicReaderGeometry::layer_arrow();
    let arrow_state = Arc::clone(&state);
    screen.add_element(Box::new(ArrowSelection::new(ax, ay, move || {
        let guard = lock_state(&arrow_state);
        if guard.column.is_empty() {
            return None;
        }
        Some(Text::literal(
            guard.column.layer_y(guard.selection()).to_string(),
        ))
    })));

    // Up button `(129, 11, 14, 14)` (`:122-123`).
    let [ux, uy, uw, _uh] = SeismicReaderGeometry::up_button();
    let up_click = Arc::clone(&state);
    let up_active = Arc::clone(&state);
    screen.add_element(Box::new(
        MekanismImageButton::square(ux, uy, uw, "mekanism:button/up", move |_, _| {
            lock_state(&up_click).adjust_scroll(1.0)
        })
        .map_base(move |button| {
            button.set_check_active(move || lock_state(&up_active).selection() > 0)
        }),
    ));

    // Down button `(129, 157, 14, 14)` (`:124-125`).
    let [dx, dy, dw, _dh] = SeismicReaderGeometry::down_button();
    let down_click = Arc::clone(&state);
    let down_active = Arc::clone(&state);
    screen.add_element(Box::new(
        MekanismImageButton::square(dx, dy, dw, "mekanism:button/down", move |_, _| {
            lock_state(&down_click).adjust_scroll(-1.0)
        })
        .map_base(move |button| {
            button.set_check_active(move || lock_state(&down_active).current_layer() > 0)
        }),
    ));

    SeismicReaderController { state }
}

/// The [`ScreenKind`] for `mekanism:seismic_reader`, decoding any server-scanned column attached
/// after `ContainerTarget::Item { hand }` in `MenuScreenOpen::extra` or falling back to a client
/// column scan on first draw.
pub fn seismic_reader_screen_kind() -> ScreenKind {
    ScreenKind::new(SEISMIC_READER, seismic_reader_blueprint()).with_elements(Arc::new(
        |screen: &mut MekanismScreen, sources: &ElementSources| {
            let (column, needs_client_scan) = decode_opening_column(&sources.extra);
            drop(mount_seismic_reader(screen, column, needs_client_scan));
        },
    ))
}

/// Registers the client menu screen for `mekanism:seismic_reader` (`ClientRegistration`).
pub fn register_screen(registrar: &mut dyn MenusRegistrar) -> Result<(), String> {
    let mut catalog = ScreenCatalog::new();
    catalog.insert(seismic_reader_screen_kind());
    catalog.register(registrar)
}

/// Decodes the trailing column snapshot after `ContainerTarget::Item { hand }` in `extra`, if
/// present. Returns `(column, needs_client_scan)`.
pub fn decode_opening_column(extra: &[u8]) -> (SeismicColumn, bool) {
    if extra.is_empty() {
        return (SeismicColumn::default(), true);
    }
    match ContainerTarget::read(extra) {
        Ok((ContainerTarget::Item { .. }, offset)) => {
            let trailing = &extra[offset..];
            if trailing.is_empty() {
                (SeismicColumn::default(), true)
            } else {
                match SeismicColumn::decode(trailing) {
                    Ok(column) => (column, false),
                    Err(error) => {
                        log::warn!("mekanism: invalid seismic reader column payload: {error:?}");
                        (SeismicColumn::default(), true)
                    }
                }
            }
        }
        Ok((other, _)) => {
            log::warn!("mekanism: seismic reader expected item container target, got {other:?}");
            (SeismicColumn::default(), true)
        }
        Err(error) => {
            log::warn!("mekanism: invalid seismic reader opening extra bytes: {error:?}");
            (SeismicColumn::default(), true)
        }
    }
}

fn is_air_block(id: &str) -> bool {
    matches!(
        id,
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
    )
}

fn block_display_text(id: &str) -> Text {
    if let Some((ns, path)) = id.split_once(':') {
        Text::translate(format!("block.{ns}.{path}"), Vec::new())
    } else {
        Text::literal(id)
    }
}

fn fluid_display_text(id: &str) -> Text {
    match id {
        "minecraft:water" | "minecraft:flowing_water" => {
            Text::translate("block.minecraft.water", Vec::new())
        }
        "minecraft:lava" | "minecraft:flowing_lava" => {
            Text::translate("block.minecraft.lava", Vec::new())
        }
        _ => {
            if let Some((ns, path)) = id.split_once(':') {
                let canonical = path.strip_prefix("flowing_").unwrap_or(path);
                Text::translate(format!("fluid_type.{ns}.{canonical}"), Vec::new())
            } else {
                Text::literal(id)
            }
        }
    }
}

fn block_item_key(host: &dyn Host, block_id: &str) -> Option<mod_api::ItemKey> {
    if let Some(block) = host.block_key(block_id)
        && let Some(item) = host.block_item(block)
        && item.id(host) != Some("minecraft:air")
    {
        return Some(item);
    }
    match Identifier::parse(block_id) {
        Ok(id) => host.item_key(&id),
        Err(_) => None,
    }
}

fn fluid_still_sprite(fluid_id: &str) -> String {
    match fluid_id {
        "minecraft:water" | "minecraft:flowing_water" => {
            String::from("minecraft:block/water_still")
        }
        "minecraft:lava" | "minecraft:flowing_lava" => String::from("minecraft:block/lava_still"),
        _ => String::from("mekanism:mek_liquid/liquid"),
    }
}

fn write_string(out: &mut Vec<u8>, value: &str) {
    let bytes = value.as_bytes();
    out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(bytes);
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    const fn remaining(&self) -> usize {
        self.bytes.len() - self.offset
    }

    const fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], SeismicColumnDecodeError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(SeismicColumnDecodeError::Truncated)?;
        if end > self.bytes.len() {
            return Err(SeismicColumnDecodeError::Truncated);
        }
        let slice = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, SeismicColumnDecodeError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, SeismicColumnDecodeError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn read_i32(&mut self) -> Result<i32, SeismicColumnDecodeError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_string(&mut self) -> Result<String, SeismicColumnDecodeError> {
        let len = usize::from(self.read_u16()?);
        let raw = self.read_bytes(len)?;
        std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|_| SeismicColumnDecodeError::InvalidUtf8)
    }
}

fn count_of<'a>(counts: &'a mut Vec<(String, i32)>, key: &str) -> &'a mut i32 {
    if let Some(index) = counts.iter().position(|(name, _)| name == key) {
        &mut counts[index].1
    } else {
        counts.push((key.to_owned(), 0));
        let last = counts.len() - 1;
        &mut counts[last].1
    }
}

fn lookup(counts: &[(String, i32)], key: &str) -> i32 {
    counts
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, count)| *count)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_gui::screen::ScreenFrame;
    use mod_api::Hand;

    #[test]
    fn the_reader_puts_its_five_elements_where_java_does() {
        // `new GuiInnerScreen(this, 5, 11, 69, 50, ...)`, `(77, 11, 51, 160)`, `(129, 25, 132)`,
        // `(79, 81)`, `(129, 11, 14)` and `(129, 157, 14)`.
        assert_eq!(SeismicReaderGeometry::readout(), [5, 11, 69, 50]);
        assert_eq!(SeismicReaderGeometry::column_frame(), [77, 11, 51, 160]);
        assert_eq!(SeismicReaderGeometry::scroll_bar(), [129, 25, 14, 132]);
        assert_eq!(SeismicReaderGeometry::layer_arrow(), [79, 81]);
        assert_eq!(SeismicReaderGeometry::up_button(), [129, 11, 14, 14]);
        assert_eq!(SeismicReaderGeometry::down_button(), [129, 157, 14, 14]);
    }

    #[test]
    fn the_nine_layers_are_sixteen_pixels_apart_and_only_the_middle_is_unscaled() {
        // `(95, 146 - 16 * i)`, the middle at 0.8-free scale, the rest at 0.8 with their shifts.
        assert_eq!(
            SeismicReaderGeometry::layer_icon(4),
            ([95, 146 - 64], 1.0, [0.0, 0.0])
        );
        // Above the middle: `+1.7, +2.5`.
        assert_eq!(
            SeismicReaderGeometry::layer_icon(0),
            ([95, 146], 0.8, [1.7, 2.5])
        );
        // Below the middle: `+1.5, +0`.
        assert_eq!(
            SeismicReaderGeometry::layer_icon(8),
            ([95, 146 - 128], 0.8, [1.5, 0.0])
        );
        assert_eq!(VISIBLE_LAYERS, 9);
        assert_eq!(FOCUSED_LAYER, 4);
    }

    #[test]
    fn the_layer_is_counted_from_the_top_of_the_column() {
        // `getCurrentLayer()` = `blockList.size() - currentSelection - 1`.
        assert_eq!(SeismicReaderGeometry::current_layer(10, 0), 9);
        assert_eq!(SeismicReaderGeometry::current_layer(10, 9), 0);
        assert_eq!(SeismicReaderGeometry::current_layer(10, 10), -1);
    }

    struct Column(Vec<ColumnEntry>);

    impl ColumnSource for Column {
        fn min_y(&self) -> i32 {
            -64
        }
        fn player_y(&self) -> i32 {
            64
        }
        fn entries(&self) -> Vec<ColumnEntry> {
            self.0.clone()
        }
    }

    #[test]
    fn the_column_counts_blocks_and_fluids_separately() {
        // Stone twice, water once, a fluid-logged stone once: stone 3, water 2.
        let column = SeismicColumn::of(&Column(vec![
            ColumnEntry::Block {
                name: String::from("minecraft:stone"),
            },
            ColumnEntry::Block {
                name: String::from("minecraft:stone"),
            },
            ColumnEntry::Fluid {
                fluid: String::from("minecraft:water"),
            },
            ColumnEntry::BlockWithFluid {
                name: String::from("minecraft:stone"),
                fluid: String::from("minecraft:water"),
            },
        ]));
        assert_eq!(column.len(), 4);
        assert_eq!(column.block_count("minecraft:stone"), 3);
        assert_eq!(column.fluid_count("minecraft:water"), 2);
        // The layer arrow shows `minHeight + layer`.
        assert_eq!(column.layer_y(0), -64 + 3);
        assert_eq!(column.min_height, -64);
        // The read-out of the fluid-logged stone: its name and count, then its fluid's count.
        assert_eq!(column.readout(0), vec![1, 3, 1, 2]);
        // A plain stone line is its name and its count, two lines.
        assert_eq!(column.readout(3), vec![1, 3]);
        // A liquid: its fluid's name and the fluid's count.
        assert_eq!(column.readout(1), vec![1, 2]);
    }

    #[test]
    fn encoded_column_round_trips_inside_opening_extra_bytes_and_drives_screen() {
        // `GuiSeismicReader.java:49, 95-125`: 150×182 empty container, six widgets, scroll moves
        // from top layer downward.
        let column = SeismicColumn::of(&Column(vec![
            ColumnEntry::Block {
                name: String::from("minecraft:bedrock"),
            },
            ColumnEntry::Fluid {
                fluid: String::from("minecraft:lava"),
            },
            ColumnEntry::Block {
                name: String::from("minecraft:stone"),
            },
        ]));
        let mut extra = ContainerTarget::Item { hand: Hand::Off }.to_bytes();
        extra.extend_from_slice(&column.encode());

        let (decoded, needs_scan) = decode_opening_column(&extra);
        assert!(!needs_scan);
        assert_eq!(decoded, column);

        let blueprint = seismic_reader_blueprint();
        assert_eq!((blueprint.width, blueprint.height), (150, 182));
        assert_eq!(blueprint.inventory, None);
        assert!(!blueprint.draw_title);
        assert!(!blueprint.draw_inventory);

        let frame = ScreenFrame::new(0, 0, blueprint.width, blueprint.height, 320, 240, 0);
        let mut screen = MekanismScreen::new(
            frame,
            blueprint,
            Text::literal("Seismic Reader"),
            Text::literal("Inventory"),
        );
        let controller = add_seismic_reader(&mut screen, decoded);
        assert_eq!(screen.root().state().children().len(), 6);
        assert_eq!(controller.layer_y(), -64 + 2);
        assert_eq!(
            controller.readout_lines(),
            vec![
                Text::translate("block.minecraft.stone", Vec::new()),
                Text::translate(lang::ABUNDANCY, vec![Text::literal("1")]),
            ]
        );
        assert!(controller.adjust_scroll(-1.0));
        assert_eq!(controller.layer_y(), -64 + 1);
        assert_eq!(
            controller.readout_lines(),
            vec![
                Text::translate("block.minecraft.lava", Vec::new()),
                Text::translate(lang::ABUNDANCY, vec![Text::literal("1")]),
            ]
        );
    }
}
