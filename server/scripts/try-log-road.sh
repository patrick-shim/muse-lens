#!/usr/bin/env bash
# Sends two lines the way the server's own go: from a container through the journal of this host
# to what forwards it. Changes nothing, and the running server is not touched.
#   bash scripts/try-log-road.sh IMAGE      # any image with a shell that is already here
set -euo pipefail
[[ $# == 1 ]] || { sed -n '2,/^set /{/^set /!p;}' "$0" >&2; exit 2; }
tag=muselens-road-test
number=$(date +%s)
line() { # event, how many letters of three bytes
    local message
    message=$(printf '가%.0s' $(seq "$2"))
    printf '{"timestamp":"%s","level":"info","service":"%s","environment":"test","version":"0","event":"%s","message":"%s","line_id":"%s"}\n' \
        "$(date -u +%Y-%m-%dT%H:%M:%S.000Z)" "$tag" "$1" "$message" "$number"
}
# The longest line of the server has 7168 bytes with its end.
long=$((7168 - $(line road_long 1 | wc -c)))
sent=$(line road_short 5; line road_long $((long / 3 + 1)))
docker run --rm --interactive --pull never --network none --entrypoint cat \
    --log-driver journald --log-opt "tag=$tag" --log-opt mode=non-blocking --log-opt max-buffer-size=8m \
    "$1" <<<"$sent" >/dev/null
for ((attempt = 0; attempt < 10; attempt++)); do
    kept=$(journalctl "CONTAINER_TAG=$tag" --since=-2min --output=cat --all --no-pager | grep -F "$number" || true)
    [[ $kept == "$sent" ]] && break
    sleep 1
done
[[ $kept == "$sent" ]] || { echo 'FAILED: the journal does not have both lines whole' >&2; exit 1; }
echo "The journal has both lines whole, the longer with $(tail -n 1 <<<"$sent" | wc -c) bytes."
echo "Now look at the collector: APP-NAME $tag, line_id $number, two lines that are valid JSON."
echo "When they and the lines of muselens-server are there: MUSELENS_LOGS_ARRIVE=yes in .env."
