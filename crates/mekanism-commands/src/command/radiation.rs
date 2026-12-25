// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `/mek radiation`: read and change the radiation of a place or an entity (`RadiationCommand`,
//! `:31-261`).
//!
//! Java reaches `RadiationManager.get()` and the entity capability; here the manager is
//! [`crate::CommandServices::radiation`], the one `RadiationPackage::register` returns. A build
//! that registered no radiation package leaves these usages out (`register`), so a command that
//! cannot work is never offered.

use crate::CommandServices;
use crate::command::mek::{OP_LEVEL, block_pos, feedback, require_op};
use crate::lang::CmdLang;
use mekanism_api::MekanismLang;
use mekanism_api::math::clamp_to_int;
use mekanism_api::radiation::{BASELINE_RADIATION, MIN_RADIATION_MAGNITUDE};
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mekanism_radiation::manager::{RadiationManagerImpl, SharedRadiationManager};
use mekanism_radiation::scale::RadiationScale;
use mekanism_util::unit_display::{RadiationUnit, get_radiation_display};
use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, EntityRef, LevelRef, RegisterCommandsEvent,
    ServerHost, Text,
};

/// Minimum inclusive magnitude accepted by Brigadier (`Double.MIN_VALUE` in Java).
const MIN_COMMAND_MAGNITUDE: f64 = f64::from_bits(1);
/// Maximum inclusive magnitude accepted by Brigadier (`RadiationCommand.java:67,93,108,181,199`).
const MAX_COMMAND_MAGNITUDE: f64 = 10_000.0;

/// Translated error when radiation is disabled in `general.toml` (`Radiation Settings: Disabled`).
fn require_radiation_enabled() -> Result<(), Box<Text>> {
    if !RadiationManagerImpl::enabled() {
        return Err(Box::new(MekanismLang::GenericStored.translate_args(&[
            TextArg::from(Text::translate(
                "configuration.mekanism.general.radiation",
                Vec::new(),
            )),
            TextArg::from(MekanismLang::Disabled),
        ])));
    }
    Ok(())
}

/// Translated error when a target chunk is not loaded.
fn require_chunk_loaded(
    host: &dyn ServerHost,
    level: LevelRef,
    block: [i32; 3],
) -> Result<(), Box<Text>> {
    if host.chunk(level, [block[0] >> 4, block[2] >> 4]).is_none() {
        return Err(Box::new(Text::translate(
            "argument.pos.unloaded",
            Vec::new(),
        )));
    }
    Ok(())
}

/// Translated error when a dose read or write fails at the attachment/living boundary.
fn dose_error_text(error: mekanism_radiation::manager::DoseError) -> Box<Text> {
    log::error!("mekanism: radiation command dose update failed: {error}");
    match error {
        mekanism_radiation::manager::DoseError::NotLiving(_) => Box::new(Text::translate(
            "argument.entity.notfound.entity",
            Vec::new(),
        )),
        _ => Box::new(Text::translate("command.failed", Vec::new())),
    }
}

/// Brigadier parses the same inclusive range on every magnitude branch
/// (RadiationCommand.java:67,93,108,181,199). Java's Double.MIN_VALUE is subnormal.
fn magnitude_command(branch: &str, suffix: &str) -> Command {
    Command::op(
        &format!("mek radiation {branch} <magnitude:number(4.9e-324,10000)>{suffix}"),
        OP_LEVEL,
    )
}

/// Register `radiation` and its six subcommands (`RadiationCommand.register`, `:46-62`).
pub(crate) fn register(event: &mut RegisterCommandsEvent<'_>, services: &CommandServices) {
    let Some(manager) = services.radiation.clone() else {
        return;
    };
    let add = manager.clone();
    event.commands.push(
        magnitude_command("add", "").executes(move |host, source, command| {
            require_op(source)?;
            let magnitude = magnitude(command)?;
            add_at(host, command, &add, magnitude, None)
        }),
    );
    let add_location = manager.clone();
    event
        .commands
        .push(magnitude_command("add", " <location:vec3>").executes(
            move |host, source, command| {
                require_op(source)?;
                let magnitude = magnitude(command)?;
                add_at(host, command, &add_location, magnitude, None)
            },
        ));
    let add_dimension = manager.clone();
    event.commands.push(
        magnitude_command("add", " <location:vec3> <dimension:dimension>").executes(
            move |host, source, command| {
                require_op(source)?;
                let magnitude = magnitude(command)?;
                let Some(CommandArgumentValue::Dimension(level)) = command.argument("dimension")
                else {
                    return Err(crate::command::missing_argument("dimension"));
                };
                add_at(host, command, &add_dimension, magnitude, Some(*level))
            },
        ),
    );

    let add_self = manager.clone();
    event
        .commands
        .push(
            magnitude_command("addentity", "").executes(move |host, source, command| {
                require_op(source)?;
                add_entity(host, command, &add_self)
            }),
        );
    let add_others = manager.clone();
    event.commands.push(
        magnitude_command("addentity <targets:entities>", "").executes(
            move |host, source, command| {
                require_op(source)?;
                add_entities(host, command, &add_others)
            },
        ),
    );

    let get = manager.clone();
    event
        .commands
        .push(
            Command::op("mek radiation get", OP_LEVEL).executes(move |host, source, command| {
                require_op(source)?;
                get_level(host, command, &get, None)
            }),
        );
    let get_location = manager.clone();
    event.commands.push(
        Command::op("mek radiation get <location:vec3>", OP_LEVEL).executes(
            move |host, source, command| {
                require_op(source)?;
                get_level(host, command, &get_location, None)
            },
        ),
    );
    let get_dimension = manager.clone();
    event.commands.push(
        Command::op(
            "mek radiation get <location:vec3> <dimension:dimension>",
            OP_LEVEL,
        )
        .executes(move |host, source, command| {
            require_op(source)?;
            let Some(CommandArgumentValue::Dimension(level)) = command.argument("dimension") else {
                return Err(crate::command::missing_argument("dimension"));
            };
            get_level(host, command, &get_dimension, Some(*level))
        }),
    );

    let heal = manager.clone();
    event
        .commands
        .push(Command::op("mek radiation heal", OP_LEVEL).executes(
            move |host, source, command| {
                require_op(source)?;
                heal_self(host, command, &heal)
            },
        ));
    let heal_others = manager.clone();
    event.commands.push(
        Command::op("mek radiation heal <targets:entities>", OP_LEVEL).executes(
            move |host, source, command| {
                require_op(source)?;
                heal_entities(host, command, &heal_others)
            },
        ),
    );

    let reduce = manager.clone();
    event.commands.push(
        magnitude_command("reduce", "").executes(move |host, source, command| {
            require_op(source)?;
            reduce_self(host, command, &reduce)
        }),
    );
    let reduce_others = manager.clone();
    event
        .commands
        .push(magnitude_command("reduce <targets:entities>", "").executes(
            move |host, source, command| {
                require_op(source)?;
                reduce_entities(host, command, &reduce_others)
            },
        ));

    event
        .commands
        .push(
            Command::op("mek radiation removeall", OP_LEVEL).executes(move |host, source, _| {
                require_op(source)?;
                manager.clear_sources(host);
                feedback(
                    host,
                    CmdLang::RadiationRemoveAll.translate_colored(EnumColor::Gray),
                    true,
                )?;
                Ok(1)
            }),
        );
}

/// The `magnitude` argument with vanilla's `argument.double.low`/`big` bounds
/// (`DoubleArgumentType.doubleArg(Double.MIN_VALUE, 10_000)`).
fn magnitude(command: &CommandInvocation) -> Result<f64, Box<Text>> {
    let Some(CommandArgumentValue::Number(value)) = command.argument("magnitude") else {
        return Err(crate::command::missing_argument("magnitude"));
    };
    if !value.is_finite() || *value < MIN_COMMAND_MAGNITUDE {
        return Err(Box::new(Text::translate(
            "argument.double.low",
            vec![
                Text::literal(MIN_COMMAND_MAGNITUDE.to_string()),
                Text::literal(value.to_string()),
            ],
        )));
    }
    if *value > MAX_COMMAND_MAGNITUDE {
        return Err(Box::new(Text::translate(
            "argument.double.big",
            vec![
                Text::literal(MAX_COMMAND_MAGNITUDE.to_string()),
                Text::literal(value.to_string()),
            ],
        )));
    }
    Ok(*value)
}

/// Resolve both the authoritative level and the dimension name used for command feedback.
fn position_level(
    host: &dyn ServerHost,
    command: &CommandInvocation,
    dimension: Option<LevelRef>,
) -> Result<(LevelRef, Text), Box<Text>> {
    let key = dimension.map_or(command.dimension, |level| level.dimension());
    let name = key.id(host).ok_or_else(crate::command::dimension_unnamed)?;
    let open_level = host
        .level(name)
        .ok_or_else(|| crate::command::level_not_open(name))?;
    if let Some(requested) = dimension
        && requested != open_level
    {
        return Err(crate::command::level_not_open(name));
    }
    Ok((open_level, Text::literal(name.to_owned())))
}

/// The `location` argument, else the source's own position (`source.getPosition()`).
fn location(command: &CommandInvocation) -> [f64; 3] {
    match command.argument("location") {
        Some(CommandArgumentValue::Vec3(location)) => *location,
        _ => command.position,
    }
}

/// `RadiationCommand.addRadiation`: release a magnitude at a position (`:225-235`).
fn add_at(
    host: &mut dyn ServerHost,
    command: &CommandInvocation,
    manager: &SharedRadiationManager,
    magnitude: f64,
    dimension: Option<LevelRef>,
) -> Result<i32, Box<Text>> {
    require_radiation_enabled()?;
    let (level, level_name) = position_level(host, command, dimension)?;
    let position = location(command);
    let block = [
        position[0].floor() as i32,
        position[1].floor() as i32,
        position[2].floor() as i32,
    ];
    require_chunk_loaded(host, level, block)?;
    manager.radiate_pos(
        host,
        level,
        mod_api::BlockPos::new(block[0], block[1], block[2]),
        magnitude,
    );
    let line = CmdLang::RadiationAdd.translate_colored_args(
        EnumColor::Gray,
        &[
            TextArg::from(RadiationScale::severity_color(magnitude)),
            TextArg::from(get_radiation_display(magnitude, RadiationUnit::Svh, 3)),
            TextArg::from(EnumColor::Indigo),
            TextArg::from(block_pos(block)),
            TextArg::from(EnumColor::Indigo),
            TextArg::from(level_name),
        ],
    );
    feedback(host, line, true)?;
    Ok(return_level(magnitude))
}

/// `/mek radiation addentity <magnitude>`: radiate the executing player (`:91-105`).
fn add_entity(
    host: &mut dyn ServerHost,
    command: &CommandInvocation,
    manager: &SharedRadiationManager,
) -> Result<i32, Box<Text>> {
    require_radiation_enabled()?;
    let player = crate::command::mek::require_player(command)?;
    let magnitude = magnitude(command)?;
    let entity = player.entity();
    if entity.level(host).is_none() {
        return Err(Box::new(Text::translate(
            "argument.entity.notfound.player",
            Vec::new(),
        )));
    }
    let current = manager.try_dose(host, entity).map_err(dose_error_text)?;
    manager
        .try_set_dose(host, entity, current + magnitude)
        .map_err(dose_error_text)?;
    let line = CmdLang::RadiationAddEntity.translate_colored_args(
        EnumColor::Gray,
        &[
            TextArg::from(RadiationScale::severity_color(magnitude)),
            TextArg::from(get_radiation_display(magnitude, RadiationUnit::Svh, 3)),
        ],
    );
    feedback(host, line, true)?;
    Ok(return_level(magnitude))
}

/// `/mek radiation addentity <targets> <magnitude>` (`:106-124`).
fn add_entities(
    host: &mut dyn ServerHost,
    command: &CommandInvocation,
    manager: &SharedRadiationManager,
) -> Result<i32, Box<Text>> {
    require_radiation_enabled()?;
    let magnitude = magnitude(command)?;
    let targets = entities(command)?;
    let mut radiated = Vec::new();
    for target in targets {
        if is_living(host, target) && target.level(host).is_some() {
            let current = manager.try_dose(host, target).map_err(dose_error_text)?;
            manager
                .try_set_dose(host, target, current + magnitude)
                .map_err(dose_error_text)?;
            radiated.push(target);
        }
    }
    if radiated.is_empty() {
        return Err(Box::new(Text::translate(
            "argument.entity.notfound.entity",
            Vec::new(),
        )));
    }
    let count = radiated.len() as i32;
    let line = if radiated.len() == 1 {
        let name = display_name(host, radiated[0]);
        CmdLang::RadiationAddEntityTarget.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::from(RadiationScale::severity_color(magnitude)),
                TextArg::from(get_radiation_display(magnitude, RadiationUnit::Svh, 3)),
                TextArg::from(EnumColor::Indigo),
                TextArg::from(name),
            ],
        )
    } else {
        CmdLang::RadiationAddEntityTargetMultiple.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::from(RadiationScale::severity_color(magnitude)),
                TextArg::from(get_radiation_display(magnitude, RadiationUnit::Svh, 3)),
                TextArg::from(EnumColor::Indigo),
                TextArg::from(count),
            ],
        )
    };
    feedback(host, line, true)?;
    Ok(count)
}

/// `/mek radiation get [<location>] [<dimension>]` (`:127-147`).
fn get_level(
    host: &mut dyn ServerHost,
    command: &CommandInvocation,
    manager: &SharedRadiationManager,
    dimension: Option<LevelRef>,
) -> Result<i32, Box<Text>> {
    let (level, level_name) = position_level(host, command, dimension)?;
    let position = location(command);
    let block = [
        position[0].floor() as i32,
        position[1].floor() as i32,
        position[2].floor() as i32,
    ];
    require_chunk_loaded(host, level, block)?;
    let magnitude = manager
        .try_radiation_level_in(
            host,
            level,
            mod_api::BlockPos::new(block[0], block[1], block[2]),
        )
        .map_err(|error| {
            log::error!("mekanism: reading radiation level failed: {error}");
            Box::new(Text::translate("command.failed", Vec::new()))
        })?;
    let line = CmdLang::RadiationGet.translate_colored_args(
        EnumColor::Gray,
        &[
            TextArg::from(EnumColor::Indigo),
            TextArg::from(block_pos(block)),
            TextArg::from(EnumColor::Indigo),
            TextArg::from(level_name),
            TextArg::from(RadiationScale::severity_color(magnitude)),
            TextArg::from(get_radiation_display(magnitude, RadiationUnit::Svh, 3)),
        ],
    );
    feedback(host, line, true)?;
    Ok(return_level(magnitude))
}

/// `/mek radiation heal` (`:149-159`).
fn heal_self(
    host: &mut dyn ServerHost,
    command: &CommandInvocation,
    manager: &SharedRadiationManager,
) -> Result<i32, Box<Text>> {
    let player = crate::command::mek::require_player(command)?;
    let entity = player.entity();
    if entity.level(host).is_none() {
        return Err(Box::new(Text::translate(
            "argument.entity.notfound.player",
            Vec::new(),
        )));
    }
    manager
        .try_set_dose(host, entity, BASELINE_RADIATION)
        .map_err(dose_error_text)?;
    feedback(
        host,
        CmdLang::RadiationClear.translate_colored(EnumColor::Gray),
        true,
    )?;
    Ok(1)
}

/// `/mek radiation heal <targets>` (`:160-175`).
fn heal_entities(
    host: &mut dyn ServerHost,
    command: &CommandInvocation,
    manager: &SharedRadiationManager,
) -> Result<i32, Box<Text>> {
    let targets = entities(command)?;
    let mut healed = Vec::new();
    for target in targets {
        if is_living(host, target) && target.level(host).is_some() {
            manager
                .try_set_dose(host, target, BASELINE_RADIATION)
                .map_err(dose_error_text)?;
            healed.push(target);
        }
    }
    if healed.is_empty() {
        return Err(Box::new(Text::translate(
            "argument.entity.notfound.entity",
            Vec::new(),
        )));
    }
    let count = healed.len() as i32;
    let line = if healed.len() == 1 {
        let name = display_name(host, healed[0]);
        CmdLang::RadiationClearEntity.translate_colored_args(
            EnumColor::Gray,
            &[TextArg::from(EnumColor::Indigo), TextArg::from(name)],
        )
    } else {
        CmdLang::RadiationClearEntityMultiple.translate_colored_args(
            EnumColor::Gray,
            &[TextArg::from(EnumColor::Indigo), TextArg::from(count)],
        )
    };
    feedback(host, line, true)?;
    Ok(count)
}

/// `/mek radiation reduce <magnitude>` (`:178-196`).
fn reduce_self(
    host: &mut dyn ServerHost,
    command: &CommandInvocation,
    manager: &SharedRadiationManager,
) -> Result<i32, Box<Text>> {
    let player = crate::command::mek::require_player(command)?;
    let magnitude = magnitude(command)?;
    let entity = player.entity();
    if entity.level(host).is_none() {
        return Err(Box::new(Text::translate(
            "argument.entity.notfound.player",
            Vec::new(),
        )));
    }
    let radiation = manager.try_dose(host, entity).map_err(dose_error_text)?;
    let new_value = (radiation - magnitude).max(BASELINE_RADIATION);
    let reduced = radiation - new_value;
    manager
        .try_set_dose(host, entity, new_value)
        .map_err(dose_error_text)?;
    let line = CmdLang::RadiationReduce.translate_colored_args(
        EnumColor::Gray,
        &[
            TextArg::from(RadiationScale::severity_color(reduced)),
            TextArg::from(get_radiation_display(reduced, RadiationUnit::Svh, 3)),
        ],
    );
    feedback(host, line, true)?;
    Ok(return_level(reduced))
}

/// `/mek radiation reduce <targets> <magnitude>` (`:197-222`).
fn reduce_entities(
    host: &mut dyn ServerHost,
    command: &CommandInvocation,
    manager: &SharedRadiationManager,
) -> Result<i32, Box<Text>> {
    let magnitude = magnitude(command)?;
    let targets = entities(command)?;
    let mut total = 0;
    for target in &targets {
        if !is_living(host, *target) || target.level(host).is_none() {
            continue;
        }
        let radiation = manager.try_dose(host, *target).map_err(dose_error_text)?;
        let new_value = (radiation - magnitude).max(BASELINE_RADIATION);
        let reduced = radiation - new_value;
        manager
            .try_set_dose(host, *target, new_value)
            .map_err(dose_error_text)?;
        let name = display_name(host, *target);
        let line = CmdLang::RadiationReduceTarget.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::from(EnumColor::Indigo),
                TextArg::from(name),
                TextArg::from(RadiationScale::severity_color(reduced)),
                TextArg::from(get_radiation_display(reduced, RadiationUnit::Svh, 3)),
            ],
        );
        feedback(host, line, true)?;
        total += 1;
    }
    if total == 0 {
        return Err(Box::new(Text::translate(
            "argument.entity.notfound.entity",
            Vec::new(),
        )));
    }
    Ok(total)
}

/// The command's result: the magnitude as thousandths of a microsievert, clamped to an `int`
/// (`getReturnLevelFromRadiation`, `:254-260`).
pub fn return_level(magnitude: f64) -> i32 {
    if magnitude < MIN_RADIATION_MAGNITUDE {
        0
    } else {
        clamp_to_int(magnitude * 1_000_000.0)
    }
}

fn entities(command: &CommandInvocation) -> Result<Vec<EntityRef>, Box<Text>> {
    match command.argument("targets") {
        Some(CommandArgumentValue::Entities(targets)) => Ok(targets.clone()),
        _ => Err(crate::command::missing_argument("targets")),
    }
}

/// `entity instanceof LivingEntity`.
fn is_living(host: &dyn ServerHost, entity: EntityRef) -> bool {
    host.living(entity).is_some()
}

/// `entity.getDisplayName()`: the custom name when it has one, else the type's name.
fn display_name(host: &mut dyn ServerHost, entity: EntityRef) -> Text {
    if let Ok(Some(name)) = entity.custom_name(host) {
        return name;
    }
    match entity.kind(host).and_then(|kind| kind.id(host)) {
        Some(id) => Text::translate(format!("entity.{}", id.replace(':', ".")), Vec::new()),
        None => MekanismLang::Unknown.translate(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radiation_declares_javas_inclusive_double_bounds() {
        // RadiationCommand.java:67,93,108,181,199. A command usage is the
        // contract that Sunrise sends to Brigadier on the server and client.
        let usage = magnitude_command("reduce <targets:entities>", "").usage;
        let bounds = usage
            .strip_prefix("mek radiation reduce <targets:entities> <magnitude:number(")
            .unwrap()
            .strip_suffix(")>")
            .unwrap();
        let (min, max) = bounds.split_once(',').unwrap();
        let range = min.parse::<f64>().unwrap()..=max.parse::<f64>().unwrap();
        assert!(!range.contains(&0.0));
        assert!(range.contains(&f64::from_bits(1)));
        assert!(range.contains(&10_000.0));
        assert!(!range.contains(&10_000.0_f64.next_up()));
    }

    #[test]
    fn the_return_level_is_magnitude_in_thousandths_of_a_microsievert() {
        // `getReturnLevelFromRadiation`: `MathUtils.clampToInt(magnitude * 1_000_000)`.
        assert_eq!(return_level(0.000_01), 10);
        assert_eq!(return_level(0.000_010_01), 10);
        assert_eq!(return_level(0.5), 500_000);
        assert_eq!(return_level(1.0), 1_000_000);
        assert_eq!(return_level(3.0), 3_000_000);
    }

    #[test]
    fn a_magnitude_below_the_minimum_reports_a_zero_result() {
        // `minimum radiation magnitude` is 1e-5 (`MDKConfig`/`IRadiationManager`).
        assert_eq!(MIN_RADIATION_MAGNITUDE, 0.000_01);
        assert_eq!(return_level(0.000_009_99), 0);
        assert_eq!(return_level(0.0), 0);
        assert_eq!(return_level(BASELINE_RADIATION), 0);
    }

    #[test]
    fn the_maximum_command_magnitude_saturates_the_result() {
        assert_eq!(return_level(10_000.0), i32::MAX);
    }
}
