# Server operations

For the Linux Docker host of the server, as the operator account. It needs Docker with Compose 2.24 or later
and BuildKit, bash, curl, python3, unzip and systemd, and rsync when a Mac sends a checkout. The
programs come with the server. Nothing else has to be built or installed.

| What | How |
|---|---|
| Put a server of a checkout into use, or go back | [`scripts/try-server.sh`](#a-server-that-is-not-published-yet) |
| The first server of a home | [`install-server.sh`](#the-first-server) |
| Published versions | go in [by themselves](#automatic-updates) |
| Backups | [every night](#backups), with [a copy](#copies-on-another-disk) on the NAS |
| The database is lost | [`muselens-ops restore`](#a-database-that-is-lost) |
| The computer is lost | [`muselens-ops install`](#a-server-computer-that-is-lost) |
| The code and the settings of what ran | [zips on the NAS](#the-code-of-what-runs) |

Below, `muselens-ops …` stands for the program of the release that is in use, with its settings:

```sh
unified/bin/muselens-ops --project-root unified/current --environment-file unified/settings/operator.env …
```

`--help` lists its commands. The most useful ones that change nothing: `validate-config`, `check-idle`,
`backup --verify FILE`, `backup-copies` and `verify-job-locations --job-id ID`.

## The first server

An empty Linux computer with Docker, an account that may use it, and the folder for the photos: a
connected share of a NAS or a folder on a disk of its own. The account is not `root`.
One command does everything:

```sh
curl -fsSL https://github.com/patrick-shim/muse-lens/releases/latest/download/install-server.sh | bash -s -- --photos /mnt/photos
```

It fetches `server.tar` of the newest release and runs `muselens-ops setup`, which tells what it would do and
asks, then prepares, installs, registers the units, shows the recovery key and asks for its last six characters,
and makes the first backup. The same command goes on after a stop. With `--yes` and no terminal it does all
but the key: nobody can say in advance that it is kept, so it ends with that as what is left. `--package FILE`
takes a `server.tar` that is there already. `server/tests/one-command.sh` tries all of it.

The same in single steps, from `server.tar` of a release:

```sh
mkdir package && tar -xf server.tar -C package
package/bin/muselens-ops prepare --home "$HOME/muselens" --photos /mnt/photos          # tells what it would do
package/bin/muselens-ops prepare --home "$HOME/muselens" --photos /mnt/photos --yes
package/bin/muselens-ops install --home "$HOME/muselens" --package server.tar --yes
package/bin/muselens-ops units --home "$HOME/muselens" | sudo sh                        # updates and daily backups
```

`install` ends with the address and with what comes next: the last line above and how to
[lock the backups](#locking-the-backups).

Then the first photo. Open the address in a browser and sign in as the administrator. On a Mac or a PC
install the app of the newest release on GitHub. It asks for the same address and shows six digits;
accept the same digits in the browser. The app gets the settings of the server before it begins,
so change them there first if they are to be others. Add a profile, press collect, and sign in to
the social platform in the app.

`prepare` makes

- the settings and secrets in `settings`, which only this account can read. The password of the
  administrator comes from `--password-file`, or is a random one in `settings/admin_password`:
  read it there, sign in, and [change it](#the-password-of-the-administrator),
- a PostgreSQL 18 in the container `muselens-database`. Its records are in the Docker volume of the same
  name. It listens only where containers and programs of this computer reach it, with a certificate of its own,
- the tables, the default settings with the time zone of `--time-zone`, and the
  registration of the photo folder, which gets a small file with its number. Photos that are in
  it already are taken in by `muselens server archive check`.

The server uses six CPUs at most, or as many as this computer has: `MUSELENS_CPU_LIMIT` in
`settings/server.env`. When the settings move to a smaller computer, lower it, as Docker refuses more.

The server begins in English, or in Korean with `--language ko`. That is only the first value: the language of the
server and its apps is the setting `language` for all computers, and that of `muselens-ops` is `MUSELENS_LANGUAGE` in
`settings/operator.env`. A server without that line is from before there was a choice, and stays Korean.

It keeps whatever it finds, so do the same again when it was cut off. It never takes over a database
with anything in it, a container or volume of another server, or a photo folder with a strange mark. A folder
that another server used keeps its number, and `prepare` says so: that server must not run any more.

A PostgreSQL 18 that is there already is used with `--database-host`, `--database-address`,
`--database-ca` and `--administrator-password-file`. It needs TLS. The password of its superuser
is used once and kept nowhere. `--outside-name` and `--proxy-address` name the outside address and the proxy
that brings its visitors; both can come later, in the two files of `settings`.

The outside address opens signing in, the profiles and the progress. When only the home network and a VPN
reach it, `MUSELENS_ADMIN_OPENS_ALL=yes` in `settings/server.env` opens every screen there, the gallery and
the settings too. The proxy has to hand on `/`, `/login`, `/logout`, `/static`, `/app` and `/web/v1`, and `/storage/database` for the setup below.

The apps talk to the home address only with encryption, which the server does by itself on the same port. What
stands between an app and that port has to hand on the connection as it is. A proxy that takes only `http` and
answers by itself no longer works for the apps (`server_too_old`); one with a certificate that the computers
trust does, with its `https` address in the app.

When the server gets another address, each app is told it once: "서버 주소 바꾸기" in the app, or
`muselens app connect <address>`. The app asks whoever answers there to show that it knows this
computer, and then only the address changes: nobody has to accept a number again.

**Its own PostgreSQL** starts with the computer and stays as it is when the server is updated. Nobody can
sign in as its superuser over the network. On this computer:

```sh
docker exec -it -u postgres muselens-database psql -d muselens
```

When the container is gone, `restore` as under [A database that is lost](#a-database-that-is-lost), but without
`--password-file`, makes it again: with its records when the volume is there, and it then refuses
to write over them. Without the volume it brings the newest backup. Never remove the volume: it is the database.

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
- While photos wait, the open app has launchd start it, and gives it to launchd anew when launchd
  refuses the program of a new version (`last exit code = 78`). `launchctl disable
  "gui/$(id -u)/<label>"` keeps it off, also across logins, and `enable` ends that. The app then
  says that the program does not start.
- Progress: `muselens app captions show`, `muselens app logs --source captions`, or
  `sqlite3 -readonly <folder>/status.sqlite3 'SELECT state,count(*) FROM attempts GROUP BY state'`.

## Settings of the home

Facts about the home are settings without a default. Before a server from 0.00.13 on is
installed, `operator.env` must name `MUSELENS_BIND_ADDRESS`, `MUSELENS_ADMIN_FQDN`,
`MUSELENS_ADMIN_USERNAME`, `MUSELENS_TRUSTED_EDGE_ADDRESS`, `MUSELENS_POSTGRES_HOST`,
`MUSELENS_POSTGRES_ADDRESS` and `MUSELENS_POSTGRES_DATABASE`, which is the `dbname` of the DSN
files and stands in `server.env` too. A missing one stops every operator command, the daily backup
too, with its name. `MUSELENS_POSTGRES_HOST` is also the name in the certificate path of
the DSN files, `/run/trust/<host>.crt`.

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
   named by `MUSELENS_POSTGRES_DATABASE` and the existing dedicated roles and grants first.
   A verified empty target offers a second review. Re-enter the credentials
   and supply the migration password for this action only. Initialization
   checks vacancy again in the transaction, installs the tables and views,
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

## Command line

`muselens` is in the server image and does what the screens of the server do. Nothing has to
be installed; it reads the administrator password from the secret of the container.

```sh
docker exec CONTAINER muselens server report                              # everything at once, first when something is wrong
docker exec -it CONTAINER muselens server overview
docker exec CONTAINER muselens server --json status --watch
docker exec CONTAINER muselens server logs --follow --level warn
docker exec CONTAINER muselens server logs --job JOB                      # one job, its number is in `server jobs list`
docker exec CONTAINER muselens server profiles pause ACCOUNT
docker exec CONTAINER muselens server profiles skipped ACCOUNT            # and when each is tried again
docker exec CONTAINER muselens server profiles retry ACCOUNT --post CODE  # in the next runs
docker exec CONTAINER muselens server database verify                     # reads only, see PROMISES.md
docker exec CONTAINER muselens licenses
```

`muselens server --help` lists the rest, and `muselens completions bash` writes what Tab needs. What cannot be taken back asks for `--yes`. From
another computer name the server with `--address` and the password with `--password-file`.
The rule behind it and the exits are in `AGENTS.md`, "Command line and logs".

`muselens licenses` prints the licenses of the software that comes with the image.
`muselens-notices` collects them from the dependencies when the image is built.

### The password of the administrator

Change it under "설정" in the screens of the server, or:

```sh
docker exec -i CONTAINER muselens server password set --new-password-file -   # reads it from the keyboard or a pipe
```

It holds at once and ends every session; connected computers stay connected. The server keeps it in
`MUSELENS_DATABASE_SETTINGS_DIR/admin_password`, which only its user can read, and leaves the file
named by `MUSELENS_ADMIN_PASSWORD_FILE` as it is.

Who forgot it writes a new one into that file and restarts the container. A changed file always wins
over the password that was chosen before, and the server then removes that one. A server that does not
start because `admin_password` in that folder cannot be read starts again without this file.

A server from before 0.00.55 knows only the password of the installation. When one comes back, by itself or
by hand, sign in with that one; the chosen one holds again with the next newer server. The
zips with the secrets and the locked backups have only the one of the installation, too.

## Logs

Everything the services and the apps say goes to the standard output of the container. What the
services say also lies in `MUSELENS_LOGS_DIR`, where `muselens server logs` and the report read
it; what an app sent is never there. Once the lines are known to arrive in the central log
(`MUSELENS_LOGS_ARRIVE` below), only warnings, errors and the 200 lines before an error stay here,
and the same goes for the computers with the app.

One JSON object per line, never longer than 7 KB, with `timestamp`, `level`, `service`,
`environment`, `version`, `event` and `message`, and where they fit `trace_id` (the job, from the
list of a profile to its last photo), `request_id`, `duration_ms`, `status_code` and `error_type`.
A line about a photo has its number, `photo`. The caption program of a computer knows no more, so
the server adds the `trace_id` of the last job that brought the photo: one number leads from the
list of a profile to the caption of its last photo. What else a line may have stands in `crates/logs/src/fields.rs`; everything else is left out. Only
the few lines with which Caddy starts have a form of their own.

`MUSELENS_LOG_DRIVER` in `.env` says where Docker takes them, from the next `up` of the container
on. `local` keeps the last 100 MB and hands nothing on. `journald` gives them to the journal of the
host with the tag `muselens-server`:

```sh
docker logs --since 10m CONTAINER                              # works as before
journalctl CONTAINER_TAG=muselens-server --since -1h -o cat    # also of containers that are gone
```

From there the rsyslog of the host sends them to the collector, with the tag as APP-NAME. Only
rsyslog knows the address, so another collector is a change of this file and of nothing here. Its
number is below 50, so that it comes before `50-default.conf`:

```
# /etc/rsyslog.d/40-central.conf
action(type="omfwd" target="192.168.0.10" port="514" protocol="tcp" TCP_Framing="octet-counted"
       template="RSYSLOG_SyslogProtocol23Format"
       queue.type="LinkedList" queue.filename="central" queue.maxDiskSpace="1g"
       queue.saveOnShutdown="on" action.resumeRetryCount="-1")
```

```
# /etc/rsyslog.d/45-muselens.conf: they were sent, and do not fill the log of the host as well
if $programname startswith "muselens-" then stop
```

With the first file at a number above 45, nothing of MuseLens reaches the collector. A file that
sends under another number goes away, or everything is sent twice. `rsyslogd -N1` reads the files
without using them.

- The daily backup and the updater of the host say the same kind of lines, with `service`
  `muselens-updater`. `SyslogIdentifier=muselens-updater` in their units makes it the APP-NAME;
  units that were installed before 0.00.26 get it by hand.
- rsyslog cuts a message after 8 KB unless `maxMessageSize` says otherwise. Lines of MuseLens fit.
- The journal takes 10,000 lines in 30 seconds or more from all containers together
  (`RateLimitBurst`) and says how many it left out.
- Neither a journal that hangs nor a collector that is away stops the server: Docker keeps 8 MB
  and drops what is more, rsyslog keeps 1 GB on the disk. `docker stop` waits while the journal hangs.
- `bash scripts/try-log-road.sh IMAGE` sends two lines the same way, one as long as they get,
  without touching the server. Run it before the first switch and after a change of rsyslog.
- `MUSELENS_LOGS_ARRIVE=yes` says that somebody saw the lines at the collector: those of the road
  test and then those of the server itself, by `APP-NAME muselens-server`. The server cannot see
  that. It counts only together with `journald`. The apps hear it with every answer to their lines,
  and keep everything again as soon as an answer fails or says no.
- Is the collector away for longer than its queue on the disk lasts, set it back to `no`.
- The way back is `MUSELENS_LOG_DRIVER=local`. Then everything stays here again.

## Read-only observation

```sh
muselens-ops … observe-profile --profile "$profile" --campaign-id "$campaign_id"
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

## The package of a server

```sh
./scripts/package-server.sh /tmp/server.tar   # from a checkout, or from a zip of the code
```

It holds the image, its Compose file, the programs of the operator, the units and the changes of the
database. `muselens-ops install` and the automatic updates put it in. The version, the build and the
commit of the source are in the labels of the image, in `/healthz` and in `--version` of the programs.

## Automatic updates

One release is published by running the workflow
[Publish a release](../../.github/workflows/release.yml) on `main`. It signs the files that
[Build a release](../../.github/workflows/build.yml) made and tested when that commit came to
`main`, and waits for them if that still goes on.

Everything after a publication goes by itself. `muselens-update.timer` starts `muselens-ops update` every three minutes on
this host. A pass finds the newest release, checks its signature, size and digest, asks the
server to give out no new work, waits until nothing runs, makes a backup and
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
  updates/shared/backed-up   when the newest whole backup was made, which the server watches. Empty
                             before the first one, and not there with a program that notes none
  updates/shared/backup-copied  the same for the newest backup with a copy in the second folder.
                             Not there without a second folder
  updates/shared/backup-rehearsed.json  whether the newest backup could be restored for a trial
  updates/answers            the owner's answer (the only folder that the container writes)
  updates/memory.json        what the updater has to remember, with updates/inbox and updates/work
```

The container gets neither Docker access nor the GitHub key. Two releases stay on disk.

New versions come from the repository that `release.json` names. `MUSELENS_RELEASES_ADDRESS` in
`operator.env` names another one, as its API address: `https://…/repos/<owner>/<name>`. A program
from before this setting refuses the file, so take the line out before going back to one.

Without GitHub they come from a folder: `file:///srv/muselens-releases`, with every file of one
release as it was published, `manifest.json` and its signature last. The operator account has to be
able to read it. The signature, the hashes and the numbers are checked as always. The programs of
0.00.70 and before refuse such an address.

`muselens-ops install` makes these folders. The units come once, as the operator account:

```sh
unified/bin/muselens-ops units --home "$PWD/unified"              # shows them, changes nothing
unified/bin/muselens-ops units --home "$PWD/unified" | sudo sh
```

Only a private repository needs a key too:
`install -m 600 /dev/stdin unified/settings/github-token`, paste it, then Ctrl+D.

- The daily backup runs at `MUSELENS_BACKUP_TIME` of `operator.env`, such as `03:20`, which is also
  the time without it, in the time zone of the settings. After a change, install the units again as above: an update leaves them alone.
- See what it does: `journalctl -u muselens-update` and `unified/updates/shared/status.json`.
- Stop it: `sudo systemctl disable --now muselens-update.timer muselens-update.path`. The server
  runs on.
- A pass that was cut off, also by a power cut, is put right by the next one.
- By hand after that: run the same `ExecStart` line as the operator account.

New work is held back for an hour at most, then for four hours only a moment without any
work is used.

`"asks_below": 164` under `client` in `release.json` makes apps before build 164 wait for the owner's click.
Use it when the system will ask the owner something after the update, for example because the
identifier of the Mac app changes. Without an answer the new version would not reach the
server and the app would go back. Leave the number in for later releases.

Publish the release after 0.00.13 only when every app runs 0.00.13: the server offers nothing
but its own version, and 0.00.12 does not know the name that later releases are signed with.

The publishing key is a secret of the GitHub environment `release`, which only `main` may use,
and never a secret of the whole repository. Its public half is in
`crates/release/src/signature.rs`.

### Old answers

The server keeps its answer to every change that an app asked for, so that a request that comes
twice is not done twice. After 30 days no app asks again. `muselens-ops old-answers` counts the
older ones and changes nothing. To delete exactly those, make a backup, wait until nothing runs
and give back what it printed: `muselens-ops old-answers --until MOMENT --expected NUMBER`. With
another number nothing is deleted. It takes only these rows, in one transaction, and leaves a
record of it. The account of the server may not delete them.

### A server that is not published yet

`bash scripts/try-server.sh ACCOUNT@SERVER` on the Mac sends the checkout to the server, builds it
there and replaces the container when nothing runs. A last backup older than 26 hours is followed
by a new one first, whatever server runs, and nothing is replaced when it fails. It says which. `... build` only builds,
and touches nothing that runs. `... back` starts the server that ran
right before this one, and once more the other way. When that one works with another database it
changes nothing and says so. `... published` starts the published release with its database again.
Either with `now` does not wait for work. The updater keeps running and does not know of it: `current` and its
memory stay at the published release, apps are offered that one, and the next published release
replaces the trial. A checkout with another database schema is refused, unless the owner agreed and
the command is `... database`: then the server stops for a backup that is kept and for the change,
and `bin/muselens-ops` of `current` becomes the one of the checkout, because the daily backup
refuses a database that it does not know. A failure and `... published` undo all of it. When the
next version is published and does not work, the updater goes back to the published release and
its database. When the screens of the
server were changed, build `server/web` first. The trial is in `unified/trial`,
the one before in `unified/trial-before`.

Before the first publication after a long time of trials, make the server that runs the published
one. Otherwise a publication that fails goes back over all of them, to the old release and its
database. Do it when nothing is collected; the server is away for a moment:

```sh
bash server/scripts/package-server.sh /tmp/server.tar     # in a checkout of the commit that runs
tar -xf /tmp/server.tar -C /tmp ./bin/muselens-ops
sudo systemctl stop muselens-update.timer muselens-update.path
mv unified/updates/memory.json unified/updates/memory-before.json   # in the folder that holds unified/
/tmp/bin/muselens-ops install --home "$PWD/unified" --package /tmp/server.tar         # what it would do
/tmp/bin/muselens-ops install --home "$PWD/unified" --package /tmp/server.tar --yes
sudo systemctl start muselens-update.timer muselens-update.path
curl http://192.168.0.10:8081/healthz; readlink unified/current     # both name the build
```

It refuses another database than the one that is there. When it fails for another reason, it can be
run again. The way back is to rename `memory-before.json` back, to point `unified/current` at the
folder in `unified/releases` that it named before (`ln -sfn releases/… unified/current`), and to
run `scripts/try-server.sh` with the commit that ran. The end of
`server/tests/server-update.sh` tries both ways with a stand-in package, and a publication that fails afterwards.

### The code of what runs

Each time `scripts/try-server.sh` or `scripts/try-mac.sh` has put a new server or app into use,
`scripts/keep-code.sh` keeps its commit as `muselens-server_VERSION_DAY_COMMIT.zip` or
`muselens-client_...zip` in the folders `server` and `client` of `MUSELENS_CODE_BACKUP_DIR`. Set that in
`settings/server.env` only, as `muselens-ops` refuses a setting that it does not know, and make
the folder yourself, then once on the server `bash scripts/keep-code.sh mark`: a folder without the mark
counts as a NAS that is away. Unpacked, the zip builds
without git, and `COMMIT` in it tells the commit. The zip of a server leaves the apps out.

Beside each server lies `..._secrets.zip` with the folder `settings` and every file that the settings
name, with whole paths: `unzip -d /` puts them back, and `unzip -z` tells who owned them. It has the
passwords in it, so the folder has to be closed to everybody else. It goes from the server straight
to the NAS and never into the repository, which `node scripts/tidy.mjs` watches.

When the NAS is away the server and the app run all the same, the script says so, and
`bash scripts/keep-code.sh waiting` brings it later. Nothing there is ever deleted.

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

## Backups

Each is a dump of one moment with its SHA-256 and a manifest, which comes last: without it a set is
not whole. `backup --verify` reads a set again and lets PostgreSQL list what is in it.
`backup` makes a set that nothing removes. `backup --scheduled`, which the daily
timer runs, names its set `<database>-scheduled-...` and, only after that set is
verified, keeps the newest verified sets of that name, `MUSELENS_BACKUP_KEEP` or seven. A second set
of a day goes before the only one of another day, so many on one day do not push out the history.
`backup --before-update`, which the updater runs before it installs a new version, names its set
`<database>-before-update-...` and keeps as many of those, counted apart: versions never take the
place of a night.
`backup --before-change`, which `scripts/try-server.sh database` and the updater run right before
they change the database, names its set `<database>-before-change-...`. Those, manual sets, subdirectories and other files are never touched. A
daily set, or one from before an update, that is incomplete, altered or from another endpoint is neither
counted nor removed; the run reports how many there are. Each run first removes what a killed run
left: unfinished dumps and its private working folder. What it cannot remove is reported
and never stops a backup.

### Trying a backup

Once a month, after a daily backup, the newest one is restored for a trial, and each night until that
works. It takes the way of `restore`, into a PostgreSQL that is made for it in Docker, that no network
reaches and that is removed afterwards. The database in use and the backups stay as they are. When a
backup could not be restored, or none was tried for 45 days, the server and the apps tell it.

```sh
muselens-ops … backup --rehearse                # the newest daily one, now
muselens-ops … backup --rehearse SET.dump       # this one, for example a copy that was brought back
```

It needs room on the disk of Docker: twelve times the dump and 2 GiB. With less it is not tried.

### Locking the backups

```sh
muselens-ops … recovery-key --show                 # makes the key the first time: keep it in a password manager
muselens-ops … recovery-key --saved LAST-SIX       # its last six characters: from now on backups are locked
muselens-ops … recovery-key                        # whether they are, and with which key
```

- Every backup from then on is locked while it is written, and so is each copy of it. The photos are not.
- The key also lies in `recovery-keys.json` beside `operator.env`, so the server restores without
  asking for it. When that computer is lost, only the key that you kept opens the backups. **Without
  it nobody can.** The zip with the settings on the NAS therefore leaves it out.
- Until then the screen of the server says beside the last backup that it is not locked.
- Nothing is locked before `--saved`. Backups from before stay as they are and can still be read.
- A locked backup of an installed server also holds its settings and secrets, locked with the same key, so
  one copy of a backup and the key are enough [for another computer](#a-server-computer-that-is-lost).
- `--new` makes another key, which takes over once `--saved` confirms it. Keep the older one too, as
  the older backups need it.
- When the key is gone from the server while locked backups lie there, a new backup is still made, but
  it is **not locked**, and the run says so as an error (`backup_not_locked`). The answer with
  `--json` tells `locked` each time. Enter the kept key again to go on.
- When `recovery-keys.json` is broken, no backup is made until it is moved away and the kept key is
  entered. Backups that are not locked can be checked and restored all the while.
- `--enter-file FILE` gives a kept key to another computer, `-` reads it from the keyboard or a pipe.
  Beside a key that is in use it only opens older backups: new ones stay locked with the key in use.
- The files are those of [age](https://age-encryption.org): `age --decrypt --identity KEYFILE x.dump`
  opens one without this program. SHA-256 and `sha256sum -c` are of the locked file.
- A program from before this command neither reads nor counts nor removes locked backups, and makes
  its own without a lock.

### Copies on another disk

A backup on the disk of the server is lost with it. `MUSELENS_BACKUP_COPY_DIR` names a folder on
another disk, such as a share of the NAS. `backup --scheduled` then copies every scheduled set, and
every one from before a change or an update, that is not there yet, reads the copy again from the disk, compares its SHA-256, and gives it its name only
then, the manifest last. After that the newest `MUSELENS_BACKUP_COPY_KEEP` sets of each of the three
kinds stay, or fourteen, with the same rule for the days: neither changes of the database nor new
versions take the place of a night.

```sh
muselens-ops … backup-copies --mark     # once, when the share is connected
muselens-ops … backup-copies --now      # copy what is missing
muselens-ops … backup-copies            # what is there, and what waits or is wrong
muselens-ops … backup-copies --verify   # read every copy again
```

- Nothing is written into a folder without the mark, or on another kind of disk than when it was
  marked. A share that is not connected leaves an empty folder of the own disk. `--mark` refuses a
  folder on the disk of the first one.
- The folder must be apart from the photos, the staging folder and the first backup folder. Only the
  sets of these two kinds in it are counted and removed. Files with other names stay, also those copied by
  hand, and nothing beside the folder is read.
- A copy that fails changes neither the backup nor its exit code. The run says
  `backup_not_copied`, the next run copies everything that is missing, and the server tells the
  owner when two nights in a row had none. One run copies for at most an hour.
- No change of the database waits for a copy. `try-server.sh` starts it once the new server runs, and
  what it missed, also after the updater, is copied by the next night. A backup is made beside a copy
  that is still going on; what is too old is then removed by the next one.
- To use a copy, put its three files (`.dump`, `.sha256`, `.manifest.json`) back into
  `MUSELENS_BACKUP_DIR` with mode 0600, owned by the operator account.
- A program from before these settings refuses the file. Take the lines out before going back to one.

### A database that is lost

Only when PostgreSQL itself lost the database. While it is there, never restore over it: its records
are newer than every backup.

The new PostgreSQL is version 18 with TLS on. Its certificate names `MUSELENS_POSTGRES_HOST`, and
`MUSELENS_POSTGRES_CA_FILE` is the CA of that certificate. When the address is another one, change it
in the settings and in the three DSN files. Stop the server, then:

```sh
muselens-ops … restore --backup "$MUSELENS_BACKUP_DIR/<newest>.dump" --password-file -        # looks, changes nothing
muselens-ops … restore --backup "$MUSELENS_BACKUP_DIR/<newest>.dump" --password-file - --yes
```

The PostgreSQL that `prepare` made needs no `--password-file`, and comes back empty first when it is gone. Else
`--password-file -` reads the password of the superuser `postgres` from the keyboard or a pipe, and
`--administrator` names another superuser. On a new computer a locked backup first needs [the recovery
key](#locking-the-backups): `recovery-key --enter-file -`. The command checks the set, makes the accounts
and the database that are missing with the passwords of the DSN files, brings the tables in one
transaction, gives each account its rights and proves them. It never touches a database that
has anything in it. A run that was cut leaves an empty database, so do the same again. The program
must be of a release with the same database version as the backup, and says so when it is not. The code of
every server that ran is [on the NAS](#the-code-of-what-runs).

`pg_restore` by hand is not enough: the rights to the database itself are not in a backup, and the
server then stops at its start with `Unexpected runtime role permissions.`

Everybody has to be let in again: one that was sent away after the backup would otherwise be back. The
apps ask for it by themselves, and the owner accepts them in the server. `--keep-computers` leaves the
computers of the backup connected, for when none was sent away since.

Then start the server and compare: `muselens server database verify` reads whether the records agree
with each other, and `muselens server archive check --preview` what the NAS has that they do not. No
photo is changed by it, and none is downloaded twice: what the NAS has is taken into the records.

### Which server stores photos

Only one at a time. The file `.muselens-server` at the root of the photo folder names it. A restored
database takes the folder, so the server from before stores nothing any more when its computer
is switched on again. It says so in its screens and waits.

```sh
muselens-ops … archive-owner           # this server, another one, or nobody yet
muselens-ops … archive-owner --take    # this one from now on
```

A server that already stores stops at its next look at the folder, within a minute. Never delete the
file while two servers run: the first one to look would take the folder.

### A server computer that is lost

The photos are on the NAS and the records in PostgreSQL. The computer of the server held neither,
only its settings, the first copies of the backups, and photos that it had not stored yet, which it asks
for again.

First see what is lost, because the two ways differ in one step:

| Lost | The database |
|---|---|
| only the computer of the server | is there and newer than every backup. Leave it alone and never restore over it |
| PostgreSQL too | restore the newest backup, step 4 |

1. Make sure that the old computer is off and stays off. Two servers must never work on the same
   database. When that one was restored, the old server [leaves the NAS alone](#which-server-stores-photos).
2. On the new computer install what is named at the top of this page, make the operator account and connect the shares of the NAS where they were: the photos, the second folder of the backups, and
   the folder of `MUSELENS_CODE_BACKUP_DIR`.
3. Put the settings back, as the operator account. With a locked backup, or a copy of one:

   ```sh
   muselens-ops restore-settings --backup <newest>.dump --key-file -          # looks, changes nothing
   muselens-ops restore-settings --backup <newest>.dump --key-file - --yes    # puts them where they were
   ```

   It asks for [the recovery key](#locking-the-backups), gives it to the server again, and never replaces a file
   that is there. Look at the files that it names outside the folder of the settings before you say `--yes`.
   The password that was chosen on the screen is in no copy: sign in with the one of the installation and choose again. Else the newest `muselens-server_..._secrets.zip` holds every file with its
   whole path, and `unzip -z` prints the rights and the owner of each. Without that zip make new secrets with `init-secrets`
   and a `.env` from [env.example](../env.example); then every app has to be connected again.

   ```sh
   unzip -z muselens-server_..._secrets.zip
   sudo unzip muselens-server_..._secrets.zip -d /
   sudo chown -R "$(id -un):$(id -gn)" "$home"      # the unified folder, and the other folders that the list names
   chmod 700 "$home" "$home/settings"
   ```

   When the new computer has another address, change `MUSELENS_BIND_ADDRESS` in both files of
   `settings`, and the address that the apps and the proxy use. When the account has another number, change
   `MUSELENS_CONTAINER_UID` and `MUSELENS_CONTAINER_GID` in both.
4. Get the package of the server that ran last. Its code is in the zip beside the secrets. Unpacked:
   `bash server/scripts/package-server.sh server.tar`, about ten minutes and 5 GB. Or take `server.tar` of that published release.
   `mkdir package && tar -xf server.tar -C package` gives the program, `package/bin/muselens-ops`.
   When the backups are locked and the settings came from the zip, give it [the recovery
   key](#locking-the-backups) with `recovery-key --enter-file -`.
   Only when PostgreSQL was lost too, use it now for [the database](#a-database-that-is-lost).
5. Install the server. Without `--yes` it only looks: at the settings, the NAS and the schema of the database.

   ```sh
   package/bin/muselens-ops install --home "$home" --package server.tar
   package/bin/muselens-ops install --home "$home" --package server.tar --yes
   ```

   It makes the folders that are missing, starts the server and waits for its answer. When it was
   cut off, do the same again.
6. Install the units as under [Automatic updates](#automatic-updates), from
   `$home/current/systemd`, and look at `backup-copies`: the mark of the second folder is still there.
7. Compare: `muselens server database verify`, then `muselens server archive check --preview`. After a restored
   database the NAS has photos that the records do not know. The check says how many, and without `--preview` it takes them in.

The apps go on by themselves once the server answers under its old address. With the old secrets nobody has to
connect again.

## Tests that are run by hand

`bash ../scripts/check-server.sh` runs all others. This one asks the gateway from real addresses whom it
believes. Run it after a change of the `Caddyfile`:

```sh
docker build --target gateway --tag muselens-core-gateway:test .
MUSELENS_TEST_PROJECT_ROOT=$PWD MUSELENS_TEST_GATEWAY_IMAGE=muselens-core-gateway:test MUSELENS_TEST_EVIDENCE_DIR=$(mktemp -d) \
  cargo test --locked -p muselens-ops --features native-operator-tests --test gateway_contract
```
