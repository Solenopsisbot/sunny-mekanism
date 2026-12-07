// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism permission nodes and command permission checks
//! (`mekanism.common.base.MekanismPermissions`).
//!
//! Sunrise exposes vanilla's 5-tier [`mod_api::PermissionLevel`] rather than NeoForge's
//! `PermissionGatherEvent.Nodes` / `PermissionAPI` custom-node registry (recorded in
//! `docs/gaps/port-a7.md`). All 24 exact node names and fallback levels are preserved here so
//! security checks and command registration (package E22) use Mekanism's exact semantics today
//! and can bind directly to a future permission-node API without changing callers.

use mod_api::{CommandSource, PermissionLevel, ServerHost};

/// Default resolver rule for a [`PermissionNode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DefaultPermissionResolver {
    /// Granted when the player is an operator (`PlayerList#isOp`, i.e. level `>= Moderators` / OP).
    PlayerIsOp,
    /// Granted when the player satisfies `Commands.LEVEL_GAMEMASTERS` (level `>= Gamemasters`).
    LevelGamemasters,
    /// Granted for any player (`Commands.LEVEL_ALL`).
    LevelAll,
    /// Always true (used by sub-command nodes whose parent command already checked OP level).
    AlwaysTrue,
}

impl DefaultPermissionResolver {
    /// Evaluates this default rule against a player's [`PermissionLevel`].
    pub const fn check_level(self, level: PermissionLevel) -> bool {
        match self {
            Self::PlayerIsOp => !matches!(level, PermissionLevel::All),
            Self::LevelGamemasters => matches!(
                level,
                PermissionLevel::Gamemasters | PermissionLevel::Admins | PermissionLevel::Owners
            ),
            Self::LevelAll | Self::AlwaysTrue => true,
        }
    }
}

/// Named boolean permission node (`net.neoforged.neoforge.server.permission.nodes.PermissionNode<Boolean>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PermissionNode {
    /// Fully qualified node name (`"mekanism.<path>"`).
    pub name: &'static str,
    /// Default resolver when no external permission handler overrides this node.
    pub default_resolver: DefaultPermissionResolver,
}

impl PermissionNode {
    pub const fn new(name: &'static str, default_resolver: DefaultPermissionResolver) -> Self {
        Self {
            name,
            default_resolver,
        }
    }

    /// Evaluates this node for a player with the given [`PermissionLevel`].
    pub const fn check_level(&self, level: PermissionLevel) -> bool {
        self.default_resolver.check_level(level)
    }

    /// Evaluates this node for a player profile on `host` (`PermissionAPI.getPermission` /
    /// `getOfflinePermission` fallback).
    pub fn check_profile(&self, host: &dyn ServerHost, uuid: u128, name: &str) -> bool {
        let level = host.players().profile_permission_level(uuid, name);
        self.check_level(level)
    }
}

/// Pairs a [`PermissionNode`] with a vanilla fallback [`PermissionLevel`] for command predicates
/// (`MekanismPermissions.CommandPermissionNode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandPermissionNode {
    pub node: PermissionNode,
    pub fallback_level: PermissionLevel,
}

impl CommandPermissionNode {
    pub const fn new(node: PermissionNode, fallback_level: PermissionLevel) -> Self {
        Self {
            node,
            fallback_level,
        }
    }

    /// Evaluates whether a command source at `level` meets the fallback permission threshold.
    pub const fn check_fallback_level(&self, level: PermissionLevel) -> bool {
        match self.fallback_level {
            PermissionLevel::All => true,
            PermissionLevel::Moderators => !matches!(level, PermissionLevel::All),
            PermissionLevel::Gamemasters => matches!(
                level,
                PermissionLevel::Gamemasters | PermissionLevel::Admins | PermissionLevel::Owners
            ),
            PermissionLevel::Admins => {
                matches!(level, PermissionLevel::Admins | PermissionLevel::Owners)
            }
            PermissionLevel::Owners => matches!(level, PermissionLevel::Owners),
            _ => false,
        }
    }

    /// Tests whether a [`CommandSource`] may run the command (`CommandPermissionNode#test`).
    pub fn test(&self, source: &CommandSource) -> bool {
        self.check_fallback_level(source.permission())
    }
}

/// All 24 permission nodes declared by `mekanism.common.base.MekanismPermissions`.
pub struct MekanismPermissions;

impl MekanismPermissions {
    pub const BYPASS_SECURITY: PermissionNode = PermissionNode::new(
        "mekanism.bypass_security",
        DefaultPermissionResolver::PlayerIsOp,
    );

    // Commands
    pub const COMMAND: CommandPermissionNode = CommandPermissionNode::new(
        PermissionNode::new("mekanism.command", DefaultPermissionResolver::LevelAll),
        PermissionLevel::All,
    );

    pub const COMMAND_BUILD: CommandPermissionNode = Self::op_command("mekanism.command.build");
    pub const COMMAND_BUILD_REMOVE: CommandPermissionNode =
        Self::sub_command("mekanism.command.build.remove", Self::COMMAND_BUILD);

    pub const COMMAND_CHUNK: CommandPermissionNode = Self::op_command("mekanism.command.chunk");
    pub const COMMAND_CHUNK_CLEAR: CommandPermissionNode =
        Self::sub_command("mekanism.command.chunk.clear", Self::COMMAND_CHUNK);
    pub const COMMAND_CHUNK_FLUSH: CommandPermissionNode =
        Self::sub_command("mekanism.command.chunk.flush", Self::COMMAND_CHUNK);
    pub const COMMAND_CHUNK_UNWATCH: CommandPermissionNode =
        Self::sub_command("mekanism.command.chunk.unwatch", Self::COMMAND_CHUNK);
    pub const COMMAND_CHUNK_WATCH: CommandPermissionNode =
        Self::sub_command("mekanism.command.chunk.watch", Self::COMMAND_CHUNK);

    pub const COMMAND_DEBUG: CommandPermissionNode = Self::op_command("mekanism.command.debug");
    pub const COMMAND_FORCE_RETROGEN: CommandPermissionNode =
        Self::op_command("mekanism.command.force_retrogen");

    pub const COMMAND_GIVE_GEAR: CommandPermissionNode =
        Self::op_command("mekanism.command.give_gear");
    pub const COMMAND_GIVE_GEAR_OTHERS: CommandPermissionNode =
        Self::sub_command("mekanism.command.give_gear.others", Self::COMMAND_GIVE_GEAR);

    pub const COMMAND_RADIATION: CommandPermissionNode =
        Self::op_command("mekanism.command.radiation");
    pub const COMMAND_RADIATION_ADD: CommandPermissionNode =
        Self::sub_command("mekanism.command.radiation.add", Self::COMMAND_RADIATION);
    pub const COMMAND_RADIATION_ADD_ENTITY: CommandPermissionNode = Self::sub_command(
        "mekanism.command.radiation.add_entity",
        Self::COMMAND_RADIATION,
    );
    pub const COMMAND_RADIATION_ADD_ENTITY_OTHERS: CommandPermissionNode = Self::sub_command(
        "mekanism.command.radiation.add_entity.others",
        Self::COMMAND_RADIATION_ADD_ENTITY,
    );
    pub const COMMAND_RADIATION_GET: CommandPermissionNode =
        Self::sub_command("mekanism.command.radiation.get", Self::COMMAND_RADIATION);
    pub const COMMAND_RADIATION_HEAL: CommandPermissionNode =
        Self::sub_command("mekanism.command.radiation.heal", Self::COMMAND_RADIATION);
    pub const COMMAND_RADIATION_HEAL_OTHERS: CommandPermissionNode = Self::sub_command(
        "mekanism.command.radiation.heal.others",
        Self::COMMAND_RADIATION_HEAL,
    );
    pub const COMMAND_RADIATION_REDUCE: CommandPermissionNode =
        Self::sub_command("mekanism.command.radiation.reduce", Self::COMMAND_RADIATION);
    pub const COMMAND_RADIATION_REDUCE_OTHERS: CommandPermissionNode = Self::sub_command(
        "mekanism.command.radiation.reduce.others",
        Self::COMMAND_RADIATION_REDUCE,
    );
    pub const COMMAND_RADIATION_REMOVE_ALL: CommandPermissionNode = Self::sub_command(
        "mekanism.command.radiation.remove.all",
        Self::COMMAND_RADIATION,
    );

    pub const COMMAND_TEST_RULES: CommandPermissionNode =
        Self::op_command("mekanism.command.test_rules");
    pub const COMMAND_TP: CommandPermissionNode = Self::op_command("mekanism.command.tp");
    pub const COMMAND_TP_POP: CommandPermissionNode = Self::op_command("mekanism.command.tp_pop");

    /// All 26 registered permission nodes in upstream declaration order (`NODES_TO_REGISTER`).
    pub const ALL_NODES: [PermissionNode; 26] = [
        Self::BYPASS_SECURITY,
        Self::COMMAND.node,
        Self::COMMAND_BUILD.node,
        Self::COMMAND_BUILD_REMOVE.node,
        Self::COMMAND_CHUNK.node,
        Self::COMMAND_CHUNK_CLEAR.node,
        Self::COMMAND_CHUNK_FLUSH.node,
        Self::COMMAND_CHUNK_UNWATCH.node,
        Self::COMMAND_CHUNK_WATCH.node,
        Self::COMMAND_DEBUG.node,
        Self::COMMAND_FORCE_RETROGEN.node,
        Self::COMMAND_GIVE_GEAR.node,
        Self::COMMAND_GIVE_GEAR_OTHERS.node,
        Self::COMMAND_RADIATION.node,
        Self::COMMAND_RADIATION_ADD.node,
        Self::COMMAND_RADIATION_ADD_ENTITY.node,
        Self::COMMAND_RADIATION_ADD_ENTITY_OTHERS.node,
        Self::COMMAND_RADIATION_GET.node,
        Self::COMMAND_RADIATION_HEAL.node,
        Self::COMMAND_RADIATION_HEAL_OTHERS.node,
        Self::COMMAND_RADIATION_REDUCE.node,
        Self::COMMAND_RADIATION_REDUCE_OTHERS.node,
        Self::COMMAND_RADIATION_REMOVE_ALL.node,
        Self::COMMAND_TEST_RULES.node,
        Self::COMMAND_TP.node,
        Self::COMMAND_TP_POP.node,
    ];

    const fn op_command(full_name: &'static str) -> CommandPermissionNode {
        CommandPermissionNode::new(
            PermissionNode::new(full_name, DefaultPermissionResolver::LevelGamemasters),
            PermissionLevel::Gamemasters,
        )
    }

    const fn sub_command(
        full_name: &'static str,
        parent: CommandPermissionNode,
    ) -> CommandPermissionNode {
        CommandPermissionNode::new(
            PermissionNode::new(full_name, DefaultPermissionResolver::AlwaysTrue),
            parent.fallback_level,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_permission_nodes_have_exact_unique_names() {
        assert_eq!(MekanismPermissions::ALL_NODES.len(), 26);
        let mut seen = HashSet::new();
        for node in MekanismPermissions::ALL_NODES {
            assert!(
                node.name.starts_with("mekanism."),
                "unexpected prefix: {}",
                node.name
            );
            assert!(seen.insert(node.name), "duplicate node: {}", node.name);
        }
        assert_eq!(
            MekanismPermissions::COMMAND_RADIATION_REMOVE_ALL.node.name,
            "mekanism.command.radiation.remove.all"
        );
        assert_eq!(
            MekanismPermissions::COMMAND_RADIATION_ADD_ENTITY_OTHERS
                .node
                .name,
            "mekanism.command.radiation.add_entity.others"
        );
    }

    #[test]
    fn permission_fallback_levels_match_vanilla_command_levels() {
        assert!(MekanismPermissions::COMMAND.check_fallback_level(PermissionLevel::All));
        assert!(!MekanismPermissions::COMMAND_BUILD.check_fallback_level(PermissionLevel::All));
        assert!(
            !MekanismPermissions::COMMAND_BUILD.check_fallback_level(PermissionLevel::Moderators)
        );
        assert!(
            MekanismPermissions::COMMAND_BUILD.check_fallback_level(PermissionLevel::Gamemasters)
        );
        assert!(MekanismPermissions::COMMAND_BUILD.check_fallback_level(PermissionLevel::Owners));
        assert!(!MekanismPermissions::BYPASS_SECURITY.check_level(PermissionLevel::All));
        assert!(MekanismPermissions::BYPASS_SECURITY.check_level(PermissionLevel::Moderators));
    }
}
