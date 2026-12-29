#!/bin/bash
# Says which commit this code is, for --version. Ends with -dirty when something changed since.
#   bash scripts/commit.sh
set -euo pipefail
[[ $# == 0 ]] || { sed -n '2,3p' "$0"; exit 2; }
cd "$(dirname "$0")/.."
# An archive has it written there. It may lie in the checkout of something else.
if grep -qxE '[0-9a-f]{40}' COMMIT; then cat COMMIT; else git describe --always --abbrev=40 --exclude '*' --dirty; fi
