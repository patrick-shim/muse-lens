// The real screens of the app in a browser, drawn from invented data. What they send is kept
// in `window.sent`, and `window.show(view)` is a change that the app tells them of.
import { still } from '../../../../ui/scripts/still.mjs';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { scenes } from './scenes.mjs';

const root = fileURLToPath(new URL('../../out/', import.meta.url));
const { viewFromState } = await import(`${root}test/engine-view.mjs`);
const { PhotoFeed } = await import(`${root}test/photos.mjs`);
export const all = scenes({ viewFromState, ...(await import(`${root}test/refusal.mjs`)), PhotoFeed });
const { computersView } = await import(`${root}test/computers.mjs`);
// Three computers, as the server tells of them and each scene has the first one.
const seen = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const of = (id, name, more = {}) => ({ id, name, own: id === 'a', online: true, last_seen: seen(0), ...more });
const got = (username, folder, post, posts, more = {}) => ({ work: { username, folder, post, posts, ...more } });
const COMPUTERS = {
  busy: [of('a', 'MacBook'), of('b', '작업실 PC', { ...got('demo_jiwoo', '지우', 3, 350), said: { stands: 'working', words: '받는 중', takes: ['pause'] } }), of('c', '랩톱', got('demo_sora', '소라', 283, 1112))],
  mixed: [
    of('a', 'MacBook'),
    of('b', '작업실 PC', { ...got('demo_jiwoo', '지우', 96, 350), waiting: { reason: 'limit', limit: 'hours', until: new Date(new Date().setHours(23, 59, 0, 0)).toISOString() } }),
    of('c', '랩톱', { online: false, last_seen: seen(1500) }),
  ],
  two: [of('a', 'MacBook'), of('b', 'This Windows PC', got('demo_a.very_long.name_of_an_account', '아주 긴 이름의 폴더를 가진 사람', 12_480, 22_112, { reason: 'waiting_for_computer' }))],
};
const beside = (view, computers, old) => ({ ...view, computers: computersView({ computers, old }, view.run, Object.fromEntries(view.engine.choices.filter((c) => c.face).map((c) => [c.name, c.face]))) });
all.computers = beside(all.many, COMPUTERS.busy);
all['computers-mixed'] = beside(all.many, COMPUTERS.mixed);
all['computers-idle'] = beside(all.idle, COMPUTERS.busy);
all['computers-two'] = beside(all.many, COMPUTERS.two);
all['computers-old'] = beside(all.many, COMPUTERS.busy, 'no_answer');
all['computers-resting'] = beside(all.resting, COMPUTERS.mixed);
// The program knows from the server that it is the owner's rest.
all['hours-rest'].run.situation = 'hours';
all.unread = { ...all.working, unread: [{ name: 'settings_lost', at: 0, aside: 'settings.json.broken' }, { name: 'work_before', at: 0, aside: 'app-settings.json.broken' }] };
const { version } = JSON.parse(await readFile(new URL('../../../../release.json', import.meta.url), 'utf8')).client;
/** The longest words that a day has beside a version. */
const LONG = new Date(new Date().getFullYear() - 1, 11, 28).getTime();
const NEXT = '0.00.99';
const UPDATES = {
  latest: { state: 'latest', title: '최신 버전입니다', text: '새 버전이 나오면 컴퓨터를 쓰지 않을 때 저절로 바뀝니다.', now: false, look: true },
  fetching: { state: 'fetching', version: NEXT, title: `${NEXT} 버전을 받는 중입니다`, text: '받는 동안에도 하던 일은 계속합니다.', now: false, look: false },
  ready: { state: 'ready', version: NEXT, title: `${NEXT} 버전이 나왔습니다`, text: '컴퓨터를 쓰지 않을 때 스스로 바꿉니다. 잘 안 되면 지금 버전으로 저절로 돌아옵니다. 바뀐 점: 더 빨라짐', now: true, look: false },
  failed: { state: 'failed', version: NEXT, title: `${NEXT} 버전으로 바꾸지 못했습니다`, text: '새 버전이 서버에 닿지 못했습니다. 지금 버전은 그대로 잘 동작합니다. 한 시간쯤 뒤에 다시 해 봅니다.', now: true, look: false },
};
// How the last ones ended, as they stand under every card.
const ENDS = [
  { worked: false, at: Date.parse('2027-01-05T04:12:00+09:00'), title: `${NEXT} 버전에서 앞 버전으로 돌아왔습니다`, text: '새 버전이 서버에 닿지 못했습니다.' },
  { worked: true, at: Date.parse('2027-01-03T03:40:00+09:00'), title: `${version} 버전으로 바뀌었습니다`, text: '서버에 닿는 것까지 확인했습니다.' },
];
// A computer that writes captions while it collects.
const READING = {
  cpu: 0.34, gpu: 0.93, memory: { used: 41e9, total: 64e9 },
  disk: { ssd: true, free: 712e9, total: 2e12, read: 1.2e6, written: 18.4e6 }, network: { received: 6.3e6, sent: 420e3 },
};
const PROFILES = {
  total: 6,
  next_cursor: null,
  profiles: all.idle.engine.choices.filter((c) => c.name).map((c, i) => ({
    id: i + 1, username: c.name, folder: c.folder ?? null, state: i === 4 ? 'paused' : 'on', priority: ['highest', 'high', 'normal'][i] ?? 'normal',
    photos: [1204, 860, 2311, 0, 418, 97][i] ?? 12, version: 1, work: i === 1 ? { computer: '작업실 PC', post: 12, posts: 40, photos_saved: 31 } : null, last_check: i === 3 ? null : new Date(Date.now() - (i + 1) * 864e5).toISOString(),
  })),
};
const TYPES = { js: 'text/javascript', css: 'text/css', html: 'text/html', woff2: 'font/woff2' };

/** One window of the app. `answers` are what the server says to a request about profiles, by method. */
export async function screenOf(browser, { view, theme = 'light', width = 1600, height = 1000, platform = 'mac', card = 'latest', setup, offers, trial, judged = [], dropped = [], answers = {} }) {
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: Number(process.env.SCALE ?? 1), colorScheme: theme });
  await still(page);
  const connected = view.engine.connection === 'connected';
  await page.addInitScript(
    ({ value, platform, answers, reading, judged, dropped }) => {
      const listeners = new Set();
      window.sent = [];
      window.show = (next) => listeners.forEach((tell) => tell(next));
      window.muselens = {
        platform,
        view: async () => value,
        command: async (command) => void window.sent.push(command),
        subscribe: (tell) => (listeners.add(tell), () => listeners.delete(tell)),
        onScreen: () => () => {},
        onSeen: () => () => {},
        onPage: () => () => {},
        onMachine: (tell) => (setTimeout(tell, 50, reading), () => {}),
        profiles: async (request) => {
          if (request.method !== 'GET') window.sent.push(request);
          return answers[request.method] ?? { status: 200, body: answers.GET.body };
        },
        viewport: async () => true,
        trial: async () => judged,
        dropped: async () => dropped,
      };
    },
    {
      value: {
        ...view,
        engine: { ...view.engine, ...(setup ? { captions: undefined, captionSetup: setup } : {}), ...(offers ? { captionOffers: offers } : {}) },
        settings: { ...view.settings, theme },
        faces: Object.fromEntries(all.idle.engine.choices.flatMap((c) => (c.name && c.face ? [[c.name, c.face]] : []))),
        version, made: LONG,
        ...(connected ? { serverVersion: version, build: 169, serverBuild: 168, serverMade: LONG, databaseVersion: 3 } : {}),
        dropped: dropped.length,
        ...(trial ? { trial } : {}),
        update: UPDATES[card],
        updates: ENDS,
      },
      platform, reading: READING, judged, dropped,
      answers: { GET: { status: 200, body: PROFILES }, ...answers },
    },
  );
  await page.route('**/*', async (route) => {
    const file = new URL(route.request().url()).pathname.slice(1) || 'index.html';
    const body = await readFile(`${root}ui/${file}`).catch(() => undefined);
    if (!body) return route.fulfill({ status: 404 });
    // The page asks for its own scheme and forbids the rest. Here a plain host stands for it.
    const text = file === 'index.html' ? body.toString().replaceAll('app://muselens/', '/').replace(/<meta\s+http-equiv[^>]*>/s, '') : body;
    return route.fulfill({ body: text, contentType: TYPES[file.split('.').pop()] });
  });
  await page.goto('http://x.test/');
  return page;
}
