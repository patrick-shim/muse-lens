#!/usr/bin/env bash
# Everything that proves the server, on Linux with Docker and Node.js, in about 12 minutes:
# format, lints, tests, every check against a disposable database, the backup and the update.
#   scripts/check-server.sh                    # all of it, before a server goes home
#   scripts/check-server.sh typed plans        # only these, for example after they failed
#   scripts/check-server.sh typed:gallery tests:media  # one suite with a database, one crate
#   scripts/check-server.sh list               # their names
# `node scripts/check.mjs` chooses the ones that a change needs.
# The checks of the database are the ones that tests/compact-library.sh knows, so a new one
# cannot be forgotten here. All of them run, whatever fails; what they said stays in a folder.
# Each of them has containers of its own, so some run side by side: one less than there are
# processors, at most four, or MUSELENS_LANES.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root/server"
library=tests/compact-library.sh
mapfile -t database < <(grep -oE '== --[a-z]+' "$library" | cut -c6- | sort -u)
# A long one with a database for each part of it.
mapfile -t cuts < <(sed -n 's/^async fn \(of_[a-z_]*\)().*/cuts:\1/p' crates/http/tests/compact_media/cuts.rs)
((${#cuts[@]})) || { echo 'The tests in cuts.rs were not found.'; exit 2; }
all=(tidy format lint tests tables "${database[@]}" rules commands zips)
# These mount and change owners.
as_root=(backup update first)
[[ $(id -u) == 0 ]] && all+=("${as_root[@]}")
[[ ${1:-} != list ]] || { printf '%s\n' "${all[@]}"; exit 0; }
if (($#)); then chosen=("$@"); else chosen=("${all[@]}"); fi
said=$(mktemp -d "${TMPDIR:-/tmp}/check-server.XXXXXX")
target=${CARGO_TARGET_DIR:-$PWD/target}

# Some checks need a folder that refuses its owner, and root is refused nothing.
unprivileged() {
  if [[ $(id -u) == 0 ]]; then
    capsh --drop=cap_dac_override,cap_dac_read_search -- -c '"$@"' _ "$@"
  else
    "$@"
  fi
}
operator() { cargo build --locked -p muselens-ops --bin muselens-ops --example update-fixture; }
check() {
  case $1 in
    tidy) node "$root/scripts/tidy.mjs" ;;
    format) cargo fmt --all -- --check ;;
    # With it, the test that reads every line of the log in the sources of all crates.
    lint) cargo clippy --locked --workspace --all-targets --all-features -- -D warnings &&
      cargo test --locked -p muselens-logs --lib fields ;;
    tests) cargo test --locked --workspace --no-fail-fast --features muselens-media/decoders ;;
    # Those of one crate, with the same features.
    tests:media) cargo test --locked --no-fail-fast -p muselens-media --features decoders ;;
    tests:ops) cargo test --locked --no-fail-fast -p muselens-ops ;;
    tests:*) cargo test --locked --no-fail-fast -p "muselens-${1#*:}" ;;
    tables) bash "$library" ;;
    identity) [[ $(bash "$library" --identity) == "$(cat crates/postgres/sql/compact/identity.sha256)" ]] ;;
    before) unprivileged bash "$library" --before ;;
    rules) bash tests/compact-rules.sh ;;
    # The commands of the owner against the two services.
    commands) cargo build --locked -p muselens-http -p muselens-cli && bash tests/command-line.sh "$target/debug" ;;
    zips) bash tests/code-zip.sh ;;
    backup) operator && bash tests/compact-backup.sh "$target/debug/muselens-ops" ;;
    update) operator && bash tests/server-update.sh "$target/debug" ;;
    first) operator && bash tests/first-install.sh "$target/debug/muselens-ops" ;;
    *:*) bash "$library" "--${1%%:*}" "${1#*:}" ;;
    *) bash "$library" "--$1" ;;
  esac
}
failed=()
for name in "${chosen[@]}"; do
  [[ " ${all[*]} ${as_root[*]} ${cuts[*]} " == *" $name "* || $name == @(tests|typed):?* ]] || { echo "No such check: $name. There are: ${all[*]}"; exit 2; }
done
# These need every processor, or find in seconds what would fail all others. Then the longest
# ones begin first, so that none is left alone at the end.
alone=() beside=()
for name in tidy format lint tests; do [[ " ${chosen[*]} " != *" $name "* ]] || alone+=("$name"); done
for name in "${chosen[@]}"; do [[ $name != tests:* ]] || alone+=("$name"); done
for name in update "${cuts[@]}" typed arrivals before "${chosen[@]}"; do
  [[ $name != cuts && " ${alone[*]} ${beside[*]} " != *" $name "* ]] || continue
  [[ " ${chosen[*]} " == *" $name "* || ($name == cuts:* && " ${chosen[*]} " == *" cuts "*) ]] || continue
  beside+=("$name")
done
lanes=$(($(nproc) - 1))
((lanes < 4)) || lanes=4
lanes=${MUSELENS_LANES:-$lanes}
((lanes > 0)) || lanes=1

declare -A running=()
start() {
  local name=$1
  # A shell of its own, because `set -e` does not hold inside a condition.
  (
    began=$SECONDS answer=0
    set +e
    (set -e; check "$name") > "$said/$name.txt" 2>&1
    answer=$?
    if ((answer == 0)); then
      echo "ok      $name ($((SECONDS - began))s)"
    else
      echo "FAILED  $name ($((SECONDS - began))s): $said/$name.txt"
    fi
    exit "$answer"
  ) &
  running[$!]=$name
}
finish() {
  local ended='' answer=0
  wait -n -p ended "${!running[@]}" || answer=$?
  ((answer == 0)) || failed+=("${running[$ended]}")
  unset "running[$ended]"
}
for name in ${alone[@]+"${alone[@]}"}; do start "$name"; finish; done
for name in ${beside[@]+"${beside[@]}"}; do
  ((${#running[@]} < lanes)) || finish
  start "$name"
done
while ((${#running[@]})); do finish; done
[[ $(id -u) == 0 ]] || (($#)) || echo "Not run: ${as_root[*]}, which need root."
((${#failed[@]} == 0)) && { rm -rf -- "$said"; echo "ALL OK"; exit 0; }
echo "Again, only these: scripts/check-server.sh ${failed[*]}"
exit 1
