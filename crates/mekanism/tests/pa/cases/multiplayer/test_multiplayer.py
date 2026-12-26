"""P84 offline sandbox tests for multiplayer updates, world lifecycle, and portable QIO interop.

Runs without a game, a Java checkout, or prepared resources. Every expected value is derived
independently from Java (`mekanism-src@ae01d09a2753`):
* `MekanismContainer.java:647-690`: `PacketUpdateContainer` (`mekanism:update_container`).
* `QIOFrequency.java:521-568`, `TileEntityQIOComponent.java:27-31`: `PacketUpdateItemViewer`
  (`mekanism:update_qio`), `kill_qio` (`mekanism:kill_qio`), `PacketUpdateTile`
  (`mekanism:update_tile`).
* `PacketPlayerData.java:13-43`, `PacketResetPlayerClient.java:12-28`: `mekanism:player_data`,
  `mekanism:reset_client`.
* `MekanismContainerTypes.java:147-166`: shipped machine, QIO, and portable QIO menu JSONs.
"""
from copy import deepcopy
import json
from pathlib import Path
import socket
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import zlib

PA = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PA))
sys.path.insert(0, str(Path(__file__).resolve().parent))

import case as mp_case  # noqa: E402
from region import Number, block_entity, handler, upgrade, verify_storage  # noqa: E402
from run import ISOLATED_ENV_KEYS, exercise  # noqa: E402
from runner_source import MODS, Scenario, discover, installed, stage_packages  # noqa: E402

MENUS = PA.parents[1] / "data" / "mekanism" / "sunrise" / "menu"

EXPECTED_CASES = (
    "multiplayer-lifecycle",
    "multiplayer-portable-qio",
    "multiplayer-windows",
)


def _nbt_string(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def _nbt_field(kind, name, data):
    return bytes([kind]) + _nbt_string(name) + data


def _nbt_compound(*fields):
    return b"".join(fields) + b"\0"


def _nbt_int(key, value):
    return _nbt_field(3, key, struct.pack(">i", value))


def _nbt_list(key, rows):
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def _encode_nbt_value(key, value):
    if isinstance(value, Number):
        kinds = {"b": 1, "h": 2, "i": 3, "q": 4, "f": 5, "d": 6}
        return _nbt_field(kinds[value.kind], key, struct.pack(">" + value.kind, value.value))
    if isinstance(value, str):
        return _nbt_field(8, key, _nbt_string(value))
    if isinstance(value, dict):
        return _nbt_field(
            10,
            key,
            _nbt_compound(*(_encode_nbt_value(k, v) for k, v in value.items())),
        )
    if isinstance(value, tuple) and len(value) == 2 and value[0] in ("b", "i", "q"):
        fmt, raw = value
        kinds = {"b": 7, "i": 11, "q": 12}
        width = struct.calcsize(fmt)
        assert len(raw) % width == 0
        return _nbt_field(kinds[fmt], key, struct.pack(">i", len(raw) // width) + raw)
    raise TypeError(f"unsupported NBT test value for {key!r}: {value!r}")


def _encode_item_row(slot, item_id, count, patch=None):
    fields = [
        _nbt_field(1, "Slot", struct.pack(">b", slot)),
        _nbt_int("count", count),
        _nbt_field(8, "id", _nbt_string(item_id)),
    ]
    if patch is not None:
        fields.append(_encode_nbt_value("components", patch))
    return _nbt_compound(*fields)


def _encode_upgrade_row(slot, item_id, amount):
    type_fields = [
        _nbt_field(8, "id", _nbt_string(item_id)),
        _nbt_int("count", 1),
    ]
    return _nbt_compound(
        _nbt_field(1, "container", struct.pack(">b", slot)),
        _nbt_field(
            10,
            "stored",
            _nbt_compound(
                _nbt_field(10, "type", _nbt_compound(*type_fields)),
                _nbt_field(4, "amount", struct.pack(">q", amount)),
            ),
        ),
    )


def _encode_be(pos, block, items_rows=None, upgrade_rows=None):
    x, y, z = pos
    fields = [
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_field(8, "id", _nbt_string(block)),
    ]
    if items_rows is not None:
        fields.append(_nbt_list("Items", [_encode_item_row(*row) for row in items_rows]))
    if upgrade_rows is not None:
        fields.append(
            _nbt_field(
                10,
                "component_upgrade",
                _nbt_compound(
                    _nbt_list("items", [_encode_upgrade_row(*row) for row in upgrade_rows])
                ),
            )
        )
    return _nbt_compound(*fields)


def write_synthetic_region(directory, chunk_pos, entities):
    cx, cz = chunk_pos
    root = _nbt_compound(
        _nbt_int("xPos", cx),
        _nbt_int("zPos", cz),
        _nbt_list("block_entities", entities),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    sectors = bytearray(3 * 4096)
    offset = 4 * (cx % 32 + 32 * (cz % 32))
    sectors[offset : offset + 4] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197 : 8197 + len(payload)] = payload
    (directory / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(sectors)


class MultiplayerCases(unittest.TestCase):
    def test_auto_discovery_via_discover_and_run_py_list(self):
        discovered = discover()
        multiplayer = {
            name: entry for name, entry in discovered.items() if name.startswith("multiplayer-")
        }
        self.assertEqual(tuple(sorted(multiplayer)), EXPECTED_CASES)
        expected_observer = Path(__file__).resolve().with_name("observer.rs")
        for name in EXPECTED_CASES:
            scenario, observer = multiplayer[name]
            self.assertEqual(observer, expected_observer, name)
            self.assertEqual(tuple(installed(scenario, name)), ("mekanism",), name)

        listed = subprocess.run(
            [sys.executable, "-B", str(PA / "run.py"), "--list"],
            check=True,
            text=True,
            stdout=subprocess.PIPE,
        )
        names = listed.stdout.splitlines()
        for name in EXPECTED_CASES:
            self.assertIn(name, names, f"{name} missing from run.py --list")

    def test_stage_packages_verifies_all_shipped_menus_for_multiplayer_cases(self):
        discovered = discover()
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            carried = root / "carried"
            for _, folder in MODS.values():
                for subdir in ("assets", "data"):
                    (carried / folder / subdir).mkdir(parents=True)
            for name in EXPECTED_CASES:
                scenario, _ = discovered[name]
                pkg_dest = root / f"pkg-{name}"
                stage_packages(pkg_dest, carried, name, scenario)
                self.assertTrue((pkg_dest / "mekanism/sunrise-mod.toml").is_file(), name)
                self.assertTrue((pkg_dest / "pa_observer/sunrise-mod.toml").is_file(), name)
                for menu_name in mp_case.SHIPPED_MENUS:
                    shipped = MENUS / f"{menu_name}.json"
                    staged = pkg_dest / "mekanism/data/mekanism/sunrise/menu" / f"{menu_name}.json"
                    self.assertEqual(staged.read_bytes(), shipped.read_bytes(), f"{name}:{menu_name}")

    def test_shipped_multiplayer_and_qio_menus_match_java_contracts(self):
        # Independent Java menu specs (`MekanismContainerTypes.java:147-166`).
        expected_menus = {
            "enrichment_chamber": {
                "slots": 5,
                "data_slots": 18,
                "results": [1, 3],
                "block_slots": [None, None, 0, 1, 2],
            },
            "qio_importer": {
                "slots": 2,
                "data_slots": 6,
                "results": [1],
                "block_slots": [None, None],
            },
            "qio_exporter": {
                "slots": 2,
                "data_slots": 7,
                "results": [1],
                "block_slots": [None, None],
            },
            "qio_drive_array": {"slots": 12, "data_slots": 2},
            "qio_dashboard": {"slots": 30, "data_slots": 3, "results": [9, 19, 29]},
            "portable_qio_dashboard": {"slots": 30, "results": [9, 19, 29]},
            "qio_frequency_select_tile": {
                "slots": 0,
                "data_slots": 0,
                "player_inventory": False,
            },
            "qio_frequency_select_item": {"slots": 0, "player_inventory": False},
        }
        self.assertEqual(sorted(mp_case.SHIPPED_MENUS), sorted(expected_menus))
        for menu_name, spec in expected_menus.items():
            path = MENUS / f"{menu_name}.json"
            self.assertTrue(path.is_file(), f"missing shipped menu {path}")
            menu = json.loads(path.read_text())
            for key, expected in spec.items():
                self.assertEqual(menu.get(key), expected, f"{menu_name}.{key}")

    def test_java_packet_channel_ids_and_explicit_gap_boundaries(self):
        # Channel IDs from `PacketPlayerData.TYPE`, `PacketResetPlayerClient.TYPE`,
        # `PacketUpdateContainer.TYPE`, `PacketUpdateTile.TYPE`, `PacketUpdateItemViewer.TYPE`,
        # and `Mekanism.rl("kill_qio")`.
        self.assertEqual(mp_case.PLAYER_DATA_CHANNEL, "mekanism:player_data")
        self.assertEqual(mp_case.RESET_CLIENT_CHANNEL, "mekanism:reset_client")
        self.assertEqual(mp_case.UPDATE_CONTAINER_CHANNEL, "mekanism:update_container")
        self.assertEqual(mp_case.UPDATE_TILE_CHANNEL, "mekanism:update_tile")
        self.assertEqual(mp_case.UPDATE_QIO_CHANNEL, "mekanism:update_qio")
        self.assertEqual(mp_case.KILL_QIO_CHANNEL, "mekanism:kill_qio")
        self.assertEqual(sorted(mp_case.EXPLICIT_GAPS), ["B5", "B8", "B9"])

    def test_negative_chunk_region_inspection_for_multiplayer_and_portable_qio_saves(self):
        importer_pos = (-513, 70, -3)
        dashboard_pos = (-514, 70, -3)
        drive_pos = (-515, 70, -3)
        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            region = save_dir / "dimensions/minecraft/overworld/region"
            region.mkdir(parents=True)
            write_synthetic_region(
                region,
                (-33, -1),
                [
                    _encode_be(
                        importer_pos,
                        "mekanism:qio_importer",
                        items_rows=None,
                        upgrade_rows=[(1, "minecraft:iron_ingot", 3)],
                    ),
                    _encode_be(
                        dashboard_pos,
                        "mekanism:qio_dashboard",
                        items_rows=None,
                        upgrade_rows=None,
                    ),
                    _encode_be(
                        drive_pos,
                        "mekanism:qio_drive_array",
                        items_rows=[
                            (
                                mp_case.DRIVE_SLOT,
                                "mekanism:qio_drive_base",
                                1,
                                mp_case.DRIVE_PATCH,
                            )
                        ],
                        upgrade_rows=None,
                    ),
                ],
            )
            imp_be = mp_case.inspect_multiplayer_windows_save(
                save_dir, {"importer": importer_pos}
            )
            dash_be = mp_case.inspect_multiplayer_lifecycle_save(
                save_dir, {"dashboard": dashboard_pos, "drive_array": drive_pos}
            )
            drive_be = mp_case.inspect_portable_qio_save(
                save_dir, {"drive_array": drive_pos}
            )
            self.assertNotIn("Items", imp_be)
            self.assertNotIn("Items", dash_be)
            self.assertEqual(len(drive_be["Items"]), 1)

            # Leaked Items row on importer or mutated drive metadata count MUST fail!
            bad_imp = deepcopy(imp_be)
            bad_imp["Items"] = [handler(0, "minecraft:stone", 1)]
            with self.assertRaises(AssertionError):
                verify_storage(bad_imp, (), mp_case.WINDOWS_IMPORTER_UPGRADES)

            bad_drive = deepcopy(drive_be)
            bad_drive["Items"][0]["components"]["mekanism:drive_metadata"]["count"] = Number(
                "q", 99
            )
            with self.assertRaises(AssertionError):
                verify_storage(bad_drive, mp_case.PORTABLE_DRIVE_HANDLERS, ())

            bad_upgrade = deepcopy(imp_be)
            bad_upgrade["component_upgrade"]["items"][0]["container"] = Number("b", 0)
            with self.assertRaises(AssertionError):
                verify_storage(bad_upgrade, (), (upgrade(1, "minecraft:iron_ingot", 3),))

    def test_multiplayer_scenarios_declare_guest_b_and_reject_missing_guests(self):
        for name in EXPECTED_CASES:
            scenario = mp_case.CASES[name]
            self.assertIsInstance(scenario, Scenario, name)
            self.assertEqual(scenario.guests, ("GuestB",), name)
            with self.assertRaises(AssertionError, msg=name):
                scenario.drive(lambda *w: {}, None, False, guests=None)

    def test_wrong_guest_menu_and_displaced_dashboard_are_rejected(self):
        with TemporaryDirectory() as tmp:
            def guest(*words):
                return {"selected": 2, "carried": None, "hotbar": [{"item": None}]}

            guest.marker = Path(tmp) / "guest"
            guest.marker.with_suffix(".client").write_text("mekanism:qio_dashboard")
            with self.assertRaisesRegex(AssertionError, "guest expected"):
                mp_case._wait_guest_menu(guest, "mekanism:portable_qio_dashboard")
            with self.assertRaisesRegex(AssertionError, "dashboard moved"):
                mp_case._check_dashboard(guest, 1, 2)

    def test_all_three_multiplayer_cases_run_two_client_lan_exercise_end_to_end(self):
        case_specs = {
            "multiplayer-windows": {
                "host_block": "mekanism:qio_importer",
                "guest_block": "mekanism:enrichment_chamber",
            },
            "multiplayer-lifecycle": {
                "host_block": "mekanism:qio_dashboard",
                "guest_block": "mekanism:qio_drive_array",
            },
            "multiplayer-portable-qio": {
                "host_block": "mekanism:qio_dashboard",
                "guest_block": None,
            },
        }
        for case_name, spec in case_specs.items():
            with self.subTest(case=case_name), TemporaryDirectory() as tmp:
                root = Path(tmp)
                binary = root / "devrun-bin"
                binary.write_bytes(b"fake-devrun")
                ctl = root / "sunrise-ctl"
                ctl.write_bytes(b"fake-ctl")
                resources = root / "resources"
                resources.mkdir()
                carried = root / "carried"
                for _, folder in MODS.values():
                    for subdir in ("assets", "data"):
                        (carried / folder / subdir).mkdir(parents=True)
                artifacts = root / "artifacts"

                world_blocks = {}
                target_by_role = {}
                selected_slot = {"guest:GuestB": 1}
                dashboard_claimed = set()
                linked_used = set()
                processes = []
                by_socket = {}
                timeline = []
                lan_port = 47200

                class FakeProc:
                    def __init__(self, cmd, cwd, env, stdout_file, role, session):
                        self.cmd = [str(p) for p in cmd]
                        self.cwd = Path(cwd)
                        self.env = dict(env)
                        self.role = role
                        self.session = session
                        self.returncode = None
                        self.connected = role == "host"
                        self.dimension = "minecraft:overworld"
                        self.sock = Path(self.cmd[self.cmd.index("--control-socket") + 1])
                        self._listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                        self._listener.bind(str(self.sock))
                        self._listener.listen(1)
                        stdout_file.write(f"{role} session={session}\n".encode())
                        stdout_file.flush()

                    def poll(self):
                        return self.returncode

                    def wait(self, timeout=None):
                        if self.returncode is None:
                            raise subprocess.TimeoutExpired(self.cmd, timeout or 0)
                        return self.returncode

                    def kill(self):
                        self.returncode = -9
                        self.close_socket()

                    def close_socket(self):
                        try:
                            self._listener.close()
                        except OSError:
                            pass
                        if self.sock.exists():
                            try:
                                self.sock.unlink()
                            except OSError:
                                pass

                def fake_popen(cmd, cwd=None, env=None, stdin=None, stdout=None, stderr=None):
                    name = Path(cwd).name
                    if "-guest-" in name:
                        prefix, guest_name = name.split("-guest-", 1)
                        session = int(prefix.split("-")[-1])
                        role = f"guest:{guest_name}"
                    else:
                        session = int(name.split("-")[-1])
                        role = "host"
                    proc = FakeProc(cmd, cwd, env, stdout, role, session)
                    processes.append(proc)
                    by_socket[proc.sock] = proc
                    return proc

                def write_expected_save(host_proc):
                    save_region = (
                        host_proc.cwd / "saves/PA/dimensions/minecraft/overworld/region"
                    )
                    save_region.mkdir(parents=True, exist_ok=True)
                    entities = []
                    for pos, block in world_blocks.items():
                        if block == "mekanism:qio_importer":
                            entities.append(
                                _encode_be(
                                    pos, block, items_rows=None,
                                    upgrade_rows=[(1, "minecraft:iron_ingot", 3)],
                                )
                            )
                        elif block == "mekanism:qio_dashboard":
                            entities.append(
                                _encode_be(pos, block, items_rows=None, upgrade_rows=None)
                            )
                        elif block == "mekanism:qio_drive_array":
                            entities.append(
                                _encode_be(
                                    pos,
                                    block,
                                    items_rows=[
                                        (
                                            mp_case.DRIVE_SLOT,
                                            "mekanism:qio_drive_base",
                                            1,
                                            mp_case.DRIVE_PATCH,
                                        )
                                    ],
                                    upgrade_rows=None,
                                )
                            )
                    # All placed blocks are in chunk (0, 0) from spawn position (0.5, 64.0, 0.5).
                    write_synthetic_region(save_region, (0, 0), entities)

                def fake_run(cmd, cwd=None, env=None, text=True, stdout=None, timeout=None):
                    sock = Path(cmd[cmd.index("--socket") + 1])
                    words = [str(w) for w in cmd[cmd.index("--socket") + 2 :]]
                    proc = by_socket[sock]
                    timeline.append((proc.session, proc.role, tuple(words)))

                    def ok(payload):
                        return subprocess.CompletedProcess(cmd, 0, stdout=json.dumps(payload))

                    verb = words[0]
                    if verb == "wait-ready":
                        return ok({"ok": True, "pending_chunks": 0})
                    if verb == "lan" and words[1:] == ["open", "0", "commands"]:
                        return ok({"ok": True, "port": lan_port})
                    if verb == "connect":
                        self.assertFalse(proc.connected)
                        self.assertEqual(words[1:], [f"127.0.0.1:{lan_port}", "GuestB"])
                        proc.connected = True
                        return ok({"ok": True})
                    if verb == "wait-for":
                        self.assertIn(words[1:], (["loaded", "--timeout", "300"],
                                                  ["screen", "playing", "--timeout", "30"]))
                        self.assertTrue(proc.connected)
                        return ok({"ok": True})
                    if verb == "disconnect":
                        self.assertTrue(proc.connected)
                        proc.connected = False
                        return ok({"ok": True})
                    if verb == "state":
                        return ok({"player": {"position": [0.5, 64.0, 0.5]}, "dimension": proc.dimension, "screen": "container"})
                    if verb == "command":
                        cmdline = words[1]
                        if cmdline.startswith("/execute in "):
                            proc.dimension = cmdline.split()[2]
                        if cmdline.startswith("/setblock "):
                            parts = cmdline.split()
                            pos = (int(parts[1]), int(parts[2]), int(parts[3]))
                            world_blocks[pos] = parts[4]
                        return ok({"ok": True})
                    if verb == "look-at-block":
                        pos = (int(words[1]), int(words[2]), int(words[3]))
                        target_by_role[proc.role] = {
                            "pos": list(pos),
                            "block": world_blocks[pos],
                        }
                        return ok({"ok": True})
                    if verb == "status":
                        return ok({"target": target_by_role.get(proc.role)})
                    if verb == "interact":
                        pos = (int(words[1]), int(words[2]), int(words[3]))
                        if proc.role != "host":
                            Path(proc.env["PA_RESULT"]).with_suffix(".client").write_text(world_blocks[pos])
                        return ok({"block": {"pos": list(pos), "block": world_blocks[pos]}})
                    if verb == "select":
                        if words[1] == "mekanism:portable_qio_dashboard":
                            selected_slot[proc.role] = 1
                        else:
                            selected_slot[proc.role] = int(words[1])
                        return ok({"ok": True, "selected": selected_slot[proc.role]})
                    if verb == "use-item":
                        if selected_slot[proc.role] == 8 + proc.session:
                            linked_used.add(proc.session)
                            signal = "linked-reopen" if proc.session else "linked-first"
                            Path(proc.env["PA_RESULT"]).with_name(signal).write_text("PAStorage")
                            return ok({"ok": True})
                        if proc.role not in dashboard_claimed:
                            dashboard_claimed.add(proc.role)
                            return ok({"ok": True})
                        Path(proc.env["PA_RESULT"]).with_suffix(".client").write_text(
                            "mekanism:portable_qio_dashboard"
                        )
                        return ok({"ok": True})
                    if verb == "inventory":
                        components = '{"mekanism:owner":[I;1,2,3,4]}' if proc.role in dashboard_claimed else "{}"
                        dashboard = {"item": "mekanism:portable_qio_dashboard", "count": 1, "components": components}
                        hotbar = [dashboard] + [None] * 8
                        hotbar[7 + proc.session] = dict(dashboard, components='{"mekanism:qio_frequency":{}}')
                        if 0 in linked_used:
                            hotbar[7] = {"item": "minecraft:stone", "count": 7}
                        return ok({"selected": selected_slot[proc.role], "carried": None, "hotbar": hotbar})
                    if verb in ("look", "goto", "close"):
                        return ok({"ok": True})
                    if verb == "wait":
                        if proc.role == "host":
                            marker = Path(proc.env["PA_RESULT"])
                            phase = "reopen" if proc.env.get("PA_REOPEN") else "first open"
                            marker.write_text(phase)
                            marker.with_suffix(".client").write_text("synced")
                        return ok({"ok": True})
                    if verb == "quit":
                        if proc.role == "host" and proc.session == 0:
                            write_expected_save(proc)
                        proc.connected = False
                        proc.returncode = 0
                        proc.close_socket()
                        return ok({"ok": True})
                    raise AssertionError(f"unexpected ctl command: {words}")

                try:
                    with patch("run.subprocess.Popen", side_effect=fake_popen), \
                         patch("run.subprocess.run", side_effect=fake_run):
                        exercise(
                            binary,
                            ctl,
                            resources,
                            carried,
                            case_name,
                            mp_case.CASES[case_name],
                            artifacts,
                        )
                finally:
                    for proc in processes:
                        proc.close_socket()

                # Both sessions launched host + GuestB with isolated env and exited cleanly.
                self.assertEqual(len(processes), 4)
                for session in (0, 1):
                    host = next(p for p in processes if p.session == session and p.role == "host")
                    guest = next(p for p in processes if p.session == session and p.role == "guest:GuestB")
                    self.assertEqual(host.returncode, 0)
                    self.assertEqual(guest.returncode, 0)
                    self.assertNotIn("--world", guest.cmd)
                    self.assertIn("--headless", guest.cmd)
                    self.assertIn("--no-pause", guest.cmd)
                    for key in ISOLATED_ENV_KEYS:
                        self.assertNotEqual(host.env[key], guest.env[key])

                s0_guest = [w for s, r, w in timeline if s == 0 and r == "guest:GuestB"]
                s0_host = [w for s, r, w in timeline if s == 0 and r == "host"]
                self.assertIn(("lan", "open", "0", "commands"), s0_host)
                self.assertIn(("connect", f"127.0.0.1:{lan_port}", "GuestB"), s0_guest)
                self.assertIn(("wait-for", "loaded", "--timeout", "300"), s0_guest)

                if case_name == "multiplayer-windows":
                    self.assertIn(("close",), s0_guest)
                    self.assertTrue(any(w[0] == "interact" for w in s0_guest))
                elif case_name == "multiplayer-lifecycle":
                    self.assertIn(
                        ("command", "/execute in minecraft:the_nether run tp @s 0.5 100 0.5"),
                        s0_guest,
                    )
                    self.assertEqual(s0_guest.count(("disconnect",)), 1)
                    s1_guest = [w for s, r, w in timeline if s == 1 and r == "guest:GuestB"]
                    self.assertTrue(
                        any(
                            w[0] == "command" and w[1].startswith("/execute in minecraft:overworld run tp @s ")
                            for w in s1_guest
                        )
                    )
                elif case_name == "multiplayer-portable-qio":
                    self.assertIn(
                        ("command", "/give GuestB mekanism:portable_qio_dashboard 1"),
                        s0_host,
                    )
                    self.assertIn(("select", "mekanism:portable_qio_dashboard"), s0_guest)
                    self.assertEqual(s0_guest.count(("use-item",)), 3)
                    s1_guest = [w for s, r, w in timeline if s == 1 and r == "guest:GuestB"]
                    self.assertEqual(s1_guest.count(("use-item",)), 2)
                    self.assertEqual(linked_used, {0, 1})
                    self.assertIn(("select", "2"), s1_guest)
                    self.assertIn(("select", "2"), s0_guest)


if __name__ == "__main__":
    unittest.main()
