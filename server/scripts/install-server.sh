#!/usr/bin/env bash
# Installs the MuseLens server on this Linux computer with one command, and asks before it changes
# anything. When it was cut off, the same command goes on.
#   bash install-server.sh --photos FOLDER [--home FOLDER] [--package SERVER.TAR] [OPTION...]
# FOLDER of --home is ~/muselens when it is not named. Without --package it fetches the newest
# release. Every other option goes to `muselens-ops setup`, such as --address or --port.
set -Eeuo pipefail

# Read whole before anything runs, also when it comes through a pipe that breaks.
main() {
    local releases='@RELEASES@' home=$HOME/muselens package='' photos='' rest=()
    local usage='Usage: install-server.sh --photos FOLDER [--home FOLDER] [--package SERVER.TAR] [OPTION...]'
    stop() { echo "$1" >&2; exit "${2:-1}"; }
    while (($#)); do
        case $1 in
            --photos | --home | --package) [[ -n ${2:-} ]] || stop "$usage" 2; printf -v "${1#--}" %s "$2"; shift 2 ;;
            --photos=* | --home=* | --package=*) local word=${1#--}; printf -v "${word%%=*}" %s "${word#*=}"; shift ;;
            *) rest+=("$1"); shift ;;
        esac
    done
    [[ -n $photos ]] || stop "$usage" 2
    [[ $(uname -sm) == 'Linux x86_64' ]] || stop 'The server needs a 64-bit Linux computer with an Intel or AMD processor (x86_64).' 2
    [[ $(id -u) != 0 ]] || stop 'Run this as the account that will look after the server, not as root and without sudo.' 2
    command -v docker >/dev/null || stop 'Docker is not installed. Install Docker Engine with its Compose plugin first. The guide says how.' 2
    docker info >/dev/null 2>&1 ||
        stop "This account cannot use Docker. Run: sudo usermod -aG docker $(id -un), sign out and in again, then run this again. If it still fails, Docker is not running: sudo systemctl start docker" 2
    docker compose version >/dev/null 2>&1 || stop 'The Compose plugin of Docker is missing. The guide says how to install it.' 2

    # Beside the home: /tmp is often too small.
    work=$(mktemp -d "$HOME/.muselens-package.XXXXXXXX")
    trap 'rm -rf -- "$work"' EXIT
    local program=$home/bin/muselens-ops
    if [[ ! -e $home/updates/memory.json ]]; then
        if [[ -z $package ]]; then
            [[ $releases == http* ]] || stop "$usage" 2
            package=$work/server.tar
            echo 'Fetching the newest release...'
            curl -fL --retry 3 --progress-bar -o "$package" "$releases/latest/download/server.tar" ||
                stop 'The release could not be fetched. Look at the connection to the internet, then run this again.'
        fi
        tar -xf "$package" -C "$work" ./bin/muselens-ops || stop "This is not a server package: $package"
        program=$work/bin/muselens-ops
    fi
    "$program" setup --home "$home" --photos "$photos" --package "${package:-$work/server.tar}" ${rest[@]+"${rest[@]}"}
}
main "$@"
