# Client API

The native downloader uses the versioned HTTP API at
the home address of the server, for example `http://192.168.0.10:8081/api/v1`. The public administration hostname does not
expose this API. Exact request and response schemas are generated in
[`contracts/server-api-v1.json`](contracts/server-api-v1.json); their checksums
are pinned by [`contracts/manifest.json`](contracts/manifest.json).

## Captions

A computer that writes captions asks for `/api/v1/captions/waiting`, reads the bytes of a
photo from `/api/v1/photos/{id}/file`, claims it for a model and says at the end what became of
it. The types are `muselens_core::contracts::captions`. Check the bytes against the offered
identity before a model sees them, and ask for no person check when `person_checked` is set.
`request` is the number of the owner's request for a caption, so a new one is worth another try.
`captioned` is set for a photo that has a caption and waits for another one.
A claim ends after six minutes, or with `finish`, whatever that says. No call needs an
idempotency key: a claim that was lost runs out, and `finish` may be said again. `503` means that
the server gives out no photos now, before it is updated or while its archive is away. Nothing
here changes a photo, its place, a post or a job of the browser.

## Protocol rules

- Finite profile scope version 1 is negotiated in claim capabilities through
  `profile_scope_contracts: [1]`. A supporting claim returns
  `scope: {version: 1, published_at_or_before: <UTC timestamp>}`, pinned to the
  original campaign creation time. Unsupported clients are rejected before lease
  acquisition. Processing/hash contract versions remain independent.
- Discovery records distinguish `membership_state` values `verified` and
  `unresolved`. A durable `reached_end` checkpoint permits worklist reads and
  verified post sealing before final coverage closes. Worklists include
  `coverage_closed` and `unresolved_count`; unresolved members cannot execute.
  Finish a complete pagination round before changing discovery and restart its
  cursor after coverage updates. Final browser/job sealing requires closed
  coverage. Publications after the pinned cutoff use `outside_window` and are
  excluded from committed frontier anchors.
- Fresh discoveries require explicit `scan.coverage_incomplete` and per-post
  `membership_state`. Omission remains decodable only to reconcile exact immutable
  historical receipts; it cannot authorize a fresh discovery or extended claim.
- Claim capability `resume_discovery_contracts: [1]` enables the optional
  `resume_discovery` field for a reusable same-job checkpoint. Read its fenced
  worklist before further discovery. State `closed` needs no new pass, `finalize`
  supplies the remaining durable pass numbers, reload IDs and next batch
  sequences for ordinary finalization, and `refresh` requires fresh discovery
  after verified work. Send `scan.restart_checkpoint: true` only on the first
  batch of the first fresh pass when refreshing a retained checkpoint. Without
  a checkpoint, use ordinary discovery. Legacy claims omit the new field.
- A true-only `finished` in a worklist row marks a verified post with which the job is
  through, also in an earlier run. An app that goes on counts it at once, and still asks to
  resume it when it comes to it.
- Claim capability `open_list_contracts: [1]` enables `open_list_contract: 1` for the
  claimed run and needs `resume_discovery_contracts`. The app also continues a list that it
  had not read to the end: `resume_discovery` then has the state `refresh` with
  `reached_end: false` and no passes, except for a full rescan. The worklist gives its
  verified posts, which may be opened, saved, skipped and sealed at once. Its unresolved
  posts wait for the end of the list. The list itself stays open, covers no post and cannot
  complete the job until a fresh pass, which begins with `scan.restart_checkpoint: true`,
  reads it from the top. Other clients get no checkpoint of such a list, as before.
  The same run may also read the worklist and work on verified posts between two batches of
  a pass, and then go on with the next batch.
- Claim capability `visit_contracts: [1]` enables `visit_contract: 1` for a claim that
  names a profile (`profile_username`) and gets a job of type `sync`. That job is one
  visit: the server gives its run the `run.post_limit` 50, or the limit that is set when
  that is smaller, which the `configuration` of the answer does not show. It counts the
  posts that the job opened, whatever came of them. Ask to resume each post before opening
  it, in the order of the worklist. For a post that the job leaves to the next one the
  answer is `date_action: "deferred_limit"` with `terminal_for_job: true`. It stays
  closed. When the limit is full, the first such answer leaves every other post of which
  the job has nothing, so an app need not ask for those. What the job has begun it
  finishes. A post that was made after the job began can be answered like that earlier;
  then only others like it are left with it. The job completes as usual, and the next job
  of the profile has the left posts in its worklist. Without the capability, for a run of
  all profiles and for a full rescan the field is absent and the job has no such share.
  See [One visit to a profile](SPECS.md#one-visit-to-a-profile).
- Claim capability `left_list_contracts: [1]` enables `left_list_contract: 1` for a visit
  that owes a complete pass (`bootstrap_status` is not `ready`), with `listed_posts`, how many posts the lists of earlier jobs of the profile showed. Such a job may
  complete with `list_left: true` while its first complete pass (`bootstrap`) is open and every post
  that it knows is settled. The pass stays open and covers nothing. In every other scan mode, or
  without the field, an open list refuses the completion as before.
- Claim capability `ownership_skip_contracts: [1]` enables
  `ownership_skip_contract: 1` for the claimed run. Use `ownership_skips: true`
  in worklist requests for the exact skip count and rows. A true-only
  `ownership_skip_eligible` flags a pristine unresolved worklist row or a
  pristine executable post in its resume response, and only older apps read it. The
  fenced defer route accepts `ownership/ownership_unverified` for a post that is surely of
  somebody else and returns `ownership_skipped`, also when photos of the post are stored.
  They stay. HTTP 409 `acquisition_skip_pending` means the same as below. A skip
  retains source history and original discovery evidence, and is excluded from
  eligible-set proof and anchor selection. The ordinary deferral response stays `deferred_error`.
- Claim capability `post_skip_contracts: [2,1]` negotiates the highest supported
  `post_skip_contract`; version 1 retains verified-member acquisition skips.
  Send `post_skips: true` on worklist and Resume to receive
  `acquisition_skipped`, paired `skip_stage`/`skip_reason` and the worklist's
  `acquisition_skipped_count`. POST
  `/api/v1/jobs/{job_id}/posts/{shortcode}/skip` is the idempotent `post.skip`
  mutation with the usual lease, paired non-ownership stage/reason and
  `attempts` from 1 through 3. It returns the exact post identity and
  `state: acquisition_skipped`. HTTP 409 `acquisition_skip_pending` means
  accepted work must settle before this post can be skipped. Ordinary legacy
  responses omit these fields. Older clients cannot reclaim a job containing
  acquisition skips. Skips preserve original data and count separately from saved work. Later runs
  inherit a skip, except for the posts that they
  [open again](#skipped-posts).
  Version 2 additionally admits `membership/membership_unverified` or
  `membership/membership_unavailable` only for an exact registered unresolved
  candidate in the owned stable-bottom scan, after a bounded guarded live check.
  Membership evidence remains unresolved and grants no acquisition authority.
  The original registered scope and accepted data stay intact. Supporting later
  runs inherit the exact ignore before acquisition or history promotion. Clients
  without version 2 refuse the incompatible profile/job before acquiring a lease.
  The defer route also takes `membership/membership_unverified`, which older apps
  send for a verified post that opens as somebody else's. It is kept as
  `navigation/navigation_failed`.
- Claim capability `covered_posts_contracts: [1]` enables the optional
  `covered_posts` list for the claimed run: the shortcodes seen by any scan of the
  profile whose coverage closed, newest first, at most 10,000. A skipped post is
  listed. Not listed are a post published after the cutoff of the job that saw it or
  after the end of its date range, and posts before the start of a former date range
  once the start moved back. A post that was not opened yet is listed, because the next
  job takes it over.
  Use the list for `covered` in `muselens_core::coverage::next_step`; the server
  checks a head scan that closes before the end of the profile with the same
  function. For these runs `head_sync.bootstrap_status` is `ready` only while no
  complete pass is owed. Any other value asks for a pass to the end of the profile:
  none closed yet, the start of the date range moved back, or a requested full
  rescan did not close. An interrupted pass leaves it owed, a post limit does not. It is never
  `ready` for a client that omits the capability: such a client reads the whole
  list. `head_sync.anchors` is always empty.
- Claim capability `known_posts_contracts: [1]` enables the optional `known_posts` list: at
  most 200 shortcodes of the profile, newest first, whether or not a scan of them closed.
  It may be empty. A post is listed when a photo of it is stored, or when a scan verified it as a member of the
  profile and no job found it to be somebody else's or could not open it. The list only
  serves to see that the name of the profile did not go to somebody else: a profile that
  shows none of these posts is asked about before anything of it is sent or saved. It says
  nothing about where a scan may stop.
- Send the home address as `Host` (for example `192.168.0.10:8081`) and JSON as `application/json` except for upload
  content. Unknown JSON fields and duplicate object keys are rejected.
- A computer is connected with the server's home address alone: `POST /api/v1/connections`
  (`ConnectionAsk`, answered by `ConnectionReply`), asked again until the owner has accepted
  the six digits that both show, or the request ended. The key that the request was made with
  is then its agent token (`iga2.…`).
- Instead, the server makes a connection code such as `http://192.168.0.10:8081#igenroll1.…`: the
  home address, then the one-time secret. The app connects to that address, keeps it in its
  private enrollment file and sends only the secret.
- Enrollment presents a one-time `enrollment_code`. Every subsequent client
  request uses `Authorization: Bearer <agent token>`; the token's embedded agent
  identity must match any agent identity in the route.
- An agent may send `X-MuseLens-Profile-Folders: 1` on the profiles GET to
  request the optional `folder` label. It is the validated configured folder
  component. Requests without that header keep the original profile item shape.
  A server that does not support the header returns username-only items.
- Mutations marked **Idempotent** require one canonical UUID in
  `Idempotency-Key`. Repeating the same operation and body returns the stored
  result; reusing a key for different input is rejected. Reconciliation uses its
  request document instead of another idempotency key.
- Lease-bound request documents carry `run_id`, `lease_token`, and
  `fence_generation`. Stale or mismatched leases fail closed.
- JSON bodies and media bodies are bounded independently by
  `MUSELENS_MAX_JSON_BYTES` and `MUSELENS_MAX_UPLOAD_BYTES`. Application and
  gateway limits use the same configuration.
- Responses include `X-Request-Id`: the UUID that the request carried in the same header, or a
  new one. The server logs it as `request_id`, and the app beside what failed. API failures are JSON objects of the form
  `{"code":"bounded_machine_code","message":"bounded safe message"}`. A
  `401` response includes `WWW-Authenticate: Bearer`.
- The compact server gives work only to apps that share the pace of their platform login:
  claim capability `pace_contracts: [1]`. See [Shared pace](#shared-pace).
- Before the compact server gives out a job, it compares the folder of its profile on the
  NAS with the database. Until this check is done, a claim returns 409 `claim_processing`;
  ask again after a few seconds. When the NAS is away, is not the right one or cannot be
  read, nothing changes and a claim returns 409 `claim_archive_unavailable`. When only the
  folder of one profile cannot be read, the claim gives out the next one. A check counts
  for ten minutes. A finished post with a photo that is nowhere on the NAS is on the
  worklist again after the new posts, and Resume gives `redeclare` for the missing slides.
  So is a [skipped post](#skipped-posts). A post that a job took with every slide before it
  ended without success counts as finished and is not on a worklist again.
  The limits are in `crates/core/src/base/limits.rs`.
- On the compact server a job begins when it is given out for the first time. Until then it
  only reserves its profile: it starts with the active configuration, the profile's
  settings and folder, and `scope.published_at_or_before` of that moment. Later claims of
  the same job keep all of them.
- `/healthz` proves the process is running. `/readyz` additionally proves its
  dependencies are ready. `/healthz` also tells the version, build and commit (null when the
  build was not told one) of the running program, the version of its `database` (its schema) and
  its `contract`, `{"number", "accepts_from"}`. `can` lists what it is able to do beside what
  that number means (`core/src/base/features.rs`). An app offers only what it finds there. Versions are only shown to people. Whether an app
  and a server fit is decided by the contract alone: each number has to be at least what the
  other side accepts. An app tells its own in the `capabilities` of a claim. When it is too old,
  the claim returns 409 `client_update_required` and the app goes on getting its update. See
  `VERSIONS.md`.

## Shared pace

All computers share one set of limits, one rest and one wait after a 429, whichever account
of the owner each of them is signed in with: the platform may see that they belong together. Up
to build 203 each account had its own. The server decides with the clock of its database. The limits are at
the top of `crates/core/src/collection/pace.rs`. This only reduces the load on the platform. It never
imitates a person, changes the login or passes a check screen.

- `login` is the number of the signed-in account, never its name. The server stores only
  an HMAC of it, made with the token secret, beside a copy of the counts for an earlier
  server.
- Ask with `wants: "action"` before each post, and with `wants: "list"` before each profile
  and each scroll for more. They have limits of their own. A server up to 0.00.14 refuses
  `list` with `422`; ask it for an `action` instead. Ask with
  `wants: "photos"` when only slides or photos of the open page follow after a rest. Photos
  are not counted, but no wait allows them. `wants: "nothing"` only reports.
- A refusal is a `200` with `granted: false` and `wait`. Ask again after `wait.seconds`,
  measured with a clock that nobody can set. Do not use `wait.until` for that. Without
  `seconds` only the owner ends the wait. The server never answers these routes with `429`.
- Start the action within `use_within_seconds`, measured from sending the question.
  Otherwise ask for a new permit. An unused permit is lost, not given back. In the last ten
  seconds before the rest there is none: the answer is the wait until after it.
- `rest_in_seconds` after sending the question the program stops everything on the platform,
  photos too, until another question was granted.
- Without an answer there is no permit. Repeat the question with the same
  `Idempotency-Key`: it may cost a second permit, but its report counts once.
- `factor` divides the limits. The app multiplies its pause after a failure by it, and above 1 it
  waits longer in lists; the waits between posts and photos do not change (SPECS, "Waits"). It
  already includes `gentler`, so the setting must not lengthen them again.
- `by_hand` counts the owner's own pages and scrolls in the app's browser and `requests`
  what the pages asked for, both since the last question. Send at most 1,000 and 1,000,000
  at once and the remainder with the next question.
- `change` is the number of the last change of the factor. After slow or failed page loads
  (`PageLoads` in the same file) send the `change` they were measured under as
  `sign_since_change`. Several computers then slow the login down once.
- `round` is the number of the last 429. Send the one known when the 429 came with `slow-down`, so one
  429 counts once however many computers met it. Ask with `wants: "nothing"` before the
  owner starts to browse by hand: a 429 reported with an older number is taken for one that
  is already known. Its `retry_after_seconds` counts in any case, at most for seven days.
  Send what is left of it when the message goes out. A new 429 met by hand during a
  wait makes it last at least eight more hours and uses up no resume. `progress` and `progress_since_round` say
  that a post was finished since then, which starts the 8, 16 and 24 hours again.
- After the fourth 429 without progress `wait.reason` is `stopped`. `go-on` needs the
  owner's own choice and does not shorten a wait that the platform asked for.
- Setting the server's clock back moves all waits with it. A clock set forward cannot be
  told from time that passed, so it ends waits early.

## Managing profiles

`/api/v1/profiles` and `/web/v1/profiles` are one set of handlers and types
(`generated/web-v1.ts`). The first takes the agent token, the second the administrator's
session. An agent token opens no other part of the administration. `/api/v1` answers on
the home network only.

- `request_id` in the body takes the place of `Idempotency-Key`.
- `version` is the one the caller saw. A `409` with `code: "profile_changed"` carries the
  present profile, and nothing was changed.
- Archiving keeps every photo, post and history. It is refused with `profile_busy` only
  while a computer works on the profile.
- In a run of all profiles, work that waits for a profile that is paused or archived ends
  (`cancelled`) at the next claim of any app, so the run goes on with the next profile.
  Accepted posts and photos stay. After `resume` or `restore` the next run collects the
  profile, with the posts that were not finished. A run of one profile keeps its job and
  goes on once the profile is back.
- An app names the job it still holds in `capabilities.held_job` of a claim. If that job
  ended, every claim answers `claim_profile_unavailable` until the app has checked the status
  of the job and let it go.
- `priority` is `normal`, `high` or `highest`. A run of all profiles takes the higher
  priority first. Within one priority, profiles that only need new posts come before
  complete passes, and the longest unchecked goes first. The order is fixed when the run
  starts, so a change counts from the next run.

### Skipped posts

`GET /api/v1/profiles/{id}/skipped` lists the posts of a profile without all of their photos
on the NAS, those found last first: those that a run skipped and no run finished since, and finished
ones with a missing photo or one that the owner chose or wants larger. Pass `next_cursor` as `cursor` for more. The browser asks the same
at `/web/v1/profiles/{id}/skipped`.

- `reason` is that of the last skip, or `no_person` when a finished post was opened again and its
  missing photos showed nobody, or `nothing_more` when the post had none for them: its owner had removed them, or they are saved as another photo of the post, `missing_photos` the number of known photos that are not
  on the NAS or wanted larger, and `tries` how often the post was opened in vain since the photo was lost or
  the owner asked again. A run that only inherits a skip is no try.
- `next` says when the post is opened again:

| `next` | When |
|---|---|
| `next_run` | By the next runs: analysis, download, carousel, publication and media failures. A run takes a limited number, first the posts tried least, then the newest |
| `later` | It failed 5 times in 30 days, so it waits until fewer of them are that recent |
| `on_request` | Only when the owner asks or starts a full pass: the profile does not show the post any more (`navigation_failed`), 10 tries failed, or the last try took everything and no photo passed the person check |
| `outside_dates` | Not while its date is outside the dates that are collected now |
| `never` | It was never proven to belong to the profile (`membership_*`) or is of somebody else (`ownership_unverified`) |

`POST /api/v1/profiles/{id}/skipped/retry` with `request_id` and `posts` (the codes, or `[]`
for all that may be opened, except those that were taken completely) starts the count anew.
These posts are opened by the next runs within the same limits. A code that is not in the
list, is `never` or is `outside_dates` gives 409 `post_not_skipped`, and nothing is changed. The answer is the
profile.

With one post and `slide`, its place in the post from 1, the same route is for one photo that
was not saved because nobody was seen in it. The next runs open its post first, within the same
limits, and save the photo whatever the person check says. A photo that was saved and is on the
NAS, that is not known, or whose post is outside the dates gives 409 `photo_not_dropped`.

With `larger` it is for photos that the app saved too small: `{"narrower_than": 1440, "since":
"2026-12-26T00:00:00+09:00"}`, of the `posts` or of all finished ones. Their posts are opened by
the next runs within the same limits. A photo takes the place of the saved one only when it is
wider, and the old file stays on the NAS. A photo that the owner brought or edited is left alone,
and with `[]` every photo is asked for once. Nothing to ask for gives 409 `no_smaller_photo`. A
post leaves the list when a run took what there was, also when nothing was wider.

## Encryption

The home address takes `http` and `https` on the same port, told apart by the first byte. TLS 1.3
only. The certificate is made by the server itself, so its names and its issuer say nothing. A
connected computer finds out as follows whether the key in it is the one of its server:

1. It opens the encrypted connection, remembers the SHA-256 of the public key
   (`SubjectPublicKeyInfo`) as `server`, and sends no credential yet.
2. It sends `POST /api/v1/server-key` with its `agent_id` and a `nonce` of 32 random bytes in hex.
3. The server answers for each key that this computer has now, usually one:
   `HMAC-SHA256(stored, "muselens-server-key-v1" | 0 | agent_id | nonce | server)` in hex. `stored` is the
   hash that the server keeps of the agent token: of the whole token, or of the key alone in `iga2`.
4. When one of them fits, the token goes out, over connections with this key only.

A client that hears no TLS from the server, or `404`, has an earlier server before it, or somebody
who wants to hear its token. It sends nothing more than `GET /healthz`, says `server_too_old`, and asks
again after two minutes. Only when the address is one of its own computer it goes on with `http`. An answer that does not fit is somebody else, and
nothing is sent. Nor is it after any other status, as while the database is away, or without an
answer for this computer: the client passes that on as the reason and asks again the next time. A computer that brings a connection code asks for `agent_id` zero and goes on encrypted
without an answer that fits, so that nobody hears the code who only listens. Neither side keeps anything of this: the key may change, and an app or a server may
go back to an earlier version, without a new connection.

The screens of the server are there with `https` on this port too. A page has the origin
`https://<home address>:<port>`, with the port also when it is 80, and changes from it are taken as
those from the `http` one. Signed in there, the cookie of the session is `Secure`. A
server that does so has the header `X-MuseLens-Screens` on its answer to `/api/v1/server-key`. Without
it the app shows the pages in the browser at the `http` address.

### Connecting with encryption

A computer that is not connected yet cannot have the key of the server vouched for. The owner does
that by comparing the six digits, which depend on this key too:

1. `POST /api/v1/connections/offers`: the server picks a number and shows only
   `sealed = SHA-256("muselens-number-v1" | 0 | offer | number)`. An offer is good once, for two minutes.
2. The computer picks its own number and asks with `number: {offer, number}` in the
   `ConnectionAsk`. The reply carries the number of the server.
3. The computer checks it against `sealed`. Both sides show the first four bytes of
   `SHA-256("muselens-connect-v2" | 0 | request ID | key hash | server | number of the computer | number of the server)`,
   made into six digits as before. `server` is the hash from [Encryption](#encryption).

Asking again with the same body gives the same number. When the server knows neither the request
nor the offer any more, it answers `expired`, and the computer begins anew. A new request without
`number` gives 409 `client_update_required`: its digits would say nothing of the key of the server. A
server without the first route is one from before. On the computer of the app itself the digits are then
those of request ID and key hash alone; elsewhere the app does not ask.

## Routes

All routes except enrollment, `/api/v1/connections` and `/api/v1/server-key` require the agent bearer token.

| Method | Path | Idempotent | Purpose |
|---|---|---:|---|
| `POST` | `/api/v1/agents/enroll` | Yes | Exchange a one-time enrollment code for an agent identity and token. |
| `POST` | `/api/v1/connections` | Yes | A computer asks to be connected, knowing only the address: its own request ID, the SHA-256 of a key that it keeps, and its name. The owner accepts it on the server. Five wait at once, each for ten minutes. |
| `POST` | `/api/v1/server-key` | No | Before a connected computer sends its key: `{agent_id, nonce}`, answered by `{answers}`, which vouch for the key of the encrypted connection. See [Encryption](#encryption). Empty for a computer that is not connected. |
| `POST` | `/api/v1/connections/offers` | No | Before a computer asks, over an encrypted connection: `{offer: {offer, sealed}}`, or `{}` after 30 in ten minutes. See [Connecting with encryption](#connecting-with-encryption). |
| `GET` | `/api/v1/connections/{id}` | No | What the owner answered, for the bearer token `iga2.{id}.{key}`: `waiting`, `accepted` with `agent_id`, `declined`, `expired`, `full` or `refused`. Once accepted the same token is the key of the computer, sent with its `X-Agent-ID`. |
| `DELETE` | `/api/v1/connections/{id}` | Yes | The computer asks no longer, with the same token. Answers like the GET: `expired` once it is gone, or `accepted` when the owner was first. |
| `GET` | `/api/v1/agents/{agent_id}/status` | No | Validate agent connectivity and protocol version. |
| `GET` | `/api/v1/agents/{agent_id}/profiles` | No | Page through eligible profiles with optional configured folder labels. |
| `GET` | `/api/v1/profiles` | No | Page through the managed profiles as the server's own screens show them. |
| `POST` | `/api/v1/profiles` | Yes | Add a profile. |
| `PUT` | `/api/v1/profiles/{id}` | Yes | Change the name or folder of a profile. |
| `POST` | `/api/v1/profiles/{id}/pause` | Yes | Stop collecting a profile. |
| `POST` | `/api/v1/profiles/{id}/resume` | Yes | Collect a paused profile again. |
| `POST` | `/api/v1/profiles/{id}/archive` | Yes | Remove a profile from collection. |
| `POST` | `/api/v1/profiles/{id}/restore` | Yes | Return an archived profile. |
| `POST` | `/api/v1/profiles/{id}/priority` | Yes | Set how early a run of all profiles takes a profile. |
| `GET` | `/api/v1/profiles/{id}/skipped` | No | Page through the skipped posts of a profile and when each is opened again. |
| `POST` | `/api/v1/profiles/{id}/skipped/retry` | Yes | Have skipped posts opened again by the next runs. |
| `POST` | `/api/v1/agents/{agent_id}/heartbeat` | Yes | Record agent version, protocol, and capabilities. |
| `GET` | `/api/v1/computers` | No | What every connected computer does: `own` is the one that asks, `online` whether it asked within two minutes, `waiting` why the shared pace holds it. `work` is what it collects, or had last and has not finished: `post` of `posts` as far as its app said so, and `reason` while it does not go on. `said` is what its app says of itself, and `ordered` what it was asked to do last, for five minutes. |
| `PUT` | `/api/v1/computers/own/name` | Repeatable | Change the `name` of the computer that asks. The answer is the name as the server keeps it. `409` `computer_name_taken` when another computer has it, also one that was disconnected. |
| `POST` | `/api/v1/computers/own/disconnect` | No | Disconnect the computer that asks: its key opens nothing from then on, and its work goes to others. Its sets stay until its owner says what becomes of them. |
| `PUT` | `/api/v1/computers/own/state` | Repeatable | How the work stands at the computer that asks (`stands`), in the `words` of its own screen, and what it `takes` just now: `pause`, `resume` or `update`. `work` is what it has in hand, with the `post` of `posts` that its own screen shows. The other screens show the same, and what the server recorded only without it. Told three times a minute and when it changes, and forgotten after a minute. The answer may have an `order`. It comes again until the app told its end in `ended`, so the app does each `id` once. Only for a server whose `can` has `say_state`. |
| `POST` | `/api/v1/computers/{id}/order` | Yes | Ask another computer for one of the things that it takes, as if somebody pressed it there. No limit and no rest is passed over by it. The answer tells only that it was given on: `ordered` of the list says what became of it, and after 90 seconds without an answer it is `unheard` and not done any more. `409` `computer_away` when nothing was heard of it, `order_not_now` when it does not take it. Kept in memory only. Only with `order_computer` in `can`. |
| `GET` | `/api/v1/captions` | No | How many photos of the library still get a caption, and how many were written today. |
| `GET` | `/api/v1/captions/waiting?before=N` | No | Up to 32 photos that still get a caption, newest first, with numbers below `before`. An empty page is the end. With `asked=true` only those that the owner asked for. A computer does these before all others, and asks for them again between two photos. |
| `POST` | `/api/v1/photos/{id}/caption/claim` | Yes | Claim such a photo for a model, for six minutes. `ticket` is null when another computer has it. |
| `POST` | `/api/v1/photos/{id}/caption/finish` | Yes | Say what became of the claim: a caption, nobody in the photo, or a reason. The same answer comes when it is said again. |
| `GET` | `/api/v1/photo-choice` | No | Whether photos with an uncertain person are saved too, and from which score. |
| `GET` | `/api/v1/settings` | No | The settings of the computer that asks: `computer` and, by name, `value` and `from` (`computer`, `all` or `default`). `muselens_core::app_settings` lists them. |
| `PUT` | `/api/v1/settings` | Yes | Change them for this computer only: by name a `value`, or `null` to follow the value for all computers, and a `request_id` that stays the same when the app repeats a change without an answer. The answer is what then holds, with `refused` for names or values that this server does not know. With `first: true`, sent once by a computer that is newly connected, a value counts only where nothing was ever set for this computer. |
| `GET` | `/api/v1/chosen` | No | The profiles that each computer collects from by itself, in up to `sets` sets with a rhythm of their own: `mine` of the computer that asks (`own` is the first of them, for apps that know only one), and `others`, each with its number (`set`), the rhythm, the day of the next turn (`due_at`, by the clock of the server) and what is `left` of a turn that came. `picked`: what the other computers collect from now because their owner picked it there, and `silent` when nothing was heard of it for two hours. Each set tells when its computer was heard of last (`last_seen`), whether that was three days ago (`silent`), and whether the set can be taken over (`away`). The rules are in `muselens_core::chosen`. `drawn`: the server draws the profiles for the computers now (`POST /api/v1/rota/next`), and no set begins meanwhile. With `begin` of `PUT /api/v1/chosen/now`, `elsewhere` also names what is drawn for another computer, with `drawn`. |
| `PUT` | `/api/v1/chosen` | Yes | All of one set of this computer from now on: `set` (from 1 to `sets`, left out the first one), `profiles` (at most `most`, by their numbers; none ends the set), `every` (`week`, `two_weeks`, `month`) and `take` for those that move here from another set, of whichever computer, or that another computer collects from now. The others that are elsewhere stay there and come back in `elsewhere` with the name of the computer, `own` and `set`; without `set` they are collected there now. |
| `POST` | `/api/v1/chosen/left` | Yes | `set` of another `computer` that is `away` (its app has not run for ten minutes, or it was removed): with `take` it goes on at this computer under the lowest free number, with its rhythm and what is left of its turn, otherwise it ends. Refused with `computer_there` when that app runs, and with `sets_full` when this computer has no number free. |
| `POST` | `/api/v1/chosen/passed` | Yes | `profile` cannot be collected from in the turn of `due_at`, so the turn does not wait for it. |
| `PUT` | `/api/v1/chosen/now` | Yes | `profiles` that this computer still has to collect from because its owner picked them, all of them each time. With `begin` they are picked just now: when another computer has one of them in a set or collects from it, nothing is changed and `elsewhere` tells which. The other computers see them in `picked` until none is left, or for three days after they were said last. |
| `POST` | `/api/v1/rota/next` | No | What this computer collects from now, while the server draws the profiles (`ask_rota` in `can`; `on` false: it does not, and the app collects as before; `drawn` of `GET /api/v1/chosen` says the same to an app that is stopped and must not ask here, as asking holds its five). `turn`: its `number` (counted over all computers, never given twice), `profile`, `username` and `since`; the same number means that the same turn goes on. Without `turn` no profile is free for it now, and it asks again at `again_at`. `five`: its profiles in the order of their turns, with `had`. `ended`: why the turn before this one ended, `rest`, `job`, `unavailable`, `lists` or `away` (the profile is off or deleted, or another computer has it); the same with every answer until the next turn ends. `rests_until`: the end of the long rest of this computer while it rests. `open`: `campaign` and `job` of the collection from the profile of the turn alone that this computer asked for and that is not over; the app goes on with it and does not begin anew. The server sees by itself that the long rest began, or that a job of the profile ended that this computer worked on within the turn; a job that never began, that another computer worked on last or that this computer left in a turn of before ends none. The app tells only what the server cannot know, in `after`: `turn` (the number it was told) and `became`, `unavailable` (private, gone or replaced: the turn is over) or `lists` (the run waits for lists only: the profile comes again behind the others). What is told of another turn than the present one changes nothing, so the same question once more gets the same answer. Fields that this server does not know are passed over. The rules are in `muselens_core::collection::rota`. |
| `GET` | `/api/v1/speed` | No | How fast is collected (`slow`, `normal`, `fast`), what each speed means, what was opened lately, `counted` with what fills the limit of a day now (`since` a time when the owner let it begin anew), and the owner's `hours`: `zone` of the server, `windows` in minutes of the day there, always between 480 and 1320 (08:00 to 22:00), `on`, which is always true as the night is always closed, `free_until` while chosen windows are set aside and the whole day counts, `day_free_until` while the posts of 24 hours are not limited, and `opens_at` only while the computer that asks rests, with its own beginning of the day. `can_begin` only while it waits for nothing but that beginning, so that `begin_now` lets it begin at once. `GET /web/v1/speed` lists such computers in `begin_later`, each with `computer`, `name` and `opens_at`. `posts_limit` which limit `posts_from` stands for (`day`, `day_lowered`, `hours`), none for those of an hour and of three. `refused_until` only while all computers wait because Instagram refused one of them. `developing` only in developer mode: `until`, and `posts_an_hour`; the night stays closed in it. |
| `PUT` | `/api/v1/speed` | Yes | Change one or more of `speed`, `hours` (`on`, and `windows` to change them; what lies outside of 08:00 to 22:00 is cut, and off or nothing left is the whole day; the answer has what counts), `free` (`"once"`, which does nothing at night, `"end"` or `{"until": time}`), `day` (`"end"` or `{"until": time}` within 24 hours), `begin_now` (`"here"` or `{"computer": id}`: that computer begins its day now and not at its own time, on this day only; the night, chosen hours, rests and limits stay, and where it waits for one of those nothing changes) and `count` (`"anew"`: the posts and lists of a day are counted from nothing; the limits of an hour, a wait after a 429 and a lowered limit stay) and `developing` (`"begin"` for two hours or `"end"`; refused with `developing_waits` during a wait after a 429) for all computers, from their next question about the pace on. What is left out stays. |
| `GET` | `/api/v1/photos/sample` | No | Numbers of up to `count` (1 to 3000) kept photos at random. A quarter, when there are enough, are ones in which a person was doubtful. |
| `GET` | `/api/v1/photos/{id}/file` | No | The bytes of a kept photo of at most 20 MB, checked against its hashes. |
| `GET` | `/api/v1/faces` | No | The photo that stands for each profile, the same for every computer: `username`, `photo` and its `sha256`. It is the one in the archive that shows a person the most clearly. A profile without a photo there is left out. |
| `POST` | `/api/v1/faces/pictures` | No | Small pictures of up to 8 `photos`, each a `jpeg` in Base64 whose shorter side has 180 pixels. One that cannot be shown is left out. The app keeps them by their `sha256` and asks only for new ones. |
| `PUT` | `/api/v1/photo-choice` | Yes | Change that for all computers, also while one collects. `any_trace_from` draws another line for `any_trace`, from 0.01 to below `person_from` in steps of 0.001. Work that has begun keeps its choice, and every job that begins later takes the new one. `409` when a profile has a value of its own that does not fit. |
| `GET` | `/api/v1/updates` | No | Whether the server waits to replace itself, and the signed release that apps may install. `X-MuseLens-Version` says which version asks, so that the list of computers is right for one that collects nothing. |
| `GET` | `/api/v1/updates/{build}/{file}` | No | A package of that release, or its rest with `Range: bytes=N-`. |
| `POST` | `/api/v1/idempotency/reconcile` | No | Look up the committed result for an operation, request UUID, and request digest. |
| `POST` | `/api/v1/logs` | No | Hand over up to 1,000 log lines, at most 256 KB together and 7 KB each. The answer says how many were `accepted` and `refused`; a wrong line is refused alone. The server writes them to its own log, with numbers for the names of profiles and posts, and keeps none in the database. `429` and `503` say with `Retry-After` when to come again. A line without an answer may be sent twice and has the same `line_id` then. |
| `POST` | `/api/v1/pace/ask` | Report only | Ask for one action on the platform. |
| `POST` | `/api/v1/pace/slow-down` | Yes | Report that the platform answered with 429. |
| `POST` | `/api/v1/pace/go-on` | Yes | The owner goes on after the last automatic resume. |
| `POST` | `/api/v1/jobs/claim` | Yes | Claim eligible work, or return `204` when none is available. |
| `POST` | `/api/v1/jobs/{job_id}/discoveries` | Yes | Submit an ordered profile-grid discovery batch. |
| `POST` | `/api/v1/jobs/{job_id}/posts/{shortcode}/inspect` | Yes | Record observed post metadata and inspection state. |
| `POST` | `/api/v1/jobs/{job_id}/posts/{shortcode}/resume` | Yes | Read the authoritative per-post resume plan under the current lease. |
| `POST` | `/api/v1/jobs/{job_id}/posts/{shortcode}/seal` | Yes | Close a post only when its observed asset set is complete and consistent. |
| `POST` | `/api/v1/jobs/{job_id}/posts/{shortcode}/skip` | Yes | Record an eligible negotiated post skip with its reason. |
| `POST` | `/api/v1/jobs/{job_id}/posts/{shortcode}/defer` | Yes | Persist a bounded recoverable failure or a negotiated ownership skip. |
| `POST` | `/api/v1/jobs/{job_id}/assets/preflight` | Yes | Resolve an asset identity before analysis or transfer. |
| `POST` | `/api/v1/jobs/{job_id}/processing-upgrade` | Yes | Audited idle transition to the current person-only policy, preserving the same campaign and accepted work. |
| `POST` | `/api/v1/jobs/{job_id}/assets/{asset_id}/analysis` | Yes | Commit the client's validated local processing report. |
| `GET` | `/api/v1/jobs/{job_id}/asset-receipts/{receipt_id}` | No | Read an analysis receipt's durable state. |
| `POST` | `/api/v1/jobs/{job_id}/uploads/init` | Yes | Reserve or replay a content upload. |
| `PUT` | `/api/v1/uploads/{upload_id}/content` | Yes | Stream original bytes into staging and commit their verified identity. |
| `POST` | `/api/v1/jobs/{job_id}/heartbeat` | Yes | Renew the current job lease. |
| `POST` | `/api/v1/jobs/{job_id}/worklist` | No | Read bounded pending work; `Idempotency-Key` is rejected. |
| `GET` | `/api/v1/jobs/{job_id}/status` | No | Read authoritative job progress and terminal state. |
| `POST` | `/api/v1/jobs/{job_id}/complete` | Yes | Complete a job after all server closure guards pass. |
| `POST` | `/api/v1/jobs/{job_id}/fail` | Yes | Settle a nonrecoverable job failure. |
| `POST` | `/api/v1/jobs/{job_id}/release` | Yes | Release a recoverable claim without manufacturing completion. |
| `POST` | `/api/v1/jobs/{job_id}/events` | Yes | Commit a bounded diagnostic event batch; `request_id` must equal the header key. |

Apps never open the photo archive or the database themselves. `/api/v1/photos/{id}/file`
answers with `application/octet-stream`, and with the SHA-256 of the photo in `ETag` and
`X-Content-SHA256`. `404` means that the library has no such photo, or with the code
`photo_changed` that the archive no longer holds it as recorded. `503` means that the
archive cannot be read now.

Upload content additionally requires `X-Job-Id`, `X-Run-Id`, `X-Lease-Token`,
`X-Fence-Generation`, `X-Content-SHA256`, exact `Content-Length`, and the media
`Content-Type`. The server verifies size and SHA-256 while staging; the worker
later verifies SHA-256, SHA-512, and BLAKE3 before deduplication and publication.

The app sends the event `full_pass_below_shown_count` when a bootstrap or full rescan
ended 12 or more posts and at least 2 percent below the number that the profile shows. Its
payload is `{"shown":1000,"found":940,"last_shortcode":"..."}`. It counts only when the
pass of its job closed, because a job can still be interrupted afterwards. A later closed
full pass without the event ended without the gap.

The router in `crates/http/src/api.rs` is the executable route source; the handlers are in the files beside it. Its adjacent
route catalog is a maintained documentation checklist, and the generated schemas
define the payload contract. A change to any of them is a protocol-contract change,
not an undocumented handler addition.

Person-only execution advertises `analysis_policy_contracts` with every policy the app
can carry out, `[2]` up to 0.00.10 and `[2, 3]` after it. Policy 3 also saves uncertain
photos. No job uses it until a configuration of version 5 can be activated. The existing
report/receipt envelope capability remains `client_processing_contracts: [1]`.
An idle `job.processing_upgrade` request binds campaign, prior run, old/new model
and current capabilities. Its acknowledgment binds the unchanged campaign/job,
old/new configuration and policy identities, new policy and affected-job count.
The owning client must reconcile and durably adopt that acknowledgment before
claiming. The operation refuses active or unsettled work and retains historical
reports and exact replay. Recoverable inference uses post defer stage `analysis`,
reason `analysis_failed`; it cannot fabricate a filtered or completed photo.
