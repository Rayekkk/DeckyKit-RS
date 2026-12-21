# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
"""build/build-backend.sh packs what cargo has just built, wherever cargo builds, with a stand-in for cargo."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

KIT = Path(__file__).resolve().parents[1]
PROGRAM = b"\x7fELF".ljust(18, b"\0") + (62).to_bytes(2, "little")  # as much of an x86_64 program as the script reads
CARGO = """#!/bin/bash
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
case "$1" in
    metadata) echo "{\\"target_directory\\":\\"$target\\"}" ;;
    build) mkdir -p "$target/x86_64-unknown-linux-musl/release"
           { cat "$ROOT/program"; echo new; } > "$target/x86_64-unknown-linux-musl/release/backend" ;;
esac
"""


@unittest.skipUnless(sys.platform == "linux" and shutil.which("node"), "needs Linux and Node.js")
class BuildBackendTest(unittest.TestCase):
    def test_the_new_program_is_packed_wherever_cargo_builds(self):
        for folder in (None, "elsewhere", "../relative"):  # a relative one starts at backend/, where cargo runs
            with self.subTest(folder), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                plugin, old = root / "plugin", root / "plugin/backend/target/x86_64-unknown-linux-musl/release/backend"
                old.parent.mkdir(parents=True)
                old.write_bytes(PROGRAM + b"old\n")
                shutil.copy(KIT / "shim/main.py", plugin / "main.py")
                (plugin / "plugin.json").write_text(
                    json.dumps({"decky_reloaded": {"backend": {"x86_64": "bin/backend-x86_64"}}}), encoding="utf-8")
                (root / "program").write_bytes(PROGRAM)
                (root / "cargo").write_text(CARGO, encoding="utf-8")
                (root / "cargo").chmod(0o755)
                env = {**os.environ, "PATH": f"{root}:{os.environ['PATH']}", "ROOT": tmp}
                env.pop("CARGO_TARGET_DIR", None)
                if folder:
                    env["CARGO_TARGET_DIR"] = folder if folder.startswith("..") else str(root / folder)
                run = subprocess.run(["bash", str(KIT / "build/build-backend.sh")], cwd=plugin, env=env,
                                     capture_output=True, text=True)
                self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
                self.assertEqual((plugin / "bin/backend-x86_64").read_bytes(), PROGRAM + b"new\n")


if __name__ == "__main__":
    unittest.main()
