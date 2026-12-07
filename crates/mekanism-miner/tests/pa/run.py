"""Run the Digital Miner PA harness by passing the staged executable, sunrise-ctl, and prepared resources."""
import json
import os
from pathlib import Path
import select
import shutil
import signal
import subprocess
import sys
import tempfile

from stage import ROOT, stage

binary, ctl, resources = (Path(arg).resolve(strict=True) for arg in sys.argv[1:])
with tempfile.TemporaryDirectory(prefix="n29-game-") as temp:
    game = Path(temp)
    exe = game / "devrun"
    shutil.copy2(binary, exe)
    package = game / "sunrise-native-mods/mekanism"
    stage(package)
    mod = ROOT / "crates/mekanism"
    shutil.copy2(mod / "sunrise-mod.toml", package)
    layout = Path("data/mekanism/sunrise/menu/formulaic_assemblicator.json")
    (package / layout.parent).mkdir(parents=True)
    shutil.copy2(mod / layout, package / layout)
    env = os.environ.copy()
    for key in ("SUNRISE_HOME", "SUNRISE_LAUNCHER_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME"):
        env[key] = tempfile.mkdtemp(dir=game)
    result = game / "result"
    env.update(SUNRISE_NO_AUDIO="1", SUNRISE_LAUNCHER_NO_SELF_UPDATE="1", N29_RESULT=str(result))
    socket = game / "ctl.sock"

    def command(*args):
        value = subprocess.run([ctl, "--socket", socket, *args], cwd=game, env=env,
                               check=True, text=True, stdout=subprocess.PIPE, timeout=360)
        return json.loads(value.stdout)

    pid = command("launch", "--game", exe, "--game-dir", game, "--resources", resources,
                  "--world", "N29", "--creative", "--headless")["pid"]
    fd = os.pidfd_open(pid)
    stopped = select.poll()
    stopped.register(fd, select.POLLIN)
    try:
        command("wait-ready", "300")
        command("command", "/forceload add 0 0")
        command("command", "/tp @s 0.5 121 0.5")
        command("wait", "30")
        command("command", "/setblock 0 120 0 mekanism:formulaic_assemblicator")
        command("wait", "60")
        assert result.read_text() == "encoded oak_log; crafted 4 oak_planks"
        print(result.read_text(), flush=True)
    finally:
        try:
            command("quit")
        finally:
            if not stopped.poll(60000):
                signal.pidfd_send_signal(fd, signal.SIGKILL)
            os.close(fd)
            if not result.exists() and socket.with_suffix(".log").exists():
                print(socket.with_suffix(".log").read_text()[-6000:], file=sys.stderr)
