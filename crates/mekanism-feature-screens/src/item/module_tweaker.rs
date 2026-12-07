// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module tweaker's display slots, module selection and settings callback.
//! A menu index selects an element on screen. Only its backing inventory index goes on the wire.

use std::sync::{Arc, Mutex};

use mekanism_api::gear::ModuleHelper;
use mekanism_api::gear::config::ModuleBooleanConfig;
use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{HasTranslationKey, LangEntry};
use mekanism_gui::custom::module::{
    MODULE_SCREEN_HEIGHT, MODULE_SCREEN_WIDTH, ModuleHeaders, ModuleScreen, boolean_rows,
};
use mekanism_gui::element::Element;
use mekanism_gui::screen::ScreenFrame;
use mekanism_gui::scroll::{ScrollPersistence, lists::TextScrollList};
use mekanism_gui::slot::SlotType;
use mekanism_menus::container_type::ids::MODULE_TWEAKER;
use mekanism_menus::item::module_tweaker_slots;
use mekanism_menus::slot::{MenuSlot, PlayerSlot};
use mekanism_network::to_server::misc::{
    ModuleConfigTarget, UpdateModuleSettings, update_module_settings_channel,
};
use mekanism_screens::screen::{BASE_BACKGROUND, Blueprint, MekanismScreen};
use mod_api::client::widgets::{ScreenWidget, ScreenWidgets};
use mod_api::{
    ClientHost, DrawContext, Identifier, ItemStack, MenuRef, MenuScreen, MenuScreenLayout,
    MenuScreenOpen, MenusRegistrar, ScreenView, Text,
};

fn slots() -> Vec<PlayerSlot> {
    module_tweaker_slots()
        .into_iter()
        .filter_map(|slot| match slot {
            MenuSlot::Player(player) => Some(player),
            _ => None,
        })
        .collect()
}

const WIDTH: i32 = 266;
const HEIGHT: i32 = 186;

/// Register the tweaker's panel during client menu registration.
pub fn register(registrar: &mut dyn MenusRegistrar) -> Result<(), String> {
    registrar.register_menu_screen(
        MODULE_TWEAKER,
        Arc::new(|_: &dyn ClientHost, open: MenuScreenOpen<'_>| {
            let slots = slots();
            if open.declared_player_slots != slots.len() || open.backing_slots != 0 {
                return None;
            }
            let layout = MenuScreenLayout {
                width: WIDTH as f32,
                height: HEIGHT as f32,
                own_background: true,
                own_labels: true,
                ..MenuScreenLayout::default()
            };
            Some(MenuScreen::new(layout).with_draw(move |_, frame, draw| {
                let [left, top] = frame.origin;
                draw.sprite_whole(
                    BASE_BACKGROUND,
                    [left, top, WIDTH as f32, HEIGHT as f32],
                    None,
                );
                for slot in &slots {
                    let [x, y] = slot.position;
                    draw.sprite_whole(
                        SlotType::Normal.texture(),
                        [left + (x - 1) as f32, top + (y - 1) as f32, 18., 18.],
                        None,
                    );
                }
            }))
        }),
    )
}

/// Mount during screen_init_post. The owning mod supplies its module registry and client
/// security prediction. The server independently checks access again on every edit.
pub fn mount(
    host: &dyn ClientHost,
    view: &ScreenView<'_>,
    widgets: &mut dyn ScreenWidgets,
    helper: &'static dyn ModuleHelper,
    can_access: fn(&dyn ClientHost, &ItemStack) -> bool,
) {
    if view.menu != Some(MODULE_TWEAKER) {
        return;
    }
    let Some(menu) = host.local_player().and_then(|p| p.container_menu(host)) else {
        return;
    };
    let slots = slots();
    for (index, slot) in slots.iter().enumerate() {
        if let Err(error) =
            host.set_screen_slot(MODULE_TWEAKER, index, Some(slot.position.map(|v| v as f32)))
        {
            log::error!("mekanism: could not position module slot {index}: {error:?}");
        }
    }
    let [x, y, _, _] = view.rect;
    let frame = ScreenFrame::new(
        x as i32,
        y as i32,
        WIDTH,
        HEIGHT,
        WIDTH,
        HEIGHT,
        host.millis(),
    );
    let mut blueprint = Blueprint::new(WIDTH, HEIGHT);
    blueprint.draw_inventory = false;
    blueprint.title_label[0] += 24;
    let title = view
        .title
        .cloned()
        .unwrap_or_else(|| MekanismLang::ModuleTweaker.translate());
    let mut screen = MekanismScreen::new(
        frame,
        blueprint,
        title,
        Text::translate("container.inventory", vec![]),
    );
    screen.root_mut().text_mut().title_centred = false;
    let mut widget = Tweaker {
        menu,
        slots,
        helper,
        can_access,
        screen,
        selected: None,
        valid: Vec::new(),
        module_ids: Vec::new(),
        list: ScrollPersistence::new(),
        pending: Arc::default(),
        last_state: None,
    };
    widget.refresh(host);
    widgets.add_widget(Box::new(widget));
}

struct Tweaker {
    menu: MenuRef,
    slots: Vec<PlayerSlot>,
    helper: &'static dyn ModuleHelper,
    can_access: fn(&dyn ClientHost, &ItemStack) -> bool,
    screen: MekanismScreen,
    selected: Option<usize>,
    valid: Vec<bool>,
    module_ids: Vec<Identifier>,
    list: ScrollPersistence,
    pending: Arc<Mutex<Option<UpdateModuleSettings>>>,
    last_state: Option<i32>,
}

impl Tweaker {
    fn refresh(&mut self, host: &dyn ClientHost) {
        self.last_state = self.menu.state_id(host);
        self.valid = (0..self.slots.len())
            .map(|index| {
                self.menu.slot(host, index).flatten().is_some_and(|stack| {
                    self.helper.is_module_container(host, stack.item())
                        && (self.can_access)(host, &stack)
                })
            })
            .collect();
        if !self.selected.is_some_and(|i| self.valid[i]) {
            self.selected = self.valid.iter().position(|valid| *valid);
            self.list = ScrollPersistence::new();
            self.module_ids.clear();
        }
        self.rebuild(host);
    }

    fn rebuild(&mut self, host: &dyn ClientHost) {
        // TextScrollList uses -1 for no selection.
        let selected_module = usize::try_from(self.list.selected())
            .ok()
            .and_then(|i| self.module_ids.get(i))
            .cloned();
        self.screen.root_mut().state_mut().children_mut().clear();
        self.module_ids.clear();
        let container = self
            .selected
            .and_then(|index| self.menu.slot(host, index).flatten())
            .and_then(|stack| self.helper.module_container(host, &stack));
        let modules = container.as_ref().map(|c| c.modules()).unwrap_or_default();
        let mut names = Vec::with_capacity(modules.len());
        for module in &modules {
            self.module_ids.push(module.data_id().clone());
            let key = module.data().translation_key();
            names.push(host.translate(key).unwrap_or_else(|| key.to_owned()));
        }
        let index = self
            .module_ids
            .iter()
            .position(|id| Some(id) == selected_module.as_ref());
        self.list.set_selected(index.map_or(-1, |i| i as i32));
        let mut list = TextScrollList::with_persistence(30, 20, 120, 116, self.list.clone());
        list.set_text(Some(names));
        self.screen.add_element(Box::new(list));

        let mut panel = ModuleScreen::new(150, 20, MODULE_SCREEN_WIDTH, MODULE_SCREEN_HEIGHT);
        if let (Some(module), Some(slot)) = (index.map(|i| modules[i]), self.selected) {
            let data = module.data();
            let installed = module.installed_count() as i32;
            let configs: Vec<_> = data
                .default_configs(installed as usize)
                .into_iter()
                .flatten()
                .filter_map(|config| module.config(config.name()).map(|c| c.clone_box()))
                .collect();
            panel.set_headers(ModuleHeaders {
                exclusive: data.exclusive_flags() != 0,
                stackable: data.max_stack_size() > 1,
                installed_count: installed,
            });
            panel.set_rows(boolean_rows(
                &configs,
                data.is_no_disable(),
                panel.screen_width(),
                save_callback(
                    self.slots[slot],
                    data.id().clone(),
                    installed,
                    Arc::clone(&self.pending),
                ),
            ));
        }
        self.screen.add_element(Box::new(panel));
    }

    fn select(&mut self, host: &dyn ClientHost, index: usize) -> bool {
        if !self.valid[index] {
            return false;
        }
        self.selected = Some(index);
        self.list = ScrollPersistence::new();
        self.rebuild(host);
        true
    }
}

fn save_callback(
    slot: PlayerSlot,
    module_type: Identifier,
    installed: i32,
    pending: Arc<Mutex<Option<UpdateModuleSettings>>>,
) -> mekanism_gui::custom::module::ModuleSave {
    Arc::new(move |config| {
        if let Some(boolean) = config.as_any().downcast_ref::<ModuleBooleanConfig>() {
            *pending.lock().unwrap() = Some(UpdateModuleSettings {
                slot_id: slot.inventory_index as i32,
                target: ModuleConfigTarget {
                    module_type: module_type.clone(),
                    installed,
                    config_name: config.name().clone(),
                    value: vec![u8::from(boolean.get())],
                },
            });
        }
    })
}

impl ScreenWidget for Tweaker {
    fn bounds(&self) -> [f32; 4] {
        self.screen.frame().rect()
    }

    fn tick(&mut self, host: &mut dyn ClientHost) {
        if self.menu.state_id(host) != self.last_state {
            self.refresh(host);
        }
    }

    fn render(
        &mut self,
        _: &dyn ClientHost,
        draw: &mut dyn DrawContext,
        mouse: [f32; 2],
        _: bool,
        _: bool,
        partial: f32,
    ) {
        let frame = self.screen.frame();
        for (index, slot) in self.slots.iter().enumerate() {
            let [x, y] = slot.position;
            let position = [(frame.left + x) as f32, (frame.top + y) as f32, 16., 16.];
            if !self.valid[index] {
                draw.fill(position, 0xcc33_3333);
            } else if self.selected == Some(index) {
                draw.sprite_whole("mekanism:slot/overlay/select", position, None);
            }
        }
        self.screen
            .render(draw, mouse.map(|v| v.floor() as i32), partial);
    }

    fn mouse_clicked(
        &mut self,
        host: &mut dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        modifiers: u32,
        double: bool,
    ) -> bool {
        self.tick(host);
        let mouse = mouse.map(|v| v.floor() as i32);
        let [x, y] = self.screen.frame().to_panel(mouse);
        if let Some(i) = self.slots.iter().position(|s| {
            let [sx, sy] = s.position;
            (sx..sx + 16).contains(&x) && (sy..sy + 16).contains(&y)
        }) {
            if button != 0 || !self.select(host, i) {
                return false;
            }
            let _ =
                host.play_local_sound(&mod_api::SoundPlay::ui(mekanism_gui::button::BEEP_ON), 0);
            return true;
        }
        let before = self.list.selected();
        let handled = self
            .screen
            .mouse_clicked(host, mouse, button, modifiers, double);
        if self.list.selected() != before {
            self.rebuild(host);
        }
        if let Some(packet) = self.pending.lock().unwrap().take()
            && let Some(channel) = update_module_settings_channel()
            && let Err(error) = channel.send(host, &packet)
        {
            log::debug!("module tweaker settings send failed: {error:?}");
        }
        handled
    }

    fn mouse_scrolled(
        &mut self,
        host: &mut dyn ClientHost,
        mouse: [f32; 2],
        scroll: [f64; 2],
        modifiers: u32,
    ) -> bool {
        self.screen
            .mouse_scrolled(host, mouse.map(|v| v.floor() as i32), scroll, modifiers)
    }

    fn mouse_dragged(
        &mut self,
        host: &mut dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        delta: [f32; 2],
        modifiers: u32,
    ) -> bool {
        self.screen.mouse_dragged(
            host,
            mouse.map(|v| v.floor() as i32),
            button,
            delta.map(f64::from),
            modifiers,
        )
    }

    fn mouse_released(
        &mut self,
        host: &mut dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        modifiers: u32,
    ) -> bool {
        self.screen
            .mouse_released(host, mouse.map(|v| v.floor() as i32), button, modifiers)
    }

    fn key_pressed(&mut self, host: &mut dyn ClientHost, key: &str, _: bool, _: u32) -> bool {
        let step = match key {
            "key.keyboard.up" | "key.keyboard.left" => -1,
            "key.keyboard.down" | "key.keyboard.right" => 1,
            _ => return false,
        };
        self.tick(host);
        let Some(current) = self.selected else {
            return false;
        };
        let len = self.slots.len() as i32;
        (1..=len)
            .map(|offset| (current as i32 + step * offset).rem_euclid(len) as usize)
            .find(|i| self.valid[*i])
            .is_some_and(|i| self.select(host, i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_rows_send_their_inventory_index_with_the_edited_value() {
        // GuiModuleTweaker.java:73 and ModuleTweakerContainer.java:31–53.
        let slots = slots();
        let pending = Arc::default();
        let jetpack = Identifier::parse("mekanism:jetpack_unit").unwrap();
        let hud = Identifier::parse("mekanism:render_hud").unwrap();
        for (row, slot_id) in [(0, 39), (3, 36), (4, 0), (12, 8), (13, 40)] {
            let save = save_callback(slots[row], jetpack.clone(), 1, Arc::clone(&pending));
            save(Box::new(ModuleBooleanConfig::create(hud.clone(), false)));
            assert_eq!(
                pending.lock().unwrap().take(),
                Some(UpdateModuleSettings {
                    slot_id,
                    target: ModuleConfigTarget {
                        module_type: jetpack.clone(),
                        installed: 1,
                        config_name: hud.clone(),
                        value: vec![0]
                    },
                })
            );
        }
    }
}
