// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Generators' MekaSuit modules and their equipped server ticks.

use crate::config;
use mekanism_api::gear::{AnyModule, CustomModule, MODULES, ModuleData};
use mekanism_generators::{
    gear,
    modules::{self, ModuleGear},
    solar,
};
use mod_api::{EnergyHandler, ItemPlace, PlayerRef, Registrar, ServerHost, TransactionContext};
use std::sync::{Arc, LazyLock};

pub(crate) fn register(registrar: &mut dyn Registrar) {
    static TYPES: LazyLock<[ModuleData; 2]> = LazyLock::new(|| {
        modules::ALL.map(|decl| {
            decl.build(Arc::new(ChargingUnit(decl.gear)))
                .expect("valid Generators module declaration")
        })
    });
    for data in TYPES.iter() {
        registrar.register_entry(MODULES, data.id().as_str(), data);
    }
}

struct ChargingUnit(ModuleGear);

impl CustomModule for ChargingUnit {
    fn tick_server(
        &self,
        module: &dyn AnyModule,
        place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        charge_equipment(module, place, host, tx, |host, count| {
            self.production(host, player, count)
        });
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl ChargingUnit {
    fn production(&self, host: &dyn ServerHost, player: PlayerRef, count: usize) -> Option<i32> {
        let config = config::live()?;
        let level = player.level(host)?;
        match self.0 {
            ModuleGear::Helmet => {
                let [x, eye_y, z] = player.body(host)?.entity().eye_position(host)?;
                let panel = [
                    x.floor() as i32,
                    (eye_y + 0.2).floor() as i32,
                    z.floor() as i32,
                ];
                if !solar::can_see_sun(host, level, panel) {
                    return Some(0);
                }
                let peak = solar::calculate_solar_production(host, level, panel)?;
                let brightness = mekanism_transfer_machines::solar::sun_brightness(host, level);
                Some(gear::solar_recharge(
                    config.gear.meka_suit_solar_recharging_rate.get(),
                    peak,
                    brightness,
                    true,
                    count,
                ))
            }
            ModuleGear::Pants => {
                let rate = config.gear.meka_suit_geothermal_charging_rate.get();
                gear::geothermal_charge_at(host, level, player, rate, count)
            }
        }
    }
}

fn charge_equipment(
    module: &dyn AnyModule,
    place: &ItemPlace,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    production: impl FnOnce(&dyn ServerHost, usize) -> Option<i32>,
) {
    let Some(handler) = module.energy_handler(host, place, true) else {
        return;
    };
    if handler.amount(host) >= handler.capacity(host) {
        return;
    }
    if let Some(amount) = production(host, module.installed_count() as usize)
        && amount > 0
        && let Err(error) = handler.insert(host, tx, amount as u32)
    {
        log::error!("charging {}: {error:?}", module.data().id());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_gear::{Helper, Modules};
    use mod_api::{
        BiomeProperties, ComponentId, HostTransaction, Identifier, ItemComponentEnergy, ItemRarity,
        ItemStack, ModEntry, Mods, Precipitation, Tag, TransactionError, prelude::ItemsHost,
        testing::FakeHost,
    };

    #[test]
    fn panel_climate_uses_the_temperature_and_precipitation_at_the_panel() {
        let mut host = mekanism_test_host::TestHost::default();
        let level = host.fake.level.level();
        let panel = [-8, 201, 15];
        let biome = "test:mountain";
        host.biome_properties.insert(
            (level, biome.into()),
            BiomeProperties {
                temperature: 0.8,
                downfall: 0.5,
                has_precipitation: true,
                frozen: false,
            },
        );
        host.biome_samples
            .insert((level, panel), (biome.into(), -0.2, Precipitation::Snow));
        // WorldUtils.java:704–722: 1F + 0.3F * (0.8F - -0.2F) - 0.3F * 0.5F.
        assert_eq!(
            solar::calculate_solar_production(&host, level, panel),
            Some(1.15)
        );
        assert_eq!(
            solar::calculate_solar_production(&host, level, [-8, 200, 15]),
            None
        );
    }

    const HELMET: &str = "mekanism:mekasuit_helmet";
    const PANTS: &str = "mekanism:mekasuit_pants";
    const SOLAR: &str = "mekanismgenerators:solar_recharging_unit";
    const GEOTHERMAL: &str = "mekanismgenerators:geothermal_generator_unit";

    struct Suit;
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Suit {
        fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
            Modules::declare_all(r);
            for item in [HELMET, PANTS] {
                r.item_capability(&mod_api::ITEM_ENERGY, item, |_, place| {
                    Some(Box::new(ItemComponentEnergy::new(
                        place.clone(),
                        ComponentId::new("mekanism:test_charge").unwrap(),
                        100_000,
                        100_000,
                        100_000,
                    )))
                });
            }
        }
    }
    struct GeneratorModules;
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for GeneratorModules {
        fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
            register(r);
        }
    }

    #[test]
    fn installed_addon_units_survive_exchange_and_charge_only_their_equipped_stack() {
        let mods: Mods = vec![
            ModEntry::new("mekanism", Box::new(Suit)),
            ModEntry::new(crate::MODID, Box::new(GeneratorModules)),
        ]
        .into();
        mod_api::testing::with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods).unwrap();
            let mut host = FakeHost::new();
            host.registries
                .resolve_items([HELMET, PANTS].map(|s| Identifier::parse(s).unwrap()))
                .unwrap();
            // Effective entries of Generators' data/mekanism/data_maps/item/supported_modules.json.
            host.data_maps.set(
                "minecraft:item",
                "mekanism:supported_modules",
                &[
                    (HELMET, Tag::String(SOLAR.into())),
                    (PANTS, Tag::String(GEOTHERMAL.into())),
                ],
            );
            let helper = Helper::global();
            helper.process_data_maps(&host);
            let level = host.level.level();
            host.players.join(11, 1, level);
            let cfg = mekanism_generators::GeneratorsGearConfig::new();
            cfg.meka_suit_solar_recharging_rate.set(5);
            cfg.meka_suit_geothermal_charging_rate.set(3);

            for (item, slot, id, disallowed, expected) in [
                (HELMET, 103, SOLAR, GEOTHERMAL, 28),
                (PANTS, 101, GEOTHERMAL, SOLAR, 4_800),
            ] {
                let key = host.item_key(&Identifier::parse(item).unwrap()).unwrap();
                host.players
                    .get_mut(11)
                    .unwrap()
                    .slots
                    .insert(slot, ItemStack::of(key));
                let place = ItemPlace::PlayerSlot { player: 11, slot };
                let id = Identifier::parse(id).unwrap();
                let data = Modules::resolve(&host, &id).unwrap();
                let other =
                    Modules::resolve(&host, &Identifier::parse(disallowed).unwrap()).unwrap();
                assert_eq!(data.rarity(), ItemRarity::Rare);
                let original = helper.container_of(&mut host, &place).unwrap();
                let resource = place.resource(&mut host).unwrap();
                assert!(!original.can_install(&host, resource.clone(), other));
                assert!(original.can_install(&host, resource, data));
                assert_eq!(
                    host.transaction(|host, tx| original.add_module(host, tx, &place, data, 9))
                        .unwrap(),
                    8
                );
                let decoded = helper.container_of(&mut host, &place).unwrap();
                assert_eq!(decoded.installed_count(&id), 8);
                let resource = place.resource(&mut host).unwrap();
                assert!(!decoded.can_install(&host, resource, data));

                let module = decoded.module(&id).unwrap();
                let unit = module
                    .custom()
                    .as_any()
                    .downcast_ref::<ChargingUnit>()
                    .unwrap();
                // ModuleSolarRechargingUnit.java:26–37; ModuleGeothermalGeneratorUnit.java:76–85.
                let production = |_: &dyn ServerHost, count| {
                    Some(match unit.0 {
                        ModuleGear::Helmet => gear::solar_recharge(
                            cfg.meka_suit_solar_recharging_rate.get(),
                            0.7,
                            1.0,
                            true,
                            count,
                        ),
                        ModuleGear::Pants => gear::geothermal_charge(
                            cfg.meka_suit_geothermal_charging_rate.get(),
                            count,
                            &[],
                            true,
                            false,
                        ),
                    })
                };
                let energy = place.capability(&mut host, &mod_api::ITEM_ENERGY).unwrap();
                let rolled_back = host.transaction(|host, tx| {
                    charge_equipment(module, &place, host, tx, production);
                    assert_eq!(energy.amount(host), expected);
                    Err::<(), _>(())
                });
                assert_eq!(rolled_back, Err(TransactionError::Aborted(())));
                assert_eq!(energy.amount(&mut host), 0);
                host.transaction(|host, tx| {
                    charge_equipment(module, &place, host, tx, production);
                    Ok::<_, ()>(())
                })
                .unwrap();
                assert_eq!(energy.amount(&mut host), expected);
                assert_eq!(
                    helper
                        .container_of(&mut host, &place)
                        .unwrap()
                        .installed_count(&id),
                    8
                );
            }
        });
    }
}
