// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `/mek` itself, with `debug`, `testrules`, `tp` and `tpop` (`CommandMek`, `:33-154`).

use crate::CommandServices;
use crate::lang::CmdLang;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_util::text::OnOff;
use mod_api::{
    Command, CommandInvocation, CommandSource, GameRuleValue, Identifier, PermissionLevel,
    PlayerBodyRef, RegisterCommandsEvent, ServerHost, Text,
};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};

/// The permission level the operator commands need
/// (`MekanismPermissions.nodeOpCommand`'s `Commands.LEVEL_GAMEMASTERS`, level 2).
///
/// `GAP(B10: #992)`: Sunrise exposes numeric [`PermissionLevel`] (`0..=4`) only, not NeoForge's
/// named `PermissionAPI` / `PermissionGatherEvent.Nodes`; `/mek` commands enforce Mekanism's
/// `fallbackLevel` (`Commands.LEVEL_GAMEMASTERS = 2`).
pub const OP_LEVEL: u8 = 2;

/// Enforces [`OP_LEVEL`] (`PermissionLevel::Gamemasters`) inside an executor as defense-in-depth
/// alongside [`Command::op`]. Returns vanilla's translated `command.unknown.command` error without
/// mutating any state when the source lacks permission.
pub(crate) fn require_op(source: &CommandSource) -> Result<(), Box<Text>> {
    if source.permission().level() < OP_LEVEL {
        return Err(Box::new(Text::translate(
            "command.unknown.command",
            Vec::new(),
        )));
    }
    Ok(())
}

/// The tp stack of one player (`CommandMek.tpStack`): the positions `/mek tp` saved, last first.
#[derive(Debug, Default)]
struct TpStack(Vec<[i32; 3]>);

/// `CommandMek.tpStack`: each player's saved positions. Java keeps it in a static map for the
/// process; so does this, and a server stop empties it ([`clear_tp_stacks`]).
static TP_STACKS: LazyLock<Mutex<HashMap<u128, TpStack>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn tp_stacks() -> MutexGuard<'static, HashMap<u128, TpStack>> {
    TP_STACKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Forget every player's saved positions (`CommandMek.tpStack.clear()` at a server stop).
pub fn clear_tp_stacks() {
    tp_stacks().clear();
}

/// Number of saved `/mek tp` positions currently held for `player_uuid`.
pub fn tp_stack_len(player_uuid: u128) -> usize {
    tp_stacks()
        .get(&player_uuid)
        .map_or(0, |stack| stack.0.len())
}

/// The player a command executes as, or vanilla's `permissions.requires.player` failure
/// (`CommandSourceStack.getPlayerOrException`).
pub(crate) fn require_player(command: &CommandInvocation) -> Result<PlayerBodyRef, Box<Text>> {
    command
        .player_body()
        .ok_or_else(|| Box::new(Text::translate("permissions.requires.player", Vec::new())))
}

/// A block position as feedback shows it (`MekanismLang.GENERIC_BLOCK_POS`).
pub(crate) fn block_pos(pos: [i32; 3]) -> Text {
    CmdLang::GenericBlockPos.translate_args(&[
        TextArg::from(pos[0]),
        TextArg::from(pos[1]),
        TextArg::from(pos[2]),
    ])
}

/// Register the whole tree (`CommandMek.register`, `:40-52`).
pub(crate) fn register(
    _host: &mut dyn ServerHost,
    event: &mut RegisterCommandsEvent<'_>,
    services: &CommandServices,
) {
    event
        .commands
        .push(Command::op("mek debug", OP_LEVEL).executes(|host, source, _| debug(host, source)));
    event.commands.push(
        Command::op("mek testrules", OP_LEVEL)
            .executes(|host, source, command| test_rules(host, source, command)),
    );
    event.commands.push(
        Command::op("mek tp <location:vec3>", OP_LEVEL)
            .executes(|host, source, command| tp(host, source, command)),
    );
    event.commands.push(
        Command::op("mek tpop", OP_LEVEL)
            .executes(|host, source, command| tpop(host, source, command)),
    );

    crate::command::build::register(event);
    crate::command::chunk::register(event);
    crate::command::retrogen::register(event);
    crate::command::givegear::register(event);
    crate::command::radiation::register(event, services);
}

/// `/mek debug`: toggle Mekanism's debug mode (`DebugCommand`, `:54-65`).
fn debug(host: &mut dyn ServerHost, source: &CommandSource) -> Result<i32, Box<Text>> {
    require_op(source)?;
    let enabled = !mekanism_api::debug();
    mekanism_api::set_debug(enabled);
    let line = CmdLang::Debug.translate_colored_args(
        EnumColor::Gray,
        &[TextArg::from(
            OnOff::of_colored(enabled, true).text_component(),
        )],
    );
    feedback(host, line, true)?;
    Ok(1)
}

/// `/mek testrules`: the setup a test world needs (`TestRulesCommand`, `:67-94`).
fn test_rules(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    require_op(source)?;
    let Some(dimension) = command.dimension.id(host).map(str::to_owned) else {
        return Err(crate::command::dimension_unnamed());
    };
    let Some(level) = host.level(&dimension) else {
        return Err(crate::command::level_not_open(&dimension));
    };
    for (rule, value) in [
        ("keep_inventory", true),
        ("spawn_mobs", false),
        ("spawn_monsters", false),
        ("spawn_patrols", false),
        ("spawn_phantoms", false),
        ("spawn_wandering_traders", false),
        ("advance_time", false),
        ("advance_weather", false),
        ("mob_griefing", false),
    ] {
        level.set_game_rule(host, rule, GameRuleValue::Bool(value));
    }
    // `level.clockManager().moveToTimeMarker(OVERWORLD, ClockTimeMarkers.NOON)`.
    let noon = Identifier::parse("minecraft:noon").expect("vanilla's noon marker id");
    if let Some(time) = level.clock_marker_time(host, &noon) {
        level.set_clock_time(host, time);
    }
    // Act as if `/weather clear` was run.
    level.set_weather(host, 0, 0, false, false);
    feedback(
        host,
        CmdLang::TestRules.translate_colored(EnumColor::Gray),
        true,
    )?;
    Ok(1)
}

/// `/mek tp <location>`: remember where the player was and teleport them (`TpCommand`, `:96-123`).
fn tp(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    require_op(source)?;
    let player = require_player(command)?;
    let Some(mod_api::CommandArgumentValue::Vec3(target)) = command.argument("location") else {
        return Err(crate::command::missing_argument("location"));
    };
    if !target.iter().all(|coord| coord.is_finite()) {
        return Err(Box::new(Text::translate("command.failed", Vec::new())));
    }
    let Some(origin) = player.entity().block_position(host) else {
        return Err(Box::new(Text::translate(
            "argument.entity.notfound.player",
            Vec::new(),
        )));
    };
    let rotation = player.entity().rotation(host);
    // `player.connection.teleport(x, y, z, yRot, xRot)`.
    if !player.entity().teleport_to(host, *target, rotation) {
        return Err(Box::new(Text::translate("command.failed", Vec::new())));
    }
    tp_stacks().entry(player.uuid()).or_default().0.push(origin);
    let line = CmdLang::Tp.translate_colored_args(
        EnumColor::Gray,
        &[
            TextArg::from(EnumColor::Indigo),
            TextArg::from(block_pos([
                target[0].floor() as i32,
                target[1].floor() as i32,
                target[2].floor() as i32,
            ])),
        ],
    );
    feedback(host, line, true)?;
    Ok(1)
}

/// `/mek tpop`: return to the last position `/mek tp` saved (`TppopCommand`, `:125-153`).
fn tpop(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    require_op(source)?;
    let player = require_player(command)?;
    let Some(last) = tp_stacks()
        .get(&player.uuid())
        .and_then(|stack| stack.0.last().copied())
    else {
        return Err(Box::new(CmdLang::ErrorTpopEmpty.translate()));
    };
    let rotation = player.entity().rotation(host);
    let target = [f64::from(last[0]), f64::from(last[1]), f64::from(last[2])];
    if !player.entity().teleport_to(host, target, rotation) {
        return Err(Box::new(Text::translate("command.failed", Vec::new())));
    }
    let remaining = {
        let mut stacks = tp_stacks();
        let stack = stacks.entry(player.uuid()).or_default();
        let _ = stack.0.pop();
        stack.0.len()
    };
    let line = CmdLang::Tpop.translate_colored_args(
        EnumColor::Gray,
        &[
            TextArg::from(EnumColor::Indigo),
            TextArg::from(block_pos(last)),
            TextArg::from(EnumColor::Indigo),
            TextArg::from(remaining as i32),
        ],
    );
    feedback(host, line, true)?;
    Ok(1)
}

/// `CommandSourceStack.sendSuccess(..., true)`, through the host's feedback service.
pub(crate) fn feedback(
    host: &mut dyn ServerHost,
    line: Text,
    broadcast_to_admins: bool,
) -> Result<(), Box<Text>> {
    host.commands()
        .feedback(line, broadcast_to_admins)
        .map_err(|error| {
            log::error!("mekanism: sending command feedback failed: {error:?}");
            Box::new(Text::translate("command.failed", Vec::new()))
        })
}

/// `CommandSourceStack.sendFailure(...)`, through the host's feedback service.
pub(crate) fn failure(host: &mut dyn ServerHost, line: Text) -> Result<(), Box<Text>> {
    host.commands().failure(line).map_err(|error| {
        log::error!("mekanism: sending command failure failed: {error:?}");
        Box::new(Text::translate("command.failed", Vec::new()))
    })
}

/// A source's permission level, as vanilla's `CommandSourceStack.permissions` gives it.
pub fn permission_of(source: &CommandSource) -> PermissionLevel {
    source.permission()
}
