#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
#
# Makes a plugin use a checkout of DeckyKit-RS instead of the tag it pins, to try the plugin on a version that is not
# tagged yet (.github/workflows/plugins.yml). Run in the plugin, after npm ci:
#   use-checkout.sh <DeckyKit-RS checkout>
# Changes backend/Cargo.toml, backend/Cargo.lock and node_modules: only for a checkout that is thrown away.
set -euo pipefail
kit=$(cd "$1" && pwd)
[ -f "$kit/crates/dk/Cargo.toml" ] || { echo "$kit is no DeckyKit-RS checkout" >&2; exit 1; }
package=node_modules/@rayek/deckykit
[ -d "$package" ] || { echo "no $package: run npm ci in the plugin first" >&2; exit 1; }

# a copy, not a link: the build scripts find the plugin's node_modules from where they are
rm -rf "$package"
mkdir -p "$package"
git -C "$kit" archive HEAD | tar -x -C "$package"

# the dependency itself, not [patch]: a plugin asks for the exact version of its tag
sed -i -E "s#^(deckykit = \{) git = \"https://github.com/Rayekkk/DeckyKit-RS\", tag = \"[^\"]+\", version = \"[^\"]+\"#\1 path = \"$kit/crates/dk\"#" \
    backend/Cargo.toml
if grep -q 'Rayekkk/DeckyKit-RS", tag' backend/Cargo.toml; then
    echo "backend/Cargo.toml still asks for a tag: its deckykit line has another form" >&2
    exit 1
fi
cargo update --manifest-path backend/Cargo.toml --workspace # the lock follows; the other crates stay as they are
