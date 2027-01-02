// What the rest of the app sees of the host. `host.ts` is the one host, and `system.ts` names
// what macOS and Windows do in their own way.
import type { BrowserWindow, Session } from 'electron';
import type { CLAIM_WAITS, News, Situation } from '../../../../../ui/src/words/words';
import type { ProgramName } from './programs';
import type { Chosen } from './chosen';
import type { TraceInput } from './protocol';
import type { Refusal } from '../instagram/refusal';
import type { Outline, PhotoStep } from '../../shared/view';

export type HostState = {
  version: string;
  connection: { phase: string; server: string; message: string; situation?: Situation; bootstrapSelected: boolean; digits?: string; asksOn?: boolean; givingUp?: boolean; refusal?: Situation; moved?: true };
  profiles: { id: number; username: string; folder?: string }[];
  /** The last time that Instagram refused a request of this computer. */
  refused?: Refusal;
  selectedProfile: string;
  mode: 'one' | 'all';
  recovery: {
    current: { profile_username: string | null; campaign_id: string; job_id: string | null; disposition: string } | null;
    saved: { profile_username: string | null; campaign_id: string; disposition: string }[];
    canSave: boolean;
  };
  run: {
    phase: string;
    message: string;
    situation?: Situation;
    misfit?: string;
    retryAt?: string;
    waitReason?: string;
    claimWait?: keyof typeof CLAIM_WAITS;
    /** Profiles that a run of all went past without their posts. */
    passed?: { name: string; situation: Situation }[];
    startedAt: string | null;
    updatedAt?: string | null;
    progress: {
      profile: string;
      folder?: string;
      phase: string;
      discovered: number;
      scope_total: number | null;
      coverage_closed?: boolean;
      posts_processed: number;
      posts_deferred?: number;
      /** Posts of the profile that a visit left for the next one. */
      posts_left?: number;
      ownership_skipped_count?: number;
      ownership_skipped?: string[];
      acquisition_skipped_count?: number;
      acquisition_skipped?: { shortcode: string; reason: string }[];
      analysis_errors?: number;
      history_terminal: number;
      human: number;
      uncertain: number;
      non_human: number;
      saved: number;
      filtered: number;
      pending: number;
      failed: number;
    } | null;
  };
  /** How the present work judges photos. Nothing until it has told so. */
  processing?: { confidence_threshold: number | null; uncertain_threshold: number | null } | null;
  browser: { address: string; loading?: boolean; elsewhere?: string | undefined };
  preferences: { extensiveTracing: boolean };
  storageWarning?: boolean;
  activity: { id: number; at: string; level: 'info' | 'warning' | 'error'; message: string; news?: News; count?: number; situation?: Situation; profile?: string }[];
};

export type HostController = {
  readonly state: HostState;
  /** Something is still running, so another request would be refused. */
  readonly busy: boolean;
  /** Whether this computer finds the way to Instagram. */
  online(): Promise<boolean>;
  /** `confirmed` when the owner agreed to it before, so no window asks. */
  execute(input: unknown, confirmed?: boolean): Promise<{ ok: boolean; message: string }>;
  close(): Promise<void>;
  /** A run pauses after the post it is at, and goes on when the app was updated. */
  makeWay(): void;
  /** Asks the caption computers again. That is only shown. */
  readonly captions: { refresh(): void };
  /** The file that names this computer to the server, once it is connected. */
  readonly enrolled: string | null;
};

export type Host = {
  controller: HostController;
  setViewport(value: unknown): boolean;
  /**
   * Whether the owner may use the Instagram page. Otherwise it is only watched. `lent` when they
   * asked for it: nothing takes it away until it is given back.
   */
  setHandsOn(on: boolean, lent?: boolean): void;
  /** When the owner last used the page that was lent to them. */
  touched?(): number;
  /** Call when the window was shown, hidden, resized or changed in another way. */
  presentation(): void;
  dispose(): void;
  /** The program beside the app that writes captions, where there is one. */
  captions?: CaptionProgram;
};

/** What the caption program tells about itself. `slot` counts the computers from zero. */
export type CaptionReport = {
  at: number;
  /** Written by this computer's program since it was installed. */
  written: number;
  now?: { sha256: string; slot: number; since: number; text: string };
  /** Newest first. An empty reason means that the caption was saved. */
  done: { sha256: string; slot: number; at: number; ms: number; reason: string; text: string }[];
  /** It found no computer that can write. */
  away: boolean;
  /** The system does not start it, so all else here is from before. */
  refused?: boolean;
  /** It cannot reach the server, so it has no photos and saves no caption. */
  no_server?: boolean;
  /** It reaches it, and cannot read its answer. */
  server_unread?: boolean;
  /** Photos that it can write no caption for, the latest first, and how many there are. */
  given_up?: GivenUp[];
  given_up_total?: number;
  /** Those of them that have no caption at all. An earlier program does not tell them apart. */
  given_up_without?: number;
  /** The owner wants photos to be tried again, and it has not begun with them yet. */
  retrying?: boolean;
};
export type GivenUp = {
  /** The number of the photo on the server. */
  id: number;
  sha256: string | null;
  /** A code, such as `format_long`. */
  reason: string;
  /** The last text that was refused, as far as it was written. */
  text: string;
  at: number;
};
export type CaptionProgram = {
  /** Undefined while it was never set up here or has told nothing yet. */
  report(): CaptionReport | undefined;
  /** New photos wait for a caption, so it need not wait for its next look. */
  wake(news: boolean): void;
  /** Puts the program of this version in the place of an older one. */
  renew(): void;
  /** Tries these photos again, or all that were given up. False: it was never set up here. */
  retry(photos: number[] | null): boolean;
};

export type HostPaths = { helpers: string; resources: string };

/** What the engine tells while it works. Only the screen needs it. */
export type Live = {
  photo(news: {
    post: string;
    slide: number;
    step: PhotoStep;
    picture: string | null;
    person: number | null;
    outline: Outline | null;
    posted: string | null;
    sha256: string | null;
  }): void;
  pause(news: { reason: 'step' | 'limit' | 'turn' | 'rest' | 'slow_down'; seconds: number }): void;
};
/** What the engine and the app tell for the log. The work never waits for it. */
export type Traced = {
  trace(frame: TraceInput, by: 'engine' | 'app'): void;
  /** The engine broke down at this place in its code. */
  panicked(place: string, thread: string): void;
};
/** The settings as they are now. */
export type Chooses = { chosen(): Chosen };

export type HostModule = {
  /** The file name of one of our programs here. */
  program(name: ProgramName): string;
  /** Before the app is ready: makes the folders in the data folder. `trial` is the one of a test. */
  prepare(helpers: string, data: string): { userData: string; operations: string };
  create(
    window: BrowserWindow,
    remote: Session,
    paths: HostPaths,
    publish: (state: HostState) => void,
    live: Live & Traced & Chooses,
    /** Shows the owner the page that the app works in. It is not in the window. Null when there is none. */
    picture: (jpeg: Buffer | null) => void,
  ): Promise<Host>;
};
