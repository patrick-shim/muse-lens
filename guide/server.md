# 1. Install the server

*[한국어](ko/server.md)*

Once Docker and the photo folder are ready, one command does the rest. Type all commands in a terminal of the Linux
computer that will be the server.

## Before you begin

1. **Install Docker.** On [Docker's page](https://docs.docker.com/engine/install/) choose the Linux that you have, and do what
   it says at **Install using the apt repository**. That installs Docker Engine and the Compose plugin. Then let your account use Docker, sign out and sign in again.

   ```sh
   sudo usermod -aG docker "$USER"
   ```

   After signing in again, check it. Both have to answer without an error.

   ```sh
   docker ps
   docker compose version
   ```

   This account, and not `root`, installs the server and looks after it. An account that may use Docker can do anything on
   that computer, so do not share it with others.

2. **The photo folder.** This guide calls it `/mnt/photos`. Your account has to be able to write in it.

   - On a disk of the server:

     ```sh
     sudo mkdir -p /mnt/photos && sudo chown "$USER" /mnt/photos
     ```

   - On a NAS: run `sudo apt install cifs-utils` once, and add the folder to `/etc/fstab` so that it is connected again after a
     restart. This is an example for an SMB share. First write the account and the password of the NAS into a file that only
     `root` may read, as two lines: `username=…` and `password=…`.

     ```sh
     sudo install -m 600 /dev/null /etc/nas-login
     sudo nano /etc/nas-login
     ```

     Then open `/etc/fstab` with `sudo nano /etc/fstab` and add this line at its end. Change the address, the name of the share
     and `1000` (what `id -u` answers).

     ```text
     //192.168.0.20/photos /mnt/photos cifs credentials=/etc/nas-login,uid=1000,gid=1000,_netdev,nofail 0 0
     ```

     Connect it. The last command has to answer with the line of your NAS.

     ```sh
     sudo mkdir -p /mnt/photos
     sudo systemctl daemon-reload
     sudo mount /mnt/photos
     findmnt /mnt/photos
     ```

   The folder may have photos in it already. They are not changed.

3. **A fixed address.** Tell your router to always give this computer the same address. The apps look for it there.

## Install it

This one line is enough. If your photo folder is another one, change `/mnt/photos`.

```sh
curl -fsSL https://github.com/patrick-shim/muse-lens/releases/latest/download/install-server.sh | bash -s -- --photos /mnt/photos
```

1. **It first tells you what it will do, and asks.** If the address, the photo folder and the time zone are right, type `y`
   and press Enter. Until then nothing changes, apart from the files that were fetched. If something is wrong, stop with `n`
   and add options at the end of the line, for example `--address 192.168.0.10` or `--time-zone Europe/Berlin`. Look at the
   time zone: a new Linux server is often set to `Etc/UTC`, and the server counts its days in it. If port 8081 is taken, add `--port 8090`. For a server in Korean, add `--language ko`.
2. **It installs the server and starts it.** It also registers the updates and the daily backup, so that they run by
   themselves. For that it may ask for the `sudo` password of this computer.
3. **It shows the recovery key of the backups.** Backups also hold the passwords of the server, so they are locked with this
   key. Save the **whole line** that begins with `AGE-SECRET-KEY-` in your password manager and press Enter. Then type the last
   six characters of the key that you saved. **If you lose both the server and this key, nobody can open the backups.** Do not
   keep it only on this server.
4. **It makes the first backup** and checks that it can really be restored. At the end it tells you the address of the server and
   how to see the password.

If it was cut off, or ends with something **left to do**, run the same line again. It continues with what is left and does not
overwrite what is there.

## Sign in for the first time

1. Look at the password of the administrator, whose name is `admin`.

   ```sh
   cat ~/muselens/settings/admin_password
   ```

2. In a browser on your Mac or PC, open the address that you saw at the end of the installation, for example `http://192.168.0.10:8081`.
3. Sign in, change the password at **Settings → Password** and save it in your password manager. It needs 14 characters or
   more. Every browser then has to sign in again.

## Lock the backups

This is done if you saved the recovery key during the installation. If you typed `later`, do it now. Save the whole key that
the first line shows in your password manager, and put its last six characters into the second line.

```sh
~/muselens/bin/muselens-ops recovery-key --show
~/muselens/bin/muselens-ops recovery-key --saved ABC123
```

If you have a NAS, [keep the backups there as well](care.md#a-second-copy-on-another-disk).

Next: [Install the app and get your first photos](app.md)
