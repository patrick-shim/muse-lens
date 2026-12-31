# MuseLens working agreement

## Where things are

| Folder | Content |
|---|---|
| `server/` | Rust API, worker, admin screen, operations and deployment |
| `clients/desktop/` | The macOS and Windows app (Electron and React) |
| `clients/engine/` | Rust engine of the app |
| `clients/caption-engine/` | Caption writer of the apps |
| `clients/shared-processing/` | Person detection (YOLO11n, ONNX Runtime) |
| `clients/shared/` | What the apps of both systems and the engine read: the script for the browser, the model, licenses, icons, test photos |
| `clients/{mac,windows}/` | Photo processing and packaging of one system |
| `ui/` | Screen parts shared by the app and the server |
| `scripts/`, `release.json` | Version, tests, installers, publishing |

`server/SPECS.md` is the authority on requirements and rules. `API.md` holds routes
and formats, `operations/README.md` installation, backups and updates, and each `README.md`
how to use its component. Change SPECS only for a change of behavior that the owner asked for.

**`ROADMAP.md` is the owner's plan by version, and the only one.** Read it before you start
something new: do what belongs to the present stage, leave the rest for its own, and ask the
owner before you move work to another stage or drop it. Tick what is finished there.

Before deleting anything under `{mac,windows}`, check that the builds, tests,
`scripts/` and installation steps do not read it. A search by name is not enough.

## Branches and checks

- Work on a branch and merge into the one that `release.json` names (`branch`) after an
  independent review.
- Before publishing, run `scripts/release-mac.sh` and `scripts/release-windows.ps1` on real
  machines too. Never run code from an outside pull request on the owner's machines.
- The client, the server and the database have versions of their own, and a contract number says
  which clients and servers fit. Raise what `VERSIONS.md` says. `node scripts/release.mjs` checks
  that every file carries the numbers of `release.json`.
- Test what changed and what depends on it. Say what was built, tested, installed and seen
  working in real use; these are different things.

## Data and safety

- The photo files on the NAS are the originals; the database holds facts about them. A photo
  counts as saved only after the server has verified the archived file.
- The clients never open the NAS or the database. They ask the server through its contract
  (`crates/core`, `API.md`), also for a photo they want to look at. Only what has to happen on
  the computer itself, judging and captioning photos, happens there. Do not give a client a
  path, a password or a library to go around the server; `engine/tests/boundary.rs` fails.
- Keep accepted photos and metadata, the app's login and enrollment, preferences, work in
  progress and the newest complete backup set. No global Docker or cache pruning. No direct production SQL repair and no hand edits of journals.
- Do not change production, or collect from the social platform with the owner's account, unless the
  owner asked for it.
- Test databases have names ending in `_dev` and are dropped afterwards. Delete the temporary
  files you made.
- Never print or commit credentials or private state. This repository is made to be public:
  no real address, domain, account, computer or profile name in code, tests or documents.
  They are settings of one installation. Use `192.168.0.x`, `example.com`, `sample.account`.

## Code

- One place for each business rule. Cohesive modules with narrow typed interfaces; no SQL or
  secrets in the clients.
- No new database, table or compatibility copy without a stated need.

## Communication

Use Korean or English only. Keep Unicode filenames and captions exactly as stored.
What a person reads stands in the code in English, in `say!` (Rust) or `say` (TypeScript), and its
Korean in a catalog: `server/crates/language/ko/*.json`, `ui/src/words/ko.json`. Say the whole
sentence in one phrase with `{names}` for its values. Never join pieces of sentences: another
language has another order. Without a choice everything speaks English; the tests run in Korean
(`MUSELENS_LANGUAGE=ko`). `guide/` is English and `guide/ko/` Korean: change both together.
`release.json` tells what is new in both, in `notes` (Korean) and `notes_en`.
By decision of the owner no document, release note or description of the repository names the
service that the photos come from: write "a well-known social platform" (잘 알려진 소셜 플랫폼), then
"the platform". Only the screens name it, where a person has to know which site it is, and the code.
Take the tables of situations from `ui/src/words/situations.ts`.

## Tidy code (정리된 코드)

`node scripts/tidy.mjs` takes two seconds. Run it before every pull request: it is also the first
step of `scripts/check-mac.sh` and `scripts/check-windows.sh`. It finds what nobody calls (Rust,
TypeScript, SQL, styles, libraries), files that grow beyond their ceiling, a layer that reaches
upwards, and addresses, folders or names of one installation in the code. By decision of the
owner no such value stays in the code from 1.00.00 on: it comes from the settings.

- `scripts/tidy.json` says what may stay and why. Take an entry out when it is not needed any more.
- Do not raise a ceiling to pass. Move a part with a meaning of its own out of the file. Do not
  cut one apart only for its length.

## What never leaves (민감한 정보)

By decision of the owner no key, password, private address, name of a person or collected photo
gets into git or into an image. `node scripts/guard.mjs on` turns on the hooks that look before a
commit and a push; `tidy.mjs` does it by itself the first time.

- Names of people, computers and profiles stand in a list outside of the repository
  (`~/.config/muselens/private-words.txt`). Without it nothing can be pushed to the public one.
- Never go around the hooks with `--no-verify`. The push looks at every new commit again. What was
  committed once has to leave the commit; taking it out in a later one is not enough.
- A new picture needs its line in `scripts/pictures.json`, after somebody looked at it.
- An image holds only what `server/.dockerignore` names. `node scripts/guard.mjs folder PATH` looks
  into an app or an image that was unpacked.

## Command line and logs (명령줄과 기록)

Binding from 0.00.13 on, by decision of the owner: **whatever a person can do or see on a
screen of the server or the app, `muselens` can do and show without the screen, and it leaves
a record.** A feature without its command is not finished.

1. A command takes the way of the screen. `muselens server` calls the same `/web/v1` routes;
   `muselens app` hands the running app the same `Command` or `ProfileRequest` that a button
   does. Rules, limits and texts stay in the server or the app, never in the command line.
2. There is no switch around request limits, rests or the protection of the account, and none
   may be added. The one exception, by decision of the owner, is developer mode
   (`server dev-mode`): for two hours it sets aside the hours, the day, the time between
   posts and the rests, but never the limits of an hour and of three, the slow factor or a wait after a 429.
3. Names, options, answers and exits follow [COMMANDS.md](COMMANDS.md), for `muselens`,
   `muselens-ops` and the scripts alike. What they share is in `crates/terminal`: take it from
   there and do not write a second one.
4. Records are JSON lines with time, what happened, why and how it ended. An event of the server
   begins with `event = "a_name"`, and its fields stand in `server/crates/logs/src/fields.rs`.
   They never hold a password, token, cookie, connection code or request body, nor the name of
   an account, a post, a file or a folder: those have numbers. Files end at 10 MB or three
   days, ten a source, and are gone after 30 days.
5. Tests hold this up. `everything_the_screens_can_do_has_a_command` (`crates/http`) fails for
   a server route without a command. `desktop/tests/command-line.test.mjs` fails for a command
   or screen of the app that is missing in `server/crates/cli/app-commands.txt`, and
   a test of `muselens-cli` for a line there that the program does not send.
   `the_commands_keep_the_rules_of_commands_md` fails for a command that goes its own way, and
   `tidy.mjs` for a script. Do not add an
   exception to pass; add the command.
6. Try a change without its screen first: `server/tests/command-line.sh` against real
   services and a disposable database, `desktop/tests/command-line.mjs` against the real app.

## macOS and Windows

The two systems are one app with the same rules. What truly differs lies behind one place each:
`engine/src/platform/` in Rust and `desktop/src/host/` in the app. Other code does not ask for
the system to decide a rule. Run `bash scripts/check-windows.sh` and `bash scripts/check-mac.sh`
on Linux before a pull request that touches the clients or the command line. They compile for
each system and run nothing there.

While you work, before a pull request and before an installation, run `node scripts/check.mjs`, not
everything. It runs only the tests of the parts that you changed and of the parts that use them, and
leaves out what passed with these files; `--preview` says which. A change of core, the contracts or
the database runs everything by itself. By hand (`--all`) only before publishing.
