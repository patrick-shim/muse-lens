// Where the line for doubtful photos can stand, and what each place means for the photos that
// were judged. The screen and the command line both count with this.
import type { Judgement } from './view';

/** The lowest line that the server takes. */
export const LOWEST = 0.01;

/** A place for the line: photos from `lower` upwards are saved, `kept` of them. */
export type Stop = { lower: number; kept: number };

/** Scores are single precision in the detector, so the line is compared the same way. */
export const saves = (score: number, lower: number) => Math.fround(score) >= Math.fround(lower);

/** The largest value of three places after the point that still saves this score. */
const down = (score: number) => {
  const up = Math.round(score * 1000) / 1000;
  return saves(score, up) ? up : Math.round(score * 1000 - 1) / 1000;
};

/** From the strictest line, which saves only certain photos, down to the lowest one, with the
 * present one among them. The photos come with the highest score first. */
export function stops(photos: readonly Judgement[], certain: number, now = certain): Stop[] {
  const most = down(certain);
  const between = [now, ...photos.map(({ score }) => down(score))].filter((value) => value >= LOWEST && value < most);
  const values = [most, ...[...new Set(between)].sort((a, b) => b - a)];
  let kept = 0;
  return values.map((lower) => {
    while (kept < photos.length && saves(photos[kept]!.score, lower)) kept += 1;
    return { lower, kept };
  });
}

/** Where a chosen value stands, also while more photos are still arriving. */
export function stopAt(all: readonly Stop[], lower: number): number {
  let index = 0;
  while (index + 1 < all.length && all[index + 1]!.lower >= lower - 1e-9) index += 1;
  return index;
}

/** The value that saves this photo and every surer one, as far as the line can go. */
export const keeping = (score: number, certain: number) => Math.min(down(certain), Math.max(LOWEST, down(score)));

/** What another line would change for these photos. */
export function compare(photos: readonly Judgement[], now: number, next: number) {
  const count = (lower: number) => photos.filter(({ score }) => saves(score, lower)).length;
  const [saved, then] = [count(now), count(next)];
  return { all: photos.length, now: saved, next: then, added: Math.max(0, then - saved), dropped: Math.max(0, saved - then) };
}
