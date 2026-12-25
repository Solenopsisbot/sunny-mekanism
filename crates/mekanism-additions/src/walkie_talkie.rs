// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The walkie-talkie (`mekanism.additions.common.item.ItemWalkieTalkie`) and what its voice server
//! routes (`voice/VoiceServerManager`, `voice/VoiceConnection`).
//!
//! The item holds one [`WalkieData`]: a channel from 1 to 9 and whether it is on. Sneak-right-click
//! toggles it; the mode-change key turns the channel while it is on. The voice server is a plain
//! TCP relay that reads a `short` length and that many audio bytes from each open walkie-talkie and
//! sends them to every other player holding one on the same channel; [`channel_route`] is that
//! decision, and [`can_listen`] is the inventory scan that decides who hears a channel.
//!
//! The relay's sockets and threads are not portable: a mod cannot open a TCP listener or audio
//! device, and the server has no hook for one (`GAP(B12)`, `docs/gaps/port-p71.md`), so the item
//! state, held toggle, channel switch, tooltip and routing predicates are what this module ports
//! and the voice transport stays out.

use mekanism_api::SupportsColorMap;
use mekanism_api::text::{EnumColor, HasTranslationKey};
use mod_api::text::TextStyle;
use mod_api::{
    Component, Compound, HostTransaction, ItemPlace, ItemPlaceEditError, ItemStack, PlayerRef,
    ServerHost, StackError, Tag, Text,
};

/// `ItemWalkieTalkie.MAX_CHANNEL`: channels run from 1 to 9, and the mode key wraps over 1 to 8.
pub const MAX_CHANNEL: i32 = 9;

/// `WalkieData.DEFAULT`: channel 1, off.
pub const DEFAULT_CHANNEL: i32 = 1;

/// `WalkieData.DEFAULT`'s running flag: a new walkie-talkie is off.
pub const DEFAULT_RUNNING: bool = false;

/// The component's id (`AdditionsDataComponents.WALKIE_DATA`).
pub const WALKIE_DATA_COMPONENT: &str = "mekanismadditions:walkie_data";

/// The NBT keys the component's codec uses (`SerializationConstants.CHANNEL`, `RUNNING`).
pub mod keys {
    /// `channel`, an `intRange(1, 9)`.
    pub const CHANNEL: &str = "channel";
    /// `running`, a bool.
    pub const RUNNING: &str = "running";
}

/// The walkie-talkie's state (`ItemWalkieTalkie.WalkieData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WalkieData {
    /// The channel, 1 to 9 (`ExtraCodecs.intRange(1, MAX_CHANNEL)`).
    pub channel: i32,
    /// Whether it is transmitting (`running`).
    pub running: bool,
}

impl Default for WalkieData {
    fn default() -> Self {
        Self {
            channel: DEFAULT_CHANNEL,
            running: DEFAULT_RUNNING,
        }
    }
}

impl WalkieData {
    /// The data for `channel` and `running`.
    pub const fn new(channel: i32, running: bool) -> Self {
        Self { channel, running }
    }

    /// Whether the channel is one the codec accepts (`intRange(1, MAX_CHANNEL)`).
    pub const fn is_valid_channel(channel: i32) -> bool {
        channel >= 1 && channel <= MAX_CHANNEL
    }

    /// The item's `use`: a sneak-right-click swaps `running` (`new WalkieData(data.channel(),
    /// !data.running())`).
    pub const fn toggled(self) -> Self {
        Self {
            channel: self.channel,
            running: !self.running,
        }
    }

    /// The channel the server relays for this walkie-talkie (`getCurrentChannel`): its channel
    /// while running, else 0.
    pub const fn current_channel(self) -> i32 {
        if self.running { self.channel } else { 0 }
    }

    /// The next channel the mode key picks (`Math.floorMod(channel + shift - 1, MAX_CHANNEL - 1) +
    /// 1`). Only while it is running.
    pub fn after_shift(self, shift: i32) -> Self {
        if !self.running {
            return self;
        }
        Self {
            channel: channel_after_shift(self.channel, shift),
            running: true,
        }
    }

    /// The component's NBT: `{channel: int, running: byte}` (`WalkieData.CODEC`).
    pub fn to_compound(self) -> Compound {
        let mut compound = Compound::new();
        compound.insert(keys::CHANNEL.into(), Tag::Int(self.channel));
        compound.insert(keys::RUNNING.into(), Tag::Byte(i8::from(self.running)));
        compound
    }

    /// Decodes the component's NBT, refusing a channel outside 1 to 9.
    pub fn from_compound(compound: &Compound) -> Option<Self> {
        let channel = match compound.get(&keys::CHANNEL.into()) {
            // JsonOps narrows the integers in item-model cases to the smallest
            // exact width. The saved component uses an int for the same channel.
            Some(Tag::Byte(channel)) => i32::from(*channel),
            Some(Tag::Int(channel)) => *channel,
            _ => return None,
        };
        let running = match compound.get(&keys::RUNNING.into()) {
            Some(Tag::Byte(flag)) => *flag != 0,
            _ => return None,
        };
        Self::is_valid_channel(channel).then_some(Self { channel, running })
    }

    /// The tooltip's three lines (`WalkieData.addToTooltip`): the on/off state, the channel in
    /// dark aqua with the channel number in grey, and, when the voice server is off, the dark red
    /// disabled line.
    pub fn tooltip(self, voice_server_enabled: bool) -> Vec<(String, Option<EnumColor>)> {
        let mut lines = vec![
            (String::from(if self.running { "ON" } else { "OFF" }), None),
            (
                format!(
                    "{} {}",
                    crate::lang::AdditionsLang::Channel.translation_key(),
                    self.channel
                ),
                Some(EnumColor::DarkAqua),
            ),
        ];
        if !voice_server_enabled {
            lines.push((
                String::from(crate::lang::AdditionsLang::WalkieDisabled.translation_key()),
                Some(EnumColor::DarkRed),
            ));
        }
        lines
    }
}

/// The item's data component (`AdditionsDataComponents.WALKIE_DATA`), as a `Component` the game
/// stores on the stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WalkieDataComponent;

impl Component for WalkieDataComponent {
    type Value = WalkieData;

    fn id(&self) -> &str {
        WALKIE_DATA_COMPONENT
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        match value {
            Tag::Compound(compound) => WalkieData::from_compound(compound),
            _ => None,
        }
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::Compound(value.to_compound())
    }
}

/// The walkie-talkie's data on `stack`, or the default when it carries none
/// (`stack.getOrDefault(AdditionsDataComponents.WALKIE_DATA, WalkieData.DEFAULT)`).
pub fn read(stack: &ItemStack) -> WalkieData {
    // Missing `walkie_data` component on a fresh/command-spawned stack is `WalkieData.DEFAULT`.
    stack.get(&WalkieDataComponent).unwrap_or_default()
}

/// Typed write of `data` onto `stack` (`stack.set(AdditionsDataComponents.WALKIE_DATA, data)`).
pub fn write_checked(stack: &mut ItemStack, data: WalkieData) -> Result<(), StackError> {
    stack.set(&WalkieDataComponent, data)
}

/// Writes `data` onto `stack`, logging any [`StackError`] and returning whether the write
/// succeeded (`stack.set(AdditionsDataComponents.WALKIE_DATA, data)`).
pub fn write(stack: &mut ItemStack, data: WalkieData) -> bool {
    match write_checked(stack, data) {
        Ok(()) => true,
        Err(error) => {
            log::error!("Writing walkie-talkie component failed: {error:?}");
            false
        }
    }
}

/// Error returned by [`change_mode`] when a walkie-talkie channel change cannot be committed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WalkieModeError {
    /// Updating the component in memory failed.
    Stack(StackError),
    /// Committing the edited stack at the target [`ItemPlace`] failed.
    PlaceEdit(ItemPlaceEditError),
    /// The server host could not open or commit a transaction for the mode change.
    TransactionUnavailable,
}

fn styled_color(color: EnumColor) -> TextStyle {
    let mut style = TextStyle::default();
    style.color = Some(format!("#{:06x}", color.packed_color() & 0x00FF_FFFF));
    style
}

/// `ItemWalkieTalkie.getScrollTextComponent` (`ItemWalkieTalkie.java:72-75`):
/// `AdditionsLang.CHANNEL.translateColored(EnumColor.GRAY, EnumColor.WHITE, data.channel())`.
pub fn scroll_text(stack: &ItemStack) -> Text {
    let data = read(stack);
    Text::translate(
        crate::lang::AdditionsLang::Channel.translation_key(),
        vec![Text::literal(data.channel.to_string()).with_style(styled_color(EnumColor::White))],
    )
    .with_style(styled_color(EnumColor::Gray))
}

/// `ItemWalkieTalkie.changeMode` (`ItemWalkieTalkie.java:60-69`): shifts the walkie-talkie's
/// channel while it is running (`Math.floorMod(channel + shift - 1, MAX_CHANNEL - 1) + 1`),
/// updating `mekanismadditions:walkie_data` in place inside a server transaction and notifying
/// `player` on the action bar.
///
/// Returns `Ok(None)` without mutating the stack when the walkie-talkie is off or `shift` leaves
/// the channel unchanged (for example a multiple of 8).
pub fn change_mode(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    place: ItemPlace,
    shift: i32,
) -> Result<Option<WalkieData>, WalkieModeError> {
    let Some(current) = place.with_stack(host, |view| {
        view.get(&WalkieDataComponent).unwrap_or_default()
    }) else {
        return Ok(None);
    };
    if !current.running {
        return Ok(None);
    }
    let next = current.after_shift(shift);
    if next.channel == current.channel {
        return Ok(None);
    }
    let committed = host.transaction(|host, tx| {
        let mut stack_err = None;
        let edited = place.edit(host, tx, |editor| {
            if let Err(error) = editor.set(&WalkieDataComponent, next) {
                stack_err = Some(error);
            }
        });
        if let Some(error) = stack_err {
            return Err(WalkieModeError::Stack(error));
        }
        edited.map_err(WalkieModeError::PlaceEdit)
    });
    match committed {
        Ok(()) => {
            let notice = Text::translate(
                crate::lang::AdditionsLang::ChannelChange.translation_key(),
                vec![Text::literal(next.channel.to_string())],
            );
            if let Err(error) = player.action_bar(host, notice) {
                log::warn!("Sending walkie-talkie channel change notice failed: {error:?}");
            }
            Ok(Some(next))
        }
        Err(mod_api::TransactionError::Aborted(error)) => Err(error),
        Err(
            mod_api::TransactionError::Unavailable
            | mod_api::TransactionError::InvalidContext
            | mod_api::TransactionError::CommitRefused,
        ) => Err(WalkieModeError::TransactionUnavailable),
    }
}

/// `ItemWalkieTalkie`: `use`, `shouldCauseReequipAnimation` and `WalkieData.addToTooltip`.
pub struct WalkieTalkiePart;

#[mod_api::sunrise_part]
impl mod_api::ItemPart for WalkieTalkiePart {
    fn use_item(
        &self,
        side: mod_api::HostSide<'_>,
        event: &mut mod_api::UseItemEvent<'_>,
    ) -> Option<mod_api::InteractionResult> {
        let reader: &dyn mod_api::Host = match &side {
            mod_api::HostSide::Server(host) => &**host,
            mod_api::HostSide::Client(host) => &**host,
        };
        let player = reader.player(event.player)?;
        let entity = player.body(reader)?.entity();
        if !entity.is_shift_key_down(reader)? {
            return None;
        }
        if let mod_api::HostSide::Server(host) = side {
            let living = host.living(entity)?;
            let mut stack = event.stack.clone();
            let data = read(&stack).toggled();
            if let Err(error) = write_checked(&mut stack, data) {
                log::error!("Toggling walkie-talkie component failed: {error:?}");
                return Some(mod_api::InteractionResult::Fail);
            }
            match living.set_hand_item(host, event.hand, Some(stack)) {
                Ok(true) => {}
                Ok(false) => return Some(mod_api::InteractionResult::Fail),
                Err(error) => {
                    log::error!("Updating held walkie-talkie failed: {error:?}");
                    return Some(mod_api::InteractionResult::Fail);
                }
            }
        }
        Some(mod_api::InteractionResult::Success)
    }

    fn should_cause_reequip_animation(
        &self,
        _: &dyn mod_api::ClientHost,
        event: &mut mod_api::ShouldCauseReequipAnimationEvent<'_>,
    ) {
        event.reequip = event.slot_changed || event.old.item() != event.stack.item();
    }

    /// `WalkieData.addToTooltip` (`ItemWalkieTalkie.java:92-98`): shows ON/OFF, the DarkAqua
    /// channel line, and the DarkRed disabled line because the voice service is unavailable
    /// (`GAP(B12)`).
    fn tooltip(&self, _: &dyn mod_api::ClientHost, event: &mut mod_api::TooltipEvent<'_, '_>) {
        let data = read(event.stack);
        let status = Text::literal(if data.running { "ON" } else { "OFF" }).with_style(
            styled_color(if data.running {
                EnumColor::BrightGreen
            } else {
                EnumColor::DarkRed
            }),
        );
        if let Err(error) = event.lines.push((status, u32::MAX)) {
            log::warn!("Appending walkie-talkie status tooltip line: {error:?}");
        }
        let channel = Text::translate(
            crate::lang::AdditionsLang::Channel.translation_key(),
            vec![Text::literal(data.channel.to_string()).with_style(styled_color(EnumColor::Gray))],
        )
        .with_style(styled_color(EnumColor::DarkAqua));
        if let Err(error) = event.lines.push((channel, u32::MAX)) {
            log::warn!("Appending walkie-talkie channel tooltip line: {error:?}");
        }
        // GAP(B12): Sunrise has no voice server socket/thread lifecycle, so the voice service is
        // always reported disabled rather than pretending audio transport is active.
        let disabled = Text::translate(
            crate::lang::AdditionsLang::WalkieDisabled.translation_key(),
            Vec::new(),
        )
        .with_style(styled_color(EnumColor::DarkRed));
        if let Err(error) = event.lines.push((disabled, u32::MAX)) {
            log::warn!("Appending walkie-talkie disabled tooltip line: {error:?}");
        }
    }
}

/// `channel_change`: `Math.floorMod(channel + shift - 1, MAX_CHANNEL - 1) + 1`.
///
/// `MAX_CHANNEL - 1` is 8, so the key cycles channels 1 to 8 and never reaches 9 — the same
/// off-by-one Mekanism's item has.
pub fn channel_after_shift(channel: i32, shift: i32) -> i32 {
    let modulus = MAX_CHANNEL - 1;
    (channel + shift - 1).rem_euclid(modulus) + 1
}

/// `VoiceConnection.canListen`: whether a walkie-talkie in `slots` listens to `channel` — one that
/// is running on that channel.
pub fn can_listen<'a>(
    slots: impl IntoIterator<Item = Option<&'a ItemStack>>,
    channel: i32,
) -> bool {
    slots.into_iter().flatten().any(|stack| {
        let data = read(stack);
        data.running && data.channel == channel
    })
}

/// `VoiceConnection.getCurrentChannel` from the two hands: the main hand's channel while it runs,
/// else the off hand's, else 0.
pub fn current_channel(main_hand: Option<&ItemStack>, off_hand: Option<&ItemStack>) -> i32 {
    let main = match main_hand {
        Some(stack) => read(stack).current_channel(),
        None => 0,
    };
    if main != 0 {
        return main;
    }
    match off_hand {
        Some(stack) => read(stack).current_channel(),
        None => 0,
    }
}

/// `VoiceServerManager.sendToPlayers`' decision for one receiver: relay the sender's audio to a
/// listener when the sender is on a channel, the listener is another player, and the listener
/// holds a walkie-talkie on that channel.
///
/// GAP(B12): Only the pure channel-routing predicates are ported; `VoiceServerManager`,
/// `VoiceConnection`, `VoiceClient`, `VoiceInput` and `VoiceOutput` require raw TCP sockets,
/// audio devices and background threads outside Sunrise's mod API.
pub struct ChannelRoute;

impl ChannelRoute {
    /// Whether `sender_channel`'s audio reaches a listener whose held walkie-talkies are
    /// `listener_slots`.
    pub fn reaches<'a>(
        sender_channel: i32,
        same_player: bool,
        listener_slots: impl IntoIterator<Item = Option<&'a ItemStack>>,
    ) -> bool {
        !same_player && sender_channel != 0 && can_listen(listener_slots, sender_channel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_walkie_talkie_is_off_on_channel_one() {
        let data = WalkieData::default();
        assert_eq!(data.channel, 1);
        assert!(!data.running);
        assert_eq!(data.current_channel(), 0);
        assert_eq!(data.toggled().current_channel(), 1);
    }

    #[test]
    fn the_mode_key_cycles_one_to_eight() {
        // floorMod(channel + shift - 1, 8) + 1.
        assert_eq!(channel_after_shift(1, 1), 2);
        assert_eq!(channel_after_shift(8, 1), 1);
        assert_eq!(channel_after_shift(1, -1), 8);
        assert_eq!(channel_after_shift(5, 3), 8);
        assert_eq!(channel_after_shift(5, 4), 1);
        // Channel 9 is reachable only through the component, never the mode key.
        let nine = WalkieData::new(9, true);
        assert_eq!(nine.after_shift(1).channel, 2);
    }

    #[test]
    fn the_component_round_trips_and_refuses_a_bad_channel() {
        let data = WalkieData::new(4, true);
        assert_eq!(WalkieData::from_compound(&data.to_compound()), Some(data));
        let component = WalkieDataComponent;
        assert_eq!(component.id(), "mekanismadditions:walkie_data");
        assert_eq!(component.decode(&component.encode(data)), Some(data));

        let mut model_case = data.to_compound();
        model_case.insert("channel".into(), Tag::Byte(4));
        assert_eq!(component.decode(&Tag::Compound(model_case)), Some(data));

        let mut bad = Compound::new();
        bad.insert("channel".into(), Tag::Int(10));
        bad.insert("running".into(), Tag::Byte(1));
        assert_eq!(WalkieData::from_compound(&bad), None, "10 is not 1..=9");
        let mut missing = Compound::new();
        missing.insert("channel".into(), Tag::Int(3));
        assert_eq!(WalkieData::from_compound(&missing), None);
    }

    #[test]
    fn the_tooltip_names_the_channel_and_the_switch() {
        let off = WalkieData::new(3, false);
        let lines = off.tooltip(true);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].0, "OFF");
        assert_eq!(lines[1].1, Some(EnumColor::DarkAqua));
        assert!(lines[1].0.contains('3'));
        let disabled = off.tooltip(false);
        assert_eq!(disabled.len(), 3);
        assert_eq!(disabled[2].1, Some(EnumColor::DarkRed));
        assert_eq!(
            disabled[2].0,
            crate::lang::AdditionsLang::WalkieDisabled.translation_key()
        );
    }

    #[test]
    fn only_the_same_channel_carries_audio() {
        let key = mod_api::__private::parts_installation::item_key(1);
        let mut ch4_on = ItemStack::new(key, 1).unwrap();
        write_checked(&mut ch4_on, WalkieData::new(4, true)).unwrap();
        let mut ch4_off = ItemStack::new(key, 1).unwrap();
        write_checked(&mut ch4_off, WalkieData::new(4, false)).unwrap();
        let mut ch7_on = ItemStack::new(key, 1).unwrap();
        write_checked(&mut ch7_on, WalkieData::new(7, true)).unwrap();

        assert!(can_listen([Some(&ch4_on)], 4));
        assert!(!can_listen([Some(&ch4_on)], 7));
        assert!(!can_listen([Some(&ch4_off)], 4));
        assert!(ChannelRoute::reaches(4, false, [Some(&ch4_on)]));
        assert!(
            !ChannelRoute::reaches(4, true, [Some(&ch4_on)]),
            "not to itself"
        );
        assert!(
            !ChannelRoute::reaches(0, false, [Some(&ch4_on)]),
            "no channel"
        );
        assert!(
            !ChannelRoute::reaches(4, false, [Some(&ch4_off)]),
            "off does not listen"
        );

        // Main hand takes precedence over off hand when both are running (`VoiceConnection.java:169`).
        assert_eq!(current_channel(Some(&ch4_on), Some(&ch7_on)), 4);
        assert_eq!(current_channel(Some(&ch4_off), Some(&ch7_on)), 7);
        assert_eq!(current_channel(Some(&ch4_off), None), 0);
        assert_eq!(current_channel(None, None), 0);
    }

    #[test]
    fn held_toggle_channel_switch_reequip_and_tooltip_work_with_component_persistence() {
        use mod_api::{
            Backend, BackendMut, BackendMutRef, BackendRef, ClientHost, EntityRef, Hand, Host,
            HostSide, InteractionResult, LivingRef, PlayerRef, TooltipAppendContext,
        };

        struct WalkieHost {
            fake: mod_api::testing::FakeHost,
            sneaking: bool,
            hand_stack: Option<ItemStack>,
        }

        impl WalkieHost {
            fn new(stack: ItemStack) -> Self {
                let mut fake = mod_api::testing::FakeHost::new();
                let level = fake.level.level();
                fake.players.join(0xCAFE, 1, level);
                fake.players.get_mut(0xCAFE).unwrap().selected_slot = 0;
                fake.players
                    .get_mut(0xCAFE)
                    .unwrap()
                    .slots
                    .insert(0, stack.clone());
                Self {
                    fake,
                    sneaking: true,
                    hand_stack: Some(stack),
                }
            }
        }

        impl Host for WalkieHost {
            fn backend(&self) -> Option<BackendRef<'_>> {
                Some(mod_api::__private::backend_ref(self))
            }
            fn is_client_side(&self) -> bool {
                false
            }
        }
        impl ServerHost for WalkieHost {
            fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
                use mod_api::__private::game::BackendMutRefOf;
                Some(BackendMutRef::of(self))
            }
        }
        impl ClientHost for WalkieHost {}
        impl Backend for WalkieHost {}
        impl BackendMut for WalkieHost {}

        impl mod_api::prelude::PlayersHost for WalkieHost {
            fn player(&self, uuid: u128) -> Option<PlayerRef> {
                mod_api::prelude::PlayersHost::player(&self.fake, uuid)
            }
        }
        impl mod_api::prelude::LivingHost for WalkieHost {
            fn living(&self, entity: EntityRef) -> Option<LivingRef> {
                Some(LivingRef::new(entity))
            }
        }
        impl mod_api::prelude::EntityStanceBackend for WalkieHost {
            fn entity_is_shift_key_down(&self, _: EntityRef) -> Option<bool> {
                Some(self.sneaking)
            }
        }
        impl mod_api::prelude::LivingBackendMut for WalkieHost {
            fn living_set_hand_item(
                &mut self,
                _: LivingRef,
                _: Hand,
                stack: Option<ItemStack>,
            ) -> Result<bool, mod_api::StackWriteError> {
                self.hand_stack = stack.clone();
                let slots = &mut self.fake.players.get_mut(0xCAFE).unwrap().slots;
                match stack {
                    Some(s) => {
                        slots.insert(0, s);
                    }
                    None => {
                        slots.remove(&0);
                    }
                }
                Ok(true)
            }
        }
        mod_api::impl_host_areas!(WalkieHost, except(players, living));
        mod_api::impl_server_host_areas!(WalkieHost, except());
        mod_api::impl_client_host_areas!(WalkieHost, except());
        impl mod_api::prelude::EntitiesBackend for WalkieHost {
            fn player_body(&self, player: PlayerRef) -> Option<mod_api::PlayerBodyRef> {
                player.body(&self.fake)
            }
        }
        mod_api::impl_backend_areas!(WalkieHost, except(entities, entity_stance));
        mod_api::impl_backend_mut_areas!(WalkieHost, except(living));

        let keys = std::sync::Arc::new(std::sync::Mutex::new(
            None::<(mod_api::ItemKey, mod_api::ItemKey)>,
        ));
        #[derive(Default)]
        struct WalkieMod(
            std::sync::Arc<std::sync::Mutex<Option<(mod_api::ItemKey, mod_api::ItemKey)>>>,
        );
        #[mod_api::sunrise_mod]
        impl mod_api::Hooks for WalkieMod {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                let walkie = r.item_key(&crate::ids::walkie_talkie_item_id());
                let other = r.item_key("minecraft:stick");
                r.item_part(walkie, WalkieTalkiePart);
                *self.0.lock().unwrap() = Some((walkie, other));
            }
        }
        let entries = || {
            vec![mod_api::ModEntry::new(
                crate::ids::ADDITIONS_MOD_ID,
                Box::new(WalkieMod(keys.clone())),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let (walkie_key, other_key) = keys.lock().unwrap().unwrap();
            let mut initial = ItemStack::new(walkie_key, 1).unwrap();
            write_checked(&mut initial, WalkieData::new(3, false)).unwrap();

            let mut host = WalkieHost::new(initial.clone());
            let player = mod_api::prelude::PlayersHost::player(&host.fake, 0xCAFE).unwrap();
            let place = ItemPlace::PlayerHand {
                player: 0xCAFE,
                hand: Hand::Main,
            };

            // A sneaking player whose body has gone away cannot toggle the held stack.
            for (sneaking, body_id) in [(true, 0), (false, 1)] {
                host.fake.players.get_mut(0xCAFE).unwrap().entity = body_id;
                host.sneaking = sneaking;
                let mut result = None;
                mod_api::dispatch_use_item(
                    HostSide::Server(&mut host),
                    mod_api::calls::UseItemCall {
                        stack: &initial,
                        hand: Hand::Main,
                        player: 0xCAFE,
                        player_entity_id: 1,
                        result: &mut result,
                    },
                );
                assert_eq!(result, None);
                assert_eq!(
                    read(host.hand_stack.as_ref().unwrap()),
                    WalkieData::new(3, false)
                );
            }

            // 2. While off, change_mode is a no-op (`ItemWalkieTalkie.java:63`).
            assert_eq!(
                change_mode(&mut host.fake, player, place.clone(), 1),
                Ok(None)
            );

            // 3. Sneak-right-click toggles running false -> true while keeping channel 3.
            host.sneaking = true;
            let mut result = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::calls::UseItemCall {
                    stack: &initial,
                    hand: Hand::Main,
                    player: 0xCAFE,
                    player_entity_id: 1,
                    result: &mut result,
                },
            );
            assert_eq!(result, Some(InteractionResult::Success));
            let toggled = host.hand_stack.clone().unwrap();
            assert_eq!(read(&toggled), WalkieData::new(3, true));

            // 4. While running, change_mode shifts channel 3 -> 4 inside a real transaction.
            let shifted = change_mode(&mut host.fake, player, place.clone(), 1)
                .expect("mode change succeeds")
                .expect("channel changed");
            assert_eq!(shifted, WalkieData::new(4, true));
            let updated = place
                .with_stack(&mut host.fake, |view| view.project())
                .flatten()
                .expect("stack still in hand");
            assert_eq!(read(&updated), WalkieData::new(4, true));

            // 5. Reequip animation: same item with updated component does not reequip; slot change or
            // different item does (`ItemWalkieTalkie.java:55-57`).
            let mut reequip = true;
            mod_api::dispatch_should_cause_reequip_animation(
                &host,
                &updated,
                &initial,
                Hand::Main,
                mod_api::EquipmentSlot::MainHand,
                false,
                &mut reequip,
            );
            assert!(!reequip);

            let mut reequip = false;
            mod_api::dispatch_should_cause_reequip_animation(
                &host,
                &updated,
                &initial,
                Hand::Main,
                mod_api::EquipmentSlot::MainHand,
                true,
                &mut reequip,
            );
            assert!(reequip);

            let other = ItemStack::new(other_key, 1).unwrap();
            let mut reequip = false;
            mod_api::dispatch_should_cause_reequip_animation(
                &host,
                &other,
                &updated,
                Hand::Main,
                mod_api::EquipmentSlot::MainHand,
                false,
                &mut reequip,
            );
            assert!(reequip);

            // 6. Tooltip shows ON, channel 4, and the voice-disabled line (GAP(B12)).
            let mut lines: Vec<(Text, u32)> = Vec::new();
            let ctx = TooltipAppendContext {
                player: 0xCAFE,
                player_entity_id: 1,
                tick_rate: 20.0,
                advanced: false,
                creative: false,
                nested: false,
            };
            {
                let mut journal = mod_api::HookListJournal::new(
                    mod_api::HookListStorage::Resizable(&mut lines),
                    |entry: &(Text, u32)| Some(entry.clone()),
                    |entry: &(Text, u32)| Ok(entry.clone()),
                );
                let mut hook_lines = mod_api::HookList::new(&mut journal, "tooltip", "lines");
                mod_api::dispatch_tooltip(&host, &updated, &ctx, &mut hook_lines);
            }
            assert_eq!(lines.len(), 3);
            assert_eq!(
                lines[0].0.content,
                mod_api::text::TextContent::Literal("ON".into())
            );
            assert_eq!(
                lines[2].0.content,
                mod_api::text::TextContent::Translatable {
                    key: crate::lang::AdditionsLang::WalkieDisabled
                        .translation_key()
                        .to_owned(),
                    fallback: None,
                    arguments: Vec::new(),
                }
            );

            // 7. Scroll text matches `ItemWalkieTalkie.java:74`.
            let scroll = scroll_text(&updated);
            assert_eq!(
                scroll.content,
                mod_api::text::TextContent::Translatable {
                    key: crate::lang::AdditionsLang::Channel
                        .translation_key()
                        .to_owned(),
                    fallback: None,
                    arguments: vec![Text::literal("4").with_style(styled_color(EnumColor::White))],
                }
            );
        });
    }
}
