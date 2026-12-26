"""P73: PA power proof for Universal Cable + Energy Cube spike.

Java oracles (`mekanism-src@ae01d09a2753`):
- `CableTier.java:29-32`: exact per-cable capacities —
  Basic `8_000`, Advanced `128_000`, Elite `1_024_000`, Ultimate `8_192_000`.
- `EnergyCubeTier.java:28-32, 50-52`: exact capacities & internal transfer rates —
  Basic `5_000 / 500`, Advanced `10_000 / 1_000`, Elite `25_000 / 2_500`,
  Ultimate `75_000 / 2_147_483_647`, Creative `9_223_372_036_854_775_807 / 2_147_483_647`.
- `TileEntityEnergyCube.java:82-106`: `dischargeSlot` (`fillOrConvert`, `(17, 35)`), `chargeSlot`
  (`drain`, `(143, 35)`), comparator signal (`redstoneLevelFromContents`), and `components.mekanism:energy`
  persistence (`ContainerType.ENERGY`).
- `GuiEnergyCube.java:31-34`: `energy_cube.json` (`slots: 2`, `data_slots: 6`, `player_equipment: true`),
  security tab at `y = 6` above the armour holder.
"""
import math

from region import Number, block_entity, verify_storage
from runner_source import Case, Scenario

BASIC_ENERGY_CUBE = "mekanism:basic_energy_cube"
BASIC_UNIVERSAL_CABLE = "mekanism:basic_universal_cable"
ENERGY_CUBE_MENU = "mekanism:energy_cube"

# `CableTier.java:29-32` (J per cable segment).
JAVA_CABLE_TIERS = {
    "basic": 8_000,
    "advanced": 128_000,
    "elite": 1_024_000,
    "ultimate": 8_192_000,
}

# `EnergyCubeTier.java:28-32, 50-52`: `(capacity_j, transfer_rate_j_per_tick)`.
JAVA_ENERGY_CUBE_TIERS = {
    "basic": (5_000, 500),
    "advanced": (10_000, 1_000),
    "elite": (25_000, 2_500),
    "ultimate": (75_000, 2_147_483_647),
    "creative": (9_223_372_036_854_775_807, 2_147_483_647),
}

# `TileEntityEnergyCube.java:84-85`: discharge/charge slot GUI coordinates.
DISCHARGE_SLOT_XY = (17, 35)
CHARGE_SLOT_XY = (143, 35)

# Energy Cube stores its charge in `components."mekanism:energy"` (long); empty menu slots have no
# `Items` or `component_upgrade.items` rows.
ENERGY_CUBE_HANDLERS = ()
ENERGY_CUBE_UPGRADES = ()


def _place_cable_cube(command):
    """Places source cube -> 2 basic universal cables -> destination cube on first open."""
    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    src_cube = (x, y, z + 2)
    cable_a = (x + 1, y, z + 2)
    cable_b = (x + 2, y, z + 2)
    dst_cube = (x + 3, y, z + 2)

    command("command", f"/fill {x - 1} {y - 1} {z} {x + 5} {y - 1} {z + 4} minecraft:stone")
    command("command", f"/fill {x - 1} {y} {z} {x + 5} {y + 2} {z + 4} minecraft:air")
    command("command", f"/setblock {src_cube[0]} {src_cube[1]} {src_cube[2]} {BASIC_ENERGY_CUBE}")
    command("command", f"/setblock {cable_a[0]} {cable_a[1]} {cable_a[2]} {BASIC_UNIVERSAL_CABLE}")
    # Form the first segment before extending it. Network insertion fills cells in order.
    command("wait", "2")
    command("command", f"/setblock {cable_b[0]} {cable_b[1]} {cable_b[2]} {BASIC_UNIVERSAL_CABLE}")
    command("command", f"/setblock {dst_cube[0]} {dst_cube[1]} {dst_cube[2]} {BASIC_ENERGY_CUBE}")
    command("wait", "10")
    return {
        "src_cube": src_cube,
        "cable_a": cable_a,
        "cable_b": cable_b,
        "dst_cube": dst_cube,
    }


def _drive_cable_cube(command, prior_witness, reopen):
    witness = prior_witness if reopen else _place_cable_cube(command)
    # Open the destination on both visits so the observer gets the live level and position.
    x, y, z = witness["dst_cube"]
    command("command", f"/tp @s {x + 0.5} {y} {z - 1.5}")
    command("wait", "10")
    command("look-at-block", x, y, z)
    command("wait", "2")
    click = command("interact", x, y, z)["block"]
    if click["pos"] != [x, y, z] or click["block"] != BASIC_ENERGY_CUBE:
        raise AssertionError(f"missed destination energy cube: {click}")
    return witness


def verify_energy_cube_saved(entity, *, expected_energy):
    """Verifies a saved Energy Cube's `components."mekanism:energy"` long (`energy_cube.rs:139`)."""
    verify_storage(entity, ENERGY_CUBE_HANDLERS, ENERGY_CUBE_UPGRADES)
    components = entity.get("components", {})
    if expected_energy == 0:
        if "mekanism:energy" in components:
            raise AssertionError(
                f"empty energy cube must omit mekanism:energy component: {components!r}"
            )
        return
    stored = components.get("mekanism:energy")
    if stored != Number("q", expected_energy):
        raise AssertionError(
            f"energy cube components.'mekanism:energy': expected long {expected_energy}, got {stored!r}"
        )


def verify_universal_cable_saved(entity, *, expected_energy, max_tier_capacity=JAVA_CABLE_TIERS["basic"]):
    """Verifies a saved Universal Cable's `energy` long, `connection` int[6], and flag bytes."""
    energy = entity.get("energy")
    if not isinstance(energy, Number) or energy.kind != "q":
        raise AssertionError(f"cable energy must be long, got {energy!r}")
    if energy.value != expected_energy:
        raise AssertionError(f"cable energy: expected {expected_energy}, got {energy.value}")
    if not 0 <= energy.value <= max_tier_capacity:
        raise AssertionError(
            f"cable energy {energy.value} outside [0, {max_tier_capacity}]"
        )
    for key in ("redstone", "connections", "acceptors"):
        val = entity.get(key)
        if not isinstance(val, Number) or val.kind != "b":
            raise AssertionError(f"cable missing byte {key!r}: {val!r}")
    conn = entity.get("connection")
    if not (isinstance(conn, tuple) and conn[0] == "i" and len(conn[1]) == 24):
        raise AssertionError(f"cable missing int[6] connection modes: {conn!r}")


def inspect_cable_cube_save(save_dir, witness):
    """Verifies saved overworld cable + cube state (and optional nether isolation witness)."""
    overworld = save_dir / "dimensions/minecraft/overworld/region"
    dst_pos = tuple(witness["dst_cube"])
    cable_pos = tuple(witness["cable_a"])

    dst_be = block_entity(overworld, dst_pos, BASIC_ENERGY_CUBE)
    verify_energy_cube_saved(
        dst_be, expected_energy=witness.get("expected_dst_energy", 5_000)
    )
    cable_be = block_entity(overworld, cable_pos, BASIC_UNIVERSAL_CABLE)
    verify_universal_cable_saved(
        cable_be, expected_energy=witness.get("expected_cable_energy", 600)
    )

    if "nether_cube" in witness:
        nether = save_dir / "dimensions/minecraft/the_nether/region"
        nether_be = block_entity(nether, tuple(witness["nether_cube"]), BASIC_ENERGY_CUBE)
        verify_energy_cube_saved(nether_be, expected_energy=0)


CASES = {
    "power-energy-cube": Case(
        BASIC_ENERGY_CUBE,
        ENERGY_CUBE_HANDLERS,
        ENERGY_CUBE_UPGRADES,
        ticks=200,
        menu=ENERGY_CUBE_MENU,
    ),
    "power-cable-cube-scenario": Scenario(
        drive=_drive_cable_cube,
        inspect_save=inspect_cable_cube_save,
        ticks=200,
    ),
}
