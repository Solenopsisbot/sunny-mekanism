// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `/mek chunk`: watch a chunk's load, unload and ticket level (`ChunkCommand`, `:32-212`).
//!
//! Java subscribes this class to `ChunkEvent.Load`, `ChunkEvent.Unload` and
//! `ChunkTicketLevelUpdatedEvent`. The mod forwards those hooks to [`chunk_load`],
//! [`chunk_unload`] and [`chunk_ticket_level_updated`]; each tells every player of the level when
//! a watched chunk changes, as `handleChunkEvent` and `onTicketLevelChange` do.

use crate::command::mek::{OP_LEVEL, failure, feedback, require_op};
use crate::lang::CmdLang;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mod_api::{
    ChunkRef, ChunkTicketLevel, Command, CommandArgumentValue, CommandInvocation, CommandSource,
    LevelRef, RegisterCommandsEvent, ServerHost, Text,
};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};

/// One watched chunk (`ChunkCommand.ChunkWatchSettings`): the name a player gave it, if any, and
/// its column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkWatchSettings {
    /// The optional name (`@Nullable String name`), `None` for the unnamed setting.
    pub name: Option<String>,
    /// The chunk's column (`ChunkPos`), in chunks.
    pub pos: [i32; 2],
}

impl ChunkWatchSettings {
    /// The setting a `/mek chunk watch` command creates (`ChunkWatchSettings`'s constructor,
    /// `:192-194`).
    pub fn new(name: Option<&str>, pos: [i32; 2]) -> Self {
        Self {
            name: name.map(str::to_owned),
            pos,
        }
    }

    /// The watch/unwatch/load/unload feedback (`translate(LangData)`).
    pub fn translate(&self, unnamed: CmdLang, named: CmdLang) -> Text {
        let position = with_comma(self.pos);
        match &self.name {
            None => unnamed.translate_colored_args(
                EnumColor::Gray,
                &[TextArg::from(EnumColor::Indigo), TextArg::from(position)],
            ),
            Some(name) => named.translate_colored_args(
                EnumColor::Gray,
                &[
                    TextArg::from(EnumColor::Indigo),
                    TextArg::from(Text::literal(name.clone())),
                    TextArg::from(EnumColor::Indigo),
                    TextArg::from(position),
                ],
            ),
        }
    }

    /// The ticket-level feedback (`translateTicketLevel`).
    pub fn translate_ticket_level(
        &self,
        old_level: ChunkTicketLevel,
        new_level: ChunkTicketLevel,
    ) -> Text {
        let position = with_comma(self.pos);
        match &self.name {
            None => CmdLang::ChunkTicketLevelChanged.translate_colored_args(
                EnumColor::Gray,
                &[
                    TextArg::from(EnumColor::Indigo),
                    TextArg::from(position),
                    TextArg::from(EnumColor::Indigo),
                    TextArg::from(ticket_level(old_level)),
                    TextArg::from(EnumColor::Indigo),
                    TextArg::from(ticket_level(new_level)),
                ],
            ),
            Some(name) => CmdLang::ChunkTicketLevelChangedNamed.translate_colored_args(
                EnumColor::Gray,
                &[
                    TextArg::from(EnumColor::Indigo),
                    TextArg::from(Text::literal(name.clone())),
                    TextArg::from(EnumColor::Indigo),
                    TextArg::from(position),
                    TextArg::from(EnumColor::Indigo),
                    TextArg::from(ticket_level(old_level)),
                    TextArg::from(EnumColor::Indigo),
                    TextArg::from(ticket_level(new_level)),
                ],
            ),
        }
    }
}

fn ticket_level(level: ChunkTicketLevel) -> Text {
    match level.level() {
        Some(level) => Text::literal(level.to_string()),
        None => Text::translate("argument.pos.unloaded", Vec::new()),
    }
}

/// The chunk a block position is in (`ChunkPos.containing`): `x >> 4`, `z >> 4`.
fn chunk_of(block: [i32; 3]) -> [i32; 2] {
    [block[0] >> 4, block[2] >> 4]
}

/// `BlockPos.containing(source.getPosition())`: the execution position's block.
fn source_block(command: &CommandInvocation) -> [i32; 3] {
    [
        command.position[0].floor() as i32,
        command.position[1].floor() as i32,
        command.position[2].floor() as i32,
    ]
}

/// `MekanismLang.GENERIC_WITH_COMMA.translate(x, z)`.
fn with_comma(pos: [i32; 2]) -> Text {
    CmdLang::GenericWithComma.translate_args(&[TextArg::from(pos[0]), TextArg::from(pos[1])])
}

/// The watched chunks by chunk position (`ChunkCommand.chunkWatchers`). Java keeps it in a
/// static map for the process, so a watch outlives a world; `/mek chunk clear` empties it.
static WATCHERS: LazyLock<Mutex<HashMap<[i32; 2], ChunkWatchSettings>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn watchers() -> MutexGuard<'static, HashMap<[i32; 2], ChunkWatchSettings>> {
    WATCHERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Drop every watch (`chunkWatchers.clear()`), for a test or a server stop.
pub fn clear_watches() -> usize {
    let mut watchers = watchers();
    let count = watchers.len();
    watchers.clear();
    count
}

/// Whether chunk `pos` is currently in the `/mek chunk watch` list.
pub fn is_watching(pos: [i32; 2]) -> bool {
    watchers().contains_key(&pos)
}

/// Number of chunks currently in the `/mek chunk watch` list.
pub fn watch_count() -> usize {
    watchers().len()
}

/// Register `chunk`, `chunk watch`, `chunk unwatch`, `chunk clear` and `chunk flush`
/// (`ChunkCommand.register`, `:47-55`).
pub(crate) fn register(event: &mut RegisterCommandsEvent<'_>) {
    // `watch`, `watch <pos>`, `watch <pos> <name>` and `watch <name>` all run the same body, which
    // reads the arguments that are present; a later usage's executor replaces the earlier one at
    // the shared `watch` node, as Brigadier's `addChild` does.
    for usage in [
        "mek chunk watch",
        "mek chunk watch [pos:column_pos] [name:word]",
        "mek chunk watch [name:word]",
    ] {
        event
            .commands
            .push(Command::op(usage, OP_LEVEL).executes(watch_command));
    }
    for usage in ["mek chunk unwatch", "mek chunk unwatch [pos:column_pos]"] {
        event
            .commands
            .push(Command::op(usage, OP_LEVEL).executes(unwatch_command));
    }
    event.commands.push(
        Command::op("mek chunk clear", OP_LEVEL)
            .executes(|host, source, _| clear_command(host, source)),
    );
    event
        .commands
        .push(Command::op("mek chunk flush", OP_LEVEL).executes(flush_command));
}

/// `/mek chunk watch [<pos>] [<name>]` (`WatchCommand.watch`, `:74-86`).
fn watch_command(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    require_op(source)?;
    let pos = match command.argument("pos") {
        Some(CommandArgumentValue::ColumnPos([x, z])) => [*x, *z],
        _ => chunk_of(source_block(command)),
    };
    let name = match command.argument("name") {
        Some(CommandArgumentValue::String(name)) => Some(name.as_str()),
        _ => None,
    };
    let settings = ChunkWatchSettings::new(name, pos);
    let line = settings.translate(CmdLang::ChunkWatch, CmdLang::ChunkWatchNamed);
    watchers().insert(pos, settings);
    feedback(host, line, true)?;
    Ok(1)
}

/// `/mek chunk unwatch [<pos>]` (`UnwatchCommand`, `:89-113`).
fn unwatch_command(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    require_op(source)?;
    let pos = match command.argument("pos") {
        Some(CommandArgumentValue::ColumnPos([x, z])) => [*x, *z],
        _ => chunk_of(source_block(command)),
    };
    let Some(settings) = watchers().remove(&pos) else {
        let not_watched =
            CmdLang::ErrorNotWatched.translate_args(&[TextArg::from(with_comma(pos))]);
        failure(host, not_watched)?;
        return Ok(0);
    };
    let line = settings.translate(CmdLang::ChunkUnwatch, CmdLang::ChunkUnwatchNamed);
    feedback(host, line, true)?;
    Ok(1)
}

/// `/mek chunk clear` (`ClearCommand`, `:115-127`).
fn clear_command(host: &mut dyn ServerHost, source: &CommandSource) -> Result<i32, Box<Text>> {
    require_op(source)?;
    let count = clear_watches();
    let line = CmdLang::ChunkClear.translate_colored_args(
        EnumColor::Gray,
        &[
            TextArg::from(EnumColor::Indigo),
            TextArg::from(count as i32),
        ],
    );
    feedback(host, line, true)?;
    Ok(1)
}

/// `/mek chunk flush` (`FlushCommand`, `:129-145`).
fn flush_command(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    command: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    require_op(source)?;
    let dimension = command
        .dimension
        .id(host)
        .ok_or_else(crate::command::dimension_unnamed)?;
    let level = host
        .level(dimension)
        .ok_or_else(|| crate::command::level_not_open(dimension))?;
    let dropped = level.unload_unneeded_chunks(host).map_err(|error| {
        log::warn!("Could not flush chunks: {error:?}");
        Box::new(Text::translate("command.failed", Vec::new()))
    })?;
    let line = CmdLang::ChunkFlush.translate_colored_args(
        EnumColor::Gray,
        &[
            TextArg::from(EnumColor::Indigo),
            TextArg::from(i64::from(dropped)),
        ],
    );
    feedback(host, line, true)?;
    Ok(1)
}

/// `ChunkEvent.Load`: tell the level of a watched chunk that it loaded (`onChunkLoad`, `:147-150`).
pub fn chunk_load(host: &mut dyn ServerHost, dimension: &str, chunk: [i32; 2], _new: bool) {
    tell_level(
        host,
        dimension,
        chunk,
        CmdLang::ChunkLoaded,
        CmdLang::ChunkLoadedNamed,
    );
}

/// `ChunkEvent.Unload`: tell the level of a watched chunk that it unloaded (`onChunkUnload`,
/// `:152-155`).
pub fn chunk_unload(host: &mut dyn ServerHost, dimension: &str, chunk: [i32; 2]) {
    tell_level(
        host,
        dimension,
        chunk,
        CmdLang::ChunkUnloaded,
        CmdLang::ChunkUnloadedNamed,
    );
}

/// `ChunkTicketLevelUpdatedEvent`: tell the level of a watched chunk its ticket level changed
/// (`onTicketLevelChange`, `:157-169`).
pub fn chunk_ticket_level_updated(
    host: &mut dyn ServerHost,
    chunk: ChunkRef,
    old: ChunkTicketLevel,
    new: ChunkTicketLevel,
) {
    let Some(settings) = watchers().get(&chunk.pos()).cloned() else {
        return;
    };
    let line = settings.translate_ticket_level(old, new);
    let level = chunk.level();
    tell_players(host, level, line);
}

fn tell_level(
    host: &mut dyn ServerHost,
    dimension: &str,
    chunk: [i32; 2],
    unnamed: CmdLang,
    named: CmdLang,
) {
    let Some(settings) = watchers().get(&chunk).cloned() else {
        return;
    };
    let Some(level) = host.level(dimension) else {
        return;
    };
    let line = settings.translate(unnamed, named);
    tell_players(host, level, line);
}

/// `player.sendSystemMessage(message)` for every player in the level (`level.players()`).
fn tell_players(host: &mut dyn ServerHost, level: LevelRef, line: Text) {
    let players = host.players().server_players();
    for player in players {
        if player.entity().level(host) == Some(level)
            && let Err(error) = player.tell(host, line.clone())
        {
            log::error!("mekanism: send chunk tracking message to {player:?}: {error:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watch_setting_reports_the_chunk_it_watches() {
        let settings = ChunkWatchSettings::new(None, [12, -7]);
        assert_eq!(settings.pos, [12, -7]);
        assert_eq!(settings.name, None);
    }

    #[test]
    fn a_named_watch_and_an_unnamed_one_use_different_language_keys() {
        let named = ChunkWatchSettings::new(Some("spawn"), [0, 0]);
        let unnamed = ChunkWatchSettings::new(None, [0, 0]);
        assert_eq!(named.name.as_deref(), Some("spawn"));
        assert_eq!(unnamed.name, None);
        let named_line = named.translate(CmdLang::ChunkWatch, CmdLang::ChunkWatchNamed);
        let unnamed_line = unnamed.translate(CmdLang::ChunkWatch, CmdLang::ChunkWatchNamed);
        assert!(
            format!("{named_line:?}").contains("chunk.watch.named"),
            "a named watch uses COMMAND_CHUNK_WATCH_NAMED"
        );
        assert!(
            !format!("{unnamed_line:?}").contains("chunk.watch.named"),
            "an unnamed watch uses COMMAND_CHUNK_WATCH"
        );
    }

    #[test]
    fn a_ticket_level_change_prints_the_numbers_a_ticket_level_reports() {
        let settings = ChunkWatchSettings::new(None, [3, 4]);
        let line = settings
            .translate_ticket_level(ChunkTicketLevel::Loaded(31), ChunkTicketLevel::Loaded(33));
        let debug = format!("{line:?}");
        assert!(debug.contains("ticket_level_changed"));
        assert!(debug.contains("31"));
        assert!(debug.contains("33"));
        let unloaded = settings
            .translate_ticket_level(ChunkTicketLevel::Loaded(33), ChunkTicketLevel::Unloaded);
        assert!(format!("{unloaded:?}").contains("unloaded"));
    }
}
