# 1. 서버 설치하기

*[English](../server.md)*

Docker와 사진 폴더가 준비되어 있으면 명령 하나로 끝납니다. 모든 명령은 서버로 쓸 Linux 컴퓨터의 터미널에서 합니다.

## 준비하기

1. **Docker 설치.** [Docker의 안내](https://docs.docker.com/engine/install/)에서 내 Linux를 고르고 **Install using the
   apt repository**에 적힌 대로 합니다. Docker Engine과 Compose 플러그인이 함께 설치됩니다. 그다음 지금 쓰는 계정이 Docker를 쓸 수 있게 하고, 로그아웃했다가 다시 로그인합니다.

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
     먼저 NAS의 계정과 비밀번호를 `root`만 읽는 파일에 `username=…`과 `password=…` 두 줄로 적습니다.

     ```sh
     sudo install -m 600 /dev/null /etc/nas-login
     sudo nano /etc/nas-login
     ```

     그다음 `sudo nano /etc/fstab`으로 열어 맨 끝에 아래 줄을 더합니다. 주소, 공유 이름, `1000`(`id -u`가 답하는 수)을
     맞게 바꾸세요.

     ```text
     //192.168.0.20/photos /mnt/photos cifs credentials=/etc/nas-login,uid=1000,gid=1000,_netdev,nofail 0 0
     ```

     이제 연결합니다. 마지막 명령이 NAS의 줄을 답하면 됩니다.

     ```sh
     sudo mkdir -p /mnt/photos
     sudo systemctl daemon-reload
     sudo mount /mnt/photos
     findmnt /mnt/photos
     ```

   이미 사진이 들어 있는 폴더도 됩니다. 있던 사진은 바꾸지 않습니다.

3. **주소 고정하기.** 공유기에서 이 컴퓨터의 주소가 바뀌지 않게 해 두세요. 앱이 이 주소로 찾아옵니다.

## 설치하기

아래 한 줄이면 됩니다. 사진 폴더가 다르면 `/mnt/photos`만 바꾸세요. 줄 끝의 `--language ko`는 서버와 연결한 앱을
한국어로 나오게 합니다. 빼면 영어로 나옵니다.

```sh
curl -fsSL https://github.com/patrick-shim/muse-lens/releases/latest/download/install-server.sh | bash -s -- --photos /mnt/photos --language ko
```

1. **무엇을 할지 먼저 말하고 묻습니다.** 주소, 사진 폴더, 시간대가 맞으면 `y`를 누르고 Enter를 누릅니다. 그 전에는
   받은 파일 말고는 아무것도 바뀌지 않습니다. 다르면 `n`으로 멈추고, 줄 끝에 옵션을 붙여 다시 합니다.
   예: `--address 192.168.0.10`, `--time-zone Asia/Seoul`. 시간대를 꼭 보세요. 새로 설치한 Linux 서버는 `Etc/UTC`일 때가
   많고, 서버가 하루를 이 시간대로 셉니다. 8081 포트를 이미 쓰고 있으면 `--port 8090`.
2. **서버를 설치하고 켭니다.** 업데이트와 매일의 백업도 저절로 돌게 등록합니다. 이때 이 컴퓨터의 `sudo`
   비밀번호를 물을 수 있습니다.
3. **백업의 복구 열쇠를 보여 줍니다.** 백업에는 서버의 비밀번호도 들어가므로 이 열쇠로 잠급니다.
   `AGE-SECRET-KEY-`로 시작하는 **한 줄 전체**를 비밀번호 관리 앱에 저장하고 Enter를 누른 뒤, 저장한 열쇠의 마지막 여섯
   글자를 적습니다. **서버와 이 열쇠를 둘 다 잃으면 아무도 백업을 열 수 없습니다.** 이 서버에만 두지 마세요.
4. **첫 백업을 만들고,** 정말 되살아나는지까지 봅니다. 끝에 서버의 주소와 비밀번호를 보는 법이 나옵니다.

도중에 끊겼거나 끝에 **남은 일**이 나오면 같은 줄을 다시 하세요. 남은 것부터 이어집니다. 이미 만든 것은 덮어쓰지
않습니다.

## 처음 로그인하기

1. 관리자의 비밀번호를 봅니다. 이름은 `admin`입니다.

   ```sh
   cat ~/muselens/settings/admin_password
   ```

2. Mac이나 PC의 브라우저로 설치가 끝날 때 나온 주소를 엽니다. 예: `http://192.168.0.10:8081`
3. 로그인한 뒤 **설정 → 비밀번호**에서 내 비밀번호로 바꾸고 비밀번호 관리 앱에 저장합니다.
   14자 이상이어야 합니다. 바꾸면 모든 브라우저에서 다시 로그인합니다.

## 백업 잠그기

설치할 때 복구 열쇠를 저장했으면 이미 되어 있습니다. `later`로 미뤘으면 지금 합니다. 첫 줄이 보여 주는 열쇠 전체를
비밀번호 관리 앱에 저장하고, 둘째 줄에 저장한 열쇠의 마지막 여섯 글자를 넣습니다.

```sh
~/muselens/bin/muselens-ops recovery-key --show
~/muselens/bin/muselens-ops recovery-key --saved ABC123
```

NAS가 있으면 [백업을 한 벌 더 두는 것](care.md#다른-디스크에-한-벌-더)도 권합니다.

다음: [앱 설치하고 첫 사진 받기](app.md)
