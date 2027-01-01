#!/bin/bash
# The real server for tests/soak: the unified image, a disposable PostgreSQL and an empty archive.
#   server.sh start FOLDER NAME IMAGE PORT PROFILE...    server.sh remove NAME
#   server.sh replace FOLDER NAME IMAGE [KEY=VALUE...]    another version or other settings in its place
# With ARCHIVE_MIB the archive has only that much room, in memory. With ARCHIVE_DISK=1 too it is a
# disk that can hang. DATABASE_MIB is the room of the database. The disk that hangs takes a privileged container and a loop device of the computer that runs
# Docker, so run.mjs asks for it only with --privileged.
# With SERVER_SOURCE the database is that of this source, as the image of an earlier version needs
# it, and `replace` leads it to the one of NEXT_SOURCE, as an update does.
# MUSELENS_TIME_ZONE of the caller is that of the server, also of the one that `replace` makes.
# Only this computer reaches it, and the database has no way out at all.
set -euo pipefail
cd "$(dirname "$0")/../../../server"
fail() { echo "FAILED: $*" >&2; exit 1; }
remove() {
    docker rm --force --volumes "$1-server" "$1-archive" "$1" "$1-disk" >/dev/null 2>&1 || true
    docker network rm "$1" >/dev/null 2>&1 || true
    docker volume rm "$1" "$1-archive" "$1-disk" >/dev/null 2>&1 || true
}
if [[ ${1:-} == remove ]]; then remove "$2"; exit; fi
# As an update does it: the old one is asked to end, and the new one gets its place and its folders.
if [[ ${1:-} == replace && $# -ge 4 ]]; then
    source "$2/server"
    docker stop --time 30 "$3-server" >/dev/null
    docker rm "$3-server" >/dev/null
    if [[ -n ${NEXT_SOURCE:-} ]]; then
        source scripts/database-way.sh
        identity() { cat "$1/server/crates/postgres/sql/compact/identity.sha256"; }
        steps=$(database_way "$NEXT_SOURCE/server/operations/sql/changes" "$(identity "${SERVER_SOURCE:-..}")" "$(identity "$NEXT_SOURCE")") ||
            fail 'no way between the two databases'
        for step in $steps; do
            docker exec -i "$3" psql -XqAtw -v ON_ERROR_STOP=1 -v export_file=/tmp/export -U muselens_migration \
                -d muselens_db < "$NEXT_SOURCE/server/operations/sql/changes/$step" >/dev/null
        done
    fi
    # Of two of a name Docker takes the later one: that of before is in the file.
    [[ -z ${MUSELENS_TIME_ZONE:-} ]] || server+=(-e "MUSELENS_TIME_ZONE=$MUSELENS_TIME_ZONE")
    for setting in "${@:5}"; do server+=(-e "$setting"); done
    docker create --name "$3-server" "${server[@]}" "$4" >/dev/null
    docker network connect --ip "$server_address" "$3" "$3-server"
    docker start "$3-server" >/dev/null
    exit
fi
[[ ${1:-} == start && $# -ge 6 ]] || fail 'usage: server.sh start FOLDER NAME IMAGE PORT PROFILE...'
work=$2 name=$3 image=$4 port=$5
shift 5
client_image=unused
trap 'remove "$name"' ERR
here=$PWD
cd "${SERVER_SOURCE:-..}/server"
source tests/fixtures/compact-database.sh
cd "$here"

archive_id=11111111-1111-4111-8111-111111111111
mkdir -p "$work"/{trust,staging,updates/shared,updates/answers,database}
mkdir -p "$work/archive/.instagram-tmp"
# Apart from mkdir, because that of Git on Windows cannot give a folder its mode.
chmod 700 "$work/staging" "$work/archive/.instagram-tmp"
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
# A Mac would add a `._` file for each one that has notes of its own.
COPYFILE_DISABLE=1 tar -C "$work" -c private trust staging updates database archive |
    docker run --rm -i --user 0 --network none --entrypoint /bin/sh -v "$name:/work" "$image" \
        -c "tar -C /work --no-same-owner -x && chown -R $owner /work && chmod 700 /work/private /work/database /work/staging /work/archive/.instagram-tmp && chmod 600 /work/private/*"
part() { echo "type=volume,src=$name,dst=$2,volume-subpath=$1"; }
archive=$(part archive /archive)
if [[ -n ${ARCHIVE_MIB:-} ]]; then
    archive="type=volume,src=$name-archive,dst=/archive"
    rights=()
    if [[ ${ARCHIVE_DISK:-} == 1 ]]; then
        rights=(--privileged)
        disk() {
            docker run --rm --privileged --user 0 --network none --mount "type=volume,src=$name,dst=/work" \
                --mount type=bind,src=/dev,dst=/dev --entrypoint /bin/sh "$image" -c "$1"
        }
        device=$(disk "truncate --size ${ARCHIVE_MIB}M /work/disk && mkfs.ext4 -q -m 0 /work/disk && losetup --find --show /work/disk")
        docker volume create --opt type=ext4 --opt device="$device" "$name-archive" >/dev/null
    else
        docker volume create --opt type=tmpfs --opt device=tmpfs --opt o="size=${ARCHIVE_MIB}m" "$name-archive" >/dev/null
    fi
    # It is there as long as somebody uses it, also while the server is off. Then it goes by itself.
    docker run -d --name "$name-archive" --init ${rights[@]+"${rights[@]}"} --user 0 --network none --mount "$archive" \
        --mount "type=volume,src=$name,dst=/work" --entrypoint /bin/sleep "$image" infinity >/dev/null
    if [[ ${ARCHIVE_DISK:-} == 1 ]]; then disk "losetup --detach $device"; fi
    docker exec "$name-archive" /bin/sh -c 'rm -rf /archive/lost+found && cp -a /work/archive/. /archive && chown --reference /work/archive /archive && chmod --reference /work/archive /archive'
fi
server=(--init --read-only --cap-drop ALL
    --security-opt no-new-privileges:true --tmpfs /tmp:rw,noexec,nosuid,nodev,size=256m,mode=1777
    --publish "127.0.0.1:$port:8080"
    -e MUSELENS_DATABASE_DSN_FILE=/run/secrets/runtime_dsn -e MUSELENS_POSTGRES_DATABASE=muselens_db
    -e MUSELENS_POSTGRES_HOST="$address" -e MUSELENS_POSTGRES_PORT=5432
    -e MUSELENS_POSTGRES_CA_FILE=/run/trust/$address.crt
    -e MUSELENS_ADMIN_USERNAME=soak -e MUSELENS_ADMIN_PASSWORD_FILE=/run/secrets/admin
    -e MUSELENS_SESSION_SECRET_FILE=/run/secrets/session
    -e MUSELENS_TOKEN_DERIVATION_SECRET_FILE=/run/secrets/token
    -e MUSELENS_STAGING_ROOT=/var/lib/muselens/staging -e MUSELENS_LOGS_DIR=/var/lib/muselens/staging/logs
    -e MUSELENS_UPDATES_DIR=/var/lib/muselens/updates
    -e MUSELENS_ARCHIVE_ROOT=/archive -e MUSELENS_ARCHIVE_UUID="$archive_id"
    -e MUSELENS_SITE_HOST=127.0.0.1 -e MUSELENS_SITE_PORT="$port" -e MUSELENS_BASE_URL="http://127.0.0.1:$port"
    -e MUSELENS_ADMIN_FQDN=soak.invalid -e MUSELENS_ADMIN_PUBLIC_URL=https://soak.invalid
    -e MUSELENS_TRUSTED_EDGE_ADDRESS=192.0.2.1 -e MUSELENS_WORKER_NAME=soak-worker
    --mount "$(part private /run/secrets),readonly" --mount "$(part trust /run/trust),readonly"
    --mount "$(part staging /var/lib/muselens/staging)" --mount "$(part updates /var/lib/muselens/updates)"
    --mount "$(part database /var/lib/muselens/database)" --mount "$archive")
[[ -z ${MUSELENS_TIME_ZONE:-} ]] || server+=(-e "MUSELENS_TIME_ZONE=$MUSELENS_TIME_ZONE")
server_address=$range.20
declare -p server server_address > "$work/server"
docker create --name "$name-server" "${server[@]}" "$image" >/dev/null
# Both keep their addresses, whichever is switched on first.
docker network connect --ip "$server_address" "$name" "$name-server"
docker start "$name-server" >/dev/null
