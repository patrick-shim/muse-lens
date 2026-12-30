// Generated from release.json by scripts/release.mjs.
export const CLIENT_VERSION = '0.00.62';
export const CLIENT_BUILD = 234;
export const PRODUCT_NAME = 'MuseLens';
/** What this app speaks, and the oldest of the server that it still understands. */
export const CLIENT_CONTRACT = { number: 2, accepts_from: 1 };
/** What is new in this version. */
export const CLIENT_NOTES: readonly string[] = [
  "서버 화면이 브라우저 대신 앱 안에서 열립니다. 처음 한 번은 다시 로그인해야 합니다.",
  "새로 연결한 앱은 서버의 설정을 받은 뒤에 첫 수집을 시작합니다. 못 받으면 까닭을 알려 줍니다.",
  "새 버전으로 바꾸지 못하는 컴퓨터에서 한 시간마다 수집을 멈추고 다시 해 보던 것을 하루에 한 번으로 줄였습니다."
];
