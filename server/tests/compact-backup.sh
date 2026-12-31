#!/usr/bin/env bash
# The compact operator backup from end to end against a disposable TLS PostgreSQL:
# create, verify, bounded retention, restore with equal content digests and failed runs.
# No host database, owner data or published port. Run as root on Linux with Docker:
#   cargo build --locked -p muselens-ops --bin muselens-ops
#   bash tests/compact-backup.sh target/debug/muselens-ops [PHOTOS]
# With PHOTOS, such as 330000, a library of that size is saved and restored at the end.
# Root is needed only to mount the small backup filesystem; the operator itself runs as
# an unprivileged user ID that owns every private file.
set -euo pipefail
# The tests read what is said in Korean, so they find a phrase that nobody translated.
export MUSELENS_LANGUAGE=ko
usage() { sed -n '2,/^set /{/^set /!p;}' "$0" >&2; exit 2; }
[[ $# == [12] ]] || usage
binary=$(realpath "$1")
photos=${2:-0}
cd "$(dirname "$0")/.."
[[ $(id -u) == 0 ]] || { echo 'Run as root (tmpfs mount and user switch).' >&2; exit 1; }
uid=61000
docker_gid=$(stat -c %g /var/run/docker.sock)
client_image='postgres:18-alpine@sha256:77f585114c32fbca283dc835b0596f4e52b51b4c6662d7810b2f4084f60a1873'
work=$(mktemp -d /tmp/muselens-backup.XXXXXXXX)
name=muselens-test-backup-${work##*.}
cleanup() {
    docker rm --force --volumes "$name" "$name-new" ${trial:+"$trial"} >/dev/null 2>&1 || true
    docker network rm "$name" >/dev/null 2>&1 || true
    for disk in "$work/backups" "$work/share" "$work/nas"; do
        ! mountpoint -q "$disk" || umount "$disk"
    done
    rm -rf -- "$work" "/tmp/$name-dump-status" "/tmp/$name-damaged" ${trial:+"/tmp/$trial"}
}
trap cleanup EXIT
fail() { echo "FAILED: $*" >&2; exit 1; }

source tests/fixtures/compact-database.sh
echo MUSELENS_BIND_ADDRESS=192.168.0.10 >> "$work/private/operator.env"
# Enough incompressible text that a dump cannot fit into the last free blocks.
run_sql -c "INSERT INTO library.captions(id,file_id,origin,caption,details,created_at)
 SELECT 1000+n,1,'human',(SELECT string_agg(md5(n::text||':'||m),'') FROM generate_series(1,200)m),'{}','2026-01-03'
 FROM generate_series(1,300)n"
mkdir "$work/backups" "$work/evidence" "$work/bin"
mount -t tmpfs -o size=32m,mode=700,uid=$uid,gid=$uid tmpfs "$work/backups"
cp "$binary" "$work/bin/muselens-ops"
chmod 755 "$work" "$work/bin" "$work/bin/muselens-ops"
chmod 700 "$work/private" "$work/evidence"
chmod 600 "$work/private"/*
chown -R $uid:$uid "$work/private" "$work/evidence"

as_operator() {
    setpriv --reuid=$uid --regid=$uid --groups="$docker_gid" env HOME=/tmp PATH="${operator_path:-$PATH}" "$@"
}
operator() { as_operator "$work/bin/muselens-ops" --project-root "$PWD" --environment-file "$work/private/operator.env" "$@"; }
ops() { operator backup "$@"; }
made() {
    local out
    if ! out=$(ops "$@") || [[ $out != 'backup-ok '* ]]; then
        printf '%s\n' "$out" >&2
        return 1
    fi
    echo "${out#backup-ok }"
}
scheduled_sets() { find "$work/backups" -maxdepth 1 -name 'muselens_db-scheduled-*.dump' -printf '%f\n' | sort; }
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
[[ $(find "$work/backups" -maxdepth 1 -name 'muselens_db-scheduled-*' | wc -l) == 21 ]] || fail 'sidecars'
[[ $(sha256sum "$manual"* "$guard"/*) == "$manual_state" ]] || fail 'a manual backup changed'
newest=$work/backups/${all[8]}
ops --verify "$newest" >/dev/null || fail 'verify'

echo '== a set of another database version is told as that'
cp -p "$newest.manifest.json" "$work/manifest"
sed -i "s/$(cat "$dir/identity.sha256")/$(printf '0%.0s' {1..64})/g" "$newest.manifest.json"
if ops --verify "$newest" 2> "$work/error"; then fail 'a set of another version was accepted'; fi
grep -q 'another database version' "$work/error" || { cat "$work/error"; fail 'why it was not accepted'; }
cp -p "$work/manifest" "$newest.manifest.json"

echo '== the newest set restores with equal content'
# The fixture numbers its settings itself.
run_sql -c "SELECT setval('library.settings_id_seq',100)" >/dev/null
run_sql -c "INSERT INTO library.clients(kind,name,os_name,protocol_version,created_at,enabled) VALUES('desktop','fixture','macos',1,now(),true)"
newest=$(made --scheduled) || fail 'a backup with a computer'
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
restores() {
    local before after
    before=$(inventory | run_sql)
    docker exec "$name" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d postgres -c 'CREATE DATABASE restore_dev'
    docker exec -i "$name" pg_restore --exit-on-error -U postgres -d restore_dev < "$1"
    after=$(db=restore_dev; inventory | run_sql)
    [[ $after == "$before" ]] || fail 'restored content differs'
    [[ $(echo "$before" | tail -1) == "$(cat "$dir/identity.sha256")" ]] || fail 'schema identity'
    echo "$before" | grep -c '|' | sed 's/^/   compared lines: /'
    docker exec "$name" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres -d postgres -c 'DROP DATABASE restore_dev'
}
restores "$newest"

echo '== backups are locked once the recovery key is kept elsewhere'
key() { operator recovery-key "$@"; }
[[ $(key) == *'not locked, begin with --show' ]] || fail 'state without a key'
recovery=$(key --show | sed -n 's/^recovery-key //p')
[[ $recovery == AGE-SECRET-KEY-1* && $(key --show) == *"$recovery"* ]] || fail 'the key'
ops --scheduled >/dev/null || fail 'a backup with a key that waits'
if key --saved WRONG1 2>/dev/null; then fail 'a wrong end was taken'; fi
key --saved "${recovery: -6}" | grep -q 'are locked to age1' || fail 'the key was not taken'
newest=$(made --scheduled) || fail 'a locked backup'
[[ $(head -c 19 "$newest") == age-encryption.org/ ]] || fail 'the backup is not locked'
grep -q '"format_version":3.*"locked_to":"age1' "$newest.manifest.json" || fail 'the manifest does not tell the key'
[[ $(stat -c '%a %u' "$work/private/recovery-keys.json") == "600 $uid" ]] || fail 'the file of the key'
ops --verify "$newest" >/dev/null || fail 'the locked backup was not verified'

echo '== a key that is gone or broken is told, and what is open stays readable'
kept=$work/private/recovery-keys.json
mv "$kept" "$work/private/away"
open=$(made 2> "$work/error") || { cat "$work/error"; fail 'a backup without the key'; }
grep -q 'NOT locked' "$work/error" || { cat "$work/error"; fail 'nobody is told that the new backup is not locked'; }
[[ $(head -c 5 "$open") == PGDMP ]] || fail 'the backup without a key'
if ops --verify "$newest" >/dev/null 2>&1; then fail 'a locked backup was verified without its key'; fi
install -o $uid -g $uid -m 600 <(echo '{"vers') "$kept"
ops --verify "$open" >/dev/null || fail 'a broken key file keeps an open backup from being read'
if ops > "$work/error" 2>&1; then fail 'a backup beside a broken key file'; fi
grep -q 'Move it away' "$work/error" || { cat "$work/error"; fail 'what to do with a broken key file'; }
mv "$work/private/away" "$kept"
rm "$open" "$open".*

echo '== a new PostgreSQL gets the lost database back by one command'
before=$(inventory | run_sql)
new_address=$range.11
new_sql() { docker exec -i "$name-new" psql -XqAtw -v ON_ERROR_STOP=1 -U postgres "$@"; }
docker run -d --name "$name-new" --network "$name" --ip "$new_address" --log-driver none \
    -e POSTGRES_PASSWORD="administrator-$password" postgres:18.4-bookworm -c log_statement=all \
    -c logging_collector=on -c log_filename=all.log >/dev/null
(name=$name-new; ready)
docker exec -u postgres "$name-new" bash -ec '
    cd "$PGDATA"; umask 077
    openssl req -x509 -nodes -newkey rsa:2048 -days 30 -subj /CN=NewFixtureCA -keyout ca.key -out ca.crt 2>/dev/null
    openssl req -nodes -newkey rsa:2048 -subj /CN=postgres -keyout server.key -out server.csr 2>/dev/null
    printf "subjectAltName=IP:'"$new_address"'\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n" > server.ext
    openssl x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial -days 30 -extfile server.ext -out server.crt 2>/dev/null
    printf "local all all trust\nhostssl all all all scram-sha-256\n" > pg_hba.conf
    echo ssl=on >> postgresql.conf'
docker restart "$name-new" >/dev/null
(name=$name-new; ready)
as_operator mkdir -m 700 "$work/private/new"
docker exec "$name-new" sh -c 'cat "$PGDATA/ca.crt"' > "$work/private/new/ca.crt"
printf '%s\n' "administrator-$password" > "$work/private/new/administrator"
for file in runtime_dsn schema_dsn backup_dsn operator.env; do
    sed "s|$address|$new_address|g; s#$work/private/\(ca.crt\|.*_dsn\)#$work/private/new/\1#" \
        "$work/private/$file" > "$work/private/new/$file"
done
chmod 600 "$work/private/new"/*
chown $uid:$uid "$work/private/new"/*
restore() {
    as_operator "$work/bin/muselens-ops" --project-root "$PWD" --environment-file "$work/private/new/operator.env" \
        restore --backup "$newest" --password-file "$work/private/new/administrator" "$@" 2>&1
}
said=$(restore) && fail 'a locked backup was read without its key'
[[ $said == *recovery-key* ]] || fail "why it cannot be read: $said"
printf '%s\n' "$recovery" | as_operator "$work/bin/muselens-ops" --project-root "$PWD" \
    --environment-file "$work/private/new/operator.env" recovery-key --enter-file - >/dev/null || fail 'entering the key'
code=0; said=$(restore) || code=$?
[[ $code == 4 && $said == *'만들 계정은 3개'* ]] || fail "asked for consent: $code $said"
[[ $(new_sql -c "SELECT count(*) FROM pg_roles WHERE rolname LIKE 'muselens%'") == 0 ]] || fail 'looking changed the new PostgreSQL'
# A run that was cut after it had made the accounts and the database.
new_sql -c "CREATE ROLE muselens_backup LOGIN PASSWORD 'another-password'" -c 'CREATE DATABASE muselens_db'
restore --yes >/dev/null && fail 'an account with another password was accepted'
new_sql -c "SET log_statement='none'" -c "ALTER ROLE muselens_backup PASSWORD '$password'"
said=$(restore --yes) || fail "restore: $said"
[[ $said == 'database-restored '* ]] || fail "restore said: $said"
# Everything but which computers may come and which life of the database this is.
records() { grep -vE '^(clients|settings|settings_id_seq)\|'; }
restored() { new_sql -d muselens_db "$@"; }
let_in() { "$@" -c "SELECT count(*) FROM library.clients WHERE enabled AND kind='desktop'"; }
others="SELECT md5(string_agg(to_jsonb(s)::text,'' ORDER BY id)) FROM library.settings s WHERE name<>'life'"
[[ $(inventory | restored | records) == "$(records <<< "$before")" && $(restored -c "$others") == "$(run_sql -c "$others")" ]] || fail 'the restored database differs'
[[ $(let_in restored) == 0 && $(let_in run_sql) -gt 0 ]] || fail 'a computer was let in without being asked'
life="SELECT document->>'id' FROM library.settings WHERE name='life' AND document->>'claims'='true'"
first_life=$(restored -c "$life")
[[ -n $first_life ]] || fail 'the restored database does not take the photo folder'
after=$(inventory | restored)
restore --yes >/dev/null && fail 'a database with records was restored over'
[[ $(inventory | restored) == "$after" ]] || fail 'the refused run changed something'
new_sql -c 'DROP DATABASE muselens_db'
restore --yes --keep-computers >/dev/null || fail 'a restore that keeps the computers'
[[ $(let_in restored) == "$(let_in run_sql)" && $(restored -c "$life") != "$first_life" ]] || fail 'the computers were not kept'
docker exec "$name-new" grep -rqF "$password" /var/lib/postgresql --include=all.log && fail 'a password is in the log of PostgreSQL'
[[ -z $(find "$work/backups" -name '.operation-*') ]] || fail 'the restore left something behind'
docker rm --force --volumes "$name-new" >/dev/null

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

# A client that damages a dump and records how pg_dump ended.
real_docker=$(command -v docker)
cat > "$work/bin/docker" <<EOF
#!/usr/bin/env bash
if [[ " \$* " == *' pg_dump '* && -e "$work/damage" ]]; then
    "$real_docker" "\$@" | { printf BROKEN; tail -c +7; }
    status=\${PIPESTATUS[0]}
    echo "\$status" > "/tmp/${name}-dump-status"
    touch "/tmp/${name}-damaged"
    exit "\$status"
fi
exec "$real_docker" "\$@"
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
free_kb=$(df --output=avail -k "$work/backups" | tail -1)
as_operator fallocate -l $(((free_kb - 200) * 1024)) "$work/backups/filler"
full=$(state)
if ops --scheduled 2> "$work/error"; then fail 'a backup fitted into a full disk'; fi
cat "$work/error"
grep -q 'The backup could not be written' "$work/error" || fail 'the dump did not run out of space'
[[ $(state) == "$full" ]] || fail 'files changed on a full disk'
rm "$work/backups/filler"
ops --verify "$newest" >/dev/null || fail 'the newest set no longer verifies'

echo '== the next run clears what a killed run left'
left=$work/backups/muselens_db-scheduled-20260101T000000Z-11111111-1111-4111-8111-111111111111.dump.partial
working=$work/backups/.operation-22222222-2222-4222-8222-222222222222
as_operator sh -c "umask 077; echo half > '$left'; mkdir '$working'; echo private > '$working/backup.conf'"
ops --scheduled >/dev/null || fail 'run after a killed run'
[[ ! -e $left && ! -e $working ]] || fail 'the remains of a killed run stayed'
[[ $(scheduled_sets | wc -l) == 7 ]] || fail 'seven sets were expected'

echo '== a damaged older set is kept, reported and not counted'
damaged=$work/backups/${all[6]}
[[ -e $damaged ]] || fail 'the set to damage is gone'
printf 'BROKEN' | dd of="$damaged" conv=notrunc status=none
path=$(ops --scheduled 2> "$work/error") || fail 'run beside a damaged set'
grep -q '"count":1,.*"event":"backup_sets_unverified"' "$work/error" || fail 'the damaged set was not reported'
[[ -e $damaged ]] || fail 'the damaged set was removed'
[[ $(scheduled_sets | wc -l) == 8 ]] || fail 'seven whole sets and the damaged one were expected'
[[ $(sha256sum "$manual"* "$guard"/*) == "$manual_state" ]] || fail 'a manual backup changed'

echo '== the newest backup is restored for a trial, once a month by itself, and nothing of it stays'
install -d -o $uid -g $uid "$work/updates/shared"
trial=muselens-rehearsal-$(printf %s "$work/backups" | sha256sum | head -c 12)
note=$work/updates/shared/backup-rehearsed.json
# Other tests make volumes meanwhile, so it asks for those of the trials.
trial_volumes() {
    local id volume
    for id in $(docker events --since "$tried" --until "$(date +%s)" --filter "container=$trial" --filter event=create --format '{{.Actor.ID}}'); do
        docker events --since "$tried" --until "$(date +%s)" --filter type=volume --filter event=mount --format '{{.Actor.ID}} {{.Actor.Attributes.container}}' |
            while read -r volume of; do [[ $of != "$id" ]] || echo "$volume"; done
    done | sort -u
}
gone() {
    local volume count=0
    [[ -z $(docker ps -aq --filter "name=$trial") && ! -e /tmp/$trial ]] || fail "$1 left something behind"
    for volume in $(trial_volumes); do
        [[ $volume == /* ]] && continue
        ((++count))
        ! docker volume inspect "$volume" >/dev/null 2>&1 || fail "$1 left its volume behind"
    done
    ((count)) || fail 'the volume of the trial was not seen'
}
tried=$(date +%s) records=$(inventory | run_sql)
# What a run that was killed leaves.
docker run -d --name "$trial" --label "muselens.rehearsal=$work/backups" --network none "$client_image" sleep 600 >/dev/null
as_operator mkdir -p "/tmp/$trial/socket"
ops --scheduled > /dev/null 2> "$work/error" || fail 'the run with a trial'
grep -q '"event":"backup_rehearsed"' "$work/error" || { cat "$work/error"; fail 'the backup was not tried'; }
grep '"event":"library_event"' "$work/error" && fail 'the trial says what nobody has to read'
grep -q '"proven":"20.*"failed":null' "$note" || fail 'the note of the trial'
gone 'the trial'
ops --scheduled > /dev/null 2> "$work/error" || fail 'the run after a trial'
grep -q rehears "$work/error" && fail 'it was tried again the next night'
kept=$(state)
rehearse() { operator --json backup --rehearse "$@"; }
rehearse > "$work/said" || { cat "$work/said"; fail 'a trial by hand'; }
grep -q "\"photos\":$(run_sql -c 'SELECT count(*) FROM library.photos')[,}]" "$work/said" || fail 'the trial does not have the photos'
rehearse "$manual" | grep -q "${manual##*/}" || fail 'a trial of a set that is not locked'
[[ $(state) == "$kept" && $(inventory | run_sql) == "$records" ]] || fail 'a trial changed the backups or the database'

echo '== a backup that cannot be restored is told, a trial that could not be made is not'
proven=$(cat "$note")
printf '#!/bin/sh\n[ "$1" != run ] || case " $* " in *" --detach "*) exit 1;; esac\nexec "%s" "$@"\n' "$(command -v docker)" > "$work/bin/docker"
chmod 755 "$work/bin/docker"
if operator_path="$work/bin:$PATH" rehearse > "$work/said"; then fail 'a trial without a container'; fi
rm "$work/bin/docker"
[[ $(cat "$note") == "$proven" ]] || fail 'a trial that could not be made says that the backup is broken'
cut=$work/backups/cut
as_operator mkdir -m 700 "$cut"
for end in '' .sha256 .manifest.json; do mv "$manual$end" "$cut/"; as_operator cp -p "$cut/${manual##*/}$end" "$manual$end"; done
digested() {
    local old new
    old=$(cut -c 1-64 "$manual.sha256") new=$(sha256sum < "$manual" | cut -c 1-64)
    sed -i "s/$old/$new/" "$manual.sha256" "$manual.manifest.json"
}
# Its digests are right, but the records end in the middle.
truncate -s $(($(stat -c %s "$manual") / 2)) "$manual"
digested
if ops --verify "$manual" >/dev/null 2>&1; then fail 'half of the records were verified'; fi
if rehearse "$manual" > "$work/said"; then fail 'half of the records passed the trial'; fi
# Every record can be read, but the tables for them are not there.
docker exec "$name" pg_dump -U postgres --format=custom --data-only muselens_db > "$manual"
digested
ops --verify "$manual" >/dev/null || fail 'the set has to look whole'
if rehearse "$manual" > "$work/said"; then fail 'records without tables passed the trial'; fi
grep -q 'could not be restored' "$work/said" || { cat "$work/said"; fail 'why the trial failed'; }
for end in '' .sha256 .manifest.json; do mv "$cut/${manual##*/}$end" "$manual$end"; done
rmdir "$cut"
newest=$work/backups/$(scheduled_sets | tail -1)
as_operator cp -p "$newest" "$work/private/whole"
printf 'BROKEN' | dd of="$newest" conv=notrunc status=none
if rehearse > "$work/said"; then fail 'a damaged set passed the trial'; fi
grep -q '"failed":"20' "$note" || fail 'the server is not told of the failure'
as_operator cp -p "$work/private/whole" "$newest"
rehearse > /dev/null || fail 'the whole set again'
grep -q '"failed":null' "$note" || fail 'the failure stays after a trial that worked'
gone 'a failed trial'
[[ $(state) == "$kept" ]] || fail 'the backups changed'

echo '== a second folder that is not connected or not marked gets nothing'
copies() { operator --json backup-copies "$@"; }
if copies > "$work/error"; then fail 'copies without a second folder'; fi
grep -q MUSELENS_BACKUP_COPY_DIR "$work/error" || fail 'the missing setting was not named'
share=$work/share/muselens-db-backup
install -d -o $uid -g $uid "$work/share" "$share"
printf 'MUSELENS_BACKUP_COPY_DIR=%s\nMUSELENS_BACKUP_COPY_KEEP=8\n' "$share" >> "$work/private/operator.env"
ops --scheduled > "$work/said" 2> "$work/error" || fail 'a missing copy failed the backup'
grep -q '"event":"backup_not_copied"' "$work/error" || fail 'the missing copy was not reported'
[[ -z $(ls -A "$share") ]] || fail 'the folder below the share was written'
[[ -e $work/updates/shared/backup-copied && ! -s $work/updates/shared/backup-copied ]] || fail 'the server does not wait for a copy'

echo '== the share gets equal copies and keeps its own number'
mkdir "$work/nas"
mount -t tmpfs -o size=32m,mode=755,uid=$uid,gid=$uid tmpfs "$work/nas"
mount --bind "$work/nas" "$work/share"
as_operator mkdir "$share"
as_operator sh -c "echo theirs > '$work/share/other.txt'; echo by-hand > '$share/muselens_db-20260101T000000Z.dump'"
copies --mark | grep -q '"kind":"disk"' || fail 'mark'
made --scheduled > /dev/null 2> "$work/error" || fail 'scheduled run with a share'
grep -q '"damaged":1,.*"event":"backup_sets_damaged"' "$work/error" || fail 'the damaged set was not reported'
equal() { (cd "$share" && for file in muselens_db-scheduled-*; do [[ ! -e $work/backups/$file ]] || cmp "$file" "$work/backups/$file" || exit 1; done); }
shared_sets() { find "$share" -maxdepth 1 -name 'muselens_db-scheduled-*.dump' -printf '%f\n' | sort; }
[[ $(shared_sets | wc -l) == 7 ]] && equal || fail 'the seven whole sets were not copied'
[[ $(cat "$work/updates/shared/backup-copied") == "$(cat "$work/updates/shared/backed-up")" ]] || fail 'the note of the copy'
copies | grep -q '"waiting":\["' || fail 'the damaged set waits'
echo MUSELENS_BACKUP_KEEP=2 >> "$work/private/operator.env"
for run in 1 2; do made --scheduled > /dev/null 2>&1 || fail "run $run with a smaller number"; done
[[ $(scheduled_sets | wc -l) == 3 ]] || fail 'two whole sets and the damaged one were expected'
[[ $(shared_sets | wc -l) == 8 ]] && equal || fail 'the share did not keep eight'
copies --verify | grep -q '"whole":8' || fail 'the copies are not whole'
[[ $(cat "$work/share/other.txt" "$share/muselens_db-20260101T000000Z.dump") == $'theirs\nby-hand' ]] || fail 'files of others changed'

echo '== a backup from before a change gets a copy too, and takes the place of no other'
nightly=$(shared_sets)
change=$(ops --before-change) || fail 'backup before a change'
change=$(basename "${change#backup-ok }")
[[ $change == muselens_db-before-change-* && ! -e $share/$change ]] || fail 'the change waited for the copy'
copies --now | grep -q '"added":1' || fail 'the copy of the change'
[[ $(shared_sets) == "$nightly" ]] || fail 'a change took the place of a scheduled copy'
for end in '' .sha256 .manifest.json; do cmp "$work/backups/$change$end" "$share/$change$end" || fail 'the copy of the change differs'; done
copies --verify | grep -q '"whole":9' || fail 'the copies with a change are not whole'

echo '== backups from before new versions are counted apart, here and on the share'
nights=$(scheduled_sets) changes=$(ls "$work/backups" | grep -c 'before-change.*dump$')
for run in 1 2 3; do ops --before-update > /dev/null 2>&1 || fail "backup $run before an update"; done
updates() { find "$1" -maxdepth 1 -name 'muselens_db-before-update-*.dump' | wc -l; }
[[ $(updates "$work/backups") == 2 && $(updates "$share") == 0 ]] || fail 'the two newest before an update were expected'
[[ $(scheduled_sets) == "$nights" && $(ls "$work/backups" | grep -c 'before-change.*dump$') == "$changes" ]] || fail 'an update took the place of a night'
copies --now | grep -q '"added":2' || fail 'the copies of the updates'
[[ $(shared_sets) == "$nightly" && $(updates "$share") == 2 ]] || fail 'an update took the place of a scheduled copy'

echo '== a share that goes away and comes back, as after a restart, is caught up'
umount "$work/share"
for run in 1 2; do
    made --scheduled > /dev/null 2> "$work/error" || fail 'a share that is away failed the backup'
    grep -q '"event":"backup_not_copied"' "$work/error" || fail 'the share that is away was not told'
done
if copies --now > "$work/error"; then fail 'copied without the share'; fi
[[ -z $(ls -A "$share") ]] || fail 'the folder below the share was written'
[[ $(cat "$work/updates/shared/backup-copied") < $(cat "$work/updates/shared/backed-up") ]] || fail 'the note says that it was copied'
mount --bind "$work/nas" "$work/share"
copies --now | grep -q '"added":2' || fail 'the missed copies were not caught up'
[[ $(shared_sets | wc -l) == 8 ]] && equal || fail 'the share after it came back'
[[ $(cat "$work/updates/shared/backup-copied") == "$(cat "$work/updates/shared/backed-up")" ]] || fail 'the note after it came back'

echo '== a full share changes neither the backup nor the older copies'
before=$(cd "$share" && sha256sum muselens_db-scheduled-*)
as_operator fallocate -l $((($(df --output=avail -k "$share" | tail -1) - 100) * 1024)) "$work/share/filler"
made --scheduled > /dev/null 2> "$work/error" || fail 'a full share failed the backup'
grep -q '"detail":"The second backup folder is full' "$work/error" || fail 'the full share was not told'
[[ $(cd "$share" && sha256sum muselens_db-scheduled-*) == "$before" ]] || fail 'the copies changed on a full share'
rm "$work/share/filler"
copies --now | grep -q '"added":1' || fail 'copy by hand'
umount "$work/share" "$work/nas"

echo '== the operator counts the old answers and deletes exactly those'
old_answers() { as_operator "$work/bin/muselens-ops" --project-root "$PWD" --environment-file "$work/private/operator.env" old-answers "$@"; }
answers=${ANSWERS:-2000}
run_sql -1 <<SQL
INSERT INTO library.clients(id,kind,name,os_name,app_version,protocol_version,capabilities,enabled,created_at,last_seen_at)
VALUES(md5('answers')::uuid,'desktop','Fixture','linux','0','1','{}',true,now(),now());
INSERT INTO library.receipts(kind,agent_id,request_id,request_sha256,response_status,response_body,created_at,expires_at)
SELECT 'replay',md5('answers')::uuid,gen_random_uuid(),sha256(n::text::bytea),200,'{"operation":"fixture"}',made,made+interval '30 days'
FROM generate_series(1,$answers+500)n,LATERAL (SELECT now()-CASE WHEN n>$answers THEN interval '1 day' ELSE interval '31 days' END AS made) m;
INSERT INTO library.events(event_type,source_key,detail) SELECT 'fixture_volume',n::text,'{}' FROM generate_series(1,$answers*4)n;
SQL
left() { run_sql -c "SELECT count(*) FROM library.receipts WHERE kind='replay'"; }
found=$(old_answers) || fail 'count of the old answers'
[[ $found =~ ^old-answers\ \{\"until\":\"([^\"]+)\",\"old\":$answers,\"kept\":500\}$ ]] || fail "unexpected count: $found"
until=${BASH_REMATCH[1]}
if old_answers --until "$until" 2>/dev/null; then fail 'deleted without a count'; fi
run_sql -c "UPDATE library.job_runs SET lease_expires_at=now()+interval '5 minutes' WHERE state IN ('leased','running')"
if old_answers --until "$until" --expected "$answers" 2> "$work/error"; then fail 'deleted beside running work'; fi
cat "$work/error"
run_sql -c "UPDATE library.job_runs SET lease_expires_at=now() WHERE state IN ('leased','running');
 UPDATE library.processing_tasks SET state='stopped' WHERE kind IN ('publish','verify') AND state IN ('queued','leased','processing','publishing','retry_wait')"
if old_answers --until "$until" --expected 1 2> "$work/error"; then fail 'deleted another number'; fi
cat "$work/error"
[[ $(left) == $((answers + 500)) ]] || fail 'a refused deletion deleted'
began=$SECONDS
[[ $(old_answers --until "$until" --expected "$answers") == "old-answers-deleted ${found#old-answers }" ]] || fail 'deletion'
echo "   deleted in $((SECONDS - began)) s"
[[ $(left) == 500 ]] || fail 'the answers of the last 30 days have to stay'
# The structure is the same, or this would refuse.
ops >/dev/null || fail 'backup after the deletion'

if ((photos)); then
    echo "== a library of $photos photos is saved and restored"
    mount -o remount,size=4g "$work/backups"
    # Compared with the tools of PostgreSQL alone.
    rm "$work/private/recovery-keys.json"
    # One post for every five photos, a caption of some lines and the hashes for each.
    run_sql -1 <<SQL
SET LOCAL search_path=library,pg_catalog;
INSERT INTO posts(id,profile_id,shortcode,canonical_url,discovery_order,source,status,
 carousel_complete,force_rescan,attempts,discovered_at,last_seen_at,updated_at)
SELECT 1000+n,1+n%4,'L'||n,'https://www.instagram.com/p/L'||n||'/',n,'grid','complete',true,false,1,'2026','2026','2026'
FROM generate_series(1,$photos/5+1)n;
INSERT INTO photos(id,byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at)
SELECT 1000+n,1000000+n,encode(sha256(n::text::bytea),'hex'),encode(sha512(n::text::bytea),'hex'),
 encode(sha256(('b'||n)::bytea),'hex'),'complete_triple_hash','2026','2026' FROM generate_series(1,$photos)n;
INSERT INTO photo_locations(id,file_id,storage_location_key,relative_directory,filename,state,observed_byte_size,created_at,last_seen_at)
SELECT 1000+n,1000+n,'root','사진모음/'||n%200,'2026-01-01_sample.account_L'||n/5||'_'||n%5||'.jpg','retained',1000000+n,'2026','2026'
FROM generate_series(1,$photos)n;
INSERT INTO post_photos(id,post_id,slide_index,stable_key,kind,status,force_reprocess,file_id,location_id,attempts,discovered_at,updated_at)
SELECT 1000+n,1001+n/5,1+n%5,'L'||n,'photo','saved',false,1000+n,1000+n,1,'2026','2026' FROM generate_series(1,$photos)n;
INSERT INTO captions(id,file_id,origin,caption,details,created_at)
SELECT 10000+n,1000+n,'human',(SELECT string_agg(md5(n::text||':'||m),' ') FROM generate_series(1,20)m),'{}','2026-01-03'
FROM generate_series(1,$photos)n;
SQL
    began=$SECONDS
    large=$(made) || fail 'backup of a large library'
    echo "   saved in $((SECONDS - began)) s, $(($(stat -c %s "$large") / 1048576)) MiB"
    began=$SECONDS
    restores "$large"
    echo "   restored and compared in $((SECONDS - began)) s"
fi
echo 'Compact backup checks passed'
