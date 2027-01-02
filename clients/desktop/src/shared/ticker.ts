// What runs through the ticker below the menu: how far the work is, and how busy the computer is.
import { atTime, count, profileLabel } from '../../../../ui/src/words/format';
import type { TickerItem } from '../../../../ui/src/parts/ticker';
import { inEachLanguage } from '../../../../ui/src/words/language';
import { situation } from '../../../../ui/src/words/words';
import { sentence } from './presentation';
import type { AppView, MachineReading, Step } from './view';
import { say } from './words/say';

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'];
/** `0 KB`, `340 KB`, `1.2 TB`: never smaller than a kilobyte, never more than three digits. */
export function bytes(value: number) {
  let [unit, size] = [1, value / 1000];
  for (; size >= 999.5 && unit < UNITS.length - 1; unit++) size /= 1000;
  return `${unit > 1 && size < 9.95 ? size.toFixed(1) : Math.round(size)} ${UNITS[unit]}`;
}
const speed = (value: number) => `${bytes(value)}/s`;
const WIDEST = '888 MB/s';

const load = (id: string, label: string, share: number, high = 0.7, full = 0.9): TickerItem => ({
  id,
  label,
  parts: [{ value: `${Math.round(share * 100)}%`, widest: '100%' }],
  share,
  tone: share >= full ? 'hot' : share >= high ? 'warn' : 'ok',
});

const DOING = inEachLanguage<Record<Step, string>>(() => ({
  prepare: say('Getting ready'),
  find: say('Finding posts'),
  open: say('Opening post'),
  download: say('Getting photos'),
  person: say('Checking people'),
  compare: say('Checking for duplicates'),
  send: say('Saving'),
  check: say('Checking what was saved'),
  stop: say('Finishing, then stopping'),
}));

/** Whose photos come now, what is done with them, and how far it is. Only what is known. */
function workItems(view: AppView, now: Date): TickerItem[] {
  const { run, saved } = view;
  if (!run.profile || run.state === 'idle' || run.state === 'done') return [{ id: 'work', label: say('Work'), parts: [{ value: sentence(view, now) }], tone: 'ok' }];
  const { pause, postsDone, postsTotal, found, step } = run;
  const working = run.state === 'working';
  const why = pause?.situation ?? run.situation;
  const goesOn = pause?.until ?? run.until;
  const items: TickerItem[] = [
    {
      id: 'work',
      label: profileLabel(run.profile, run.folder),
      named: true,
      parts:
        working && !pause
          ? [{ value: step ? DOING[step] : say('In progress') }]
          : [{ value: pause?.turn ? say('Waiting for the turn of another computer') : why ? situation(why).title : sentence(view, now) }, ...(goesOn && why ? [{ value: say('continues {when}', { when: atTime(new Date(goesOn), now) }) }] : [])],
      tone: working && !pause ? 'ok' : run.state === 'needs_you' ? 'hot' : 'warn',
    },
  ];
  // While the list is read, or may still grow, nobody knows how many posts there are, so there is no share of them.
  if (postsTotal && !view.engine.facts?.more) {
    const share = Math.min(1, postsDone / postsTotal);
    items.push({ id: 'progress', label: say('Progress'), parts: [{ value: `${count(postsDone)}/${count(postsTotal)}` }, { value: `${Math.floor(share * 100)}%`, widest: '100%' }], share, tone: 'ok' });
  } else if (found) items.push({ id: 'progress', label: say('Posts found'), parts: [{ value: say('{posts}', { posts: count(found) }) }], tone: 'ok' });
  items.push({ id: 'saved', label: say('New photos'), parts: [{ value: say('{photos}', { photos: count(saved) }) }], tone: 'ok' });
  return items;
}

export function tickerItems(view: AppView, reading: MachineReading | undefined, now = new Date()): TickerItem[] {
  const { cpu, gpu, memory, disk, network } = reading ?? {};
  const captions = view.engine.captions;
  const items = workItems(view, now);
  if (captions?.waiting) items.push({ id: 'waiting', label: say('Captions waiting'), parts: [{ value: say('{photos}', { photos: count(captions.waiting) }) }], tone: 'ok' });
  if (captions?.today) items.push({ id: 'today', label: say('Captions today'), parts: [{ value: say('{photos}', { photos: count(captions.today) }) }], tone: 'ok' });
  if (cpu !== undefined) items.push(load('cpu', 'CPU', cpu));
  if (gpu !== undefined) items.push(load('gpu', 'GPU', gpu));
  if (memory) items.push(load('memory', say('Memory'), memory.used / memory.total, 0.85, 0.95));
  if (disk) {
    const free = disk.free / disk.total;
    items.push({
      id: 'disk',
      label: disk.ssd ? 'SSD' : say('Disk'),
      parts: [
        { word: say('Free'), value: bytes(disk.free), widest: '888 GB' },
        ...(disk.read === undefined ? [] : [{ word: say('Read'), value: speed(disk.read), widest: WIDEST }]),
        ...(disk.written === undefined ? [] : [{ word: say('Write'), value: speed(disk.written), widest: WIDEST }]),
      ],
      tone: free < 0.05 ? 'hot' : free < 0.1 ? 'warn' : 'ok',
    });
  }
  if (network)
    items.push({
      id: 'network',
      label: say('Network'),
      parts: [
        { word: say('In'), value: speed(network.received), widest: WIDEST },
        { word: say('Out'), value: speed(network.sent), widest: WIDEST },
      ],
      tone: 'ok',
    });
  return items;
}
