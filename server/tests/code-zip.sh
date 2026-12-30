#!/usr/bin/env bash
# The zips that scripts/keep-code.sh puts on the NAS: whole or not at all, later when the NAS is
# away, with the secrets only in their own one, and the code in them builds without git.
#   tests/code-zip.sh
# The server, its settings and the NAS are made up. The "Mac" is this computer under another name.
set -Eeuo pipefail
trap 'echo "FAILED in line $LINENO" >&2' ERR
root=$(cd "$(dirname "$0")/../.." && pwd -P)
work=$(mktemp -d "${TMPDIR:-/tmp}/code-zip.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
fail() { echo "FAILED: $*" >&2; exit 1; }
export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
server=$work/server nas=$work/nas/code mac=$work/mac tools=$work/tools settings=$work/server/unified/settings
mkdir -p "$server" "$nas" "$mac/muselens-try" "$tools" "$settings/database-settings" "$work/elsewhere"

# ---- A server ----
echo 'password=hunter2-dsn' > "$work/elsewhere/schema dsn"
echo 'hunter2-admin' > "$settings/admin_password"
echo 'chosen' > "$settings/database-settings/chosen"
for one in recovery-keys.json .recovery-keys.x1Y2z3 recovery-keys.json.broken; do echo 'hunter2-recovery' > "$settings/$one"; done
echo 'hunter2-chosen' > "$settings/.pending-x1Y2z3.tmp"
echo 'hunter2-chosen' > "$settings/database-settings/admin_password"
printf 'MUSELENS_CODE_BACKUP_DIR=%s\nMUSELENS_ADMIN_PASSWORD_FILE=%s\n' "$nas" "$settings/admin_password" > "$settings/server.env"
printf '# x\nMUSELENS_POSTGRES_SCHEMA_DSN_FILE=%s\nMUSELENS_POSTGRES_CA_FILE=%s\nMUSELENS_BACKUP_DIR=%s\n' \
    "$work/elsewhere/schema dsn" "$work/gone.crt" "$work/elsewhere" > "$settings/operator.env"
echo 'a backup' > "$work/elsewhere/x.sql"
chmod 600 "$settings"/*.env "$settings/admin_password" "$work/elsewhere/schema dsn"
printf '#!/bin/sh\necho "{ path=x ; argv[]=muselens-ops update --home %s/unified --token-file none ; }"\n' "$server" > "$tools/systemctl"
# ---- A Mac ----
printf '#!/bin/sh\n[ -z "$PRETEND_MAC" ] && exec /bin/uname "$@"\necho Darwin\n' > "$tools/uname"
# In place of the network: the command runs in the home folder of the server.
cat > "$tools/ssh" <<EOF
#!/bin/bash
while [[ \$1 == -* ]]; do case \$1 in -o|-l) shift 2;; *) shift;; esac; done
shift
cd "$server" && PRETEND_MAC='' HOME="$server" exec bash -c "\$*"
EOF
chmod 755 "$tools"/*
echo owner@server > "$mac/muselens-try/server"

# ---- A checkout: this one as it is, committed in a clone ----
checkout=$work/checkout
git clone -q --shared "$root" "$checkout"
(cd "$root" && git ls-files -z --cached --others --exclude-standard | tar --null --ignore-failed-read -cf - -T - 2>/dev/null) | tar -xf - -C "$checkout"
git -C "$checkout" add -A
git -C "$checkout" commit -q --allow-empty -m 'as it is'
commit=$(git -C "$checkout" rev-parse HEAD)
echo 'PASSWORD=hunter2-env' > "$checkout/.env"
echo 'hunter2-changed' >> "$checkout/README.md"
keep() { env HOME="$mac" PRETEND_MAC=1 PATH="$tools:$PATH" bash "$checkout/scripts/keep-code.sh" "$@"; }
there() { find "$nas" -name "$1" -type f | wc -l; }

on_server() { env HOME="$server" PATH="$tools:$PATH" bash "$checkout/scripts/keep-code.sh" "$@"; }

echo '== without the NAS nothing is lost, and nothing private lies about'
mv "$nas" "$nas.away"
: > "$work/said"
if keep server > "$work/said" 2>&1; then fail 'it says that it is kept'; fi
grep -q 'NOT KEPT ON THE NAS YET' "$work/said" && grep -q 'The NAS does not answer' "$work/said" || fail 'nobody is told'
[[ ! -e $nas ]] || fail 'a folder in place of the NAS'
[[ $(find "$mac" -name '*.zip' | wc -l) == 1 && -z $(find "$server/muselens-try" -name '*_secrets*') ]] || fail 'what waits'
mkdir "$nas"
if keep waiting > "$work/said" 2>&1; then fail 'the empty folder of a share that is away'; fi
grep -q 'has no mark' "$work/said" && [[ -z $(ls -A "$nas") ]] || fail 'something is in it'
rmdir "$nas"
mv "$nas.away" "$nas"
on_server mark

echo '== later it gets there, whole, with the secrets beside it'
keep waiting | tee -a "$work/said"
[[ $(there 'muselens-server_*.zip') == 2 && $(there '*_secrets.zip') == 1 && $(there '.*.try') == 0 ]] || fail 'what is on the NAS'
[[ -z $(find "$mac" "$server/muselens-try" -name '*.zip') ]] || fail 'it still waits'
secret=$(find "$nas" -name '*_secrets.zip')
code=${secret%_secrets.zip}.zip
[[ $(stat -c %a "$secret" "$code" | sort -u) == 600 && ${code##*/} == *"_${commit:0:8}.zip" ]] || fail 'its name or who may read it'
mkdir "$work/back"
unzip -q "$secret" -d "$work/back"
for file in "$settings"/{server.env,operator.env,admin_password,database-settings/chosen} "$work/elsewhere/schema dsn"; do
    cmp "$file" "$work/back$file"
    [[ $(stat -c %a "$file") == $(stat -c %a "$work/back$file") ]] || fail "who may read $file"
done
[[ $(find "$work/back" -type f | wc -l) == 5 ]] || fail 'more than settings and secrets'
unzip -z "$secret" | grep -q "^600 $(id -u):$(id -g) $settings/admin_password\$" || fail 'the owners'
grep -q 'not there: MUSELENS_POSTGRES_CA_FILE' "$work/said" || fail 'a missing file is not told'
if grep -q hunter2 "$work/said"; then fail 'a secret is told'; fi

echo '== the app too, and the same once more changes nothing'
keep client > /dev/null
app=$(find "$nas/client" -name 'muselens-client_*.zip')
before=$(find "$nas" -type f -exec sha256sum {} + | sort)
keep client > /dev/null
keep server > /dev/null
[[ $(find "$nas" -type f -exec sha256sum {} + | sort) == "$before" ]] || fail 'something changed'
if [[ -n $(find "$nas" -name '*client*secrets*') ]]; then fail 'secrets of an app'; fi

echo '== nothing gets into a checkout of git'
git init -q "$work/nas"
echo later >> "$checkout/later" && git -C "$checkout" add later && git -C "$checkout" commit -qm later
if keep server > "$work/said" 2>&1; then fail 'secrets in a checkout'; fi
grep -q 'in a checkout of git' "$work/said" || fail 'the reason'
[[ $(there '*_secrets.zip') == 1 ]] || fail 'secrets in a checkout'

echo '== the code in them is the commit and builds without git'
mkdir "$work/unpacked"
unzip -q "$code" -d "$work/unpacked"
unzip -q "$app" -d "$work/unpacked"
if grep -rqs hunter2 "$work/unpacked" --include=README.md --include=.env; then fail 'what is not committed is in the zip'; fi
for zip in "$code" "$app"; do
    here="$work/unpacked/$(basename "$zip" .zip)"
    [[ $(bash "$here/scripts/commit.sh") == "$commit" ]] || fail 'which commit it is'
done
here="$work/unpacked/$(basename "$code" .zip)"
[[ -f $here/server/compose.unified.yaml && -f $here/server/env.example && -d $here/server/operations/sql/changes && ! -e $here/clients ]] || fail 'what the server needs'
cargo build --locked --manifest-path "$here/server/Cargo.toml" --bins
if [[ -d $root/server/web/node_modules ]]; then
    cp -r "$here/server/web/dist" "$work/dist"
    # Not a link: the names in the result follow it.
    cp -r "$root/server/web/node_modules" "$here/server/web/"
    (cd "$here/server/web" && npm run --silent build)
    diff -r "$work/dist" "$here/server/web/dist" || fail 'other screens'
fi
here="$work/unpacked/$(basename "$app" .zip)"
node "$here/scripts/release.mjs" > /dev/null
cargo metadata --locked --offline --format-version 1 --manifest-path "$here/clients/engine/Cargo.toml" > /dev/null || cargo metadata --locked --format-version 1 --manifest-path "$here/clients/engine/Cargo.toml" > /dev/null
if [[ -d $root/clients/desktop/node_modules ]]; then
    ln -s "$root/clients/desktop/node_modules" "$here/clients/desktop/node_modules"
    (cd "$here/clients/desktop" && npm run --silent check && node scripts/build.mjs --platform mac)
    [[ -s $here/clients/desktop/out/main.js ]] || fail 'the app'
fi
echo 'ALL OK'
