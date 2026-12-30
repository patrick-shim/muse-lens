#!/bin/bash
# The existing native roles share one deployment unit. Only the door of core-apis binds externally.
set -euo pipefail
# Without it, Caddy would take every caller for the outside proxy, or none.
: "${MUSELENS_TRUSTED_EDGE_ADDRESS:?The setting MUSELENS_TRUSTED_EDGE_ADDRESS is missing.}"
export MUSELENS_LISTEN_ADDRESS=127.0.0.1
if [[ $# == 1 && "$1" == --healthcheck ]]; then
    MUSELENS_LISTEN_PORT=8000 muselens-core-apis --healthcheck
    MUSELENS_LISTEN_PORT=8001 muselens-profile-manager --healthcheck
    muselens-core-worker --healthcheck
    exec curl --fail --silent --output /dev/null --noproxy '*' --max-time 3 \
        --header "Host: $MUSELENS_SITE_HOST:$MUSELENS_SITE_PORT" http://127.0.0.1:8080/readyz
fi
[[ $# == 0 ]] || exit 2
children=()
shutdown() {
    trap '' INT TERM
    if (( ${#children[@]} )); then
        kill -TERM "${children[@]}" 2>/dev/null || true
        wait || true
    fi
    exit "$1"
}
trap 'shutdown 0' INT TERM
# Everybody comes to 8080, which core-apis opens. It hands on to the gateway what is said there.
MUSELENS_DOOR_ADDRESS=0.0.0.0:8080 MUSELENS_DOOR_LEADS_TO=127.0.0.1:8002 \
    MUSELENS_SERVER_KEY_FILE=/var/lib/muselens/database/server_key \
    MUSELENS_LISTEN_PORT=8000 muselens-core-apis &
children+=("$!")
MUSELENS_LISTEN_PORT=8001 muselens-profile-manager &
children+=("$!")
MUSELENS_GATEWAY_ADDRESS=127.0.0.1 MUSELENS_GATEWAY_PORT=8002 \
    caddy run --config /etc/caddy/Caddyfile --adapter caddyfile &
children+=("$!")
# Keep Storage available until an admin registers the archive. Check all
# critical children while the worker waits. Never run concurrent workers.
wait_for_worker_or_delay() {
    local ended
    children[3]=$!
    wait -n -p ended || true
    [[ "${ended:-}" == "${children[3]}" ]] || shutdown 1
    unset 'children[3]'
}
while true; do
    muselens-core-worker &
    wait_for_worker_or_delay
    printf '{"timestamp":"%s","level":"warn","service":"muselens-backend","environment":"%s","version":"%s","event":"worker_restarts","message":"The archive worker stopped and starts again","retry_delay_seconds":30}\n' \
        "$(date -u +%Y-%m-%dT%H:%M:%S.%3NZ)" "${MUSELENS_ENVIRONMENT:-development}" "${MUSELENS_VERSION:-unknown}"
    sleep 30 &
    wait_for_worker_or_delay
done
