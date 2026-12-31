# 구조

어떤 코드가 어디에 있고, 무엇이 무엇을 부를 수 있는지 정합니다.
`node scripts/tidy.mjs`가 지킵니다. 방향을 어기거나 두 부품이 서로를 부르거나, 새 부품이 이 문서에 없으면 실패합니다.

## 규칙

1. **부르는 방향은 한쪽입니다.** 아래 표에서 위에 있는 부품은 아래에 있는 부품을 모릅니다.
2. **두 부품이 같은 것을 쓰면 그것을 둘보다 앞선 부품으로 옮깁니다.** 서로를 부르게 두지 않습니다.
3. **폴더 이름이 하는 일을 말합니다.** `src` 바로 아래에는 부품의 폴더만 두고, 파일은 그 안에 둡니다.
4. **규칙은 한 곳에 하나입니다.** 업무 규칙은 `server/crates/core`에, SQL은 `server/crates/postgres`에만 있습니다.
5. **파일은 800줄, 함수는 200줄, 시험 파일은 1,200줄까지입니다.** 가까워지면 뜻이 있는 부분을 떼어 냅니다. 줄 수만 맞추려고 자르지 않습니다.
6. **옮기기와 동작 바꾸기를 한 번에 하지 않습니다.**

## 전체

| 폴더 | 맡는 일 | 부르는 곳 |
|---|---|---|
| `server/crates/core` | 업무 규칙, 앱과 서버가 주고받는 형식. 파일도 DB도 통신도 없음 | 없음 |
| `server/crates/postgres` | 기록. SQL은 모두 여기 | core |
| `server/crates/media` | 사진 파일을 확인하고 NAS에 저장 | core, postgres |
| `server/crates/http` | 앱과 화면의 요청을 받는 곳 | core, postgres, media. 시험에서만 cli |
| `server/crates/ops` | 백업, 업데이트, 점검 명령 | core, postgres, media |
| `server/crates/cli` | `muselens` 명령줄 | core |
| `server/web` | 서버의 화면 | http가 주는 형식, ui |
| `clients/engine` | 수집하는 프로그램 | core |
| `clients/caption-engine` | 캡션을 쓰는 프로그램 | core |
| `clients/desktop` | Mac과 Windows의 앱 | engine과의 통로, http가 주는 형식, ui |
| `ui` | 앱과 서버의 화면이 함께 쓰는 모양과 부품 | 없음 |
| `tests` | 서버, 앱, 가짜 소셜 플랫폼을 함께 돌리는 시험 | 모두 |
| `scripts` | 검사, 빌드, 설치, 게시 | 모두 |

`language`는 사람이 읽는 말입니다. 코드에는 영어 문장이 있고, 그 문장의 한국어는 `server/crates/language/ko`와 `ui/src/words/ko.json`에 있습니다. 다른 언어는 파일을 하나 더 두면 됩니다.

`logs`, `release`, `terminal`, `contract-gen`은 하나씩만 맡는 작은 부품입니다. 정확한 목록은 `scripts/tidy.json`의 `layers`입니다.

## core: 공용 규칙

| 부품 | 맡는 일 | 들어가는 것 |
|---|---|---|
| `base` | 모두가 쓰는 바탕 | 오류, 거절의 까닭과 안내 문장, 다시 시도, 한도, 시간대, 비밀값, 정확한 JSON |
| `names` | 이름과 자리 | 프로필 이름, 사진의 이름, 보관함 안의 자리 |
| `photos` | 사진 한 장 | 무엇인지 알아보기, 판정과 접수, 비슷한 사진 |
| `captions` | 캡션 | 길이, 규칙, 학습 조건 |
| `contracts` | 주고받는 형식 | 앱과 서버, 화면과 서버의 모든 요청과 답 |
| `collection` | 수집 | 한도와 쉬기, 고른 프로필, 어디까지 볼지, 건너뛴 포스트 |
| `archive` | 보관함 | NAS와 기록 맞추기, 전체 확인, 정리와 휴지통, 갤러리 |
| `computers` | 컴퓨터와 휴대폰 | 연결, 앱의 설정과 폴더, 알림 |
| `setup` | 서버의 설정 | 실행할 때의 설정, 수집 설정과 프로필별 설정 |
| `services` | 서버가 할 수 있는 일의 목록 | 프로필, 작업, 포스트, 컴퓨터, 보관함, 관리자 |

## postgres: 기록

아래의 차례대로 부릅니다. 뒤의 부품만 앞의 부품을 부를 수 있습니다.

| 부품 | 맡는 일 |
|---|---|
| `base` | 연결, 인증서, 스키마 확인, 되풀이된 요청, 감사 기록, 멈춤, 끊긴 작업의 정리 |
| `captions` | 캡션의 차례와 기록 |
| `archive` | 사진의 자리, 옮기기, 확인, 정리, 갤러리 |
| `photos` | 올리기, 판정의 접수, 저장까지의 단계 |
| `profiles` | 프로필과 수집을 시작하는 설정 |
| `collection` | 작업, 목록, 포스트, 한도, 고른 프로필 |
| `computers` | 연결한 컴퓨터, 로그인, 앱의 설정, 휴대폰. 컴퓨터가 떠나면 그 작업과 묶음도 정리 |
| `screens` | 여러 부품을 함께 읽는 화면: 진행, 프로필, 보관함의 설정 |

한 부품의 SQL이 길면 옆의 `statements.rs`에 둡니다.

## media: 사진 파일

아래의 차례대로 부릅니다.

| 부품 | 맡는 일 |
|---|---|
| `base` | 파일의 바이트와 해시, 실패했을 때 이어 가기 |
| `pictures` | 사진 읽기, 바로 세우기, 닮은 정도 |
| `storage` | NAS의 폴더와 파일: 받아 두기, 덮어쓰지 않고 넣기, 폴더 읽기, 작은 그림 |
| `mover` | 이름 바꾸기, 휴지통, 되돌리기, 아주 지우기 |
| `publishing` | 받은 사진이 보관함에 들어가기까지의 단계 |
| `library` | 보관함과 기록 맞추기: 수집 전의 확인, 전체 확인, 정기 작업 |
| `worker` | 위의 일을 차례로 돌리는 프로그램 |

## http: 앱과 화면의 요청

| 부품 | 맡는 일 |
|---|---|
| `base` | 거절과 오류, 주소와 화면의 목록, 서버가 직접 그리는 화면의 틀, 업데이트 동안 멈추기 |
| `speech` | 서버가 말하는 언어 |
| `door` | 하나뿐인 포트. 암호화한 연결과 아닌 연결을 받아 안으로 넘김 |
| `api` | 앱의 요청 |
| `boundary` | 모든 요청이 지나는 문: 크기, 주소, 로그 |
| `sign_in` | 관리 화면의 로그인 |
| `phones` | 휴대폰 알림 |
| `health` | 서버의 상태 |
| `web` | 로그인과 데이터베이스 첫 설정의 화면, 옛 주소에서 새 화면으로 보내기 |
| `web_v1` | 서버 화면과 앱이 함께 쓰는 요청 |
| `startup` | 모두 이어서 켜기 |

## cli: 명령줄

| 부품 | 맡는 일 |
|---|---|
| `shared` | 서버와 앱의 명령이 같게 묻고 말하는 것: 시간, 속도, 기록, 문장 |
| `app` | 이 컴퓨터의 앱 |
| `server` | 서버 |

## ops: 운영하는 명령

아래의 차례대로 부릅니다.

| 부품 | 맡는 일 |
|---|---|
| `base` | 운영 설정, 손에 쥔 파일과 폴더, 다른 프로그램 부르기 |
| `readiness` | 지금 해도 되는지: 비밀번호 파일, 약속의 사본, DB의 역할, 도는 일 |
| `observation` | 읽기만 하는 점검 |
| `archive_owner` | 어느 서버가 NAS에 저장하는지 |
| `backup` | 백업: `creation` 만들기, `verification` 확인, `names` 이름, `bound` 쥐고 있는 파일, `retention` 지우기, `copies` 다른 디스크, `restoring` 되살리기 |
| `update` | 업데이트: `finding` 찾기, `replacing` 바꾸기, `going_back` 되돌리기, `folders` 풀어 둔 폴더 |
| `beginning` | 새 서버의 시작: 인증서, PostgreSQL, 설정, 저절로 켜기 |

## engine: 수집하는 프로그램

| 부품 | 맡는 일 | 들어가는 것 |
|---|---|---|
| `base` | 바탕 | 오류와 그 문장, 정확한 JSON, 해시, 기록의 줄, 소셜 플랫폼의 주소 |
| `platform` | Mac, Windows, Linux의 차이 | 파일, 열쇠, 저절로 켜기 |
| `waiting` | 기다리기 | 잠자는 동안 멈추는 시간, 그만두기, 잠들지 않게 하기 |
| `app` | 이 프로그램을 켠 앱 | 처음에 받는 것, 통로, 진행, 서버의 주소 |
| `records` | 끊겨도 이어 갈 기록 | 일지, 저장한 작업 |
| `server` | 서버와 말하기 | 요청, 작업을 쥐고 있기, 전 작업을 이어 갈지 묻기 |
| `pace` | 천천히 하기 | 서버의 허락, 동작 사이의 시간 |
| `photos` | 사진 한 장 | 받기, 판정, 올리기 |
| `instagram` | 화면 읽기 | 목록, 포스트, 슬라이드 |
| `campaign` | 한 프로필의 수집 | 위의 모든 것을 차례대로 |
| `upkeep` | 앱의 관리 | 업데이트, 옛 이름 옮기기, 장비의 상태 |
| `captions` | 캡션 프로그램이 쓰는 것 | 처음 준비, 서버에 묻기 |
| `commands` | 앱이 부르는 짧은 명령 | 한 줄로 묻고 답하기 |

## desktop: 앱

| 부품 | 맡는 일 |
|---|---|
| `shared` | 화면과 프로그램이 함께 쓰는 모양과 문장 |
| `host` | 브라우저와 엔진. 아래에서 위로: `instagram`(주소, 거절, 속도), `base`(주고받는 형식, 저장, 시스템의 차이를 묻는 자리), `captions`, `browser`, `engine`, `controller`, `mac`, `windows` |
| `main` | 앱 프로그램. 아래에서 위로: `base`(이 컴퓨터에 남기는 파일), `server`(서버와 말하기, 프로필, 앱의 설정), `photos`, `captions`, `logs`, `upkeep`(시작, 업데이트, 옛 버전), `collecting`(수집의 차례와 일정), `window`(창, 트레이, 알림), `requests`(화면과 명령줄의 요청), `startup`(켜지고 꺼지는 차례) |
| `renderer` | 화면. 아래에서 위로: `parts`(앱에 묻고 듣는 자리), `connecting`, `captions`, `profiles`, `collect`, `status`(상태와 기록), `settings` |

## ui와 서버의 화면

| 부품 | 맡는 일 |
|---|---|
| `ui` | 앱과 웹이 함께 쓰는 화면. 아래에서 위로: `words`(말과 숫자), `base`(아이콘, 글쇠, 시계), `parts`(버튼, 칸, 사진, 안내), `pace`(한도와 시간), `profiles`(프로필 관리) |
| `server/web` | 서버의 화면. 아래에서 위로: `words`(말), `base`(서버에 묻고 듣기), `frame`(메뉴와 화면의 틀), `progress`(진행, 업데이트, 점검), `gallery`, `cleanup`, `computers`, `phone`, `profiles`, `collections`(수집 목록), `server`(저장과 바뀐 점), `settings` |

방향은 `scripts/tidy.json`의 `order`가 정하고 `scripts/tidy.mjs`가 막습니다. 부품 폴더 밖의 파일(`main.ts`, `App.tsx`, `host.ts`)만 모든 부품을 모읍니다.
