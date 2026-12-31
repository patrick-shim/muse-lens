# MuseLens

*[한국어](README.ko.md)*

MuseLens collects photos from a well-known social platform into the storage at your home, from accounts that allowed you to. The app opens posts in a
browser that is signed in with your account, gets the original photos, picks those with people in them and sends them to your
server. The server looks after the profiles and the work, keeps every photo only once, checks the files and saves them on the NAS.
The NAS holds the originals, PostgreSQL only what is known about them.

**The [guide](guide/README.md) tells you how to install and use it**, step by step from the server to the first photo, updates,
backups and restoring. The app, the server and the commands speak English or Korean.

| Folder | What is in it |
|---|---|
| [guide](guide/README.md) | The guide for new users, also [in Korean](guide/ko/README.md) |
| [clients](clients/README.md) | The macOS and Windows app and its engine |
| [server](server/README.md) | The server in Rust, its screens, installation and operation |
| `ui` | The parts that the app and the server screens share |
| `scripts` | Checks, building, installing, publishing |
| `tests` | Tests that run the server, the app and an invented social platform together |

## Documents

- [STRUCTURE](STRUCTURE.md): where which code is, and what it may call (Korean)
- [ROADMAP](ROADMAP.md): the plan for each version (Korean)
- [COMMANDS](COMMANDS.md): the rules of the command line (Korean)
- [SPECS](server/SPECS.md): requirements and rules, which everything else follows
- [API](server/API.md): the routes and formats of the server
- [Operations](server/operations/README.md): installation, backups, updates
- [AGENTS](AGENTS.md): the rules for working on the code
- [SECURITY](SECURITY.md): how to report a security problem privately

## Versions, tests, publishing

The versions of the app, the server and the database, and the name of the product, are decided in [release.json](release.json) alone.
[VERSIONS.md](VERSIONS.md) (Korean) says when to raise which. `node scripts/release.mjs` checks that all files agree. Raise what you
changed locally with `--raise`, and only what you publish with, for example, `--next client 0.00.26`.

- Find unused code, files that are too large, layers that call upwards and settings in the code: `node scripts/tidy.mjs`
- Try the app on your own Mac before publishing: `bash scripts/try-mac.sh`. Go back to the published app, with the data from just
  before the last trial: `bash scripts/try-mac.sh back`
- Try the server on your own server before publishing: `bash scripts/try-server.sh ACCOUNT@SERVER` (later without the name). Go back to
  the server that ran just before: `bash scripts/try-server.sh back` (it stops, and changes nothing, if the database differs). Go back
  to the published server and its database: `bash scripts/try-server.sh published`. With both, the server comes first:
  `bash scripts/try-server.sh && bash scripts/try-mac.sh`
- Mac: `bash scripts/release-mac.sh test|package <new folder>`
- Windows: `pwsh -File scripts\release-windows.ps1 -Mode test|package -Work <new folder>`. Whether an installed app changes to the
  next version by itself, and comes back if that fails (only inside Windows Sandbox): `-Mode update -Package <folder of package> -Work <new folder>`
- Publishing: when a new version reaches main, `.github/workflows/build.yml` builds and tests all files on the machines of GitHub.
  Running `.github/workflows/release.yml` on main then only signs and uploads them. The files for the server, Mac and Windows always
  go out together.

## License

[AGPL-3.0](LICENSE). The YOLO11n model that recognizes people is under AGPL-3.0, so the whole repository is. The notices of the other
libraries and fonts are in `THIRD-PARTY-NOTICES.txt` of the installed app and in `muselens licenses`.
Only get photos of accounts that allowed you to. This is a personal project that has nothing to do with the platform.
