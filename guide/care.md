# 3. Look after it

*[한국어](ko/care.md)*

Usually there is nothing to do. The server and the apps change to new versions by themselves and make a backup every day. If
something is wrong, **Overview** on the server screens and **Status** in the app tell you why and what to do.

Type the commands below in a terminal of the server, with the account that installed it.

## Updates

- **The server** looks for a new version every few minutes. It checks the signature of the release, finishes its work, makes a
  backup and changes. If the new version does not start well, it goes back to the one before.
- **The app** gets the new version from the server once the server has changed. It changes while you are not using the computer,
  and goes back to the earlier app and its data if it cannot reach the server. To change at once, click the version number in the app, then
  **Change now**.
- **Sometimes the server screens ask you.** A version that changes the structure of the database waits until you click **Install**.

To see how it is going:

```sh
systemctl list-timers 'muselens-*'
sudo journalctl -u muselens-update --since -1h
```

## Backups

The server makes a backup every night and keeps the newest seven in `~/muselens/backups`. Once a month it restores one into a
temporary database to see that it really works. A backup holds **the records and the settings, but not the photos.** Back up the photo
folder in another way, for example with what your NAS offers.

```sh
~/muselens/bin/muselens-ops backup --scheduled
~/muselens/bin/muselens-ops recovery-key
```

The first line makes a backup now. The second tells you whether the backups are locked.

### A second copy on another disk

If the disk of the server breaks, the backups on it are gone too. Name **a folder on another disk**, such as one on a NAS, and
the daily backup is copied there as well. It must not be inside the photo folder. An example is `/mnt/nas-backup/muselens`.

```sh
echo 'MUSELENS_BACKUP_COPY_DIR=/mnt/nas-backup/muselens' >> ~/muselens/settings/operator.env
~/muselens/bin/muselens-ops backup-copies --mark
~/muselens/bin/muselens-ops backup-copies --now
~/muselens/bin/muselens-ops backup-copies
```

It works if the last line answers with the name of the backup and `"problem":null`.

## Restoring

First look at what you lost. **Whatever happened, do not delete or move the photos in the photo folder.**

### When you replace a Mac or PC

[Install the app and connect it](app.md) on the new computer. When you accept it at **Computers** on the server screens, open **If it
replaces a computer** and choose the old one. Its work and its settings then continue on the new one. You have to sign in to
the social platform again.

### When only the database is lost

Do not do this while the database is alive. Its records are newer than any backup.

1. Stop the server.

   ```sh
   docker stop muselens-backend-1
   ```

2. Find the name of the newest backup, and look at what would be done.

   ```sh
   ls -t ~/muselens/backups/*.dump | head -1
   ~/muselens/bin/muselens-ops restore --backup ~/muselens/backups/BACKUP.dump
   ```

3. If that is right, add `--yes` to restore it, and start the server.

   ```sh
   ~/muselens/bin/muselens-ops restore --backup ~/muselens/backups/BACKUP.dump --yes
   docker start muselens-backend-1
   ```

4. Continue with [after restoring](#after-restoring).

### When the computer of the server is lost

You need two things: **a locked backup from another disk** (three files with the same name, `.dump`, `.dump.sha256` and
`.dump.manifest.json`) and **the recovery key that you saved**.

1. Make sure that the old computer is off and will not start again. Two servers must never run at once.
2. Prepare the new computer as in [before you begin](server.md#before-you-begin), with Docker and with the photo folder **in the same
   place as before**. If you can, use the same account name and the same address as the old server. Connect the folder of the second
   copy in the same place, too.
3. Get `server.tar` of the [newest release](https://github.com/patrick-shim/muse-lens/releases/latest) and unpack it.

   ```sh
   cd ~
   curl -fLO https://github.com/patrick-shim/muse-lens/releases/latest/download/server.tar
   mkdir package && tar -xf server.tar -C package
   ```

4. Restore the settings. When the command waits, paste the recovery key and press Enter. The first line only looks, the second
   restores.

   ```sh
   package/bin/muselens-ops restore-settings --backup /mnt/nas-backup/muselens/BACKUP.dump --key-file -
   package/bin/muselens-ops restore-settings --backup /mnt/nas-backup/muselens/BACKUP.dump --key-file - --yes
   ```

5. Put the backup into its place and restore the database.

   ```sh
   mkdir -m 700 ~/muselens/backups
   cp /mnt/nas-backup/muselens/BACKUP.dump* ~/muselens/backups/
   chmod 600 ~/muselens/backups/*
   package/bin/muselens-ops --project-root ~/muselens --environment-file ~/muselens/settings/operator.env restore --backup ~/muselens/backups/BACKUP.dump --yes
   ```

6. Install the server, and register the updates and the backups again.

   ```sh
   package/bin/muselens-ops install --home ~/muselens --package server.tar --yes
   package/bin/muselens-ops units --home ~/muselens | sudo sh
   ```

   The recovery key stays the same. You do not need a new one.

### After restoring

1. Sign in to the server. A password that you changed on the screen is not in the backup. If you lost the computer of the server,
   sign in with the password from the installation (`~/muselens/settings/admin_password`) and change it again.
2. The apps ask to be connected again by themselves. Compare the numbers at **Computers** and accept them one by one.
3. Compare the records with the photo folder. No photo is changed. The third line adds photos to the records that were saved
   after the backup.

   ```sh
   docker exec muselens-backend-1 muselens server database verify
   docker exec muselens-backend-1 muselens server archive check --preview
   docker exec muselens-backend-1 muselens server archive check
   ```

## When something is wrong

| What you see | What to do |
|---|---|
| The app says that it cannot reach the server | See whether the server is on, and in the same network or VPN. If its address opens in your browser, click **Settings → Server → Check again** in the app |
| The app does not begin because it has no settings from the server | See whether the server is on, wait a moment and click again |
| The social platform asks you to confirm something | Answer it yourself: in **Settings** of the app, choose to open the page of the platform yourself |
| It rests in the middle of collecting | Nothing is broken. It continues by itself at the time on the screen. Hurrying can get your account blocked |
| It says that something is wrong with the photo folder | See whether the NAS is on and connected at `/mnt/photos`. When it is back, everything continues by itself |
| You forgot the password of the administrator | Write a new one (14 characters or more) into `~/muselens/settings/admin_password` and run `docker restart muselens-backend-1` |
| `prepare` says that it does not know the address of this computer | Name it yourself, for example `--address 192.168.0.10` |
| `GLIBC_… not found` | Your Linux is too old. See [what you need](README.md#what-you-need) |

If you cannot tell what is wrong, look at the whole state of the server at once.

```sh
docker exec muselens-backend-1 muselens server report
docker ps --all
```

**Status → Make a diagnostic report** in the app puts the state of the app and the server into one file, without passwords and
photos. Anybody can read the [issues on GitHub](https://github.com/patrick-shim/muse-lens/issues), so read the file once before you attach
it, and take out things such as account names. Do not put there what others could misuse:
[report it privately](../SECURITY.md).

## When you stop using it

- **Mac:** quit the app and delete it from the Applications folder. The login and the records of the app stay in
  `~/Library/Application Support/MuseLens`. Delete that folder as well if you will not use the app again.
- **Windows:** remove MuseLens at **Settings → Apps**. The folder `%LOCALAPPDATA%\MuseLens` stays.
- **Server:** this only stops it. The records and the photos stay as they are.

  ```sh
  sudo systemctl disable --now muselens-update.timer muselens-update.path muselens-backup.timer
  docker stop muselens-backend-1 muselens-database
  ```

There is more about settings and reasons in [the operations manual of the server](../server/operations/README.md).
