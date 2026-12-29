// What happened, as the history screen tells it: by days, and with the usual lines folded.
import type { AppView } from './view';

type Line = AppView['history'][number];
/** `usual` are lines one after the other in which nothing was wrong. */
export type HistoryPart = { line: Line } | { usual: Line[] };

/** So many of the newest are always there, and fewer usual ones than this are not worth a fold. */
const OPEN = 8;
const FEW = 4;

export const problemsOf = (history: readonly Line[]) => history.filter(({ tone }) => tone !== 'ok');

/** The days, newest first, as `dayOf` names them. */
export function historyDays(history: readonly Line[], dayOf: (at: number) => string): { day: string; parts: HistoryPart[] }[] {
  const days: { day: string; parts: HistoryPart[] }[] = [];
  let usual: Line[] = [];
  const settle = () => {
    const parts = days.at(-1)?.parts;
    if (usual.length < FEW) parts?.push(...usual.map((line) => ({ line })));
    else parts?.push({ usual });
    usual = [];
  };
  history.forEach((line, index) => {
    const day = dayOf(line.at);
    if (day !== days.at(-1)?.day) {
      settle();
      days.push({ day, parts: [] });
    }
    if (index >= OPEN && line.tone === 'ok') return usual.push(line);
    settle();
    return days.at(-1)!.parts.push({ line });
  });
  settle();
  return days;
}
