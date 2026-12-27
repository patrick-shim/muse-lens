#!/bin/bash
# The last part of a release: check, sign and publish.
#   bash scripts/publish.sh publish <folder>    in the workflow "Publish a release" and nowhere else
#   bash scripts/publish.sh rehearse <folder>   signs with a throwaway key and publishes nothing
# The folder holds what one run of "Build a release" made from this very commit, a folder for
# each: server, MuseLens-mac-arm64 and Windows-Setup-*. So nothing that was made on a
# computer at home is ever published.
# WITHOUT_WINDOWS=yes leaves the setup out: apps on Windows then stay as they are.
# `add-windows <folder>` adds the setup to a release that is out without one, in the workflow "Add
# Windows to a release". It needs no key: the signed list stays as it is, and people install this
# file by hand. The next release with Windows then updates them like the others.
# For the workflows also: check-build, is-published, built, lacks-windows.
set -euo pipefail
umask 077
# Only the signing itself may see it.
key=${MUSELENS_UPDATE_KEY:-}; unset MUSELENS_UPDATE_KEY
repo=$(cd "$(dirname "$0")/.." && pwd -P)
database=$repo/server/crates/postgres/sql/compact/identity.sha256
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
        [[ -f $repo/server/operations/sql/changes/$way.sql ]] || stop "The database changes, but $way.sql is missing."
    done
}
from_main() {
    [[ ${GITHUB_REPOSITORY:-$home} == "$home" ]] || stop "Installed programs look for releases in $home."
    [[ -z $(git -C "$repo" status --porcelain) ]] || stop 'This checkout has changes.'
    if [[ -n ${GITHUB_ACTIONS:-} ]]; then [[ $GITHUB_REF == refs/heads/main ]]
    else [[ $(gh api "repos/$home/commits/main" --jq .sha) == "$(git -C "$repo" rev-parse HEAD)" ]]; fi ||
        stop 'A release is made from main.'
    ! is_published || stop "$version is published already. Raise it with scripts/release.mjs --next."
}
# Main may be at the next version already. Then the fixes for Windows are on release/<version>.
lacks_windows() {
    local manifest commit
    commit=$(git -C "$repo" rev-parse HEAD)
    [[ ${GITHUB_REPOSITORY:-$home} == "$home" ]] || stop "Installed programs look for releases in $home."
    [[ ${GITHUB_REF:-} == refs/heads/main || ${GITHUB_REF:-} == "refs/heads/release/$version" ]] ||
        stop "This needs main or release/$version."
    is_published || stop "$version is not published yet. Windows can be a part of it: see release.yml."
    ! gh api "repos/$home/releases/tags/$version" --jq '.assets[].name' | grep -xF "$setup" >/dev/null ||
        stop "$version has a setup for Windows already. What is out never changes."
    gh release download "$version" --repo "$home" --pattern manifest.json --dir "$work"
    manifest=$(node -p "require('$work/manifest.json').build")
    [[ $manifest == "$build" ]] || stop "$version is out as build $manifest, not $build."
    [[ $(gh api "repos/$home/compare/$version...$commit" --jq .status) =~ ^(ahead|identical)$ ]] ||
        stop "This commit does not contain the published $version."
}
is_published() { gh api "repos/$home/git/ref/tags/$version" >/dev/null 2>&1; }
# The newest run of "Build a release" on main for this very commit, once it has passed. Runs of
# pull requests and of other copies of the repository do not count.
built() {
    local commit run state
    commit=$(git -C "$repo" rev-parse HEAD)
    while :; do
        read -r run state < <(gh api "repos/$home/actions/workflows/build.yml/runs?branch=main&head_sha=$commit&per_page=50" --jq '
            [.workflow_runs[] | select(.head_repository.full_name == .repository.full_name)
                | select(.event == "push" or .event == "workflow_dispatch")][0] // empty
            | "\(.id) \(.conclusion // "unfinished")"') || stop 'This commit was not built. Run "Build a release" on main.'
        case $state in
            success) echo "run=$run"; return ;;
            unfinished) echo "Run $run still builds and tests." >&2; sleep 20 ;;
            *) stop "Run $run ended with $state. Nothing is published." ;;
        esac
    done
}

mode=${1:-}
case $mode in
    check-build) check; exit ;;
    is-published) is_published; exit ;;
    lacks-windows) lacks_windows; exit ;;
    built) from_main; check; built; exit ;;
    publish)
        [[ ${GITHUB_ACTIONS:-} == true ]] || stop 'Only the workflow "Publish a release" publishes.'
        from_main; check ;;
    add-windows)
        [[ ${GITHUB_ACTIONS:-} == true ]] || stop 'Only the workflow "Add Windows to a release" adds it.'
        lacks_windows
        made=("${2:?The folder with the files}"/Windows-Setup-*/"$setup")
        (( ${#made[@]} == 1 )) && [[ -f ${made[0]} ]] || stop "Missing: $setup"
        # Without --clobber, GitHub refuses a second file of this name.
        gh release upload "$version" "${made[0]}" --repo "$home"
        echo "$version is there for Windows too." | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
        exit ;;
    rehearse) ;;
    *) sed -n '2,13p' "$0"; exit 2 ;;
esac
folder=$(cd "${2:?The folder with the files}" && pwd -P)
release=$work/release; mkdir "$release"
images=("$folder"/MuseLens-mac-arm64/*.dmg)
(( ${#images[@]} == 1 )) && [[ ${images[0]} == */"$name-$version"-mac-arm64.dmg ]] ||
    stop "The folder needs the one disk image of $version."
image=$(basename "${images[0]}")
from=("$folder/server/server.tar" "${images[0]}")
files=(server.tar "$image") packages=(--package server-linux-x64=server.tar --package "mac-arm64=$image")
if [[ -z ${WITHOUT_WINDOWS:-} ]]; then
    from+=("$folder"/Windows-Setup-*/"$setup") files+=("$setup") packages+=(--package "windows-x64=$setup")
fi
for file in "${from[@]}"; do [[ -f $file ]] || stop "Missing: $file"; done
mv -- "${from[@]}" "$release"
# The programs themselves tell from which commit they are.
commit=$(git -C "$repo" rev-parse HEAD)
tar -xOf "$release/server.tar" ./bin/muselens-ops >"$work/muselens-ops"
chmod 700 "$work/muselens-ops"
[[ $("$work/muselens-ops" --version) == *"$version (build $build, ${commit:0:12})" ]] ||
    stop 'The server was made from something else than this commit.'

(cd "$repo/server" && cargo build --locked --release -p muselens-release)
tool=${CARGO_TARGET_DIR:-$repo/server/target}/release/muselens-release
trusted=()
if [[ $mode == rehearse ]]; then
    trusted=(--key "$("$tool" new-key "$work/throwaway.key")")
    key=$(cat "$work/throwaway.key")
elif [[ -z $key ]]; then
    stop 'Missing: MUSELENS_UPDATE_KEY. See scripts/update-key.sh.'
fi
# What is new is told by `notes` in release.json, the same words as in the app.
value 'notes.join("\n")' >"$work/notes.txt"
grep -q . "$work/notes.txt" || stop 'Say what is new: notes in release.json, then scripts/release.mjs --sync.'
# `"asks_below": 164` in release.json: apps before that build wait for the owner's click.
asks_below=$(value 'asks_below ?? 0')
cd "$release"
MUSELENS_UPDATE_KEY=$key "$tool" sign . --asks-below "$asks_below" --commit "$commit" --notes "$work/notes.txt" --database "$database" \
    "${packages[@]}"
key=
# As every installed program will. It also proves that they know this key.
"$tool" check . ${trusted[@]+"${trusted[@]}"} | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
[[ $mode == publish ]] || exit 0

sed -n 's/^ *\([^ ].*\)/- \1/p' "$work/notes.txt" >"$work/body.md"
# A draft until every file is there, so nobody finds half a release.
gh release create "$version" --repo "$home" --target "$commit" --title "$name $version" \
    --notes-file "$work/body.md" --latest "${files[@]}" manifest.json manifest.sig
echo "Published $version. The server looks every three minutes." | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
