// How the updates of this app ended: what came in, what went back and why. The engine tells of the
// last one only, in `last.json`, so this keeps the ones before.
import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import type { UpdateEnd } from '../../shared/view';

export type Problem =
  | 'not_genuine' | 'no_space' | 'not_allowed' | 'needs_administrator' | 'not_installed' | 'did_not_start' | 'no_server' | 'closed' | 'cannot_move';
/** How the last update ended, written by the engine. */
export type Last = { build: number; version: string; problem: Problem | null; at: string; failures: number };
/** `stayed`: not even the way back worked, so the new version runs on. */
type Kept = Last & { stayed?: boolean };

export const WHY: Record<Problem, string> = {
  not_genuine: '받은 파일이 게시된 것과 달랐습니다.',
  no_space: '디스크에 빈 공간이 모자랐습니다.',
  not_allowed: '컴퓨터가 앱을 바꾸는 것을 막았습니다. Mac에서는 시스템 설정의 개인정보 보호 및 보안에서 앱 관리를 허용해 주세요.',
  needs_administrator: 'Windows가 업데이트 프로그램에 관리자 권한을 요구해 시작하지 못했습니다. 설치 파일을 받아 한 번 직접 설치해 주세요.',
  not_installed: '새 버전을 설치하지 못했습니다.',
  did_not_start: '새 버전이 열리지 않았습니다.',
  no_server: '새 버전이 서버에 닿지 못했습니다.',
  closed: '확인이 끝나기 전에 새 버전이 닫혔습니다.',
  cannot_move: '앱이 응용 프로그램 폴더에 있어야 스스로 바꿀 수 있습니다.',
};
/** With these the new version was in place already, and the one before came back. */
const CAME_BACK: readonly Problem[] = ['did_not_start', 'no_server', 'closed'];
const KEPT = 10;

export function read<T>(path: string): T | undefined {
  try {
    return JSON.parse(readFileSync(path, 'utf8')) as T;
  } catch {
    return undefined;
  }
}
/** Readers see the old file or the new one, never a part. */
export function note(path: string, text: string) {
  try {
    writeFileSync(`${path}.partial`, text);
    renameSync(`${path}.partial`, path);
  } catch (error: unknown) {
    console.error(error);
  }
}

/** One end in words. A package that could not even be read has no version. */
export function ended({ version, problem, at, stayed }: Kept): UpdateEnd {
  const name = version ? `${version} 버전` : '새 버전';
  const time = Date.parse(at);
  if (!problem) return { worked: true, at: time, title: `${name}으로 바뀌었습니다`, text: '서버에 닿는 것까지 확인했습니다.' };
  const title = stayed ? `${name}에서 되돌리지 못해 그대로 씁니다` : CAME_BACK.includes(problem) ? `${name}에서 앞 버전으로 돌아왔습니다` : `${name}으로 바꾸지 못했습니다`;
  return { worked: false, at: time, title, text: WHY[problem] };
}

export class UpdateHistory {
  readonly #path: string;
  #list: Kept[] | undefined;

  constructor(path: string) {
    this.#path = path;
  }

  /** The newest first. */
  get list(): readonly UpdateEnd[] {
    return this.#all().map(ended);
  }

  /** `running` is the build of this app. */
  add(last: Last, running: number) {
    const list = this.#all();
    if (!whole(last) || list.some(({ at }) => at === last.at)) return;
    this.#list = [{ ...last, stayed: !!last.problem && last.build === running }, ...list].slice(0, KEPT);
    note(this.#path, JSON.stringify(this.#list));
  }

  #all(): Kept[] {
    if (this.#list) return this.#list;
    const kept = read<unknown>(this.#path);
    return (this.#list = Array.isArray(kept) ? kept.filter(whole) : []);
  }
}
/** The file may be damaged, or from a version that knew other reasons. */
function whole(value: unknown): value is Kept {
  const last = value as Partial<Last> | null;
  return typeof last?.version === 'string' && typeof last.build === 'number' && !Number.isNaN(Date.parse(last.at ?? '')) && (!last.problem || last.problem in WHY);
}
