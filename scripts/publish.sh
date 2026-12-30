#!/bin/bash
# The last part of a release: check, sign and publish.
#   bash scripts/publish.sh publish <folder>    in the workflow "Publish a release" and nowhere else
#   bash scripts/publish.sh rehearse <folder>   signs with a throwaway key and publishes nothing
# The folder holds what one run of "Build a release" made from this very commit, a folder for
# each: server, MuseLens-mac-arm64 and Windows-Setup-*. So nothing that was made on a
# computer at home is ever published.
# For the workflows also: check-build, is-published, built.
set -euo pipefail
umask 077
# Only the signing itself may see it.
key=${MUSELENS_UPDATE_KEY:-}; unset MUSELENS_UPDATE_KEY
repo=$(cd "$(dirname "$0")/.." && pwd -P)
database=$repo/server/crates/postgres/sql/compact/identity.sha256
. "$repo/server/scripts/database-way.sh"
stop() { echo "${GITHUB_ACTIONS:+::error::}$1" >&2; exit 1; }
value() { node -p "require('$repo/release.json').$1"; }
version=$(value client.version) build=$(value client.build) name=$(value name)
home=$(value repository) setup=$name-Windows-Setup.exe
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

# The client and the server are raised apart from each other (VERSIONS.md). Both numbers are in the
# name of a release only when they differ.
server_version=$(value server.version) server_build=$(value server.build)
tag=$version
[[ $server_version == "$version" ]] || tag=client-$version-server-$server_version
raises_client=yes raises_server=yes

# Newer than what is published, and with a way there and back for the database. It tells which
# side is raised, and leaves the manifest before this one in $work.
check() {
    node "$repo/scripts/release.mjs" >/dev/null
    # The first release of this kind has none before it.
    local apart before server_before from to changes
    latest=$(gh api "repos/$home/releases?per_page=100" --jq 'map(select((.draft or .prerelease) | not))[0].tag_name // ""')
    [[ -n $latest ]] || return 0
    gh release download "$latest" --repo "$home" --pattern manifest.json --dir "$work"
    read -r apart before server_before from < <(node -p "
        const told = require('$work/manifest.json');
        [told.server ? 'yes' : 'no', told.build, (told.server ?? told).build, told.database].join(' ')")
    (( build >= before && server_build >= server_before && (build > before || server_build > server_before) )) ||
        stop "Neither side is newer than $latest."
    (( build > before )) || raises_client=
    (( server_build > server_before )) || raises_server=
    # Programs until 0.00.14 know one number for both.
    [[ $apart == yes || ( $server_version == "$version" && $server_build == "$build" ) ]] ||
        stop 'The first release after 0.00.14 needs one version and one build for both: scripts/release.mjs --build both.'
    [[ -n $raises_server ]] || return 0
    to=$(cat "$database")
    [[ $from != "$to" ]] || return 0
    # The published one can be several databases behind.
    changes=$repo/server/operations/sql/changes
    database_way "$changes" "$from" "$to" >/dev/null && database_way "$changes" "$to" "$from" >/dev/null ||
        stop "The database changes, but there is no way there and back between ${from:0:16} and ${to:0:16}."
}
from_main() {
    [[ ${GITHUB_REPOSITORY:-$home} == "$home" ]] || stop "Installed programs look for releases in $home."
    [[ -z $(git -C "$repo" status --porcelain) ]] || stop 'This checkout has changes.'
    if [[ -n ${GITHUB_ACTIONS:-} ]]; then [[ $GITHUB_REF == refs/heads/main ]]
    else [[ $(gh api "repos/$home/commits/main" --jq .sha) == "$(git -C "$repo" rev-parse HEAD)" ]]; fi ||
        stop 'A release is made from main.'
    ! is_published || stop "$tag is published already. Raise it with scripts/release.mjs --next."
}
is_published() { gh api "repos/$home/git/ref/tags/$tag" >/dev/null 2>&1; }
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
    built) from_main; check; built; exit ;;
    publish)
        [[ ${GITHUB_ACTIONS:-} == true ]] || stop 'Only the workflow "Publish a release" publishes.'
        from_main; check ;;
    rehearse) check ;;
    *) sed -n '2,/^set /{/^set /!p;}' "$0"; exit 2 ;;
esac
folder=$(cd "${2:?The folder with the files}" && pwd -P)
release=$work/release; mkdir "$release"
files=() packages=()
if [[ -n $raises_client ]]; then
    images=("$folder"/MuseLens-mac-arm64/*.dmg)
    (( ${#images[@]} == 1 )) && [[ ${images[0]} == */"$name-$version"-mac-arm64.dmg ]] ||
        stop "The folder needs the one disk image of $version."
    image=$(basename "${images[0]}")
    from=("${images[0]}" "$folder"/Windows-Setup-*/"$setup") files+=("$image" "$setup")
    packages+=(--package "mac-arm64=$image" --package "windows-x64=$setup")
fi
if [[ -n $raises_server ]]; then
    from+=("$folder/server/server.tar") files+=(server.tar) packages+=(--package server-linux-x64=server.tar)
fi
for file in "${from[@]}"; do [[ -f $file ]] || stop "Missing: $file"; done
mv -- "${from[@]}" "$release"
# A side that is not raised is the very one that is out, and not what was built again from this commit.
previous=()
if [[ -f $work/manifest.json ]]; then
    previous=(--previous "$work/manifest.json")
    while read -r target file; do
        if [[ $target == server-* ]]; then [[ -z $raises_server ]] || continue; else [[ -z $raises_client ]] || continue; fi
        gh release download "$latest" --repo "$home" --pattern "$file" --dir "$release"
        files+=("$file") packages+=(--package "$target=$file")
    done < <(node -p "require('$work/manifest.json').packages.map(({target, file}) => target + ' ' + file).join('\n')")
fi
# The programs themselves tell from which commit they are.
commit=$(git -C "$repo" rev-parse HEAD)
if [[ -n $raises_server ]]; then
    tar -xOf "$release/server.tar" ./bin/muselens-ops >"$work/muselens-ops"
    chmod 700 "$work/muselens-ops"
    [[ $("$work/muselens-ops" --version) == *"$server_version (build $server_build, ${commit:0:12})" ]] ||
        stop 'The server was made from something else than this commit.'
fi

# The one command of the guide. It is the one of the server that goes out, so it knows its commands.
# The servers until 0.00.70 have none.
if tar -xOf "$release/server.tar" ./install-server.sh >"$work/install-server.sh" 2>/dev/null; then
    mv "$work/install-server.sh" "$release"
    files+=(install-server.sh)
fi

(cd "$repo/server" && cargo build --locked --release -p muselens-release)
tool=${CARGO_TARGET_DIR:-$repo/server/target}/release/muselens-release
trusted=()
if [[ $mode == rehearse ]]; then
    trusted=(--key "$("$tool" new-key "$work/throwaway.key")")
    key=$(cat "$work/throwaway.key")
elif [[ -z $key ]]; then
    stop 'Missing: MUSELENS_UPDATE_KEY. See scripts/update-key.sh.'
fi
# What is new is told by `notes` (Korean) and `notes_en` (English) of each side in release.json.
for side in client server; do
    raised=raises_$side
    value "$side.notes.join('\n')" >"$work/$side-notes.txt"
    value "$side.notes_en.join('\n')" >"$work/$side-notes-en.txt"
    [[ -z ${!raised} ]] || grep -q . "$work/$side-notes.txt" ||
        stop "Say what is new: $side.notes and $side.notes_en in release.json, then scripts/release.mjs --sync."
done
# `"asks_below": 164` in release.json: apps before that build wait for the owner's click.
asks_below=$(value 'client.asks_below ?? 0')
cd "$release"
MUSELENS_UPDATE_KEY=$key "$tool" sign . --asks-below "$asks_below" --commit "$commit" --database "$database" \
    --notes "$work/client-notes.txt" --notes-en "$work/client-notes-en.txt" \
    --server-notes "$work/server-notes.txt" --server-notes-en "$work/server-notes-en.txt" \
    ${previous[@]+"${previous[@]}"} "${packages[@]}"
key=
# As every installed program will. It also proves that they know this key.
"$tool" check . ${trusted[@]+"${trusted[@]}"} | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
[[ $mode == publish ]] || exit 0

for side in client server; do
    raised=raises_$side
    [[ -n ${!raised} ]] || continue
    echo "**$side $(value "$side.version")**"
    for notes in notes-en notes; do
        sed -n 's/^ *\([^ ].*\)/- \1/p' "$work/$side-$notes.txt"
        echo
    done
done >"$work/body.md"
bash "$repo/scripts/put-out.sh" "$home" "$tag" "$commit" "$name $tag" "$work/body.md" "${files[@]}" manifest.json manifest.sig
echo "Published $tag. The server looks every three minutes." | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
