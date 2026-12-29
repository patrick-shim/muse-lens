#!/usr/bin/env bash
# Type-checks the Rust programs of the Mac app on Linux, in about a minute. Nothing is linked or run:
# C sources of dependencies go through a stand-in compiler that writes empty files.
# On a Mac, the ordinary `cargo clippy` says the same.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
node "$root/scripts/tidy.mjs"
target=aarch64-apple-darwin
rustup toolchain install 1.90.0 --profile minimal -c clippy -t "$target" --no-self-update >/dev/null 2>&1 ||
  { echo "Missing: Rust 1.90.0 with its Mac target (rustup)"; exit 2; }

# A folder of its own, so that the empty files never reach a real build. The stand-ins stay in it:
# at a new place each time, the packages would be built again.
export CARGO_TARGET_DIR="$root/clients/engine/target/check-mac" SDKROOT=/
tools=$CARGO_TARGET_DIR/tools
mkdir -p "$tools"
cat > "$tools/cc" <<'CC'
#!/usr/bin/env bash
while [ $# -gt 0 ]; do
  if [ "$1" = -o ]; then : > "$2"; fi
  shift
done
CC
cat > "$tools/ar" <<'AR'
#!/usr/bin/env bash
for word in "$@"; do
  case "$word" in *.a) [ -e "$word" ] || printf '!<arch>\n' > "$word" ;; esac
done
AR
chmod +x "$tools/cc" "$tools/ar"

export CC_aarch64_apple_darwin="$tools/cc" CXX_aarch64_apple_darwin="$tools/cc"
export AR_aarch64_apple_darwin="$tools/ar" RANLIB_aarch64_apple_darwin=true
failed=0
lint() {
  local folder=$1
  shift
  (cd "$root/$folder" && cargo +1.90.0 clippy --quiet --locked --all-targets --target "$target" "$@" -- -D warnings) &&
    echo "ok      $folder" || { echo "FAILED  $folder"; failed=1; }
}
lint clients/engine
lint clients/caption-engine --all-features
lint server -p muselens-cli -p muselens-logs
[ "$failed" = 0 ] && echo "ALL OK" || exit 1
