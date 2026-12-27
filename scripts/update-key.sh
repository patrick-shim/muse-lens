#!/bin/bash
# The key that signs releases, on the owner's Mac. The private half is never shown, never an
# argument of a program and never in the history of the shell.
#   bash scripts/update-key.sh new        make it, keep it in the keychain, print the public half
#   bash scripts/update-key.sh public     print the public half again
#   bash scripts/update-key.sh to-github  store it for release.yml, in the environment `release`
# The public half belongs in TRUSTED_KEYS of server/crates/release/src/signature.rs.
# GitHub never gives a secret back, so the keychain holds the only copy that can be read. How to
# go on without it: server/operations/README.md, "The publishing key".
set -euo pipefail
set +x
umask 077
service=muselens-update-key
# The name of the same key from before MuseLens. Before 0.00.16 the key has to be moved.
former=scrapper-update-key
repo=$(cd "$(dirname "$0")/.." && pwd -P)
stop() { echo "$1" >&2; exit 1; }
held() { security find-generic-password -s "$1" >/dev/null 2>&1; }
read_key() { security find-generic-password -s "$1" -w 2>/dev/null; }
stored() {
    held "$service" || held "$former" || stop 'The keychain holds no key.'
    local key='' other=''
    if held "$service"; then key=$(read_key "$service") || stop "The keychain does not give $service. Is it locked?"; fi
    if held "$former"; then other=$(read_key "$former") || stop "The keychain does not give $former. Is it locked?"; fi
    [[ -z $key || -z $other || $key == "$other" ]] || stop "$service and $former hold different keys. Find out which one the programs know."
    printf %s "${key:-$other}"
}
tool() {
    (cd "$repo/server" && cargo build --quiet --locked --release -p muselens-release)
    echo "${CARGO_TARGET_DIR:-$repo/server/target}/release/muselens-release"
}
[[ $(uname) == Darwin ]] || stop 'The key lives in the keychain of a Mac.'
case ${1:-} in
    new)
        ! held "$service" && ! held "$former" || stop 'The keychain already holds a key. Programs that are installed know that one.'
        program=$(tool)
        work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
        public=$("$program" new-key "$work/key")
        key=$(cat "$work/key"); rm -f "$work/key"
        # Through the input: an argument would be visible among the running programs.
        printf 'add-generic-password -a "%s" -s %s -l "MuseLens update key" -w %s\n' "$USER" "$service" "$key" | security -i >/dev/null 2>&1 || true
        [[ $(read_key "$service") == "$key" ]] || stop 'The keychain did not keep the key. Is it locked? Nothing was made.'
        echo "$public" ;;
    public)
        key=$(stored)
        program=$(tool)
        MUSELENS_UPDATE_KEY=$key "$program" public-key ;;
    to-github)
        home=$(node -p "require('$repo/release.json').repository")
        key=$(stored)
        rule=$(gh api "repos/$home/environments/release" --jq '.deployment_branch_policy != null') || stop "$home has no environment named release."
        [[ $rule == true ]] || stop 'The environment release is open to every branch. Limit it to main first.'
        # This replaces a key that nobody can read again. Installed programs have to know the new one.
        program=$(tool)
        public=$(MUSELENS_UPDATE_KEY=$key "$program" public-key)
        known=server/crates/release/src/signature.rs
        latest=$(gh api "repos/$home/releases?per_page=100" --jq 'map(select((.draft or .prerelease) | not))[0].tag_name // ""')
        if [[ -n $latest ]]; then source=$(gh api -H 'Accept: application/vnd.github.raw+json' "repos/$home/contents/$known?ref=$latest")
        else source=$(cat "$repo/$known"); fi
        [[ $source == *"\"$public\""* ]] || stop "${latest:-This checkout} does not know this key. See operations/README.md, The publishing key."
        printf %s "$key" | gh secret set MUSELENS_UPDATE_KEY --env release --repo "$home" ;;
    *) sed -n '2,9p' "$0"; exit 2 ;;
esac
