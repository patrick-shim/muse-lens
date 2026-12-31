// The collect screen in each of its states, for the tests and the pictures. All invented.
import * as host from './host.mjs';
import { object, person } from './portraits.mjs';

const at = (secondsAgo) => new Date(Date.now() - secondsAgo * 1000).toISOString();
const directory = host.PROFILES.map(({ id, username }) => ({
  id, username, photos: [1204, 3318, 942, 0, 2110, 4875][id - 1], last_check: id === 4 ? null : at(86400 * [1, 1, 3, 0, 5, 12][id - 1]),
}));
const latest = [63, 21, 34, 47, 58, 76, 95, 14, 11, 82, 101, 107, 120, 131, 142, 153, 164, 175, 186, 197, 208, 219, 230, 241].map((seed) => person(seed));
const recent = [
  { news: 'photo_kept', count: 2 },
  { news: 'photo_no_person', count: 1 },
  { news: 'post_opened' },
  { news: 'post_known' },
  { news: 'all_saved' },
];
const activity = recent.map((told, i) => ({ id: 100 - i, at: at(26 + i * 11), level: 'info', message: '', ...told })).reverse();
const started = [{ id: 1, at: at(13), level: 'info', message: '', news: 'begun' }];

const NAMES = { 'http://10.0.0.2:11434': '작업실 PC', 'http://10.0.0.3:11434': '집 서버' };
const CAPTIONS = [
  'woman with a dark bob haircut, wearing a red knit top, soft smile, in front of a violet wall',
  'woman with a chestnut bob haircut, wearing a yellow summer dress, looking at the camera',
  'woman in a black coat, city street at dusk, hands in pockets',
];

/** The people of the photos `s0`, `s1` and so on. */
const SAVED = [21, 58, 47, 34, 76, 95, 14, 11, 82, 101];
const saved = (id) => person(SAVED[Number(id.slice(1)) % SAVED.length]);

const HEALTH = {
  at: Date.now(),
  parts: [
    { part: 'server', tone: 'bad', text: '디스크 자리가 거의 없습니다' },
    { part: 'database', tone: 'ok', text: '연결되어 있습니다' },
    { part: 'archive', tone: 'ok', text: '사진을 저장할 수 있습니다', at: at(120) },
    { part: 'backup', tone: 'warn', text: '마지막 백업이 늦었습니다', at: at(3 * 86400) },
    { part: 'captions', tone: 'ok', text: '사진 45장이 캡션을 기다립니다', at: at(20) },
  ],
  problems: [
    { kind: 'server_disk_full', username: null, count: 1, at: at(4000) },
    { kind: 'backup_overdue', username: null, count: 1, at: at(86400) },
    { kind: 'damaged_photos', username: null, count: 2, at: at(9000), files: ['demo/2026-01-01_demo_1.jpg', 'demo/2026-01-02_demo_2.jpg'] },
  ],
};

/** Feeds of `PhotoFeed`, made by the class itself so they stay true. */
export function scenes({ viewFromState, showLists, showRefusal, PhotoFeed }) {
  const go = (feed, id, seed, steps, drawn = person(seed)) =>
    steps.forEach((step, i) =>
      feed.photo({
        id, slide: 3, step, posted: Date.parse('2026-12-24T12:00:00+09:00'), sha256: id, person: 0.97, outline: [0.12, 0.21, 0.74, 0.79],
        ...(i > 0 ? { picture: drawn } : {}),
      }));
  // The caption program has written all but the last few.
  const report = (from, to, now) => ({
    at: Date.now(), written: to, away: false,
    done: Array.from({ length: to - from }, (_, i) => ({ sha256: `s${to - 1 - i}`, slot: 0, at: Date.now() - 4_000 * (i + 1), ms: 2800, reason: '', text: CAPTIONS[i % CAPTIONS.length] })),
    ...(now ? { now: { sha256: now, slot: 0, since: Date.now() - 1_500, text: CAPTIONS[0] } } : {}),
  });
  const captions = {
    ...report(30, 39, 's42'),
    given_up: [
      { id: 386113, sha256: 's3', reason: 'format_long', text: 'A person stands beside a window and', at: Date.now() - 3 * 60_000 },
      { id: 385990, sha256: null, reason: 'analysis_error', text: '', at: Date.now() - 5 * 36e5 },
    ],
    given_up_total: 2,
  };
  const halfway = (written = captions) => {
    const feed = new PhotoFeed();
    for (let n = 0; n < 11; n++) go(feed, `k${n}`, n, ['downloading', 'person', 'comparing', 'kept'], person(n + 200));
    for (let n = 0; n < 7; n++) go(feed, `o${n}`, n, ['downloading', 'person', 'no_person'], object(n + 1));
    for (let n = 0; n < 43; n++) go(feed, `s${n}`, SAVED[n % SAVED.length], ['downloading', 'person', 'comparing', 'sending', 'sent']);
    feed.show(latest);
    feed.captions(report(0, 39));
    feed.captions(written);
    feed.posts(20, Date.now() - 24 * 60_000);
    feed.posts(128);
    return feed;
  };
  const working = halfway();
  go(working, 'last-kept', 0, ['downloading', 'person', 'comparing', 'kept'], person(76));
  go(working, 'last-object', 0, ['downloading', 'person', 'no_person'], object(1));
  go(working, 'now', 63, ['downloading', 'person']);
  const nothing = { at: Date.now(), written: 0, away: false, done: [] };
  const calm = new PhotoFeed();
  calm.show(latest);
  calm.captions(nothing);
  const resting = halfway();
  resting.pause({ reason: 'limit', seconds: 420 }, Date.now() - 154_000);
  const looking = new PhotoFeed();
  looking.captions(nothing);
  const starting = new PhotoFeed();
  starting.captions(nothing);
  looking.pause({ reason: 'step', seconds: 6 });
  const view = (state, feed = calm, more = {}) => {
    const shown = viewFromState({ ...state, activity: state.activity.length ? state.activity : activity }, { live: feed.view(Date.now(), saved, () => ({ name: '이 Mac', seconds: 2.8 })), directory, beside: { report: captions, names: NAMES, picture: (id) => saved(id), waiting: 45, today: 352 }, ...more });
    shown.signedIn = true;
    shown.speed = {
      speed: 'normal', busy: false, used: [],
      hours: { on: true, windows: [{ from: 600, to: 780 }, { from: 1020, to: 1320 }] },
      offers: [['slow', 140, 300], ['normal', 60, 500], ['fast', 30, 1000]].map(([speed, minutes_for_100_posts, posts_a_day]) => ({ speed, minutes_for_100_posts, posts_a_day })),
    };
    shown.choice = {
      choice: 'any_trace', busy: false, line: { now: 0.291, person: 0.4 }, judged: { all: 100, any_trace: 86, person: 79 },
      examples: [object(1), object(2), object(3), person(104), person(76), person(21), person(34), person(47), person(58)]
        .map((src, i) => ({ src, ...(i < 3 ? {} : { strictest: i < 5 ? 'any_trace' : 'person' }) })),
    };
    shown.engine.choices.forEach((choice, i) => choice.name && (choice.photos ?? 1) && (choice.face = latest[(i - 1) * 3]));
    return shown;
  };
  const captionsOf = (reasons, report) => {
    const state = host.running(host.progress(skipped));
    const routing = { order: reasons.flatMap((reason, id) => (reason === 'ready' ? [id] : [])), observations: reasons.map((reason, id) => ({ id, reason, ms: null })) };
    const shown = view({ ...state, automaticCaptions: { ...state.automaticCaptions, routing } }, working, { beside: { report, names: NAMES, picture: (id) => saved(id), waiting: 45, today: 352 } });
    const { now } = shown.engine.photos;
    // The photo at hand is written by the same computer.
    if (now?.caption) shown.engine.photos.now = { ...now, caption: { ...now.caption, computer: shown.engine.captions.use.computer } };
    return shown;
  };
  const paused = (more = {}) => ({ phase: 'paused', message: 'Stopped by the operator. Recovery state was retained where needed.', ...more });
  const kept = ['demo_yuna', 'demo_sora'].map((profile_username, i) => ({ profile_username, campaign_id: `k${i}`, job_id: `kj${i}`, disposition: 'resumable' }));
  const skipped = {
    acquisition_skipped_count: 3, posts_deferred: 1,
    acquisition_skipped: [['Dem0AbC1', 'publication_unavailable'], ['Dem0XyZ2', 'carousel_incomplete'], ['Dem0QrS3', 'media_unavailable']]
      .map(([shortcode, reason]) => ({ shortcode, reason })),
  };
  // Everything is saved, and the captions of the last photos are still written.
  const later = new PhotoFeed();
  later.show(latest);
  for (let n = 36; n < 43; n++) later.photo({ id: `s${n}`, slide: 2, step: 'sent', sha256: `s${n}`, picture: person(SAVED[n % SAVED.length]), person: 0.94 });
  later.captions(captions);
  const completed = { phase: 'completed', message: '', startedAt: null, updatedAt: null, progress: host.progress({ posts_processed: 192, uncertain: 6, pending: 0, saved: 349 }) };
  // As many profiles as fill both rows, two of them with work that was stopped.
  const many = view(host.running(host.progress(skipped)), working);
  const days = 86_400_000;
  const more = (names, facts) => names.map((folder, i) => ({ name: `demo_more${folder.charCodeAt(0)}`, folder, ...facts(i) }));
  many.engine.choices.push(
    ...more(['하린', '서아', '도윤', '채원', '예린', '다온', '가은', '라희'], (i) => ({ photos: 300 + i, lastCheck: Date.now() - (i + 2) * days, face: latest[i + 6], ...(i ? {} : { last: { at: Date.now() - 2 * days, saved: 19 } }) })),
    ...more(['시온', '로아', '이든', '보미', '미르', '산들'], () => ({ photos: 0 })),
    ...more(['아린', '나래'], (i) => ({ photos: 90, stopped: true, reached: [{ done: 283, total: 1112 }, { done: 96, total: 430 }][i] })),
    ...more(['하윤', '은채', '바다'], () => ({ photos: 0 })),
  );
  // As many as a real library has: 21 received, 60 left, 9 of them stopped.
  const SOUNDS = [...'가나다라마바사아자차카타파하'];
  const library = (view) => {
    const name = (i) => `${SOUNDS[i % 14]}${SOUNDS[(i * 5 + 3) % 14]}${i % 4 ? '' : '람'}`;
    const named = (from, size, facts) => Array.from({ length: size }, (_, i) => ({ name: `demo_lib${from + i}`, folder: name(from + i), ...facts(i) }));
    view.engine.choices = [
      ...view.engine.choices.filter((c) => !c.name || c.name === 'demo_haru'),
      ...named(0, 21, (i) => ({ photos: 300 + i, lastCheck: Date.now() - i * i * days, face: latest[i % latest.length], last: { at: Date.now() - i * i * days, saved: 128 } })),
      ...named(21, 9, (i) => ({ photos: 90, stopped: true, ...(i === 8 ? {} : { reached: [{ done: 283, total: 1112 }, { done: 1283, total: 2112 }, { done: 9012, total: 12480 }, { done: 96, total: 430 }][i % 4] }) })),
      ...named(30, 51, (i) => ({ photos: i % 9 ? 0 : 1204 })),
    ];
    return view;
  };
  const refusal = (hours, waitReason, speed) => {
    const state = { ...host.running(host.progress(), paused({ retryAt: new Date(Date.now() + hours * 36e5).toISOString(), waitReason })), refused: { at: Date.now() - 4 * 36e5, source: 'page', ...(speed.lowered ? {} : { said: 'Please wait a few minutes before you try again.' }) } };
    const shown = view(state, halfway(report(0, 39)));
    Object.assign(shown.speed, speed);
    showLists(shown, state);
    showRefusal(shown, state.refused);
    return shown;
  };
  return {
    many,
    library: library(view(host.running(host.progress(skipped)), working)),
    'library-idle': library(view(host.state({ recovery: { current: null, saved: kept, canSave: false } }))),
    'library-paused': library(view(host.running(host.progress(), paused(), { recovery: { current: host.RECOVERY, saved: kept, canSave: true } }), halfway(report(0, 39)))),
    'library-done': library(view(host.state({ run: completed }))),
    working: view(host.running(host.progress(skipped)), working),
    captioning: view(host.state({ run: completed }), later),
    // The computer that should write first is off, and another one writes.
    'caption-other': captionsOf(['offline', 'ready', 'ready'], { ...captions, now: { ...captions.now, slot: 1 } }),
    'caption-none': captionsOf(['offline', 'timed_out', 'offline'], { ...captions, now: undefined, away: true }),
    health: { ...view(host.running(host.progress(skipped)), working), health: HEALTH },
    'health-away': { ...view(host.running(host.progress(skipped)), working), health: { at: Date.now() - 40 * 60_000, trouble: 'server_away', parts: [{ part: 'server', tone: 'bad', text: '서버에 닿지 않습니다' }], problems: [] } },
    opening: ((v) => ({ ...v, engine: { ...v.engine, pageOpen: false } }))(view(host.running(null, { startedAt: at(2) }), starting)),
    looking: view(host.running(host.looking(), { startedAt: at(14) }, { activity: started }), looking),
    resting: view(host.running(), resting),
    idle: view(host.state({ recovery: { current: null, saved: kept, canSave: false } })),
    everyone: view(host.state({ mode: 'all' }), new PhotoFeed()),
    paused: view(host.running(host.progress(), paused(), { recovery: { current: host.RECOVERY, saved: kept, canSave: true } }), halfway(report(0, 39))),
    waiting: view(host.running(host.progress(), paused({ retryAt: new Date(Date.now() + 5 * 36e5).toISOString(), waitReason: 'pace_rest' })), halfway(report(0, 39))),
    // Instagram refused, and what follows from it: a wait, and lower limits for some days.
    refused: refusal(8, 'pace_slow_down', {}),
    lowered: refusal(8, 'pace_limit', { lowered: { posts_a_day: 125, refused: true }, posts_from: new Date(Date.now() + 21 * 36e5).toISOString() }),
    'hours-rest': { ...view(host.running(host.progress(), paused({ retryAt: new Date(Date.now() + 5 * 36e5).toISOString(), waitReason: 'pace_limit' })), halfway(report(0, 39))) },
    login: view(host.running(host.progress(), { phase: 'needs_attention', message: '', situation: 'sign_in' })),
    problem: view(host.running(host.progress(), { phase: 'needs_attention', message: '', situation: 'list_unread' }), halfway(report(0, 39))),
    full: view(host.running(host.progress(), { phase: 'needs_attention', message: '', situation: 'disk_full' }), halfway(report(0, 39))),
    done: view(host.state({ run: completed })),
    nas: view(host.running(host.looking(), { claimWait: 'claim_archive_unavailable' })),
    away: view(host.state({ connection: { phase: 'error', situation: 'server_lost', server: '', bootstrapSelected: true } })),
    unconnected: view(host.state({ profiles: [], selectedProfile: '', connection: { phase: 'unknown', server: '', bootstrapSelected: false } }), new PhotoFeed()),
    connecting: view(host.state({ profiles: [], selectedProfile: '', connection: { phase: 'enrolling', server: 'http://nas.home:8081', digits: '042917', bootstrapSelected: false } }), new PhotoFeed()),
    declined: view(host.state({ profiles: [], selectedProfile: '', connection: { phase: 'error', situation: 'connection_declined', server: 'http://nas.home:8081', bootstrapSelected: false } }), new PhotoFeed()),
  };
}

/** Stands for the page of Instagram, which the program draws above the screen. */
export const PAGE = `<div style="position:absolute;inset:0;background:#fff;overflow:hidden;border-radius:12px;font:500 14px sans-serif;color:#111">
<div style="display:flex;gap:36px;padding:26px 60px 22px;align-items:center"><img src="${latest[0]}" style="flex:none;width:104px;height:104px;border-radius:50%;object-fit:cover"><div><b style="font-size:20px">demo_haru</b><p style="margin:10px 0 0">게시물 <b>318</b> &nbsp; 팔로워 <b>1.2만</b> &nbsp; 팔로우 <b>204</b></p></div></div>
<div style="display:grid;grid-template-columns:repeat(3,1fr);gap:3px;border-top:1px solid #ddd;padding-top:3px">${[...latest, ...latest].map((src) => `<img src="${src}" style="width:100%;aspect-ratio:3/4;object-fit:cover">`).join('')}</div></div>`;

/** The page while Instagram asks who is there. */
export const SIGN_IN = `<div style="position:absolute;inset:0;background:#fff;display:grid;place-content:center;gap:10px;font:500 15px sans-serif;color:#111;width:100%">
<b style="font-size:30px;text-align:center;margin-bottom:14px">Instagram</b>
${['사용자 이름', '비밀번호'].map((text) => `<div style="width:300px;padding:13px 14px;border:1px solid #ddd;border-radius:6px;background:#fafafa;color:#777">${text}</div>`).join('')}
<div style="padding:12px;border-radius:8px;background:#4a5df9;color:#fff;text-align:center;font-weight:700">로그인</div></div>`;
