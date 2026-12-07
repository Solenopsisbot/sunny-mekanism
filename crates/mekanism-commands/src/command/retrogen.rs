// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `/mek retrogen`: queue chunks for ore regeneration (`ForceRetrogenCommand`, `:23-79`).

use crate::command::mek::{OP_LEVEL, feedback};
use crate::lang::CmdLang;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mekanism_config::MekanismConfig;
use mekanism_worldgen::world::retrogen::{check_replay, enqueue};
use mod_api::{
    ChunkPos, Command, CommandArgumentValue, CommandInvocation, CommandSource,
    RegisterCommandsEvent, ServerHost, Text,
};

/// The largest block coordinate a level holds (`Level.MAX_LEVEL_SIZE`, 29_999_984): beyond it
/// `BlockPosArgument.ERROR_OUT_OF_WORLD` refuses the position (`:53-55`).
pub const MAX_LEVEL_SIZE: i32 = 29_999_984;

/// Register `retrogen`, `retrogen <from>` and `retrogen <from> <to>` (`:28-42`).
pub(crate) fn register(event: &mut RegisterCommandsEvent<'_>) {
    for usage in [
        "mek retrogen",
        "mek retrogen [from:column_pos]",
        "mek retrogen [from:column_pos] [to:column_pos]",
    ] {
        event.commands.push(
            Command::op(usage, OP_LEVEL)
                .executes(|host, source, command| add_chunks_to_regen(host, source, command)),
        );
    }
}

/// A column of blocks, as `ColumnPos` holds it (`ColumnPos(x, z)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnPos {
    /// The column's `x`.
    pub x: i32,
    /// The column's `z`.
    pub z: i32,
}

impl ColumnPos {
    /// The column at block `x` and `z`.
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }
}

/// `addChunksToRegen`: queue every loaded chunk between two columns (`:44-78`).
fn add_chunks_to_regen(
    host: &mut dyn ServerHost,
    _source: &CommandSource,
    command: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    if !MekanismConfig::world().enable_regeneration.get_or_default() {
        return Err(Box::new(CmdLang::ErrorRetrogenDisabled.translate()));
    }
    let start = match command.argument("from") {
        Some(CommandArgumentValue::ColumnPos([x, z])) => ColumnPos::new(*x, *z),
        Some(_) => return Err(crate::command::missing_argument("from")),
        None => ColumnPos::new(
            command.position[0].floor() as i32,
            command.position[2].floor() as i32,
        ),
    };
    let end = match command.argument("to") {
        Some(CommandArgumentValue::ColumnPos([x, z])) => ColumnPos::new(*x, *z),
        Some(_) => return Err(crate::command::missing_argument("to")),
        None => start,
    };
    let range = chunk_range(start, end)
        .ok_or_else(|| Box::new(Text::translate("argument.pos.outofworld", Vec::new())))?;
    let Some(dimension) = command.dimension.id(&*host).map(str::to_owned) else {
        return Err(crate::command::dimension_unnamed());
    };
    let Some(level) = host.level(&dimension) else {
        return Err(crate::command::level_not_open(&dimension));
    };
    check_replay().map_err(|error| {
        log::warn!("Mekanism retrogen refused in {dimension}: {error:?}");
        Box::new(Text::translate("command.failed", Vec::new()))
    })?;
    queue_range(range, |chunk| {
        if host.chunk(level, chunk).is_none() {
            return Ok(false);
        }
        enqueue(host, level, ChunkPos::new(chunk[0], chunk[1])).map_err(|error| {
            log::error!("Could not queue Mekanism retrogen in {dimension}: {error:?}");
            Box::new(Text::translate("command.failed", Vec::new()))
        })?;
        let line = CmdLang::RetrogenChunkQueued.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::from(EnumColor::Indigo),
                TextArg::from(chunk_name(chunk)),
                TextArg::from(EnumColor::Indigo),
                TextArg::from(Text::literal(dimension.clone())),
            ],
        );
        feedback(host, line, true)?;
        Ok(true)
    })
}

fn queue_range(
    (x_start, x_end, z_start, z_end): (i32, i32, i32, i32),
    mut queue_loaded: impl FnMut([i32; 2]) -> Result<bool, Box<Text>>,
) -> Result<i32, Box<Text>> {
    let mut count = 0i32;
    for x in x_start..=x_end {
        for z in z_start..=z_end {
            if queue_loaded([x, z])? {
                count = count.wrapping_add(1);
            }
        }
    }
    if count == 0 {
        Err(Box::new(CmdLang::ErrorRetrogenFailure.translate()))
    } else {
        Ok(count)
    }
}

/// `MekanismLang.GENERIC_WITH_COMMA.translate(chunkX, chunkZ)`.
fn chunk_name(chunk: [i32; 2]) -> Text {
    CmdLang::GenericWithComma.translate_args(&[TextArg::from(chunk[0]), TextArg::from(chunk[1])])
}

/// The chunk range `addChunksToRegen` walks, or `None` when a column is out of the world
/// (`:48-59`): the corners sorted, then `SectionPos.blockToSectionCoord` (a shift by four).
pub fn chunk_range(start: ColumnPos, end: ColumnPos) -> Option<(i32, i32, i32, i32)> {
    let x_start = start.x.min(end.x);
    let x_end = start.x.max(end.x);
    let z_start = start.z.min(end.z);
    let z_end = start.z.max(end.z);
    if x_start < -MAX_LEVEL_SIZE
        || z_start < -MAX_LEVEL_SIZE
        || x_end >= MAX_LEVEL_SIZE
        || z_end >= MAX_LEVEL_SIZE
    {
        return None;
    }
    Some((x_start >> 4, x_end >> 4, z_start >> 4, z_end >> 4))
}

/// `SectionPos.blockToSectionCoord`: the chunk coordinate of a block coordinate.
pub const fn block_to_section_coord(block: i32) -> i32 {
    block >> 4
}

#[cfg(test)]
mod tests {
    use super::*;

    // ForceRetrogenCommand.java:62–77 walks X then Z and counts every loaded
    // position even when the queue already contains it.
    #[test]
    fn a_sparse_range_reports_loaded_chunks_in_order_on_each_request() {
        let mut queue = mekanism_worldgen::RegenQueue::new();
        let mut reports = Vec::new();
        for _ in 0..2 {
            let count = queue_range((-1, 0, 1, 2), |[x, z]| {
                if [x, z] == [-1, 2] {
                    return Ok(false);
                }
                queue.add(ChunkPos::new(x, z));
                reports.push([x, z]);
                Ok(true)
            })
            .unwrap();
            assert_eq!(count, 3);
        }
        assert_eq!(reports, [[-1, 1], [0, 1], [0, 2], [-1, 1], [0, 1], [0, 2]]);
        assert_eq!(queue.len(), 3);
        assert!(queue_range((0, 0, 0, 0), |_| Ok(false)).is_err());
    }

    #[test]
    fn the_chunk_range_is_the_two_corners_sorted_and_shifted() {
        // `ForceRetrogenCommand.java:48-59`: `xStart = Math.min(start.x(), end.x())`,
        // `xEnd = Math.max(...)`, the same for `z`, then `SectionPos.blockToSectionCoord` (a
        // shift by four). The tuple is `(chunkXStart, chunkXEnd, chunkZStart, chunkZEnd)`, the
        // order `addChunksToRegen`'s two loops walk.
        //
        // Corners (16, 31) and (-1, 0): x is -1..16 -> chunks -1..1, z is 0..31 -> chunks 0..1.
        assert_eq!(
            chunk_range(ColumnPos::new(16, 31), ColumnPos::new(-1, 0)),
            Some((-1, 1, 0, 1))
        );
        assert_eq!(
            chunk_range(ColumnPos::new(-17, -33), ColumnPos::new(-17, -33)),
            Some((-2, -2, -3, -3))
        );
    }

    #[test]
    fn a_column_outside_the_world_is_refused() {
        // `:53-55`: `xStart < -MAX_LEVEL_SIZE || zStart < -MAX_LEVEL_SIZE || xEnd >=
        // MAX_LEVEL_SIZE || zEnd >= MAX_LEVEL_SIZE` throws `ERROR_OUT_OF_WORLD`.
        assert_eq!(
            chunk_range(ColumnPos::new(-MAX_LEVEL_SIZE - 1, 0), ColumnPos::new(0, 0)),
            None
        );
        assert_eq!(
            chunk_range(ColumnPos::new(0, 0), ColumnPos::new(MAX_LEVEL_SIZE, 0)),
            None
        );
        assert!(
            chunk_range(
                ColumnPos::new(-MAX_LEVEL_SIZE, 0),
                ColumnPos::new(MAX_LEVEL_SIZE - 1, 0)
            )
            .is_some()
        );
    }

    #[test]
    fn negative_block_coordinates_floor_to_the_lower_chunk() {
        // Java's `>> 4` and Sunrise's must agree: -1 is chunk -1, not 0.
        assert_eq!(block_to_section_coord(-1), -1);
        assert_eq!(block_to_section_coord(-16), -1);
        assert_eq!(block_to_section_coord(-17), -2);
        assert_eq!(block_to_section_coord(0), 0);
        assert_eq!(block_to_section_coord(15), 0);
        assert_eq!(block_to_section_coord(16), 1);
    }

    #[test]
    fn retrogen_command_enforces_config_bounds_arguments_and_replay_refusal() {
        use mod_api::testing::FakeHost;
        use mod_api::{
            CommandArgument, CommandArgumentValue, CommandInvocation, CommandSource,
            PermissionLevel,
        };

        // ForceRetrogenCommand.java:44-77: config gate, bounds check, replay refusal, zero swallowed errors.
        let mut host = FakeHost::new();
        let level = host.level.level();
        let source = CommandSource::Console {
            permission: PermissionLevel::Gamemasters,
        };
        let inv = |arguments| {
            CommandInvocation::new(
                vec!["mek".into(), "retrogen".into()],
                arguments,
                level.dimension(),
                [0.0, 64.0, 0.0],
                [0.0, 0.0],
            )
        };

        // 1. Retrogen disabled -> ErrorRetrogenDisabled.
        let prev = MekanismConfig::world().enable_regeneration.get_or_default();
        MekanismConfig::world().enable_regeneration.set(false);
        let disabled_err = add_chunks_to_regen(&mut host, &source, &inv(Vec::new())).unwrap_err();
        assert_eq!(*disabled_err, CmdLang::ErrorRetrogenDisabled.translate());
        assert!(host.commands.feedback.is_empty());

        // 2. Retrogen enabled -> malformed `from` or `to` is rejected, never silently ignored.
        MekanismConfig::world().enable_regeneration.set(true);
        let err = add_chunks_to_regen(
            &mut host,
            &source,
            &inv(vec![CommandArgument::new(
                "from".into(),
                CommandArgumentValue::Integer(5),
            )]),
        )
        .unwrap_err();
        assert_eq!(*err, Text::translate("command.failed", Vec::new()));

        let err = add_chunks_to_regen(
            &mut host,
            &source,
            &inv(vec![
                CommandArgument::new("from".into(), CommandArgumentValue::ColumnPos([0, 0])),
                CommandArgument::new("to".into(), CommandArgumentValue::Integer(5)),
            ]),
        )
        .unwrap_err();
        assert_eq!(*err, Text::translate("command.failed", Vec::new()));

        // 3. Out-of-world column -> argument.pos.outofworld.
        let err = add_chunks_to_regen(
            &mut host,
            &source,
            &inv(vec![CommandArgument::new(
                "from".into(),
                CommandArgumentValue::ColumnPos([MAX_LEVEL_SIZE, 0]),
            )]),
        )
        .unwrap_err();
        assert_eq!(*err, Text::translate("argument.pos.outofworld", Vec::new()));

        // 4. Valid in-world range while replay features are unavailable -> command.failed (no silent queue).
        mekanism_worldgen::world::retrogen::server_stopped();
        let err = add_chunks_to_regen(&mut host, &source, &inv(Vec::new())).unwrap_err();
        assert_eq!(*err, Text::translate("command.failed", Vec::new()));
        assert!(host.commands.feedback.is_empty());

        MekanismConfig::world().enable_regeneration.set(prev);
    }
}
