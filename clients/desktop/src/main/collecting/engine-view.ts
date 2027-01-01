// From the state of the native host to what the screens show, and from a request of the
// screens to the requests of the host. Pure, so it is tested without Electron.
import type { HostState } from '../../host/base/types';
import { CLAIM_WAITS, newsLine, paceLimit, situation as wordsOf, skipped as skipOf } from '../../../../../ui/src/words/words';
import { shown } from '../server/app-settings';
import { captionRequests, captionSetup, captionsView, type Beside, type HostRequest } from '../captions/captions';
import type { Reached } from '../photos/collections';
import type { Away } from './outage';
import { PhotoFeed } from '../photos/photos';
import { CLIENT_MADE } from '../../shared/made';
import { notesOf } from '../../../../../ui/src/words/language';
import { CLIENT_BUILD, CLIENT_NOTES } from '../../shared/release';
import { signingIn } from '../../host/instagram/instagram';
import { isActive } from '../../host/base/run-presentation';
import type { AppView, Choice, Command, EngineView, Facts, Joining, RunState, Step } from '../../shared/view';
import { say } from '../../shared/words/say';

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
const AT_ONCE = new Set(['server_unreachable', 'claim_archive_unavailable', 'claim_archive_disabled', 'claim_profile_unavailable', 'browser_busy', 'own_run_ending']);

const folderOf = (state: HostState, name: string) => state.profiles.find((p) => p.username === name)?.folder;

type Progress = NonNullable<HostState['run']['progress']>;

/** Posts that need no further look, also those that were left out. */
const done = (p: Progress) =>
  p.history_terminal + p.posts_processed + (p.ownership_skipped_count ?? 0) + (p.acquisition_skipped_count ?? 0);

/** How far the posts of a profile are, never less than an earlier run of the same work got: it passes the finished posts once more from the first one. */
export function reachedNow(p: Progress, before?: Reached): Reached {
  const now = { profile: p.profile, done: done(p), found: p.discovered, total: p.scope_total ?? 0 };
  if (before?.profile !== p.profile) return now;
  return { ...now, done: Math.max(now.done, before.done), found: Math.max(now.found, before.found), total: Math.max(now.total, before.total) };
}

/** The same in what the screens show, so work that goes on does not seem to begin at zero. */
export function goesOnFrom({ run, engine: { facts } }: AppView, before: Reached) {
  if (run.profile !== before.profile || !['working', 'waiting', 'paused', 'needs_you'].includes(run.state)) return;
  run.postsDone = Math.max(run.postsDone, before.done);
  if (before.total > (run.postsTotal ?? 0)) run.postsTotal = before.total;
  // Without a list of this run its page is not open yet, which the screen tells by this.
  if (run.found !== undefined) run.found = Math.max(run.found, before.found);
  if (!facts) return;
  if (facts.left !== undefined && run.postsTotal !== undefined) facts.left = Math.max(0, run.postsTotal - run.postsDone);
  if (facts.more) facts.before = 0;
}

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
        ...(p.ownership_skipped ?? []).map((post) => ({ post, reason: say('The post is from somebody else') })),
      ],
    },
    later: p.posts_deferred ?? 0,
    ...(p.posts_left ? { nextTurn: p.posts_left } : {}),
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
function lineOf({ news, count, situation, profile }: HostState['activity'][number]): Omit<Told, 'at'> | undefined {
  if (news) {
    const { tone, text } = newsLine(news, count);
    return { tone, text: profile ? `${profile}: ${text}` : text };
  }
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

/** Only connecting again helps then. */
const OUT: readonly unknown[] = ['connection_refused', 'connection_declined', 'connection_expired', 'connections_full', 'connection_code'];

/** How asking to be connected ended, `null` once that is over, and nothing where it stays as it was. */
export function askedInVain({ connection: { phase, situation, refusal, bootstrapSelected } }: HostState): Situation | null | undefined {
  if (bootstrapSelected || phase === 'enrolling') return null;
  return refusal ?? (OUT.includes(situation) ? situation : undefined);
}

/** Why there is no connection yet, where the code is put in. `before`: why asking came to nothing before the app was opened again. `left`: the owner disconnected it, which is no problem to tell. */
function joining({ connection }: HostState, computer: string, before?: Situation, left?: boolean): Joining {
  const { phase, situation, bootstrapSelected, server, digits, givingUp, refusal, moved } = connection;
  const busy = phase === 'enrolling';
  // The answer to what was asked last says more than what is left of the connection.
  const last = bootstrapSelected || busy ? undefined : before;
  const why = refusal ?? (OUT.includes(situation) ? situation : (last ?? situation));
  const failed = phase === 'error' && (!bootstrapSelected || OUT.includes(situation));
  const tells = failed || last || (refusal && !busy);
  return {
    needed: !bootstrapSelected || busy || failed,
    busy,
    computer,
    server,
    ...(moved && !busy ? { moved } : {}),
    ...(busy && givingUp ? { givingUp } : busy && digits ? { digits } : {}),
    ...(tells && !(left && why === 'connection_refused') ? { problem: problemWords(why && why !== 'problem' ? why : 'not_connected') } : {}),
  };
}

/** A situation as one answer: what it is, and what the owner can do. */
export function problemWords(situation: Parameters<typeof wordsOf>[0]): string {
  const { title, youCan } = wordsOf(situation);
  return `${title}. ${youCan ?? ''}`.trim();
}

function engine(state: HostState, live: Live, what: AppView['run'], lines: AppView['history'], directory: AppView['directory'], joining: Joining, beside: Beside, left = false): EngineView {
  const captions = captionsView(state, beside);
  const setup = captionSetup(state);
  const current = state.recovery.current;
  const phase = state.connection.phase;
  const refused = left && state.connection.situation === 'connection_refused';
  const gone = refused && phase === 'error';
  // Another try is no news. Until the server has answered, what was wrong still is.
  const troubled = ['error', 'checking'].includes(phase) && !refused;
  const told = facts(state, live);
  return {
    ...(captions ? { captions } : {}),
    ...(setup ? { captionSetup: setup } : {}),
    connection: !state.connection.bootstrapSelected || gone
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
    joining,
    ...(troubled && state.connection.situation ? { trouble: state.connection.situation } : {}),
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

/**
 * The host asks the server only for the work, so between two runs it does not notice that the server
 * went away, and later only now and then whether it is back. The look at its health does, and there is one answer
 * to whether the server is there. `well`: when that look last found it so. `lost`: since when the host does not.
 */
export function byHealth(view: AppView, well = 0, lost = 0) {
  const { engine, health, run } = view;
  if (run.state === 'working') return;
  if (engine.connection === 'connected' && health?.trouble === 'server_away') {
    engine.connection = 'problem';
    engine.trouble = 'server_lost';
  } else if (engine.trouble === 'server_lost' && run.state === 'waiting' && well > lost) {
    // While the host asks again itself, that goes on being shown.
    if (engine.connection === 'problem') engine.connection = 'connected';
    delete engine.trouble;
  }
  view.serverReachable = engine.connection === 'connected';
}

const quiet = new PhotoFeed();

export function viewFromState(
  state: HostState,
  { said, unread, live = quiet.view(), directory, computer = '', unconnected, left, beside = {}, away, settings = shown() }: { said?: string | undefined; unread?: AppView['unread'] | undefined; live?: Live; directory?: AppView['directory']; computer?: string; unconnected?: Situation | undefined; left?: boolean | undefined; beside?: Beside; away?: Away | undefined; settings?: AppView['settings'] } = {},
): AppView {
  const what = run(state, live, away);
  const lines = history(state);
  const progress = state.run.progress;
  return {
    version: state.version,
    build: CLIENT_BUILD,
    made: CLIENT_MADE,
    notes: notesOf(CLIENT_NOTES),
    serverReachable: state.connection.phase === 'ready',
    run: what,
    saved: progress?.saved ?? 0,
    settings,
    history: lines,
    ...(directory ? { directory } : {}),
    engine: engine(state, live, what, lines, directory, joining(state, computer, unconnected, left), beside, left),
    ...(said ? { said } : {}),
    ...(unread ? { unread } : {}),
  };
}

/** The profile of which the owner is asked now whose it is. Going on with the work is their answer. */
export const askedAbout = ({ run }: AppView) => (run.state === 'needs_you' && run.situation === 'profile_replaced' ? run.profile : undefined);

/** The profile from the beginning, after its work ended for good. */
function beginsAgain({ recovery: { current } }: HostState) {
  return current?.job_id && current.profile_username
    ? [{ type: 'retry' as const, campaignId: current.campaign_id, jobId: current.job_id }]
    : [];
}
/** Work that stopped goes on. What ended for good cannot, so it begins again, and so does what the server no longer keeps. */
function goesOn(state: HostState) {
  if (!state.recovery.current) return { type: 'start' as const };
  const [again] = state.recovery.current?.disposition === 'retryable_failed' ? beginsAgain(state) : [];
  return again ?? { type: 'resume' as const };
}

/** The requests of the host for one request of the screens, in order. */
export function hostCommands(state: HostState, command: Command): HostRequest[] {
  const current = state.recovery.current;
  const rests = state.run.retryAt !== undefined;
  switch (command.type) {
    case 'pause':
      // Without a run the same request would end a check of the connection or the captions.
      return rests || isActive(state.run) ? [{ type: 'stop' }] : [];
    case 'cancel-wait':
      return rests ? [{ type: 'stop' }] : [];
    case 'resume':
    case 'collect':
      if (current) return [goesOn(state)];
      if (keptWork(state)) return [{ type: 'restore', campaignId: keptWork(state)!.campaign_id }, goesOn];
      // As long as nobody was chosen, the screen shows all profiles as the choice.
      return [...(state.mode === 'one' && !state.selectedProfile ? [{ type: 'set-mode', mode: 'all' } as const] : []), { type: 'start' }];
    case 'stop': {
      const stop = ['starting', 'working'].includes(state.run.phase) || state.run.retryAt !== undefined ? [{ type: 'stop' }] : [];
      return [...stop, (now) => (now.recovery.canSave ? { type: 'save-current' } : undefined)];
    }
    case 'caption-setup':
    case 'caption-save':
    case 'caption-remove':
    case 'caption-limit':
    case 'caption-check':
    case 'caption-refresh':
    case 'caption-choice':
      return captionRequests(state, command);
    case 'select-profile':
    case 'all-profiles': {
      const name = command.type === 'select-profile' ? command.name : '';
      // Work that the server ended holds nobody, so the same profile can be chosen anew.
      if (current && current.disposition !== 'cancelled' && (current.profile_username ?? '') === name) return [];
      // Work on it that was put aside goes on where it stopped.
      const pick = (now: HostState): HostRequest => {
        const kept = now.recovery.saved.find((r) => (r.profile_username ?? '') === name && r.disposition !== 'cancelled');
        if (kept) return { type: 'restore', campaignId: kept.campaign_id };
        return name ? { type: 'select-profile', username: name } : { type: 'set-mode', mode: 'all' };
      };
      return current ? [{ type: 'save-current' }, pick] : [pick(state)];
    }
    case 'retry':
      return beginsAgain(state);
    case 'enroll':
      return [{ type: 'enroll', code: command.code, name: command.computer }];
    case 'enroll-stop':
      return [{ type: 'stop-enroll' }];
    case 'switch-account':
      return [{ type: 'switch-instagram-account' }];
    case 'check-connection':
      // A successful check also reads the profiles again.
      return [{ type: 'check-connection' }];
    default:
      return [];
  }
}
