"""Independent fixtures for the fluid-contact case: the log rules and the palette reader."""
import struct
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import zlib

PA = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PA))

import case  # noqa: E402


def string(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def field(kind, name, data):
    return bytes([kind]) + string(name) + data


def compound(*fields):
    return b"".join(fields) + b"\0"


def long_array(name, values):
    return field(12, name, struct.pack(">i", len(values)) + b"".join(struct.pack(">q", v) for v in values))


def palette_entry(name, level=None):
    properties = b""
    if level is not None:
        properties = field(10, "Properties", compound(field(8, "level", string(level))))
    return compound(field(8, "Name", string(name)) + properties)


def section(y, palette, data=None):
    states = field(
        9, "palette", struct.pack(">Bi", 10, len(palette)) + b"".join(palette)
    )
    if data is not None:
        states += long_array("data", data)
    return compound(field(1, "Y", struct.pack(">b", y)), field(10, "block_states", compound(states)))


def write_region(directory, cx, cz, sections):
    root = compound(
        field(3, "xPos", struct.pack(">i", cx)),
        field(3, "zPos", struct.pack(">i", cz)),
        field(9, "sections", struct.pack(">Bi", 10, len(sections)) + b"".join(sections)),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    sectors = bytearray(3 * 4096)
    # The location table entry is one 4-byte word: sector 2, two sectors long.
    entry = (2 << 8) | 2
    struct.pack_into(">I", sectors, 4 * (cx % 32 + 32 * (cz % 32)), entry)
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197:8197 + len(payload)] = payload
    (directory / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(bytes(sectors))


class SavedBlock(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.region = Path(tmp.name)

    def test_palette_picks_the_section_value(self):
        # Section y=4 holds palette [stone, deuterium]; the value at (2, 70, 3) is entry 1.
        # Index = (y & 15) << 8 | (z & 15) << 4 | (x & 15) = 6 << 8 | 3 << 4 | 2 = 1586.
        # 4 bits per entry, 16 per long: long 99, slot 2.
        data = [0] * 99 + [1 << 8]
        write_region(
            self.region,
            0,
            0,
            [section(4, [palette_entry("minecraft:stone"), palette_entry("mekanismgenerators:deuterium", "0")], data)],
        )
        self.assertEqual(
            case.saved_block(self.region, (2, 70, 3)),
            ("mekanismgenerators:deuterium", {"level": "0"}),
        )
        self.assertEqual(
            case.saved_block(self.region, (0, 64, 0)),
            ("minecraft:stone", {}),
        )

    def test_single_value_section_needs_no_data(self):
        write_region(
            self.region,
            0,
            0,
            [section(4, [palette_entry("mekanism:uranium_oxide", "0")])],
        )
        self.assertEqual(
            case.saved_block(self.region, (5, 70, 9)),
            ("mekanism:uranium_oxide", {"level": "0"}),
        )


def contact(tick, pos, entity=7, fluid=case.COLD, form="source", kind="minecraft:player", fire="-"):
    return {"tick": tick, "fluid": fluid, "form": form, "pos": pos,
            "entity": entity, "kind": kind, "fire": fire}


def cell(tick, pos, feet, amount=8, entity=7, kind="minecraft:player"):
    return {"tick": tick, "pos": pos, "feet": feet, "amount": amount,
            "entity": entity, "kind": kind}


class ContactLog(unittest.TestCase):
    def witness(self):
        # Two ticks inside the fluid surface (feet 0.25 over the block's floor, top 8/9) and
        # one above it while still in the block cell (feet 0.95).
        pos = (10, 70, 4)
        cells = [cell(100, pos, 70.25), cell(101, pos, 70.24), cell(102, pos, 70.95)]
        contacts = [
            contact(100, pos),
            contact(101, pos),
            contact(100, (20, 70, 4), fluid=case.NEUTRAL),
            contact(101, (20, 70, 4), fluid=case.NEUTRAL),
            contact(100, (30, 70, 4), fluid=case.HOT),
            contact(101, (30, 70, 4), fluid=case.HOT),
            contact(100, (40, 70, 4), kind="minecraft:item"),
            contact(100, (40, 70, 4), kind="minecraft:zombie"),
        ]
        return contacts, cells

    def test_witness_sequence_is_recorded(self):
        contacts, cells = self.witness()
        self.assertEqual(case.check_server_log(contacts, cells), [1, 1, 0])

    def test_a_contact_above_the_surface_fails(self):
        contacts, cells = self.witness()
        contacts.append(contact(102, (10, 70, 4)))
        with self.assertRaises(AssertionError):
            case.check_server_log(contacts, cells)

    def test_an_inside_tick_without_a_contact_fails(self):
        contacts, cells = self.witness()
        contacts = [row for row in contacts if row["tick"] != 101 or row["pos"] != (10, 70, 4)]
        with self.assertRaises(AssertionError):
            case.check_server_log(contacts, cells)

    def test_client_log_requires_the_two_cold_ticks(self):
        cold = [contact(1, (1, 2, 3)), contact(2, (1, 2, 3))]
        neutral = contact(1, (1, 2, 4), fluid=case.NEUTRAL)
        hot = contact(1, (1, 2, 5), fluid=case.HOT)
        case.check_client_log(cold + [neutral, hot])
        with self.assertRaises(AssertionError):
            case.check_client_log([contact(1, (1, 2, 3)), neutral, hot])
        with self.assertRaises(AssertionError):
            case.check_client_log(cold + [neutral, hot, contact(1, (1, 2, 6), kind="minecraft:item")])

    def test_malformed_lines_are_refused(self):
        with self.assertRaises(ValueError):
            case.parse_log("X nonsense\n")

    def test_an_unread_amount_parses_as_unknown(self):
        # The held server read: the observer writes the cell visit with no amount rather than an
        # invented one, and the contact's form stays unknown.
        contacts, cells = case.parse_log(
            "S 7 mekanismgenerators:deuterium unknown 10 70 4 7 minecraft:player -\n"
            "B 7 10 70 4 70.25 - 7 minecraft:player\n"
        )
        self.assertEqual(contacts[0]["form"], "unknown")
        self.assertIsNone(cells[0]["amount"])

    def test_an_unread_amount_is_refused_naming_the_read(self):
        # `MekanismFluid.java:21-32` gets the cell's fluid state; Sunrise's server view cannot
        # answer it, so a witness on that cell must not pass on an assumed surface.
        contacts, cells = self.witness()
        with self.assertRaisesRegex(AssertionError, "LevelHost::fluid_state"):
            case.check_server_log(contacts, [dict(cell, amount=None) for cell in cells])

    def test_layout_is_the_six_production_cells(self):
        cells = case.cells_of((0, 70, 0))
        self.assertEqual(
            list(cells),
            ["cold_source", "cold_flowing", "neutral_source", "neutral_flowing",
             "hot_source", "hot_flowing"],
        )
        self.assertEqual(cells["cold_source"], (2, 70, 0))
        self.assertEqual(len(set(cells.values())), 6)


class Drive(unittest.TestCase):
    """`sunrise-ctl` takes argv words, so every positional argument the drive writes is a str."""

    class FakeCtl:
        def __init__(self, position=(10.0, 70.0, 10.0)):
            self.position = list(position)
            self.words = []
            self.given = False

        def __call__(self, *words):
            self.assert_words(words)
            self.words.append(words)
            if words[0] == "state":
                return {"player": {"position": list(self.position)}}
            if words[0] == "tp":
                self.position = [float(word) for word in words[1:4]]
            if words[0] == "give":
                self.given = True
            elif words[0] == "inventory":
                hotbar = [None] * 9
                if self.given:
                    hotbar[0] = {"item": "minecraft:stone", "count": 1}
                return {"hotbar": hotbar}
            elif words[0] == "drop":
                self.given = False
            return {}

        @staticmethod
        def assert_words(words):
            for word in words:
                assert isinstance(word, str), f"{words!r}: {word!r} is not a str"

    def test_numbers_are_formatted_as_argv_words(self):
        self.assertEqual(case._s(70), "70")
        self.assertEqual(case._s(70.25), "70.25")
        self.assertEqual(case._s("minecraft:stone"), "minecraft:stone")

    def test_every_command_word_is_a_string(self):
        ctl = self.FakeCtl()
        witness = case.drive(ctl, None, False)
        self.assertEqual(len(witness["cells"]), 6)
        self.assertGreater(len(ctl.words), 40)
        # The reopen path formats the saved witness's absolute cells, not new ones.
        reopened = case.drive(ctl, witness, True)
        self.assertEqual(reopened["cells"], witness["cells"])
        self.assertTrue(any(words[0] == "summon" for words in ctl.words))


if __name__ == "__main__":
    unittest.main()
