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
case " $* " in *" --no-run "*) exit ;; esac
echo "$1 $CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER arenas=$MALLOC_ARENA_MAX" >> "$CALLS"
if [ "$1" = test ]; then
    run=$(wc -l < "$CALLS")
    [ "$run" != "$HANGS" ] || sleep 60
    [ "$run" != "$FAILS" ]
    exit
fi
mkdir -p "$TMPDIR/test/settings"
touch "$TMPDIR/test/settings/rgb.json"
chmod 500 "$TMPDIR/test/settings"
exit "$CODE"
"""


@unittest.skipUnless(sys.platform == "linux" and os.getuid() != 0, "root may delete in a locked folder")
class RunTests(unittest.TestCase):
    LIMIT = "prlimit --as=4294967296 arenas=2"

    def test_a_locked_folder_is_removed_and_does_not_change_the_result(self):
        # 2: some mutants survived, 3: some timed out, 4: the tests fail without a mutant
        for code, result in {0: 0, 2: 0, 3: 0, 4: 4}.items():
            with self.subTest(code):
                self.assertEqual(self.part(code), (result, [f"test {self.LIMIT}"] * 3 + [f"mutants {self.LIMIT}"]))

    def test_no_mutant_is_tested_when_the_tests_fail_once_without_one(self):
        self.assertEqual(self.part(0, fails=2), (4, [f"test {self.LIMIT}"] * 2))

    def test_a_run_that_hangs_is_ended_and_fails_the_part(self):
        self.assertEqual(self.part(0, hangs=2), (4, [f"test {self.LIMIT}"] * 2))

    def part(self, code, fails=0, hangs=0):
        """Exit code of a part, and what it ran."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for folder in ("bin", "code", "tmp"):
                (root / folder).mkdir()
            (root / "bin" / "cargo").write_text(CARGO, encoding="utf-8")
            (root / "bin" / "cargo").chmod(0o755)
            linked = root / "code" / "locked"  # the copies link to the checkout, which must stay as it is
            linked.mkdir(mode=0o500)
            env = {**os.environ, "PATH": f"{root / 'bin'}:{os.environ['PATH']}", "TMPDIR": str(root / "tmp"),
                   "CODE": str(code), "FAILS": str(fails), "HANGS": str(hangs), "TEST_LIMIT": "5",
                   "CALLS": str(root / "calls"), "FILES": "src/a.rs", "JOBS": "1"}
            run = subprocess.run(["bash", str(SCRIPT), "run", "0", "1", str(root / "out")], cwd=root / "code", env=env,
                                 capture_output=True, text=True, timeout=30)
            left = list((root / "tmp").iterdir())
            subprocess.run(["chmod", "-R", "u+rwX", str(root / "tmp")], check=True)
            self.assertEqual(left, [], run.stderr)
            self.assertEqual(linked.stat().st_mode & 0o777, 0o500)
            return run.returncode, (root / "calls").read_text().splitlines()


if __name__ == "__main__":
    unittest.main()
