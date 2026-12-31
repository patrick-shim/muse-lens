# Every profile of a real backup

Before a version is put into use: `run.sh` restores a backup of the real database and lets the real
app start, or go on with, every profile in it. A made-up database has no work that an older version
left behind, and that is what stops a collection.

```sh
bash tests/all-profiles/run.sh ACCOUNT@SERVER /path/on/the/server/BACKUP.dump SERVER_COMMIT APP_COMMIT
bash tests/all-profiles/run.sh … SERVER_COMMIT APP_COMMIT 12,34   # only these profile ids
```

`SHARDS=8` copies work side by side, each with a database, server, app and archive of its own. `EXTRA=30`
is the number of stops at any moment in each of them, and 0 leaves that part out.
`CLOSED="address:port …"` names further addresses that the test must not reach, such as the real database. `OUT` is the file for the results.
`SEED` chooses the same profiles and moments again. `KEEP=1` keeps everything on the server when the test failed, until the cause is found.

What it does in each copy:

1. The app gets the journals that the owner's app would still have, one for each collection that ran and did not finish.
2. Every profile is started, has to save a photo or have nothing to do, and is left again.
3. Photos of finished posts are deleted, and the collection goes on. The server has to see it.
4. Another profile is chosen again and again, a third of the time within half a second.
5. Photos are deleted again, the job is ended, and the next one has to bring them: 20 posts at most, and after the new posts.
6. The records are compared with each other and with the files.

- **It touches nothing real.** The networks have no way out, and it does not start when it finds one. The platform is
  the one of this folder. The archive has the names, sizes and times of the photos and no content.
- **It stays on the server.** The restored database and its passwords are made there and deleted at the end, also after
  a failure. A run that was cut off by force leaves `~/.cache/muselens-all-profiles`; `there.sh down muselens-all-profiles` removes it.
- **Results have numbers for names.** They still do not belong in the repository.

It cannot show that a photo fetched again has the content of the lost one, or how the real platform behaves.
