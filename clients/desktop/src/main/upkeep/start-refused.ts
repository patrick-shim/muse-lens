// Where the app cannot keep its data it does not start, before Chromium or the server learns of it.
// The rule is `refused` in `server/crates/core/src/computers/app_folder.rs`; `muselens app start` asks it too.
import { execFileSync } from 'node:child_process';
import { STARTS } from '../../../../../server/generated/situations';

/** Not started for a reason that the owner is told. */
export class StartRefused extends Error {
  override readonly name = 'StartRefused';
  constructor(
    readonly code: string,
    folder: string,
  ) {
    super(`${code}: ${folder}`);
  }
  /** Ends with a space, for what comes after it. */
  get why(): string {
    const said = STARTS[this.code];
    if (!said) return '';
    const can = (process.platform === 'win32' && said.onWindows) || said.youCan;
    return `${[`${said.title}.`, said.doing, can].filter(Boolean).join(' ')} `;
  }
}

/** The folder to use. Without one it is that of the installed app. */
export function checkFolder(engine: string, folder?: string): string {
  const said = execFileSync(engine, ['app-folder', 'check', ...(folder === undefined ? [] : [folder])], { encoding: 'utf8', windowsHide: true });
  const { refused, data } = JSON.parse(said) as { refused: string | null; data: string };
  if (refused) throw new StartRefused(refused, data);
  return data;
}
