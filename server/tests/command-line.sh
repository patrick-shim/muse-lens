#!/usr/bin/env bash
# `muselens server` against the real services and a disposable PostgreSQL.
#   cargo build --locked -p muselens-http -p muselens-cli
#   bash tests/command-line.sh target/debug
set -euo pipefail
# The tests read what is said in Korean, so they find a phrase that nobody translated.
export MUSELENS_LANGUAGE=ko
usage() { sed -n '2,/^set /{/^set /!p;}' "$0" >&2; exit 2; }
[[ $# == 1 ]] || usage
programs=$(realpath "$1")
cd "$(dirname "$0")/.."
client_image='postgres:18-alpine'
work=$(mktemp -d /tmp/muselens-command.XXXXXXXX)
name=muselens-test-command-${work##*.}
services=()
cleanup() {
    # A service that ends may still write, so its end is waited for before the folder goes.
    [[ ${#services[@]} == 0 ]] || { kill "${services[@]}"; wait "${services[@]}"; } 2>/dev/null || true
    docker rm --force --volumes "$name" >/dev/null 2>&1 || true
    docker network rm "$name" >/dev/null 2>&1 || true
    rm -rf -- "$work"
}
trap cleanup EXIT
fail() {
    echo "FAILED: $*" >&2
    tail -n 5 "$work"/*.out >&2 2>/dev/null || true
    exit 1
}
source tests/fixtures/compact-database.sh
# The invented rows have numbers that their sequences do not know.
run_sql -c "SELECT setval(pg_get_serial_sequence(format('library.%I',table_name),column_name),100000)
  FROM information_schema.columns WHERE table_schema='library' AND is_identity='YES'" >/dev/null
run_sql >/dev/null <<'SQL'
SET session_replication_role=replica;
UPDATE library.clients SET capabilities='{}',app_version='fixture' WHERE kind='desktop';
UPDATE library.storage_roots SET updated_by='fixture',updated_at=now();
SQL
mkdir -p "$work/staging" "$work/updates"/{shared,answers}
chmod 600 "$work/private"/*

export MUSELENS_DATABASE_DSN_FILE=$work/private/runtime_dsn
sed -i "s#/run/trust/$address.crt#$work/private/ca.crt#" "$work/private"/*_dsn
export MUSELENS_POSTGRES_DATABASE=muselens_db MUSELENS_POSTGRES_HOST=$address
export MUSELENS_POSTGRES_CA_FILE=$work/private/ca.crt
export MUSELENS_ADMIN_USERNAME=fixture MUSELENS_ADMIN_PASSWORD_FILE=$work/private/admin
export MUSELENS_ADMIN_PASSWORD_CHOSEN_FILE=$work/private/chosen
export MUSELENS_SESSION_SECRET_FILE=$work/private/session
export MUSELENS_TOKEN_DERIVATION_SECRET_FILE=$work/private/token
export MUSELENS_STAGING_ROOT=$work/staging MUSELENS_LOGS_DIR=$work/staging/logs
# As with a central log: this computer keeps only what is important.
export MUSELENS_LOG_DRIVER=journald MUSELENS_LOGS_ARRIVE=yes
export MUSELENS_UPDATES_DIR=$work/updates
export MUSELENS_BASE_URL=http://home.invalid:8081 MUSELENS_ADMIN_PUBLIC_URL=https://outside.invalid
export MUSELENS_LISTEN_ADDRESS=127.0.0.1 MUSELENS_LANGUAGE_FILE=$work/language
MUSELENS_LISTEN_PORT=18000 "$programs/muselens-core-apis" >"$work/apis.out" 2>&1 &
services+=("$!")
MUSELENS_LISTEN_PORT=18001 "$programs/muselens-profile-manager" >"$work/manager.out" 2>&1 &
services+=("$!")
export MUSELENS_SERVER=http://127.0.0.1:18001

muselens() { "$programs/muselens" server --json "$@"; }
# `ends CODE command…`: the command has to end with this value. Its answer is in $answer.
ends() {
    local wanted=$1 got=0
    shift
    answer=$(muselens "$@" 2>&1) || got=$?
    [[ $got == "$wanted" ]] || fail "'$*' ended with $got instead of $wanted: $answer"
}
says() { [[ $answer == *"$1"* ]] || fail "missing $1 in: $answer"; }
count=0
step() { count=$((count + 1)); echo "ok $count - $1"; }

for ((attempt = 0; attempt < 60; attempt++)); do
    muselens health >/dev/null 2>&1 && break
    sleep 0.5
done
ends 0 health; says '"ready":true'
step 'the server is ready'

# Where nobody says a language, it is that of the server.
for language in en ko; do
    ends 0 app-settings set language "$language"
    help=$(env -u MUSELENS_LANGUAGE "$programs/muselens" server computers --help)
    [[ $help == *$([[ $language == en ]] && echo 'Connected computers' || echo '연결된 컴퓨터')* ]] || fail "not in $language: $help"
done
step 'the commands speak as the server does'

ends 0 profiles add command_line --folder 'Command line'; says '"state":"on"'
ends 1 profiles add command_line --folder 'Command line'
ends 0 profiles pause command_line; says '"state":"paused"'
ends 0 profiles resume @Command_Line; says '"state":"on"'
ends 0 profiles priority command_line highest; says '"priority":"highest"'
ends 0 profiles edit command_line --folder 'Another folder'; says 'Another folder'
ends 0 profiles settings command_line --weight 7; says '"selection_weight":7'; says 'Another folder'
ends 0 profiles list --search 'another fol'; says '"username":"command_line"'
ends 0 profiles skipped command_line; says '"posts":[]'
ends 0 profiles retry command_line
ends 1 profiles retry command_line --post Unknown1; says post_not_skipped
ends 0 profiles archive command_line; says '"state":"archived"'
ends 0 profiles restore command_line
ends 4 profiles delete command_line; says confirmation_needed
ends 0 profiles delete command_line --yes
ends 1 profiles pause command_line; says unknown_profile
step 'a profile goes through all its changes'

ends 0 config show
printf '%s' "$answer" > "$work/document"
ends 0 config create "$work/document" --note 'from the command line'; says 'from the command line'
revision=$(grep -oE '"revision_no":[0-9]+' <<<"$answer" | cut -d: -f2)
ends 0 config activate "$revision"
ends 0 config list; says '"active":true'
ends 1 config activate 9999; says unknown_revision
step 'a configuration is made and used'

run_sql >/dev/null <<'SQL'
SET session_replication_role=replica;
UPDATE library.jobs SET state='queued',profile_snapshot='{"username":"waiting"}',config_revision_id=
  (SELECT max(id) FROM library.settings WHERE category='policy' AND name='download') WHERE profile_id=4;
SQL
ends 0 report; says '"name":"NAS 확인"'; says '"name":"최근 오류"'
ends 0 status; says '"computers"'; says '"kind":"database_certificate"'
ends 0 overview; says '"active_jobs"'
ends 0 jobs list --pages 0
listed=$answer
waiting=$(grep -oE '"state":"(queued|paused)"' <<<"$answer" | wc -l || true)
ends 0 jobs list --history
ends 1 jobs cancel 00000000-0000-4000-8000-00000000dead --yes; says unknown_job
[[ $waiting -ge 1 ]] || fail "no job is waiting: $listed"
ends 4 jobs cancel --all-waiting; says confirmation_needed
ends 0 jobs cancel --all-waiting --yes; says '"cancelled":"'
ends 0 jobs list; says '"jobs":[]'
step 'jobs are read and ended'

ends 0 rota; says '"on":false'
ends 0 rota on; says '"on":true'; says '"computers":[]'
ends 0 rota on; says '"on":true'
ends 0 rota off; says '"on":false'
step 'the drawing of profiles is shown and turned on and off'

ends 0 computers code --label Test --minutes 5; says '"code":"http://home.invalid:8081#igenroll1.'
code=$(grep -oE '"code":"[^"]+"' <<<"$answer" | cut -d'"' -f4)
curl -fsS -o /dev/null -X POST -H 'Host: home.invalid:8081' -H 'Content-Type: application/json' \
    -H "Idempotency-Key: $(cat /proc/sys/kernel/random/uuid)" \
    -d '{"name":"Test computer","os_name":"macos","app_version":"fixture","protocol_version":1,"capabilities":{},"enrollment_code":"'"${code#*#}"'"}' \
    http://127.0.0.1:18000/api/v1/agents/enroll || fail 'the code does not connect a computer'
ends 0 computers list; says '"name":"Test computer"'
asked=11111111-2222-4333-8444-555555555555
ask() {
    curl -fsS -X POST -H 'Host: home.invalid:8081' -H 'Content-Type: application/json' \
        -d '{"request_id":"'"$asked"'","key_sha256":"630dcd2966c4336691125448bbb25b4ff412a49c732db2c8abc1b8581bd710dd","name":"Test computer","os_name":"macos","app_version":"fixture","protocol_version":1,"capabilities":{}}' \
        http://127.0.0.1:18000/api/v1/connections
}
hears() {
    curl -fsS -H 'Host: home.invalid:8081' \
        -H "Authorization: Bearer iga2.$asked.AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8" \
        "http://127.0.0.1:18000/api/v1/connections/$asked" | grep -q "$1" || fail "the computer does not hear $1"
}
ask | grep -q waiting || fail 'a computer cannot ask to be connected'
ends 0 computers waiting; says '"digits":"437410"'
ends 1 computers accept 000000; says unknown_request
ends 4 computers accept 437410; says same_or_new
hears waiting
ends 0 computers accept 437410 --same 'Test computer'; says '"waiting":[]'
hears accepted
ends 4 computers revoke 'Test computer'
ends 0 computers revoke 'Test computer' --yes
ends 1 computers revoke 'Test computer' --yes; says unknown_computer
ends 0 storage show; says '"locations"'
ends 0 photos
ends 0 audit; says profile
ends 0 update show; says '"version"'; says '"database"'
ends 1 update agree --yes; says no_update
step 'computers, storage, photos, records and updates are read'

ends 0 database show; says "$address"
ends 0 database check --host "$address"; says '"result":"current"'
ends 1 database check --host nowhere.invalid; says database_
step 'the database setup works by its own address'

ends 5 status --until-idle --timeout 1; says still_working
printf wrong-password > "$work/private/wrong"
ends 1 --password-file "$work/private/wrong" overview; says invalid_credentials
MUSELENS_SERVER=http://127.0.0.1:1 ends 3 overview; says not_reachable
step 'refusals and absence have their own ends'

printf 'too short' > "$work/private/new"
ends 1 password set --new-password-file "$work/private/new"; says password_too_simple
printf 'another-password-of-the-owner' > "$work/private/new"
ends 0 password set --new-password-file "$work/private/new"; says '"changed":true'
ends 0 audit; says password.change
MUSELENS_ADMIN_PASSWORD_CHOSEN_FILE=/nonexistent ends 1 overview; says invalid_credentials
step 'the owner chooses another password'

ends 0 logs --last 1000; says database_certificate
for source in profile-manager cli; do says "\"source\":\"$source\""; done
[[ $answer != *'"route":"/web/v1/profiles/{id}/pause"'* ]] || fail 'an ordinary request is in a file'
grep -qF '"route":"/web/v1/profiles/{id}/pause"' "$work/manager.out" || fail 'the service did not say what it did'
for private in "$(cat "$work/private/admin")" another-password-of-the-owner "$password" "$code" command_line 'Another folder'; do
    ! grep -rqF "$private" "$MUSELENS_LOGS_DIR" "$work/manager.out" "$work/apis.out" || fail 'a private word is in the logs'
done
[[ $(stat -c %a "$MUSELENS_LOGS_DIR") == 700 ]] || fail 'the logs are open to others'
"$programs/muselens" server --json logs --follow --source cli >"$work/followed" &
following=$!
# Again and again, because the first one may come before anybody follows.
for ((attempt = 0; attempt < 60; attempt++)); do
    ends 0 audit
    ! grep -q '"command":"server audit"' "$work/followed" || break
    sleep 0.5
done
kill "$following"; wait "$following" || true
grep -q '"command":"server audit"' "$work/followed" || fail 'following showed nothing new'
step 'logs tell what happened and nothing private'

# An update ends the server for a while, and watching goes on after it.
"$programs/muselens" server --json status --watch >"$work/watched" 2>&1 &
watcher=$!
services+=("$watcher")
for ((attempt = 0; attempt < 120; attempt++)); do [[ ! -s $work/watched ]] || break; sleep 0.5; done
kill "${services[1]}"; wait "${services[1]}" || true
sleep 3
MUSELENS_LISTEN_PORT=18001 "$programs/muselens-profile-manager" >"$work/manager.out" 2>&1 &
services[1]=$!
for ((attempt = 0; attempt < 30; attempt++)); do
    muselens health >/dev/null 2>&1 && break
    sleep 0.5
done
sleep 3
kill -0 "$watcher" || fail "watching ended: $(cat "$work/watched")"
step 'watching survives a new start of the server'

echo "All $count steps passed"
