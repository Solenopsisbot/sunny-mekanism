# Porting ledger: package C1 — block base, states, attributes and prefab blocks

Upstream: `mekanism-src`, branch `26.3`, mod version 10.8.0. MIT,
© 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Scope: `main/java/mekanism/common/block` minus `transmitter/`, plus `block/attribute` (1,103
lines) and `block/states` (358 lines). Java lines are `wc -l`, licence header and imports
included.

Crate: `crates/mekanism-blocks` (`mekanism_blocks`).

## Dependencies

| Crate | Why |
|---|---|
| `sunrise-mod-api` | `BlockState`, `BlockPart`, hooks, `Host`/`LevelRef`/handles, `VoxelShape`, `ParticleOptions` |
| `mekanism-api` | `RelativeSide` (energy cube side table), `tier::{BaseTier, Tier}`, `text::EnumColor`, `radiation::is_radiation_enabled` |
| `mekanism-config` | `client().machine_effects`, `local().copy_block_data` |
| `mekanism-security` | `security::block::can_access` for `BlockMekanism.getDestroyProgress` |
| `mekanism-util` | `world::dismantle_block`, `voxel_shape` (box unions/rotations) |
| `log` | Mekanism's warnings for a misplaced bounding cell |

## Shape of the port

Mekanism's block classes form a hierarchy whose behaviour is data: a `BlockType` (package C2)
holds a `Map<Class, Attribute>` that `Attribute`'s static helpers consult. Rust has no class
keys, so the same facts live in an [`AttributeSet`] keyed by the attribute's own type:
`has`, `get`, `get_or_throw`, `matches` and `all` mirror `BlockType.has/get/getOrThrow` and
`Attribute.getAll`, and `add` replaces by kind as Java's `HashMap.put` does.

A Java block class becomes:

1. a **declaration** — `prefab::apply_declaration` folds the attributes into a `mod_api::Block`
   draft (state properties, default state, per-state light, shapes, spawn rule, light), and the
   prefab helpers (`tile_properties`, `glass_properties`, `multiblock_properties`) write the
   `BlockBehaviour.Properties` facts each class set; and
2. a **part** — `prefab::MekanismBlockPart`, attached once per block key, answers the block hooks
   from the same attributes. `PrefabKind` says which class it stands for (`Base`, `BaseModel`,
   `Tile`, `TileModel`, `Glass`, `BasicMultiblock`, `FactoryMachine`), which is exactly the
   difference the Java subclasses carried.

The moments `BlockTile` forwards to its tile (`tryWrench`, `openGui`, `neighborChanged`,
`onActivate`, comparator level, radiation scale) go through `tile::TileBehaviour`, which package
C3 implements and attaches with `MekanismBlockPart::with_tile`. A machine block's part still
compiles without it: `NoTile` answers `Pass` and zero, as a tile that does nothing would.

## File map

| Mekanism | Ported to | Notes |
|---|---|---|
| `attribute/Attribute.java` | `src/attribute/mod.rs` (`Attribute`, `AttributeSet`) | Class keys become typed lookups; `getAll` keeps insertion order (Java's map is unordered, so no behaviour depends on it). |
| `attribute/AttributeState.java` | `src/attribute/state.rs` (`AttributeState`, `StatePropertyDecl`, `StateValues`) | A state attribute contributes property declarations, defaults and placement values; applying them to a live state is `states::apply_values`. |
| `attribute/AttributeStateFacing.java` | `src/attribute/state.rs` (`AttributeStateFacing`, `FacePlacementType`, `rotate_direction`, `mirror_rotation`, `direction_name`) | Pitch ≥ 65 is up, ≤ −65 down; yaw quadrant via `floor(yaw*4/360+0.5) & 3`; `SELECTED_FACE` uses the clicked face, else north. Rotation/mirror follow vanilla's `Rotation.rotate` and `Mirror.getRotation` (only `LeftRight` on a Z-axis direction turns). |
| `attribute/AttributeStateActive.java` | `src/attribute/types.rs` (`AttributeStateActive`) + `attribute/constants.rs` (`ACTIVE`, `ACTIVE_LIGHT`, `ACTIVE_MELT_LIGHT`, `ACTIVE_FULL_LIGHT`) | Ambient light becomes a per-state `state_light` on `active`: 0 while inactive, `ambient_light` while active. |
| `attribute/AttributeStateOpen.java` | `src/attribute/types.rs` (`AttributeStateOpen`), `constants::OPEN` | `open` property, default false. |
| `attribute/AttributeStateBoilerValveMode.java` | `src/attribute/types.rs` (`AttributeStateBoilerValveMode`, `BoilerValveMode`) | `mode` property; `input`/`output_steam`/`output_coolant`, their lang keys and colours (`EnumColor`). |
| `attribute/AttributeCustomShape.java` | `src/attribute/types.rs` (`AttributeCustomShape`) | One shape, or one per facing; `apply_declaration` emits a `BlockShapes` keyed by `facing`. |
| `attribute/AttributeCustomSelectionBox.java` | `src/attribute/types.rs` (`AttributeCustomSelectionBox`, `CUSTOM_SELECTION_BOX_JSON/JAVA`) | Marker read by the client render package (E10); carried here. |
| `attribute/AttributeEnergy.java` | `src/attribute/types.rs` (`AttributeEnergy`, `ENERGY_STORAGE_MULTIPLIER`) | `storage = usage * max(ticks, 4) * multiplier`; `scale_for_factory(processes)` multiplies the multiplier. Config-backed usage/ticks are suppliers. |
| `attribute/AttributeEnergyStorage.java` | `src/attribute/types.rs` (`AttributeEnergyStorage`) | Live capacity supplier. |
| `attribute/AttributeFactoryType.java` | `src/attribute/types.rs` (`AttributeFactoryType`) | Carries the factory type's name; C2 owns the enum (keeps the crates acyclic). |
| `attribute/AttributeGui.java` | `src/attribute/types.rs` (`AttributeGui`) | Menu id plus optional custom title key; `has_custom_name` mirrors upstream. |
| `attribute/AttributeHasBounding.java` | `src/attribute/bounding.rs` (`AttributeHasBounding`, `HandleBoundingBlock`, `AboveOnly`, `BoundingTiles`, `main_offset`) | Place, remove and sync walk the companion cells; the tile operations are a `BoundingTiles` seam (C3 owns `TileEntityBoundingBlock`). |
| `attribute/AttributeMultiblock.java` | `src/attribute/features.rs` (`AttributeMultiblock`, `MultiblockType`) | `EXTERNAL`/`STRUCTURAL`/`INTERNAL` constants. |
| `attribute/AttributeParticleFX.java` | `src/attribute/types.rs` (`AttributeParticleFX`, `AttributeParticle`) | A dense effect repeats its supplier `density` times; the draw is a `RandomSource` supplier, and `MekanismBlockPart::animate_tick` turns the offset to the block's facing as `Vec3.yRot` does. |
| `attribute/AttributeSideConfig.java` | `src/attribute/features.rs` (`AttributeSideConfig`, `transmission::*`) | Ordered supported types; `ELECTRIC_MACHINE` (items, energy) and `ADVANCED_ELECTRIC_MACHINE` (items, chemicals, energy). E5 owns `TransmissionType`; the names here are its serialized ones. |
| `attribute/AttributeSound.java` | `src/attribute/types.rs` (`AttributeSound`) | A `SoundEventKey`; the holiday filter is A7's. |
| `attribute/AttributeTier.java` | `src/attribute/types.rs` (`AttributeTier`) | Holds `Arc<dyn Tier>`; `base_tier()` is `ITier.getBaseTier`. |
| `attribute/AttributeUpgradeable.java` | `src/attribute/types.rs` (`AttributeUpgradeable`) | The upgrade block's id; `copyStateData` is `states::copied_properties` + `copied_fluid_value`. |
| `attribute/AttributeUpgradeSupport.java` | `src/attribute/types.rs` (`AttributeUpgradeSupport`, `upgrade_tags`) | One constant per Mekanism upgrade tag. |
| `attribute/Attributes.java` | `src/attribute/features.rs` + `attribute/constants.rs` | `AttributeSecurity`, `AttributeInventory`, `AttributeComparator`, `AttributeComputerIntegration`, `AttributeRedstone`, `AttributeMobSpawn` (`NEVER`, `WHEN_NOT_FORMED`), `AttributeCustomPathType`, `AttributeRedstoneEmitter`, `AttributeCustomResistance`, `AttributeLight`. |
| `block/BlockMekanism.java` | `src/prefab/part.rs` (`MekanismBlockPart`) | Placement values, wrench dismantle, destroy progress (security + radiation), placement notice (bounding + owner), explosion notice (multiblock meltdown), comparator output, clone stack, rotate/mirror, animate tick (radiation + particle FX). Piston immovability is static per kind and set by C2's declaration. |
| `block/BlockBounding.java` | **deferred to C3** | Every method proxies to `TileEntityBoundingBlock` (shapes, use, destroy, drops, neighbours); C1 owns the cell arithmetic (`attribute/bounding.rs`) and the `TileBehaviour::proxied_shape` / `bounding_comparator_output` seams. |
| `block/BlockOre.java` | `src/block/ore.rs` (`OreBlockPart`, `description_key`) | Description key `description.mekanism.<resource>_ore`; mining XP uses the level stream lent to the block Part. |
| `block/BlockEnergyCube.java` | `src/block/energy_cube.rs` + `src/shapes.rs` | 256-entry shape table, `getIndex` bit layout, per-side configuration index, declaration facts (2 / 2.4, tool, deepslate map colour, shapes from the block entity). |
| `block/BlockCardboardBox.java` | declaration facts only | `storage` property and the unbox interaction need the cardboard tile and block data (A9/C3); see the gap file. |
| `block/BlockPersonalStorage.java`, `BlockPersonalBarrel.java`, `BlockPersonalChest.java` | declaration facts only | Ownership transfer of the stored inventory is a transaction on the tile (B8/C3). |
| `block/BlockQIOComponent.java` | declaration facts only | The placement reads the QIO frequency component (A9/E16). |
| `block/BlockRadioactiveWasteBarrel.java` | declaration facts only | The shift-click readout needs the waste barrel's chemical tank (B2/E17). |
| `block/BlockIndustrialAlarm.java` | `src/block/industrial_alarm.rs` (declaration + support rule) | `MIN_SHAPES` rotation from down; a support surface covers the footprint, checked with exact box volumes because `VoxelShape` has no boolean ops yet (Sunrise #7681). |
| `block/prefab/BlockBase.java` | `src/prefab/mod.rs` (`apply_declaration`, `PrefabKind::Base`) | Custom resistance, path type, passability and shape come from the attributes. |
| `block/prefab/BlockTile.java` | `src/prefab/mod.rs` (`tile_properties`, `PrefabKind::Tile`) | 3.5 / 16 / tool required, as `defaultProperties`. |
| `block/prefab/BlockFactoryMachine.java` | `src/prefab/mod.rs` (`PrefabKind::FactoryMachine`) | A tile block; factories' own kinds are C2/E4. |
| `block/prefab/BlockTileGlass.java` | `src/prefab/mod.rs` (`glass_properties`, `PrefabKind::Glass`) | Glass sound, 3.5 / 9.6, no occlusion, hat instrument; `should_display_fluid_overlay` answers true for glass. |
| `block/prefab/BlockBasicMultiblock.java` | `src/prefab/mod.rs` (`multiblock_properties`, `PrefabKind::BasicMultiblock`) | 5 / 9 / tool required; the interaction asks the tile for `onActivate`. |
| `block/basic/BlockBin.java`, `BlockFluidTank.java`, `BlockLogisticalSorter.java` | **deferred to C3/C4** | They are transactions, fluid-handler interaction and facing retargeting on the tile; their declaration facts (steel map colour, tank light) are noted in the gap file. |
| `block/basic/BlockChargepad.java` | **deferred (gap)** | `getCollisionShape` distinguishes `Projectile`, and the collision query has no entity class (gap). |
| `block/basic/BlockStructuralGlass.java` | **deferred to C3** | Its interaction reads the structural multiblock's formed state. |
| `block/interfaces/*.java` | `src/attribute/*` + `src/prefab/*` | `ITypeBlock` is `AttributeSet`, `IHasDescription` a description key on the part, `IHasTileEntity` the `block_entity` hook, `IColoredBlock` a name colour read (C2). |
| `block/states/BlockStateHelper.java` | `src/states.rs` | Property container, defaults, placement values, `copyStateData` names, light adjustment by `max`. |
| `block/states/FluidLogType.java`, `IFluidLogType.java`, `IStateFluidLoggable.java`, `IStateStorage.java` | `src/states.rs` (`FluidLogType`, `FluidLog`, `STORAGE_PROPERTY`) | `empty`/`water`/`lava`; light 15 for lava; waterlogged defaults; bucket fill/drain stays with the vanilla waterlogged path or C3's tank code. |
| `block/states/TransmitterType.java` | `src/states.rs` (`TransmitterType`, `TransmitterSize`) | Seven kinds, `SMALL` 6 px, `LARGE` 8 px. |
| `package-info.java` files | — | Java annotations only. |

## Constants kept exactly

- State property names: `active`, `facing`, `open`, `mode`, `storage`, `waterlogged`, `fluid_logged`.
- Property value order: facing horizontal `north, south, west, east`; all six `down, up, north,
  south, west, east`; fluid log `empty, water, lava`; boiler valve `input, output_steam,
  output_coolant`.
- Defaults: facing `north`, active `false`, open `false`, mode `input`, storage `false`,
  fluid log `empty`.
- Boiler valve lang keys: `boiler.mekanism.valve_mode_input`,
  `boiler.mekanism.valve_mode_output_steam`, `boiler.mekanism.valve_mode_output_coolant`.
- Prefab properties: `BlockTile` 3.5 hardness / 16 resistance, `BlockTileGlass` 3.5 / 9.6,
  `BlockBasicMultiblock` 5 / 9, `BlockEnergyCube` 2 / 2.4, `BlockOre` as the registry declares it.
- Energy cube: `max(ticks, 4)`, index bits `top|bottom<<1|front<<2|back<<3|left<<4|right<<5`,
  vertical bit 6, horizontal bit 7; `MapColor.DEEPSLATE` id 58.
- Industrial alarm footprint `box(5, 11, 5, 11, 16, 11)`; chargepad base `box(0, 0, 0, 16, 1, 16)`.
- Upgrade tags: `mekanism:upgrade/{simple, standard, advanced, muffling, anchor, xp, qio_filter}`.

## Deferred, and why

- Every block entity method of `BlockBounding` and the `basic/` blocks: they need C3's tile, and
  their logic is transactions and handlers (B8/C3), not block state.
- `AttributeRedstone`'s redstone-conduction rule, the dynamic mob-spawn rules and the
  alarm/chargepad per-query reads: each needs one API addition, recorded in the gap file.

# Porting ledger: package C2 — block types, machine kinds and block items

Upstream: `mekanism-src`, branch `26.3`, mod version 10.8.0. MIT,
© 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Scope: `common/content/blocktype` (BlockType, Machine, FactoryType, BlockShapes) and
`common/item/block` (782 lines), plus this package's slice of the content table
`common/registries/MekanismBlockTypes.java` — every `Machine`/`FactoryMachine`/`Factory`
declaration (registration & bootstrap is its own package, `#2` in the map).

Crate: `crates/mekanism-blocks` (`mekanism_blocks`), extended; C1 built it.

## Dependencies added

| Crate | Why |
|---|---|
| `mekanism-registration` | `BlockEntry` for a declaration's registry handle and `MekanismBlockItemDefaults`, which `BlockDeferredRegister.register` derives from a type's attributes |
| `mekanism-components` | A9's component descriptors and `AttachedSideConfig`/`AttachedEjector` presets, which a block item's patch is made of |

## Shape of the port

Mekanism's `BlockType` subclasses add defaults and nothing else, so they became constructors on one
struct ([`BlockType`](../crates/mekanism-blocks/src/content/blocktype/mod.rs)):

| Mekanism | Here |
|---|---|
| `BlockType` | `BlockType::new(description)` |
| `BlockTypeTile` | `BlockType::tile(tile_type, description)` |
| `Machine` | `BlockType::machine(tile_type, description)` |
| `Machine.FactoryMachine` | `BlockType::factory_machine(.., factory_type)` |
| `Factory` | `BlockType::factory(tile_type, original, type, tier, container)` |
| `BlockType.BlockTypeBuilder`, `BlockTypeTile.BlockTileBuilder`, `Machine.MachineBuilder`, `Factory.FactoryBuilder` | the `add`/`remove`/`copy_from` methods, plus `named`, `without_default_effects`; the builders only existed to chain `with`/`without` calls |

`BlockType::kind` (`TypeKind`) records which class a declaration stands for. `BlockType::declare`
folds the type into a `mod_api::Block` (C1's prefab properties + `apply_declaration` + the piston
rule), `BlockType::item_defaults` gives the four block-item components `BlockDeferredRegister`
derives from attributes, and `BlockType::tile_type` names the block entity by id — the seam to C3,
which owns the tile hierarchy. `BlockType::entry`/`id` give the block's registry handle.

A machine's *default particle effect* cannot be an attribute: a particle kind (`mod_api::ParticleKey`)
is a load-owned identity requested in `register`, so a static declaration cannot hold
`AttributeParticleFX`. `BlockType::has_default_effects` carries the class's effect and
`content::blocktype::parts::machine_part` adds the real attribute from `MachineParts`, which owns the
requested keys (smoke, redstone dust, radiation, the bounding block).

## File map

| Mekanism | Ported to | Notes |
|---|---|---|
| `content/blocktype/BlockType.java` | `src/content/blocktype/mod.rs` | Description key, `AttributeSet`, `has`/`get`/`getOrThrow`/`matches`/`add`/`remove`/`copy_from`/`all`; the `is`/`get(Block)` statics are `types::block_type(id)` and the type's id |
| `content/blocktype/BlockTypeTile.java` | `BlockType::tile`, `BlockType::tile_type` | `getTileType` is the block entity's id |
| `content/blocktype/Machine.java` | `BlockType::machine`, `BlockType::factory_machine` | Defaults: `ACTIVE_LIGHT`, facing, inventory, security, redstone, comparator; the effect is the part's |
| `content/blocktype/Factory.java` | `BlockType::factory` | Copies sound, factory kind and upgrade support from the machine, scales its energy by the tier's processes, adds the menu, the tier, the next tier's upgrade and the factory's shape |
| `content/blocktype/FactoryType.java` | `src/content/blocktype/factory_type.rs` | Nine kinds, serialized names, ordinals (`ByIdMap.continuous` with `WRAP`), `factory.mekanism.<kind>`, the capitalized name for a peripheral, the base machine's id |
| `common/tier/FactoryTier.java` | `factory_type.rs` (`FactoryTier`) | A7 owns the enum in `mekanism`; C2 keeps the two facts a factory reads (base tier, processes 3/5/7/9) as its own copy, the way `mekanism-capabilities` keeps `EnergyCubeTierSpec` |
| `content/blocktype/BlockShapes.java` | `src/content/blocktype/block_shapes.rs` | Generated from the Java one constant per function: the box lists are upstream's, in pixel space and in order, rotated by `mekanism_util::voxel_shape` (`rotate_horizontal`, `rotate_all`, `rotate_all_initial_down`, `rotate_all_legacy`) |
| `common/registries/MekanismBlockTypes.java` (Machine/Factory slice) | `src/content/blocktype/types.rs` | every machine kind and factory with every attribute upstream sets, plus the five QIO `BlockTypeTile` declarations; see "Kept exactly". `types::all()` answers declaration order (the factories follow the machines), which is the order the Java table declares |
| `common/item/block/MekanismBlockItem.java` | `src/item/behaviour.rs` (`DroppableContents`) | Its two overrides are contracts: dropping carried contents needs A9's containers + `item_destroyed`, and the break-reset comparison needs a component flag the API cannot ask for (gap) |
| `common/item/block/FrequencyBlockItem.java` | `src/item/block.rs` (`FrequencyItem`) | Frequency type and component id (`qio`, `teleporter`, `inventory`) |
| `common/item/block/ItemBlockQIOComponent.java` | `src/item/block.rs` (`FrequencyItem::QIO`) | The QIO frequency component; the tint follows the frequency, E16 |
| `common/item/block/ItemBlockEnergyCube.java` | `src/item/block.rs` (`energy_cube_components`, `EnergyCubeSideConfig`) | Tier + ejector + `front_out_eject` energy with `front_out_no_eject` items, and the creative tab's all-input/all-output variants |
| `common/item/block/ItemBlockBin.java` | `src/item/block.rs` (`bin_components`) | Tier + empty lock; `can_contents_drop` is the `DroppableContents` contract (a creative bin drops nothing) |
| `common/item/block/ItemBlockFluidTank.java` | `src/item/block.rs` (`fluid_tank_components`), `behaviour.rs` (`ModeItem`) | Tier, bucket mode off, edit mode `both`; the bucket interactions are E13/S3's (gap) |
| `common/item/block/ItemBlockPersonalStorage.java` | `behaviour.rs` (`GuiItem`, `DroppableContents::scalar`) | The GUI, the claim flow and the inventory are E17's; C2 keeps `container`, `open_stat` and the "one backing item" rule |
| `common/item/block/ItemBlockCardboardBox.java` | `src/item/block.rs` (`cardboard_box_components`, `CARDBOARD_BOX_STACK_SIZE`) | Block data + sixteen to a stack; picking the block up is C3/E19's tile work |
| `MekanismBlocks`' per-machine `new MekanismBlockItem(..component(..))` | `src/item/block.rs` (`machine_components`, `machine_side_config`) | Factory kind, factory tier + sorting, ejector and the machine's side-config preset, by block id |
| `MekanismBlocks`' five `QIO_*` registrations | `src/item/block.rs` (`qio_components`) | `INSERT_INTO_FREQUENCY = true` (dashboard), `AUTO`/`ROUND_ROBIN = false` and `FILTER_AWARE = EMPTY` (importer/exporter), `FUZZY`/`INVERSE = false`, `LONG_AMOUNT = 0` and `ITEM_TARGET = ItemResource.EMPTY` (adapter); the drive array adds none |
| `MekanismDataComponents`' tooltip keys | `src/item/tooltips.rs` | `tooltip.mekanism.stored_energy`, `stored`, `stored.chemical`, `stored.fluid`, `no_fluid`, `locked`, `bucket_mode`, `factory.mekanism.type`; contents are read from A9's `mekanism:energy`/`items`/`fluids`/`chemicals` |

## Kept exactly

- Machine energy: the usage field name and default, and the operation length —
  `TileEntityElectricMachine`/`AdvancedElectricMachine` 200, pump 19, plenisher 20, formulaic
  assemblicator 40, dissolution chamber/oxidizer/nutritional liquifier/pigment extractor 100,
  pressurized reaction chamber 100 (`BASE_DURATION`), nucleosynthesizer 400, modification station
  (`TICKS_PER_HALF_SECOND`) 10, everything else 1; storage is `usage * max(ticks, 4) * factory
  processes`.
- Upgrade support tags: `mekanism:upgrade_support/{simple_machine, default_machine,
  default_advanced_machine, muffling_only, anchor_only, xp_containment_only, qio_filter_handler,
  electric_pump, digital_miner, dimensional_stabilizer, nucleosynthesizer}`. **C1 had these as
  `mekanism:upgrade/*`; fixed here**, because the tag ids are what the data files are read by.
- Sounds: `mekanism:tile.machine.<name>`, with upstream's exceptions (the osmium compressor's sound
  is `...compressor`, and the precision sawmill, combiner, formulaic assemblicator, pump, plenisher,
  seismic vibrator, teleporter and dimensional stabilizer have none).
- Side orders, in GUI order: electric machine `items, energy`; advanced `items, chemicals, energy`;
  combiner and sawmill `items, energy`; infuser `chemicals, items, energy`; washer, condensentrator
  and separator `chemicals, fluids, items, energy` (separator `fluids, chemicals, items, energy`);
  reaction chamber `items, chemicals, fluids, energy`; solar neutron activator `chemicals, items`.
- State facts: `ACTIVE_LIGHT` (8) for machines, `ACTIVE` for the miner, pump, plenisher, solar
  activator, sorter and induction port, `ACTIVE_MELT_LIGHT` (13) for the heater; facing horizontal
  except the sorter and the laser family (six-way, selected face) and the teleporter and stabilizer
  (none); light 3 for the teleporter; teleporter energy storage `MekanismConfig.storage.teleporter`.
- Attribute removals upstream makes: comparator (heater, vibrator), active (teleporter), facing
  (teleporter, stabilizer), particle effect (solar activator, teleporter, vibrator, stabilizer).
- Custom shapes come from `BlockShapes`, and the digital miner, solar activator, pigmentation mixer,
  seismic vibrator and security desk take the selection-box attribute they take (`JSON`/`JAVA`).
- Bounding cells: `ABOVE_ONLY` for the solar activator, vibrator, isotopic centrifuge, pigment mixer
  and induction port; the digital miner's 3×2×3 footprint minus its own cell.
- Factory ids: `mekanism:<tier>_<kind>_factory` (`registerTieredBlock`'s
  `tier.getBaseTier().getLowerName() + "_" + type + "_factory"`), and a factory's block entity id is
  its block id. Computer peripheral names are `<Tier><Kind>Factory`.
- Item components: a machine's `FACTORY_TYPE` (string, the kind's serialized name), `FACTORY_TIER`
  (string) and `SORTING = false` (factories), `EJECTOR` (default) and `SIDE_CONFIG` (the preset);
  an energy cube's tier/ejector/side config, a bin's tier/empty lock, a fluid tank's
  tier/bucket-mode/edit-mode, a chemical tank's tier/idle dump modes/ejector/side config, a
  cardboard box's block data and 16-per-stack.
- QIO block types (`MekanismBlockTypes.java:658-699`), after the dimensional stabilizer and before
  the dynamic tank, in Java's order: drive array, dashboard, importer, exporter, redstone adapter.
  All five are `BlockTypeTile`s (no machine defaults): horizontal facing for the drive array, six-way
  from the clicked face for the other four, `SECURITY` and `ACTIVE` on all five, `INVENTORY` on the
  drive array, dashboard and exporter, `REDSTONE` on the importer and exporter, the
  `qio_filter_handler` upgrade tag (speed alone, `data/.../upgrade_support/qio_filter_handler.json`)
  on the importer and exporter, the adapter's `AttributeRedstoneEmitter`, and the five `qio*`
  peripheral names.
- QIO block-item components, one row per item, in Java's order: none for the drive array,
  `INSERT_INTO_FREQUENCY` for the dashboard, `AUTO` + `FILTER_AWARE` for the importer,
  `AUTO` + `ROUND_ROBIN` + `FILTER_AWARE` for the exporter, and `FUZZY` + `INVERSE` +
  `LONG_AMOUNT` + `ITEM_TARGET` for the redstone adapter.

## Deferred, and why

- **Block entity types** are C3's (`tile/base`, `tile/prefab`): a declaration names its tile by id
  and a part attaches C3's `TileBehaviour`. `machine_part`/`tile_part` in
  `content/blocktype/parts.rs` are the seam.
- **Non-machine block types** (`BlockTypeTile`/`BlockType` declarations for tanks, bins, cubes,
  cables, pipes, tubes, transporters, conductors, multiblocks, casings, personal storage,
  lasers, chargepad, fuelwood heater, oredictionificator, modification station, security desk,
  alarm, waste barrel, cardboard box) stay with their own packages (E3, E6, E9, E16, E17, C1),
  which use the same `BlockType`/`BlockTypeTile` primitives. C2 ports the machine kinds because
  every machine package and factory needs them. The five QIO block types are the exception: they
  landed here in wiring round 11's W56 (see "Changes W56 made").
- **Block item behaviour** (contents dropping, bucket mode, personal storage GUI, frequency tint):
  contracts in `src/item/behaviour.rs`, work in E13/E16/E17 — see `docs/gaps/port-c2.md`.
- **`ItemBlockCardboardBox.onItemUseFirst`** (pick a block up into the box) needs the cardboard
  tile and the block-data component path (C3/E19).

## Changes C2 made to C1's files

- `attribute/types.rs`: the upgrade tag ids are now upstream's `mekanism:upgrade_support/*`
  (C1 had `mekanism:upgrade/*`, which no data file carries).
- `attribute/types.rs`: `AttributeCustomShape::LazyFacing(fn() -> &[(Direction, VoxelShape)])` — a
  machine's shape is the union of hundreds of boxes, so a declaration stores the shape table's
  getter and the union is built the first time a state asks for it. `prefab::shape_declaration`
  materialises it at declaration time; the table of every machine and factory otherwise cost ~50
  seconds of debug-build shape building in the unit tests alone.

## Changes W56 made (wiring round 11)

- `content/blocktype/types.rs`: the five QIO block types land at the end of `machines()`, after
  `dimensional_stabilizer_type()`, because Java declares them there (`MekanismBlockTypes.java:
  658-699`) and a later package's `MACHINE_IDS` rows resolve them by id.
- `content/blocktype/types.rs`: `Table` keeps a declaration-order `Vec` and `all()` iterates it, so
  the documented "in declaration order" is what a caller gets (it used the `BTreeMap`'s alphabetical
  order before). `mekanism-blocks`' tests pin Java's order through it.
- `item/block.rs`: `qio_components(block_id)` is the QIO half of `machine_components`'s table. Its
  `ITEM_TARGET` row writes the empty tag directly because the component's codec is host-aware
  (`mekanism-components/src/registry.rs`'s `ItemTargetCodec`), and an empty compound is what its
  decode reads back as `None`.
- `attribute/constants.rs` already carried `QIO_FILTER_HANDLER` (`AttributeUpgradeSupport`), so the
  importer and exporter use it rather than a second copy of the tag string.
- The redstone adapter declares `AttributeRedstoneEmitter`: the brief expected the port to have no
  emitter, but `attribute/features.rs` and `prefab/part.rs` grew one since (`mekanism-generators`'
  fission logic adapter is its first user), so the stale grep does not hide the block's static
  fact. W60 wired both halves: the level is the tile's own (`TileBehaviour::redstone_level`, the
  QIO value's `getActive() && isEmitting`), and the emitter carries Java's back-face wire rule
  (`back_face_wire`, `AttributeStateFacing::facing_in`); `crates/mekanism-blocks/src/tile.rs`,
  `attribute/features.rs` and `docs/gaps/port-w56.md` hold it.

