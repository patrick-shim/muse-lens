// Which computer writes the captions now, or is next, and why it is not the one its owner wants
// first. Pure.
import type { CaptionComputer, CaptionMode, CaptionsView, CaptionUse } from '../../shared/view';
import { inEachLanguage } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

type Facts = {
  /** Only those that are saved. */
  computers: readonly CaptionComputer[];
  choice: { mode: CaptionMode; order: readonly number[] };
  /** The place of the computer that writes now. */
  writing: number | undefined;
  /** Photos that wait. Not known before the server told it. */
  waiting: number | undefined;
  halted: CaptionsView['halted'];
};

const STATES = inEachLanguage((): Record<CaptionUse['state'], Pick<CaptionUse, 'tone' | 'text'>> => ({
  writing: { tone: 'ok', text: say('Writing captions') },
  next: { tone: 'ok', text: say('Waiting for the next photo') },
  resting: { tone: 'off', text: say('Resting, no photos are waiting') },
  checking: { tone: 'off', text: say('Checking the connection') },
  no_server: { tone: 'warn', text: say('Photos could not be fetched from the server') },
  not_started: { tone: 'warn', text: say('The caption program does not start') },
  none: { tone: 'warn', text: say('No computer can be used now') },
}));

export function captionUse({ computers, choice, writing, waiting, halted }: Facts): CaptionUse | undefined {
  // By itself the program asks the computer of the app first.
  const wanted = choice.mode === 'chosen' ? computers.find(({ slot }) => slot === choice.order[0]) : (computers.find(({ own }) => own) ?? computers[0]);
  const busy = computers.find(({ slot }) => slot === writing);
  const ready = computers.filter(({ state }) => state === 'ready').sort((a, b) => (a.place ?? Infinity) - (b.place ?? Infinity))[0];
  const used = busy ?? ready ?? wanted ?? computers[0];
  if (!used) return undefined;
  const state = busy
    ? 'writing'
    : halted
      ? halted === 'captions_not_started' ? 'not_started' : 'no_server'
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
