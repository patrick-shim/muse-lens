#!/bin/bash
# Keep the code of a server or an app that was put into use, as a zip on the NAS.
#   bash scripts/keep-code.sh server            the commit of this checkout, as the server
#   bash scripts/keep-code.sh client            the same as the app
#   bash scripts/keep-code.sh waiting           only what could not be brought there before
#   bash scripts/keep-code.sh mark              once on the server: this folder is the right one
#   bash scripts/keep-code.sh make server       only make it, and say where it is
#   bash scripts/keep-code.sh bring server ZIP  bring that one there, and all that wait
# try-server.sh and try-mac.sh do it by themselves. Only what is committed gets into a zip, so
# no password can. unzip gives a folder that builds without git; its commit is in COMMIT.
# Beside each server lies a second zip, _secrets: the settings of the server and every file that
# they name, with their whole paths. `unzip -d /` puts them back. Its comment (unzip -z) tells who
# owned each file. It is made on the server, straight into the NAS, and never lies elsewhere.
# The place is MUSELENS_CODE_BACKUP_DIR in settings/server.env of the server, a folder of a share.
# Its mark tells a share that is away from the empty folder that then lies in its place.
# Only the server reaches it, so a Mac sends there: ~/muselens-try/server of try-server.sh names it.
# Nothing is ever deleted there. What could not be brought waits in ~/muselens-try/code.
set -euo pipefail
umask 077
stop() { echo "$*" >&2; exit 1; }
usage() { sed -n '2,/^set /{/^set /!p;}' "$0"; exit 2; }
repo=$(cd "$(dirname "$0")/.." && pwd -P)
self="$repo/scripts/keep-code.sh"
work="$HOME/muselens-try"
waiting="$work/code"
sum() { if command -v sha256sum >/dev/null; then sha256sum < "$1"; else shasum -a 256 < "$1"; fi | cut -d' ' -f1; }
part() { [[ $1 == server || $1 == client ]] || usage; }

make() { # server or client
    local commit version name product folder
    set -e # A shell in $() forgets it.
    [[ -e $repo/.git ]] && command -v git >/dev/null || stop 'Needs the checkout with git.'
    commit=$(git -C "$repo" rev-parse HEAD)
    version=$(git -C "$repo" show HEAD:release.json | sed -n "/^  \"$1\": {/,/^  }/s/^    \"version\": \"\(.*\)\",\$/\1/p")
    product=$(git -C "$repo" show HEAD:release.json | sed -n 's/^  "name": "\(.*\)",$/\1/p' | tr '[:upper:]' '[:lower:]')
    [[ -n $version && -n $product ]] || stop 'The version could not be read.'
    [[ -z $(git -C "$repo" status --porcelain --untracked-files=no) ]] ||
        echo "This checkout has changes that are not committed. They are not in the zip." >&2
    name="$product-$1_${version}_$(date +%Y-%m-%d)_${commit:0:8}"
    folder="$waiting/made-$1"
    rm -rf "$folder"; mkdir -p "$folder"
    # The app is built with crates of the server and with ui, so its zip has everything.
    if [[ $1 == server ]]; then set -- . ':(exclude)clients'; else set -- .; fi
    git -C "$repo" archive --format=zip --prefix="$name/" --output "$folder/$name.zip" HEAD -- "$@"
    echo "$folder/$name.zip"
}

# ---- On the server ----
# Into the NAS whole or not at all.
put() { # file, folder
    local try="$2/.${1##*/}.try"
    [[ ! -e $2/${1##*/} ]] || return 0 # The name tells the commit, so it is the same code.
    cp "$1" "$try"
    sync "$try"
    # Read back what the NAS has, not what this computer remembers.
    dd of="$try" oflag=nocache conv=notrunc,fdatasync count=0 status=none
    [[ $(sum "$try") == $(sum "$1") ]] || { rm -f "$try"; stop "The NAS did not keep ${1##*/} as it is."; }
    mv -n "$try" "$2/${1##*/}"
}
secrets() { # settings, zip
    python3 -I - "$1" "$2" <<'PYTHON'
import os, stat, sys, zipfile
settings, target = sys.argv[1:]
files, missing = {}, []
values = []
for name in ('server.env', 'operator.env'):
    for line in open(os.path.join(settings, name), encoding='utf-8'):
        key, _, value = line.strip().partition('=')
        if not key.startswith('#'):
            values.append((key, value.strip('\'"')))
# A password that the owner chose on the screen is theirs alone. The one of the installation is enough.
chosen = {os.path.realpath(os.path.join(folder, 'admin_password')) for folder in
          [os.path.join(settings, 'database-settings')] + [value for key, value in values if key == 'MUSELENS_DATABASE_SETTINGS_DIR' and value.startswith('/')]}
# The keys that open the backups must not lie on the disk where the copies of the backups are.
# Also a part of them that an interrupted change left, and an older file that was moved away. What
# an interrupted change of any secret left may hold the password that was chosen.
keys = ('recovery-keys', '.recovery-keys', '.pending-')
def take(path, why):
    if os.path.realpath(path) in chosen or os.path.basename(path).startswith(keys) or os.path.basename(os.path.realpath(path)).startswith(keys):
        return
    if os.path.isdir(path):
        for folder, _, names in os.walk(path):
            for name in names:
                take(os.path.join(folder, name), why)
    elif os.path.isfile(path):
        if os.path.getsize(path) > 16 << 20:
            sys.exit(f'{why} names a file too large for a setting.')
        files[os.path.abspath(path)] = open(path, 'rb').read()
    else:
        missing.append(why)
take(settings, 'The settings')
for key, value in values:
    if value.startswith('/') and (key.endswith('_FILE') or key == 'MUSELENS_DATABASE_SETTINGS_DIR'):
        take(value, key)
about = {path: os.stat(path) for path in files}
owners = '\n'.join(f'{oct(stat.S_IMODE(at.st_mode))[2:]} {at.st_uid}:{at.st_gid} {path}' for path, at in sorted(about.items()))
try:
    with open(target, 'xb') as out:
        with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED) as made:
            made.comment = owners.encode()
            for path, content in sorted(files.items()):
                entry = zipfile.ZipInfo(path.lstrip('/'))
                entry.create_system = 3
                entry.external_attr = (stat.S_IFREG | stat.S_IMODE(about[path].st_mode)) << 16
                entry.compress_type = zipfile.ZIP_DEFLATED
                made.writestr(entry, content)
        out.flush()
        os.fsync(out.fileno())
    with zipfile.ZipFile(target) as kept:
        if any(kept.read(path.lstrip('/')) != content for path, content in files.items()):
            sys.exit('The NAS did not keep the secrets as they are.')
except BaseException:
    if os.path.exists(target):
        os.remove(target)
    raise
print(f'{len(files)} files of settings and secrets')
if missing:
    print('Named in the settings, but not there: ' + ', '.join(sorted(set(missing))))
PYTHON
}
store() { # settings, folder on the NAS
    local folder zip beside
    folder=$2
    while [[ $folder == /* && $folder != / ]]; do
        [[ ! -e $folder/.git ]] || stop "$2 is in a checkout of git. Secrets must not get there."
        folder=$(dirname "$folder")
    done
    for folder in server client; do
        for zip in "$waiting/$folder"/*.zip; do
            [[ -f $zip ]] || continue
            [[ $(sum "$zip") == "$(cat "$zip.sha256")" ]] || stop "${zip##*/} did not arrive whole. Bring it again."
            mkdir -p "$2/$folder"
            if [[ $folder == server ]]; then
                beside="${zip##*/}"; beside="${beside%.zip}_secrets.zip"
                if [[ ! -e $2/server/$beside ]]; then
                    rm -f "$2/server/.$beside.try"
                    secrets "$1" "$2/server/.$beside.try"
                    mv -n "$2/server/.$beside.try" "$2/server/$beside"
                    echo "Kept: server/$beside"
                fi
            fi
            put "$zip" "$2/$folder"
            rm -f "$zip" "$zip.sha256"
            echo "Kept: $folder/${zip##*/}"
        done
    done
}
mark=.muselens-code-backup
find_place() { # sets home and place
    home=$(systemctl show --property ExecStart --value muselens-update.service | sed -n 's/.* --home \([^ ]*\).*/\1/p')
    [[ -n $home && -f $home/settings/server.env ]] || stop 'The settings of the server were not found.'
    place=$(sed -n 's/^MUSELENS_CODE_BACKUP_DIR=//p' "$home/settings/server.env" | tail -1)
    [[ $place == /* ]] || stop "MUSELENS_CODE_BACKUP_DIR is not set in $home/settings/server.env."
    # A share that hangs must not hold anything up.
    timeout -s KILL 20 test -d "$place" || stop "The NAS does not answer, or $place is not there."
}
mark() {
    [[ $(uname -s) == Linux ]] || stop 'Mark it on the server.'
    find_place
    timeout -s KILL 20 touch "$place/$mark"
    echo "Marked: $place"
}
place() {
    find_place
    timeout -s KILL 20 test -f "$place/$mark" ||
        stop "$place has no mark. Either the NAS is away, or it is new. If it is there and the right one, once on the server: bash $self mark"
    timeout -s KILL 900 bash "$self" store "$home/settings" "$place"
}

# ---- From here ----
bring() {
    local server
    if [[ $(uname -s) == Linux ]]; then place; return; fi
    [[ -s $work/server ]] || stop "No server is named yet: bash scripts/try-server.sh ACCOUNT@SERVER"
    server=$(<"$work/server")
    mkdir -p "$waiting"/{server,client}
    cp "$self" "$waiting/keep-code.sh"
    # Without the notes that macOS makes about files.
    COPYFILE_DISABLE=1 tar -C "$waiting" -cf - keep-code.sh server client | ssh -o ConnectTimeout=15 "$server" '
        umask 077 && mkdir -p muselens-try/source/scripts muselens-try/code && tar -xf - -C muselens-try/code &&
        mv muselens-try/code/keep-code.sh muselens-try/source/scripts/ && bash muselens-try/source/scripts/keep-code.sh waiting'
    rm -rf "$waiting/server" "$waiting/client"
}
all() {
    # A shell of its own, because `set -e` does not hold inside a condition.
    if bash "$self" carry; then return; fi
    echo "NOT KEPT ON THE NAS YET. It waits in $waiting. Once the NAS answers: bash scripts/keep-code.sh waiting" >&2
    return 1
}
wait_with() { # server or client, zip
    mkdir -p "$waiting/$1"
    sum "$2" > "$waiting/$1/${2##*/}.sha256"
    mv "$2" "$waiting/$1/"
}

case ${1:-} in
    server|client) [[ $# == 1 ]] || usage; made=$(make "$1"); wait_with "$1" "$made"; all;;
    make) [[ $# == 2 ]] || usage; part "$2"; make "$2";;
    bring) [[ $# == 3 && -f $3 ]] || usage; part "$2"; wait_with "$2" "$3"; all;;
    waiting) [[ $# == 1 ]] || usage; mkdir -p "$waiting"; all;;
    carry) bring;;
    mark) [[ $# == 1 ]] || usage; mark;;
    store) [[ $# == 3 ]] || usage; store "$2" "$3";;
    *) usage;;
esac
