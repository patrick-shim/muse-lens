// What the screens, the tray and the notifications show, and what the owner can ask for.
// `EngineBackend` produces this. The screens know nothing else.
import type { PhotoChoice, Profile, Speed, SpeedState } from '../../../../server/generated/web-v1';
import type { Situation } from '../../../../ui/src/words';

export type RunState = 'idle' | 'working' | 'paused' | 'waiting' | 'needs_you' | 'done';

export type Run = {
  state: RunState;
  /** Why it waits or stands still. */
  situation?: Situation;
  /** When it continues by itself, in epoch milliseconds. */
  until?: number;
  profile?: string;
  /** Where the photos of the profile are saved, which is the name the owner knows. */
  folder?: string;
  postsDone: number;
  /** Left out while it is not known. */
  postsTotal?: number;
  startedAt?: number;
  /** Working time of this collection before `startedAt`, over all pauses. */
  elapsed?: number;
  /** What is done at this moment. Only while it works. */
  step?: Step;
  /** Posts seen in the list so far, while the total is not known yet. */
  found?: number;
  /** A rest within the work. It goes on by itself, so the state stays `working`. */
  pause?: Pause;
  /** The next action on Instagram, when it keeps the usual distance to the last one. */
  next?: number;
  /** When the posts that are known now will be done, at the speed of this run with its rests. */
  finish?: number;
};

export type Step =
  | 'prepare'
  | 'find'
  | 'open'
  | 'download'
  | 'compare'
  | 'person'
  | 'send'
  | 'check'
  | 'stop';

export type Pause = { situation: 'pace' | 'rest' | 'too_many_requests'; from: number; until: number };

export type Theme = 'system' | 'light' | 'dark';

export type AppView = {
  version: string;
  build: number;
  /** What is new in this version, for the owner. */
  notes: readonly string[];
  /** What the connected server calls itself. */
  serverVersion?: string;
  serverReachable: boolean;
  run: Run;
  /** New photos of this run that are on the NAS. */
  saved: number;
  settings: {
    theme: Theme;
    /** The app starts with the computer and goes on with the work that was going on. */
    autoResume: boolean;
    /** A notification when a long collection has ended. */
    notify: boolean;
    /** The band below the menu that tells how busy the computer is. */
    ticker: boolean;
  };
  history: { at: number; tone: 'ok' | 'warn' | 'bad'; text: string }[];
  engine: EngineView;
  /** Which photos are saved. Left out with a server from before this. */
  choice?: ChoiceView;
  /** How fast is collected. Left out with a server from before this. */
  speed?: SpeedView;
  /** The photos that were judged last to draw the line by. */
  trial?: TrialView;
  /** Whether a login of Instagram is kept here. Left out until it was looked up. */
  signedIn?: boolean;
  /**
   * The profiles of the server that were not removed, the highest priority first. Left out
   * until they were read, and with a server from before this.
   */
  directory?: readonly Profile[];
  /** A photo of each profile that has one on this computer, by the name of the account. */
  faces?: Readonly<Record<string, string>>;
  update?: UpdateView;
  /** A short answer to the last request, when there is something to say. */
  said?: string;
};

/** The server holds it for all computers, from their next step on Instagram. */
export type SpeedView = Omit<SpeedState, 'offers'> & {
  /** Being changed on the server. */
  busy: boolean;
  offers: readonly SpeedState['offers'][number][];
};

/** Which photos are saved, with photos that were judged on this computer as examples. */
export type ChoiceView = {
  choice: PhotoChoice;
  /** Being changed on the server. */
  busy: boolean;
  /** What the unfinished work goes on with: the choice when it began. */
  work?: PhotoChoice;
  /** When the present choice begins to hold, if not for this work. */
  note?: string;
  /** At most nine, the least sure one first, with the strictest choice that still saves it. */
  examples: { src: string; strictest?: PhotoChoice }[];
  /** Of the last hundred photos, how many each choice saves. */
  judged: { all: number } & Record<PhotoChoice, number>;
  /** From which score on a photo is saved now, and from which one it is certain. */
  line: { now: number; person: number };
};

/** Photos of the server that are judged here, only to see what a line would save. */
export type TrialView = {
  state: 'looking' | 'ended';
  /** Left out until the server told how many there are. */
  all?: number;
  judged: number;
  /** Gone meanwhile, or not to be read here. */
  skipped: number;
  /** The owner ended it early. */
  stopped?: true;
  /** Why it ended early by itself: a name in `TRIALS`. */
  why?: string;
};
/** A photo and how sure the detector is of a person in it. The screens never show the score. */
export type Judgement = { src: string; score: number };

/** Whether this app is the newest. Left out for a copy that takes no updates or is not connected. */
export type UpdateView = {
  state: 'unknown' | 'latest' | 'fetching' | 'ready' | 'installing' | 'failed';
  /** The newer version, once there is one. */
  version?: string;
  title: string;
  text: string;
  /** Whether the owner can have it at once. */
  now: boolean;
};

export type EngineView = {
  /** `problem`: the server is not reached. `unread`: it is, and the app cannot read its answer. */
  connection: 'connected' | 'checking' | 'problem' | 'unread' | 'needs_code';
  /** What can be collected. The first one is every profile that is on, and has no name. */
  choices: Choice[];
  selected: string;
  /** Another profile was chosen and the stopped work is being put aside for it. */
  switching: boolean;
  /** Stopped work of the selected profile that can be continued. */
  unfinished?: { canResume: boolean; canRetry: boolean; aside?: boolean };
  /** Why the server could not be asked, while `connection` is a problem. */
  trouble?: Situation;
  /** The first connection to the server, while there is none yet. */
  joining?: { busy: boolean; computer: string; problem?: string };
  /**
   * The page of Instagram is no browser. It is only there to watch the work, and to sign in
   * or answer a question of Instagram when that is needed.
   */
  instagram: 'away' | 'watch' | 'needed';
  /** What became of the posts and photos of this run. Left out before the first run. */
  facts?: Facts;
  /** This computer cannot write down how far it is, so a restart would forget it. */
  forgetful?: boolean;
  photos: PhotosView;
  /** The page of this run is there. Before that its place says what is waited for. */
  pageOpen: boolean;
  /** The last things that happened, newest first. */
  recent: { at: number; tone: 'ok' | 'warn' | 'bad'; text: string }[];
  captions?: CaptionsView;
  /** Instead of them, until the program that writes captions is set up here for the first time. */
  captionSetup?: CaptionSetup;
};

export type Facts = {
  /** Posts that an earlier run finished. */
  before: number;
  /** Posts that are not looked at yet. Left out while their number is not known. */
  left?: number;
  /** There may be more posts than were found so far. */
  more: boolean;
  /** Posts that were left out, with the reason. The list may be shorter than the number. */
  skipped: { count: number; posts: { post: string; reason: string }[] };
  /** Posts that are looked at again at the end. */
  later: number;
  /** Photos saved although it was not sure that somebody is in them. */
  unsure: number;
  /** Photos of which the NAS did not confirm yet that they are safe. */
  unconfirmed: number;
  failed: number;
  /** When the engine was heard last. */
  heard?: number;
};

export type Choice = {
  /** Empty for every profile that is on. */
  name: string;
  folder?: string;
  /** The address of one of its photos. */
  face?: string;
  /** Photos on the NAS and the last complete check, when the server told them. */
  photos?: number;
  lastCheck?: number;
  /** Work on it was stopped and can be continued. */
  stopped?: boolean;
  /** The last photos that this computer saved of it. */
  last?: { at: number; saved: number };
};

export type PhotoStage = 'download' | 'person' | 'compare' | 'nas' | 'caption';
/** Left, top, width and height as shares of the photo. */
export type Outline = readonly [number, number, number, number];
export type PhotoStep = 'downloading' | 'person' | 'comparing' | 'sending' | 'sent' | 'kept' | 'no_person';

export type PhotosView = {
  /** Newest first. */
  /** `passed`: that stage is behind it, and it waits for the next one. */
  flow: { id: string; src?: string; stage: PhotoStage; passed?: boolean; dropped?: boolean; writing?: boolean }[];
  /** The photo worked on now, or the last one. Its caption is told while it is written and after. */
  now?: {
    id: string;
    src?: string;
    slide: number;
    step: PhotoStep;
    person?: number;
    outline?: Outline;
    /** When its post was published. */
    posted?: number;
    caption?: { text: string; writing: boolean; computer: string; seconds?: number };
  };
  /** Of this run. `kept` were on the NAS already. */
  counts: { downloaded: number; checked: number; compared: number; saved: number; kept: number; noPerson: number; captioned: number };
  /** Saved photos of this collection that still get a caption. Left out where nothing tells it. */
  uncaptioned?: number;
  /** Saved photos of the selected profile, newest first. */
  latest: string[];
};

/** The computers that write captions. `place` is the order in which they are used. */
export type CaptionComputer = {
  slot: number;
  name: string;
  /** What it is, in a few words. */
  detail: string;
  /** This computer itself. */
  own: boolean;
  address: string;
  model: string;
  saved: boolean;
  removable: boolean;
  /** `left_out`: the choice of the owner does not use it. */
  state: 'using' | 'ready' | 'away' | 'left_out' | 'unknown';
  status: string;
  place?: number;
  seconds?: number;
};
/** What the first setup found. Only `ready` can start with one press. */
export type CaptionSetup = {
  state: 'ready' | 'captions_no_ollama' | 'captions_no_model' | 'captions_no_server';
  /** Models of this computer that can see, the best one for it first. */
  models: string[];
};
export type CaptionMode = 'auto' | 'own' | 'chosen';
export type CaptionsView = {
  computers: CaptionComputer[];
  /** Who may write. Left out where the host decides it alone. */
  mode?: CaptionMode;
  /** What is written now, and the last captions with their photos, newest first. */
  now?: { src?: string; text: string; computer: string; slot: number };
  last: { id: string; src?: string; text: string; computer: string; at: number; seconds: number }[];
  /** Of the whole library. Left out with a server from before this. */
  waiting?: number;
  today?: number;
  /** Photos that no computer can write a caption for, the latest first, and how many there are. They do not count as waiting. */
  given_up: { id: number; src?: string; reason: string; text: string; at: number }[];
  given_up_total: number;
  /** Some of them were asked for again, and it has not begun yet. */
  retrying: boolean;
  /** Captions wait, and no computer can write them. */
  stuck: boolean;
  /** Captions wait, and the program that writes them cannot reach the server. */
  no_server: boolean;
  /** Seconds for one photo above which another computer goes first. */
  limit: number | null;
  /** The automatic choice is off, so no computer is used until one is saved. */
  off: boolean;
  /** Nothing can be changed just now. */
  locked: boolean;
  /** Whether the screen may keep asking for the present state. */
  watch: boolean;
};

export type Command =
  | { type: 'select-profile'; name: string }
  | { type: 'all-profiles' | 'retry' | 'check-connection' }
  /** `confirmed` when the owner agreed on the command line, so no window asks. */
  | { type: 'switch-account'; confirmed?: true }
  /** The first setup with a model of this computer. Without a name the best one is taken. */
  | { type: 'caption-setup'; model?: string }
  | { type: 'caption-save'; slot: number; address: string; model: string }
  | { type: 'caption-remove'; slot: number }
  | { type: 'caption-limit'; seconds: number | null }
  | { type: 'caption-check' }
  | { type: 'caption-choice'; mode: CaptionMode; order: number[] }
  /** Tries these photos again, or with null all that were given up. */
  | { type: 'caption-retry'; photos: number[] | null }
  | { type: 'caption-name'; address: string; name: string }
  /** With `from`, any trace counts from this score on. Without it the line stays where it is. */
  | { type: 'photo-choice'; choice: PhotoChoice; from?: number }
  | { type: 'speed'; speed: Speed }
  /** Judges so many photos of the server, to draw the line by. */
  | { type: 'photo-trial'; count: number }
  | { type: 'photo-trial-stop' }
  | { type: 'auto-resume' | 'notify' | 'ticker'; on: boolean }
  | { type: 'update-now' }
  | { type: 'caption-refresh' }
  | { type: 'enroll'; code: string; computer: string }
  /** Pauses and puts the work aside, so another profile can be chosen. */
  | { type: 'stop' }
  | { type: 'pause' | 'resume' | 'collect' | 'cancel-wait' | 'gallery' | 'dismiss' }
  | { type: 'theme'; theme: Theme };

/** What became of a request. `code` is a stable name, `message` is for the owner. */
export type CommandAnswer = { ok: boolean; code?: 'refused' | 'nothing_to_do' | 'failed' | 'not_connected' | 'not_installed'; message?: string };

/** `path` comes after the address of the profiles: empty, `?q=…`, `/7`, `/7/pause`
 * or `/7/skipped`. */
export type ProfileRequest = {
  method: 'GET' | 'POST' | 'PUT';
  path: string;
  body?: Record<string, unknown>;
};
/** Status 0 means that no answer came. */
export type ProfileAnswer = { status: number; body?: unknown };

export type Screen = 'collect' | 'captions' | 'profiles' | 'history' | 'settings';

/** How busy this computer is, as the engine measured it: shares from 0 to 1, bytes, and bytes
 * each second. What the system does not tell is left out. */
export type MachineReading = {
  cpu?: number;
  gpu?: number;
  memory?: { used: number; total: number };
  /** The disk with the data of the app. */
  disk?: { ssd?: boolean; free: number; total: number; read?: number; written?: number };
  network?: { received: number; sent: number };
};

export type Viewport = { x: number; y: number; width: number; height: number; visible: boolean };

export type Bridge = {
  /** Where the Instagram page may be drawn. */
  viewport(value: Viewport): Promise<boolean>;
  platform: 'mac' | 'windows' | 'linux';
  view(): Promise<AppView>;
  command(command: Command): Promise<void>;
  /** See and change the profiles of the server. */
  profiles(request: ProfileRequest): Promise<ProfileAnswer>;
  /** The photos to draw the line by, the highest score first. */
  trial(): Promise<readonly Judgement[]>;
  subscribe(listener: (view: AppView) => void): () => void;
  onScreen(listener: (screen: Screen) => void): () => void;
  /** Whether the window is on the desktop. Without that nothing has to move. */
  onSeen(listener: (seen: boolean) => void): () => void;
  onMachine(listener: (reading: MachineReading) => void): () => void;
};
