// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The rate graphs (`client/gui/element/graph`).
//!
//! A graph is an inner-screen box whose columns are the machine's history: one pixel of
//! [`colors::GRAPHED_VALUE`] at each sample's value, a translucent column under it fading towards
//! the older samples, and the hovered sample marked with [`colors::HOVERED_COLUMN`]
//! (`GuiGraph.java:38-65`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `GuiGraph` | [`Graph`]: the element, its column maths and its per-sample tooltip |
//! | `GuiLongGraph` | [`Graph::long`], whose samples are a `LongSupplier` |
//! | `GuiDoubleGraph` | [`Graph::double`], whose samples are a `DoubleSupplier` |
//! | `SpecialColors.GRAPH_*` | [`colors`], the four defaults |
//!
//! **Two value kinds, one element.** Java has two subclasses because the sample type differs; the
//! arithmetic differs too — a long graph multiplies in `long` and divides by a `double`, a double
//! graph multiplies in `double` — so [`GraphValues`] keeps both and [`Graph::relative_height`]
//! runs the same expression Java's subclass does, wrapping like Java's integer multiply does.
//!
//! **A graph's history outlives its element.** `hasPersistentData` is true and Java copies the
//! samples across a screen rebuild in `syncFrom`, by casting the previous element to its own
//! subclass. [`Element::sync_from`] hands a `&dyn Element`, so the port downcasts through
//! [`crate::element::as_any`] and adds the old samples the way `GuiLongGraph.syncFrom` does.

use crate::element::{DrawCtx, Element, ElementState};
use crate::geometry::{Rect, Tooltip};
use mod_api::Text;

/// The graph box's background sprite (`GuiInnerScreen.SCREEN`, `GuiInnerScreen.java:18`).
pub const SCREEN: &str = "mekanism:inner_screen";

/// A graph's colours (`SpecialColors`' four graph entries, `SpecialColors.java:40-43`).
///
/// Package E12 owns `SpecialColors` and its colour atlas; these are the defaults E12 will read (or
/// move).
pub mod colors {
    /// The sample's own pixel (`GRAPH_GRAPHED_VALUE`).
    pub const GRAPHED_VALUE: u32 = 0xFF28_FF74;
    /// The pixel of the hovered sample (`GRAPH_HOVERED_VALUE`).
    pub const HOVERED_VALUE: u32 = 0xFFAD_DCFF;
    /// The column under a sample (`GRAPH_INTEGRAL`), drawn at
    /// `0.2 + 0.8 * index / size` of its alpha.
    pub const INTEGRAL: u32 = 0xFF24_AF5A;
    /// The column of the hovered sample (`GRAPH_HOVERED_COLUMN`), at half alpha.
    pub const HOVERED_COLUMN: u32 = 0xFF6D_B8FB;
}

/// `ARGB.color(float alpha, int argb)`: the alpha channel replaced by `floor(alpha * 255)`, the
/// colour kept (`ARGB.as8BitChannel`).
pub fn with_alpha(alpha: f32, argb: u32) -> u32 {
    let channel = (alpha * 255.0).floor() as i32;
    ((channel << 24) as u32) | (argb & 0x00FF_FFFF)
}

/// `MathUtils.clampToInt`: saturate to the `i32` range, then truncate.
pub fn clamp_to_int(value: f64) -> i32 {
    if value > f64::from(i32::MAX) {
        i32::MAX
    } else if value < f64::from(i32::MIN) {
        i32::MIN
    } else {
        value as i32
    }
}

/// A graph's samples, in the kind the machine reports (`GuiGraph`'s `COLLECTION`).
#[derive(Clone, Debug, PartialEq)]
pub enum GraphValues {
    /// A `LongList` of samples (`GuiLongGraph`).
    Long(Vec<i64>),
    /// A `DoubleList` of samples (`GuiDoubleGraph`).
    Double(Vec<f64>),
}

impl GraphValues {
    /// How many samples are drawn (`graphData.size()`).
    pub fn len(&self) -> usize {
        match self {
            Self::Long(values) => values.len(),
            Self::Double(values) => values.len(),
        }
    }

    /// Whether there are no samples.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The sample at `index` as a number, for the tooltip.
    pub fn get(&self, index: usize) -> f64 {
        match self {
            Self::Long(values) => values[index] as f64,
            Self::Double(values) => values[index],
        }
    }
}

/// A long graph's next sample (`LongSupplier`).
pub type LongSource = Box<dyn Fn() -> i64 + Send>;
/// A double graph's next sample (`DoubleSupplier`).
pub type DoubleSource = Box<dyn Fn() -> f64 + Send>;

/// What a graph adds to itself each tick.
enum DataSource {
    Long(LongSource),
    Double(DoubleSource),
}

/// A rate graph (`GuiLongGraph` or `GuiDoubleGraph`).
pub struct Graph {
    state: ElementState,
    values: GraphValues,
    data: DataSource,
    /// The highest sample drawn, `10` until a bigger one arrives (`currentScale`).
    scale: f64,
    /// Whether the scale stays where the caller put it (`fixedScale`).
    fixed_scale: bool,
    /// The tooltip line for the hovered sample (`DoubleGraphDataHandler.getDataDisplay`).
    display: Box<dyn Fn(f64) -> Text + Send>,
    /// The sample the current tooltip was built for (`lastInfo`).
    last_info: Option<Text>,
    /// The one-pixel column rect the tooltip draws at while a sample is hovered
    /// (`cachedTooltipRect`).
    cached_tooltip_rect: Option<Rect>,
}

impl Graph {
    /// A graph of `width` by `height` at `(x, y)` drawing `values`, whose history is `data`
    /// (`GuiLongGraph`).
    pub fn long(
        width: i32,
        height: i32,
        x: i32,
        y: i32,
        data: LongSource,
        display: Box<dyn Fn(i64) -> Text + Send>,
    ) -> Self {
        Self {
            state: ElementState::new(Rect::new(x, y, width, height)),
            values: GraphValues::Long(Vec::new()),
            data: DataSource::Long(data),
            scale: 10.0,
            fixed_scale: false,
            display: Box::new(move |value| display(value as i64)),
            last_info: None,
            cached_tooltip_rect: None,
        }
    }

    /// A graph of `width` by `height` at `(x, y)` drawing `values`, whose history is `data`
    /// (`GuiDoubleGraph`).
    pub fn double(
        width: i32,
        height: i32,
        x: i32,
        y: i32,
        data: DoubleSource,
        display: Box<dyn Fn(f64) -> Text + Send>,
    ) -> Self {
        Self {
            state: ElementState::new(Rect::new(x, y, width, height)),
            values: GraphValues::Double(Vec::new()),
            data: DataSource::Double(data),
            scale: 10.0,
            fixed_scale: false,
            display,
            last_info: None,
            cached_tooltip_rect: None,
        }
    }

    /// Keeps the scale at `scale` however large the samples are (`enableFixedScale`).
    pub fn enable_fixed_scale(&mut self, scale: f64) {
        self.fixed_scale = true;
        self.scale = scale;
    }

    /// Starts the scale at `min_scale` (`setMinScale`); growing samples still raise it.
    pub fn set_min_scale(&mut self, min_scale: f64) {
        self.scale = min_scale;
    }

    /// The scale the samples are drawn against (`currentScale`).
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The samples drawn, oldest first.
    pub const fn values(&self) -> &GraphValues {
        &self.values
    }

    /// Adds a sample, dropping the oldest once the box is full (`addData`).
    ///
    /// A graph holds `width - 2` samples, one per column inside its border, and any sample above
    /// the current scale raises it unless the scale is fixed.
    fn add_value(&mut self, value: f64) {
        let columns = (self.state.rect.width - 2).max(0) as usize;
        match &mut self.values {
            GraphValues::Long(values) => {
                if values.len() == columns {
                    values.remove(0);
                }
                values.push(value as i64);
            }
            GraphValues::Double(values) => {
                if values.len() == columns {
                    values.remove(0);
                }
                values.push(value);
            }
        }
        if !self.fixed_scale && value > self.scale {
            self.scale = value;
        }
    }

    /// Adds `value` as a long sample (`GuiLongGraph.addData`).
    pub fn add_long(&mut self, value: i64) {
        self.add_value(value as f64);
    }

    /// Adds `value` as a double sample (`GuiDoubleGraph.addData`).
    pub fn add_double(&mut self, value: f64) {
        self.add_value(value);
    }

    /// A sample's column height in pixels (`getRelativeHeight`), at most `height`.
    ///
    /// The long form multiplies in `i64` and divides by the `double` scale, exactly as Java's
    /// `data * height / (double) currentScale` does, wrapping where Java wraps; the double form
    /// multiplies in `f64`.
    pub fn relative_height(&self, index: usize, height: i32) -> i32 {
        match &self.values {
            GraphValues::Long(values) => {
                let scale = self.scale as i64;
                let data = scale.min(values[index]);
                let scaled = data.wrapping_mul(i64::from(height)) as f64;
                clamp_to_int(scaled / self.scale)
            }
            GraphValues::Double(values) => {
                let data = self.scale.min(values[index]);
                clamp_to_int(data * f64::from(height) / self.scale)
            }
        }
    }

    /// The sample index under `mouse`'s x in panel coordinates (`GuiGraph`'s
    /// `mouseX - getX()`); the highlight also needs the pointer between the box's top and its
    /// bottom two pixels, but the tooltip only needs the column.
    fn hover_index(&self, mouse: [i32; 2]) -> Option<usize> {
        let index = mouse[0] - self.state.rect.x;
        if index < 0 || index as usize >= self.values.len() {
            None
        } else {
            Some(index as usize)
        }
    }
}

impl Element for Graph {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "graph"
    }

    /// `GuiGraph.drawBackground`: the box, then one column per sample — its value pixel, its
    /// integral column, and the hovered sample's column and pixel over them.
    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        ctx.draw.sprite_whole(SCREEN, rect.to_f32(), None);
        let x = rect.x + 1;
        let y = rect.y + 1;
        let height = rect.height - 2;
        let hover_index = self
            .hover_index(ctx.mouse)
            .filter(|_| ctx.mouse[1] >= rect.y && ctx.mouse[1] < rect.y + rect.height - 2);
        let size = self.values.len();
        for index in 0..size {
            let relative_height = self.relative_height(index, height);
            let start_x = x + index as i32;
            let start_y = y + height - relative_height;
            ctx.draw.fill(
                [start_x as f32, start_y as f32, 1.0, 1.0],
                colors::GRAPHED_VALUE,
            );
            let fade = 0.2 + 0.8 * index as f32 / size as f32;
            ctx.draw.fill(
                [start_x as f32, start_y as f32, 1.0, relative_height as f32],
                with_alpha(fade, colors::INTEGRAL),
            );
            if hover_index == Some(index) {
                ctx.draw.fill(
                    [start_x as f32, y as f32, 1.0, height as f32],
                    with_alpha(0.5, colors::HOVERED_COLUMN),
                );
                ctx.draw.fill(
                    [start_x as f32, start_y as f32, 1.0, 1.0],
                    colors::HOVERED_VALUE,
                );
            }
        }
    }

    /// The hovered sample's line, and the one-pixel column it draws at
    /// (`GuiGraph.updateTooltip`).
    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        let Some(index) = self.hover_index(mouse) else {
            self.last_info = None;
            self.cached_tooltip_rect = None;
            self.state.tooltip = None;
            return;
        };
        let rect = self.state.rect;
        self.cached_tooltip_rect = Some(Rect::new(rect.x, rect.y, 1, rect.height));
        let info = (self.display)(self.values.get(index));
        if self.last_info.as_ref() == Some(&info) {
            return;
        }
        self.last_info = Some(info.clone());
        self.state.tooltip = Some(Tooltip::line(info));
    }

    /// A graph's tooltip hangs off the hovered column (`getTooltipRectangle`).
    fn tooltip_rect(&self) -> Rect {
        self.cached_tooltip_rect.unwrap_or_else(|| self.rect())
    }

    fn tick(&mut self) {
        enum Next {
            Long(i64),
            Double(f64),
        }
        let next = match &self.data {
            DataSource::Long(data) => Next::Long(data()),
            DataSource::Double(data) => Next::Double(data()),
        };
        match next {
            Next::Long(value) => self.add_long(value),
            Next::Double(value) => self.add_double(value),
        }
    }

    /// A graph keeps its history across a screen rebuild (`hasPersistentData`).
    fn has_persistent_data(&self) -> bool {
        true
    }

    /// Adds the previous graph's samples, as `GuiLongGraph.syncFrom` and `GuiDoubleGraph.syncFrom`
    /// do (`for (long data : ((GuiLongGraph) element).graphData) addData(data)`).
    ///
    /// A previous element that is not a graph leaves the new one's samples alone, where Java's
    /// cast would throw.
    fn sync_from(&mut self, previous: &dyn Element) {
        self.sync_children_from(previous);
        let Some(previous) = crate::element::as_any(previous).downcast_ref::<Graph>() else {
            return;
        };
        match previous.values() {
            GraphValues::Long(values) => {
                for value in values {
                    self.add_long(*value);
                }
            }
            GraphValues::Double(values) => {
                for value in values {
                    self.add_double(*value);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_util::text::text_utils::{format_float, format_int};

    /// The tooltip line a long graph's screen builds for a sample (`getDataDisplay`), through the
    /// same number formatting Mekanism's screens use.
    fn long_display(value: i64) -> Text {
        Text::literal(format_int(value))
    }

    /// The tooltip line a double graph's screen builds for a sample.
    fn double_display(value: f64) -> Text {
        Text::literal(format_float(value))
    }

    /// A graph of the given inner width (its box is `width` wide), 20 tall at the origin.
    fn long_graph(width: i32) -> Graph {
        Graph::long(width, 20, 0, 0, Box::new(|| 0), Box::new(long_display))
    }

    #[test]
    fn a_graph_keeps_one_sample_per_inner_column() {
        // `GuiLongGraph.addData`: `if (graphData.size() == width - 2) remove(0)`, so a 10-wide box
        // holds 8 samples, one per column inside its border.
        let mut graph = long_graph(10);
        for value in 1..=8 {
            graph.add_long(value);
        }
        assert_eq!(graph.values().len(), 8);
        assert_eq!(graph.values().get(0), 1.0);
        graph.add_long(9);
        assert_eq!(graph.values().len(), 8);
        assert_eq!(graph.values().get(0), 2.0);
        assert_eq!(graph.values().get(7), 9.0);
    }

    #[test]
    fn the_scale_is_the_largest_sample_unless_it_is_fixed() {
        // `currentScale` starts at 10, only ever grows, and `enableFixedScale` stops it growing.
        let mut graph = long_graph(10);
        assert_eq!(graph.scale(), 10.0);
        graph.add_long(4);
        assert_eq!(graph.scale(), 10.0);
        graph.add_long(11);
        assert_eq!(graph.scale(), 11.0);
        graph.add_long(7);
        assert_eq!(graph.scale(), 11.0);
        // A fixed scale ignores a bigger sample, and `setMinScale` moves it either way.
        let mut fixed = long_graph(10);
        fixed.enable_fixed_scale(5.0);
        fixed.add_long(100);
        assert_eq!(fixed.scale(), 5.0);
        let mut lowered = long_graph(10);
        lowered.add_long(20);
        lowered.set_min_scale(4.0);
        assert_eq!(lowered.scale(), 4.0);
    }

    #[test]
    fn a_long_sample_is_drawn_as_value_times_height_over_scale() {
        // `GuiLongGraph.getRelativeHeight`: `clampToInt(data * height / (double) currentScale)`
        // with `data = Math.min(currentScale, sample)`.
        let mut graph = long_graph(10);
        graph.add_long(5);
        graph.add_long(10);
        // Both fit under the initial scale of 10: 5 * 20 / 10 and 10 * 20 / 10.
        assert_eq!(graph.relative_height(0, 20), 10);
        assert_eq!(graph.relative_height(1, 20), 20);
        // A sample above the scale raises it (`addData`), so every column is then drawn against
        // the new scale of 20: 5 * 20 / 20.
        graph.add_long(20);
        assert_eq!(graph.scale(), 20.0);
        assert_eq!(graph.relative_height(0, 20), 5);
        assert_eq!(graph.relative_height(2, 20), 20);
        // 5 of a 20 scale in a 15-pixel column is 3.75, truncated to 3.
        assert_eq!(graph.relative_height(0, 15), 3);
        // A fixed scale never grows, so a sample above it is capped at the full height.
        let mut fixed = long_graph(10);
        fixed.enable_fixed_scale(5.0);
        fixed.add_long(50);
        assert_eq!(fixed.scale(), 5.0);
        assert_eq!(fixed.relative_height(0, 20), 20);
    }

    #[test]
    fn a_double_sample_is_drawn_as_value_times_height_over_scale() {
        // `GuiDoubleGraph.getRelativeHeight`, in doubles: 2.5 of 10 over 20 pixels is 5.
        let mut graph = Graph::double(10, 20, 0, 0, Box::new(|| 0.0), Box::new(double_display));
        graph.add_double(2.5);
        graph.add_double(1.9);
        assert_eq!(graph.relative_height(0, 20), 5);
        // 1.9 * 20 / 10 = 3.8, truncated to 3.
        assert_eq!(graph.relative_height(1, 20), 3);
    }

    #[test]
    fn the_column_alpha_fades_from_the_oldest_sample_to_the_newest() {
        // `GuiGraph.drawBackground` fills each integral column with
        // `ARGB.color(0.2 + 0.8 * i / size, GRAPH_INTEGRAL)`.
        // `ARGB.as8BitChannel` floors `alpha * 255` in floats: 0.2 -> 51, 0.6 -> 153, 1.0 -> 255.
        assert_eq!(with_alpha(0.2, colors::INTEGRAL), 0x3324_AF5A);
        assert_eq!(with_alpha(0.6, colors::INTEGRAL), 0x9924_AF5A);
        assert_eq!(with_alpha(1.0, colors::INTEGRAL), 0xFF24_AF5A);
        // The hovered column is half alpha, and the colour's own alpha is dropped, not blended.
        assert_eq!(with_alpha(0.5, colors::HOVERED_COLUMN), 0x7F6D_B8FB);
        assert_eq!(with_alpha(0.5, 0x0024_AF5A), 0x7F24_AF5A);
        // The four defaults, from `SpecialColors.java:40-43`.
        assert_eq!(colors::GRAPHED_VALUE, 0xFF28_FF74);
        assert_eq!(colors::HOVERED_VALUE, 0xFFAD_DCFF);
        assert_eq!(colors::INTEGRAL, 0xFF24_AF5A);
        assert_eq!(colors::HOVERED_COLUMN, 0xFF6D_B8FB);
    }

    #[test]
    fn the_hovered_column_is_the_one_under_the_pointer() {
        // `hoverIndex = mouseX - getX()`, and the box is `mekanism:inner_screen`.
        let mut graph = long_graph(10);
        graph.state_mut().rect = Rect::new(20, 30, 10, 20);
        graph.add_long(1);
        graph.add_long(2);
        graph.add_long(3);
        assert_eq!(graph.hover_index([20, 35]), Some(0));
        assert_eq!(graph.hover_index([22, 35]), Some(2));
        // Past the last sample, before the first column, and nothing at all.
        assert_eq!(graph.hover_index([23, 35]), None);
        assert_eq!(graph.hover_index([19, 35]), None);
        assert_eq!(SCREEN, "mekanism:inner_screen");
    }

    #[test]
    fn a_graph_ticks_one_sample_from_its_supplier() {
        // `GuiLongGraph.tick` adds `dataSupplier.getAsLong()` after the element's own tick.
        let mut graph = Graph::long(10, 20, 0, 0, Box::new(|| 7), Box::new(long_display));
        graph.tick();
        graph.tick();
        assert_eq!(graph.values().len(), 2);
        assert_eq!(graph.values().get(1), 7.0);
        let mut doubles = Graph::double(10, 20, 0, 0, Box::new(|| 0.5), Box::new(double_display));
        doubles.tick();
        assert_eq!(doubles.values().get(0), 0.5);
        // A graph's history is data a rebuilt screen must keep (`hasPersistentData`).
        assert!(graph.has_persistent_data());
    }

    #[test]
    fn a_rebuilt_graph_takes_the_previous_graph_s_samples() {
        // `GuiLongGraph.syncFrom`: `for (long data : ((GuiLongGraph) element).graphData)
        // addData(data)`, so the rebuilt element starts with the old one's history.
        let mut previous = long_graph(10);
        for value in 1..=5 {
            previous.add_long(value);
        }
        let mut rebuilt = long_graph(10);
        rebuilt.sync_from(&previous);
        assert_eq!(rebuilt.values(), previous.values());
        // The copy adds, it does not replace: a sample the new graph already had stays first.
        let mut already = long_graph(10);
        already.add_long(60);
        already.sync_from(&previous);
        assert_eq!(already.values().len(), 6);
        assert_eq!(already.values().get(0), 60.0);
        assert_eq!(already.values().get(5), 5.0);
        // A double graph takes doubles, and a graph of another kind is not one.
        let mut doubles = Graph::double(10, 20, 0, 0, Box::new(|| 0.0), Box::new(double_display));
        doubles.add_double(2.5);
        let mut rebuilt_doubles =
            Graph::double(10, 20, 0, 0, Box::new(|| 0.0), Box::new(double_display));
        rebuilt_doubles.sync_from(&doubles);
        assert_eq!(rebuilt_doubles.values(), doubles.values());
        let mut other = long_graph(10);
        other.sync_from(&Graph::double(
            10,
            20,
            0,
            0,
            Box::new(|| 0.0),
            Box::new(double_display),
        ));
        assert!(other.values().is_empty());
    }
}
