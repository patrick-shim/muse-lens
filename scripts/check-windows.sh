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
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-${TMPDIR:-/tmp}/scrapper-check-windows}
failed=()
step() {
    local name=$1 folder=$2; shift 2
    if (cd "$repo/$folder" && "$@"); then echo "ok      $name"
    else echo "FAILED  $name"; failed+=("$name"); fi
}
lint() { cargo +1.90.0 clippy --quiet --locked --all-targets --target $target "$@" -- -D warnings; }
modules() { [[ -d node_modules ]] || npm ci --ignore-scripts --no-fund --no-audit; }
step 'engine' scrapper-clients/engine lint
step 'captions' scrapper-clients/caption-engine lint --all-features
# It comes with the command line (0.00.13).
[[ ! -d $repo/scrapper-server/crates/cli ]] || step 'command line' scrapper-server lint -p scrapper-cli
step 'packages of the app' scrapper-clients/desktop modules
step 'types of the app' scrapper-clients/desktop npx tsc --noEmit
# The programs of both systems, so the one built last is the one of this system again.
step 'app for Windows' scrapper-clients/desktop node scripts/build.mjs --platform windows
step 'app for macOS' scrapper-clients/desktop node scripts/build.mjs --platform mac
(( ${#failed[@]} == 0 )) && echo 'ALL OK' || { printf 'FAILED: %s\n' "${failed[@]}"; exit 1; }
