# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
"""Guarantee tests of the build scripts and the shared panel code of the npm package (build/rollup.config.js,
check-build.mjs, package.mjs, frontend/ as compiled, testing/frontend_harness.cjs), run on the fixture plugin in
tests/fixture with the package installed in its node_modules the way npm installs it from git.

Needs `npm ci --ignore-scripts` and `npm run build:frontend` in DeckyKit-RS first; the fixture is copied under
.tmp/ so Node finds DeckyKit-RS's node_modules.
"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
import warnings
import zipfile
from pathlib import Path

KIT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MODULES = os.path.join(KIT, "node_modules")
PACKAGE = "node_modules/@rayek/deckykit"
CHECK_BUILD = f"{PACKAGE}/build/check-build.mjs"
PACKAGE_MJS = f"{PACKAGE}/build/package.mjs"
# what npm installs from git: package.json "files"
INSTALLED = ["package.json", "LICENSE", "ADDITIONAL-TERMS.md", "NOTICE", "build", "frontend/dist", "frontend/steam.d.ts", "shim", "stubs", "testing"]
NODE = shutil.which("node")
COPIES = {"testing/frontend_harness.cjs": "tests/frontend_harness.cjs"}


def setUpModule():
    if not NODE or not os.path.isdir(os.path.join(MODULES, "typescript")):
        raise unittest.SkipTest("run `npm ci` in DeckyKit-RS first") if os.environ.get("DK_ALLOW_SKIP") \
            else RuntimeError("DeckyKit-RS/node_modules is missing: run `npm ci --ignore-scripts` in DeckyKit-RS")


def remove_tree(path):
    """rmtree that also removes read-only files: git objects are read-only and Windows refuses to delete them."""
    def retry(func, target, _):
        try:
            os.chmod(target, 0o700)
            func(target)
        except OSError:
            pass
    shutil.rmtree(path, onexc=retry)


def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def can_symlink(folder):
    try:
        os.symlink(os.path.join(folder, "x"), os.path.join(folder, ".probe"))
        os.remove(os.path.join(folder, ".probe"))
        return True
    except (OSError, NotImplementedError):
        return False


# CI on a tag push sets these, and package.mjs then checks the fixture's version against the tag: it is no release.
for _name in ("GITHUB_REF_TYPE", "GITHUB_REF_NAME"):
    os.environ.pop(_name, None)


class Fixture:
    """A fresh copy of the fixture plugin with the shared files in place."""

    def __init__(self):
        os.makedirs(os.path.join(KIT, ".tmp"), exist_ok=True)
        self.root = tempfile.mkdtemp(prefix="plugin-", dir=os.path.join(KIT, ".tmp"))
        shutil.copytree(os.path.join(KIT, "tests", "fixture"), self.root, dirs_exist_ok=True)
        for source, target in COPIES.items():
            os.makedirs(os.path.dirname(os.path.join(self.root, target)), exist_ok=True)
            shutil.copyfile(os.path.join(KIT, source), os.path.join(self.root, target))
        for item in INSTALLED:
            source, target = os.path.join(KIT, item), self.path(PACKAGE, item)
            if os.path.isdir(source):
                shutil.copytree(source, target)
            else:
                os.makedirs(os.path.dirname(target), exist_ok=True)
                shutil.copyfile(source, target)
        api = os.path.join(self.root, "node_modules", "@decky", "api")
        shutil.copytree(os.path.join(MODULES, "@decky", "api"), api)
        api_version = load(os.path.join(api, "package.json"))["version"]
        self.write("package-lock.json", json.dumps({
            "name": "dk-fixture", "version": "1.2.3", "lockfileVersion": 3,
            "packages": {"": {"name": "dk-fixture", "version": "1.2.3", "license": "GPL-3.0-or-later"},
                         "node_modules/@decky/api": {"version": api_version}}}))

    def path(self, *parts):
        return os.path.join(self.root, *parts)

    def write(self, name, text):
        os.makedirs(os.path.dirname(self.path(name)) or self.root, exist_ok=True)
        with open(self.path(name), "w", encoding="utf-8", newline="\n") as f:
            f.write(text)

    def node(self, *args, check=True, env=None):
        result = subprocess.run([NODE, *args], cwd=self.root, capture_output=True, encoding="utf-8", timeout=180, env=env)
        if check and result.returncode:
            raise AssertionError(f"node {' '.join(args)} failed:\n{result.stdout}\n{result.stderr}")
        return result

    def build(self):
        self.node(os.path.join(MODULES, "rollup", "dist", "bin", "rollup"), "-c")
        return self.node(CHECK_BUILD)

    def package(self, *args, check=True, env=None):
        return self.node(PACKAGE_MJS, *args, check=check, env=env)

    def zip(self):
        return self.path("artifacts", "DkFixture-1.2.3.zip")


def code_only(text):
    """TypeScript without its comments."""
    return re.sub(r"//[^\n]*", "", re.sub(r"/\*.*?\*/", "", text, flags=re.S))


class BuildTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.f = Fixture()
        cls.addClassCleanup(remove_tree, cls.f.root)
        cls.f.write("src/env.ts", 'export const mode: string = process.env.NODE_ENV ?? "";\n'
                    'export const version = __PLUGIN_VERSION__;\n')
        # __PLUGIN_VERSION__ comes from the shared steam.d.ts; a plugin's own module-level declare still compiles
        cls.f.write("src/legacy.ts", "declare const __PLUGIN_VERSION__: string;\nexport const legacy = __PLUGIN_VERSION__;\n")
        cls.f.write("src/globals.d.ts", "declare const process: { env: { NODE_ENV?: string } };\n"
                    'declare module "react-dom" { export const createPortal: (...a: unknown[]) => unknown; }\n')
        with open(cls.f.path("src", "index.tsx"), "a", encoding="utf-8") as out:
            out.write('import { mode, version } from "./env";\nimport { legacy } from "./legacy";\n'
                      'import { createPortal } from "react-dom";\n'
                      '(globalThis as unknown as Record<string, unknown>).dkUsed = [mode, version, legacy, createPortal];\n')
        cls.f.write("src/types-only.ts", "export interface Unused { a: number }\n")
        cls.f.build()
        with open(cls.f.path("dist", "index.js"), encoding="utf-8") as f:
            cls.code = f.read()

    def test_steam_globals_typecheck_without_any(self):
        with open(os.path.join(KIT, "frontend", "steam.d.ts"), encoding="utf-8") as f:
            self.assertIsNone(re.search(r"\bany\b", code_only(f.read())), "no `any`")
        self.f.node(os.path.join(MODULES, "typescript", "bin", "tsc"), "--noEmit", "-p", ".")

    def test_constants_are_replaced_and_steam_globals_used(self):
        self.assertIn('"production"', self.code)
        self.assertIn('"1.2.3"', self.code)
        self.assertNotIn("process.env.NODE_ENV", self.code)
        self.assertIn("SP_REACTDOM", self.code)
        self.assertIn('"DkFixture"', self.code, "@decky/manifest is plugin.json")

    def test_an_unresolved_import_fails_the_build(self):
        f = Fixture()
        self.addCleanup(remove_tree, f.root)
        with open(f.path("src", "index.tsx"), "a", encoding="utf-8") as out:
            out.write('import "no-such-package-dk";\n')
        result = f.node(os.path.join(MODULES, "rollup", "dist", "bin", "rollup"), "-c", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no-such-package-dk", result.stderr)

    def test_dist_keeps_listed_entries_and_refuses_a_file(self):
        f = Fixture()
        self.addCleanup(remove_tree, f.root)
        pkg = load(f.path("package.json"))
        pkg["decky"]["keepDist"] = ["desktop"]
        f.write("package.json", json.dumps(pkg))
        f.write("dist/desktop/native.bin", "keep")
        f.write("dist/old.js", "stale")
        f.build()
        self.assertTrue(os.path.exists(f.path("dist", "desktop", "native.bin")))
        self.assertFalse(os.path.exists(f.path("dist", "old.js")))
        shutil.rmtree(f.path("dist"))
        f.write("dist", "a file")
        rollup = os.path.join(MODULES, "rollup", "dist", "bin", "rollup")
        self.assertNotEqual(f.node(rollup, "-c", check=False).returncode, 0)

    def test_bundle_uses_steam_globals_and_decky_source_urls(self):
        with open(self.f.path("dist", "index.js"), encoding="utf-8") as f:
            code = f.read()
        self.assertNotRegex(code, r'from\s+["\'](react|react-dom|@decky/ui)["\']')
        with open(self.f.path("dist", "index.js.map"), encoding="utf-8") as f:
            sources = json.load(f)["sources"]
        self.assertTrue(all(s.startswith("decky://decky/plugin/DkFixture/") for s in sources), sources)

    def test_check_build_refuses_every_broken_bundle(self):
        f = Fixture()
        self.addCleanup(remove_tree, f.root)
        f.build()
        with open(f.path("dist", "index.js"), encoding="utf-8") as src:
            good = src.read()
        with open(f.path("dist", "index.js.map"), encoding="utf-8") as src:
            good_map = json.loads(src.read())

        def refused(needle, code=None, sourcemap=None):
            f.write("dist/index.js", good if code is None else code)
            f.write("dist/index.js.map", json.dumps(good_map if sourcemap is None else sourcemap))
            result = f.node(CHECK_BUILD, check=False)
            self.assertNotEqual(result.returncode, 0, needle)
            self.assertIn(needle, result.stderr)

        refused("parse as JavaScript", good + "\n}{")
        for module in ("react", "@decky/ui", "@decky/manifest", "lodash"):
            refused(f"Unresolved Decky external: {module}", f"import x from '{module}';\n" + good)
        refused("__PLUGIN_VERSION__ was not replaced", good + "\n__PLUGIN_VERSION__;\n")
        refused("Missing Steam global: DFL", good.replace("DFL", "XYZ"))
        refused("must export the plugin", re.sub(r"export\s*\{[^}]*\};?", "", good))
        refused("retain sources", sourcemap={**good_map, "sourcesContent": None})
        refused("not a decky:// URL", sourcemap={**good_map, "sources": ["../src/x.ts"] + good_map["sources"][1:]})
        prefix = "decky://decky/plugin/DkFixture/"
        refused("preview/x.tsx is in the bundle but does not ship",
                sourcemap={**good_map, "sources": [prefix + "preview/x.tsx"] + good_map["sources"][1:]})
        refused("@decky/api must be in the source map",
                sourcemap={**good_map, "sources": [s for s in good_map["sources"] if "@decky/api" not in s],
                           "sourcesContent": [c for s, c in zip(good_map["sources"], good_map["sourcesContent"])
                                              if "@decky/api" not in s]})
        f.write("dist/index.js", good)
        f.write("dist/index.js.map", json.dumps(good_map))
        f.write("src/extra.ts", "export const extra = () => 1;\n")  # code that never made it into the bundle
        self.assertIn("src/extra.ts has code", f.node(CHECK_BUILD, check=False).stderr)
        os.remove(f.path("src", "extra.ts"))
        with open(f.path("src", "index.tsx"), "a", encoding="utf-8") as out:
            out.write("// changed after the build\n")
        self.assertIn("older than src/index.tsx", f.node(CHECK_BUILD, check=False).stderr)

    def test_check_build_ends_even_when_the_plugin_starts_a_timer_at_load(self):
        f = Fixture()
        self.addCleanup(remove_tree, f.root)
        f.build()
        with open(f.path("dist", "index.js"), encoding="utf-8") as src:
            code = src.read()
        f.write("dist/index.js", "setInterval(() => {}, 1000);\n" + code)  # DeckyEQ polls the running game at load
        result = subprocess.run([NODE, CHECK_BUILD], cwd=f.root, capture_output=True, text=True,
                                timeout=60)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_source_paths_stay_inside_the_plugin_when_rootdir_is_the_plugin(self):
        # DeckyEQ's src/ imports files beside it (../package.json, its backend's limits): rootDir is the plugin.
        f = Fixture()
        self.addCleanup(remove_tree, f.root)
        with open(f.path("tsconfig.json"), encoding="utf-8") as src:
            config = json.load(src)
        config["compilerOptions"]["rootDir"] = "."
        config["include"] = ["src", "lib"]
        f.write("tsconfig.json", json.dumps(config))
        f.write("lib/extra.ts", "export const extra = (n: number) => n + 1;\n")
        with open(f.path("src", "index.tsx"), "a", encoding="utf-8") as out:
            out.write('import { extra } from "../lib/extra";\n(globalThis as unknown as Record<string, unknown>).dkExtra = extra;\n')
        pkg = load(f.path("package.json"))
        pkg["decky"]["files"].append("lib")
        f.write("package.json", json.dumps(pkg))
        f.build()  # check-build passes: every source is a decky:// URL of a shipped path
        sources = load(f.path("dist", "index.js.map"))["sources"]
        self.assertIn("decky://decky/plugin/DkFixture/lib/extra.ts", sources)
        self.assertFalse([s for s in sources if "/../" in s or "/./" in s], sources)

    def test_check_build_loads_the_bundle_on_a_stand_in_host(self):
        f = Fixture()
        self.addCleanup(remove_tree, f.root)
        f.build()
        with open(f.path("dist", "index.js"), encoding="utf-8") as src:
            code = src.read()
        f.write("dist/index.js", code.replace('name: "DkFixture"', 'name: "Other"'))
        self.assertIn("plugin.json's name", f.node(CHECK_BUILD, check=False).stderr)
        f.write("dist/index.js", code.replace("icon:", "iconGone:"))
        self.assertIn("must have an icon", f.node(CHECK_BUILD, check=False).stderr)
        f.write("dist/index.js", 'throw new Error("boom at load"); ' + code)
        self.assertIn("boom at load", f.node(CHECK_BUILD, check=False).stderr)
        f.write("dist/index.js", 'Promise.reject(new Error("late at load")); ' + code)
        self.assertIn("rejected a promise while loading: Error: late at load",
                      f.node(CHECK_BUILD, check=False).stderr)

    def test_dist_is_never_cleaned_through_a_symlink(self):
        f = Fixture()
        self.addCleanup(remove_tree, f.root)
        outside = tempfile.mkdtemp(dir=os.path.join(KIT, ".tmp"))
        self.addCleanup(remove_tree, outside)
        f.write(os.path.join(os.path.relpath(outside, f.root), "keep.txt"), "keep")
        if not can_symlink(f.root):
            self.skipTest("no symlinks on this host")
        os.symlink(outside, f.path("dist"), target_is_directory=True)
        result = f.node(os.path.join(MODULES, "rollup", "dist", "bin", "rollup"), "-c", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertTrue(os.path.exists(os.path.join(outside, "keep.txt")))

    def test_frontend_harness_and_result_helpers(self):
        result = self.f.node("--test", "tests/harness.test.cjs", "tests/queue.test.cjs", "tests/ui.test.cjs",
                             "tests/steam.test.cjs", check=False)
        self.assertEqual(result.returncode, 0, result.stdout[-3000:])

    def test_ci_actions_are_pinned_and_the_token_reads_only(self):
        own = "./.github/actions/decky-loader"
        folder = os.path.join(KIT, ".github", "workflows")
        for name in [*sorted(os.listdir(folder)), f"../../{own}/action.yml"]:
            with open(os.path.join(folder, name), encoding="utf-8") as f:
                text = f.read()
            uses = re.findall(r"^\s*(?:- )?uses:\s*(\S+)", text, re.M)
            self.assertTrue(uses, name)
            for action in uses:
                # in a workflow that plugins call, a local path would be looked for in the plugin
                if action != own or name not in ("ci.yml", "watch.yml"):
                    self.assertRegex(action, r"^[\w.-]+/[\w.-]+@[0-9a-f]{40}$", f"{name}: {action}")
            self.assertEqual(text.count("persist-credentials: false"), text.count("actions/checkout@"), name)
            if name.endswith("action.yml"):
                continue
            self.assertIn("permissions:\n  contents: read", text, name)
            # only the release's publish job writes (the draft release and its attestation)
            writes = len(re.findall(r"^\s*contents:\s*write", text, re.M))  # comments show a caller
            self.assertEqual(writes, 1 if name == "plugin-release.yml" else 0, name)


class PackageTest(unittest.TestCase):
    def setUp(self):
        self.f = Fixture()
        self.addCleanup(remove_tree, self.f.root)
        self.f.build()

    def refused(self, needle):
        # A private temp folder: other packages built at the same time (check_all) stage in the shared one.
        temp = tempfile.mkdtemp()
        self.addCleanup(remove_tree, temp)
        result = self.f.package(check=False, env={**os.environ, "TMPDIR": temp, "TEMP": temp, "TMP": temp})
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(needle, result.stderr)
        self.assertEqual(os.listdir(temp), [], "staging is always removed")

    def test_a_dist_older_than_src_is_never_packaged(self):
        with open(self.f.path("src", "index.tsx"), "a", encoding="utf-8") as out:
            out.write("// changed after the build\n")
        self.refused("older than src/index.tsx")

    @unittest.skipUnless(shutil.which("git"), "needs git")
    def test_release_refuses_uncommitted_shipped_files(self):
        self.refused_with = lambda: self.f.package("--release", "--check", check=False)
        self.assertIn("own git checkout", self.refused_with().stderr, "DeckyKit's repo ignores the fixture")
        self.f.write(".gitignore", "node_modules/\ndist/\nartifacts/\n")
        git = ["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "core.autocrlf=false"]
        for step in (["init", "-q"], ["add", "-A"], ["commit", "-qm", "fixture"]):
            subprocess.run(git + step, cwd=self.f.root, check=True, capture_output=True, timeout=60)
        self.assertIn("check ok", self.f.package("--release", "--check").stdout)
        self.f.write("main.py", "# edited\n")
        self.assertIn("main.py", self.refused_with().stderr)
        subprocess.run(git + ["checkout", "--", "main.py"], cwd=self.f.root, check=True, timeout=60)
        self.f.write("src/new.ts", "export {};\n")  # untracked counts too
        self.assertIn("src/new.ts", self.refused_with().stderr)
        os.remove(self.f.path("src", "new.ts"))
        self.f.write("notes.txt", "not shipped")
        self.assertIn("check ok", self.f.package("--release", "--check").stdout)

        # A listed folder git tracks ships only what git tracks, on every build (not only --release).
        pkg = load(self.f.path("package.json"))
        pkg["decky"]["files"].append("data")
        self.f.write("package.json", json.dumps(pkg))
        self.f.write("data/a.txt", "a")
        self.f.write("data/__pycache__/a.pyc", "cache")
        self.f.write(".gitignore", "node_modules/\ndist/\nartifacts/\n__pycache__/\ndata/ignored.txt\n")
        for step in (["add", "-A"], ["commit", "-qm", "data"]):
            subprocess.run(git + step, cwd=self.f.root, check=True, capture_output=True, timeout=60)
        self.assertIn("check ok", self.f.package("--check").stdout, "caches and an untracked dist/ are fine")
        for stray in ("data/new.py", "data/ignored.txt"):
            self.f.write(stray, "x")
            result = self.f.package("--check", check=False)
            self.assertIn(f"not in git (git add it, or remove it): {stray}", result.stderr)
            os.remove(self.f.path(stray))
        os.remove(self.f.path("data", "a.txt"))
        self.assertIn("data/a.txt", self.f.package("--check", check=False).stderr, "a deleted file too")

    def test_staging_is_removed_after_a_failure_inside_it(self):
        pkg = load(self.f.path("package.json"))
        pkg["decky"]["files"].append("data")
        self.f.write("package.json", json.dumps(pkg))
        self.f.write("data/session.json", "{}")  # refused after staging began
        self.refused("must not contain")

    def test_zip_holds_exactly_the_listed_files_in_one_folder(self):
        self.f.write("data/__pycache__/x.cpython-311.pyc", "cache")
        self.f.write("data/mod.pyc", "cache")
        self.f.write("data/.DS_Store", "mac")
        self.f.write("data/tests/test_x.py", "nested tests")
        self.f.write("data/ok.txt", "shipped")
        pkg = load(self.f.path("package.json"))
        pkg["decky"]["files"].append("data")
        self.f.write("package.json", json.dumps(pkg))
        self.f.package()
        with zipfile.ZipFile(self.f.zip()) as z:
            self.assertIsNone(z.testzip(), "Python's zipfile (what installs it) reads every entry")
            names = z.namelist()
            infos = z.infolist()
            self.assertEqual(z.read("DkFixture/main.py"), Path(self.f.path("main.py")).read_bytes())
        self.assertIn("DkFixture/data/ok.txt", names)
        self.assertFalse([n for n in names if "__pycache__" in n or n.endswith((".pyc", ".DS_Store"))
                          or "/data/tests/" in n], "caches and nested tests are left out")
        files = {n[len("DkFixture/"):] for n in names if not n.endswith("/")}
        self.assertTrue({"main.py", "fix_util.py", "plugin.json", "package.json", "CHANGELOG.md", "LICENSE",
                         "dist/index.js", "dist/index.js.map", "third_party/decky-api/LICENSE"} <= files)
        self.assertFalse({n for n in files if n.startswith(("src/", "tests/", "node_modules/"))
                          or n in ("tsconfig.json", "package-lock.json")})
        self.assertTrue(all(i.flag_bits & 0x800 for i in infos), "UTF-8 names")
        self.assertTrue(all(n.startswith("DkFixture/") for n in names))
        self.assertEqual(names, sorted(names))
        for info in infos:
            mode = info.external_attr >> 16
            self.assertEqual(mode, 0o40755 if info.is_dir() else 0o100644, info.filename)
            self.assertEqual(info.date_time, (2000, 1, 1, 0, 0, 0))
        with open(self.f.zip(), "rb") as z, open(self.f.zip() + ".sha256", encoding="utf-8") as s:
            self.assertEqual(s.read(), f"{hashlib.sha256(z.read()).hexdigest()}  DkFixture-1.2.3.zip\n")
        script = ("import { readZip } from './node_modules/@rayek/deckykit/build/package.mjs'; import { readFileSync } from 'node:fs';"
                  f"console.log(readZip(readFileSync({json.dumps(self.f.zip())})).length)")
        self.assertEqual(int(self.f.node("--input-type=module", "-e", script).stdout), len(names),
                         "its own reader accepts what its writer makes")

    def test_every_bundled_npm_package_ships_its_licence(self):
        # SpotiDeck bundles qrcode and dijkstrajs (MIT): their licence text has to ship beside their code.
        for name, licence in (("dk-dep", "LICENSE.md"), ("@dk/scoped", "license")):
            self.f.write(f"node_modules/{name}/package.json", json.dumps(
                {"name": name, "version": "1.0.0", "type": "module", "main": "index.js", "types": "index.d.ts"}))
            self.f.write(f"node_modules/{name}/index.js", f"export const v = {json.dumps(name)};\n")
            self.f.write(f"node_modules/{name}/index.d.ts", "export declare const v: string;\n")
            self.f.write(f"node_modules/{name}/{licence}", f"{name} licence\n")
        with open(self.f.path("src", "index.tsx"), "a", encoding="utf-8") as out:
            out.write('import { v as dep } from "dk-dep";\nimport { v as scoped } from "@dk/scoped";\n'
                      "(globalThis as unknown as Record<string, unknown>).dkDeps = [dep, scoped];\n")
        self.f.build()
        self.f.package()
        with zipfile.ZipFile(self.f.zip()) as z:
            self.assertEqual(z.read("DkFixture/third_party/dk-dep/LICENSE.md"), b"dk-dep licence\n")
            self.assertEqual(z.read("DkFixture/third_party/dk-scoped/license"), b"@dk/scoped licence\n")
            self.assertEqual([n for n in z.namelist() if "/third_party/dk-" in n and not n.endswith("/")],
                             ["DkFixture/third_party/dk-dep/LICENSE.md", "DkFixture/third_party/dk-scoped/license"],
                             "only the licence, not the package")
        os.remove(self.f.path("node_modules", "@dk", "scoped", "license"))
        self.refused("@dk/scoped is in the bundle but node_modules/@dk/scoped has no licence file")

    def test_zip_is_byte_identical_for_the_same_files(self):
        self.f.package()
        with open(self.f.zip(), "rb") as z:
            first = z.read()
        os.utime(self.f.path("main.py"), (1, 1))  # timestamps and the clock do not matter
        self.f.package()
        with open(self.f.zip(), "rb") as z:
            self.assertEqual(z.read(), first)

    def test_a_licence_file_left_out_of_decky_files_fails_the_build(self):
        for name in ("ADDITIONAL-TERMS.md", "NOTICE"):
            self.f.write(name, "terms\n")
            self.refused(f"{name} is not packaged")
            os.remove(self.f.path(name))

    def test_zip_does_not_depend_on_the_order_files_were_created_in(self):
        self.f.package()
        with open(self.f.zip(), "rb") as z:
            first = z.read()
        names = ["main.py", "fix_util.py", "LICENSE", "CHANGELOG.md"]  # LegionGo2Companion test_package_zip
        contents = {name: Path(self.f.path(name)).read_bytes() for name in names}
        for name in names:
            os.remove(self.f.path(name))
        for name in reversed(names):
            with open(self.f.path(name), "wb") as f:
                f.write(contents[name])
        self.f.package()
        with open(self.f.zip(), "rb") as z:
            self.assertEqual(z.read(), first)

    def test_the_zip_folder_is_the_one_users_already_have(self):
        pkg = load(self.f.path("package.json"))
        pkg["decky"]["folder"] = "Dk Fixture Folder"
        self.f.write("package.json", json.dumps(pkg))
        self.f.package()
        path = self.f.path("artifacts", "Dk Fixture Folder-1.2.3.zip")
        with zipfile.ZipFile(path) as z:
            self.assertTrue(all(n.startswith("Dk Fixture Folder/") for n in z.namelist()))
        pkg["decky"]["folder"] = "../escape"
        self.f.write("package.json", json.dumps(pkg))
        self.refused("unusable folder name")

    def test_unknown_arguments_are_refused(self):
        result = self.f.package("--chek", check=False)
        self.assertIn("unknown argument: --chek", result.stderr)
        self.assertFalse(os.path.exists(self.f.path("artifacts")))

    def test_flags_and_lockfile_identity_must_match(self):
        pkg = load(self.f.path("package.json"))
        pkg["decky"]["flags"] = ["root"]
        self.f.write("package.json", json.dumps(pkg))
        self.refused("differ from decky.flags")
        del pkg["decky"]["flags"]
        self.f.write("package.json", json.dumps(pkg))
        lock = load(self.f.path("package-lock.json"))
        for field, value, needle in (("name", "other", "name other"), ("license", "MIT", "licence MIT"),
                                     ("version", "9.9.9", "9.9.9")):
            changed = json.loads(json.dumps(lock))
            changed["packages"][""][field] = value
            self.f.write("package-lock.json", json.dumps(changed))
            self.refused(needle)
        self.f.write("package-lock.json", json.dumps(lock))
        pkg["version"] = "1.2.4"
        self.f.write("package.json", json.dumps(pkg))
        self.refused("package.json=1.2.4")

    def test_a_rust_backend_older_than_its_sources_is_never_packaged(self):
        manifest = load(self.f.path("plugin.json"))
        manifest["decky_reloaded"] = {"backend": {"x86_64": "bin/backend-x86_64"}, "protocol": 1}
        self.f.write("plugin.json", json.dumps(manifest))
        self.f.write("backend/src/main.rs", "fn main() {}\n")
        self.f.write("backend/target/release/backend", "not a source")
        self.refused("bin/backend-x86_64 is missing - run `npm run build`")
        self.f.write("bin/backend-x86_64", "program")
        old = os.path.getmtime(self.f.path("bin", "backend-x86_64")) - 60
        os.utime(self.f.path("bin", "backend-x86_64"), (old, old))
        self.refused("bin/backend-x86_64 is older than backend/src/main.rs - run `npm run build`")
        os.utime(self.f.path("backend", "src", "main.rs"), (old - 60, old - 60))
        later = old + 3600  # target/ is no source: a newer build output there changes nothing
        os.utime(self.f.path("backend", "target", "release", "backend"), (later, later))
        script = ("import { staleBackend } from './node_modules/@rayek/deckykit/build/package.mjs'; import { readFileSync } from 'node:fs';"
                  "console.log(JSON.stringify(staleBackend('.', JSON.parse(readFileSync('plugin.json', 'utf8')))))")
        self.assertEqual(self.f.node("--input-type=module", "-e", script).stdout.strip(), '""')

    def test_an_unlisted_module_fails_unless_excluded(self):
        self.f.write("fix_tool.py", "")
        self.f.write("helper_new.py", "")
        self.refused("helper_new.py is not packaged")
        pkg = load(self.f.path("package.json"))
        pkg["decky"]["exclude"] = ["helper_new.py"]
        self.f.write("package.json", json.dumps(pkg))
        self.f.package()

    def test_listed_paths_must_be_plain_relative_paths(self):
        pkg = load(self.f.path("package.json"))
        for bad in ("../outside", "/etc/passwd", "a\\b", "data/*.py"):
            pkg["decky"]["files"] = ["main.py", bad]
            self.f.write("package.json", json.dumps(pkg))
            self.refused("decky.files")

    def test_every_always_forbidden_name_is_refused(self):
        pkg = load(self.f.path("package.json"))
        pkg["decky"]["files"].append("data")
        self.f.write("package.json", json.dumps(pkg))
        for bad in ("node_modules/x.js", ".git/config", ".github/x.yml", ".venv/x", "venv/x", "settings.json",
                    "settings.json.bak", "session.json", ".env.local", "server.pem", "private.key", "debug.log"):
            shutil.rmtree(self.f.path("data"), ignore_errors=True)
            self.f.write(f"data/{bad}", "x")
            self.refused("must not contain DkFixture/data/")

    def test_a_tag_build_needs_the_release_on_top_of_the_changelog(self):
        env = {**os.environ, "GITHUB_REF_TYPE": "tag", "GITHUB_REF_NAME": "1.2.3"}
        result = subprocess.run([NODE, PACKAGE_MJS, "--check"], cwd=self.f.root, capture_output=True,
                                text=True, env=env, timeout=60)
        self.assertIn("top section to be [1.2.3], not [Unreleased]", result.stderr)
        self.f.write("CHANGELOG.md", "# Changelog\n\n## [1.2.3] - 2026-10-27\n")
        result = subprocess.run([NODE, PACKAGE_MJS, "--check"], cwd=self.f.root, capture_output=True,
                                text=True, env=env, timeout=60)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_changelog_takes_only_the_four_categories_in_order(self):
        good = "# Changelog\n\n## [Unreleased]\n\n### 🐛 Fixed\n- **A:** b.\n\n## [1.2.3] - 2026-10-27\n\n" \
               "### ✨ Added\n- **A:** b.\n\n### 🔧 Changed\n- **A:** b.\n\n### 🗑️ Removed\n- **A:** b.\n"
        self.f.write("CHANGELOG.md", good)
        self.assertIn("check ok", self.f.package("--check").stdout)
        for bad, why in ((good.replace("### 🐛 Fixed", "### Fixed"), 'heading "### Fixed"'),
                         (good.replace("### 🗑️ Removed", "#### Notes"), 'heading "#### Notes"'),
                         (good + "\n### 🔧 Changed\n- **A:** b.\n", "out of order or repeated"),
                         (good.replace("### 🔧 Changed\n- **A:** b.\n", "### 🔧 Changed\n- **A:** b.\n- **B:** c.\n"
                                       "- **A:** d.\n"), '"a" entries are split up'),
                         (good + "\n### 🗑️ Removed\n" + "- **A:** b.\n" * 5, "out of order or repeated"),
                         (good.replace("### 🗑️ Removed\n- **A:** b.\n", "### 🗑️ Removed\n" + "- **A:** b.\n" * 5),
                          '5 entries need "**Area**" lines'),
                         (good.replace("### 🗑️ Removed\n- **A:** b.\n", "### 🗑️ Removed\n\n**A**\n- B.\n"),
                          'under 5 entries use "- **Area:** …" bullets')):
            self.f.write("CHANGELOG.md", bad)
            self.refused(why)
        grouped = good.replace("### 🗑️ Removed\n- **A:** b.\n",
                               "### 🗑️ Removed\n\n**A**\n- B.\n- C.\n- D.\n\n**B**\n- E.\n- F.\n")
        self.f.write("CHANGELOG.md", grouped)
        self.assertIn("check ok", self.f.package("--check").stdout)
        for bad, why in ((grouped.replace("**B**\n- E.", "**A**\n- E."), '"a" entries are split up'),
                         (grouped.replace("- E.", "- **B:** e."), "the bullets do not repeat the area")):
            self.f.write("CHANGELOG.md", bad)
            self.refused(why)

    def test_check_writes_nothing(self):
        self.assertIn("check ok", self.f.package("--check").stdout)
        self.assertFalse(os.path.exists(self.f.path("artifacts")))

    def test_versions_must_agree(self):
        self.f.write("CHANGELOG.md", "# Changelog\n\n## [1.2.2] - 2026-10-01\n")
        self.refused("newest CHANGELOG release=1.2.2")

    def set_version(self, version, *left_out):
        for name in ("plugin.json", "package.json", "package-lock.json"):
            if name in left_out:
                continue
            data = load(self.f.path(name))
            data["version"] = version
            if "packages" in data:
                data["packages"][""]["version"] = version
            self.f.write(name, json.dumps(data))
        if "CHANGELOG.md" not in left_out:
            self.f.write("CHANGELOG.md", f"# Changelog\n\n## [{version}] - 2026-12-22\n\n## [1.2.3] - 2026-10-27\n")

    def test_a_pre_release_is_packaged_with_one_version_everywhere(self):
        version = "2.1.0-pre.10"
        self.set_version(version)
        for tag, code, needle in ((version, 0, ""), ("2.1.0", 1, "tag=2.1.0")):
            env = {**os.environ, "GITHUB_REF_TYPE": "tag", "GITHUB_REF_NAME": tag}
            result = self.f.package(check=False, env=env)
            self.assertEqual(result.returncode, code, result.stderr)
            self.assertIn(needle, result.stderr)
        with zipfile.ZipFile(self.f.path("artifacts", f"DkFixture-{version}.zip")) as archive:
            for name in ("plugin.json", "package.json"):
                self.assertEqual(json.loads(archive.read(f"DkFixture/{name}"))["version"], version)
        for name in ("package.json", "package-lock.json", "CHANGELOG.md"):
            self.set_version("2.1.0-pre.9")
            self.set_version(version, name)
            self.refused("2.1.0-pre.9")
        for bad in ("2.1.0-pre.0", "2.1.0-pre.01", "2.1.0-pre.1000000", "2.1.0-pre", "2.1.0-beta.1", "2.1.0-pre.1.1",
                    "v2.1.0-pre.1"):
            self.set_version(bad)
            self.refused("is not X.Y.Z or X.Y.Z-pre.N")

    def test_only_a_pre_release_tag_makes_a_pre_release_draft(self):
        with open(os.path.join(KIT, ".github", "workflows", "plugin-release.yml"), encoding="utf-8") as f:
            text = f.read()
        self.assertIn("PRERELEASE: ${{ contains(github.ref_name, '-pre.') }}", text)
        self.assertIn('--draft --prerelease="$PRERELEASE"', text)
        self.assertIn("accepts the ZIP\n        if: ${{ !contains(github.ref_name, '-pre.') }}\n", text)

    def test_tag_must_match_on_ci(self):
        env = {**os.environ, "GITHUB_REF_TYPE": "tag", "GITHUB_REF_NAME": "1.2.4"}
        result = subprocess.run([NODE, PACKAGE_MJS], cwd=self.f.root, capture_output=True, text=True,
                                env=env, timeout=60)
        self.assertIn("tag=1.2.4", result.stderr)

    def test_lockfile_must_pin_the_shipped_decky_api(self):
        lock = load(self.f.path("package-lock.json"))
        lock["packages"]["node_modules/@decky/api"]["version"] = "0.0.1"
        self.f.write("package-lock.json", json.dumps(lock))
        self.refused("lockfile pins 0.0.1")

    def test_plugin_forbidden_and_always_forbidden_files_are_refused(self):
        self.f.write("fix_native.so", "binary")
        pkg = load(self.f.path("package.json"))
        pkg["decky"]["files"].append("fix_native.so")
        self.f.write("package.json", json.dumps(pkg))
        self.refused("must not contain DkFixture/fix_native.so")
        pkg["decky"]["files"].remove("fix_native.so")
        pkg["decky"]["files"].append("data")
        self.f.write("package.json", json.dumps(pkg))
        self.f.write("data/settings.json", "{}")
        self.refused("must not contain DkFixture/data/settings.json")

    def test_a_pattern_must_match_something(self):
        pkg = load(self.f.path("package.json"))
        pkg["decky"]["files"].append("nothing_*.py")
        self.f.write("package.json", json.dumps(pkg))
        self.refused("nothing matches nothing_*.py")

    def test_symlinks_in_the_payload_are_refused(self):
        if not can_symlink(self.f.root):
            self.skipTest("no symlinks on this host")
        os.makedirs(self.f.path("data"))
        os.symlink(self.f.path("LICENSE"), self.f.path("data", "link"))
        pkg = load(self.f.path("package.json"))
        pkg["decky"]["files"].append("data")
        self.f.write("package.json", json.dumps(pkg))
        self.refused("not a regular file or folder")

    def test_a_failed_build_leaves_the_previous_release(self):
        self.f.package()
        with open(self.f.zip(), "rb") as z:
            good = z.read()
        self.f.write("CHANGELOG.md", "# Changelog\n")
        self.refused("newest CHANGELOG release")
        with open(self.f.zip(), "rb") as z:
            self.assertEqual(z.read(), good)
        self.assertEqual(sorted(os.listdir(self.f.path("artifacts"))), ["DkFixture-1.2.3.zip", "DkFixture-1.2.3.zip.sha256"])

    def test_a_failed_publish_never_leaves_a_new_zip_beside_an_old_checksum(self):
        self.f.package()
        with open(self.f.zip(), "rb") as z:
            good = z.read()
        os.remove(self.f.zip() + ".sha256")
        os.makedirs(self.f.zip() + ".sha256")  # the checksum cannot be replaced
        with open(self.f.path("main.py"), "a", encoding="utf-8") as out:
            out.write("# a change\n")
        self.assertNotEqual(self.f.package(check=False).returncode, 0)
        with open(self.f.zip(), "rb") as z:
            self.assertEqual(z.read(), good, "the old ZIP stays when its checksum cannot follow")

    def test_the_reader_refuses_what_the_writer_never_makes(self):
        bad = {"dup.zip": [("A/x", b"1"), ("A/x", b"2")], "dotdot.zip": [("A/../x", b"1")],
               "backslash.zip": [("A|x", b"1")], "absolute.zip": [("/A/x", b"1")], "colon.zip": [("A/c:x", b"1")],
               "case.zip": [("A/x", b"1"), ("A/X", b"2")], "empty.zip": [("A//x", b"1")], "dot.zip": [("A/./x", b"1")],
               "control.zip": [("A/x\ty", b"1")], "fileandfolder.zip": [("A/x", b"1"), ("A/x/y", b"2")],
               "bzip.zip": [("A/x", b"1")]}
        script = "import { readZip } from './node_modules/@rayek/deckykit/build/package.mjs'; import { readFileSync } from 'node:fs';\n" \
                 "for (const f of process.argv.slice(1)) { try { readZip(readFileSync(f)); console.log(f, 'accepted'); }" \
                 " catch (e) { console.log(f, 'refused', e.message); } }"
        paths = []
        for name, entries in bad.items():
            path = self.f.path(name)
            with warnings.catch_warnings(), zipfile.ZipFile(path, "w") as z:
                warnings.simplefilter("ignore")  # zipfile warns about the duplicate on purpose
                for entry, data in entries:
                    z.writestr(entry, data, zipfile.ZIP_BZIP2 if name == "bzip.zip" else zipfile.ZIP_STORED)
            if name == "backslash.zip":  # zipfile turns "\" into "/" on Windows, so put it in afterwards
                with open(path, "rb") as z:
                    raw = z.read().replace(b"A|x", b"A\\x")
                with open(path, "wb") as z:
                    z.write(raw)
            paths.append(path)
        corrupt = self.f.path("crc.zip")
        with zipfile.ZipFile(corrupt, "w", zipfile.ZIP_STORED) as z:
            z.writestr("A/x", b"hello")
        with open(corrupt, "rb") as z:
            data = bytearray(z.read())
        data[data.index(b"hello")] = ord("j")
        with open(corrupt, "wb") as z:
            z.write(data)
        paths.append(corrupt)
        encrypted, mismatch, bomb = self.f.path("encrypted.zip"), self.f.path("mismatch.zip"), self.f.path("bomb.zip")
        with zipfile.ZipFile(encrypted, "w") as z:
            z.writestr("A/x", b"secret")
        with open(encrypted, "r+b") as z:  # set the "encrypted" flag in the central directory
            raw = bytearray(z.read())
            at = raw.index(b"PK\x01\x02")
            raw[at + 8] |= 1
            z.seek(0)
            z.write(raw)
        with zipfile.ZipFile(mismatch, "w") as z:
            z.writestr("A/xx", b"1")
        with open(mismatch, "r+b") as z:  # the local header names another file than the central one
            raw = bytearray(z.read())
            raw[raw.index(b"A/xx")] = ord("B")
            z.seek(0)
            z.write(raw)
        with zipfile.ZipFile(bomb, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("A/x", b"\0" * 1_000_000)
        with open(bomb, "r+b") as z:  # it claims 10 bytes but unpacks to a megabyte
            raw = bytearray(z.read())
            at = raw.index(b"PK\x01\x02")
            raw[at + 24:at + 28] = (10).to_bytes(4, "little")
            z.seek(0)
            z.write(raw)
        paths += [encrypted, mismatch, bomb]
        out = self.f.node("--input-type=module", "-e", script, *paths).stdout
        self.assertNotIn("accepted", out, out)
        self.assertEqual(out.count("refused"), len(paths), out)


    def test_spdx_expressions_hold_only_with_allowed_licences(self):
        cases = {"MIT": True, "GPL-3.0-only": False, "MIT OR GPL-3.0-only": True, "MIT AND GPL-3.0-only": False,
                 "(MIT OR Apache-2.0) AND Unicode-3.0": True, "MIT/Apache-2.0": True, "GPL-3.0-only/MIT": True,
                 "Apache-2.0 WITH LLVM-exception": True, "MPL-2.0 WITH LLVM-exception": False,
                 "MIT or Apache-2.0": True, "(MIT": None, "MIT AND": None, "OR MIT": None}
        script = ("import { spdxAllowed } from './node_modules/@rayek/deckykit/build/package.mjs';"
                  "const out = {}; for (const e of JSON.parse(process.argv[1])) {"
                  " try { out[e] = spdxAllowed(e, ['MIT', 'Apache-2.0', 'Unicode-3.0']); } catch { out[e] = null; } }"
                  "console.log(JSON.stringify(out))")
        self.assertEqual(json.loads(self.f.node("--input-type=module", "-e", script, json.dumps(list(cases))).stdout), cases)


CARGO = shutil.which("cargo")


@unittest.skipUnless(CARGO, "needs cargo")
class RustBackendPackageTest(unittest.TestCase):
    """A plugin whose backend is in Rust: a small offline workspace (path crates only) in the fixture."""

    def setUp(self):
        self.f = Fixture()
        self.addCleanup(remove_tree, self.f.root)
        self.f.build()
        manifest = load(self.f.path("plugin.json"))
        manifest["decky_reloaded"] = {"backend": {"x86_64": "bin/backend-x86_64"}, "protocol": 1}
        self.f.write("plugin.json", json.dumps(manifest))
        crate = lambda name, extra="": f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2021"\n{extra}'
        self.f.write("backend/Cargo.toml", crate("backend", 'license = "GPL-3.0-or-later"\n').replace("0.1.0", "1.2.3") + (
            '\n[workspace]\nmembers = [".", "member", "own"]\n\n[dependencies]\nmember = { path = "member" }\n'
            'own = { path = "own" }\n'
            'dep-a = { path = "../vendor/dep-a" }\nopt = { path = "../vendor/opt", optional = true }\n\n'
            '[dev-dependencies]\ndev-only = { path = "../vendor/dev-only" }\n\n'
            '[build-dependencies]\nbuild-only = { path = "../vendor/build-only" }\n'))
        self.f.write("backend/src/main.rs", "fn main() {}\n")
        # drl-plugin: linked, under its own licence, so listed; dk: under the backend's licence, which LICENSE covers
        self.f.write("backend/member/Cargo.toml", crate("member", 'license = "MIT OR Apache-2.0"\n'))
        self.f.write("backend/member/LICENSE-MIT", "the member's MIT text\n")
        self.f.write("backend/member/src/lib.rs", "")
        self.f.write("backend/own/Cargo.toml", crate("own", 'license = "GPL-3.0-or-later"\n'))
        self.f.write("backend/own/LICENSE", "the plugin's own crate\n")
        self.f.write("backend/own/src/lib.rs", "")
        with open(os.path.join(KIT, "deny.toml"), encoding="utf-8") as f:
            self.f.write("backend/deny.toml", f.read())
        self.f.write("vendor/dep-a/Cargo.toml", crate("dep-a", 'license = "MIT OR Apache-2.0"\n'
                     'repository = "https://example.com/dep-a"\n\n[dependencies]\ndep-b = { path = "../dep-b" }\n'))
        self.f.write("vendor/dep-a/LICENSE-MIT", "dep-a MIT text\r\nsecond line\r\n")
        self.f.write("vendor/dep-a/NOTICE", "dep-a notice\n")
        self.f.write("vendor/dep-a/ADDITIONAL-TERMS.md", "dep-a terms\n")
        self.f.write("vendor/dep-a/README.md", "not a licence\n")
        self.f.write("vendor/dep-b/Cargo.toml", crate("dep-b", 'license = "ISC"\n'))
        for name in ("opt", "dev-only", "build-only"):
            self.f.write(f"vendor/{name}/Cargo.toml", crate(name, 'license = "GPL-3.0-only"\n'))
            self.f.write(f"vendor/{name}/LICENSE", f"{name} must not ship\n")
        for name in ("dep-a", "dep-b", "opt", "dev-only", "build-only"):
            self.f.write(f"vendor/{name}/src/lib.rs", "")
        subprocess.run([CARGO, "generate-lockfile", "--offline"], cwd=self.f.path("backend"), check=True,
                       capture_output=True, timeout=120)
        self.f.write("bin/backend-x86_64", "program")  # newer than every backend/ file

    def refused(self, needle, *args):
        result = self.f.package(*args, check=False)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(needle, result.stderr)

    def test_the_zip_ships_the_licences_of_the_linked_crates(self):
        self.f.package()
        with zipfile.ZipFile(self.f.zip()) as z:
            text = z.read("DkFixture/third_party/rust/THIRD-PARTY-LICENSES.txt").decode("utf-8")
        self.assertIn("dep-a 0.1.0\nLicense: MIT OR Apache-2.0\nRepository: https://example.com/dep-a\n\n"
                      "--- ADDITIONAL-TERMS.md ---\ndep-a terms\n\n--- LICENSE-MIT ---\ndep-a MIT text\nsecond line\n\n--- NOTICE ---\ndep-a notice\n", text)
        self.assertIn("dep-b 0.1.0\nLicense: ISC\nRepository: (none given)\n\nNo licence file in this crate", text)
        self.assertIn("whose standard text follows.\n\n--- ISC (standard text) ---\nISC License\n", text)
        self.assertNotIn("not a licence", text)
        self.assertIn("member 0.1.0\nLicense: MIT OR Apache-2.0\nRepository: (none given)\n\n"
                      "--- LICENSE-MIT ---\nthe member's MIT text\n", text)
        for left_out in ("opt 0.1.0", "dev-only", "build-only", "own 0.1.0", "backend 1.2.3", "plugin's own"):
            self.assertNotIn(left_out, text.replace("bin/backend-x86_64", ""), left_out)
        self.assertIn("Copyright © 2005-2020 Rich Felker, et al.", text)
        self.assertIn("Rust standard library", text)

    def test_the_backend_has_the_plugins_version(self):
        with open(self.f.path("backend/Cargo.toml"), encoding="utf-8") as f:
            text = f.read()
        self.f.write("backend/Cargo.toml", text.replace('"1.2.3"', '"1.2.3-pre.1"'))
        self.f.write("bin/backend-x86_64", "program")
        self.refused("cargo metadata failed")  # Cargo.lock still has the old one
        subprocess.run([CARGO, "generate-lockfile", "--offline"], cwd=self.f.path("backend"), check=True,
                       capture_output=True, timeout=120)
        self.f.write("bin/backend-x86_64", "program")
        self.refused("plugin.json=1.2.3 backend/Cargo.toml=1.2.3-pre.1")

    def test_a_licence_deny_toml_does_not_allow_fails_the_build(self):
        self.f.write("vendor/dep-b/Cargo.toml", '[package]\nname = "dep-b"\nversion = "0.1.0"\nedition = "2021"\n'
                     'license = "GPL-3.0-only"\n')
        self.refused("Rust crate dep-b 0.1.0 is GPL-3.0-only, which backend/deny.toml does not allow")
        self.f.write("vendor/dep-b/Cargo.toml", '[package]\nname = "dep-b"\nversion = "0.1.0"\nedition = "2021"\n')
        self.refused("Rust crate dep-b 0.1.0 has no SPDX licence expression")

    def test_a_crate_without_a_licence_file_gets_each_named_standard_text(self):
        self.f.write("vendor/dep-b/Cargo.toml", '[package]\nname = "dep-b"\nversion = "0.1.0"\nedition = "2021"\n'
                     'license = "Apache-2.0 OR ISC OR MIT-0"\n')
        self.f.package()
        with zipfile.ZipFile(self.f.zip()) as z:
            text = z.read("DkFixture/third_party/rust/THIRD-PARTY-LICENSES.txt").decode("utf-8")
        section = text.split("dep-b 0.1.0\n", 1)[1].split("=" * 100, 1)[0]
        for heading in ("--- Apache-2.0 (standard text) ---\n", "Apache License\n", "--- ISC (standard text) ---\n",
                        "--- MIT-0 (standard text) ---\nMIT No Attribution\n"):
            self.assertIn(heading, section)
        os.remove(self.f.path(PACKAGE, "build", "licenses", "MIT-0.txt"))
        self.refused("Rust crate dep-b 0.1.0 ships no licence file and there is no standard text for MIT-0")

    def test_a_crate_without_a_licence_file_gets_its_repository_licence_when_stored(self):
        self.f.write("vendor/dep-b/Cargo.toml", '[package]\nname = "dep-b"\nversion = "0.1.0"\nedition = "2021"\n'
                     'license = "Apache-2.0 OR ISC OR MIT-0"\nrepository = "https://GitHub.com/someone/dep-b/"\n')
        self.f.write(f"{PACKAGE}/build/licenses/github.com-someone-dep-b.txt", "Copyright 2024 Someone\r\nall three\r\n")
        self.f.package()
        with zipfile.ZipFile(self.f.zip()) as z:
            text = z.read("DkFixture/third_party/rust/THIRD-PARTY-LICENSES.txt").decode("utf-8")
        section = text.split("dep-b 0.1.0\n", 1)[1].split("=" * 100, 1)[0]
        self.assertIn("--- LICENSE (https://GitHub.com/someone/dep-b/) ---\nCopyright 2024 Someone\nall three\n", section)
        self.assertNotIn("(standard text)", section)

    @unittest.skipUnless(shutil.which("git"), "needs git")
    def test_release_refuses_uncommitted_backend_sources(self):
        self.f.write(".gitignore", "node_modules/\ndist/\nartifacts/\nbin/\n")  # backend/target/ left visible
        git = ["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "core.autocrlf=false"]
        for step in (["init", "-q"], ["add", "-A"], ["commit", "-qm", "fixture"]):
            subprocess.run(git + step, cwd=self.f.root, check=True, capture_output=True, timeout=60)
        self.f.write("backend/target/release/backend", "build output")
        later = os.path.getmtime(self.f.path("backend", "target", "release", "backend")) + 60
        os.utime(self.f.path("bin", "backend-x86_64"), (later, later))
        self.assertIn("check ok", self.f.package("--release", "--check").stdout)
        for edit in ("backend/src/main.rs", "backend/src/new.rs"):  # built after the edit, never committed
            self.f.write(edit, "fn main() { let _ = 1; }\n")
            os.utime(self.f.path("bin", "backend-x86_64"), (later + 60, later + 60))
            self.refused(edit, "--release", "--check")
            self.assertIn("check ok", self.f.package("--check").stdout, "only --release asks for a commit")
            subprocess.run(git + ["checkout", "--", "."], cwd=self.f.root, check=True, capture_output=True, timeout=60)
            if edit.endswith("new.rs"):
                os.remove(self.f.path(edit))


if __name__ == "__main__":
    unittest.main()
