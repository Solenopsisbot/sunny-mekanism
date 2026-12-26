"""PA runner contracts. Fixtures require only Python's standard library."""
from contextlib import redirect_stderr
from copy import deepcopy
from io import StringIO
import json
from pathlib import Path
import socket
import struct
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import zlib

from region import Number, block_entity, handler, verify_storage
from run import ISOLATED_ENV_KEYS, exercise, main, verify_hook_logs, verify_markers
from runner_source import CHAMBER, FIXTURE, MODS, Scenario, discover, installed, stage_packages


def string(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def field(kind, name, data):
    return bytes([kind]) + string(name) + data


def compound(*fields):
    return b"".join(fields) + b"\0"


def integer(key, value):
    return field(3, key, struct.pack(">i", value))


def compounds(key, rows):
    return field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


# Independent binary fixture. TileEntityElectricMachine.java:100–108 orders the three
# handlers; TileComponentUpgrade.java:257–262 and IListContainerType.java:80–108 write
# only occupied window rows under the lowercase 'items' key (Mekanism ae01d09a2753).
def synthetic_region(directory):
    def entity(x, kind):
        rows = [compound(field(1, "Slot", bytes([slot])), integer("count", n),
                         field(8, "id", string("minecraft:stone"))) for slot, n in ((2, 2), (0, 1), (1, 2))]
        iron = field(10, "type", compound(field(8, "id", string("minecraft:iron_ingot")), integer("count", 1)))
        window = [compound(field(1, "container", bytes([slot])), field(10, "stored", compound(
            iron, field(4, "amount", struct.pack(">q", amount))))) for slot, amount in ((1, 3), (0, 2))]
        return compound(integer("x", x), integer("y", 70), integer("z", -3),
                        field(8, "id", string(kind)), compounds("Items", rows),
                        field(10, "component_upgrade", compound(compounds("items", window))))

    root = compound(integer("xPos", -33), integer("zPos", -1), compounds("block_entities", [
        entity(-514, CHAMBER.block), entity(-513, CHAMBER.block), entity(-515, "minecraft:furnace")]))
    payload = zlib.compress(b"\x0a\0\0" + root)
    # Chunk (-33,-1) is local (31,31) in region (-2,-1).
    sectors = bytearray(3 * 4096)
    sectors[4092:4096] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197:8197 + len(payload)] = payload
    (directory / "r.-2.-1.mca").write_bytes(sectors)


class SavedRows(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.region = Path(tmp.name)
        synthetic_region(self.region)
        self.entity = block_entity(self.region, (-513, 70, -3), CHAMBER.block)

    def check(self):
        verify_storage(self.entity, CHAMBER.handlers, CHAMBER.upgrades)

    def test_negative_region_selects_position_and_ignores_only_row_order(self):
        self.assertEqual(self.entity["x"], Number("i", -513))
        self.check()
        with self.assertRaises(AssertionError):
            block_entity(self.region, (-515, 70, -3), CHAMBER.block)

    def test_exact_disk_rows(self):
        valid = self.entity
        for slot, key, value in (
            ("handler", "id", "minecraft:dirt"),
            ("handler", "count", Number("b", 2)),
            ("handler", "Slot", Number("i", 2)),
            ("handler", "components", {"minecraft:damage": Number("i", 3)}),
            ("window", "amount", Number("i", 3)),
            ("type", "id", "minecraft:stone"),
            ("type", "count", Number("b", 1)),
            ("type", "components", {"!minecraft:custom_name": {}}),
        ):
            with self.subTest(slot=slot, key=key):
                self.entity = deepcopy(valid)
                stored = self.entity["component_upgrade"]["items"][0]["stored"]
                target = {"handler": self.entity["Items"][0], "window": stored, "type": stored["type"]}[slot]
                target[key] = value
                with self.assertRaises(AssertionError):
                    self.check()

    def test_unexpected_duplicate_extra_and_misnamed_rows(self):
        for field_name, index_name in (("Items", "Slot"), ("items", "container")):
            rows = (self.entity if field_name == "Items" else self.entity["component_upgrade"])[field_name]
            for index in (rows[0][index_name], Number("b", 9)):
                with self.subTest(field_name=field_name, index=index):
                    rows.append(dict(rows[0], **{index_name: index}))
                    with self.assertRaises(AssertionError):
                        self.check()
                    rows.pop()
        window = self.entity["component_upgrade"]
        window["Items"] = window.pop("items")
        with self.assertRaises(AssertionError):
            self.check()

    def test_explicit_legacy_row_and_component_patch(self):
        # Historical handler 4 is preserved beside the current handler and window in this case only.
        historical = handler(4, "minecraft:redstone", 1, {"minecraft:custom_data": {"v": Number("h", 7)}})
        self.entity["Items"].append(deepcopy(historical))
        verify_storage(self.entity, (*CHAMBER.handlers, historical), CHAMBER.upgrades)
        with self.assertRaises(AssertionError):
            self.check()
        self.entity["Items"][-1]["components"]["minecraft:custom_data"]["v"] = Number("i", 7)
        with self.assertRaises(AssertionError):
            verify_storage(self.entity, (*CHAMBER.handlers, historical), CHAMBER.upgrades)


class Runner(unittest.TestCase):
    def test_caught_hook_failure_invalidates_successful_process_markers(self):
        with TemporaryDirectory() as root:
            marker = Path(root) / "open-0"
            marker.write_text("first open")
            marker.with_suffix(".client").write_text("synced")
            verify_markers(marker, "first open")
            game = Path(root) / "game-0-guest-observer"
            log = game / "isolated-home/logs/latest.log"
            log.parent.mkdir(parents=True)
            log.write_text("[Server thread/WARN]: optional content missing\n")
            verify_hook_logs(game)
            log.write_text("[Server thread/ERROR]: [mod_vocab::runtime] mod pa_observer "
                           "panicked in hook level_tick_pre and has been disabled\n")
            with self.assertRaisesRegex(AssertionError, "guest-observer.*level_tick_pre"):
                verify_hook_logs(game)

    def test_chamber_requires_carry_output_from_its_own_worktree(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            errors = StringIO()
            with patch("run.ROOT", root), patch("sys.argv", ["run.py", "--case", "chamber",
                                                            "game", "ctl", "resources"]):
                with redirect_stderr(errors), self.assertRaises(SystemExit) as failure:
                    main()
            self.assertEqual(failure.exception.code, 2)
            self.assertIn(str(root / "mods/mekanism/assets"), errors.getvalue())

    def test_both_processes_require_their_own_client_marker(self):
        with TemporaryDirectory() as tmp:
            first, second = (Path(tmp) / name for name in ("open-0", "open-1"))
            first.write_text("first open")
            first.with_suffix(".client").write_text("synced")
            verify_markers(first, "first open")
            second.write_text("reopen")
            with self.assertRaisesRegex(AssertionError, "open-1.client"):
                verify_markers(second, "reopen")
            second.with_suffix(".client").write_text("synced")
            verify_markers(second, "reopen")

    def test_family_directory_registers_independent_cases(self):
        with TemporaryDirectory() as tmp:
            family = Path(tmp) / "cases/e1"
            family.mkdir(parents=True)
            (family / "observer.rs").touch()
            (family / "case.py").write_text(
                'from runner_source import Case\n'
                'CASES = {"e1-clay": Case("mekanism:enrichment_chamber", (), ())}\n')
            case, observer = discover(Path(tmp))["e1-clay"]
            self.assertEqual(observer, family / "observer.rs")
            self.assertEqual(tuple(installed(case, "e1-clay")), tuple(MODS))

    def test_packaged_case_stages_shipped_menu_and_carried_resources(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for _, folder in MODS.values():
                for subdir in ("assets", "data"):
                    (root / folder / subdir).mkdir(parents=True)
                (root / folder / "data/from-pack").write_text(folder)
            dest = root / "sunrise-native-mods"
            stage_packages(dest, root, "chamber", CHAMBER)
            menu = Path("data/mekanism/sunrise/menu/enrichment_chamber.json")
            self.assertEqual((dest / "mekanism" / menu).read_bytes(),
                             (FIXTURE.parents[1] / menu).read_bytes())
            for mod, (_, folder) in MODS.items():
                self.assertEqual((dest / mod / "data/from-pack").read_text(), folder)
            self.assertTrue((dest / "pa_observer/sunrise-mod.toml").is_file())


class _FakeGameProcess:
    def __init__(self, cmd, cwd, env, stdout_file, role, session):
        self.cmd = [str(part) for part in cmd]
        self.cwd = Path(cwd)
        self.env = dict(env)
        self.role = role
        self.session = session
        self.returncode = None
        self.killed = False
        self.connected = role == "host"
        self.sock_path = Path(self.cmd[self.cmd.index("--control-socket") + 1])
        self._listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self._listener.bind(str(self.sock_path))
        self._listener.listen(1)
        stdout_file.write(f"started {role} session={session}\n".encode())
        stdout_file.flush()
        home_logs = Path(self.env["SUNRISE_HOME"]) / "logs"
        home_logs.mkdir(parents=True, exist_ok=True)
        (home_logs / "latest.log").write_text(f"{role} session {session} latest log\n")

    def poll(self):
        return self.returncode

    def wait(self, timeout=None):
        if self.returncode is None:
            raise subprocess.TimeoutExpired(self.cmd, timeout or 0)
        return self.returncode

    def exit_clean(self):
        self.returncode = 0
        self._close_socket()

    def kill(self):
        self.killed = True
        self.returncode = -9
        self._close_socket()

    def _close_socket(self):
        try:
            self._listener.close()
        except OSError:
            pass
        if self.sock_path.exists():
            try:
                self.sock_path.unlink()
            except OSError:
                pass


class _FakeMultiplayerHarness:
    def __init__(self, lan_port=45678):
        self.lan_port = lan_port
        self.processes = []
        self.by_socket = {}
        self.timeline = []
        self.lan_open_port = None

    def popen(self, cmd, cwd=None, env=None, stdin=None, stdout=None, stderr=None):
        game_dir = Path(cwd)
        name = game_dir.name
        if "-guest-" in name:
            prefix, guest_name = name.split("-guest-", 1)
            session = int(prefix.split("-")[-1])
            role = f"guest:{guest_name}"
        else:
            session = int(name.split("-")[-1])
            role = "host"
        proc = _FakeGameProcess(cmd, cwd, env, stdout, role, session)
        self.processes.append(proc)
        self.by_socket[proc.sock_path] = proc
        return proc

    def run_ctl(self, cmd, cwd=None, env=None, text=True, stdout=None, timeout=None):
        sock = Path(cmd[cmd.index("--socket") + 1])
        words = [str(w) for w in cmd[cmd.index("--socket") + 2 :]]
        proc = self.by_socket[sock]
        self.timeline.append((proc.session, proc.role, tuple(words)))

        def ok(payload):
            return subprocess.CompletedProcess(cmd, 0, stdout=json.dumps(payload))

        def fail(message):
            return subprocess.CompletedProcess(cmd, 1, stdout=json.dumps({"error": message}))

        verb = words[0]
        if verb == "wait-ready":
            return ok({"ok": True, "pending_chunks": 0})
        if verb == "lan" and words[1:] == ["open", "0", "commands"]:
            self.lan_open_port = self.lan_port
            return ok({"ok": True, "port": self.lan_port})
        if verb == "connect":
            if proc.connected:
                return fail("leave the current world first")
            expected_addr = f"127.0.0.1:{self.lan_open_port}"
            if words[1] != expected_addr:
                return fail(f"unexpected address {words[1]}")
            proc.connected = True
            return ok({"ok": True})
        if verb == "wait-for" and words[1] == "loaded":
            if not proc.connected:
                return fail("not connected")
            return ok({"ok": True})
        if verb == "disconnect":
            if not proc.connected:
                return fail("not connected to a server")
            proc.connected = False
            return ok({"ok": True})
        if verb == "wait":
            if proc.role == "host":
                marker = Path(proc.env["PA_RESULT"])
                phase = "reopen" if proc.env.get("PA_REOPEN") else "first open"
                marker.write_text(phase)
                marker.with_suffix(".client").write_text("synced")
            return ok({"ok": True})
        if verb == "quit":
            proc.connected = False
            proc.exit_clean()
            return ok({"ok": True})
        return ok({"ok": True, "words": words})

    def cleanup(self):
        for proc in self.processes:
            proc._close_socket()


def _make_fake_env(root):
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
    return binary, ctl, resources, carried, artifacts


class MultiplayerRunner(unittest.TestCase):
    def test_scenario_rejects_invalid_and_duplicate_guest_names(self):
        noop = lambda *args, **kwargs: None
        for bad in (["GuestB"], ("",), ("Guest/B",), ("../evil",), ("GuestB", "GuestB")):
            with self.subTest(guests=bad):
                with self.assertRaises((TypeError, ValueError)):
                    Scenario(drive=noop, inspect_save=noop, guests=bad)

    def test_two_client_scenario_exercise_end_to_end(self):
        with TemporaryDirectory() as tmp:
            binary, ctl, resources, carried, artifacts = _make_fake_env(Path(tmp))
            harness = _FakeMultiplayerHarness(lan_port=45678)
            self.addCleanup(harness.cleanup)
            observed_drives = []
            observed_saves = []

            def drive(command, prior_witness, reopen, *, guests):
                self.assertEqual(tuple(guests), ("GuestB",))
                guest = guests["GuestB"]
                self.assertTrue(guest.connected)
                command("command", "/say host-ready")
                guest("command", "/say guest-ready")
                observed_drives.append((reopen, prior_witness, guest.name))
                return prior_witness or {"anchor": (10, 67, 12)}

            def inspect_save(save_dir, witness):
                observed_saves.append((save_dir.name, witness))

            scenario = Scenario(
                drive=drive,
                inspect_save=inspect_save,
                ticks=10,
                mods=("mekanism",),
                guests=("GuestB",),
            )
            with patch("run.subprocess.Popen", side_effect=harness.popen), \
                 patch("run.subprocess.run", side_effect=harness.run_ctl):
                exercise(binary, ctl, resources, carried, "mp-demo", scenario, artifacts)

            self.assertEqual(
                observed_drives,
                [(False, None, "GuestB"), (True, {"anchor": (10, 67, 12)}, "GuestB")],
            )
            self.assertEqual(observed_saves, [("PA", {"anchor": (10, 67, 12)})])
            self.assertEqual(len(harness.processes), 4)

            for session in (0, 1):
                host = next(p for p in harness.processes if p.session == session and p.role == "host")
                guest = next(p for p in harness.processes if p.session == session and p.role == "guest:GuestB")
                # Host launches with --world PA --creative --headless --no-pause.
                self.assertIn("--world", host.cmd)
                self.assertIn("--creative", host.cmd)
                self.assertIn("--headless", host.cmd)
                self.assertIn("--no-pause", host.cmd)
                # Guest launches at title screen: NO --world, NO --creative, WITH --headless --no-pause.
                self.assertNotIn("--world", guest.cmd)
                self.assertNotIn("--creative", guest.cmd)
                self.assertIn("--headless", guest.cmd)
                self.assertIn("--no-pause", guest.cmd)
                self.assertEqual(guest.cwd.name, f"game-{session}-guest-GuestB")
                self.assertEqual(guest.env["SUNRISE_NO_AUDIO"], "1")
                self.assertEqual(guest.env["SUNRISE_LAUNCHER_NO_SELF_UPDATE"], "1")
                self.assertEqual(guest.env["PA_CASE"], "mp-demo")
                self.assertNotEqual(host.env["PA_RESULT"], guest.env["PA_RESULT"])
                self.assertTrue(guest.env["PA_RESULT"].endswith(f"open-{session}-guest-GuestB"))
                # Isolated per-process directories for all 7 env keys.
                for key in ISOLATED_ENV_KEYS:
                    self.assertNotEqual(host.env[key], guest.env[key], key)
                    self.assertTrue(Path(guest.env[key]).is_relative_to(guest.cwd), key)
                # Both processes exited cleanly (never killed).
                self.assertEqual(host.returncode, 0)
                self.assertEqual(guest.returncode, 0)
                self.assertFalse(host.killed)
                self.assertFalse(guest.killed)

                session_events = [(role, words) for s, role, words in harness.timeline if s == session]
                lan_idx = session_events.index(("host", ("lan", "open", "0", "commands")))
                connect_idx = session_events.index(("guest:GuestB", ("connect", "127.0.0.1:45678", "GuestB")))
                loaded_idx = session_events.index(("guest:GuestB", ("wait-for", "loaded", "--timeout", "300")))
                guest_disc_idx = session_events.index(("guest:GuestB", ("disconnect",)))
                guest_quit_idx = session_events.index(("guest:GuestB", ("quit",)))
                host_quit_idx = session_events.index(("host", ("quit",)))
                self.assertLess(lan_idx, connect_idx)
                self.assertLess(connect_idx, loaded_idx)
                self.assertLess(loaded_idx, guest_disc_idx)
                self.assertLess(guest_disc_idx, guest_quit_idx)
                self.assertLess(guest_quit_idx, host_quit_idx)

    def test_two_client_guest_mid_phase_disconnect_and_reconnect(self):
        with TemporaryDirectory() as tmp:
            binary, ctl, resources, carried, artifacts = _make_fake_env(Path(tmp))
            harness = _FakeMultiplayerHarness(lan_port=49152)
            self.addCleanup(harness.cleanup)

            def drive(command, prior_witness, reopen, *, guests):
                guest = guests["GuestB"]
                guest.disconnect()
                self.assertFalse(guest.connected)
                if not reopen:
                    guest.reconnect()
                    self.assertTrue(guest.connected)
                    guest.disconnect()
                    self.assertFalse(guest.connected)
                return {"ok": True}

            scenario = Scenario(
                drive=drive,
                inspect_save=lambda save_dir, witness: None,
                ticks=4,
                mods=("mekanism",),
                guests=("GuestB",),
            )
            with patch("run.subprocess.Popen", side_effect=harness.popen), \
                 patch("run.subprocess.run", side_effect=harness.run_ctl):
                exercise(binary, ctl, resources, carried, "mp-lifecycle", scenario, artifacts)

            s0_guest = [words for s, role, words in harness.timeline if s == 0 and role == "guest:GuestB"]
            self.assertEqual(
                s0_guest,
                [
                    ("connect", "127.0.0.1:49152", "GuestB"),
                    ("wait-for", "loaded", "--timeout", "300"),
                    ("disconnect",),
                    ("connect", "127.0.0.1:49152", "GuestB"),
                    ("wait-for", "loaded", "--timeout", "300"),
                    ("disconnect",),
                    ("quit",),
                ],
            )
            s1_guest = [words for s, role, words in harness.timeline if s == 1 and role == "guest:GuestB"]
            self.assertEqual(
                s1_guest,
                [
                    ("connect", "127.0.0.1:49152", "GuestB"),
                    ("wait-for", "loaded", "--timeout", "300"),
                    ("disconnect",),
                    ("quit",),
                ],
            )

    def test_two_client_failure_kills_both_processes_and_copies_guest_logs(self):
        with TemporaryDirectory() as tmp:
            binary, ctl, resources, carried, artifacts = _make_fake_env(Path(tmp))
            harness = _FakeMultiplayerHarness(lan_port=45679)
            self.addCleanup(harness.cleanup)

            def failing_drive(command, prior_witness, reopen, *, guests):
                crash_dir = Path(guests["GuestB"].game_dir) / "crash-reports"
                crash_dir.mkdir(parents=True, exist_ok=True)
                (crash_dir / "crash-guest.txt").write_text("guest crash report\n")
                raise RuntimeError("boom inside multiplayer drive")

            scenario = Scenario(
                drive=failing_drive,
                inspect_save=lambda save_dir, witness: None,
                ticks=4,
                mods=("mekanism",),
                guests=("GuestB",),
            )
            stderr = StringIO()
            with patch("run.subprocess.Popen", side_effect=harness.popen), \
                 patch("run.subprocess.run", side_effect=harness.run_ctl), \
                 redirect_stderr(stderr):
                with self.assertRaisesRegex(RuntimeError, "boom inside multiplayer drive"):
                    exercise(binary, ctl, resources, carried, "mp-fail", scenario, artifacts)

            self.assertEqual(len(harness.processes), 2)
            for proc in harness.processes:
                self.assertTrue(proc.killed, f"{proc.role} was not killed on failure")

            artifact_dirs = list(artifacts.glob("mp-fail-pa-*"))
            self.assertEqual(len(artifact_dirs), 1)
            dest = artifact_dirs[0]
            self.assertTrue((dest / "case.txt").is_file())
            self.assertTrue((dest / "ctl-0.log").is_file())
            self.assertTrue((dest / "ctl-0-guest-GuestB.log").is_file())
            self.assertTrue(list(dest.glob("game-0/*/logs/latest.log")))
            self.assertTrue(list(dest.glob("game-0-guest-GuestB/*/logs/latest.log")))
            self.assertTrue((dest / "game-0-guest-GuestB/crash-reports/crash-guest.txt").is_file())

    def test_single_client_scenario_remains_backwards_compatible(self):
        with TemporaryDirectory() as tmp:
            binary, ctl, resources, carried, artifacts = _make_fake_env(Path(tmp))
            harness = _FakeMultiplayerHarness()
            self.addCleanup(harness.cleanup)
            calls = []

            def legacy_drive(command, prior_witness, reopen):
                calls.append((reopen, prior_witness))
                return prior_witness or {"pos": (1, 2, 3)}

            scenario = Scenario(
                drive=legacy_drive,
                inspect_save=lambda save_dir, witness: None,
                ticks=4,
                mods=("mekanism",),
            )
            with patch("run.subprocess.Popen", side_effect=harness.popen), \
                 patch("run.subprocess.run", side_effect=harness.run_ctl):
                exercise(binary, ctl, resources, carried, "single-legacy", scenario, artifacts)

            self.assertEqual(calls, [(False, None), (True, {"pos": (1, 2, 3)})])
            self.assertEqual(len(harness.processes), 2)
            self.assertTrue(all(p.role == "host" for p in harness.processes))
            self.assertFalse(any(words[0] == "lan" for _, _, words in harness.timeline))


if __name__ == "__main__":
    unittest.main()
