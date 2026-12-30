#!/bin/bash
# Run the server of this checkout on your own server, before anything is published.
#   bash scripts/try-server.sh ACCOUNT@SERVER    send it there, build it there and run it.
#                                                ~/muselens-try/server keeps the name for later
#   bash scripts/try-server.sh                   the same again
#   bash scripts/try-server.sh database          the same with a change of the database, after the
#                                                owner agreed to it
#   bash scripts/try-server.sh build [NAME]      only send and build, so that the next one is quick
#   bash scripts/try-server.sh back              the server that ran right before this one, and once
#                                                more the other way. Never changes the database
#   bash scripts/try-server.sh published         the published server and its database again
#   bash scripts/try-server.sh back now          either of the two without waiting for work or a
#                                                backup
# On the server itself the same commands work without a name. Takes the checkout as it is, with
# changes that are not committed. Only the first build is long. It makes a backup when the last
# one is older than 26 hours, as one is made every night, holds new work back like the updater,
# waits until nothing runs and replaces the server. One that does not answer is replaced by the one
# that ran before. A change of the database is refused without the word for it. With it the server
# stops for the backup and the change, and when anything fails the change is taken back. The program for the daily backup only knows one database, so it changes
# along. A version that is published meanwhile and does not work makes the updater go back to the
# published server and its database. The updater still knows the published version only: apps are offered
# that one, and the next published version replaces this one.
set -euo pipefail
umask 077
stop() { echo "$*" >&2; exit 1; }
repo=$(cd "$(dirname "$0")/.." && pwd -P)
. "$repo/server/scripts/database-way.sh"
work="$HOME/muselens-try"
mkdir -p "$work"; chmod 700 "$work"
usage() { sed -n '2,/^set /{/^set /!p;}' "$0"; exit 2; }
mode='' name='' now=''
for word; do
    case $word in
        build|back|published|database) [[ -z $mode ]] || usage; mode=$word;;
        now) now=now;;
        -*) usage;;
        *) [[ -z $name ]] || usage; name=$word;;
    esac
done
[[ -z $now || $mode == back || $mode == published ]] || usage
# Other code has another number, or nobody sees that it is another server.
# What was sent to the server was looked at before.
if [[ $mode != back && $mode != published && -f $repo/scripts/release.mjs ]] && command -v node >/dev/null; then
    used=()
    [[ $mode == build ]] || used=(--used server)
    node "$repo/scripts/release.mjs" ${used[@]+"${used[@]}"} >/dev/null || stop 'The versions do not fit. Nothing was changed.'
fi

# The code that is put into use is kept on the NAS once it runs. What a Mac sent was made there.
kept=''
if [[ ( -z $mode || $mode == database ) && -e $repo/.git && -z ${MUSELENS_TRY_LOG:-} ]]; then
    kept=$(bash "$repo/scripts/keep-code.sh" make server) || echo 'The code of this server cannot be kept on the NAS.' >&2
fi
keep() { [[ -z $kept ]] || bash "$repo/scripts/keep-code.sh" bring server "$kept" || true; }

if [[ $(uname -s) != Linux ]]; then
    [[ -z $name ]] || echo "$name" > "$work/server"
    [[ -s $work/server ]] || stop 'Name the server once: bash scripts/try-server.sh ACCOUNT@SERVER'
    server=$(<"$work/server")
    # The times of the files go along. By them the build knows what changed.
    ssh "$server" 'mkdir -p -m 700 muselens-try/source/scripts'
    rsync -a --delete --exclude target --exclude node_modules --exclude /bin --exclude '.env*' \
        "$repo/server/" "$server:muselens-try/source/server/"
    rsync -a "$repo/scripts/try-server.sh" "$server:muselens-try/source/scripts/"
    ssh "$server" "bash muselens-try/source/scripts/try-server.sh $mode $now"
    keep
    exit
fi

[[ -z $name ]] || usage
if [[ -z ${MUSELENS_TRY_LOG:-} ]]; then
    # A lost connection must not end it halfway: it runs by itself and this only shows it.
    export MUSELENS_TRY_LOG="$work/last.log"
    exec 8>> "$work/run.lock"
    flock --nonblock 8 || { tail -3 "$MUSELENS_TRY_LOG"; stop "The one before still runs. Follow it: tail -f $MUSELENS_TRY_LOG. While it waits it may be ended: pkill -f try-server.sh"; }
    : > "$MUSELENS_TRY_LOG"
    setsid bash "$0" ${mode:+"$mode"} ${now:+"$now"} > "$MUSELENS_TRY_LOG" 2>&1 < /dev/null &
    tail -n +1 -f --pid=$! "$MUSELENS_TRY_LOG" 8>&- &
    ended=0
    wait %1 || ended=$?
    wait
    ((ended)) || keep
    exit $ended
fi

# Nothing ends without a word.
set -E
trap 'echo "Stopped by an error in line $LINENO of try-server.sh." >&2' ERR
# Not `systemctl cat`: only root may read the unit file on some computers.
home=$(systemctl show --property ExecStart --value muselens-update.service | sed -n 's/.* --home \([^ ]*\).*/\1/p')
[[ -n $home && -d $home/releases ]] ||
    stop "The folder of the automatic updates was not found${home:+: $home}. Look at: systemctl show -p ExecStart muselens-update.service"
image=muselens-backend
published=$(cd "$home/current" && pwd -P)
program="$published/bin/muselens-ops"
trial="$home/trial"
# The one that ran before the present one, for `back`. Without a release.env it was the published one.
previous="$home/trial-before"
status="$home/updates/shared/status.json"
operate() {
    "$program" --project-root "$published" --environment-file "$home/settings/operator.env" "$@"
}
compose() { # folder of a release, command
    docker compose --project-name muselens --env-file "$home/settings/server.env" --env-file "$1/release.env" \
        --project-directory "$1" --file "$1/compose.unified.yaml" "${@:2}"
}
# What Docker does with the server when the computer starts again.
after_restart() { compose "$1" ps --all --quiet | xargs --no-run-if-empty docker update --restart "$2" >/dev/null; }
# A server that only waits for a backup or a change comes back by itself after a power cut.
pause() { after_restart "$1" always && compose "$1" stop; }
named() { echo "$image:$(sed -n 's/^MUSELENS_IMAGE_TAG=//p' "$1/release.env")"; }
# Whether this is the one in the container, also when it is not healthy.
is() { [[ -f $1/release.env && $(compose "$1" ps --all --format '{{.Image}}' 2>/dev/null) == "$(named "$1")" ]]; }
runs() { [[ $(compose "$1" ps --format '{{.Image}} {{.State}} {{.Health}}') == "$(named "$1") running healthy" ]]; }
version_of() { sed -n 's/^pub const SERVER_VERSION: &str = "\(.*\)";$/\1/p' "$1"; }
start() {
    compose "$1" up --detach --wait --wait-timeout 180 --no-build --pull never --remove-orphans &&
        after_restart "$1" unless-stopped
}
# What `/healthz` of the server of this source says of itself, one a line.
numbers_of() {
    sed -nE 's/^pub const SERVER_VERSION: &str = "(.*)";$/"version":"\1"/p; s/^pub const SERVER_BUILD: i64 = ([0-9]+);$/"build":\1/p
        s/^pub const DATABASE_VERSION: i64 = ([0-9]+);$/"database":\1/p' "$1"
}
works() { # folder, numbers or nothing
    local address answer number
    runs "$1" && address=$(compose "$1" port backend 8080) || return 1
    answer=$(curl -fsS --noproxy '*' --max-time 15 "http://$address/healthz") || return 1
    # It says them itself, as the screens show what it says.
    while read -r number; do
        [[ -z $number || $answer == *"$number"[,}]* ]] || { echo "It runs, but not as $number: $answer" >&2; return 1; }
    done <<< "$2"
    curl -fsS --noproxy '*' --max-time 15 "http://$address/readyz" >/dev/null
}
says() { # what the server in the container calls itself, in one line
    local address
    address=$(compose "$1" port backend 8080) &&
        curl -fsS --noproxy '*' --max-time 15 "http://$address/healthz" |
        sed -nE 's/.*"version":"([^"]*)".*/\1 &/; s/^([^ ]*) .*"build":([0-9]+).*/\1 build \2/p'
}
# The server reads there whether it may give out new work. The next look of the updater writes
# it anew, so nothing stays held back when this ends in any way.
tell() {
    sed -E "s/\"seen_at\":\"[^\"]*\"/\"seen_at\":\"$(date -u +%Y-%m-%dT%H:%M:%SZ)\"/; s/\"state\":\"[a-z_]*\"/\"state\":\"$1\"/" \
        "$status" > "$status.try"
    chmod --reference="$status" "$status.try"
    mv -f "$status.try" "$status"
}

# ---- The database ----
# Every script that a trial could need, also to go back after its checkout is gone.
ways="$home/trial-database"
setting() {
    local value
    value=$(sed -n "s/^MUSELENS_$1=//p" "$home/settings/operator.env" | tail -1)
    [[ -n $value ]] || value=$(sed -n "s/^MUSELENS_$1=//p" "$home/settings/server.env" | tail -1)
    [[ -n $value || -n ${2:-} ]] || stop "The setting MUSELENS_$1 is missing."
    printf '%s' "${value:-$2}"
}
sql() { # options of psql, script on stdin
    local folder trust ended=0
    ! grep -qE '^postgres(ql)?://|\\' "$(setting POSTGRES_SCHEMA_DSN_FILE)" ||
        stop 'MUSELENS_POSTGRES_SCHEMA_DSN_FILE has to hold host=... port=... without backslashes. Nothing was changed.'
    folder=$(mktemp -d "$work/sql.XXXXXXXX")
    { echo '[muselens]'; sed -E "s/ +([a-z_]+)=/\n\1=/g" "$(setting POSTGRES_SCHEMA_DSN_FILE)" | sed -E "s/^([a-z_]+)='(.*)'\$/\1=\2/; /^\$/d"; echo 'connect_timeout=5'; } > "$folder/service"
    trust=$(sed -n 's/^sslrootcert=//p' "$folder/service")
    mkdir -p "$(setting BACKUP_DIR)/database-changes"
    docker run --rm --interactive --user "$(id -u):$(id -g)" --network "$(setting POSTGRES_CLIENT_NETWORK bridge)" \
        --read-only --cap-drop ALL --security-opt no-new-privileges --env PGSERVICEFILE=/service --env PGSERVICE=muselens \
        --volume "$folder/service:/service:ro" --volume "$(setting POSTGRES_CA_FILE):$trust:ro" \
        --volume "$(setting BACKUP_DIR)/database-changes:/export" \
        --add-host "$(setting POSTGRES_HOST):$(setting POSTGRES_ADDRESS)" "$(setting POSTGRES_CLIENT_IMAGE)" \
        psql -XqAt -v ON_ERROR_STOP=1 "$@" || ended=$?
    rm -rf "$folder"
    return $ended
}
schema() { { echo 'SET search_path=pg_catalog;'; cat "$ways/identity.sql"; } | sql; }
way() { database_way "$ways/changes" "$1" "$2"; } # from to
# The published program stands beside its place since before the first change of the database.
# Without it the database is the one of the published server, and nobody has to ask.
present() { if [[ -f $program.published || $mode == database ]]; then schema; else echo "$has"; fi; }
# The file is there whole or not at all, also on a full disk or after a power cut.
put() { # file, place
    install -m 700 "$1" "$2.next" && cmp -s "$1" "$2.next" && sync "$2.next" && mv -f "$2.next" "$2" && sync "$(dirname "$2")" && return
    rm -f "$2.next"
    return 1
}
change() { # to
    local now steps step
    now=$(schema) || return 1
    [[ $now != "$1" ]] || return 0
    steps=$(way "$now" "$1") || { echo "No way from the database ${now:0:16} to ${1:0:16}."; return 1; }
    [[ -f $program.published ]] || put "$program" "$program.published" || return 1
    echo "The database changes from ${now:0:16} to ${1:0:16}."
    # Each is one transaction. After one that fails, the way back starts where the last one ended.
    for step in $steps; do
        sql -v "export_file=/export/$(date -u +%Y%m%dT%H%M%SZ)-${step%.sql}.jsonl" < "$ways/changes/$step" >/dev/null || return 1
    done
    [[ $(schema) == "$1" ]]
}
# The programs of a release work with its own database only: the daily backup would fail. Each
# that a trial brought is kept by its database, for as long as one could need it.
tools() { # schema
    local fits="$ways/programs/$1"
    [[ $1 != "$has" ]] || fits="$program.published"
    [[ $1 != "$has" || -f $fits ]] || return 0
    [[ -f $fits ]] || { echo "No program knows the database ${1:0:16}."; return 1; }
    cmp -s "$fits" "$program" && return
    put "$fits" "$program" || return 1
    # An older one makes no notes of its backups, and the last note would only grow old. One that
    # makes them has the name of the note in it, and what it finds is still true.
    grep -qaF backed-up "$program" || rm -f "$home/updates/shared/backed-up"
}

# From one that was cut off.
rm -rf "$work"/sql.* "$work/backed-up"
exec 9<> "$home/updates/pass.lock"
alone() {
    flock --wait 900 9 || stop 'An update is running. Try again later.'
    grep -q '"step": null' "$home/updates/memory.json" || stop 'An update is not finished. Try again in a few minutes.'
    [[ $(cd "$home/current" && pwd -P) == "$published" ]] || stop 'An update came in between. Try again.'
}
answers() { # Up to three minutes for one that still starts, for example after a power cut.
    local until=$((SECONDS + 180))
    until works "$1" ''; do
        [[ -n $(compose "$1" ps --quiet --status running) ]] && ((SECONDS < until)) || return 1
        sleep 5
    done
}
# Not at every trial: only the newest seven of these are kept. A backup is whole once
# its manifest is there, whoever made it.
saved() {
    local folder last recent
    folder=$(setting BACKUP_DIR)
    last=$(find "$folder" -maxdepth 1 -name '*.dump.manifest.json' -printf '%TY-%Tm-%Td %TH:%TM\n' | sort | tail -1)
    recent=$(find "$folder" -maxdepth 1 -name '*.dump.manifest.json' -mmin -1560 | head -1)
    if [[ -n $asked || -n $recent ]]; then
        echo "No new backup. The last one: ${last:-none}."
        return
    fi
    echo "The last backup: ${last:-none}. A new one is made."
    local kind=--scheduled # A program from before this kind knows only this one.
    [[ $(operate backup --help 2>/dev/null) != *--before-update* ]] || kind=--before-update
    operate backup $kind
}
before_change() { # A program from before this kind of backup makes one by hand.
    local kind=''
    [[ $(operate backup --help 2>/dev/null) != *--before-change* ]] || kind=--before-change
    operate backup $kind
}
# To the second folder. The server runs already and nothing waits for it: what fails is told in the
# file, and the backup of the night copies what is missing.
copy_backups() {
    [[ -n $(setting BACKUP_COPY_DIR ' ' | tr -d ' ') ]] || return 0
    # Apart from this session and its locks, so that neither its end nor the next swap touches it.
    setsid "$program" --project-root "$published" --environment-file "$home/settings/operator.env" \
        backup-copies --now </dev/null &> "$work/copies.log" 8>&- 9>&- &
    echo "The backup is copied to the second folder meanwhile: $work/copies.log"
}
replace() { # new folder, numbers or nothing, schema
    local old=$published ended=0 until=$((SECONDS + 3600)) before fits asked=$now rescue='bash scripts/try-server.sh published'
    # The same once more would fail the same way.
    [[ $mode != published ]] || rescue+=' now'
    alone
    # One that has just started is not healthy yet.
    ! is "$trial" || old=$trial
    ran=$old
    # One that was cut off could have left a program that does not know the database.
    before=$(present)
    tools "$before" || true
    # Cut off between two changes. No program knows this database, so nothing runs on it and nothing
    # can back it up. The backup from right before the first change is there.
    [[ $before == "$has" || -f $ways/programs/$before ]] || asked=now now=now
    trap 'tell up_to_date' EXIT
    # One that is broken never finishes its work.
    [[ -n $now ]] || answers "$old" || { echo 'The present server does not answer.'; now=now; }
    # Nobody wants one back that does not run. But `back` never changes the database.
    [[ -z $now ]] || runs "$old" || [[ $mode == back && $before != "$has" ]] || old=$published
    # The database of the one that would come back.
    fits=$before
    [[ $old != "$published" ]] || fits=$has
    if [[ $before != "$3" && -z $asked ]]; then
        echo 'The backup is made right before the change of the database.'
    else
        saved || stop 'The backup failed. Nothing was changed.'
    fi
    [[ -n $now ]] || echo 'Waiting until nothing runs. New work is held back.'
    while [[ -z $now ]]; do
        tell waiting_for_work
        sleep 5
        operate check-idle >/dev/null 2>"$work/idle" && break
        ((SECONDS < until)) || { cat "$work/idle"; stop 'Something still runs after an hour. Nothing was changed.'; }
    done
    tell installing
    if [[ $before != "$3" ]]; then
        # The backup is one that is kept. With what the server wrote last, as nothing runs any more.
        if ! pause "$old" || { [[ -z $asked ]] && ! before_change; }; then
            start "$old" && works "$old" '' || stop "THE SERVER DOES NOT RUN. $rescue"
            stop 'The server could not be stopped or the backup failed. Nothing was changed.'
        fi
    fi
    { [[ $before == "$3" ]] || { change "$3" && tools "$3"; }; } && start "$1" && works "$1" "$2" || ended=1
    if ((ended)); then
        compose "$1" logs --tail 40 backend || true
        echo 'It does not answer. The one before starts again.'
        [[ $before$fits == "$3$3" ]] || compose "$1" stop || true
        [[ $before$fits == "$3$3" ]] || { change "$fits" && tools "$fits"; } ||
            stop "THE SERVER DOES NOT RUN, and the database did not change back. $rescue"
        start "$old" && works "$old" '' || stop "THE SERVER DOES NOT RUN. $rescue"
        stop 'The server is the one that ran before.'
    fi
}
settle() { # folder of the one that runs now, of the one that ran until now
    local aside="$home/trial-aside"
    rm -rf "$aside"
    [[ $2 != "$trial" ]] || mv "$trial" "$aside"
    if [[ $1 != "$published" && $1 != "$trial" ]]; then
        rm -rf "$trial"
        mv "$1" "$trial"
    fi
    rm -rf "$previous"
    if [[ -d $aside ]]; then mv "$aside" "$previous"; else mkdir "$previous"; fi
    [[ $1 == "$published" ]] || says "$trial" > "$trial/says" || true
}
tidy() { # All images of trials but that of the present one and that of the one before.
    local keep='' folder
    for folder in "$trial" "$previous"; do [[ ! -f $folder/release.env ]] || keep+=" $(named "$folder") "; done
    docker images "$image" --format '{{.Repository}}:{{.Tag}}' | { grep ":trial-" || true; } |
        while read -r known; do [[ $keep == *" $known "* ]] || docker rmi "$known" >/dev/null || true; done
}

mkdir -p "$ways"/{changes,programs}
put "$repo/server/crates/postgres/sql/compact/identity.sql" "$ways/identity.sql"
for file in "$repo"/server/operations/sql/changes/*.sql; do
    [[ ! -f $file ]] || cmp -s "$file" "$ways/changes/${file##*/}" || put "$file" "$ways/changes/${file##*/}"
done
# The database that the published server knows, for this and for the updater. Kept beside it,
# because the packages of the apps can become newer ones.
if [[ ! -s $published/database.identity ]]; then
    has=$(sed -n 's/.*"database": *"\([0-9a-f]\{64\}\)".*/\1/p' "$home/updates/shared/apps/$(basename "$published")/manifest.json" 2>/dev/null) || has=''
    # Before the first change it is the present one.
    [[ -n $has || -f $program.published ]] || has=$(schema)
    [[ $has =~ ^[0-9a-f]{64}$ ]] || stop 'The database of the published server could not be read.'
    echo "$has" > "$work/database.identity"
    put "$work/database.identity" "$published/database.identity"
fi
has=$(<"$published/database.identity")

# From one that was cut off right after its start: what runs already gets its place, or going back
# from the next one would skip it.
for cut in "$home/trial-new" "$previous"; do
    is "$cut" && answers "$cut" || continue
    if [[ -d $trial ]]; then settle "$cut" "$trial"; else settle "$cut" "$published"; fi
done

known=$(present)
# One from before this was noted. Its database is the present one, as it works.
if is "$trial" && works "$trial" ''; then
    [[ -s $trial/database ]] || echo "$known" > "$trial/database"
    [[ -s $trial/says ]] || says "$trial" > "$trial/says" || true
fi

if [[ $mode == published ]]; then
    if works "$published" '' && [[ $known == "$has" ]]; then
        echo 'The published server runs already.'
    else
        replace "$published" '' "$has"
        [[ $ran == "$published" ]] || settle "$published" "$ran"
        tidy
    fi
    echo "The published server runs: $(says "$published" || true)"
    exit
fi

if [[ $mode == back ]]; then
    alone # Or the updater could replace the server while this looks for the one before.
    target=''
    if is "$trial"; then
        if [[ -f $previous/release.env ]]; then target=$previous; elif [[ -d $previous ]]; then target=$published; fi
    elif [[ -f $trial/release.env ]]; then
        target=$trial # An update of the published server replaced it.
    elif [[ -f $previous/release.env ]]; then
        target=$previous
    fi
    other='The published server and its database: bash scripts/try-server.sh published'
    [[ -n $target ]] || stop "It is not known which server ran before this one. Nothing was changed. $other"
    if [[ $target == "$published" ]]; then
        what='the published server' wants=$has
    else
        what=$(cat "$target/says" 2>/dev/null) || true
        what="${what:-the server} ($(sed -n 's/^MUSELENS_IMAGE_TAG=//p' "$target/release.env"))"
        wants=$(cat "$target/database" 2>/dev/null) || true
        docker image inspect "$(named "$target")" >/dev/null 2>&1 ||
            stop "The server before is $what, but its image is gone. Nothing was changed. $other"
    fi
    [[ $wants == "$known" ]] ||
        stop "The server before is $what. It works with the database ${wants:0:16}, but the present one is ${known:0:16}. Nothing was changed, as going back does not change the database. $other"
    echo "Back to $what."
    replace "$target" '' "$known"
    settle "$target" "$ran"
    tidy
    [[ $target == "$published" ]] || target=$trial
    echo "The server before runs again: $(says "$target" || true). Once more the other way: bash scripts/try-server.sh back"
    exit
fi

source="$repo/server"
version=$(version_of "$source/crates/core/src/base/product.rs")
needs=$(<"$source/crates/postgres/sql/compact/identity.sha256")
numbers=$(numbers_of "$source/crates/core/src/base/product.rs")
[[ -n $version && -n $needs && $(wc -l <<< "$numbers") == 3 ]] || stop 'The versions could not be read.'
if [[ $needs != "$known" ]]; then
    way "$known" "$needs" >/dev/null && way "$needs" "$known" >/dev/null ||
        stop "No way there and back between the databases ${known:0:16} and ${needs:0:16}. Is this checkout older than the server?"
    [[ $mode == database || $mode == build ]] ||
        stop 'This server needs a change of the database. Once the owner agrees: bash scripts/try-server.sh database'
fi
new="$home/trial-new"
rm -rf "$new"
mkdir "$new"
cp "$source/compose.unified.yaml" "$new/"
tag=trial-$(date -u +%Y%m%d%H%M%S)
echo "Building $version. The first time takes a while."
jobs=$(($(nproc) / 2))
build() { # target, options
    docker build --quiet --target "$1" --build-arg MUSELENS_TRIAL=1 --build-arg MUSELENS_COMMIT=trial \
        --build-arg "MUSELENS_BUILD_JOBS=$((jobs > 0 ? jobs : 1))" --build-arg "MUSELENS_VERSION=$version" \
        "${@:2}" "$source" >/dev/null
}
build unified --build-arg "MUSELENS_MADE=$(date -u +%Y-%m-%dT%H:%M:%SZ)" --tag "$image:$tag"
[[ $needs == "$has" ]] || build compact-operations --output "type=local,dest=$new"
echo "Built in $SECONDS s"
if [[ $mode == build ]]; then docker rmi "$image:$tag" >/dev/null; rm -rf "$new"; exit; fi
echo "MUSELENS_IMAGE_TAG=$tag" > "$new/release.env"
echo "$needs" > "$new/database"
compose "$new" config --quiet || stop 'The settings of this server do not fit. Nothing was changed.'
[[ $needs == "$has" ]] || put "$new/muselens-ops" "$ways/programs/$needs"
replace "$new" "$numbers" "$needs"
settle "$new" "$ran"
copy_backups
tidy
# The one before works with the database from before the change.
undo=back
[[ $needs == "$known" ]] || undo='published, as the database changed'
# It runs already, so nothing in the look at it all makes this fail.
compose "$trial" exec -T backend muselens server report || true
echo "$(tr -d '"' <<< "$numbers" | paste -sd " ") runs, $tag. To go back: bash scripts/try-server.sh $undo"
