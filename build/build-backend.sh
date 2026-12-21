#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
#
# Builds the Rust backend (backend/, package "backend") for every processor plugin.json lists in
# "decky_reloaded.backend" and puts each at the path given there (bin/backend-<cpu>), checked to be an ELF program
# for that processor. Also checks that main.py is still the shim of this DeckyKit-RS version (shim/main.py), which
# runs the backend on Decky Loader. Run from the plugin's root (npm does); needs rustup and Node.js, no C compiler.
set -euo pipefail
shim="$(dirname "$0")/../shim/main.py"
cmp -s "$shim" main.py || { echo "FAIL: main.py is not DeckyKit-RS's shim/main.py (copy it)"; exit 1; }

# "<cpu> <path>" per line; plugin.json is the one list the shim, the loader and the updater all read
targets=$(node -e 'const b = require("./plugin.json").decky_reloaded?.backend ?? {};
    for (const [cpu, path] of Object.entries(b)) console.log(cpu, path)')
[ -n "$targets" ] || { echo "FAIL: plugin.json has no decky_reloaded.backend"; exit 1; }

# where cargo builds: backend/target, unless CARGO_TARGET_DIR or a cargo config says otherwise
built=$(cd backend && cargo metadata --format-version 1 --no-deps --locked \
    | node -e 'console.log(JSON.parse(require("fs").readFileSync(0, "utf8")).target_directory)')

while read -r cpu path; do
    case "$cpu" in
        x86_64) machine=62 ;;
        aarch64) machine=183 ;;
        *) echo "FAIL: unknown processor in plugin.json: $cpu"; exit 1 ;;
    esac
    (cd backend && cargo build --release --locked -q --target "$cpu-unknown-linux-musl" -p backend)
    mkdir -p "$(dirname "$path")"
    cp "$built/$cpu-unknown-linux-musl/release/backend" "$path"
    # ELF magic, then e_machine (little-endian u16 at byte 18)
    [ "$(head -c 4 "$path" | od -An -c | tr -d ' ')" = '177ELF' ] || { echo "FAIL: $path is not an ELF program"; exit 1; }
    [ "$(od -An -tu2 -j18 -N2 "$path" | tr -d ' ')" = "$machine" ] || { echo "FAIL: $path is not for $cpu"; exit 1; }
    echo "$path ($cpu, $(wc -c < "$path") bytes)"
done <<< "$targets"
