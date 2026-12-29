// Where the rows of the gallery end. The browser fills each row by itself. It is only counted
// here how many photos it takes for one, so that a group always ends with a full row and
// nobody sees where one group ends and the next begins.

/** The width of the list, the height that rows are meant to have, and the gaps, in pixels. */
export type Room = { width: number; row: number; beside: number; below: number };

const ROWS = 8;
/** What a caption of two lines takes below its photo. */
const WORDS = 46;

export function inRows<T>(all: readonly T[], shape: (one: T) => number, { width, row, beside, below }: Room): { of: T[]; height: number }[] {
  const groups: { of: T[]; height: number }[] = [];
  let group: { of: T[]; height: number } = { of: [], height: 0 };
  let rows = 0;
  let taken = 0;
  let shapes = 0;
  for (const one of all) {
    const wide = shape(one);
    if (shapes && taken + beside + wide * row > width) {
      group.height += (width - (taken - shapes * row)) / shapes + WORDS + below;
      rows += 1;
      taken = 0;
      shapes = 0;
      if (rows === ROWS) {
        groups.push(group);
        group = { of: [], height: 0 };
        rows = 0;
      }
    }
    taken += (shapes ? beside : 0) + wide * row;
    shapes += wide;
    group.of.push(one);
  }
  if (group.of.length) groups.push({ ...group, height: group.height + row + WORDS });
  return groups;
}
