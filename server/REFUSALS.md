# 앱의 요청을 거절하는 까닭

서버가 앱의 요청을 거절하는 모든 까닭과, 그때 앱이 할 일입니다. 거절에는 두 헤더가 붙습니다.
`X-MuseLens-Reason`에는 까닭, `X-MuseLens-Answer`에는 앱이 할 일이 적힙니다. 본문의 `code`와
`message`는 이미 설치된 앱을 위해 그대로 둡니다. 옛 앱은 본문에 다른 칸이 있으면 읽지 못합니다.

까닭은 `crates/core/src/base/refusals.rs`에 한 번만 적고 이 표에 한 줄을 더합니다. 시험은 둘이 같은지,
까닭 없는 거절이 코드에 새로 생기지 않았는지(`crates/core/tests/refusals.rs`), 실제 답에 헤더가
있는지 봅니다.

## 앱이 할 일

앱은 모르는 까닭을 받아도 할 일은 압니다. 사람을 기다리는 것은 `update_app`과 `needs_owner`뿐입니다.

- **`ask_again`**: 잠시 뒤 같은 요청을 다시 합니다. 그래도 안 되면 `look_again`과 같습니다.
- **`look_again`**: 작업을 놓고 새로 받아, 서버가 가진 것을 처음부터 다시 봅니다. 같은 까닭이 또 오면
  `pass_profile`과 같습니다.
- **`leave_out`**: 이 포스트나 사진, 기록만 빼고 다음으로 갑니다. 다음 수집 때 다시 봅니다.
- **`begin_anew`**: 이어 갈 수 없는 묶음을 놓고 같은 프로필의 새 묶음을 시작합니다. 저장한 것은
  그대로 있어 다시 받지 않습니다.
- **`pass_profile`**: 이 프로필에 무엇이 모자란지 알리고 다음 프로필로 갑니다.
- **`update_app`**: 앱을 업데이트해야 합니다.
- **`needs_owner`**: 사용자만 바꿀 수 있습니다. 무엇을 바꾸면 되는지 알립니다.
- **`stop`**: 사용자가 멈춘 일이라 그대로 멈춥니다.

## 어느 요청에서나

| 까닭 | 할 일 | 요청 | 조건과 생기는 길 |
|---|---|---|---|
| `request_invalid` | `pass_profile` | 모든 요청 | 몸통이나 값이 약속한 모양이 아님. 앱이나 서버의 잘못이고, 서버만 먼저 새로 바뀐 뒤 아주 오래된 앱에서도 생김 |
| `request_too_large` | `pass_profile` | 모든 요청 | 몸통이 한도보다 큼. 사진 한 장이 서버의 한도를 넘을 때도 |
| `request_keyless` | `update_app` | 바꾸는 요청 | 요청 번호가 없음. 아주 오래된 앱 |
| `request_key_unexpected` | `update_app` | worklist | 읽기만 하는 요청에 번호가 있음. 아주 오래된 앱 |
| `request_key_differs` | `leave_out` | events | 몸통과 헤더의 요청 번호가 다름 |
| `request_length_invalid` | `ask_again` | 모든 요청 | 크기를 적은 헤더가 깨짐. 사이에 있는 프록시 |
| `request_slow` | `ask_again` | 모든 요청 | 정한 시간 안에 끝나지 않음. NAS나 DB가 느리거나 서버가 바쁠 때 실제로 생김(504) |
| `address_unknown` | `needs_owner` | 모든 요청 | 서버가 모르는 주소로 물음. 서버의 주소가 바뀌었거나 프록시의 설정 |
| `route_unknown` | `needs_owner` | 모든 요청 | 서버가 앱보다 옛 버전 |
| `method_unknown` | `needs_owner` | 모든 요청 | 서버가 앱보다 옛 버전 |
| `answer_differs` | `begin_anew` | 바꾸는 요청, reconcile | 같은 번호로 다른 것을 물음. 답을 못 받은 요청이 남은 채 앱이 새 버전이 되어 같은 요청을 다르게 적을 때. 기다려도 풀리지 않음 |
| `record_broken` | `pass_profile` | 모든 요청 | 서버가 전에 적은 것을 읽지 못하거나, 하려던 답이 약속한 모양이 아님. 그때는 아무것도 바꾸지 않고 `answer_breaks_contract`를 기록함. 서버의 잘못이며 이 프로필이나 사진에만 해당 |
| `changed_meanwhile` | `look_again` | 바꾸는 요청 | 같은 순간에 다른 것이 먼저 바꿈. 사용자의 변경, 다른 컴퓨터, 서버의 저장 작업 |

## 컴퓨터

| 까닭 | 할 일 | 요청 | 조건과 생기는 길 |
|---|---|---|---|
| `computer_unknown` | `needs_owner` | 모든 요청 | 사용자가 서버에서 컴퓨터를 끊었거나 다시 연결했음. DB를 옛 백업으로 되살린 뒤에도 |
| `connection_ended` | `needs_owner` | connections | 연결을 묻는 동안 시간이 지났거나 이미 답했음 |
| `app_too_old` | `update_app` | claim | 서버가 요구하는 것을 이 앱이 모름 |
| `app_unsupported` | `update_app` | enroll, connections, heartbeat | 서버와 앱의 약속 버전이 다름 |
| `detector_differs` | `update_app` | claim, processing-upgrade | 앱의 인물 판독기가 서버의 설정과 다름. 새 판독기를 켠 뒤 옛 앱 |
| `package_unknown` | `look_again` | updates | 새 버전이 게시되어 옛 파일이 내려감 |
| `package_part_unknown` | `look_again` | updates | 이어 받던 파일의 크기가 바뀜 |

## 다음 작업 받기

| 까닭 | 할 일 | 요청 | 조건과 생기는 길 |
|---|---|---|---|
| `server_updating` | `ask_again` | claim | 서버가 업데이트나 점검을 기다림 |
| `places_taken` | `ask_again` | claim | 이 컴퓨터의 바로 앞 실행이 아직 안 끝났거나 자리가 모두 참 |
| `run_waiting` | `ask_again` | claim | 묶음에 남은 일이 있지만 지금 시작할 것이 없음 |
| `archive_away` | `ask_again` | claim | NAS가 재부팅 중이거나 닿지 않음. 새 묶음을 시작할 때와 이어 받을 때 모두 |
| `archive_off` | `needs_owner` | claim | 작업이 정해 둔 저장소를 사용자가 껐음 |
| `archive_unclear` | `needs_owner` | claim | 쓸 저장소가 하나도 등록되지 않았거나 둘 이상 켜져 있음 |
| `job_settling` | `ask_again` | claim | 서버가 이 작업의 사진을 아직 저장하거나 NAS를 살펴보는 중 |
| `job_not_due` | `ask_again` | claim | 다시 할 때가 아직 안 됨 |
| `job_paused` | `needs_owner` | claim | 사용자가 서버에서 멈춤 |
| `profile_off` | `pass_profile` | claim | 작업이 있는 동안 사용자가 프로필을 끄거나 지움 |
| `profile_unknown` | `pass_profile` | claim | 고른 프로필이 그 사이 꺼졌거나 지워졌음. 앱의 목록이 아직 옛것 |
| `profile_taken` | `pass_profile` | claim | 다른 컴퓨터가 지금 이 프로필을 받는 중이거나 끝나지 않은 다른 작업이 있음 |
| `sets_full` | `look_again` | chosen | 다른 컴퓨터의 묶음을 가져오려는데 이 컴퓨터에 빈 묶음 자리가 없음. 앱은 까닭을 화면에 알리고 수집은 그대로 함 |
| `computer_name_taken` | `look_again` | chosen | 컴퓨터에 새 이름을 붙이려는데 다른 컴퓨터가 이미 그 이름을 씀. 연결을 끊은 컴퓨터의 이름도 셈. 앱과 서버 화면이 그 문장을 보이고, 이름은 그대로 둠 |
| `computer_away` | `look_again` | chosen | 다른 컴퓨터에 일을 시키려는데 그 컴퓨터의 앱이 1분 동안 상태를 알리지 않음. 꺼졌거나 잠들었거나 0.00.70 이전 버전. 시키지 않고 까닭을 화면에 보임 |
| `order_not_now` | `look_again` | chosen | 그 컴퓨터가 지금 할 수 있다고 알린 일(`takes`)에 없음. 이미 멈췄거나 이미 바뀐 때. 시키지 않고 지금 상태를 다시 보여 줌 |
| `set_changed` | `look_again` | chosen | 바꾸려는 묶음이 그사이 다른 곳에서 바뀜. 덮어쓰지 않고, 앱은 지금 묶음을 다시 읽어 보여 줌 |
| `computer_there` | `look_again` | chosen | 가져오거나 지우려는 묶음의 컴퓨터가 방금까지 켜져 있음. 그 컴퓨터에서 바꾸면 됨 |
| `developing_waits` | `look_again` | 서버 화면 | 요청이 막힌 뒤(429) 쉬는 동안 개발 모드를 켜려 함. 바꾸지 않고 까닭을 보임. 쉬는 시간이 끝나면 켤 수 있음 |
| `profile_folderless` | `needs_owner` | claim | 프로필에 폴더가 정해지지 않음 |
| `profiles_missing` | `needs_owner` | claim | 켜 둔 프로필이 하나도 없음 |
| `settings_missing` | `needs_owner` | claim | 서버의 수집 설정이 아직 없음 |
| `settings_old` | `needs_owner` | claim | 서버의 수집 설정이 옛 버전의 것 |
| `browser_differs` | `begin_anew` | claim, processing-upgrade | 작업이 정해 둔 브라우저와 앱의 것이 다름. 옛 앱이 시작한 작업 |
| `run_of_another` | `begin_anew` | claim | 묶음이 다른 컴퓨터의 것. 이 컴퓨터를 다시 연결해 번호가 바뀐 뒤 옛 기록으로 이어 받을 때 |
| `run_unknown` | `begin_anew` | processing-upgrade | 서버에 그 묶음이 없음. DB를 옛 백업으로 되살린 뒤 |
| `run_over` | `begin_anew` | processing-upgrade | 묶음이 끝났거나 다른 컴퓨터의 것 |
| `job_old` | `begin_anew` | claim | 작업이 옛 버전의 설정과 약속으로 만들어짐 |
| `job_unknown` | `begin_anew` | status | 서버에 그 작업이 없음. DB를 되살렸거나 다른 컴퓨터가 이어 받음 |
| `job_over` | `begin_anew` | processing-upgrade, assets | 그 작업이 그 사이 끝남 |
| `job_in_use` | `ask_again` | processing-upgrade | 묶음의 작업 가운데 하나가 아직 진행 중이거나 저장 중 |
| `job_unsettled` | `begin_anew` | processing-upgrade | 사진을 확인하거나 올리던 중에 멈춘 기록이 남음. 저절로 풀리지 않음 |
| `job_differs` | `begin_anew` | processing-upgrade | 앱이 기억하는 실행, 설정, 판독기가 서버의 기록과 다름 |
| `model_unapproved` | `update_app` | processing-upgrade | 앱의 인물 판독기를 서버가 아직 모르거나 더는 쓰지 않음 |

## 작업을 할 권리

| 까닭 | 할 일 | 요청 | 조건과 생기는 길 |
|---|---|---|---|
| `lease_lost` | `look_again` | 작업의 모든 요청 | 작업이 끝났거나 다른 컴퓨터가 이어 받음 |
| `lease_expired` | `look_again` | 작업의 모든 요청 | 컴퓨터가 잠들었거나 네트워크가 끊겨 제때 소식을 전하지 못함 |
| `lease_renewed` | `look_again` | 작업의 모든 요청 | 같은 작업이 새로 시작됨. 옛 실행이 뒤늦게 물음 |
| `lease_token_old` | `look_again` | 작업의 모든 요청 | 같은 작업이 새로 시작됨 |
| `lease_of_another` | `look_again` | 작업의 모든 요청 | 다른 컴퓨터가 이어 받음 |
| `job_cancelled` | `stop` | 작업의 모든 요청 | 사용자가 서버에서 취소함 |

## 프로필의 목록

| 까닭 | 할 일 | 요청 | 조건과 생기는 길 |
|---|---|---|---|
| `list_closed` | `look_again` | discoveries, assets | 목록이나 작업이 이미 닫힘. 닫는다는 요청의 답을 잃었을 때 |
| `list_kind_differs` | `look_again` | discoveries | 새 글만 볼지 끝까지 볼지가 서버의 판단과 다름. 작업을 받은 뒤 사진이 지워졌거나 기간이 바뀜 |
| `list_checkpoint_differs` | `look_again` | discoveries | 이어 읽을 자리가 서버의 기록과 다름 |
| `list_out_of_order` | `look_again` | discoveries | 목록의 조각이 빠졌거나 두 번 옴. 답을 잃은 뒤 |
| `list_unfinished` | `look_again` | discoveries, worklist | 목록의 끝을 보지 못했거나 아직 확인하지 않은 포스트가 있음 |
| `list_changed` | `look_again` | discoveries, worklist | 두 번 읽은 목록이 서로 다름. 읽는 동안 계정 주인이 글을 올리거나 지움 |
| `list_limited` | `needs_owner` | discoveries | 사용자가 정한 목록의 한도에 닿아 끝을 증명할 수 없음 |
| `list_missing` | `look_again` | worklist | 목록을 하나도 읽기 전에 물음. 그날의 목록 한도가 남지 않았을 때 |
| `skips_not_agreed` | `look_again` | worklist, skip, defer, resume | 작업을 받을 때 정한 건너뛰기 방식과 다르게 물음. 앱이 중간에 바뀜 |

## 포스트

| 까닭 | 할 일 | 요청 | 조건과 생기는 길 |
|---|---|---|---|
| `post_unlisted` | `leave_out` | resume, inspect, seal, defer, assets | 이번에 읽은 목록에 없는 포스트. 목록을 다시 읽는 사이 지워짐 |
| `post_closed` | `leave_out` | inspect, resume, seal, defer, skip, assets | 이 작업에서 이미 끝났거나 받을 것이 아닌 포스트. 앞선 답을 잃었을 때. inspect와 resume에서는 하려던 답이 약속한 모양이 아닐 때도 이 포스트만 뺌. 옛 앱은 이 거절이 여러 포스트에서 잇달아 오면 플랫폼 화면이 바뀌었다고 잘못 알리고 멈춰서, 사용자가 계속을 눌러야 다시 함 |
| `post_skipped` | `leave_out` | analysis | 이미 건너뛴 포스트의 사진 |
| `post_settling` | `leave_out` | skip | 받은 사진을 서버가 아직 저장하는 중 |
| `post_date_differs` | `leave_out` | inspect | 플랫폼이 보여 준 날짜가 전에 적은 것과 다름. 달력의 시간대를 바꾼 뒤에도 |
| `slides_differ` | `leave_out` | assets, uploads, seal, resume | 올린 사람이 묶음 포스트의 장을 바꾸거나 빼서 전에 적은 것과 다름 |
| `slides_too_many` | `leave_out` | seal | 묶음 포스트의 장이 설정보다 많음 |
| `slides_unfinished` | `leave_out` | assets, seal | 포스트의 어떤 장이 아직 확인되지 않았거나 저장되지 않음 |
| `posts_unfinished` | `look_again` | complete | 끝났다고 했지만 서버에는 덜 된 포스트나 사진이 있음 |

## 사진

| 까닭 | 할 일 | 요청 | 조건과 생기는 길 |
|---|---|---|---|
| `photo_unknown` | `leave_out` | analysis, asset-receipts, content | 서버에 그 사진의 기록이 없음 |
| `photo_invalid_number` | `leave_out` | analysis | 사진의 번호가 잘못됨 |
| `photo_too_large` | `leave_out` | assets, analysis | 사진이 정한 크기나 화소보다 큼 |
| `photo_kind_refused` | `leave_out` | assets | 받지 않는 그림 형식 |
| `photo_bytes_differ` | `leave_out` | assets, uploads, content | 플랫폼이 같은 사진의 다른 파일을 줌. 멈췄다 이어 받을 때 |
| `photo_settling` | `leave_out` | assets, uploads, resume | 올리던 중에 끊긴 사진을 서버가 아직 정리하는 중 |
| `photo_set_aside` | `leave_out` | analysis, uploads | 서버가 전에 이상하다고 따로 둔 사진 |
| `report_differs` | `leave_out` | analysis | 판독 결과가 정한 판독기나 사진과 맞지 않음 |
| `report_unsure` | `leave_out` | analysis | 사람인지 판독하지 못한 결과 |
| `upload_closed` | `leave_out` | uploads, content | 이미 끝났거나 다른 실행이 올리던 자리 |
| `upload_cut` | `leave_out` | content | 올라온 것이 앱이 말한 크기나 해시와 다름. 네트워크가 중간에 끊김 |

## 기록

| 까닭 | 할 일 | 요청 | 조건과 생기는 길 |
|---|---|---|---|
| `note_out_of_order` | `leave_out` | events | 기록의 순서가 어긋남. 기록은 버려도 됨 |
