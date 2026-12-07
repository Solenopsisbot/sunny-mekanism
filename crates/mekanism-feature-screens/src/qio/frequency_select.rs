// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiQIOItemFrequencySelect` (52 lines) and `GuiQIOTileFrequencySelect` (58): the two screens the
//! QIO frequency tab opens.
//!
//! Both are a vanilla-width panel 11 pixels shorter than usual, its title one pixel up
//! (`GuiQIOItemFrequencySelect.java:26-29`), with a frequency selector at `(27, 17)` and a back
//! button at `(6, 6)`, 14 square, whose tooltip is [`TooltipUtils.BACK`](crate::tooltip::back)
//! (`:32-38`). The title is drawn with an offset of 17 so it clears the button
//! (`renderTitleTextWithOffset(guiGraphics, 17)`, `:42-45`).
//!
//! They differ in two things: where the frequencies come from (a held item's container, or a QIO
//! component tile) and whether the selector can colour its frequency — the item screen is an
//! `IGuiColorFrequencySelector`, the tile screen is not. The tile screen also skips the generic
//! tabs a tile screen otherwise has (`GuiQIOTileFrequencySelect.addGenericTabs`'s empty override),
//! because a frequency selector with an upgrade tab beside it would offer to edit a machine the
//! player has not opened yet.

use std::sync::{Arc, Mutex};

use mekanism_api::security::SecurityMode;
use mekanism_gui::button::MekanismImageButton;
use mekanism_gui::element::Element;
use mekanism_gui::geometry::{Rect, Tooltip};
use mekanism_gui::text::TEXT_TITLE;
use mekanism_screens::screen::MekanismScreen;
use mod_api::{ClientHost, Text};

use crate::lang;
use crate::parts::frequency_selector::{
    FrequencyHost, FrequencySelectorGeometry, selector_children,
};
use crate::tooltip;

/// The back button's place: `(6, 6)`, 14 square.
pub const BACK_BUTTON: Rect = Rect::new(6, 6, 14, 14);

/// How far the title is inset so the back button does not overlap it
/// (`renderTitleTextWithOffset(guiGraphics, 17)`).
pub const TITLE_INSET: i32 = 17;

/// The selector's top inside these screens (`new GuiFrequencySelector<>(this, 17)`).
pub const SELECTOR_Y: i32 = 17;

/// Which of the two selector screens this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrequencySelectKind {
    /// `GuiQIOItemFrequencySelect`: a held item's frequency, with a colour picker.
    Item,
    /// `GuiQIOTileFrequencySelect`: a QIO component's frequency, with no colour picker and no
    /// generic tabs.
    Tile,
}

impl FrequencySelectKind {
    /// Whether the selector has a colour slot and button
    /// (`IGuiColorFrequencySelector`).
    pub const fn coloured(&self) -> bool {
        matches!(self, Self::Item)
    }

    /// Whether the screen keeps the generic tile tabs
    /// (`GuiQIOTileFrequencySelect.addGenericTabs`'s empty override removes them).
    pub const fn has_generic_tabs(&self) -> bool {
        matches!(self, Self::Item)
    }

    /// The selector's geometry: `(27, 17)`, 132 by 121.
    pub const fn selector(&self) -> FrequencySelectorGeometry {
        FrequencySelectorGeometry::new(SELECTOR_Y, self.coloured())
    }

    /// The title's box: from 17 to `image_width - 17`, so it is centred between the back button
    /// and the panel's right edge (`renderTitleTextWithOffset`).
    pub const fn title_box(image_width: i32) -> [i32; 2] {
        [TITLE_INSET, image_width - TITLE_INSET]
    }
}

/// Adds the frequency-select screen's elements: the selector and its children, and the back
/// button, whose press the caller sends (`ClickedItemButton.BACK_BUTTON` or the tile's).
pub fn add_frequency_select(
    screen: &mut MekanismScreen,
    kind: FrequencySelectKind,
    host: Arc<dyn FrequencyHost>,
    mode: Arc<Mutex<SecurityMode>>,
    back: impl FnMut(&mut dyn ClientHost) + Send + 'static,
) {
    let geometry = kind.selector();
    let selector = geometry.rect();
    // The selector's own lines are the screen's, drawn in the panel's foreground pass; the
    // elements are its children.
    screen.add_element(Box::new(SelectorFrame::new(selector)));
    for child in selector_children(&host, geometry, &mode) {
        screen.add_element(child);
    }
    let mut back_press = back;
    screen.add_element(Box::new(
        MekanismImageButton::new(
            BACK_BUTTON,
            Box::new(|| "mekanism:button/back"),
            move |host, _click| {
                back_press(host);
                true
            },
            None,
        )
        .map_base(|base| {
            base.set_tooltip_source(Box::new(|| {
                Some(Tooltip::line(Text::translate(lang::BACK, Vec::new())))
            }))
        }),
    ));
}

/// The selector's own box: it draws nothing, but it is what the selector's lines are positioned
/// from, and what a click outside its children lands on.
struct SelectorFrame {
    state: mekanism_gui::element::ElementState,
}

impl SelectorFrame {
    fn new(rect: Rect) -> Self {
        let mut state = mekanism_gui::element::ElementState::new(rect);
        state.active = false;
        Self { state }
    }
}

impl Element for SelectorFrame {
    fn state(&self) -> &mekanism_gui::element::ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut mekanism_gui::element::ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "frequency_selector_frame"
    }
}

/// The colour the selector's lines are drawn in: `titleTextColor()`'s dark grey.
pub const SELECTOR_TEXT_COLOUR: u32 = TEXT_TITLE;

/// The tooltip the back button shows, exposed so a test can name it
/// (`TooltipUtils.BACK`).
pub fn back_tooltip() -> Option<Tooltip> {
    tooltip::back()
}

use mekanism_gui::element::{ClickEvent, DragEvent, DrawCtx, ElementState, InputCtx, ScrollEvent};
use mekanism_gui::scroll::lists::TextScrollList;
use mekanism_network::to_server::frequency::{
    SetTileFrequency, TypedIdentity, set_tile_frequency_channel,
};
use mekanism_security::frequency::identity::{
    FrequencyIdentityExt, from_security_mode_name, to_security_mode_name,
};
use mekanism_security::{FrequencyIdentity, FrequencyType};
use mekanism_tile::component::frequency::FrequencyRow;
use mekanism_tile::menu_data::{MenuPlan, MenuShape, MenuValues};

struct TileSelector {
    pos: mod_api::BlockPos,
    values: MenuValues,
    mode: Mutex<SecurityMode>,
    selected: Mutex<Option<FrequencyRow>>,
    status: Mutex<Vec<Text>>,
}

impl TileSelector {
    fn rows(&self) -> Vec<FrequencyRow> {
        let field = match *self.mode.lock().unwrap() {
            SecurityMode::Public => "public_frequencies",
            SecurityMode::Private => "private_frequencies",
            SecurityMode::Trusted => "trusted_frequencies",
        };
        self.values.payload(field).unwrap_or_default()
    }
    fn send(&self, host: &mut dyn ClientHost, data: TypedIdentity, set: bool) -> bool {
        super::live::sent(set_tile_frequency_channel().map(|ch| {
            ch.send(
                host,
                &SetTileFrequency {
                    set,
                    data,
                    pos: self.pos,
                },
            )
        }))
    }
}

struct IdentityList {
    list: TextScrollList,
    tile: Arc<TileSelector>,
    rows: Vec<FrequencyRow>,
}

/// The owner label a list row shows for ``name (owner)``: [`FrequencyRow::owner_label`], which is
/// the sent owner name, else the client's own resolution.
fn owner_label(ctx: &DrawCtx<'_>, row: &FrequencyRow) -> String {
    row.owner_label(ctx.host)
}

/// One selector row's text (`GuiFrequencySelector.updateButtons`, `:165-167`): a private list shows
/// the name alone, a public or trusted one appends the owner in parentheses.
pub fn row_text(mode: SecurityMode, name: &str, owner: &str) -> String {
    if mode == SecurityMode::Private {
        name.to_owned()
    } else {
        format!("{name} ({owner})")
    }
}

impl Element for IdentityList {
    fn state(&self) -> &ElementState {
        self.list.state()
    }
    fn state_mut(&mut self) -> &mut ElementState {
        self.list.state_mut()
    }
    fn element_type(&self) -> &'static str {
        "qio_frequency_list"
    }
    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let mode = *self.tile.mode.lock().unwrap_or_else(|e| e.into_inner());
        let rows: Vec<_> = self
            .tile
            .rows()
            .into_iter()
            .filter(|row| {
                row.identity.kind == FrequencyType::Qio && row.identity.identity.name().is_some()
            })
            .collect();
        if rows != self.rows {
            *self.tile.selected.lock().unwrap_or_else(|e| e.into_inner()) = None;
            // `GuiFrequencySelector.updateButtons`: a private list shows the name alone, the other
            // two `name + " (" + ownerName + ")"`.
            self.list.set_text(Some(
                rows.iter()
                    .filter_map(|row| {
                        let name = row.identity.identity.name()?;
                        Some(row_text(mode, name, &owner_label(ctx, row)))
                    })
                    .collect(),
            ));
            self.rows = rows;
        }
        let current = self
            .tile
            .values
            .payload::<Option<FrequencyRow>>("selected_frequency")
            .flatten();
        let lines = match current
            .as_ref()
            .filter(|row| row.identity.kind == FrequencyType::Qio)
            .and_then(|row| row.identity.identity.name().map(|name| (row, name)))
        {
            Some((row, name)) => {
                use mekanism_api::text::HasTextComponent;
                use mekanism_screens::tile::OwnerDisplay;
                // `GuiFrequencySelector.renderForeground` passes the frequency's own owner name
                // into `OwnerDisplay`, which only falls back to the client's lookup when it is
                // absent (`OwnerDisplay.java:71-101`).
                let owner = row.identity.identity.owner_uuid();
                let display = match ctx.host {
                    Some(host) => OwnerDisplay::resolve_client(
                        host,
                        host.local_player(),
                        owner,
                        row.owner_name.clone(),
                        None,
                        false,
                    ),
                    None => OwnerDisplay::new(None, owner, row.owner_name.clone(), false),
                };
                let mode = from_security_mode_name(row.identity.identity.security_mode());
                [
                    Text::translate(lang::FREQUENCY, vec![Text::literal(name.to_owned())]),
                    display.text_component(),
                    Text::translate(
                        lang::SECURITY,
                        vec![Text::translate(
                            crate::parts::frequency_selector::security_mode_key(mode),
                            vec![],
                        )],
                    ),
                ]
            }
            None => crate::parts::frequency_selector::status_lines(None, SecurityMode::Public),
        };
        *self.tile.status.lock().unwrap_or_else(|e| e.into_inner()) = lines.into();
        self.list.render_background_overlay(ctx);
    }
    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        self.list.render_foreground(ctx);
    }
    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.list.on_click(ctx, click);
        *self.tile.selected.lock().unwrap() =
            self.rows.get(self.list.selection() as usize).cloned();
    }
    fn mouse_dragged(&mut self, ctx: &mut InputCtx<'_>, drag: &DragEvent) -> bool {
        self.list.mouse_dragged(ctx, drag)
    }
    fn mouse_released(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        self.list.mouse_released(ctx, click)
    }
    fn mouse_scrolled(&mut self, ctx: &mut InputCtx<'_>, scroll: &ScrollEvent) -> bool {
        self.list.mouse_scrolled(ctx, scroll)
    }
}

pub(super) fn tile(
    screen: &mut MekanismScreen,
    sources: &mekanism_screens::screen::registry::ElementSources,
) {
    use mekanism_gui::{button::TranslationButton, text_field::GuiTextField, widgets::InnerScreen};
    let Some(pos) = sources.pos.map(super::live::pos) else {
        return;
    };
    let payloads = sources.payloads.clone();
    let plan = MenuPlan::of(&MenuShape {
        payloads: vec![
            "selected_frequency",
            "public_frequencies",
            "private_frequencies",
            "trusted_frequencies",
        ],
        ..Default::default()
    });
    let values = MenuValues::with_payloads(
        plan,
        Arc::new(|_| None),
        Arc::new(move |i| payloads.get(i as i16)),
    );
    let tile = Arc::new(TileSelector {
        pos,
        values,
        mode: Mutex::new(SecurityMode::Public),
        selected: Mutex::default(),
        status: Mutex::default(),
    });
    let geometry = FrequencySelectKind::Tile.selector();
    let rect = geometry.list();
    screen.add_element(Box::new(IdentityList {
        list: TextScrollList::new(rect.x, rect.y, rect.width, rect.height),
        tile: tile.clone(),
        rows: Vec::new(),
    }));
    let status = tile.clone();
    screen.add_element(Box::new(InnerScreen::with_text(
        27,
        82,
        122,
        30,
        move || {
            status
                .status
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        },
    )));
    for (index, (mode, icon)) in [
        (SecurityMode::Public, "mekanism:security/button_public"),
        (SecurityMode::Trusted, "mekanism:security/button_trusted"),
        (SecurityMode::Private, "mekanism:security/button_private"),
    ]
    .into_iter()
    .enumerate()
    {
        let tile = tile.clone();
        screen.add_element(Box::new(MekanismImageButton::new(
            geometry.security_button(index as i32),
            Box::new(move || icon),
            move |_, _| {
                *tile.mode.lock().unwrap() = mode;
                *tile.selected.lock().unwrap() = None;
                true
            },
            None,
        )));
    }
    for (set, rect, key) in [
        (true, geometry.set_button(), lang::BUTTON_SET),
        (false, geometry.delete_button(), lang::BUTTON_DELETE),
    ] {
        let tile = tile.clone();
        screen.add_element(Box::new(TranslationButton::new(
            rect,
            Text::translate(key, vec![]),
            move |host, _| {
                let selected = tile.selected.lock().unwrap().clone();
                selected.is_some_and(|row| {
                    (set || row.identity.identity.owner_uuid()
                        == host.local_player().map(|p| p.uuid()))
                        && tile.send(host, row.identity, set)
                })
            },
        )));
    }
    let mut field = GuiTextField::new(geometry.name_field());
    field.set_max_length(crate::parts::frequency_selector::MAX_FREQ_LENGTH);
    field.set_enter_handler(move |host, text| {
        if let Some(identity) = FrequencyIdentity::named(
            text,
            to_security_mode_name(*tile.mode.lock().unwrap()),
            host.local_player().map(|p| p.uuid()),
        ) {
            tile.send(host, TypedIdentity::new(FrequencyType::Qio, identity), true); // Refusals are reported by the channel.
        }
    });
    screen.add_element(Box::new(field));
    screen.add_element(Box::new(MekanismImageButton::new(
        BACK_BUTTON,
        Box::new(|| "mekanism:button/back"),
        move |host, _| {
            crate::packets::send_tile_button(
                host,
                pos,
                mekanism_network::to_server::button::ClickedTileButton::BackButton,
            )
        },
        None,
    )));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_selector_screens_shrink_the_panel_by_eleven_pixels() {
        // `super(container, inv, title, DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT - 11)`.
        let item = crate::frames::feature_screen("mekanism:qio_frequency_select_item")
            .expect("the item selector");
        assert_eq!((item.width, item.height), (176, 155));
        // `titleLabelY -= 1`.
        assert_eq!(item.blueprint().title_label, [8, 5]);
        let tile = crate::frames::feature_screen("mekanism:qio_frequency_select_tile")
            .expect("the tile selector");
        assert_eq!((tile.width, tile.height), (176, 155));
    }

    #[test]
    fn the_selector_starts_at_seventeen_and_the_back_button_sits_six_pixels_in() {
        // `new GuiFrequencySelector<>(this, 17)` puts the element at `(27, 17)`.
        assert_eq!(
            FrequencySelectKind::Item.selector().rect(),
            Rect::new(27, 17, 132, 121)
        );
        assert_eq!(BACK_BUTTON, Rect::new(6, 6, 14, 14));
        // The title's box clears the button: [17, 176 - 17].
        assert_eq!(FrequencySelectKind::title_box(176), [17, 159]);
        assert_eq!(back_tooltip().map(|tip| tip.lines.len()), Some(1));
    }

    #[test]
    fn only_the_items_selector_can_colour_its_frequency() {
        // `GuiQIOItemFrequencySelect implements IGuiColorFrequencySelector`; the tile one does not.
        assert!(FrequencySelectKind::Item.coloured());
        assert!(!FrequencySelectKind::Tile.coloured());
        assert!(FrequencySelectKind::Item.selector().colour_slot().is_some());
        assert!(FrequencySelectKind::Tile.selector().colour_slot().is_none());
        // The tile selector has no generic tabs; the item one keeps its own screen's.
        assert!(!FrequencySelectKind::Tile.has_generic_tabs());
    }

    #[test]
    fn a_public_row_names_its_owner_and_a_private_row_suppresses_it() {
        // GuiFrequencySelector.java:165-167: private lists show `freq.getName()`, the public and
        // trusted ones `freq.getName() + " (" + freq.getOwnerName() + ")"`.
        assert_eq!(
            row_text(SecurityMode::Public, "shared", "OfflineOwner"),
            "shared (OfflineOwner)"
        );
        assert_eq!(
            row_text(SecurityMode::Trusted, "friends", "OfflineOwner"),
            "friends (OfflineOwner)"
        );
        assert_eq!(
            row_text(SecurityMode::Private, "hidden", "OfflineOwner"),
            "hidden"
        );
    }
}
