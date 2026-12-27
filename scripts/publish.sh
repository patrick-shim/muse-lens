#!/bin/bash
# The last part of a release: check, sign and publish. The workflow "Publish a release" uses it:
#   bash scripts/publish.sh check
#   bash scripts/publish.sh publish <folder> "What is new; one more thing"
# The folder holds the three files that the same run made from this commit of main: server.tar,
# the disk image and the Windows setup. `publish` works nowhere else, so nothing that was made
# on a computer at home is ever published.
# WITHOUT_WINDOWS=yes leaves the setup out: apps on Windows then stay as they are.
# `rehearse` instead of `publish` signs with a throwaway key and publishes nothing. It works
# everywhere.
set -euo pipefail
umask 077
# Only the signing itself may see it.
key=${MUSELENS_UPDATE_KEY:-}; unset MUSELENS_UPDATE_KEY
repo=$(cd "$(dirname "$0")/.." && pwd -P)
database=$repo/scrapper-server/crates/postgres/sql/compact/identity.sha256
stop() { echo "${GITHUB_ACTIONS:+::error::}$1" >&2; exit 1; }
value() { node -p "require('$repo/release.json').$1"; }
version=$(value version) build=$(value build) name=$(value name)
home=$(value repository) setup=$name-Windows-Setup.exe
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

# Newer than what is published, and with a way there and back for the database.
check() {
    node "$repo/scripts/release.mjs" >/dev/null
    # The first release of this kind has none before it.
    local latest before from to way
    latest=$(gh api "repos/$home/releases?per_page=100" --jq 'map(select((.draft or .prerelease) | not))[0].tag_name // ""')
    [[ -n $latest ]] || return 0
    gh release download "$latest" --repo "$home" --pattern manifest.json --dir "$work"
    before=$(node -p "require('$work/manifest.json').build")
    from=$(node -p "require('$work/manifest.json').database") to=$(cat "$database")
    (( build > before )) || stop "Build $build is not newer than $before."
    [[ $from != "$to" ]] || return 0
    for way in "${from:0:16}-${to:0:16}" "${to:0:16}-${from:0:16}"; do
        [[ -f $repo/scrapper-server/operations/sql/changes/$way.sql ]] || stop "The database changes, but $way.sql is missing."
    done
}
from_main() {
    [[ ${GITHUB_REPOSITORY:-$home} == "$home" ]] || stop "Installed programs look for releases in $home."
    [[ -z $(git -C "$repo" status --porcelain) ]] || stop 'This checkout has changes.'
    if [[ -n ${GITHUB_ACTIONS:-} ]]; then [[ $GITHUB_REF == refs/heads/main ]]
    else [[ $(gh api "repos/$home/commits/main" --jq .sha) == "$(git -C "$repo" rev-parse HEAD)" ]]; fi ||
        stop 'A release is made from main.'
    ! gh api "repos/$home/git/ref/tags/$version" >/dev/null 2>&1 ||
        stop "$version is published already. Raise it with scripts/release.mjs --next."
}

mode=${1:-}
case $mode in
    check) from_main; check; echo "$version (build $build) can be published."; exit ;;
    check-rehearsal) check; exit ;;
    publish)
        [[ ${GITHUB_ACTIONS:-} == true ]] || stop 'Only the workflow "Publish a release" publishes.'
        from_main; check ;;
    rehearse) ;;
    *) sed -n '2,11p' "$0"; exit 2 ;;
esac
folder=$(cd "${2:?The folder with the files}" && pwd -P)
images=("$folder"/*.dmg)
(( ${#images[@]} == 1 )) && [[ ${images[0]} == */"$name-$version"-mac-arm64.dmg ]] ||
    stop "The folder needs the one disk image of $version."
image=$(basename "${images[0]}")
files=(server.tar "$image") packages=(--package server-linux-x64=server.tar --package "mac-arm64=$image")
if [[ -z ${WITHOUT_WINDOWS:-} ]]; then files+=("$setup") packages+=(--package "windows-x64=$setup"); fi
for file in "${files[@]}"; do [[ -f $folder/$file ]] || stop "Missing: $file"; done

(cd "$repo/scrapper-server" && cargo build --locked --release -p scrapper-release)
tool=${CARGO_TARGET_DIR:-$repo/scrapper-server/target}/release/scrapper-release
trusted=()
if [[ $mode == rehearse ]]; then
    trusted=(--key "$("$tool" new-key "$work/throwaway.key")")
    key=$(cat "$work/throwaway.key")
elif [[ -z $key ]]; then
    stop 'Missing: MUSELENS_UPDATE_KEY. See scripts/update-key.sh.'
fi
tr ';' '\n' <<<"${3:-}" >"$work/notes.txt"
# `"asks_below": 164` in release.json: apps before that build wait for the owner's click.
asks_below=$(value 'asks_below ?? 0')
cd "$folder"
MUSELENS_UPDATE_KEY=$key "$tool" sign . --asks-below "$asks_below" --commit "$(git -C "$repo" rev-parse HEAD)" --notes "$work/notes.txt" --database "$database" \
    "${packages[@]}"
key=
# As every installed program will. It also proves that they know this key.
"$tool" check . ${trusted[@]+"${trusted[@]}"} | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
[[ $mode == publish ]] || exit 0

sed -n 's/^ *\([^ ].*\)/- \1/p' "$work/notes.txt" >"$work/body.md"
# A draft until every file is there, so nobody finds half a release.
gh release create "$version" --repo "$home" --target "$(git -C "$repo" rev-parse HEAD)" --title "$name $version" \
    --notes-file "$work/body.md" --latest "${files[@]}" manifest.json manifest.sig
echo "Published $version. The server looks every three minutes." | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
