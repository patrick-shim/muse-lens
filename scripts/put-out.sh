#!/bin/bash
# The very last step of publish.sh: everything goes into a draft that only the owner can see, is
# looked at once more, and then comes out in one step. Cut off at any moment, nobody has a part of
# a release, and running it again begins anew.
#   bash scripts/put-out.sh <repository> <tag> <commit> <title> <notes file> <file>...
set -euo pipefail
stop() { echo "${GITHUB_ACTIONS:+::error::}$1" >&2; exit 1; }
home=$1 tag=$2 commit=$3 title=$4 notes=$5; shift 5
(( $# )) || stop 'There is nothing to put out.'
is_out() { gh api "repos/$home/releases/tags/$tag" >/dev/null 2>&1; }
drafts() { gh api "repos/$home/releases?per_page=100" --jq ".[] | select(.draft and .tag_name == \"$tag\") | .id"; }

! is_out || stop "$tag is out already. What is out never changes."
# What an attempt that was cut off left behind. Nobody ever had it.
for left in $(drafts); do gh api -X DELETE "repos/$home/releases/$left" >/dev/null; done
gh release create "$tag" --repo "$home" --target "$commit" --title "$title" --notes-file "$notes" --draft "$@" >/dev/null
draft=$(drafts)
[[ $draft =~ ^[0-9]+$ ]] || stop "The draft of $tag was not found."
sizes() { for file in "$@"; do echo "$(basename "$file") $(wc -c <"$file" | tr -d ' ') uploaded"; done; }
there=$(gh api "repos/$home/releases/$draft" --jq '.assets[] | "\(.name) \(.size) \(.state)"')
[[ $(sort <<<"$there") == "$(sizes "$@" | sort)" ]] || stop "Not every file of $tag arrived whole. Nothing is published."
# Its answer can get lost although it was done.
gh api -X PATCH "repos/$home/releases/$draft" -F draft=false -f make_latest=true >/dev/null || is_out ||
    stop "$tag is still a draft. Nothing is published."
