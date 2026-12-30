#!/usr/bin/env bash
# Before an app or a server is put into use: a short collection with the app in use and the server
# of this checkout, one with the app of this checkout and the server in use, and an update of the
# server in the middle of a collection, and back. What each side may say to the other is only proven by both.
#   bash tests/soak/mixed.sh --server 195 --app 188    # the builds in use, or commits
# Each version is built once and kept in MUSELENS_MIXED (~/.cache/muselens-mixed), and the
# collections take a few minutes. Linux: xvfb-run is used by itself.
set -euo pipefail
cd "$(dirname "$0")/../.."
stop() { echo "$*" >&2; exit 1; }
server='' app=''
while (($#)); do
    case $1 in
        --server) server=${2:?} ;;
        --app) app=${2:?} ;;
        *) stop "Unknown: $1" ;;
    esac
    shift 2
done
[[ -n $server && -n $app ]] || stop 'Which are in use? --server BUILD --app BUILD. The server says its build at /healthz, the app in `muselens app status`.'
[[ -z $(git status --porcelain -- clients server ui) ]] || stop 'Commit first. The versions are kept by their commits.'
source tests/soak/versions.sh

collects() { # what, commit of the app, commit of the server, more
    local what=$1 one=$2 other=$3 began=$SECONDS suffix='' screen=()
    shift 3
    [[ $(uname -s) != MINGW* ]] || suffix=.exe
    [[ $(uname -s) != Linux || -n ${DISPLAY:-} ]] || screen=(xvfb-run -a)
    if ${screen[@]+"${screen[@]}"} node tests/soak/run.mjs --clients "$kept/$one/clients" \
        --engine "$kept/$one/built/muselens-engine$suffix" --muselens "$kept/$one/built/muselens$suffix" \
        --image "muselens-soak-mixed:$other" --source "$kept/$other" "$@" >"$kept/last.log" 2>&1; then
        echo "ok      $what ($((SECONDS - began))s)"
    else
        cp "$kept/last.log" "$kept/failed.log"
        grep -m 5 'FAILED' "$kept/failed.log" || tail -5 "$kept/failed.log"
        stop "FAILED  $what: $kept/failed.log"
    fi
}

now=$(commit HEAD) server=$(commit "$server") app=$(commit "$app")
echo "In use: server $server, app $app. Next: $now"
image "$now"; image "$server"; suite "$now"; suite "$app"
collects 'the app in use with the next server' "$app" "$now" --patience 120 --scenarios collect,stop
collects 'the next app with the server in use' "$now" "$server" --patience 120 --scenarios collect,stop
collects 'the app in use while its server is updated' "$app" "$server" --next-image "muselens-soak-mixed:$now" --next-source "$kept/$now" --scenarios updated-server
collects 'the next app while its server goes back' "$now" "$now" --next-image "muselens-soak-mixed:$server" --next-source "$kept/$server" --scenarios updated-server
keep_only "$now" "$server" "$app"
echo 'ALL OK'
