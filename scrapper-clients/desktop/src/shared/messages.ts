// The engine and the native hosts write their activity in English, for a log. Here it becomes
// what an owner wants to know. A line that only a developer understands is left out.
import { count } from '../../../../scrapper-ui/src/format';
import type { Situation } from '../../../../scrapper-ui/src/words';

type Line = { text: string; tone?: 'ok' | 'warn' | 'bad' };

const LINES: readonly [RegExp, string | ((found: RegExpExecArray) => string | undefined), Line['tone']?][] = [
  [/^Authenticated Docker API connection is ready/, '서버에 연결했습니다'],
  [/^Slide (\d+): .*(server resume accepted|transfer skipped)/, (m) => `${m[1]}번째 사진은 이미 있어서 넘어갔습니다`],
  [/^Slide (\d+): server confirmed filtering/, (m) => `${m[1]}번째 사진은 사람이 없어 저장하지 않았습니다`],
  [/^Slide (\d+): server accepted upload/, (m) => `${m[1]}번째 사진을 NAS로 보냈습니다`],
  [/^Slide (\d+): Saved\./, (m) => `${m[1]}번째 사진은 NAS에 이미 있습니다`],
  [/^Slide (\d+): video observed/, (m) => `${m[1]}번째는 영상이라 넘어갔습니다`],
  [/^Opening the next (eligible|registered) post/, '포스트를 열었습니다'],
  [/^Post is already terminal/, '이미 받은 포스트라 넘어갔습니다'],
  [/^Post deferred safely/, '포스트 하나를 나중에 다시 보기로 했습니다', 'warn'],
  [/^A registered post could not be checked/, '포스트 하나를 읽지 못해 나중에 다시 봅니다', 'warn'],
  [/^This profile was switched off or removed/, '꺼졌거나 뺀 프로필이라 다음 프로필로 넘어갔습니다'],
  [/^Skipped one post because ownership/, '다른 사람의 포스트라 넘어갔습니다'],
  [/^Skipped post /, '열 수 없는 포스트를 넘어갔습니다', 'warn'],
  [/^Shared pace: .*continuing in (\d+) seconds/, '계정을 지키려고 잠깐 쉬는 중'],
  [/^Job saved:/, '받은 사진이 모두 저장된 것을 확인했습니다'],
  [/^The computer slept\./, '잠자기에서 깨어나 이어서 하는 중'],
  [/^Server job claimed/, '수집을 시작했습니다'],
  [/^Profile list read: (\d+) posts/, (m) => (m[1] === '0' ? '새로 올라온 포스트가 없습니다' : `받을 포스트 ${count(Number(m[1]))}개를 찾았습니다`)],
  [/^Waiting for profile grid: reloading|^Profile grid recovery/, '포스트 목록을 다시 여는 중'],
  [/^Instagram (reported a rate limit|asked to slow down)/, '인스타그램이 요청을 잠시 막았습니다', 'warn'],
  [/^Instagram requires review/, '인스타그램이 확인을 요청했습니다', 'warn'],
  [/^Log into Instagram/, '인스타그램 로그인이 필요합니다', 'warn'],
  [/Stopped by the operator|^Work stopped/, '일시정지했습니다'],
  [/^Automatic resume cancelled/, '자동으로 이어서 하기를 취소했습니다'],
];

/** One line of the history, or nothing when it is only for a developer. */
export function historyLine(message: string, level: 'info' | 'warning' | 'error'): Line | undefined {
  for (const [pattern, words, tone = 'ok'] of LINES) {
    const found = pattern.exec(message);
    if (!found) continue;
    const text = typeof words === 'string' ? words : words(found);
    return text === undefined ? undefined : { text, tone };
  }
  if (/[가-힣]/.test(message)) return { text: message, tone: level === 'error' ? 'bad' : level === 'warning' ? 'warn' : 'ok' };
  if (level === 'error') return { text: '문제가 생겨 멈췄습니다. 받은 것은 그대로 있습니다', tone: 'bad' };
  return undefined;
}

/** The owner stopped it. That is no problem and needs no explanation. */
export const stoppedByOwner = (message: string) => /Stopped by the operator|^Work stopped|^Stopped before/.test(message);

/** What the page of Instagram has to be shown for. */
export function pageNeeded(message: string): Extract<Situation, 'sign_in' | 'check_screen' | 'restricted'> | undefined {
  if (/^Log into Instagram|Log in manually/.test(message)) return 'sign_in';
  if (/Instagram requires (operator )?review/.test(message)) return 'check_screen';
  return undefined;
}

const PROBLEMS: readonly [RegExp, string, string][] = [
  [/older than this app/, '서버를 먼저 업데이트해 주세요', '서버가 앱보다 옛 버전이라 시작하지 않았습니다. 받은 것은 그대로 있습니다.'],
  [/person check does not work|Person detection could not/, '사람 확인이 작동하지 않습니다', '확인하지 못한 사진을 올리지 않도록 멈췄습니다. 앱을 다시 연 뒤 계속해 주세요.'],
  [/Several posts could not be read|Some posts could not be acquired/, '읽지 못한 포스트가 있습니다', '받은 사진은 모두 그대로 있습니다. 계속을 누르면 남은 포스트를 다시 봅니다.'],
  [/archive .*(unavailable|disabled)/, 'NAS에 닿지 않습니다', '사진을 잃지 않도록 멈췄습니다. NAS가 켜져 있는지 확인한 뒤 계속해 주세요.'],
  [/profile is disabled|profile is unavailable/, '꺼져 있는 프로필입니다', '프로필을 켜면 이어서 받을 수 있습니다.'],
  [/already belongs to an unfinished run/, '이 프로필에는 받다 만 일이 있습니다', '프로필 목록에서 이 프로필을 다시 골라 이어서 받아 주세요.'],
  [/still processing|waiting for its next|retry time has not/, '서버가 앞의 일을 마무리하고 있습니다', '잠시 뒤에 계속을 눌러 주세요. 받은 것은 그대로 있습니다.'],
  [/could not be verified as the selected profile|profile grid did not become ready/, '포스트 목록을 읽지 못했습니다', '인스타그램이 느리거나 화면이 바뀌었습니다. 계속을 누르면 다시 해 봅니다.'],
  [/cancelled/, '서버에서 취소한 일입니다', '저장한 사진은 그대로 있습니다. 새로 시작할 수 있습니다.'],
  [/lease is no longer owned/, '다른 컴퓨터가 이 일을 이어받았습니다', '두 번 받지 않도록 이 컴퓨터는 멈췄습니다.'],
];

/** Why it stopped, for the cases no situation covers. */
export function problemOf(message: string): { title: string; text: string } {
  const found = PROBLEMS.find(([pattern]) => pattern.test(message));
  if (found) return { title: found[1], text: found[2] };
  if (/[가-힣]/.test(message)) return { title: '수집이 멈췄습니다', text: message };
  return { title: '수집이 멈췄습니다', text: '받은 사진은 그대로 있습니다. 계속을 누르면 멈춘 곳부터 다시 해 봅니다.' };
}

/** Why the first connection to the server did not work. */
export function joinProblem(message: string): string {
  if (/rejected this client enrollment/.test(message)) return '연결 코드가 맞지 않거나 시간이 지났습니다. 서버 화면에서 새 코드를 만들어 넣어 주세요.';
  if (/connection code is not complete/.test(message)) return '연결 코드가 다 들어오지 않았습니다. 서버 화면의 코드를 http부터 끝까지 복사해 주세요. 그래도 안 되면 서버를 먼저 업데이트해 주세요.';
  if (/Enrollment files/.test(message)) return '이 컴퓨터에 남은 예전 연결 정보를 읽지 못했습니다. 새 코드로 다시 해 보세요.';
  if (/could not be reached|unavailable|Connection|deadline|transport/i.test(message)) return '서버에 닿지 않습니다. 집 네트워크나 VPN에 연결돼 있는지 확인해 주세요.';
  return '연결하지 못했습니다. 코드를 다시 확인하거나 새 코드를 만들어 넣어 주세요.';
}

/** Why a run has nothing to do yet. The server or this computer goes on by itself. */
const WAITS: Record<string, { title: string; text: string }> = {
  browser_busy: { title: '다른 컴퓨터가 받고 있습니다', text: '두 번 받지 않도록 기다립니다. 끝나면 바로 이어서 합니다.' },
  campaign_waiting: { title: '차례를 기다립니다', text: '서버가 앞의 일을 마치면 바로 이어서 합니다.' },
  claim_archive_unavailable: { title: 'NAS를 기다립니다', text: '사진을 잃지 않도록 NAS에 닿을 때까지 받지 않습니다. NAS가 켜져 있는지 확인해 주세요.' },
  claim_archive_disabled: { title: 'NAS에 저장하기가 꺼져 있습니다', text: '서버 설정에서 저장을 켜면 바로 이어서 합니다.' },
  claim_profile_unavailable: { title: '꺼져 있거나 지워진 프로필입니다', text: '서버 화면에서 프로필을 켜면 바로 이어서 합니다.' },
  claim_processing: { title: '저장을 마무리하기를 기다립니다', text: '앞서 받은 사진이 NAS에 다 들어가면 이어서 합니다.' },
  claim_not_due: { title: '정해진 시간을 기다립니다', text: '너무 자주 확인하지 않도록 때가 되면 시작합니다.' },
  claim_paused: { title: '서버에서 멈춰 둔 일입니다', text: '서버 화면에서 다시 시작하면 바로 이어서 합니다.' },
};
export const waitOf = (reason: string) => WAITS[reason];

const SKIPS: Record<string, string> = {
  navigation_failed: '포스트가 열리지 않았습니다',
  publication_unavailable: '지워졌거나 볼 수 없는 포스트입니다',
  media_unavailable: '사진을 찾지 못했습니다',
  carousel_incomplete: '여러 장 중 일부를 넘겨 보지 못했습니다',
  download_failed: '사진을 내려받지 못했습니다',
  analysis_failed: '사람이 있는지 확인하지 못했습니다',
  membership_unverified: '이 프로필의 포스트인지 확인하지 못했습니다',
  membership_unavailable: '이 프로필의 포스트인지 볼 수 없었습니다',
};
export const skipOf = (reason: string) => SKIPS[reason] ?? '읽지 못했습니다';
