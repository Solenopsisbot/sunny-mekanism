// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

pub(crate) mod io;

use super::{LEVELS, SharedData, blocks, formed_data};
use crate::ReportError as _;
use mekanism_api::inventory::access::InventorySlotItemAccess;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::text::LangEntry;
use mekanism_api::{AutomationType, MekanismLang};
use mekanism_inventory::slot::BasicInventorySlot;
use mekanism_menus::container_type::ContainerTarget;
use mekanism_multiblock::tiles::CasingMenuValues;
use mekanism_multiblock::world::{MultiblockType, from_array};
use mekanism_multiblocks::MekanismMultiblocks;
use mekanism_multiblocks::blocks::MultiblockBlock;
use mekanism_multiblocks::boiler::BoilerMultiblockData;
use mekanism_multiblocks::matrix::MatrixMultiblockData;
use mekanism_network::to_server::button::ClickedTileButton;
use mod_api::{
    BlockEntityRef, Host, ItemResource, ItemStack, LevelRef, MenuRef, MenuReplace, MenuSlotPlace,
    ModMenuOpen, Overanswered, PlaceProvider, PlayerRef, ServerHost, TransactionContext,
    TransactionError,
};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Matrix,
    MatrixStats,
    Boiler,
    BoilerStats,
}

impl Tab {
    const ALL: [Self; 4] = [
        Self::Matrix,
        Self::MatrixStats,
        Self::Boiler,
        Self::BoilerStats,
    ];

    fn select(block: MultiblockBlock, button: ClickedTileButton) -> Option<Self> {
        use ClickedTileButton::*;
        use MultiblockBlock::*;
        Some(match (block, button) {
            (InductionCasing | InductionPort, TabMain) => Self::Matrix,
            (InductionCasing | InductionPort, TabStats) => Self::MatrixStats,
            (BoilerCasing | BoilerValve, TabMain) => Self::Boiler,
            (BoilerCasing | BoilerValve, TabStats) => Self::BoilerStats,
            _ => return None,
        })
    }

    fn id(self) -> &'static str {
        match self {
            Self::Matrix => "mekanism:induction_matrix",
            Self::MatrixStats => "mekanism:matrix_stats",
            Self::Boiler => "mekanism:thermoelectric_boiler",
            Self::BoilerStats => "mekanism:boiler_stats",
        }
    }

    fn kind(self) -> MultiblockType {
        match self {
            Self::Matrix | Self::MatrixStats => MekanismMultiblocks::MATRIX,
            Self::Boiler | Self::BoilerStats => MekanismMultiblocks::BOILER,
        }
    }

    fn title(self) -> MekanismLang {
        match self {
            Self::Matrix => MekanismLang::Matrix,
            Self::MatrixStats => MekanismLang::MatrixStats,
            Self::Boiler => MekanismLang::Boiler,
            Self::BoilerStats => MekanismLang::BoilerStats,
        }
    }

    fn values(self, host: &mut dyn ServerHost, shared: &SharedData) -> Option<CasingMenuValues> {
        let data = shared.lock().expect("multiblock lock");
        if !data.base().is_formed() {
            return None;
        }
        match self {
            Self::Matrix | Self::MatrixStats => Some(
                data.as_any()
                    .downcast_ref::<MatrixMultiblockData>()?
                    .menu_values(self == Self::MatrixStats),
            ),
            Self::Boiler | Self::BoilerStats => {
                let readout = data
                    .as_any()
                    .downcast_ref::<BoilerMultiblockData>()?
                    .menu_readout();
                drop(data);
                Some(readout.finish(host))
            }
        }
    }

    fn open_formed(
        self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        pos: [i32; 3],
        shared: &SharedData,
        replace: MenuReplace,
    ) -> bool {
        let Some(menu) = mekanism_registration::menu::menu_key(host, self.id()) else {
            return false;
        };
        let Some(values) = self.values(host, shared) else {
            return false;
        };
        let mut request = ModMenuOpen::new(menu, self.title().translate());
        request.pos = Some(pos);
        request.extra = ContainerTarget::Tile { pos }.to_bytes();
        request.replace = replace;
        request.data = values.data;
        matches!(player.open_mod_menu(host, request), Ok(Some(_)))
    }
}

/// Resolve the installed Part, its current block class and the structure it belongs to.
/// In particular, an interior cell and structural glass can share the matrix without being casings.
fn casing(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    tile: BlockEntityRef,
    button: ClickedTileButton,
) -> Option<(Tab, SharedData)> {
    if host.block_entity(level, pos)? != tile {
        return None;
    }
    let tab = Tab::select(blocks()?.block_of(level.block_state(host, pos)?)?, button)?;
    Some((tab, formed_data(host, level, from_array(pos), tab.kind())?))
}

pub(super) fn open(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    tile: BlockEntityRef,
    button: ClickedTileButton,
    replace: MenuReplace,
) -> bool {
    let Some((level, pos)) = player.level(host).zip(tile.position(host)) else {
        return false;
    };
    let Some((tab, shared)) = casing(host, level, pos, tile, button) else {
        return false;
    };
    tab.open_formed(host, player, pos, &shared, replace)
}

/// Both Java tab providers replace the screen in place. The main provider also calls
/// encodeExtraContainerData, which the two casing classes inherit empty.
pub fn open_casing_tab(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    tile: BlockEntityRef,
    button: ClickedTileButton,
) -> bool {
    open(host, player, tile, button, MenuReplace::InPlace)
}

const SLOT_PROVIDER: &str = "mekanism:matrix_slots";

struct Opening {
    level: LevelRef,
    pos: [i32; 3],
    tile: BlockEntityRef,
    tab: Tab,
    data: SharedData,
    menu: MenuRef,
    window: i32,
    player: PlayerRef,
    first_key: Option<u64>,
    last: Mutex<Option<CasingMenuValues>>,
}

impl Opening {
    fn current(&self) -> bool {
        LEVELS
            .lock()
            .expect("casing levels lock")
            .get(&self.level)
            .and_then(|level| level.formed(self.tile, from_array(self.pos), self.tab.kind()))
            .is_some_and(|data| Arc::ptr_eq(&data, &self.data))
    }

    fn slot(&self, index: usize) -> Option<Arc<BasicInventorySlot>> {
        if self.tab != Tab::Matrix || !self.current() {
            return None;
        }
        let data = self.data.lock().expect("multiblock lock");
        let matrix = data.as_any().downcast_ref::<MatrixMultiblockData>()?;
        match index {
            0 => Some(matrix.energy_input_slot.base().clone()),
            1 => Some(matrix.energy_output_slot.base().clone()),
            _ => None,
        }
    }

    fn update(&self, host: &mut dyn ServerHost) {
        if !self.current() {
            self.menu.close_container(host);
            return;
        }
        let Some(values) = self.tab.values(host, &self.data) else {
            return;
        };
        let previous = self.last.lock().expect("menu values lock").take();
        for (index, value) in values.data.iter().enumerate() {
            if previous.as_ref().and_then(|v| v.data.get(index)) != Some(value)
                && self.menu.set_data_slot(host, index, *value).is_err()
            {
                return;
            }
        }
        if !values.tank_types.is_empty()
            && let Some(token) = self.menu.opening(host)
        {
            let mut changes = Vec::new();
            for (index, id) in values.tank_types.iter().enumerate() {
                if previous.as_ref().and_then(|v| v.tank_types.get(index)) != Some(id) {
                    let mut writer = mod_api::wire::Writer::new();
                    writer.put(id);
                    changes.push((index as i32, writer.into_bytes()));
                }
            }
            if !changes.is_empty()
                && mekanism_network::to_client::container::send_container_values(
                    host,
                    self.player,
                    token,
                    &changes,
                ) == 0
            {
                return;
            }
        }
        *self.last.lock().expect("menu values lock") = Some(values);
    }
}

#[derive(Default)]
struct Openings {
    players: HashMap<u128, Arc<Opening>>,
    slots: HashMap<u64, (u128, usize)>,
    next_key: u64,
}

impl Openings {
    fn remove(&mut self, uuid: u128) {
        if let Some(first) = self.players.remove(&uuid).and_then(|s| s.first_key) {
            self.slots.remove(&first);
            self.slots.remove(&(first + 1));
        }
    }

    fn install(&mut self, uuid: u128, mut opening: Opening) -> Vec<MenuSlotPlace> {
        self.remove(uuid);
        let mut places = Vec::new();
        if opening.tab == Tab::Matrix {
            let first = self.next_key;
            self.next_key = first.checked_add(2).expect("matrix place key exhausted");
            opening.first_key = Some(first);
            for index in 0..2 {
                let key = first + index as u64;
                self.slots.insert(key, (uuid, index));
                places.push(MenuSlotPlace::Mod {
                    provider: mod_api::MenuPlaceProvider::new(SLOT_PROVIDER),
                    key,
                });
            }
        }
        self.players.insert(uuid, Arc::new(opening));
        places
    }
}

static OPENINGS: LazyLock<Mutex<Openings>> = LazyLock::new(Mutex::default);

/// Bind only after the engine publishes the opening, including an open queued in a transaction.
pub fn casing_menu_opened(
    host: &mut dyn ServerHost,
    event: &mod_api::PlayerContainerOpenEvent<'_>,
) {
    let Some(tab) = Tab::ALL.into_iter().find(|tab| tab.id() == event.menu_type) else {
        return;
    };
    let Some(menu) = event.menu else { return };
    let mut bind = || -> Option<()> {
        let window = menu.container_id(host)?;
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let pos = event.pos?;
        let tile = host.block_entity(level, pos)?;
        let button = match tab {
            Tab::Matrix | Tab::Boiler => ClickedTileButton::TabMain,
            Tab::MatrixStats | Tab::BoilerStats => ClickedTileButton::TabStats,
        };
        let (actual, data) = casing(host, level, pos, tile, button)?;
        if actual != tab {
            return None;
        }
        let places = OPENINGS.lock().expect("casing menus lock").install(
            event.player,
            Opening {
                level,
                pos,
                tile,
                data,
                tab,
                menu,
                window,
                player,
                first_key: None,
                last: Mutex::default(),
            },
        );
        if !places.is_empty() {
            menu.back_slots(host, places)
                .reported("bind casing menu slots")?;
        }
        Some(())
    };
    if bind().is_none() {
        menu.close_container(host);
    }
}

pub(super) fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    let openings: Vec<_> = OPENINGS
        .lock()
        .expect("casing menus lock")
        .players
        .values()
        .filter(|opening| opening.level == level)
        .cloned()
        .collect();
    for opening in openings {
        opening.update(host);
    }
}

pub(super) fn clear() {
    let mut openings = OPENINGS.lock().expect("casing menus lock");
    openings.players.clear();
    openings.slots.clear();
}

struct MatrixSlots;

impl MatrixSlots {
    fn access(key: u64) -> Option<InventorySlotItemAccess> {
        let (opening, index) = {
            let menus = OPENINGS.lock().expect("casing menus lock");
            let (uuid, index) = menus.slots.get(&key)?;
            (menus.players.get(uuid)?.clone(), *index)
        };
        Some(InventorySlotItemAccess::new(
            opening.slot(index)?,
            AutomationType::Manual,
        ))
    }
}

impl PlaceProvider for MatrixSlots {
    fn stack(&self, _: &mut dyn ServerHost, key: u64) -> Option<ItemStack> {
        Self::access(key)?.stack()
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        key: u64,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        Self::access(key)
            .ok_or(TransactionError::Unavailable)?
            .insert(host, tx, resource, amount)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        key: u64,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        Self::access(key)
            .ok_or(TransactionError::Unavailable)?
            .extract(host, tx, resource, amount)
    }
}

struct CasingMenuPart;

fn opening_for(uuid: u128) -> Option<Arc<Opening>> {
    OPENINGS
        .lock()
        .expect("casing menus lock")
        .players
        .get(&uuid)
        .cloned()
}

#[mod_api::sunrise_part]
impl mod_api::MenuPart for CasingMenuPart {
    fn menu_still_valid(
        &self,
        _: &dyn mod_api::LoopContext,
        event: &mut mod_api::MenuStillValidEvent<'_>,
    ) {
        event.valid &= opening_for(event.player).is_some_and(|opening| opening.current());
    }

    fn menu_slot_rules(&self, host: &dyn Host, event: &mut mod_api::MenuSlotRulesEvent<'_>) {
        if event.container != mod_api::MenuContainer::Main {
            return;
        }
        let Some(slot) = event
            .context
            .player
            .and_then(opening_for)
            .and_then(|opening| opening.slot(event.slot))
        else {
            return;
        };
        let resource = ItemResource::of(event.stack);
        event.may_place &= slot.is_valid_for_insertion(host, &resource, AutomationType::Manual);
        event.may_pickup &= slot.may_extract(&resource, AutomationType::Manual);
        event.max_stack = event.max_stack.min(slot.raw_capacity() as u32);
    }

    fn menu_removed(&self, _: &mut dyn ServerHost, event: &mut mod_api::MenuRemovedEvent<'_>) {
        let mut openings = OPENINGS.lock().expect("casing menus lock");
        if openings
            .players
            .get(&event.uuid)
            .is_some_and(|opening| opening.window == event.window)
        {
            openings.remove(event.uuid);
        }
    }
}

pub(super) fn register(registrar: &mut dyn mod_api::Registrar) {
    registrar.place_provider(SLOT_PROVIDER, Arc::new(MatrixSlots));
    for tab in Tab::ALL {
        registrar.menu_part(tab.id(), CasingMenuPart);
    }
}

#[cfg(test)]
mod tests;
