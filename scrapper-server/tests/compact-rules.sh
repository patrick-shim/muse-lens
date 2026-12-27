#!/usr/bin/env bash
# Rules of the eighteen tables on invented rows in a disposable, disconnected database.
# No host database, mounts, credentials or owner data.
set -euo pipefail
cd "$(dirname "$0")/.."
id=$(docker run --pull never --rm -d --network none --log-driver none \
    --label scrapper.test=compact-rules --tmpfs /var/lib/postgresql:rw,nosuid,nodev,size=768m \
    -e POSTGRES_DB=scrapper_u10_review -e POSTGRES_HOST_AUTH_METHOD=trust \
    postgres:18.4-bookworm -c listen_addresses= -c fsync=off)
cleanup() {
    [[ $(docker inspect -f '{{index .Config.Labels "scrapper.test"}}' "$id") == compact-rules ]]
    docker rm --force "$id" >/dev/null
    [[ -z $(docker ps -aq --filter "id=$id") ]]
}
trap cleanup EXIT
as() { local role=$1; shift; docker exec -i "$id" psql -XqAtw -v ON_ERROR_STOP=1 -U "$role" -d scrapper_u10_review "$@"; }
fail() { echo "$1" >&2; exit 1; }
for ((attempt=0; attempt<120; attempt++)); do
    if docker exec "$id" sh -c 'test "$(cat /proc/1/comm)" = postgres' && as postgres -c 'SELECT 1' >/dev/null 2>&1; then break; fi
    sleep .5
done
dir=crates/postgres/sql/compact
(cd "$dir" && cat schema.sql tables.sql photo_library.sql history.sql runtime.sql captions.sql photos.sql moves.sql connections.sql reservation.sql) | as postgres -1
cat tests/fixtures/compact-roles.sql "$dir/grants.sql" tests/fixtures/compact-rules-setup.sql | as postgres -1
as postgres < tests/fixtures/compact-rules.sql >/dev/null

# Each argument is one connection. They start together at the same second.
together() {
    local start statement
    start=$(as postgres -c "SELECT date_trunc('second',clock_timestamp())+interval '2 seconds'")
    for statement in "$@"; do
        as instagram_runtime -c "SET search_path=pg_catalog,library" -c "DO \$\$ BEGIN PERFORM pg_sleep(greatest(0,extract(epoch FROM '$start'::timestamptz-clock_timestamp()))); END \$\$" -c "$statement" &
    done
    wait
}
one() { as instagram_runtime -c "SET search_path=pg_catalog,library" -c "$1"; }

one "DELETE FROM clients WHERE protocol_version IS NOT NULL AND kind='enrollment' AND expires_at<now()"
request=$(one "SELECT gen_random_uuid()")
[[ $(one "SELECT request_connection('$request',sha256('eight'),'eight','macos','1',2,'{}')") == waiting ]]
accept="SELECT accept_connection('$request',NULL)"
[[ $(together "$accept" "$accept" "$accept" "$accept" "$accept" "$accept" "$accept" "$accept" | sort | uniq -c | wc -l) == 1 ]] || fail 'Accepts answer differently'
[[ $(one "SELECT count(*) FROM clients WHERE kind='desktop' AND name LIKE 'eight%'") == 1 ]] || fail 'More than one computer'
[[ $(one "SELECT count(*) FROM clients WHERE kind='credential' AND id='$request'") == 1 ]]

mac=00000000-0000-0000-0000-000000000001
for round in 1 2 3 4 5; do
    photo=$(one "SELECT checks.photo()")
    a=$(one "SELECT checks.place($photo,'race$round','a.jpg')"); b=$(one "SELECT checks.place($photo,'race$round','b.jpg')")
    # The model answers a request of the owner while two windows save.
    shown=$(one "SELECT save_caption($photo,NULL,'first')")
    model=$(one "SELECT regenerate_caption($photo,'owner') IS NOT NULL")
    [[ $model == t ]]
    ticket=$(one "SELECT claim_caption($photo,'$mac','ollama','m','r')")
    # Two windows send the two copies to the trash, and each thinks the other one stays.
    answers=$(together \
        "SELECT 'saved',save_caption($photo,$shown,'window one')" \
        "SELECT 'saved',save_caption($photo,$shown,'window two')" \
        "SELECT 'model',complete_caption($photo,'$mac','$ticket','model')" \
        "SELECT 'trash',request_move($a,'trash',NULL,NULL,'owner',false)" \
        "SELECT 'trash',request_move($b,'trash',NULL,NULL,'owner',false)")
    [[ $(grep -c '^saved|[0-9]' <<<"$answers") == 1 ]] || fail "Both windows saved: $answers"
    [[ $(grep -c '^model|[0-9]' <<<"$answers") == 1 ]] || fail "The model text was lost: $answers"
    [[ $(grep -c '^trash|[0-9a-f]' <<<"$answers") == 1 ]] || fail "Not one copy to the trash: $answers"
    [[ $(one "SELECT c.origin||c.id FROM photos p JOIN captions c ON c.id=p.current_caption_id WHERE p.id=$photo") == "human$(sed -n 's/^saved|\([0-9]\)/\1/p' <<<"$answers")" ]] || fail 'The caption of the owner is hidden'
done
# Three orders of locks that once ended in a deadlock. The first connection holds what
# comes first and asks for the rest while the second one runs.
a=$(one "SELECT checks.photo()"); at=$(one "SELECT checks.place($a,'locks','a.jpg')"); copy=$(one "SELECT checks.photo()")
answers=$(together \
    "DO \$\$ BEGIN PERFORM pg_advisory_xact_lock(hashtextextended('caption/$a',2)); PERFORM pg_sleep(1); PERFORM save_caption($a,NULL,'mine'); RAISE NOTICE 'done'; END \$\$" \
    "DO \$\$ BEGIN PERFORM pg_sleep(.3); PERFORM link_edited_photo($copy,$a); RAISE NOTICE 'done'; END \$\$" 2>&1)
[[ $(grep -c 'NOTICE:  done' <<<"$answers") == 2 ]] || fail "Caption and edit: $answers"
answers=$(together \
    "DO \$\$ BEGIN PERFORM FROM photos WHERE id=$a FOR NO KEY UPDATE; PERFORM pg_sleep(1); PERFORM FROM photo_locations WHERE id=$at FOR UPDATE; RAISE NOTICE 'done'; END \$\$" \
    "DO \$\$ BEGIN PERFORM pg_sleep(.3); PERFORM record_paths(ARRAY[$at],ARRAY['locks'],ARRAY['b.jpg'],ARRAY[false],'scanner'); RAISE NOTICE 'done'; END \$\$" 2>&1)
[[ $(grep -c 'NOTICE:  done' <<<"$answers") == 2 ]] || fail "Photo and place: $answers"
answers=$(together \
    "DO \$\$ BEGIN PERFORM lock_folder('nas','locks'); PERFORM pg_sleep(1); PERFORM FROM photos WHERE id=$a FOR NO KEY UPDATE; RAISE NOTICE 'done'; END \$\$" \
    "DO \$\$ BEGIN PERFORM pg_sleep(.3); PERFORM request_move($at,'standard_name','locks','c.jpg','worker',false); RAISE NOTICE 'done'; END \$\$" 2>&1)
[[ $(grep -c 'NOTICE:  done' <<<"$answers") == 2 ]] || fail "Folder and photo: $answers"
# The owner confirms the last copy while a program looks for the next move.
other=$(one "SELECT checks.place($a,'locks','d.jpg')")
job=$(one "SELECT request_move($other,'trash',NULL,NULL,'owner',false)")
worker=$(one "SELECT id FROM clients WHERE kind='worker'")
answers=$(together \
    "DO \$\$ BEGIN PERFORM FROM photos WHERE id=$a FOR NO KEY UPDATE; PERFORM pg_sleep(1); PERFORM request_move($other,'trash',NULL,NULL,'owner',true); RAISE NOTICE 'done'; END \$\$" \
    "DO \$\$ BEGIN PERFORM pg_sleep(.3); PERFORM claim_move('$worker',60); RAISE NOTICE 'done'; END \$\$" 2>&1)
[[ $(grep -c 'NOTICE:  done' <<<"$answers") == 2 ]] || fail "Confirmation and claim: $answers"
one "UPDATE processing_tasks SET state='stopped',finished_at=now() WHERE kind='move' AND (state='processing' OR (state='waiting' AND file_id=$a))"
# Only one of several writers gets a move.
worker=$(one "SELECT id FROM clients WHERE kind='worker'")
claim="SELECT count(*) FROM claim_move('$worker',60)"
[[ $(together "$claim" "$claim" "$claim" "$claim" "$claim" "$claim" | grep -c 1) == 1 ]] || fail 'More than one writer'
echo 'Rules of the eighteen tables passed'
