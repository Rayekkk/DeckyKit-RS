#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
#
# cargo-deny's release binary on a GitHub runner, pinned by SHA-256, in $RUNNER_TEMP/deny. The version is the one of
# plugin-checks.yml, which a plugin calls without a checkout of this repository.
set -euo pipefail
version=0.22.3
sha256=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c
name=cargo-deny-$version-x86_64-unknown-linux-musl
mkdir "$RUNNER_TEMP/deny"
cd "$RUNNER_TEMP/deny"
curl -fsSL --retry 3 -o deny.tar.gz "https://github.com/EmbarkStudios/cargo-deny/releases/download/$version/$name.tar.gz"
echo "$sha256  deny.tar.gz" | sha256sum -c
tar -xzf deny.tar.gz --strip-components=1
