# Server operations

Run on the Linux Docker host from the deployment folder, `~/projects/muselens` of the operator account.
Host tools include Docker Compose v2/BuildKit, bash,
openssl, curl, ss, mountpoint and stty; exported binaries need matching architecture/
glibc. Qualification/source publication does not activate services.

## Archive reconciliation

The historical reconciliation was completed before the sixteen-table
switch. Do not run predecessor mutation tools on this library. For physical
checks use the installed operator's `verify-job-locations` with exact job
identity. Report changed or missing originals and preserve history.

## Local archive captions

The designated Mac runs the caption worker (`clients/engine`, `muselens-captions`).
After verified publication, a retained file in this archive with complete
byte identity and no caption is eligible, including historical files without
a current client receipt. Eligibility for reading does not authorize inference.
The designated automatic worker verifies the original. A photo that an app judged
before the server kept it, also as uncertain, and one whose caption the owner asked for
need no other check. For any other the worker requires a positive or uncertain native person
decision before model dispatch. This independent activity takes no browser lease.

Every photo that was handed out gets an answer that ends its claim:

- Nobody is in it: the job ends as `no_person` and the photo keeps the result with the policy
  and the score, so it is not offered again and does not count as waiting. The photo stays
  where it is and is shown as before, and the owner can still ask for a caption.
- The text was refused: differences of form that change no meaning are put right first (a small
  first letter, line breaks, stress marks, one sentence too many). What is still refused frees
  the photo at once with its reason. The next pass asks the next recipe, then the next computer,
  each once; an outside service only after the own computers, and once.
- Nothing is left to try: the photo is listed in the app and by `muselens app captions show` with
  its reason, and the others go on. `muselens app captions retry [photo ...]` tries it again.
  Failures that say nothing about the text, such as a lost connection or a failed person check,
  are tried three times and then once a day. A hosted service that may have got the photo is not
  asked again by itself, as it may have been paid.

The rules are `caption-engine/src/ladder.rs` and `engine/src/bin/caption_routes/pass.rs`, for
every system alike. The worker asks the server with the key of the app on its computer:
`GET /api/v1/captions/waiting` for the photos, `/api/v1/photos/{id}/file` for the bytes, and
`/api/v1/photos/{id}/caption/claim` and `/finish` around the model. It keeps photos from the same
score on as the owner chose for the app. It needs no other account and no SSH. When the server does
not answer, or gives out no photos because it is about to be replaced, the pass ends and the next
one goes on. An answer that was lost is said again, which means the same.

### Installing the caption worker on the Mac

`muselens app captions setup`, or the button on the screen of the captions, does all of it: it looks
for the Ollama of this Mac and its models that can see, asks the server for its archive, writes
`config.json` (0600) and the worker into `~/Library/Application Support/MuseLens/Captions`, and
gives the worker to launchd. `captions save 0 --address … --model …` begins with another computer.
If one step fails nothing is left, so it can be tried again.

- The login agent `kr.co.neostation.MuseLens.captions`
  (`~/Library/LaunchAgents/<label>.plist`) runs `muselens-captions --follow` at login and
  every five minutes, without overlapping itself.
- Stop it until the next login with `launchctl bootout "gui/$(id -u)/<label>"`, start it again
  with `launchctl bootstrap`; `launchctl disable` keeps it off across logins.
- Progress: `muselens app captions show`, `muselens app logs --source captions`, or
  `sqlite3 -readonly <folder>/status.sqlite3 'SELECT state,count(*) FROM attempts GROUP BY state'`.

### The caption source of apps up to 0.00.13

Later workers do not use it. It goes when no computer has an earlier app any more.

Build the Linux operator with Rust 1.90.0 using
`cargo build --release --locked -p muselens-ops --bin muselens-caption-source`.
Install that executable mode 0700 under `unified/bin/` on the deployment host.
Neither inference endpoint credentials nor worker settings are required on the server.
The Mac invokes it via noninteractive SSH at the server address of its enrollment, with
the account that its own SSH configuration names, from `projects/muselens`. It loads `unified/settings/operator.env` with the runtime role over verified
TLS. No listener, new grant, database migration or container replacement.
Never run its private binary stream in a terminal or save the stream to disk.

The source selects missing IDs in descending pages of 32, checks the live mount
and archive sentinel, and tries only exact registered profile-folder names.
It requires matching size, SHA-256, SHA-512 and BLAKE3. Only a fresh six-minute
library claim releases the image to the local worker. After validating the text
again it calls the same append-only completion routine as the API. Lost responses
are resolved through the missing-only selection and claim expiry. The server is
authoritative.
The local status table counts this worker's observations, including interrupted
attempts. Do not change receipts or fabricate captions to close any difference.

## Active unified installation

Facts about the home are settings without a default. Before a server from 0.00.13 on is
installed, `operator.env` must name `MUSELENS_BIND_ADDRESS`, `MUSELENS_ADMIN_FQDN`,
`MUSELENS_ADMIN_USERNAME`, `MUSELENS_TRUSTED_EDGE_ADDRESS`, `MUSELENS_POSTGRES_HOST` and
`MUSELENS_POSTGRES_ADDRESS`. A missing one stops every operator command, the daily backup
too, with its name. `MUSELENS_POSTGRES_HOST` is also the name in the certificate path of
the DSN files, `/run/trust/<host>.crt`.

From the deployment folder use the installed release, `unified/current`.
The running image is pinned in the operator qualification ledger. Compose
uses a private release environment. The native operator uses a separate
protected settings file. Original client and administration endpoints remain.

```sh
release="$PWD/unified/current"
docker compose --env-file "$PWD/unified/settings/server.env" \
  --env-file "$release/release.env" -f "$release/compose.unified.yaml" ps
"$release/bin/muselens-ops" --project-root "$release" \
  --environment-file "$PWD/unified/settings/operator.env" check-idle
```

The only running release is the unified backend. No predecessor deployment
is available. Use the approved deployment procedure below. A recovery must
account for all writes after the last verified backup.

## Database setup and activation

Sign in at Database setup (`/storage/database` at the outside address)
using the configured administrator identity. The separate 15-minute session
only displays setup. Re-enter the administrator password on each submission.
The private HTTP listener refuses the form. Use the existing trusted HTTPS
edge. A database outage can leave this page available while application
operations return unavailable. Restore the configured service and restart
the unified container under the idle procedure before normal use.

1. Select host and port. Keep the current runtime password blank only when
   checking the same destination. Verify-full TLS uses the installed CA.
   Review the displayed active and pending targets separately.
2. For a new installation, provision the PostgreSQL 18 UTF8 database
   `muselens_db` and the existing dedicated roles and grants first.
   A verified empty target offers a second review. Re-enter the credentials
   and supply the migration password for this action only. Initialization
   checks vacancy again in the transaction, installs the 18 tables and views,
   verifies catalog and access, and refuses existing objects. No automatic
   data transfer. Never use this step to move an existing installation.
3. Save only a verified destination. Mount a private directory owned by the
   container UID with mode 0700 at `/var/lib/muselens/database` using
   `MUSELENS_DATABASE_SETTINGS_DIR` (default `./database-settings`).
   The 0600 `pending.dsn` is a secret. Never log it or commit it.
4. For activation, stop new submissions and scheduled writers. Check idle,
   verify a current backup and compare the target data and archive identity.
   Under the maintenance lock, stop the single writer, recheck the reviewed
   host, port and TLS settings and promote the approved connection into the
   protected runtime credential file outside the writable settings directory.
   Keep the container trust path. Update the matching operator and backup
   credentials with host-side CA paths. Align the protected Compose and
   operator host, address, port and CA before recreating the single backend.
   Never bind the live credential to a replaceable pending file. Clear only
   the promoted pending file after verifying activation. Check readiness,
   role and catalog, archive worker and authenticated administration before
   restoring the scheduler. Withhold traffic on any mismatch. After new
   writes, recover forward and preserve all accepted changes.

## Protected setup

Use [env.example](../env.example) for exact settings/defaults/ranges. Save literal
values in an owner-only 0600 `.env`; shell expansion and arbitrary environment
overrides are not supported. `MUSELENS_` is the setting namespace. DSNs and signing
secrets belong in distinct owner-only regular files, never command arguments/logs.
Preserve existing credentials, database/archive identities and enrollment sessions.

Runtime/schema/backup DSNs must identify the exact endpoint/database and verify-full
TLS with logical CA path `/run/trust/<MUSELENS_POSTGRES_HOST>.crt`. Settings names the physical
host CA, mounted read-only; the operator maps native connections explicitly. The
TLS peer must match the hostname; the CA subject need not. No command checks how long
the CA is still valid, so look at its end date when replacing files. Protected files
must be accessible to the configured application UID. The registered archive mount and
matching sentinel must already exist.

Use the Database setup screen described above to review a verified
connection. Never regenerate credentials to inspect an installation.
`env.example` is the native operator template. Compose reads the release
environment separately and requires the verified image tag and the
`MUSELENS_STANDALONE_RUNTIME_DSN_FILE` secret path. Keep migration and backup
credentials out of the container.

HTTP/upload/body/deadline limits, login throttling, SQL statement/lock timeouts,
worker retry/binding intervals and service stop budgets are validated configuration.
Stop grace must exceed the corresponding request/upload/worker lease budgets.
Worker retry applies only to explicit transient failures; permanent validation/
conflict/invariant failures stop closed. Logs expose correlation UUID, matched route,
status and latency, never raw requests, credentials or statements.

## Command map

Build once when operator source changes; choose only checks invalidated by the change.

```sh
./scripts/build-operations.sh
./bin/muselens-ops --help
```

| Command/wrapper | Effect |
|---|---|
| `scripts/verify-contracts.sh` | Verify pinned wire checksums |
| `check-idle` | Check leases and accepted work with the active native operator |
| `observe-profile` | Read bounded campaign facts |
| `verify-job-locations` | Verify a specific job's receipts and archived bytes |
| `backup` | Create a recovery set, or verify an explicitly named dump |

Source checks run from the canonical build inputs.
Use the release Compose file for service inspection.

## Command line

`muselens` is in the server image and does what the screens of the server do. Nothing has to
be installed; it reads the administrator password from the secret of the container.

```sh
docker exec -it CONTAINER muselens server overview
docker exec CONTAINER muselens server --json status --watch
docker exec CONTAINER muselens server logs --follow --level warn
docker exec CONTAINER muselens server profiles pause ACCOUNT
docker exec CONTAINER muselens server profiles skipped ACCOUNT            # and when each is tried again
docker exec CONTAINER muselens server profiles retry ACCOUNT --post CODE  # in the next runs
docker exec CONTAINER muselens licenses
```

`muselens server --help` lists the rest. What cannot be taken back asks for `--yes`. From
another computer name the server with `--address` and the password with `--password-file`.
The rule behind it and the exits are in `AGENTS.md`, "Command line and logs".

Records of the services lie in `MUSELENS_LOGS_DIR`, and go to `docker logs` as before.

`muselens licenses` prints the licenses of the software that comes with the image.
`muselens-notices` collects them from the dependencies when the image is built.

## Read-only observation

```sh
release="$PWD/unified/current"
"$release/bin/muselens-ops" --project-root "$release" \
  --environment-file "$PWD/unified/settings/operator.env" \
  observe-profile --profile "$profile" --campaign-id "$campaign_id"
```

Omitting campaign-id yields profile-only facts, not the latest campaign.
The Backup-role connection verifies TLS/role/endpoint/schema and uses repeatable-read,
read-only queries/timeouts. Bounded counts, closed states and identity-set digests
exclude raw reports, URLs, credentials and archive paths. Sets cap at 100,000 rows,
attempts 128, deferred posts 128 and ordered slide sets 10,000; overflow refuses.
Pinned policy, original campaign policy and policy 2/person/provider/upload summaries
remain distinct. Running discovery scope is provisional, not a final total.

`pending_receipts` additionally reports at most 128 exact-campaign/job pending
receipt/upload/task records (256 KiB maximum). It exposes only identifiers,
ordinals, closed states and recorded commit/reservation/task-presence facts.
Any-stream evidence is distinct from matching evidence; partial identity and
request/client-digest presence cannot be mistaken for absence. These are database
metadata facts, not physical-file proof or permission to recover/abandon work.
Overflow and unknown state refuse. The projection uses the same read-only snapshot
and excludes negotiated acquisition skips exactly as the pending count does.

Use `--verify-archive` only at an agreed settled checkpoint with no live/accepted
processing work. No-follow descriptors verify archive/sentinel identity and all three
hashes for eligible complete photo chains. Foreign/incomplete/non-photo/out-of-bound/
unsupported/unlinked candidates are explicit exclusions, not verified files.
Each current retained receipt needs its exact version/catalog/file byte chain.
Compare settled baseline/rerun identity sets; report counts span attempts and are
not unique downloads. Database and later filesystem checks are separate proof phases.
An empty candidate set proves the sentinel, not cross-snapshot inode continuity.
Observation does not preflight, deploy, repair data or reconstruct client DOM/recovery.

## Supported idle transitions

Reconcile ambiguous client mutations first.

- `muselens-ops upgrade-processing-configuration --expected-revision-id <id>`:
  plan configuration 3→4/person-only activation; explicit `--apply` serializes idle
  validation and preserves historical job snapshots.
- `muselens-ops save-uncertain-photos --expected-revision-id <id>`: plan configuration
  4→5, which also saves photos from the lower value on, as uncertain. The value is the one
  the owner chose, 0.291, unless `--lower-value` gives another. `--apply` needs idle work
  and activates a copy of the active configuration with only that value added. First update
  every app. New work for an app that does not know two values is refused. The
  command is refused when a profile has its own upper value at or below the lower one. To go back, activate the
  earlier revision on `/configuration`. Jobs keep the values they started with.

## Deployment and backup

Build from clean NAS inputs on a compatible Linux build host. The package holds the image
and the operators of one release.

```sh
./scripts/package-server.sh "${build:?}" "/tmp/server-$build.tar"   # also the programs of the operator
```

The version, build and commit of the source are in the labels of the image, in `/healthz` and
in `--version` of the programs.

Record the immutable image ID. Check idle, archive identity, protected
configuration and a verified recovery point. Hold the deployment lock,
quiesce consumers and recheck idle before changing any runtime artifact.
Run only the reviewed image through `compose.unified.yaml` with
`up -d --no-build --pull never`. Verify its exact running identity, worker,
readiness, client and administration access. Never roll a writer back to
an earlier database. Preserve all newer receipts and captions on recovery.

Create `updates/shared` and `updates/answers` beside the Compose file first. They are
empty folders of the container's user; the server shows and agrees to updates through them.

## Automatic updates

One release is published by running the workflow
[Publish a release](../../.github/workflows/release.yml) on `main`. It signs the files that
[Build a release](../../.github/workflows/build.yml) made and tested when that commit came to
`main`, and waits for them if that still goes on. For Windows too, run Build a release on
`main` with `windows` first and publish with `windows`. When Windows is ready only later,
[Add Windows to a release](../../.github/workflows/windows.yml) builds, tests and adds the setup
to the release that is out; its other files and its signed list do not change, so that setup is
installed by hand.

Everything after a publication goes by itself. `muselens-update.timer` starts `muselens-ops update` every three minutes on
this host. A pass finds the newest release, checks its signature, size and digest, asks the
server to give out no new work, waits until nothing runs, makes a scheduled backup and
replaces the container. If the new server does not become healthy, the release before it
runs again. Only then the apps are offered theirs. A release that changes the database
waits until the owner agrees on the administration screen; its scripts come with it
([changes](sql/changes/README.md)) and the way back is taken in case of trouble.

```text
unified/
  settings/server.env        Compose values that stay from release to release
  settings/operator.env      the operator's settings, as before
  settings/<name>            secrets and database settings that were in a release installed by hand
  settings/github-token      0600, a fine-grained key for this one repository, contents read-only.
                             Not there when the repository is public
  releases/<build>/          image, Compose file, programs and scripts of one release
  current -> releases/<build>
  bin -> current/bin
  updates/shared             the state for the server and the packages for the apps (read-only there)
  updates/answers            the owner's answer (the only folder that the container writes)
  updates/memory.json        what the updater has to remember, with updates/inbox and updates/work
```

The container gets neither Docker access nor the GitHub key. Two releases stay on disk.

Set it up once, on a server that runs a release with this program:

```sh
cd "$deployment"   # the folder that holds unified/
ops="$source/bin/muselens-ops"   # from scripts/build-operations.sh, or the one of a newer server package
"$ops" --version   # 0.00.13 or later. The release that runs may be older
"$ops" update-adopt --home "$PWD/unified" --present "$release" --version 0.00.12 --build 161   # what runs: see /healthz
install -m 600 /dev/stdin unified/settings/github-token   # only for a private repository: paste the key, then Ctrl+D
zone=Asia/Seoul   # of the people who use it. The clock of a server is often UTC
for unit in muselens-update.service muselens-update.timer muselens-update.path muselens-backup.service muselens-backup.timer; do
  sed "s|@HOME@|$PWD/unified|g; s|@OPERATOR@|$(id -un)|g; s|@ZONE@|$zone|g" "$source/operations/systemd/$unit" |
    sudo tee "/etc/systemd/system/$unit" >/dev/null
done
sudo systemctl daemon-reload
sudo systemctl enable --now muselens-update.timer muselens-update.path muselens-backup.timer
```

The daily backup (`muselens-backup.service` and `.timer`) is installed in the same way.

`update-adopt` changes nothing that runs. The first pass after it starts the server once more
when nothing is at work, so that the server knows the updater. `update-adopt` moves the present release under `releases/`
by copying it and keeps the old `bin` as `bin-before-updates`.

It also copies the files that `.env` and `settings/operator.env` name inside the present
release, and its `database-settings`, to `unified/settings`, and changes both settings to the
new places. It stops before it changes anything when a setting names another folder in there.
The daily backup has to run from `unified/current`, as installed above. After the first update
nothing needs the old folder. Delete it, and `bin-before-updates`, when these find nothing:

```sh
grep -rlF "$release" unified/settings unified/current/ /etc/systemd/system/muselens-*
docker inspect muselens-backend-1 | grep -F "$release"
```

- See what it does: `journalctl -u muselens-update` and `unified/updates/shared/status.json`.
- Stop it: `sudo systemctl disable --now muselens-update.timer muselens-update.path`. The server
  runs on.
- A pass that was cut off, also by a power cut, is put right by the next one.
- By hand after that: run the same `ExecStart` line as the operator account.

New work is held back for an hour at most, then for four hours only a moment without any
work is used.

`"asks_below": 164` in `release.json` makes apps before build 164 wait for the owner's click.
Use it when the system will ask the owner something after the update, for example because the
identifier of the Mac app changes. Without an answer the new version would not reach the
server and the app would go back. Leave the number in for later releases.

Publish the release after 0.00.13 only when every app runs 0.00.13: the server offers nothing
but its own version, and 0.00.12 does not know the name that later releases are signed with.

The publishing key is a secret of the GitHub environment `release`, which only `main` may use,
and never a secret of the whole repository. Its public half is in
`crates/release/src/signature.rs`.

### The publishing key

It is in two places: the keychain of the owner's Mac (`muselens-update-key`, or
still its name from before MuseLens; `scripts/update-key.sh` finds both) and the GitHub
secret `MUSELENS_UPDATE_KEY`. `release.yml` needs only the secret, so releases go on without
the Mac. GitHub never shows a secret again. When the key of the Mac is lost, change to a new
one while GitHub still has the old one, in this order:

1. On the new Mac: `bash scripts/update-key.sh new`. It prints the public half.
2. Add that line to `TRUSTED_KEYS` and leave the old one in. Raise the version and publish with
   `release.yml`. GitHub signs it with the old key.
3. Wait until the server **and every app** run that version. One that missed it refuses all
   later releases and has to be installed by hand once.
4. `bash scripts/update-key.sh to-github`. It refuses while the published release does not know
   the new key, because this replaces the only copy of the old one.
5. The next release is signed with the new key. Take the old line out of `TRUSTED_KEYS` in it.

When both copies are lost, no installed program accepts a new release. Then make a new key and
install the server and the apps by hand once. When somebody else may have the key, delete the
secret and do the same at once: a release signed with it would still be accepted.

Backups use one exported snapshot, custom-format pg_dump, restore-list inspection,
checksum/fsync and immutable manifest. Exact 0600 partial-file inode is preserved.
`backup` makes a set that nothing removes. `backup --scheduled`, which the daily
timer runs, names its set `<database>-scheduled-...` and, only after that set is
verified, keeps the newest seven verified sets of that name. Manual sets, sets
made before a change, subdirectories and other files are never touched. A
scheduled set that is incomplete, altered or from another endpoint is neither
counted nor removed; the run reports how many there are. Each run first removes what a killed run
left: unfinished scheduled dumps and its private working folder. What it cannot remove is reported
and never stops a backup. Verification does not
restore; restore needs a separate reviewed recovery action. On activation failure,
retain required verified evidence/backup and inspect status; never bypass gates.



## Isolated qualification and cleanup

For the active database use the modes of `tests/compact-library.sh`.
Ordinary tests need no database or production credentials. The gateway target
(`--features native-operator-tests --test gateway_contract`) additionally uses
`MUSELENS_TEST_PROJECT_ROOT`, `MUSELENS_TEST_GATEWAY_IMAGE` and
`MUSELENS_TEST_EVIDENCE_DIR`. The explicit `qualification` Docker target retains
full lint, test and doc gates for changes that invalidate them; do not rerun all
gates for narrow fixes. Synthetic checks do not prove logged-in acquisition.

Retain maintained source, required assets, licenses and user data. Never blanket-prune
shared caches or Docker, and never relocate hidden clutter.

## Archive and library agreement

`muselens-sync-library` ships in the worker image. It needs the archive mounted
read-only, a private writable cache file and the runtime role through the
standard `PG*` variables.

1. `preview ARCHIVE CACHE` reads new and changed photos and prints the counts
   and a preview token. It writes only the cache.
2. Review the counts. `apply ARCHIVE CACHE PREVIEW` writes exactly that plan
   and reuses the cache. It refuses a changed archive or a running job.
3. `captions SNAPSHOT SHA256` imports a closed SQLite caption snapshot.
