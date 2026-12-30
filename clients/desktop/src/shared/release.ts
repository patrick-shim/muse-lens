// Generated from release.json by scripts/release.mjs.
export const CLIENT_VERSION = '0.00.81';
export const CLIENT_BUILD = 242;
export const PRODUCT_NAME = 'MuseLens';
/** What this app speaks, and the oldest of the server that it still understands. */
export const CLIENT_CONTRACT = { number: 2, accepts_from: 2 };
/** What is new in this version, in Korean and in English. */
export const CLIENT_NOTES = {
  "notes": [
    "쉬는 중에 업데이트된 앱이 마침 서버가 다시 시작하던 때와 겹치면, 서버가 돌아온 것을 너무 늦게 알아 이전 버전으로 되돌아가던 문제를 고쳤습니다.",
    "앱이 0.00.65 이상의 서버와만 일합니다. 그보다 오래된 서버에는 먼저 서버를 업데이트하라고 말합니다."
  ],
  "notes_en": [
    "An app that was updated during a rest, just while the server restarted, found the server too late and went back to the version before. It looks for it soon now.",
    "The app works only with a server from 0.00.65 on. For an older one it says that the server has to be updated first."
  ]
};
