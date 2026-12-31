# The MuseLens guide

*[한국어](ko/README.md)*

This app gets the photos of accounts on a well-known social platform that allowed you to, and collects them in the storage
at your home. If you are new here, follow the parts in order. At the end your first photos are saved.

1. [Install the server](server.md): a Linux computer at home that is always on. You do this once.
2. [Install the app and get your first photos](app.md): the Mac or Windows PC that gets the photos. There can be several.
3. [Look after it](care.md): updates, backups, restoring, and what to do when something is wrong.

## How it works

- **The app** opens new posts in a browser that is signed in with your account, gets the photos, picks
  those with people in them and sends them to the server. The login stays on that computer.
- **The server** looks after the profiles and the settings, makes sure that no photo is saved twice, and puts
  the photos into the photo folder.
- **The photo folder** holds the originals. It is a shared folder of a NAS or a disk of the server.

## What you need

| | What you need |
|---|---|
| Server | A computer with a 64-bit Intel or AMD processor (x86-64) and **Ubuntu 22.04, Debian 12 or later**, with Docker Engine and Docker Compose 2.24 or later. A small one is enough: it was tried with 2 processor cores, 4 GB of memory and a disk of 30 GB |
| Photo folder | A shared folder of a NAS that is connected to the server, or a disk of the server |
| Mac | Apple silicon (M1 or later) with macOS 14 or later |
| Windows | Windows 10 (2004) or later, or Windows 11, on Intel, AMD or ARM |
| Account | An account of yours on that platform that can see the photos |

Installing the server in Docker Desktop, or in the Docker of a NAS, has not been tried.

The server and the apps have to be in the same home network or VPN. Never open the address of the server to the
internet.

## Language

MuseLens speaks English. For Korean, choose **한국어** at **Settings → Language** in the app, or for all computers and
the server screens at once in the settings of the server (**Settings → Apps**). An app or a server that was there before MuseLens
spoke English stays Korean until you change it there.
