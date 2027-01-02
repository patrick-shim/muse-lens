// Generated from release.json by scripts/release.mjs.
export const CLIENT_VERSION = '0.01.14';
export const CLIENT_BUILD = 264;
export const PRODUCT_NAME = 'MuseLens';
/** What this app speaks, and the oldest of the server that it still understands. */
export const CLIENT_CONTRACT = { number: 2, accepts_from: 2 };
/** What is new in this version, in Korean and in English. */
export const CLIENT_NOTES = {
  "notes": [
    "여러 프로필을 오래 받은 뒤 수집이 끝나면 알림이 나옵니다.",
    "캡션이 남은 사진의 수를 바르게 셉니다.",
    "오래 쉰 뒤 첫 사진이 들어왔을 때 캡션을 쓰지 않는다고 잘못 알리던 것을 고쳤습니다.",
    "휴지통이 다음 수집 때 다시 올 사진을 바르게 알려 줍니다.",
    "쉬기와 업데이트 같은 평범한 일은 로그에 경고로 남지 않습니다.",
    "캡션 \"다시 쓰기\"를 누르면 새 사진보다 먼저 씁니다.",
    "캡션을 쓰던 컴퓨터가 꺼지면 \"쓰는 중\"으로 남지 않고, 취소할 수 있습니다.",
    "저장하지 못한 사진을 만나도 그 프로필의 나머지를 이어서 받고, 그 사진은 다음에 다시 받습니다."
  ],
  "notes_en": [
    "When a long collection of several profiles ends, you are told.",
    "The number of photos that still need a caption is right.",
    "The first photo after a long rest no longer brings a wrong notice that captions are not written.",
    "The trash says rightly which photos the next collection brings back.",
    "Ordinary things like rests and updates are no longer warnings in the log.",
    "A caption that you ask to be written again comes before those of new photos.",
    "A caption no longer stays at \"being written\" when its computer was turned off, and can be called off.",
    "A photo that could not be stored no longer stops the rest of its profile, and is taken again later."
  ]
};
