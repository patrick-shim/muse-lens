// What macOS and Windows do in their own way. The host asks for it here, and everything else
// in this folder is the same program on both. `mac/` and `windows/` hold the two answers.
import type { CaptionCommand, CaptionState, CommandReply } from './contracts';
import type { ProgramName } from './programs';
import type { Storage } from './storage';
import type { CaptionProgram } from './types';

/** Files that only the owner of the computer can reach. Each call checks that they still are. */
export interface PrivateFiles {
  directory(path: string, create?: boolean): void;
  check(path: string): void;
  /** Null when there is no such file yet. */
  read(path: string, maximum?: number): unknown | null;
  /** All of the file or nothing, also when the power goes. */
  write(path: string, value: unknown, maximum?: number): void;
}

/** One step to end the engine: a signal, or the word for it on its input. */
export interface Ending {
  after: number;
  by: NodeJS.Signals | 'word';
}

/** How the programs beside the app are started and ended. */
export interface Programs {
  environment(): NodeJS.ProcessEnv;
  /** From the polite request to the end that nothing resists. */
  readonly endings: readonly Ending[];
  /** Paths of this system in a message, which never leave the computer. */
  readonly localPaths: RegExp;
}

/** The computers that write captions. Collecting never waits for them. */
export interface CaptionDesk {
  execute(command: CaptionCommand): Promise<CommandReply>;
  /** Looks for the computers again. That is only shown. */
  refresh(): void;
  close(): void;
}

export interface HostSystem {
  readonly name: 'mac' | 'windows';
  readonly files: PrivateFiles;
  readonly programs: Programs;
  /** The file name of one of our programs. */
  program(name: ProgramName): string;
  /** Before the first private file is touched. */
  begin(helpers: string): void;
  /** Settings that a version before Electron left somewhere else. */
  earlierSettings(): Record<string, unknown>;
  /** A request about caption computers that only this system knows, checked, or nothing. */
  captionCommand(value: Record<string, unknown>): CaptionCommand | undefined;
  /** Writes what it knows into `state` and calls `changed`. `trial` is the folder of a test. */
  captionDesk(needs: { storage: Storage; engine: string; state: CaptionState; changed(): void; trial: boolean }): CaptionDesk;
  /** The program beside the app that writes captions, where there is one. */
  captionProgram?(storage: Storage, helpers: string): CaptionProgram;
}
