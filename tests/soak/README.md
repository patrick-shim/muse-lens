# The whole suite against a made-up Instagram

`run.mjs` starts the real app and engine, the real server image, a disposable PostgreSQL and an
empty archive, and uses them only through `muselens`. Photos come from an Instagram that exists
for this run. Nothing can reach Instagram, the server at home or its archive: the browser finds
every address on this computer, an engine built with `--features soak`
gets photos only from there, and the server is the one that the connection code names.
Such an engine cannot be built for release.

```sh
docker build --target unified -t muselens-soak-server server   # cloud session: bash tests/soak/cloud/server-image.sh
(cd clients/engine && cargo +1.90.0 build --features soak)
(cd server && cargo +1.90.0 build -p muselens-cli)
(cd clients/desktop && npm ci && node scripts/build.mjs --platform mac)
node tests/soak/run.mjs                                    # every scenario once; Linux: xvfb-run -a node …
node tests/soak/run.mjs --minutes 480                      # then on in random order
node tests/soak/run.mjs --scenarios pause --seed 7 --keep  # one of them, and look at what is left
```

On Windows it needs Docker Desktop with Linux containers and Git for Windows, which brings the
shell for `world/server.sh`. The commands are the same without `--platform mac`. Everything it
makes in Docker is named `muselens-soak-…` and goes away with the run. `captions` stays out there
until the Windows app keeps the program that writes captions.

After every scenario `world/books.mjs` compares Instagram, the database and the archive: nothing
may be missing, there twice or changed. A failure prints the logs of the app and the server, and
the seed that repeats the order.

At the end it tells how long the steps of the photos took: `registration` of the hashes with the
server, the `person` check, and the look for the same photo in the `archive`, which only photos
that are kept need. The person check here is a stand-in, so its time says nothing about the real
one. A real app writes the same lines: `muselens app logs`, `Slide 1: time …`.

## A new scenario

One file in `scenarios/`, found by itself:

```js
export const title = 'what happens, in one line';
export async function run({ site, server, app, captions, accounts, account, other, random, tell }) { … }
```

It publishes new posts with `site.open(account, …)`, starts work, breaks something, mends it and
lets the work end. The books are checked for it. What can be broken is in `world/`: a new kind of
trouble is a method or a switch there, not code in the scenario.
