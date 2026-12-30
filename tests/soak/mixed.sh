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
export CARGO_INCREMENTAL=0
kept=${MUSELENS_MIXED:-$HOME/.cache/muselens-mixed}
mkdir -p "$kept"

# A number belongs to the commit that raised it. The two sides share one line of numbers.
commit() { # number or commit
    local found=$1 each
    if [[ $1 =~ ^[0-9]{1,5}$ ]]; then
        found=()
        for each in $(git log --full-history --format=%h -S "\"build\": $1," -- release.json); do
            # The other one is the commit that took the number away.
            ! git show "$each:release.json" | grep -q "\"build\": $1," || found+=("$each")
        done
        ((${#found[@]} == 1)) || stop "The build $1 belongs to ${#found[@]} commits, so say which one: ${found[*]:-none is known here}"
    fi
    git rev-parse --verify --quiet --short=12 "${found[0]}^{commit}" || stop "No such commit: $1"
}
tree() { # commit: its files, without a place in git
    [[ -d $kept/$1 ]] || {
        rm -rf "$kept/$1.part" && mkdir "$kept/$1.part"
        git archive "$1" | tar x -C "$kept/$1.part"
        mv "$kept/$1.part" "$kept/$1"
    }
}
image() { # commit
    tree "$1"
    docker image inspect "muselens-soak-mixed:$1" >/dev/null 2>&1 && return
    echo "The server of $1 is built."
    if [[ -f /root/.ccr/ca-bundle.crt ]]; then
        MUSELENS_SOAK_IMAGE=muselens-soak-mixed:$1 bash "$kept/$1/tests/soak/cloud/server-image.sh"
    else
        docker build -q --target unified -t "muselens-soak-mixed:$1" "$kept/$1/server"
    fi >"$kept/$1.log" 2>&1 || { tail -30 "$kept/$1.log"; stop 'The server cannot be built.'; }
}
suite() { # commit: its app, engine and commands
    [[ ! -f $kept/$1/built/ready ]] || return 0
    echo "The app of $1 is built."
    tree "$1"
    (
        cd "$kept/$1"
        platform=mac
        [[ $(uname -s) != MINGW* ]] || platform=windows
        # Both versions share what they have in common.
        (cd clients/engine && CARGO_TARGET_DIR=$kept/target-engine cargo +1.90.0 build --features soak)
        (cd server && CARGO_TARGET_DIR=$kept/target-server cargo +1.90.0 build -p muselens-cli)
        (cd clients/desktop && npm ci --no-audit --no-fund && node scripts/build.mjs --platform "$platform")
        mkdir -p built
        for name in muselens-engine muselens-captions soak-processor; do cp "$kept"/target-engine/debug/$name* built/; done
        cp "$kept"/target-server/debug/muselens{,.exe} built/ 2>/dev/null || [[ -f built/muselens ]]
        rm -f built/*.d built/*.pdb
        touch built/ready
    ) >"$kept/$1.log" 2>&1 || { tail -30 "$kept/$1.log"; stop 'The app cannot be built.'; }
}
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
# What is no longer in use goes, so that this does not grow.
for each in "$kept"/*/; do
    each=$(basename "$each")
    [[ $each == target-* || " $now $server $app " == *" $each "* ]] || rm -rf "${kept:?}/$each" "$kept/$each.log"
done
docker images muselens-soak-mixed --format '{{.Tag}}' | while read -r tag; do
    [[ " $now $server $app " == *" $tag "* ]] || docker rmi "muselens-soak-mixed:$tag" >/dev/null
done
echo 'ALL OK'
