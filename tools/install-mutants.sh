#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
#
# cargo-mutants' release binary on a GitHub runner, pinned by MUTANTS_VERSION and MUTANTS_SHA256 (mutants.yml).
set -euo pipefail
dir=$RUNNER_TEMP/cargo-mutants
mkdir "$dir"
cd "$dir"
curl -fsSL --retry 3 -o mutants.tar.gz \
    "https://github.com/sourcefrog/cargo-mutants/releases/download/v$MUTANTS_VERSION/cargo-mutants-x86_64-unknown-linux-gnu.tar.gz"
echo "$MUTANTS_SHA256  mutants.tar.gz" | sha256sum -c
tar -xzf mutants.tar.gz
program=$(find "$dir" -name cargo-mutants -type f)
[ -x "$program" ] || { echo "no cargo-mutants in the archive" >&2; exit 1; }
dirname "$program" >> "$GITHUB_PATH"
