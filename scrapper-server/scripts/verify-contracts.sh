#!/usr/bin/env bash
set -Eeuo pipefail
source "$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)/lib/run.sh" verify-contracts "$@"
