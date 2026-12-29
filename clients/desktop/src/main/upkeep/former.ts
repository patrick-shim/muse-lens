// Versions before 0.00.13 kept the login and settings in a folder under the name of the
// earlier app. The engine moves it, see `engine/src/upkeep/former/mod.rs`. Here is only when. It all
// goes when no computer has such a version any more.
import { execFile, execFileSync } from 'node:child_process';
import { FOLDERS } from '../../../../../server/generated/situations';

export type FolderState = keyof typeof FOLDERS;
type Look = { data: string; due: boolean; moves: boolean; waits?: 'update' | 'running'; both: boolean };
type Moved = { data: string; moved: [from: string, to: string][]; problem?: string; why?: string };
export type AppFolder = {
  /** The folder to use until the app is started the next time. */
  data: string;
  moved: Moved['moved'];
  state?: FolderState;
  why?: string;
};

const ask = (engine: string, ...words: string[]) =>
  JSON.parse(execFileSync(engine, ['app-folder', ...words], { encoding: 'utf8', windowsHide: true })) as unknown;

/**
 * To be called before anything opens the folder. `copy` keeps the data as it is for a way back,
 * and without that copy nothing moves.
 */
export function appFolder(engine: string, copy: (data: string) => void): AppFolder {
  const look = ask(engine) as Look;
  const stays = (state?: FolderState, why?: string): AppFolder => ({ data: look.data, moved: [], ...(state && { state }), ...(why && { why }) });
  if (!look.due) return stays(look.waits ?? (look.both ? 'both' : undefined));
  try {
    // The rest of a move that was cut off needs none.
    if (look.moves) copy(look.data);
  } catch (error: unknown) {
    // Another start may have moved it in the meantime.
    return { ...stays('kept', String(error)), data: (ask(engine) as Look).data };
  }
  const { data, moved, problem, why } = ask(engine, 'move') as Moved;
  const state = (): FolderState | undefined => {
    if (!problem) return moved.length ? 'moved' : look.both ? 'both' : undefined;
    if (problem === 'captions_left') return problem;
    // Where the data is says whether it came along.
    return problem === 'beside' || data !== look.data ? 'remains' : 'kept';
  };
  const became = state();
  return { data, moved, ...(became && { state: became }), ...(why && { why }) };
}

/** What the owner is told at the start. The rest is for the log and `muselens app folder`. */
export function folderNews({ state }: AppFolder): string | undefined {
  if (!state || !['moved', 'kept', 'captions_left', 'remains'].includes(state)) return undefined;
  const { title, doing, youCan } = FOLDERS[state];
  return [`${title}.`, doing, youCan].filter(Boolean).join(' ');
}

/**
 * A folder that waited for the end of an update moves at the next start. This is the start: once,
 * when the update is decided and nobody notices. Gives back how to stop waiting.
 */
export function moveLater(engine: string, folder: AppFolder, quiet: () => boolean, again: () => void, every = 60_000): () => void {
  if (folder.state !== 'update') return () => undefined;
  let asking = false;
  let over = false;
  const stop = () => {
    over = true;
    clearInterval(timer);
  };
  const timer = setInterval(() => {
    // An answer can take longer than the time between two questions.
    if (asking || !quiet()) return;
    asking = true;
    execFile(engine, ['app-folder'], { encoding: 'utf8', windowsHide: true }, (error, said) => {
      asking = false;
      if (over) return;
      if (error) return console.error(error);
      // Only this app itself can still be in the way.
      if ((JSON.parse(said) as Look).waits === 'update' || !quiet()) return;
      stop();
      again();
    });
  }, every);
  timer.unref();
  return stop;
}

/** Once this version works, what only the versions before needed goes. `keys` when the login no longer needs the old one. */
export function forgetFormer(engine: string, keys: boolean): Promise<string[]> {
  return new Promise((done) =>
    execFile(engine, ['app-folder', 'forget', ...(keys ? ['keys'] : [])], { encoding: 'utf8', windowsHide: true }, (error, said) => {
      if (error) console.error(error);
      done(error ? [] : (JSON.parse(said) as string[]));
    }),
  );
}
