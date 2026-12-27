// The caption computers on macOS. The program beside the app has its own settings file, and it
// is the one that asks the computers. The host changes that file and shows what came of it.
import type { AutoCaptionState, CaptionCommand, CommandReply } from '../contracts';
import { ClientFault, exact } from '../protocol';
import type { CaptionDesk, HostSystem } from '../system';
import { autoCommand, choiceCommand, chooseCaptions, configureAutomatic, discoverAutomatic, readAutomatic } from './automatic';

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

type Needs = Parameters<HostSystem['captionDesk']>[0];

export class MacCaptionDesk implements CaptionDesk {
  private saving = false;
  private closed = false;
  constructor(private readonly needs: Needs) {
    if (this.read()) this.refresh();
  }
  refresh(): void {
    if (this.closed) return;
    const show = () => {
      if (this.closed) return;
      this.read();
      this.needs.changed();
    };
    void discoverAutomatic(this.needs.storage.root, true).then(show, show);
  }
  close(): void {
    this.closed = true;
  }
  async execute(command: CaptionCommand): Promise<CommandReply> {
    const { state, storage, changed } = this.needs;
    if (command.type === 'caption-status') {
      if (!this.read()) delete state.automaticCaptions;
      changed();
      return { ok: true, message: '' };
    }
    if (this.saving) throw new ClientFault('busy');
    if (command.type === 'caption-choice') {
      chooseCaptions(storage.root, command.choice);
      this.read();
      this.refresh();
      changed();
      return { ok: true, message: '' };
    }
    if (command.type !== 'auto-captions') throw new ClientFault('protocol');
    this.saving = true;
    try {
      const reply = await configureAutomatic(storage.root, command);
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
  /** The settings as they are now. Unreadable ones leave on the screen what was there. */
  private read(): AutoCaptionState | undefined {
    const current = readAutomatic(this.needs.storage.root);
    if (current) this.needs.state.automaticCaptions = current;
    return current;
  }
}
