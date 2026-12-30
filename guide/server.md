# 1. 서버 설치하기

파일을 받는 시간을 빼고 10분쯤 걸립니다. 모든 명령은 서버로 쓸 Linux 컴퓨터의 터미널에서 합니다.

## 준비하기

1. **Docker 설치.** [Docker의 안내](https://docs.docker.com/engine/install/)대로 Docker Engine과 Compose
   플러그인을 설치합니다. 그다음 지금 쓰는 계정이 Docker를 쓸 수 있게 하고, 로그아웃했다가 다시 로그인합니다.

   ```sh
   sudo usermod -aG docker "$USER"
   ```

   다시 로그인한 뒤 확인합니다. 둘 다 오류 없이 답하면 됩니다.

   ```sh
   docker ps
   docker compose version
   ```

   서버는 `root`가 아닌 이 계정으로 설치하고 돌봅니다. Docker를 쓸 수 있는 계정은 그 컴퓨터를 마음대로 할
   수 있으니 다른 사람과 함께 쓰지 마세요.

2. **사진 폴더.** 이 안내서에서는 `/mnt/photos`라고 적습니다. 지금 계정이 그 안에 쓸 수 있어야 합니다.

   - 서버의 디스크에 둘 때:

     ```sh
     sudo mkdir -p /mnt/photos && sudo chown "$USER" /mnt/photos
     ```

   - NAS에 둘 때: `sudo apt install cifs-utils`를 한 번 하고, 컴퓨터를 다시 켜도 저절로 연결되게 `/etc/fstab`에 적습니다. SMB 공유의 예입니다.
     주소, 공유 이름, `1000`(`id -u`가 답하는 수)을 맞게 바꾸고, NAS의 계정과 비밀번호는 `root`만 읽는
     `/etc/nas-login`에 `username=…`과 `password=…` 두 줄로 둡니다.

     ```text
     //192.168.0.20/photos /mnt/photos cifs credentials=/etc/nas-login,uid=1000,gid=1000,_netdev,nofail 0 0
     ```

     `sudo mkdir -p /mnt/photos && sudo mount /mnt/photos`로 연결합니다.

   이미 사진이 들어 있는 폴더도 됩니다. 있던 사진은 바꾸지 않습니다.

3. **주소 고정하기.** 공유기에서 이 컴퓨터의 주소가 바뀌지 않게 해 두세요. 앱이 이 주소로 찾아옵니다.

## 설치하기

1. [가장 새 릴리스](https://github.com/patrick-shim/muse-lens/releases/latest)의 `server.tar`를 받아 풉니다.

   ```sh
   cd ~
   curl -fLO https://github.com/patrick-shim/muse-lens/releases/latest/download/server.tar
   mkdir package && tar -xf server.tar -C package
   ```

2. 무엇을 할지 먼저 봅니다. 아직 아무것도 바뀌지 않습니다.

   ```sh
   package/bin/muselens-ops prepare --home ~/muselens --photos /mnt/photos
   ```

   마지막 줄에 나오는 **주소, 사진 폴더, 시간대**가 맞는지 보세요. 다르면 옵션을 붙여 다시 봅니다.
   예: `--address 192.168.0.10`, `--time-zone Asia/Seoul`. 8081 포트를 이미 쓰고 있으면 `--port 8090`처럼 바꿉니다.

3. 맞으면 같은 명령에 `--yes`를 붙입니다. 설정, 비밀번호, DB가 만들어집니다.

   ```sh
   package/bin/muselens-ops prepare --home ~/muselens --photos /mnt/photos --yes
   ```

4. 서버를 설치하고 켭니다.

   ```sh
   package/bin/muselens-ops install --home ~/muselens --package server.tar --yes
   ```

   도중에 끊겼으면 같은 명령을 다시 하면 이어집니다. 이미 만든 것은 덮어쓰지 않습니다.

5. 업데이트와 매일의 백업이 저절로 돌게 등록합니다.

   ```sh
   package/bin/muselens-ops units --home ~/muselens | sudo sh
   systemctl list-timers 'muselens-*'
   ```

   `muselens-update.timer`와 `muselens-backup.timer`가 보이면 됩니다.

## 처음 로그인하기

1. 관리자의 비밀번호를 봅니다. 이름은 `admin`입니다.

   ```sh
   cat ~/muselens/settings/admin_password
   ```

2. Mac이나 PC의 브라우저로 `prepare`가 알려 준 주소를 엽니다. 예: `http://192.168.0.10:8081`
3. 로그인한 뒤 **설정 → 관리자 비밀번호**에서 내 비밀번호로 바꾸고 비밀번호 관리 앱에 저장합니다.

## 백업 잠그기

백업에는 서버의 비밀번호도 들어가므로 열쇠로 잠급니다. 지금 한 번만 하면 됩니다.

먼저 서버를 돌보는 명령의 짧은 이름을 만듭니다. 이 안내서의 `ops …`는 모두 이것입니다.

```sh
cat >> ~/.bashrc <<'END'
ops() { ~/muselens/bin/muselens-ops --project-root ~/muselens/current --environment-file ~/muselens/settings/operator.env "$@"; }
END
source ~/.bashrc
```

1. 열쇠를 만들어 봅니다.

   ```sh
   ops recovery-key --show
   ```

2. `AGE-SECRET-KEY-`로 시작하는 **열쇠 전체**를 비밀번호 관리 앱에 저장합니다. **서버와 이 열쇠를 둘 다 잃으면
   아무도 백업을 열 수 없습니다.** 열쇠를 이 서버에만 두지 마세요.

3. 저장한 열쇠의 마지막 여섯 글자를 넣습니다. 이때부터 백업이 잠깁니다.

   ```sh
   ops recovery-key --saved ABC123
   ```

4. 첫 백업을 만들어 봅니다. 기록이 여러 줄 지나간 뒤 `backup-ok`가 보이면 됩니다.

   ```sh
   ops backup --scheduled
   ```

NAS가 있으면 [백업을 한 벌 더 두는 것](care.md#다른-디스크에-한-벌-더)도 권합니다.

다음: [앱 설치하고 첫 사진 받기](app.md)
