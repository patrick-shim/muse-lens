// The collect screen in each of its states, for the tests and the pictures. All invented.
import * as host from './host.mjs';
import { object, person } from './portraits.mjs';

const at = (secondsAgo) => new Date(Date.now() - secondsAgo * 1000).toISOString();
const directory = host.PROFILES.map(({ id, username }) => ({
  id, username, photos: [1204, 3318, 942, 0, 2110, 4875][id - 1], last_check: id === 4 ? null : at(86400 * [1, 1, 3, 0, 5, 12][id - 1]),
}));
const latest = [63, 21, 34, 47, 58, 76, 95, 14, 11, 82, 101, 107, 120, 131, 142, 153, 164, 175, 186, 197, 208, 219, 230, 241].map((seed) => person(seed));
const recent = [
  'Slide 3: analyzing person presence locally with YOLO11n.',
  'Slide 3: downloading the displayed original photo.',
  'Slide 2: Saved. Server verified the retained archive file.',
  'Slide 1: server confirmed filtering by the pinned policy.',
  'Slide 1: downloading the displayed original photo.',
  'Opening the next eligible post through its profile link.',
  'Request pacing: waiting 3.201 seconds before grid scroll.',
  'Post is already terminal on the server; original media transfer skipped.',
  'Job saved: terminal server processing and archive publication confirmed.',
];
const activity = recent.map((message, i) => ({ id: 100 - i, at: at(4 + i * 11), level: 'info', message })).reverse();
const started = [{ id: 1, at: at(13), level: 'info', message: 'Server job claimed; preparing native Instagram profile discovery.' }];

const NAMES = { 'http://10.0.0.2:11434': '작업실 PC', 'http://10.0.0.3:11434': '집 서버' };
const CAPTIONS = [
  'woman with a dark bob haircut, wearing a red knit top, soft smile, in front of a violet wall',
  'woman with a chestnut bob haircut, wearing a yellow summer dress, looking at the camera',
  'woman in a black coat, city street at dusk, hands in pockets',
];

/** Feeds of `PhotoFeed`, made by the class itself so they stay true. */
export function scenes({ viewFromState, PhotoFeed }) {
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
    for (let n = 0; n < 11; n++) go(feed, `k${n}`, n, ['downloading', 'comparing', 'kept'], person(n + 200));
    for (let n = 0; n < 7; n++) go(feed, `o${n}`, n, ['downloading', 'comparing', 'person', 'no_person'], object(n + 1));
    for (let n = 0; n < 43; n++) go(feed, `s${n}`, [21, 58, 47, 34][n % 4], ['downloading', 'comparing', 'person', 'sending', 'sent']);
    feed.show(latest);
    feed.captions(report(0, 39));
    feed.captions(written);
    feed.posts(20, Date.now() - 24 * 60_000);
    feed.posts(128);
    return feed;
  };
  const working = halfway();
  go(working, 'last-kept', 0, ['downloading', 'comparing', 'kept'], person(76));
  go(working, 'last-object', 0, ['downloading', 'comparing', 'person', 'no_person'], object(1));
  go(working, 'now', 63, ['downloading', 'comparing', 'person']);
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
    const shown = viewFromState({ ...state, activity: state.activity.length ? state.activity : activity }, { live: feed.view(Date.now(), undefined, () => ({ name: '이 Mac', seconds: 2.8 })), directory, beside: { report: captions, names: NAMES, picture: (id) => person([21, 58, 47, 34][Number(id.slice(1)) % 4]), waiting: 45, today: 352 }, ...more });
    shown.signedIn = true;
    shown.choice = {
      choice: 'any_trace', busy: false, judged: { all: 100, any_trace: 86, person: 79 },
      examples: [object(1), object(2), object(3), person(104), person(76), person(21), person(34), person(47), person(58)]
        .map((src, i) => ({ src, ...(i < 3 ? {} : { strictest: i < 5 ? 'any_trace' : 'person' }) })),
    };
    shown.engine.choices.forEach((choice, i) => choice.name && (choice.photos ?? 1) && (choice.face = latest[(i - 1) * 3]));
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
  for (let n = 36; n < 43; n++) later.photo({ id: `s${n}`, slide: 2, step: 'sent', sha256: `s${n}`, picture: person([21, 58, 47, 34][n % 4]), person: 0.94 });
  later.captions(captions);
  const completed = { phase: 'completed', message: '', startedAt: null, updatedAt: null, progress: host.progress({ posts_processed: 192, uncertain: 6, pending: 0, saved: 349 }) };
  return {
    working: view(host.running(host.progress(skipped)), working),
    captioning: view(host.state({ run: completed }), later),
    opening: ((v) => ({ ...v, engine: { ...v.engine, pageOpen: false } }))(view(host.running(null, { startedAt: at(2) }), starting)),
    looking: view(host.running(host.looking(), { startedAt: at(14) }, { activity: started }), looking),
    resting: view(host.running(), resting),
    idle: view(host.state({ recovery: { current: null, saved: kept, canSave: false } })),
    everyone: view(host.state({ mode: 'all' }), new PhotoFeed()),
    paused: view(host.running(host.progress(), paused(), { recovery: { current: host.RECOVERY, saved: kept, canSave: true } }), halfway(report(0, 39))),
    waiting: view(host.running(host.progress(), paused({ retryAt: new Date(Date.now() + 5 * 36e5).toISOString(), waitReason: 'pace_rest' })), halfway(report(0, 39))),
    login: view(host.running(host.progress(), { phase: 'needs_attention', message: 'Log into Instagram in the native browser, then run the campaign again.' })),
    problem: view(host.running(host.progress(), { phase: 'needs_attention', message: 'The profile grid did not become ready. Recovery state was preserved.' }), halfway(report(0, 39))),
    done: view(host.state({ run: completed })),
    nas: view(host.running(host.looking(), { claimWait: 'claim_archive_unavailable' })),
    away: view(host.state({ connection: { phase: 'error', server: '', bootstrapSelected: true } })),
    unconnected: view(host.state({ profiles: [], selectedProfile: '', connection: { phase: 'unknown', server: '', bootstrapSelected: false } }), new PhotoFeed()),
  };
}

/** Stands for the page of Instagram, which the program draws above the screen. */
export const PAGE = `<div style="position:absolute;inset:0;background:#fff;overflow:hidden;border-radius:12px;font:500 14px sans-serif;color:#111">
<div style="display:flex;gap:36px;padding:26px 60px 22px;align-items:center"><img src="${latest[0]}" style="width:104px;height:104px;border-radius:50%;object-fit:cover"><div><b style="font-size:20px">demo_haru</b><p style="margin:10px 0 0">게시물 <b>318</b> &nbsp; 팔로워 <b>1.2만</b> &nbsp; 팔로우 <b>204</b></p></div></div>
<div style="display:grid;grid-template-columns:repeat(3,1fr);gap:3px;border-top:1px solid #ddd;padding-top:3px">${[...latest, ...latest].map((src) => `<img src="${src}" style="width:100%;aspect-ratio:3/4;object-fit:cover">`).join('')}</div></div>`;

/** The page while Instagram asks who is there. */
export const SIGN_IN = `<div style="position:absolute;inset:0;background:#fff;display:grid;place-content:center;gap:10px;font:500 15px sans-serif;color:#111;width:100%">
<b style="font-size:30px;text-align:center;margin-bottom:14px">Instagram</b>
${['사용자 이름', '비밀번호'].map((text) => `<div style="width:300px;padding:13px 14px;border:1px solid #ddd;border-radius:6px;background:#fafafa;color:#777">${text}</div>`).join('')}
<div style="padding:12px;border-radius:8px;background:#4a5df9;color:#fff;text-align:center;font-weight:700">로그인</div></div>`;
