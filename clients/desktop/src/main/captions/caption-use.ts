// Which computer writes the captions now, or is next, and why it is not the one its owner wants
// first. Pure.
import type { CaptionComputer, CaptionMode, CaptionUse } from '../../shared/view';

type Facts = {
  /** Only those that are saved. */
  computers: readonly CaptionComputer[];
  choice: { mode: CaptionMode; order: readonly number[] };
  /** The place of the computer that writes now. */
  writing: number | undefined;
  /** Photos that wait. Not known before the server told it. */
  waiting: number | undefined;
  noServer: boolean;
};

const STATES: Record<CaptionUse['state'], Pick<CaptionUse, 'tone' | 'text'>> = {
  writing: { tone: 'ok', text: '캡션 쓰는 중' },
  next: { tone: 'ok', text: '다음 사진을 기다림' },
  resting: { tone: 'off', text: '쉬는 중, 기다리는 사진 없음' },
  checking: { tone: 'off', text: '연결을 확인하는 중' },
  no_server: { tone: 'warn', text: '서버에서 사진을 가져오지 못함' },
  none: { tone: 'warn', text: '지금 쓸 수 있는 컴퓨터가 없음' },
};

export function captionUse({ computers, choice, writing, waiting, noServer }: Facts): CaptionUse | undefined {
  // By itself the program asks the computer of the app first.
  const wanted = choice.mode === 'chosen' ? computers.find(({ slot }) => slot === choice.order[0]) : (computers.find(({ own }) => own) ?? computers[0]);
  const busy = computers.find(({ slot }) => slot === writing);
  const ready = computers.filter(({ state }) => state === 'ready').sort((a, b) => (a.place ?? Infinity) - (b.place ?? Infinity))[0];
  const used = busy ?? ready ?? wanted ?? computers[0];
  if (!used) return undefined;
  const state = busy
    ? 'writing'
    : noServer
      ? 'no_server'
      : ready
        ? waiting === 0 ? 'resting' : 'next'
        : computers.some((one) => one.state === 'unknown') ? 'checking' : 'none';
  // It can also write by itself for the photos that come next, and then nothing is wrong with it.
  const why =
    state === 'none' ? used : wanted && wanted !== used && (wanted.state !== 'ready' || wanted.slow) ? wanted : undefined;
  return {
    state,
    ...STATES[state],
    computer: used.name,
    model: used.model,
    ...(why ? { why: `${why.name}: ${why.status}` } : {}),
  };
}
