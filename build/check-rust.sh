#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
#
# Every Rust check of a backend, the same in CI and on my PC: format, clippy -D warnings (Linux, and Windows
# when run there), the tests, the aarch64 build when plugin.json declares an aarch64 backend, cargo deny.
# Run from the plugin's root (its Rust is in backend/) or with the workspace folder as $1.
# - On Linux (CI, WSL with cargo): the tests run here; as root also the root-only ones (`--ignored owners`).
# - On Windows (Git Bash): tests on Windows, then the Linux tests built for musl and run in WSL, the root-only ones
#   as WSL's root (DeckyReloaded's scripts/dev/check-rust.sh does the same).
# Ends with "ALL OK" or "FAIL: ..." and exits non-zero on a failure.
set -uo pipefail
root="${1:-backend}"
[ -f "$root/Cargo.toml" ] || { echo "FAIL: no $root/Cargo.toml"; exit 1; }
cd "$root" || exit 1
musl=x86_64-unknown-linux-musl
failed=()
windows=0
# every silenced warning says why: #[allow(lint, reason = "…")]
lints=(-D warnings -D clippy::allow_attributes_without_reason)
case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) windows=1 ;; esac
# On Windows not in target/ of the repository: a program started from a folder with a low integrity label (the label
# comes from the folders above) may not write to the temp folder, and the tests fail. One folder for each workspace, not
# in AppData: Windows shows new folders there only to the app that made them when it is a packaged one, not to WSL.
if [ $windows = 1 ] && [ -z "${CARGO_TARGET_DIR:-}" ]; then
    CARGO_TARGET_DIR="$(cygpath -m "$HOME")/.cache/DeckyKit-RS/target/$(cksum <<<"$PWD" | cut -d' ' -f1)"
    export CARGO_TARGET_DIR
fi
# Half the disk space for each workspace; a panic still has its file and line. A release build has neither of them anyway.
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL-0}" CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG-line-tables-only}"

cargo fmt --all -- --check >/dev/null || failed+=("cargo fmt (run: cargo fmt --all in $root)")
cargo clippy --workspace --all-targets --locked -q --target $musl -- "${lints[@]}" || failed+=("clippy (Linux)")
[ $windows = 1 ] && { cargo clippy --workspace --all-targets --locked -q -- "${lints[@]}" || failed+=("clippy (Windows)"); }

# $1 is the exit code, $2 the output. Only the code tells of an error of cargo: a line "error: ..." may be the rest of a
# log line that another test's output broke in two. A result is needed too: when nothing ran there is none. <<<, not a
# pipe: with pipefail, grep -q closing the pipe early would turn a failure in a long output into a pass. A panic is its
# own line: a compiler warning may say "panicked".
panic="^thread '.* panicked at "
passed() { grep -E "test result|$panic" <<<"$2"; [ "$1" = 0 ] && grep -q "test result: ok" <<<"$2" && ! grep -qE "test result: FAILED|$panic" <<<"$2"; }
if [ $windows = 0 ]; then
    out=$(cargo test --workspace --locked 2>&1)
    passed $? "$out" || failed+=("tests (Linux)")
    if [ "$(id -u)" = 0 ]; then
        out=$(cargo test --workspace --locked -- --ignored owners 2>&1)
        passed $? "$out" || failed+=("owners (root)")
    elif command -v sudo >/dev/null && sudo -n true 2>/dev/null; then
        list=$(cargo test --workspace --locked --no-run --message-format=json 2>/dev/null \
            | grep -o '"executable":"[^"]*"' | sed -e 's/"executable":"//' -e 's/"$//' | grep -E -- '-[0-9a-f]{16}$')
        [ -n "$list" ] || failed+=("owners (root): no test binaries built")
        for t in $list; do
            out=$(sudo -n env UNPRIVILEGED_UID="$(id -u)" "$t" --ignored owners 2>&1)
            passed $? "$out" || failed+=("owners (root): $(basename "$t")")
        done
    fi
else
    out=$(cargo test --workspace --locked 2>&1)
    passed $? "$out" || failed+=("tests (Windows)")
    list=$(mktemp)
    cargo test --workspace --locked --target $musl --no-run --message-format=json 2>/dev/null \
        | grep -o '"executable":"[^"]*"' \
        | sed -e 's/"executable":"//' -e 's/"$//' -e 's#\\\\#/#g' -e 's#^\([A-Za-z]\):#/mnt/\L\1#' \
        | grep -E -- '-[0-9a-f]{16}$' > "$list"  # test harnesses only
    [ -s "$list" ] || failed+=("no Linux test binaries built")
    # deliberate: the script is expanded by the inner bash -c that receives it below, not here.
    # shellcheck disable=SC2016
    script='ok=0; while IFS= read -r t; do r=$("$t" 2>&1 | grep -E "test result|panicked"); echo "Linux $(basename "$t"): $r";
            echo "$r" | grep -q "test result: ok" || ok=1; done; exit $ok'
    MSYS_NO_PATHCONV=1 wsl.exe -e bash -c "$script" < "$list" || failed+=("tests (Linux, WSL)")
    user=$(MSYS_NO_PATHCONV=1 wsl.exe -e id -u | tr -d '\r')
    owners=$(MSYS_NO_PATHCONV=1 wsl.exe -u root -e env UNPRIVILEGED_UID="$user" \
        bash -c 'ok=0; while IFS= read -r t; do r=$("$t" --ignored owners 2>&1 | grep -E "test result|panicked");
                 echo "root $(basename "$t"): $r"; echo "$r" | grep -q "test result: ok" || ok=1; done; exit $ok' < "$list") \
        || failed+=("owners (root, WSL)")
    echo "$owners"
    rm -f "$list"
fi

# aarch64 only when the plugin ships it (plugin.json "decky_reloaded.backend"); DeckyKit's own crates always
manifest=../plugin.json
if [ ! -f "$manifest" ] || grep -q '"aarch64"' "$manifest"; then
    cargo build --workspace --locked --release -q --target aarch64-unknown-linux-musl || failed+=("build (aarch64)")
fi
if command -v cargo-deny >/dev/null; then
    grep -q "advisories ok, bans ok, licenses ok, sources ok" <<<"$(cargo deny --locked check 2>&1 | tail -1)" || failed+=("cargo deny")
else
    echo "cargo deny not installed: skipped (cargo install cargo-deny --locked; CI runs it)"
fi

if [ ${#failed[@]} = 0 ]; then echo "ALL OK"; else printf 'FAIL: %s\n' "${failed[@]}"; exit 1; fi
