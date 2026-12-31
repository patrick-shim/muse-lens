# MuseLens

*[English](README.md)*

잘 알려진 소셜 플랫폼의 사진을 모으는, 직접 만들어 쓰는 앱입니다. 앱이 로그인한 브라우저로 게시물을 열어 원본을 받고
사람이 있는 사진을 고른 뒤 서버에 보냅니다. 서버는 프로필과 작업을 관리하고, 중복을 없애고,
파일을 확인해 NAS에 저장합니다. NAS가 사진의 원본이고 PostgreSQL에는 정보만 둡니다.

**설치하고 쓰는 법은 [안내서](guide/ko/README.md)에 있습니다.** 서버 설치부터 첫 사진, 업데이트, 백업, 복구까지 차례로 따라 하면 됩니다.

| 폴더 | 내용 |
|---|---|
| [guide](guide/ko/README.md) | 처음 쓰는 사람을 위한 안내서 |
| [clients](clients/README.md) | macOS·Windows 앱과 엔진 |
| [server](server/README.md) | Rust 서버, 관리 화면, 배포와 운영 |
| `ui` | 앱과 서버 화면이 함께 쓰는 부품 |
| `scripts` | 검사, 빌드, 설치, 게시 |
| `tests` | 서버, 앱, 가짜 소셜 플랫폼을 함께 돌리는 시험 |

## 문서

- [STRUCTURE](STRUCTURE.md): 어떤 코드가 어디에 있고 무엇을 부를 수 있는지
- [ROADMAP](ROADMAP.md): 버전별 계획
- [COMMANDS](COMMANDS.md): 명령줄의 규칙
- [SPECS](server/SPECS.md): 요구사항과 규칙(기준 문서)
- [API](server/API.md): 서버 경로와 형식
- [운영](server/operations/README.md): 설치, 백업, 업데이트
- [AGENTS](AGENTS.md): 작업 규칙
- [SECURITY](SECURITY.md): 보안 문제를 비공개로 알리는 법

## 버전, 시험, 게시

클라이언트, 서버, DB의 버전과 앱 이름은 [release.json](release.json) 한 곳에서 정합니다. 언제 무엇을 올리는지는 [VERSIONS.md](VERSIONS.md)에 있습니다.
`node scripts/release.mjs`가 모든 파일이 같은지 확인하고, 로컬에서 바꾼 쪽은 `--raise`로, 게시할 때는 `--next client 0.00.26`처럼 올릴 쪽만 올립니다.

- 안 쓰는 코드, 너무 큰 파일, 거꾸로 부르는 층, 코드에 박힌 설정값 찾기: `node scripts/tidy.mjs`
- 게시하기 전에 내 Mac에서 바로 써 보기: `bash scripts/try-mac.sh`, 게시된 앱으로 돌아가기(데이터는 마지막 버전을 넣기 직전의 것): `bash scripts/try-mac.sh back`
- 게시하기 전에 내 서버에서 바로 써 보기: `bash scripts/try-server.sh 계정@서버`(다음부터는 이름 없이), 바로 앞에 돌던 서버로 돌아가기: `bash scripts/try-server.sh back`(DB가 다르면 바꾸지 않고 멈춤), 게시된 서버와 그 DB로 돌아가기: `bash scripts/try-server.sh published`. 앱도 함께면 서버를 먼저: `bash scripts/try-server.sh && bash scripts/try-mac.sh`
- Mac: `bash scripts/release-mac.sh test|package <새 폴더>`
- Windows: `pwsh -File scripts\release-windows.ps1 -Mode test|package -Work <새 폴더>`. 설치된 앱이 다음 버전으로
  스스로 바뀌고 실패하면 돌아오는지(Windows 샌드박스 안에서만): `-Mode update -Package <package의 폴더> -Work <새 폴더>`
- 게시: main에 새 버전이 들어오면 GitHub의 기계가 `.github/workflows/build.yml`로 모든 파일을
  만들고 시험해 둡니다. main에서 `.github/workflows/release.yml`을 한 번 실행하면 그 파일에
  서명해 올리기만 합니다. 서버, Mac, Windows의 파일이 언제나 함께 들어갑니다.

## 라이선스

[AGPL-3.0](LICENSE). 인물 판독에 쓰는 YOLO11n 모델이 AGPL-3.0이라 저장소 전체가 이것을
따릅니다. 함께 배포하는 다른 라이브러리와 글꼴의 고지는 설치 파일의
`THIRD-PARTY-NOTICES.txt`와 `muselens licenses`에 있습니다.
허락받은 계정의 사진만 받으세요. 그 플랫폼과 관계없는 개인 프로젝트입니다.
