#!/bin/bash
# Looks from Linux whether the Windows app still compiles, in about a minute after the first time.
#   bash scripts/check-windows.sh
# Run it before every pull request that touches the clients or the command line. It runs nothing
# of the app: scripts/release-windows.ps1 does that on a Windows PC.
# Needs Node.js, rustup and, once: apt-get install mingw-w64
set -uo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd -P)
target=x86_64-pc-windows-gnu
command -v x86_64-w64-mingw32-gcc >/dev/null || { echo 'Missing: apt-get install mingw-w64'; exit 2; }
rustup toolchain install 1.90.0 --profile minimal -c rustfmt -c clippy -t $target --no-self-update >/dev/null 2>&1 ||
    { echo 'Missing: Rust 1.90.0 with its Windows target (rustup)'; exit 2; }
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-${TMPDIR:-/tmp}/muselens-check-windows}
# Another checkout may have used the folder since, and its newer results would count for this one.
rm -rf "$CARGO_TARGET_DIR/$target"/debug/.fingerprint/muselens-* "$CARGO_TARGET_DIR"/debug/.fingerprint/muselens-*
failed=()
step() {
    local name=$1 folder=$2; shift 2
    if (cd "$repo/$folder" && "$@"); then echo "ok      $name"
    else echo "FAILED  $name"; failed+=("$name"); fi
}
lint() { cargo +1.90.0 clippy --quiet --locked --all-targets --target $target "$@" -- -D warnings; }
# Again too when the packages here are not those of the lock file.
modules() { npm ls >/dev/null 2>&1 || npm ci --ignore-scripts --no-fund --no-audit; }
# Windows and the programs beside the app do not all take a / inside a name: join each part alone.
paths() {
    ! grep -rnE '\bjoin\("[^"]*/[^"]*"\)' clients/*/src server/crates/{cli,core,logs}/src --include='*.rs' |
        grep -vE '/tests\.rs:|/unix\.rs:|origin\.join|join\("/"\)'
}
step "tidy code" . node scripts/tidy.mjs
step 'names of files' . paths
step 'names and versions' . node scripts/release.mjs
# What the server and its clients say to each other is written down once more, by hand or by a
# program. This also finds a hash that was forgotten.
step 'contracts of the server' server cargo +1.90.0 run --quiet --locked -p muselens-contract-gen -- --check
step 'engine' clients/engine lint
step 'captions' clients/caption-engine lint --all-features
# It comes with the command line (0.00.13).
[[ ! -d $repo/server/crates/cli ]] || step 'command line' server lint -p muselens-cli
step 'packages of the app' clients/desktop modules
step 'types of the app' clients/desktop npm run check
# The programs of both systems, so the one built last is the one of this system again.
step 'app for Windows' clients/desktop node scripts/build.mjs --platform windows
step 'app for macOS' clients/desktop node scripts/build.mjs --platform mac
(( ${#failed[@]} == 0 )) && echo 'ALL OK' || { printf 'FAILED: %s\n' "${failed[@]}"; exit 1; }
