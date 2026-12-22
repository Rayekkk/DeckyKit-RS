# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
"""diff.py: its comparison, and a whole run on its fixture (a backend in Python and its port to Rust).

The run needs the fixture's Rust backend at BINARY (dk-plugin's example: `cargo build --release -p dk-plugin --example
diff_fixture --target <machine>-unknown-linux-musl`) and user namespaces; without them it is skipped, unless
DK_REQUIRE_RUST_BACKEND is set (CI sets it).
"""

import json
import os
import platform
import subprocess
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
REQUIRED = os.environ.get("DK_REQUIRE_RUST_BACKEND")
sys.path.insert(0, str(HERE))
from diff import compare  # noqa: E402

FIXTURE = HERE / "diff-fixture"
BINARY = HERE.parents[1] / "target" / f"{platform.machine()}-unknown-linux-musl" / "release" / "examples" / "diff_fixture"


def side(**changes):
    base = {"answers": [{"ok": True, "res": 1}], "events": [["e", [1]]], "programs": [["tool", "a"]],
            "files": {"x": {"sha256": "0", "mode": "0o644"}}}
    return {**base, **changes}


class Compare(unittest.TestCase):
    CASE = {"steps": [{"call": "a"}], "ignore": [r"\d+ ms"]}

    def test_each_kind_of_difference_is_named(self):
        self.assertEqual(compare(self.CASE, side(), side()), [])
        for change, where in ((side(answers=[{"ok": False, "res": "no"}]), 'step 1: {"call": "a"}'),
                              (side(events=[]), "events"),
                              (side(programs=[["tool", "b"]]), "programs"),
                              (side(files={"x": {"sha256": "0", "mode": "0o600"}}), "file x"),
                              (side(files={}), "file x")):
            self.assertEqual([d["where"] for d in compare(self.CASE, side(), change)], [where])

    def test_ignored_parts_of_texts(self):
        a, b = side(answers=[{"ok": True, "res": "took 12 ms"}]), side(answers=[{"ok": True, "res": "took 9 ms"}])
        self.assertEqual(compare(self.CASE, a, b), [])

    def test_ignored_keys(self):
        a, b = side(answers=[{"ok": True, "res": {"at": 1.5, "v": 1}}]), side(answers=[{"ok": True, "res": {"at": 2, "v": 1}}])
        self.assertEqual(len(compare(self.CASE, a, b)), 1)
        self.assertEqual(compare({**self.CASE, "ignore_keys": ["at"]}, a, b), [])

    def test_ignored_parts_of_file_names(self):
        a, b = side(files={"x.12 ms": {"sha256": "0"}}), side(files={"x.9 ms": {"sha256": "0"}})
        self.assertEqual(compare(self.CASE, a, b), [])


def need_namespaces(test):
    if os.geteuid() == 0:
        test.skipTest("diff.py runs as a normal user")
    probe = subprocess.run(["unshare", "--user", "--map-root-user", "--mount", "true"], capture_output=True)
    if probe.returncode != 0:
        (test.fail if REQUIRED else test.skipTest)(f"no user namespaces: {probe.stderr.decode().strip()}")


@unittest.skipUnless(sys.platform == "linux", "Linux only")
class Sandbox(unittest.TestCase):
    RUN = """
import subprocess, sys, time
sys.path.insert(0, sys.argv[1])
import diff
from pathlib import Path
diff.prepare({"name": "x"}, Path("."))
(diff.SANDBOX / sys.argv[2]).touch()
gone = int(subprocess.run(["sh", "-c", "sleep 0.1 >&- & echo $!"], capture_output=True, text=True).stdout)
print("ready", flush=True)
sys.stdin.readline()
time.sleep(0.3)
files = sorted(p.name for p in diff.SANDBOX.iterdir() if p.is_file())
runs = {p.read_bytes().split(b"\\0")[-2].decode() for p in Path("/proc").glob("[0-9]*/cmdline") if b"diff.prepare" in p.read_bytes()}
print(files, sorted(runs), Path(f"/proc/{gone}").exists(), flush=True)
sys.exit(3)
"""

    def test_runs_side_by_side_have_their_own_files_and_processes(self):
        need_namespaces(self)
        runs = [subprocess.Popen([sys.executable, "-I", "-c", self.RUN, str(HERE), name], stdin=subprocess.PIPE,
                                 stdout=subprocess.PIPE, text=True) for name in ("a", "b")]
        for run in runs:
            self.assertEqual(run.stdout.readline(), "ready\n")
        self.assertEqual([(run.communicate("\n")[0], run.returncode) for run in runs],
                         [("['a'] ['a'] False\n", 3), ("['b'] ['b'] False\n", 3)])


@unittest.skipUnless(sys.platform == "linux", "Linux only")
class Run(unittest.TestCase):
    def setUp(self):
        need_namespaces(self)
        if not BINARY.exists():
            (self.fail if REQUIRED else self.skipTest)(f"not built: {BINARY}")

    def diff(self, case):
        out = FIXTURE / f".{case}.report.json"
        self.addCleanup(out.unlink, missing_ok=True)
        done = subprocess.run([sys.executable, "-I", str(HERE / "diff.py"), str(FIXTURE / f"{case}.json"),
                               "--python", str(FIXTURE / "python"), "--rust", str(BINARY), "--out", str(out)],
                              capture_output=True, text=True, timeout=300)
        return done.returncode, json.loads(out.read_text())

    def test_a_faithful_port_is_identical(self):
        code, report = self.diff("case")
        self.assertEqual((code, report["differences"]), (0, []), report["stderr"])

    def test_a_different_answer_is_found_and_only_it(self):
        code, report = self.diff("differs")
        self.assertEqual(code, 1)
        self.assertEqual([(d["where"], d["python"], d["rust"]) for d in report["differences"]],
                         [('step 2: {"call": "differs"}', {"ok": True, "res": 1}, {"ok": True, "res": 2})])


if __name__ == "__main__":
    unittest.main()
