import { CLAIM_WAITS, type News, type Situation } from '../../../../../ui/src/words/words';
import { CLIENT_VERSION } from '../../shared/release';
import { HOME } from '../instagram/instagram';
import type { Refusal } from '../instagram/refusal';

/** A profile that could not be collected from, and why. */
export type Passed = { name: string; situation: Situation };
export type Phase =
  | 'idle'
  | 'starting'
  | 'working'
  | 'stopping'
  | 'paused'
  | 'completed'
  | 'needs_attention'
  | 'failed';
export type ConnectionPhase = 'unknown' | 'checking' | 'ready' | 'error' | 'enrolling';
export type ProgressPhase =
  | 'preparing'
  | 'discovery'
  | 'posts'
  | 'download'
  | 'analysis'
  | 'upload'
  | 'verification'
  | 'completed'
  | 'stopped'
  | 'needs_attention';
export type ClaimWaitReason = keyof typeof CLAIM_WAITS;
export const claimWaitReasons = Object.keys(CLAIM_WAITS) as ClaimWaitReason[];

export interface Profile {
  id: number;
  username: string;
  folder?: string;
}
export interface Recovery {
  profile_username: string | null;
  campaign_id: string;
  job_id: string | null;
  disposition: 'resumable' | 'retryable_failed' | 'cancelled' | 'needs_attention';
}
export interface AcquisitionSkip {
  shortcode: string;
  stage:
    'navigation' | 'publication' | 'media' | 'carousel' | 'download' | 'analysis' | 'membership';
  reason:
    | 'navigation_failed'
    | 'publication_unavailable'
    | 'media_unavailable'
    | 'carousel_incomplete'
    | 'download_failed'
    | 'analysis_failed'
    | 'membership_unverified'
    | 'membership_unavailable';
}
export interface Progress {
  profile: string;
  folder?: string;
  phase: ProgressPhase;
  profile_total: number | null;
  discovered: number;
  scope_total: number | null;
  coverage_closed: boolean;
  unresolved_count: number;
  ownership_skipped_count?: number;
  ownership_skipped?: string[];
  acquisition_skipped_count?: number;
  acquisition_skipped?: AcquisitionSkip[];
  history_terminal: number;
  posts_processed: number;
  posts_deferred: number;
  /** Posts of the profile that a visit left for the next one. An engine of before says nothing of them. */
  posts_left?: number;
  human: number;
  uncertain: number;
  non_human: number;
  analysis_disabled: number;
  analysis_errors: number;
  saved: number;
  filtered: number;
  pending: number;
  failed: number;
}
export interface Preferences {
  extensiveTracing: boolean;
}
export interface ProcessingStatus {
  provider: 'onnx_cpu' | 'onnx_cuda' | 'onnx_coreml';
  confidence_threshold: number | null;
  /** Uncertain photos are saved from this value on. Null: they are not saved. */
  uncertain_threshold: number | null;
  device: 'auto' | 'cpu' | null;
}
export const TRACE_LIMIT_BYTES = 16 * 1024 * 1024;
export interface TraceStatus {
  enabled: boolean;
  state: 'off' | 'recording' | 'unavailable';
  storedBytes: number;
  limitBytes: number;
  droppedEvents: number;
  writtenEvents: number;
}
export interface Activity {
  id: number;
  at: string;
  level: 'info' | 'warning' | 'error';
  stage:
    | 'connection'
    | 'browser'
    | 'campaign'
    | 'download'
    | 'analysis'
    | 'upload'
    | 'verification'
    | 'recovery'
    | 'system';
  message: string;
  /** Whom it is about, where it tells of a profile that others follow. */
  profile?: string;
  /** What the owner is told of it. Without one of them it is only for the log. */
  news?: News;
  count?: number;
  situation?: Situation;
}
export type AutoProvider='ollama'|'openai'|'open_ai_compatible'|'foundry'|'claude';
export type AutoTarget={provider:AutoProvider; origin:string;model:string};
export type AutoSlot=AutoTarget & {keyed:boolean; speed?:{count:number;first:number;rest:number;at:number}};
/** Which computers write captions, by their slot from zero, and in which order. */
export type AutoChoice={mode:'auto'|'own'|'chosen';order:number[]};
export type AutoCaptionState={
  choice?:AutoChoice;
  slots:(AutoSlot|null)[];
  threshold:number|null;
  routingError?:string;
  routing?:{order:number[]; observations:{id:number;local:boolean;reason:string;ms:number|null}[]};
  worker?:AutoTarget & {at:number; state:string;matches:boolean;reason:string};
};
export type AutoCommand=AutoTarget & {type:'auto-captions';action:'test'|'save'|'remove'|'limit';slot:number;threshold:number|null;approved:boolean;key:string;reuse:boolean};
/** What the first setup needs, as the engine found it. */
export interface CaptionHome {
  /** Left out while the server does not tell it. */
  archive?: string;
  /** The app is connected, and its own files about it cannot be read. */
  trouble?: 'files_unreadable';
  /** An Ollama runs here. */
  ollama: boolean;
  /** Where it was looked for. */
  address: string;
  /** Its own models that can see, the best one for this computer first. */
  models: string[];
}
/** What the caption desk of the system tells. Only it writes these. */
export interface CaptionState {
  automaticCaptions?: AutoCaptionState;
  /** While no computer was ever saved: what is here to write captions with. */
  captionHome?: CaptionHome;
  /** The models that the last asked address has. */
  testedModels?: { origin: string; names: string[] };
}
export interface DesktopState extends CaptionState {
  version: string;
  initialized: boolean;
  revision: number;
  connection: {
    phase: ConnectionPhase;
    /** The address of the server, once this computer is connected to one. */
    server: string;
    message: string;
    /** Why the last check did not reach the server. */
    situation?: Situation;
    bootstrapSelected: boolean;
    /** The number to compare, while the owner has not accepted this computer yet. */
    digits?: string;
    /** The owner gave up, and the server is told so. */
    givingUp?: boolean;
    /** Why the last request came to nothing. A connection of before still stands then. */
    refusal?: Situation;
    /** The last request found the server of before at another address. Nobody had to accept anything. */
    moved?: true;
    /** The app was closed while this computer waited to be accepted, and it still asks for that. */
    asksOn?: boolean;
  };
  profiles: Profile[];
  selectedProfile: string;
  mode: 'one' | 'all';
  recovery: { current: Recovery | null; saved: Recovery[]; canSave: boolean };
  /** The work at hand is one visit of several. It goes on as one, until other work is chosen. */
  visit?: true;
  run: {
    phase: Phase;
    /** For the log. */
    message: string;
    /** Why it stands still, for the owner. */
    situation?: Situation;
    /** For the log: the field of a message that could not be read. */
    misfit?: string;
    retryAt?: string;
    /** Why the shared pace makes this run wait. Absent when the page said so. */
    waitReason?: 'pace_limit' | 'pace_rest' | 'pace_slow_down' | 'pace_stopped' | 'app_update';
    claimWait?: ClaimWaitReason;
    startedAt: string | null;
    updatedAt: string | null;
    progress: Progress | null;
    /** Profiles that a run of all went past without their posts. */
    passed?: Passed[];
  };
  /** The last time that Instagram refused a request of this computer. */
  refused?: Refusal;
  browser: {
    address: string;
    /** The site to which the page would have gone on, and which the app did not open. */
    elsewhere?: string | undefined;
    loading: boolean;
    message: string;
    canGoBack: boolean;
    minimized: boolean;
    maximized: boolean;
    background: boolean;
    visibility: 'visible' | 'hidden' | 'unknown';
  };
  preferences: Preferences;
  processing: ProcessingStatus | null;
  tracing: TraceStatus;
  activity: Activity[];
  storageWarning: boolean;
}
export type CaptionCommand =
  | AutoCommand
  | { type: 'caption-status' }
  | { type: 'caption-choice'; choice: AutoChoice };
export type Command =
  | CaptionCommand
  | { type: 'select-profile'; username: string }
  | { type: 'set-mode'; mode: 'one' | 'all' }
  | {
      type:
        | 'refresh-profiles'
        | 'check-connection'
        | 'stop'
        | 'save-current'
        | 'switch-instagram-account';
    }
  /** `asked`: the owner wants it just now, and it does not begin by itself. `visit`: it takes one share of its profile. */
  | { type: 'start'; asked?: true; visit?: true }
  /** `sameProfile`: the owner said that this profile still is of the same person. */
  | { type: 'resume'; asked?: true; visit?: true; sameProfile?: string }
  | { type: 'retry'; asked?: true; visit?: true; campaignId: string; jobId: string }
  | { type: 'restore'; campaignId: string }
  | { type: 'navigate'; address: string }
  | { type: 'preferences'; changes: Partial<Preferences> }
  | { type: 'enroll'; code: string; name: string }
  | { type: 'stop-enroll' };
export interface CommandReply {
  ok: boolean;
  message: string;
  /** What stood in the way, by the name of the fault, or `failed`. */
  code?: string;
}
export interface BrowserViewport {
  x: number;
  y: number;
  width: number;
  height: number;
  visible: boolean;
  /** The height of the whole place, of which the rest lies outside of the window or under something. */
  whole?: number;
}
export function emptyState(): DesktopState {
  return {
    version: CLIENT_VERSION,
    initialized: false,
    revision: 0,
    connection: {
      phase: 'unknown',
      server: '',
      message: 'Checking your workspace connection',
      bootstrapSelected: false,
    },
    profiles: [],
    selectedProfile: '',
    mode: 'one',
    recovery: { current: null, saved: [], canSave: false },
    run: {
      phase: 'idle',
      message: 'Choose a server profile to begin',
      startedAt: null,
      updatedAt: null,
      progress: null,
    },
    browser: {
      address: HOME,
      loading: false,
      message: 'Your Instagram sign-in stays on this computer',
      canGoBack: false,
      minimized: false,
      maximized: false,
      background: true,
      visibility: 'unknown',
    },
    preferences: {
      extensiveTracing: false,
    },
    processing: null,
    tracing: {
      enabled: false,
      state: 'off',
      storedBytes: 0,
      limitBytes: TRACE_LIMIT_BYTES,
      droppedEvents: 0,
      writtenEvents: 0,
    },
    activity: [],
    storageWarning: false,
  };
}
