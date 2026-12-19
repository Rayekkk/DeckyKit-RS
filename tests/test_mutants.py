# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
"""tools/mutants.sh run on Linux, with a stand-in for cargo that leaves what a killed test leaves: a folder it locked."""
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "tools" / "mutants.sh"
CARGO = """#!/bin/bash
mkdir -p "$TMPDIR/test/settings"
touch "$TMPDIR/test/settings/rgb.json"
chmod 500 "$TMPDIR/test/settings"
exit "$CODE"
"""


@unittest.skipUnless(sys.platform == "linux" and os.getuid() != 0, "root may delete in a locked folder")
class CleanupTests(unittest.TestCase):
    def test_a_locked_folder_is_removed_and_does_not_change_the_result(self):
        # 2: some mutants survived, 3: some timed out, 4: the tests fail without a mutant
        for code, result in {0: 0, 2: 0, 3: 0, 4: 4}.items():
            with self.subTest(code), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                for folder in ("bin", "code", "tmp"):
                    (root / folder).mkdir()
                (root / "bin" / "cargo").write_text(CARGO, encoding="utf-8")
                (root / "bin" / "cargo").chmod(0o755)
                linked = root / "code" / "locked"  # the copies link to the checkout, which must stay as it is
                linked.mkdir(mode=0o500)
                env = {**os.environ, "PATH": f"{root / 'bin'}:{os.environ['PATH']}", "TMPDIR": str(root / "tmp"),
                       "CODE": str(code), "FILES": "src/a.rs", "JOBS": "1"}
                run = subprocess.run(["bash", str(SCRIPT), "run", "0", "1", str(root / "out")], cwd=root / "code", env=env,
                                     capture_output=True, text=True)
                left = list((root / "tmp").iterdir())
                subprocess.run(["chmod", "-R", "u+rwX", str(root / "tmp")], check=True)
                self.assertEqual((run.returncode, left), (result, []), run.stderr)
                self.assertEqual(linked.stat().st_mode & 0o777, 0o500)


if __name__ == "__main__":
    unittest.main()
