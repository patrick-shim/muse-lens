#!/usr/bin/env bash
# The automatic update of the server with real Docker, the real Compose file and a
# disposable TLS PostgreSQL. GitHub and the server program are stand-ins: the stand-in
# server is a small web server that answers /healthz and /readyz as the real one does.
#   cargo build --locked -p scrapper-ops --bin scrapper-ops --example update-fixture
#   bash tests/server-update.sh target/debug
set -euo pipefail
programs=$(realpath "${1:?usage: server-update.sh FOLDER_OF_THE_PROGRAMS}")
cd "$(dirname "$0")/.."
[[ $(id -u) == 0 ]] || { echo 'Run as root (user switch).' >&2; exit 1; }
[[ -z $(docker ps -aq --filter label=com.docker.compose.project=instagram-scrapper) ]] ||
    { echo 'A real server runs here. This test uses its project name.' >&2; exit 1; }
uid=61000
docker_gid=$(stat -c %g /var/run/docker.sock)
client_image='postgres:18-alpine@sha256:77f585114c32fbca283dc835b0596f4e52b51b4c6662d7810b2f4084f60a1873'
web_image='busybox:1.37.0'
work=$(mktemp -d /tmp/scrapper-update.XXXXXXXX)
name=scrapper-test-update-${work##*.}
image=instagram-scrapper-backend
serving=
cleanup() {
    [[ -z $serving ]] || kill "$serving" 2>/dev/null || true
    docker ps -aq --filter label=com.docker.compose.project=instagram-scrapper | xargs -r docker rm --force >/dev/null
    docker network rm instagram-scrapper_default >/dev/null 2>&1 || true
    docker rm --force --volumes "$name" >/dev/null 2>&1 || true
    docker network rm "$name" >/dev/null 2>&1 || true
    docker images -q --filter "label=scrapper.test=$name" | sort -u | xargs -r docker rmi --force >/dev/null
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
# As on the real server: the release is in the update home, and holds the database's secrets.
present=$home/u10-fixture
mkdir -p "$work"/{backups,evidence,staging,archive,shop} "$present"/{bin,settings,database-settings} "$home"/{bin,settings}
cat >> "$work/private/operator.env" <<EOF
SCRAPPER_BIND_ADDRESS=$bind
SCRAPPER_HTTP_PORT=$port
SCRAPPER_DEPLOY_WAIT_SECONDS=30
EOF
for role in runtime schema backup; do mv "$work/private/${role}_dsn" "$present/settings/${role^^}"; done
sed -E "s#$work/private/(runtime|schema|backup)_dsn#$present/settings/\U\1#" "$work/private/operator.env" > "$home/settings/operator.env"
rm "$work/private/operator.env"
echo source > "$home/bin/scrapper-caption-source"
echo chosen > "$present/database-settings/chosen"
printf fixture-token > "$work/private/github-token"
cat > "$present/.env" <<EOF
SCRAPPER_IMAGE_TAG=first
SCRAPPER_BIND_ADDRESS=$bind
SCRAPPER_HTTP_PORT=$port
SCRAPPER_POSTGRES_HOST=$address
SCRAPPER_POSTGRES_ADDRESS=$address
SCRAPPER_ADMIN_USERNAME=fixture
SCRAPPER_ADMIN_FQDN=profiles.example.org
SCRAPPER_TRUSTED_EDGE_ADDRESS=$bind
SCRAPPER_ARCHIVE_UUID=11111111-1111-4111-8111-111111111111
SCRAPPER_CONTAINER_UID=$uid
SCRAPPER_CONTAINER_GID=$uid
SCRAPPER_POSTGRES_CA_FILE=$work/private/ca.crt
SCRAPPER_STAGING_HOST_PATH=$work/staging
SCRAPPER_ARCHIVE_HOST_PATH=$work/archive
SCRAPPER_STANDALONE_RUNTIME_DSN_FILE=$present/settings/RUNTIME
SCRAPPER_ADMIN_PASSWORD_FILE=$work/private/admin
SCRAPPER_SESSION_SECRET_FILE=$work/private/session
SCRAPPER_TOKEN_DERIVATION_SECRET_FILE=$work/private/token
EOF
# The real file, for a machine with fewer processors and without a mounted archive.
sed -E 's/^( +cpus:).*/\1 0.5/; s/, propagation: rslave//' compose.unified.yaml > "$work/compose.unified.yaml"
cp "$work/compose.unified.yaml" "$present/"
mkdir -p "$present/updates"/{shared,answers}
echo old > "$present/bin/scrapper-ops"
cp "$programs/scrapper-ops" "$programs/examples/update-fixture" "$work/"
chmod 755 "$work" "$work/scrapper-ops" "$work/update-fixture"
chmod 700 "$work"/{private,backups,evidence}
chmod 600 "$work/private"/* "$home/settings/operator.env" "$present"/{.env,settings/*}
chown -R $uid:$uid "$work"/{private,backups,evidence,staging,archive,shop,unified}

# A stand-in server: it answers with its version, or not at all.
server_image() { # tag version healthy
    mkdir -p "$work/image"
    printf '{"status":"ok","version":"%s","build":1,"commit":null}' "$2" > "$work/image/healthz"
    printf ready > "$work/image/readyz"
    cat > "$work/image/Dockerfile" <<EOF
FROM $web_image
LABEL scrapper.test=$name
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
    echo "$2" > "$package/bin/scrapper-ops"
    chmod 700 "$package/bin/scrapper-ops"
    tar --sort=name --owner=0 --group=0 -cf "$work/shop/server.tar" -C "$package" .
    head -c 100000 /dev/urandom > "$work/shop/Scrapper.dmg"
    "$work/update-fixture" publish "$work/shop" "$1" "$2" "$3"
    chmod 644 "$work/shop"/*
}
as_operator() {
    setpriv --reuid=$uid --regid=$uid --groups="$docker_gid" env HOME=/tmp "$@"
}
hub=127.0.0.1:18090
pass() { as_operator "$work/update-fixture" pass "$home" "$home/settings/operator.env" "http://$hub" "$work/private/github-token"; }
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
cp operations/sql/product-release.sql "$work/scripts/"

finish_work() { run_sql -c "UPDATE library.job_runs SET lease_expires_at=now()"; }
finish_work

echo '== a server that was installed by hand is taken over while it runs'
server_image first 0.00.11 true
as_operator docker compose --project-name instagram-scrapper --env-file "$present/.env" \
    --project-directory "$present" --file "$present/compose.unified.yaml" up -d --wait --no-build --pull never >"$work/first.log" 2>&1 || { cat "$work/first.log"; fail "the first server did not start"; }
[[ $(answers) == 0.00.11 ]] || fail 'the first server'
as_operator "$work/scrapper-ops" update-adopt --home "$home" --present "$present" --version 0.00.11 --build 160
finds 0.00.11 160 "$old"
setpriv --reuid=$uid --regid=$uid --clear-groups "$work/update-fixture" serve "$work/shop" $hub > "$work/serve.log" &
serving=$!
for ((i = 0; i < 50; i++)); do grep -q listening "$work/serve.log" && break; sleep 0.1; done
pass
[[ $(status state) == up_to_date && -z $(status problem) ]] || fail 'nothing is published yet'
docker inspect "$(docker ps --quiet --filter label=com.docker.compose.project=instagram-scrapper)" |
  grep -q "$home/updates/shared" || fail 'the server that was taken over does not know the updater'

echo '== a published version is installed, after a backup, and offered to apps'
publish 0.00.12 161 "$old"
# A part from a pass that was cut off is not fetched again.
as_operator mkdir -p "$home/updates/inbox/161"
head -c 5000 "$work/shop/server.tar" | as_operator tee "$home/updates/inbox/161/server.tar.partial" >/dev/null
pass
finds 0.00.12 161 "$old"
grep -q '^server.tar from 5000$' "$work/serve.log" || fail 'the download did not go on'
[[ $(ls "$work/backups"/*scheduled*.dump | wc -l) == 1 ]] || fail 'no backup'
[[ $(status apps) == 161 ]] || fail 'apps'
cmp "$home/updates/shared/apps/161/Scrapper.dmg" "$work/shop/Scrapper.dmg"
[[ $(cat "$home/bin/scrapper-ops") == 161 && -x $home/bin/scrapper-ops ]] || fail 'the programs'
[[ $(product) == 161 ]] || fail 'the version in the database'

echo '== the folder of the release that was installed by hand is not needed any more'
! grep -rq u10-fixture "$home"/{current,settings,releases,updates} || fail 'something names the old folder'
! docker inspect "$(docker ps --quiet --filter label=com.docker.compose.project=instagram-scrapper)" |
  grep -q u10-fixture || fail 'the server uses the old folder'
rm -rf -- "$present" "$home/bin-before-updates"
[[ $(cat "$home/settings/database-settings/chosen") == chosen ]] || fail 'the settings of the database'
# What the daily backup does.
as_operator "$work/scrapper-ops" --project-root "$home/current" --environment-file "$home/settings/operator.env" \
    backup --scheduled | grep -q '^backup-ok ' || fail 'the daily backup'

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

echo '== a change of the database waits for the owner'
agree() { printf '%s' "$1" | as_operator tee "$home/updates/answers/agreed" >/dev/null; }
publish 0.00.15 164 "$new" false
pass
finds 0.00.14 163 "$old"
[[ $(status state) == waiting_for_owner ]] || fail 'it did not wait for the owner'

echo '== a failed version takes its database change back'
agree 164
pass
finds 0.00.14 163 "$old"
[[ $(status problem) == went_back ]] || fail 'the problem is not told'
[[ $(ls "$work/backups"/*.dump | grep -vc scheduled) == 1 ]] || fail 'no kept backup'

echo '== a version with a changed database is installed'
# From here on the repository is public, and no key is there.
touch "$work/shop/public" && rm "$work/private/github-token"
publish 0.00.16 165 "$new"
pass
agree 165
pass
finds 0.00.16 165 "$new"
[[ $(product) == 165 ]] || fail 'the version in the database'

echo '== only the last two versions stay'
[[ $(ls "$home/releases" | tr '\n' ' ') == '163 165 ' ]] || fail "releases: $(ls "$home/releases")"
[[ -z $(docker images -q "$image:build-161") ]] || fail 'an old image stayed'
! grep -rq fixture-token "$home" || fail 'the key was written down'
echo 'Server update checks passed'
