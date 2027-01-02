/** What the app gives its engine and gets of it. */
import type { News } from '../../../../../ui/src/words/words';
import type { ClaimWaitReason, ProcessingStatus, Progress } from '../base/contracts';
import type { Catalog, Request, Result, TraceInput } from '../base/protocol';
import type { Programs } from '../base/system';

export const photoSteps = ['downloading', 'comparing', 'person', 'sending', 'sent', 'kept', 'no_person'] as const;
export const pauseReasons = ['step', 'limit', 'turn', 'rest', 'slow_down'] as const;
/** What happens to one photo right now. */
export interface PhotoNews {
  post: string;
  slide: number;
  step: (typeof photoSteps)[number];
  /** A small JPEG in base64. */
  picture: string | null;
  /** How sure the detector is that somebody is in it. */
  person: number | null;
  /** Where that somebody is, as shares of the photo: left, top, width, height. */
  outline: [number, number, number, number] | null;
  /** When the post was published. */
  posted: string | null;
  /** The name of the photo in the archive, once it was sent. */
  sha256: string | null;
}
/** The engine waits this long before it goes on by itself. */
export interface PauseNews {
  reason: (typeof pauseReasons)[number];
  seconds: number;
  /** It is the list of the profile that rests, which has limits of its own. */
  list?: true;
}
export interface EngineOptions {
  enginePath: string;
  processorPath: string;
  resources: string;
  cwd: string;
  /** How this system starts and ends them. */
  programs: Programs;
  browser: (request: Request, signal: AbortSignal) => Promise<string>;
  /** `news` is what the owner is told of it, with its number. */
  event: (
    level: 'info' | 'warning' | 'error',
    message: string,
    news?: { news: News; count?: number },
  ) => void;
  progress: (p: Progress) => void;
  claimWait?: (reason: ClaimWaitReason | null) => void;
  processing?: (p: ProcessingStatus) => void;
  /** For the screen only. */
  photo?: (news: PhotoNews) => void;
  pause?: (news: PauseNews) => void;
  /** The number that the owner compares with the one on the server. */
  connecting?: (digits: string) => void;
  catalog: (c: Catalog) => void;
  /** Null for one that could not be read. */
  trace?: (frame: TraceInput | null) => void;
  /** The engine broke down at this place in its code. */
  panicked?: (place: string, thread: string) => void;
  /** An engine that is silent for so many milliseconds hangs. Only a test sets it. */
  silence?: number;
  /** Totals of the browser for the shared pace. */
  paceFacts?: () => Promise<string>;
}
export type Mode =
  'check' | 'profiles' | 'run' | 'retry' | 'enroll' | 'save-run' | 'restore-run';
export interface RunOptions {
  profile?: string;
  campaignId?: string;
  expectedCampaignId?: string;
  expectedJobId?: string;
  /** The owner's word that this profile still is of the same person. */
  sameProfile?: string;
  /** The owner asked for this run just now. */
  asked?: true;
  /** It takes one share of its profile, as others wait for their turn. The server says how much that is. */
  visit?: true;
  enrollmentCode?: string;
  agentName?: string;
}
export interface Outcome {
  result: Result;
  catalog: Catalog | null;
  exitCode: number;
  transportValid: boolean;
  stopped: boolean;
}

export const campaigns = (mode: Mode): boolean => mode === 'run' || mode === 'retry';
