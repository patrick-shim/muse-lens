#!/bin/bash
# The real server for tests/soak: the unified image, a disposable PostgreSQL and an empty archive.
#   server.sh start FOLDER NAME IMAGE PORT PROFILE...    server.sh remove NAME
# Only this computer reaches it, and the database has no way out at all.
set -euo pipefail
cd "$(dirname "$0")/../../../server"
fail() { echo "FAILED: $*" >&2; exit 1; }
remove() {
    docker rm --force --volumes "$1-server" "$1" >/dev/null 2>&1 || true
    docker network rm "$1" >/dev/null 2>&1 || true
    docker volume rm "$1" >/dev/null 2>&1 || true
}
if [[ ${1:-} == remove ]]; then remove "$2"; exit; fi
[[ ${1:-} == start && $# -ge 6 ]] || fail 'usage: server.sh start FOLDER NAME IMAGE PORT PROFILE...'
work=$2 name=$3 image=$4 port=$5
shift 5
client_image=unused
trap 'remove "$name"' ERR
source tests/fixtures/compact-database.sh

archive_id=11111111-1111-4111-8111-111111111111
mkdir -p "$work"/{trust,staging,updates/shared,updates/answers,database}
mkdir -m 700 -p "$work/archive/.instagram-tmp"
chmod 700 "$work/staging"
echo "$archive_id" > "$work/archive/.instagram-archive-id"
# The invented rows of the fixture go: a library of nothing but the profiles of this test.
{
    cat <<'SQL'
SET search_path=library,pg_catalog;
SET session_replication_role=replica;
TRUNCATE captions,post_photos,photo_locations,posts,photos,job_runs,jobs,clients,profiles,storage_roots RESTART IDENTITY CASCADE;
DELETE FROM settings WHERE id=1;
SET session_replication_role=origin;
SQL
    cat <<SQL
INSERT INTO storage_roots(location_key,location_kind,display_name,created_at,archive_uuid,enabled,verification_status,last_verified_at,linux_root)
VALUES('root','archive','Soak',to_char(now(),'YYYY-MM-DD"T"HH24:MI:SS"Z"'),'$archive_id',true,'healthy',now(),'/archive');
SQL
    order=0
    for profile in "$@"; do
        order=$((order + 1))
        echo "INSERT INTO profiles(username,download_folder_name,enabled,display_order,selection_weight,created_at,updated_at,settings_updated_at)
              VALUES('$profile','$profile',true,$order,1,'2026-01-01T00:00:00Z','2026-01-01T00:00:00Z',now());"
    done
} | run_sql -1 >/dev/null

chmod 600 "$work/private"/*
cp "$work/private/ca.crt" "$work/trust/$address.crt"
# The server gets a disk of its own, as on Linux at home. Folders that Docker shares with a Mac
# or with Windows know neither its user nor all that the archive does with files.
docker volume create "$name" >/dev/null
owner=$(docker run --rm --entrypoint /usr/bin/id "$image" -u)
tar -C "$work" -c private trust staging updates database archive |
    docker run --rm -i --user 0 --network none --entrypoint /bin/sh -v "$name:/work" "$image" \
        -c "tar -C /work --no-same-owner -x && chown -R $owner /work && chmod 700 /work/private /work/staging /work/archive/.instagram-tmp && chmod 600 /work/private/*"
part() { echo "type=volume,src=$name,dst=$2,volume-subpath=$1"; }
docker create --name "$name-server" --init --read-only --cap-drop ALL \
    --security-opt no-new-privileges:true --tmpfs /tmp:rw,noexec,nosuid,nodev,size=256m,mode=1777 \
    --publish "127.0.0.1:$port:8080" \
    -e MUSELENS_DATABASE_DSN_FILE=/run/secrets/runtime_dsn -e MUSELENS_POSTGRES_DATABASE=muselens_db \
    -e MUSELENS_POSTGRES_HOST="$address" -e MUSELENS_POSTGRES_PORT=5432 \
    -e MUSELENS_POSTGRES_CA_FILE=/run/trust/$address.crt \
    -e MUSELENS_ADMIN_USERNAME=soak -e MUSELENS_ADMIN_PASSWORD_FILE=/run/secrets/admin \
    -e MUSELENS_SESSION_SECRET_FILE=/run/secrets/session \
    -e MUSELENS_TOKEN_DERIVATION_SECRET_FILE=/run/secrets/token \
    -e MUSELENS_STAGING_ROOT=/var/lib/muselens/staging -e MUSELENS_LOGS_DIR=/var/lib/muselens/staging/logs \
    -e MUSELENS_UPDATES_DIR=/var/lib/muselens/updates \
    -e MUSELENS_ARCHIVE_ROOT=/archive -e MUSELENS_ARCHIVE_UUID="$archive_id" \
    -e MUSELENS_SITE_HOST=127.0.0.1 -e MUSELENS_SITE_PORT="$port" -e MUSELENS_BASE_URL="http://127.0.0.1:$port" \
    -e MUSELENS_ADMIN_FQDN=soak.invalid -e MUSELENS_ADMIN_PUBLIC_URL=https://soak.invalid \
    -e MUSELENS_TRUSTED_EDGE_ADDRESS=192.0.2.1 -e MUSELENS_WORKER_NAME=soak-worker \
    --mount "$(part private /run/secrets),readonly" --mount "$(part trust /run/trust),readonly" \
    --mount "$(part staging /var/lib/muselens/staging)" --mount "$(part updates /var/lib/muselens/updates)" \
    --mount "$(part database /var/lib/muselens/database)" --mount "$(part archive /archive)" "$image" >/dev/null
docker network connect "$name" "$name-server"
docker start "$name-server" >/dev/null
