# 3. 돌보기

*[English](../care.md)*

평소에는 할 일이 없습니다. 서버와 앱은 스스로 새 버전으로 바뀌고, 매일 백업합니다. 문제가 있으면 서버의
**진행 상황**과 앱의 **상태**에 까닭과 할 일이 나옵니다.

아래의 명령은 서버의 터미널에서, 서버를 설치한 계정으로 합니다.

## 업데이트

- **서버**는 몇 분마다 새 버전을 찾습니다. 진짜 릴리스인지 서명을 확인하고, 하던 일이 끝나면 백업한 뒤
  바꿉니다. 새 버전이 잘 켜지지 않으면 전의 버전으로 돌아갑니다.
- **앱**은 서버가 바뀐 뒤 서버에서 새 버전을 받습니다. 컴퓨터를 쓰지 않을 때 바꾸고, 서버와 만나지 못하면 전의
  앱과 데이터로 돌아갑니다. 바로 바꾸려면 앱의 버전 번호를 누르고 **지금 바꾸기**를 누릅니다.
- **서버 화면이 물을 때가 있습니다.** DB의 구조가 바뀌는 버전은 **설치**를 눌러야 바꿉니다.

지금 어떤지 보려면:

```sh
systemctl list-timers 'muselens-*'
sudo journalctl -u muselens-update --since -1h
```

## 백업

매일 새벽에 저절로 만들고, 새것 일곱 벌을 `~/muselens/backups`에 둡니다. 한 달에 한 번은 정말 되살아나는지
임시 DB에 되살려 봅니다. 백업에는 **기록과 설정**이 들어 있고 **사진은 없습니다.** 사진 폴더의 백업은 NAS의
기능 등으로 따로 해 두세요.

```sh
~/muselens/bin/muselens-ops backup --scheduled
~/muselens/bin/muselens-ops recovery-key
```

첫 줄은 지금 한 벌을 만들고, 둘째 줄은 백업이 잠기는지 알려 줍니다.

### 다른 디스크에 한 벌 더

서버의 디스크가 고장 나면 거기 있던 백업도 함께 없어집니다. NAS처럼 **다른 디스크에 있는 폴더**를 정해 두면 매일의
백업이 거기에도 복사됩니다. 사진 폴더 안이 아니어야 합니다. 예: `/mnt/nas-backup/muselens`

```sh
echo 'MUSELENS_BACKUP_COPY_DIR=/mnt/nas-backup/muselens' >> ~/muselens/settings/operator.env
~/muselens/bin/muselens-ops backup-copies --mark
~/muselens/bin/muselens-ops backup-copies --now
~/muselens/bin/muselens-ops backup-copies
```

마지막 줄의 답에 백업의 이름이 보이고 `"problem":null`이면 됩니다.

## 복구

먼저 무엇을 잃었는지 보세요. **사진 폴더의 사진은 어느 경우에도 지우거나 옮기지 마세요.**

### Mac이나 PC를 바꿀 때

새 컴퓨터에 [앱을 설치하고 연결](app.md)합니다. 서버의 **컴퓨터**에서 수락할 때 **쓰던 컴퓨터를 바꾸는 것이면**을
열어 옛 컴퓨터를 고르면 하던 일과 설정이 이어집니다. 인스타그램에는 다시 로그인합니다.

### DB만 잃었을 때

DB가 살아 있으면 하지 마세요. 살아 있는 기록이 어떤 백업보다 새것입니다.

1. 서버를 멈춥니다.

   ```sh
   docker stop muselens-backend-1
   ```

2. 가장 새 백업의 이름을 찾아, 무엇을 할지 먼저 봅니다.

   ```sh
   ls -t ~/muselens/backups/*.dump | head -1
   ~/muselens/bin/muselens-ops restore --backup ~/muselens/backups/BACKUP.dump
   ```

3. 맞으면 `--yes`를 붙여 되살리고 서버를 켭니다.

   ```sh
   ~/muselens/bin/muselens-ops restore --backup ~/muselens/backups/BACKUP.dump --yes
   docker start muselens-backend-1
   ```

4. [되살린 뒤에 할 일](#되살린-뒤에-할-일)로 갑니다.

### 서버 컴퓨터를 잃었을 때

필요한 것은 두 가지입니다. **다른 디스크에 둔 잠긴 백업 한 벌**(이름이 같은 `.dump`, `.dump.sha256`,
`.dump.manifest.json` 세 파일)과 **저장해 둔 복구 열쇠**입니다.

1. 옛 컴퓨터가 꺼져 있고 다시 켜지지 않는지 확인합니다. 두 서버가 함께 돌면 안 됩니다.
2. 새 컴퓨터에 [준비하기](server.md#준비하기)의 Docker와 사진 폴더를 **전과 같은 자리에** 갖추고, 되도록 옛 서버와
   같은 계정 이름과 같은 주소를 씁니다. 두 번째 백업 폴더도 전과 같은 자리에 연결합니다.
3. [가장 새 릴리스](https://github.com/patrick-shim/muse-lens/releases/latest)의 `server.tar`를 받아 풉니다.

   ```sh
   cd ~
   curl -fLO https://github.com/patrick-shim/muse-lens/releases/latest/download/server.tar
   mkdir package && tar -xf server.tar -C package
   ```

4. 설정을 되돌립니다. 명령이 기다리면 복구 열쇠를 붙여 넣고 Enter를 누릅니다. 첫 줄은 보기만 하고, 둘째 줄이 되돌립니다.

   ```sh
   package/bin/muselens-ops restore-settings --backup /mnt/nas-backup/muselens/BACKUP.dump --key-file -
   package/bin/muselens-ops restore-settings --backup /mnt/nas-backup/muselens/BACKUP.dump --key-file - --yes
   ```

5. 백업을 제자리에 두고 DB를 되살립니다.

   ```sh
   mkdir -m 700 ~/muselens/backups
   cp /mnt/nas-backup/muselens/BACKUP.dump* ~/muselens/backups/
   chmod 600 ~/muselens/backups/*
   package/bin/muselens-ops --project-root ~/muselens --environment-file ~/muselens/settings/operator.env restore --backup ~/muselens/backups/BACKUP.dump --yes
   ```

6. 서버를 설치하고, 업데이트와 백업을 다시 등록합니다.

   ```sh
   package/bin/muselens-ops install --home ~/muselens --package server.tar --yes
   package/bin/muselens-ops units --home ~/muselens | sudo sh
   ```

   복구 열쇠는 쓰던 것 그대로입니다. 새로 만들 필요가 없습니다.

### 되살린 뒤에 할 일

1. 서버에 로그인합니다. 화면에서 바꾼 비밀번호는 백업에 들어 있지 않습니다. 서버 컴퓨터를 잃었다면 설치할 때의
   비밀번호(`~/muselens/settings/admin_password`)로 로그인해 다시 바꿉니다.
2. 앱들이 스스로 다시 연결을 요청합니다. **컴퓨터**에서 번호를 보고 하나씩 수락합니다.
3. 기록과 사진 폴더를 맞춰 봅니다. 사진은 바뀌지 않습니다. 셋째 줄은 백업한 뒤에 저장한 사진을 기록에 넣습니다.

   ```sh
   docker exec muselens-backend-1 muselens server database verify
   docker exec muselens-backend-1 muselens server archive check --preview
   docker exec muselens-backend-1 muselens server archive check
   ```

## 문제가 생겼을 때

| 보이는 것 | 할 일 |
|---|---|
| 앱이 서버에 닿지 않는다고 함 | 서버가 켜져 있는지, 같은 네트워크나 VPN인지 봅니다. 브라우저로 서버의 주소가 열리면 앱의 **설정 → 서버 → 다시 확인**을 누릅니다 |
| 앱이 서버의 설정을 받지 못해 시작하지 않음 | 서버가 켜졌는지 보고 잠시 뒤 다시 누릅니다 |
| 인스타그램이 확인을 요구함 | 앱의 **설정 → 인스타그램 → 인스타그램 화면 직접 열기**에서 직접 답합니다 |
| 받다가 쉬고 있음 | 고장이 아닙니다. 화면에 나온 시각에 저절로 이어집니다. 재촉하면 계정이 막힐 수 있습니다 |
| 사진 폴더에 문제가 있다고 함 | NAS가 켜져 있고 `/mnt/photos`에 연결돼 있는지 봅니다. 돌아오면 저절로 이어집니다 |
| 관리자의 비밀번호를 잊음 | 새 비밀번호(14자 이상)를 `~/muselens/settings/admin_password`에 적고 `docker restart muselens-backend-1` |
| `prepare`가 이 컴퓨터의 주소를 모른다고 함 | `--address 192.168.0.10`처럼 직접 적습니다 |
| `GLIBC_… not found` | Linux가 오래됐습니다. [필요한 것](README.md#필요한-것)을 보세요 |

까닭을 모르겠으면 서버의 상태를 한 번에 봅니다.

```sh
docker exec muselens-backend-1 muselens server report
docker ps --all
```

앱의 **상태 → 점검 보고서 만들기**는 앱과 서버의 상태를 파일 하나로 만듭니다. 비밀번호와 사진은 들어가지 않습니다.
[GitHub의 Issues](https://github.com/patrick-shim/muse-lens/issues)는 누구나 볼 수 있으니, 올리기 전에 계정 이름 같은
것이 없는지 한 번 읽어 보세요. 다른 사람이 악용할 수 있는 문제는 거기 올리지 말고
[비공개로 알려 주세요](../../SECURITY.md).

## 그만 쓸 때

- **Mac:** 앱을 종료하고 응용 프로그램 폴더에서 지웁니다. 로그인과 앱의 기록은
  `~/Library/Application Support/MuseLens`에 남으니, 다시 쓰지 않으면 함께 지웁니다.
- **Windows:** **설정 → 앱**에서 MuseLens를 제거합니다. 남는 폴더는 `%LOCALAPPDATA%\MuseLens`입니다.
- **서버:** 멈추기만 하려면 아래처럼 합니다. 기록과 사진은 그대로 남습니다.

  ```sh
  sudo systemctl disable --now muselens-update.timer muselens-update.path muselens-backup.timer
  docker stop muselens-backend-1 muselens-database
  ```

더 자세한 설정과 까닭은 [서버 운영 문서](../../server/operations/README.md)(영어)에 있습니다.
