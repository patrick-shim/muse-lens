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
- Claim capability `ownership_skip_contracts: [1]` enables
  `ownership_skip_contract: 1` for the claimed run. Use `ownership_skips: true`
  in worklist requests for the exact skip count and rows. A true-only
  `ownership_skip_eligible` flags a pristine unresolved worklist row or a
  pristine executable post in its resume response. The fenced defer route
  accepts `ownership/ownership_unverified` and returns `ownership_skipped`
  after a healthy exact ownership check. A skip retains source history and
  original discovery evidence, and is excluded from eligible-set proof and
  anchor selection. The ordinary deferral response stays `deferred_error`.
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
- Claim capability `covered_posts_contracts: [1]` enables the optional
  `covered_posts` list for the claimed run: the shortcodes seen by any scan of the
  profile whose coverage closed, newest first, at most 10,000. A skipped post is
  listed. Not listed are a post published after the cutoff of the job that saw it or
  after the end of its date range, a post without a known date that was not opened
  yet, and posts before the start of a former date range once the start moved back.
  A scan whose post limit left out posts adds nothing.
  Use the list for `covered` in `muselens_core::coverage::next_step`; the server
  checks a head scan that closes before the end of the profile with the same
  function. For these runs `head_sync.bootstrap_status` is `ready` only while no
  complete pass is owed. Any other value asks for a pass to the end of the profile:
  none closed yet, the start of the date range moved back, or a requested full
  rescan did not close. An interrupted or limited pass leaves it owed. Other clients
  omit the capability and keep the anchors and the former check.
- Send the home address as `Host` (for example `192.168.0.10:8081`) and JSON as `application/json` except for upload
  content. Unknown JSON fields and duplicate object keys are rejected.
- The screen shows a connection code such as `http://192.168.0.10:8081#igenroll1.…`: the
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
- Responses include `X-Request-Id`. API failures are JSON objects of the form
  `{"code":"bounded_machine_code","message":"bounded safe message"}`. A
  `401` response includes `WWW-Authenticate: Bearer`.
- The compact server gives work only to apps that share the pace of their Instagram login:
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
  The limits are in `crates/core/src/limits.rs`.
- On the compact server a job begins when it is given out for the first time. Until then it
  only reserves its profile: it starts with the active configuration, the profile's
  settings and folder, and `scope.published_at_or_before` of that moment. Later claims of
  the same job keep all of them.
- `/healthz` proves the process is running. `/readyz` additionally proves its
  dependencies are ready. `/healthz` also tells the version, build and commit (null when the
  build was not told one) of the running program. Neither endpoint is an API compatibility contract.

## Shared pace

All computers that are signed in to one Instagram account share its limits, its rest and
its wait after a 429. The server decides with the clock of its database. The limits are at
the top of `crates/core/src/pace.rs`. This only reduces the load on Instagram. It never
imitates a person, changes the login or passes a check screen.

- `login` is the number of the signed-in account, never its name. The server stores only
  an HMAC of it, made with the token secret. With a new secret every login is a new one,
  and its counts and waits are lost.
- Ask with `wants: "action"` before each post, and with `wants: "list"` before each profile
  and each scroll for more. They have limits of their own. A server up to 0.00.14 refuses
  `list` with `422`; ask it for an `action` instead. Ask with
  `wants: "photos"` when only slides or photos of the open page follow after a rest. Photos
  are not counted, but no wait allows them. `wants: "nothing"` only reports.
- A refusal is a `200` with `granted: false` and `wait`. Ask again after `wait.seconds`,
  measured with a clock that nobody can set. Do not use `wait.until` for that. Without
  `seconds` only the owner ends the wait. The server never answers these routes with `429`.
- Start the action within `use_within_seconds`, measured from sending the question.
  Otherwise ask for a new permit. An unused permit is lost, not given back.
- `rest_in_seconds` after sending the question the program stops everything on Instagram,
  photos too, until another question was granted.
- Without an answer there is no permit. Repeat the question with the same
  `Idempotency-Key`: it may cost a second permit, but its report counts once.
- Multiply the app's own waits by `factor`. It already includes `gentler`, so the setting
  must not lengthen them again.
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
  owner's own choice and does not shorten a wait that Instagram asked for.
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
ones with a missing photo. Pass `next_cursor` as `cursor` for more. The browser asks the same
at `/web/v1/profiles/{id}/skipped`.

- `reason` is that of the last skip, `missing_photos` the number of known photos that are not
  on the NAS, and `tries` how often the post was opened in vain since the photo was lost or
  the owner asked again. A run that only inherits a skip is no try.
- `next` says when the post is opened again:

| `next` | When |
|---|---|
| `next_run` | By the next runs: analysis, download, carousel, publication and media failures. A run takes a limited number, first the posts tried least, then the newest |
| `later` | It failed 5 times in 30 days, so it waits until fewer of them are that recent |
| `on_request` | Only when the owner asks or starts a full pass: the profile does not show the post any more (`navigation_failed`), 10 tries failed, or the last try took everything and no photo passed the person check |
| `outside_dates` | Not while its date is outside the dates that are collected now |
| `never` | It was never proven to belong to the profile (`membership_*`, `ownership_unverified`) |

`POST /api/v1/profiles/{id}/skipped/retry` with `request_id` and `posts` (the codes, or `[]`
for all that may be opened, except those that were taken completely) starts the count anew.
These posts are opened by the next runs within the same limits. A code that is not in the
list, is `never` or is `outside_dates` gives 409 `post_not_skipped`, and nothing is changed. The answer is the
profile.

## Routes

All routes except enrollment require the agent bearer token.

| Method | Path | Idempotent | Purpose |
|---|---|---:|---|
| `POST` | `/api/v1/agents/enroll` | Yes | Exchange a one-time enrollment code for an agent identity and token. |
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
| `GET` | `/api/v1/captions` | No | How many photos of the library still get a caption, and how many were written today. |
| `GET` | `/api/v1/captions/waiting?before=N` | No | Up to 32 photos that still get a caption, newest first, with numbers below `before`. An empty page is the end. |
| `POST` | `/api/v1/photos/{id}/caption/claim` | Yes | Claim such a photo for a model, for six minutes. `ticket` is null when another computer has it. |
| `POST` | `/api/v1/photos/{id}/caption/finish` | Yes | Say what became of the claim: a caption, nobody in the photo, or a reason. The same answer comes when it is said again. |
| `GET` | `/api/v1/photo-choice` | No | Whether photos with an uncertain person are saved too, and from which score. |
| `GET` | `/api/v1/speed` | No | How fast is collected (`slow`, `normal`, `fast`), what each speed means, and what each login opened lately. |
| `PUT` | `/api/v1/speed` | Yes | Change it for all computers, from their next question about the pace on. |
| `GET` | `/api/v1/photos/sample` | No | Numbers of up to `count` (1 to 3000) kept photos at random. A quarter, when there are enough, are ones in which a person was doubtful. |
| `GET` | `/api/v1/photos/{id}/file` | No | The bytes of a kept photo of at most 20 MB, checked against its hashes. |
| `PUT` | `/api/v1/photo-choice` | Yes | Change that for all computers, also while one collects. `any_trace_from` draws another line for `any_trace`, from 0.01 to below `person_from` in steps of 0.001. Work that has begun keeps its choice, and every job that begins later takes the new one. `409` when a profile has a value of its own that does not fit. |
| `GET` | `/api/v1/updates` | No | Whether the server waits to replace itself, and the signed release that apps may install. |
| `GET` | `/api/v1/updates/{build}/{file}` | No | A package of that release, or its rest with `Range: bytes=N-`. |
| `POST` | `/api/v1/idempotency/reconcile` | No | Look up the committed result for an operation, request UUID, and request digest. |
| `POST` | `/api/v1/pace/ask` | Report only | Ask for one action on Instagram. |
| `POST` | `/api/v1/pace/slow-down` | Yes | Report that Instagram answered with 429. |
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

The router in `crates/http/src/api.rs` is the executable route source. Its adjacent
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
