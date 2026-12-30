// What a long run does, hour by hour: quiet stretches, in which the app stays open as at home and
// anything that only ever grows shows itself, take turns with stretches in which something breaks.

/** What can break, by who or what does it. A scenario that needs a disk of its own or most of an hour is not here. */
export const TROUBLES = {
  '끊김과 고장': [
    'killed-app', 'killed-engine', 'killed-server', 'killed-list', 'database', 'hanging-database', 'hanging-engine', 'blackout', 'page-dies',
    'page-hangs', 'page-dies-opening', 'any-order', 'offline', 'offline-long', 'slow-database', 'read-only-database', 'storage-away',
    'storage-flaps', 'maintenance', 'portal',
  ],
  '인스타그램의 변화': [
    'limited', 'photo-cut', 'old-addresses', 'changed-post', 'removed-on-the-way', 'shifting', 'gone', 'slow', 'elsewhere', 'renamed',
    'replaced', 'unseen', 'day-full', 'list-spent', 'hours',
  ],
  '사람이 하는 일': [
    'pause', 'stop', 'buttons', 'changes-mind', 'changed-minds', 'owner', 'by-hand', 'trash', 'two-computers', 'taken-over', 'everybody',
    'all-after-each', 'captions', 'gallery', 'unlinked',
  ],
};

/** The stretches of a run of so many hours: { kind, until }, in milliseconds from its start. */
export function stretches(hours) {
  const blocks = Math.max(2, Math.round(hours / 12));
  const each = (hours * 3_600_000) / blocks;
  return Array.from({ length: blocks }, (_, i) => [{ kind: 'calm', until: (i + 0.5) * each }, { kind: 'trouble', until: (i + 1) * each }]).flat();
}

/** One after the other in any order, and none a second time before all had their turn. */
export function deck(names, random) {
  let left = [];
  return () => {
    if (!left.length) left = [...names];
    return left.splice(Math.floor(random() * left.length), 1)[0];
  };
}
