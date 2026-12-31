// Generated from release.json by scripts/release.mjs.
export const CLIENT_VERSION = '0.00.95';
export const CLIENT_BUILD = 249;
export const PRODUCT_NAME = 'MuseLens';
/** What this app speaks, and the oldest of the server that it still understands. */
export const CLIENT_CONTRACT = { number: 2, accepts_from: 2 };
/** What is new in this version, in Korean and in English. */
export const CLIENT_NOTES = {
  "notes": [
    "프로필 동그라미에 어느 컴퓨터에서나 같은 사진이 나옵니다. 서버가 프로필마다 한 장을 고릅니다.",
    "아주 큰 프로필은 목록 한도가 새 포스트에 닿을 만큼 남았을 때 목록을 훑습니다. 전에는 이미 아는 포스트만 훑다가 한도를 다 쓰기도 했습니다.",
    "서버와 연결이 끊긴 동안 그 안내가 깜박이지 않습니다."
  ],
  "notes_en": [
    "The circle of a profile shows the same photo on every computer. The server chooses one for each profile.",
    "The list of a very large profile is read when enough is left of the limit to reach new posts. Before, it could all be used up on known ones.",
    "While the server cannot be reached, the notice about it no longer comes and goes."
  ]
};
