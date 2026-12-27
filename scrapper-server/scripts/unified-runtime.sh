#!/bin/bash
# The existing native roles share one deployment unit. Only Caddy binds externally.
set -euo pipefail
[[ "$SCRAPPER_POSTGRES_DATABASE" == instagram_scrapper_db ]] || exit 64
# Without it, Caddy would take every caller for the outside proxy, or none.
: "${SCRAPPER_TRUSTED_EDGE_ADDRESS:?The setting SCRAPPER_TRUSTED_EDGE_ADDRESS is missing.}"
export SCRAPPER_LISTEN_ADDRESS=127.0.0.1
if [[ $# == 1 && "$1" == --healthcheck ]]; then
    SCRAPPER_LISTEN_PORT=8000 scrapper-core-apis --healthcheck
    SCRAPPER_LISTEN_PORT=8001 scrapper-profile-manager --healthcheck
    scrapper-core-worker --healthcheck
    exec curl --fail --silent --output /dev/null --noproxy '*' --max-time 3 \
        --header "Host: $SCRAPPER_SITE_HOST:$SCRAPPER_SITE_PORT" http://127.0.0.1:8080/readyz
fi
[[ $# == 0 ]] || exit 64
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
SCRAPPER_LISTEN_PORT=8000 scrapper-core-apis &
children+=("$!")
SCRAPPER_LISTEN_PORT=8001 scrapper-profile-manager &
children+=("$!")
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
    scrapper-core-worker &
    wait_for_worker_or_delay
    echo 'Archive worker stopped. Check Storage and worker diagnostics. Retrying in 30 seconds.' >&2
    sleep 30 &
    wait_for_worker_or_delay
done
