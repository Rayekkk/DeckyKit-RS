#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
"""Do released plugins still load, answer and stop under this version of Decky Loader?

  DECKY_LOADER_SRC=<decky-loader checkout>/backend python3.14 tools/under-decky.py <plugin ZIP>...

Each ZIP is unpacked and started by Decky's own PluginWrapper. A call to a method that does not exist must come back as
"has no attribute": the process runs, main.py loaded and calls pass both ways, without asking any plugin to do something.
Then the plugin must stop before Decky kills it. An exception at the start or in _main fails too.
Not checked: the panel, which needs Steam. A plugin may write to the home folder: run it on a throwaway machine.
"""
import asyncio
import getpass
import json
import os
import re
import subprocess
import sys
import tempfile
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

CALL = 30  # s for an answer, the plugin's start included
SETTLE = 10  # s for _main to fail in
LIMIT = 120  # s for one plugin
BAD = re.compile(r"Failed to (?:start|unload)|Loop exited|never retrieved|still alive 5 seconds|Error during shutdown")


async def visit(main):
    sys.path.insert(0, os.environ["DECKY_LOADER_SRC"])
    from decky_loader.plugin.plugin import PluginWrapper

    async def emitted(event, args):
        pass

    async def answers():
        try:
            await asyncio.wait_for(wrapper.execute_method("dk_no_such_method"), CALL)
        except Exception as error:
            if "has no attribute" not in str(error):
                raise RuntimeError(f"a call got no proper answer: {error!r}") from error

    wrapper = PluginWrapper(str(main), main.parent.name, str(main.parent.parent), emitted).start()
    try:
        await answers()
        await asyncio.sleep(SETTLE)
        await answers()
    finally:
        await wrapper.stop()


def check(package):
    """(the plugin's name and version, what went wrong or None, its output)"""
    with tempfile.TemporaryDirectory(prefix="dk-under-decky-", ignore_cleanup_errors=True) as root:
        plugins = Path(root, "homebrew", "plugins")
        with zipfile.ZipFile(package) as archive:
            archive.extractall(plugins)
        [folder] = plugins.iterdir()
        name = f"{folder.name} {json.loads((folder / 'package.json').read_text(encoding='utf-8'))['version']}"
        env = os.environ | {"UNPRIVILEGED_PATH": str(plugins.parent), "PLUGIN_PATH": str(plugins),
                            "UNPRIVILEGED_USER": getpass.getuser(), "CHOWN_PLUGIN_PATH": "0"}
        log = Path(root, "log")
        with log.open("wb") as output:  # a file: a process the plugin left behind would hold a pipe open
            try:
                code = subprocess.run([sys.executable, __file__, "--visit", str(folder / "main.py")], env=env,
                                      stdout=output, stderr=output, timeout=LIMIT).returncode
            except subprocess.TimeoutExpired:
                code = f"none in {LIMIT} s"
        text = log.read_text(encoding="utf-8", errors="replace")
    found = BAD.search(text)
    return name, found[0] if found else None if code == 0 else f"exit code {code}", text


def main(packages):
    broken = 0
    with ThreadPoolExecutor() as pool:  # together, as on a console
        results = list(pool.map(check, packages))
    for name, problem, text in results:
        print(f"{'FAIL' if problem else 'OK  '} {name}{f': {problem}' if problem else ''}", flush=True)
        if problem:
            broken += 1
            print(text, flush=True)
            if os.environ.get("GITHUB_ACTIONS"):
                print(f"::error::{name} under the newest Decky Loader: {problem}", flush=True)
    return 1 if broken or not packages else 0


if __name__ == "__main__":
    if sys.argv[1:2] == ["--visit"]:
        asyncio.run(visit(Path(sys.argv[2])))
    else:
        sys.exit(main(sys.argv[1:]))
