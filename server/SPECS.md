# MuseLens specification

This is the locked requirements baseline for the whole suite: the server, the
desktop apps, the database and the photo archive. Change it only for a feature,
scope, architecture or behavior change that the owner authorized. Defects belong in
BUGS.md and current status belongs in README.md and operations. Read it before
implementation and never turn it into a history log. Where a component
specification disagrees with this document, this document wins.

The deployed baseline is version 0.00.10. Rules marked **target** are not
in that release. A mark on a heading covers its whole section. The delivery order below
states when each arrives. Unmarked rules describe behavior that exists and must be kept.

## Objective

Collect every photo of a person from the profiles the owner selected on a well-known social platform, keep
the originals unchanged on the owner's NAS, describe them with captions, and let the
owner see and correct the result easily.

Every collected account is public and has given consent. Collection uses a real
browser engine and the owner's own signed-in session. The official API and
Instaloader were tried and rejected and must not return. Never add fingerprint
forgery, imitation of human behavior or a bypass of any check of the platform.

### Rules that decide every other question

1. **The NAS is the only original.** The database is made to agree with it: the same
   photos, the same paths, the same bytes. The owner may add, move, edit or delete
   files on the NAS at any time without MuseLens, and MuseLens follows.
2. **MuseLens never destroys a photo by itself.** It adds photos, renames one in the
   single case below, and moves one to the trash only when the owner says so.
3. **Easy, comfortable, safe.** Ask the owner only what only the owner can decide.
   Anything else is automatic, with a tested default. A step that the owner must
   prepare in advance, a second password or a setting that needs an explanation is a
   design defect.
4. **An interruption is normal.** Power loss, a closed lid, a lost NAS mount or a
   repeated request must leave a state that finishes by itself later.
5. **Unknown is not zero and not a failure.** Say what is not known.

The owner's whole setup is: install the app, press Connect, press Accept on the
server page, sign in to the social platform and choose profiles.

## Components and structure

| Component | Owns |
|---|---|
| Desktop app (macOS, Windows, Linux) | Sign-in and browsing on the social platform, unchanged download, person check of downloads, first hashes, upload, captions for its own downloads, its recovery journal |
| Server | Profiles, scheduling, rules shared by several computers, exact deduplication, names, every write to the NAS, and as **target** the scanner, duplicate finder, new gallery and captions for photos the owner added |
| PostgreSQL 18 | Identities, metadata, history and work state. No photo bytes |
| NAS (Synology) | The photos |

Cookies and sessions of the platform never leave the app. On macOS the app keeps them as files
that only the owner's account can read, without a keychain key, because macOS would ask for
the computer's password after every update (**target**). Apps never write to the NAS and
never open the database.

Everything is Rust except the screens, which are web (React). The apps keep Electron
and its Chromium. Tools are Rust too, including temporary ones. The person detector is
called through a Rust interface, whatever language its runtime uses.

Strict layers, checked by the build (**target**):

- `core`: domain types, decisions and the traits that describe capabilities. No SQL,
  HTTP, files, clock or framework.
- Adapters: `postgres`, `media` (files, formats, archive writer), `http`, `ops`, and in
  the apps the browser, the operating system store and the detector. An adapter
  implements traits from `core` and never calls another adapter directly.
- Composition: each program wires adapters to `core` at startup.

Rust has no class inheritance. Shared behavior comes from traits with default methods
and from composition. A rule has one implementation: macOS, Windows and Linux use one
engine crate, and the app and the server use one crate for caption routing, names and
paths. Platform code holds only what differs between platforms. Validate at the edge
once and pass typed values inward. Avoid broad service objects and invalid states.
Wire types are Rust types. The JSON schemas and TypeScript types are generated from
them, and a difference fails the build.

Client source is `../clients/`, server source is `server/`. The
home address (`MUSELENS_BIND_ADDRESS`, API under `/api/v1`), the outside address
(`MUSELENS_ADMIN_FQDN`) and every other fact about one installation are settings of that
installation. No address, account or computer name of an installation is written in the
code or in these documents; examples use `192.168.0.x` and `example.com`. The external
reverse proxy belongs to the owner.

## Where each screen can be opened

| Address | Reachable from | Opens |
|---|---|---|
| Home | Home network and VPN | Everything: gallery, trash, duplicates, scanner, captions, settings and connections |
| Outside, as installed | Whoever the owner's proxy lets in | Sign-in, profile management, progress |
| Outside, with `MUSELENS_ADMIN_OPENS_ALL=yes` | The same | Every screen that the home address opens, but not `/api/v1` |

The address decides, never a guess about where the visitor is. The two addresses are
served by two separate routers built from named handlers, so a new screen
is closed outside until someone adds it there. The home router refuses requests that
arrive through the outside proxy, whatever host name they carry.

The gallery, its thumbnails and its originals are home only, unless the owner says otherwise with
`MUSELENS_ADMIN_OPENS_ALL`. That is for an address which only the home network and a VPN reach. The apps
never use the outside address, so `/api/v1` stays closed there.

All screens share one frame with one menu: collections, profiles, gallery, cleanup, computers and settings, and
the records behind them. The menu names only what this address opens. The addresses of the earlier admin
pages lead to the screen that has taken over. Signing in, setting up the database and waiting for it look
like the screens.

Outside, the owner can add, edit, pause and archive a profile and see what is running,
what is waiting and why, and today's counts. A profile added from the phone says when
it takes effect: with the next collection that an app starts. Photos never appear in
the progress screen.

Apps open every screen at the home address, the one in their enrollment, in a window of their
own. When that address cannot be reached, the app says that the server is reached at home or
over the VPN. A page that was open comes back by itself with the server.

### Encryption at home

The program that the apps talk to opens the one published port. It ends the encryption and hands
on to the gateway inside the container, with the address of the visitor in the PROXY protocol. The
gateway believes that only from the container itself.

- `http` and `https` share the port, so no address, firewall rule or enrollment changes, and
  neither side has to be updated first.
- The server makes its key once, in the folder that the database settings lie in, and never replaces
  one that it cannot read. Without a usable key it says `server_key_unusable` in its logs and goes on
  with one that it does not keep.
- An app sends its own key only after the server vouched for the key of the connection with what
  both know already. [API.md](API.md#encryption) has the steps. To another computer nothing but the
  question for the version goes without encryption: a server that cannot encrypt has to be updated
  first (`server_too_old`). Only an address of the same computer, such as `127.0.0.1`, works either way.
- The app shows the screens of the server over the encrypted connection. Each time it opens them the
  server vouches for its key anew, and the window takes this key only. It never goes on without
  encryption because of an error; only a server whose pages take no sign-in there (0.00.60 and
  0.00.61) opens in the browser, also when it came back because its update failed. The pages get
  nothing of the app or the computer, and lead to no other address.
- Browsers use the owner's domain, whose proxy has a certificate that they know.

## Connecting a computer (target)

There is no code to create in advance.

1. The app creates a random 256-bit key in the operating system's protected store and
   sends a request with its own request ID, computer name, system, version, supported
   features and only the SHA-256 of the key.
2. The app and the server page show the same six-digit number. Each computes it from
   the request ID, the key hash, the key of the encrypted connection and a number that each side
   picked. With these, somebody between the two makes the digits differ. An earlier app or server
   has only the first two.
3. The owner compares the numbers and presses Accept or Decline on the home address.
4. The app is asking every two seconds and starts working. The key was never in a reply,
   so a lost reply needs no repair.

- A request lives 10 minutes. The app offers Ask again after that. Closing and opening
  the app continues the same request.
- Repeating a request or pressing Accept twice gives one computer. An expired or
  declined request can never be accepted.
- The home page shows waiting requests on every screen. Name, system and time are shown
  as untrusted text: at most 64 characters, no control or direction characters.
- If the name matches a computer that was connected before, ask one question: is this
  the same computer? Yes continues it with its unfinished work and ends the old key.
  No adds a number to the name.
- At most five requests wait at once. A request body is at most
  8 KiB and is refused by size before it is parsed. A finished request leaves no row
  except the connection itself.
- Disconnect ends the key at once. The same confirmation says that its unfinished jobs are
  closed, so the profiles are free for another computer. Accepted photos stay.
- Computers connected before this feature stay connected. The old code screen and the
  old enrollment route disappear in the release that brings this feature.

The app is built with the home address. A different address is an advanced setting. When
the server cannot be reached, the app says so, keeps the request and tries again. It does
not ask the owner to check settings first.

Two routes carry this. `POST /api/v1/connections` takes the request ID, key hash, name,
system, version, protocol and capabilities. `GET /api/v1/connections/{id}` takes the key as
bearer and answers waiting, accepted with the computer ID, declined or expired. After
acceptance the app signs every call with `iga2.{request ID}.{key}`. Older `iga1` keys keep
working. [API.md](API.md#connecting-with-encryption) has how the six digits come about. A server that
encrypts takes no new request from an app that cannot, and tells it to update itself. Only without
encryption, on one computer, they are the first four bytes of
SHA-256(`muselens-connect-v1` | 0 | request ID bytes | key hash bytes), read as a big-endian
number modulo 1,000,000 and padded with zeros.

## Photos, names and paths

A photo is its bytes. Its identity is the size with SHA-256, SHA-512 and BLAKE3. One
photo can be in several places and belong to several posts. pHash, dHash and aHash say
only that two photos look alike. They never decide identity, reuse, a refusal or a
deletion.

A place is a storage root ID and a relative path with `/`. It keeps its ID when the file
is renamed, moved or sent to the trash, so posts, receipts and later checks follow it.
Its former paths are in history. A place never changes its photo: other bytes at the same
path are another place. A check of an old job reads the present path of the
place. Never store or send a computer's absolute path as a location. Each computer joins
its own mount point. Keep the exact spelling found on the NAS, in any language. Two
names collide when they are equal after Unicode normalization (NFC) and case folding,
because macOS and Windows cannot hold both. That comparison only detects collisions. It
never proves that two files are the same and never causes a rename. New folder and file
names use only characters and names that Windows, macOS and Linux all accept.

If the NAS already holds two names that collide, register the first, record the other
as conflicting, show both and continue with the rest.

### Standard name

New photos are named `date_account_postcode_number.ext`, for example
`2026-02-22_sample.account_AbCdEfGh123_07.jpg`: the publication date in the recorded
publication time zone (the UTC date it was first seen when the publication date is
unknown), the account name at collection, the post code with its exact
case, the slide number with at least two digits, and the lower-case extension of the
actual format. They go to the folder set for the profile. A later change of the account
name renames nothing.

If that name is taken by different bytes, add `-2`, `-3` and so on before the
extension. Never overwrite.

### When the same photo is already on the NAS (target)

A collected photo with exactly the same bytes as a file on the NAS is not stored
again. The post is linked to the existing photo. If none of its places has a standard
name, one place is renamed to the standard name of this post:

- in the folder where it is, even when that folder belongs to someone else;
- the place in the profile's own folder if there is one, otherwise the oldest place;
- only when a newly collected slide is linked to that photo for the first time;
- only after size and all three hashes were checked again on the file itself.

If a place already has a standard name, the first one stays. Keep the original name in
history. Never rename existing photos in bulk, and never rename again a photo that the
owner renamed later, which means that it had a standard name before and has none now. A
place whose name collides with another one is linked but not renamed. Never read an
identity out of a file name.

### When the same photo is not on the NAS (target)

It is stored. Only the file decides, not what the database remembers and not why the file
is gone. A photo that the owner deleted or moved out of the library is therefore stored
again when a collection meets it. A photo that is only in the trash is not on the NAS for
this rule. The person check, the names and the rule for the same photo above stay as they
are.

- A finished post whose photo is missing is opened again by itself. See
  [The NAS and the database before a collection](#the-nas-and-the-database-before-a-collection-target).
- The same bytes are the same photo as before, with its captions and posts, in a new place.
  If the old record has no SHA-512, size, SHA-256 and BLAKE3 decide.
- A slide keeps the photo it is linked to while that photo is on the NAS. If other bytes
  arrive for it meanwhile, they are stored beside it with `-2`. If its photo is not on the
  NAS and other bytes are stored, the slide is linked to the new photo and the old link
  stays in history. Links of other posts do not change.
- The gallery lists photos that had a place and have none now. The list only informs and
  never changes what is collected. A file that reappears is simply present again.

### The NAS and the database before a collection (target)

The owner may have deleted, moved or added files since the last run. When the collection
of a profile starts, the server first compares the profile's folder with the database in
both directions. Every save still checks the file itself afterwards.

| Found | Done |
|---|---|
| In the database, not on the NAS | Look for the photo in the rest of the library, among files of the same size that are not registered, by their hashes. Found there, it is a move. Otherwise mark it as missing |
| On the NAS, not in the database | Read the file and register it |
| Both, but size or time differ | Read the file. Other bytes follow the rules of the [scanner](#scanner-target) |

- Change nothing and do not start when the sentinel is missing or the folder cannot be
  read, and say why. A folder that is gone while the sentinel is there and its parent can
  be read was deleted or moved.
- The check has a time limit. When it ends before the search did, call nothing missing and
  open no post again for it. The next check looks again.
- This check never deletes a record and asks no question. A file that returns is present
  again. It uses the same comparison and registration code as the scanner.
- A finished post with a missing photo is opened again, only that post and only for the
  missing slides, without scrolling the profile. This also holds for photos recorded as
  missing earlier and for one that is only in the trash. A photo that was left out because
  it shows no person is not missing. A photo without a post cannot be downloaded and stays
  on the list.
- A photo that comes again passes the present person check like a new one. That it was
  saved before does not count. When it is left out, the slide keeps its state and its post
  is not opened again for it in the next run.
- New posts come first. Posts that were opened again follow within the shared pace, a
  limited number in one run, so that many missing photos neither block new posts nor load
  the account.
- A new post that three runs left for later, the first of them a day ago or more, is skipped
  with the last reason, so that its job can end. A run that ended at the limit for lists says
  nothing about the post and does not count.
- A post that a run skipped is opened again by the same rule and within the same limits. A
  download, analysis, publication, media or carousel failure may pass, so the next runs try
  again, also for skips recorded earlier. After 5 tries in 30 days the post rests, and after
  10 tries it waits for the owner.
- When the platform no longer has the post, record that and do not open it again in every run.
  A full pass that the owner starts tries once more, and so do the next runs when the owner
  asks for the post. A post that was never proven to belong to the profile is not opened
  again. Neither is one of somebody else, and the owner cannot ask for it or for a photo
  of it. A post outside the date range waits until the range includes it. A video is no
  reason: a post is finished once its photos are.
- A post that was opened again and fails for now does not hold its job. When the job goes on, a
  skipped one is skipped again. A finished one stays finished with its photo missing once three
  runs of the job tried it. That counts as a try, and the next job tries again. A photo that a
  run had named and whose bytes never came holds the job no longer then.
- The owner sees these posts, the reason and when each is opened again, and can ask for
  them, on the command line of the server and of the app. One query on the server decides
  for every computer.
- A post that was taken with every slide is finished, also when its job was cancelled or
  failed on another post. Its page is not opened again.

## Changing files on the NAS (target)

One writer on the server performs every publication, rename, move to the trash and
restore, one at a time. The same lock covers all of them.

1. Check the NAS sentinel and mount. Commit the intent with photo, source and target.
2. Move the source into `.muselens-work` on the same volume, under the operation ID.
   Nothing ever cleans this folder by age. The upload folder `.instagram-tmp` is separate.
3. Check there that it is the expected photo.
4. Link the target name without replacing anything, then drop the working name.
5. Commit the new place and the history, and close the intent.

- After a crash, finish or undo from the intent and the files. Repeating a step is safe.
- If the bytes are not the expected ones, put the file back and stop that operation.
- If the target name was taken meanwhile, return the file to its old name. If that name
  is taken too, keep the photo beside it with `-2`. Nothing is overwritten and nothing
  stays in the working folder.
- Deleting for good takes only what is in the trash. It goes through steps 1 to 3, reads the
  held file once more and drops the working name instead of step 4. Any other file that was
  found under the name goes back. The record, the caption and the history stay.
- A plain rename that can replace a file is not allowed on any path.
- A name is occupied when a file is there now, an open intent holds it or a place that has
  not ended is registered there, also when its file is missing. The place that is being
  moved never occupies its own name. When a photo is stored again under the name of its
  own missing place, write the file there and keep that place, which clears its absence
  and its question. Never treat a name as already there without a file. A name used in
  the past is free. Replace the historic reservation rule, which blocks a folder and a
  name forever after a rename.
- While the NAS is away, intents wait. Never write to a folder without the sentinel.

Publication keeps its own proof rules in the later sections.

## Scanner (target)

The scanner makes the database agree with the NAS. It reads the NAS and never changes
it. It works in batches and does not depend on file notifications.

| Run | Default | Work |
|---|---|---|
| Quick | Every hour | List all files and process those whose path, size or time changed |
| Full | Daily 03:00 | Also hash every file, in portions if one night is not enough |
| Now | Button | Quick run |

The owner can change times, pause and see the last result, the next run and the last
complete full check. A run missed while the server was off happens once after start.
Runs do not overlap, and the scanner yields to collection.

| On the NAS | In the database |
|---|---|
| New file | Register the photo or add a place to a known photo |
| Renamed or moved | Same photo, new place. Caption and posts stay |
| Deleted | Place is absent. Without another place the photo is removed |
| Edited (the path is the same, the new bytes are unknown and the old bytes are at no new path) | The old place ends. A new place and a new photo, linked to the one it was edited from. See [Edited photos](#edited-photos-target) |
| Names exchanged (each path has the other one's photo) | Two moves, not edits |
| An edited copy that was registered first under another name now has the path, copied or moved there, and the old bytes are at no new path | Edited as well. The old place ends, the known photo gets its place there and is linked to the old one. See [Edited photos](#edited-photos-target) |
| Any other known photo at the path, without an exchange | No edit. The old photo counts as deleted, with two listings and the question. The known photo gets its place when the old one ended |
| Same size and time but different bytes | Report as possibly damaged. Never accept it as an edit |

- After an edit, if the pixel size and all three perceptual hashes are equal, only the file
  information changed: carry the current caption over and mark it as carried over.
  Otherwise offer a caption the owner wrote and treat the photo as one without a caption.
- Register photos the owner added whatever they show. Never delete or move them because
  no person was found.
- Skip `@eaDir`, `#recycle`, `#snapshot`, `._*`, hidden entries, `.instagram-*` and
  `.muselens-trash`. A file that went to the Synology recycle bin was deleted, not moved.
- A file is ready when its size and time stay the same for at least a minute and it
  decodes completely. Otherwise look again in the next run.
- Match moves by bytes before calling anything edited or deleted. If the old bytes are at
  a new path in the same run, the place moved and the file at the old path is a new photo.
  Deleted needs two complete
  listings and a last look at the path when applying.
- A program that needs a file and finds none at its path, while the sentinel is there and
  the folder can be read, records the first of the two absences with the time at which the
  file was last seen. One complete listing that misses it too is then enough. Any other
  error is not an absence.
- A folder that could not be read is unknown, not empty. While there is one, call nothing
  deleted anywhere, because a photo may have been moved into it, and say so on the
  scanner page. All other changes continue. One bad file, link or
  unreadable name goes on a list for the owner and never stops the others.
- Apply small groups. Before applying, compare the row version and the file again and
  leave anything that changed, and any path with an open intent, for the next run.
  Publishing or moving a photo clears an earlier absence.
- Stop and ask one question when the sentinel is missing, when more than 100 photos or
  1 percent disappeared after matching moves, or when a whole profile folder
  disappeared. Apply only the listed photos after Yes. No leaves the database as it is and
  looks again in the next run. All other changes continue meanwhile. An edited file is
  not a disappearance. It needs no question and no second listing.
- A place that was once in a question waits until the owner says Yes to a list with it or
  its photo is found again, there or as a move. An edit at its path ends it as usual. It
  also waits after No and when the reason for the question is gone, for example because
  the owner put one photo back. The question then stays with the places that still wait.
  A later deletion joins the question only when the rules above ask about it as well.
  Places that still wait count for these rules.
- The reasons for a question are judged at the first of the two listings as well. A place
  that was missing when a reason was found belongs to the question from then on, although
  the owner is asked only after the second listing.
- A Yes holds only for the absence it was asked about. It ends for a place when it was
  applied or when the photo is found again. A later absence needs a new question.
- A profile folder has disappeared when photos in it are missing and, after matching
  moves, none is left in it that was registered before the last complete listing that
  found the missing ones. With several listings, the earliest one counts. What came later
  never counts, however often the scanner runs before the owner answers. Otherwise one
  photo that a collection saves after the folder was deleted by mistake would hide the
  loss of all the others.
- A missing photo with another file at its path is no reason for the question about the
  folder. The other missing photos in the folder still are.
- The new place of an edit keeps the time at which the old place was registered. A move
  does not change that time.
- A renamed profile folder is a move. Offer to use the new folder for the profile.
  Do not change the setting without an answer.

The number of supported photo files on the NAS outside the skipped folders equals the
number of present places, minus those that have not ended although their photo is no
longer at their path, also while they wait for an answer or for a name, plus the files without a place that are on the list for the owner or
not ready yet. The scanner page shows this equation and the number of files it looks at
again in the next run. While a folder cannot be read, it says that the count
is not complete instead.

A file whose name is still held by the place of a missing one waits, for example while a
folder cannot be read or a question has no answer or was answered with No. It is on the
list as name still in use, counts as a file without a place and is registered when the
name is free.

### Edited photos (target)

The link between a post and the photo it collected changes only when that photo is not on
the NAS and [other bytes were stored](#when-the-same-photo-is-not-on-the-nas-target).
Which photo the post shows follows from what is on the NAS:

1. the collected photo while it has a place outside the trash;
2. otherwise a photo that was edited from it and has such a place, also through several
   edits. Of all such photos at every depth, the one whose link was recorded last, then
   the higher photo ID;
3. otherwise the post shows the collected photo as removed.

- Editing one of two copies therefore changes no post. The edited file is a photo of its
  own beside the original, and both large views offer the other one. When the last
  unedited copy is deleted or goes to the trash, the posts show the edited photo. When it
  returns, they show the original again. Once the edit is linked, the order of further
  deletions and returns makes no difference.
- While an edited photo stands in for the original, the original is not listed as removed.
  No post is opened again for it, because that would undo the edit. If a collection meets
  the original anyway, it is stored and the posts show it. When both are gone, both are
  listed and the original is missing. A discarded edit is not listed as removed while its
  original is there.
- When it is linked, an edited photo takes over the arrival time and the origin, collected
  or owner, of the photo it was edited from, so that editing old photos does not fill the
  recent lists.
- Only the scanner's two Edited cases make this link. A changed copy saved under a new
  name is a new photo from the owner, until it takes the path of the original.
- A known photo at the path of another one counts as its edited copy only when the owner
  added it, no post is linked to it, it is not yet linked as edited from any photo, and it
  arrived later than the photo whose path it takes. An empty arrival time is earlier than
  any recorded one. Two empty or equal times are not later. Check all this again when
  applying. A caption that the owner wrote for the copy stays current. Any other caption
  of it gives way to one that is carried over by the rule for edits above.
- The old place must still be registered at the path. Whoever sends the original to the
  trash, or deletes it and puts the copy there after the scanner confirmed the deletion,
  deleted it: the original is listed as removed and the copy is a photo of its own.
- An edited photo has exactly one photo it was edited from.
- Decide this in one database view that the gallery, `photo_library`, the removed list and
  duplicates all use, and not in a stored column, so that no change on the NAS can leave
  it out of date.

## Duplicates and trash (target)

A weekly job groups photos. It touches no file.

- Exact copies: the same photo in several places. Suggest the place to keep: standard
  name, then the folder of a linked profile, then the oldest.
- Look-alikes: grouped by perceptual hashes for viewing side by side. Suggest nothing
  and select nothing. Not a duplicate is remembered.

Only the owner sends files to the trash, `.muselens-trash` on the same volume, under the
place ID so that names cannot meet. Before moving an exact copy, lock the photo and
check on the NAS that another place really exists with the same bytes. Two windows must
not be able to remove both copies. Moving the last place is possible only from the photo
itself and says that it is the last one.

The trash keeps files until the owner restores them or deletes them permanently in a
separate confirmation with count and size. Nothing expires. If the owner empties or
takes files out of the trash folder directly, the scanner records it.

## Gallery (target)

- Today, last 7 days and last 30 days in the time zone of the server, people and profiles, posts in
  slide order, all photos, without caption, corrected by me, removed, trash.
- A large view with caption, origin and file facts, and keyboard navigation.
- Search in captions.

Recent lists use the time a photo arrived, kept in its own column and empty for the
collection that existed before. Meeting an old photo again does not make it recent.
Photos added by the owner can be told apart from collected ones.

Pages use a cursor over arrival time and ID, so new arrivals do not shift or repeat
rows. New photos announce themselves. After a lost connection the page asks again.

Thumbnails are 400 px JPEG for lists, made after publication and in the background for
older photos, and 1600 px JPEG for the large view, made when first opened and limited
to 20 GB. They live on the server's local disk, never on the NAS, are named by the
SHA-256 of the original and turned to the recorded orientation. They can be made again at
any time, except for removed photos, whose small one is kept so that the owner can see
what was removed. A full thumbnail disk never blocks saving. A photo that cannot be decoded
within the limits shows a placeholder. There is no Redis. Reconsider only if 95 percent
of real page queries need more than 100 ms or a second server exists.

## Captions

Every caption is kept. Each photo points to its current caption (**target**; 0.00.10
shows the newest).

- **Target:** the owner writes or edits a caption directly. It is saved as a new caption
  and becomes current. If the caption changed since the page was opened, refuse the
  save, keep the typed text and show the newer caption.
- Regenerate makes a new caption at the front of the queue. If the current
  caption came from a model or an import and did not change meanwhile, the result
  becomes current. Otherwise it is offered beside the current one.
- An automatic job never changes a caption written by the owner. It fills only photos
  without any caption.
- **Target:** Undo points back to an earlier caption.

Automatic captions are for photos of people. Downloads were already checked by the app.
For photos the owner added, the server checks for a person only to decide whether an
automatic caption is useful. That result never affects storage. Regenerate needs no
check. Uncertain photos get a caption.

Order of work: Regenerate, new photos, older photos without a caption. A photo has at
most one active caption job. A job whose lease ended cannot finish. A photo stays
available when its caption failed, and a retry is separate. If the photo was removed
meanwhile, drop the job. Apps and the server take jobs from the same queue. Older photos
are done only while no newer work waits. Regenerate that waits for a computer says so and
can be cancelled.

The generated text keeps the training recipe: English, at most 65 CLIP content tokens
for SDXL, no invented trigger. Record provider, model and recipe revision. Reject
incomplete, off-format or refused output. For text the owner writes, show the token
count and never block the save.

### Which computer writes captions

The computers are the ones the owner chose, up to three and the server. They appear by name.

1. The computer that runs the job comes first. For the server that is the server itself.
2. The others follow by measured speed among those that are reachable now.
3. A computer slower than the limit is passed over for the next one.
4. If only the running computer is left, use it even if it is slow, and say so.
   0.00.10 excludes it when a limit was set by hand. That is a defect.
5. If none works, photos are collected, checked and saved as usual. Their captions wait,
   nothing is lost, and the app says which computers failed and why. Look again about once
   a minute and continue the captions by itself when one returns.

The caption program looks for a new photo until 30 seconds after the last one, every 2 seconds, so
its caption begins soon after the photo is in the library. Passes begin at least 3 seconds apart.

A collection never waits for captions. Whether a caption computer answers never decides
whether a collection starts or goes on.

The automatic limit keeps the present rule: this computer is too slow when it needs more
than 1.2 times the time of the fastest other one in a confirmed comparison. Detect the
same computer under different addresses. Measure speed without the owner's
photos. A model that is still loading is slow once, not slow. Choose only a model that
passed the test on that computer, never a changed or unapproved one. Switch only between
photos. A lost answer is resolved before the photo is sent elsewhere. Hosted image
services are off, live in advanced settings, need explicit consent to send photos and
come after all own computers.

## Which photos are saved

The app checks each download for a person with the shared detector.

- A person: save. Uncertain (**target**, policy 3): save too. Uncertain photos are
  ordinary photos without a separate place or a question.
- No person: do not upload.
- Check failed: retry. If the detector works for other photos and this photo decodes
  but still cannot be judged, treat it as uncertain. If the detector itself does not
  work, pause.

Policy 3 (**target**) has two values: from which score a photo is saved and from which
score it is certain. The band between them is uncertain. Policy 2 has one value, 0.4,
and refuses uncertain photos. Release policy 3 only with a lower value chosen on real
photos with the owner. Until then policy 2 stays active.

The owner never sees a score. The setting shows real photos in a row, from clearly a
person to clearly not, and the owner drags the line. Show at once how many recent photos
would change. A change applies to new downloads only.

## Settings and interface (target)

The program works with no setting touched. These six questions exist for an owner who
wants something else. Each has a default, Try it and Back to default:

| Question | Answer | Default |
|---|---|---|
| Which photos should be saved? | Drag a line through example photos | Current behavior |
| Where are captions written? | Choose for me, only this computer, I choose | Choose for me |
| How slow is too slow? | Drag a line over the measured speeds | Automatic |
| How fast should it collect? | Slow, normal, fast, each with the time for 100 posts | Normal |
| In which hours should it collect? | The whole day, or up to six windows between 08:00 and 22:00; set aside until a time or once | The whole day, 08:00 to 22:00 |
| When should the NAS be checked? | Hourly, daily, weekly and a time | Hourly, full check 03:00 |
| Which look do you like? | Light, dark, like the device | Like the device |

Before adding any question, button or message, ask whether the owner has to know it or
do it. If not, decide it in the program. Everything else is chosen by the program.
Numbers, addresses, keys of hosted services and diagnostics are in a closed Advanced
section. There is no JSON editor, caption slot number or second place to enter the same
address. The fast speed is the only thing that collects faster than the normal pace.

Both apps and the server share one set of parts, words and colors. The approved UI
mockups v1 set the look. The interface is pretty, modern, fast, lively, intuitive, easy
and consistent. Motion shows what changed, never delays an action and follows the
system's reduced motion setting. Text is English or, by one setting, Korean, with every technical state explained
as what happened, what the program is doing and what the owner can do, if anything.
Never show a raw code as the message.

## Command line and logs

Binding from 0.00.13, by decision of the owner. Whatever a person can do or see on a screen
of the server or the app, `muselens` can do and show without the screen, and it leaves a
record. This holds for every later feature. A feature without its command is not finished.

- Commands take the way of the screen. `muselens server` uses the same `/web/v1` routes and
  the forms for signing in and the database. `muselens app` hands the running app the same requests as its buttons through
  a private local channel. Rules, limits and texts stay in the server or the app.
- No command skips a request limit, a rest, the protection of the account or a confirmation,
  and none may be added that does.
- [COMMANDS](../COMMANDS.md) says how commands are named and how they answer.
- Answers are for people or, with `--json`, one object a line. Exits are 0 done, 1 refused,
  2 wrong use, 3 not reachable, 4 the owner has to act, 5 the wait ran out. What takes long
  can be waited for or watched.
- Records are JSON Lines with time, what happened, why and how it ended. A source keeps at
  most ten files of 10 MB and 30 days, without passwords, tokens, cookies, connection codes
  or request bodies.
- From 0.00.26 every line has `timestamp`, `level`, `service`, `environment`, `version`,
  `event` and `message`. The server writes to standard output, and the apps send their lines
  to the server, which writes them there too. The central log is only known to the computer
  of the server. Profiles, posts and photos are told by their numbers. When the log cannot
  be written or sent, the work goes on.
- Tests fail when a server route, an app request, a screen or a menu entry has no command.

## Collection behavior shared by all apps

macOS, Windows and Linux behave the same from one engine (**target**; Windows 0.00.10
lacks the paced waits and the post skip agreement).

- Collect only new posts after the first complete pass, with this stop rule. A post is
  *covered* when it was seen in any scan of this profile whose coverage closed, whatever
  became of it: saved, no person, video or skipped. A post published after the cutoff of
  that scan's job, or after the end of a chosen date range, is the exception. The scan did
  not collect it and does not cover it, so the next run finds it as new. A post that a limit
  left unopened is covered all the same, because the next job of the profile takes over every post that
  was seen and is not finished.
  Posts before the start of a date range are covered as long as that start applies. When
  the owner moves the start back or removes it, the posts that now belong to the range are
  no longer covered and a full pass follows. A full pass, for this reason or because the
  owner asked for one, is repeated by the following runs until one has closed at the end
  of the list. Posts that a limit left do not make it owed again. Scroll until at least 24 posts are
  loaded, every pin state is known, and the last 12 posts that are not pinned are all
  covered, with no uncovered post after the first of them, or until the profile ends. Then
  stop. A covered post with unfinished work, also one opened again, stays on its job's work list and is retried
  from there without scrolling to it. When that job was cancelled, the next job of the
  profile takes the unfinished posts over.
- A finished post is not opened to learn its publication date, which the old apps did not
  keep. Nothing of it may be left: each slide is saved, has no person or is a video. It is opened
  when a photo of it is missing on the NAS, and gives the date then, for the file name.
- A post that only the list of the profile leads to waits when no more of the list may be
  read. The app remembers it, so that also a later run opens the other posts first. While the
  wait lasts, a run opens one such post at most, and only after the others.
- Being saved is not enough. An interrupted scan saves the newest posts and leaves a gap
  below them. Its posts become covered only when that scan closes.
- App and server use this one function. It replaces the comparison with at most 36 posts
  of the last scan and the quorum of 6, which skipped posts and short scans can break.
- A post that its account returns from its archive far down the profile is found only by a
  full pass. The owner can start one per profile.
- A page that stops loading is not yet the end of the profile, and a failed request never
  is. If a full pass ends 4 or more posts below the number that the profile shows, open
  the page again once and go down again. Do the same when that number cannot be read and
  12 or more posts were found. Do it also when no request failed, because a request that
  still waits for its answer is not in the count. The same last post twice is the end, when
  no other way down got deeper and no request failed after the page last grew. Go down at
  most 4 times. Otherwise the pass is not complete and the next run looks again. When at most 3 posts can be missing, or the
  number cannot be read and fewer than 12 were found, the same last post twice is enough
  even after a failure, so that one request that always fails does not keep a profile open.
  Only requests for pages and for their data count as failed, also with 429, not those for
  photos or statistics.
- Then the pass is complete, because the shown number can include posts that nobody can
  see. If 12 or more posts and at least 2 percent are missing, it records both numbers.
  The profile then says calmly, for example, 1,000 posts shown, 940 found, and offers a
  full pass. This stays until a later full pass has ended without the gap or at the same
  last post again. It is not an error, stops nothing and is not a notification.
- A scan for new posts that reaches the end of the page without a known post at the end
  checks in the same way when 4 or more posts are missing. If 12 or more and at least 2
  percent are missing, or the profile shows no number, the scan does not close and the
  next run looks again.
- Continue where it stopped: after a restart, on lost network, after sleep.
- After the platform asks to slow down (429), wait 8, 16 and 24 hours and resume by itself,
  at most three times, for a single profile. The waiting time is kept by the server and
  shared by computers that use the same platform login, recognized by a digest that
  cannot be reversed without the server's secret. The server's clock decides. A computer
  that was closed resumes after it opens if the time has passed. Real progress after a
  resume starts the count again.
- A sign-out, a check screen or a restriction is different. Stop, say what the owner has
  to do in the browser, and continue after it was done.

### One visit to a profile

A computer that collects from several profiles opens a share of the posts of one and goes on to the
next, so that the new posts of each are seen at every visit. One visit is one job. What it leaves is
taken over by the next job of the profile, so no post is lost, and none that is finished is opened
for it again.

- An app says with the claim capability `visit_contracts` version 1 that it knows visits. When it also
  names a profile and gets a job of type `sync`, its run has `run.post_limit` 50, or the
  limit that is set when that is smaller, and the answer has `visit_contract: 1`. An app that does not
  say so, a run of all profiles and a full rescan get no share and take everything as before, up
  to a limit that is set.
- `run.post_limit` counts every post that the job opened, whatever came of it: saved, without a
  person, outside of the dates, somebody else's, skipped by this job or failed. An app that is not sure
  yet whether the profile has its name still tells of one or two posts of somebody else only after
  the others, so a job may open so many more. A post that is opened again for a missing photo counts once the job has something of it or gave it up. Not counted are skips of earlier
  jobs, and posts that are known to be outside of the dates without being opened. The limit
  belongs to the job and not to the run, so a visit that was interrupted goes on with the rest of its share.
- A post of which the job has something is always finished, also when the share is used up.
- The app asks to resume a post before it opens it. When the share is used up and the job has nothing of
  the post, the job leaves it: `deferred_limit`, without a date, because its page stays closed. With the
  first such post the job leaves all others of which it has nothing, so an app need not ask for each.
  In a job with a limit a post that was made after the job began, as its code tells, is left in the
  same way at any time, and with it only the others like it.
- A visit does not wait for a long list with nothing else to do. An app that says with the claim
  capability `left_list_contracts` version 1 that it knows this gets `left_list_contract: 1` and
  `listed_posts`, how many posts the lists of this profile's jobs showed until now. When the list of
  the profile was never read to its end, and reading on would mean a wait of over an hour or no day is
  enough for it, the app opens what is known and completes the job with `list_left: true`. A visit that
  found nothing to open still waits, unless no day is enough, so that the list is read some time. The job
  succeeds, and its list stays open: nothing counts as read to the end, so the next visit begins it
  again and takes over every post that is left. A list for new posts and a full rescan are never left,
  and without the capability the job waits as before.
- The job then completes and succeeds as always. The next one takes over every unfinished post, whether
  or not its own reading of the list shows it again.
- A job whose share is used up holds nothing of which it has nothing. A post can come back to it after
  the others were left: a page that failed is tried by the next run, and a run that was cut may have
  found more. So the server leaves such posts again whenever the app asks for a post that was left
  before, and when the job ends. At the end of a job with a limit a post whose page failed, and of
  which the job has nothing, is left as well, whether the share is used up or not. An app that knows
  visits therefore asks for the end although such a page failed. A post with a date, whose photos the job may have, holds its job as before. One that was
  opened again and failed is given up by the job: a skipped one is skipped again, a finished one stays
  finished with its photo missing, and both count the try.
- A full rescan with a limit that is set ends with posts left as well. They have no date yet, and the
  next job takes them.
- An app comes back in the same turn to a profile only while each visit leaves fewer posts than the one
  before. So pages that fail are opened at most twice in a turn and not at every round.
- The posts of every job come in this order, which one function of `core` decides (`collection/visit.rs`):
  1. those that an earlier run of the job began,
  2. the new ones, the newest first: made in the 7 days before the job began, as the code of the post
     tells, or found after the list of the profile was read to its end for the first time,
  3. those that are opened again,
  4. the old ones by chance, in an order that is another one for each job and stays the same within it,
  5. those that an earlier run or job left in vain,
  6. those that were made after the job began. They are for the next one.

  A code that names a time more than a day ahead is not believed. What a run does changes nothing
  in its own order.
- A post that the job has left can still be told to be somebody else's, and is thrown away then.
- A date that an earlier job read from the page is not read there again. When it is outside of the dates that
  apply, the next job notes that without opening the post. Once the dates change, a later job takes it.
- A job that left posts is done, and its profile is not. The turn of a set of chosen profiles goes on
  until a job of each has left none, and until then the profile does not count among those that were
  finished today. The list of the collections says how many posts a job left. The last check of a profile
  is the end of any job that succeeded, because each looks for new posts.

### Protecting the owner's account: the shared pace (target)

The owner signs in with a real, personal account. The app therefore puts little load on
the platform and slows down early. It cannot promise that the platform never limits an
account that is used by a program. The app says so once, before the first collection.

An *action* is one post opened, one profile opened or one scroll that loads more of its
list. Every action needs one permit from the server, which counts for each platform login
over all computers, posts on their own and lists (profiles and scrolls) on their own. A page
loads its list in groups of posts. Scrolling through posts that are loaded already asks
the platform for no further group and is no action. Whenever the list became longer or ended, and
after two uncounted scrolls in any case, the next scroll is an action again.

The owner chooses one of three speeds. The server holds it for all computers, and it counts
from the next action on, also while one collects.

| Limit for one login | Slow | Normal | Fast | Why |
|---|---|---|---|---|
| Posts in an hour | 40 | 60 | 100 | Known from use: more than 200 posts in an hour are followed by a 429, and up to 151 were not enough to avoid one |
| Posts in three hours | 110 | 170 | 250 | Two refusals with a known pace came after 425 and 402 posts in three hours. The most without one are 317. Only two cases, so an estimate |
| Time between two posts | 89 seconds | 59 seconds | 39 seconds | The posts of three hours, spread over the work in them, so that they never end in a long wait |
| Posts in 24 hours | 300 | 500 | 1,000 | The owner chose them. A 429 came mostly after 320 to 1,138 posts in 24 hours, and the best days without one had 508, 506, 426 and 397. Eight hours of collecting give about 280, 440 and 650 |
| Lists in a row, then a rest without one | 42, 10 minutes | 70, 5 minutes | 84, 5 minutes | The owner chose 5 minutes after 1,000 posts. One list shows about 12, an estimate. Slow and fast follow from it |
| Lists in 24 hours | 250 | 400 | 500 | Estimate. They do not follow the posts: one list shows about 12 of them |
| About how long one computer takes for 100 posts | 250 minutes | 185 minutes | 145 minutes | The time between two posts, and the long rest after the first 50 |

- Posts come evenly, so that an hour is not used up in its first minutes and then waited out. After
  a pause, and after posts with many photos, up to five may follow each other at once, or
  what the slow factor leaves of the five. All computers together share this time between two posts.
- **In turn.** Computers that wait for the same post have it in turn: the server keeps it up to ten
  seconds for the one whose last post is the longest ago, and the others come after it. No limit
  changes, and nothing is opened sooner. Without it the computer with the quickest way to the
  server had one post after the other. A computer whose post went to another one says so in its
  window, in the status of the command and in the log, with the time at which it asks again.
- **The long rest.** By decision of the owner, a computer rests for one to two hours after 50 posts.
  They are added up over the profiles, so a few with little new are collected one after the other,
  and only then it rests. The rest is between 65 and 120 minutes long, another length each time, from
  the moment the last post was allowed. No post is opened and no list is read in it, and the photos
  of the last post are still fetched. An hour without a post was such a rest, whatever the reason.
  Each computer rests for itself. The server keeps the count (`slices` in the record of the pace), so
  a new start of the app or of the server changes nothing. A rest that reaches into the night
  is told as the night. One computer gets about 250 posts in a day at normal speed in this way, and
  the limits of a day still hold for all together.
- A list that comes before the rest is over still belongs to the row before it. Posts do
  not count in it, and may be opened during this rest.
- Slow is a slow factor of at least 2, so its lists wait longer too. The table shows its
  limits after the division.
- Normal holds where the owner chose nothing, and a new server begins with it. An update never
  changes the choice, only what it allows.
- The slow factor divides every speed alike. The program says that the platform is more likely to
  refuse requests with fast.
- No speed changes a wait after a 429, the slow factor, the rest or that one profile is
  collected at a time.
- The server keeps the posts and lists of each day, and the most of each in one hour, for 30
  days, to see whether the limits fit. `muselens app speed` shows them.
- **Counts of an earlier server.** Up to 0.00.14 lists were counted among the posts. When
  the server first meets a login without a record of its lists, it keeps as posts what the
  library opened in the last day, by any login, and what the owner opened by hand. The rest
  becomes lists. The sum stays, and so do the waits and the slow factor.

**The day and the night.** By decision of the owner, collecting opens something new only from
08:00 to 22:00, and every night is closed. The server holds this for all computers and reads it
with its own clock in its time zone. Nothing sets the night aside: no stored hours, no hours that
are off or set aside, no developer mode.

- Each computer begins each day at a time of its own between 08:00 and 10:00. The server works it
  out from the number of the computer and the day, so it is the same after a new start and another
  one tomorrow. It is stored nowhere. Every question about the pace is answered with the hours of
  the computer that asks. Where no computer is known, as on the screens of the server, it is told
  from when on the first one may begin.
- The owner may let one computer begin at once ("Start now" in the app and on the settings page of
  the server, `muselens app hours --begin-now`, `muselens server hours --begin-now <computer>`). It
  counts for that computer on that day only, and also after a new start of the server; the next
  day it begins at its own time. What is paused goes on with it. Nothing else is set aside: the
  night, narrower hours that the owner chose, the wait after a 429, every rest and every limit
  stay. At night nothing begins, and the app says why. It is offered only while a computer waits
  for its own beginning (`can_begin`, `begin_later`). It is stored with the owner's hours; a server
  of 0.01.10 that is put back passes it over, and the computer begins at its own time.
- A permit may be used for 30 seconds, so in the last 30 seconds before 22:00 none is given.
- A wait at night names the hours, never the posts of a day, also when the limit of a day holds a
  little beyond the next beginning. While a refusal lasts, that is the reason.

**The owner's hours.** Within the day the owner may choose narrower hours, for example 10 to 13
and 17 to 22. They are a timetable, not a protection: they never allow more than the limits.

- Outside of the hours no post, profile or scroll begins. The open post is finished, and
  checks, uploads and captions go on. The app waits like for a limit and goes on by itself,
  also after sleep or a restart. A wait of any reason that ends outside of them ends when
  they begin the next time.
- Each window may use as much of the posts of 24 hours as its length is of all windows, so
  the first one leaves enough for the others: 200 and 300 of 500 in the example. The limit of
  24 hours holds beside it.
- They can be set aside until a time within two weeks, or once until they begin the next
  time. Then it is collected from 08:00 to 22:00, and the division does not count either. Every
  limit stays. Once does nothing at night.
- A computer whose own beginning is later than a window begins leaves out what is before it. At
  least the last hour of the last window is left to every computer.
- The screens offer nothing at night, and the commands refuse it with a sentence. The server itself
  still takes what an older screen or command sends, keeps what of it lies by day, and answers and
  stores that: off, or hours only at night, become 08:00 to 22:00. Stored hours from before
  count in the same way and are not changed. So an app of 0.01.01 shows what is true, and a server
  of 0.01.01 that is put back keeps to the day when the hours were changed since.
- The owner may also leave the posts of 24 hours unlimited until a time within one day
  (`muselens app speed --no-day-limit-until`). The limits of an hour and of three, the
  rests, the limits of lists and every wait after 429 stay, and a login that is slowed down
  keeps the limit of the day. It ends by itself. What was opened meanwhile counts then: no
  post is opened before fewer than the limit remain in the last 24 hours.
- `muselens app hours` shows and changes them, like the settings of the app.

**Developer mode.** To try things out, the owner may turn it on for two hours, on the settings
screen of the server or with `muselens server dev-mode on`. It holds for all computers together.

- Set aside: the hours that the owner chose within the day, the time between two posts, the limit of 24 hours, the part that chosen profiles
  leave to others, the rest after 50 minutes, the long rest after 50 posts and the rests between rows of lists.
- Kept: the night, in which nothing is opened also then, and each computer's own beginning; 100 posts in an hour, 250 posts in three, also when it is turned on again, and 250 lists
  in an hour at every speed, all divided by the slow factor, and
  every wait after a 429. The lists have a limit of their own then, as only their rests held them.
- A 429 ends it at once. During the wait after one it cannot be turned on (`developing_waits`).
- It ends two hours after it was last turned on, by the clock of the server, also over a new
  start of the server or an app. It is kept in the record of the pace, which an earlier server
  writes without it: after going back to one, it is off. A clock that was set back ends it.
- Everything is counted as always. If more was opened than a day may have, nothing is opened
  afterwards before fewer than the limit remain in the last 24 hours.
- Apps are told the chosen hours and the day as set aside, so an app of before 0.00.98 goes on as well, by day.
  An app that waits for a limit hears of it within a minute or two; one that is in the middle of
  a post or a list sits out a rest of at most ten minutes that it has begun. An app from 0.00.98
  on also ends a rest between two posts early, and shows "Developer mode" on every screen.

| For every speed | | Why |
|---|---|---|
| Work without a pause | 50 minutes, in the last 10 seconds of which no page or scroll begins, then 10 minutes in which the program opens no page, scrolls, changes no slide and fetches no photo. What the open page or the owner does is only counted | Estimate |

For comparison, the public tool instaloader allows itself 200 requests of one kind in 11
minutes. One of our actions can cause several requests, so the values above are lower.
Count the requests that the page itself makes, only their number, and correct the limits
with that later.

- **Waits.** The limits hold how much is asked of the platform, and the owner chose the waits
  between. They are random, and they do not add up: nothing else waits between two photos or two posts.

  | Before | Slow factor 1 | Above 1 |
  |---|---|---|
  | The next post | 1 to 3 seconds | the same |
  | The next slide of the open post; its photo follows at once | 1 to 5 seconds | the same |
  | A profile | 1 to 3 seconds | 1 to 15 seconds |
  | A scroll down a profile's list | none, and 1 to 3 seconds after five | 1 to 15 seconds |

  What was fetched is checked and saved at once, and its caption is written beside that. At the
  end of the loaded posts the app never scrolls on: it waits there until the next ones came, or for
  1 to 10 seconds. Every scroll asks the server first, so none follows a 429. At every pace
  a scroll counts as a list when the page grew by a row of posts since the last one that
  counted, when it stands at the end of the loaded posts, and otherwise after 1,400 pixels or
  eight scrolls. The low sign that more posts are on their way is no row. The same holds while a
  post is looked for in the list. So a profile of 900 posts counts as about 80, and not as 200,
  which a day after a 429 does not have.
- **Slow factor.** The server keeps one factor for each login, from 1 to 8. It
  multiplies the rest between two rows of lists and the pause after something failed, and
  divides the limits and the rows, rounded down. The waits between posts, photos and scrolls do
  not grow with it. It does not change the 50 and 10 minutes or the wait after a 429. It starts at 1,
  also for a login the server sees for the first time. It has a floor below which it does
  not fall: 1 normally, 4 after a 429. The slow speed and the older setting Gentler of an app
  double the result once, still at most 8.
  - Doubled when the median of the last 10 page loads of one computer is more than twice
    its own median of the last 7 days and more than 4 seconds, or when the platform itself
    answered 3 of the 10 with an error. Until a computer has 50 loads, only the 4 seconds
    count. After a change of the factor the 10 start again. A load without any answer is a
    lost network, not a sign.
    Otherwise halved, down to the floor, after 1 hour of work without such a sign.
  - The floor is halved after 7 days with work and without a sign.
  - The owner may take back what is left of an earlier 429 at once
    (`muselens server speed --lift-slowdown`): the factor and its floor become 1. A wait that has
    begun and everything counted stay, and the next 429 slows down as always. An app that waits
    for a limit hears of it only with a faster speed, so choose a slower one two minutes before
    and the wanted one together with it.
  - A `Retry-After` from the platform only ever makes a wait longer.
- **Long lists.** The list of a new profile with more than 144 posts is not read to its end
  before its posts are saved. The app leaves it when it found at least 36 new posts that are two
  thirds of what it saw, so after about 36, 108, 324 and 972 posts, or 300 new ones once a look
  took half of a day's lists. It saves these and begins again at the top. Near the end it goes
  on. While there are 36 or more posts to open, no list is read, also when no more posts may be
  opened. Leaving a list closes nothing: only its end does, so no post below is taken for known.
  A run that is ended meanwhile goes on with the posts that the server has, and then with the
  list. Such a list with 36 or more known posts begins only when it can get to 36 new ones: the
  server tells, to an app that wants nothing, from which times on how many lists may be read
  without a wait of over an hour. Otherwise the job waits for the first time that is enough. When
  none is, it begins at the first that gets three quarters as far as the best one, so that
  others who read a little every day do not put it off for ever. Until then it uses up nothing.
  When it begins, the app says how many lists it needs. Until it got there, left the list, waits
  for over an hour or said nothing for ten minutes, the other computers are told their times
  without these lists, so that two long lists do not cut each other off. This is no limit: no
  list is refused for it, and an app or a server up to 0.00.95 does without.
  A visit first reads the top of a list, about 36 posts, and takes over what earlier ones left.
  Then it knows from `listed_posts` how many lists something new further down needs. It reads on when
  they can be had within an hour. Otherwise it opens the known posts and ends, or waits when there are none, so a list that no day
  is enough for costs a few lists at each visit and not all of a day. The limits stay as they are.
- **Only what is needed.** Open no post that is covered. Never reload a page to learn what
  is already known. Do not start again at the top when progress is saved.
- **One after another.** One profile at a time on each computer, and never two computers on
  one profile. In a new run over all profiles, those that need only new posts come first,
  the longest unchecked one first, and first complete passes come last. The screen shows
  how long a whole round will take.
- **Waiting.** A wait up to 10 minutes keeps the job. Halfway down a profile's list a wait up
  to an hour keeps it too, because the list would begin at its top again; an update
  or a 429 ends that wait. For a longer one, save, give the job back, let the computer sleep
  and continue by itself. Uploads, checks and captions go on.
  The screen says why it waits and until when, and tells the limit of a day from the others.
  A faster speed that the owner chooses meanwhile ends a wait for a limit that it does not
  reach. This wait is not an error or a 429 attempt.
- **What the owner does by hand** in the app's browser is counted and never held back. The
  program cannot see the platform's own app on the phone.
- **Not part of this program:** copying a person's behavior to hide the automation, changing
  the browser's identity, switching platform logins to get around a limit, or getting past
  a check screen. A check screen, a restriction or a sign-out stops the work and tells the
  owner. No setting skips a wait after a 429 or a rest.

### Five profiles for each computer, drawn by the server (target)

From 0.01.06 the server can do it, and it is off until the owner turns it on
(`muselens server rota on`, `POST /web/v1/rota`). The apps follow it from 0.01.07 on. The rules
are in `crates/core/src/collection/rota.rs`, the record is one row of `library.settings`
(`chosen`, `rota`) under the lock of the chosen sets, taken after the lock of the claims.

- **Five at a time.** When a computer asks (`POST /api/v1/rota/next`), the server draws five
  profiles for it from all registered ones that are on and that an app can choose (saved, with a
  folder). The computer collects from them one at a
  time, in a random order. When each had its turn, it gets the next five, without the last five
  unless there are too few others. With few profiles each computer that asks gets its part:
  the profiles divided by the computers, rounded up, at most five. While a computer that asks
  has none, each of the others gives up what is more than its part at its next question: those
  whose turn is still to come and whose work it did not begin.
- **Never at two computers.** No profile is among the five of two computers. A profile whose
  work was begun at another computer and is not over is drawn only for that computer, until it
  was removed, or neither worked on it nor asked the server for its next profile for three
  days. That the app is open is not enough: a computer that is open and stopped keeps nothing
  for ever. The night, a wait of a day after a 429 and a pause of two days are shorter. A job
  that never began is nobody's work.
- **Beside the picks of the owners.** What the owner of another computer picked there to be
  collected from now is not drawn. Who begins a profile himself that is drawn for another
  computer is told so before (`elsewhere` with `drawn`); what he does then all the same wins.
- **Nobody waits for ever.** The profile whose last turn ended longest ago is always among the
  next five. The others are taken at random from those that waited longest, twice as many as
  are needed. A profile that never had a turn waited longest. The time counts from the end
  of the last turn, at whichever computer, not from a whole collection.
- **Nobody is looked at all day long.** A profile that a turn looked through without collecting a
  post or leaving one that it did not come to, or that could not be had, is not drawn
  again for eleven hours. A post that was published after its job had been asked for, as in a
  night over which the job stood, is left to the next job, so its profile does not wait. With few profiles, or when
  all is collected, nothing is free then, and the computers ask again every ten minutes. A job
  that failed before its profile was looked through does not count: the app waits an hour.
- **A turn ends** when the long rest of its computer began since it started and the computer
  worked on its profile within the turn (fifty posts of another profile leave it), when a job of its
  profile ended that this computer worked on within the turn (its browser part, however long
  the server takes for the photos; also one that was running when the turn began, and one that
  the owner cancelled while it was worked on), or when the app says that the profile cannot be
  had: private, gone or replaced. A job that never began, one whose last run was of another
  computer, one that this computer left in a turn of before, and one that was cancelled because
  this computer began the profile anew end no turn. The first two are read
  from the pace and the jobs, so nothing has to be told and nothing is lost with an app that
  broke down. The night, a 429, a sign-in, the network, the disk, a crash, Stop, a closed app and
  a restart of the server end no turn: the same profile goes on, and the place in the five stays.
  The server keeps for three days when a long rest began, also after the next post was opened,
  so an app that was closed all the while still gets another profile.
- **The rota rests and counts nothing.** Fifty posts and the rest are the pace's, added up over
  the profiles. The claim never writes the record, and the pace never reads it.
- **A wait for lists.** When a run ended in a wait for lists only, the app says so, and the
  profile comes again behind the others of these five, without having had its turn. After one
  pass through the others, or when it is the only one left, the turn stays where it is.
- **The same question twice** gets the same answer: each turn has a number, and what an app
  tells counts only for the turn with that number. The numbers are counted over all computers
  and go on after a computer was removed and came back.
- **What the answer tells beside the turn:** why the turn before ended, when to ask again if
  nothing is free, the end of the long rest of this computer while it rests, and the collection
  from the profile of the turn that this computer has open, so that the app goes on with it.
- **Profiles and computers that change.** A profile that is switched off, put away or deleted
  leaves its five at the next question, and one that is added is drawn with the next five. A
  computer that was removed is forgotten. One that did not ask for three days keeps its five,
  but the others may be given them; when it asks again it goes on with those that no other has
  by then, and does not take the others back.
- **With the old ways.** While it is on, a collection from all profiles leaves out the five of
  every computer that still asks, and the chosen sets stay as they are and do not begin, nor
  are they late. Off, everything is as before, and the fives are kept for the next time.
- **A record that cannot be read** stops neither the sets nor a claim: it counts as off, is in
  the log (`rota_unreadable`), and `muselens server rota` says so. Turning it on or off begins
  anew. While it is off a question takes no lock.
- `ask_rota` in `can` of `/healthz` says that the server knows the question; `on` of its answer,
  and `drawn` of `GET /api/v1/chosen` for an app that is stopped and does not ask, say
  whether it draws. Every change of a turn, every draw and the switch are in the log
  (`rota_turn`, `rota_drawn`, `rota_switched`).
- One question reads the few jobs that are active and, of those that ended, only the ones of
  the asking computer's own profiles since its turn began: some 15 ms with 300 profiles and
  100,000 ended jobs. (`library.jobs` has no index that begins with the profile, so that part
  still walks an index of all jobs.)

### Menu bar and notification area (target)

0.00.10 has an icon with a menu on both systems, but it is a colored picture with
technical words. Replace it with what each system's users expect.

| | macOS | Windows | Linux |
|---|---|---|---|
| Icon | One-color template image in the menu bar at 16 and 32 px, without text beside it | Icon in the notification area in every size from 16 to 48 px, readable on light and dark | The desktop's indicator |
| Click | Opens the menu | Left opens the window, right opens the menu | Opens the menu |
| Also shown | Progress on the Dock icon | Progress on the taskbar button | - |
| Window closed | The Dock icon stays and opens it again | A second start opens the same window | Without an indicator, closing only minimizes |

- The icon has four forms that differ in shape and not only in color: nothing to do,
  working, waiting or paused, needs you. No blinking. With reduced motion nothing moves.
- The menu has at most eight entries: one sentence about the present state, for example
  the profile with 12 of 40 photos or the time when it continues; Open MuseLens; Pause or
  Continue, whichever applies; Collect new photos (all active profiles) when nothing runs; Gallery; Settings;
  Quit. Cancel automatic continuation appears only during such a wait. The entries work
  while the window is hidden and never bring it forward, except Open and Settings.
- Quit during work stops safely without a question. Closing the window is not Quit.
- System notifications only when the owner has to do something and when a run that took
  longer than 10 minutes has ended, and once when the window is closed for the first time. None of them shows a photo.
  Several profiles in turn are one run.
- Update the state at most once a second, and keep an open menu from changing its order.

### Hidden window, locked screen and sleep

Scrolling, downloads, the person check, uploads and captions do not depend on a visible
window or on an unlocked screen.

| Situation | macOS, Windows and Linux |
|---|---|
| Minimized, covered, in the background, on another desktop | Everything continues at the same pace |
| Window closed | Only hides. Work continues, and the menu bar or tray shows it. The first time, the app says so (**target**) |
| Screen locked or turned off | Everything continues while the computer is awake |
| Nobody uses the computer while work runs (**target** for every kind of work) | The app prevents automatic sleep. The screen may turn off |
| No work, paused, or waiting after a 429 | The computer may sleep. The app does not keep it awake for hours of waiting |
| Lid closed, Sleep chosen, battery rule of the system | The computer sleeps and nothing runs. The app does not work around it. A Mac or PC set up to run with a closed lid counts as awake |
| Awake again (**target**; 0.00.10 needs a click when the lease ran out) | The app continues the same job by itself |
| Computer restarted or shut down, also by a closed lid | After sign-in to the computer the app starts by itself, with its window down, and continues unfinished work, also the next of several profiles. Work that the owner paused stays paused. This is the default, and one setting of each computer turns it off. Every start of the app looks whether the system still knows of it, and makes the entry again where it was lost, as after the app was removed and installed again. What the owner switched off in the system stays off |
| App updated while work goes on or waits | The new version continues it, whatever that setting says, for its owner did not end the app. A wait keeps its end. Until the work is taken up again it is shown as waiting, never as paused |
| Quit | Stop safely, keep progress. The next start continues in the same way. With the setting off it offers to continue and to turn the setting on, says that the work stopped because the app was closed, and never calls it paused, and only a wait that the owner did not cancel, after a 429 or for the pace, ends by itself in work |

- Keep one mounted browser view with a real size in every state and background throttling
  off for it, also after a new page or a replaced view. Report the true state of the window.
  Do not pretend that a window is visible or that somebody is active.

The rest of this section is **target**.

- The window and the engine each prevent automatic sleep while any job, download, check,
  upload or caption of this computer is active, and stop within a minute after the last
  one. On Windows the engine asks for the system, not only for its own process.
- Sleep is not an error. It uses up no retry, counts for no 429 attempt and shows no
  message that asks for something. Notice it by comparing the wall clock with a clock that
  stops during sleep, and also from the system's own signal.
- After waking: wait for the network and the server, check whether the lease still counts,
  otherwise claim the same job again with a new fence, resolve unanswered requests first,
  load the page again and continue from the saved progress with the normal waits. Work
  that ran out of time during sleep starts with a fresh time limit.
- Do not continue by itself after the owner stopped or paused, while a sign-in or check
  screen is open, when another computer has the job, or when the job was cancelled. Say
  which of these it is. During a 429 wait, only the end of that wait starts work.
- If all places for running jobs are taken, keep waiting and continue by itself. While the
  app waits for the network, the server or a free place, the computer may sleep.
- Keys that need the unlocked session are read when work starts and stay in memory for
  that run. No step in the middle of work may open a question of the system.

# Detailed contracts

The sections below keep the behavior that already protects collection and recovery.
They are for implementers. The rules above win on any conflict.

## Domain and wire contracts

Use typed profile/agent/archive identities, configuration revisions, campaigns,
claims/runs/leases, discovery scope, observed slides, asset descriptors,
ByteIdentity, ProcessingReport, AssetReceiptSnapshot and publication evidence.
Validate invariants at boundaries; avoid broad RPC/SQL facades and invalid states.
Support client_analysis_v1, portable processing 2.0.0, configuration 4, agent
projection 2 and analysis policy 2. Historical configuration 3/policy 1 remain
readable evidence; new work requires the current policy capability before lease.
contracts/manifest.json pins canonical wire artifacts.
Keep strict fields/enums, bounded values, canonical identities, exact nullable
semantics and finite numbers. Reject duplicate raw JSON keys before Value parsing.
Use canonical mutation digests and exact route/context binding.

API operations cover connection, catalog and agent heartbeat; idempotency reconciliation;
job claim/worklist/status/heartbeat/release/failure/completion/events; discovery;
post inspection/resume/seal/deferral; asset preflight/analysis/receipt status; and
upload initialization/content. Administration owns profile settings/archival,
configuration activation, connections, storage registration, jobs and audit.
Secrets, cookies, signed URLs, raw journals/reports and arbitrary error chains
must not enter responses, activity logs or operational evidence.

### Versions and growth

Keep `/api/v1` and extend it by capabilities that the app announces with a claim. A
rule that an app must follow to be correct is required before the lease, and an app
without it gets update required. Everything else is optional and an app without it keeps
its present answers. The gallery and administration screens use their own `/web/v1`
(**target**), because the caller and the sign-in differ.

Added capabilities (**target**): policy 3,
final and previous file name in the publication result, the shared pace and waiting time after 429
(the pace is required for collection from the release that brings it, because an older app
would pass the limits unnoticed; its saved work stays),
Linux as an accepted system, and update information.

The `/web/v1` routes need an administrator session. A change also needs its CSRF token
and a request ID.

| Route | Purpose |
|---|---|
| `GET /photos?view=&profile=&post=&caption=&via=&q=&cursor=&limit=` | Lists. `view` is today, week, month, all or removed. `caption` is none or mine. `via` is collected or owner. At most 200 rows |
| `GET /photos/{id}`, `/photos/{id}/thumb/{400 or 1600}`, `/photos/{id}/original` | One photo with places, posts, all captions, the photo it was edited from and its edits, and its images |
| `PUT /photos/{id}/caption` | Text and the caption ID the page showed. 409 `caption_changed` returns the present one |
| `PUT /photos/{id}/caption/current` | Choose an earlier or offered caption, with the same check |
| `POST` and `DELETE /photos/{id}/caption/job` | Regenerate and cancel |
| `GET /duplicates`, `POST /duplicates/dismiss` | Groups, and not a duplicate |
| `POST /trash` | Place ID, expected photo ID and whether the owner agreed that it is the last place. 409 `last_place` without that agreement |
| `GET /trash`, `POST /trash/restore`, `POST /trash/delete` | Deleting sends the IDs with count and total size as shown. 409 if they differ |
| `GET /scanner`, `POST /scanner/run`, `POST /scanner/answer` | State, start, and Yes or No for one exact list |
| `GET /connections`, `POST /connections/{id}/accept`, `/decline`, `DELETE /computers/{id}` | Accept may name the computer to continue |
| `GET` and `PUT /settings` | The six questions, with the revision they were read at |
| `GET /profiles?q=&state=&cursor=`, `POST /profiles`, `PUT /profiles/{id}`, `POST /profiles/{id}/pause`, `/resume`, `/archive` | Profiles with folder, last check and next work. A change carries the version the page showed, 409 `profile_changed` returns the present one. Also on the outside router |
| `GET /progress` | Running, waiting with reason, and counts of today. Also on the outside router |
| The rest of `/web/v1` | On the outside router only with `MUSELENS_ADMIN_OPENS_ALL=yes` |
| `GET /events` | Server-sent events: only kind and ID. The page loads the content itself |

- Every change carries a request ID and a digest. The same request returns the same
  answer. The same ID with other content is refused.
- Errors have a stable code, a message and whether another attempt can help.
- Times are UTC on the wire and local on the screen. Lists use cursors.
- An app 0.00.10 that finishes a caption makes it current only if the photo has none.

## Campaign, browser scope and recovery

All enabled takes one scheduling snapshot of enabled profiles. Profiles with
queued, leased, running, processing or paused jobs are skipped for that campaign.
Existing jobs and their recovery and archive data are preserved. The campaign
pins the remaining profiles and their order. Ownership of an active browser lease
still serializes acquisition. If every selected profile is blocked, the campaign
exhausts with zero jobs. For a single-profile Start or manual Resume with no
claimed job, a client may opt into queued-profile selection version 1. If the
exact profile has an unstarted queued job in an open All enabled campaign owned
by the same connected agent, atomically move that existing job and membership to
the requested single-profile campaign and issue its ordinary fenced claim.
Require due work, no attempt, no scan, post or acquisition state and normal
profile, archive, browser, policy and global lease eligibility. Keep the same
job ID and relative order of the remaining batch. The cutoff and settings follow the
rule for a first start below. Record the source campaign and position in the
existing immutable job audit. No change is committed without the claim;
exact replay returns the same lease. Started or ineligible work stays with
its original owner. Older clients, ordinary batch claims and Retry retain
their existing behavior.
`muselens server jobs list` reports the latest All enabled scheduling decision, including
each skipped handle. Resume keeps the original selection and skip decisions.

A queued job that never started is only a reservation to collect a profile (**target**;
0.00.11 keeps the values from the creation of the campaign). At its first start, in the
same transaction as the claim, it takes the present time as its cutoff, the active
configuration, the profile's present name, folder and settings, and whether a full pass is
due. This holds for a selected profile and for the next one of a batch alike. A campaign
that asked for one profile still returns the name that was asked for. From the first start
on, these values never change, also across Resume.

Campaign IDs pin target scope, agent and ordering. A started job pins its policy and
destination. Its finite scope cutoff is inclusive in UTC. A claim exposes ScopeSnapshot version 1 with
published_at_or_before. Require the per-claim profile_scope_contracts capability
to contain 1 before issuing this extended claim; unsupported clients receive an
update-required error before acquiring a lease.

The live profile header count is contextual. Membership comes from genuine
browser observations. Persist verified and unresolved membership separately on
existing job/pass records. Only primary collection evidence can resolve a
candidate; optional diagnostics grant no membership, click, media or history
reuse authority. Preserve known unresolved identities across Resume. Collection
ambiguity, truncation, discovery ceilings and deferrals remain incomplete,
except exact registered identities terminally accounted for by the negotiated
membership-ignore behavior below. An ignore never establishes membership.

After a durable stable-bottom checkpoint, a fenced worklist may expose admitted
work before coverage closes. It reports coverage_closed and unresolved_count;
unresolved entries are non-executable for acquisition. Keep complete pagination separate from
further discovery mutations and restart it after coverage changes. Preserve the
configured acquisition order. Verified members may close their actual carousels
and publish accepted originals while coverage remains open.

Checkpoint-first Resume is opt-in through resume_discovery_contracts version 1.
On reclaim of the exact unfinished job, the server can bind its durable
unsealed closed or stable-bottom scan to the new fence. Preserve cutoff,
discovery order, membership, receipts and the previous lease record.
Only older deferrals are reactivated. A closed checkpoint needs no grid scan.
An open checkpoint exposes verified work first. It may finish existing passes
only if the server attests their durable coverage and existing final checks
pass. Missing, incomplete or unresolved coverage requires fresh discovery
after saved work, or immediately if there is no usable checkpoint.
Fresh discovery replaces the active scan only through a fenced, replay-safe
restart on the first new pass batch, and preserves prior accepted work.
The same logical scan may span lease segments. Only ordinary finalization or
browser seal may clear an interrupted scan status when reusing its proof.
Legacy clients retain the existing fresh-discovery behavior.

A list whose reading was cut off before its end is also a checkpoint for clients with
open_list_contracts version 1. Its verified posts are collected first, then a fresh
discovery reads the list once from the top. Nothing about the list is taken as proven: it
counts as neither read to the end nor closed, covers no post for later runs and decides
nothing about unresolved posts. A full rescan begins again without such a checkpoint. All
limits of requests hold for the second reading as for the first.

The first complete pass of a profile that names more than 144 posts stops after its newest
36. The app collects those among them that are not saved yet, and then goes on with the same
pass from the top of the list to its end. This costs about four list loads more. It needs
the same negotiation, and it changes no condition for the end, the coverage or the
completion. When none of the 36 is new, the page is not left.
Posts of the first 36 that the page no longer shows afterwards do not count when the end of
the list is compared with the number that the profile names.

When no more posts may be opened for now, but the list of the profile is not read to its end
yet, the app reads the list instead of giving the job back. Opening a profile and scrolling
have limits of their own, and no limit changes. The posts wait for their limit afterwards.
After a 429 or during a rest nothing goes on in this way.

A post whose author is not the owner of the profile is thrown away. The author is the
first name in the header of the post: when that is the profile, the post is taken whoever
else is named, and when the profile only comes after another name, it is not. The client may
say so only with the proof that it needs for a post of the profile: a healthy signed-in exact
post with one author row, whose own timed permalink gives one instant under the same name,
read twice. It does not look for such a post in the list of the profile. A page that is not
whole, contradicts itself or names nobody leaves the author unread, and that post is opened
again later like any other that failed. When the first posts of a job are all of somebody
else and none names the profile, the owner is asked whether the profile has another name now,
and none of them is thrown away before the answer. Fewer than three are thrown away only when
another post named the profile, this run read its list, or the owner answered. Otherwise they
are left for later.

Supporting clients use remembered ownership skips for this by default. Accept a fenced
idempotent skip for an exact registered profile/post identity that is not finished in its
job, also when photos of it are stored. Accepted work has to settle first. Keep the original
membership evidence and use an explicit terminal disposition for that job. Retain the
profile/post skip across jobs, also beside stored photos, which stay as they are. Never create
or alter a source closure, asset, receipt or archive record for a skip. Keep temporary browser,
login, rate-limit, loading, route and ambiguous mutation failures retryable.
Unobserved identities and incomplete traversal remain unresolved.
Exclude ownership skips from eligible-set proof and committed anchors. Report
skips separately from acquired and historical work and preserve old wire
responses for clients that have not opted in.

Inspect original publication metadata before ingestion. Publications after the
cutoff are outside_window and remain eligible for the next sync; they must not
advance committed frontier anchors. Final coverage requires trustworthy finite
traversal with no unresolved primary coverage obligation. Full rescans require
independently reloaded matching eligible bottom-complete passes. Browser sealing,
job completion and frontier commitment still require closed coverage and terminal
processing. Public page traversal does not promise an atomic snapshot of the platform.

Admit up to three concurrent browser runs across distinct connected clients
and distinct profiles, on any mix of systems. Allow at
most one leased or running browser per agent and per job. Retain exclusive
unfinished profile ownership and immutable campaign ownership. Serialize
admission, expiry and replay decisions only. A free slot permits a different
eligible client to work while the others continue. A new run of all profiles
leaves out nobody because of old work of the same client: it takes over jobs
that never started, and those of campaigns that the client does not name among
the ones it kept (kept_campaigns). Work of every earlier shape can be continued,
ended or taken over. Return browser_busy for
a fourth owner or a second simultaneous run by an agent, preserving the
checkpoint without consuming another slot. Release, expiry and completion
free only that owner's slot. Preserve fencing on reuse, exact claim replay,
server-wide byte deduplication and serialized archive publication. Do not
raise per-client pacing limits or bypass account or service pauses.
Validate agent/job/run/token/fence/expiry
before fresh mutations and preserve the established lock order. Cancellation
rejects fresh writes while allowing exact replay and accepted worker settlement.
Immutable idempotency receipts bind operation, request UUID and canonical digest.
Reconcile ambiguous outcomes before reclaim; never blindly replay browser mutations.

Post Resume returns the applicable known carousel closure and expected count.
A source closure constrains acquisition even when the current job has yet to
seal the post. Only current-job closure and accepted state establish current-job
completion. Conflicting stored source and job bounds refuse acquisition.
The existing fenced carousel/carousel_incomplete deferral also admits a
client-proven photo/video kind mismatch at an otherwise matching canonical
ordinal key. It leaves the exact post unresolved without changing source
history or accepted work. An invalid key or other validation failure does
not qualify through this rule.

POST /api/v1/jobs/{job}/posts/{shortcode}/seal uses operation post.seal and existing
lease fields plus ordered observed slides {slide_index,stable_key,kind}.
Require a nonempty unique contiguous 1..N set, bounded by wire 10000 and pinned
carousel limits. Match the complete routed asset set, kinds, keys and accepted
current-receipt or legitimate historical states; reject count/history conflicts.
Set only source/current-job carousel closure/count and current-job accepted state.
Create no synthetic reports, receipts or downloads and claim no physical proof.
Response binds post ID, shortcode, count and duplicate status.

Corrections that were already applied stay effective. Post resume, declaration, seal
and finalization read the approved slide count, the audited first-video kind and the
explicitly superseded slides. Original observations, reports, receipts, files and job
history stay unchanged. The one-time commands that create corrections are removed after
the production database shows no record that still needs one. Before removing the code
that reads corrections, convert them to ordinary recorded facts and verify every
affected post.

Browser sealing, processing terminality and archive publication are separate.
Job completion requires sealed eligible scope and accepted terminal processing.
The client establishes genuine final-slide closure; the server validates the
declared identities and accepted-state bindings, not an independently observed DOM.
Recoverable ceilings use fenced release/requeue and preserve the same checkpoint,
campaign/job and immutable policy. Terminal jobs cannot be revived through edits.
An authenticated, idempotent processing upgrade may move an idle recoverable job
to the current person-only policy. Require the owning agent, no live lease and no
unsettled receipts/uploads/tasks or ambiguous client mutations. Preserve campaign,
scope cutoff, profile, order, destination, discovery and accepted work; only the
processing policy may change. Append old/new policy identities and immutable
audit/replay evidence. Historical runs/reports/receipts retain their original
policies. The client durably reconciles this operation before adopting its new
processing identity; interruption never requires a raw checkpoint edit.
POST /api/v1/jobs/{job}/processing-upgrade uses job.processing_upgrade with the
campaign, previous run, old/new model identities and current capabilities. The
bound acknowledgment returns old/new configuration and policy identities, the new
policy and affected-job count. Atomically upgrade only unfinished idle queued
members of that same campaign; completed jobs and all historical runs stay intact.
Supported targeted Retry creates a distinct campaign while preserving accepted
history and privately archiving its old failed checkpoint. Save/Restore changes
which idle client checkpoint is current; it does not silently start or cancel work.

New campaigns default to steady 1× pacing. The app stays at least 2 seconds on the page of a
profile and 0.8 after a scroll. The policy also has 2 seconds for a slide and 3 after a post, which
only apps up to 0.00.92 add to their waits. Activation and profile
settings edits affect jobs that have not started yet, through ordinary policy snapshotting.

Pacing adoptions already recorded stay in effect. Changing the pace
affects jobs that have not started yet. The one-time adoption command is removed with the correction
commands.

## Recovery across dependency outages and restarts

A connection check establishes API access. Claim eligibility also requires the
exact job, profile configuration, browser lease, due time and pinned archive.
Publish these distinct facts. An authenticated claimant receives a closed
reason when its unfinished work cannot proceed. For supporting clients
(claim_readiness_contracts version 1), discriminate a live browser owner,
worker processing, a queued due-time hold, unavailable archive, disabled
archive, unavailable profile and explicitly paused work. Use a bounded generic
wait only when a concurrent scheduler operation prevents a specific decision.
Explain the same archive state in Jobs. Older wire clients retain their
existing conflict responses. State and reason come from current authoritative
evidence. App strings are presentation data.

| Use case | Recovery and verification |
|---|---|
| Start One / All enabled or restore a saved run | Pin the selection once and each job's cutoff and settings at its first start, apply eligibility and one-owner rules. Restore reads state and grants no execution. A same-agent supported selection of an untouched job preserves its ID. |
| Reboot, lost response or expired lease | Reconcile the exact original request before a new mutation. Settle expiry independently of a later refused claim. A stale fence cannot commit. Preserve scope, accepted work and historical post decisions. |
| API/staging/archive outage | Continue providing reachable control-plane status. Explain which dependency blocks work. Require fresh worker/archive proof before a claim or publication proceeds. Block substitute mounts, missing sentinels and wrong archive identities. |
| Worker restarts with archive offline | Stay unavailable and wait with bounded backoff for transient startup failures. Shutdown remains responsive between checks. Prove the original mount and recover expired verification/publication claims before accepting more work. |
| Publication interrupted or continuously busy | Reconcile exact path and byte evidence before retention, and settle sealed jobs on a bounded cadence even when other jobs keep the queue busy. Pending, failed and verified counts remain distinct. |
| Rate limit of the platform, unavailable content or browser state | Preserve scope on rate limit and session or navigation uncertainty. Record upstream evidence and honor eligible cooldown. A confirmed per-post skip has a durable reason and grants no media or scope authority. |
| Archive move interrupted (target) | Finish or undo from the committed intent and the files, then continue the queue. No photo stays in the working folder. |
| Completion | Require browser seal, terminal accounting for all scoped posts and settled processing. Verified receipt, catalog and archive identity agree. Report completed with skips when applicable. |

Qualify these paths with a restart/fault sequence crossing the app, server,
database and archive. Include API online while archive is missing; correct
archive restored; worker interrupted after publication intent; replay without
repeat transfer; and one unrelated client or Saved error alongside healthy work.
A green HTTP readiness endpoint or a single successful profile run establishes
only its observed boundary.

## Analysis, deduplication and publication

Supporting clients default to bounded best-effort post acquisition. Negotiate
`post_skip_contracts: [1]` and `post_skip_contract: 1` per fenced claim. After the
ordinary bounded attempts, a post-specific download, publication, carousel or
analysis failure may use idempotent `post.skip` with its paired stage/reason and
truthful attempt count. Record an explicit `acquisition_skipped` terminal job
disposition and remember it for the exact profile/post. Later runs open the post again only
by the rule of
[The NAS and the database before a collection](#the-nas-and-the-database-before-a-collection-target).
Never create source closure or publication metadata for a skipped post. Preserve
all existing observations, reports, accepted photos and client recovery. Preserve
the original job cutoff, destination and configuration.

A skip requires a registered exact post and reconciled mutations. Reject skipping
while accepted verification, upload or publication work for that post is active.
Once settled, incomplete unsubmitted receipts remain preserved and are excluded
from that skipped post's pending/error obligations. Retained and filtered counts
continue to describe actual work. Source identity conflicts, authentication,
restriction, rate limits, lease loss, infrastructure transport failures and
uncertain mutation acknowledgments keep their recovery behavior. Temporary
connection failures remain retryable. A healthy exact post may be skipped after
bounded incomplete-media or carousel attempts. Generic command timeouts require
readiness classification before they establish a post-specific failure.

A photo whose tries to be stored came to an end (`deferred_error`) is left out by the run that
meets it, and its post waits. The next run of the same job takes it as if it came for the first
time, with the same bytes or with others. The failed upload is then over (`abandoned`) and
counts neither as pending nor as failed. A photo that was set aside (`quarantined`) is not taken
again by its job: its post is skipped, which counts toward the limit of failures in a row, and a
later job takes it. Neither ends the collection of the profile.

The existing `navigation/navigation_failed` acquisition skip is also valid
when the author of a fresh exact verified post cannot be read, the guarded
membership probe finds the post unavailable, and a bounded exact profile-link
search with one acknowledged fresh reload establishes stable bottom and an
absent exact link. Ambiguous or temporary
navigation failures stay retryable. Keep the existing fenced skip and
publication settlement guards and preserve any prior source history.

Worklist and Resume expose the negotiated skip disposition and reason. Supporting
discovery reuses remembered skips, except of the posts that this run opens again; same-job reclaim never reactivates them. Legacy
clients retain their original wire shape and may not reclaim a job containing
these new dispositions. Exclude skipped posts from acquisition and frontier
anchors, account for them explicitly in finite-scope proof, and allow completion
with skips only when all remaining eligible work and accepted publication settle.
Present exact skipped posts/reasons separately from downloads and pending work.
Post-local failures do not trip a run-wide consecutive-failure ceiling.

Post-skip contract version 2 also supports best-effort completion of exact
registered candidates whose primary collection membership remains unresolved
after an owned stable-bottom scan. Visit each candidate's exact canonical post
through the existing bounded browser guards before deciding. A healthy exact
post whose primary membership still cannot be established may be ignored with
stage `membership` and reason `membership_unverified`; a confirmed unavailable
exact post uses `membership_unavailable`. These are explicit remembered ignores,
not acquired posts or proof of membership. Preserve unresolved membership,
original registered scope, dates, observations, partial accepted photos and
history. Do not shrink scope to the current header count or fabricate closure.

The fenced, idempotent skip requires the version-2 claim and durable owned
stable-bottom evidence, and retains all existing accepted-work settlement guards.
Exclude only these exact terminal identities from remaining acquisition and
coverage obligations and from frontier anchors. Future supporting runs inherit
the exact ignore and reason before acquisition. Version 1 keeps its existing
verified-membership rules; incompatible clients refuse reclaim before leasing.
Authentication, restrictions, actual rate limits, transport/unknown-ack failures
and incomplete primary traversal remain recoverable, not ignore evidence.

Clients submit unchanged bytes, versioned analysis and initial triple-hash claims.
Current execution uses one pinned YOLO11n detection model exported to ONNX with
native ONNX Runtime; no Python/PyTorch runtime or four-model executor ships.
Use the person class and a configurable confidence threshold. Native processing
selects a successfully initialized CUDA provider on supported NVIDIA clients,
CoreML on supported Apple clients, otherwise CPU. Reports name the actual
provider and bind receipt/asset/byte/policy/model/run identities. Preserve bounded
integrity decoding, orientation and original bytes across platform adapters.

Policy 2 retains only successful Human observations. Policy 3 (**target**) also
retains Uncertain. NoHuman is filtered without uploading its bytes, except a
photo that the owner chose by hand: the server marks its report and keeps it. A report names its
policy, and the server accepts Uncertain only under policy 3. Processing errors remain
distinct. A
validated original-bound per-photo report failure may use the negotiated
acquisition skip with stage analysis and reason analysis_failed. Model/runtime
outages retain retry/deferral. Neither path creates a negative report or source
closure. Under policy 3 a complete, decodable photo that repeatedly cannot be judged
while the detector works for others is reported as Uncertain with that reason. Legacy clients keep the existing analysis
deferral. Historical policy, disabled-analysis and four-model
reports remain immutable readable evidence;
their exact replay and settled history do not run the retired detector. New
configuration exposes only current person-analysis settings, not retired model
thresholds. Server deduplication and independent triple-hash/byte verification
remain mandatory; already retained originals need no duplicate transfer.
Configuration 4 uses person_filter {confidence_threshold, device: auto|cpu,
max_decode_pixels}. Policy 3 adds the lower value in a new configuration version. A
change creates an immutable new revision. Historical job snapshots remain untouched. New campaign creation refuses obsolete active configuration
before inserting a campaign/job.
Videos are observations/skips without photo reports, receipts or uploaded video bytes.

The server recomputes size and all three hashes, validates supported image formats
with bounded complete decoding and requires independent live-file proof for Saved.
Upload acknowledgment is pending verification, not successful retention.
Historical absent SHA-512 remains explicit incomplete data; never invent hashes
or promote historical metadata into current retained proof. Declared conflicts reject.
Historical catalog uniqueness is size/SHA-256/BLAKE3; current complete proof also
checks SHA-512. Source metadata, catalog objects and physical file instances differ.

Use validated portable relative paths and no-follow descriptor traversal.
Bind archive UUID/mount/sentinel, regular-file identity and exact byte evidence.
Publish through exclusive temporary files, complete writes/fsync and atomic commit.
Preserve cancellation, short-write, replacement and compensation safety.
Append immutable report, verification, audit and publication evidence.
Concurrent publication cannot bind one archive path to conflicting bytes.
When bytes already exist on the NAS, follow the standard name rule above. The rename
happens after the slide is linked and is a separate operation: the job settles even if
the rename waits.

Persist the exact candidate or published filename and disposition on its fenced
worker task before settling Saved. Keep the receipt pending until a fresh live-file
proof after that commit and in the terminal transaction. On lease recovery,
reopen the recorded path under the pinned archive and byte identity without
searching for a replacement or transferring bytes again. Bounded retry applies
to unavailable mount or I/O; confirmed invalid evidence cannot settle Saved.
Retain accepted history and run pins. Clear the intent at terminal settlement.

On Linux, descriptor mount identity must match the registered live root for the
archive sentinel, child directories, temporary publication and retained file
paths. Mount substitution or unavailable proof stops that archive operation.
Use the same guarded temporary-directory proof in deployment preflight.

## Jobs administration

`muselens server jobs` and the screen of the collections list and end them over `/web/v1/jobs`.
Unfinished jobs come first, finished ones with `--history`.
Keep cursor order deterministic by creation time and job ID. Bound pages and
allow exact pinned-profile filtering. Report the profile and configuration
pinned to the job, browser and processing state, wait reason when established,
and available job, run and request identities. Say of a job that succeeded how many posts it left
to the next one of its profile (`posts_left`, absent when none). Preserve authenticated,
CSRF-bound cancellation and its existing eligibility. API v1 is unchanged.

Queue cleanup lets an authenticated administrator end 1–50 exact unfinished
jobs, after the command showed them and was told yes. The request requires the
current session and origin-bound CSRF. Confirm the shown job IDs, queued/paused states,
latest run identities and pinned revisions under the scheduler guard. Refuse
the entire selection if a job changed, has reserved browser ownership or
has unsettled uploads, receipts or processing. A photo whose bytes never
arrived whole is not unsettled: nothing works on it, and the next run brings it
again. Record per-job audit events
in the same transaction. Accepted photos, reports, history and client
recovery remain. The cancelled job cannot resume. Keep active cancellation
separate. No automatic cancellation, schema or API v1 change.

## Profile folder labels

An authenticated agent may send `X-MuseLens-Profile-Folders: 1` on the existing
profiles read to receive each eligible profile's validated configured folder
component as `folder`. Requests without that header keep the original
`id` and `username` item shape. Return no absolute paths or storage details.
Pagination, profile eligibility, username selection and job pins are unchanged.

## Managed profile deletion

`muselens server profiles delete` removes one or several, separate from Archive.
Confirm exact selected managed profile IDs and row versions; bound each selection
to 1–1000 unique positive IDs/versions and revalidate at commit. Remove the managed
registration from normal administration, client catalog and new scheduling through
a deleted_at marker. Preserve external source identity, folder,
settings identity, campaigns/jobs, reports/receipts, Current/Saved recovery, catalog
and all original files.
Reject the whole batch for stale/unmanaged/removed targets or any selected profile's
queued/paused/leased/running/processing work or live run. Serialize commit with
claim scheduling and deterministic selected-row locks; never silently cancel jobs.
Audit actor/targets and apply atomically. Re-registration explicitly reuses the
removed username's retained identity/history. Both the plan and the commit require current admin session,
origin-bound CSRF and bounded strict selection parsing. Deleting a
profile never touches photos.

## PostgreSQL schema and ownership

The database is on PostgreSQL 18 with UTF-8. Its name is a setting of the installation. The deployed
library schema has exactly seventeen base tables. The **target** adds only
`photo_links`, which makes eighteen. Count all application schemas, including
partitions, when accepting a release. No hidden copy, dump or compatibility table.

| Table | Identity, relationships and responsibility |
|---|---|
| profiles | Stable profile ID, unique handle, folder, management settings, sync cursor, version, archive and deletion markers. Keep the identity on removal and reuse it on registration. |
| posts | Stable post ID, profile, shortcode, URL, publication evidence, lifecycle and remembered skip policy. |
| post_photos | Stable asset ID, post and slide, media kind, source identity, nullable photo reference, download and person evidence. A failed slide stays representable without a file. |
| photos | One byte identity per file ID with size, hashes, format, dimensions, EXIF and person evidence. Target columns: `added_at`, `added_via` (collected or owner), `current_caption_id`, `removed_at`. Keep partial historical identities without using them as proof. |
| photo_hashes | At most one row per photo with 64-bit pHash, dHash and aHash, their profile and time. Similarity only. |
| photo_links | Target. A relation between two photos: edited from (at most one per edited photo, indexed from the original) or not a duplicate, with the time it was recorded. |
| photo_locations | Location ID, photo, root, exact directory and name, observed size and time, verification and state. Target: state `trashed` and `absent_at`, set at the first of two absences to the start of the last complete listing that found the file, or to the time a program last saw it, and `asked_at` from the first listing that gave a reason for a question until the owner's Yes was applied or the photo was found. A file at the path that cannot be judged yet clears `absent_at` but not `asked_at`. `created_at` is the time of registration. |
| captions | Append-only text with origin, provider, model, recipe, lineage, time and original import evidence. |
| campaigns | Campaign ID, initiating client, immutable selection, cutoff and pinned policy. |
| jobs | Job ID, campaign position, profile, frozen selection, state, priority and checkpoint. One active job per profile. |
| job_runs | Run ID, job, attempt, owner, slot, lease, fence, timing, heartbeat, recovery and scan boundary. |
| job_posts | Job and post membership, ordinal, retries, failure or skip reason and disposition. |
| processing_tasks | Typed durable work with attempts, expiry, result and retry time. Target kinds: `move`, `archive_scan`, `dedupe`, and queued captions with their starting caption. `scan` already means discovery on the platform. |
| clients | Computers, workers, their keys, waiting connection requests and administrator sessions. Kept apart from library readers. |
| storage_roots | Root ID, key, archive identity, verified mount state and platform mappings. |
| settings | Versioned policy, active references, deployment identity, migration ledger, schedules, the speed, the pace, slow factor and waiting time of each login, and the exact product label. |
| receipts | Request and asset identities, owner, digest, acknowledged result, analysis, publication and verification evidence. |
| events | Immutable typed history with original identifiers, actor, time, sequence and links. Never a live queue or authentication state. |

The read-only `photo_library` view returns one row per photo that is present on active
storage, joining separately aggregated names, places, the posts that show it, hashes, the current
caption, and download and verification times. Unknown fields stay unknown. It is the
supported way to query the library directly. Never expose credentials or session data.

One index allows a single archive writer over publications and moves. One index allows
one active caption job per photo and keeps finished ones as history. Preserve foreign
keys, uniqueness, states, immutable evidence, one active job per profile and fencing.

Every row that already exists gets the newest caption as its current one and an empty
`added_at`. Its `added_via` is collected when a post is linked, otherwise owner. The count and content digests of photos, places, captions and history must
be equal before and after the change.

### Accounts

The owner remembers one password: `admin`. Direct queries use it too. The three server
accounts `muselens_runtime`, `muselens_migration` and `muselens_backup` are managed
by the deployment with random values that nobody has to know. Do not add accounts or
passwords. One page explains where each account is used and how to recover access,
without values. Connections use TLS with full verification.

### Changing the database

- Change the schema only with the server stopped, no active lease and a verified backup
  taken directly before. Rehearse on a copy named with `_dev`, compare the agreement,
  and delete the copy after acceptance.
- Every program checks the exact schema identity at start: server, worker, operations
  and backup. Update all of them in the same release.
- Going back means stopping the server, exporting what the old schema cannot hold (the
  owner's caption choices, links, trash and connection changes), running the reverse
  script and comparing the schema identity with the old one. The owner's caption texts
  are ordinary caption rows and stay. The export is kept with the backup. No program reads
  it back, so after another change forward the owner's choices among captions, links and
  connections have to be made again. Files in the trash are first restored. The reverse
  script keeps the latest caption job per photo, because the old schema allows one.
- The older setup page for an empty database stays: it reviews the target, needs the
  administrator, refuses a database with any object and never drops, repairs or resets.
  Never switch an active writer to another database while it runs.

## Source, releases and updates

Keep one product tree on the NAS with a private Git remote. Remove predecessor
deployment commands, production manifests and stale releases. Move old-schema tests to
the current schema before removing the old-schema SQL. Self-tests that ship inside the
apps move to a separate test program, except the check before installation. Preserve
regression tests, protected credentials and current data.

The client, the server and the database schema have versions of their own, so one can be
raised without the others. All are set in `release.json`; `VERSIONS.md` has the rules. Builds
only grow and are shared by the client and the server. The running server reports its version
and that of the database, and the apps show all three. Whether a client and a server fit is
decided by their contract numbers alone. Versions change neither the protocol nor stored
state identities.

- One run of the workflow "Publish a release" on `main` builds macOS (Apple Silicon),
  Windows x64 and the server from one commit, keeps the published files of a side that is not
  raised, signs one manifest and publishes one GitHub
  Release (**target**). Windows ARM64 and Linux join later. Publishing is the owner's step.
  Everything after it goes by itself. The signing key is a secret of the repository.
- The server host looks for a release every three minutes and checks it with the same rules
  as an app (**target**). It gives out no new work, waits until nothing runs, makes a
  verified backup and replaces the container. If the new one does not become healthy, it
  returns to the previous release.
- A release that changes the database waits for one approval by the owner on the
  administration screen and brings scripts for both directions (**target**). The container
  has neither Docker access nor a GitHub key. The host's key can only read this repository.
- The server gives apps their update (**target**). An app accepts only a file whose size,
  SHA-256 and signature match the suite's own key and whose build number is higher.
  No GitHub account or tool is needed on the computers with the app.
- Update after the running work reached a safe checkpoint, never in the middle. Keep the
  previous version until the new one started and reached the server. If it does not,
  return to the previous one. A run pauses between two posts, or early in a
  profile's list, and goes on by itself, also when the server updates. An app installs an update while the owner does not use it. A
  release that did not work is tried again after a day, three times.
- Settings, sign-in, the connection and unfinished work survive an update.
- Platform code signing is decided when the product is ready for 1.00.00. Until then the
  first installation needs the system's own confirmation, which the guide shows.
- Update the server first. It supports the previous app version. An app that is newer
  than the server keeps working with the server's capabilities.

## Operations and verification

Deploy only a frozen, tested artifact after idle, backup, role, TLS and archive checks.
Make one verified database backup every day by itself (**target**) and keep a bounded
number. Report when a backup, the full NAS check or the NAS connection is overdue.

The server starts when the database or the NAS is not ready, says what is missing, and
connects when it returns (**target**; 0.00.10 stays unavailable). A request body must
not be able to end a process: bound size and nesting before parsing.

Logs show correlation, route, status and time, never photos, captions, addresses of
signed media, credentials or raw requests. A build, a health check or an isolated test
proves only itself. Preserve accepted data, recovery and credentials. No automatic
cancellation, direct metadata repair or broad cleanup. Remove temporary files, test
databases and builds after use.

## Fixed values

Every value has one definition in `core`. Change one only with a test that shows why.

| Value | Setting |
|---|---|
| Connection request | 10 minutes, 5 waiting at once, 8 KiB body, asks every 2 seconds, name 64 characters |
| Stop rule | 24 posts loaded, 12 covered in a row |
| One visit to a profile | 50 posts opened. A post of the last 7 days is a new one |
| Settled file | Same size and time at least 60 seconds apart and a complete decode |
| Disappearance question | More than 100 photos, or more than 1 percent, or a whole profile folder |
| Scanner group | 500 changes in one transaction |
| Check before a collection | Valid for 10 minutes, after a failure again after 30 seconds. Reading changed files 60 seconds, searching the library 180 seconds, 240 seconds together |
| Posts opened again, skipped or with a missing photo | 20 in one collection of a profile, 200 a day over all profiles, the same post 5 times in 30 days and 10 times in all until the owner asks |
| Caption text | Owner 1 to 65,536 bytes with line breaks. Model 1 to 4,096 bytes without control characters |
| Caption lease | 6 minutes |
| Thumbnails | 400 and 1600 px on the long side, JPEG quality 80, 20 GB for the large ones |
| Wait after 429 | 8, 16, 24 hours, three resumes. The setting `limit_rest_hours` can only make them longer |
| Lists | 200 rows at most |
| Writer retry | 2 seconds, doubling to 60 seconds |
| Shared pace | Normal: 60 posts in an hour, spread evenly, 170 in three hours, 500 in 24 hours unless the owner set the day aside. 70 lists in a row, then 5 minutes without one, and 400 lists in 24 hours. Slow and fast as in the table of the shared pace. Divided by the slow factor and rounded down. 10 minutes of rest after 50 minutes, and one to two hours for a computer after its 50 posts. Factor 1 to 8, at least 4 after a 429 |
| Collecting hours | 08:00 to 22:00 in the time zone of the server, always. Each computer begins each day at a time of its own within the first two hours. The owner may choose up to six narrower windows |
| After sleep | Noticed when the wall clock ran 30 seconds further than the other clock. Server asked after 2 seconds, doubling to 60 seconds, without an end |

An operation of the archive writer is one `processing_tasks` row of kind `move`. Its
`details` hold the reason (`standard_name`, `trash`, `restore` or `delete`), the source and target
paths and the step. `file_id` names the photo. States are waiting, processing, done and
stopped with a reason.

## Why it is built this way

These choices were compared and tested before this text was fixed.

- Take the file into a private folder first, then name it. Checking and then renaming
  loses the owner's file if it changes in between.
- Two complete listings before a removal. One listing can miss a file that is moved while
  the list is read.
- The covered rule for new posts. In a simulation of about 27,000 runs per case, the
  present rule missed nothing but scrolled to the end in 21 to 66 percent of runs.
  Counting any saved post as known never did, but missed posts in 11 to 25 percent of
  runs after interruptions. The covered rule did neither.
- Reservations from the present state. With the present trigger, a name and a folder stay
  blocked after a rename.
- Lock the photo row before the trash. Without it, two windows removed both copies in all
  15 trials. With it, in none.
- The address decides what opens. The edge can hide the visitor's address, so a rule on
  that address could open the gallery outside. The owner, who knows whom the proxy lets in, may open it with a setting.
- The program ends the encryption itself, not the gateway. The gateway cannot take both kinds on
  one port, and a second port would need a rule in the firewall of every home.
- One new table. Everything else fits in the present ones.
- **An edit does not take a post away from a photo that is still there.** The same photo
  can belong to posts of several people. Editing the copy in one folder must not change
  what the other posts show, and the owner may not know that a second copy exists.
- **A place never changes its photo.** Posts and history refer to place and photo
  together, and the database refuses to exchange one of them.

- **The engine keeps the computer awake, not only the window.** On Windows computers with
  Modern Standby the request that Electron makes protects the calling process. The engine
  and the person check are other processes and could be suspended when the screen turns off.

- **One permit for each action.** Handing out several at once would leave unused ones or
  let three computers pass the limit together. In 2,000 random runs with one to three
  computers, lost answers and every factor, no limit was passed.

## Not proven yet

Do not build on these silently. Prove each one at the named point and correct this text
if it is wrong.

| Assumption | Proof | Before |
|---|---|---|
| Moving into the working folder, linking without replacing and dropping a name behave on the real NAS mount as on a local disk, also after the mount is lost | The writer tests in a separate empty test folder on the NAS, after the owner agrees | Stage 2 in production |
| A quick run ends well within an hour with the full library | Time a listing only | Default of every hour |
| A full check fits in one night or a few | Time 5,000 files and calculate | Stage 4 in production |
| Browser window size does not change the received original | Same post on two computers and two window sizes, compare hashes | Stage 3 in production |
| A lower value for uncertain photos | Real photos chosen with the owner | Policy 3 active |
| No production record still needs a correction command | Read-only query | Removing those commands |
| Windows continues with a locked screen, also on a Modern Standby laptop with power supply | Recorded pages on such a computer for 30 minutes, locked, screen off | Stage 3 in production |
| From 22:00 to 08:00 no list, post or photo of new work is opened, also with hours that are off or set aside and in developer mode, and each computer begins at the time that is shown for it | The pace suite at 07:59, 08:00, 21:59 and 22:00, in another time zone and over a change of the clocks, then the counts of each hour in use | Version 0.01.03 |
| A lid closed for 10 minutes and for 10 hours ends in automatic continuation on both systems | The same recorded pages, with the owner closing the lid | Stage 3 in production |
| The limits of the shared pace fit the owner's account | Two weeks of normal use after the owner agreed, starting with few profiles. Compare signs and 429 answers, then adjust | Any higher value |

## Stages of the product

[ROADMAP](../ROADMAP.md) alone says which version does what. These stages say when a part counts
as finished, in whichever version it is built.

Code may be written and tested on branches at any time. A stage goes into production only
after the production database and the NAS agree, the stage before it is in use, and the
owner agreed. Each stage can be undone and leaves nothing half visible.

| Stage | Contents | Done when |
|---|---|---|
| 1. Stable server | Start without a ready database, body limits and the corrected JSON library, daily backup, slow-self caption fix | A server started before its database becomes ready by itself. The known 85 KB request gets an error and the process lives. A backup was restored to a `_dev` database |
| 2. Foundation | Shared types, two routers, eighteen tables, archive writer, current name reservation | The change ran on a full copy and back with equal digests. Every interruption test of the archive writer passes on the real mount type |
| 3. Collect, judge, save | macOS and Windows on one engine, only new posts, shared pace and 429 wait, continuing after sleep, menu bar and tray, standard names, profile and progress screens | The same profile gives the same photos on both systems. A second run downloads nothing. Profiles and progress can be used on a phone |
| 4. Scanner | Scanner, connect and accept | One week of the owner's normal changes on the NAS ends each night with an equal count and no wrong removal |
| 5. Gallery and captions | Gallery, thumbnails, edit, regenerate, server captions | First screen under one second at home with the full library. Two windows cannot lose an edit |
| 6. Duplicates | Groups, trash, restore | No sequence of actions in two windows removes the last copy unnoticed |
| 7. Releases | One step to publish, server and apps update themselves, return to the previous version | An app updates from the previous version during unfinished work and continues it |
| 8. Linux | Installer, protected store, detector | The stage 3 checks pass on Linux |


Policy 3 can start in any stage after the owner has chosen the line. Connect and accept can
move earlier if a computer has to be added.

## Acceptance of the whole

Test with the real app, server, database and NAS. In addition to each stage:

- Cut the power, the network and the NAS at every step of saving, renaming and trash.
  Afterwards every photo exists, no extra copy exists, and the queue continues.
- Names in Korean, Chinese and Japanese, in both Unicode forms, open on all systems.
- Two computers collect posts that contain the same photo at the same time. One photo is
  stored and both posts show it.
- Delete, move, rename and edit files on the NAS while a collection runs.
- Delete a photo, and a whole profile folder, on the NAS and collect the profile. The posts
  are opened again and each photo that passes the person check is stored once. The next run
  downloads nothing. Rename the folder instead, and nothing is downloaded.
- Disconnect the NAS and start a collection. The database does not change.
- Measure whether the browser window size changes which image is received. If it does,
  fix the choice so that every computer receives the same original.
