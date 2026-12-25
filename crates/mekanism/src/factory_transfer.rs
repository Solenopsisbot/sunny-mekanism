// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The factory's recipe bookkeeping as the game sees it: the transfer a viewer's recipe book
//! sends, the recipes and experience a player is paid, and when they are.
//!
//! | Java | Here |
//! |---|---|
//! | `MekanismContainer.getRecipeContainers(cacheIndex)` (`PacketTransferMekanismRecipe.java:55`) | [`recipe_containers`] |
//! | `TileEntityFactory.popExperience(ServerPlayer)` (`TileEntityFactory.java:360-363`, from `PacketGuiInteract.java:138`) | [`menu_opened`] |
//! | `OutputInventorySlot.setOnTakeCheck` (`InventoryContainerResultSlot.java:49-53`) | [`click`] and [`settle_takes`] |
//! | `preRemoveSideEffects` (`TileEntityFactory.java:448-459`) | [`removed`] |
//! | `recalculateUpgrades`' containment branch (`TileEntityFactory.java:504-508`) | [`settle_takes`], which also drops them |
//!
//! The experience is dropped as vanilla's orbs (`ExperienceOrb.award`), each worth what
//! `getExperienceValue` splits off, and only while `doTileDrops` is on.

use std::sync::{LazyLock, Mutex};

use mekanism_factories::{Factory, FactoryAward};
use mekanism_menus::recipes_used::{AwardedRecipe, experience_points};
use mod_api::{
    Host, LegacyRandomSource, LevelRef, MenuPart, MenuSlotTakeEvent, PlayerRef, RandomSource,
    ServerHost, WorldgenRandom,
};

/// `Math.random()`: the shared stream Java's `Math.random` draws from, seeded once as
/// `RandomSupport.generateUniqueSeed()` seeds an unseeded source.
fn math_random() -> f64 {
    static STREAM: LazyLock<Mutex<LegacyRandomSource>> = LazyLock::new(|| {
        let seed = WorldgenRandom::unique().next_long();
        Mutex::new(LegacyRandomSource::new(seed))
    });
    STREAM
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .next_double()
}

/// Drops the experience `count` operations of the loaded recipe `id` give (`awardExperience` →
/// `AbstractFurnaceBlockEntity.createExperience`: nothing for a recipe without experience, then
/// the floor of `crafted * experience`, and one more when `Math.random() < frac`), as vanilla's
/// orbs (`ExperienceOrb.award`).
fn drop_experience(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [f64; 3],
    factory: &Factory,
    id: &str,
    count: i32,
) {
    let Some(experience) = factory.experience_of(id) else {
        return;
    };
    let points = experience_points(count, experience, math_random);
    if points > 0 && !level.award_experience(host, at[0], at[1], at[2], points) {
        log::warn!(
            "{} factory: {points} experience could not be dropped in {level:?}",
            crate::LOG_TAG
        );
    }
}

/// Resolve the recipient before draining the factory's pending awards.
fn recipient(host: &dyn Host, uuid: u128) -> Option<(PlayerRef, [f64; 3])> {
    let player = host.player(uuid)?;
    let pos = player.body(host)?.entity().position(host)?;
    Some((player, pos))
}

/// Pays one award (`awardUsedRecipesAndPopExperience`): the recipes go to the player's book
/// (`player.awardRecipes`), and each experience entry becomes orbs (`awardExperience`).
fn pay(
    host: &mut dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    at: [f64; 3],
    award: &FactoryAward,
    factory: &Factory,
) {
    let recipes: Vec<&str> = award.recipes.iter().map(String::as_str).collect();
    player.award_recipes(host, &recipes);
    for AwardedRecipe { id, count } in &award.experience {
        drop_experience(host, level, at, factory, id, *count);
    }
}

/// The player opened a factory's menu (`PacketGuiInteract.java:138` →
/// `TileEntityFactory.popExperience(player)`): its used recipes and experience are paid to them.
pub(crate) fn menu_opened(
    host: &mut dyn ServerHost,
    dimension: &str,
    pos: Option<[i32; 3]>,
    player: u128,
) {
    let Some((player, at)) = recipient(host, player) else {
        return;
    };
    let Some(level) = host.level(dimension) else {
        return;
    };
    let Some(pos) = pos else {
        return;
    };
    let Some(entity) = host.block_entity(level, pos) else {
        return;
    };
    let Some(machine) = crate::content::machine_of(host, entity) else {
        return;
    };
    let mut machine = crate::content::lock_machine(&machine);
    let Some(factory) = machine.factory() else {
        return;
    };
    let award = factory.pop_experience_on_open();
    pay(host, level, player, at, &award, factory);
}

/// The factory at `pos` is being removed (`preRemoveSideEffects`): with the containment upgrade
/// every used recipe's experience drops at the block, and the counts are forgotten either way.
pub(crate) fn removed(
    level: &mut dyn mod_api::LevelRandomHost,
    pos: [i32; 3],
    effects: &mut dyn mod_api::BlockRemovalEffects,
) {
    let Some(machine) = crate::content::machine_at(level, pos) else {
        return;
    };
    let experience = {
        let mut machine = crate::content::lock_machine(&machine);
        let Some(factory) = machine.factory() else {
            return;
        };
        factory.pop_experience_on_remove()
    };
    let centre = pos.map(|v| f64::from(v) + 0.5);
    let mut machine = crate::content::lock_machine(&machine);
    let Some(factory) = machine.factory() else {
        return;
    };
    for AwardedRecipe { id, count } in &experience {
        let Some(value) = factory.experience_of(id) else {
            continue;
        };
        let points = experience_points(*count, value, math_random);
        if let Err(error) = effects.award_experience(points, centre) {
            log::warn!(
                "{} factory removal: experience not dropped: {error:?}",
                crate::LOG_TAG
            );
        }
    }
}

/// A player took a stack out of slot `slot` of a factory's menu (`Slot.onTake` →
/// `InventoryContainerResultSlot.checkTakeAchievements` → `onTakeCheck.accept`): the output's
/// process pays them its recipes and its experience at once.
pub(crate) fn slot_taken(event: &mut MenuSlotTakeEvent<'_>) {
    let Some(menu) = crate::content::machine_menu(event.menu) else {
        return;
    };
    let (player, slot) = (event.player, event.slot);
    let mut subject = event.subject.reborrow();
    let Some((entity, level)) = subject.with_view(|view| (view.handle(), view.level())) else {
        return;
    };
    let host = subject.host();
    let Some(machine) = crate::content::machine_of(host, entity) else {
        return;
    };
    let Some(taker) = recipient(host, player) else {
        return;
    };
    let awards = {
        let mut machine = crate::content::lock_machine(&machine);
        let Some(factory) = machine.factory() else {
            return;
        };
        let Some(output) = menu_output(menu.slots, factory.menu_slots().len(), slot) else {
            return;
        };
        taken_from(factory, player, output)
    };
    let mut machine = crate::content::lock_machine(&machine);
    let Some(factory) = machine.factory() else {
        return;
    };
    for (taken_by, award) in awards {
        let (player, at) = if taken_by == player {
            taker
        } else if let Some(other) = recipient(host, taken_by) {
            other
        } else {
            continue;
        };
        pay(host, level, player, at, &award, factory);
    }
}

/// The index, among the factory's outputs, of the menu slot `slot`: a factory menu lists its
/// upgrade slots first and then the machine's own slots (`MekanismContainer.addSlot`), which is
/// where [`Factory::result_slots`] counts. `None` for a slot of another container or the player's
/// inventory, or a menu whose slot count does not fit the machine.
fn menu_output(menu_slots: usize, machine_slots: usize, slot: usize) -> Option<usize> {
    let own = slot.checked_sub(menu_slots.checked_sub(machine_slots)?)?;
    (own < machine_slots).then_some(own)
}

/// The take of the `slot`-th output (`Slot.onTake` → `onTakeCheck.accept`): its process owes
/// `player` its recipes and experience, paid at once. A slot that is not an output owes nothing.
fn taken_from(factory: &mut Factory, player: u128, output: usize) -> Vec<(u128, FactoryAward)> {
    let Some(process) = factory.result_slot_process(output) else {
        return Vec::new();
    };
    factory.notice_take(process, player);
    factory.pop_experience_on_takes()
}

/// The factory's tick (`TileComponentUpgrade.tickServer` → `TileEntityFactory.recalculateUpgrades`):
/// the experience a containment change put on the ground drops at the block (`xpContainmentChanged`).
pub(crate) fn drop_containment_changes(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    factory: &mut Factory,
) {
    let drops = factory.take_containment_drops();
    let centre = pos.map(|v| f64::from(v) + 0.5);
    for AwardedRecipe { id, count } in drops {
        drop_experience(host, level, centre, factory, &id, count);
    }
}

/// Every factory menu has a part, so that its takes are heard (`menu_slot_take` asks the parts
/// registered for the menu).
pub(crate) fn register_menu_parts(registrar: &mut dyn mod_api::Registrar) {
    for block in crate::content::e4::factory_blocks() {
        registrar.menu_part(block, FactoryMenuPart);
    }
}
#[derive(Default)]
pub struct FactoryMenuPart;

#[mod_api::sunrise_part]
impl MenuPart for FactoryMenuPart {
    /// A player took a stack out of a factory's output: the process's recipes and experience
    /// are paid to them (`Slot.onTake` → `OutputInventorySlot`'s take check).
    fn menu_slot_take(&self, event: &mut MenuSlotTakeEvent<'_>) {
        slot_taken(event);
    }
}

#[cfg(test)]
mod tests {
    use super::taken_from;
    use mekanism_api::energy::EnergyContainer;
    use mekanism_factories::Factory;
    use mekanism_factories::FactoryAward;
    use mekanism_machines::base::{Recipes, Upgrades};
    use mekanism_machines::smelting::{SmeltingEntry, SmeltingIndex, VanillaSmelting};
    use mekanism_menus::recipes_used::AwardedRecipe;
    use mod_api::HostTransaction;
    use mod_api::testing::FakeHost;

    #[test]
    fn a_bodyless_player_has_no_experience_drop_position() {
        let mut host = FakeHost::new();
        host.join(7, 0);
        assert!(super::recipient(&host, 7).is_none());
    }

    /// `count` of the item `id`, resolved on `host`, the host the test runs on.
    fn item(host: &mut FakeHost, id: &str, count: u32) -> mod_api::ItemStack {
        use mod_api::prelude::ItemsHost;
        crate::test_items::resolve(host);
        let id = mod_api::Identifier::parse(id).expect("a valid item id");
        let key = host.item_key(&id).expect("the resolved test item");
        mod_api::ItemStack::new(key, count).expect("a positive count")
    }

    /// The mod's recipe table over a host that holds no recipes: every type's cache is empty.
    fn empty_table(host: &FakeHost) -> Recipes {
        let tags = mekanism_recipe_lookup::chemical_tags(host);
        let context = mekanism_recipes::HostContext::with_chemical_tags(host, &tags);
        // The table reads a `&dyn Host`, the source production passes.
        let source: &dyn mod_api::Host = host;
        Recipes::fixed(std::sync::Arc::new(
            mekanism_recipe_lookup::RecipeTable::load(&context, &source),
        ))
    }

    /// A basic smelting factory whose process 2 smelted one iron ore, with the vanilla fallback
    /// `iron_ore` → `iron_ingot` (experience 0.1).
    fn smelted_once(host: &mut FakeHost) -> Factory {
        let block =
            mekanism_blocks::content::blocktype::block_type("mekanism:basic_smelting_factory")
                .expect("the smelting factory block");
        let mut factory = Factory::new(
            mekanism_blocks::content::blocktype::FactoryType::Smelting,
            mekanism_blocks::content::blocktype::FactoryTier::BASIC,
            Upgrades::for_block(block),
            0,
            // A recipe table the lookups can read. The installed one is absent in a test
            // process, and `find_for` asks it before the vanilla fallback.
            empty_table(host),
        )
        .expect("the smelting factory builds");
        let fallback = std::sync::Arc::new(VanillaSmelting::installed());
        fallback.install(
            Vec::new().into(),
            SmeltingIndex::from_entries(vec![SmeltingEntry {
                id: "minecraft:iron_ore".into(),
                items: vec![item(host, "minecraft:iron_ore", 1).item()],
                output: item(host, "minecraft:iron_ingot", 1),
                experience: 0.1,
            }]),
        );
        // A smelting factory is the item-to-item variant; its machine takes the vanilla fallback.
        let mekanism_factories::Factory::ItemToItem(smelting) = &mut factory else {
            panic!("a smelting factory is item to item");
        };
        smelting.machine.set_smelting_fallback(fallback);
        let input = factory
            .recipe_containers(2)
            .expect("three processes")
            .inputs[0]
            .clone();
        let ore = item(host, "minecraft:iron_ore", 1);
        let contents = mekanism_api::resource::LargeResourceStack::of(
            mod_api::ItemResource::of(&ore),
            i64::from(ore.count()),
        )
        .expect("a positive count");
        input
            .set_contents(contents, None)
            .expect("the fixture's slot takes its contents outside a transaction");
        let needed = i32::try_from(factory.machine().energy.needed_as_long()).unwrap_or(i32::MAX);
        host.transaction(
            |host, tx| -> Result<(), mekanism_api::energy::EnergyTransferError> {
                let inserted = factory.machine().energy.inner().insert_energy(
                    needed,
                    host,
                    tx,
                    mekanism_api::AutomationType::External,
                )?;
                assert_eq!(inserted, needed, "the buffer takes all it needs");
                Ok(())
            },
        )
        .expect("the buffer fills");
        for _ in 0..200 {
            factory.tick(host);
        }
        factory
    }

    /// A factory menu lists its upgrade slots first and the machine's own slots after them, so a
    /// click on menu slot 4 is the machine's second slot. The player's inventory slots, past the
    /// menu's own, and a menu that does not fit its machine answer `None`.
    #[test]
    fn a_menu_slot_is_the_output_after_the_upgrade_slots() {
        assert_eq!(super::menu_output(7, 5, 4), Some(2));
        assert_eq!(super::menu_output(7, 5, 0), None, "an upgrade slot");
        assert_eq!(super::menu_output(7, 5, 7), None, "the player's inventory");
        assert_eq!(
            super::menu_output(4, 5, 1),
            None,
            "a menu shorter than its machine"
        );
    }

    /// A hand take of a process's output pays the player who took it, once: the process's recipes
    /// and its last recipe's experience (`RecipeCacheLookupMonitor.java:265-295`). A second take
    /// of the same output owes nothing, and neither does a slot that is not an output.
    #[test]
    fn a_hand_take_of_an_output_pays_its_player_once() {
        let mut host = FakeHost::new();
        let mut factory = smelted_once(&mut host);
        const IRON_ORE: &str = "minecraft:iron_ore";
        let award = FactoryAward {
            recipes: vec![IRON_ORE.to_owned()],
            experience: vec![AwardedRecipe {
                id: IRON_ORE.to_owned(),
                count: 1,
            }],
        };
        // A basic factory has three outputs, one per process; process 2's is the third.
        assert!(
            taken_from(&mut factory, 7, 3).is_empty(),
            "a slot past the outputs owes nothing"
        );
        assert_eq!(taken_from(&mut factory, 7, 2), vec![(7, award)]);
        assert!(taken_from(&mut factory, 7, 2).is_empty(), "paid once");
        assert_eq!(factory.pop_experience_on_open(), FactoryAward::default());
    }
}
