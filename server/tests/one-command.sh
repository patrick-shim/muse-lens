#!/usr/bin/env bash
# The one command that installs a server, as an owner types it at a terminal: what it asks, what
# is left when it is cut off, and what the same command does then. With systemd it also looks
# whether updates and backups go by themselves.
#   bash tests/one-command.sh SERVER.TAR
# Run it as an account that may use Docker, on a computer without a server. Units of systemd are
# only tried where `sudo` asks for no password.
set -euo pipefail
usage() { sed -n '2,/^set /{/^set /!p;}' "$0" >&2; exit 2; }
[[ $# == 1 && -f $1 ]] || usage
package=$(realpath "$1")
cd "$(dirname "$0")/.."
[[ $(id -u) != 0 ]] || { echo 'Not as root.' >&2; exit 2; }
own=muselens-database
if docker container inspect "$own" >/dev/null 2>&1 || docker volume inspect "$own" >/dev/null 2>&1 ||
    [[ -n $(docker ps -aq --filter label=com.docker.compose.project=muselens) || -n $(compgen -G '/etc/systemd/system/muselens-*') ]]; then
    echo 'A real server lives here. This test uses its names.' >&2
    exit 1
fi
systemd=
[[ ! -d /run/systemd/system ]] || ! sudo -n true 2>/dev/null || systemd=yes
work=$(mktemp -d /tmp/muselens-one.XXXXXXXX)
home=$work/home photos=$work/photos seen=$work/seen
cleanup() {
    [[ -z $systemd ]] || {
        sudo systemctl disable --now muselens-update.timer muselens-update.path muselens-backup.timer
        # What a timer has started goes on without it, and still writes.
        sudo systemctl stop muselens-update.service muselens-backup.service
        sudo rm -f /etc/systemd/system/muselens-{update.service,update.timer,update.path,backup.service,backup.timer}
        sudo systemctl daemon-reload
    } >/dev/null 2>&1 || true
    docker ps -aq --filter label=com.docker.compose.project=muselens | xargs -r docker rm --force >/dev/null
    docker network rm muselens_default >/dev/null 2>&1 || true
    docker rm --force "$own" >/dev/null 2>&1 || true
    docker volume rm "$own" >/dev/null 2>&1 || true
    docker images -q muselens-backend | sort -u | xargs -r docker rmi --force >/dev/null 2>&1 || true
    rm -rf -- "$work"
}
trap cleanup EXIT
# Never the key: it is only one of a trial, but logs of tests are public.
fail() { echo "FAILED: $*" >&2; sed -E 's/AGE-SECRET-KEY-[0-9A-Z]+/(key)/g' "$seen" >&2 || true; exit 1; }
address=$(docker network inspect bridge -f '{{(index .IPAM.Config 0).Gateway}}')
port=18083
mkdir "$photos"; : > "$seen"
# The script as it is published, with the place of the releases in it.
tar -xf "$package" -C "$work" ./install-server.sh
! grep -q @RELEASES@ "$work/install-server.sh" || fail 'no place for the releases'
# Through a pipe, as the guide has it.
command=(bash -c 'cat "$0" | bash -s -- "$@"' "$work/install-server.sh" --home "$home" --photos "$photos" --package "$package"
    --address "$address" --port $port --time-zone Europe/Berlin)
# A terminal of its own, whose keys come from here.
begin() {
    : > "$seen"; rm -f "$work/keys"; mkfifo "$work/keys"
    script -qefc "$(printf '%q ' "${command[@]}" "$@")" "$seen" < "$work/keys" > /dev/null &
    running=$!
    exec 3> "$work/keys"
}
shown() { grep -aoF -- "$1" "$seen" | wc -l; }
wait_for() { # text, how often it has been there
    for ((i = 0; i < 3000; i++)); do
        (($(shown "$1") < ${2:-1})) || return 0
        kill -0 "$running" 2>/dev/null || fail "it ended before: $1"
        sleep 0.1
    done
    fail "it never said: $1"
}
ended() { code=0; wait "$running" || code=$?; exec 3>&-; }
type_in() { sleep 0.3; printf '%s' "$1" >&3; }
question='[y/N]' key_question='Press Enter once you have kept it' end_question='Type the last six characters'

echo '== without a terminal it only tells'
code=0; setsid "${command[@]}" < /dev/null > "$seen" 2>&1 || code=$?
[[ $code == 4 && ! -e $home && -z $(ls -A "$photos") ]] || fail "$code"

echo '== nor does it change anything after a no'
begin; wait_for "$question"; type_in $'n\n'; ended
[[ $code == 4 && ! -e $home && -z $(ls -A "$photos") ]] || fail "$code"

echo '== stopped at the recovery key, the server runs and the key is not left on the screen'
begin; wait_for "$question"; type_in $'y\n'; wait_for "$key_question"
key=$(grep -aoE 'AGE-SECRET-KEY-[0-9A-Z]+' "$seen" | tail -1)
type_in $'\x03'; ended
[[ $code != 0 && $(tail -c 200 "$seen") == *$'\x1b[?1049l'* ]] || fail "$code"
curl --silent --show-error --fail --output /dev/null "http://$address:$port/healthz" || fail 'the server'
ops=$home/bin/muselens-ops
[[ $("$ops" recovery-key) == *'not locked'* ]] || fail 'locked to a key that nobody kept'

echo '== the same command goes on with what is left'
begin; wait_for "$key_question"
[[ $(shown "$question") == 0 && $(shown "$key") -ge 1 ]] || fail 'another key, or a question again'
type_in $'\n'; wait_for "$end_question"; type_in $'WRONG1\n'
wait_for "$key_question" 2; type_in $'\n'; wait_for "$end_question" 2; type_in "${key: -6}"$'\n'; ended
[[ $code == 0 ]] || fail "$code"
[[ $("$ops" recovery-key) == *'backups are locked to'* ]] || fail 'the backups are not locked'
[[ $(ls "$home"/backups/*.dump | wc -l) == 1 ]] || fail 'the first backup'
head -c 22 "$home"/backups/*.dump | grep -q '^age-encryption.org/v1' || fail 'the first backup is not locked'
[[ -z $(compgen -G "$HOME/.muselens-package.*") ]] || fail 'the package was left behind'

echo '== once more changes nothing and asks nothing'
said=$(setsid "${command[@]}" --yes --json < /dev/null 2> /dev/null) || fail "$said"
if [[ -n $systemd ]]; then
    [[ $said == *'"left":[]'* ]] || fail "$said"
    echo '== systemd updates and backs up'
    systemctl is-enabled --quiet muselens-update.timer muselens-update.path muselens-backup.timer || fail 'the units'
    sudo systemctl start muselens-backup.service || { sudo journalctl --no-pager -n 20 -u muselens-backup.service >&2; fail 'a backup by systemd'; }
    [[ $(ls "$home"/backups/*.dump | wc -l) == 2 ]] || fail 'the backup of systemd'
else
    [[ $said == *'"left":["units"]'* ]] || fail "$said"
fi
echo 'One command checks passed'
