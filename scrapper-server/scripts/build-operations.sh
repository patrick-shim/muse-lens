#!/usr/bin/env bash
set -Eeuo pipefail
PROJECT_ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P)"
[[ "$(uname -s)" == Linux ]] || { printf 'Build operations on the Linux Docker host.\n' >&2; exit 1; }
command -v docker >/dev/null || { printf 'Docker is required.\n' >&2; exit 1; }
umask 077
mkdir -p -- "${PROJECT_ROOT}/bin"
[[ -d "${PROJECT_ROOT}/bin" && ! -L "${PROJECT_ROOT}/bin" && "$(stat -c %u -- "${PROJECT_ROOT}/bin")" == "$(id -u)" ]] || {
    printf 'Refusing an unsafe binary directory.\n' >&2
    exit 1
}
chmod 700 -- "${PROJECT_ROOT}/bin"
for executable in scrapper-ops scrapper-caption-source; do
    [[ ! -L "${PROJECT_ROOT}/bin/$executable" ]] || { printf 'Refusing a symlinked executable.\n' >&2; exit 1; }
done
BUILD_DIRECTORY="$(mktemp -d "${PROJECT_ROOT}/bin/.build-XXXXXXXX")"
trap 'rm -rf -- "${BUILD_DIRECTORY}"' EXIT
docker build --file "${PROJECT_ROOT}/Dockerfile" --target compact-operations \
    --output "type=local,dest=${BUILD_DIRECTORY}" "${PROJECT_ROOT}"
for executable in scrapper-ops scrapper-caption-source; do
    [[ -f "${BUILD_DIRECTORY}/$executable" && ! -L "${BUILD_DIRECTORY}/$executable" ]] || { printf 'The compact build did not produce its executables.\n' >&2; exit 1; }
done
for executable in scrapper-ops scrapper-caption-source; do
    chmod 700 -- "${BUILD_DIRECTORY}/$executable"
    mv -fT -- "${BUILD_DIRECTORY}/$executable" "${PROJECT_ROOT}/bin/$executable"
done
