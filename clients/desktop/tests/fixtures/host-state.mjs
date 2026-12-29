// What the host tells of itself: nothing runs, except for what a test says.
export const progress = {
  profile: 'demo_haru', folder: '하루', phase: 'posts', scope_total: 10, posts_processed: 2, history_terminal: 1, discovered: 10,
  coverage_closed: false, human: 2, uncertain: 1, non_human: 0, saved: 2, filtered: 0, pending: 0, failed: 0,
};
export const state = (more = {}) => ({
  version: '0.00.12',
  connection: { phase: 'ready', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' },
  profiles: [{ username: 'demo_haru', folder: '하루' }, { username: 'demo_mina', folder: '민아' }],
  selectedProfile: 'demo_haru',
  mode: 'one',
  recovery: { current: null, saved: [], canSave: false },
  preferences: { extensiveTracing: false },
  activity: [],
  browser: { address: '' },
  ...more,
  run: { phase: 'idle', startedAt: null, progress: null, message: '', ...more.run },
});
