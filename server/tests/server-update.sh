#!/usr/bin/env bash
# The automatic update of the server with real Docker, the real Compose file and a
# disposable TLS PostgreSQL. GitHub and the server program are stand-ins: the stand-in
# server is a small web server that answers /healthz and /readyz as the real one does.
#   cargo build --locked -p muselens-ops --bin muselens-ops --example update-fixture
#   bash tests/server-update.sh target/debug
set -euo pipefail
# The tests read what is said in Korean, so they find a phrase that nobody translated.
export MUSELENS_LANGUAGE=ko
usage() { sed -n '2,/^set /{/^set /!p;}' "$0" >&2; exit 2; }
[[ $# == 1 ]] || usage
programs=$(realpath "$1")
cd "$(dirname "$0")/.."
[[ $(id -u) == 0 ]] || { echo 'Run as root (user switch).' >&2; exit 1; }
[[ -z $(docker ps -aq --filter label=com.docker.compose.project=muselens) ]] ||
    { echo 'A real server runs here. This test uses its project name.' >&2; exit 1; }
uid=61000
docker_gid=$(stat -c %g /var/run/docker.sock)
client_image='postgres:18-alpine@sha256:77f585114c32fbca283dc835b0596f4e52b51b4c6662d7810b2f4084f60a1873'
web_image='busybox:1.37.0'
work=$(mktemp -d /tmp/muselens-update.XXXXXXXX)
name=muselens-test-update-${work##*.}
image=muselens-backend
serving=
cleanup() {
    [[ -z $serving ]] || kill "$serving" 2>/dev/null || true
    docker ps -aq --filter label=com.docker.compose.project=muselens | xargs -r docker rm --force >/dev/null
    docker network rm muselens_default >/dev/null 2>&1 || true
    docker rm --force --volumes "$name" >/dev/null 2>&1 || true
    docker network rm "$name" >/dev/null 2>&1 || true
    docker images -q --filter "label=muselens.test=$name" | sort -u | xargs -r docker rmi --force >/dev/null
    rm -rf -- "$work"
}
trap cleanup EXIT
fail() {
    echo "FAILED: $*" >&2
    cat "$work/unified/updates/shared/status.json" "$work/serve.log" >&2 2>/dev/null || true
    exit 1
}

source tests/fixtures/compact-database.sh
old=$(cat "$dir/identity.sha256")
# The host's address on Docker's own network stands for its address at home.
bind=$(docker network inspect bridge -f '{{(index .IPAM.Config 0).Gateway}}')
port=18081

home=$work/unified
# As `muselens-ops install` leaves it. The last part here tries that itself.
settings=$home/settings release=$home/releases/160
mkdir -p "$work"/{backups,evidence,staging,archive,shop} "$settings/database-settings" "$release/bin" "$home/updates"/{shared,answers}
cat >> "$work/private/operator.env" <<EOF
MUSELENS_LOG_DRIVER=local
MUSELENS_BIND_ADDRESS=$bind
MUSELENS_HTTP_PORT=$port
MUSELENS_DEPLOY_WAIT_SECONDS=30
EOF
for role in runtime schema backup; do mv "$work/private/${role}_dsn" "$settings/${role^^}"; done
sed -E "s#$work/private/(runtime|schema|backup)_dsn#$settings/\U\1#" "$work/private/operator.env" > "$settings/operator.env"
rm "$work/private/operator.env"
printf fixture-token > "$work/private/github-token"
echo MUSELENS_IMAGE_TAG=first > "$release/release.env"
cat > "$settings/server.env" <<EOF
MUSELENS_UPDATES_DIR=$home/updates
MUSELENS_DATABASE_SETTINGS_DIR=$settings/database-settings
MUSELENS_BIND_ADDRESS=$bind
MUSELENS_HTTP_PORT=$port
MUSELENS_POSTGRES_DATABASE=muselens_db
MUSELENS_POSTGRES_HOST=$address
MUSELENS_POSTGRES_ADDRESS=$address
MUSELENS_ADMIN_USERNAME=fixture
MUSELENS_ADMIN_FQDN=profiles.example.org
MUSELENS_TRUSTED_EDGE_ADDRESS=$bind
MUSELENS_ARCHIVE_UUID=11111111-1111-4111-8111-111111111111
MUSELENS_CONTAINER_UID=$uid
MUSELENS_CONTAINER_GID=$uid
MUSELENS_POSTGRES_CA_FILE=$work/private/ca.crt
MUSELENS_STAGING_HOST_PATH=$work/staging
MUSELENS_ARCHIVE_HOST_PATH=$work/archive
MUSELENS_STANDALONE_RUNTIME_DSN_FILE=$settings/RUNTIME
MUSELENS_ADMIN_PASSWORD_FILE=$work/private/admin
MUSELENS_SESSION_SECRET_FILE=$work/private/session
MUSELENS_TOKEN_DERIVATION_SECRET_FILE=$work/private/token
EOF
# The real file, for a machine with fewer processors and without a mounted archive.
sed -E 's/^( +cpus:).*/\1 0.5/; s/, propagation: rslave//' compose.unified.yaml > "$work/compose.unified.yaml"
cp "$work/compose.unified.yaml" "$release/"
echo 160 > "$release/bin/muselens-ops"
ln -s releases/160 "$home/current"
ln -s current/bin "$home/bin"
echo '{"installed":{"version":"0.00.11","build":160}}' > "$home/updates/memory.json"
cp "$programs/muselens-ops" "$programs/examples/update-fixture" "$work/"
chmod 755 "$work" "$work/muselens-ops" "$work/update-fixture"
chmod 700 "$work"/{private,backups,evidence}
chmod 600 "$work/private"/* "$release/release.env" "$settings"/{*.env,RUNTIME,SCHEMA,BACKUP}
chown -R $uid:$uid "$work"/{private,backups,evidence,staging,archive,shop,unified}

# A stand-in server: it answers with its version, or not at all.
server_image() { # tag version healthy build
    mkdir -p "$work/image"
    printf '{"status":"ok","version":"%s","build":%s,"commit":null,"database":4}' "$2" "${4:-1}" > "$work/image/healthz"
    printf ready > "$work/image/readyz"
    cat > "$work/image/Dockerfile" <<EOF
FROM $web_image
LABEL muselens.test=$name
COPY healthz readyz /www/
HEALTHCHECK --interval=1s --retries=3 CMD ["$3"]
ENTRYPOINT ["httpd","-f","-p","8080","-h","/www"]
EOF
    docker build -q -t "$image:$1" "$work/image" >/dev/null
}
publish() { # version build database healthy
    local package=$work/package
    rm -rf "$package" && mkdir -p "$package"/{bin,database}
    server_image "build-$2" "$1" "${4:-true}"
    docker save "$image:build-$2" | gzip -1 > "$package/image.tar.gz"
    docker rmi "$image:build-$2" >/dev/null
    cp "$work/compose.unified.yaml" "$package/"
    cp "$work/scripts"/*.sql "$package/database/"
    echo "$2" > "$package/bin/muselens-ops"
    chmod 700 "$package/bin/muselens-ops"
    tar --sort=name --owner=0 --group=0 -cf "$work/shop/server.tar" -C "$package" .
    head -c 100000 /dev/urandom > "$work/shop/MuseLens.dmg"
    "$work/update-fixture" publish "$work/shop" "$1" "$2" "$3"
    chmod 644 "$work/shop"/*
}
as_operator() {
    setpriv --reuid=$uid --regid=$uid --groups="$docker_gid" env HOME=/tmp "$@"
}
hub=http://127.0.0.1:18090
pass() { as_operator "$work/update-fixture" pass "$home" "$home/settings/operator.env" "$hub" "$work/private/github-token"; }
status() { sed -E "s/.*\"$1\":(\"([^\"]*)\"|([0-9]+)).*/\2\3/;t;s/.*//" "$home/updates/shared/status.json"; }
answers() { curl -fsS --noproxy '*' "http://$bind:$port/healthz" | sed -E 's/.*"version":"([^"]*)".*/\1/'; }
product() { run_sql -c "SELECT document->>'build' FROM library.settings WHERE category='deployment' AND name='product' AND active"; }
identity() { run_sql < "$dir/identity.sql"; }
finds() { # version build database, what must be true after a pass
    [[ $(answers) == "$1" ]] || fail "version $(answers), not $1"
    [[ $(readlink "$home/current") == "releases/$2" ]] || fail "current is $(readlink "$home/current")"
    [[ $(identity) == "$3" ]] || fail 'database'
}

# The changes of a later release, there and back, under the names of the two schemas.
mkdir "$work/scripts"
there='ALTER TABLE library.photos ADD update_fixture text;'
new=$({ echo "BEGIN; $there"; cat "$dir/identity.sql"; echo '; ROLLBACK;'; } | run_sql)
[[ ${#new} == 64 && $new != "$old" ]] || fail 'the changed schema'
change() { # from to statement
    printf '\\set ON_ERROR_STOP on\nBEGIN;\n\\if :{?export_file}\n\\else\nSELECT 1/0;\n\\endif\n%s\nUPDATE library.settings SET document=jsonb_build_object($$sha256$$,$$%s$$::text) WHERE id=-3;\nCOMMIT;\n' \
        "$3" "$2" > "$work/scripts/${1:0:16}-${2:0:16}.sql"
}
change "$old" "$new" "$there"
change "$new" "$old" 'ALTER TABLE library.photos DROP update_fixture;'
# One more version further, with no script that goes there at once.
further='ALTER TABLE library.photos ADD update_fixture_2 text;'
far=$({ echo "BEGIN; $there $further"; cat "$dir/identity.sql"; echo '; ROLLBACK;'; } | run_sql)
[[ ${#far} == 64 && $far != "$new" ]] || fail 'the schema after the changed one'
change "$new" "$far" "$further"
change "$far" "$new" 'ALTER TABLE library.photos DROP update_fixture_2;'
cp operations/sql/product-release.sql "$work/scripts/"

finish_work() { run_sql -c "UPDATE library.job_runs SET lease_expires_at=now()"; }
finish_work

echo '== the present server is left alone while nothing is published'
server_image first 0.00.11 true
as_operator docker compose --project-name muselens --env-file "$settings/server.env" --env-file "$release/release.env" \
    --project-directory "$release" --file "$release/compose.unified.yaml" up -d --wait --no-build --pull never >"$work/first.log" 2>&1 || { cat "$work/first.log"; fail "the first server did not start"; }
finds 0.00.11 160 "$old"
setpriv --reuid=$uid --regid=$uid --clear-groups "$work/update-fixture" serve "$work/shop" "${hub#http://}" > "$work/serve.log" &
serving=$!
for ((i = 0; i < 50; i++)); do grep -q listening "$work/serve.log" && break; sleep 0.1; done
pass
[[ $(status state) == up_to_date && -z $(status problem) ]] || fail 'nothing is published yet'

echo '== a published version is installed, after a backup, and offered to apps'
publish 0.00.12 161 "$old"
# A part from a pass that was cut off is not fetched again.
as_operator mkdir -p "$home/updates/inbox/161"
head -c 5000 "$work/shop/server.tar" | as_operator tee "$home/updates/inbox/161/server.tar.partial" >/dev/null
pass
finds 0.00.12 161 "$old"
grep -q '^server.tar from 5000$' "$work/serve.log" || fail 'the download did not go on'
[[ $(ls "$work/backups"/*before-update*.dump | wc -l) == 1 && -z $(find "$work/backups" -name '*scheduled*') ]] || fail 'no backup of its own kind'
[[ $(status apps) == 161 ]] || fail 'apps'
cmp "$home/updates/shared/apps/161/MuseLens.dmg" "$work/shop/MuseLens.dmg"
[[ $(cat "$home/bin/muselens-ops") == 161 && -x $home/bin/muselens-ops ]] || fail 'the programs'
[[ $(product) == 161 ]] || fail 'the version in the database'

echo '== the daily backup runs with the programs of the present release'
as_operator "$work/muselens-ops" --project-root "$home/current" --environment-file "$home/settings/operator.env" \
    backup --scheduled | grep -q '^backup-ok ' || fail 'the daily backup'
[[ $(cut -c1-10 "$home/updates/shared/backed-up") == $(date -u +%F) ]] || fail 'the server cannot see the backup'

echo '== a version that does not answer is taken back'
publish 0.00.13 162 "$old" false
pass
finds 0.00.12 161 "$old"
[[ $(status problem) == went_back ]] || fail 'the problem is not told'
[[ $(status apps) == 161 ]] || fail 'apps got a server that does not exist'

echo '== running work is waited for'
publish 0.00.14 163 "$old"
run_sql -c "UPDATE library.job_runs SET lease_expires_at=now()+interval '1 hour' WHERE id=(SELECT min(id::text)::uuid FROM library.job_runs)"
pass
finds 0.00.12 161 "$old"
[[ $(status state) == waiting_for_work ]] || fail 'it did not wait'
finish_work
pass
finds 0.00.14 163 "$old"
[[ $(product) == 163 ]] || fail 'the version in the database'

echo '== a server of a checkout runs before it is published, and the published one comes back'
checkout=$work/checkout
stand=$checkout/server
mkdir -p "$checkout/scripts" "$stand/crates/core/src/base" "$stand/crates/postgres/sql/compact" "$work/tools"
cp ../scripts/try-server.sh "$checkout/scripts/"
cp "$work/compose.unified.yaml" "$stand/"
checked_out() { # version healthy, build that it says
    printf 'pub const SERVER_VERSION: &str = "%s";\npub const SERVER_BUILD: i64 = 1;\npub const DATABASE_VERSION: i64 = 4;\n' "$1" > "$stand/crates/core/src/base/product.rs"
    server_image unused "$1" "$2" "${3:-1}"
    cp "$work/image/healthz" "$work/image/readyz" "$stand/"
    # In place of the program: one that says yes, and knows the database of its checkout.
    printf '#!/bin/sh\n# trial %s\n' "$(cat "$stand/crates/postgres/sql/compact/identity.sha256")" > "$stand/muselens-ops"
    { sed "s/^FROM .*/& AS unified/" "$work/image/Dockerfile"; printf 'FROM scratch AS compact-operations\nCOPY muselens-ops /\n'; } > "$stand/Dockerfile"
}
echo "$old" > "$stand/crates/postgres/sql/compact/identity.sha256"
cp "$dir/identity.sql" "$stand/crates/postgres/sql/compact/"
mkdir -p "$stand/scripts" && cp scripts/database-way.sh "$stand/scripts/"
mkdir -p "$stand/operations/sql/changes" && touch "$stand/operations/sql/changes/none.sql"
printf '#!/bin/sh\n[ "$1" = show ] && echo "{ path=%s/current/bin/muselens-ops ; argv[]=muselens-ops update --home %s --token-file none ; ignore_errors=no }"\n' "$home" "$home" > "$work/tools/systemctl"
# Its pauses are for claims that are on their way. The stand-in server gets none.
printf '#!/bin/sh\nexec /bin/sleep 0.5\n' > "$work/tools/sleep"
chmod -R a+rX "$checkout" "$work/tools" && chmod 755 "$work/tools"/{systemctl,sleep}
as_operator cp "$work/muselens-ops" "$home/current/bin/"
as_operator mkdir -p "$work/staging/home"
try() { as_operator env HOME="$work/staging/home" PATH="$work/tools:$PATH" bash "$checkout/scripts/try-server.sh" "$@"; }
tried() { docker ps --filter label=com.docker.compose.project=muselens --format '{{.Image}}' | grep -q ":trial-"; }
checked_out 0.00.31 true
before=$(sha256sum "$home/updates/memory.json")
try
finds 0.00.31 163 "$old"
[[ $(sha256sum "$home/updates/memory.json") == "$before" ]] || fail 'the memory of the updater'
[[ $(status state) == up_to_date && $(status apps) == 163 ]] || fail 'the status after a trial'
pass
finds 0.00.31 163 "$old"
[[ $(status state) == up_to_date && -z $(status problem) ]] || fail 'the updater does not leave a trial alone'

echo '== a trial that replaces a trial has a backup, too, or does not happen'
made() { ls "$work/backups"/*before-update*.dump | wc -l; }
before=$(made)
checked_out 0.00.311 true
said=$(try)
[[ $said == *'No new backup. The last one: 20'* && $(made) == "$before" ]] || fail 'a backup from just now is enough'
touch -d '27 hours ago' "$work/backups"/*.manifest.json
as_operator chmod 500 "$work/backups"
! try || fail 'a trial without a backup'
as_operator chmod 700 "$work/backups"
finds 0.00.311 163 "$old"
[[ $(status state) == up_to_date ]] || fail 'the status after a failed backup'
checked_out 0.00.31 true
said=$(try)
[[ $said == *'A new one is made.'* && $(made) == $((before + 1)) ]] || fail 'no backup before a trial replaced a trial'
finds 0.00.31 163 "$old"

echo '== one that does not answer is replaced by the trial before, and a database change is refused'
checked_out 0.00.32 true 2
said=$(try 2>&1) && fail 'a trial that says another number'
[[ $said == *'not as "build":1'* ]] || { echo "$said"; fail 'why it was not taken'; }
finds 0.00.31 163 "$old"
checked_out 0.00.32 false
! try || fail 'a broken trial'
finds 0.00.31 163 "$old"
tried || fail 'the trial before'
echo "$new" > "$stand/crates/postgres/sql/compact/identity.sha256"
! try || fail 'a trial with another database'
finds 0.00.31 163 "$old"
echo "$old" > "$stand/crates/postgres/sql/compact/identity.sha256"

echo '== a changed database goes in with the word for it, with a program that knows it, and comes back'
tools() { cat "$home/current/bin/muselens-ops"; }
mkdir -p "$stand/operations/sql/changes"
cp "$work/scripts/${old:0:16}-${new:0:16}.sql" "$stand/operations/sql/changes/"
echo "$new" > "$stand/crates/postgres/sql/compact/identity.sha256"
checked_out 0.00.41 true
! try database || fail 'a change without a way back'
cp "$work/scripts/${new:0:16}-${old:0:16}.sql" "$stand/operations/sql/changes/"
! try || fail 'a change without the word for it'
finds 0.00.31 163 "$old"
kept() { ls "$work/backups"/*.dump | grep -vcE 'scheduled|before-update' || true; }
before=$(kept) published=$(sha256sum < "$home/current/bin/muselens-ops")
checked_out 0.00.41 false
! try database || fail 'a broken trial with a changed database'
finds 0.00.31 163 "$old"
[[ $(sha256sum < "$home/current/bin/muselens-ops") == "$published" ]] || fail 'the program after a broken trial'
[[ $(kept) == $((before + 1)) ]] || fail 'no kept backup'
[[ -n $(find "$work/backups" -name '*-before-change-*.dump') ]] || fail 'the backup is not one from before a change'
echo 'SELECT 1/0;' > "$stand/operations/sql/changes/${old:0:16}-${new:0:16}.sql"
checked_out 0.00.41 true
! try database || fail 'a change that fails'
finds 0.00.31 163 "$old"
cp "$work/scripts/${old:0:16}-${new:0:16}.sql" "$stand/operations/sql/changes/"
# A full disk, or a power cut, between the change of the database and that of the program.
cat > "$work/tools/install" <<EOF
#!/bin/sh
for last; do :; done
if [ "\${last%/bin/muselens-ops.next}" != "\$last" ]; then
    [ ! -e "$work/cut" ] || kill -9 \$PPID
    if [ -e "$work/full" ]; then head -c 1000 "\$3" > "\$last"; exit 1; fi
fi
exec /usr/bin/install "\$@"
EOF
chmod 755 "$work/tools/install"
restarts() { docker ps --all --quiet --filter label=com.docker.compose.project=muselens | xargs docker inspect --format '{{.HostConfig.RestartPolicy.Name}} {{.State.Running}}'; }
touch "$work/full"
! try database || fail 'a change on a full disk'
rm "$work/full"
finds 0.00.31 163 "$old"
[[ $(sha256sum < "$home/current/bin/muselens-ops") == "$published" ]] || fail 'the program after a full disk'
[[ $(sha256sum < "$home/current/bin/muselens-ops.published") == "$published" ]] || fail 'the published program is not kept whole'
[[ $(restarts) == 'unless-stopped true' ]] || fail 'what Docker does after a restart'
echo '== one that was cut off between the database and the program comes back'
touch "$work/cut"
! try database || fail 'a change that is cut off'
rm "$work/cut"
[[ $(restarts) == 'always false' ]] || fail 'the server stays down after a power cut'
docker ps --all --quiet --filter label=com.docker.compose.project=muselens | xargs docker start >/dev/null
try published
finds 0.00.14 163 "$old"
[[ $(sha256sum < "$home/current/bin/muselens-ops") == "$published" ]] || fail 'the program after going back from a cut'
as_operator sh -c "date -u +%Y-%m-%dT%H:%M:%SZ > '$home/updates/shared/backed-up'"
try database
finds 0.00.41 163 "$new"
[[ ! -e $home/updates/shared/backed-up ]] || fail 'the note of a program that is gone'
[[ $(tools) == *"trial $new"* ]] || fail 'the daily backup does not know the database'
[[ -z $(ls -d "$work/staging/home/muselens-try"/sql.* 2>/dev/null) ]] || fail 'a file with a password stayed'
checked_out 0.00.42 true
try
finds 0.00.42 163 "$new"
echo "$old" > "$stand/crates/postgres/sql/compact/identity.sha256"
checked_out 0.00.31 true
! try || fail 'an older checkout took the change back by itself'
finds 0.00.42 163 "$new"
rm -r "$stand/operations"
# Also after the updater gave the apps a newer release, which removes the packages of this one.
mv "$home/updates/shared/apps/163" "$work/apps-163"
noted=$(date -u +%Y-%m-%dT%H:%M:%SZ)
as_operator sh -c "echo $noted > '$home/updates/shared/backed-up'"
try published
[[ $(<"$home/updates/shared/backed-up") == "$noted" ]] || fail 'the last backup is forgotten though the program notes them'
mv "$work/apps-163" "$home/updates/shared/apps/163"
finds 0.00.14 163 "$old"
[[ $(sha256sum < "$home/current/bin/muselens-ops") == "$published" ]] || fail 'the program after going back'

echo '== `back` is the one that ran right before, and once more the other way'
echo "$old" > "$stand/crates/postgres/sql/compact/identity.sha256"
checked_out 0.00.35 true
try
finds 0.00.35 163 "$old"
said=$(try back)
[[ $said == *'Back to the published server.'* ]] || { echo "$said"; fail 'which one comes back'; }
finds 0.00.14 163 "$old"
try back
finds 0.00.35 163 "$old"
checked_out 0.00.36 true
try
said=$(try back)
[[ $said == *'Back to 0.00.35 build 1 (trial-'*'runs again: 0.00.35 build 1.'* ]] || { echo "$said"; fail 'which one comes back'; }
finds 0.00.35 163 "$old"
try back now
finds 0.00.36 163 "$old"

echo '== `back` changes nothing when the one before has another database, is not known or has no image'
refused() { # what it says
    local running
    running=$(docker ps --quiet --no-trunc --filter label=com.docker.compose.project=muselens)
    ! said=$(try back 2>&1) || fail "went back: $1"
    [[ $said == *"$1"*'Nothing was changed'* ]] || { echo "$said"; fail "why it did not go back: $1"; }
    [[ $(docker ps --quiet --no-trunc --filter label=com.docker.compose.project=muselens) == "$running" ]] || fail 'the server was replaced'
}
echo "$new" > "$stand/crates/postgres/sql/compact/identity.sha256"
mkdir -p "$stand/operations/sql/changes"
cp "$work/scripts/${old:0:16}-${new:0:16}.sql" "$work/scripts/${new:0:16}-${old:0:16}.sql" "$stand/operations/sql/changes/"
checked_out 0.00.41 true
try database
refused "The server before is 0.00.36 build 1 (trial-"
[[ $said == *"${old:0:16}, but the present one is ${new:0:16}"* ]] || fail 'which databases'
finds 0.00.41 163 "$new"
checked_out 0.00.42 true
try
try back
finds 0.00.41 163 "$new"
# Both are broken. Neither the way there nor the way back touches the database.
server_image broken 0.00.42 false
before_tag=$(sed -n 's/^MUSELENS_IMAGE_TAG=//p' "$home/trial-before/release.env")
docker tag muselens-backend:broken "muselens-backend:$before_tag"
docker ps -q --filter label=com.docker.compose.project=muselens | xargs docker stop --time 1 >/dev/null
! try back || fail 'a broken one before'
finds 0.00.41 163 "$new"
docker rmi "muselens-backend:$before_tag" >/dev/null
refused 'but its image is gone'
mv "$home/trial-before" "$work/trial-before"
refused 'It is not known which server ran before this one'
mv "$work/trial-before" "$home/trial-before"
finds 0.00.41 163 "$new"
try published
finds 0.00.14 163 "$old"
refused "${new:0:16}, but the present one is ${old:0:16}"
rm -r "$stand/operations"

echo '== a trial two databases further goes there and back over both, also when the second one fails'
mkdir -p "$stand/operations/sql/changes"
cp "$work/scripts"/*-*.sql "$stand/operations/sql/changes/"
rm -f "$stand/operations/sql/changes/product-release.sql"
echo "$far" > "$stand/crates/postgres/sql/compact/identity.sha256"
checked_out 0.00.43 true
second="$stand/operations/sql/changes/${new:0:16}-${far:0:16}.sql"
echo 'SELECT 1/0;' > "$second"
! try database || fail 'a trial whose second change fails'
finds 0.00.14 163 "$old"
cp "$work/scripts/${second##*/}" "$second"
# A power cut after the first of both.
as_operator cp "$home/current/bin/muselens-ops" "$home/current/bin/muselens-ops.published"
run_sql -v export_file=/dev/null < "$work/scripts/${old:0:16}-${new:0:16}.sql"
rm -f "$home/trial-database/programs/$new"
try published
finds 0.00.14 163 "$old"
try database
finds 0.00.43 163 "$far"
try published
finds 0.00.14 163 "$old"
[[ $(sha256sum < "$home/current/bin/muselens-ops") == "$published" ]] || fail 'the program after going back two databases'
rm -r "$stand/operations"
echo "$old" > "$stand/crates/postgres/sql/compact/identity.sha256"
checked_out 0.00.31 true
try
finds 0.00.31 163 "$old"

echo '== a trial waits for running work, and new work is held back'
checked_out 0.00.33 true
run_sql -c "UPDATE library.job_runs SET lease_expires_at=now()+interval '1 hour' WHERE id=(SELECT min(id::text)::uuid FROM library.job_runs)"
try > "$work/try.log" 2>&1 &
trying=$!
for ((i = 0; i < 900; i++)); do [[ $(status state) != waiting_for_work ]] || break; sleep 0.1; done
[[ $(status state) == waiting_for_work ]] || { cat "$work/try.log"; fail 'new work is not held back'; }
sleep 3 # Several looks at the work.
finds 0.00.31 163 "$old"
finish_work
wait $trying || { cat "$work/try.log"; fail 'the trial after the work'; }
finds 0.00.33 163 "$old"
[[ $(docker images muselens-backend --format '{{.Tag}}' | grep -c '^trial-') == 2 ]] || fail 'not the present trial and the one before alone'

echo '== a second one at the same time is refused, and one that only builds changes nothing'
exec 7>> "$work/staging/home/muselens-try/run.lock"
flock 7
! try back || fail 'two at once'
exec 7>&-
try build
finds 0.00.33 163 "$old"
[[ $(docker images muselens-backend --format '{{.Tag}}' | grep -c '^trial-') == 2 ]] || fail 'an image of a build alone'

echo '== one that was cut off right after its start is known to the next one, which waits and goes back to it'
as_operator cp -a "$home/trial" "$home/trial-new"
as_operator sed -i 's/=.*/=trial-gone/' "$home/trial/release.env"
checked_out 0.00.34 false
said=$(try 2>&1) && fail 'a broken trial'
[[ $said == *'Waiting until nothing runs'* ]] || { echo "$said"; fail 'it did not wait for the one that runs'; }
finds 0.00.33 163 "$old"
! grep -q '=trial-gone' "$home/trial/release.env" || fail 'the one that was cut off has no place'
checked_out 0.00.33 true

echo '== a trial that broke is left at once, also with work that it never ends'
run_sql -c "UPDATE library.job_runs SET lease_expires_at=now()+interval '1 hour' WHERE id=(SELECT min(id::text)::uuid FROM library.job_runs)"
docker ps -q --filter label=com.docker.compose.project=muselens | xargs docker stop --time 1 >/dev/null
try published
finds 0.00.14 163 "$old"
finish_work
try
finds 0.00.33 163 "$old"

echo '== the published server comes back, and a published version replaces a trial'
try published
finds 0.00.14 163 "$old"
[[ ! -e $home/trial && $(docker images muselens-backend --format '{{.Tag}}' | grep -c '^trial-') == 1 ]] || fail 'only the one before is kept'
try published
try
finds 0.00.33 163 "$old"
publish 0.00.15 164 "$old"
pass
finds 0.00.15 164 "$old"
[[ $(status apps) == 164 ]] || fail 'apps after a trial'
# Without looking for work: the program of this release is a stand-in, which cannot.
try back now
finds 0.00.33 164 "$old"
try back now
finds 0.00.15 164 "$old"
[[ ! -e $home/trial ]] || fail 'the replaced trial stayed'
echo '== a change of the database waits for the owner'
agree() { printf '%s' "$1" | as_operator tee "$home/updates/answers/agreed" >/dev/null; }
publish 0.00.16 165 "$new" false
before=$(kept)
pass
finds 0.00.15 164 "$old"
[[ $(status state) == waiting_for_owner ]] || fail 'it did not wait for the owner'

echo '== a failed version takes its database change back'
agree 165
pass
finds 0.00.15 164 "$old"
[[ $(status problem) == went_back ]] || fail 'the problem is not told'
[[ $(kept) == $((before + 1)) ]] || fail 'no kept backup'

echo '== only the server is raised, and then only the app'
# The backups know the schema of their own source only, so this comes before the change of it.
cp "$work/shop/MuseLens.dmg" "$work/app"
publish 0.00.16 166 "$old"
cp "$work/app" "$work/shop/MuseLens.dmg"
"$work/update-fixture" publish-app "$work/shop" 164 0.00.16 166 "$old"
chmod 644 "$work/shop"/*
pass
finds 0.00.16 166 "$old"
[[ $(status apps) == 164 ]] || fail 'the apps got something new'
started=$(docker inspect -f '{{.State.StartedAt}}' "$(docker ps --quiet --filter label=com.docker.compose.project=muselens)")
head -c 100000 /dev/urandom > "$work/shop/MuseLens.dmg"
"$work/update-fixture" publish-app "$work/shop" 167 0.00.16 166 "$old"
chmod 644 "$work/shop"/*
pass
finds 0.00.16 166 "$old"
[[ $(status apps) == 167 ]] || fail 'the apps did not get theirs'
cmp "$home/updates/shared/apps/167/MuseLens.dmg" "$work/shop/MuseLens.dmg"
[[ $started == "$(docker inspect -f '{{.State.StartedAt}}' "$(docker ps --quiet --filter label=com.docker.compose.project=muselens)")" ]] ||
    fail 'the server was started again for an app'

echo '== a version with a changed database is installed'
# From here on the repository is public, and no key is there.
touch "$work/shop/public" && rm "$work/private/github-token"
publish 0.00.17 168 "$new"
pass
agree 168
pass
finds 0.00.17 168 "$new"
[[ $(product) == 168 ]] || fail 'the version in the database'

echo '== only the last two versions stay'
[[ $(ls "$home/releases" | tr '\n' ' ') == '166 168 ' ]] || fail "releases: $(ls "$home/releases")"
[[ -z $(docker images -q "$image:build-161") ]] || fail 'an old image stayed'
! grep -rq fixture-token "$home" || fail 'the key was written down'

echo '== a new computer gets the server from its package and the settings of the lost one'
docker ps -aq --filter label=com.docker.compose.project=muselens | xargs docker stop >/dev/null
fresh=$work/fresh
mkdir -p "$fresh/settings"
chown $uid:$uid "$fresh" "$fresh/settings"
for file in "$home/settings"/*; do
    [[ -f $file ]] || continue
    sed "s#$home/#$fresh/#g; s#$work/staging#$fresh/staging#g" "$file" | as_operator tee "$fresh/settings/${file##*/}" >/dev/null
done
chmod 600 "$fresh/settings"/*
lost=$home home=$fresh
ours=$("$work/muselens-ops" --version | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | head -1)
number=$(sed -n 's/^pub const SERVER_BUILD: i64 = \([0-9]*\);$/\1/p' crates/core/src/base/product.rs)
publish "$ours" "$number" "$old"
install_server() { as_operator "$work/muselens-ops" install --home "$fresh" --package "$work/shop/server.tar" "$@" 2>&1; }
! said=$(install_server --yes) || fail 'installed without the NAS'
[[ $said == *'Connect the NAS first'* ]] || fail "an empty folder instead of the NAS: $said"
echo fixture > "$work/archive/photo"
! said=$(install_server --yes) || fail 'installed beside a database of another release'
[[ $said == *'another schema'* ]] || fail "a database of another release: $said"
run_sql --set=export_file=/dev/null < "$work/scripts/${new:0:16}-${old:0:16}.sql"
code=0; said=$(install_server) || code=$?
[[ $code == 4 && $said == *'새로 만들 폴더는 2개'* && ! -e $fresh/releases ]] || fail "what it would do: $code $said"
said=$(install_server --yes) || fail "the first server of a new computer: $said"
finds "$ours" "$number" "$old"
[[ $(product) == "$number" && $(stat -c %a "$fresh/staging") == 700 ]] || fail 'what the first server left'
! docker inspect "$(docker ps --quiet --filter label=com.docker.compose.project=muselens)" | grep -qF "$lost/" ||
    fail 'the server uses the folder of the lost one'
! install_server --yes >/dev/null || fail 'installed over a server'
pass
finds "$ours" "$number" "$old"
[[ $(status state) == up_to_date && $(status apps) == "$number" ]] || fail 'the updater after the first server'

echo '== a server that was never published becomes the one that a broken publication comes back to'
# As the server is before its first publication: an old release that is remembered, and a trial.
as_operator mv "$fresh/releases/$number" "$fresh/releases/1"
as_operator ln -sfn releases/1 "$fresh/current"
as_operator sed -i "s/\"build\": $number\\b/\"build\": 1/; s/\"version\": \"$ours\"/\"version\": \"0.00.1\"/" "$fresh/updates/memory.json"
sed -i "s#$lost#$fresh#g" "$work/tools/systemctl"
as_operator cp "$work/muselens-ops" "$fresh/current/bin/"
checked_out 0.00.49 true
try
finds 0.00.49 1 "$old"
as_operator mv "$fresh/updates/memory.json" "$fresh/updates/memory-before.json"
said=$(install_server --yes) || fail "the package of the server that ran: $said"
finds "$ours" "$number" "$old"
# The way back, and once more.
as_operator mv "$fresh/updates/memory-before.json" "$fresh/updates/memory.json"
as_operator ln -sfn releases/1 "$fresh/current"
try
finds 0.00.49 1 "$old"
as_operator mv "$fresh/updates/memory.json" "$fresh/updates/memory-before.json"
said=$(install_server --yes) || fail "the same package once more: $said"
finds "$ours" "$number" "$old"
publish 0.00.50 $((number + 1)) "$old" false
pass
finds "$ours" "$number" "$old"
[[ $(status problem) == went_back ]] || fail 'the problem is not told'
publish 0.00.50 $((number + 2)) "$old"
pass
finds 0.00.50 $((number + 2)) "$old"
echo '== without GitHub the versions come from a folder that the settings name'
kill "$serving" && wait "$serving" 2>/dev/null || true
serving=
echo "MUSELENS_RELEASES_ADDRESS=file://$work/shop" >> "$home/settings/operator.env"
hub=settings
publish 0.00.51 $((number + 3)) "$old"
# The app is still on its way there.
mv "$work/shop/MuseLens.dmg" "$work/app"
head -c 5000 "$work/app" > "$work/shop/MuseLens.dmg"
chmod 644 "$work/shop/MuseLens.dmg"
pass
finds 0.00.50 $((number + 2)) "$old"
[[ $(status problem) == unreachable ]] || fail 'half a file is no reason to wait'
cp "$work/app" "$work/shop/MuseLens.dmg"
pass
finds 0.00.51 $((number + 3)) "$old"
[[ $(status apps) == $((number + 3)) && -z $(status problem) ]] || fail 'the apps from a folder'
printf ' ' >> "$work/shop/manifest.json"
pass
finds 0.00.51 $((number + 3)) "$old"
[[ $(status problem) == not_genuine ]] || fail 'a changed release in the folder'
echo 'Server update checks passed'
