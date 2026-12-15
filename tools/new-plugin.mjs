#!/usr/bin/env node
// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//
// A new plugin from template/: node tools/new-plugin.mjs <folder> <title> <description> [--local]
// <folder> must not exist; its last part is the repository's name (DeckyFoo), <title> is the name Decky shows.
// The plugin gets template/ with its names filled in, the checked copies and starting lockfiles of this version's
// tag, and its own lockfiles (npm install, cargo). --local (CI): everything from this checkout, tag or not.
import { execFileSync, execSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { COPIES, REPO } from "../build/check-copies.mjs";

const kit = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const fail = message => { console.error(`error: ${message}`); process.exit(1); };
const args = process.argv.slice(2).filter(a => a !== "--local");
const local = process.argv.includes("--local");
if (args.length !== 3) fail('usage: new-plugin.mjs <folder> <title> <description> [--local]');
const [folder, title, description] = [resolve(args[0]), args[1], args[2]];
const repo = basename(folder);
if (!/^[A-Za-z][A-Za-z0-9-]*$/.test(repo)) fail(`${repo}: a repository name is letters, digits and "-"`);
if (!/^[A-Za-z0-9][A-Za-z0-9 .+-]*$/.test(title)) fail(`${title}: a title is letters, digits, spaces and . + -`);
if (!description.trim() || /[\r\n]/.test(description)) fail("the description is one line of text");
if (existsSync(folder)) fail(`${folder} already exists`);

const version = JSON.parse(readFileSync(join(kit, "package.json"), "utf8")).version;
const tag = `v${version}`;
const shared = path => {
  if (local) return readFileSync(join(kit, path), "utf8");
  try {
    return execFileSync("git", ["-C", kit, "show", `${tag}:${path}`], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
  } catch (e) {
    return fail(`cannot read ${path} of ${tag} (git fetch --tags in DeckyKit-RS?): ${String(e.stderr).trim()}`);
  }
};
const slashes = path => path.replace(/\\/g, "/");
const values = {
  REPO: repo, TITLE: title, NPM: repo.toLowerCase(), DESCRIPTION: JSON.stringify(description).slice(1, -1), VERSION: version,
  NPM_SPEC: local ? `file:${slashes(kit)}` : `github:${REPO}#${tag}`,
  CARGO_SOURCE: local ? `path = "${slashes(join(kit, "crates/dk"))}"` : `git = "https://github.com/${REPO}", tag = "${tag}"`,
};

const files = new Map();
const template = join(kit, "template");
for (const entry of readdirSync(template, { recursive: true, withFileTypes: true })) {
  if (!entry.isFile()) continue;
  const path = join(entry.parentPath, entry.name);
  // Cargo.toml.in: Cargo reads every Cargo.toml of a git dependency's checkout, and the template's is not valid yet
  files.set(slashes(relative(template, path)).replace(/\.in$/, ""),
    readFileSync(path, "utf8").replace(/@([A-Z_]+)@/g, (all, key) => values[key] ?? all));
}
for (const [source, [target, required]] of Object.entries(COPIES)) if (required) files.set(target, shared(source));
files.set("LICENSE", shared("LICENSE"));
files.set("ADDITIONAL-TERMS.md", shared("ADDITIONAL-TERMS.md").replaceAll("DeckyKit-RS", title));
// the versions DeckyKit-RS is tested with; npm and cargo below change only what differs
files.set("package-lock.json", shared("package-lock.json"));
files.set("backend/Cargo.lock", shared("Cargo.lock"));
for (const [path, content] of files) {
  mkdirSync(dirname(join(folder, path)), { recursive: true });
  writeFileSync(join(folder, path), content.replace(/\r\n/g, "\n"));
}
// --install-links: npm would link a local folder, and the plugin's build would then resolve packages from there
execSync(`npm install --ignore-scripts --no-audit --no-fund${local ? " --install-links" : ""}`, { cwd: folder, stdio: "inherit" });
execFileSync("cargo", ["update", "--workspace"], { cwd: join(folder, "backend"), stdio: "inherit" });
console.log(`${repo} made in ${folder} on DeckyKit-RS ${local ? "(local)" : tag}`);
