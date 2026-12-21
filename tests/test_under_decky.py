# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
#
# tools/under-decky.py tells a working plugin from a broken one. Needs Decky's backend, as test_shim_contract.py does.
import importlib.util
import json
import os
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

TOOL = Path(__file__).resolve().parents[1] / "tools" / "under-decky.py"


@unittest.skipUnless(os.environ.get("DECKY_LOADER_SRC") and sys.platform == "linux", "needs Linux and DECKY_LOADER_SRC")
class UnderDecky(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        spec = importlib.util.spec_from_file_location("under_decky", TOOL)
        cls.tool = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cls.tool)

    def problem(self, source):
        with tempfile.TemporaryDirectory() as folder:
            package = Path(folder, "x.zip")
            with zipfile.ZipFile(package, "w") as archive:
                archive.writestr("Fixture/plugin.json", json.dumps(
                    {"name": "Fixture", "author": "DeckyKit", "flags": [], "api_version": 1}))
                archive.writestr("Fixture/package.json", '{"version": "1.2.3"}')
                archive.writestr("Fixture/main.py", source)
            name, problem, text = self.tool.check(package)
        self.assertEqual(name, "Fixture 1.2.3")
        return problem

    def test_a_working_plugin(self):
        source = "import decky\nclass Plugin:\n    async def _main(self): pass\n"
        problem = self.problem(source)
        if problem == "still alive 5 seconds":  # Decky's own limit, which a busy CI machine may miss: once more
            problem = self.problem(source)
        self.assertIsNone(problem)

    def test_a_module_decky_no_longer_has(self):
        self.assertEqual(self.problem("import decky_gone\nclass Plugin: pass\n"), "Failed to start")

    def test_a_main_that_fails(self):
        self.assertEqual(self.problem("import decky\nclass Plugin:\n    async def _main(self): decky.gone()\n"),
                         "never retrieved")

    def test_a_plugin_decky_has_to_kill(self):
        source = "import asyncio\nclass Plugin:\n    async def _unload(self): await asyncio.sleep(60)\n"
        self.assertEqual(self.problem(source), "still alive 5 seconds")
