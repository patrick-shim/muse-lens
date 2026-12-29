# The scripts that lead from one database to another, for `source`. The rule is that of the updater
# (`changes_between` in crates/ops/src/update/folders.rs): the shortest way, over several versions if
# there is no direct script.
database_way() { # folder of the scripts, identity before, identity after: the names, one a line
    local waiting="${2:0:16}"$'\n' seen=" ${2:0:16} " way file after
    while [[ -n $waiting ]]; do
        way=${waiting%%$'\n'*} waiting=${waiting#*$'\n'}
        if [[ ${way##* } == "${3:0:16}" ]]; then
            while [[ $way == *' '* ]]; do
                after=${way#* }
                echo "${way%% *}-${after%% *}.sql"
                way=$after
            done
            return
        fi
        for file in "$1/${way##* }"-*.sql; do
            after=${file##*-} after=${after%.sql}
            [[ -f $file && $seen != *" $after "* ]] || continue
            seen+="$after "
            waiting+="$way $after"$'\n'
        done
    done
    return 1
}
