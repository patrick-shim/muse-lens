#!/usr/bin/env bash
# No host database, mounts, credentials or owner data.
#   compact-library.sh --typed [SUITE]    # only the suites with this word, after one failed
#   compact-library.sh --cuts [TEST]      # one test of cuts.rs. Each has a database of its own
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1:-} == --cuts && -z ${2:-} ]]; then
    for part in $(sed -n 's/^async fn \(of_[a-z_]*\)().*/\1/p' crates/http/tests/compact_media/cuts.rs); do
        bash tests/compact-library.sh --cuts "$part"
    done
    exit 0
fi
# On Linux the tests reach the socket of the database itself, which is many times faster than
# through `docker exec`. Only this account can enter the folder. A caller that is in a container
# itself names a folder that has the same path in it and on the machine.
sockets=$(mktemp -d "${MUSELENS_FIXTURE_ROOT:-/tmp}/muselens-sockets.XXXXXXXX")
mkdir -m 777 "$sockets/of"
chmod 777 "$sockets/of"
near=()
[[ $(uname -s) != Linux ]] || near=(--mount "type=bind,src=$sockets/of,dst=/sockets")
listen=''
[[ ${1:-} != --setup ]] || listen=127.0.0.1
id=$(docker run --pull never --rm -d --network none --log-driver none ${near[@]+"${near[@]}"} \
    --label muselens.test=compact-library --tmpfs /var/lib/postgresql:rw,nosuid,nodev,size=768m \
    -e POSTGRES_DB=muselens_review -e POSTGRES_HOST_AUTH_METHOD=trust \
    postgres:18.4-bookworm -c "listen_addresses=$listen" \
    -c "unix_socket_directories=/var/run/postgresql${near:+,/sockets}") || {
    rm -rf -- "$sockets"
    exit 1
}
cleanup() {
    [[ $(docker inspect -f '{{index .Config.Labels "muselens.test"}}' "$id") == compact-library ]]
    docker rm --force "$id" >/dev/null
    [[ -z $(docker ps -aq --filter "id=$id") ]]
    rm -rf -- "$sockets"
}
export MUSELENS_FIXTURE_SOCKETS=$sockets/of
trap cleanup EXIT
db=muselens_review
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
CREATE ROLE muselens_runtime LOGIN;
CREATE ROLE muselens_migration LOGIN;
CREATE ROLE muselens_backup;
REVOKE ALL ON DATABASE muselens_review FROM PUBLIC;
GRANT CONNECT ON DATABASE muselens_review TO muselens_runtime,muselens_migration,muselens_backup;
GRANT CREATE ON DATABASE muselens_review TO muselens_migration;
SQL
    docker exec "$id" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d postgres \
        -c 'ALTER DATABASE muselens_review RENAME TO muselens_db'
    node tests/compact-socket.mjs "$id" --setup
    exit 0
fi
if [[ ${1:-} == --markers ]]; then
    markers=$(sed -n 's/^pub const COMPACT_MARKERS: \&str = "\(.*\)";/\1/p' crates/postgres/src/base/schema.rs)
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
if [[ ${1:-} == --media || ${1:-} == --arrivals || ${1:-} == --before || ${1:-} == --cuts || ${1:-} == --slides || ${1:-} == --byhand || ${1:-} == --crowd || ${1:-} == --operators || ${1:-} == --sync || ${1:-} == --typed || ${1:-} == --runtime || ${1:-} == --observation || ${1:-} == --restore ]]; then
    cat tests/fixtures/compact-roles.sql "$dir/grants.sql" | run_sql -1
fi
if [[ ${1:-} == --media || ${1:-} == --arrivals || ${1:-} == --before || ${1:-} == --cuts || ${1:-} == --slides || ${1:-} == --byhand || ${1:-} == --crowd || ${1:-} == --operators || ${1:-} == --sync ]]; then
    docker exec "$id" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d postgres \
        -c 'ALTER DATABASE muselens_review RENAME TO muselens_db'
    db=muselens_db
    if [[ $1 != --media && $1 != --arrivals && $1 != --before && $1 != --cuts && $1 != --slides && $1 != --byhand && $1 != --crowd ]]; then
        run_sql -1 --set=compact_sha256="$(cat "$dir/identity.sha256")" < tests/fixtures/compact-operators.sql
        [[ $1 != --sync ]] || run_sql -c "INSERT INTO library.storage_roots(location_key,location_kind,display_name,created_at,archive_uuid,enabled,verification_status)
            VALUES('sync','local_archive','Synthetic fixture','x',gen_random_uuid(),true,'healthy'),
             ('early','local_archive','Records from before the archive','x',NULL,false,'unverified')"
        node tests/compact-socket.mjs "$id" "$1"
        exit 0
    fi
fi
if [[ ${1:-} == --typed || ${1:-} == --media || ${1:-} == --arrivals || ${1:-} == --before || ${1:-} == --cuts || ${1:-} == --slides || ${1:-} == --byhand || ${1:-} == --crowd ]]; then
    run_sql -v compact_sha256="$(cat "$dir/identity.sha256")" <<'SQL'
INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at,active)
VALUES(-3,'deployment','schema',1,jsonb_build_object('sha256',:'compact_sha256'),'fixture',transaction_timestamp(),true);
SQL
    run_sql -c "INSERT INTO library.storage_roots(location_key,location_kind,display_name,created_at) VALUES('compact_fixture','local_archive','Synthetic fixture',clock_timestamp()::text)"
    node tests/compact-socket.mjs "$id" "$1" "${2:-}"
    exit 0
fi
if [[ ${1:-} == --changes ]]; then
    # The database of this source goes back to the oldest one and forth again, because an update may
    # skip versions. Each script compares the whole structure itself. The rights have to follow, too.
    . scripts/database-way.sh
    now=$(cat "$dir/identity.sha256")
    cat tests/fixtures/compact-roles.sql "$dir/grants.sql" | run_sql -1
    run_sql <<SQL
CREATE ROLE muselens_migration LOGIN;
DO \$\$ DECLARE t text; BEGIN
 EXECUTE 'ALTER SCHEMA library OWNER TO muselens_migration';
 FOR t IN SELECT oid::regclass::text FROM pg_class WHERE relnamespace='library'::regnamespace AND relkind IN ('r','v') LOOP
  EXECUTE 'ALTER TABLE '||t||' OWNER TO muselens_migration'; END LOOP;
 FOR t IN SELECT oid::regprocedure::text FROM pg_proc WHERE pronamespace='library'::regnamespace LOOP
  EXECUTE 'ALTER FUNCTION '||t||' OWNER TO muselens_migration'; END LOOP;
END \$\$;
INSERT INTO library.settings(id,category,name,revision_no,document,created_by,created_at,active)
VALUES(-3,'deployment','schema',1,jsonb_build_object('sha256','$now'),'fixture',transaction_timestamp(),true);
SQL
    docker exec "$id" psql -XqAtw -U postgres -d postgres -c 'ALTER DATABASE muselens_review RENAME TO muselens_db'
    db=muselens_db
    rights() { run_sql -c "SELECT relname,relacl FROM pg_class WHERE relnamespace='library'::regnamespace ORDER BY 1" -c "SELECT proname,proacl FROM pg_proc WHERE pronamespace='library'::regnamespace ORDER BY oid::regprocedure::text"; }
    before=$(rights)
    change() { docker exec -i "$id" psql -XqAtw -v export_file=/tmp/export -U muselens_migration -d "$db" < "$1"; }
    changes=operations/sql/changes back=()
    for file in "$changes"/*-*.sql; do
        far=$(basename "$file" .sql); far=${far#*-}
        steps=($(database_way "$changes" "$now" "$far"))
        [[ ${#steps[@]} -le ${#back[@]} ]] || back=("${steps[@]}") oldest=$far
    done
    [[ ${#back[@]} -gt 0 ]]
    # A connection that ends when all is done but the end itself: nothing has changed.
    cut() {
        local was; was=$(schema_digest; rights)
        ! change <(sed 's/^COMMIT;$/SELECT pg_terminate_backend(pg_backend_pid());/' "$1") 2>/dev/null
        [[ $(schema_digest; rights) == "$was" ]]
    }
    walk() { # names of the scripts
        local step after
        for step in "$@"; do
            after=$(basename "$step" .sql); after=${after#*-}
            cut "$changes/$step"
            change "$changes/$step"
            [[ $(schema_digest) == "$after"* ]]
        done
    }
    # Database 5 does not know how to delete for good, so there an open wish for it ends.
    run_sql <<'SQL'
INSERT INTO library.storage_roots(location_key,location_kind,display_name,created_at,archive_uuid,enabled,verification_status)
VALUES('way','local_archive','Synthetic fixture','x',gen_random_uuid(),true,'healthy');
WITH photo AS (INSERT INTO library.photos(byte_size,sha256,blake3,hash_completeness,created_at,first_observed_at,added_at,added_via)
 VALUES(1,repeat('a',64),repeat('b',64),'legacy_dual_hash','x','x',clock_timestamp(),'owner') RETURNING id)
INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,verified_at,last_seen_at)
SELECT id,'way','.muselens-trash',name,'trashed','x','x','x' FROM photo,unnest(ARRAY['1','2']) name;
SELECT library.request_move(id,'delete',NULL,NULL,'owner',true) FROM library.photo_locations ORDER BY id;
INSERT INTO library.clients(kind,name,created_at) VALUES('worker','way',now());
SELECT 1/count(*) FROM library.claim_move((SELECT id FROM library.clients WHERE name='way'),60);
SQL
    walk "${back[@]}"
    [[ $(run_sql -c "SELECT count(*) FROM library.processing_tasks WHERE state='stopped' AND error_type='not_allowed'") == 2 ]]
    [[ $(run_sql -c "SELECT count(*) FROM library.photo_locations WHERE state='trashed'") == 2 ]]
    [[ $(rights) != "$before" ]]
    forth=($(database_way "$changes" "$oldest" "$now"))
    [[ ${#forth[@]} == "${#back[@]}" ]]
    walk "${forth[@]}"
    [[ $(schema_digest) == "$now" && $(rights) == "$before" ]]
    echo "The changes there and back passed: ${#back[@]} versions"
    exit 0
fi
if [[ ${1:-} == --plans ]]; then
    run_sql < tests/fixtures/compact-volume.sql
    # The parts that Rust puts together cannot be planned alone, so errors do not stop psql.
    node tests/compact-plans.mjs ask | docker exec -i "$id" psql -XqAtw -U postgres -d "$db" 2>/dev/null |
        node tests/compact-plans.mjs read
    exit 0
fi
run_sql -1 < tests/fixtures/compact-library.sql
if [[ ${1:-} == --restore ]]; then
    # Disposable fixture only. Compare all rows, including duplicate multiplicity,
    # and all sequence states without persisting a dump or touching another DB.
    [[ $(run_sql -c "SELECT current_database()='muselens_review' AND current_setting('listen_addresses')=''") == t ]]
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
        echo "SET LOCAL ROLE muselens_backup;"
        cat operations/sql/backup_privileges.sql
        echo "RESET ROLE; SET LOCAL ROLE muselens_runtime;"
        cat "$dir/runtime_access.sql"
        echo "; RESET ROLE;"
    }
    before=$({ access; inventory; } | run_sql -1)
    [[ $(echo "$before" | head -2) == $'backup-matrix-ok\nt' ]] || { echo "$before" | head -2; exit 1; }
    denied=$({ echo 'BEGIN; GRANT DELETE ON library.events TO muselens_runtime;'; access; echo 'ROLLBACK;'; } | run_sql)
    [[ $denied == $'backup-matrix-ok\nf' ]]
    [[ $(echo "$before" | tail -1) == "$(cat "$dir/identity.sha256")" ]]
    # Buffer the whole conversion before taking any locks. Recreate sequences
    # before setval so no existing sequence can be advanced by a rollback.
    dump=$(docker exec "$id" pg_dump --lock-wait-timeout=5s -U muselens_backup -Fc -d muselens_review -n library |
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
