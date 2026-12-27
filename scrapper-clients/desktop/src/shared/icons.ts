// The four forms of the tray icon, drawn here so that every size is sharp and no picture
// files are needed. They differ in shape, not only in color.
import type { IconForm } from './presentation';

type Point = readonly [number, number];
type Shape = (x: number, y: number) => boolean;

const distance = (x: number, y: number, [ax, ay]: Point, [bx, by]: Point) => {
  const dx = bx - ax;
  const dy = by - ay;
  const t = Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy || 1)));
  return Math.hypot(x - ax - t * dx, y - ay - t * dy);
};
/** A stroked path on a 16 by 16 grid. */
const stroke =
  (points: readonly Point[], width = 1.7): Shape =>
  (x, y) =>
    points.slice(1).some((end, i) => distance(x, y, points[i] as Point, end) <= width / 2);
const any =
  (...shapes: Shape[]): Shape =>
  (x, y) =>
    shapes.some((shape) => shape(x, y));

const SHAPES: Record<IconForm, Shape> = {
  // A photo frame with a mountain.
  idle: any(
    stroke([[2, 3], [14, 3], [14, 13], [2, 13], [2, 3]]),
    stroke([[3.5, 11.5], [6.5, 7.5], [8.5, 10], [10, 8.5], [12.5, 11.5]], 1.4),
  ),
  // An arrow into a tray.
  working: any(
    stroke([[8, 2], [8, 10]], 2),
    stroke([[4.5, 6.8], [8, 10.3], [11.5, 6.8]], 2),
    stroke([[2.5, 11], [2.5, 14], [13.5, 14], [13.5, 11]]),
  ),
  // Two bars.
  waiting: any(stroke([[5.5, 3.5], [5.5, 12.5]], 2.8), stroke([[10.5, 3.5], [10.5, 12.5]], 2.8)),
  // A triangle with an exclamation mark.
  'needs-you': any(
    stroke([[8, 1.8], [14.8, 13.8], [1.2, 13.8], [8, 1.8]]),
    stroke([[8, 6], [8, 9.4]], 1.9),
    stroke([[8, 11.5], [8, 11.6]], 1.9),
  ),
};

/**
 * RGBA pixels, straight alpha. `template` is black for the macOS menu bar, which colors it
 * itself. Otherwise white on a colored round, readable on a light and on a dark taskbar.
 */
export function iconPixels(form: IconForm, size: number, template: boolean): Uint8Array {
  const pixels = new Uint8Array(size * size * 4);
  const shape = SHAPES[form];
  const back: Record<IconForm, readonly [number, number, number]> = {
    idle: [74, 47, 208],
    working: [154, 39, 240],
    waiting: [150, 82, 0],
    'needs-you': [189, 36, 69],
  };
  const samples = 4;
  for (let row = 0; row < size; row++)
    for (let column = 0; column < size; column++) {
      let ink = 0;
      let round = 0;
      for (let sy = 0; sy < samples; sy++)
        for (let sx = 0; sx < samples; sx++) {
          const x = ((column + (sx + 0.5) / samples) / size) * 16;
          const y = ((row + (sy + 0.5) / samples) / size) * 16;
          if (template) {
            if (shape(x, y)) ink++;
            continue;
          }
          if (Math.hypot(x - 8, y - 8) <= 8) round++;
          // The same shape, smaller, inside the round.
          if (shape((x - 8) / 0.74 + 8, (y - 8) / 0.74 + 8)) ink++;
        }
      const at = (row * size + column) * 4;
      const total = samples * samples;
      if (template) pixels[at + 3] = Math.round((ink / total) * 255);
      else {
        const white = Math.min(1, ink / Math.max(1, round));
        back[form].forEach((channel, i) => {
          pixels[at + i] = Math.round(channel + (255 - channel) * white);
        });
        pixels[at + 3] = Math.round((round / total) * 255);
      }
    }
  return pixels;
}
