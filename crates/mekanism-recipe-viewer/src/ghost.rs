// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The areas a screen element adds outside its panel, and the part of a ghost target that no
//! higher layer covers (`GuiElementHandler`, `GhostIngredientHandler`).
//!
//! A recipe viewer has to know two things about a Mekanism screen it does not own:
//!
//! - **extra areas**: a viewer refuses to draw over a screen's slots and buttons, and Mekanism's
//!   popup windows, scroll bars and filters stick out of the panel, so a viewer is told about
//!   every element that leaves the panel's rectangle ([`gui_extra_areas`]);
//! - **ghost targets**: dragging an item onto a screen slot sets it. A popup window in front of
//!   that slot covers a part of it, so only the visible part of the target may take the drop
//!   ([`GhostTarget::targets`]).
//!
//! Java walks two client class trees (`AbstractWidget`, `ContainerEventHandler`) to do this. The
//! port takes the same trees as data ([`AreaNode`]) and keeps the geometry, which is what the
//! viewer integration used. Where Sunrise differs is the delivery, not the arithmetic:
//! `PanelEvent::Dropped { stack, x, y }` names the point, and the target under it is the mod's own
//! element tree. A window covering the point owns it even when it has no eligible target.

use mekanism_api::chemical::ChemicalStack;
use mekanism_gui::geometry::Rect;
use mod_api::{ClientHost, FluidStack, ItemStack};

/// A resource dragged from a recipe viewer onto a screen filter or ghost slot
/// (`IRecipeViewerGhostTarget.IGhostIngredientConsumer`).
#[derive(Clone, Debug, PartialEq)]
pub enum GhostIngredient {
    /// An item stack (including block items for miner replacement slots).
    Item(ItemStack),
    /// A fluid stack (for fluid filter/gauge ghost targets).
    Fluid(FluidStack),
    /// A chemical stack (for chemical filter/gauge ghost targets).
    Chemical(ChemicalStack),
}

impl GhostIngredient {
    /// Whether this dragged ingredient carries a non-empty stack (`!stack.isEmpty()`).
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Item(stack) => stack.count() == 0,
            Self::Fluid(stack) => stack.amount == 0 || stack.key().is_none(),
            Self::Chemical(stack) => stack.is_empty(),
        }
    }
}

/// Which resource kinds a ghost target accepts (`IGhostItemConsumer`, `IGhostBlockItemConsumer`,
/// fluid and chemical consumers in `IRecipeViewerGhostTarget.java:19-43`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GhostTargetRule {
    /// Any non-empty item stack (`IGhostItemConsumer`).
    AnyItem,
    /// Only a non-empty item stack whose item resolves to a block (`IGhostBlockItemConsumer`,
    /// `GuiMinerFilterHelper.java:29-42`).
    BlockItem,
    /// Any non-empty fluid stack.
    Fluid,
    /// Any non-empty chemical stack.
    Chemical,
}

impl GhostTargetRule {
    /// Whether `ingredient` is accepted by this target rule on `host`.
    pub fn accepts(self, host: &dyn mod_api::Host, ingredient: &GhostIngredient) -> bool {
        if ingredient.is_empty() {
            return false;
        }
        match (self, ingredient) {
            (Self::AnyItem, GhostIngredient::Item(_)) => true,
            (Self::BlockItem, GhostIngredient::Item(stack)) => {
                host.item_block(stack.item()).is_some()
            }
            (Self::Fluid, GhostIngredient::Fluid(_)) => true,
            (Self::Chemical, GhostIngredient::Chemical(_)) => true,
            _ => false,
        }
    }
}

/// A live ghost drop target on a screen (`GhostIngredientHandler.TargetInfo`), pairing geometry,
/// visibility, resource acceptance rule, and the target-update callback.
pub struct GhostTargetSlot<'a> {
    /// Target rectangle and border inset (`GuiSlot.java:94-101` uses a 1-pixel border).
    pub target: GhostTarget,
    /// Whether the widget is currently visible (`widget.visible`).
    pub visible: bool,
    /// Resource kind rule (`IGhostIngredientConsumer.supportedTarget`).
    pub rule: GhostTargetRule,
    /// Layers in front of this target (covering popup windows) that occlude drops.
    pub covered: Vec<Rect>,
    /// Callback invoked with the accepted ingredient when the drop lands on an uncovered pixel.
    pub on_accept: Box<dyn FnMut(GhostIngredient) + 'a>,
}

/// Dispatches a dragged `ingredient` at screen-space `point` against `targets` in front-to-back
/// order (`GhostIngredientHandler.java:27-105`), updating at most one visible, uncovered,
/// accepting target.
pub fn dispatch_ghost_drop(
    host: &dyn mod_api::Host,
    targets: &mut [GhostTargetSlot<'_>],
    point: [i32; 2],
    ingredient: &GhostIngredient,
) -> bool {
    if ingredient.is_empty() {
        return false;
    }
    for entry in targets.iter_mut() {
        if !entry.visible {
            continue;
        }
        let visible_areas = entry.target.targets(&entry.covered);
        if !visible_areas
            .iter()
            .any(|rect| rect.contains(point[0], point[1]))
        {
            continue;
        }
        if entry.rule.accepts(host, ingredient) {
            (entry.on_accept)(ingredient.clone());
            return true;
        }
    }
    false
}

/// The frontmost visible window owns its covered area, even when it rejects the drop.
pub fn covering_window(
    windows: &mut [mekanism_gui::window::Window],
    frame: mekanism_gui::screen::ScreenFrame,
    point: [i32; 2],
) -> Option<&mut mekanism_gui::window::Window> {
    use mekanism_gui::element::Element;
    windows
        .iter_mut()
        .rev()
        .find(|window| window.state().visible && window.hit_test(frame, point))
}

/// Route a window-relative pointer to a single visible target. The caller supplies the
/// top covering window, or the root when the pointer is outside all windows.
pub fn drop_on(
    root: &mut dyn mekanism_gui::element::Element,
    host: &mut dyn ClientHost,
    frame: mekanism_gui::screen::ScreenFrame,
    stack: &mod_api::Stack,
    x: f32,
    y: f32,
) -> bool {
    if !(0.0..frame.gui_width as f32).contains(&x)
        || !(0.0..frame.gui_height as f32).contains(&y)
        || stack.count == 0
    {
        return false;
    }
    root.ghost_drop(host, frame.to_panel([x as i32, y as i32]), stack.item)
}

/// Screen-level panel drop routing (`PanelEvent::Dropped`): if a visible popup window covers
/// `(x, y)`, that window exclusively owns the drop (even if it rejects it, preventing drops from
/// leaking through to slots behind the popup); otherwise the drop goes to `root`.
pub fn drop_on_screen(
    root: &mut dyn mekanism_gui::element::Element,
    windows: &mut [mekanism_gui::window::Window],
    host: &mut dyn ClientHost,
    frame: mekanism_gui::screen::ScreenFrame,
    stack: &mod_api::Stack,
    x: f32,
    y: f32,
) -> bool {
    if let Some(window) = covering_window(windows, frame, [x.floor() as i32, y.floor() as i32]) {
        drop_on(window, host, frame, stack, x, y)
    } else {
        drop_on(root, host, frame, stack, x, y)
    }
}

/// Whether `area` leaves `parent` at all (`GuiElementHandler.areaSticksOut`).
pub fn area_sticks_out(area: Rect, parent: Rect) -> bool {
    area.x < parent.x
        || area.y < parent.y
        || area.right() > parent.right()
        || area.bottom() > parent.bottom()
}

/// One element of a screen's tree: its rectangle and, for a container, its children
/// (`AbstractWidget` and its `children()`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AreaNode {
    /// The element's rectangle, in the screen's coordinates.
    pub rect: Rect,
    /// The children of a container element, empty for a leaf.
    pub children: Vec<AreaNode>,
}

impl AreaNode {
    /// A leaf element with this rectangle.
    pub fn leaf(rect: Rect) -> Self {
        Self {
            rect,
            children: Vec::new(),
        }
    }

    /// A container element and its children.
    pub fn container(rect: Rect, children: Vec<AreaNode>) -> Self {
        Self { rect, children }
    }
}

/// Every area below `parent` that leaves it (`GuiElementHandler.getAreasFor`).
///
/// An element that leaves the parent is added whole; a child of it is added only if it leaves the
/// parent too, since an area that stays inside the parent's own panel needs no avoiding.
pub fn areas_for(parent: Rect, children: &[AreaNode]) -> Vec<Rect> {
    let mut areas = Vec::new();
    for child in children {
        if area_sticks_out(child.rect, parent) {
            areas.push(child.rect);
        }
        for grandchild in areas_for(child.rect, &child.children) {
            if area_sticks_out(grandchild, parent) {
                areas.push(grandchild);
            }
        }
    }
    areas
}

/// Every area of a screen that leaves its panel: its elements and its popup windows
/// (`GuiElementHandler.getGuiExtraAreas`).
pub fn gui_extra_areas(panel: Rect, children: &[AreaNode], windows: &[AreaNode]) -> Vec<Rect> {
    let mut areas = areas_for(panel, children);
    areas.extend(areas_for(panel, windows));
    areas
}

/// A screen element a recipe can be dropped on (`IRecipeViewerGhostTarget`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GhostTarget {
    /// The element's rectangle.
    pub rect: Rect,
    /// The pixels of each side that are border rather than drop area (`borderSize()`).
    pub border_size: i32,
}

impl GhostTarget {
    /// A target with no border.
    pub const fn new(rect: Rect) -> Self {
        Self {
            rect,
            border_size: 0,
        }
    }

    /// A target whose `border_size` pixels of each side are ignored (`TargetInfo`'s constructor).
    pub const fn with_border(rect: Rect, border_size: i32) -> Self {
        Self { rect, border_size }
    }

    /// The rectangle a drop actually lands on: the element inset by its border.
    pub fn area(&self) -> Rect {
        Rect::new(
            self.rect.x + self.border_size,
            self.rect.y + self.border_size,
            self.rect.width - 2 * self.border_size,
            self.rect.height - 2 * self.border_size,
        )
    }

    /// The visible parts of the target, as drop areas (`TargetInfo.convertToTargets`).
    ///
    /// `covered` is every layer in front of the target, back to front: an area fully covered has
    /// no target, a partly covered one has the parts that stick out.
    pub fn targets(&self, covered: &[Rect]) -> Vec<Rect> {
        let mut visible = Vec::new();
        add_visible_areas(&mut visible, self.area(), covered);
        visible
    }
}

/// Adds the parts of `area` that `covered` does not hide to `visible`
/// (`GhostIngredientHandler.addVisibleAreas`).
///
/// The first covering area that meets `area` decides: an area inside it adds nothing, a partly
/// covered one is cut into its uncovered pieces, and each piece is then tested against the
/// remaining covering areas (the ones in front of it).
pub fn add_visible_areas(visible: &mut Vec<Rect>, area: Rect, covered: &[Rect]) {
    let mut intersected = false;
    for (index, covering) in covered.iter().enumerate() {
        if intersects(area, *covering) {
            intersected = true;
            if !contains(*covering, area) {
                let uncovered = visible_area(area, *covering);
                if index + 1 == covered.len() {
                    visible.extend(uncovered);
                } else {
                    for part in uncovered {
                        add_visible_areas(visible, part, &covered[index + 1..]);
                    }
                }
            }
            // A covering area that meets the target decides its fate; later ones are behind the
            // piece just cut, and the recursion above has already tested them.
            break;
        }
    }
    if !intersected {
        visible.push(area);
    }
}

/// The parts of `area` that stick out of `covering` (`GhostIngredientHandler.getVisibleArea`).
///
/// `area` and `covering` must overlap. The result is ordered top, left, bottom, right as Java
/// builds it, and keeps Java's quirk of using the covering rectangle's height for the left and
/// right pieces of the single-side cases (`GhostIngredientHandler.java:233,245`).
pub fn visible_area(area: Rect, covering: Rect) -> Vec<Rect> {
    let x = area.x;
    let x2 = area.right();
    let y = area.y;
    let y2 = area.bottom();
    let cx = covering.x;
    let cx2 = covering.right();
    let cy = covering.y;
    let cy2 = covering.bottom();
    let intersects_top = y >= cy && y <= cy2;
    let intersects_left = x >= cx && x <= cx2;
    let intersects_bottom = y2 >= cy && y2 <= cy2;
    let intersects_right = x2 >= cx && x2 <= cx2;
    let mut areas = Vec::with_capacity(4);
    if intersects_top && intersects_bottom {
        if intersects_left {
            // Right section.
            areas.push(Rect::new(cx2, y, x2 - cx2, area.height));
        } else if intersects_right {
            // Left section.
            areas.push(Rect::new(x, y, cx - x, area.height));
        } else {
            // Two parallel sides: a left and a right section.
            areas.push(Rect::new(x, y, cx - x, area.height));
            areas.push(Rect::new(cx2, y, x2 - cx2, area.height));
        }
    } else if intersects_left && intersects_right {
        if intersects_top {
            // Bottom section.
            areas.push(Rect::new(x, cy2, area.width, y2 - cy2));
        } else if intersects_bottom {
            // Top section.
            areas.push(Rect::new(x, y, area.width, cy - y));
        } else {
            // Two parallel sides: a top and a bottom section.
            areas.push(Rect::new(x, y, area.width, cy - y));
            areas.push(Rect::new(x, cy2, area.width, y2 - cy2));
        }
    } else if intersects_top && intersects_left {
        areas.push(Rect::new(x, cy2, area.width, y2 - cy2));
        areas.push(Rect::new(cx2, y, x2 - cx2, cy2 - y));
    } else if intersects_top && intersects_right {
        areas.push(Rect::new(x, y, cx - x, cy2 - y));
        areas.push(Rect::new(x, cy2, area.width, y2 - cy2));
    } else if intersects_bottom && intersects_left {
        areas.push(Rect::new(x, y, area.width, cy - y));
        areas.push(Rect::new(cx2, cy, x2 - cx2, y2 - cy));
    } else if intersects_bottom && intersects_right {
        areas.push(Rect::new(x, y, area.width, cy - y));
        areas.push(Rect::new(x, cy, cx - x, y2 - cy));
    } else if intersects_top {
        areas.push(Rect::new(x, y, cx - x, cy2 - y));
        areas.push(Rect::new(x, cy2, area.width, y2 - cy2));
        areas.push(Rect::new(cx2, y, x2 - cx2, cy2 - y));
    } else if intersects_left {
        areas.push(Rect::new(x, y, area.width, cy - y));
        areas.push(Rect::new(x, cy2, area.width, y2 - cy2));
        areas.push(Rect::new(cx2, cy, x2 - cx2, covering.height));
    } else if intersects_bottom {
        areas.push(Rect::new(x, y, area.width, cy - y));
        areas.push(Rect::new(x, cy, cx - x, y2 - cy));
        areas.push(Rect::new(cx2, cy, x2 - cx2, y2 - cy));
    } else if intersects_right {
        areas.push(Rect::new(x, y, area.width, cy - y));
        areas.push(Rect::new(x, cy, cx - x, covering.height));
        areas.push(Rect::new(x, cy2, area.width, y2 - cy2));
    } else {
        // The covering area is entirely inside the target: four sections.
        areas.push(Rect::new(x, y, area.width, cy - y));
        areas.push(Rect::new(x, cy, cx - x, covering.height));
        areas.push(Rect::new(x, cy2, area.width, y2 - cy2));
        areas.push(Rect::new(cx2, cy, x2 - cx2, covering.height));
    }
    areas
}

/// Whether two rectangles overlap at all, not counting an edge they only share.
fn intersects(a: Rect, b: Rect) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}

/// Whether `outer` holds every pixel of `inner`.
fn contains(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

#[cfg(test)]
mod tests {
    #[test]
    fn panel_drop_changes_only_the_front_visible_block_target() {
        use mekanism_gui::{
            element::{Element, ElementState},
            screen::ScreenFrame,
            slot::{GuiSlot, SlotType},
        };
        use mod_api::{BlockKey, ClientHost, ItemKey};
        use std::sync::{Arc, Mutex, OnceLock};
        type Keys = (BlockKey, ItemKey, ItemKey);
        struct KeysMod(Arc<OnceLock<Keys>>);
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for KeysMod {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                self.0
                    .set((
                        r.block_key("minecraft:stone"),
                        r.item_key("minecraft:stone"),
                        r.item_key("minecraft:stick"),
                    ))
                    .unwrap();
            }
        }
        struct Blocks(Keys);
        impl mod_api::Host for Blocks {}
        mod_api::impl_host_areas!(Blocks, except(block_states));
        impl mod_api::prelude::BlockStatesHost for Blocks {
            fn item_block(&self, item: ItemKey) -> Option<BlockKey> {
                (item == self.0.1).then_some(self.0.0)
            }
        }
        impl ClientHost for Blocks {}
        mod_api::impl_client_host_areas!(Blocks, except(effects));
        impl mod_api::prelude::EffectsClientHost for Blocks {
            fn play_local_sound(
                &self,
                _: &mod_api::SoundPlay,
                _: u32,
            ) -> Option<mod_api::SoundRef> {
                None
            }
        }
        struct Parent(ElementState);
        impl Element for Parent {
            fn state(&self) -> &ElementState {
                &self.0
            }
            fn state_mut(&mut self) -> &mut ElementState {
                &mut self.0
            }
        }
        let keys = Arc::new(OnceLock::new());
        mod_api::testing::run_parts(&[mod_api::ModEntry::new(
            "test",
            Box::new(KeysMod(keys.clone())),
        )])
        .unwrap();
        let keys = *keys.get().unwrap();
        let mut host = Blocks(keys);
        // GuiMinerFilterHelper.java:29–35 and GuiFilter.getSlotOffset place the
        // replacement at (148, 18) within the editor. Its absolute origin is (158, 38).
        let frame = ScreenFrame::new(10, 20, 173, 90, 320, 240, 0);
        let mut root = Parent(ElementState::new(Rect::new(0, 0, 163, 90)));
        let writes = Arc::new(Mutex::new(Vec::new()));
        for layer in 0..2 {
            let writes = writes.clone();
            root.state_mut().children_mut().push(Box::new(
                GuiSlot::new(SlotType::Normal, 148, 18).on_block_drop(Box::new(move |_, item| {
                    writes.lock().unwrap().push((layer, item));
                })),
            ));
        }
        // GuiMinerFilterHelper.java:29–42 sets replaceTarget to the dropped block's item.
        let block = mod_api::Stack {
            item: keys.1,
            count: 17,
            components: String::new(),
        };
        let stick = mod_api::Stack {
            item: keys.2,
            ..block.clone()
        };
        assert!(!drop_on(&mut root, &mut host, frame, &block, 158., 40.)); // border
        assert!(!drop_on(&mut root, &mut host, frame, &block, 174., 40.)); // clipped by parent
        assert!(!drop_on(&mut root, &mut host, frame, &stick, 160., 40.));
        assert!(drop_on(&mut root, &mut host, frame, &block, 160., 40.));
        root.state_mut().children_mut()[1].state_mut().visible = false;
        assert!(drop_on(&mut root, &mut host, frame, &block, 160., 40.));
        assert_eq!(*writes.lock().unwrap(), [(1, keys.1), (0, keys.1)]);
        assert_eq!(block.count, 17);
    }

    use super::*;

    /// `areaSticksOut`: only pixels outside the parent count, so an element flush with its
    /// parent's edge does not stick out and one pixel past it does.
    #[test]
    fn an_area_sticks_out_only_past_the_panels_edge() {
        let panel = Rect::new(0, 0, 176, 166);
        assert!(!area_sticks_out(Rect::new(0, 0, 176, 166), panel));
        assert!(!area_sticks_out(Rect::new(4, 4, 20, 20), panel));
        assert!(area_sticks_out(Rect::new(-1, 4, 20, 20), panel));
        assert!(area_sticks_out(Rect::new(160, 4, 20, 20), panel));
        assert!(area_sticks_out(Rect::new(4, 150, 20, 20), panel));
    }

    /// `getAreasFor`: an element that leaves the panel is an extra area, its child is added only
    /// when the child leaves the panel as well (`GuiElementHandler.java:26-49`).
    #[test]
    fn a_panels_extra_areas_are_the_elements_that_leave_it() {
        let panel = Rect::new(0, 0, 176, 166);
        let tree = vec![
            // Inside the panel: no area of its own, and its child stays inside too.
            AreaNode::container(
                Rect::new(10, 10, 40, 40),
                vec![AreaNode::leaf(Rect::new(12, 12, 10, 10))],
            ),
            // A tab on the panel's left edge: outside, so an area; its child is inside it and
            // inside the panel.
            AreaNode::container(
                Rect::new(-30, 10, 30, 40),
                vec![AreaNode::leaf(Rect::new(-25, 12, 20, 20))],
            ),
            // A popup that leaves the panel on the right. Its child is flush with the popup's
            // right edge and so does not stick out of the popup; its grandchild goes past both.
            AreaNode::container(
                Rect::new(160, 20, 40, 30),
                vec![AreaNode::container(
                    Rect::new(170, 22, 20, 10),
                    vec![AreaNode::leaf(Rect::new(190, 22, 20, 10))],
                )],
            ),
        ];
        // `areaSticksOut` is strict, so an element flush with its container's edge is not an extra
        // area, and `getAreasFor` adds a grandchild only when it leaves the panel too
        // (`GuiElementHandler.java:22-49`).
        assert_eq!(
            areas_for(panel, &tree),
            vec![
                Rect::new(-30, 10, 30, 40),
                Rect::new(160, 20, 40, 30),
                Rect::new(190, 22, 20, 10),
            ]
        );
        // A grandchild flush with the outer panel's right edge sticks out of its own parent but
        // not of the panel, and is left out.
        let flush = vec![AreaNode::container(
            Rect::new(160, 20, 40, 30),
            vec![AreaNode::leaf(Rect::new(190, 22, 10, 10))],
        )];
        assert_eq!(areas_for(panel, &flush), vec![Rect::new(160, 20, 40, 30)]);
    }

    /// `getVisibleArea`: a target's top-left corner covered leaves its bottom and right strips,
    /// in Java's order (`GhostIngredientHandler.java:198-202`).
    #[test]
    fn a_covered_corner_leaves_two_strips() {
        assert_eq!(
            visible_area(Rect::new(0, 0, 10, 10), Rect::new(0, 0, 5, 5)),
            vec![Rect::new(0, 5, 10, 5), Rect::new(5, 0, 5, 5)]
        );
    }

    /// `getVisibleArea`: a covering area inside the target leaves four sides.
    #[test]
    fn a_covering_area_inside_the_target_leaves_four_sides() {
        assert_eq!(
            visible_area(Rect::new(0, 0, 10, 10), Rect::new(3, 3, 4, 4)),
            vec![
                Rect::new(0, 0, 10, 3),
                Rect::new(0, 3, 3, 4),
                Rect::new(0, 7, 10, 3),
                Rect::new(7, 3, 3, 4),
            ]
        );
    }

    /// `addVisibleAreas`: nothing in front keeps the whole target; a window fully in front takes
    /// it; a window over the left half keeps the right half. A target behind two layers gets the
    /// part neither covers, cut by both (`GhostIngredientHandler.java:107-146`).
    #[test]
    fn a_target_keeps_only_what_the_layers_in_front_leave() {
        let target = GhostTarget::new(Rect::new(10, 10, 20, 20));
        assert_eq!(target.targets(&[]), vec![Rect::new(10, 10, 20, 20)]);
        assert!(target.targets(&[Rect::new(0, 0, 100, 100)]).is_empty());
        assert_eq!(
            target.targets(&[Rect::new(0, 0, 20, 100)]),
            vec![Rect::new(20, 10, 10, 20)]
        );
        // The first layer covers the left half, the second the top right corner of what is left.
        assert_eq!(
            target.targets(&[Rect::new(0, 0, 20, 100), Rect::new(20, 0, 100, 20)]),
            vec![Rect::new(20, 20, 10, 10)]
        );
    }

    /// `TargetInfo`'s border: the pixels Java's `borderSize()` names are not drop area.
    #[test]
    fn a_targets_border_is_not_drop_area() {
        let target = GhostTarget::with_border(Rect::new(4, 6, 20, 20), 2);
        assert_eq!(target.area(), Rect::new(6, 8, 16, 16));
    }

    /// `getGuiExtraAreas`: the elements and the popup windows are both measured against the panel.
    #[test]
    fn windows_add_their_areas_too() {
        let panel = Rect::new(0, 0, 176, 166);
        let windows = vec![AreaNode::leaf(Rect::new(170, 20, 80, 90))];
        assert_eq!(
            gui_extra_areas(panel, &[], &windows),
            vec![Rect::new(170, 20, 80, 90)]
        );
    }

    /// Dragging a block vs non-block item onto an actual `FilterWindow` (`FilterKind::MinerTag`)
    /// with a real `GuiSlot` (`GuiSlot.java:94-101`), plus front-window occlusion via
    /// `drop_on_screen`: accepted block updates `replace_target`, border/non-block/occluded drops
    /// are rejected and leave `replace_target` untouched.
    #[test]
    fn miner_filter_window_ghost_drag_accepts_block_rejects_border_non_block_and_occlusion() {
        use mekanism_gui::{
            element::{Element, ElementState},
            screen::ScreenFrame,
            window::{
                MemoryWindowPositions, WindowSpec, build_window,
                filter::{FilterChildren, FilterExtras, FilterKind, FilterWindow, MinerExtras},
            },
        };
        use mod_api::{BlockKey, ClientHost, ItemKey};
        use std::sync::{Arc, Mutex, OnceLock};

        type Keys = (BlockKey, ItemKey, ItemKey);
        struct KeysMod(Arc<OnceLock<Keys>>);
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for KeysMod {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                self.0
                    .set((
                        r.block_key("minecraft:cobblestone"),
                        r.item_key("minecraft:cobblestone"),
                        r.item_key("minecraft:stick"),
                    ))
                    .unwrap();
            }
        }
        struct BlockHost(Keys);
        impl mod_api::Host for BlockHost {}
        mod_api::impl_host_areas!(BlockHost, except(block_states));
        impl mod_api::prelude::BlockStatesHost for BlockHost {
            fn item_block(&self, item: ItemKey) -> Option<BlockKey> {
                (item == self.0.1).then_some(self.0.0)
            }
        }
        impl ClientHost for BlockHost {}
        mod_api::impl_client_host_areas!(BlockHost, except(effects));
        impl mod_api::prelude::EffectsClientHost for BlockHost {
            fn play_local_sound(
                &self,
                _: &mod_api::SoundPlay,
                _: u32,
            ) -> Option<mod_api::SoundRef> {
                None
            }
        }
        struct Root(ElementState);
        impl Element for Root {
            fn state(&self) -> &ElementState {
                &self.0
            }
            fn state_mut(&mut self) -> &mut ElementState {
                &mut self.0
            }
        }

        let keys = Arc::new(OnceLock::new());
        mod_api::testing::run_parts(&[mod_api::ModEntry::new(
            "test",
            Box::new(KeysMod(keys.clone())),
        )])
        .unwrap();
        let keys = *keys.get().unwrap();
        let mut host = BlockHost(keys);

        let frame = ScreenFrame::new(20, 10, 176, 166, 320, 240, 0);
        let mut root = Root(ElementState::new(Rect::new(0, 0, 176, 166)));

        let replace_target: Arc<Mutex<Option<ItemKey>>> = Arc::new(Mutex::new(None));
        let replace_target_write = Arc::clone(&replace_target);
        let mut children = FilterChildren::empty();
        children.extras = FilterExtras::miner(MinerExtras {
            replace_target: Box::new(|| None),
            requires_replacement: Arc::new(|| false),
            on_replace_slot: Box::new(|_, _, _| false),
            on_replace_drop: Box::new(move |_, item| {
                *replace_target_write.lock().unwrap() = Some(item);
            }),
            on_toggle_replacement: Box::new(|_, _| false),
        });
        let filter_spec = FilterWindow::new(
            FilterKind::MinerTag,
            mod_api::Text::literal("Tag Filter"),
            true,
            176,
        )
        .spec(
            mekanism_menus::selected_window::WindowType::Unspecified,
            children,
        );
        let positions = MemoryWindowPositions::default();
        let filter_x = filter_spec.x;
        let filter_y = filter_spec.y;
        let filter_window = build_window(filter_spec, frame, &positions);
        // Replacement `GuiSlot` sits at `(filter_x + 148, filter_y + 18)` in panel space ->
        // `(frame.left + filter_x + 148, frame.top + filter_y + 18)` in screen space.
        let slot_screen_x = (frame.left + filter_x + 148) as f32;
        let slot_screen_y = (frame.top + filter_y + 18) as f32;

        let block_stack = mod_api::Stack {
            item: keys.1,
            count: 1,
            components: String::new(),
        };
        let stick_stack = mod_api::Stack {
            item: keys.2,
            count: 1,
            components: String::new(),
        };

        let mut windows = vec![filter_window];

        // 1. Border pixel of GuiSlot (x == rect.x) is rejected.
        assert!(!drop_on_screen(
            &mut root,
            &mut windows,
            &mut host,
            frame,
            &block_stack,
            slot_screen_x,
            slot_screen_y + 4.0,
        ));
        assert_eq!(*replace_target.lock().unwrap(), None);

        // 2. Non-block item (stick) on interior pixel is rejected; target stays None.
        assert!(!drop_on_screen(
            &mut root,
            &mut windows,
            &mut host,
            frame,
            &stick_stack,
            slot_screen_x + 4.0,
            slot_screen_y + 4.0,
        ));
        assert_eq!(*replace_target.lock().unwrap(), None);

        // 3. Covering frontmost window blocks drops from reaching the filter slot behind it.
        let cover_spec = WindowSpec::new(
            mekanism_menus::selected_window::WindowType::Unspecified,
            filter_x + 140,
            filter_y + 10,
            40,
            40,
        );
        let cover = build_window(cover_spec, frame, &positions);
        windows.push(cover);
        assert!(!drop_on_screen(
            &mut root,
            &mut windows,
            &mut host,
            frame,
            &block_stack,
            slot_screen_x + 4.0,
            slot_screen_y + 4.0,
        ));
        assert_eq!(*replace_target.lock().unwrap(), None);

        // 4. Removing the covering window lets the block drop land and update `replace_target`!
        windows.pop();
        assert!(drop_on_screen(
            &mut root,
            &mut windows,
            &mut host,
            frame,
            &block_stack,
            slot_screen_x + 4.0,
            slot_screen_y + 4.0,
        ));
        assert_eq!(*replace_target.lock().unwrap(), Some(keys.1));
    }

    /// Typed ghost drag for Item, Fluid, and Chemical stacks (`IRecipeViewerGhostTarget.java:19-43`,
    /// `GuiSlot.java:94-101`): verifies hit-testing, 1px border rejection, front-window occlusion,
    /// accepted vs rejected resource kinds, and target state updates.
    #[test]
    fn typed_item_fluid_and_chemical_ghost_drops_update_only_matching_uncovered_targets() {
        use mod_api::prelude::{BlockStatesHost, ItemsHost};

        let mut fake = crate::test_support::host_with(&["minecraft:stone", "minecraft:stick"]);
        fake.registries.resolve_fluids(["minecraft:water"]).unwrap();
        let stone_key = fake
            .item_key(&mod_api::Identifier::parse("minecraft:stone").unwrap())
            .unwrap();
        let stick_key = fake
            .item_key(&mod_api::Identifier::parse("minecraft:stick").unwrap())
            .unwrap();
        let water_key = fake.fluid_key("minecraft:water").unwrap();

        let item_ing = GhostIngredient::Item(ItemStack::new(stick_key, 1).unwrap());
        let fluid_ing = GhostIngredient::Fluid(FluidStack::new(water_key, 1000));
        let chem_ing = GhostIngredient::Chemical(ChemicalStack::new(
            mod_api::Identifier::parse("mekanism:hydrogen").unwrap(),
            250,
        ));
        let empty_chem = GhostIngredient::Chemical(ChemicalStack::empty());

        let mut item_slot: Option<GhostIngredient> = None;
        let mut fluid_slot: Option<GhostIngredient> = None;
        let mut chem_slot: Option<GhostIngredient> = None;

        let cover = Rect::new(50, 10, 10, 20);
        let mut targets = vec![
            GhostTargetSlot {
                target: GhostTarget::with_border(Rect::new(10, 10, 18, 18), 1),
                visible: true,
                rule: GhostTargetRule::AnyItem,
                covered: Vec::new(),
                on_accept: Box::new(|ing| item_slot = Some(ing)),
            },
            GhostTargetSlot {
                target: GhostTarget::with_border(Rect::new(40, 10, 18, 18), 1),
                visible: true,
                rule: GhostTargetRule::Fluid,
                // Right half (x >= 50) occluded by a popup window.
                covered: vec![cover],
                on_accept: Box::new(|ing| fluid_slot = Some(ing)),
            },
            GhostTargetSlot {
                target: GhostTarget::with_border(Rect::new(70, 10, 18, 18), 1),
                visible: true,
                rule: GhostTargetRule::Chemical,
                covered: Vec::new(),
                on_accept: Box::new(|ing| chem_slot = Some(ing)),
            },
        ];

        // Border pixel on item target (10, 15) rejected; interior (15, 15) rejects fluid & accepts item.
        assert!(!dispatch_ghost_drop(
            &fake,
            &mut targets,
            [10, 15],
            &item_ing
        ));
        assert!(!dispatch_ghost_drop(
            &fake,
            &mut targets,
            [15, 15],
            &fluid_ing
        ));
        assert!(dispatch_ghost_drop(
            &fake,
            &mut targets,
            [15, 15],
            &item_ing
        ));

        // Occluded right half of fluid target (53, 15) rejected; uncovered left half (44, 15)
        // rejects chemical and accepts fluid.
        assert!(!dispatch_ghost_drop(
            &fake,
            &mut targets,
            [53, 15],
            &fluid_ing
        ));
        assert!(!dispatch_ghost_drop(
            &fake,
            &mut targets,
            [44, 15],
            &chem_ing
        ));
        assert!(dispatch_ghost_drop(
            &fake,
            &mut targets,
            [44, 15],
            &fluid_ing
        ));

        // Chemical target rejects empty chemical and item, accepts hydrogen.
        assert!(!dispatch_ghost_drop(
            &fake,
            &mut targets,
            [75, 15],
            &empty_chem
        ));
        assert!(!dispatch_ghost_drop(
            &fake,
            &mut targets,
            [75, 15],
            &item_ing
        ));
        assert!(dispatch_ghost_drop(
            &fake,
            &mut targets,
            [75, 15],
            &chem_ing
        ));

        drop(targets);
        assert_eq!(item_slot, Some(item_ing));
        assert_eq!(fluid_slot, Some(fluid_ing));
        assert_eq!(chem_slot, Some(chem_ing));
        let _ = stone_key;
    }
}
