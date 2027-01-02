// What the screens, the tray and the notifications show, and what the owner can ask for.
// `EngineBackend` produces this. The screens know nothing else.
import type { Chosen, ComputerOrder, Every, HoursChange, HoursState, LastOrder, PartHealth, PhotoChoice, Problem, Profile, Speed, SpeedState } from '../../../../server/generated/web-v1';
import type { Situation } from '../../../../ui/src/words/words';
import type { Language } from '../../../../ui/src/words/language';

export type RunState = 'idle' | 'working' | 'paused' | 'waiting' | 'needs_you' | 'done';

export type Run = {
  state: RunState;
  /** It stands only because the app was closed in the middle of it, and not because its owner paused it. */
  closed?: true;
  /** Why it waits or stands still. */
  situation?: Situation;
  /** When it continues by itself, in epoch milliseconds. */
  until?: number;
  /** The account still rests until then, so that work which goes on or has just begun starts with that rest. */
  restsUntil?: number;
  /** It waits for something that came in between, and tries again by itself then. Not told where that is soon. */
  triesAt?: number;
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
  /** At `until` only the list of the posts goes on. The posts and photos follow later. */
  lists?: { postsFrom?: number };
  /** The posts of the last 24 hours, once they are as many as a day may have. */
  day?: { opened: number; most: number };
  /** The collecting hours are still open, but nothing more begins in them. */
  closing?: true;
  /** Before a start: from when the list is read, if not at once, and from when the photos come. */
  begins?: { listsFrom?: number; postsFrom: number; rests?: true };
  /** Instagram asks for something on this other site. `opens` is whether the page can show it once it is lent. */
  elsewhere?: { site: string; opens: boolean };
  /** What Instagram answered, while its refusal is why the work rests or stands still. */
  refusal?: RefusalView;
  /** When the posts that are known now will be done, at the speed of this run with its rests. */
  finish?: number;
};

/** A file of the app that could not be read when it started. */
export type UnreadFile = {
  /** A name in `UNREAD`: which one, and what the app started from. */
  name: string;
  at: number;
  /** Under which name it was put aside in the folder of the app. */
  aside?: string;
};

export type RefusalView = {
  at: number;
  /** A page and a photo were answered with 429. A notice is all that a page showed. */
  source: 'page' | 'photo' | 'notice';
  /** Long ago. Now the app rests for its own limits. */
  over?: boolean;
  /** The words of the answer, when there were any. */
  said?: string;
  /** The time that Instagram named itself. */
  retryAfter?: number;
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

/** `list`: the app rests from the list of the profile, which has limits of its own, and not from its posts.
 * `turn`: another computer had the post that this one waited for. */
export type Pause = { situation: 'pace' | 'rest' | 'too_many_requests'; from: number; until: number; list?: true; turn?: true };

export type Theme = 'system' | 'light' | 'dark';

/** What a server may be able to do that one from before could not: `core/src/base/features.rs`. */
export type Feature = 'name_computer' | 'leave_server' | 'say_state' | 'order_computer' | 'ask_rota';

export type AppView = {
  version: string;
  build: number;
  /** When this app was made. */
  made: number;
  /** What is new in this version, for the owner. */
  notes: readonly string[];
  /** What the connected server calls itself. */
  serverVersion?: string;
  serverBuild?: number;
  /** When that server was made. One that is older than 0.00.25 does not tell it. */
  serverMade?: number;
  /** The version of the database behind it. */
  databaseVersion?: number;
  /** What that server can do beside what every one can. */
  serverCan?: readonly Feature[];
  serverReachable: boolean;
  /** The versions of this app and the server do not fit. With `server_behind` they still collect together. */
  mismatch?: 'update_required' | 'server_too_old' | 'server_behind';
  run: Run;
  /** New photos of this run that are on the NAS. */
  saved: number;
  settings: {
    theme: Theme;
    language: Language;
    /** The app starts with the computer and goes on with the work that was going on. */
    autoResume: boolean;
    /** A notification when a long collection has ended. */
    notify: boolean;
    /** The band below the menu that tells how busy the computer is. */
    ticker: boolean;
    /** The app starts without its window coming up. */
    startMinimized: boolean;
    /** After so many minutes without use the window is minimized. 0 is never. */
    autoMinimize: Minutes;
    /** Every step of a collection is written down, to look for the cause of a problem. */
    detailedTracing: boolean;
  };
  /** What goes into the log of the server. */
  logs?: { on: boolean; level: LogLevel; keep_mb: number; state: 'waiting' | 'sent' | 'no_answer' | 'busy' | 'old_server'; waiting_bytes: number; lost: number; /** Lines that the server did not take since the app started. */ refused: number; /** The central log has them, so the details stay there alone. */ arrives: boolean };
  history: { at: number; tone: 'ok' | 'warn' | 'bad'; text: string }[];
  engine: EngineView;
  /** Which photos are saved. Left out with a server from before this. */
  choice?: ChoiceView;
  /** How the server does. Left out until it was asked, and with a server from before this. */
  health?: HealthView;
  /** How fast is collected. Left out with a server from before this. */
  speed?: SpeedView;
  /** Which profiles each computer collects from by itself. Without it the server does not know such a thing, or was not asked yet. */
  schedule?: ScheduleView;
  /** The photos that were judged last to draw the line by. */
  trial?: TrialView;
  /** How many photos were not saved lately because nobody was seen in them. */
  dropped?: number;
  /** Whether a login of Instagram is kept here. Left out until it was looked up. */
  signedIn?: boolean;
  /**
   * The profiles of the server that were not removed, the highest priority first. Left out
   * until they were read, and with a server from before this.
   */
  directory?: readonly Profile[];
  /** What each connected computer does, this one first. Left out until it was asked, and with a server from before this. */
  computers?: readonly ComputerView[];
  /** A photo of each profile that has one on this computer, by the name of the account. */
  faces?: Readonly<Record<string, string>>;
  update?: UpdateView;
  /** How the last updates of this app ended, the newest first. Left out before the first one. */
  updates?: readonly UpdateEnd[];
  /** A short answer to the last request, when there is something to say. */
  said?: string;
  /** A setting that was changed just now, and what takes it back. `said` has the same words. `done`: what to say then, unless all is as before. */
  undo?: { words: string; command: Command; done?: string };
  /** Until the owner has seen it. */
  unread?: UnreadFile[];
};

/**
 * How the parts of the server do. One that cannot be known now is not among them: without the
 * server nobody knows of its database.
 */
export type HealthView = {
  /** When the server told it last. */
  at?: number;
  /** Why it cannot tell it now. */
  trouble?: 'network' | 'server_away' | 'server_starting' | 'database_away' | 'engine_silent';
  parts: readonly PartHealth[];
  problems: readonly Problem[];
};

/** One of the connected computers beside the others. */
export type ComputerView = {
  id: string;
  name: string;
  /** This computer itself. What it does now is known here, and not only from the server. */
  own: boolean;
  /** `away`: its app is closed. `unknown`: nobody tells what it does now. */
  state: 'working' | 'resting' | 'stopped' | 'saving' | 'needs_you' | 'idle' | 'away' | 'unknown';
  /** The same in words, with the time when one is known. */
  words: string;
  /** What it collects, or collected last and has not finished. */
  profile?: string;
  folder?: string;
  face?: string;
  /** Posts that are done. */
  done?: number;
  /** Left out while it is not known. */
  total?: number;
  /** When it was heard of last, in epoch milliseconds. */
  seen?: number;
  /** What it can be asked to do from here just now. */
  takes?: readonly ComputerOrder[];
  /** What it was asked to do last, from wherever, for some minutes. */
  ordered?: LastOrder;
};

/** As the server tells it. Its clock counts for all of the times. */
export type ScheduleView = Omit<Chosen, 'elsewhere'> & {
  /** Being saved on the server. */
  busy: boolean;
  /** The owner paused: a turn that comes does not begin before the owner has something collected. */
  paused?: true;
};

/** The server holds it for all computers, from their next step on Instagram. */
export type SpeedView = Omit<SpeedState, 'offers'> & {
  /** Being changed on the server. */
  busy: boolean;
  offers: readonly SpeedState['offers'][number][];
};
export type { HoursState };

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
/** A photo that was not saved because nobody was seen in it, and when that was. `asked`: the
 * owner wants it, and the next collection saves it. */
export type DroppedPhoto = Judgement & { profile: string; post: string; slide: number; at: number; asked: boolean };

/** Whether this app is the newest. Left out for a copy that takes no updates or is not connected. */
export type UpdateView = {
  state: 'unknown' | 'latest' | 'fetching' | 'ready' | 'installing' | 'failed';
  /** The newer version, once there is one. */
  version?: string;
  title: string;
  text: string;
  /** Whether the owner can have it at once. */
  now: boolean;
  /** Whether the owner can have the server asked for a new version at once. */
  look: boolean;
};
/** One update that is over. */
export type UpdateEnd = { worked: boolean; at: number; title: string; text: string };

export type Missed = { name: string; situation: Situation };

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
  /** Of the last collection of all: profiles that it could not collect from. */
  missed?: Missed[];
  /** All profiles were asked for, and those with stopped work go on first: so many follow before the others. */
  inTurn?: number;
  /** Several were chosen: whose turn it is, or was last, out of how many, and whether all had theirs. */
  chosen?: { at: number; all: number; over: boolean; names: readonly string[]; /** With the present one. */ left: readonly string[]; missed: readonly string[]; /** Who went to the end of those that are left last: so many posts were collected, and so many wait for its next turn. */ later?: { name: string; posts: number; left: number } };
  /** The server drew these profiles for this computer: those that are still to come, and the place of the present one. */
  drawn?: { names: readonly string[]; left: readonly string[]; at: number };
  /** Why the server could not be asked, while `connection` is a problem. */
  trouble?: Situation;
  joining: Joining;
  /**
   * The page of Instagram is no browser. It is only there to watch the work, and to sign in
   * or answer a question of Instagram when that is needed.
   */
  instagram: 'away' | 'watch' | 'needed';
  /** The owner asked for the page: `soon` while the work still lets go of it, then `open`. */
  byHand?: 'soon' | 'open' | undefined;
  /** Work goes on by itself once the owner gives the page back. */
  afterHand?: boolean;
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
  /** Beside either of them. Left out without one. */
  captionOffers?: CaptionOffer[];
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
  /** Posts that this visit left for the next turn of the profile. Left out without any. */
  nextTurn?: number;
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
  /** How far the stopped work got, in posts. The total is 0 while it is not known. */
  reached?: { done: number; total: number };
  /** The last photos that this computer saved of it. */
  last?: { at: number; saved: number };
};

export type PhotoStage = 'download' | 'person' | 'compare' | 'nas' | 'caption';
/** Left, top, width and height as shares of the photo. */
export type Outline = readonly [number, number, number, number];
export type PhotoStep = 'downloading' | 'person' | 'comparing' | 'sending' | 'sent' | 'kept' | 'no_person';

/** A photo that is on the NAS. `text` is its caption, once there is one. */
/** A photo on the NAS. Only `done` has its caption, and where nothing writes captions none has one. */
export type FinishedPhoto = {
  id: string;
  src: string;
  slide: number;
  state: 'done' | 'writing' | 'waiting';
  savedAt?: number;
  posted?: number;
  person?: number;
  text?: string;
  computer?: string;
  seconds?: number;
};

export type PhotosView = {
  /** The last ones that were saved: a few that still wait for a caption come before the others. */
  finished: FinishedPhoto[];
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
  /** It could write, but others are faster and go first. */
  slow?: true;
};
/** What the first setup found. Only `ready` can start with one press. */
export type CaptionSetup = {
  state: 'ready' | 'captions_no_ollama' | 'captions_no_model' | 'captions_no_server' | 'files_unreadable';
  /** Models of this computer that can see, the best one for it first. */
  models: string[];
};
/** A computer that is in the setting on the server and not used here yet. */
export type CaptionOffer = {
  /** Empty: nobody named it. */
  name: string;
  address: string;
  model: string;
  /** Used here already, with another model. */
  changed: boolean;
};
export type CaptionMode = 'auto' | 'own' | 'chosen';
/** The computer that writes captions now, or is the next one to. */
export type CaptionUse = {
  /** `none`: no computer can write. The one that should is named then. */
  state: 'writing' | 'next' | 'resting' | 'checking' | 'no_server' | 'not_started' | 'none';
  tone: 'ok' | 'warn' | 'off';
  text: string;
  computer: string;
  model: string;
  /** Why the one that should go first does not write. */
  why?: string;
};
export type CaptionsView = {
  use?: CaptionUse;
  computers: CaptionComputer[];
  /** Who may write. Left out where the host decides it alone. */
  mode: CaptionMode;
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
  /** Captions wait, and the program that writes them does not start or gets nothing from the server: which it is. */
  halted: false | 'captions_not_started' | 'captions_no_server' | 'server_unread';
  /** Seconds for one photo above which another computer goes first. */
  limit: number | null;
  /** Nothing can be changed just now. */
  locked: boolean;
};

export type Command =
  | { type: 'select-profile'; name: string }
  /** Puts the present work aside, however far it is, and collects from this one. */
  | { type: 'switch-profile'; name: string }
  /** From these one after the other, and from nobody else. `switch`: the present work is put aside for it. */
  | { type: 'collect-chosen'; names: string[]; switch?: true }
  /** Of those that were chosen and are to come only these are, in this order. The present one goes on unless it is taken out. `was`: those that were left when the owner began to change them. */
  | { type: 'change-chosen'; names: string[]; was: string[] }
  | { type: 'all-profiles' | 'retry' | 'check-connection' }
  /** `confirmed` when the owner agreed on the command line, so no window asks. */
  | { type: 'switch-account'; confirmed?: true }
  /** The first setup with a model of this computer. Without a name the best one is taken. */
  | { type: 'caption-setup'; model?: string }
  | { type: 'caption-save'; slot: number; address: string; model: string }
  | { type: 'caption-remove'; slot: number }
  /** Uses a computer that is only offered, with the model that was shown, which lets photos go there. */
  | { type: 'caption-accept'; address: string; model: string }
  /** No longer offers it. */
  | { type: 'caption-decline'; address: string }
  | { type: 'caption-limit'; seconds: number | null }
  | { type: 'caption-check' }
  | { type: 'caption-choice'; mode: CaptionMode; order: number[] }
  /** Tries these photos again, or with null all that were given up. */
  | { type: 'caption-retry'; photos: number[] | null }
  | { type: 'caption-name'; address: string; name: string }
  /** With `from`, any trace counts from this score on. Without it the line stays where it is. */
  | { type: 'photo-choice'; choice: PhotoChoice; from?: number }
  | { type: 'speed'; speed: Speed }
  /** In which hours of the day is collected, for all computers. */
  | ({ type: 'hours' } & HoursChange)
  /** Sets the hours aside until they begin again, until a time, or no longer. */
  | { type: 'free'; until: 'once' | 'end' | number }
  /** This computer begins its day now, and not at its own time. Today only, and never at night. */
  | { type: 'begin-now' }
  /** Until this time the posts of 24 hours are not limited. */
  | { type: 'day-limit'; until: 'end' | number }
  /** The posts and lists of a day are counted from nothing again. Nothing else changes. */
  | { type: 'count-anew' }
  /** One set of this computer has these from now on, and is gone without any. `set` is its number, one that is not there yet for a new one, and the first when left out. `take`: those of them that move here from another set, or that another computer collects from now. */
  | { type: 'schedule'; names: string[]; every: Every; set?: number; take?: string[]; /** Whose set it is, if not of this computer. */ computer?: string; /** As the owner saw it. Refused when it is another one by now. */ was?: { names: string[]; every: Every } }
  /** A set of another computer that is `away` comes to this one as it is with `take`, and ends without. */
  | { type: 'schedule-left'; computer: string; set: number; take: boolean }
  /** Judges so many photos of the server, to draw the line by. */
  | { type: 'photo-trial'; count: number }
  | { type: 'photo-trial-stop' }
  | { type: 'auto-resume' | 'notify' | 'ticker' | 'start-minimized' | 'detailed-tracing'; on: boolean }
  | { type: 'auto-minimize'; minutes: Minutes }
  /** What is left out stays as it is. */
  | { type: 'log-sending'; on?: boolean; level?: LogLevel; keep_mb?: KeepMb }
  /** Looks at everything once and shows the file with what it found, for whoever looks for a problem. */
  | { type: 'report' }
  | { type: 'update-now' | 'update-look' }
  | { type: 'caption-refresh' }
  /** `code` is the address of the server, or a code that was made there. */
  | { type: 'enroll'; code: string; computer: string }
  /** Waits no longer for the owner to accept this computer. */
  | { type: 'enroll-stop' }
  /** What the server and the other computers call this one. */
  | { type: 'computer-name'; name: string }
  /** Another connected computer does it as if somebody pressed it there. */
  | { type: 'order-computer'; computer: string; order: ComputerOrder }
  /** The server takes this computer no longer, until its owner accepts it again. */
  | { type: 'disconnect' }
  /** Pauses and puts the work aside, so another profile can be chosen. */
  | { type: 'stop' }
  /** The owner knows which files could not be read. */
  | { type: 'files-seen' }
  /** Lends the page of Instagram to the owner, and takes it back. */
  | { type: 'open-instagram' | 'close-instagram' }
  | { type: 'pause' | 'resume' | 'collect' | 'cancel-wait' | 'dismiss' }
  /** Opens a screen of the server in a window of its own. */
  | { type: 'server-screen'; screen: ServerScreen }
  | { type: 'theme'; theme: Theme }
  | { type: 'language'; language: Language };

/** Connecting this computer to a server. */
export interface Joining {
  /** There is no connection yet, or the server took this computer out. */
  needed: boolean;
  busy: boolean;
  /** The name of this computer, as a suggestion. */
  computer: string;
  /** The server it is connected to now. */
  server: string;
  /** The number that the owner compares with the one on the server, while this computer waits. */
  digits?: string;
  /** The request is taken back, which takes a moment. */
  givingUp?: boolean;
  /** The last request found the server of before at another address. */
  moved?: true;
  /** Why the last request came to nothing, also while a connection of before still stands. */
  problem?: string;
}

/** So many profiles can be chosen to be collected from in turn. */
export { MOST_CHOSEN, MOST_SETS } from '../../../../ui/src/words/situations';
/** How long a window may stand unused. */
export const MINUTES = [0, 1, 3, 5] as const;
export type Minutes = (typeof MINUTES)[number];
/** Which lines go to the server, and how many megabytes of them may wait here for it. */
export const LOG_LEVELS = ['debug', 'info', 'warn', 'error'] as const;
export type LogLevel = (typeof LOG_LEVELS)[number];
export const KEEP_MB = [10, 20, 50, 100] as const;
export type KeepMb = (typeof KEEP_MB)[number];

/** What became of a request. `code` is a stable name, `message` is for the owner. */
export type CommandAnswer = { ok: boolean; code?: 'refused' | 'nothing_to_do' | 'failed' | 'not_connected' | 'not_installed'; message?: string };

/** `path` comes after the address of the profiles: empty, `?q=…`, `/7`, `/7/pause`
 * or `/7/skipped`. */
export type ProfileRequest = {
  method: 'GET' | 'POST' | 'PUT';
  path: string;
  body?: Record<string, unknown>;
};
/** Status 0 means that no answer came: from the server, or with the code `engine_silent` from this app. */
export type ProfileAnswer = { status: number; body?: unknown };

/** The screens of the server: `SCREENS` in `server/web/src/main.tsx`. */
export const SERVER_SCREENS = ['progress', 'gallery', 'cleanup', 'profiles', 'computers', 'settings'] as const;
export type ServerScreen = (typeof SERVER_SCREENS)[number];

export type Screen = 'collect' | 'captions' | 'profiles' | 'health' | 'history' | 'settings';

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

/** The part of the place of the page that is in sight, and how high all of it is. */
export type Viewport = { x: number; y: number; width: number; height: number; visible: boolean; whole: number };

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
  /** The photos that were not saved lately because nobody was seen in them, in the same order. */
  dropped(): Promise<readonly DroppedPhoto[]>;
  subscribe(listener: (view: AppView) => void): () => void;
  onScreen(listener: (screen: Screen) => void): () => void;
  /** Whether the window is on the desktop. Without that nothing has to move. */
  onSeen(listener: (seen: boolean) => void): () => void;
  /** A picture of the page that the app works in, for the place of the page. Null when it has gone. */
  onPage(listener: (picture: Uint8Array<ArrayBuffer> | null) => void): () => void;
  onMachine(listener: (reading: MachineReading) => void): () => void;
};
