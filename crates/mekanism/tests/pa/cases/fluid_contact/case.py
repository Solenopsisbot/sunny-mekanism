"""P25: thermal contact of the generator fluids on a player, an item and a mob.

The production fluids stand for the three temperature classes `MekanismFluid.java:21-32`
distinguishes — `mekanism:uranium_oxide` (3138 K, hot), `mekanismgenerators:deuterium` (24 K,
cold, `GeneratorsFluids.java:23`) and `mekanismgenerators:bioethanol` (300 K, neutral,
`GeneratorsFluids.java:22`) — so contact is compared on the same production declarations P9
shipped, on a source and on a flowing state of each.

The player is put in creative flight: the fixed #7737 witness is a *stationary* entity twice
inside the fluid surface and then above it while still inside the liquid block, and a falling
player would cross the surface again on the way down. Every cell is approached from directly
above and left horizontally, so each transition into the cell happens at the measured height.
"""
import math
import struct

from runner_source import Scenario

HOT = "mekanism:uranium_oxide"
COLD = "mekanismgenerators:deuterium"
NEUTRAL = "mekanismgenerators:bioethanol"
# The Java side's three classes, in placement order.
FLUIDS = ((COLD, "cold"), (NEUTRAL, "neutral"), (HOT, "hot"))
FORMS = ("source", "flowing")

# Cells are five apart so a cell's exit point (three east of its centre) is open air for the
# next approach, and each basin's one-block walls keep its fluid at the measured level.
SPACING = 5


def _s(value):
    """One `sunrise-ctl` argument: its argv words are strings, so format every number here."""
    return value if isinstance(value, str) else str(value)


def cells_of(origin):
    """The six measured cells, in `FLUIDS` order then source/flowing."""
    cells = {}
    index = 0
    for _, name in FLUIDS:
        for form in FORMS:
            x, y, z = origin
            cells[f"{name}_{form}"] = (x + 2 + SPACING * index, y, z)
            index += 1
    return cells


def drive(command, prior_witness, reopen):
    if prior_witness:
        origin = tuple(prior_witness["origin"])
        cells = {key: tuple(value) for key, value in prior_witness["cells"].items()}
        _enable_flight(command, origin)
        _layout(command, cells)
    else:
        state = command("state")
        px, py, pz = (math.floor(v) for v in state["player"]["position"])
        origin = (px, py, pz)
        cells = cells_of(origin)
        _enable_flight(command, origin)
        _layout(command, cells)

    _measure(command, origin, cells)
    return {"origin": origin, "cells": cells}


def _enable_flight(command, origin):
    """Double-tap jump (`LocalPlayer.aiStep`) and prove the player now hovers."""
    for _ in range(2):
        command("key", "space", "down")
        command("wait", "1")
        command("key", "space", "up")
        command("wait", "1")
    x, y, z = origin
    command("tp", _s(x + 0.5), _s(y + 3.0), _s(z + 0.5))
    command("wait", "6")
    hover = command("state")["player"]["position"]
    if abs(hover[1] - (y + 3.0)) > 0.2:
        command("release")
        raise AssertionError(
            f"creative flight did not hold the player at y={y + 3.0}: {hover}"
        )


def _layout(command, cells):
    x, y, z = cells["cold_source"]
    row = cells["hot_flowing"][0]
    # A stone floor and clear air for the whole row, so no terrain or fluid from the world
    # reaches the measurements.
    command(
        "fill",
        _s(x - 2),
        _s(y - 1),
        _s(z - 1),
        _s(row + 4),
        _s(y - 1),
        _s(z + 1),
        "minecraft:stone",
    )
    command(
        "fill",
        _s(x - 2),
        _s(y),
        _s(z - 1),
        _s(row + 4),
        _s(y + 8),
        _s(z + 1),
        "minecraft:air",
    )
    fluid_of = {name: fluid for fluid, name in FLUIDS}
    for _, name in FLUIDS:
        for form in FORMS:
            _basin(command, cells[f"{name}_{form}"], fluid_of[name], form)


def _basin(command, cell, fluid, form):
    x, y, z = cell
    command("setblock", _s(x), _s(y - 1), _s(z), "minecraft:stone")
    for dx, dz in ((0, -1), (0, 1), (1, 0)):
        command("setblock", _s(x + dx), _s(y), _s(z + dz), "minecraft:stone")
    if form == "source":
        command("setblock", _s(x - 1), _s(y), _s(z), "minecraft:stone")
        command("setblock", _s(x), _s(y), _s(z), fluid)
    else:
        # A source west of the measured cell feeds it a level-1 state; every other side is a
        # wall, so the cell stays flowing and the level does not decay.
        command("setblock", _s(x - 2), _s(y), _s(z), "minecraft:stone")
        for dz in (-1, 1):
            command("setblock", _s(x - 1), _s(y), _s(z + dz), "minecraft:stone")
        command("setblock", _s(x - 1), _s(y), _s(z), fluid)
        command("setblock", _s(x), _s(y), _s(z), fluid + "[level=1]")


def _hover(command, cell):
    """Directly above the cell and out of the block's cell, where nothing can move the player."""
    x, y, z = cell
    command("tp", _s(x + 0.5), _s(y + 3.0), _s(z + 0.5))
    command("wait", "2")


def _descend(command, cell, offset):
    x, y, z = cell
    command("tp", _s(x + 0.5), _s(y + offset), _s(z + 0.5))
    command("wait", "3")


def _leave(command, cell, offset):
    """Exit at the measured height: the surface is crossed only while leaving, never entering."""
    x, y, z = cell
    command("tp", _s(x + 3.5), _s(y + offset), _s(z + 0.5))
    command("wait", "2")


def _kill(command, kind):
    command("command", f"kill @e[type={kind}]")


def _give_stone(command):
    """Put a stone in the hotbar: `give` runs on the server, so the client sees it a tick later."""
    command("give", "minecraft:stone", "1")
    for _ in range(20):
        hotbar = command("inventory")["hotbar"]
        for index, stack in enumerate(hotbar):
            if stack is not None and stack["item"] == "minecraft:stone":
                command("select", _s(index + 1))
                return
        command("wait", "1")
    raise AssertionError("`give minecraft:stone` never reached the client's hotbar")


def _measure(command, origin, cells):
    # The fixture witness: twice at the fluid surface, then above it while still inside the
    # liquid block (#7737). `MekanismFluid.java:25,30` decide the effects per fluid.
    witness = cells["cold_source"]
    _hover(command, witness)
    _descend(command, witness, 0.25)
    _leave(command, witness, 0.25)
    # Above the same cell: up from the exit point, across at full height, then straight down to
    # the surface's height, so the path never crosses the surface from inside.
    x, y, z = witness
    command("tp", _s(x + 3.5), _s(y + 3.0), _s(z + 0.5))
    command("wait", "2")
    command("tp", _s(x + 0.5), _s(y + 3.0), _s(z + 0.5))
    command("wait", "2")
    _descend(command, witness, 0.95)
    _leave(command, witness, 0.95)

    # Cold and neutral first, so the player is not on fire when the hot contact is measured.
    for key in ("cold_flowing", "neutral_source", "neutral_flowing"):
        cell = cells[key]
        _hover(command, cell)
        _descend(command, cell, 0.25)
        _leave(command, cell, 0.25)

    # An item inside each source cell: dropped at the eye it falls through the surface. The
    # player stands in the cell, which adds its own contacts but no different expectation.
    for _, name in FLUIDS:
        cell = cells[f"{name}_source"]
        _hover(command, cell)
        _descend(command, cell, 0.25)
        _give_stone(command)
        command("drop")
        command("wait", "20")
        _kill(command, "minecraft:item")
        _leave(command, cell, 0.25)

    # A mob standing in each source cell.
    for _, name in FLUIDS:
        x, y, z = cells[f"{name}_source"]
        command("summon", "minecraft:zombie", _s(x + 0.5), _s(y), _s(z + 0.5))
        command("wait", "5")
        _kill(command, "minecraft:zombie")
        command("wait", "2")

    # The hot measurements last: lava ignition then keeps the player on fire, which no later
    # measurement needs to be free of.
    for key in ("hot_source", "hot_flowing"):
        cell = cells[key]
        _hover(command, cell)
        _descend(command, cell, 0.25)
        _leave(command, cell, 0.25)

    # Leave the six declarations in the world for the save inspection, and the player out of
    # every fluid.
    _layout(command, cells)
    _hover(command, cells["neutral_source"])
    x, y, z = origin
    command("tp", _s(x + 0.5), _s(y + 0.5), _s(z + 0.5))
    command("wait", "5")
    command("release")


# ---------------------------------------------------------------------------
# Saved-chunk inspection and the recorded contact log (an independent reader, not the game's).
# ---------------------------------------------------------------------------


def chunk_root(region, cx, cz):
    """The chunk's NBT root, read straight from its Anvil region file."""
    from region import Reader

    path = region / f"r.{cx // 32}.{cz // 32}.mca"
    with path.open("rb") as fp:
        fp.seek(4 * (cx % 32 + 32 * (cz % 32)))
        location = int.from_bytes(fp.read(4), "big")
        sector, sectors = location >> 8, location & 255
        if sector < 2 or sectors == 0:
            raise ValueError(f"missing chunk {(cx, cz)} in {path}")
        fp.seek(4096 * sector)
        length, codec = struct.unpack(">IB", fp.read(5))
        if not 1 <= length <= sectors * 4096 - 4:
            raise ValueError(f"invalid chunk length {length} in {path}")
        data = fp.read(length - 1)
        if len(data) != length - 1:
            raise ValueError(f"truncated chunk in {path}")
    if codec & 128:
        data = (region / f"c.{cx}.{cz}.mcc").read_bytes()
        codec &= 127
    if codec == 1:
        import gzip

        data = gzip.decompress(data)
    elif codec == 2:
        import zlib

        data = zlib.decompress(data)
    elif codec != 3:
        raise ValueError(f"unsupported Anvil compression {codec} in {path}")
    chunk = Reader(data).root()
    if (chunk["xPos"].value, chunk["zPos"].value) != (cx, cz):
        raise AssertionError(f"chunk {path} holds {(chunk['xPos'], chunk['zPos'])}")
    return chunk


def saved_block(region, pos):
    """The saved block state's name and properties at pos, from the section's palette."""
    x, y, z = pos
    chunk = chunk_root(region, x // 16, z // 16)
    for section in chunk.get("sections", []):
        if section["Y"].value != y >> 4:
            continue
        states = section.get("block_states")
        if states is None:
            return None
        palette = [
            (
                entry["Name"],
                {key: value for key, value in entry.get("Properties", {}).items()},
            )
            for entry in states["palette"]
        ]
        if len(palette) == 1:
            return palette[0]
        bits = max(4, (len(palette) - 1).bit_length())
        raw = states["data"][1]
        longs = struct.unpack(">" + "q" * (len(raw) // 8), raw)
        index = ((y & 15) << 8) | ((z & 15) << 4) | (x & 15)
        per_long = 64 // bits
        word = longs[index // per_long] & ((1 << 64) - 1)
        value = (word >> ((index % per_long) * bits)) & ((1 << bits) - 1)
        return palette[value]
    return None


def parse_log(text):
    """The observer's lines: `S` fluid contacts and `B` liquid-block cells, in that order."""
    contacts, cells = [], []
    for line in text.splitlines():
        parts = line.split()
        if not parts:
            continue
        if parts[0] == "S" and len(parts) == 10:
            contacts.append(
                {
                    "tick": int(parts[1]),
                    "fluid": parts[2],
                    "form": parts[3],
                    "pos": (int(parts[4]), int(parts[5]), int(parts[6])),
                    "entity": int(parts[7]),
                    "kind": parts[8],
                    "fire": parts[9],
                }
            )
        elif parts[0] == "B" and len(parts) == 9:
            cells.append(
                {
                    "tick": int(parts[1]),
                    "pos": (int(parts[2]), int(parts[3]), int(parts[4])),
                    "feet": float(parts[5]),
                    # `-` is an amount the server view could not answer: the held
                    # `LevelHost::fluid_state` read (see `check_server_log`).
                    "amount": None if parts[6] == "-" else int(parts[6]),
                    "entity": int(parts[7]),
                    "kind": parts[8],
                }
            )
        else:
            raise ValueError(f"malformed observer line {line!r}")
    return contacts, cells


def _at(contacts, tick, pos, entity):
    return [
        contact
        for contact in contacts
        if contact["tick"] == tick and contact["pos"] == pos and contact["entity"] == entity
    ]


def check_server_log(contacts, cells):
    """The witness rule and every entity kind's expectation, on the server's log."""
    player_cells = [cell for cell in cells if cell["kind"] == "minecraft:player"]
    assert player_cells, "the player never touched a liquid block"
    # `MekanismFluid.java:21` hands `entityInside` the cell's fluid state, and the witness needs
    # its amount (`FluidState.getAmount`, the surface's size). Sunrise's server contact view
    # implements `LevelHost` without `fluid_state` (the default panics at
    # `crates/sunrise-mod-vocab/src/world/types.rs:2096`), so the observer could not read it: the
    # case is held until that view answers, and it must never pass on an assumed surface.
    unknown = [cell for cell in player_cells if cell["amount"] is None]
    assert not unknown, (
        f"the server view cannot answer LevelHost::fluid_state: {len(unknown)} cell(s) have no "
        f"amount, so the witness surface is unknown ({unknown[:2]})"
    )
    per_cell = {}
    for cell in player_cells:
        seen = _at(contacts, cell["tick"], cell["pos"], cell["entity"])
        top = cell["pos"][1] + cell["amount"] / 9.0
        inside = cell["feet"] < top
        expected = 1 if inside else 0
        assert len(seen) == expected, (
            f"cell {cell['pos']} tick {cell['tick']}: feet {cell['feet']:.3f} top {top:.3f} "
            f"expected {expected}, got {seen}"
        )
        per_cell.setdefault(cell["pos"], []).append((cell["tick"], len(seen), inside, seen))
    for pos, ticks in per_cell.items():
        ticks.sort()
        inside = [entry for entry in ticks if entry[2]]
        above = [entry for entry in ticks if not entry[2]]
        if len(inside) < 2 or not above:
            continue
        cold = [
            contact
            for entry in inside
            for contact in entry[3]
            if contact["fluid"] == COLD and contact["form"] == "source"
        ]
        if len(cold) < 2:
            continue
        sequence = [entry[1] for entry in ticks]
        assert sequence[:2] == [1, 1], f"witness cell {pos} sequence {sequence}"
        first_above = next(index for index, entry in enumerate(ticks) if not entry[2])
        assert sequence[first_above] == 0, f"witness cell {pos} sequence {sequence}"
        return sequence
    raise AssertionError(f"no cell was intersected twice and then stood above: {per_cell}")


def check_client_log(contacts):
    player = [contact for contact in contacts if contact["kind"] == "minecraft:player"]
    assert not [contact for contact in contacts if contact["kind"] != "minecraft:player"], (
        "the predicting client heard a non-player entity"
    )
    for fluid in (COLD, NEUTRAL, HOT):
        count = len([contact for contact in player if contact["fluid"] == fluid])
        need = 2 if fluid == COLD else 1
        assert count >= need, f"predicting client: {fluid} contacts {count} < {need}"


def inspect_save(world, witness):
    region = world / "dimensions/minecraft/overworld/region"
    root = world.parent.parent
    cells = witness["cells"]
    for name, fluid in (
        ("cold_source", COLD),
        ("neutral_source", NEUTRAL),
        ("hot_source", HOT),
    ):
        state = saved_block(region, cells[name])
        assert state is not None, f"{name} at {cells[name]} is missing from the saved chunk"
        block, properties = state
        assert block == fluid, f"{name}: saved {block}, expected {fluid}"
        assert properties.get("level", "0") == "0", f"{name}: saved level {properties}"
        print(f"fluid_contact: saved {name} {block} [level=0] at {cells[name]}", flush=True)

    server_log = root / "open-0.contacts-server"
    client_log = root / "open-0.contacts-client"
    assert server_log.is_file() and client_log.is_file(), (
        f"missing the observer logs beside {world}: {sorted(root.glob('open-*'))}"
    )
    server, cells_seen = parse_log(server_log.read_text())
    sequence = check_server_log(server, cells_seen)
    print(f"fluid_contact: witness per-tick contacts {sequence}", flush=True)

    for fluid, name in FLUIDS:
        for kind in ("minecraft:item", "minecraft:zombie"):
            count = len(
                [
                    contact
                    for contact in server
                    if contact["kind"] == kind
                    and contact["fluid"] == fluid
                    and contact["form"] == "source"
                ]
            )
            assert count >= 1, f"{kind} never contacted {name}'s source ({count})"
        print(f"fluid_contact: {name} {fluid} item and mob contacts recorded", flush=True)
    hot = [
        contact
        for contact in server
        if contact["kind"] == "minecraft:player"
        and contact["fluid"] == HOT
        and contact["form"] == "source"
    ]
    assert hot and all(contact["fire"] == "fire" for contact in hot), (
        f"`MekanismFluid.java:25` ignites on the hot path; the player read {hot}"
    )
    check_client_log(parse_log(client_log.read_text())[0])
    print("fluid_contact: server and predicting client logs pass", flush=True)


CASES = {
    "fluid_contact": Scenario(
        drive=drive,
        inspect_save=inspect_save,
        ticks=600,
        mods=("mekanism", "mekanismgenerators"),
    )
}