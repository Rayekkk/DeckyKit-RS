#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
#
# One machine's part of the mutation tests of .github/workflows/mutants.yml. Run in a checkout of a plugin (its Rust is
# in backend/) or of DeckyKit-RS:
#   mutants.sh list                the mutants in scope, one per line
#   mutants.sh run <i> <n> <out>   part i of n (from 0), results in <out>/mutants.out
# Scope: SINCE=<commit> takes the code changed since then, otherwise FILES="src/a.rs src/b/*.rs" (paths from the Rust
# workspace). Exits 0 when every mutant of the part was tested, also when some survived: that is for the reader.
# A part first runs the tests three times without a mutant, 20 minutes at most each, and ends at the first failure: a test
# that fails now and then would count mutants as caught.
set -euo pipefail
repo=$PWD
rust=backend
[ -f backend/Cargo.toml ] || rust=.
tmp=$(mktemp -d)
# A test that was killed may leave a folder it had locked; cleaning up never changes the result of the part.
trap 'chmod -R u+rwX "$tmp" || true; rm -rf "$tmp" || true' EXIT

# --workspace: without it a file of another crate matches nothing, silently. Not in test helpers: cargo-mutants skips
# #[cfg(test)], but not a `cfg(all(test, unix))` module in its own file.
pick=(--workspace -e '**/*tests.rs' -e '**/tests/**')
if [ -n "${SINCE:-}" ]; then
    relative=()
    [ "$rust" = . ] || relative=("--relative=$rust")
    git diff -U0 "${relative[@]}" "$SINCE..HEAD" -- '*.rs' > "$tmp/scope.diff"
    pick+=(--in-diff "$tmp/scope.diff")
elif [ -n "${FILES:-}" ]; then
    read -ra files <<<"$FILES"
    for file in "${files[@]}"; do pick+=(-f "$file"); done
else
    echo "no scope: set SINCE or FILES" >&2
    exit 1
fi

case "${1:-}" in
list)
    cd "$rust"
    cargo mutants --list --colors never "${pick[@]}"
    ;;
run)
    mkdir -p "$4"
    out=$(cd "$4" && pwd)
    # cargo-mutants copies the Rust workspace alone into $TMPDIR/<copy>/, and a backend reads ../package.json and
    # ../plugin.json at build time: links to everything beside it make those paths work in each copy.
    mkdir "$tmp/copies"
    ln -s "$repo"/* "$tmp/copies/"
    cd "$rust"
    # A mutant that makes a loop endless fills the machine's memory, and GitHub then stops the machine with the results of
    # its whole part. With 4 GiB at most its test fails instead. The limit counts reserved addresses, and glibc's malloc
    # reserves 64 MiB for each arena, up to 8 arenas a core: with two of them the tests alone stay well below it.
    export MALLOC_ARENA_MAX=2
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER='prlimit --as=4294967296'
    # Built first, so the limit of a run is for the tests alone: one that hangs must not hold the machine for hours.
    CARGO_TARGET_DIR="$tmp/unchanged" cargo test --workspace --locked --no-run
    for run in 1 2 3; do
        CARGO_TARGET_DIR="$tmp/unchanged" timeout -k 10 "${TEST_LIMIT:-1200}" cargo test --workspace --locked ||
            { echo "::error::the tests fail without a mutant (run $run of 3)" >&2; exit 4; }
    done
    rm -rf "$tmp/unchanged" # the disk is needed for the copies
    code=0
    TMPDIR="$tmp/copies" cargo mutants "${pick[@]}" --shard "$2/$3" --sharding round-robin \
        -j "${JOBS:-$(nproc)}" --timeout 300 --colors never -o "$out" || code=$?
    case $code in 0 | 2 | 3) ;; *) exit "$code" ;; esac # 2: some survived, 3: some timed out
    ;;
*)
    echo "usage: mutants.sh list | run <i> <n> <out>" >&2
    exit 1
    ;;
esac
