// The names of our programs beside the app, in one place.
export const programNames = {
  engine: 'muselens-engine',
  processor: 'muselens-processor',
  /** Writes captions beside the app. */
  captions: 'muselens-captions',
  /** The command line. */
  command: 'muselens',
} as const;
export type ProgramName = keyof typeof programNames;

export const macProgram = (name: ProgramName): string => programNames[name];
export const windowsProgram = (name: ProgramName): string => `${programNames[name]}.exe`;
