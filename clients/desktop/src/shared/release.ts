// Generated from release.json by scripts/release.mjs.
export const CLIENT_VERSION = '0.00.93';
export const CLIENT_BUILD = 247;
export const PRODUCT_NAME = 'MuseLens';
/** What this app speaks, and the oldest of the server that it still understands. */
export const CLIENT_CONTRACT = { number: 2, accepts_from: 2 };
/** What is new in this version, in Korean and in English. */
export const CLIENT_NOTES = {
  "notes": [
    "사진과 포스트 사이의 기다림을 줄였습니다. 다음 포스트까지 1~3초, 한 포스트 안의 다음 사진까지 1~5초이고, 속도가 늦춰진 동안에도 같습니다. 하루와 시간당 한도, 요청 제한을 받은 뒤의 쉼은 그대로입니다.",
    "사진을 저장하면 캡션을 더 빨리 쓰기 시작합니다.",
    "앱이 꺼져서 멈춘 작업을 일시정지라고 하지 않습니다. 저절로 이어서 받는 설정이 꺼져 있으면 까닭을 알려 주고, 그 자리에서 켤 수 있습니다.",
    "앱을 지웠다가 다시 설치한 뒤에도 컴퓨터를 켜면 앱이 함께 시작합니다.",
    "명령이 거절된 까닭을 한 가지 방식으로 알려 줍니다."
  ],
  "notes_en": [
    "Shorter waits: 1 to 3 seconds before the next post and 1 to 5 before its next photo, also at a slowed pace. The limits of a day and an hour and the rest after a rate limit stay.",
    "Captions begin sooner after a photo is saved.",
    "Work that stopped because the app was closed is no longer called paused. If continuing by itself is off, you can turn it on there.",
    "The app starts with the computer again after it was removed and installed anew.",
    "Commands tell in one way why something was refused."
  ]
};
