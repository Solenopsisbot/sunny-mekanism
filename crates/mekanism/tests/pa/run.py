"""Run a selectable PA case against fresh isolated Sunrise processes."""
import argparse
from contextlib import ExitStack, contextmanager
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

from region import block_entity, verify_storage
from runner_source import ROOT, Case, Scenario, discover, installed, stage_packages

PHASES = ("first open", "reopen")
ISOLATED_ENV_KEYS = (
    "SUNRISE_HOME",
    "SUNRISE_LAUNCHER_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "SUNRISE_LAUNCHER_TRASH",
    "SUNRISE_LAUNCHER_CLIPBOARD",
    "SUNRISE_LAUNCHER_DESKTOP",
)


def verify_markers(marker, phase):
    for path, expected in ((marker, phase), (marker.with_suffix(".client"), "synced")):
        actual = path.read_text() if path.is_file() else None
        if actual != expected:
            raise AssertionError(f"{path.name}: expected {expected!r}, got {actual!r}")


def verify_hook_logs(game):
    """A caught panic can disable one hook while another still writes its marker."""
    for pattern in ("*/logs/latest.log", "logs/latest.log"):
        for path in game.glob(pattern):
            with path.open(errors="replace") as log:
                for line in log:
                    if "[mod_vocab::runtime] mod " in line and " panicked in hook " in line:
                        raise AssertionError(f"{game.name}: {line.strip()}")


def _isolated_env(game, marker, name, session):
    env = os.environ.copy()
    for key in ISOLATED_ENV_KEYS:
        env[key] = tempfile.mkdtemp(dir=game)
    env.update(
        SUNRISE_NO_AUDIO="1",
        SUNRISE_LAUNCHER_NO_SELF_UPDATE="1",
        PA_RESULT=str(marker),
        PA_CASE=name,
    )
    env.pop("PA_REOPEN", None)
    env.pop("SUNRISE_PLAYER_NAME", None)
    env.pop("SUNRISE_SESSION_FILE", None)
    if session:
        env["PA_REOPEN"] = "1"
    return env


def _make_command(ctl, sock, game, env):
    def command(*words):
        answer = subprocess.run(
            [ctl, "--socket", sock, *(str(word) for word in words)],
            cwd=game,
            env=env,
            text=True,
            stdout=subprocess.PIPE,
            timeout=360,
        )
        if answer.returncode:
            raise RuntimeError(f"{words}: {answer.stdout}")
        return json.loads(answer.stdout)

    return command


def _wait_for_socket(process, sock, label, timeout=300):
    deadline = time.monotonic() + timeout
    while not sock.is_socket():
        if time.monotonic() >= deadline:
            raise TimeoutError(f"{label} failed to open control socket")
        try:
            status = process.wait(timeout=0.1)
        except subprocess.TimeoutExpired:
            continue
        raise RuntimeError(f"{label} exited with status {status} before opening control socket")


class GuestClient:
    """Callable `sunrise-ctl` driver and LAN connection lifecycle controller for one guest."""

    def __init__(self, name, port, command, marker, game_dir, log_path):
        self.name = name
        self.port = port
        self._command = command
        self.marker = marker
        self.game_dir = game_dir
        self.log_path = log_path
        self.connected = False

    def __call__(self, *words):
        result = self._command(*words)
        if words:
            verb = str(words[0])
            if verb == "disconnect":
                self.connected = False
            elif verb == "connect":
                self.connected = True
        return result

    def connect(self, port=None, timeout=300):
        target_port = self.port if port is None else port
        self.port = target_port
        self._command("connect", f"127.0.0.1:{target_port}", self.name)
        self._command("wait-for", "loaded", "--timeout", str(timeout))
        self.connected = True

    def disconnect(self):
        if not self.connected:
            return
        self._command("disconnect")
        self.connected = False

    def reconnect(self, port=None, timeout=300):
        if self.connected:
            self.disconnect()
        self.connect(port=port, timeout=timeout)


@contextmanager
def game_process(exe, ctl, resources, root, saves, session, name, *, local_view=False):
    game = root / f"game-{session}"
    game.mkdir()
    (game / "saves").symlink_to(saves, target_is_directory=True)
    marker = root / f"open-{session}"
    env = _isolated_env(game, marker, name, session)
    sock = game / "ctl.sock"
    command = _make_command(ctl, sock, game, env)

    # Machine and LAN fixtures stay within a few blocks of each player. Keep
    # the default streaming area for worldgen and long-distance scenarios.
    view = ["--render-distance", "3"] if local_view else []
    with (root / f"ctl-{session}.log").open("wb") as log:
        process = subprocess.Popen(
            [exe, "--world", "PA", "--creative", "--headless", "--no-pause", *view,
             "--game-dir", game, "--resources", resources, "--control-socket", sock],
            cwd=game, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
        try:
            _wait_for_socket(process, sock, "game")
            command("wait-ready", "300")
            yield command, marker
            command("quit")
            status = process.wait(timeout=60)
            if status:
                raise RuntimeError(f"game quit with status {status}")
            verify_hook_logs(game)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()


@contextmanager
def guest_process(exe, ctl, resources, root, session, name, guest_name, port):
    game = root / f"game-{session}-guest-{guest_name}"
    game.mkdir()
    marker = root / f"open-{session}-guest-{guest_name}"
    env = _isolated_env(game, marker, name, session)
    sock = game / "ctl.sock"
    command = _make_command(ctl, sock, game, env)
    log_path = root / f"ctl-{session}-guest-{guest_name}.log"

    with log_path.open("wb") as log:
        process = subprocess.Popen(
            [exe, "--headless", "--no-pause", "--render-distance", "3", "--game-dir", game,
             "--resources", resources, "--control-socket", sock],
            cwd=game, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
        try:
            _wait_for_socket(process, sock, f"guest {guest_name}")
            guest = GuestClient(guest_name, port, command, marker, game, log_path)
            guest.connect(port=port)
            yield guest
            if guest.connected:
                guest.disconnect()
            command("quit")
            status = process.wait(timeout=60)
            if status:
                raise RuntimeError(f"guest {guest_name} quit with status {status}")
            verify_hook_logs(game)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()


def _wait_and_verify_markers(command, marker, ticks, phase, name):
    for _ in range(0, ticks, 2):
        if marker.is_file() and marker.with_suffix(".client").is_file():
            break
        command("wait", "2")
    verify_markers(marker, phase)
    print(f"{name}: server={phase!r}, client='synced'", flush=True)


def place(command, block):
    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    if block == "mekanism:digital_miner":
        # Digital Miner is a 3x2x3 bounded machine whose front console overhangs z - 1; place it
        # with the real item so `PlaceBounds` installs all 17 `mekanism:bounding_block` cells.
        pos = (x, y, z + 2)
        command("command", f"/fill {x-2} {y-1} {z-2} {x+3} {y-1} {z+4} minecraft:stone")
        command("command", f"/fill {x-2} {y} {z-2} {x+3} {y+3} {z+4} minecraft:air")
        command("command", f"/setblock {x+2} {y} {z+1} minecraft:furnace")
        command("command", f"/tp @s {x+0.5} {y} {z-0.5}")
        command("command", "/clear @s")
        command("command", f"/give @s {block} 1")
        command("hotbar", "1")
        command("wait", "5")
        command("look-at-block", str(pos[0]), str(pos[1] - 1), str(pos[2]))
        command("wait", "2")
        command("interact", str(pos[0]), str(pos[1] - 1), str(pos[2]))
        command("wait", "5")
        command("command", "/clear @s")
        return pos
    command("command", f"/fill {x-1} {y-1} {z-1} {x+1} {y-1} {z+2} minecraft:stone")
    command("command", f"/fill {x-1} {y} {z-1} {x+1} {y+2} {z+2} minecraft:air")
    command("command", f"/setblock {x+1} {y} {z+2} minecraft:furnace")
    command("command", f"/setblock {x} {y} {z+2} {block}")
    return (x, y, z+2)


def open_menu(command, block, pos):
    x, y, z = pos
    if block == "mekanism:digital_miner":
        stand = (x+0.5, y, z-2.5)
        click_pos = (x, y, z-1)
        expected_click = "mekanism:bounding_block"
        furnace_pos = (x+2, y, z-1)
    else:
        stand = (x+0.5, y, z-1.5)
        click_pos = pos
        expected_click = block
        furnace_pos = (x+1, y, z)
    command("command", "/tp @s " + " ".join(map(str, stand)))
    command("wait", "10")
    command("goto", *map(str, stand), "--near", "0.8")
    player = command("state")["player"]["position"]
    if math.dist(player, stand) > 1:
        raise AssertionError(f"player at {player} did not reach {stand}")
    for coords, expected in ((furnace_pos, "minecraft:furnace"), (click_pos, expected_click)):
        command("look-at-block", *map(str, coords))
        command("wait", "2")
        target = command("status")["target"]
        if not target or target["pos"] != list(coords) or target["block"] != expected:
            raise AssertionError(f"expected {expected} at {coords}, got {target}")
    click = command("interact", *map(str, click_pos))
    if click["block"]["pos"] != list(click_pos) or click["block"]["block"] != expected_click:
        raise AssertionError(f"interaction missed {expected_click} at {click_pos}: {click}")


def exercise(binary, ctl, resources, carried, name, case, artifacts):
    with tempfile.TemporaryDirectory(prefix="pa-") as tmp:
        root = Path(tmp)
        exe = root / "devrun"
        shutil.copy2(binary, exe)
        stage_packages(root / "sunrise-native-mods", carried, name, case)
        saves = root / "saves"
        saves.mkdir()
        pos = None
        phase = "setup"
        try:
            packages = sorted(p.name for p in (root / "sunrise-native-mods").iterdir())
            for session, phase in enumerate(PHASES):
                print(f"{name}: launching {phase}, executable={binary}, packages={packages}", flush=True)
                with game_process(
                    exe, ctl, resources, root, saves, session, name,
                    local_view=isinstance(case, Case) or bool(case.guests),
                ) as (command, marker):
                    if isinstance(case, Scenario):
                        if case.guests:
                            lan = command("lan", "open", "0", "commands")
                            port = lan.get("port")
                            if not isinstance(port, int) or isinstance(port, bool) or port <= 0:
                                raise RuntimeError(f"{name}: lan open returned invalid port: {lan!r}")
                            print(
                                f"{name}: {phase}, opened LAN on port {port} for guests={case.guests}",
                                flush=True,
                            )
                            with ExitStack() as stack:
                                guests = {
                                    guest_name: stack.enter_context(
                                        guest_process(
                                            exe, ctl, resources, root, session, name, guest_name, port
                                        )
                                    )
                                    for guest_name in case.guests
                                }
                                pos = case.drive(command, pos, bool(session), guests=guests)
                                print(f"{name}: {phase}, witness={pos!r}", flush=True)
                                _wait_and_verify_markers(command, marker, case.ticks, phase, name)
                        else:
                            pos = case.drive(command, pos, bool(session))
                            print(f"{name}: {phase}, witness={pos!r}", flush=True)
                            _wait_and_verify_markers(command, marker, case.ticks, phase, name)
                    else:
                        if session == 0:
                            pos = place(command, case.block)
                        print(f"{name}: {phase}, block {case.block} at {pos}, "
                              f"chunk {(pos[0] // 16, pos[2] // 16)}", flush=True)
                        open_menu(command, case.block, pos)
                        if case.after_open:
                            case.after_open(command, pos, bool(session))
                        _wait_and_verify_markers(command, marker, case.ticks, phase, name)
                        command("close")
                if session == 0:
                    if isinstance(case, Scenario):
                        case.inspect_save(saves / "PA", pos)
                        continue
                    region = saves / "PA/dimensions/minecraft/overworld/region"
                    entity = block_entity(region, pos, case.block)
                    verify_storage(entity, case.handlers, case.upgrades)
                    print(f"{name}: saved Items={entity.get('Items', [])!r}, "
                          f"component_upgrade={entity.get('component_upgrade', {})!r}", flush=True)
        except BaseException:
            destination = artifacts / f"{name}-{root.name}"
            destination.mkdir(parents=True)
            chunk = (pos[0] // 16, pos[2] // 16) if pos and not isinstance(case, Scenario) else None
            (destination / "case.txt").write_text(f"{name} {phase} witness={pos!r} chunk={chunk!r}\n")
            for pattern in (
                "open-*",
                "ctl-*.log",
                "game-*/*/logs/latest.log",
                "game-*/logs/latest.log",
                "game-*/*/crash-reports/*",
                "game-*/crash-reports/*",
            ):
                for log in root.glob(pattern):
                    output = destination / log.relative_to(root)
                    output.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(log, output)
            print(f"{name}: failure logs and process markers at {destination}", file=sys.stderr)
            raise


def main():
    cases = discover()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--case", choices=cases, default="n62")
    parser.add_argument("--carried", type=Path, default=ROOT / "mods")
    parser.add_argument("--artifacts", type=Path, default=ROOT / "target/pa-artifacts")
    parser.add_argument("paths", type=Path, nargs="*", metavar="PATH")
    args = parser.parse_args()
    if args.list:
        print("\n".join(cases))
        return
    if len(args.paths) != 3:
        parser.error("expected the case executable, sunrise-ctl and prepared resources")
    case = cases[args.case][0]
    carried = args.carried.resolve()
    for _, folder in installed(case, args.case).values():
        for subdir in (("assets",) if args.case == "n62" else ("assets", "data")):
            if not (carried / folder / subdir).is_dir():
                parser.error(f"missing carry output at {carried / folder / subdir}; "
                             f"run tools/carry_over.py in {ROOT}")
    exercise(*(p.resolve(strict=True) for p in args.paths), carried, args.case, case, args.artifacts)


if __name__ == "__main__":
    main()
