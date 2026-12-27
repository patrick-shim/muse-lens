#!/usr/bin/env bash
# Native operations owns validation and mutation ordering; this only locates its executable.
SCRIPT_DIR="$(CDPATH='' cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)"
PROJECT_ROOT="$(CDPATH='' cd -- "${SCRIPT_DIR}/.." && pwd -P)"
OPS_BINARY="${PROJECT_ROOT}/bin/scrapper-ops"
[[ -x "${OPS_BINARY}" && ! -L "${OPS_BINARY}" ]] || {
    printf 'Build the native operations executable with ./scripts/build-operations.sh first.\n' >&2
    exit 1
}
exec "${OPS_BINARY}" --project-root "${PROJECT_ROOT}" "$@"
