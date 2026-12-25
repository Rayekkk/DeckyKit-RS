# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
#
# The shim's contract with Decky Loader itself: shim/main.py and dk-plugin's example backend run under Decky's own
# PluginWrapper, as on SteamOS, from Decky's source at its newest stable version, the only one the plugins support.
# Everything runs twice: with the relay main.py becomes under a Decky it knows, and with main.py's own Python, which
# does the work under any other.
#
#   DECKY_LOADER_SRC=<decky-loader checkout>/backend python3.14 -W error -m unittest tests.test_shim_contract
#
# DK_CONTRACT_BACKEND names a backend built elsewhere (`cargo build -p dk-plugin --example contract`), for WSL.
# Linux only; skipped without DECKY_LOADER_SRC. CI sets it up with .github/actions/decky-loader.
import asyncio
import getpass
import json
import os
import platform
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

KIT = Path(__file__).resolve().parents[1]
SRC = os.environ.get("DECKY_LOADER_SRC")
NAME = "DkContract"
CALL = 15  # seconds a call may take before the test fails
KNOWN = re.compile(r'^    "[0-9a-f]{16}",.*\n', re.M)  # main.py's fingerprints of Decky


def build_backend():
    if os.environ.get("DK_CONTRACT_BACKEND"):  # built elsewhere (Windows for WSL)
        return Path(os.environ["DK_CONTRACT_BACKEND"])
    subprocess.run(
        ["cargo", "build", "--locked", "-q", "-p", "dk-plugin", "--example", "contract"], cwd=KIT, check=True
    )
    target = os.environ.get("CARGO_TARGET_DIR", KIT / "target")
    return Path(target) / "debug" / "examples" / "contract"


@unittest.skipUnless(SRC and sys.platform == "linux", "needs Linux and DECKY_LOADER_SRC (Decky Loader's backend)")
class ShimContract(unittest.TestCase):
    relay = True

    @classmethod
    def setUpClass(cls):
        cls.backend = build_backend()
        if not hasattr(ShimContract, "root"):  # one for both classes: Decky's forkserver keeps the first environment
            ShimContract.root = Path(tempfile.mkdtemp(prefix="dk-shim-"))
            unittest.addModuleCleanup(shutil.rmtree, ShimContract.root, True)
        os.environ.update(
            UNPRIVILEGED_PATH=str(cls.root / "homebrew"),
            PLUGIN_PATH=str(cls.root / "homebrew" / "plugins"),
            UNPRIVILEGED_USER=getpass.getuser(),
            CHOWN_PLUGIN_PATH="0",
        )
        sys.path.insert(0, SRC)
        from decky_loader.plugin.plugin import PluginWrapper

        cls.Wrapper = PluginWrapper

    def plugin(self, backends=None, program=None):
        folder = self.root / "homebrew" / "plugins" / NAME
        shutil.rmtree(folder, True)
        shutil.rmtree(self.root / "homebrew" / "data" / NAME, True)
        (folder / "bin").mkdir(parents=True)
        if backends is None:
            backends = {platform.machine(): "bin/backend"}
        manifest = {"name": NAME, "author": "DeckyKit", "flags": [], "api_version": 1,
                    "decky_reloaded": {"backend": backends}}
        (folder / "plugin.json").write_text(json.dumps(manifest), encoding="utf-8")
        (folder / "package.json").write_text('{"version": "1.2.3"}', encoding="utf-8")
        main = (KIT / "shim" / "main.py").read_text(encoding="utf-8")
        self.assertRegex(main, KNOWN)
        (folder / "main.py").write_text(main if self.relay else KNOWN.sub("", main), encoding="utf-8")
        shutil.copyfile(self.backend, folder / "bin" / "backend")  # no exec bit: a loader that kept no modes
        if program:  # the example backend runs it in its own place
            shutil.copyfile(program, folder / "bin" / "instead")
            (folder / "bin" / "instead").chmod(0o755)
        return self.installed()

    def installed(self):
        folder = self.root / "homebrew" / "plugins" / NAME
        self.events = []

        async def emitted(event, args):
            self.events.append((event, args))

        wrapper = self.Wrapper(str(folder / "main.py"), NAME, str(folder.parent), emitted)
        # a failed test did not stop it, and Python would wait for it at its own end
        self.addCleanup(lambda: wrapper.proc and wrapper.proc.is_alive() and wrapper.proc.kill())
        return wrapper

    def steps(self):
        path = self.root / "homebrew" / "data" / NAME / "steps.txt"
        return path.read_text(encoding="utf-8").splitlines() if path.exists() else []

    async def until(self, check, timeout=CALL):
        end = time.monotonic() + timeout
        while not check():
            self.assertLess(time.monotonic(), end, f"timed out; steps: {self.steps()}")
            await asyncio.sleep(0.05)

    def log(self):
        logs = (self.root / "homebrew" / "logs" / NAME).glob("*.log")
        return "".join(p.read_text(encoding="utf-8") for p in logs)

    def test_the_process_decky_knows(self):
        async def run():
            wrapper = self.plugin().start()
            await asyncio.wait_for(wrapper.execute_method("echo"), CALL)
            command = Path(f"/proc/{wrapper.proc.pid}/cmdline").read_bytes()
            new = "this Decky is new to the plugin"
            self.assertEqual(
                command.endswith(b"/bin/backend\0relay\0"), self.relay,
                "Decky's plugin code changed. Read what changed, run the class with the fingerprint in the plugin's log "
                "added to KNOWN_DECKY of shim/main.py, and keep it there when all of it passes.\n" + self.log())
            self.assertEqual(new in self.log(), not self.relay)
            await wrapper.stop()

        asyncio.run(run())

    def test_after_a_relay_that_failed_python_does_the_work_until_an_update(self):
        if not self.relay:
            self.skipTest("no relay here")

        async def start_and_stop(works=True):
            wrapper = self.installed().start()
            if works:
                self.assertEqual(await asyncio.wait_for(wrapper.execute_method("echo", 7), CALL), [7])
            else:
                await self.until(lambda: not wrapper.proc.is_alive())
            relays = works and Path(f"/proc/{wrapper.proc.pid}/cmdline").read_bytes().endswith(b"\0relay\0")
            await wrapper.stop()
            return relays

        async def run():
            self.plugin()
            backend = self.root / "homebrew" / "plugins" / NAME / "bin" / "backend"
            real = backend.with_name("real")
            backend.rename(real).chmod(0o755)
            backend.write_text(f'#!/bin/sh\n[ "$1" = relay ] && exit 1\nexec "{real}" "$@"\n', encoding="utf-8")
            await start_and_stop(works=False)
            for _ in range(2):
                self.assertFalse(await start_and_stop())
            self.assertIn("the relay did not work last time", self.log())
            shutil.copyfile(real, backend)  # an update
            for _ in range(2):
                self.assertTrue(await start_and_stop())

        asyncio.run(run())

    def test_a_killed_backend_fails_its_calls_and_not_decky(self):
        async def run():
            wrapper = self.plugin().start()
            await asyncio.wait_for(wrapper.execute_method("echo"), CALL)
            call = asyncio.create_task(wrapper.execute_method("copy"))
            await self.until(lambda: "copy starts" in self.steps())
            pid = wrapper.proc.pid
            [backend] = Path(f"/proc/{pid}/task/{pid}/children").read_text(encoding="ascii").split()
            os.kill(int(backend), signal.SIGKILL)
            with self.assertRaisesRegex(Exception, "backend stopped"):
                await asyncio.wait_for(call, 2)
            with self.assertRaisesRegex(Exception, "backend stopped. Restart Decky"):
                await asyncio.wait_for(wrapper.execute_method("echo"), 2)
            await wrapper.stop()

        asyncio.run(run())

    def test_calls_events_restart_and_uninstall(self):
        async def run():
            wrapper = self.plugin().start()
            call = lambda method, *args: asyncio.wait_for(wrapper.execute_method(method, *args), CALL)
            self.assertEqual(await call("echo", 1, "zażółć", {"a": [None]}), [1, "zażółć", {"a": [None]}])
            large = "ż" * 1_000_000  # one line of the socket each way: a panel with thousands of games
            self.assertEqual(await call("echo", large), [large])
            with self.assertRaisesRegex(Exception, "it failed"):
                await call("fail")
            with self.assertRaisesRegex(Exception, "has no attribute 'missing'"):
                await call("missing")
            await call("emit", "x", 2)
            await self.until(lambda: self.events)
            self.assertEqual(self.events, [("contract_event", ["x", 2])])
            import pwd  # Linux only

            home, version = pwd.getpwnam(getpass.getuser()).pw_dir, "1.2.3"
            self.assertEqual(self.steps()[0], f"start home={home} version={version}")

            with self.assertRaisesRegex(Exception, "backend stopped"):
                await call("restart")  # exit code 75: the shim starts the backend again
            self.assertEqual(await call("echo", "again"), ["again"])
            self.assertEqual([s.split()[0] for s in self.steps()], ["start", "migration", "main", "restart", "start", "migration", "main"])

            started = time.monotonic()
            await wrapper.stop(uninstall=True)
            self.assertLess(time.monotonic() - started, 5, "Decky had to kill the plugin")
            await self.until(lambda: "uninstall" in self.steps())
            self.assertEqual(self.steps()[-2:], ["unload", "uninstall"])

        asyncio.run(run())

    def test_a_stop_runs_the_unload_step_only(self):
        async def run():
            wrapper = self.plugin().start()
            await asyncio.wait_for(wrapper.execute_method("echo"), CALL)
            started = time.monotonic()
            await wrapper.stop()
            self.assertLess(time.monotonic() - started, 3, "an event nobody reads any more held the stop up")
            await self.until(lambda: "unload" in self.steps())
            await asyncio.sleep(0.5)
            self.assertNotIn("uninstall", self.steps())

        asyncio.run(run())

    def test_no_backend_for_this_processor_fails_the_calls(self):
        async def run():
            wrapper = self.plugin({"no-such-cpu": "bin/backend"}).start()
            with self.assertRaisesRegex(Exception, "no backend for this processor"):
                await asyncio.wait_for(wrapper.execute_method("echo"), CALL)
            self.assertEqual(self.steps(), [])
            await wrapper.stop()

        asyncio.run(run())

    def test_calls_to_a_backend_that_ended_say_so_at_once(self):
        program = self.root / "ends.sh"
        program.write_text("#!/bin/sh\nexit 1\n", encoding="utf-8")

        async def run():
            wrapper = self.plugin(program=program).start()
            for limit in (CALL, 2):  # the first may come before the end
                with self.assertRaisesRegex(Exception, "backend stopped. Restart Decky"):
                    await asyncio.wait_for(wrapper.execute_method("echo"), limit)
            await wrapper.stop()

        asyncio.run(run())

    def test_a_stop_before_the_shim_connected_leaves_no_backend(self):
        async def run():
            wrapper = self.plugin().start()
            end = time.monotonic() + CALL
            while not self.steps():  # the program runs; the shim connects up to 50 ms later
                self.assertLess(time.monotonic(), end)
                await asyncio.sleep(0.001)
            await wrapper.stop()
            wrapper = self.installed().start()
            self.assertEqual(await asyncio.wait_for(wrapper.execute_method("echo", 1), CALL), [1])
            await wrapper.stop()

        asyncio.run(run())

    def test_a_backend_killed_with_a_call_unread_answers_it(self):
        program = self.root / "dies.py"
        program.write_text(f"#!{sys.executable}\n" + """import os, socket
server = socket.socket(socket.AF_UNIX)
server.bind(os.environ["DRL_PLUGIN_SOCKET"])
server.listen()
connection, _ = server.accept()
connection.recv(1, socket.MSG_PEEK)  # the call is here and stays unread
os._exit(1)
""", encoding="utf-8")

        async def run():
            wrapper = self.plugin(program=program).start()
            for _ in range(2):  # the call the program never read, and the next one
                with self.assertRaisesRegex(Exception, "backend stopped"):
                    await asyncio.wait_for(wrapper.execute_method("echo"), CALL)
            await wrapper.stop()

        asyncio.run(run())

    def test_a_stop_at_any_moment_of_the_start_is_not_lost(self):
        async def stopped(after):
            wrapper = self.installed().start()
            await asyncio.sleep(after)
            started = time.monotonic()
            await wrapper.stop()
            return time.monotonic() - started

        async def run():
            self.plugin()
            for tenth in range(4):
                took = await asyncio.gather(*(stopped((tenth * 10 + n) / 100) for n in range(10)))
                self.assertLess(max(took), 4, "Decky had to kill the plugin")

        asyncio.run(run())

    def test_an_unload_step_that_takes_too_long_is_named_in_the_log(self):
        program = self.root / "hangs.py"
        program.write_text(f"#!{sys.executable}\n" + """import json, os, socket, time
server = socket.socket(socket.AF_UNIX)
server.bind(os.environ["DRL_PLUGIN_SOCKET"])
server.listen()
connection, _ = server.accept()
call = json.loads(connection.makefile().readline())
connection.sendall(json.dumps({"type": 1, "id": call["id"], "success": True, "res": 1}).encode() + b"\\n")
time.sleep(8)  # the unload step gets no answer
""", encoding="utf-8")

        async def run():
            wrapper = self.plugin(program=program).start()
            await asyncio.wait_for(wrapper.execute_method("echo"), CALL)
            await wrapper.stop()

        asyncio.run(run())
        self.assertRegex(self.log(), "the backend's unload step: (no answer in 4s|TimeoutError)")

    def test_the_next_backend_waits_for_a_copy_of_the_earlier_one(self):
        async def run(uninstall):
            wrapper = self.plugin().start()
            copy = asyncio.create_task(wrapper.execute_method("copy"))
            await self.until(lambda: "copy starts" in self.steps())
            await wrapper.stop(uninstall=uninstall)  # an update uninstalls too, which removes the lock's file
            copy.cancel()
            wrapper = self.installed().start()
            self.assertEqual(await asyncio.wait_for(wrapper.execute_method("echo", 1), CALL), [1])
            steps = self.steps()
            self.assertEqual(steps.count("main"), 2)
            self.assertLess(steps.index("copy ends"), len(steps) - 1 - steps[::-1].index("main"), steps)
            await wrapper.stop()

        for uninstall in (False, True):
            with self.subTest(uninstall=uninstall):
                asyncio.run(run(uninstall))

    def test_a_killed_decky_takes_the_plugin_with_it(self):
        self.plugin()
        # another process is the Decky that dies: it only starts the plugin and calls it once
        decky = subprocess.Popen([sys.executable, __file__, "--decky", str(self.root)], stdout=subprocess.PIPE, text=True)
        self.addCleanup(decky.stdout.close)
        self.addCleanup(decky.wait)
        self.addCleanup(decky.kill)
        self.assertEqual(decky.stdout.readline(), "[1]\n")
        decky.kill()

        async def run():
            wrapper = self.installed().start()
            self.assertEqual(await asyncio.wait_for(wrapper.execute_method("echo", 2), CALL), [2])
            self.assertIn("unload", self.steps(), "the earlier backend ended as at a stop")
            await wrapper.stop()

        asyncio.run(run())


class ShimContractInPython(ShimContract):
    relay = False


async def decky_that_dies(root):
    sys.path.insert(0, SRC)
    from decky_loader.plugin.plugin import PluginWrapper

    async def emitted(event, args):
        pass

    plugins = Path(root) / "homebrew" / "plugins"
    wrapper = PluginWrapper(str(plugins / NAME / "main.py"), NAME, str(plugins), emitted).start()
    print(await wrapper.execute_method("echo", 1), flush=True)
    await asyncio.sleep(60)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--decky"]:
        asyncio.run(decky_that_dies(sys.argv[2]))
    else:
        unittest.main()
