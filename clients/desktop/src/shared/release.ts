// Generated from release.json by scripts/release.mjs.
export const CLIENT_VERSION = '0.00.99';
export const CLIENT_BUILD = 253;
export const PRODUCT_NAME = 'MuseLens';
/** What this app speaks, and the oldest of the server that it still understands. */
export const CLIENT_CONTRACT = { number: 2, accepts_from: 2 };
/** What is new in this version, in Korean and in English. */
export const CLIENT_NOTES = {
  "notes": [
    "앱에서 페이지가 가려지거나 창이 낮을 때 다음 사진을 못 찾아 포스트를 건너뛰던 문제를 고쳤습니다.",
    "수집 화면 위쪽 글이 바뀌어도 아래가 움직이지 않습니다.",
    "열어도 받지 못한 포스트는 다음 수집에서 새 포스트 뒤로 보냅니다.",
    "두 사람이 함께 올린 포스트를 알아보지 못했을 때 그 까닭을 로그에 더 자세히 남깁니다.",
    "앱을 막 켰을 때 캡션을 기다리는 사진이 잠깐 0으로 보이던 것을 고쳤습니다."
  ],
  "notes_en": [
    "Posts are no longer passed over because the page was covered in the app or the window was low.",
    "The collecting screen stays still while the words at its top change.",
    "A post that could not be taken comes after the new posts in the next collection.",
    "The log tells more about why a post of two people was not recognized.",
    "Right after a start the app no longer shows for a moment that no photos wait for a caption."
  ]
};
