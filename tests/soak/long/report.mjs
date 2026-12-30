// The report of a long run, for whoever wants to know in a minute how it went. It is written anew
// after every turn, so it also tells how far a run came that was cut off.
import { mkdirSync, appendFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { growth, perPhotos, WATCHED } from './verdict.mjs';

const hours = (ms) => (ms < 5_400_000 ? `${Math.round(ms / 60_000)}분` : `${(ms / 3_600_000).toFixed(1)}시간`);
const number = (value) => (Math.abs(value) >= 100 ? Math.round(value) : Math.round(value * 10) / 10).toLocaleString('ko-KR');
/** What the books may say, by the words that they begin with. */
const LOST = /^(missing|in the books, not in the archive|never looked at|kept, but its post)/;
const TWICE = /^(a photo is in the archive twice|the same photo is there twice|kept in two sizes)/;

/** `run`: what happened so far, see `long.mjs`. Gives { passed, text }. */
export function report(run) {
  const { asked, began, now, ended, seed, turns, looks, versions, wrong = [], stopped } = run;
  const failed = turns.filter(({ error }) => error);
  const ever = [...new Set([...turns.flatMap((turn) => turn.wrong ?? []), ...wrong])];
  const [lost, twice] = [LOST, TWICE].map((words) => ever.filter((each) => words.test(each)).length);
  const other = ever.length - lost - twice;
  const hands = turns.flatMap(({ name, hands = [] }) => hands.map((why) => ({ name, why })));
  const calm = looks.filter(({ kind }) => kind === 'calm');
  const grown = Object.keys(WATCHED).map((what) => ({ ...WATCHED[what], found: growth(calm, what) })).filter(({ found }) => found);
  const room = perPhotos(looks);
  const more = [...grown.filter(({ found }) => found.grew).map(({ name }) => name), ...(room?.grew ? ['사진 한 장에 드는 DB 크기'] : [])];
  const unsure = grown.some(({ found }) => found.grew === undefined);
  const updates = turns.filter(({ kind }) => kind === 'update');
  const troubles = turns.filter(({ kind }) => kind === 'trouble');
  const whole = ended && !stopped && now - began >= asked * 3_600_000 - 60_000;
  const passed = Boolean(whole && !failed.length && !ever.length && !hands.length && !more.length && !unsure && updates.length && troubles.length);
  const bad = failed.length || ever.length || more.length || stopped;
  const word = !ended ? '진행 중' : passed ? '통과' : bad ? '실패' : hands.length ? '확인 필요: 사람 손이 필요했습니다' : whole ? '문제없음. 다만 짧아서 늘어나는 것은 판단하지 못했습니다' : '문제없음. 다만 끝까지 돌지 않았습니다';
  const say = (fine, good, no) => (fine ? `✅ ${good}` : `❌ ${no}`);
  const looked = (some, good) => (some.length ? say(!some.some(({ error }) => error), good, `${some.length}번 중 ${some.filter(({ error }) => error).length}번 실패`) : '– 해 보지 않음');
  const last = looks.at(-1);
  const lines = [
    `# 긴 시험 보고: ${word}`,
    '',
    `${hours(now - began)} / ${hours(asked * 3_600_000)} 동안 ${turns.length}가지 일을 했고, 사진 ${number(last?.photos ?? 0)}장을 받았습니다.`,
    `앱 ${versions.app}, 서버 ${versions.server}. 시작 ${new Date(began).toLocaleString('ko-KR')}, 순서 번호 ${seed}.`,
    ...(stopped ? ['', `**도중에 멈췄습니다:** ${stopped}`] : []),
    '',
    '| 본 것 | 결과 |',
    '|---|---|',
    `| 사진 누락 | ${say(!lost, '0장', `${lost}장`)} |`,
    `| 사진 중복 | ${say(!twice, '0장', `${twice}건`)} |`,
    `| DB와 NAS의 그 밖의 불일치 | ${say(!other, '0건', `${other}건`)} |`,
    `| 끊기거나 고장 난 뒤 이어 가기 | ${looked(troubles, `${troubles.length}번 모두 이어 감`)} |`,
    `| 수집하는 도중의 업데이트 | ${looked(updates, `${updates.length}번 모두 이어 감`)} |`,
    `| 사람 손이 필요했던 때 | ${say(!hands.length, '0번', `${hands.length}번 (${[...new Set(hands.map(({ name, why }) => `${name}: ${why}`))].join(', ')})`)} |`,
    `| 메모리, 디스크, 속도 | ${more.length ? `❌ 계속 늘어남: ${more.join(', ')}` : unsure || !grown.length ? '– 짧아서 판단하지 못함' : '✅ 계속 늘어나는 것 없음'} |`,
  ];
  if (failed.length) {
    lines.push('', '## 실패한 일', '');
    for (const { at, name, title, error, folder, mended } of failed)
      lines.push(`- ${hours(at - began)}째, **${name}** (${title}): ${error.split('\n')[0].slice(0, 300)}. ${mended ? '그 뒤 고쳐서 계속했습니다.' : '그 뒤 계속하지 못했습니다.'} 기록: \`${folder}\``);
  }
  if (ever.length) lines.push('', '## 맞지 않은 사진', '', ...ever.slice(0, 20).map((each) => `- ${each}`), ...(ever.length > 20 ? [`- 그 밖에 ${ever.length - 20}건은 \`run.json\`에`] : []));
  if (grown.length) {
    lines.push('', '## 늘어나는지 본 것', '', '앱을 켜 둔 채 평소처럼 수집한 때의 값입니다.', '', '| | 처음 | 끝 | 가장 클 때 | |', '|---|--:|--:|--:|---|');
    for (const { name, unit, found: { first, last: end, most, grew } } of grown)
      lines.push(`| ${name} | ${number(first)}${unit} | ${number(end)}${unit} | ${number(most)}${unit} | ${grew === undefined ? '짧아서 모름' : grew ? '❌ 늘어남' : '✅'} |`);
    if (room) lines.push(`| 사진 1,000장에 드는 DB 크기 | ${number(room.first)}MB | ${number(room.last)}MB | | ${room.grew ? '❌ 늘어남' : '✅'} |`);
    if (last) lines.push('', `마지막 크기: DB ${number(last.databaseDisk ?? 0)}MB, 사진 폴더 ${number(last.archive ?? 0)}MB.`);
  }
  const times = Map.groupBy(turns, ({ group }) => group);
  lines.push('', '## 해 본 일', '');
  for (const [group, some] of times) lines.push(`- ${group} ${some.length}번${group === '평소의 수집' ? '' : `: ${[...Map.groupBy(some, ({ name }) => name)].map(([name, all]) => (all.length > 1 ? `${name}(${all.length})` : name)).join(', ')}`}`);
  return { passed, text: `${lines.join('\n')}\n` };
}

/** The folder of one run: `report.md` to read, `run.json` with all of it, `looks.jsonl` with each look. */
export class Folder {
  constructor(path) {
    mkdirSync(path, { recursive: true, mode: 0o700 });
    this.path = path;
  }
  /** Never half of it, also when the power goes just then. */
  #put(name, text) {
    const file = join(this.path, name);
    writeFileSync(`${file}.part`, text);
    renameSync(`${file}.part`, file);
  }
  write(run) {
    const { passed, text } = report(run);
    this.#put('report.md', text);
    this.#put('run.json', JSON.stringify({ ...run, looks: undefined }, null, 1));
    return passed;
  }
  look(look) { appendFileSync(join(this.path, 'looks.jsonl'), `${JSON.stringify(look)}\n`); }
  /** What the app and the server said when something failed. Gives back the name of its folder. */
  keep(name, files) {
    mkdirSync(join(this.path, name), { recursive: true });
    for (const [file, text] of Object.entries(files)) writeFileSync(join(this.path, name, file), text ?? '');
    return name;
  }
}
