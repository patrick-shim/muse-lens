# Desktop app

One Electron app for macOS and Windows with the screens of `ui`.

`node scripts/build.mjs [--platform mac|windows]` builds the screens, the native host of that
system and the shared engine around them. It keeps the data folder of the earlier app, so the
connection, the login to the social platform and recovery stay.

`src/host/` is the host: the page of the platform, the engine and the files they share. It is one
program for both systems. What macOS and Windows do in their own way is named in
`src/host/base/system.ts` (private files, how a program is started and ended, the caption computers)
and answered in `src/host/mac/` and `src/host/windows/`. A new difference goes there, never as a
question about the system in the shared code. `src/host/base/programs.ts` names our programs.
The tests in `tests/host/` run on every system with the answers in `tests/host/system.mjs`.
Tests start Electron only by way of `tests/fixtures/electron.mjs`: its windows are real, but nobody
at the computer sees them. What needs a window that is seen, one that covers another, runs on
Linux, and elsewhere only with `MUSELENS_TESTS_MAY_SHOW=1`.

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
The setup of Windows puts that folder into the `Path` of the user, and removing the app takes it out.
The Mac has no setup that could, so its owner makes a link once (`guide/app.md`).

```sh
muselens app start                     # minimized; --window opens it too
muselens app window                    # are the windows open, and how long until they are minimized; open, minimize (all)
muselens app auto-minimize 3           # after so many minutes without use: off, 1, 3 or 5
muselens app start-minimized on        # or off
muselens app detailed-tracing on       # to look for the cause of a problem, from the next job on
muselens app log-sending               # does the log reach the server, and what waits; on, off, --level debug, --keep-mb 50
muselens app server-screen gallery      # a screen of the server in a window of the app: progress, cleanup, profiles, computers, settings
muselens app status --watch
muselens app collect ACCOUNT --wait --timeout 600
muselens app logs --follow             # once they arrive in the central log: warnings, errors, and what came before an error
muselens app logs --job JOB            # one job, with the number that the server has for it
source <(muselens completions zsh)     # Tab writes the rest of a command; also bash, fish, powershell
muselens app computers                 # what each connected computer collects, and how far it is
muselens app faces                     # where the picture of each profile is from: the server, this computer or nowhere
muselens app machine                   # what the ticker below the menu tells of this computer
muselens app photo-trial start --count 500 --wait   # judges saved photos on this computer
muselens app photo-trial show --from 0.2            # what that line would save
muselens app dropped --profile ACCOUNT # photos that were not saved lately, and where their small pictures lie
muselens app profiles retry ACCOUNT --post CODE --slide 3   # saves one of them in the next collection
muselens app photo-choice any_trace --from 0.2      # draws it for all computers
muselens app speed fast                # slow, normal or fast, for all computers
muselens app speed --no-day-limit-until "2026-01-31 13:00" # at most 24 hours ahead; --day-limit ends it
muselens app hours --windows 10-13,17-22 # between 8 and 22 (time zone of the server); --off for the whole day, --once, --keep
muselens app hours --begin-now         # begins today at once, also what was paused; never from 22 to 8
muselens app hours --free-until "2026-01-31 13:00" # the whole day, 8 to 22, until then
muselens app captions show             # the computers that write captions, and those that are only offered
muselens app captions accept http://PC:11434 # uses an offered one: photos go there from now on
node tests/command-line.mjs ../../server/target/debug/muselens   # the whole way
```

The settings are kept by the server (`src/main/server/app-settings.ts`), the caption computers too. An app
follows their limit, order and names by itself. A computer or a model that was put into the setting
elsewhere is only offered until its owner accepts it here (`src/main/captions/caption-changes.ts`).

The running app listens in `Operations/Control` of its data folder, for the same person of the
same computer only (`src/main/requests/control.ts`). Requests go through `src/main/requests/requests.ts`, as those
of the window do. Records are in `Operations/logs`, without anything private: `app`, with every
error and why a run ended, and `captions`. An update
does not wait for an open `muselens`; on Windows it moves its file aside. The rule for new features is in the `AGENTS.md` of the
repository, "Command line and logs".

## Installers

`.github/workflows/desktop.yml` (started by hand) makes the installers:
`MuseLens-<version>-mac-arm64.dmg` and `MuseLens-Windows-Setup.exe`. Both are unsigned. The
packagers lie in `clients/{mac,windows}` (`DesktopClient/scripts/package.mjs`,
`Scripts/`), and `tests/installed.mjs` checks the installed app.

- Updates: `src/main/upkeep/updater.ts` asks every ten minutes, through the engine, for a newer
  release from the server. It installs one while the owner is away: a run pauses after the post
  it is at, a copy of the engine (`engine/src/update`) replaces the app after its end, starts
  the new one and brings the old one and its data back unless the server answers it within five
  minutes. What it keeps is in `<data folder>-updates`, with `update.log` and `last.json`. A
  release that did not work is tried again after an hour and then after a day, three times in all. `engine/tests/update_installed.rs`
  checks this with the real packages in `desktop.yml`.
- To use a change on your own Mac before it is published: `scripts/try-mac.sh`, and `scripts/try-mac.sh back`.
- Without GitHub: `scripts/release-mac.sh` and `scripts/release-windows.ps1` test and package on a
  person's own computer. They leave the installed app, its data and the platform alone.
  `release-windows.ps1 -Mode update` tries the whole update of an installed app in Windows Sandbox,
  with the script that `desktop.yml` runs too (`clients/windows/Scripts/Test-Update.ps1`).
- The version, the build and what is new (`notes`) come from `client` in `release.json`, for the
  app, the command line and the release. When and how to raise them: `VERSIONS.md`. The bar always shows the version, and behind it
  is a card with the rest (`Version.tsx`, `muselens app update show`).
- Windows: a lower build is refused, so going back means removing the app first. That leaves the
  data, but the settings of the app start with their defaults there: they are in `settings.json`
  and on the server, which an earlier version does not know.
- The name that people read and the home of the releases are `name` and `repository` in
  `release.json`; `scripts/release.mjs` says what to do after a change. The bundle ID
  `kr.co.neostation.MuseLens` and the AppId of the setup stay, as updates depend on them.
- The data folder is `~/Library/Application Support/MuseLens` or `%LOCALAPPDATA%\MuseLens`
  (`server/crates/core/src/computers/app_folder.rs`); `muselens app folder` shows it. Versions
  before 0.00.14 had other names. 0.00.51 is the last one that takes over what they left.
- The first start of a version copies the data folder to `<data folder>-before-<version>`
  (`src/main/upkeep/data-copy.ts`). Once that version is confirmed and connected, the copies of
  earlier versions go, so one stays. To go back, quit, put that copy in place of the data folder and
  start the earlier app. The two apps share one folder, so only one may run. On the Mac stop
  the caption worker first, as its files lie in the same folder.

## Layout

| Path | Holds |
|---|---|
| `src/shared/view.ts` | What screens, tray and notifications show and what can be asked. `collecting/whole-view.ts` puts it together |
| `src/shared/presentation.ts`, `icons.ts` | Rules of the menu, the four icon forms, progress, notifications |
| `src/main/collecting/engine-view.ts`, `photos/photos.ts` | From the state of the host and the live news of the engine to that view |
| `src/main/photos/photo-trial.ts` | Trying the line of the person check: photos come from the server, the engine judges them here (`--try-photos`), nothing saved changes |
| `src/main/photos/dropped.ts` | Small pictures of the photos that were not saved because nobody was seen in them: the last 300, for two weeks, only on this computer, and which of them the owner asked for |
| `src/main/base/machine.ts` | How busy the computer is, for the ticker below the menu: the engine measures (`machine`), only while the window shows |
| `src/main/server/directory.ts` | The profiles of the server: held list, changes through the engine (`--profile-request`) |
| `src/main/server/computers.ts`, `src/shared/computers.ts` | What each connected computer collects, for the row on the collect screen: asked every 20 seconds while the window shows, and by `muselens app computers`. A server from before this has no answer, and the screen is as it was |
| `src/main/photos/faces.ts`, `src/main/photos/face-files.ts` | The picture in the circle of each profile. The server chooses the photo, so every computer shows the same one: asked every hour while the window shows, and by `muselens app faces`. Each picture is fetched once and kept in `profile-faces`. A profile that the server has no photo of, or a server from before this, leaves the photo of this computer, and else the first letter |
| `src/main/window/presence.ts` | Whether the window is open: only the owner opens it, and it is minimized after a time without use. What the app and its pages do is no use |
| `src/main/window/server-screens.ts` | The screens of the server in a window of their own: only with the key that the server vouched for just before, without anything of the app, and leading nowhere else. A server from before this, or one that went back to such a version, opens in the browser |
| `src/main/main.ts` | The app from its first line on, step by step. The steps are in `src/main/startup/` |
| `src/main/startup/` | `data-folder.ts`, `alone.ts`: the data and the only copy that runs. `start.ts`: the window first, then the engine. `follower.ts`: what follows every change, such as the tray, the sleep blocker and the notifications. `running.ts`: what runs already. `trouble.ts`, `quitting.ts`: errors and the end |
| `src/main/window/app-window.ts`, `main-window.ts`, `requests/bridge.ts` | The window with all that looks after it; how it is made, and its menu; what the screens may ask for |
| `src/renderer/` | The screens |
