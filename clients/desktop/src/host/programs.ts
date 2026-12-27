// The names of our programs beside the app, in one place.
export const programNames = {
  engine: 'muselens-engine',
  processor: 'muselens-processor',
  /** Writes captions beside the app. Only macOS has it so far. */
  captions: 'muselens-captions',
} as const;
export type ProgramName = keyof typeof programNames;

export const macProgram = (name: ProgramName): string => programNames[name];
export const windowsProgram = (name: ProgramName): string => `${programNames[name]}.exe`;
