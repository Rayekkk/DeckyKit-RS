# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
"""legacy-updaters.py: a tag whose updater would refuse the ZIP, or whose updater it does not know, is a FAIL."""
import json
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

TOOL = Path(__file__).with_name("legacy-updaters.py")
UPDATER = """
MAX_DOWNLOAD = {limit}
class Updates:
    @staticmethod
    def _validate_archive(stream, version):
        if version != "2.0.0":
            raise ValueError("wrong version")
"""


class LegacyUpdaters(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name) / "repo"
        self.repo.mkdir()
        self.git("init", "-q")
        self.zip = Path(tmp.name) / "Probe-2.0.0.zip"
        with zipfile.ZipFile(self.zip, "w") as archive:
            archive.writestr("Probe/plugin.json", json.dumps({"name": "Probe", "version": "2.0.0"}))

    def git(self, *args):
        subprocess.run(["git", "-C", str(self.repo), "-c", "user.name=t", "-c", "user.email=t@t", *args], check=True,
                       capture_output=True)

    def tag(self, name, files):
        self.git("rm", "-rq", "--ignore-unmatch", ".")
        for path, text in files.items():
            file = self.repo / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(text, encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", name)
        self.git("tag", name)

    def check(self):
        done = subprocess.run([sys.executable, str(TOOL), str(self.repo), str(self.zip)], capture_output=True, text=True)
        return done.returncode, done.stdout

    def test_an_updater_that_accepts_it_and_a_rust_version(self):
        self.tag("1.0.0", {"updates.py": UPDATER.format(limit=1 << 20)})
        rust = {"main.py": "class Plugin: pass\n", "backend/Cargo.toml": "[package]\n"}
        self.tag("2.0.0-pre.1", {**rust, "dk_update.py": '# kept only for the updater of 1.x\n'})
        self.tag("2.0.0", rust)
        code, out = self.check()
        self.assertEqual(code, 0, out)
        self.assertIn("2.0.0-pre.1  OK   not run: the updater is DeckyKit-RS's", out)
        self.assertIn("2.0.0  OK   not run: the updater is DeckyKit-RS's", out)

    def test_a_refusal_and_an_unknown_updater_fail(self):
        self.tag("1.0.0", {"updates.py": UPDATER.format(limit=10)})
        self.tag("1.1.0", {"main.py": "class Plugin: pass\n"})
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertIn("the limit is 10", out)
        self.assertIn("FAIL: 1.0.0, 1.1.0 would refuse Probe-2.0.0.zip", out)


if __name__ == "__main__":
    unittest.main()
