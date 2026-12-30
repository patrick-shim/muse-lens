# Two versions side by side for mixed.sh and long.sh, which read this file. Each version is built once
# and kept in MUSELENS_MIXED (~/.cache/muselens-mixed). They stand at the top of the checkout and have `stop`.
export CARGO_INCREMENTAL=0
kept=${MUSELENS_MIXED:-$HOME/.cache/muselens-mixed}
mkdir -p "$kept"

# A number belongs to the commit that raised it. The two sides share one line of numbers.
commit() { # number or commit
    local found=$1 each
    if [[ $1 =~ ^[0-9]{1,5}$ ]]; then
        found=()
        for each in $(git log --full-history --format=%h -S "\"build\": $1," -- release.json); do
            # The other one is the commit that took the number away.
            ! git show "$each:release.json" | grep -q "\"build\": $1," || found+=("$each")
        done
        ((${#found[@]} == 1)) || stop "The build $1 belongs to ${#found[@]} commits, so say which one: ${found[*]:-none is known here}"
    fi
    git rev-parse --verify --quiet --short=12 "${found[0]}^{commit}" || stop "No such commit: $1"
}
tree() { # commit: its files, without a place in git
    [[ -d $kept/$1 ]] || {
        rm -rf "$kept/$1.part" && mkdir "$kept/$1.part"
        git archive "$1" | tar x -C "$kept/$1.part"
        mv "$kept/$1.part" "$kept/$1"
    }
}
image() { # commit
    tree "$1"
    docker image inspect "muselens-soak-mixed:$1" >/dev/null 2>&1 && return
    echo "The server of $1 is built."
    if [[ -f /root/.ccr/ca-bundle.crt ]]; then
        MUSELENS_SOAK_IMAGE=muselens-soak-mixed:$1 bash "$kept/$1/tests/soak/cloud/server-image.sh"
    else
        docker build -q --target unified -t "muselens-soak-mixed:$1" "$kept/$1/server"
    fi >"$kept/$1.log" 2>&1 || { tail -30 "$kept/$1.log"; stop 'The server cannot be built.'; }
}
suite() { # commit: its app, engine and commands
    [[ ! -f $kept/$1/built/ready ]] || return 0
    echo "The app of $1 is built."
    tree "$1"
    (
        cd "$kept/$1"
        platform=mac
        [[ $(uname -s) != MINGW* ]] || platform=windows
        # Both versions share what they have in common.
        (cd clients/engine && CARGO_TARGET_DIR=$kept/target-engine cargo +1.90.0 build --features soak)
        (cd server && CARGO_TARGET_DIR=$kept/target-server cargo +1.90.0 build -p muselens-cli)
        (cd clients/desktop && npm ci --no-audit --no-fund && node scripts/build.mjs --platform "$platform")
        mkdir -p built
        for name in muselens-engine muselens-captions soak-processor; do cp "$kept"/target-engine/debug/$name* built/; done
        cp "$kept"/target-server/debug/muselens{,.exe} built/ 2>/dev/null || [[ -f built/muselens ]]
        rm -f built/*.d built/*.pdb
        touch built/ready
    ) >"$kept/$1.log" 2>&1 || { tail -30 "$kept/$1.log"; stop 'The app cannot be built.'; }
}
# What is no longer in use goes, so that this does not grow.
keep_only() { # commits
    local each tag
    for each in "$kept"/*/; do
        each=$(basename "$each")
        [[ $each == target-* || $each == long-* || " $* " == *" $each "* ]] || rm -rf "${kept:?}/$each" "$kept/$each.log"
    done
    docker images muselens-soak-mixed --format '{{.Tag}}' | while read -r tag; do
        [[ " $* " == *" $tag "* ]] || docker rmi "muselens-soak-mixed:$tag" >/dev/null
    done
}
