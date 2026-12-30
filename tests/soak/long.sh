#!/usr/bin/env bash
# The long test before a version counts as finished: the app, the server and the database together for
# hours or days, with a made-up Instagram, and a short report at the end (report.md, in Korean).
#   bash tests/soak/long.sh --hours 7                       # what this checkout has
#   bash tests/soak/long.sh --hours 72 --from 248            # begins with that version and is updated to this one on the way
#   bash tests/soak/long.sh --hours 0.5 --from HEAD~1       # a rehearsal
# --from takes a build or a commit, and so does --to, if it is not this checkout. --report FOLDER is another place
# for the report, --seed N the same order again.
# It may go on beside other work, but not beside a second one. A file named `stop` in the folder
# of the report ends it after the present turn.
set -euo pipefail
cd "$(dirname "$0")/../.."
stop() { echo "$*" >&2; exit 1; }
hours='' from='' to=HEAD report='' more=()
while (($#)); do
    case $1 in
        --hours) hours=${2:?} ;;
        --from) from=${2:?} ;;
        --to) to=${2:?} ;;
        --report) report=${2:?} ;;
        --seed | --scenarios) more+=("$1" "${2:?}") ;;
        *) stop "Unknown: $1" ;;
    esac
    shift 2
done
[[ $hours =~ ^[0-9]+(\.[0-9]+)?$ ]] || stop 'How long? --hours 7'
[[ $to != HEAD || -z $(git status --porcelain -- clients server ui) ]] || stop 'Commit first. The versions are kept by their commits.'
source tests/soak/versions.sh
now=$(commit "$to") before=$(commit "${from:-$to}")
report=${report:-$kept/long-$(date +%Y%m%d-%H%M)}
free=$(df -Pk "$HOME" | awk 'NR == 2 { print int($4 / 1048576) }')
# About 0.2 GiB an hour for photos, and the two versions with what it takes to build them.
need=$(awk -v hours="$hours" 'BEGIN { print int(20 + hours / 5) }')
((free >= need)) || stop "It needs $need GiB of free disk, and there are $free."
echo "From $before to $now, for $hours hours."
# The test itself runs from this checkout and starts the app with its Electron.
[[ -d clients/desktop/node_modules/electron ]] || (cd clients/desktop && npm ci --no-audit --no-fund)
image "$before"; image "$now"; suite "$before"; suite "$now"
suffix='' around=()
[[ $(uname -s) != MINGW* ]] || suffix=.exe
[[ $(uname -s) != Linux || -n ${DISPLAY:-} ]] || around=(xvfb-run -a)
# A Mac that falls asleep would stop the test and not show anything of it.
[[ $(uname -s) != Darwin ]] || around=(caffeinate -ims)
mkdir -p "$report"
echo "The report: $report/report.md"
exec ${around[@]+"${around[@]}"} node tests/soak/run.mjs --hours "$hours" --report "$report" \
    --clients "$kept/$before/clients" --engine "$kept/$before/built/muselens-engine$suffix" --muselens "$kept/$before/built/muselens$suffix" \
    --image "muselens-soak-mixed:$before" --source "$kept/$before" \
    --next-clients "$kept/$now/clients" --next-engine "$kept/$now/built/muselens-engine$suffix" --next-muselens "$kept/$now/built/muselens$suffix" \
    --next-image "muselens-soak-mixed:$now" --next-source "$kept/$now" ${more[@]+"${more[@]}"} 2>&1 | tee -i "$report/run.log"
