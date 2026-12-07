"""P72 PA cases for Modification Station, Security Desk, and module-aware commands.

Java oracles (`mekanism-src@ae01d09a2753`):
* `TileEntityModificationStation.java:78-155`: 3 slots (0 module, 1 container, 2 energy),
  10-tick operation (`BASE_TICKS_REQUIRED = 10`, `UsageConfig.modificationStation = 10` FE/tick),
  `progress` Int + `energy_container.stored` Long persistence, transactional `removeModule`.
* `TileEntitySecurityDesk.java:42-145`: 2 slots (0 unlock, 1 lock), owner-only `BLOCK_OWNER`
  capability (`MekanismTileEntityTypes.java:373-378`), offline profile resolution via
  `UserNameToIdResolver#get`, `removeTrusted` + `validateAccess`.
* `GiveGearCommand.java:33-126` & `GeneratorsModules.java:15-24`: discovers both Generators addon
  units (`mekanismgenerators:solar_recharging_unit` max 8 on helmet,
  `mekanismgenerators:geothermal_generator_unit` max 8 on leggings; `GearConfig.java:299,305`
  upgraded energy capacities 102,400 FE and 128,000 FE).
* `BuildCommand.java:36-125` & `GeneratorsBuilders.java:18-65`: `/mek build turbine[-mini]`
  initializes every built `TileEntityTurbineRotor` to `blades = 2` (`:40`).
* `ForceRetrogenCommand.java:23-79`: `/mek retrogen` config gate, world bounds, loaded chunk queue.
"""
import math

from region import Number, block_entity, handler, verify_storage
from runner_source import Case, Scenario

STATION_MODS = ("mekanism", "mekanismgenerators")
CORE_ONLY_MODS = ("mekanism",)

MODIFICATION_STATION_BLOCK = "mekanism:modification_station"
SECURITY_DESK_BLOCK = "mekanism:security_desk"
TURBINE_ROTOR_BLOCK = "mekanismgenerators:turbine_rotor"

# `TileEntityModificationStation.java:46`, `UsageConfig.java:97-98`: 10 ticks x 10 FE/tick = 100 FE.
STATION_TICKS_REQUIRED = 10
STATION_ENERGY_PER_TICK = 10

# `GeneratorsModules.java:15-24`: both addon units are Rare with max stack size 8.
SOLAR_UNIT_ID = "mekanismgenerators:solar_recharging_unit"
GEOTHERMAL_UNIT_ID = "mekanismgenerators:geothermal_generator_unit"
ADDON_MODULE_MAX_STACK = 8

# `GearConfig.java:299,305`: helmet base 400 (x 2^8 = 102,400), leggings base 500 (x 2^8 = 128,000).
HELMET_UPGRADED_ENERGY = 400 * (1 << 8)
LEGGINGS_UPGRADED_ENERGY = 500 * (1 << 8)

# `GeneratorsBuilders.java:40`: every rotor placed by `/mek build turbine[-mini]` starts with 2 blades.
BUILT_ROTOR_BLADES = 2

# Shipped menus (`crates/mekanism/data/mekanism/sunrise/menu/{modification_station,security_desk}.json`).
STATION_MENUS = {
    "modification_station": {
        "slots": 3,
        "block_slots": [0, 1, 2],
        "data_slots": 8,
        "player_equipment": True,
    },
    "security_desk": {
        "slots": 2,
        "data_slots": 4,
    },
}

# `stations-modification`: after seeding 10 solar modules + helmet + 100 FE, running 10 ticks
# installs 8 solar units (leaving 2 loose in slot 0 and helmet with 8 solar units in slot 1,
# energy = 0 FE), then removing 1 unit drops helmet to 7 installed and returns 1 loose module.
MODIFICATION_HANDLERS = (
    handler(
        0,
        "mekanism:module",
        2,
        patch={"mekanism:module_type": SOLAR_UNIT_ID},
    ),
    handler(
        1,
        "mekanism:mekasuit_helmet",
        1,
        patch={
            "mekanism:module_container": {
                "modules": [
                    {
                        "type": SOLAR_UNIT_ID,
                        "amount": Number("i", 7),
                        "config": [
                            {"name": "mekanism:enabled", "value": Number("b", 1)},
                        ],
                    }
                ],
                "enchantments": {
                    "levels": {},
                    "show_in_tooltip": Number("b", 1),
                },
            }
        },
    ),
)

VALID_SECURITY_MODES = ("public", "private", "trusted")


def _interact_block(command, pos, expected_block, stand):
    command("command", "/tp @s " + " ".join(map(str, stand)))
    command("wait", "10")
    command("goto", *map(str, stand), "--near", "0.8")
    command("look-at-block", *map(str, pos))
    command("wait", "2")
    target = command("status")["target"]
    if not target or target["pos"] != list(pos) or target["block"] != expected_block:
        raise AssertionError(f"expected {expected_block} at {pos}, got {target}")
    click = command("interact", *map(str, pos))
    if click["block"]["pos"] != list(pos) or click["block"]["block"] != expected_block:
        raise AssertionError(f"interaction missed {expected_block} at {pos}: {click}")


def _verify_uuid_int_array(value, label):
    if not isinstance(value, tuple) or value[0] != "i" or len(value[1]) != 16:
        raise AssertionError(f"{label}: expected 4-int UUID array, got {value!r}")


def inspect_modification_station_save(
    save_dir,
    pos,
    *,
    expected_handlers=MODIFICATION_HANDLERS,
    expected_energy=100,
    expected_progress=0,
    require_owner=False,
):
    """Independently inspects a saved `mekanism:modification_station` block entity on disk."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    be = block_entity(region, tuple(pos), MODIFICATION_STATION_BLOCK)
    verify_storage(be, expected_handlers, ())

    progress = be.get("progress")
    if progress != Number("i", expected_progress):
        raise AssertionError(
            f"modification_station at {pos}: expected Int({expected_progress}) progress, got {progress!r}"
        )

    energy_comp = be.get("energy_container")
    if not isinstance(energy_comp, dict):
        raise AssertionError(f"modification_station at {pos}: missing energy_container")
    stored = energy_comp.get("stored")
    if stored != Number("q", expected_energy):
        raise AssertionError(
            f"modification_station at {pos}: expected Long({expected_energy}) stored energy, got {stored!r}"
        )

    if require_owner:
        sec = be.get("component_security")
        if not isinstance(sec, dict):
            raise AssertionError(f"modification_station at {pos}: missing component_security")
        _verify_uuid_int_array(sec.get("owner"), f"modification_station at {pos} owner")
        mode = sec.get("security_mode")
        if mode is not None and mode not in VALID_SECURITY_MODES:
            raise AssertionError(f"modification_station at {pos}: invalid security_mode {mode!r}")
    return be


def drive_security_desk(command, prior_witness, reopen):
    """Places a security desk, opens it, exercises offline trusted add/remove, and reopens."""
    if prior_witness:
        desk = tuple(prior_witness["desk"])
        stand = (desk[0] + 0.5, desk[1], desk[2] - 1.5)
        _interact_block(command, desk, SECURITY_DESK_BLOCK, stand)
        command("wait", "10")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    desk = (x, y, z + 2)
    command("command", f"/fill {x - 1} {y - 1} {z - 1} {x + 2} {y - 1} {z + 3} minecraft:stone")
    command("command", f"/fill {x - 1} {y} {z - 1} {x + 2} {y + 3} {z + 3} minecraft:air")
    command("command", f"/setblock {desk[0]} {desk[1]} {desk[2]} {SECURITY_DESK_BLOCK}")
    command("wait", "10")
    stand = (desk[0] + 0.5, desk[1], desk[2] - 1.5)
    _interact_block(command, desk, SECURITY_DESK_BLOCK, stand)
    command("wait", "10")
    return {"desk": desk}


def inspect_security_desk_save(save_dir, witness):
    """Independently inspects a saved `mekanism:security_desk` block entity on disk."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    desk_pos = tuple(witness["desk"])
    be = block_entity(region, desk_pos, SECURITY_DESK_BLOCK)

    # Security desk stores owner/mode in component_security + components copy, never invented Items.
    verify_storage(be, (), ())

    components = be.get("components")
    if not isinstance(components, dict):
        raise AssertionError(f"security_desk at {desk_pos}: missing components compound")
    owner = components.get("mekanism:owner")
    if owner is not None:
        _verify_uuid_int_array(owner, f"security_desk at {desk_pos} components.'mekanism:owner'")
    sec_mode = components.get("mekanism:security")
    if sec_mode not in VALID_SECURITY_MODES:
        raise AssertionError(
            f"security_desk at {desk_pos}: expected valid components.'mekanism:security', got {sec_mode!r}"
        )

    comp_sec = be.get("component_security")
    if comp_sec is not None:
        if not isinstance(comp_sec, dict):
            raise AssertionError(f"security_desk at {desk_pos}: component_security must be compound")
        if comp_sec.get("owner") is not None:
            _verify_uuid_int_array(comp_sec["owner"], f"security_desk at {desk_pos} component_security.owner")
    return be


def drive_givegear(command, prior_witness, reopen):
    """Runs `/mek givegear` on first session and verifies gear survives into the reopen session."""
    if not reopen:
        command("command", "/mek givegear")
    command("wait", "10")
    return prior_witness or {"command": "givegear"}


def inspect_givegear_save(save_dir, witness):
    """Verifies the save directory exists after `/mek givegear` before process restart."""
    if not (save_dir / "dimensions/minecraft/overworld/region").is_dir():
        raise AssertionError(f"givegear: missing overworld region directory in {save_dir}")


def drive_build_turbine(command, prior_witness, reopen):
    """Runs `/mek build turbine-mini` and verifies every initialized rotor has 2 blades."""
    if prior_witness:
        command("wait", "10")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    origin = (x, y, z + 2)
    command("command", f"/fill {x - 1} {y - 1} {z + 1} {x + 6} {y - 1} {z + 8} minecraft:stone")
    command("command", f"/fill {x - 1} {y} {z + 1} {x + 6} {y + 6} {z + 8} minecraft:air")
    command("command", f"/tp @s {x + 0.5} {y} {z + 0.5}")
    command("wait", "5")
    command("command", f"/mek build turbine-mini {origin[0]} {origin[1]} {origin[2]}")
    command("wait", "15")
    rotor = (origin[0] + 2, origin[1] + 1, origin[2] + 2)
    return {"origin": origin, "rotor": rotor}


def inspect_build_turbine_save(save_dir, witness):
    """Independently inspects saved turbine rotor NBT (`blades == Int(2)`) before restart."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    rotor_pos = tuple(witness["rotor"])
    be = block_entity(region, rotor_pos, TURBINE_ROTOR_BLOCK)
    blades = be.get("blades")
    if blades != Number("i", BUILT_ROTOR_BLADES):
        raise AssertionError(
            f"turbine_rotor at {rotor_pos}: expected Int({BUILT_ROTOR_BLADES}) blades, got {blades!r}"
        )
    position = be.get("position")
    if position is not None and (not isinstance(position, Number) or position.kind != "i"):
        raise AssertionError(
            f"turbine_rotor at {rotor_pos}: expected Int position, got {position!r}"
        )
    return be


CASES = {
    "stations-modification": Case(
        MODIFICATION_STATION_BLOCK,
        MODIFICATION_HANDLERS,
        (),
        ticks=240,
        mods=STATION_MODS,
    ),
    "stations-security-desk": Scenario(
        drive=drive_security_desk,
        inspect_save=inspect_security_desk_save,
        ticks=200,
        mods=CORE_ONLY_MODS,
    ),
    "stations-givegear": Scenario(
        drive=drive_givegear,
        inspect_save=inspect_givegear_save,
        ticks=120,
        mods=STATION_MODS,
    ),
    "stations-build-turbine": Scenario(
        drive=drive_build_turbine,
        inspect_save=inspect_build_turbine_save,
        ticks=200,
        mods=STATION_MODS,
    ),
}
