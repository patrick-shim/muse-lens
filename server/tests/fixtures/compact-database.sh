# A disposable PostgreSQL with TLS, the compact schema and invented photos, and the private
# settings of an operator for it. Source it from the server folder with `name` for the
# container and its internal network, `work` for an empty private folder and
# `client_image`. Nothing of it is published on the host. With DATABASE_MIB it has only that much
# room, in memory, which the container NAME-disk keeps and a test can fill.
# A network of its own range, because only there a container keeps its address through a restart.
for ((attempt = 0; ; attempt++)); do
    range=10.$((RANDOM % 100 + 120)).$((RANDOM % 256))
    docker network create --internal --subnet "$range.0/24" "$name" >/dev/null 2>&1 && break
    ((attempt < 20)) || { echo 'no free range for a network' >&2; exit 1; }
done
disk=()
if [[ -n ${DATABASE_MIB:-} ]]; then
    disk=(--mount "type=volume,src=$name-disk,dst=/var/lib/postgresql")
    docker volume create --opt type=tmpfs --opt device=tmpfs --opt o="size=${DATABASE_MIB}m" "$name-disk" >/dev/null
    docker run -d --name "$name-disk" --init --network none "${disk[@]}" --entrypoint /bin/sleep \
        postgres:18.4-bookworm infinity >/dev/null
fi
docker run -d --name "$name" ${disk[@]+"${disk[@]}"} --network "$name" --ip "$range.10" --log-driver none \
    -e POSTGRES_DB=muselens_review -e POSTGRES_HOST_AUTH_METHOD=trust \
    postgres:18.4-bookworm >/dev/null
db=muselens_review
run_sql() { docker exec -i "$name" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d "$db" "$@"; }
ready() {
    for ((attempt = 0; attempt < 120; attempt++)); do
        if docker exec "$name" sh -c 'test "$(cat /proc/1/comm)" = postgres' &&
            docker exec "$name" psql -XqAtw -U postgres -d postgres -c 'SELECT 1' >/dev/null 2>&1; then return; fi
        sleep 0.5
    done
    fail 'PostgreSQL did not become ready'
}
listen() {
    docker exec "$name" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d postgres \
        -c "ALTER SYSTEM SET listen_addresses='$1'" >/dev/null
    docker restart "$name" >/dev/null
    ready
}
ready
# The compact schema and its role fixtures admit only a disconnected candidate.
listen ''
dir=crates/postgres/sql/compact
cat "$dir/schema.sql" "$dir/tables.sql" "$dir/photo_library.sql" "$dir/history.sql" \
    "$dir/runtime.sql" "$dir/captions.sql" "$dir/photos.sql" "$dir/moves.sql" "$dir/connections.sql" "$dir/reservation.sql" | run_sql -1
{ echo 'SET LOCAL search_path=pg_catalog,library;'; cat tests/fixtures/compact-counters.sql; } | run_sql -1
cat tests/fixtures/compact-roles.sql "$dir/grants.sql" | run_sql -1
run_sql -1 < tests/fixtures/compact-library.sql >/dev/null
docker exec "$name" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d postgres \
    -c 'ALTER DATABASE muselens_review RENAME TO muselens_db'
db=muselens_db
run_sql -1 --set=compact_sha256="$(cat "$dir/identity.sha256")" < tests/fixtures/compact-operators.sql
address=$(docker inspect -f '{{(index .NetworkSettings.Networks "'"$name"'").IPAddress}}' "$name")
password=$(openssl rand -hex 24)
run_sql -c "ALTER ROLE muselens_runtime PASSWORD '$password'; ALTER ROLE muselens_migration PASSWORD '$password';
 ALTER ROLE muselens_backup PASSWORD '$password'"
docker exec -u postgres "$name" bash -ec '
    cd "$PGDATA"; umask 077
    openssl req -x509 -nodes -newkey rsa:2048 -days 30 -subj /CN=BackupFixtureCA -keyout ca.key -out ca.crt 2>/dev/null
    openssl req -nodes -newkey rsa:2048 -subj /CN=postgres -keyout server.key -out server.csr 2>/dev/null
    printf "subjectAltName=IP:'"$address"'\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n" > server.ext
    # Short enough for the notice that the certificate ends.
    openssl x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial -days 10 -extfile server.ext -out server.crt 2>/dev/null
    printf "local all all trust\nhostssl all all all scram-sha-256\n" > pg_hba.conf
    echo ssl=on >> postgresql.conf'
listen '*'

mkdir -p "$work/private"
docker exec "$name" sh -c 'cat "$PGDATA/ca.crt"' > "$work/private/ca.crt"
for role in runtime:muselens_runtime schema:muselens_migration backup:muselens_backup; do
    printf 'host=%s port=5432 dbname=muselens_db user=%s password=%s sslmode=verify-full sslrootcert=/run/trust/%s.crt\n' \
        "$address" "${role#*:}" "$password" "$address" > "$work/private/${role%:*}_dsn"
done
for secret in admin session token; do openssl rand -hex 32 > "$work/private/$secret"; done
cat > "$work/private/operator.env" <<EOF
MUSELENS_ADMIN_FQDN=outside.invalid
MUSELENS_ADMIN_USERNAME=fixture
MUSELENS_TRUSTED_EDGE_ADDRESS=192.168.0.20
MUSELENS_POSTGRES_HOST=$address
MUSELENS_POSTGRES_ADDRESS=$address
MUSELENS_POSTGRES_PORT=5432
MUSELENS_POSTGRES_DATABASE=muselens_db
MUSELENS_POSTGRES_CA_FILE=$work/private/ca.crt
MUSELENS_POSTGRES_RUNTIME_DSN_FILE=$work/private/runtime_dsn
MUSELENS_POSTGRES_SCHEMA_DSN_FILE=$work/private/schema_dsn
MUSELENS_POSTGRES_BACKUP_DSN_FILE=$work/private/backup_dsn
MUSELENS_POSTGRES_CLIENT_IMAGE=$client_image
MUSELENS_POSTGRES_CLIENT_NETWORK=$name
MUSELENS_ADMIN_PASSWORD_FILE=$work/private/admin
MUSELENS_SESSION_SECRET_FILE=$work/private/session
MUSELENS_TOKEN_DERIVATION_SECRET_FILE=$work/private/token
MUSELENS_STAGING_HOST_PATH=$work/staging
MUSELENS_ARCHIVE_HOST_PATH=$work/archive
MUSELENS_ARCHIVE_UUID=11111111-1111-4111-8111-111111111111
MUSELENS_BACKUP_DIR=$work/backups
MUSELENS_IMAGE_EVIDENCE_DIR=$work/evidence
EOF
