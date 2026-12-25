// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `/mek givegear`: give every module container, fully installed, to a player
//! (`GiveGearCommand`, `:33-126`).

use crate::command::mek::OP_LEVEL;
use crate::lang::CmdLang;
use mekanism_api::gear::ModuleHelper;
use mekanism_api::tags::items::MODULE_CONTAINERS;
use mekanism_api::text::{LangEntry, TextArg};
use mekanism_components::descriptors::ATTACHED_ENERGY;
use mekanism_gear::{EnergyUnit, Helper, Modules, item::MekaSuitPart};
use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, CommandSource, HostTransaction, Identifier,
    ItemKey, ItemStack, PlayerRef, RegisterCommandsEvent, ServerHost, TagMembers, Text,
};

/// Register `givegear` and `givegear <targets>` (`GiveGearCommand.register`, `:41-63`).
pub(crate) fn register(event: &mut RegisterCommandsEvent<'_>) {
    event
        .commands
        .push(Command::op("mek givegear", OP_LEVEL).executes(give_self));
    event
        .commands
        .push(Command::op("mek givegear <targets:players>", OP_LEVEL).executes(give_others));
}

fn give_self(
    host: &mut dyn ServerHost,
    _: &CommandSource,
    command: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    give(
        host,
        &[crate::command::mek::require_player(command)?.player()],
    )
}

fn give_others(
    host: &mut dyn ServerHost,
    _: &CommandSource,
    command: &CommandInvocation,
) -> Result<i32, Box<Text>> {
    match command.argument("targets") {
        Some(CommandArgumentValue::Players(targets)) => give(host, targets),
        _ => Err(crate::command::missing_argument("targets")),
    }
}

fn failed(error: impl std::fmt::Debug) -> Box<Text> {
    log::error!("/mek givegear: {error:?}");
    Box::new(Text::translate("command.failed", vec![]))
}

fn give(host: &mut dyn ServerHost, targets: &[PlayerRef]) -> Result<i32, Box<Text>> {
    let tags = host.tags();
    let tag = MODULE_CONTAINERS
        .resolve(tags)
        .ok_or_else(|| failed(MODULE_CONTAINERS))?;
    let items = match tags.items(tag) {
        TagMembers::Members(items) if !items.is_empty() => items,
        TagMembers::Missing | TagMembers::Members(_) => {
            return Err(Box::new(CmdLang::ErrorGearNoContainers.translate()));
        }
        other => return Err(failed(other)),
    };
    let prototypes = items
        .into_iter()
        .map(|item| prototype(host, item))
        .collect::<Result<Vec<_>, _>>()?;
    distribute(
        host,
        targets,
        &prototypes,
        |host, _, player, stack| match player.give_stack(host, stack).map_err(failed)? {
            None => Ok(()),
            Some(rest) => Err(failed(("overflow could not be dropped", rest))),
        },
    )
}

fn distribute(
    host: &mut dyn ServerHost,
    targets: &[PlayerRef],
    prototypes: &[ItemStack],
    give_one: impl Fn(
        &mut dyn ServerHost,
        &mod_api::TransactionContext,
        PlayerRef,
        ItemStack,
    ) -> Result<(), Box<Text>>,
) -> Result<i32, Box<Text>> {
    if targets.is_empty() {
        return Ok(0);
    }
    let names: Vec<String> = targets
        .iter()
        .map(|&player| {
            player
                .name(host)
                .map(str::to_owned)
                .ok_or_else(|| failed(player))
        })
        .collect::<Result<_, _>>()?;
    let count = i32::try_from(targets.len()).map_err(failed)?;
    host.transaction(|host, tx| {
        for &player in targets {
            for prototype in prototypes {
                give_one(host, tx, player, prototype.clone())?;
            }
        }
        Ok::<_, Box<Text>>(())
    })
    .map_err(|error| match error {
        mod_api::TransactionError::Aborted(text) => text,
        other => failed(other),
    })?;
    // GiveGearCommand.java:36-39, 54-61: single target names the player; multiple targets report count.
    let line = match names.as_slice() {
        [single] => CmdLang::GiveGearSuccessSingle
            .translate_args(&[TextArg::from(Text::literal(single.clone()))]),
        _ => CmdLang::GiveGearSuccessMultiple.translate_args(&[TextArg::from(count)]),
    };
    crate::command::mek::feedback(host, line, true)?;
    Ok(count)
}

/// GiveGearCommand.createPrototypes installs on a detached copy; module hooks, defaults,
/// conflicts and enchantments use the same exchange path as installing on an inventory slot.
fn prototype(host: &mut dyn ServerHost, item: ItemKey) -> Result<ItemStack, Box<Text>> {
    let stack = ItemStack::new(item, 1).ok_or_else(|| failed(item))?;
    let helper = Helper::global();
    if !helper.is_module_container(host, item) {
        return Ok(stack);
    }
    let (capacity, result) = host
        .scratch_stack(stack, |host, tx, place| {
            for id in helper.supported(host, item) {
                let data = Modules::resolve(host, &id).ok_or_else(|| failed(&id))?;
                let resource = place.resource(host).ok_or_else(|| failed(item))?;
                let container = helper
                    .container_of(host, place)
                    .ok_or_else(|| failed(item))?;
                if container.can_install(host, resource, data) {
                    let count = data.max_stack_size() as u32 - container.installed_count(&id);
                    if container
                        .add_module(host, tx, place, data, count)
                        .map_err(failed)?
                        != count
                    {
                        return Err(failed(("incomplete module installation", id)));
                    }
                }
            }
            // Java fills the energy container after module installation, bypassing its charge rate.
            let id = item.id(host).ok_or_else(|| failed(item))?;
            let base = if id == "mekanism:meka_tool" {
                Some(
                    mekanism_config::MekanismConfig::gear()
                        .meka_tool_base_energy_capacity
                        .get(),
                )
            } else {
                MekaSuitPart::ALL
                    .into_iter()
                    .find(|part| part.id() == id)
                    .map(MekaSuitPart::base_energy_capacity)
            };
            let capacity = if let Some(base) = base {
                let container = helper
                    .container_of(host, place)
                    .ok_or_else(|| failed(item))?;
                let units = container.installed_count(
                    &Identifier::parse("mekanism:energy_unit").expect("static module id"),
                );
                Some(EnergyUnit::capacity(base, units))
            } else {
                None
            };
            Ok(capacity)
        })
        .map_err(|error| match error {
            mod_api::ScratchError::Aborted(text) => text,
            other => failed(other),
        })?;
    let mut result = result.ok_or_else(|| failed(item))?;
    if let Some(capacity) = capacity {
        result.set(&ATTACHED_ENERGY, capacity).map_err(failed)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::{
        ItemPlace, ItemResource, Tag,
        prelude::{ItemsHost, PlayersHost},
        testing::FakeHost,
    };

    struct Core;
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Core {
        fn register(
            &self,
            registrar: &mut dyn mod_api::Registrar,
            _: &mod_api::RegistrationContext,
        ) {
            Modules::declare_all(registrar);
        }
    }

    struct Addon;
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Addon {
        fn register(
            &self,
            registrar: &mut dyn mod_api::Registrar,
            _: &mod_api::RegistrationContext,
        ) {
            use mekanism_api::gear::{MODULES, ModuleData, ModuleDataBuilder};
            // GeneratorsModules.java:15-24 registers both suit modules at rare, max eight.
            static SOLAR: std::sync::LazyLock<ModuleData> = std::sync::LazyLock::new(|| {
                ModuleDataBuilder::marker()
                    .rarity(mod_api::ItemRarity::Rare)
                    .unwrap()
                    .max_stack_size(8)
                    .unwrap()
                    .build(Identifier::parse("mekanismgenerators:solar_recharging_unit").unwrap())
                    .unwrap()
            });
            static GEOTHERMAL: std::sync::LazyLock<ModuleData> = std::sync::LazyLock::new(|| {
                ModuleDataBuilder::marker()
                    .rarity(mod_api::ItemRarity::Rare)
                    .unwrap()
                    .max_stack_size(8)
                    .unwrap()
                    .build(
                        Identifier::parse("mekanismgenerators:geothermal_generator_unit").unwrap(),
                    )
                    .unwrap()
            });
            registrar.register_entry(MODULES, SOLAR.id().as_str(), &*SOLAR);
            registrar.register_entry(MODULES, GEOTHERMAL.id().as_str(), &*GEOTHERMAL);
        }
    }

    #[test]
    fn prototype_installs_registered_core_and_addon_modules_and_fills_the_upgraded_capacity() {
        let mods: mod_api::Mods = vec![
            mod_api::ModEntry::new("mekanism", Box::new(Core)),
            mod_api::ModEntry::new("mekanismgenerators", Box::new(Addon)),
        ]
        .into();
        mod_api::testing::with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods).unwrap();
            verify_prototype();
        });
    }

    fn verify_prototype() {
        // GiveGearCommand.java:72–91; MekanismModules.ENERGY_UNIT has eight units;
        // GearConfig.java:299,305 gives helmet base 400 (102,400) and leggings base 500 (128,000).
        let mut host = FakeHost::new();
        let helmet = Identifier::parse("mekanism:mekasuit_helmet").unwrap();
        let pants = Identifier::parse("mekanism:mekasuit_pants").unwrap();
        let stone = Identifier::parse("minecraft:stone").unwrap();
        host.registries
            .resolve_items([helmet.clone(), pants.clone(), stone.clone()])
            .unwrap();
        let solar = Identifier::parse("mekanismgenerators:solar_recharging_unit").unwrap();
        let geothermal = Identifier::parse("mekanismgenerators:geothermal_generator_unit").unwrap();
        let energy = Identifier::parse("mekanism:energy_unit").unwrap();
        host.data_maps.set(
            "minecraft:item",
            "mekanism:supported_modules",
            &[
                (
                    helmet.as_str(),
                    Tag::List(vec![
                        Tag::String(energy.as_str().into()),
                        Tag::String(solar.as_str().into()),
                    ]),
                ),
                (
                    pants.as_str(),
                    Tag::List(vec![
                        Tag::String(energy.as_str().into()),
                        Tag::String(geothermal.as_str().into()),
                    ]),
                ),
            ],
        );
        Helper::global().process_data_maps(&host);
        assert!(
            Modules::resolve(&host, &Identifier::parse("unknown:energy_unit").unwrap()).is_none()
        );
        let helmet_key = host.item_key(&helmet).unwrap();
        let pants_key = host.item_key(&pants).unwrap();
        let helmet_stack = prototype(&mut host, helmet_key).unwrap();
        let pants_stack = prototype(&mut host, pants_key).unwrap();
        let level = host.level.level();
        host.players.join(11, 1, level).name = "Alex".into();
        host.players.join(22, 2, level).name = "Steve".into();
        let alex = host.player(11).unwrap();
        let steve = host.player(22).unwrap();

        // Single target emits GiveGearSuccessSingle with the player's name.
        let single_count = distribute(
            &mut host,
            &[alex],
            std::slice::from_ref(&helmet_stack),
            |host, tx, player, stack| {
                let slot = ItemPlace::PlayerSlot {
                    player: player.uuid(),
                    slot: 0,
                };
                assert_eq!(
                    slot.insert(host, tx, &ItemResource::of(&stack), stack.count())
                        .unwrap(),
                    1
                );
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(single_count, 1);
        assert_eq!(
            host.commands.feedback,
            [Text::translate(
                "command.mekanism.give_gear.success.single",
                vec![Text::literal("Alex")]
            )]
        );
        host.commands.feedback.clear();
        host.players.get_mut(11).unwrap().slots.clear();

        // Multi-target delivery installs both addon pieces and emits GiveGearSuccessMultiple.
        let players = [alex, steve];
        let prototypes = [helmet_stack.clone(), pants_stack.clone()];
        let count = distribute(
            &mut host,
            &players,
            &prototypes,
            |host, tx, player, stack| {
                let slot_index = if stack.item() == helmet_stack.item() {
                    0
                } else {
                    1
                };
                let slot = ItemPlace::PlayerSlot {
                    player: player.uuid(),
                    slot: slot_index,
                };
                assert_eq!(
                    slot.insert(host, tx, &ItemResource::of(&stack), stack.count())
                        .unwrap(),
                    1
                );
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(count, 2);
        for player in players {
            let slots = &host.players.get(player.uuid()).unwrap().slots;
            assert_eq!(slots.len(), 2);

            let h = &slots[&0];
            let h_installed = Helper::global().container(&host, h).unwrap();
            assert_eq!(h_installed.module_list().len(), 2);
            assert_eq!(h_installed.installed_count(&solar), 8);
            assert_eq!(h_installed.installed_count(&geothermal), 0);
            assert_eq!(h_installed.installed_count(&energy), 8);
            assert_eq!(h.count(), 1);
            assert_eq!(h.get(&ATTACHED_ENERGY), Some(102_400));

            let p = &slots[&1];
            let p_installed = Helper::global().container(&host, p).unwrap();
            assert_eq!(p_installed.module_list().len(), 2);
            assert_eq!(p_installed.installed_count(&geothermal), 8);
            assert_eq!(p_installed.installed_count(&solar), 0);
            assert_eq!(p_installed.installed_count(&energy), 8);
            assert_eq!(p.count(), 1);
            assert_eq!(p.get(&ATTACHED_ENERGY), Some(128_000));
        }
        assert_eq!(
            host.commands.feedback,
            [Text::translate(
                "command.mekanism.give_gear.success.multiple",
                vec![Text::literal("2")]
            )]
        );

        // Failed item admission on item 2 of 2 rolls back item 1 and leaves inventory unchanged.
        host.commands.feedback.clear();
        host.players.get_mut(11).unwrap().slots.clear();
        let sentinel = ItemStack::new(host.item_key(&stone).unwrap(), 5).unwrap();
        host.players
            .get_mut(11)
            .unwrap()
            .slots
            .insert(5, sentinel.clone());
        let refused = distribute(
            &mut host,
            &[alex],
            &prototypes,
            |host, tx, player, stack| {
                if stack.item() == pants_stack.item() {
                    return Err(failed(("overflow could not be dropped", stack)));
                }
                let slot = ItemPlace::PlayerSlot {
                    player: player.uuid(),
                    slot: 0,
                };
                assert_eq!(
                    slot.insert(host, tx, &ItemResource::of(&stack), stack.count())
                        .unwrap(),
                    1
                );
                Ok(())
            },
        );
        assert!(refused.is_err());
        let alex_slots = &host.players.get(11).unwrap().slots;
        assert_eq!(alex_slots.len(), 1);
        assert_eq!(alex_slots.get(&5), Some(&sentinel));
        assert!(alex_slots.get(&0).is_none());
        assert!(host.commands.feedback.is_empty());
    }
}
