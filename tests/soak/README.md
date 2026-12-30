# The whole suite against a made-up Instagram

`run.mjs` starts the real app and engine, the real server image, a disposable PostgreSQL and an
empty archive, and uses them only through `muselens`. Photos come from an Instagram that exists
for this run. Nothing can reach Instagram, the server at home or its archive: the browser finds
every address on this computer, an engine built with `--features soak`
gets photos only from there, and the server is the one that the connection code names.
Such an engine cannot be built for release. Before anything starts, the engine is asked with
`--soak-site` which Instagram it gets its photos from. Without the right answer the test ends there,
also with the engine of an older version (`--clients`): give that one the same answer first.

```sh
docker build --target unified -t muselens-soak-server server   # cloud session: bash tests/soak/cloud/server-image.sh
(cd clients/engine && cargo +1.90.0 build --features soak)
(cd server && cargo +1.90.0 build -p muselens-cli)
(cd clients/desktop && npm ci && node scripts/build.mjs --platform mac --trial)   # as try-mac.sh names it: 0.00.31 개발
node tests/soak/run.mjs                                    # every scenario once; Linux: xvfb-run -a node …
node tests/soak/run.mjs --minutes 480                      # then on in random order
node tests/soak/run.mjs --scenarios pause --seed 7 --keep  # one of them, and look at what is left
node tests/soak/run.mjs --image OLD                        # this app with the server image of another version
node tests/soak/run.mjs --image OLD --next-image NEW --scenarios updated-server   # and it is updated during a collection
node tests/soak/run.mjs --clients OLD/clients --engine … --muselens …  # and the app of another version with this server
bash tests/soak/mixed.sh --server 203 --app 202            # before putting one into use: this checkout with those in use
```

An image of another version may need another database than this checkout has: `--source OLD` (and
`--next-source NEW`) name the folders of their sources. `mixed.sh` builds both sides and does all of this.

`days` compares what the app holds after one collection and after more of the same size.
`MUSELENS_SOAK_ROUNDS=20 … --scenarios days` does it for hours.

`computer-full` fills the disk that the app is on. It is left out unless `MUSELENS_TEST_BASE` names a folder
on a disk of less than 4 GiB, for example `mount -t tmpfs -o size=1500m,mode=700 tmpfs /root/small`.

`storage-slow` lets the photo storage hang. That takes a privileged container and a loop device of
the computer that runs Docker, so it is left out unless `--privileged` is given. Give it only in a
cloud session, never where Docker runs anything else. All the others run without such rights.

`web-screens` and `trash-for-good` open the screens of the server in a browser and need `npm ci` in
`server/web`.
An `--image` from before 0.00.26 does not lead back to the same view after signing in.

On Windows it needs Docker Desktop with Linux containers and Git for Windows, which brings the
shell for `world/server.sh`. The commands are the same with `--platform windows`. Everything it
makes in Docker is named `muselens-soak-…` and goes away with the run.

After every scenario `world/books.mjs` compares Instagram, the database and the archive: nothing
may be missing, there twice or changed. A failure prints the logs of the app and the server, and
the seed that repeats the order.

At the end it tells how long the steps of the photos took: `registration` of the hashes with the
server, the `person` check, and the look for the same photo in the `archive`, which only photos
that are kept need. The person check here is a stand-in, so its time says nothing about the real
one. A real app writes the same lines: `muselens app logs`, `Slide 1: time …`.

## From nothing to the first photo

`first-photo.mjs` begins where an owner begins: a server that was only just installed, and an app that
knows none. It connects the app by its six digits, looks that the settings of the server are here,
adds a profile, signs in and collects. `first-install.sh` installs that server from its package first:

```sh
bash server/scripts/package-server.sh /root/server.tar
(cd server && cargo +1.90.0 build -p muselens-ops)
xvfb-run -a bash server/tests/first-install.sh server/target/debug/muselens-ops /root/server.tar node tests/soak/first-photo.mjs
```

## A new scenario

One file in `scenarios/`, found by itself:

```js
export const title = 'what happens, in one line';
export async function run({ site, server, app, captions, accounts, account, other, random, tell }) { … }
```

It publishes new posts with `site.open(account, …)`, starts work, breaks something, mends it and
lets the work end. The books are checked for it. What can be broken is in `world/`: a new kind of
trouble is a method or a switch there, not code in the scenario.
