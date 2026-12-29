// States of a native host with invented profiles, for the tests and the pictures of the screens.
const at = (secondsAgo) => new Date(Date.now() - secondsAgo * 1000).toISOString();

export const PROFILES = [
  ['demo_haru', '하루'],
  ['demo_jiwoo', '지우'],
  ['demo_minseo', '민서'],
  ['demo_new'],
  ['demo_sora', '소라'],
  ['demo_yuna', '유나'],
].map(([username, folder], id) => ({ id: id + 1, username, ...(folder ? { folder } : {}) }));

export const progress = (more = {}) => ({
  profile: 'demo_haru',
  folder: '하루',
  phase: 'posts',
  profile_total: 318,
  discovered: 212,
  scope_total: 212,
  coverage_closed: true,
  unresolved_count: 0,
  history_terminal: 20,
  posts_processed: 128,
  posts_deferred: 0,
  human: 404,
  uncertain: 6,
  non_human: 71,
  analysis_disabled: 0,
  analysis_errors: 0,
  saved: 349,
  filtered: 71,
  pending: 3,
  failed: 0,
  ...more,
});

export const looking = (more = {}) =>
  progress({
    phase: 'discovery', discovered: 24, scope_total: null, coverage_closed: false, history_terminal: 0,
    posts_processed: 0, human: 0, uncertain: 0, non_human: 0, saved: 0, filtered: 0, pending: 0, ...more,
  });

export const RECOVERY = { profile_username: 'demo_haru', campaign_id: 'c1', job_id: 'j1', disposition: 'resumable' };

export const state = (more = {}) => ({
  version: '0.00.12',
  connection: { phase: 'ready', server: 'http://127.0.0.1:1', bootstrapSelected: true },
  profiles: PROFILES,
  selectedProfile: 'demo_haru',
  mode: 'one',
  recovery: { current: null, saved: [], canSave: false },
  run: { phase: 'idle', message: '', startedAt: null, updatedAt: null, progress: null },
  browser: { address: 'https://www.instagram.com/' },
  preferences: { extensiveTracing: false },
  activity: [],
  automaticCaptions: {
    slots: [
      { provider: 'ollama', origin: 'http://127.0.0.1:11434', model: 'demo-vision:8b' },
      { provider: 'ollama', origin: 'http://10.0.0.2:11434', model: 'demo-vision:8b' },
      { provider: 'ollama', origin: 'http://10.0.0.3:11434', model: 'demo-vision:8b' },
      null,
    ],
    threshold: 6,
    routing: { order: [0, 1, 2], observations: [2800, 1600, 4200].map((ms, id) => ({ id, reason: 'ready', ms })) },
  },
  ...more,
});

export const running = (snapshot = progress(), more = {}, rest = {}) =>
  state({
    run: { phase: 'working', message: '', startedAt: at(24 * 60), updatedAt: at(2), progress: snapshot, ...more },
    recovery: { current: RECOVERY, saved: [], canSave: false },
    ...rest,
  });
