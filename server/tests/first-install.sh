#!/usr/bin/env bash
# The first server of an empty computer with real Docker: settings, passwords, a PostgreSQL of
# its own and everything a new database begins with. With the package of a server, that server
# is installed on it and asked whether it works.
#   cargo build --locked -p muselens-ops --bin muselens-ops
#   bash tests/first-install.sh target/debug/muselens-ops [SERVER.TAR [COMMAND...]]
# COMMAND uses the installed server and is told where: ADDRESS OWNER PASSWORD_FILE PHOTOS. With
# `node tests/soak/first-photo.mjs` (see its README) a new app is connected to it and saves its first photo.
set -euo pipefail
usage() { sed -n '2,/^set /{/^set /!p;}' "$0" >&2; exit 2; }
[[ $# -ge 1 ]] || usage
program=$(realpath "$1")
package=${2:+$(realpath "$2")}
then=("${@:3}")
[[ $(id -u) == 0 ]] || { echo 'Run as root (user switch).' >&2; exit 1; }
own=muselens-database
if docker container inspect "$own" >/dev/null 2>&1 || docker volume inspect "$own" >/dev/null 2>&1 ||
    [[ -n $(docker ps -aq --filter label=com.docker.compose.project=muselens) ]]; then
    echo 'A real server lives here. This test uses its names.' >&2
    exit 1
fi
uid=61000
docker_gid=$(stat -c %g /var/run/docker.sock)
work=$(mktemp -d /tmp/muselens-first.XXXXXXXX)
cleanup() {
    docker ps -aq --filter label=com.docker.compose.project=muselens | xargs -r docker rm --force >/dev/null
    docker network rm muselens_default >/dev/null 2>&1 || true
    docker rm --force "$own" >/dev/null 2>&1 || true
    docker volume rm "$own" >/dev/null 2>&1 || true
    rm -rf -- "$work"
}
trap cleanup EXIT
fail() { echo "FAILED: $*" >&2; docker logs --tail 20 "$own" >&2 2>/dev/null || true; exit 1; }
address=$(docker network inspect bridge -f '{{(index .IPAM.Config 0).Gateway}}')
port=18082
home=$work/home
zone=Europe/Berlin
# COMMAND collects, which a server does by day only: it is noon for this one.
[[ ${#then[@]} -eq 0 ]] ||
    zone=$(node --input-type=module -e 'const { noonZone } = await import(process.argv[1]); console.log(noonZone())' \
        "$(realpath "$(dirname "$0")/../../tests/soak/world/zone.mjs")")
mkdir "$work/photos" "$work/bin"
cp "$program" "$work/bin/muselens-ops"
chmod 755 "$work" "$work/bin" "$work/bin/muselens-ops"
chown $uid:$uid "$work" "$work/photos"
as_operator() { setpriv --reuid=$uid --regid=$uid --groups="$docker_gid" env HOME=/tmp "$@"; }
ops() { as_operator "$work/bin/muselens-ops" "$@" 2>&1; }
prepare() { ops prepare --home "$home" --photos "$work/photos" --address "$address" --port $port --time-zone "$zone" "$@"; }
sql() { docker exec -u postgres "$own" psql -XqAt -d muselens -c "$1"; }

echo '== without --yes it only tells'
code=0; said=$(prepare) || code=$?
[[ $code == 4 && $said == *"$zone"* && ! -e $home ]] || fail "$code $said"
[[ -z $(ls -A "$work/photos") ]] || fail 'the photo folder was marked'
said=$(prepare --photos "$work/nowhere") && fail 'a photo folder that is not there'

echo '== a run that is cut goes on'
prepare --yes > "$work/cut.log" &
cut=$!
for ((i = 0; i < 600; i++)); do [[ ! -e $home/settings/operator.env ]] || break; sleep 0.1; done
sleep 1
# Only the one of this test: the check of the backup runs beside it, with the same account.
pkill -KILL -u $uid -f "^$work/bin/muselens-ops " || true
wait $cut || true
made=$(cat "$home/settings/postgres_runtime_dsn")
said=$(prepare --yes) || fail "$said"
[[ $said == *server-prepared* && $(cat "$home/settings/postgres_runtime_dsn") == "$made" ]] || fail "$said"

echo '== the database has what a new one begins with, and no password of its superuser is left'
[[ $(sql "SELECT document->'publication'->>'calendar_timezone' FROM library.settings WHERE category='policy' AND active") == "$zone" ]] ||
    fail 'the first configuration'
[[ $(sql "SELECT archive_uuid FROM library.storage_roots WHERE enabled") == "$(cat "$work/photos/.instagram-archive-id")" ]] || fail 'the photo folder'
[[ $(sql "SELECT count(*) FROM pg_authid WHERE rolname='postgres' AND rolpassword IS NULL") == 1 ]] || fail 'the superuser'
[[ ! -e $home/settings/database/password ]] || fail 'the first password stayed'
[[ -z $(docker exec "$own" cat /var/lib/postgresql/muselens/password) ]] || fail 'the first password stayed beside the records'
[[ -z $(find "$home" -perm /077 ! -type l) ]] || fail 'others can read the settings'
docker port "$own" | grep -q "^5432/tcp -> $address:5432$" || fail "where PostgreSQL listens: $(docker port "$own")"

echo '== once more changes nothing, and the database comes back after a restart'
before=$(sql "SELECT count(*),max(id) FROM library.settings WHERE name<>'life'")
docker restart "$own" >/dev/null
said=$(prepare --yes) || fail "$said"
[[ $(sql "SELECT count(*),max(id) FROM library.settings WHERE name<>'life'") == "$before" ]] || fail 'the second run wrote something'

echo '== a container that is gone comes back with the records of its volume, without a password again'
docker rm --force "$own" >/dev/null
said=$(prepare --yes) || fail "$said"
[[ $(sql "SELECT count(*),max(id) FROM library.settings WHERE name<>'life'") == "$before" ]] || fail 'the records did not come back'
[[ $(sql "SELECT count(*) FROM pg_authid WHERE rolname='postgres' AND rolpassword IS NULL") == 1 ]] || fail 'the superuser after it came back'
[[ ! -e $home/settings/database/password ]] || fail 'the password after it came back'

echo '== a database that is lost with its volume comes back from a backup'
mkdir -p "$home/current" && chown $uid:$uid "$home/current"
operator() { ops --project-root "$home/current" --environment-file "$home/settings/operator.env" "$@"; }
said=$(operator backup) || fail "$said"
dump=$(find "$home/backups" -name '*.dump' | sort | tail -1)
said=$(operator restore --backup "$dump" --yes) && fail 'restored over records'
[[ $(sql "SELECT count(*),max(id) FROM library.settings WHERE name<>'life'") == "$before" ]] || fail 'the refused restore wrote something'
docker rm --force "$own" >/dev/null && docker volume rm "$own" >/dev/null
said=$(operator restore --backup "$dump" --yes) || fail "$said"
[[ $(sql "SELECT count(*),max(id) FROM library.settings WHERE name<>'life'") == "$before" ]] || fail 'the restored records'
[[ $(sql "SELECT count(*) FROM pg_authid WHERE rolname='postgres' AND rolpassword IS NULL") == 1 ]] || fail 'the superuser after the restore'
[[ ! -e $home/settings/database/password ]] || fail 'the password after the restore'

echo '== a computer that is lost with everything on it comes back from a locked copy and the kept key'
mkdir -p "$home/updates/shared" && chown -R $uid:$uid "$home/updates"
recovery=$(operator recovery-key --show | sed -n 's/^recovery-key //p')
said=$(operator recovery-key --saved "${recovery: -6}") || fail "$said"
# The one that the owner chose on the screen is theirs alone, so it does not come back.
as_operator mkdir -p -m 700 "$home/settings/database-settings"
as_operator sh -c "umask 077; echo chosen > '$home/settings/database-settings/admin_password'"
said=$(operator backup) || fail "$said"
dump=$(ls -t "$home"/backups/*.dump | head -1)
as_operator mkdir -m 700 "$work/kept"
as_operator cp -p "$dump" "$dump.sha256" "$dump.manifest.json" "$work/kept/"
# Everything but the keys, which are written again.
settings() { (cd "$home/settings" && find . -type f ! -name '*recovery-keys*' -printf '%m %p ' -exec sha256sum {} \; | sort -k2); }
rm "$home/settings/database-settings/admin_password"
was=$(settings)
docker rm --force "$own" >/dev/null && docker volume rm "$own" >/dev/null
rm -rf -- "$home"
returned() { as_operator "$work/bin/muselens-ops" restore-settings --backup "$work/kept/${dump##*/}" --key-file - "$@" 2>&1 <<< "$recovery"; }
code=0; said=$(returned) || code=$?
[[ $code == 4 && ! -e $home ]] || fail "looking at the settings: $code $said"
said=$(returned --yes) || fail "$said"
[[ $(settings) == "$was" ]] || fail 'the settings that came back'
as_operator mkdir -p -m 700 "$home/backups" "$home/current"
as_operator cp -p "$work/kept"/* "$home/backups/"
said=$(operator restore --backup "$dump" --yes) || fail "$said"
[[ $(sql "SELECT count(*),max(id) FROM library.settings WHERE name<>'life'") == "$before" ]] || fail 'the records of the new computer'
rmdir "$home/current"

[[ $(sql "SELECT document->>'value' FROM library.settings WHERE category='app' AND name='all/language' AND active") == en ]] || fail 'a new server speaks English'
[[ $(sql "SELECT document->>'stage' FROM library.settings WHERE category='speed' AND name='collection' AND active") == normal ]] || fail 'a new server begins with the medium limit'

echo '== another home gets neither this database nor its container'
said=$(ops prepare --home "$work/other" --photos "$work/photos" --address "$address" --port $port --time-zone UTC --yes) && fail 'a second server took the database'
[[ $said == *"$own"* && ! -e $work/other ]] || fail "$said"

if [[ -n $package ]]; then
    echo '== the server of the package runs on it'
    cp "$package" "$work/server.tar" && chmod 644 "$work/server.tar"
    said=$(ops install --home "$home" --package "$work/server.tar" --yes) || {
        docker ps --all --filter label=com.docker.compose.project=muselens >&2
        docker ps -aq --filter label=com.docker.compose.project=muselens | xargs -r docker logs --tail 40 >&2
        as_operator env "MUSELENS_IMAGE_TAG=$(basename "$(readlink "$home/current")" | sed 's/^/build-/')" \
            docker compose --env-file "$home/settings/server.env" --file "$home/current/compose.unified.yaml" up --detach >&2 || true
        fail "$said"
    }
    # The key was kept already, above.
    [[ $said != *'recovery-key'* ]] || fail "the backups are locked already: $said"
    [[ $said == *"address: http://$address:$port"* && $said == *"units --home $home"* ]] || fail "what comes next: $said"
    server=$(docker ps -q --filter label=com.docker.compose.project=muselens)
    said=$(docker exec "$server" muselens server --json overview 2>&1) || fail "the first sign-in: $said"
    curl --silent --show-error --fail --insecure --tlsv1.3 --output /dev/null "https://$address:$port/healthz" || fail 'nothing is encrypted'
    for ((i = 0; i < 90; i++)); do
        state=$(sql "SELECT verification_status FROM library.storage_roots")
        [[ $state != healthy ]] || break
        sleep 1
    done
    [[ $state == healthy ]] || { docker logs --tail 40 "$server" >&2; fail "the photo folder is $state"; }
    docker exec "$server" muselens server database verify >/dev/null || fail 'the records'
    if [[ ${#then[@]} -gt 0 ]]; then
        echo '== a new app saves its first photo on it'
        "${then[@]}" "http://$address:$port" admin "$home/settings/admin_password" "$work/photos" || { docker logs --tail 40 "$server" >&2; fail 'the first photo'; }
    fi
    # Another server names itself in the photo folder. Then this one waits until the owner decides.
    ours() { as_operator "$home/bin/muselens-ops" --project-root "$home/current" --environment-file "$home/settings/operator.env" archive-owner "$@" 2>&1; }
    until_state() { for ((i = 0; i < 90; i++)); do state=$(sql "SELECT verification_status FROM library.storage_roots"); [[ $state != "$1" ]] || return 0; sleep 1; done; fail "the photo folder is $state"; }
    said=$(ours) && [[ $said == 'archive-owner this-server' ]] || fail "$said"
    echo 22222222-2222-4222-8222-222222222222 > "$work/photos/.muselens-server"
    until_state unavailable
    said=$(ours) && [[ $said == 'archive-owner another-server' ]] || fail "$said"
    said=$(ours --take) && [[ $said == 'archive-owner this-server-soon' ]] || fail "$said"
    until_state healthy
    said=$(ours) && [[ $said == 'archive-owner this-server' ]] || fail "$said"
    as_operator "$home/bin/muselens-ops" --project-root "$home/current" --environment-file "$home/settings/operator.env" backup || fail 'the first backup'
    units=$(ops units --home "$home") || fail "$units"
    sh -n <<< "$units" || fail 'the commands for systemd'
    [[ $units == *"User=$uid"* && $units == *"$zone"* && $units == *"$home/current/bin"* && $units != *@HOME@* ]] || fail "$units"
    said=$(prepare --yes) && fail 'prepared over a server'
    [[ $said == *'installed here already'* ]] || fail "$said"
    docker rm --force "$server" >/dev/null
    docker images -q muselens-backend | sort -u | xargs -r docker rmi --force >/dev/null
fi
echo 'First install checks passed'
