# 클라이언트

| 폴더 | 내용 |
|---|---|
| [desktop](desktop/README.md) | macOS와 Windows가 함께 쓰는 앱(화면, 트레이, 업데이트, 소셜 플랫폼 브라우저와 엔진을 다루는 `src/host`) |
| `engine` | 수집, 인물 판독 요청, 저장, 업데이트를 하는 Rust 프로그램 |
| `caption-engine` | 캡션 컴퓨터 선택과 캡션 작성(Rust) |
| `shared-processing` | 두 시스템이 함께 쓰는 YOLO11n/ONNX 인물 판독 |
| `shared` | 두 시스템의 앱과 엔진이 함께 읽는 파일: 브라우저 스크립트, 판독 모델, 라이선스, 아이콘, 시험 사진 |
| `mac`, `windows` | 시스템별 부분: 사진 처리기(`NativeProcessing`), 설치 파일 만들기(`Scripts`, `DesktopClient/scripts`) |

요구사항은 [서버 SPECS](../server/SPECS.md) 한 곳에 있습니다.
