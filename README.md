# MuseLens

직접 만들어 쓰는 사진 수집 앱입니다. 앱이 로그인한 브라우저로 게시물을 열어 원본을 받고
사람이 있는 사진을 고른 뒤 서버에 보냅니다. 서버는 프로필과 작업을 관리하고, 중복을 없애고,
파일을 확인해 NAS에 저장합니다. NAS가 사진의 원본이고 PostgreSQL에는 정보만 둡니다.

| 폴더 | 내용 |
|---|---|
| [clients](clients/README.md) | macOS·Windows 앱과 엔진 |
| [server](server/README.md) | Rust 서버, 관리 화면, 배포와 운영 |
| `ui` | 앱과 서버 화면이 함께 쓰는 부품 |
| `scripts` | 시험, 설치 파일, 게시 |

## 문서

- [SPECS](server/SPECS.md): 요구사항과 규칙(기준 문서)
- [API](server/API.md): 서버 경로와 형식
- [운영](server/operations/README.md): 설치, 백업, 업데이트
- [AGENTS](AGENTS.md): 작업 규칙

## 버전, 시험, 게시

버전과 앱 이름은 [release.json](release.json) 한 곳에서 정합니다.
`node scripts/release.mjs`가 모든 파일이 같은지 확인하고, `--next <버전>`이 다음 버전을 만듭니다.

- 게시하기 전에 내 Mac에서 바로 써 보기: `bash scripts/try-mac.sh`, 게시된 앱과 그때의 데이터로 돌아가기: `bash scripts/try-mac.sh back`
- Mac: `bash scripts/release-mac.sh test|package <새 폴더>`
- Windows: `pwsh -File scripts\release-windows.ps1 -Mode test|package -Work <새 폴더>`
- 게시: main에 새 버전이 들어오면 GitHub의 기계가 `.github/workflows/build.yml`로 모든 파일을
  만들고 시험해 둡니다. main에서 `.github/workflows/release.yml`을 한 번 실행하면 그 파일에
  서명해 올리기만 합니다. Windows도 게시하려면 main에서 `build.yml`을 `windows`를 켜고 먼저
  실행한 뒤, 게시할 때도 `windows`를 켭니다. 켜지 않으면 Windows 앱은 그대로 남습니다.
  이미 게시한 버전에 Windows 설치 파일만 나중에 더하려면 `.github/workflows/windows.yml`을 실행합니다.

## 라이선스

[AGPL-3.0](LICENSE). 인물 판독에 쓰는 YOLO11n 모델이 AGPL-3.0이라 저장소 전체가 이것을
따릅니다. 함께 배포하는 다른 라이브러리와 글꼴의 고지는 설치 파일의
`THIRD-PARTY-NOTICES.txt`와 `muselens licenses`에 있습니다.
허락받은 계정의 사진만 받으세요. Instagram과 관계없는 개인 프로젝트입니다.
