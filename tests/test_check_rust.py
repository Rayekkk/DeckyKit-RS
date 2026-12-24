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
    test*)
        echo "warning: function panicked is never used"
        echo "error: a log line that another test's output broke in two"
        [ "$CASE" = panics ] && echo "thread 'main' (7) panicked at src/main.rs:1:1:"
        echo "test result: ok. 5 passed"
        echo "$CARGO_INCREMENTAL $CARGO_PROFILE_DEV_DEBUG" > "$ROOT/built-as"
        echo "$CARGO_TARGET_DIR" > "$ROOT/built-in"
        [ "$CASE" != partly ] || exit 101 ;;
esac
"""
PROGRAM = """#!/bin/bash
[[ "$CASE" = pa* ]] && { echo "test result: ok. 3 passed"; exit 0; }
[ "$CASE" = fails ] && { echo "test result: FAILED. 1 failed"; exit 101; }
kill -ABRT $$
"""


@unittest.skipUnless(sys.platform == "linux" and os.getuid() != 0, "the branch for a Linux user with sudo")
class RootTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "work").mkdir()
        (self.root / "work" / "Cargo.toml").touch()
        self.programs({"cargo": CARGO, "cargo-deny": "#!/bin/bash\n", "t-0123456789abcdef": PROGRAM,
                       "sudo": '#!/bin/bash\nshift\nexec "$@"\n'})

    def programs(self, programs):
        for name, text in programs.items():
            (self.root / name).write_text(text, encoding="utf-8")
            (self.root / name).chmod(0o755)

    def check(self, case, **more):
        env = {**os.environ, "PATH": f"{self.root}:{os.environ['PATH']}", "ROOT": str(self.root), "CASE": case}
        for name in ("CARGO_TARGET_DIR", "CARGO_INCREMENTAL", "CARGO_PROFILE_DEV_DEBUG"):
            env.pop(name, None)
        return subprocess.run(["bash", str(SCRIPT), str(self.root / "work")], env={**env, **more}, capture_output=True,
                              text=True)

    def test_only_a_result_counts_as_passed(self):
        # every case has a compiler warning that says "panicked" and a line that only looks like an error of cargo;
        # in "partly" one test program passes and the next one crashes
        for case, last in {"passes": "ALL OK", "panics": "FAIL: tests (Linux)", "partly": "FAIL: tests (Linux)", "fails": "FAIL: owners",
                           "crashes": "FAIL: owners", "none": "FAIL: owners (root): no test binaries built"}.items():
            with self.subTest(case):
                run = self.check(case)
                self.assertEqual((run.returncode, run.stdout.splitlines()[-1][:len(last)]),
                                 (0 if case == "passes" else 1, last), run.stdout + run.stderr)

    def test_windows_builds_outside_the_repository(self):
        self.programs({"uname": "#!/bin/bash\necho MINGW64_NT\n", "cygpath": '#!/bin/bash\necho "$2"\n',
                       "wsl.exe": "#!/bin/bash\n"})
        built_in = self.root / "built-in"
        self.check("passes", HOME="/my home")
        self.assertRegex(built_in.read_text(encoding="utf-8"), r"^/my home/\.cache/DeckyKit-RS/target/\d+\n$")
        self.check("passes", HOME="/my home", CARGO_TARGET_DIR="/mine")
        self.assertEqual(built_in.read_text(encoding="utf-8"), "/mine\n")

    def test_builds_small_unless_told_otherwise(self):
        for given, built in (({}, "0 line-tables-only\n"),
                             ({"CARGO_INCREMENTAL": "1", "CARGO_PROFILE_DEV_DEBUG": "full"}, "1 full\n")):
            with self.subTest(built):
                self.check("passes", **given)
                self.assertEqual((self.root / "built-as").read_text(encoding="utf-8"), built)


if __name__ == "__main__":
    unittest.main()
