// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `/mek` and its subcommands (`mekanism.common.command`).

pub mod build;
pub mod chunk;
pub mod givegear;
pub mod mek;
pub mod radiation;
pub mod retrogen;

pub use chunk::{chunk_load, chunk_ticket_level_updated, chunk_unload};

use mod_api::{RegisterCommandsEvent, ServerHost, Text};

/// The failure text for an argument a usage declares but the executor did not receive.
///
/// Brigadier parses the usage's arguments before the executor runs, so this cannot happen for a
/// registered usage; it exists so the executor can answer instead of panicking. Vanilla's
/// `CommandSourceStack.handleCommandException` shows an unexpected failure as `command.failed`
/// ("An unexpected error occurred while trying to execute that command"), so that is the key,
/// and the argument name goes to the log for the developer.
pub(crate) fn missing_argument(name: &str) -> Box<Text> {
    log::warn!("E22: a /mek executor ran without its {name} argument");
    Box::new(Text::translate("command.failed", Vec::new()))
}

/// The failure text for a dimension the command cannot resolve to an open level.
///
/// `CommandSourceStack.getLevel()` always has a level in Java, so this branch is unreachable
/// there; vanilla's `argument.dimension.invalid` ("Unknown dimension '%s'") is the closest key
/// for the level the command's dimension names not being open.
pub(crate) fn level_not_open(dimension: &str) -> Box<Text> {
    Box::new(Text::translate(
        "argument.dimension.invalid",
        vec![Text::literal(dimension.to_owned())],
    ))
}

/// The failure text for a dimension key the game never named; `command.failed`, as for any
/// unexpected failure.
pub(crate) fn dimension_unnamed() -> Box<Text> {
    log::warn!("E22: a /mek command's dimension key has no name");
    Box::new(Text::translate("command.failed", Vec::new()))
}

/// What `/mek` subcommands reach in packages this crate does not hold.
///
/// The root mod builds one in `register_commands` and passes what it has registered: the
/// radiation manager `RadiationPackage::register` returns, and so on. A `None` service leaves
/// that subcommand out of the tree instead of registering one that cannot run.
#[derive(Clone, Default)]
pub struct CommandServices {
    /// `RadiationManager.get()`: the manager owning each level's sources (`mekanism-radiation`).
    pub radiation: Option<mekanism_radiation::manager::SharedRadiationManager>,
}

/// Register every `/mek` usage (`CommandMek.register`, `CommandMek.java:40-52`).
///
/// Call it from `Hooks::register_commands`. The complete current set is registered on each
/// call, as the API asks: `/reload` and a data pack change ask again.
pub fn register(
    host: &mut dyn ServerHost,
    event: &mut RegisterCommandsEvent<'_>,
    services: &CommandServices,
) {
    mek::register(host, event, services);
}

/// Forget the state `/mek` keeps for the running server: the watched chunks and every player's
/// saved `/mek tp` positions.
///
/// `CommandMek.tpStack` and `ChunkCommand.chunkWatchers` are static in Java, so they outlive a
/// world there too; this is the server-stop call that empties them, as `Mekanism.onServerStopped`
/// empties the mod's other caches.
pub fn server_stopped() {
    chunk::clear_watches();
    mek::clear_tp_stacks();
}
