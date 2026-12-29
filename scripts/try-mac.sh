#!/bin/bash
# Try the app of this checkout on your own Apple Silicon Mac, before anything is published.
#   bash scripts/try-mac.sh          build it, put it into Applications and start it, minimized
#   bash scripts/try-mac.sh back     the published app again, with the data from before the last version
# Takes the checkout as it is. A change needs a build of its own first (VERSIONS.md). Only the first build is long:
# everything compiled stays in ~/muselens-try. The app says 개발 beside its version. It works
# with the real server, account and photos. A change that needs a newer server cannot be tried
# like this. Work that runs is stopped safely first and goes on afterwards. The next published
# version replaces it as it would replace the published app. macOS may ask once more whether the
# app may use the local network.
set -euo pipefail
umask 077
repo=$(cd "$(dirname "$0")/.." && pwd -P)
mode=${1:-build}
[[ $# -le 1 && ( $mode == build || $mode == back ) ]] || { sed -n '2,11p' "$0"; exit 2; }
stop() { echo "$*" >&2; exit 1; }
[[ $(uname -sm) == 'Darwin arm64' ]] || stop 'Needs an Apple Silicon Mac.'
product=$(sed -n 's/^  "name": "\(.*\)",$/\1/p' "$repo/release.json")
app="/Applications/$product.app"; data="$HOME/Library/Application Support/$product"
work="$HOME/muselens-try"; published="$work/published/$product.app"
[[ -d $app ]] || stop "Install $product first."
[[ -d $data ]] || stop "Open $product once first."
# The app installs an update by itself when nobody uses the computer, also while this builds.
settled() {
    [[ ! -e $data-updates/trial.json ]] && ! pgrep -qf "$product-updates/muselens-update" ||
        stop 'An update is being installed. Try again in a few minutes.'
}
settled
value() { plutil -extract "$2" raw -o - "$1/Contents/Info.plist"; }
trial() { [[ $(value "$app" CFBundleShortVersionString) == *-trial ]]; }
# The app itself makes this copy, whole or not at all, at the first start of another version.
# Once a version works, the app keeps only the copy that it made itself. Before that the oldest comes first.
copies() { find "$(dirname "$data")" -maxdepth 1 -name "$product-before-*-trial" -type d | sort -V; }

# Everything that can fail comes before the installed app and its data are touched. Two lines, as
# `set -e` does not see a failure before `&&`.
whole_copy() {
    rm -rf "$2"
    ditto "$1" "$2"
    codesign --verify --deep --strict "$2"
}
new="/Applications/.$product.app.new" old="/Applications/.$product.app.old"
quit() {
    pgrep -xq "$product" || { settled; return 0; }
    echo "Closing $product"
    "$app/Contents/Helpers/muselens" app quit
    # It answers a moment before its process is gone, and macOS would not open it a second time.
    for _ in {1..60}; do pgrep -xq "$product" || { settled; return 0; }; sleep 1; done
    stop "$product does not end."
}
# The new one lies beside it already, so its place is empty for a moment only.
swap() {
    rm -rf "$old"
    mv "$app" "$old"
    mv "$new" "$app" || { mv "$old" "$app"; stop 'The app could not be replaced.'; }
    rm -rf "$old"
}
start() {
    local state
    open -n -g "$app" --args --hidden
    echo 'Waiting for the server. Allow the local network if macOS asks.'
    for _ in {1..150}; do
        sleep 2
        state=$("$app/Contents/Helpers/muselens" app status --json 2>/dev/null | tr -d ' \n') || continue
        [[ $state != *'"connection":"connected"'* ]] || { echo "$1"; return; }
    done
    stop "The app has not reached the server after 5 minutes. $2"
}

if [[ $mode == back ]]; then
    trial || stop "$app is a published version already."
    [[ -d $published ]] || stop "Missing: $published"
    whole_copy "$published" "$new"
    quit
    copy=$(copies | head -1)
    if [[ -d $copy ]]; then
        rm -rf "$data-tried"
        mv "$data" "$data-tried"
        mv "$copy" "$data" || { mv "$data-tried" "$data"; stop 'The data could not be put back.'; }
        # Of trials of a later version. They hold what an earlier one changed.
        copies | while read -r copy; do rm -rf "$copy"; done
        echo "What the tried app made of the data is kept in $data-tried"
    fi
    swap
    start "$product $(value "$app" CFBundleShortVersionString) is back." 'Look at the app.'
    exit
fi

for tool in node cargo rustup cmake ninja xcrun rsync; do command -v $tool >/dev/null || stop "Missing: $tool"; done
[[ $(node --version) == v2[4-9].* ]] || stop 'Needs Node.js 24.'
# Other code has another number, or nobody sees that it is another app.
node "$repo/scripts/release.mjs" --used client >/dev/null || stop 'The versions do not fit. Nothing was changed.'
kept=$(bash "$repo/scripts/keep-code.sh" make client) || echo 'The code of this app cannot be kept on the NAS.' >&2
began=$SECONDS
mkdir -p "$work/build" && chmod 700 "$work" "$work/build"
work=$(cd "$work" && pwd -P); source="$work/source"; build="$work/build"
said() {
    echo "$1"; shift
    "$@" >"$work/last.log" 2>&1 || { tail -30 "$work/last.log"; stop "Failed. All of it: $work/last.log"; }
}
# A copy, as the version in it is another one. What release.mjs writes there whole stays when it
# is the same, or all of Rust would be compiled again.
rsync -a --delete --exclude /.git --exclude node_modules --exclude target \
    --exclude /clients/desktop/out \
    --exclude /server/crates/core/src/base/product.rs --exclude /ui/src/base/product.ts \
    --exclude /clients/desktop/src/shared/release.ts \
    "$repo/" "$source/"
node "$source/scripts/release.mjs" --trial
modules() {
    cd "$1"
    cmp -s package-lock.json node_modules/.lock-of-try && return
    npm ci --ignore-scripts --no-fund --no-audit && node node_modules/electron/install.js &&
        cp package-lock.json node_modules/.lock-of-try
}
# Not the commit: with another one all of Rust would be compiled again.
export MUSELENS_COMMIT=trial CARGO_INCREMENTAL=1 CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
rm -rf "$build/worker-arm64" "$build/package-source" "$build/package"
said 'Rust 1.90.0' rustup toolchain install 1.90.0 --profile minimal --no-self-update
said 'Packages of the app' modules "$source/clients/desktop"
said 'Packages of the packager' modules "$source/clients/mac/DesktopClient"
said 'Engine and image processor' bash "$source/clients/mac/Scripts/build-apple-silicon.sh" "$build"
cd "$source/clients/desktop"
said 'Types' npm run check
said 'Screens' node scripts/build.mjs --platform mac
cd "$source/clients/mac/DesktopClient"
said 'App' node scripts/package.mjs "$build" --personal
echo "Built in $((SECONDS-began)) s"

settled
if ! trial; then
    # What an earlier trial left belongs to an older published version.
    copies | while read -r copy; do rm -rf "$copy"; done
    mkdir -p "$work/published"
    whole_copy "$app" "$published"
fi
whole_copy "$build/package/$product-darwin-arm64/$product.app" "$new"
quit
swap
back='To go back: bash scripts/try-mac.sh back'
start "$product $(value "$app" CFBundleShortVersionString), build $(value "$app" CFBundleVersion), runs. $back" "$back"
# What the screen shows, asked from the app itself.
node "$repo/scripts/in-use.mjs" "$app/Contents/Helpers/muselens" || stop "Another app than the one of this checkout runs. $back"
# What does not work yet is said here, and the app stays.
"$app/Contents/Helpers/muselens" app report || true
# The app runs, whether the NAS answers or not.
[[ -z $kept ]] || bash "$repo/scripts/keep-code.sh" bring client "$kept" || true
