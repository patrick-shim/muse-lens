# Desktop app

One Electron app for macOS and Windows with the screens of `ui`.

`node scripts/build.mjs [--platform mac|windows]` builds the screens, the native host of that
system and the shared engine around them. It keeps the data folder of the earlier app, so the
connection, the Instagram login and recovery stay.

`src/host/` is the host: the Instagram page, the engine and the files they share. It is one
program for both systems. What macOS and Windows do in their own way is named in
`src/host/system.ts` (private files, how a program is started and ended, the caption computers)
and answered in `src/host/mac/` and `src/host/windows/`. A new difference goes there, never as a
question about the system in the shared code. `src/host/programs.ts` names our programs.
The tests in `tests/host/` run on every system with the answers in `tests/host/system.mjs`.

Unpackaged, it needs `MUSELENS_HELPERS` (folder of the engine programs),
`MUSELENS_RESOURCES` (processing resources) and, for tests, `MUSELENS_DATA`.

Not in the new screens yet: outside caption services with a key,
moving stopped posts by hand and the developer checks of the old menu.

```sh
npm ci
npm start           # build and open
npm test            # types, build, rules of the screens, the menu and the icons
npm run test:app    # real Electron with an empty data folder: screens, closed connections
```

`node tests/pictures.mjs <folder> [state ...]` draws the collect screen in each of its states
from invented data, in both themes and several sizes. Look at them after a change. Without a
display use `xvfb-run -a npm run test:app`.

## Command line

`muselens app` does what the window and the tray do, with the app running and its window
closed. It is in the installed app: `MuseLens.app/Contents/Helpers/muselens` on the Mac,
`resources\helpers\muselens.exe` beside `MuseLens.exe` on Windows.

```sh
muselens app start                     # without its window
muselens app status --watch
muselens app collect ACCOUNT --wait --timeout 600
muselens app logs --follow
muselens app machine                   # what the ticker below the menu tells of this computer
muselens app photo-trial start --count 500 --wait   # judges saved photos on this computer
muselens app photo-trial show --from 0.2            # what that line would save
muselens app photo-choice any_trace --from 0.2      # draws it for all computers
muselens app speed fast                # slow, normal or fast, for all computers
node tests/command-line.mjs ../../server/target/debug/muselens   # the whole way
```

The running app listens in `Operations/Control` of its data folder, for the same person of the
same computer only (`src/main/control.ts`). Requests go through `src/main/requests.ts`, as those
of the window do. Records are in `Operations/logs`, without anything private: `app`, with every
error and why a run ended, and on the Mac `captions`. An update
does not wait for an open `muselens`; on Windows it moves its file aside. The rule for new features is in the `AGENTS.md` of the
repository, "Command line and logs".

## Installers

`.github/workflows/desktop.yml` (started by hand) makes the installers:
`MuseLens-<version>-mac-arm64.dmg` and `MuseLens-Windows-Setup.exe`. Both are unsigned. The
packagers lie in `clients/{mac,windows}` (`DesktopClient/scripts/package.mjs`,
`Scripts/`), and `tests/installed.mjs` checks the installed app, on Windows also the update
from 0.00.10 and the way back.

- Updates: `src/main/updater.ts` asks every ten minutes, through the engine, for a newer
  release from the server. It installs one while the owner is away: a run pauses after the post
  it is at, a copy of the engine (`engine/src/update`) replaces the app after its end, starts
  the new one and brings the old one and its data back unless the server answers it within five
  minutes. What it keeps is in `<data folder>-updates`, with `update.log` and `last.json`. A
  release that did not work is tried again after a day, three times. `engine/tests/update_installed.rs`
  checks this with the real packages in `desktop.yml`.
- To use a change on your own Mac before it is published: `scripts/try-mac.sh`, and `scripts/try-mac.sh back`.
- Without GitHub: `scripts/release-mac.sh` and `scripts/release-windows.ps1` test and package on a
  person's own computer. They leave the installed app, its data and Instagram alone.
- The version, the build and what is new (`notes`) come from `release.json`, for the app, the
  command line and the release. `node scripts/release.mjs --next 0.00.12` raises the version and
  empties the notes: write them and run `--sync`. The bar always shows the version, and behind it
  is a card with the rest (`Version.tsx`, `muselens app update show`).
- Windows: the same setup identity as 0.00.10, in a folder of its own name. The app removes the
  former folder once it works. A lower build is refused, so going back means removing the app
  first. That leaves the data.
- macOS: `MuseLens.app` with the bundle ID of the old `MuseLens.app`, beside it.
- The name that people read and the home of the releases are `name` and `repository` in
  `release.json`; `scripts/release.mjs` says what to do after a change. The bundle ID and AppId
  keep the earlier name, as updates depend on them; from 0.00.13 on the updater also takes
  `kr.co.neostation.MuseLens`. On macOS a new name is a new file, so the app moves
  `MuseLens.app` beside it into the trash (`src/main/former-app.ts`).
- The data folder is `~/Library/Application Support/MuseLens` or `%LOCALAPPDATA%\MuseLens`. Data
  of a version before 0.00.13 moves there with everything beside it, once, at a start after the
  update was confirmed; until then the former folder stays in use, so the way back finds the
  login. Once the app is connected it removes the other former traces. The engine does it
  (`engine/src/former`), `src/main/former.ts` says when, `muselens app folder` shows it, and
  `tests/moving.mjs` tries it, on Windows `tests/moving-windows.mjs`. The code goes when no computer has such a version any more.
- The first start of a version copies the data folder to `<data folder>-before-<version>`
  (`src/main/data-copy.ts`). To go back, quit, put that copy in place of the data folder and
  start the earlier app. The two apps share one folder, so only one may run. On the Mac stop
  the caption worker first, as its files lie in the same folder.

## Layout

| Path | Holds |
|---|---|
| `src/shared/view.ts` | What screens, tray and notifications show and what can be asked. `engine-backend.ts` produces it |
| `src/shared/presentation.ts`, `icons.ts` | Rules of the menu, the four icon forms, progress, notifications |
| `src/main/engine-view.ts`, `photos.ts` | From the state of the host and the live news of the engine to that view |
| `src/main/photo-trial.ts` | Trying the line of the person check: photos come from the server, the engine judges them here (`--try-photos`), nothing saved changes |
| `src/main/machine.ts` | How busy the computer is, for the ticker below the menu: the engine measures (`machine`), only while the window shows |
| `src/main/directory.ts` | The profiles of the server: held list, changes through the engine (`--profile-request`) |
| `src/main/main.ts`, `tray.ts` | Window, menu bar or tray, sleep blocker |
| `src/renderer/` | The screens |
