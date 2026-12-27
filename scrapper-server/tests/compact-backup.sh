#!/usr/bin/env bash
# The compact operator backup from end to end against a disposable TLS PostgreSQL:
# create, verify, bounded retention, restore with equal content digests and failed runs.
# No host database, owner data or published port. Run as root on Linux with Docker:
#   cargo build --locked -p scrapper-ops --bin scrapper-ops
#   bash tests/compact-backup.sh target/debug/scrapper-ops
# Root is needed only to mount the small backup filesystem; the operator itself runs as
# an unprivileged user ID that owns every private file.
set -euo pipefail
binary=$(realpath "${1:?usage: compact-backup.sh PATH_TO_COMPACT_SCRAPPER_OPS}")
cd "$(dirname "$0")/.."
[[ $(id -u) == 0 ]] || { echo 'Run as root (tmpfs mount and user switch).' >&2; exit 1; }
uid=61000
docker_gid=$(stat -c %g /var/run/docker.sock)
client_image='postgres:18-alpine@sha256:77f585114c32fbca283dc835b0596f4e52b51b4c6662d7810b2f4084f60a1873'
work=$(mktemp -d /tmp/scrapper-backup.XXXXXXXX)
name=scrapper-test-backup-${work##*.}
cleanup() {
    docker rm --force --volumes "$name" >/dev/null 2>&1 || true
    docker network rm "$name" >/dev/null 2>&1 || true
    ! mountpoint -q "$work/backups" || umount "$work/backups"
    rm -rf -- "$work" "/tmp/$name-dump-status" "/tmp/$name-damaged"
}
trap cleanup EXIT
fail() { echo "FAILED: $*" >&2; exit 1; }

source tests/fixtures/compact-database.sh
echo SCRAPPER_BIND_ADDRESS=192.168.0.10 >> "$work/private/operator.env"
# Enough incompressible text that a dump cannot fit into the last free blocks.
run_sql -c "INSERT INTO library.captions(id,file_id,origin,caption,details,created_at)
 SELECT 1000+n,1,'human',(SELECT string_agg(md5(n::text||':'||m),'') FROM generate_series(1,200)m),'{}','2026-01-03'
 FROM generate_series(1,300)n"
mkdir "$work/backups" "$work/evidence" "$work/bin"
mount -t tmpfs -o size=32m,mode=700,uid=$uid,gid=$uid tmpfs "$work/backups"
cp "$binary" "$work/bin/scrapper-ops"
chmod 755 "$work" "$work/bin" "$work/bin/scrapper-ops"
chmod 700 "$work/private" "$work/evidence"
chmod 600 "$work/private"/*
chown -R $uid:$uid "$work/private" "$work/evidence"

as_operator() {
    setpriv --reuid=$uid --regid=$uid --groups="$docker_gid" env HOME=/tmp PATH="${operator_path:-$PATH}" "$@"
}
ops() {
    as_operator "$work/bin/scrapper-ops" --project-root "$PWD" --environment-file "$work/private/operator.env" backup "$@"
}
made() { local out; out=$(ops "$@") || return 1; [[ $out == 'backup-ok '* ]] || return 1; echo "${out#backup-ok }"; }
scheduled_sets() { find "$work/backups" -maxdepth 1 -name 'instagram_scrapper_db-scheduled-*.dump' -printf '%f\n' | sort; }
# Every entry with its content, including hidden and partial files.
state() { (cd "$work/backups" && find . -type f -print0 | sort -z | xargs -0r sha256sum; find . -mindepth 1 | sort); }

echo '== manual backups are made and left alone'
manual=$(made) || fail 'manual backup'
guard="$work/backups/backups-before-photo-hashes"
as_operator mkdir -m 700 "$guard"
as_operator cp -p "$manual" "$manual.sha256" "$manual.manifest.json" "$guard/"
manual_state=$(sha256sum "$manual"* "$guard"/*)

echo '== nine scheduled runs keep the newest seven'
all=()
for run in {1..9}; do
    path=$(made --scheduled) || fail "scheduled run $run"
    all+=("${path##*/}")
done
[[ $(scheduled_sets) == $(printf '%s\n' "${all[@]:2}" | sort) ]] || fail 'the newest seven were not the ones kept'
[[ $(find "$work/backups" -maxdepth 1 -name 'instagram_scrapper_db-scheduled-*' | wc -l) == 21 ]] || fail 'sidecars'
[[ $(sha256sum "$manual"* "$guard"/*) == "$manual_state" ]] || fail 'a manual backup changed'
newest=$work/backups/${all[8]}
ops --verify "$newest" >/dev/null || fail 'verify'

echo '== the newest set restores with equal content'
inventory() {
    cat <<'SQL'
SET search_path=pg_catalog;
SELECT format('SELECT %L, count(*), sha256(convert_to(coalesce(string_agg(to_jsonb(r)::text,chr(10) ORDER BY to_jsonb(r)::text COLLATE "C"),''''),''UTF8'')) FROM library.%I r',tablename,tablename)
FROM pg_tables WHERE schemaname='library' ORDER BY tablename
\gexec
SELECT format('SELECT %L,last_value,is_called FROM library.%I',sequencename,sequencename)
FROM pg_sequences WHERE schemaname='library' ORDER BY sequencename
\gexec
SELECT tablename,tableowner FROM pg_tables WHERE schemaname='library' ORDER BY tablename;
SELECT grantee,table_name,privilege_type FROM information_schema.role_table_grants
WHERE table_schema='library' ORDER BY 1,2,3;
SQL
    cat "$dir/identity.sql"
    echo ';'
}
before=$(inventory | run_sql)
docker exec "$name" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d postgres -c 'CREATE DATABASE restore_dev'
docker exec -i "$name" pg_restore --exit-on-error -U postgres -d restore_dev < "$newest"
after=$(db=restore_dev; inventory | run_sql)
[[ $after == "$before" ]] || fail 'restored content differs'
[[ $(echo "$before" | tail -1) == "$(cat "$dir/identity.sha256")" ]] || fail 'schema identity'
echo "$before" | grep -c '|' | sed 's/^/   compared lines: /'
docker exec "$name" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d postgres -c 'DROP DATABASE restore_dev'

echo '== a backup that cannot read the database removes nothing'
kept=$(state)
{ echo "BEGIN; LOCK TABLE library.captions IN ACCESS EXCLUSIVE MODE; SELECT pg_sleep(40); ROLLBACK;"; } | run_sql >/dev/null 2>&1 &
locker=$!
for ((i = 0; i < 50; i++)); do
    [[ $(run_sql -c "SELECT EXISTS(SELECT FROM pg_locks WHERE mode='AccessExclusiveLock' AND granted AND relation='library.captions'::regclass)") == t ]] && break
    sleep 0.1
done
if ops --scheduled 2> "$work/error"; then fail 'a backup of a locked database succeeded'; fi
# The catalog identity check meets the lock first, before any dump starts.
grep -q 'Compact catalog identity could not be read' "$work/error" || fail 'unexpected reason'
cat "$work/error"
run_sql -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE query LIKE '%pg_sleep(40)%' AND pid<>pg_backend_pid()" >/dev/null
wait "$locker" || true
[[ $(state) == "$kept" ]] || fail 'files changed after a failed dump'

# A pass-through client that records how pg_dump ended and can damage a finished dump.
real_docker=$(command -v docker)
cat > "$work/bin/docker" <<EOF
#!/usr/bin/env bash
"$real_docker" "\$@"; status=\$?
if [[ " \$* " == *' pg_dump '* ]]; then
    echo "\$status" > "/tmp/${name}-dump-status"
    if [[ -e "$work/damage" && \$status == 0 ]]; then
        file=\$(printf '%s\n' "\$@" | sed -n 's|^--file=/backup/||p')
        printf 'BROKEN' | dd of="$work/backups/\$file" conv=notrunc status=none
        touch "/tmp/${name}-damaged"
    fi
fi
exit \$status
EOF
chmod 755 "$work/bin/docker"
wrapped() { operator_path="$work/bin:$PATH" ops "$@"; }

echo '== a dump that fails verification removes nothing'
touch "$work/damage"
if wrapped --scheduled 2> "$work/error"; then fail 'a damaged dump was accepted'; fi
cat "$work/error"
rm "$work/damage"
[[ -e /tmp/$name-damaged && $(cat "/tmp/$name-dump-status") == 0 ]] || fail 'the damage was never injected'
[[ $(state) == "$kept" ]] || fail 'files changed after a failed verification'

echo '== a disk that fills during the dump removes nothing'
rm "/tmp/$name-dump-status"
free_kb=$(df --output=avail -k "$work/backups" | tail -1)
as_operator fallocate -l $(((free_kb - 200) * 1024)) "$work/backups/filler"
full=$(state)
if wrapped --scheduled 2> "$work/error"; then fail 'a backup fitted into a full disk'; fi
cat "$work/error"
[[ -s /tmp/$name-dump-status && $(cat "/tmp/$name-dump-status") != 0 ]] || fail 'pg_dump did not run out of space'
[[ $(state) == "$full" ]] || fail 'files changed on a full disk'
rm "$work/backups/filler"
ops --verify "$newest" >/dev/null || fail 'the newest set no longer verifies'

echo '== the next run clears what a killed run left'
left=$work/backups/instagram_scrapper_db-scheduled-20260101T000000Z-11111111-1111-4111-8111-111111111111.dump.partial
working=$work/backups/.operation-22222222-2222-4222-8222-222222222222
as_operator sh -c "umask 077; echo half > '$left'; mkdir '$working'; echo private > '$working/backup.conf'"
ops --scheduled >/dev/null || fail 'run after a killed run'
[[ ! -e $left && ! -e $working ]] || fail 'the remains of a killed run stayed'
[[ $(scheduled_sets | wc -l) == 7 ]] || fail 'seven sets were expected'

echo '== a damaged older set is kept, reported and not counted'
damaged=$work/backups/${all[4]}
[[ -e $damaged ]] || fail 'the set to damage is gone'
printf 'BROKEN' | dd of="$damaged" conv=notrunc status=none
path=$(ops --scheduled 2> "$work/error") || fail 'run beside a damaged set'
grep -q '^backup-retention-review: 1 ' "$work/error" || fail 'the damaged set was not reported'
[[ -e $damaged ]] || fail 'the damaged set was removed'
[[ $(scheduled_sets | wc -l) == 8 ]] || fail 'seven whole sets and the damaged one were expected'
[[ $(sha256sum "$manual"* "$guard"/*) == "$manual_state" ]] || fail 'a manual backup changed'
echo 'Compact backup checks passed'
