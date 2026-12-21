# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
"""build/check-rust.sh on Linux as a user with sudo, with stand-ins for cargo, sudo and the test program."""
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "build" / "check-rust.sh"
CARGO = """#!/bin/bash
case "$*" in
    *--no-run*) [ "$CASE" = none ] || echo "{\\"executable\\":\\"$ROOT/t-0123456789abcdef\\"}" ;;
    clippy*) [[ "$*" == *--workspace*"-D warnings -D clippy::allow_attributes_without_reason" ]] ;;
    deny*) echo "advisories ok, bans ok, licenses ok, sources ok" ;;
    test*) echo "test result: ok. 5 passed" ;;
esac
"""
PROGRAM = """#!/bin/bash
[ "$CASE" = passes ] && { echo "test result: ok. 3 passed"; exit 0; }
[ "$CASE" = fails ] && { echo "test result: FAILED. 1 failed"; exit 101; }
kill -ABRT $$
"""


@unittest.skipUnless(sys.platform == "linux" and os.getuid() != 0, "the branch for a Linux user with sudo")
class RootTests(unittest.TestCase):
    def test_only_a_result_counts_as_passed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "work").mkdir()
            (root / "work" / "Cargo.toml").touch()
            for name, text in {"cargo": CARGO, "cargo-deny": "#!/bin/bash\n", "t-0123456789abcdef": PROGRAM,
                               "sudo": '#!/bin/bash\nshift\nexec "$@"\n'}.items():
                (root / name).write_text(text, encoding="utf-8")
                (root / name).chmod(0o755)
            for case, last in {"passes": "ALL OK", "fails": "FAIL: owners", "crashes": "FAIL: owners",
                               "none": "FAIL: owners (root): no test binaries built"}.items():
                with self.subTest(case):
                    env = {**os.environ, "PATH": f"{root}:{os.environ['PATH']}", "ROOT": tmp, "CASE": case}
                    run = subprocess.run(["bash", str(SCRIPT), str(root / "work")], env=env, capture_output=True, text=True)
                    self.assertEqual((run.returncode, run.stdout.splitlines()[-1][:len(last)]),
                                     (0 if case == "passes" else 1, last), run.stdout + run.stderr)


if __name__ == "__main__":
    unittest.main()
