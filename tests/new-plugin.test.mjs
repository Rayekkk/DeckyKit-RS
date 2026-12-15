// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// tools/new-plugin.mjs refuses bad names before it writes anything; CI's template job runs a whole plugin.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("../tools/new-plugin.mjs", import.meta.url));
const kit = fileURLToPath(new URL("..", import.meta.url));
const run = (...args) => spawnSync(process.execPath, [script, ...args], { encoding: "utf8" });

test("bad names, texts and an existing folder are refused", () => {
  const folder = join(tmpdir(), `DeckyNever${process.pid}`);
  for (const [args, message] of [
    [[folder, "Decky Never"], /usage/],
    [[join(tmpdir(), "Decky Never"), "Decky Never", "Text."], /repository name/],
    [[folder, 'Decky "Never"', "Text."], /a title is/],
    [[folder, "Decky Never", "Two\nlines."], /one line/],
    [[join(kit, "template"), "Decky Never", "Text."], /already exists/],
  ]) {
    const result = run(...args);
    assert.equal(result.status, 1, args.join(" "));
    assert.match(result.stderr, message);
  }
  assert.equal(existsSync(folder), false);
});
