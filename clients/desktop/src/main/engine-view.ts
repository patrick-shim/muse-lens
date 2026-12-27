// From the state of the native host to what the screens show, and from a request of the
// screens to the requests of the host. Pure, so it is tested without Electron.
import type { HostState } from '../host/types';
import { CLAIM_WAITS, newsLine, paceLimit, situation as wordsOf } from '../../../../ui/src/words';
import { skipOf } from '../shared/messages';
import { captionRequests, captionSetup, captionsView, type Beside, type HostRequest } from './captions';
import type { Away } from './outage';
import { PhotoFeed } from './photos';
import { PRODUCT_BUILD, PRODUCT_NOTES } from '../shared/release';
import { signingIn } from './sign-in';
import type { AppView, Choice, Command, EngineView, Facts, RunState, Step } from '../shared/view';

type Situation = NonNullable<AppView['run']['situation']>;
type Live = ReturnType<PhotoFeed['view']>;

/** The other waits are after Instagram asked to slow down. */
const pauses: Record<string, Situation> = { pace_rest: 'rest', app_update: 'updating' };

const steps: Record<string, Step> = {
  discovery: 'find',
  posts: 'open',
  download: 'download',
  analysis: 'person',
  upload: 'send',
  verification: 'check',
};

/** A wait at the start of a run is told after this long, unless something is wrong. */
export const SOON = 8_000;
const AT_ONCE = new Set(['server_unreachable', 'claim_archive_unavailable', 'claim_archive_disabled', 'claim_profile_unavailable', 'browser_busy']);

const folderOf = (state: HostState, name: string) => state.profiles.find((p) => p.username === name)?.folder;

type Progress = NonNullable<HostState['run']['progress']>;

/** Posts that need no further look, also those that were left out. */
const done = (p: Progress) =>
  p.history_terminal + p.posts_processed + (p.ownership_skipped_count ?? 0) + (p.acquisition_skipped_count ?? 0);

function facts(state: HostState, live: Live): Facts | undefined {
  const { progress: p, updatedAt } = state.run;
  if (!p) return undefined;
  const heard = Math.max(live.heard ?? 0, updatedAt ? Date.parse(updatedAt) || 0 : 0);
  return {
    before: p.history_terminal,
    ...(p.scope_total === null ? {} : { left: Math.max(0, p.scope_total - done(p)) }),
    // Once the list was read, a few more are not expected.
    more: p.phase === 'discovery' && p.scope_total !== null && p.coverage_closed === false,
    skipped: {
      count: (p.ownership_skipped_count ?? 0) + (p.acquisition_skipped_count ?? 0),
      posts: [
        ...(p.acquisition_skipped ?? []).map(({ shortcode, reason }) => ({ post: shortcode, reason: skipOf(reason) })),
        ...(p.ownership_skipped ?? []).map((post) => ({ post, reason: '다른 사람이 올린 포스트입니다' })),
      ],
    },
    later: p.posts_deferred ?? 0,
    unsure: p.uncertain,
    unconfirmed: p.pending,
    failed: p.failed + (p.analysis_errors ?? 0),
    ...(heard ? { heard } : {}),
  };
}

function run(state: HostState, live: Live, away?: Away): AppView['run'] {
  const progress = state.run.progress;
  const current = state.recovery.current;
  const profile =
    progress?.profile ?? current?.profile_username ?? (state.mode === 'one' ? state.selectedProfile : '');
  const folder = profile ? (folderOf(state, profile) ?? (progress?.profile === profile ? progress.folder : undefined)) : undefined;
  const at = state.run.retryAt === undefined ? NaN : Date.parse(state.run.retryAt);
  const retry = Number.isFinite(at) ? at : undefined;
  let what: RunState = 'idle';
  let situation: Situation | undefined;
  const phase = state.run.phase;
  const busy = phase === 'starting' || phase === 'working';
  if (retry !== undefined)
    [what, situation] = ['waiting', state.run.waitReason === 'pace_limit' ? paceLimit(new Date(retry)) : (pauses[state.run.waitReason ?? ''] ?? 'too_many_requests')];
  else if (away && !busy) [what, situation] = ['waiting', away];
  // The server always needs a moment to prepare the work. That is no wait to be told.
  else if (state.run.claimWait !== undefined && busy && !(Date.now() - Date.parse(state.run.startedAt ?? '') < SOON && !AT_ONCE.has(state.run.claimWait)))
    [what, situation] = ['waiting', CLAIM_WAITS[state.run.claimWait]];
  else if (busy && state.run.situation) [what, situation] = ['needs_you', state.run.situation];
  else if (busy || phase === 'stopping') what = 'working';
  // The owner stopped it, which needs no explanation.
  else if (phase === 'needs_attention' && state.run.situation === 'paused') what = 'paused';
  else if (phase === 'needs_attention' || phase === 'failed') [what, situation] = ['needs_you', state.run.situation ?? 'problem'];
  else if (phase === 'completed') what = 'done';
  // Right after a stop the work is read again, and until then it is known only from its progress.
  else if ((phase === 'paused' && (current || (progress && state.connection.phase !== 'ready'))) || current?.disposition === 'resumable') what = 'paused';
  const left = !progress || progress.scope_total === null || progress.coverage_closed === false ? 0 : progress.scope_total - done(progress);
  const started = state.run.startedAt === null ? NaN : Date.parse(state.run.startedAt);
  return {
    state: what,
    ...(situation ? { situation } : {}),
    ...(retry === undefined ? {} : { until: retry }),
    ...(profile ? { profile } : {}),
    ...(folder ? { folder } : {}),
    postsDone: progress ? done(progress) : 0,
    ...(progress?.scope_total === null || !progress ? {} : { postsTotal: progress.scope_total }),
    ...(progress ? { found: progress.discovered } : {}),
    ...(Number.isFinite(started) ? { startedAt: started } : {}),
    ...(what === 'working'
      ? {
          step: phase === 'stopping' ? 'stop' : (live.step ?? steps[progress?.phase ?? ''] ?? 'prepare'),
          ...(live.next && phase !== 'stopping' ? { next: live.next } : {}),
          ...(live.perPost && left > 0 ? { finish: Date.now() + left * live.perPost } : {}),
          ...(live.pause && phase !== 'stopping' ? { pause: live.pause } : {}),
        }
      : {}),
  };
}

/** Stopped work of the profile that is chosen now. */
const keptWork = (state: HostState, name = state.mode === 'all' ? '' : state.selectedProfile) =>
  state.recovery.saved.find((r) => (r.profile_username ?? '') === name && r.disposition !== 'cancelled');

function choices(state: HostState, directory: AppView['directory']): Choice[] {
  // Work that the server ended cannot go on, and is not offered.
  const stopped = new Set(
    [state.recovery.current, ...state.recovery.saved]
      .filter((r) => r !== null && r.disposition !== 'cancelled')
      .map((r) => r!.profile_username ?? ''),
  );
  const facts = new Map(directory?.map((p) => [p.username, p]));
  return [
    { name: '', ...(stopped.has('') ? { stopped: true } : {}) },
    ...state.profiles.map(({ username, folder }) => {
      const known = facts.get(username);
      const checked = known?.last_check ? Date.parse(known.last_check) : NaN;
      return {
        name: username,
        ...(folder ? { folder } : {}),
        ...(known ? { photos: known.photos } : {}),
        ...(Number.isFinite(checked) ? { lastCheck: checked } : {}),
        ...(stopped.has(username) ? { stopped: true } : {}),
      };
    }),
  ];
}

const ACTIVITY = 200;

type Told = AppView['history'][number];

/** What the owner is told of it, or nothing when it is only for the log. */
function lineOf({ news, count, situation }: HostState['activity'][number]): Omit<Told, 'at'> | undefined {
  if (news) return newsLine(news, count);
  if (!situation) return undefined;
  const { tone, title } = wordsOf(situation);
  return { tone, text: title };
}

/** Newest first. The same line again and again is told once. */
function history(state: HostState): AppView['history'] {
  const lines: AppView['history'] = [];
  for (const entry of [...state.activity].reverse()) {
    const line = lineOf(entry);
    if (!line || line.text === lines.at(-1)?.text) continue;
    lines.push({ at: Date.parse(entry.at) || 0, ...line });
    if (lines.length === ACTIVITY) break;
  }
  return lines;
}

/** Why there is no connection yet, where the code is put in. */
function joinProblem(state: HostState): string {
  const { situation } = state.connection;
  return problemWords(situation && situation !== 'problem' ? situation : 'not_connected');
}

/** A situation as one answer: what it is, and what the owner can do. */
export function problemWords(situation: Parameters<typeof wordsOf>[0]): string {
  const { title, youCan } = wordsOf(situation);
  return `${title}. ${youCan ?? ''}`.trim();
}

function engine(state: HostState, live: Live, what: AppView['run'], lines: AppView['history'], directory: AppView['directory'], computer: string, beside: Beside): EngineView {
  const captions = captionsView(state, beside);
  const setup = captionSetup(state);
  const current = state.recovery.current;
  const phase = state.connection.phase;
  const told = facts(state, live);
  return {
    ...(captions ? { captions } : {}),
    ...(setup ? { captionSetup: setup } : {}),
    connection: !state.connection.bootstrapSelected
      ? 'needs_code'
      : phase === 'ready'
        ? 'connected'
        : phase === 'error'
          ? state.connection.situation === 'server_unread'
            ? 'unread'
            : 'problem'
          : 'checking',
    choices: choices(state, directory),
    selected: state.mode === 'all' ? '' : state.selectedProfile,
    switching: false,
    ...(current && current.disposition !== 'cancelled'
      ? {
          unfinished: {
            canResume: current.disposition === 'resumable',
            canRetry: current.disposition === 'retryable_failed' && current.job_id !== null && current.profile_username !== null,
          },
        }
      : !current && keptWork(state)
        ? { unfinished: { canResume: true, canRetry: false, aside: true } }
        : {}),
    ...(state.connection.bootstrapSelected
      ? {}
      : {
          joining: {
            busy: phase === 'enrolling',
            computer,
            ...(phase === 'error' ? { problem: joinProblem(state) } : {}),
          },
        }),
    ...(phase === 'error' && state.connection.situation ? { trouble: state.connection.situation } : {}),
    instagram:
      what.situation === 'sign_in' || what.situation === 'check_screen'
        ? 'needed'
        : what.state === 'working'
          ? 'watch'
          : signingIn(state.browser.address)
            ? 'needed'
            : 'away',
    photos: live.photos,
    pageOpen: true,
    recent: lines.slice(0, 12),
    ...(told ? { facts: told } : {}),
    ...(state.storageWarning ? { forgetful: true } : {}),
  };
}

const quiet = new PhotoFeed();

export function viewFromState(
  state: HostState,
  { said, live = quiet.view(), directory, computer = '', beside = {}, away }: { said?: string | undefined; live?: Live; directory?: AppView['directory']; computer?: string; beside?: Beside; away?: Away | undefined } = {},
): AppView {
  const what = run(state, live, away);
  const lines = history(state);
  const progress = state.run.progress;
  return {
    version: state.version,
    build: PRODUCT_BUILD,
    notes: PRODUCT_NOTES,
    serverReachable: state.connection.phase === 'ready',
    run: what,
    saved: progress?.saved ?? 0,
    settings: { theme: state.preferences.theme, autoResume: false, notify: true, ticker: true },
    history: lines,
    ...(directory ? { directory } : {}),
    engine: engine(state, live, what, lines, directory, computer, beside),
    ...(said ? { said } : {}),
  };
}

/** The requests of the host for one request of the screens, in order. */
export function hostCommands(state: HostState, command: Command): HostRequest[] {
  const current = state.recovery.current;
  const rests = state.run.retryAt !== undefined;
  switch (command.type) {
    case 'pause':
      // Without a run the same request would end a check of the connection or the captions.
      return rests || ['starting', 'working', 'stopping'].includes(state.run.phase) ? [{ type: 'stop' }] : [];
    case 'cancel-wait':
      return rests ? [{ type: 'stop' }] : [];
    case 'resume':
    case 'collect':
      if (current) return [{ type: 'resume' }];
      return keptWork(state) ? [{ type: 'restore', campaignId: keptWork(state)!.campaign_id }, { type: 'resume' }] : [{ type: 'start' }];
    case 'stop': {
      const stop = ['starting', 'working'].includes(state.run.phase) || state.run.retryAt !== undefined ? [{ type: 'stop' }] : [];
      return [...stop, (now) => (now.recovery.canSave ? { type: 'save-current' } : undefined)];
    }
    case 'gallery':
      return [{ type: 'open-photo-library' }];
    case 'caption-setup':
    case 'caption-save':
    case 'caption-remove':
    case 'caption-limit':
    case 'caption-check':
    case 'caption-refresh':
    case 'caption-choice':
      return captionRequests(state, command);
    case 'theme':
      return [{ type: 'preferences', changes: { theme: command.theme } }];
    case 'select-profile':
    case 'all-profiles': {
      const name = command.type === 'select-profile' ? command.name : '';
      if ((current ? (current.profile_username ?? '') : undefined) === name) return [];
      // Work on it that was put aside goes on where it stopped.
      const pick = (now: HostState): HostRequest => {
        const kept = now.recovery.saved.find((r) => (r.profile_username ?? '') === name && r.disposition !== 'cancelled');
        if (kept) return { type: 'restore', campaignId: kept.campaign_id };
        return name ? { type: 'select-profile', username: name } : { type: 'set-mode', mode: 'all' };
      };
      return current ? [{ type: 'save-current' }, pick] : [pick(state)];
    }
    case 'retry':
      return current?.job_id && current.profile_username
        ? [{ type: 'retry', campaignId: current.campaign_id, jobId: current.job_id }]
        : [];
    case 'enroll':
      return [{ type: 'enroll', code: command.code, name: command.computer }];
    case 'switch-account':
      return [{ type: 'switch-instagram-account' }];
    case 'check-connection':
      // A successful check also reads the profiles again.
      return [{ type: 'check-connection' }];
    default:
      return [];
  }
}
