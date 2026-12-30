# 기록이 지켜야 할 약속

무엇이 어떤 순서로 멈추거나 꺼져도 언제나 참이어야 하는 것과, 그것을 무엇이 지키는지입니다.

- **DB가 지킴**: 제약, 고유 인덱스, 트리거. 어긋난 기록은 저장되지 않습니다.
- **서버가 지킴**: 여러 표에 걸쳐 있어 제약 하나로는 말할 수 없는 것. 한 트랜잭션 안에서 함께
  바꿉니다. 어긋난 곳은 `muselens server database verify`가 찾습니다. 읽기만 합니다.
- **NAS와의 일치**는 파일을 읽어야 알 수 있어 `muselens server archive check --preview`가 봅니다.

새 약속은 DB가 지킬 수 있으면 DB에 맡기고, 아니면 `crates/postgres/sql/compact/promises`에 어긋난
기록을 찾는 문장 하나를 더하고 아래에 적습니다. 시험은 약속마다 일부러 깨뜨려 찾아내는지 봅니다.

## DB가 지키는 것

| 약속 | 지키는 것 |
|---|---|
| 내용이 같은 사진은 기록이 하나 | `photos`의 고유 키(크기, SHA-256, BLAKE3) |
| NAS의 한 자리에는 사진 하나. 대소문자와 한글 표기 방식이 달라도 같은 자리 | `live_name` |
| 쓰는 중이거나 옮기는 중인 이름을 다른 사진이 쓰지 않음 | 트리거 `reserve_publication` |
| NAS에 쓰는 일은 한 번에 하나 | `active_writer` |
| 자리의 사진이 바뀌지 않음 | 트리거 `track_place` |
| 한 프로필에 같은 포스트가 하나, 한 포스트의 한 장에 기록이 하나 | `posts`, `post_photos`의 고유 키 |
| 한 프로필에 끝나지 않은 작업이 하나 | `active_profile` |
| 한 작업, 한 컴퓨터, 한 자리에 진행 중인 수집이 하나 | `active_job`, `active_client`, `active_slot` |
| 앱이 보낸 사진 하나에 확인과 저장이 한 번씩만 대기열에 있음 | `verification_owner`, `publication_owner` |
| 사진 하나의 캡션은 한 컴퓨터만 씀 | `caption_owner` |
| 보여 주는 캡션은 그 사진의 캡션 | `photos`의 외래 키 |
| 쓰는 설정은 종류마다 하나 | `one_active_setting` |
| 이력과 캡션은 고치거나 지우지 않음 | 트리거 `protect_events`, `protect_captions` |

## 서버가 지키는 것

이름은 `database verify`가 답하는 이름입니다.

| 이름 | 약속 | 지키는 곳 |
|---|---|---|
| `slides_hold_photos` | 저장된 장마다 사진이 있고, 그 사진의 자리가 적혀 있음 | 저장을 마치는 트랜잭션(`worker/publication`). 사진과 자리가 짝인 것은 외래 키 |
| `slides_are_what_came` | 앱이 보낸 사진과 저장한 사진의 내용이 똑같음 | 저장 전과 뒤의 해시 확인(`worker/publication`, `worker/receipts`) |
| `removed_photos` | 없어진 사진 표시가 사진의 자리와 맞음 | 트리거 `track_place` |
| `captions_are_shown` | 캡션이 있는 사진은 그중 하나를 보여 줌 | 트리거 `first_caption` |
| `finished_posts` | 끝난 포스트의 장 수가 맞고, 모든 장이 끝났음 | 작업을 끝내는 트랜잭션(`worker/jobs.rs`) |
| `jobs_and_runs` | 수집 중인 작업에만 일하는 컴퓨터가 있음 | 작업을 맡기고, 끝내고, 되찾는 트랜잭션(`compact/jobs`). 저장한 파일이 깨져 실패할 때는 `worker/jobs/end_runs.sql` |
| `finished_jobs` | 성공한 작업에 남은 포스트나 사진이 없음 | 작업을 끝내는 트랜잭션(`worker/jobs.rs`). 옛 서버가 남긴 포스트는 다음 수집이 다시 열고, 끝나면 남은 것으로 세지 않음 |
| `receipts_go_on` | 서버를 기다리는 사진은 모두 대기열에 있음 | 받은 것과 대기열을 함께 적음. 빠진 것은 `worker/queue/missing_tasks.sql`이 채움 |
| `queue_goes_on` | 시작한 저장 작업이 멈춘 채로 있지 않음 | 끝난 시간을 보고 되돌림(`worker/queue/recover_tasks.sql`) |
| `queue_is_wanted` | 대기열에 필요 없는 일이 없음 | 받은 것과 대기열을 함께 끝냄(`worker/queue`) |
| `settings_are_there` | 수집 기준, 저장소, 프로필 폴더가 정해져 있음 | 처음 설정과 설정을 바꾸는 트랜잭션 |

서버는 이 약속들을 켜질 때와 하루에 한 번 스스로 봅니다. 어긋난 것이 15분 뒤에도 그대로면 앱과 상태 화면이
알립니다. 저절로 고치지는 않습니다. DB가 디스크에 다 쓰기 전에 답하도록 바뀌어 있으면(`fsync`,
`full_page_writes`, `synchronous_commit`) 그것도 알립니다.

## NAS와의 일치

| 약속 | 지키는 것 |
|---|---|
| DB에 있다고 적힌 사진은 NAS에 있음 | 쓴 파일을 다시 읽어 확인한 뒤에만 적음. 직접 지운 것은 NAS 확인과 수집 전 확인이 알아챔 |
| 이 서버가 NAS에 쓴 사진은 DB에 있음 | 쓰기 전에 이름을 예약하고, 끊기면 그 예약에서 이어 감 |
| 직접 더하거나 이름을 바꾼 파일도 기록됨 | NAS 확인(`archive check`) |

## 무슨 일이 생기면

위의 약속이 깨지지 않는 까닭을 상황으로 적은 것입니다. 새 상황을 찾으면 시험을 먼저 더하고 여기에
적습니다. 시험은 `crates`에서의 자리이고, `tests/`로 시작하는 것은 이 폴더의 스크립트입니다.

| 무슨 일 | 어떻게 되나 | 시험 |
|---|---|---|
| 사진을 받거나 쓰거나 이름을 붙이는 도중에 서버가 꺼짐 | 켜지면 예약한 이름에서 이어 감. 사진은 한 장만 남음 | `http/tests/compact_media/cuts.rs`(모든 걸음에서 끊어 봄) |
| 받은 사진을 두는 서버 컴퓨터를 잃음 | 앱에 그 사진을 다시 달라고 함 | `cuts.rs`의 `of_the_computer_for_good` |
| 휴지통으로 옮기거나 되돌리거나 이름을 바꾸는 도중에 끊김 | DB에 적어 둔 뜻대로 끝내거나 처음으로 되돌림 | `media/tests/mover.rs`, `mover_database.rs` |
| NAS가 끊기거나 답이 없음 | 저장을 멈추고 기다림. 실패로 세지 않고, 없어진 사진으로 적지 않음 | `compact_media/outages.rs`, `a_disconnected_nas_changes_nothing` |
| NAS의 폴더 하나만 읽히지 않음 | 그 프로필만 기다리고 나머지는 계속함 | `one_unreadable_folder_holds_up_no_other_profile` |
| 다른 폴더나 빈 폴더가 NAS의 자리에 연결됨 | 저장소의 표시 파일이 달라 쓰지 않음 | `media/tests/mover.rs`, `media/src/storage/tests/archive.rs` |
| NAS의 사진이 깨짐 | 해시가 달라 알림. 덮어쓰지 않음 | `compact_media/damaged.rs` |
| NAS에서 직접 지우거나 더하거나 이름을 바꿈, 수집 도중에도 | 확인할 때 DB가 NAS를 따라감 | `compact_media/by_hand.rs`(아무 순서로나 섞어 봄) |
| DB가 바쁘거나 오래 잠김 | 기다렸다가 이어 감. 시도로 세지 않음 | `compact_media/outages.rs` |
| 서버의 시계가 뒤로 감 | 기다리던 일이 멈추지 않음 | `a_clock_set_back_holds_nothing_up` |
| 여러 컴퓨터가 같은 사진을 함께 보냄 | 한 장만 저장하고 둘 다 끝남 | `two_computers_bring_the_same_bytes`, `crowd.rs` |
| 기록이 서로 어긋남 | 하루에 한 번 스스로 찾아 알림. 고치지 않음 | `every_broken_promise_is_found` |
| DB가 디스크를 기다리지 않게 바뀜 | 알림 | `a_database_that_does_not_wait_is_found` |
| 백업하는 도중에 디스크가 차거나 끊기거나 파일이 깨짐 | 전의 백업은 그대로. 온전한 것만 백업으로 셈 | `tests/compact-backup.sh` |
| 하루에 여러 버전을 설치함 | 설치 전의 백업은 따로 세므로 매일의 백업을 밀어내지 않음. 같은 날의 백업이 여럿이면 다른 날의 하나뿐인 백업보다 먼저 지움 | `tests/compact-backup.sh`, `backup/names.rs` |
| DB를 잃음 | 백업에서 `restore`. 도중에 끊기면 같은 명령을 다시 | `tests/compact-backup.sh` |
| 서버 컴퓨터를 잃음 | 잠긴 백업의 복사본과 복구 열쇠로 설정, 설치 때의 비밀번호, DB를 새 컴퓨터에 되돌림([안내](operations/README.md#a-server-computer-that-is-lost)) | `tests/first-install.sh`, `tests/compact-backup.sh` |
| 되살린 백업보다 NAS가 새것임 | NAS의 사진은 그대로 두고 DB가 따라감. 있는 사진은 다시 받지 않음 | `compact_media/restored.rs` |
| 되살린 뒤에 옛 서버를 다시 켬 | NAS에 적힌 서버만 저장함. 옛 서버는 알리고 기다림 | `compact_media/restored.rs`, `tests/first-install.sh` |
| 백업한 뒤에 연결을 끊은 컴퓨터가 되살린 서버에 옴 | 컴퓨터는 모두 다시 승인받아야 함 | `compact_media/restored.rs`, `tests/compact-backup.sh` |
| 백업은 있는데 되살아나지 않음 | 한 달에 한 번 임시 DB에 되살려 보고, 안 되면 알림 | `tests/compact-backup.sh` |
