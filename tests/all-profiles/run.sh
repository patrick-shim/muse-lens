#!/bin/bash
# Starts or goes on with every profile of a real backup, before a version is put into use.
# See README.md in this folder. Nothing of the database leaves the server, and the results have numbers for names.
#   bash tests/all-profiles/run.sh ACCOUNT@SERVER BACKUP.dump SERVER_COMMIT APP_COMMIT [IDS]
set -euo pipefail
[[ $# -ge 4 ]] || { sed -n '2,4p' "$0"; exit 2; }
to=$1 dump=$2 server=$3 app=$4 only=${5:-}
here=$(cd "$(dirname "$0")" && pwd) repo=$(cd "$(dirname "$0")/../.." && pwd) name=muselens-all-profiles
at=".cache/$name" out=${OUT:-$(mktemp -d)/results.jsonl}
there() { local what=$1; shift; ssh -n -o BatchMode=yes "$to" "EXTRA=${EXTRA:-30} LEFT=${LEFT:-80} SEED=${SEED:-1} CLOSED='${CLOSED:-}' bash ~/$at/test/there.sh $what $name $*"; }
ssh -n -o BatchMode=yes "$to" "[ ! -e ~/$at ]" || { echo "~/$at is there already: another test runs, or one was cut off. bash there.sh down $name removes it."; exit 1; }
ended() { local r=$?; if [[ $r != 0 && -n ${KEEP:-} ]]; then echo "Kept on the server, passwords and records too: bash ~/$at/test/there.sh down $name deletes it."; else there down || true; fi; exit $r; }
trap ended EXIT
ssh -n -o BatchMode=yes "$to" "umask 077; mkdir -p ~/$at/{test,app,server}"
COPYFILE_DISABLE=1 tar -C "$here" -cf - . | ssh "$to" "tar -xf - -C ~/$at/test"
git -C "$repo" archive "$app" | ssh "$to" "tar -xf - -C ~/$at/app"
git -C "$repo" archive "$server:server" | ssh "$to" "tar -xf - -C ~/$at/server"
echo "server $(git -C "$repo" rev-parse --short "$server"), app $(git -C "$repo" rev-parse --short "$app")"
there build; there restore "$(printf %q "$dump")"; there up "${SHARDS:-8}" "$only"
there wait "${MINUTES:-90}" > "$out"
echo "results: $out"
node "$here/report.mjs" "$out"
