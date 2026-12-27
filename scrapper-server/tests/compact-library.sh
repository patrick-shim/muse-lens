#!/usr/bin/env bash
# No host database, mounts, credentials or owner data.
set -euo pipefail
cd "$(dirname "$0")/.."
listen=''
[[ ${1:-} != --setup ]] || listen=127.0.0.1
id=$(docker run --pull never --rm -d --network none --log-driver none \
    --label scrapper.test=compact-library --tmpfs /var/lib/postgresql:rw,nosuid,nodev,size=768m \
    -e POSTGRES_DB=scrapper_u10_review -e POSTGRES_HOST_AUTH_METHOD=trust \
    postgres:18.4-bookworm -c "listen_addresses=$listen")
cleanup() {
    [[ $(docker inspect -f '{{index .Config.Labels "scrapper.test"}}' "$id") == compact-library ]]
    docker rm --force "$id" >/dev/null
    [[ -z $(docker ps -aq --filter "id=$id") ]]
}
trap cleanup EXIT
db=scrapper_u10_review
run_sql() {
    docker exec -i "$id" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d "$db" "$@"
}
for ((attempt=0; attempt<60; attempt++)); do
    if docker exec "$id" sh -c 'test "$(cat /proc/1/comm)" = postgres' && run_sql -c 'SELECT 1' >/dev/null 2>&1; then break; fi
    sleep 1
done
dir=crates/postgres/sql/compact
if [[ ${1:-} == --setup ]]; then
    # The only listener is loopback inside network=none; no published ports.
    docker exec -u postgres "$id" bash -ec '
        cd "$PGDATA"
        umask 077
        openssl req -new -x509 -nodes -newkey rsa:2048 -days 1 -subj /CN=CompactSetupFixtureCA \
            -keyout ca.key -out ca.crt 2>/dev/null
        openssl req -new -nodes -newkey rsa:2048 -subj /CN=localhost \
            -keyout server.key -out server.csr 2>/dev/null
        printf "subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n" > server.extensions
        openssl x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial \
            -days 1 -extfile server.extensions -out server.crt 2>/dev/null
        printf "local all all trust\nhostssl all all 127.0.0.1/32 trust\nhostnossl all all 127.0.0.1/32 reject\n" > pg_hba.conf
        echo ssl=on >> postgresql.conf
        pg_ctl reload >/dev/null'
    run_sql <<'SQL'
CREATE ROLE instagram_runtime LOGIN;
CREATE ROLE instagram_migration LOGIN;
CREATE ROLE instagram_backup;
REVOKE ALL ON DATABASE scrapper_u10_review FROM PUBLIC;
GRANT CONNECT ON DATABASE scrapper_u10_review TO instagram_runtime,instagram_migration,instagram_backup;
GRANT CREATE ON DATABASE scrapper_u10_review TO instagram_migration;
SQL
    docker exec "$id" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d postgres \
        -c 'ALTER DATABASE scrapper_u10_review RENAME TO instagram_scrapper_db'
    node tests/compact-socket.mjs "$id" --setup
    exit 0
fi
if [[ ${1:-} == --markers ]]; then
    markers=$(sed -n 's/^pub const COMPACT_MARKERS: \&str = "\(.*\)";/\1/p' crates/postgres/src/schema.rs)
    [[ -n $markers ]]
    # Both database generations use "library". No permanent objects needed.
    answer=$(run_sql -c "BEGIN; CREATE SCHEMA library; CREATE VIEW library.schema_versions AS SELECT 1 AS version;
        $markers; CREATE VIEW library.photos AS SELECT 1 AS id; $markers; ROLLBACK;")
    [[ $answer == $'f\nt' ]]
    echo "Predecessor-only and mixed markers distinguished"
    exit 0
fi
cat "$dir/schema.sql" "$dir/tables.sql" "$dir/photo_library.sql" "$dir/history.sql" "$dir/runtime.sql" "$dir/captions.sql" "$dir/photos.sql" "$dir/moves.sql" "$dir/connections.sql" "$dir/reservation.sql" | run_sql -1
{ echo 'SET LOCAL search_path=pg_catalog,library;'; cat tests/fixtures/compact-counters.sql; } | run_sql -1
schema_digest() {
    { echo "SET LOCAL search_path=pg_catalog;"; cat "$dir/identity.sql"; } | run_sql -1
}
if [[ ${1:-} == --identity ]]; then
    schema_digest
    exit 0
fi
if [[ ${1:-} == --media || ${1:-} == --arrivals || ${1:-} == --before || ${1:-} == --operators || ${1:-} == --sync || ${1:-} == --typed || ${1:-} == --runtime || ${1:-} == --observation || ${1:-} == --restore ]]; then
    cat tests/fixtures/compact-roles.sql "$dir/grants.sql" | run_sql -1
fi
if [[ ${1:-} == --media || ${1:-} == --arrivals || ${1:-} == --before || ${1:-} == --operators || ${1:-} == --sync ]]; then
    docker exec "$id" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d postgres \
        -c 'ALTER DATABASE scrapper_u10_review RENAME TO instagram_scrapper_db'
    db=instagram_scrapper_db
    if [[ $1 != --media && $1 != --arrivals && $1 != --before ]]; then
        run_sql -1 --set=compact_sha256="$(cat "$dir/identity.sha256")" < tests/fixtures/compact-operators.sql
        [[ $1 != --sync ]] || run_sql -c "INSERT INTO library.storage_roots(location_key,location_kind,display_name,created_at,archive_uuid,enabled,verification_status)
            VALUES('sync','local_archive','Synthetic fixture','x',gen_random_uuid(),true,'healthy'),
             ('early','local_archive','Records from before the archive','x',NULL,false,'unverified')"
        node tests/compact-socket.mjs "$id" "$1"
        exit 0
    fi
fi
if [[ ${1:-} == --typed || ${1:-} == --media || ${1:-} == --arrivals || ${1:-} == --before ]]; then
    run_sql -v compact_sha256="$(cat "$dir/identity.sha256")" <<'SQL'
INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at,active)
VALUES(-3,'deployment','schema',1,jsonb_build_object('sha256',:'compact_sha256'),'fixture',transaction_timestamp(),true);
SQL
    run_sql -c "INSERT INTO library.storage_roots(location_key,location_kind,display_name,created_at) VALUES('compact_fixture','local_archive','Synthetic fixture',clock_timestamp()::text)"
    node tests/compact-socket.mjs "$id" "$1"
    exit 0
fi
run_sql -1 < tests/fixtures/compact-library.sql
if [[ ${1:-} == --restore ]]; then
    # Disposable fixture only. Compare all rows, including duplicate multiplicity,
    # and all sequence states without persisting a dump or touching another DB.
    [[ $(run_sql -c "SELECT current_database()='scrapper_u10_review' AND current_setting('listen_addresses')=''") == t ]]
    inventory() {
        cat <<'SQL'
SET LOCAL search_path=pg_catalog;
SELECT format('SELECT %L, count(*), sha256(convert_to(string_agg(to_jsonb(r)::text,chr(10) ORDER BY to_jsonb(r)::text COLLATE "C"),''UTF8'')) FROM library.%I r',tablename,tablename)
FROM pg_tables WHERE schemaname='library' ORDER BY tablename
\gexec
SELECT format('SELECT %L,last_value,is_called FROM library.%I',sequencename,sequencename)
FROM pg_sequences WHERE schemaname='library' ORDER BY sequencename
\gexec
SQL
        cat "$dir/identity.sql"
        echo ';'
    }
    access() {
        echo "SET LOCAL ROLE instagram_backup;"
        cat operations/sql/backup_privileges.sql
        echo "RESET ROLE; SET LOCAL ROLE instagram_runtime;"
        cat "$dir/runtime_access.sql"
        echo "; RESET ROLE;"
    }
    before=$({ access; inventory; } | run_sql -1)
    [[ $(echo "$before" | head -2) == $'backup-matrix-ok\nt' ]] || { echo "$before" | head -2; exit 1; }
    denied=$({ echo 'BEGIN; GRANT DELETE ON library.events TO instagram_runtime;'; access; echo 'ROLLBACK;'; } | run_sql)
    [[ $denied == $'backup-matrix-ok\nf' ]]
    [[ $(echo "$before" | tail -1) == "$(cat "$dir/identity.sha256")" ]]
    # Buffer the whole conversion before taking any locks. Recreate sequences
    # before setval so no existing sequence can be advanced by a rollback.
    dump=$(docker exec "$id" pg_dump --lock-wait-timeout=5s -U instagram_backup -Fc -d scrapper_u10_review -n library |
        docker exec -i "$id" pg_restore --exit-on-error --no-owner -f -)
    restored=$({
        echo "BEGIN; SET LOCAL client_min_messages=warning; DROP SCHEMA library CASCADE;"
        printf '%s\n' "$dump"
        access
        inventory
        echo "ROLLBACK;"
    } | run_sql | sed '/^$/d')
    [[ $(echo "$restored" | tail -n "$(echo "$before"|wc -l|tr -d ' ')") == "$before" ]]
    [[ $({ access; inventory; } | run_sql -1) == "$before" ]]
    echo "Restored fixture matches all tables, sequence positions and schema"
    exit 0
fi
if [[ ${1:-} == --observation ]]; then
    node tests/compact-runtime.mjs | run_sql -1 >/dev/null
    node tests/compact-observation.mjs | run_sql -1 >/dev/null
    echo "Observation reads passed"
    exit 0
fi
if [[ ${1:-} == --runtime ]]; then
    node tests/compact-runtime.mjs | run_sql -1 >/dev/null
    { echo "SELECT setval('library.photos_id_seq',100),setval('library.photo_locations_id_seq',100);"; cat tests/fixtures/compact-reservation.sql; } | run_sql -1 >/dev/null
    expected=$(cat "$dir/identity.sha256")
    [[ $(schema_digest) == "$expected" ]] || { echo 'Unexpected schema digest'; exit 1; }
    altered=$({ echo "BEGIN; SET LOCAL search_path=pg_catalog; ALTER TABLE library.events DISABLE TRIGGER protect_events;"; cat "$dir/identity.sql"; echo "; ROLLBACK;"; } | run_sql)
    [[ -n $altered && $altered != "$expected" ]]
    # Each writer waits for a genuinely blocked peer before committing.
    race() {
        local first=$1 second=$2 pid
        { echo "BEGIN; SET LOCAL statement_timeout='10s'; $first; SELECT pg_advisory_xact_lock(884411);"
          cat <<'SQL'
DO $$
BEGIN
  WHILE NOT EXISTS(SELECT FROM pg_locks WHERE NOT granted AND pg_backend_pid()=ANY(pg_blocking_pids(pid))) LOOP
    PERFORM pg_sleep(0.02);
  END LOOP;
END $$;
COMMIT;
SQL
        } | run_sql >/dev/null &
        pid=$!
        for ((i=0;i<30;i++)); do
            [[ $(run_sql -c "SELECT EXISTS(SELECT FROM pg_locks WHERE locktype='advisory' AND objid=884411 AND granted)") == t ]] && break
            sleep 0.05
        done
        [[ $i -lt 30 ]]
        run_sql -c "SET statement_timeout='12s'; $second" >/dev/null
        wait "$pid"
    }
    run_sql -1 < tests/fixtures/compact-denials.sql
    echo "Testing concurrent history revisions"
    race "SELECT library.append_fact('file_version','[101]',jsonb_build_object('a',1))" \
         "SELECT library.append_fact('file_version','[101]',jsonb_build_object('b',2))"
    [[ $(run_sql -c "SELECT library.fact_detail('file_version','[101]') @> jsonb_build_object('a',1,'b',2,'retention_outcome','missing')") == t ]]
    insert="INSERT INTO library.events(event_type,source_key,detail) SELECT 'archive_publication',jsonb_build_array('race-a')::text,detail||jsonb_build_object('relative_directory','Race') FROM library.events WHERE event_type='archive_publication' AND source_key=jsonb_build_array('reservation-test-1')::text"
    conflict=${insert/race-a/race-b}
    conflict=${conflict/Race/race}
    echo "Testing concurrent publication"
    race "$insert" "DO \$\$ BEGIN ${conflict}; RAISE EXCEPTION 'Conflicting publication accepted'; EXCEPTION WHEN unique_violation THEN NULL; END \$\$;"
    [[ $(run_sql -c "SELECT count(*) FROM library.events WHERE detail->>'relative_directory'='Race'") == 1 ]]
    echo 'Compact runtime checks passed'
    exit 0
fi
if [[ ${1:-} == --directory ]]; then
    node tests/compact-directory.mjs | run_sql -1 >/dev/null
    echo 'Compact administration SQL passed'
    exit 0
fi
if run_sql -1 < "$dir/schema.sql" >/dev/null 2>&1; then exit 1; fi
[[ $(run_sql -c 'SELECT count(*) FROM library.photo_library') == 1 ]]
echo 'Compact library checks passed'
