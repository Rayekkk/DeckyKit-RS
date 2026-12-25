// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// build/check-copies.mjs on a made-up plugin folder.
import assert from "node:assert/strict";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { COPIES, problems } from "../build/check-copies.mjs";

const kit = join(dirname(fileURLToPath(import.meta.url)), "..");
const version = JSON.parse(readFileSync(join(kit, "package.json"), "utf8")).version;
const sha = "a".repeat(40);

function plugin() {
  const root = mkdtempSync(join(tmpdir(), "dk-copies-"));
  for (const [source, [target]] of Object.entries(COPIES)) {
    mkdirSync(dirname(join(root, target)), { recursive: true });
    cpSync(join(kit, source), join(root, target));
  }
  const write = (path, content) => { mkdirSync(dirname(join(root, path)), { recursive: true }); writeFileSync(join(root, path), content); };
  write("package.json", JSON.stringify({ devDependencies: { "@rayek/deckykit": `github:Rayekkk/DeckyKit-RS#v${version}` } }));
  write("package-lock.json", JSON.stringify({ packages: { "node_modules/@rayek/deckykit":
    { resolved: `git+ssh://git@github.com/Rayekkk/DeckyKit-RS.git#${sha}` } } }));
  write("backend/Cargo.toml", `[dependencies]\ndeckykit = { git = "https://github.com/Rayekkk/DeckyKit-RS", tag = "v${version}", version = "=${version}" }\n`);
  write("backend/Cargo.lock", `[[package]]\nname = "deckykit"\nversion = "${version}"\nsource = "git+https://github.com/Rayekkk/DeckyKit-RS?tag=v${version}#${sha}"\n`);
  write("backend/src/main.rs", "use dk::plugin::Plugin;\n\nfn main() {\n    dk::plugin::relay_if_asked(); // first\n    Plugin::new().run()\n}\n");
  write(".github/workflows/checks.yml", `jobs:\n  c:\n    uses: Rayekkk/DeckyKit-RS/.github/workflows/plugin-checks.yml@v${version}\n`);
  return { root, write };
}

test("a plugin that follows the rules passes, CRLF copies too", () => {
  const p = plugin();
  p.write("main.py", readFileSync(join(kit, "shim/main.py"), "utf8").replace(/\n/g, "\r\n"));
  assert.deepEqual(problems(p.root, kit, false), []);
  rmSync(p.root, { recursive: true });
});

test("every broken rule is reported", () => {
  const p = plugin();
  p.write("main.py", "# changed\n");
  rmSync(join(p.root, "tests/_harness.py"));
  rmSync(join(p.root, "tests/frontend_harness.cjs"));  // optional: no report
  p.write("package.json", JSON.stringify({ devDependencies: { "@rayek/deckykit": "github:Rayekkk/DeckyKit-RS#main" } }));
  p.write("backend/Cargo.toml", `[dependencies]\ndeckykit = { git = "https://github.com/Rayekkk/DeckyKit-RS", branch = "main" }\ndk-plugin = "0.1"\n`);
  p.write("backend/Cargo.lock", `[[package]]\nname = "deckykit"\nversion = "${version}"\nsource = "git+https://github.com/Rayekkk/DeckyKit-RS?tag=v${version}#${"b".repeat(40)}"\n`);
  p.write(".github/workflows/release.yml", "    uses: Rayekkk/DeckyKit-RS/.github/workflows/plugin-release.yml@v0.0.9\n");
  p.write("backend/src/main.rs", "fn main() {\n    let home = dk::user_home();\n    dk::plugin::relay_if_asked();\n}\n");
  const found = problems(p.root, kit, false).join("\n");
  for (const part of ["main.py differs", "main must begin with dk::plugin::relay_if_asked();", "tests/_harness.py is missing", "@rayek/deckykit is github:Rayekkk/DeckyKit-RS#main",
    "deckykit must be", "not dk-plugin", "Cargo.lock has DeckyKit-RS bbbbbbb, package-lock.json aaaaaaa",
    "release.yml: DeckyKit-RS@v0.0.9"])
    assert.ok(found.includes(part), `${part} not in:\n${found}`);
  assert.ok(!found.includes("frontend_harness"));
  rmSync(p.root, { recursive: true });
});

test("a Cargo.lock from another tag or branch than the rest is reported", () => {
  const p = plugin();
  for (const from of ["branch=next", "tag=v0.0.9", `tag=v${version}0`, "rev=abc"]) {
    p.write("backend/Cargo.lock", `[[package]]\nname = "deckykit"\nversion = "${version}"\nsource = "git+https://github.com/Rayekkk/DeckyKit-RS?${from}#${sha}"\n`);
    assert.deepEqual(problems(p.root, kit, false),
      [`backend/Cargo.lock does not pin deckykit to a commit of DeckyKit-RS v${version} (cargo update -p deckykit)`], from);
  }
  rmSync(p.root, { recursive: true });
});

test("the branch next passes when it is used everywhere, but not in a release", () => {
  const p = plugin();
  p.write("package.json", JSON.stringify({ devDependencies: { "@rayek/deckykit": "github:Rayekkk/DeckyKit-RS#next" } }));
  const mixed = problems(p.root, kit, false).join("\n");
  assert.ok(mixed.includes(`branch = "next", version = "=${version}"`), mixed);
  assert.ok(mixed.includes(`DeckyKit-RS@v${version}, not @next`), mixed);
  assert.ok(mixed.includes("Cargo.lock does not pin deckykit to a commit of DeckyKit-RS next"), mixed);
  p.write("backend/Cargo.toml", `[dependencies]\ndeckykit = { git = "https://github.com/Rayekkk/DeckyKit-RS", branch = "next", version = "=${version}" }\n`);
  p.write("backend/Cargo.lock", `[[package]]\nname = "deckykit"\nversion = "${version}"\nsource = "git+https://github.com/Rayekkk/DeckyKit-RS?branch=next#${sha}"\n`);
  p.write(".github/workflows/checks.yml", "    uses: Rayekkk/DeckyKit-RS/.github/workflows/plugin-checks.yml@next\n");
  assert.deepEqual(problems(p.root, kit, false), []);
  const release = problems(p.root, kit, true).join("\n");
  for (const part of ["@rayek/deckykit is github:Rayekkk/DeckyKit-RS#next", `tag = "v${version}"`, "DeckyKit-RS@next, not @v"])
    assert.ok(release.includes(part), `${part} not in:\n${release}`);
  rmSync(p.root, { recursive: true });
});
