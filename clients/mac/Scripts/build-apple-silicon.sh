#!/bin/bash
# Build the native components of the personal Apple Silicon app.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
[[ $# == 1 && "$1" == /* && -d "$1" && ! -L "$1" ]] || exit 1
B=$(cd "$1" && pwd -P)
[[ "$B" == "$1" && $(stat -f '%u:%Lp' "$B") == "$(id -u):700" ]] || exit 1
[[ $(uname -s) == Darwin && $(uname -m) == arm64 ]] || exit 1
export MACOSX_DEPLOYMENT_TARGET=14.0 CARGO_INCREMENTAL=${CARGO_INCREMENTAL:-0}
CARGO_ENCODED_RUSTFLAGS=$(node ../../scripts/build-paths.mjs flags "$B")
export CARGO_ENCODED_RUSTFLAGS
export CARGO_TARGET_DIR="$B/cargo-client"
# What --version tells.
MUSELENS_COMMIT=${MUSELENS_COMMIT:-$(git describe --always --abbrev=40 --exclude '*' --dirty)}
export MUSELENS_COMMIT
cargo +1.90.0 build --release --locked --manifest-path ../engine/Cargo.toml \
  --target aarch64-apple-darwin --bin muselens-engine --bin muselens-captions
cargo +1.90.0 build --release --locked --manifest-path ../../server/Cargo.toml \
  --target aarch64-apple-darwin -p muselens-cli --bin muselens
D="$B/deps-arm64"
[[ -d "$D" ]] || mkdir "$D"
mkdir "$B/worker-arm64"
bash Scripts/prepare-native-dependencies.sh "$D"
ORT_ROOT="$D/source/onnxruntime-osx-arm64-1.31.1" CODEC_ROOT="$D" \
  bash NativeProcessing/build.sh "$B/worker-arm64"
