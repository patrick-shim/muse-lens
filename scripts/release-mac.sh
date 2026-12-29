#!/bin/bash
# Tests and packages the app on an Apple Silicon Mac, without GitHub Actions.
#   bash scripts/release-mac.sh test|package <new folder in the home folder>
# Works in that folder, in this checkout and in temporary folders. It never starts an installed
# app, reads the data of one, writes to /Applications or opens Instagram. Some tests show a
# window for a moment. A failed step does not stop the ones that follow.
set -uo pipefail
umask 077
repo=$(cd "$(dirname "$0")/.." && pwd -P)
mode=${1:-}; work=${2:-}
[[ $mode == test || $mode == package ]] && [[ $work == "$HOME"/?* && ! -e $work ]] || { sed -n '2,6p' "$0"; exit 2; }
[[ $(uname -sm) == 'Darwin arm64' ]] || { echo 'Needs an Apple Silicon Mac.'; exit 2; }
for tool in node cargo rustup cmake ninja xcrun git; do command -v $tool >/dev/null || { echo "Missing: $tool"; exit 2; }; done
[[ $(node --version) == v2[4-9].* ]] || { echo 'Needs Node.js 24.'; exit 2; }
[[ -z $(git -C "$repo" status --porcelain) ]] || { echo 'This checkout has changes.'; exit 2; }
mkdir -p "$work/logs"; work=$(cd "$work" && pwd -P)
export CARGO_TARGET_DIR="$work/cargo"
TMPDIR="$(cd "${TMPDIR:-/tmp}" && pwd -P)/"; export TMPDIR
clients="$repo/clients"
product=$(node -p "require('$repo/release.json').name") || exit 2
contents="$work/native/package/$product-darwin-arm64/$product.app/Contents"
failed=()
step() {
    local name=$1; shift
    local log="$work/logs/${name// /-}.log" began=$SECONDS
    if (set -euo pipefail; "$@") >"$log" 2>&1; then echo "ok      $name ($((SECONDS-began)) s)"
    else echo "FAILED  $name ($((SECONDS-began)) s) $log"; failed+=("$name"); fi
}
# `set -e` does not count inside a function that `if` calls, so every line says so itself.
modules() { cd "$1" && npm ci --ignore-scripts --no-fund --no-audit && node node_modules/electron/install.js; }
engine() { cd "$clients/engine" && cargo +1.90.0 "$@"; }
commands() { cd "$repo/server" && cargo +1.90.0 "$@"; }
captions() { cd "$clients/caption-engine" && cargo +1.90.0 "$@"; }
app() { cd "$clients/desktop" && MUSELENS_CAPTION_WORKER="$CARGO_TARGET_DIR/debug/muselens-captions" npm test && MUSELENS_HELPERS="$CARGO_TARGET_DIR/debug" node tests/real.mjs && node tests/starting.mjs && node tests/moving.mjs && MUSELENS_HELPERS="$CARGO_TARGET_DIR/debug" node tests/moving.mjs; }
# Everything the app can do, asked of the running app without its window.
without_window() { cd "$clients/desktop" && MUSELENS_HELPERS="$CARGO_TARGET_DIR/debug" node tests/command-line.mjs "$CARGO_TARGET_DIR/debug/muselens"; }
hidden() { cd "$clients/desktop" && node tests/hidden.mjs && node tests/presence.mjs; }
native() { mkdir -m 700 "$work/native" && cd "$clients/mac" && bash Scripts/build-apple-silicon.sh "$work/native"; }
processor() { mkdir -m 700 "$work/$1" && cd "$clients/mac" && node Tests/native-processing.mjs "$contents/Helpers/muselens-processor" "$work/$1" "$1" "$contents/Resources/processing"; }
bundle() {
    cd "$clients/desktop" && node scripts/build.mjs --platform mac &&
        cd "$clients/mac/DesktopClient" && node scripts/package.mjs "$work/native" --personal
}
image() {
    local version
    version=$(node -p "require('$repo/release.json').client.version") && mkdir "$work/disk" "$work/setup" &&
        ditto "${contents%/Contents}" "$work/disk/$product.app" && ln -s /Applications "$work/disk/Applications" &&
        hdiutil create -volname "$product" -srcfolder "$work/disk" -fs HFS+ -format UDZO "$work/setup/$product-$version-mac-arm64.dmg"
}
# From the image itself, without installing it.
look() {
    local mount="$work/mount" status=0
    mkdir "$mount" && hdiutil attach "$work"/setup/*.dmg -nobrowse -readonly -mountpoint "$mount" || return 1
    { codesign --verify --deep --strict "$mount/$product.app" &&
        "$mount/$product.app/Contents/Helpers/muselens" --version &&
        "$mount/$product.app/Contents/Helpers/muselens" licenses >/dev/null &&
        echo '{"v":1,"type":"request","id":1,"generation":0,"op":"processing_readiness","args":{},"timeout":120}' |
        env -i "$mount/$product.app/Contents/Helpers/muselens-processor" --resources "$mount/$product.app/Contents/Resources/processing" | grep '"ok":true'; } || status=1
    hdiutil detach "$mount" || status=1
    return $status
}
echo "$(git -C "$repo" rev-parse HEAD), $mode, $work"
step 'release number' node "$repo/scripts/release.mjs"
step 'rust' rustup toolchain install 1.90.0 --profile minimal -c rustfmt -c clippy --no-self-update
step 'packages of the packager' modules "$clients/mac/DesktopClient"
step 'packages of the app' modules "$clients/desktop"
if [[ $mode == test ]]; then
    step 'engine format' engine fmt -- --check
    step 'engine lint' engine clippy --locked --all-targets -- -D warnings
    step 'engine tests' engine test --locked --no-fail-fast
    step 'engine programs' engine build --locked --bins
    step 'captions format' captions fmt -- --check
    step 'captions lint' captions clippy --locked --all-targets --all-features -- -D warnings
    step 'captions tests' captions test --locked --all-features --no-fail-fast
    step 'command line lint' commands clippy --locked -p muselens-cli -p muselens-logs --all-targets -- -D warnings
    step 'command line tests' commands test --locked -p muselens-cli -p muselens-logs --no-fail-fast
    step 'command line program' commands build --locked -p muselens-cli --bin muselens
    step 'app' app
    step 'app without its window' without_window
    step 'window out of sight' hidden
else
    # build-apple-silicon.sh chooses its own folder for Cargo.
    unset CARGO_TARGET_DIR
    step 'engine and processor' native
    step 'app' bundle
    for group in inference integrity protocol; do step "processor $group" processor $group; done
    step 'disk image' image
    step 'look into the image' look
    ls -l "$work"/setup/*.dmg && shasum -a 256 "$work"/setup/*.dmg
fi
(( ${#failed[@]} == 0 )) && echo 'ALL OK' || { printf 'FAILED: %s\n' "${failed[@]}"; exit 1; }
