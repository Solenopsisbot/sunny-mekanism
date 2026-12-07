// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The security desk (`TileEntitySecurityDesk`): the block that edits a player's security
//! frequency — their default mode, the desk override, and their trusted list.
//!
//! Every edit follows the same three steps: change the frequency, mark the desk dirty, and tell
//! every other player the frequency changed (a `PacketSyncSecurity` in Java, so that a machine's
//! security tab shows the new mode). Two of the edits — turning the override *off* and making the
//! mode *more* restrictive — can lock someone out of a menu they have open, so they re-check every
//! player's open storage menu and close the ones they can no longer see.
//!
//! The desk is also a two-cell block (the desk itself and the cell behind it), which is why its
//! tile implements `IBoundingBlock`; the cells themselves are [`crate::bounding_block`].
//!
//! The two slots (`unlockSlot`/`lockSlot`) are package B8's [`SecurityInventorySlot`]s: an item in
//! the unlock slot loses its owner, and an item in the lock slot gains the desk owner's owner and
//! security setting. Both slots work themselves out of the owner they read; this module owns the
//! frequency edits the GUI's buttons call.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use mekanism_api::security::{
    BlockSecurityUtils as _, OwnerObject, SecurityMode, more_restrictive,
};
use mekanism_api::serialization_constants::{COMPONENT_FREQUENCY, COMPONENT_SECURITY};
use mekanism_components::registry::descriptors::{OWNER, SECURITY};
use mekanism_security::FrequencyType;
use mekanism_security::frequency::identity::to_security_mode_name;
use mekanism_security::frequency::manager::with_manager;
use mekanism_security::security::{
    BlockSecurityUtils, SecurityFrequency,
    sync::{self, SyncSecurity},
};
use mekanism_tile::component::{ComponentHost, TileComponent, security::PlacedSecurity};
use mekanism_tile::gui_interaction::{self, GuiInteraction, InteractionOutcome};
use mod_api::{
    BlockEntityRef, BlockPos, Component, Compound, Direction, Host, LevelRef, PlayerRef,
    ServerHost, Tag, TransactionContext,
};

/// Wire ordinal for `PacketGuiInteract.GuiInteraction.SECURITY_DESK_MODE` (`PacketGuiInteract.java:325`).
pub const GUI_SECURITY_DESK_MODE: u16 = 31;
/// Wire ordinal for `PacketGuiInteract.GuiInteraction.OVERRIDE_BUTTON` (`PacketGuiInteract.java:351`).
pub const GUI_OVERRIDE_BUTTON: u16 = 46;
/// Wire ordinal for `PacketGuiInteract.GuiInteraction.REMOVE_TRUSTED` (`PacketGuiInteract.java:356`).
pub const GUI_REMOVE_TRUSTED: u16 = 47;
/// Canonical block entity id for the security desk (`MekanismBlocks.SECURITY_DESK`).
pub const SECURITY_DESK_ID: &str = "mekanism:security_desk";

/// The desk exposes only the owner capability (MekanismTileEntityTypes.java:373–378).
/// Placement, capabilities and menu actions share these same components.
#[derive(Clone)]
pub struct SecurityDesk {
    pub(crate) security: Arc<PlacedSecurity>,
    level: LevelRef,
    entity: BlockEntityRef,
    dirty: Arc<AtomicBool>,
}

struct DeskHost {
    security: Weak<PlacedSecurity>,
    dirty: Arc<AtomicBool>,
}

impl ComponentHost for DeskHost {
    fn facing(&self) -> Direction {
        Direction::North
    }

    fn owner(&self) -> Option<u128> {
        self.security.upgrade()?.component.owner_uuid()
    }

    fn mark_for_save(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }
}

impl SecurityDesk {
    pub fn new(level: LevelRef, entity: BlockEntityRef) -> Self {
        let dirty = Arc::new(AtomicBool::new(false));
        let security = Arc::new_cyclic(|security| {
            PlacedSecurity::new(Arc::new(DeskHost {
                security: security.clone(),
                dirty: Arc::clone(&dirty),
            }))
        });
        security.set_place(level, entity);
        let desk = Self {
            security,
            level,
            entity,
            dirty,
        };
        gui_interaction::install(entity, Arc::new(desk.clone()));
        desk
    }

    /// Initializes ownership and security frequency on placement from `stack` / `owner`.
    pub fn apply_placement(
        &self,
        host: &mut dyn ServerHost,
        stack: &mod_api::ItemStack,
        owner: Option<u128>,
    ) {
        self.security.component.apply_placement(host, stack, owner);
    }

    pub(crate) fn tick(&self, host: &mut dyn ServerHost, time: i64) {
        self.security.component.frequency().tick_server(host, time);
        if self.dirty.swap(false, Ordering::Relaxed)
            && let Err(error) = self.entity.set_changed(host)
        {
            log::error!("Marking security desk changed: {error:?}");
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    pub(crate) fn save(&self, tag: &mut Compound) {
        let security = &self.security.component;
        for component in [
            security.frequency().as_ref() as &dyn TileComponent,
            security,
        ] {
            let mut child = Compound::new();
            component.save(&mut child);
            let key = component.component_key().into();
            if child.is_empty() {
                tag.remove(&key);
            } else {
                tag.insert(key, Tag::Compound(child));
            }
        }
        // The desk loot table's copy_components reads the block entity's collected components.
        // Keep the remaining item components from its stored payload.
        let components = tag
            .entry("components".into())
            .or_insert_with(|| Tag::Compound(Compound::new()));
        if let Tag::Compound(components) = components {
            if let Some(owner) = security.owner_uuid() {
                components.insert(OWNER.id().into(), OWNER.encode(owner));
            } else {
                components.remove(&OWNER.id().into());
            }
            components.insert(
                SECURITY.id().into(),
                SECURITY.encode(to_security_mode_name(security.mode())),
            );
        }
    }

    pub(crate) fn load(&self, tag: &Compound) {
        let security = &self.security.component;
        if let Some(Tag::Compound(child)) = tag.get(&COMPONENT_FREQUENCY.into()) {
            security.frequency().deserialize(child);
        }
        if let Some(Tag::Compound(child)) = tag.get(&COMPONENT_SECURITY.into()) {
            security.deserialize(child);
        }
    }

    /// Whether this desk's block entity is still live at its bound level and position.
    pub fn is_live(&self, host: &dyn Host) -> bool {
        self.entity.kind(host).is_some()
    }

    /// Whether `player` may edit this desk: the desk must be live, `player` must be in the
    /// desk's dimension, and owner-only security access must hold
    /// (`MekanismTileEntityTypes.java:373–378` exposes `BLOCK_OWNER` alone, so trusted guests
    /// cannot edit another player's desk).
    pub fn can_edit(&self, host: &dyn ServerHost, player: PlayerRef) -> bool {
        if !self.is_live(host) || player.level(host) != Some(self.level) {
            return false;
        }
        BlockSecurityUtils::get()
            .security_utils()
            .can_access_player(host, player, None, Some(self))
    }

    fn is_security_desk_entity(&self, host: &dyn Host) -> bool {
        self.entity
            .kind(host)
            .and_then(|kind| kind.id(host))
            .is_some_and(|id| id == SECURITY_DESK_ID)
    }

    fn owned_frequency_owner(&self) -> Option<u128> {
        let security = &self.security.component;
        let owner = security.owner_uuid()?;
        let selected = security
            .frequency()
            .identity(FrequencyType::Security)
            .and_then(|identity| identity.owner_uuid());
        (selected == Some(owner)).then_some(owner)
    }

    /// Edit the frequency selected by this desk after the packet's block access check.
    pub fn add_trusted(&self, host: &dyn ServerHost, name: &str) -> DeskChange {
        if !self.is_live(host) {
            return DeskChange::NONE;
        }
        let Some(owner) = self.owned_frequency_owner() else {
            return DeskChange::NONE;
        };
        let change = with_manager(|manager| {
            manager.edit_security_frequency(owner, |frequency| {
                add_trusted_by_name(host, Some(frequency), name)
            })
        })
        .flatten()
        .unwrap_or(DeskChange::NONE);
        if change.changed {
            self.dirty.store(true, Ordering::Relaxed);
        }
        change
    }

    /// Owner-only, live-resident, dimension-checked `TileEntitySecurityDesk#addTrusted`
    /// (`TileEntitySecurityDesk.java:124–142`).
    pub fn add_trusted_by(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        name: &str,
    ) -> DeskChange {
        if !self.can_edit(host, player) {
            return DeskChange::NONE;
        }
        self.add_trusted(host, name)
    }

    /// Owner-only, live-resident, dimension-checked `TileEntitySecurityDesk#removeTrusted`
    /// (`TileEntitySecurityDesk.java:91–107`).
    pub fn remove_trusted_by(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        index: i32,
    ) -> Option<(u128, DeskChange)> {
        if !self.can_edit(host, player) {
            return None;
        }
        self.remove_trusted_inner(host, index)
    }

    /// Owner-only, live-resident, dimension-checked `TileEntitySecurityDesk#setSecurityDeskMode`
    /// (`TileEntitySecurityDesk.java:109–122`).
    pub fn set_security_mode_by(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        mode: SecurityMode,
    ) -> DeskChange {
        if !self.can_edit(host, player) {
            return DeskChange::NONE;
        }
        self.set_security_mode_inner(host, mode)
    }

    /// Owner-only, live-resident, dimension-checked `TileEntitySecurityDesk#toggleOverride`
    /// (`TileEntitySecurityDesk.java:63–72`).
    pub fn toggle_override_by(&self, host: &mut dyn ServerHost, player: PlayerRef) -> DeskChange {
        if !self.can_edit(host, player) {
            return DeskChange::NONE;
        }
        self.toggle_override_inner(host)
    }

    fn remove_trusted_inner(
        &self,
        host: &mut dyn ServerHost,
        index: i32,
    ) -> Option<(u128, DeskChange)> {
        if !self.is_live(host) {
            return None;
        }
        let Ok(index) = usize::try_from(index) else {
            return None;
        };
        let owner = self.owned_frequency_owner()?;
        let result = with_manager(|manager| {
            manager.edit_security_frequency(owner, |frequency| remove_trusted(frequency, index))
        })
        .flatten()
        .flatten()?;
        let (removed, change) = result;
        if change.changed {
            self.dirty.store(true, Ordering::Relaxed);
        }
        if change.validate_access
            && let Some(removed_player) = host.player(removed)
        {
            close_if_no_access(host, removed_player);
        }
        Some((removed, change))
    }

    fn set_security_mode_inner(&self, host: &mut dyn ServerHost, mode: SecurityMode) -> DeskChange {
        if !self.is_live(host) {
            return DeskChange::NONE;
        }
        let Some(owner) = self.owned_frequency_owner() else {
            return DeskChange::NONE;
        };
        let edited = with_manager(|manager| {
            manager.edit_security_frequency(owner, |frequency| {
                let change = set_security_mode(frequency, mode);
                let sync_packet = change
                    .changed
                    .then(|| SyncSecurity::of_frequency(frequency));
                (change, sync_packet)
            })
        })
        .flatten();
        let Some((change, sync_packet)) = edited else {
            return DeskChange::NONE;
        };
        if change.changed {
            self.dirty.store(true, Ordering::Relaxed);
            if let Some(packet) = sync_packet {
                broadcast_security(host, &packet);
            }
            if change.validate_access {
                validate_access(host);
            }
        }
        change
    }

    fn toggle_override_inner(&self, host: &mut dyn ServerHost) -> DeskChange {
        if !self.is_live(host) {
            return DeskChange::NONE;
        }
        let Some(owner) = self.owned_frequency_owner() else {
            return DeskChange::NONE;
        };
        let edited = with_manager(|manager| {
            manager.edit_security_frequency(owner, |frequency| {
                let change = toggle_override(frequency);
                let sync_packet = SyncSecurity::of_frequency(frequency);
                (change, sync_packet)
            })
        })
        .flatten();
        let Some((change, packet)) = edited else {
            return DeskChange::NONE;
        };
        if change.changed {
            self.dirty.store(true, Ordering::Relaxed);
            broadcast_security(host, &packet);
            if change.validate_access {
                validate_access(host);
            }
        }
        change
    }
}

impl GuiInteraction for SecurityDesk {
    fn consume(
        &self,
        host: &mut dyn ServerHost,
        interaction: u16,
        extra: i32,
    ) -> InteractionOutcome {
        if !matches!(
            interaction,
            GUI_SECURITY_DESK_MODE | GUI_OVERRIDE_BUTTON | GUI_REMOVE_TRUSTED
        ) {
            return InteractionOutcome::Ignored;
        }
        if !self.is_security_desk_entity(host) || !self.is_live(host) {
            return InteractionOutcome::Ignored;
        }
        if let Some(actor) = host.players().acting_player()
            && !self.can_edit(host, actor)
        {
            return InteractionOutcome::Ignored;
        }
        match interaction {
            GUI_SECURITY_DESK_MODE => {
                self.set_security_mode_inner(host, SecurityMode::by_id(extra));
                InteractionOutcome::Handled
            }
            GUI_OVERRIDE_BUTTON => {
                self.toggle_override_inner(host);
                InteractionOutcome::Handled
            }
            GUI_REMOVE_TRUSTED => {
                self.remove_trusted_inner(host, extra);
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }

    fn mark_for_save(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }
}

fn broadcast_security(host: &mut dyn ServerHost, packet: &SyncSecurity) {
    if let Some(Err(error)) = sync::send_to_all(host, packet) {
        log::error!("mekanism: security desk broadcast failed: {error:?}");
    }
}

/// Re-checks every online player's open menu after a security change (`TileEntitySecurityDesk#validateAccess`,
/// `TileEntitySecurityDesk.java:75–84`).
pub fn validate_access(host: &mut dyn ServerHost) {
    let players = host.players().server_players();
    for player in players {
        close_if_no_access(host, player);
    }
}

/// Closes `player`'s open container if they can no longer access the block or item behind it
/// (`TileEntitySecurityDesk#closeIfNoAccess`, `TileEntitySecurityDesk.java:86–89`).
pub fn close_if_no_access(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(menu) = player.container_menu(host) else {
        return;
    };
    let entry = match mekanism_menus::live::menu_attachments() {
        Some(attachments) => match attachments.get(host, menu) {
            Ok(entry) => entry,
            Err(error) => {
                log::warn!("mekanism: security desk failed to inspect open menu: {error:?}");
                return;
            }
        },
        None => None,
    };
    if let Some(entry) = entry
        && let (Some(dimension), Some(pos)) = (entry.dimension.as_deref(), entry.pos)
    {
        let Some(level) = host.level(dimension) else {
            return;
        };
        let has_access = BlockSecurityUtils::get().can_access_player(
            host,
            player,
            level,
            BlockPos::new(pos[0], pos[1], pos[2]),
        );
        if should_close_menu(has_access) {
            menu.close_container(host);
        }
    }
}

impl OwnerObject for SecurityDesk {
    fn owner_uuid(&self, _: &dyn Host) -> Option<u128> {
        self.security.component.owner_uuid()
    }

    fn owner_name(&self, _: &dyn Host) -> Option<String> {
        self.security.component.owner_name()
    }

    fn set_owner_uuid(
        &self,
        host: &mut dyn ServerHost,
        owner: Option<u128>,
        _: Option<&TransactionContext>,
    ) {
        self.security.component.set_owner_uuid(host, owner);
        self.dirty.store(true, Ordering::Relaxed);
    }
}

/// The change a desk edit made, for the caller to apply: mark the desk dirty, broadcast the
/// frequency, and re-check open menus when `validate_access`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeskChange {
    /// Something changed, so the desk is dirty and the frequency is broadcast.
    pub changed: bool,
    /// Players with a menu open have to be re-checked (`validateAccess`).
    pub validate_access: bool,
}

impl DeskChange {
    /// Nothing changed.
    pub const NONE: Self = Self {
        changed: false,
        validate_access: false,
    };

    const CHANGED: Self = Self {
        changed: true,
        validate_access: false,
    };
}

/// The desk's frequency's current mode.
pub fn security_mode(frequency: &SecurityFrequency) -> SecurityMode {
    use mekanism_security::frequency::Frequency;
    frequency.base().security_mode()
}

/// `toggleOverride`: flips the desk override (`TileEntitySecurityDesk.java:63–72`).
///
/// Always marks a change and always re-checks open menus: turning the override *on* can tighten a
/// public/trusted block to the desk's stricter mode, and turning it *off* can expose a block's own
/// stricter mode.
pub fn toggle_override(frequency: &mut SecurityFrequency) -> DeskChange {
    let overridden = !frequency.is_overridden();
    frequency.set_overridden(overridden);
    DeskChange {
        changed: true,
        validate_access: true,
    }
}

/// `setSecurityDeskMode`: sets the frequency's default mode, re-checking open menus when the new
/// mode is more restrictive than the old one.
pub fn set_security_mode(frequency: &mut SecurityFrequency, mode: SecurityMode) -> DeskChange {
    let old = security_mode(frequency);
    if old == mode {
        return DeskChange::NONE;
    }
    frequency.set_security_mode(mode);
    DeskChange {
        changed: true,
        validate_access: more_restrictive(old, mode),
    }
}

/// `removeTrusted`: stops trusting the player at `index`.
///
/// A removed player may have a menu open on a block they can no longer see; Java closes it, and
/// answers the removed UUID so the caller knows who.
pub fn remove_trusted(
    frequency: &mut SecurityFrequency,
    index: usize,
) -> Option<(u128, DeskChange)> {
    let removed = frequency.remove_trusted(index)?;
    Some((
        removed,
        DeskChange {
            changed: true,
            validate_access: true,
        },
    ))
}

/// `addTrusted`: trusts the player the server's name cache resolved `name` to.
///
/// The resolution (`UserNameToIdResolver#get`) is the server's; a name the server does not know
/// changes nothing, as Java's `Optional.ifPresent` does.
pub fn add_trusted(
    frequency: &mut SecurityFrequency,
    resolved: Option<(u128, &str)>,
) -> DeskChange {
    let Some((player, name)) = resolved else {
        return DeskChange::NONE;
    };
    let before = frequency.trusted().len();
    frequency.add_trusted(player, name);
    if frequency.trusted().len() == before {
        // Already trusted: `addTrusted` changes nothing and marks nothing.
        DeskChange::NONE
    } else {
        DeskChange::CHANGED
    }
}

/// Resolve the canonical profile only when the desk has a selected security frequency
/// (`TileEntitySecurityDesk.java:124–138`). The caller lends the manager's stored frequency.
pub fn add_trusted_by_name(
    host: &dyn mod_api::ServerHost,
    selected: Option<&mut SecurityFrequency>,
    name: &str,
) -> DeskChange {
    let Some(frequency) = selected else {
        return DeskChange::NONE;
    };
    let resolved = host
        .players()
        .profile_by_name(name)
        .map(|profile| (profile.uuid, profile.name));
    add_trusted(frequency, resolved)
}

/// `closeIfNoAccess`: whether a player's open menu has to be closed.
///
/// Java closes it when the player no longer has access to the security container they have open;
/// the access check itself belongs to the menu (`ISecurityContainer#canPlayerAccess`), so a caller
/// answers it and this only says what to do with the answer.
pub const fn should_close_menu(has_access: bool) -> bool {
    !has_access
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk(mode: SecurityMode) -> SecurityFrequency {
        SecurityFrequency::new(0x1234, mode)
    }

    fn manager_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    #[test]
    fn the_override_toggles_and_always_reports_a_change() {
        let mut frequency = desk(SecurityMode::Public);
        assert!(!frequency.is_overridden());
        let expected = DeskChange {
            changed: true,
            validate_access: true,
        };
        assert_eq!(toggle_override(&mut frequency), expected);
        assert!(frequency.is_overridden());
        assert_eq!(toggle_override(&mut frequency), expected);
        assert!(!frequency.is_overridden());
    }

    #[test]
    fn making_the_mode_stricter_rechecks_open_menus() {
        let mut frequency = desk(SecurityMode::Public);
        // Public -> private is stricter, so a menu open to others must close.
        let change = set_security_mode(&mut frequency, SecurityMode::Private);
        assert_eq!(
            change,
            DeskChange {
                changed: true,
                validate_access: true
            }
        );
        assert_eq!(security_mode(&frequency), SecurityMode::Private);
        // Private -> public is looser: still broadcast, but nobody is locked out.
        let change = set_security_mode(&mut frequency, SecurityMode::Public);
        assert_eq!(change, DeskChange::CHANGED);
        // The same mode changes nothing.
        assert_eq!(
            set_security_mode(&mut frequency, SecurityMode::Public),
            DeskChange::NONE
        );
        // Private -> trusted is looser than private, and public -> trusted is stricter.
        let mut frequency = desk(SecurityMode::Public);
        assert!(set_security_mode(&mut frequency, SecurityMode::Trusted).validate_access);
        let mut frequency = desk(SecurityMode::Private);
        assert!(!set_security_mode(&mut frequency, SecurityMode::Trusted).validate_access);
    }

    #[test]
    fn removing_a_trusted_player_answers_who_to_recheck() {
        let mut frequency = desk(SecurityMode::Private);
        frequency.add_trusted(0xAAAA, "Alex");
        frequency.add_trusted(0xBBBB, "Steve");
        assert_eq!(frequency.trusted(), [0xAAAA, 0xBBBB]);
        let (removed, change) = remove_trusted(&mut frequency, 0).expect("a trusted player");
        assert_eq!(removed, 0xAAAA);
        assert_eq!(
            change,
            DeskChange {
                changed: true,
                validate_access: true
            }
        );
        assert_eq!(frequency.trusted(), [0xBBBB]);
        // An index past the list removes nobody.
        assert_eq!(remove_trusted(&mut frequency, 5), None);
    }

    #[test]
    fn adding_a_trusted_player_needs_a_resolved_name() {
        let mut frequency = desk(SecurityMode::Private);
        assert_eq!(add_trusted(&mut frequency, None), DeskChange::NONE);
        assert_eq!(
            add_trusted(&mut frequency, Some((0xAAAA, "Alex"))),
            DeskChange::CHANGED
        );
        assert_eq!(frequency.trusted(), [0xAAAA]);
        // Trusting the same player twice is not a change.
        assert_eq!(
            add_trusted(&mut frequency, Some((0xAAAA, "Alex"))),
            DeskChange::NONE
        );
        assert_eq!(frequency.trusted(), [0xAAAA]);
    }

    #[test]
    fn desk_without_a_selected_frequency_makes_no_edit() {
        // TileEntitySecurityDesk.java:130–136 guards the lookup and mutation with getFreq().
        let host = mod_api::testing::FakeHost::new();
        assert_eq!(add_trusted_by_name(&host, None, "Alex"), DeskChange::NONE);
    }

    fn with_desk_type<R>(run: impl FnOnce() -> R) -> R {
        struct DeskTypeMod;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for DeskTypeMod {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                r.block_entity_type_key(SECURITY_DESK_ID);
            }
        }
        let entries = || vec![mod_api::ModEntry::new("mekanism", Box::new(DeskTypeMod))];
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            run()
        })
    }

    #[test]
    fn placed_desk_edits_the_owners_frequency_across_reopening() {
        let _guard = manager_lock();
        with_desk_type(|| {
            use mekanism_api::security::BlockSecurityUtils as _;
            use mekanism_security::frequency::manager;
            use mekanism_security::security::BlockSecurityUtils;
            use mod_api::prelude::{BlockEntitiesHost, ItemsHost, PlayersHost};
            use mod_api::testing::FakeHost;

            // TileEntitySecurityDesk.java:124–142 selects the existing frequency before resolving
            // the name. MekanismTileEntityTypes.java:373–378 makes the desk owner-only.
            let mut host = FakeHost::new();
            let world = std::env::temp_dir().join(format!(
                "mekanism-n35-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            host.world_dir = Some(world.clone());
            host.join(7, 1).name = "Owner".into();
            host.join(9, 2).name = "Visitor".into();
            host.players.set_profile(42, "Alex");
            let owner = host.player(7).unwrap();
            let visitor = host.player(9).unwrap();
            let level = host.level.level();
            let pos = [3, 64, -7];
            host.level.block_entity(pos).of_type(SECURITY_DESK_ID);
            let entity = host.block_entity(level, pos).unwrap();
            manager::server_load(&host);
            let desk = SecurityDesk::new(level, entity);
            let item = mod_api::Identifier::parse("minecraft:iron_ingot").unwrap();
            let _ = host.registries.resolve_items([item.clone()]);
            let stack = mod_api::ItemStack::of(host.item_key(&item).unwrap());
            desk.security
                .component
                .apply_placement(&mut host, &stack, Some(owner.uuid()));
            let policy = BlockSecurityUtils::get().security_utils();
            assert!(policy.can_access_player(&host, owner, None, Some(&desk)));
            assert!(!policy.can_access_player(&host, visitor, None, Some(&desk)));
            assert_eq!(manager::save_dirty(&host), 1);
            assert_eq!(desk.add_trusted(&host, "nobody"), DeskChange::NONE);
            assert_eq!(manager::save_dirty(&host), 0);
            assert_eq!(desk.add_trusted(&host, "aLeX"), DeskChange::CHANGED);
            assert_eq!(manager::save_dirty(&host), 1);
            manager::with_manager(|manager| {
                assert_eq!(
                    manager
                        .security_frequency(7)
                        .unwrap()
                        .trusted_username_cache(),
                    &["Alex"]
                );
            })
            .unwrap();
            let mut saved = Compound::new();
            desk.save(&mut saved);
            drop(desk);
            manager::server_load(&host);
            let reopened = SecurityDesk::new(level, entity);
            reopened.load(&saved);
            assert_eq!(reopened.owner_uuid(&host), Some(7));
            assert_eq!(reopened.add_trusted(&host, "ALEX"), DeskChange::NONE);
            manager::with_manager(|manager| {
                let frequency = manager.security_frequency(7).unwrap();
                assert_eq!(frequency.trusted(), &[42]);
                assert_eq!(frequency.trusted_username_cache(), &["Alex"]);
            })
            .unwrap();
            assert_eq!(manager::save_dirty(&host), 0);
            assert_eq!(reopened.add_trusted(&host, "Visitor"), DeskChange::CHANGED);
            manager::with_manager(|manager| {
                assert_eq!(manager.security_frequency(7).unwrap().trusted(), &[42, 9]);
            })
            .unwrap();
            manager::reset();
            std::fs::remove_dir_all(world).unwrap();
        });
    }

    #[test]
    fn a_menu_without_access_is_closed() {
        assert!(should_close_menu(false));
        assert!(!should_close_menu(true));
    }

    #[test]
    fn security_desk_enforces_owner_only_and_rejects_trusted_guests_and_stale_desks() {
        let _guard = manager_lock();
        with_desk_type(|| {
            use mekanism_security::frequency::manager;
            use mod_api::prelude::{BlockEntitiesHost, ItemsHost, PlayersHost};
            use mod_api::testing::FakeHost;

            let mut host = FakeHost::new();
            host.join(10, 1).name = "Owner".into();
            host.join(20, 2).name = "TrustedGuest".into();
            host.join(30, 3).name = "Stranger".into();
            host.players.set_profile(40, "OfflineFriend");
            let owner = host.player(10).unwrap();
            let trusted = host.player(20).unwrap();
            let stranger = host.player(30).unwrap();

            let level = host.level.level();
            let pos = [5, 70, 5];
            host.level.block_entity(pos).of_type(SECURITY_DESK_ID);
            let entity = host.block_entity(level, pos).unwrap();

            manager::server_load(&host);
            let desk = SecurityDesk::new(level, entity);
            let item = mod_api::Identifier::parse("minecraft:iron_ingot").unwrap();
            let _ = host.registries.resolve_items([item.clone()]);
            let stack = mod_api::ItemStack::of(host.item_key(&item).unwrap());
            desk.security
                .component
                .apply_placement(&mut host, &stack, Some(owner.uuid()));

            // Owner adds TrustedGuest and changes mode / override.
            assert_eq!(
                desk.add_trusted_by(&mut host, owner, "TrustedGuest"),
                DeskChange::CHANGED
            );
            assert!(desk.dirty.swap(false, Ordering::Relaxed));

            // Even a trusted guest is denied every desk mutation (owner-only).
            for actor in [trusted, stranger] {
                assert_eq!(
                    desk.add_trusted_by(&mut host, actor, "OfflineFriend"),
                    DeskChange::NONE
                );
                assert_eq!(desk.remove_trusted_by(&mut host, actor, 0), None);
                assert_eq!(
                    desk.set_security_mode_by(&mut host, actor, SecurityMode::Private),
                    DeskChange::NONE
                );
                assert_eq!(desk.toggle_override_by(&mut host, actor), DeskChange::NONE);
            }
            assert!(!desk.dirty.load(Ordering::Relaxed));
            manager::with_manager(|manager| {
                let freq = manager.security_frequency(10).unwrap();
                assert_eq!(freq.trusted(), &[20]);
                assert_eq!(security_mode(freq), SecurityMode::Public);
                assert!(!freq.is_overridden());
            })
            .unwrap();

            // Owner can change mode, toggle override, and remove trusted.
            assert_eq!(
                desk.set_security_mode_by(&mut host, owner, SecurityMode::Private),
                DeskChange {
                    changed: true,
                    validate_access: true,
                }
            );
            assert!(desk.dirty.swap(false, Ordering::Relaxed));
            assert_eq!(
                desk.toggle_override_by(&mut host, owner),
                DeskChange {
                    changed: true,
                    validate_access: true,
                }
            );
            assert!(desk.dirty.swap(false, Ordering::Relaxed));
            assert_eq!(
                desk.remove_trusted_by(&mut host, owner, -1),
                None,
                "negative trusted index must be ignored"
            );
            let (removed, change) = desk.remove_trusted_by(&mut host, owner, 0).unwrap();
            assert_eq!(removed, 20);
            assert_eq!(
                change,
                DeskChange {
                    changed: true,
                    validate_access: true,
                }
            );
            assert!(desk.dirty.swap(false, Ordering::Relaxed));

            // Stale generation (replaced desk at pos) refuses even the owner.
            host.level.remove_block_entity(pos);
            host.level.block_entity(pos).of_type(SECURITY_DESK_ID);
            assert_eq!(
                desk.add_trusted_by(&mut host, owner, "OfflineFriend"),
                DeskChange::NONE
            );
            assert_eq!(
                desk.set_security_mode_by(&mut host, owner, SecurityMode::Public),
                DeskChange::NONE
            );
            assert_eq!(desk.toggle_override_by(&mut host, owner), DeskChange::NONE);
            assert!(!desk.dirty.load(Ordering::Relaxed));
            manager::with_manager(|manager| {
                let freq = manager.security_frequency(10).unwrap();
                assert!(freq.trusted().is_empty());
                assert_eq!(security_mode(freq), SecurityMode::Private);
                assert!(freq.is_overridden());
            })
            .unwrap();

            manager::reset();
        });
    }
}
