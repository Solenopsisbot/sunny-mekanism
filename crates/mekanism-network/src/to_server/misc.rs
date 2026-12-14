// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The remaining client-to-server payloads: the security desk's trust list, the gauge dropper, the
//! module tweaker, the portable teleporter, the radial menu, module and upgrade removal, recipe
//! transfer, module settings and the window a menu has open.

use crate::codec::DropperAction;
use crate::codec::GuiType;
use crate::codec::TankType;
use crate::utils;
use mekanism_api::automation_type::AutomationType;
use mekanism_api::chemical::ChemicalResource;
use mekanism_api::fluid::FluidResource;
use mekanism_api::gear::ModuleData;
use mekanism_api::radial::AnyRadialData;
use mekanism_api::resource::ResourceContainer;
use mekanism_content::filter::FilterManager;
use mekanism_menus::selected_window::{SelectedWindowData, SelectedWindows, WindowType};
use mekanism_security::frequency::FrequencyIdentity;
use mekanism_tile::component::upgrade::TileComponentUpgrade;
use mekanism_util::text::input_validator;
use mod_api::wire::{Reader, Wire, WireError, WireSchema, Writer};
use mod_api::{
    BlockEntityRef, BlockPos, Capability, EquipmentSlot, Hand, Host, HostTransaction,
    IPayloadContext, Identifier, PayloadId, PayloadRegistrar, PlayerRef, ResourceHandler,
    ServerHost, TransactionContext,
};
use std::sync::{Arc, Mutex, OnceLock};

/// A name to add to a security desk's trusted list (`PacketAddTrusted`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct AddTrusted {
    /// The security desk's position (`pos`).
    pub pos: BlockPos,
    /// The username to add (`name`, at most `MAX_PLAYER_NAME_LENGTH`).
    pub name: String,
}

/// The payload's channel (`PacketAddTrusted.TYPE`).
pub const ADD_TRUSTED_ID: &str = "mekanism:add_trusted";

/// What a gauge dropper does with a machine's tank (`PacketDropperUse`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct DropperUse {
    /// The action (`action`).
    pub action: DropperAction,
    /// Which kind of tank (`tankType`).
    pub tank_type: TankType,
    /// The tank's index in the machine's list (`tankId`).
    pub tank_id: i32,
}

/// The payload's channel (`PacketDropperUse.TYPE`).
pub const DROPPER_USE_ID: &str = "mekanism:use_dropper";

/// A request to open a menu the player has no block or item to open from (`PacketOpenGui`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct OpenGui {
    /// Which menu (`guiType`).
    pub gui_type: crate::codec::GuiType,
}

/// The payload's channel (`PacketOpenGui.TYPE`).
pub const OPEN_GUI_ID: &str = "mekanism:open_gui";

/// A portable teleporter's teleport request (`PacketPortableTeleporterTeleport`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct PortableTeleport {
    /// The hand holding the teleporter (`currentHand`).
    pub current_hand: mod_api::Hand,
    /// The frequency to teleport to: the teleporter type's identity codec alone, with no type id
    /// before it (`FrequencyTypes.TELEPORTER.getIdentitySerializer().streamCodec()`).
    pub identity: crate::to_server::frequency::NamedIdentity,
}

/// The payload's channel (`PacketPortableTeleporterTeleport.TYPE`).
pub const PORTABLE_TELEPORT_ID: &str = "mekanism:portable_teleport";

/// A choice from a radial menu (`PacketRadialModeChange`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct RadialModeChange {
    /// The slot holding the item (`slot`).
    pub slot: EquipmentSlot,
    /// The path of nested radial modes the player walked, outermost first (`path`).
    pub path: Vec<Identifier>,
    /// The chosen mode's network representation (`networkRepresentation`).
    pub network_representation: i32,
}

/// The payload's channel (`PacketRadialModeChange.TYPE`).
pub const RADIAL_MODE_ID: &str = "mekanism:radial_mode";

/// A module to remove from a MekaSuit piece (`PacketRemoveModule`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct RemoveModule {
    /// The modification station's position (`pos`).
    pub pos: BlockPos,
    /// The module type, by its registry id (`moduleType`, a `Holder<ModuleData<?>>`).
    pub module_type: Identifier,
    /// Whether to remove every installed copy (`removeAll`).
    pub remove_all: bool,
}

/// The payload's channel (`PacketRemoveModule.TYPE`).
pub const REMOVE_MODULE_ID: &str = "mekanism:remove_module";

/// An upgrade to remove from a machine (`PacketRemoveUpgrade`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct RemoveUpgrade {
    /// The machine's position (`pos`).
    pub pos: BlockPos,
    /// The upgrade type, by its registry id (`upgradeType`).
    pub upgrade_type: Identifier,
    /// Whether to remove every installed copy (`removeAll`).
    pub remove_all: bool,
}

/// The payload's channel (`PacketRemoveUpgrade.TYPE`).
pub const REMOVE_UPGRADE_ID: &str = "mekanism:remove_upgrade";

/// The items a recipe transfer moves out of the player's inventory (`PacketTransferMekanismRecipe`).
///
/// The codec is `map(VAR_INT -> ResourceStack<ItemResource>)`, where each value is the item's
/// registry id and a `VAR_INT` amount, so the map is the list of `(slot, item, amount)` triples
/// the client expects to lose.
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct TransferRecipe {
    /// The transfer: slot index, item id and amount (`resultState`).
    pub result_state: Vec<(i32, Identifier, i32)>,
    /// The transfer's id, so the reply names it (`transferId`).
    pub transfer_id: i32,
}

/// The payload's channel (`PacketTransferMekanismRecipe.TYPE`).
pub const TRANSFER_RECIPE_ID: &str = "mekanism:transfer_recipe";

/// A module config value to store (`PacketUpdateModuleSettings`).
///
/// `ModuleConfigTarget.STREAM_CODEC` sends the module's registry id, the installed count, the
/// config's name and then the config's own value, which the module type decodes by that name. The
/// value travels as the config's own bytes for exactly that reason: the type and the installed
/// count decide how to read them.
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct UpdateModuleSettings {
    /// The slot of the item holding the modules (`slotId`).
    pub slot_id: i32,
    /// The module, the installed count and the config to change (`target`).
    pub target: ModuleConfigTarget,
}

/// The payload's channel (`PacketUpdateModuleSettings.TYPE`).
pub const UPDATE_MODULE_ID: &str = "mekanism:update_module";

/// Which module config a settings payload changes (`ModuleConfigTarget`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct ModuleConfigTarget {
    /// The module type, by its registry id (`Holder<ModuleData<?>>`).
    pub module_type: Identifier,
    /// How many of the module are installed, which picks the config list (`installed`).
    pub installed: i32,
    /// The config's name (`config.name()`).
    pub config_name: Identifier,
    /// The value, encoded by the named config's own codec (`config.namedStreamCodec(name)`).
    pub value: Vec<u8>,
}

/// Which window a menu has open (`PacketWindowSelect`).
///
/// The codec dispatches on the window's `extraData` byte: `-1` is no window at all, and otherwise
/// only the window type follows, because the byte that chose it *is* the extra data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSelect {
    /// The selected window, `None` for no window (`selectedWindow`).
    pub selected_window: Option<SelectedWindowData>,
}

/// The payload's channel (`PacketWindowSelect.TYPE`).
pub const WINDOW_SELECT_ID: &str = "mekanism:window_select";

impl WindowSelect {
    /// No window selected (`PacketWindowSelect.NO_WINDOW`).
    pub const NONE: Self = Self {
        selected_window: None,
    };
}

impl Wire for WindowSelect {
    const MIN: usize = <i8 as Wire>::MIN;

    fn describe(schema: &mut WireSchema) -> u64 {
        WireSchema::mix(
            <i8 as Wire>::describe(schema),
            <u32 as Wire>::describe(schema),
        )
    }

    fn put(&self, out: &mut Writer) {
        match self.selected_window {
            None => out.put(&-1i8),
            Some(window) => {
                out.put(&window.extra_data);
                out.put(&window_type_tag(window.window_type));
            }
        }
    }

    fn take(input: &mut Reader<'_>) -> Result<Self, WireError> {
        let extra_data = input.take::<i8>()?;
        if extra_data == -1 {
            return Ok(Self::NONE);
        }
        let window_type = window_type_from_tag(input.take::<u32>()?);
        let window = if window_type == WindowType::Unspecified {
            mekanism_menus::selected_window::UNSPECIFIED
        } else {
            SelectedWindowData::new(window_type, extra_data)
        };
        Ok(Self {
            selected_window: Some(window),
        })
    }
}

/// A window type's id, which is its ordinal (`WindowType.STREAM_CODEC`).
const fn window_type_tag(window_type: WindowType) -> u32 {
    match window_type {
        WindowType::Color => 0,
        WindowType::Confirmation => 1,
        WindowType::Crafting => 2,
        WindowType::MekaSuitHelmet => 3,
        WindowType::RecipeBook => 4,
        WindowType::Rename => 5,
        WindowType::SkinSelect => 6,
        WindowType::SideConfig => 7,
        WindowType::TransporterConfig => 8,
        WindowType::Upgrade => 9,
        WindowType::Unspecified => 10,
    }
}

/// The window type for a tag, wrapping out-of-range ids like `ByIdMap.WRAP`.
fn window_type_from_tag(tag: u32) -> WindowType {
    WindowType::VALUES[(tag % WindowType::VALUES.len() as u32) as usize]
}

payload_token!(
    ADD_TRUSTED_CHANNEL,
    add_trusted_channel,
    AddTrusted,
    ToServer
);
payload_token!(
    DROPPER_USE_CHANNEL,
    dropper_use_channel,
    DropperUse,
    ToServer
);
payload_token!(OPEN_GUI_CHANNEL, open_gui_channel, OpenGui, ToServer);
payload_token!(
    PORTABLE_TELEPORT_CHANNEL,
    portable_teleport_channel,
    PortableTeleport,
    ToServer
);
payload_token!(
    RADIAL_MODE_CHANNEL,
    radial_mode_change_channel,
    RadialModeChange,
    ToServer
);
payload_token!(
    REMOVE_MODULE_CHANNEL,
    remove_module_channel,
    RemoveModule,
    ToServer
);
payload_token!(
    REMOVE_UPGRADE_CHANNEL,
    remove_upgrade_channel,
    RemoveUpgrade,
    ToServer
);
payload_token!(
    TRANSFER_RECIPE_CHANNEL,
    transfer_recipe_channel,
    TransferRecipe,
    ToServer
);
payload_token!(
    UPDATE_MODULE_CHANNEL,
    update_module_settings_channel,
    UpdateModuleSettings,
    ToServer
);
payload_token!(
    WINDOW_SELECT_CHANNEL,
    window_select_channel,
    WindowSelect,
    ToServer
);

/// Registers the ten remaining client-to-server payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_server_typed::<AddTrusted>(
        PayloadId(ADD_TRUSTED_ID.to_owned()),
        |value, context| handle_add_trusted(context, value),
    );
    install_once!(ADD_TRUSTED_CHANNEL, channel);
    let channel = view.play_to_server_typed::<DropperUse>(
        PayloadId(DROPPER_USE_ID.to_owned()),
        |value, context| handle_dropper_use(context, value),
    );
    install_once!(DROPPER_USE_CHANNEL, channel);
    let channel = view
        .play_to_server_typed::<OpenGui>(PayloadId(OPEN_GUI_ID.to_owned()), |value, context| {
            handle_open_gui(context, value)
        });
    install_once!(OPEN_GUI_CHANNEL, channel);
    let channel = view.play_to_server_typed::<PortableTeleport>(
        PayloadId(PORTABLE_TELEPORT_ID.to_owned()),
        |value, context| handle_portable_teleport(context, value),
    );
    install_once!(PORTABLE_TELEPORT_CHANNEL, channel);
    let channel = view.play_to_server_typed::<RadialModeChange>(
        PayloadId(RADIAL_MODE_ID.to_owned()),
        |value, context| handle_radial_mode(context, value),
    );
    install_once!(RADIAL_MODE_CHANNEL, channel);
    let channel = view.play_to_server_typed::<RemoveModule>(
        PayloadId(REMOVE_MODULE_ID.to_owned()),
        |value, context| handle_remove_module(context, value),
    );
    install_once!(REMOVE_MODULE_CHANNEL, channel);
    let channel = view.play_to_server_typed::<RemoveUpgrade>(
        PayloadId(REMOVE_UPGRADE_ID.to_owned()),
        |value, context| handle_remove_upgrade(context, value),
    );
    install_once!(REMOVE_UPGRADE_CHANNEL, channel);
    let channel = view.play_to_server_typed::<TransferRecipe>(
        PayloadId(TRANSFER_RECIPE_ID.to_owned()),
        |value, context| handle_transfer_recipe(context, value),
    );
    install_once!(TRANSFER_RECIPE_CHANNEL, channel);
    let channel = view.play_to_server_typed::<UpdateModuleSettings>(
        PayloadId(UPDATE_MODULE_ID.to_owned()),
        |value, context| handle_update_module(context, value),
    );
    install_once!(UPDATE_MODULE_CHANNEL, channel);
    let channel = view.play_to_server_typed::<WindowSelect>(
        PayloadId(WINDOW_SELECT_ID.to_owned()),
        |value, context| handle_window_select(context, value),
    );
    install_once!(WINDOW_SELECT_CHANNEL, channel);
}

/// What a server-bound payload needs from the package that owns the tile, the menu or the item it
/// acts on.
///
/// `mekanism-network` sits below every machine, menu, gear and screen package, so it cannot name
/// them (and several of them depend on it, which a dependency back would close into a cycle). Each
/// of those packages installs one implementation here at startup
/// (`mekanism::registration`), beside the payload registration, and a handler that cannot find an
/// owner keeps its `utils::later` note.
///
/// Every argument a method takes is already checked against Java's own gate in the handler: the
/// name through [`valid_username`], the tank index, the tile through `accessible_block_entity`.
pub trait ServerActions: Send + Sync {
    /// `TileEntitySecurityDesk#addTrusted`: add the name to the desk's frequency's trusted list,
    /// broadcast it and mark the desk dirty.
    fn add_trusted(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        desk: BlockEntityRef,
        name: &str,
    );

    /// The open machine's tanks and the gauge dropper in the player's cursor
    /// (`ContainerType.FLUID`/`CHEMICAL`'s `getContainers(tile)` and `capability.getCapability`).
    ///
    /// The host is mutable because the dropper's side is the item capability the cursor's stack
    /// answers (`PacketDropperUse.java:120`'s `AutomatedResourceHandler.manual`), and asking for
    /// one reads and may write the stack (`crate::to_server::misc`'s `DropperTanks`).
    fn dropper_tanks(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        kind: TankType,
    ) -> Option<DropperTanks>;

    /// `ResourceContainerType#dumpContents(level, pos, tank, null)` for a
    /// [`DropperAction::DumpTank`], which is a world action: a creative-tier block refuses it,
    /// as `PacketDropperUse` does.
    fn dump_tank(&self, host: &mut dyn ServerHost, player: PlayerRef, kind: TankType, index: i32);

    /// `MekanismCriteriaTriggers.USE_GAUGE_DROPPER` after a committed `FILL_DROPPER` or
    /// `DRAIN_DROPPER` transfer moved at least one unit (`PacketDropperUse.java:156`).
    fn on_dropper_transfer(
        &self,
        _host: &mut dyn ServerHost,
        _player: PlayerRef,
        _action: DropperAction,
    ) {
    }

    /// `player.openMenu(guiType.containerSupplier.get())` after `shouldOpenForPlayer`.
    fn open_gui(&self, host: &mut dyn ServerHost, player: PlayerRef, gui_type: GuiType);

    /// `PacketPortableTeleporterTeleport#handle`: charge the held portable teleporter and move the
    /// sender to the closest teleporter on the frequency `identity` names.
    ///
    /// Java gates on the hand holding exactly one `MekanismItems.PORTABLE_TELEPORTER` the player may
    /// access; the item, its energy handler, the frequency lookup and the teleport itself are the
    /// teleporter package's (`mekanism-teleport`), which sits above this crate and installs this
    /// method (`docs/gaps/port-w12.md`).
    fn portable_teleport(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        hand: Hand,
        identity: &FrequencyIdentity,
    );

    /// The radial data of the item in `slot` (`IGenericRadialModeItem#getRadialData`), through the
    /// item's security check (`IItemSecurityUtils.canAccess`).
    fn radial_data(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        slot: EquipmentSlot,
    ) -> Option<Arc<dyn AnyRadialData>>;

    /// `item.setMode(itemAccess, player, radialData, newMode, transaction)`: the mode the walked
    /// path ended at, set by the item's own code, committed by the owner.
    fn set_radial_mode(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        slot: EquipmentSlot,
        path: &[Identifier],
        representation: i32,
    );

    /// `TileEntityModificationStation#removeModule`.
    fn remove_module(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        tile: BlockEntityRef,
        module: &Identifier,
        all: bool,
    );

    /// The machine at `tile` as its upgrade window (`IUpgradeTile#getComponent`), when it
    /// supports upgrades (`supportsUpgrades`).
    fn upgrades(&self, host: &dyn Host, tile: BlockEntityRef) -> Option<TileComponentUpgrade>;

    /// `PlaceMekanismRecipe.tryTransfer` over the open menu's `RecipeContainers`, answering what
    /// the reply carries. `false` includes a menu with no recipe containers, which Java logs.
    fn transfer_recipe(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        state: &[(i32, Identifier, i32)],
    ) -> bool;

    /// `PlaceMekanismRecipe.tryTransfer` targeting a specific factory process lane
    /// (`MekanismContainer.getRecipeContainers(cacheIndex)`, `MekanismContainer.java:443`).
    fn transfer_recipe_for_process(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        process: usize,
        state: &[(i32, Identifier, i32)],
    ) -> bool {
        process == 0 && self.transfer_recipe(host, player, state)
    }

    /// `ModuleContainer.replaceModuleConfig`: an `Err` is Java's `context.disconnect`, for a value
    /// the config refused.
    fn update_module(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        slot: i32,
        target: &ModuleConfigTarget,
    ) -> Result<(), String>;

    /// The selected windows of the menu `player` has open (`MekanismContainer`'s server map).
    fn windows(&self, host: &dyn Host, player: PlayerRef) -> Option<MenuWindows>;

    /// `player.openMenu(buttonClicked.getProvider(tile))`, false for a button the tile has no
    /// provider for (`TAB_MAIN` on anything but a casing).
    fn tile_button(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        tile: BlockEntityRef,
        button: crate::to_server::button::ClickedTileButton,
    ) -> Result<bool, super::button::ButtonOpenError>;

    /// `player.openMenu(buttonClicked.getProvider(itemType, hand))` for the held item.
    fn item_button(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        hand: Hand,
        button: crate::to_server::button::ClickedItemButton,
    ) -> Result<bool, super::button::ButtonOpenError>;

    /// The filter manager of the tile at `tile` (`PacketUtils.filterManager`, which asks C3's
    /// `ITileFilterHolder`).
    fn filters(&self, host: &dyn Host, tile: BlockEntityRef) -> Option<Arc<Mutex<FilterManager>>>;
}

/// The tanks a [`DropperUse`] works between: the machine's, in menu order, and the dropper's own.
pub enum DropperTanks {
    /// `ContainerType.FLUID` backed by live `ResourceContainer`s (machines, formed multiblocks,
    /// or direct standalone tanks).
    Fluid {
        /// The machine's fluid tanks (`getFluidTanks`), in the order `tankId` counts them.
        tile: Vec<Arc<dyn ResourceContainer<FluidResource>>>,
        /// The dropper's fluid handler (`ItemGaugeDropper.MERGED_TANK_CREATOR`'s fluid half),
        /// which is an item capability and so a `ResourceHandler` (`PacketDropperUse.java:120`).
        dropper: Capability<dyn ResourceHandler<FluidResource>>,
    },
    /// `ContainerType.CHEMICAL` backed by live `ResourceContainer`s.
    Chemical {
        /// The machine's chemical tanks (`getChemicalTanks`).
        tile: Vec<Arc<dyn ResourceContainer<ChemicalResource>>>,
        /// The dropper's chemical handler.
        dropper: Capability<dyn ResourceHandler<ChemicalResource>>,
    },
    /// `ContainerType.FLUID` backed by a live block capability `ResourceHandler` (e.g. a
    /// standalone `FluidTank` reached through `Capabilities.FLUID`).
    FluidHandler {
        /// The tile's live fluid capability handler.
        tile: Capability<dyn ResourceHandler<FluidResource>>,
        /// The dropper's fluid handler.
        dropper: Capability<dyn ResourceHandler<FluidResource>>,
    },
    /// `ContainerType.CHEMICAL` backed by a live block capability `ResourceHandler` (e.g. a
    /// standalone `ChemicalTank` reached through `Capabilities.CHEMICAL`).
    ChemicalHandler {
        /// The tile's live chemical capability handler.
        tile: Capability<dyn ResourceHandler<ChemicalResource>>,
        /// The dropper's chemical handler.
        dropper: Capability<dyn ResourceHandler<ChemicalResource>>,
    },
}

/// A menu's selected windows and the windows it declares.
///
/// Java's `MekanismContainer` has no list of the windows it can show; a window exists when one of
/// its slots does (`MekanismContainer#getWindow`'s callers all build one from a window they know).
/// The port's B9 model knows which windows its slots sit in, so a menu hands them over and
/// [`select_window`] refuses anything else.
pub struct MenuWindows {
    /// The menu's server-side window map (`MekanismContainer`'s `selectedWindows`).
    pub windows: Arc<Mutex<SelectedWindows>>,
    /// The window types the menu's slots live in.
    pub declared: Vec<WindowType>,
}

impl MenuWindows {
    /// The windows of `windows`, for a menu whose slots sit in `declared`.
    pub fn new(windows: Arc<Mutex<SelectedWindows>>, declared: Vec<WindowType>) -> Self {
        Self { windows, declared }
    }
}

/// The owner of every tile, menu and item action, once its package installed it.
pub fn actions() -> Option<&'static dyn ServerActions> {
    *actions_slot()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

/// Installs `actions` as the owner of every tile, menu and item action.
///
/// Returns `false` when another package already installed one; the first install wins, as the
/// registry does in Java.
pub fn install_actions(actions: &'static dyn ServerActions) -> bool {
    let mut slot = actions_slot()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if slot.is_some() {
        return false;
    }
    *slot = Some(actions);
    true
}

fn actions_slot() -> &'static Mutex<Option<&'static dyn ServerActions>> {
    static SLOT: OnceLock<Mutex<Option<&'static dyn ServerActions>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// Whether a payload's name may be acted on (`PacketAddTrusted`'s `!name.isEmpty() &&
/// InputValidator.test(name, InputValidator.USERNAME)`), with [`utils::LAST_USERNAME_LENGTH`] as
/// the ceiling.
///
/// `PacketUtils.LAST_USERNAME_LENGTH` is `Math.max(SharedConstants.MAX_PLAYER_NAME_LENGTH, 38)`:
/// 38 is a name that could not be resolved and travelled as two characters plus a hyphenated UUID,
/// which is the longest name a payload may carry (`mekanism-src/.../PacketUtils.java:52`).
pub fn valid_username(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= utils::LAST_USERNAME_LENGTH
        && input_validator::test(name, input_validator::username)
}

/// `MekanismContainer#setSelectedWindow(UUID, SelectedWindowData)`: remembers the window the sender
/// has open, and refuses one the menu does not declare.
///
/// Clearing (`None`) is always taken, as Java's `clearSelectedWindow` is. A window the menu has no
/// slot in is not the menu's to remember: Java's `MekanismContainer` would store it and every slot
/// lookup would then answer "does not exist", so the port refuses it here instead and leaves the
/// player's previous window in place.
pub fn select_window(
    menu: &mut MenuWindows,
    player: u128,
    window: Option<SelectedWindowData>,
) -> bool {
    if let Some(selected) = window
        && !menu.declared.contains(&selected.window_type)
    {
        return false;
    }
    let mut windows = menu
        .windows
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    windows.set_of(player, window);
    true
}

/// PacketDropperUse.java:144-155 simulates extraction, then commits only an equal move.
fn transfer_between<R>(
    host: &mut dyn ServerHost,
    resource: &R,
    needed: i32,
    extract: impl Fn(&mut dyn ServerHost, &TransactionContext, &R, i32) -> Result<i32, String>,
    insert: impl Fn(&mut dyn ServerHost, &TransactionContext, &R, i32) -> Result<i32, String>,
) -> Result<i32, String> {
    if needed <= 0 {
        return Ok(0);
    }
    // Returning the simulated result through the abort restores the source in both cases.
    let simulation =
        host.transaction(|host, tx| -> Result<(), _> { Err(extract(host, tx, resource, needed)) });
    let drain = match simulation {
        Err(mod_api::TransactionError::Aborted(result)) => result?,
        other => return Err(format!("simulate gauge dropper extraction: {other:?}")),
    };
    if drain <= 0 {
        return Ok(0);
    }
    #[derive(Debug)]
    enum MoveAbort {
        Refused,
        Failed(String),
    }
    let move_result = host.transaction(|host, tx| {
        let inserted = insert(host, tx, resource, drain).map_err(MoveAbort::Failed)?;
        if inserted <= 0
            || extract(host, tx, resource, inserted).map_err(MoveAbort::Failed)? != inserted
        {
            return Err(MoveAbort::Refused);
        }
        Ok(inserted)
    });
    match move_result {
        Ok(amount) => Ok(amount),
        Err(mod_api::TransactionError::Aborted(MoveAbort::Refused)) => Ok(0),
        Err(mod_api::TransactionError::Aborted(MoveAbort::Failed(error))) => Err(error),
        Err(error) => Err(format!("commit gauge dropper transfer: {error:?}")),
    }
}

/// One `PacketDropperUse` against one tank (`handleResourceTank`).
///
/// The machine's side is a container and the dropper's side a handler, because the item capability
/// is a `ResourceHandler` (`PacketDropperUse.java:120-130`); both moves go through
/// [`transfer_between`] with [`AutomationType::Manual`], which is what Java's
/// `AutomatedResourceHandler.manual` makes of the handler and what the machine's tank reads too.
fn handle_tank<R>(
    host: &mut dyn ServerHost,
    tank: &dyn ResourceContainer<R>,
    dropper: &dyn ResourceHandler<R>,
    action: DropperAction,
) -> Result<i32, String>
where
    R: Clone + PartialEq + Send + Sync + 'static,
{
    match action {
        // A dump is the world's action, not a transfer; the caller does it through the owner.
        DropperAction::DumpTank => Ok(0),
        DropperAction::FillDropper => {
            // `FILL_DROPPER`: insert the tank's own resource into the dropper.
            let Some(resource) = tank.resource() else {
                return Ok(0);
            };
            let amount = tank.amount_as_int();
            transfer_between(
                host,
                &resource,
                amount,
                |host, tx, resource, amount| {
                    tank.extract(resource, amount, host, tx, AutomationType::Manual)
                        .map_err(|error| format!("machine tank: {error}"))
                },
                |host, tx, resource, amount| {
                    dropper
                        .insert(
                            host,
                            tx,
                            resource,
                            u32::try_from(amount).map_err(|e| e.to_string())?,
                        )
                        .map_err(|error| format!("dropper handler: {error:?}"))
                        .and_then(|n| i32::try_from(n).map_err(|e| e.to_string()))
                },
            )
        }
        DropperAction::DrainDropper => {
            // `DRAIN_DROPPER`: the tank's resource, or one from the dropper it accepts
            // (`ResourceUtils.getTypeToExtract`), and how much room the tank has for it.
            let Some(resource) = tank.resource().or_else(|| {
                (0..dropper.size(host)).find_map(|index| {
                    let candidate = dropper.resource(host, index)?;
                    tank.is_valid_for_insertion(&*host, &candidate, AutomationType::Manual)
                        .then_some(candidate)
                })
            }) else {
                return Ok(0);
            };
            let needed = tank.needed_as_int(host, Some(&resource));
            transfer_between(
                host,
                &resource,
                needed,
                |host, tx, resource, amount| {
                    dropper
                        .extract(
                            host,
                            tx,
                            resource,
                            u32::try_from(amount).map_err(|e| e.to_string())?,
                        )
                        .map_err(|error| format!("dropper handler: {error:?}"))
                        .and_then(|n| i32::try_from(n).map_err(|e| e.to_string()))
                },
                |host, tx, resource, amount| {
                    tank.insert(resource, amount, host, tx, AutomationType::Manual)
                        .map_err(|error| format!("machine tank: {error}"))
                },
            )
        }
    }
}

/// One `PacketDropperUse` against one tank reached through a live `ResourceHandler` capability
/// (e.g. standalone `FluidTank` / `ChemicalTank` via `Capabilities.FLUID` / `CHEMICAL`).
fn handle_handler_tank<R>(
    host: &mut dyn ServerHost,
    tank: &dyn ResourceHandler<R>,
    index: usize,
    dropper: &dyn ResourceHandler<R>,
    action: DropperAction,
) -> Result<i32, String>
where
    R: Clone + PartialEq + Send + Sync + 'static,
{
    if index >= tank.size(host) {
        return Ok(0);
    }
    match action {
        DropperAction::DumpTank => Ok(0),
        DropperAction::FillDropper => {
            let Some(resource) = tank.resource(host, index) else {
                return Ok(0);
            };
            let amount = tank.amount_int(host, index).max(0);
            transfer_between(
                host,
                &resource,
                amount,
                |host, tx, resource, amount| {
                    tank.extract_at(
                        host,
                        tx,
                        index,
                        resource,
                        u32::try_from(amount).map_err(|e| e.to_string())?,
                    )
                    .map_err(|error| format!("tile tank handler: {error:?}"))
                    .and_then(|n| i32::try_from(n).map_err(|e| e.to_string()))
                },
                |host, tx, resource, amount| {
                    dropper
                        .insert(
                            host,
                            tx,
                            resource,
                            u32::try_from(amount).map_err(|e| e.to_string())?,
                        )
                        .map_err(|error| format!("dropper handler: {error:?}"))
                        .and_then(|n| i32::try_from(n).map_err(|e| e.to_string()))
                },
            )
        }
        DropperAction::DrainDropper => {
            let Some(resource) = tank.resource(host, index).or_else(|| {
                (0..dropper.size(host)).find_map(|dropper_index| {
                    let candidate = dropper.resource(host, dropper_index)?;
                    tank.is_valid(host, index, &candidate).then_some(candidate)
                })
            }) else {
                return Ok(0);
            };
            let capacity = tank.capacity(host, index, Some(&resource));
            let stored = tank.amount(host, index);
            let needed = capacity
                .saturating_sub(stored)
                .clamp(0, i64::from(i32::MAX)) as i32;
            transfer_between(
                host,
                &resource,
                needed,
                |host, tx, resource, amount| {
                    dropper
                        .extract(
                            host,
                            tx,
                            resource,
                            u32::try_from(amount).map_err(|e| e.to_string())?,
                        )
                        .map_err(|error| format!("dropper handler: {error:?}"))
                        .and_then(|n| i32::try_from(n).map_err(|e| e.to_string()))
                },
                |host, tx, resource, amount| {
                    tank.insert_at(
                        host,
                        tx,
                        index,
                        resource,
                        u32::try_from(amount).map_err(|e| e.to_string())?,
                    )
                    .map_err(|error| format!("tile tank handler: {error:?}"))
                    .and_then(|n| i32::try_from(n).map_err(|e| e.to_string()))
                },
            )
        }
    }
}

/// `PacketAddTrusted#handle`: add a validated username to a security desk.
///
/// Java's gate is `!name.isEmpty() && InputValidator.test(name, InputValidator.USERNAME)` and the
/// access check, both before the desk is touched, so an invalid name never reaches it.
fn handle_add_trusted(context: &mut dyn IPayloadContext, value: AddTrusted) -> Result<(), String> {
    handle_add_trusted_with(context, value, actions())
}

/// Same as [`handle_add_trusted`], parameterized by an explicit [`ServerActions`] delegate.
pub fn handle_add_trusted_with(
    context: &mut dyn IPayloadContext,
    value: AddTrusted,
    actions: Option<&dyn ServerActions>,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("add_trusted outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("add_trusted: {error:?}"))?;
    if !valid_username(&value.name) {
        return Ok(());
    }
    let Some(desk) = utils::accessible_block_entity(host, player, value.pos) else {
        return Ok(());
    };
    match actions {
        Some(actions) => actions.add_trusted(host, player, desk, &value.name),
        None => utils::later("add_trusted", "the security desk's tile (E17)"),
    }
    Ok(())
}

/// `PacketDropperUse#handle`: move resources between a gauge dropper and one of the open machine's
/// tanks, or dump the tank.
///
/// Java gates on `tankId >= 0`, the open menu being a `MekanismTileContainer` and the cursor holding
/// a gauge dropper; the tanks, the dropper's handler and a multiblock's structure are the owning
/// package's, so they come from [`ServerActions`]. A dump from a non-creative player is refused for
/// a creative-tier block, which the owner decides as it reads the block's tier.
fn handle_dropper_use(context: &mut dyn IPayloadContext, value: DropperUse) -> Result<(), String> {
    handle_dropper_use_with(context, value, actions())
}

/// Same as [`handle_dropper_use`], parameterized by an explicit [`ServerActions`] delegate.
pub fn handle_dropper_use_with(
    context: &mut dyn IPayloadContext,
    value: DropperUse,
    actions: Option<&dyn ServerActions>,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("use_dropper outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("use_dropper: {error:?}"))?;
    if value.tank_id < 0 {
        return Ok(());
    }
    let Some(actions) = actions else {
        utils::later(
            "use_dropper",
            "the machine's tanks (B2, B8) and the dropper item",
        );
        return Ok(());
    };
    if value.action == DropperAction::DumpTank {
        actions.dump_tank(host, player, value.tank_type, value.tank_id);
        return Ok(());
    }
    let Some(tanks) = actions.dropper_tanks(host, player, value.tank_type) else {
        return Ok(());
    };
    let index = value.tank_id as usize;
    let moved = match tanks {
        DropperTanks::Fluid { tile, dropper } => tile.get(index).map_or(Ok(0), |tank| {
            handle_tank(host, tank.as_ref(), &*dropper, value.action)
        }),
        DropperTanks::Chemical { tile, dropper } => tile.get(index).map_or(Ok(0), |tank| {
            handle_tank(host, tank.as_ref(), &*dropper, value.action)
        }),
        DropperTanks::FluidHandler { tile, dropper } => {
            handle_handler_tank(host, &*tile, index, &*dropper, value.action)
        }
        DropperTanks::ChemicalHandler { tile, dropper } => {
            handle_handler_tank(host, &*tile, index, &*dropper, value.action)
        }
    }?;
    if moved > 0 {
        actions.on_dropper_transfer(host, player, value.action);
    }
    log::debug!(
        "mekanism: use_dropper moved {moved} of tank {}",
        value.tank_id
    );
    Ok(())
}

/// `PacketOpenGui#handle`: open the one menu that has no block or item behind it.
///
/// Java asks `guiType.shouldOpenForPlayer` first: the module tweaker opens only for a player whose
/// inventory holds a tweakable MekaSuit piece (`ModuleTweakerContainer.hasTweakableItem`), which is
/// the menu's own rule and so the owner's.
fn handle_open_gui(context: &mut dyn IPayloadContext, value: OpenGui) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("open_gui outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("open_gui: {error:?}"))?;
    match actions() {
        Some(actions) => actions.open_gui(host, player, value.gui_type),
        None => utils::later("open_gui", "the module tweaker's menu (B9, A9)"),
    }
    Ok(())
}

/// `PacketPortableTeleporterTeleport#handle`: charge the item, then teleport the player to the
/// frequency's closest teleporter.
///
/// Java's gate (the hand holds exactly one portable teleporter the player may access) and the whole
/// teleport are `mekanism-teleport`'s, which installs this action: the item is
/// `MekanismItems.PORTABLE_TELEPORTER`, a crate this package does not depend on, and
/// `MekanismTeleportEvent.PortableTeleporter` (A-events) is fired inside it before the move.
fn handle_portable_teleport(
    context: &mut dyn IPayloadContext,
    value: PortableTeleport,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("portable_teleport outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("portable_teleport: {error:?}"))?;
    match actions() {
        Some(actions) => {
            actions.portable_teleport(host, player, value.current_hand, &value.identity.0)
        }
        None => utils::later("portable_teleport", "the teleporter package (E18)"),
    }
    Ok(())
}

/// `PacketRadialModeChange#handle`: walk the reported path through the item's radial data and set
/// the chosen mode.
///
/// Java asks the item's security first (`IItemSecurityUtils.canAccess`), then walks
/// `RadialData#fromIdentifier` down the path, warning and returning on an identifier that names no
/// nested data, and finally sets `fromNetworkRepresentation`. The walk is [`mekanism_helpers::radial::walk_radial_path`];
/// the item's data and its mode write are the item package's.
fn handle_radial_mode(
    context: &mut dyn IPayloadContext,
    value: RadialModeChange,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("radial_mode outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("radial_mode: {error:?}"))?;
    let actions =
        actions().ok_or_else(|| String::from("radial_mode: server actions unavailable"))?;
    let Some(root) = actions.radial_data(host, player, value.slot) else {
        return Ok(());
    };
    if mekanism_helpers::radial::walk_radial_path(root.as_ref(), &value.path).is_none() {
        // Java: `Mekanism.logger.warn("Could not find path ({}) in current radial data.", path)`.
        log::warn!(
            "mekanism: could not find radial path {:?} in the item's radial data",
            value.path
        );
        return Ok(());
    }
    actions.set_radial_mode(
        host,
        player,
        value.slot,
        &value.path,
        value.network_representation,
    );
    Ok(())
}

/// `PacketRemoveModule#handle`: remove a module from the MekaSuit piece in the modification
/// station.
///
/// Java asks `PacketUtils.blockEntity` (no access check: the station's own menu gates it) and then
/// the station's `removeModule`.
fn handle_remove_module(
    context: &mut dyn IPayloadContext,
    value: RemoveModule,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("remove_module outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("remove_module: {error:?}"))?;
    let Some(tile) = utils::block_entity(host, player, value.pos) else {
        return Ok(());
    };
    match actions() {
        Some(actions) => {
            actions.remove_module(host, player, tile, &value.module_type, value.remove_all)
        }
        None => utils::later("remove_module", "the modification station (C4, E19)"),
    }
    Ok(())
}

/// `PacketRemoveUpgrade#handle`: remove an upgrade from the machine.
///
/// Java: the block entity must be an `IUpgradeTile` that `supportsUpgrades`, and its
/// `TileComponentUpgrade#removeUpgrade` moves the stack to the upgrade window's output slot
/// (`TileComponentUpgrade.java:167-190`), so a full output slot changes nothing.
fn handle_remove_upgrade(
    context: &mut dyn IPayloadContext,
    value: RemoveUpgrade,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("remove_upgrade outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("remove_upgrade: {error:?}"))?;
    let Some(tile) = utils::accessible_block_entity(host, player, value.pos) else {
        return Ok(());
    };
    let Some(actions) = actions() else {
        utils::later("remove_upgrade", "the machine's upgrade component (C4)");
        return Ok(());
    };
    let Some(component) = actions.upgrades(host, tile) else {
        return Ok(());
    };
    component.remove_upgrade(host, &value.upgrade_type, value.remove_all);
    Ok(())
}

/// `PacketTransferMekanismRecipe#handle`: place the recipe's items into the open menu's crafting
/// slots, then reply with [`crate::to_client::recipe_transfer_result`].
///
/// Java answers in a `finally`, so the client's pending transfer always ends, even when the menu has
/// no recipe containers or the placement failed. The placement itself is B6's
/// `PlaceMekanismRecipe.tryTransfer` over B9's `RecipeContainers`, which the owner supplies.
fn handle_transfer_recipe(
    context: &mut dyn IPayloadContext,
    value: TransferRecipe,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("transfer_recipe outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("transfer_recipe: {error:?}"))?;
    let successful = match actions() {
        Some(actions) => actions.transfer_recipe(host, player, &value.result_state),
        None => {
            utils::later("transfer_recipe", "the menu's recipe containers (B6, B9)");
            false
        }
    };
    // Java always answers, even when the transfer failed, so the client's pending transfer ends.
    crate::to_client::misc::send_reply(context, value.transfer_id, successful)
        .ok_or("recipe transfer result channel is unregistered")?
        .map_err(|error| format!("reply to recipe transfer {}: {error:?}", value.transfer_id))?;
    Ok(())
}

/// `PacketUpdateModuleSettings#handle`: store a module config value on the item in a slot.
///
/// Java finds the item's `ModuleContainer` (A9), checks it still holds the module
/// (`container.has(moduleType)`) and that the player may modify the item, then
/// `container.replaceModuleConfig`. A config name the module does not know is a disconnected client
/// in Java (`MekanismLang.INVALID_PACKET`): its value cannot be decoded without the config's own
/// codec, so `ModuleConfigTarget`'s decode refuses it — the port checks the same thing up front in
/// [`module_config_known`].
fn handle_update_module(
    context: &mut dyn IPayloadContext,
    value: UpdateModuleSettings,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("update_module outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("update_module: {error:?}"))?;
    match actions() {
        Some(actions) => actions.update_module(host, player, value.slot_id, &value.target)?,
        None => utils::later("update_module", "the gear module container (A9, C1)"),
    }
    Ok(())
}

/// Whether a module declares the config `name` with `installed` copies (`ModuleConfigTarget`'s
/// decode: `moduleType.value().getNamedConfig(installed, name)`), which is the check behind the
/// decode's refusal.
pub fn module_config_known(module: &ModuleData, installed: i32, name: &Identifier) -> bool {
    let Ok(installed) = usize::try_from(installed) else {
        return false;
    };
    match module.named_config(installed, name) {
        Ok(config) => config.is_some(),
        Err(error) => {
            log::error!(
                "mekanism: invalid module configuration {name} for {installed} installs: {error:?}"
            );
            false
        }
    }
}

/// `PacketWindowSelect#handle`: remember which popup window the sender's menu has open.
///
/// Java stores it in `MekanismContainer#setSelectedWindow(UUID, …)`; [`select_window`] is that write
/// with the port's own refusal of a window the menu does not declare.
fn handle_window_select(
    context: &mut dyn IPayloadContext,
    value: WindowSelect,
) -> Result<(), String> {
    handle_window_select_with(context, value, actions())
}

/// Same as [`handle_window_select`], parameterized by an explicit [`ServerActions`] delegate.
pub fn handle_window_select_with(
    context: &mut dyn IPayloadContext,
    value: WindowSelect,
    actions: Option<&dyn ServerActions>,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("window_select outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("window_select: {error:?}"))?;
    let Some(actions) = actions else {
        utils::later("window_select", "the open menu's windows (B9)");
        return Ok(());
    };
    if let Some(menu) = player.container_menu(host)
        && let Some(attachments) = mekanism_menus::live::menu_attachments()
    {
        match attachments.get(host, menu) {
            Ok(Some(entry)) => {
                if menu.still_valid(host) == Some(false) {
                    return Ok(());
                }
                if let Some(pos) = entry.pos
                    && utils::accessible_block_entity(
                        host,
                        player,
                        BlockPos::new(pos[0], pos[1], pos[2]),
                    )
                    .is_none()
                {
                    return Ok(());
                }
            }
            Ok(None) => {}
            Err(error) => {
                log::warn!("mekanism: window_select failed to read menu attachment: {error:?}");
                return Ok(());
            }
        }
    }
    let Some(mut menu) = actions.windows(host, player) else {
        return Ok(());
    };
    if !select_window(&mut menu, player.uuid(), value.selected_window) {
        log::debug!(
            "mekanism: window_select named {:?}, which the menu does not have",
            value.selected_window.map(|window| window.window_type)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::to_server::gui::fake::FakePayload;
    use mekanism_api::resource::LargeResourceStack;
    use mod_api::testing::FakeHost;
    use mod_api::{FluidStack, Identifier, SnapshotJournal, TransactionContext};
    use std::sync::Mutex;

    #[test]
    fn no_window_is_a_single_minus_one_byte() {
        let mut writer = Writer::new();
        writer.put(&WindowSelect::NONE);
        assert_eq!(writer.into_bytes(), vec![0xFF]);
    }

    #[test]
    fn a_window_is_its_extra_data_then_its_type() {
        let window = WindowSelect {
            selected_window: Some(SelectedWindowData::new(WindowType::Crafting, 2)),
        };
        let mut writer = Writer::new();
        writer.put(&window);
        let bytes = writer.into_bytes();
        let mut expected = vec![2u8];
        expected.extend_from_slice(&2u32.to_le_bytes());
        assert_eq!(bytes, expected);
        let mut reader = Reader::new(&bytes);
        assert_eq!(reader.take::<WindowSelect>().expect("decodes"), window);
    }

    #[test]
    fn the_unspecified_window_keeps_only_its_type() {
        let window = WindowSelect {
            selected_window: Some(SelectedWindowData::new(WindowType::Unspecified, 0)),
        };
        let mut writer = Writer::new();
        writer.put(&window);
        let bytes = writer.into_bytes();
        let mut reader = Reader::new(&bytes);
        let decoded = reader.take::<WindowSelect>().expect("decodes");
        assert_eq!(
            decoded.selected_window.map(|w| w.window_type),
            Some(WindowType::Unspecified)
        );
    }

    fn id(raw: &str) -> Identifier {
        Identifier::parse(raw).expect("a valid id")
    }

    /// `PacketAddTrusted`'s gate is `!name.isEmpty() && InputValidator.test(name, USERNAME)`, and
    /// the longest name a payload carries is `PacketUtils.LAST_USERNAME_LENGTH` = 38
    /// (`Math.max(SharedConstants.MAX_PLAYER_NAME_LENGTH, 38)`, `PacketUtils.java:52`).
    #[test]
    fn a_username_is_checked_against_mekanisms_validator_and_its_38_character_ceiling() {
        assert!(valid_username("Steve"));
        assert!(valid_username("a_b1"));
        assert!(valid_username(&"a".repeat(38)));
        // One past the longest carried name.
        assert!(!valid_username(&"a".repeat(39)));
        assert!(!valid_username(""));
        // Characters `InputValidator.USERNAME` refuses.
        assert!(!valid_username("ste ve"));
        assert!(!valid_username("steve!"));
        assert!(!valid_username("ste-ve"));
    }

    /// `MekanismContainer#setSelectedWindow(UUID, …)` stores the sender's window; a window the menu
    /// does not declare is not stored and the sender keeps the window they had.
    #[test]
    fn a_window_the_menu_declares_is_stored_for_its_sender_only() {
        let windows = Arc::new(Mutex::new(SelectedWindows::new()));
        let mut menu = MenuWindows::new(windows, vec![WindowType::Upgrade, WindowType::SideConfig]);
        let steve = 0xAAAA;
        let alex = 0xBBBB;
        let upgrade = SelectedWindowData::of(WindowType::Upgrade);

        assert!(select_window(&mut menu, steve, Some(upgrade)));
        assert_eq!(menu.windows.lock().unwrap().of(steve), Some(upgrade));
        // Another player of the same menu keeps their own window.
        assert_eq!(menu.windows.lock().unwrap().of(alex), None);

        // A window this menu has no slot in is refused, and the old one stays.
        assert!(!select_window(
            &mut menu,
            steve,
            Some(SelectedWindowData::of(WindowType::Crafting))
        ));
        assert_eq!(menu.windows.lock().unwrap().of(steve), Some(upgrade));

        // Clearing is always taken (`clearSelectedWindow`).
        assert!(select_window(&mut menu, steve, None));
        assert_eq!(menu.windows.lock().unwrap().of(steve), None);
    }

    /// A tank that stands for one of a machine's own: a resource, an amount and a capacity.
    ///
    /// The store is a [`SnapshotJournal`] and the container a handle on it, which is how a real
    /// tank is reached (a machine's container over its own saved store): a write inside a
    /// transaction rolls back when that transaction aborts, which is what
    /// `PacketDropperUse.transferBetween`'s simulation frame relies on (`Transaction.openRoot()`
    /// closed without a commit).
    struct TestTank<R> {
        contents: Mutex<(Option<R>, i32)>,
        capacity: i32,
    }

    impl<R> TestTank<R> {
        fn lock(&self) -> std::sync::MutexGuard<'_, (Option<R>, i32)> {
            self.contents
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
        }
    }

    impl<R> mod_api::SnapshotJournal for TestTank<R>
    where
        R: Clone + Send + Sync + 'static,
    {
        type Snapshot = (Option<R>, i32);

        fn create_snapshot(&self) -> Self::Snapshot {
            self.lock().clone()
        }

        fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
            *self.lock() = snapshot;
        }
    }

    /// A machine's tank: the container over a [`TestTank`] store.
    #[derive(Clone)]
    struct TankHandle<R>(Arc<TestTank<R>>);

    impl<R> TankHandle<R> {
        fn new(capacity: i32) -> Self {
            Self(Arc::new(TestTank {
                contents: Mutex::new((None, 0)),
                capacity,
            }))
        }

        fn with(resource: &R, amount: i32, capacity: i32) -> Self
        where
            R: Clone,
        {
            Self(Arc::new(TestTank {
                contents: Mutex::new((Some(resource.clone()), amount)),
                capacity,
            }))
        }

        fn amount(&self) -> i32 {
            self.0.lock().1
        }
    }

    impl<R> ResourceContainer<R> for TankHandle<R>
    where
        R: Clone + PartialEq + Send + Sync + 'static,
    {
        fn as_stack(&self) -> LargeResourceStack<R> {
            let contents = self.0.lock();
            LargeResourceStack::new(contents.0.clone(), i64::from(contents.1))
                .expect("a consistent stack")
        }

        fn insert(
            &self,
            resource: &R,
            amount: i32,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            _automation_type: AutomationType,
        ) -> Result<i32, mekanism_api::resource::TransferError> {
            // Enlist before taking the lock: a journal must not hold one across the enlisting.
            let _ = self.0.update_snapshots(host, tx);
            let mut contents = self.0.lock();
            if contents.0.as_ref().is_some_and(|held| held != resource) {
                return Ok(0);
            }
            let stored = contents.1;
            let room = (self.0.capacity - stored).max(0);
            let inserted = room.min(amount);
            contents.0 = Some(resource.clone());
            contents.1 = stored + inserted;
            Ok(inserted)
        }

        fn extract(
            &self,
            resource: &R,
            amount: i32,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            _automation_type: AutomationType,
        ) -> Result<i32, mekanism_api::resource::TransferError> {
            let _ = self.0.update_snapshots(host, tx);
            let mut contents = self.0.lock();
            if contents.0.as_ref() != Some(resource) {
                return Ok(0);
            }
            let extracted = contents.1.min(amount);
            contents.1 -= extracted;
            if contents.1 == 0 {
                contents.0 = None;
            }
            Ok(extracted)
        }

        fn capacity_as_long(&self, _host: &dyn Host, _resource: Option<&R>) -> i64 {
            i64::from(self.0.capacity)
        }

        fn is_valid(&self, _host: &dyn Host, _resource: &R) -> bool {
            true
        }

        /// The contents are replaced outright, in `tx` when the caller has one.
        fn set_contents(
            &self,
            contents: LargeResourceStack<R>,
            tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
        ) -> Result<(), mod_api::InvalidTransactionContext> {
            if let Some((host, tx)) = tx {
                self.0.update_snapshots(host, tx)?;
            }
            let amount = contents.amount();
            let resource = contents.into_resource();
            *self.0.lock() = (resource, i32::try_from(amount).unwrap_or(i32::MAX));
            Ok(())
        }
    }

    /// The tank as the item side of a dropper packet sees it, an item capability's
    /// `ResourceHandler` (`PacketDropperUse.java:120`).
    ///
    /// The write half is spelled twice: `insert`/`extract` are the whole-handler move a caller
    /// makes (`transferBetween`'s closure), and `insert_at`/`extract_at` are the index-addressed
    /// forms the trait requires. Both go through [`TankHandle::store`]/[`TankHandle::take`], which
    /// enlist the store in the caller's transaction so an abort restores it.
    impl<R> mod_api::ResourceHandler<R> for TankHandle<R>
    where
        R: Clone + PartialEq + Send + Sync + 'static,
    {
        fn size(&self, _host: &mut dyn ServerHost) -> usize {
            1
        }

        fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<R> {
            if index != 0 {
                return None;
            }
            self.0.lock().0.clone()
        }

        fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> i64 {
            if index != 0 {
                return 0;
            }
            i64::from(self.0.lock().1)
        }

        fn capacity(&self, _host: &mut dyn ServerHost, index: usize, _resource: Option<&R>) -> i64 {
            if index != 0 {
                return 0;
            }
            i64::from(self.0.capacity)
        }

        fn insert(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            resource: &R,
            amount: u32,
        ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
            self.store(host, tx, resource, amount)
        }

        fn insert_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            index: usize,
            resource: &R,
            amount: u32,
        ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
            if index != 0 {
                return Ok(0);
            }
            self.store(host, tx, resource, amount)
        }

        fn extract(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            resource: &R,
            amount: u32,
        ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
            self.take(host, tx, resource, amount)
        }

        fn extract_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            index: usize,
            resource: &R,
            amount: u32,
        ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
            if index != 0 {
                return Ok(0);
            }
            self.take(host, tx, resource, amount)
        }
    }

    impl<R> TankHandle<R>
    where
        R: Clone + PartialEq + Send + Sync + 'static,
    {
        /// Puts up to `amount` of `resource` into the tank, enlisting it in `tx` first.
        fn store(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            resource: &R,
            amount: u32,
        ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
            self.0
                .update_snapshots(host, tx)
                .map_err(|_| mod_api::TransactionError::InvalidContext)?;
            let mut contents = self.0.lock();
            if contents.0.as_ref().is_some_and(|held| held != resource) {
                return Ok(0);
            }
            let stored = contents.1;
            let room = (self.0.capacity - stored).max(0);
            let inserted = room.min(amount.min(i32::MAX as u32) as i32);
            contents.0 = Some(resource.clone());
            contents.1 = stored + inserted;
            Ok(inserted as u32)
        }

        /// Takes up to `amount` of `resource` out of the tank, enlisting it in `tx` first.
        fn take(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            resource: &R,
            amount: u32,
        ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
            self.0
                .update_snapshots(host, tx)
                .map_err(|_| mod_api::TransactionError::InvalidContext)?;
            let mut contents = self.0.lock();
            if contents.0.as_ref() != Some(resource) {
                return Ok(0);
            }
            let extracted = contents.1.min(amount.min(i32::MAX as u32) as i32);
            contents.1 -= extracted;
            if contents.1 == 0 {
                contents.0 = None;
            }
            Ok(extracted as u32)
        }
    }

    #[test]
    fn a_gauge_dropper_does_not_move_negative_amounts_or_overfill_a_tank() {
        let water = id("mekanism:water_vapor");
        let mut host = FakeHost::new();
        let dropper = TankHandle::with(&water, 500, 4_000);
        for (reported, action) in [
            (-2, DropperAction::FillDropper),
            (1_001, DropperAction::DrainDropper),
        ] {
            let tank = TankHandle::with(&water, reported, 1_000);
            assert_eq!(
                handle_handler_tank(&mut host, &tank, 0, &dropper, action).unwrap(),
                0
            );
            assert_eq!(tank.amount(), reported);
            assert_eq!(dropper.amount(), 500);
        }
    }

    #[test]
    fn a_failed_dropper_simulation_returns_its_error_before_inserting() {
        // PacketDropperUse.java:144-149 reads the simulated extraction before insertion.
        let result = transfer_between(
            &mut FakeHost::new(),
            &(),
            1,
            |_, _, _, _| Err("failed extraction".to_owned()),
            |_, _, _, _| panic!("simulation failed before the insert"),
        );
        assert_eq!(result, Err("failed extraction".to_owned()));
    }

    /// `PacketDropperUse.transferBetween`: a fill moves what the dropper takes and no more, and a
    /// drain stops at the dropper's own contents. The numbers are `ItemGaugeDropper`'s tank
    /// (`GaugeDropperTanks::from_config`'s default 16 buckets) against a machine tank holding one.
    #[test]
    fn a_dropper_fill_moves_the_tanks_bucket_and_a_drain_stops_at_the_dropper() {
        let water = id("mekanism:water_vapor");
        let mut host = FakeHost::new();
        // The machine's tank holds one bucket, the dropper is empty with room for four.
        let tank = TankHandle::with(&water, 1_000, 8_000);
        let dropper = TankHandle::new(4_000);
        let moved = handle_tank(&mut host, &tank, &dropper, DropperAction::FillDropper).unwrap();
        assert_eq!(moved, 1_000);
        assert_eq!(dropper.amount(), 1_000);
        assert_eq!(tank.amount(), 0);

        // Nothing left to fill from.
        assert_eq!(
            handle_tank(&mut host, &tank, &dropper, DropperAction::FillDropper).unwrap(),
            0
        );

        // A drain puts the bucket back, and the empty tank stops there.
        assert_eq!(
            handle_tank(&mut host, &tank, &dropper, DropperAction::DrainDropper).unwrap(),
            1_000
        );
        assert_eq!(tank.amount(), 1_000);
        assert_eq!(dropper.amount(), 0);
        assert_eq!(
            handle_tank(&mut host, &tank, &dropper, DropperAction::DrainDropper).unwrap(),
            0
        );

        // A dump is the world's action, not a transfer.
        assert_eq!(
            handle_tank(&mut host, &tank, &dropper, DropperAction::DumpTank).unwrap(),
            0
        );
    }

    /// A full dropper takes nothing, and the machine's tank keeps what it had: Java's insert is
    /// inside the same transaction as the extract, so a refused insert rolls the extract back.
    #[test]
    fn a_full_dropper_voids_nothing_from_the_tank() {
        let water = id("mekanism:water_vapor");
        let mut host = FakeHost::new();
        let tank = TankHandle::with(&water, 1_000, 8_000);
        let dropper = TankHandle::with(&water, 4_000, 4_000);
        assert_eq!(
            handle_tank(&mut host, &tank, &dropper, DropperAction::FillDropper).unwrap(),
            0
        );
        assert_eq!(tank.amount(), 1_000);
        assert_eq!(dropper.amount(), 4_000);
    }

    /// The owner of the tile, menu and item actions: the two the test below drives, and a panic for
    /// anything another handler would reach for.
    struct TestActions {
        tank: TankHandle<FluidResource>,
        dropper: TankHandle<FluidResource>,
        windows: Arc<Mutex<SelectedWindows>>,
    }

    impl ServerActions for TestActions {
        fn add_trusted(&self, _: &mut dyn ServerHost, _: PlayerRef, _: BlockEntityRef, _: &str) {
            unreachable!("no desk in this test")
        }

        fn dropper_tanks(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: TankType,
        ) -> Option<DropperTanks> {
            // The dropper's side is the item's own handler, which a test builds directly: the
            // capability table is process-wide and needs a `Registrar` (`docs/gaps/port-w54.md`).
            let dropper: Capability<dyn ResourceHandler<FluidResource>> =
                mod_api::__private::parts_installation::test_capability(
                    Box::new(self.dropper.clone()),
                    None,
                );
            let tile: Vec<Arc<dyn ResourceContainer<FluidResource>>> =
                vec![Arc::new(self.tank.clone())];
            Some(DropperTanks::Fluid { tile, dropper })
        }

        fn dump_tank(&self, _: &mut dyn ServerHost, _: PlayerRef, _: TankType, _: i32) {
            unreachable!("a fill is not a dump")
        }

        fn open_gui(&self, _: &mut dyn ServerHost, _: PlayerRef, _: GuiType) {
            unreachable!("no menu in this test")
        }

        fn portable_teleport(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: Hand,
            _: &FrequencyIdentity,
        ) {
            unreachable!("no teleporter in this test")
        }

        fn radial_data(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: EquipmentSlot,
        ) -> Option<Arc<dyn AnyRadialData>> {
            unreachable!("no radial item in this test")
        }

        fn set_radial_mode(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: EquipmentSlot,
            _: &[Identifier],
            _: i32,
        ) {
            unreachable!("no radial item in this test")
        }

        fn remove_module(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: BlockEntityRef,
            _: &Identifier,
            _: bool,
        ) {
            unreachable!("no modification station in this test")
        }

        fn upgrades(&self, _: &dyn Host, _: BlockEntityRef) -> Option<TileComponentUpgrade> {
            unreachable!("no machine in this test")
        }

        fn transfer_recipe(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: &[(i32, Identifier, i32)],
        ) -> bool {
            unreachable!("no menu in this test")
        }

        fn update_module(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: i32,
            _: &ModuleConfigTarget,
        ) -> Result<(), String> {
            unreachable!("no gear item in this test")
        }

        fn windows(&self, _: &dyn Host, _: PlayerRef) -> Option<MenuWindows> {
            Some(MenuWindows::new(
                Arc::clone(&self.windows),
                vec![WindowType::Upgrade],
            ))
        }

        fn tile_button(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: BlockEntityRef,
            _: crate::to_server::button::ClickedTileButton,
        ) -> Result<bool, crate::to_server::button::ButtonOpenError> {
            unreachable!("no tile menu in this test")
        }

        fn item_button(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: Hand,
            _: crate::to_server::button::ClickedItemButton,
        ) -> Result<bool, crate::to_server::button::ButtonOpenError> {
            unreachable!("no item menu in this test")
        }

        fn filters(&self, _: &dyn Host, _: BlockEntityRef) -> Option<Arc<Mutex<FilterManager>>> {
            unreachable!("no filter holder in this test")
        }
    }

    /// The two handlers run end to end: `use_dropper` moves the bucket the machine's tank holds
    /// into the dropper the owner supplies (`PacketDropperUse.FILL_DROPPER`), and `window_select`
    /// stores the window the menu declares for its sender. Both are read back after the handlers
    /// return.
    #[test]
    fn use_dropper_and_window_select_act_on_the_owner_s_objects() {
        let (mut context, _tile) = FakePayload::with_tile([0, 0, 0]);
        use mod_api::prelude::BlockStatesHost;
        context
            .host
            .registries
            .resolve_fluids(["minecraft:water"])
            .expect("the fluid resolves");
        let water = FluidResource::of(&FluidStack::new(
            context
                .host
                .fluid_key("minecraft:water")
                .expect("the fluid key"),
            1,
        ));
        let windows = Arc::new(Mutex::new(SelectedWindows::new()));
        // The machine's tank holds one bucket, the dropper is empty with room for four.
        let tank = TankHandle::with(&water, 1_000, 8_000);
        let dropper = TankHandle::new(4_000);
        let actions: &'static TestActions = Box::leak(Box::new(TestActions {
            tank: tank.clone(),
            dropper: dropper.clone(),
            windows: Arc::clone(&windows),
        }));
        assert!(
            install_actions(actions),
            "the test installs the owner first"
        );

        let player = context.player;
        handle_dropper_use(
            &mut context,
            DropperUse {
                action: DropperAction::FillDropper,
                tank_type: TankType::FluidTank,
                tank_id: 0,
            },
        )
        .expect("the handler runs");
        assert_eq!(tank.amount(), 0);
        assert_eq!(dropper.amount(), 1_000);

        let upgrade = SelectedWindowData::of(WindowType::Upgrade);
        handle_window_select(
            &mut context,
            WindowSelect {
                selected_window: Some(upgrade),
            },
        )
        .expect("the handler runs");
        assert_eq!(windows.lock().unwrap().of(player.uuid()), Some(upgrade));
    }

    #[test]
    fn handler_backed_dropper_transfer_commits_once_and_fires_criterion_only_when_moved() {
        use mod_api::prelude::BlockStatesHost;
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct HandlerActions {
            tile: TankHandle<FluidResource>,
            dropper: TankHandle<FluidResource>,
            criterion_calls: Mutex<Vec<DropperAction>>,
            trusted_calls: AtomicUsize,
        }

        impl ServerActions for HandlerActions {
            fn add_trusted(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                _: BlockEntityRef,
                _: &str,
            ) {
                self.trusted_calls.fetch_add(1, Ordering::Relaxed);
            }
            fn dropper_tanks(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                _: TankType,
            ) -> Option<DropperTanks> {
                let tile: Capability<dyn ResourceHandler<FluidResource>> =
                    mod_api::__private::parts_installation::test_capability(
                        Box::new(self.tile.clone()),
                        None,
                    );
                let dropper: Capability<dyn ResourceHandler<FluidResource>> =
                    mod_api::__private::parts_installation::test_capability(
                        Box::new(self.dropper.clone()),
                        None,
                    );
                Some(DropperTanks::FluidHandler { tile, dropper })
            }
            fn dump_tank(&self, _: &mut dyn ServerHost, _: PlayerRef, _: TankType, _: i32) {}
            fn on_dropper_transfer(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                action: DropperAction,
            ) {
                self.criterion_calls.lock().unwrap().push(action);
            }
            fn open_gui(&self, _: &mut dyn ServerHost, _: PlayerRef, _: GuiType) {}
            fn portable_teleport(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                _: Hand,
                _: &FrequencyIdentity,
            ) {
            }
            fn radial_data(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                _: EquipmentSlot,
            ) -> Option<Arc<dyn AnyRadialData>> {
                None
            }
            fn set_radial_mode(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                _: EquipmentSlot,
                _: &[Identifier],
                _: i32,
            ) {
            }
            fn remove_module(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                _: BlockEntityRef,
                _: &Identifier,
                _: bool,
            ) {
            }
            fn upgrades(&self, _: &dyn Host, _: BlockEntityRef) -> Option<TileComponentUpgrade> {
                None
            }
            fn transfer_recipe(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                _: &[(i32, Identifier, i32)],
            ) -> bool {
                false
            }
            fn update_module(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                _: i32,
                _: &ModuleConfigTarget,
            ) -> Result<(), String> {
                Ok(())
            }
            fn windows(&self, _: &dyn Host, _: PlayerRef) -> Option<MenuWindows> {
                None
            }
            fn tile_button(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                _: BlockEntityRef,
                _: crate::to_server::button::ClickedTileButton,
            ) -> Result<bool, crate::to_server::button::ButtonOpenError> {
                Ok(false)
            }
            fn item_button(
                &self,
                _: &mut dyn ServerHost,
                _: PlayerRef,
                _: Hand,
                _: crate::to_server::button::ClickedItemButton,
            ) -> Result<bool, crate::to_server::button::ButtonOpenError> {
                Ok(false)
            }
            fn filters(
                &self,
                _: &dyn Host,
                _: BlockEntityRef,
            ) -> Option<Arc<Mutex<FilterManager>>> {
                None
            }
        }

        let (mut context, _tile) = FakePayload::with_tile([2, 64, 2]);
        context
            .host
            .registries
            .resolve_fluids(["minecraft:water"])
            .expect("the fluid resolves");
        let water = FluidResource::of(&FluidStack::new(
            context
                .host
                .fluid_key("minecraft:water")
                .expect("the fluid key"),
            1,
        ));
        let tile = TankHandle::with(&water, 1_500, 8_000);
        let dropper = TankHandle::new(1_000);
        let actions = HandlerActions {
            tile: tile.clone(),
            dropper: dropper.clone(),
            criterion_calls: Mutex::new(Vec::new()),
            trusted_calls: AtomicUsize::new(0),
        };

        // Out-of-range tank id or negative tank id moves nothing and fires no criterion.
        for bad_id in [-1, 1] {
            handle_dropper_use_with(
                &mut context,
                DropperUse {
                    action: DropperAction::FillDropper,
                    tank_type: TankType::FluidTank,
                    tank_id: bad_id,
                },
                Some(&actions),
            )
            .unwrap();
        }
        assert_eq!(tile.amount(), 1_500);
        assert_eq!(dropper.amount(), 0);
        assert!(actions.criterion_calls.lock().unwrap().is_empty());

        // Fill moves up to dropper capacity (1000) and fires FillDropper criterion exactly once.
        handle_dropper_use_with(
            &mut context,
            DropperUse {
                action: DropperAction::FillDropper,
                tank_type: TankType::FluidTank,
                tank_id: 0,
            },
            Some(&actions),
        )
        .unwrap();
        assert_eq!(tile.amount(), 500);
        assert_eq!(dropper.amount(), 1_000);
        assert_eq!(
            *actions.criterion_calls.lock().unwrap(),
            vec![DropperAction::FillDropper]
        );

        // Full dropper moves 0, rolls back cleanly, and fires no additional criterion.
        handle_dropper_use_with(
            &mut context,
            DropperUse {
                action: DropperAction::FillDropper,
                tank_type: TankType::FluidTank,
                tank_id: 0,
            },
            Some(&actions),
        )
        .unwrap();
        assert_eq!(tile.amount(), 500);
        assert_eq!(dropper.amount(), 1_000);
        assert_eq!(actions.criterion_calls.lock().unwrap().len(), 1);

        // Drain puts the 1000 back and fires DrainDropper exactly once.
        handle_dropper_use_with(
            &mut context,
            DropperUse {
                action: DropperAction::DrainDropper,
                tank_type: TankType::FluidTank,
                tank_id: 0,
            },
            Some(&actions),
        )
        .unwrap();
        assert_eq!(tile.amount(), 1_500);
        assert_eq!(dropper.amount(), 0);
        assert_eq!(
            *actions.criterion_calls.lock().unwrap(),
            vec![DropperAction::FillDropper, DropperAction::DrainDropper]
        );

        // `add_trusted` rejects invalid usernames and missing tiles before calling delegate.
        handle_add_trusted_with(
            &mut context,
            AddTrusted {
                pos: BlockPos::new(2, 64, 2),
                name: "bad name!".to_owned(),
            },
            Some(&actions),
        )
        .unwrap();
        handle_add_trusted_with(
            &mut context,
            AddTrusted {
                pos: BlockPos::new(99, 64, 99),
                name: "Alex".to_owned(),
            },
            Some(&actions),
        )
        .unwrap();
        assert_eq!(actions.trusted_calls.load(Ordering::Relaxed), 0);

        handle_add_trusted_with(
            &mut context,
            AddTrusted {
                pos: BlockPos::new(2, 64, 2),
                name: "Alex".to_owned(),
            },
            Some(&actions),
        )
        .unwrap();
        assert_eq!(actions.trusted_calls.load(Ordering::Relaxed), 1);
    }
}
