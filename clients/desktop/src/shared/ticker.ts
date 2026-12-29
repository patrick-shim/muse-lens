// What runs through the ticker below the menu: how far the work is, and how busy the computer is.
import { count, profileLabel, until } from '../../../../ui/src/words/format';
import type { TickerItem } from '../../../../ui/src/parts/ticker';
import { situation } from '../../../../ui/src/words/words';
import { sentence } from './presentation';
import type { AppView, MachineReading, Step } from './view';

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

const DOING: Record<Step, string> = {
  prepare: '준비하는 중',
  find: '포스트 찾는 중',
  open: '포스트 여는 중',
  download: '사진 내려받는 중',
  person: '사람 확인 중',
  compare: '중복 확인 중',
  send: '저장 중',
  check: '저장 확인 중',
  stop: '마무리하고 멈추는 중',
};

/** Whose photos come now, what is done with them, and how far it is. Only what is known. */
function workItems(view: AppView, now: Date): TickerItem[] {
  const { run, saved } = view;
  if (!run.profile || run.state === 'idle' || run.state === 'done') return [{ id: 'work', label: '수집', parts: [{ value: sentence(view, now) }], tone: 'ok' }];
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
          ? [{ value: step ? DOING[step] : '받는 중' }]
          : [{ value: why ? situation(why).title : sentence(view, now) }, ...(goesOn && why ? [{ value: `${until(new Date(goesOn), now)}에 이어서` }] : [])],
      tone: working && !pause ? 'ok' : run.state === 'needs_you' ? 'hot' : 'warn',
    },
  ];
  // While the list is read, or may still grow, nobody knows how many posts there are, so there is no share of them.
  if (postsTotal && !view.engine.facts?.more) {
    const share = Math.min(1, postsDone / postsTotal);
    items.push({ id: 'progress', label: '진행', parts: [{ value: `${count(postsDone)}/${count(postsTotal)}` }, { value: `${Math.floor(share * 100)}%`, widest: '100%' }], share, tone: 'ok' });
  } else if (found) items.push({ id: 'progress', label: '찾은 포스트', parts: [{ value: `${count(found)}개` }], tone: 'ok' });
  items.push({ id: 'saved', label: '새 사진', parts: [{ value: `${count(saved)}장` }], tone: 'ok' });
  return items;
}

export function tickerItems(view: AppView, reading: MachineReading | undefined, now = new Date()): TickerItem[] {
  const { cpu, gpu, memory, disk, network } = reading ?? {};
  const captions = view.engine.captions;
  const items = workItems(view, now);
  if (captions?.waiting) items.push({ id: 'waiting', label: '캡션 대기', parts: [{ value: `${count(captions.waiting)}장` }], tone: 'ok' });
  if (captions?.today) items.push({ id: 'today', label: '오늘 쓴 캡션', parts: [{ value: `${count(captions.today)}장` }], tone: 'ok' });
  if (cpu !== undefined) items.push(load('cpu', 'CPU', cpu));
  if (gpu !== undefined) items.push(load('gpu', 'GPU', gpu));
  if (memory) items.push(load('memory', '메모리', memory.used / memory.total, 0.85, 0.95));
  if (disk) {
    const free = disk.free / disk.total;
    items.push({
      id: 'disk',
      label: disk.ssd ? 'SSD' : '디스크',
      parts: [
        { word: '남음', value: bytes(disk.free), widest: '888 GB' },
        ...(disk.read === undefined ? [] : [{ word: '읽기', value: speed(disk.read), widest: WIDEST }]),
        ...(disk.written === undefined ? [] : [{ word: '쓰기', value: speed(disk.written), widest: WIDEST }]),
      ],
      tone: free < 0.05 ? 'hot' : free < 0.1 ? 'warn' : 'ok',
    });
  }
  if (network)
    items.push({
      id: 'network',
      label: '네트워크',
      parts: [
        { word: '받기', value: speed(network.received), widest: WIDEST },
        { word: '보내기', value: speed(network.sent), widest: WIDEST },
      ],
      tone: 'ok',
    });
  return items;
}
