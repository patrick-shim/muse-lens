// Whether something only ever grows. One number says nothing, so the usual size early in a
// stretch is held against the usual size late in it.

/** What is looked at: its name in the report, its unit, and how much more is no growth: a part of it and a fixed amount. */
export const WATCHED = {
  appMemory: { name: '앱 메모리', unit: 'MB', part: 0.2, more: 80 },
  heapMain: { name: '앱 본체가 쥔 메모리', unit: 'MB', part: 0.2, more: 5 },
  heapScreen: { name: '앱 화면이 쥔 메모리', unit: 'MB', part: 0.2, more: 5 },
  appFiles: { name: '앱이 연 파일', unit: '개', part: 0.2, more: 30 },
  appData: { name: '앱 데이터 폴더', unit: 'MB', part: 0.3, more: 200 },
  server: { name: '서버 메모리', unit: 'MB', part: 0.2, more: 60 },
  serverFiles: { name: '서버가 연 파일', unit: '개', part: 0.2, more: 30 },
  database: { name: 'DB 메모리', unit: 'MB', part: 0.3, more: 100 },
  connections: { name: 'DB 연결', unit: '개', part: 0.2, more: 5 },
  wal: { name: 'DB 변경 기록', unit: 'MB', part: 0.2, more: 1100 },
  waiting: { name: '서버의 임시 파일', unit: 'MB', part: 0.2, more: 50 },
  photoSeconds: { name: '사진 한 장에 걸린 시간', unit: '초', part: 0.5, more: 2 },
};
/** Fewer looks than this say nothing. */
const ENOUGH = 8;

export const middle = (values) => values.toSorted((a, b) => a - b)[Math.floor(values.length / 2)];
const usual = (values) => { const part = Math.max(2, Math.floor(values.length / 4)); return [middle(values.slice(0, part)), middle(values.slice(-part))]; };

/** `looks`: { stretch, … } of the quiet stretches, oldest first. Each has its own first look, when the app had only just begun. */
export function growth(looks, what) {
  const { part, more } = WATCHED[what];
  const stretches = [...Map.groupBy(looks, ({ stretch }) => stretch).values()]
    .map((all) => all.slice(1).map((look) => look[what]).filter(Number.isFinite)).filter((values) => values.length);
  const all = stretches.flat();
  if (!all.length) return undefined;
  const beyond = ([from, to]) => to > from * (1 + part) + more;
  const long = stretches.filter((values) => values.length >= ENOUGH);
  // Within one stretch the same app ran all the time. From the first to the last one the library grew too.
  const pairs = [...long.map(usual), ...(long.length > 1 ? [[usual(long[0])[1], usual(long.at(-1))[1]]] : [])];
  const [first, last] = usual(all);
  return { first, last, most: Math.max(...all), grew: long.length ? pairs.some(beyond) : undefined };
}

/** The room that the database takes for 1,000 more photos, early and late. It may grow with them, but not faster and faster. */
export function perPhotos(looks) {
  const all = looks.filter(({ databaseDisk, photos }) => Number.isFinite(databaseDisk) && Number.isFinite(photos));
  const slope = (some) => { const more = some.at(-1).photos - some[0].photos; return more >= 100 ? ((some.at(-1).databaseDisk - some[0].databaseDisk) / more) * 1000 : undefined; };
  const half = Math.floor(all.length / 2);
  if (all.length < 2 * ENOUGH) return undefined;
  const [first, last] = [slope(all.slice(0, half + 1)), slope(all.slice(half))];
  return first === undefined || last === undefined ? undefined : { first, last, grew: last > first * 2 + 5 };
}
