#!/bin/bash
# Builds muselens-soak-server in a cloud session. Elsewhere the plain build in README.md is enough.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P)
context=$(mktemp -d)
trap 'rm -rf -- "$context"' EXIT
cp "$here/Dockerfile" "$context"
cp "${SSL_CERT_FILE:?the certificates of the proxy}" "$context/ca.crt"
through=(--network host --build-arg HTTPS_PROXY --build-arg "https_proxy=${HTTPS_PROXY:-}")
for base in run rust caddy; do docker build -q "${through[@]}" --target "$base" -t "soakbase-$base" "$context"; done
docker build "${through[@]}" --build-arg RUST_IMAGE=soakbase-rust --build-arg RUNTIME_IMAGE=soakbase-run \
    --build-arg CADDY_IMAGE=soakbase-caddy --target unified -t "${MUSELENS_SOAK_IMAGE:-muselens-soak-server}" "$here/../../../server"
