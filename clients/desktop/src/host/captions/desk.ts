// The caption computers. The program beside the app has its own settings file, and it
// is the one that asks the computers. The host changes that file and shows what came of it.
import { rmSync } from 'node:fs';
import { join } from 'node:path';
import type { AutoCaptionState, CaptionCommand, CommandReply } from '../base/contracts';
import { ClientFault, exact } from '../base/protocol';
import type { CaptionDesk, HostSystem } from '../base/system';
import type { CaptionPlace } from './computers';
import {
  autoCommand,
  captionHome,
  choiceCommand,
  chooseCaptions,
  configureAutomatic,
  discoverAutomatic,
  isNew,
  keepCaptions,
  readAutomatic,
} from './computers';

export function captionCommand(value: Record<string, unknown>): CaptionCommand | undefined {
  switch (value['type']) {
    case 'caption-status':
      exact(value, ['type']);
      return { type: 'caption-status' };
    case 'auto-captions':
      return autoCommand(value);
    case 'caption-choice':
      return choiceCommand(value);
    default:
      return undefined;
  }
}

/** The answer when the system did not take the program. */
export const CAPTIONS_NOT_KEPT = 'captions_setup_failed';

type Needs = Parameters<HostSystem['captionDesk']>[0];

export class CaptionComputers implements CaptionDesk {
  private saving = false;
  private closed = false;
  constructor(
    private readonly needs: Needs,
    private readonly place: CaptionPlace,
    /** Puts the program of this version into its folder. */
    private readonly renew: () => void,
  ) {
    if (this.read()) this.refresh();
  }
  refresh(): void {
    if (this.closed) return;
    const show = () => {
      if (this.closed) return;
      this.read();
      this.needs.changed();
    };
    void discoverAutomatic(this.place, true).then(show, show);
  }
  close(): void {
    this.closed = true;
  }
  async execute(command: CaptionCommand): Promise<CommandReply> {
    const { state, storage, changed } = this.needs;
    if (command.type === 'caption-status') {
      if (!this.read()) {
        delete state.automaticCaptions;
        await this.look();
      }
      changed();
      return { ok: true, message: '' };
    }
    if (this.saving) throw new ClientFault('busy');
    if (command.type === 'caption-choice') {
      chooseCaptions(this.place, command.choice);
      this.read();
      this.refresh();
      changed();
      return { ok: true, message: '' };
    }
    if (command.type !== 'auto-captions') throw new ClientFault('protocol');
    this.saving = true;
    try {
      const first = isNew(storage.root);
      if (first) await this.look();
      const reply = await configureAutomatic(this.place, command, state.captionHome?.archive);
      if (first && reply.ok && command.action === 'save') {
        const failed = await this.begin();
        if (failed) return { ok: false, message: failed };
      }
      state.testedModels = { origin: command.origin, names: reply.names };
      this.read();
      if (reply.ok) this.refresh();
      changed();
      return { ok: reply.ok, message: reply.message };
    } catch {
      return {
        ok: false,
        message:
          'Could not verify the endpoint, model, authentication or worker configuration. Selection unchanged.',
      };
    } finally {
      this.saving = false;
    }
  }
  /** Before the first setup: what is here for it. */
  private async look(): Promise<void> {
    const { state, storage, engine, chosen } = this.needs;
    delete state.captionHome;
    if (isNew(storage.root)) state.captionHome = await captionHome(storage.root, engine, chosen());
  }
  /** The first setup is done as a whole or not at all, so it can be tried again. */
  private async begin(): Promise<string | undefined> {
    const { state, storage, engine } = this.needs;
    const folder = join(storage.root, 'Captions');
    try {
      this.renew();
      await keepCaptions(storage.root, engine);
      return undefined;
    } catch (error) {
      console.error('The caption program was not set up', error);
      rmSync(join(folder, 'config.json'), { force: true });
      delete state.automaticCaptions;
      return CAPTIONS_NOT_KEPT;
    }
  }
  /** The settings as they are now. Unreadable ones leave on the screen what was there. */
  private read(): AutoCaptionState | undefined {
    const current = readAutomatic(this.place);
    if (current) {
      this.needs.state.automaticCaptions = current;
      delete this.needs.state.captionHome;
    }
    return current;
  }
}
