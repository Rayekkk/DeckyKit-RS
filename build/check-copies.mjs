#!/usr/bin/env node
// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//
// Checks what a plugin keeps from DeckyKit-RS, run from the plugin's root (npm does):
// - every checked copy (files Decky, Cargo or unittest read from the plugin's own folder) equals this version's file,
//   line endings aside; an optional one is checked only when the plugin has it;
// - the plugin pins one DeckyKit-RS tag everywhere, the tag of this package: package.json, backend/Cargo.toml
//   (deckykit only: dk-plugin comes through dk::plugin, so there is never a second copy of it), every reusable
//   workflow in .github/workflows, and package-lock.json and backend/Cargo.lock resolve it to the same commit.
//   Between releases a plugin may use the branch `next` instead, also everywhere; a build of a plugin's tag refuses it.
// - main in backend/src/main.rs begins with relay_if_asked(): it runs twice under Decky Loader, and only the backend may
//   do more.
// Ends with "copies OK" or one "FAIL: ..." line per problem and exit code 1.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const REPO = "Rayekkk/DeckyKit-RS";
// path in DeckyKit-RS -> [path in the plugin, required]
export const COPIES = {
  "shim/main.py": ["main.py", true],
  "stubs/rollup.config.js": ["rollup.config.js", true],
  "rust-toolchain.toml": ["backend/rust-toolchain.toml", true],
  ".cargo/config.toml": ["backend/.cargo/config.toml", true],
  "deny.toml": ["backend/deny.toml", true],
  "testing/_harness.py": ["tests/_harness.py", true],
  "testing/rpc_contract.py": ["tests/rpc_contract.py", true],
  "testing/test_rpc_contract_rust.py": ["tests/test_rpc_contract_rust.py", true],
  "testing/frontend_harness.cjs": ["tests/frontend_harness.cjs", false],
};

const text = path => readFileSync(path, "utf8").replace(/\r\n/g, "\n");

export function problems(plugin, kit, release = process.env.GITHUB_REF_TYPE === "tag") {
  const out = [];
  const version = JSON.parse(text(join(kit, "package.json"))).version;
  const tag = `v${version}`;
  for (const [source, [target, required]] of Object.entries(COPIES)) {
    const path = join(plugin, target);
    if (!existsSync(path)) {
      if (required) out.push(`${target} is missing (copy ${source} of DeckyKit-RS ${tag})`);
    } else if (text(path) !== text(join(kit, source))) {
      out.push(`${target} differs from ${source} of DeckyKit-RS ${tag} (copy it)`);
    }
  }

  const pkg = JSON.parse(text(join(plugin, "package.json")));
  const npmSpec = { ...pkg.dependencies, ...pkg.devDependencies }["@rayek/deckykit"];
  const ref = !release && npmSpec === `github:${REPO}#next` ? "next" : tag;
  const kind = ref === tag ? "tag" : "branch";
  if (npmSpec !== `github:${REPO}#${ref}`) out.push(`package.json: @rayek/deckykit is ${npmSpec}, not github:${REPO}#${ref}`);
  let npmCommit = null;
  if (existsSync(join(plugin, "package-lock.json"))) {
    const resolved = JSON.parse(text(join(plugin, "package-lock.json"))).packages?.["node_modules/@rayek/deckykit"]?.resolved;
    npmCommit = /#([0-9a-f]{40})$/.exec(resolved ?? "")?.[1] ?? null;
    if (!npmCommit) out.push(`package-lock.json does not pin @rayek/deckykit to a commit (npm install)`);
  } else out.push("package-lock.json is missing");

  const cargo = existsSync(join(plugin, "backend/Cargo.toml")) ? text(join(plugin, "backend/Cargo.toml")) : "";
  if (!cargo) out.push("backend/Cargo.toml is missing");
  const dep = /^deckykit\s*=\s*\{([^}\n]*)\}/m.exec(cargo)?.[1] ?? "";
  const field = name => new RegExp(`\\b${name}\\s*=\\s*"([^"]*)"`).exec(dep)?.[1];
  if (cargo && (field("git") !== `https://github.com/${REPO}` || field(kind) !== ref || field("version") !== `=${version}`))
    out.push(`backend/Cargo.toml: deckykit must be { git = "https://github.com/${REPO}", ${kind} = "${ref}", version = "=${version}" }`);
  if (/^dk-plugin\s*=/m.test(cargo)) out.push("backend/Cargo.toml: depend on deckykit only and use dk::plugin, not dk-plugin");
  if (existsSync(join(plugin, "backend/Cargo.lock"))) {
    const source = /\[\[package\]\]\nname = "deckykit"\nversion = "[^"]*"\nsource = "([^"]*)"/.exec(text(join(plugin, "backend/Cargo.lock")))?.[1] ?? "";
    const [from, commit] = source.split("#");
    const cargoCommit = from === `git+https://github.com/${REPO}?${kind}=${ref}` && /^[0-9a-f]{40}$/.test(commit) ? commit : null;
    if (!cargoCommit) out.push(`backend/Cargo.lock does not pin deckykit to a commit of DeckyKit-RS ${ref} (cargo update -p deckykit)`);
    else if (npmCommit && cargoCommit !== npmCommit)
      out.push(`backend/Cargo.lock has DeckyKit-RS ${cargoCommit.slice(0, 7)}, package-lock.json ${npmCommit.slice(0, 7)}`);
  } else if (cargo) out.push("backend/Cargo.lock is missing");

  const main = join(plugin, "backend/src/main.rs");
  if (!existsSync(main)) out.push("backend/src/main.rs is missing");
  else if (!/^fn main\(\)[^{]*\{\s*(?:(?:dk::)?plugin::)?relay_if_asked\(\);/m.test(text(main)))
    out.push("backend/src/main.rs: main must begin with dk::plugin::relay_if_asked();");

  const workflows = join(plugin, ".github/workflows");
  for (const name of existsSync(workflows) ? readdirSync(workflows).filter(n => /\.ya?ml$/.test(n)) : [])
    for (const m of text(join(workflows, name)).matchAll(/uses:\s*Rayekkk\/DeckyKit-RS\/[^@\s]+@(\S+)/gi))
      if (m[1] !== ref) out.push(`.github/workflows/${name}: DeckyKit-RS@${m[1]}, not @${ref}`);
  return out;
}

const self = fileURLToPath(import.meta.url);
const same = (a, b) => process.platform === "win32" ? a.toLowerCase() === b.toLowerCase() : a === b;
if (process.argv[1] && same(resolve(process.argv[1]), self)) {
  const found = problems(resolve(process.cwd()), resolve(dirname(self), ".."));
  for (const p of found) console.error(`FAIL: ${p}`);
  if (found.length) process.exitCode = 1;
  else console.log("copies OK");
}
