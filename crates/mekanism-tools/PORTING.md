# Mekanism Package F3 — the Tools module: porting ledger

Upstream: `mekanism-src/src/tools/java/mekanism/tools/` (Mekanism 10.8.0,
branch `26.3`, 46 files / 3,344 lines).
Sunrise reference: `sunrise` (`crates/sunrise-mod-api`, `crates/sunrise-mod-vocab`).

Package F3 is `docs/mekanism-map.md` §4's `tools/java` row. Mekanism: Tools is a **separate mod**
(id `mekanismtools`, `MekanismAPI.TOOLS_MODID`), so every item id, tag, config key and lang key in
this crate is in that namespace, not `mekanism:`. It has no machines: it is six material tool and
armour sets, seven vanilla-material paxels, the paxel's recipe and the mob gear spawns.

## How the port is shaped

A Java item class here is `Item.Properties` (components) plus, for the paxel and shield, an
`Item` subclass. In Sunrise an item is a **declaration** (`mod_api::Item`, a component patch) plus
an `ItemPart` for behaviour, so:

- `material.rs` holds the `BaseMekanismMaterial` interface's defaults and the six
  `*MaterialDefaults` tables, as data plus the methods that fill in what a material does not
  override (`hoeDamage() = -attackDamageBonus()`, `paxelDurability() = 2 * durability()`, …);
- `config.rs` is Mekanism's three config files, every entry under Mekanism's own key and in
  Mekanism's own order, with the tables above as defaults;
- `items.rs` writes the component patch vanilla's `Item.Properties` builders write, from the
  live config values (`applyToolProperties`, `applySwordProperties`, `Properties.spear`,
  `humanoidArmor`, `horseArmor`, `nautilusArmor`, `ShieldItem`'s `blocks_attacks`). Mining,
  stripping, tilling, pathing, shield blocking and the spear's charge attack are therefore the
  game's own behaviour, not code here;
- `paxel.rs` is the paxel's `useOn` fallback decision (axe, then shovel);
- `recipe.rs` is `PaxelRecipe.assemble`'s durability arithmetic;
- `mob_equipment.rs` is `MobEquipmentHelper`'s roll sequence;
- `creative.rs` is `ToolsCreativeTabs`' ordering;
- `components.rs` is `mekanismtools:hp` and its durability tooltip;
- `translations.rs`/`lang.rs` are the config and text keys, built the way Java builds them.

Java's `MaterialCreator`/`VanillaPaxelMaterialCreator` are *config-backed* materials: they are
both the config declaration and the material. The Rust split is `MaterialConfig` (handles) plus
`MaterialDefaults` (the table), and `MaterialType::defaults()`/`ToolsConfigs::materials().material()`
resolve each.

## File-by-file

| Java file | Lines | Decision & target | Note |
|---|---:|---|---|
| `common/MekanismTools.java` | 65 | **Ported as wiring notes** | The `@Mod` entry point; registration is `Hooks::register` in the mod crate, so the crate exposes `all_items()`, `ToolsConfigs::register`, `Modules`-style lists and the listener decisions. |
| `common/MobEquipmentHelper.java` | 147 | **Ported** → `mob_equipment.rs` | `isZombie`/`isSkeleton`/`Piglin` classification, `getGearType`'s switch, and the roll order (armour, boots→helmet with stop rolls, then a zombie's weapon). The hook lends no random (gap 4). |
| `common/ToolsLang.java` | 23 | **Ported** → `lang.rs` | `constants.mekanismtools.mod_name`, `…pack_description`, `tooltip.mekanismtools.hp`. |
| `common/ToolsTags.java` | 47 | **Ported** → `tags.rs` | `c:mineable/paxel`, `c:tools/paxel`, the six `incorrect_for_*_tool` tags. |
| `common/config/MekanismToolsConfig.java` | 37 | **Ported** → `config.rs` | The three files in Java's order, `ToolsConfigs::register`. |
| `common/config/ToolsConfig.java` | 116 | **Ported** → `config.rs` | `mobGearSpawnRate` (general 0.1, weapon 0.01, weaponHard 0.05) and each material's eleven spawn chances. `swordChance` reuses the `sharpWeaponWeight` translation, as `ToolsConfig.java:66` does. |
| `common/config/ToolsMaterialConfig.java` | 75 | **Ported** → `config.rs` | Seven vanilla paxels then six materials, in Java's declaration order. |
| `common/config/ToolsClientConfig.java` | 41 | **Ported** → `config.rs` | `displayDurabilityTooltips`, default true. |
| `common/config/ToolsConfigTranslations.java` | 286 | **Ported** → `translations.rs` | Every key, title, tooltip and button, built from the capitalised material name. |
| `common/material/BaseMekanismMaterial.java` | 170 | **Ported** → `material.rs` | The interface's defaults as methods on `MaterialDefaults`. |
| `common/material/MaterialCreator.java` | 561 | **Ported** → `config.rs` | Every entry, key (`<prefix>ToolDurability`, …), default, range and validator. |
| `common/material/VanillaPaxelMaterialCreator.java` | 122 | **Ported** → `config.rs` | `paxelDamage` default `axeAttackDamageBaseline + 1`, validated against the material's base damage; only netherite is fire resistant. |
| `common/material/IPaxelMaterial.java` | 24 | **Ported** → `material.rs`, `config.rs` | `paxelAtkSpeed` -2.4 and `paxelDisableBlockingSeconds` = vanilla's axe 5. |
| `common/material/MaterialType.java` | 38 | **Ported** → `material.rs` | Six values in Java's order, each with its armour/tool collection. |
| `common/material/impl/{Bronze,LapisLazuli,Osmium,RefinedGlowstone,RefinedObsidian,Steel}MaterialDefaults.java` | 139–150 each | **Ported** → `material.rs` | Every overridden number, including armour toughness, knockback and per-slot durability/defence. |
| `common/recipe/PaxelRecipe.java` | 66 | **Ported (arithmetic)** → `recipe.rs` | The durability fraction; registering the serializer needs a grid-to-id seam (gap 3). |
| `common/registration/ArmorCollection.java` | 64 | **Ported** → `items.rs` | `ArmorSet`, six pieces, `asList`/`asListHumanoid` order. |
| `common/registration/ToolCollection.java` | 87 | **Ported** → `items.rs` | `ToolSet`, eight items, `asList` order. |
| `common/registries/ToolsCreativeTabs.java` | 55 | **Ported** → `creative.rs` | The module's own tab plus the two vanilla inserts, in order. |
| `common/registries/ToolsDataComponents.java` | 35 | **Ported** → `components.rs` | `mekanismtools:hp` and the appender before `minecraft:unbreakable`. |
| `common/registries/ToolsItems.java` | 101 | **Ported** → `items.rs` | Each tool's components, the paxel's `.tool(...)` and axe transformer, `setCommonProperties`'s hp and fire resistance. |
| `common/registries/ToolsRecipeSerializers.java` | 18 | **Not registered** | The id `mekanismtools:paxel` is `recipe::SERIALIZER`; see gap 3. |
| `common/advancements/ToolsAdvancements.java` | 22 | **Data only** | The six advancements are carried JSON (`data/mekanismtools/advancement`); their ids and parent chain are Mekanism's, nothing to port in code. |
| `client/**` (7 files, 245 lines) | 245 | **Not ported** | Client-only: the config screen registration (`ToolsClient`), the refined glowstone armour's full-bright model (`GlowArmor`), the shield's special model renderer (`RenderMekanismShieldItem`), recipe-viewer aliases. Sunrise has no mod-facing client model/extension API for these (gap 5); the items render through the carried models. |

## Reuse, not duplication

- **E14 (`mekanism-tools-gear`)**: the declaration helpers (`declare`, `durability`,
  `enchantable`, `equippable`), and the pattern for a component-only item.
- **A4 (`mekanism-config`)**: `ConfigSpecBuilder`, the `Cached*Value` handles, `MekanismConfigFile`
  and `register_mekanism_config`, `format_and_capitalize`.
- **A9 (`mekanism-components`)**: `UnitComponent` for `mekanismtools:hp`.

## Where the port moved, not the test

- **No `.define(key, default)` for floats**: Sunrise's config builder defines floats with a range
  only, so an unbounded Java float uses the float range and a validated one its validator's
  bounds. Every value Mekanism admits is admitted; only the TOML comment differs (gap 1).
- **`ConfigSpec::register` lends the singleton** (`&'static self`) rather than copying the spec, so
  the registered listener writes into the handles the module reads.
- **The paxel's `paxelEfficiency` config value is declared but unread**, as in Java: the
  `minecraft:tool` rule's speed is the material's `speed()` (`toPaxelToolMaterial`), not
  `paxelEfficiency()`.

## Registration the mod crate still has to do

`registrar.declare` each item of `all_items()`, `ToolsConfigs::global().register(registrar)`,
`registrar.register_tooltip_appender("mekanismtools:hp", TooltipPlacement::Before("minecraft:unbreakable"), …)`,
the creative-tab listener using `creative::tab_items`/`tools_and_utilities`/`combat`, and the
`finalize_spawn` listener calling `MobEquipment::on_living_special_spawn` once a random source is
available (gap 4).
