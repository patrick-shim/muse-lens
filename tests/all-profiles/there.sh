#!/bin/bash
# The part of run.sh on the server with Docker. It makes and removes only things named NAME.
# there.sh build NAME | restore NAME DUMP | up NAME SHARDS [ids] | wait NAME MINUTES | down NAME
set -euo pipefail
umask 077
X=$2 W=~/.cache/$2 PG=postgres:18.7-alpine
[[ $X == muselens-all-profiles* ]] || { echo 'Another name is refused.'; exit 2; }
shards() { for i in $(seq 0 9); do
    docker rm -fv $X-app-$i $X-server-$i $X-db-$i || true; docker volume rm $X-db-$i || true; docker network rm $X-$i || true; rm -rf "$W/s$i"
  done >/dev/null 2>&1; }
# Nothing is collected at night, so the servers stand where it is noon now.
zone=Etc/GMT$(printf %+d $((10#$(date -u +%H) - 12)))
case $1 in
build)
  (cd $W/app && rm -f .dockerignore && nice docker build -q -f $W/test/app.Dockerfile -t $X-app .)
  (cd $W/server && nice docker build -q --target unified --build-arg MUSELENS_VERSION=trial -t $X-server .);;
restore)
  docker image inspect $PG >/dev/null 2>&1 || docker pull -q $PG
  docker volume create $X-base >/dev/null
  docker run -d --pull never --name $X-base --network none --shm-size 2g -v $X-base:/var/lib/postgresql -e POSTGRES_HOST_AUTH_METHOD=trust $PG -c shared_buffers=1GB -c max_wal_size=8GB -c fsync=off >/dev/null
  for _ in $(seq 60); do docker exec $X-base pg_isready -h 127.0.0.1 -q && break; sleep 1; done
  sleep 2
  base() { docker exec -i $X-base "$@"; }
  base sh -c 'for r in muselens_backup muselens_migration muselens_runtime; do psql -XqU postgres -c "create role $r login"; done; createdb -U postgres muselens_db'
  base sh -c 'cat > /tmp/d' < "$3"
  [[ $(base sha256sum /tmp/d | cut -c1-64) == "$(cut -c1-64 "$3.sha256")" ]] || { echo 'The backup is not the one of its SHA-256.'; exit 1; }
  base pg_restore --exit-on-error -U postgres -d muselens_db -j 6 /tmp/d
  base rm /tmp/d
  mkdir -p $W/tls; cd $W/tls
  openssl req -x509 -nodes -newkey rsa:2048 -days 7 -subj /CN=test-ca -keyout ca.key -out ca.crt 2>/dev/null
  openssl req -nodes -newkey rsa:2048 -subj /CN=postgres -keyout server.key -out server.csr 2>/dev/null
  printf 'subjectAltName=%s\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n' "$(for i in $(seq 0 9); do printf 'IP:10.231.%s.10,' $i; done | sed 's/,$//')" > ext
  openssl x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial -days 6 -extfile ext -out server.crt 2>/dev/null
  openssl rand -hex 24 > super; openssl rand -hex 24 > role
  # A backup of one database does not have the rights on the database itself. Collecting is not held back by the hours that the owner chose.
  base psql -XqAtU postgres -d muselens_db -v ON_ERROR_STOP=1 <<SQL
alter role postgres password '$(cat super)'; alter role muselens_runtime password '$(cat role)'; alter role muselens_migration password '$(cat role)';
revoke create, temporary on database muselens_db from public;
grant connect on database muselens_db to muselens_runtime, muselens_backup;
grant connect, create on database muselens_db to muselens_migration;
update library.settings set document=jsonb_set(document,'{on}','false') where category='speed' and name='hours' and active;
vacuum analyze;
SQL
  base sh -c 'cd $PGDATA; umask 077; cat > server.crt' < server.crt
  base sh -c 'cd $PGDATA; umask 077; cat > server.key; chown postgres server.*; printf "local all all trust\nhostssl all all all scram-sha-256\n" > pg_hba.conf; printf "ssl=on\n" >> postgresql.conf' < server.key
  photos="storage_location_key=(select location_key from library.storage_roots where enabled and linux_root is not null)"
  base psql -XqAt -F '	' -U postgres -d muselens_db -c "select relative_path, observed_byte_size, observed_mtime_ns from library.photo_locations where state='retained' and $photos" > files.tsv
  base psql -XqAtU postgres -d muselens_db -c 'select archive_uuid from library.storage_roots where enabled and linux_root is not null' > archive
  docker stop -t 60 $X-base >/dev/null;;
up)
  N=$3 ONLY=${4:-} UUID=$(cat $W/tls/archive)
  shards; mkdir -p $W/out; rm -f $W/out/*; chmod 755 $W/test; chmod 644 $W/test/*
  one() {
    local i=$1 w=$W/s$1 net=10.231.$1
    mkdir -p $w/{private,trust,staging,updates/shared,updates/answers,database,archive/.instagram-tmp}
    chmod 755 $w/archive; cp $W/tls/super $w/private/super; cp $W/tls/ca.crt $w/trust/$net.10.crt; echo $UUID > $w/archive/.instagram-archive-id
    for s in admin session token; do openssl rand -hex 32 > $w/private/$s; done
    echo "host=$net.10 port=5432 dbname=muselens_db user=muselens_runtime password=$(cat $W/tls/role) sslmode=verify-full sslrootcert=/run/trust/$net.10.crt" > $w/private/runtime_dsn
    # Every photo that the database knows, with its size and time and no content.
    python3 -I - $w/archive $W/tls/files.tsv <<'PY'
import os,sys
root,listed=sys.argv[1:]; made=set(); os.umask(0o022)
for line in open(listed,encoding='utf-8',newline='\n'):
    path,size,mtime=line.rstrip('\n').split('\t')
    if path.startswith('/') or '..' in path.split('/'): continue
    full=os.path.join(root,path); folder=os.path.dirname(full)
    if folder not in made: os.makedirs(folder,exist_ok=True); made.add(folder)
    fd=os.open(full,os.O_CREAT|os.O_WRONLY|os.O_NOFOLLOW,0o644); os.ftruncate(fd,int(size)); os.close(fd)
    if mtime: os.utime(full,ns=(int(mtime),int(mtime)))
PY
    docker network create --internal -o com.docker.network.bridge.gateway_mode_ipv4=isolated --subnet $net.0/24 $X-$i >/dev/null
    docker volume create $X-db-$i >/dev/null
    docker run --rm --pull never --network none --user 0 --entrypoint cp -v $X-base:/a:ro -v $X-db-$i:/b $PG -a /a/. /b/
    docker run -d --pull never --name $X-db-$i --network $X-$i --ip $net.10 --cpus 3 --cpu-shares 128 --memory 6g --shm-size 1g -v $X-db-$i:/var/lib/postgresql $PG -c shared_buffers=1GB -c fsync=off >/dev/null
    for _ in $(seq 60); do docker exec $X-db-$i pg_isready -q && break; sleep 1; done
    docker run -d --pull never --name $X-server-$i --network $X-$i --ip $net.20 --cpus 3 --cpu-shares 128 --memory 4g --init --read-only --cap-drop ALL --security-opt no-new-privileges:true \
      --tmpfs /tmp:rw,noexec,nosuid,nodev,size=256m,mode=1777 -e MUSELENS_DATABASE_DSN_FILE=/run/secrets/runtime_dsn -e MUSELENS_POSTGRES_DATABASE=muselens_db \
      -e MUSELENS_POSTGRES_HOST=$net.10 -e MUSELENS_POSTGRES_PORT=5432 -e MUSELENS_POSTGRES_CA_FILE=/run/trust/$net.10.crt -e MUSELENS_ADMIN_USERNAME=soak \
      -e MUSELENS_ADMIN_PASSWORD_FILE=/run/secrets/admin -e MUSELENS_SESSION_SECRET_FILE=/run/secrets/session -e MUSELENS_TOKEN_DERIVATION_SECRET_FILE=/run/secrets/token \
      -e MUSELENS_STAGING_ROOT=/var/lib/muselens/staging -e MUSELENS_LOGS_DIR=/var/lib/muselens/staging/logs -e MUSELENS_UPDATES_DIR=/var/lib/muselens/updates \
      -e MUSELENS_ARCHIVE_ROOT=/archive -e MUSELENS_ARCHIVE_UUID=$UUID -e MUSELENS_SITE_HOST=127.0.0.1 -e MUSELENS_SITE_PORT=8080 -e MUSELENS_BASE_URL=http://127.0.0.1:8080 \
      -e MUSELENS_ADMIN_FQDN=soak.invalid -e MUSELENS_ADMIN_PUBLIC_URL=https://soak.invalid -e MUSELENS_TRUSTED_EDGE_ADDRESS=192.0.2.1 -e MUSELENS_WORKER_NAME=soak-worker -e MUSELENS_TIME_ZONE=$zone \
      -v $w/private:/run/secrets:ro -v $w/trust:/run/trust:ro -v $w/staging:/var/lib/muselens/staging -v $w/updates:/var/lib/muselens/updates -v $w/database:/var/lib/muselens/database -v $w/archive:/archive $X-server >/dev/null
    docker run -d --pull never --name $X-app-$i --network container:$X-server-$i --cpus 3 --cpu-shares 128 --memory 6g --shm-size 1g --init --user 1000 -e HOME=/home/soak -e LANG=C.UTF-8 \
      -e DB_HOST=$net.10 -e SHARD=$i -e SHARDS=$N -e ONLY=$ONLY -e JOURNALS=1 -e EXTRA=${EXTRA:-30} -e LEFT=${LEFT:-80} -e SEED=${SEED:-1} -v $w/private:/private:ro -v $W/test:/src/tests/all-profiles:ro -v $W/out:/out -v $w/archive:/archive -w /src $X-app \
      sleep infinity >/dev/null
  }
  for i in $(seq 0 $((N-1))); do one $i & done; wait
  # Nothing starts before it is seen that no way leads out: the addresses that this computer itself uses, and the internet.
  ways="1.1.1.1:443 ${CLOSED:-} $(ss -Htn state established | awk '{print $4}' | grep -E '^[0-9.]+:(2049|5432)$' | sort -u | tr '\n' ' ') $(hostname -I | tr ' ' '\n' | grep -E '^[0-9.]+$' | sed 's/$/:22/' | tr '\n' ' ')"
  for i in $(seq 0 $((N-1))); do for a in $ways; do
    if docker exec $X-app-$i timeout 3 bash -c "</dev/tcp/${a%:*}/${a#*:}" 2>/dev/null; then echo "The test reaches ${a}. It was not started."; exit 1; fi
  done; done
  echo "closed: $(wc -w <<< "$ways") ways tried from each of $N"
  for i in $(seq 0 $((N-1))); do docker exec -d $X-app-$i sh -c 'xvfb-run -a node tests/all-profiles/drive.mjs > /tmp/drive.log 2>&1; echo $? > /out/ended.$SHARD'; done;;
wait)
  until=$((SECONDS+$3*60))
  while [ $SECONDS -lt $until ] && [ "$(ls $W/out/ended.* 2>/dev/null | wc -l)" -lt "$(docker ps -q -f "name=^$X-app-" | wc -l)" ]; do sleep 5; done
  for e in $W/out/ended.*; do [ -f "$e" ] && [ "$(cat $e)" != 0 ] && { echo "shard ${e##*.} broke off" >&2; docker exec $X-app-${e##*.} tail -3 /tmp/drive.log >&2; }; done
  cat $W/out/*.jsonl;;
down)
  shards; docker rm -fv $X-base >/dev/null 2>&1 || true; docker volume rm $X-base >/dev/null 2>&1 || true
  docker rmi $X-app $X-server >/dev/null 2>&1 || true; rm -rf "$W"
  left="$(docker ps -a --format '{{.Names}}' | grep "^$X" || true)$(docker volume ls -q | grep "^$X" || true)$(docker network ls --format '{{.Name}}' | grep "^$X" || true)"
  [ -z "$left" ] && echo 'everything of the test is deleted' || { echo "left: $left"; exit 1; };;
esac
