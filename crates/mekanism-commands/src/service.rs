// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismAccess` (`mekanism.common.service`) and server-lifecycle command dispatch helpers.
//!
//! Java registers `MekanismAccess` with `ServiceLoader`; a native mod has no service loader, so
//! the access object is a plain value the mod keeps. JEI and EMI helpers remain optional B12
//! integrations (`AccessError::NotLoaded`). The four ingredient creators live in
//! `mekanism-recipes` (no crate edge from `mekanism-commands` yet), so [`MekanismAccess`] answers
//! [`AccessError::Unported`] until the coordinator wires that edge.
//!
//! [`CommandLifecycleService`] pairs command registration (`Hooks::register_commands`),
//! permission-gated execution matching Sunrise's Brigadier dispatcher, and server-stop state
//! reset (`Hooks::server_stopped`), together with the explicit `GAP(B10: #992)` refusal for
//! NeoForge's named permission node API (`MekanismPermissions`).

use crate::CommandServices;
use mod_api::__private::split_command_registration;
use mod_api::{
    CommandInvocation, CommandRegistration, CommandSource, Identifier, ServerHost, Text,
};

/// Typed `GAP(B10: #992)` refusal for NeoForge's named permission node API
/// (`MekanismPermissions.java:22-129`, `PermissionGatherEvent.Nodes`, `PermissionAPI`).
///
/// Sunrise exposes numeric [`mod_api::PermissionLevel`] (`0..=4`) only; `/mek` commands enforce
/// Mekanism's `fallbackLevel` (`Commands.LEVEL_GAMEMASTERS = 2`) and refuse named permission
/// queries explicitly rather than fabricating a permission-node backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PermissionPlatformGap {
    /// `GAP(B10: #992)`: Sunrise has no `PermissionGatherEvent.Nodes` / `PermissionAPI` surface.
    NamedPermissionNodesUnavailable,
}

impl std::fmt::Display for PermissionPlatformGap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NamedPermissionNodesUnavailable => write!(
                f,
                "GAP(B10/#992): Sunrise exposes numeric PermissionLevel (0..=4) only; \
                 named permission nodes (PermissionGatherEvent.Nodes / PermissionAPI) are unavailable"
            ),
        }
    }
}

impl std::error::Error for PermissionPlatformGap {}

/// Explicit `GAP(B10: #992)` refusal when a caller requests NeoForge's named permission node API.
pub const fn require_named_permission_nodes() -> Result<(), PermissionPlatformGap> {
    // GAP(B10: #992): Sunrise has no named permission-node registrar or lookup API.
    Err(PermissionPlatformGap::NamedPermissionNodesUnavailable)
}

/// Dispatches one registered command through Sunrise's permission level check before running its
/// executor, matching Brigadier's `command.unknown.command` refusal when
/// `source.permission().level() < command.level`.
pub fn execute_registered(
    host: &mut dyn ServerHost,
    registration: CommandRegistration,
    source: &CommandSource,
    invocation: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    let (command, executor) = split_command_registration(registration);
    if source.permission().level() < command.level {
        return Err(Box::new(Text::translate(
            "command.unknown.command",
            Vec::new(),
        )));
    }
    executor(host, source, invocation)
}

/// Lifecycle controller for `/mek` command registration and server-stop cleanup.
///
/// Holds the current [`CommandServices`] snapshot, builds the full command tree on
/// `Hooks::register_commands` (including `/reload` rebuilds), and clears per-server command state
/// (`/mek chunk` watches and `/mek tp` stacks) on `Hooks::server_stopped`.
#[derive(Clone, Default)]
pub struct CommandLifecycleService {
    services: CommandServices,
}

impl CommandLifecycleService {
    /// Creates a command service bound to `services`.
    pub fn new(services: CommandServices) -> Self {
        Self { services }
    }

    /// Returns the active command services.
    pub fn services(&self) -> &CommandServices {
        &self.services
    }

    /// Registers Mekanism's full `/mek` command tree into `event`.
    pub fn register_commands(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::RegisterCommandsEvent<'_>,
    ) {
        crate::command::register(host, event, &self.services);
    }

    /// Resets per-server command state when the server stops (`Mekanism.serverStopped`).
    pub fn server_stopped(&self) {
        crate::command::server_stopped();
    }
}

/// Finds the last registered usage matching `usage` (matching Brigadier's `CommandNode.addChild`
/// replacement order) and executes it with Sunrise's permission-level enforcement.
pub fn execute_usage_from(
    host: &mut dyn ServerHost,
    registrations: Vec<CommandRegistration>,
    usage: &str,
    source: &CommandSource,
    invocation: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    let found = registrations.into_iter().rev().find_map(|reg| {
        let (cmd, exec) = split_command_registration(reg);
        (cmd.usage == usage).then_some((cmd, exec))
    });
    let Some((command, executor)) = found else {
        return Err(Box::new(Text::translate(
            "command.unknown.command",
            Vec::new(),
        )));
    };
    if source.permission().level() < command.level {
        return Err(Box::new(Text::translate(
            "command.unknown.command",
            Vec::new(),
        )));
    }
    executor(host, source, invocation)
}

/// Why a service could not be handed out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccessError {
    /// The integration mod is not installed (`Mekanism.hooks.jei.assertLoaded`'s failure).
    NotLoaded,
    /// The ingredient creators of the recipe package are not ported yet.
    Unported,
}

impl std::fmt::Display for AccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotLoaded => "the integration mod has not loaded",
            Self::Unported => "this part of Mekanism's API is not ported yet",
        })
    }
}

impl std::error::Error for AccessError {}

/// Mekanism's API access (`IMekanismAccess`), one instance per mod (`IMekanismAccess.INSTANCE`).
#[derive(Clone, Debug, Default)]
pub struct MekanismAccess {
    jei: Option<()>,
    emi: Option<()>,
}

impl MekanismAccess {
    /// A new access object with no integration loaded.
    pub fn new() -> Self {
        Self::default()
    }

    /// The integration installed this process, if it declared itself.
    ///
    /// Java looks the helper up through `MekanismAPI.getOptionalService`; a port of JEI (F5) or
    /// EMI (F6) registers itself here once it exists.
    pub fn set_loaded(&mut self, integration: Integration) {
        match integration {
            Integration::Jei => self.jei = Some(()),
            Integration::Emi => self.emi = Some(()),
        }
    }

    /// The JEI helper (`IMekanismAccess#jeiHelper`), which also asserts JEI is installed
    /// (`Mekanism.hooks.jei.assertLoaded`).
    pub fn jei_helper(&self) -> Result<(), AccessError> {
        self.jei.ok_or(AccessError::NotLoaded)
    }

    /// The EMI helper (`IMekanismAccess#emiHelper`), which also asserts EMI is installed
    /// (`Mekanism.hooks.emi.assertLoaded`).
    pub fn emi_helper(&self) -> Result<(), AccessError> {
        self.emi.ok_or(AccessError::NotLoaded)
    }

    /// `IMekanismAccess#itemStackIngredientCreator` (package B7).
    pub fn item_stack_ingredient_creator(&self) -> Result<(), AccessError> {
        Err(AccessError::Unported)
    }

    /// `IMekanismAccess#fluidStackIngredientCreator` (package B7).
    pub fn fluid_stack_ingredient_creator(&self) -> Result<(), AccessError> {
        Err(AccessError::Unported)
    }

    /// `IMekanismAccess#chemicalStackIngredientCreator` (package B7).
    pub fn chemical_stack_ingredient_creator(&self) -> Result<(), AccessError> {
        Err(AccessError::Unported)
    }

    /// `IMekanismAccess#chemicalIngredientCreator` (package B7).
    pub fn chemical_ingredient_creator(&self) -> Result<(), AccessError> {
        Err(AccessError::Unported)
    }
}

/// The recipe-viewer integrations whose helpers the API hands out
/// (`MekanismAPI.getOptionalService`'s implementors).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Integration {
    /// Just Enough Items (package F5).
    Jei,
    /// EMI (package F6).
    Emi,
}

impl Integration {
    /// The mod id that provides this integration (`Mekanism.hooks.jei`/`emi`).
    pub const fn mod_id(self) -> &'static str {
        match self {
            Self::Jei => "jei",
            Self::Emi => "emi",
        }
    }

    /// The id as the API would name it in an error.
    pub fn identifier(self) -> Identifier {
        Identifier::parse(self.mod_id()).expect("integration mod ids are valid identifiers")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_access_object_has_no_integration_loaded() {
        let access = MekanismAccess::new();
        assert_eq!(access.jei_helper(), Err(AccessError::NotLoaded));
        assert_eq!(access.emi_helper(), Err(AccessError::NotLoaded));
    }

    #[test]
    fn an_integration_that_declared_itself_is_handed_out_and_only_its_own() {
        let mut access = MekanismAccess::new();
        access.set_loaded(Integration::Jei);
        assert_eq!(access.jei_helper(), Ok(()));
        assert_eq!(access.emi_helper(), Err(AccessError::NotLoaded));
    }

    #[test]
    fn the_ingredient_creators_are_named_but_unported() {
        let access = MekanismAccess::new();
        assert_eq!(
            access.item_stack_ingredient_creator(),
            Err(AccessError::Unported)
        );
        assert_eq!(
            access.chemical_ingredient_creator(),
            Err(AccessError::Unported)
        );
        assert_eq!(Integration::Jei.mod_id(), "jei");
        assert_eq!(Integration::Emi.mod_id(), "emi");
    }

    #[test]
    fn b10_named_permission_nodes_report_typed_refusal() {
        assert_eq!(
            require_named_permission_nodes(),
            Err(PermissionPlatformGap::NamedPermissionNodesUnavailable)
        );
        assert!(
            PermissionPlatformGap::NamedPermissionNodesUnavailable
                .to_string()
                .contains("#992")
        );
    }

    #[test]
    fn command_lifecycle_service_enforces_op_permission_and_clears_state_on_stop() {
        use mod_api::testing::{FakeHost, with_mods};
        use mod_api::{Command, Hooks, ModEntry, Mods, PermissionLevel, RegisterCommandsEvent};

        struct CommandTestMod(CommandLifecycleService);
        #[mod_api::__subscriptions]
        impl Hooks for CommandTestMod {
            fn register_commands(
                &self,
                host: &mut dyn ServerHost,
                event: &mut RegisterCommandsEvent<'_>,
            ) {
                self.0.register_commands(host, event);
            }
        }

        let service = CommandLifecycleService::new(CommandServices::default());
        let mods: Mods = vec![ModEntry::new(
            "mekanism",
            Box::new(CommandTestMod(service.clone())),
        )]
        .into();
        with_mods(mods, || {
            let mut host = FakeHost::new();
            let dim = host.level.level().dimension();
            let mut answered = Vec::new();
            mod_api::dispatch_register_commands(&mut host, &mut answered);
            let regs: Vec<_> = answered.into_iter().map(|a| a.answer).collect();

            // Non-op (level 0 and level 1) refused with translated `command.unknown.command`
            // without toggling debug mode or adding any feedback.
            let before_debug = mekanism_api::debug();
            let low_source = CommandSource::Console {
                permission: PermissionLevel::Moderators,
            };
            let inv = CommandInvocation::new(
                vec!["mek".into(), "debug".into()],
                Vec::new(),
                dim,
                [0.0, 64.0, 0.0],
                [0.0, 0.0],
            );
            let err = execute_usage_from(&mut host, regs, "mek debug", &low_source, &inv)
                .expect_err("moderator must be refused OP_LEVEL=2 command");
            assert_eq!(*err, Text::translate("command.unknown.command", Vec::new()));
            assert_eq!(mekanism_api::debug(), before_debug);
            assert!(host.commands.feedback.is_empty());

            // Direct `execute_registered` also refuses low permission before running closure.
            let called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = std::sync::Arc::clone(&called);
            let reg = Command::op("mek test", 2).executes(move |_, _, _| {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(1)
            });
            let err = execute_registered(&mut host, reg, &low_source, &inv)
                .expect_err("low permission refused");
            assert_eq!(*err, Text::translate("command.unknown.command", Vec::new()));
            assert!(!called.load(std::sync::atomic::Ordering::SeqCst));

            // Server stop clears watches and tp stacks cleanly.
            service.server_stopped();
            assert_eq!(crate::command::chunk::watch_count(), 0);
        });
    }
}
