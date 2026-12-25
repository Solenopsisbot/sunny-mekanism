"""Offline batch checks using a stand-in Python runner and empty game inputs."""
from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import batch
import suite


class BatchTests(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(TemporaryDirectory())).resolve()
        self.out = root / "output"
        self.binary = root / "devrun"
        self.binary.touch()
        ctl = root / "ctl"
        ctl.touch()
        resources = root / "resources"
        resources.mkdir()
        self.args = list(map(str, (self.binary, ctl, resources, "--carried", resources,
                                   "--output", self.out)))
        runner = root / "run.py"
        runner.write_text("""
import os, sys
from pathlib import Path
_, flag, name, carried, folder, artifacts, dest, binary, ctl, resources = sys.argv
assert (flag, carried, artifacts) == ('--case', '--carried', '--artifacts')
assert folder == resources and Path(ctl).is_file()
assert os.environ['SUNRISE_NO_AUDIO'] == '1'
for key in ('HOME', 'TMPDIR', 'SUNRISE_HOME', 'XDG_CONFIG_HOME', 'XDG_DATA_HOME'):
    assert Path(os.environ[key]).parent == Path.cwd()
print(os.environ['TMPDIR'])
with (Path(dest).parent / 'calls').open('a') as f:
    print(name, file=f)
if name == 'n62' and not Path(dest).exists():
    print('failed once', file=sys.stderr)
    sys.exit(7)
""")
        self.enterContext(patch.object(batch, "RUNNER", runner))
        self.enterContext(redirect_stdout(StringIO()))
        self.enterContext(redirect_stderr(StringIO()))
        self.evidence = self.out / "evidence.json"

    def test_checkpoint_retry_and_matrix(self):
        args = self.args + ["--jobs", "2", "--cases", "n62", "chamber"]
        self.assertEqual(batch.main(args), 1)
        records = suite.load_evidence_file(self.evidence)
        self.assertEqual(set(records), {"n62", "chamber"})
        self.assertIn("exit 7", records["n62"].failure_reason)
        self.assertFalse(records["n62"].server_marker)
        self.assertTrue(records["chamber"].second_process_reopen_ok)
        log = (self.out / "n62.log").read_text()
        self.assertIn("failed once", log)
        self.assertNotIn((self.out / "chamber.log").read_text().strip(), log)
        (self.out / "artifacts").mkdir()
        self.assertEqual(batch.main(args + ["--resume"]), 0)
        self.assertCountEqual((self.out / "calls").read_text().splitlines(),
                              ["chamber", "n62", "n62"])
        record = suite.load_evidence_file(self.evidence)["n62"]
        self.assertEqual(suite.evaluate_production_game_tier("n62", True, record)["status"], "pass")

    def test_priority_and_stale_resume(self):
        args = self.args + ["--cases", "chamber", *reversed(batch.FIRST)]
        self.assertEqual(batch.main(args), 0)
        self.assertEqual((self.out / "calls").read_text().splitlines(),
                         [*batch.FIRST, "chamber"])
        original = self.evidence.read_text()
        with patch.object(batch, "VERSION", -1), self.assertRaises(SystemExit):
            batch.main(args + ["--resume"])
        self.binary.write_bytes(b"changed")
        with self.assertRaises(SystemExit):
            batch.main(args + ["--resume"])
        self.assertEqual(self.evidence.read_text(), original)
