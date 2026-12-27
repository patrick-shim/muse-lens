// What the rest of the app sees of the host. `host.ts` is the one host, and `system.ts` names
// what macOS and Windows do in their own way.
import type { BrowserWindow, Session } from 'electron';
import type { CLAIM_WAITS, News, Situation } from '../../../../ui/src/words';
import type { ProgramName } from './programs';
import type { Outline, PhotoStep } from '../shared/view';

export type HostState = {
  version: string;
  connection: { phase: string; server: string; message: string; situation?: Situation; bootstrapSelected: boolean };
  profiles: { id: number; username: string; folder?: string }[];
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
    retryAt?: string;
    waitReason?: string;
    claimWait?: keyof typeof CLAIM_WAITS;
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
  processing?: { uncertain_threshold: number | null } | null;
  browser: { address: string; loading?: boolean };
  preferences: { theme: 'system' | 'light' | 'dark' };
  storageWarning?: boolean;
  activity: { id: number; at: string; level: 'info' | 'warning' | 'error'; message: string; news?: News; count?: number; situation?: Situation }[];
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
  /** Whether the owner may use the Instagram page. Otherwise it is only watched. */
  setHandsOn(on: boolean): void;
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
  /** It cannot reach the server, so it has no photos and saves no caption. */
  no_server?: boolean;
  /** Photos that it can write no caption for, the latest first, and how many there are. */
  given_up?: GivenUp[];
  given_up_total?: number;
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
  pause(news: { reason: 'step' | 'limit' | 'rest' | 'slow_down'; seconds: number }): void;
};

export type HostModule = {
  /** The file name of one of our programs here. */
  program(name: ProgramName): string;
  /** Before the app is ready: makes the folders in the data folder. `trial` is the one of a test. */
  prepare(helpers: string, data: string, trial: boolean): { userData: string; operations: string };
  create(window: BrowserWindow, remote: Session, paths: HostPaths, publish: (state: HostState) => void, live: Live): Promise<Host>;
};
