// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The interactions of the standalone tanks, cubes and bins: the fluid tank item's cauldron
//! interaction, its one-bucket fluid container, and the comparator each storage tile answers
//! (package P52).
//!
//! | Upstream | Here |
//! |---|---|
//! | `Mekanism#registerCauldronInteractions` (`Mekanism.java:388`) | [`register_cauldron_interaction`] |
//! | `ItemBlockFluidTank.FluidTankCauldronInteraction` (`ItemBlockFluidTank.java:265–362`) | [`FluidTankCauldron`] |
//! | `ItemBlockFluidTank`'s fluid attachment (`MekanismBlocks.java:1035–1041`) | [`TankItemFluidHandler`], registered by [`register`] |
//! | `TileEntityBin`/`TileEntityFluidTank`/`TileEntityChemicalTank`/`TileEntityEnergyCube` `getRedstoneLevel` | `mekanism_standalone`'s `part.rs`, the tile's `read_comparator_level` |
//!
//! # The cauldron interaction
//!
//! Java registers one `CauldronInteraction` for the `#mekanism:fluid_tanks` **item** tag over
//! every cauldron dispatcher (`registerToAll`). A held tank item in bucket mode acts as a bucket:
//! it takes a cauldron's fluid when it can hold any of it, and gives its own fluid when it cannot,
//! all of it in one server transaction (`FluidTankCauldronInteraction.interact`,
//! `ItemBlockFluidTank.java:275–362`). The interaction never commits on a partial move: what the
//! destination takes is what the source must give, or the transaction is closed uncommitted.
//!
//! # The item's fluid
//!
//! Java's tank block item carries `mekanism:fluids` as its own container
//! (`FluidTanksBuilder.addContainer(ComponentBackedFluidTankFluidTank::create)`), so the item can
//! be filled and drained like a tank. [`TankItemFluidHandler`] fronts
//! [`ComponentBackedFluidTankFluidTank`] as `ITEM_FLUIDS`, which is what the cauldron interaction
//! and the gauge dropper's `ItemPlace` reach.
//!
//! # What is still held
//!
//! - The tank/cube/bin block items do not yet attach their tier, bucket mode, edit mode and dump
//!   mode components (`docs/gaps/port-w19.md`'s item-component row): [`register`] reads the tier
//!   from the item, as Java's `create` does, so a tank item without the component offers no
//!   handler. The one-line extend is in `docs/gaps/port-p52.md`.
//! - The four tiles' contents are not written into their saved compound yet, so a broken tank's
//!   item carries no fluid and a placed one starts empty. `docs/gaps/port-p52.md` carries the
//!   `part.rs` call sites and the two helpers this package adds for them.
//! - A standalone tank has no menu, so `PacketDropperUse` cannot reach one: the gauge dropper
//!   dispatch asks the open menu's machine (`ServerActions::dropper_tanks`). Held in
//!   `docs/gaps/port-p52.md`.

use std::sync::Arc;

use mekanism_api::AutomationType;
use mekanism_api::fluid::FluidResource;
use mekanism_components::ComponentBackedFluidTankFluidTank;
use mekanism_components::registry::descriptors;
use mod_api::{
    CauldronDecision, CauldronUse, HostTransaction, Interaction, ItemPlace, Overanswered,
    RegisterCauldronInteractionEvent, Registrar, ResourceHandler, ServerHost, StatType,
    TransactionContext, TransactionError,
};

/// The five fluid tank block items (`MekanismBlocks`' `_fluid_tank` rows).
pub const FLUID_TANK_ITEMS: [&str; 5] = [
    "mekanism:basic_fluid_tank",
    "mekanism:advanced_fluid_tank",
    "mekanism:elite_fluid_tank",
    "mekanism:ultimate_fluid_tank",
    "mekanism:creative_fluid_tank",
];

/// `MekanismTags.BlockItems.FLUID_TANKS` (`mekanism:fluid_tanks`), the item tag
/// `Mekanism#registerCauldronInteractions` registers the interaction for.
pub const FLUID_TANK_ITEM_TAG: &str = "mekanism:fluid_tanks";

/// `FluidTankCauldronInteraction.INSTANCE`: the fluid tank item acting as a bucket on a cauldron.
#[derive(Clone, Copy, Debug, Default)]
pub struct FluidTankCauldron;

impl Interaction for FluidTankCauldron {
    fn interact(&self, host: &mut dyn ServerHost, input: &CauldronUse) -> CauldronDecision {
        match self.transfer(host, input) {
            Ok(true) => CauldronDecision::Success,
            Ok(false) => CauldronDecision::Pass,
            Err(error) => {
                log::error!(
                    "{LOG_TAG} fluid tank cauldron interaction at {:?}: {error}",
                    input.pos,
                    LOG_TAG = crate::LOG_TAG
                );
                CauldronDecision::Pass
            }
        }
    }
}

impl FluidTankCauldron {
    /// `FluidTankCauldronInteraction#interact`'s body: the move it made, or `false` for Java's
    /// `TRY_WITH_EMPTY_HAND`.
    fn transfer(&self, host: &mut dyn ServerHost, input: &CauldronUse) -> Result<bool, String> {
        // `stack.getItem() instanceof ItemBlockFluidTank && tank.getMode(stack)`
        // (`ItemBlockFluidTank.java:281`).
        let Some(item) = input.held.item().id(&*host) else {
            return Ok(false);
        };
        if !FLUID_TANK_ITEMS.contains(&item) {
            return Ok(false);
        }
        let item = item.to_owned();
        if !input.held.get(&descriptors::BUCKET_MODE).unwrap_or(false) {
            return Ok(false);
        }
        // `ItemAccessUtils.playerHandAccess(player, hand, true)` and
        // `getOneByOneFluidHandler` (`ItemBlockFluidTank.java:254–262`, `:284`): one item at a
        // time, which is what keeps a stacked tank item to one tank's worth of fluid.
        let hand = ItemPlace::OneByOne(Box::new(ItemPlace::PlayerHand {
            player: input.player.uuid(),
            hand: input.hand,
        }));
        let Some(tank) = hand.capability(host, &mod_api::ITEM_FLUIDS) else {
            return Ok(false);
        };
        if tank.size(host) == 0 {
            return Ok(false);
        }
        // `Capabilities.FLUID.getCapabilityIfLoaded(level, pos, state, null, Direction.UP)`
        // (`ItemBlockFluidTank.java:292`).
        let Some(cauldron) = input.level.capability(
            host,
            &mod_api::FLUIDS,
            input.pos,
            Some(mod_api::Direction::Up),
        ) else {
            return Ok(false);
        };

        // The fluid to move and how much: what the tank takes from a filled cauldron, else what
        // the tank holds for an empty one (`ItemBlockFluidTank.java:301–329`).
        let mut taking: Option<(FluidResource, i32)> = None;
        for index in 0..cauldron.size(host) {
            let Some(resource) = cauldron.resource(host, index) else {
                continue;
            };
            let amount = cauldron.amount_int(host, index);
            if amount <= 0 {
                continue;
            }
            let accepted = simulate(host, |host, tx| {
                tank.insert_at(
                    host,
                    tx,
                    0,
                    &resource,
                    u32::try_from(amount).unwrap_or(u32::MAX),
                )
            })?;
            if accepted > 0 {
                taking = Some((resource, accepted.min(i32::MAX as u32) as i32));
                break;
            }
        }
        let (resource, amount, filling_cauldron) = match taking {
            Some((resource, amount)) => (resource, amount, false),
            None => {
                let Some(resource) = tank.resource(host, 0) else {
                    return Ok(false);
                };
                let held = tank.amount_int(host, 0);
                if held <= 0 {
                    return Ok(false);
                }
                let available = simulate(host, |host, tx| {
                    tank.extract_at(host, tx, 0, &resource, held as u32)
                })?;
                if available == 0 {
                    return Ok(false);
                }
                (resource, available.min(i32::MAX as u32) as i32, true)
            }
        };
        if amount <= 0 {
            return Ok(false);
        }

        // `tryTransfer` (`ItemBlockFluidTank.java:334–361`): fill the destination with what the
        // source will give, and commit only when both sides moved the same amount.
        let (fill, drain): (
            &dyn ResourceHandler<FluidResource>,
            &dyn ResourceHandler<FluidResource>,
        ) = if filling_cauldron {
            (&*cauldron, &*tank)
        } else {
            (&*tank, &*cauldron)
        };
        let moved = host.transaction(|host, tx| -> Result<Option<i32>, Abort> {
            let inserted = fill
                .insert(host, tx, &resource, amount as u32)
                .map_err(|error| Abort::Failed(format!("destination insert: {error:?}")))?;
            if inserted == 0 {
                return Err(Abort::Refused);
            }
            let extracted = drain
                .extract(host, tx, &resource, inserted)
                .map_err(|error| Abort::Failed(format!("source extraction: {error:?}")))?;
            if extracted != inserted {
                // Java closes the transaction uncommitted, so a partial move leaves both sides.
                return Err(Abort::Refused);
            }
            if let Some(key) = resource.fluid().key()
                && let Err(error) = input.level.play_fluid_effects(
                    host,
                    input.pos,
                    key,
                    !filling_cauldron,
                    Some(input.player),
                    tx,
                )
            {
                // The fluid still moves; a host that cannot queue the bucket's sound is not a
                // reason to refuse the interaction, so it is logged rather than hidden.
                log::debug!(
                    "{LOG_TAG} fluid tank cauldron effects: {error:?}",
                    LOG_TAG = crate::LOG_TAG
                );
            }
            Ok(Some(inserted.min(i32::MAX as u32) as i32))
        });
        let moved = match moved {
            Ok(moved) => moved,
            Err(TransactionError::Aborted(Abort::Refused)) => None,
            Err(TransactionError::Aborted(Abort::Failed(error))) => return Err(error),
            Err(error) => return Err(format!("cauldron transfer: {error:?}")),
        };
        let Some(moved) = moved else {
            return Ok(false);
        };

        // `player.awardStat(filledCauldron ? Stats.FILL_CAULDRON : Stats.USE_CAULDRON)` and
        // `player.awardStat(Stats.ITEM_USED.get(usedItem))` (`ItemBlockFluidTank.java:344–345`).
        input.player.award_stat(
            host,
            StatType::Custom,
            if filling_cauldron {
                "minecraft:fill_cauldron"
            } else {
                "minecraft:use_cauldron"
            },
            1,
        );
        input
            .player
            .award_stat(host, StatType::Used, item.as_str(), 1);
        log::trace!(
            "{LOG_TAG} cauldron moved {moved} mB",
            LOG_TAG = crate::LOG_TAG
        );
        Ok(true)
    }
}

/// Why a cauldron transfer did not commit: Java's uncommitted `try` block (`Hidden`) or a host
/// error (`Failed`).
#[derive(Debug)]
enum Abort {
    /// The transfer was refused; both sides stay as they were.
    Refused,
    /// The host failed the move.
    Failed(String),
}

/// Java's `try (Transaction simulation = Transaction.open(transaction))` around a probe: the
/// writes run and are rolled back, answering what they did.
fn simulate<T>(
    host: &mut dyn ServerHost,
    run: impl FnOnce(
        &mut dyn ServerHost,
        &TransactionContext,
    ) -> Result<T, TransactionError<Overanswered>>,
) -> Result<T, String> {
    match host.transaction(
        |host, tx| -> Result<(), Result<T, TransactionError<Overanswered>>> { Err(run(host, tx)) },
    ) {
        Err(TransactionError::Aborted(result)) => result.map_err(|error| describe(&error)),
        Err(TransactionError::InvalidContext) => {
            Err(String::from("simulate: invalid transaction context"))
        }
        Err(TransactionError::Unavailable) => {
            Err(String::from("simulate: transaction unavailable"))
        }
        Err(TransactionError::CommitRefused) => Err(String::from("simulate: commit refused")),
        Ok(()) => Err(String::from("a simulation cannot commit")),
    }
}

/// A simulated move's refusal as a message. `Overanswered` carries no `Display`, so the owner it
/// names is reported with its `Debug`.
fn describe(error: &TransactionError<Overanswered>) -> String {
    match error {
        TransactionError::InvalidContext => String::from("invalid transaction context"),
        TransactionError::Unavailable => String::from("transaction unavailable"),
        TransactionError::CommitRefused => String::from("commit refused"),
        TransactionError::Aborted(overanswered) => {
            format!("a handler answered more than it was asked: {overanswered:?}")
        }
    }
}

/// `Hooks::register_cauldron_interaction`: `Mekanism#registerCauldronInteractions`
/// (`Mekanism.java:388–390`), the one registration over
/// [`FLUID_TANK_ITEM_TAG`].
pub fn register_cauldron_interaction(event: &mut RegisterCauldronInteractionEvent<'_>) {
    if let Err(error) = event
        .interactions
        .register_tag_to_all(FLUID_TANK_ITEM_TAG, Arc::new(FluidTankCauldron))
    {
        log::error!(
            "{LOG_TAG} fluid tank cauldron interaction refused: {error:?}",
            LOG_TAG = crate::LOG_TAG
        );
    }
}

/// The tank block item's fluid container as an item capability (`FluidTanksBuilder
/// .addContainer(ComponentBackedFluidTankFluidTank::create)`, `MekanismBlocks.java:1035–1041`).
///
/// The tier is the item's own `mekanism:tier/fluid_tank` component, exactly as Java's
/// `ComponentBackedFluidTankFluidTank.create` reads it, so the creative tank item simulates its
/// moves instead of storing them.
pub struct TankItemFluidHandler {
    tank: ComponentBackedFluidTankFluidTank,
}

impl TankItemFluidHandler {
    /// The handler over `place`'s tank item, when the item carries a tier.
    pub fn for_place(place: &ItemPlace, host: &mut dyn ServerHost) -> Option<Self> {
        ComponentBackedFluidTankFluidTank::from_place(place.clone(), 0, host)
            .map(|tank| Self { tank })
    }

    /// The tank behind the handler.
    pub const fn tank(&self) -> &ComponentBackedFluidTankFluidTank {
        &self.tank
    }
}

impl ResourceHandler<FluidResource> for TankItemFluidHandler {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        1
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<FluidResource> {
        if index != 0 {
            return None;
        }
        self.tank.tank().as_stack(host).into_resource()
    }

    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> i64 {
        if index != 0 {
            return 0;
        }
        self.tank.tank().as_stack(host).amount()
    }

    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&FluidResource>,
    ) -> i64 {
        if index != 0 {
            return 0;
        }
        self.tank.tank().inner().capacity_as_long(&*host, resource)
    }

    /// Java's `AutomatedResourceHandler.manual` wraps the item handler's moves, which is the
    /// automation type `ComponentBackedResourceContainer`'s manual bypass rate limit reads.
    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &FluidResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let asked = amount.min(i32::MAX as u32) as i32;
        self.tank
            .insert(resource, asked, host, tx, AutomationType::Manual)
            .map(|moved| moved.max(0) as u32)
            .map_err(mekanism_api::resource::TransferError::into_transaction_error)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &FluidResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let asked = amount.min(i32::MAX as u32) as i32;
        self.tank
            .extract(resource, asked, host, tx, AutomationType::Manual)
            .map(|moved| moved.max(0) as u32)
            .map_err(mekanism_api::resource::TransferError::into_transaction_error)
    }
}

/// `Hooks::register`'s tank-interaction half: one `ITEM_FLUIDS` provider per fluid tank block
/// item, which is `ItemBlockFluidTank`'s own fluid container.
pub fn register(registrar: &mut dyn Registrar) {
    for id in FLUID_TANK_ITEMS {
        registrar.item_capability(&mod_api::ITEM_FLUIDS, id, |host, place| {
            let handler: Box<dyn ResourceHandler<FluidResource>> =
                Box::new(TankItemFluidHandler::for_place(place, host)?);
            Some(handler)
        });
    }
}

/// The one-bucket amount a cauldron holds at a level: `FluidType.BUCKET_VOLUME`
/// (`NetNeoForge`'s cauldron content, `docs`' "cauldron's thirds").
pub const BUCKET_VOLUME: u32 = mekanism_config::tier::BUCKET_VOLUME as u32;

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::resource::ResourceContainer;
    use mekanism_api::tier::BaseTier;
    use mekanism_standalone::part::TankHandler;
    use mekanism_test_host::TestHost;
    use mod_api::LevelHost;
    use mod_api::prelude::{BlockStatesHost, ItemsHost, PlayersHost};
    use mod_api::testing::{FakeTank, with_mods};
    use mod_api::{Hand, Hooks, Identifier, ItemStack, ModEntry, Mods, RegistrationContext};

    const PLAYER: u128 = 7;

    /// The registration half this package adds, as the game installs it.
    struct TankInteractions;

    #[mod_api::__subscriptions]
    impl Hooks for TankInteractions {
        fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
            super::register(registrar);
        }

        fn blocks(&self, context: &RegistrationContext, event: &mut mod_api::BlocksEvent<'_>) {
            crate::standalone::register_blocks(context, event);
        }
    }

    fn entries() -> Vec<ModEntry> {
        vec![ModEntry::new("mekanism", Box::new(TankInteractions))]
    }

    /// Installs the tank block items and this package's item capability, then runs `test`.
    fn with_tanks(test: impl FnOnce()) {
        let mods: Mods = entries().into();
        with_mods(mods, move || {
            mod_api::__private::part_tests::install_parts_fixture(&entries())
                .expect("the tank declarations and the fluid container register");
            test();
        });
    }

    fn host() -> TestHost {
        let mut host = TestHost::default();
        crate::test_items::resolve(&mut host.fake);
        host.fake
            .registries
            .resolve_fluids(["minecraft:water", "minecraft:lava"])
            .expect("the cauldron's fluids resolve");
        host.fake.registries.fluid_sounds(
            "minecraft:water",
            "minecraft:item.bucket.fill",
            "minecraft:item.bucket.empty",
        );
        host.fake.join(PLAYER, 41);
        host
    }

    fn tank_stack(host: &mut TestHost, tier: BaseTier) -> ItemStack {
        let id = Identifier::parse("mekanism:basic_fluid_tank").expect("a valid item id");
        let mut stack = ItemStack::of(host.fake.item_key(&id).expect("the tank item resolves"));
        stack
            .set(&descriptors::FLUID_TANK_TIER, tier)
            .expect("the tier component");
        stack
            .set(&descriptors::BUCKET_MODE, true)
            .expect("the bucket mode");
        stack
    }

    fn hold(host: &mut TestHost, stack: &ItemStack) {
        let player = host
            .fake
            .players
            .get_mut(PLAYER)
            .expect("the player joined");
        player.selected_slot = 0;
        player.slots.insert(0, stack.clone());
    }

    /// A cauldron holding `amount` mB of `fluid`, with the one level of a vanilla cauldron.
    fn cauldron(host: &mut TestHost, fluid: &str, amount: u32) -> [i32; 3] {
        let pos = [3, 64, 5];
        host.fake.level.set_block(pos, "minecraft:water_cauldron");
        let key = host.fake.fluid_key(fluid).expect("the fluid resolves");
        let mut tank = FakeTank::new(BUCKET_VOLUME);
        tank.held = (amount > 0).then(|| mod_api::FluidStack::new(key, amount));
        let entity = host.fake.level.block_entity(pos);
        entity.tanks = vec![tank];
        pos
    }

    fn cauldron_amount(host: &TestHost, pos: [i32; 3]) -> u32 {
        host.fake
            .level
            .block_entity_at(pos)
            .and_then(|entity| entity.tanks.first())
            .map_or(0, FakeTank::amount)
    }

    /// The held item's `mekanism:fluids` as its own container, as the cauldron interaction reads
    /// it.
    fn tank_of(host: &mut TestHost) -> Option<(FluidResource, i64)> {
        let place = ItemPlace::PlayerHand {
            player: PLAYER,
            hand: Hand::Main,
        };
        let handler = TankItemFluidHandler::for_place(&place, host)?;
        Some((handler.resource(host, 0)?, handler.amount(host, 0)))
    }

    /// What `player` has counted of `kind` `key`, from the fixture's own counter table
    /// (`Player.awardStat`).
    fn stat(
        host: &TestHost,
        player: mod_api::PlayerRef,
        kind: mod_api::StatType,
        key: &str,
    ) -> i32 {
        host.player_stats
            .get(&(player, kind, key.to_owned()))
            .copied()
            .unwrap_or(0)
    }

    fn interact(host: &mut TestHost, pos: [i32; 3], stack: &ItemStack) -> CauldronDecision {
        let level = host.fake.level.level();
        let state = LevelHost::block_state(&host.fake, pos).expect("the cauldron's state");
        let player = host.fake.player(PLAYER).expect("the player");
        let input = CauldronUse {
            level,
            pos,
            state,
            player,
            hand: Hand::Main,
            held: stack.clone(),
            underwater: false,
            creative: false,
        };
        FluidTankCauldron.interact(host, &input)
    }

    /// `FluidTankCauldronInteraction` (`ItemBlockFluidTank.java:275-362`): a full water cauldron
    /// gives a tank item in bucket mode exactly one bucket, and no more.
    #[test]
    fn a_full_cauldron_fills_the_tank_item_with_one_bucket() {
        with_tanks(|| {
            let mut host = host();
            let water = host.fake.fluid_key("minecraft:water").expect("water");
            let pos = cauldron(&mut host, "minecraft:water", BUCKET_VOLUME);
            let stack = tank_stack(&mut host, BaseTier::Basic);
            hold(&mut host, &stack);
            assert_eq!(interact(&mut host, pos, &stack), CauldronDecision::Success);
            let (resource, amount) = tank_of(&mut host).expect("the item holds water");
            assert_eq!(resource.fluid().key(), Some(water));
            assert_eq!(amount, i64::from(BUCKET_VOLUME));
            assert_eq!(cauldron_amount(&host, pos), 0, "the cauldron is empty");
            // `player.awardStat(Stats.USE_CAULDRON)` and `Stats.ITEM_USED.get(usedItem)`
            // (`ItemBlockFluidTank.java:344-345`), awarded once the move committed.
            let player = host.fake.player(PLAYER).expect("the player");
            assert_eq!(
                stat(
                    &host,
                    player,
                    mod_api::StatType::Custom,
                    "minecraft:use_cauldron"
                ),
                1
            );
            assert_eq!(
                stat(
                    &host,
                    player,
                    mod_api::StatType::Used,
                    "mekanism:basic_fluid_tank"
                ),
                1
            );
        });
    }

    /// The other direction: an empty cauldron takes one bucket out of the tank item
    /// (`ItemBlockFluidTank.java:309-329`).
    #[test]
    fn an_empty_cauldron_takes_one_bucket_from_the_tank_item() {
        with_tanks(|| {
            let mut host = host();
            let pos = cauldron(&mut host, "minecraft:water", 0);
            let stack = tank_stack(&mut host, BaseTier::Basic);
            hold(&mut host, &stack);
            fill_item(&mut host, "minecraft:water", BUCKET_VOLUME as i32);
            assert_eq!(cauldron_amount(&host, pos), 0);
            assert_eq!(interact(&mut host, pos, &stack), CauldronDecision::Success);
            assert_eq!(cauldron_amount(&host, pos), BUCKET_VOLUME);
            assert_eq!(
                tank_of(&mut host).map(|(_, amount)| amount),
                None,
                "the item gave its only bucket"
            );
            // `player.awardStat(Stats.FILL_CAULDRON)` and `Stats.ITEM_USED.get(usedItem)`
            // (`ItemBlockFluidTank.java:344-345`).
            let player = host.fake.player(PLAYER).expect("the player");
            assert_eq!(
                stat(
                    &host,
                    player,
                    mod_api::StatType::Custom,
                    "minecraft:fill_cauldron"
                ),
                1
            );
            assert_eq!(
                stat(
                    &host,
                    player,
                    mod_api::StatType::Used,
                    "mekanism:basic_fluid_tank"
                ),
                1
            );
        });
    }

    /// How many `name` game events the level played.
    fn event_count(host: &TestHost, name: &str) -> usize {
        host.fake
            .game_events
            .iter()
            .filter(|event| event.event == name)
            .count()
    }

    /// The bucket's sound and game event, as Java plays them on commit
    /// (`ItemBlockFluidTank.java:347-352`): `SoundActions.BUCKET_FILL` and
    /// `minecraft:fluid_pickup` when the tank item takes the cauldron's fluid, and the empty sound
    /// with `minecraft:fluid_place` when it gives its own.
    #[test]
    fn the_cauldron_plays_the_bucket_sound_and_game_event_on_commit() {
        with_tanks(|| {
            let mut host = host();
            let full = cauldron(&mut host, "minecraft:water", BUCKET_VOLUME);
            let stack = tank_stack(&mut host, BaseTier::Basic);
            hold(&mut host, &stack);
            assert_eq!(interact(&mut host, full, &stack), CauldronDecision::Success);
            assert_eq!(
                event_count(&host, "minecraft:fluid_pickup"),
                1,
                "draining the cauldron"
            );
            assert_eq!(event_count(&host, "minecraft:fluid_place"), 0);
            assert_eq!(host.fake.sounds.len(), 1);
            assert_eq!(host.fake.sounds[0].sound, "minecraft:item.bucket.fill");
            host.transaction(|_, _| Ok::<_, ()>(())).unwrap();
            assert_eq!(event_count(&host, "minecraft:fluid_pickup"), 1);
            assert_eq!(host.fake.sounds.len(), 1);
        });
        with_tanks(|| {
            let mut host = host();
            let empty = cauldron(&mut host, "minecraft:water", 0);
            let stack = tank_stack(&mut host, BaseTier::Basic);
            hold(&mut host, &stack);
            fill_item(&mut host, "minecraft:water", BUCKET_VOLUME as i32);
            assert_eq!(
                interact(&mut host, empty, &stack),
                CauldronDecision::Success
            );
            assert_eq!(
                event_count(&host, "minecraft:fluid_place"),
                1,
                "filling the cauldron"
            );
            assert_eq!(event_count(&host, "minecraft:fluid_pickup"), 0);
            assert_eq!(host.fake.sounds.len(), 1);
            assert_eq!(host.fake.sounds[0].sound, "minecraft:item.bucket.empty");
        });
    }

    #[test]
    fn an_outer_abort_discards_nested_fluid_effects() {
        with_tanks(|| {
            let mut host = host();
            let pos = cauldron(&mut host, "minecraft:water", BUCKET_VOLUME);
            let level = host.fake.level.level();
            let water = host.fake.fluid_key("minecraft:water").unwrap();
            let player = host.fake.player(PLAYER).unwrap();
            let result = host.transaction(|host, _| -> Result<(), ()> {
                host.transaction(|host, tx| -> Result<(), ()> {
                    assert!(
                        level
                            .play_fluid_effects(host, pos, water, true, Some(player), tx)
                            .unwrap()
                    );
                    Ok(())
                })
                .expect("the nested transaction commits");
                Err(())
            });
            assert!(matches!(result, Err(TransactionError::Aborted(()))));
            assert!(host.fake.game_events.is_empty());
            assert!(host.fake.sounds.is_empty());

            // An aborted pickup must not be published by the next commit.
            host.transaction(|_, _| Ok::<_, ()>(())).unwrap();
            assert!(host.fake.game_events.is_empty());
            assert!(host.fake.sounds.is_empty());
        });
    }

    /// A refused transfer moves nothing on either side: the cauldron holds water and the item's
    /// tank holds lava, so neither can take the other's fluid (`tryTransfer`'s
    /// `TRY_WITH_EMPTY_HAND`, `ItemBlockFluidTank.java:334-361`).
    #[test]
    fn a_refused_transfer_leaves_both_sides_as_they_were() {
        with_tanks(|| {
            let mut host = host();
            let water = host.fake.fluid_key("minecraft:water").expect("water");
            let lava = host.fake.fluid_key("minecraft:lava").expect("lava");
            let pos = cauldron(&mut host, "minecraft:water", BUCKET_VOLUME);
            let stack = tank_stack(&mut host, BaseTier::Basic);
            hold(&mut host, &stack);
            fill_item(&mut host, "minecraft:lava", 500);
            assert_eq!(interact(&mut host, pos, &stack), CauldronDecision::Pass);
            let (resource, amount) = tank_of(&mut host).expect("the item keeps its lava");
            assert_eq!(resource.fluid().key(), Some(lava));
            assert_eq!(amount, 500);
            assert_eq!(cauldron_amount(&host, pos), BUCKET_VOLUME);
            assert!(
                host.fake
                    .players
                    .get(PLAYER)
                    .unwrap()
                    .slots
                    .contains_key(&0),
                "the held tank item is still there"
            );
            let (resource, _) = tank_of(&mut host).expect("the same item");
            assert_ne!(resource.fluid().key(), Some(water), "no water went in");
        });
    }

    /// A tank item that is not in bucket mode is left alone (`ItemBlockFluidTank.java:281`).
    #[test]
    fn bucket_mode_off_skips_the_item() {
        with_tanks(|| {
            let mut host = host();
            let pos = cauldron(&mut host, "minecraft:water", BUCKET_VOLUME);
            let mut stack = tank_stack(&mut host, BaseTier::Basic);
            stack
                .set(&descriptors::BUCKET_MODE, false)
                .expect("the bucket mode");
            hold(&mut host, &stack);
            assert_eq!(interact(&mut host, pos, &stack), CauldronDecision::Pass);
            assert_eq!(cauldron_amount(&host, pos), BUCKET_VOLUME);
            assert_eq!(tank_of(&mut host), None);
        });
    }

    /// The block tank itself: an empty one takes what is offered, a full one refuses it, and the
    /// creative tier accepts an external push without storing it (`FluidTankFluidTank`'s creative
    /// branch, `FluidTankFluidTank.java`).
    #[test]
    fn a_block_tank_takes_in_empty_full_and_creative_modes() {
        with_tanks(|| {
            let mut host = host();
            let water = host
                .fake
                .fluid_key("minecraft:water")
                .map(|key| FluidResource::of(&mod_api::FluidStack::new(key, 1)))
                .expect("water resolves");
            let tank = |tier: BaseTier| {
                let state = Arc::new(mekanism_standalone::fluid_tank::FluidTankTileState::new(
                    mekanism_standalone::tier::StorageTier::fluid_tank(tier),
                    Arc::new(std::sync::atomic::AtomicI64::new(0)),
                    |_| None,
                ));
                state.fluid_tank()
            };
            // Empty: a move of one bucket goes in whole.
            let empty = Arc::new(tank(BaseTier::Basic));
            let handler = TankHandler::new(Arc::clone(&empty));
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    handler
                        .insert_at(host, tx, 0, &water, BUCKET_VOLUME)
                        .map_err(|_| ())?,
                    BUCKET_VOLUME
                );
                Ok(())
            })
            .expect("the insert commits");
            assert_eq!(empty.amount_as_long(), i64::from(BUCKET_VOLUME));
            // Full: the same 1,000 mB is refused, and the tank still holds its capacity.
            let full = Arc::new(tank(BaseTier::Basic));
            host.transaction(|host, tx| -> Result<(), ()> {
                full.set_contents_parts(Some(water.clone()), 32_000, Some((host, tx)))
                    .map_err(|_| ())
            })
            .expect("the contents commit");
            let handler = TankHandler::new(Arc::clone(&full));
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    handler
                        .insert_at(host, tx, 0, &water, BUCKET_VOLUME)
                        .map_err(|_| ())?,
                    0
                );
                Ok(())
            })
            .expect("the refused insert commits nothing");
            assert_eq!(full.amount_as_long(), 32_000);
            // Creative: an external push is accepted and voided, so the tank stays empty.
            let creative = Arc::new(tank(BaseTier::Creative));
            let handler = TankHandler::new(Arc::clone(&creative));
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    handler
                        .insert_at(host, tx, 0, &water, BUCKET_VOLUME)
                        .map_err(|_| ())?,
                    BUCKET_VOLUME
                );
                Ok(())
            })
            .expect("the creative insert commits");
            assert_eq!(creative.amount_as_long(), 0);
            assert!(creative.is_creative());
        });
    }

    /// Fills the held tank item's own container, as a cauldron interaction would.
    fn fill_item(host: &mut TestHost, fluid: &str, amount: i32) {
        let key = host.fake.fluid_key(fluid).expect("the fluid resolves");
        let resource = FluidResource::of(&mod_api::FluidStack::new(key, 1));
        let place = ItemPlace::PlayerHand {
            player: PLAYER,
            hand: Hand::Main,
        };
        let handler = TankItemFluidHandler::for_place(&place, host).expect("the item's tank");
        host.transaction(|host, tx| -> Result<(), ()> {
            handler
                .insert_at(host, tx, 0, &resource, amount as u32)
                .map_err(|error| {
                    eprintln!("item tank insert: {error:?}");
                })?;
            Ok(())
        })
        .expect("the item's tank takes the fluid");
    }
}
