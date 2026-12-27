// The caption computers on Windows. The engine asks them, and the host keeps the settings.
import { join } from 'node:path';
import type { AutomaticCaptionSettings, CaptionCommand, CommandReply } from '../contracts';
import { ClientFault, exact, integer, safeText } from '../protocol';
import type { CaptionDesk, HostSystem } from '../system';
import { defaultRouting, discoverRoutes, lookupModel, routingSettings } from './caption-routing';

export function captionCommand(value: Record<string, unknown>): CaptionCommand | undefined {
  switch (value['type']) {
    case 'caption-recheck':
      exact(value, ['type']);
      return { type: 'caption-recheck' };
    case 'caption-routing':
      exact(value, ['type', 'settings']);
      return { type: 'caption-routing', settings: routingSettings(value['settings']) };
    case 'caption-model': {
      exact(value, ['type', 'id', 'origin', 'model']);
      const { id } = value;
      if (!integer(id, 2)) throw new ClientFault('configuration');
      return {
        type: 'caption-model',
        id,
        origin: safeText(value['origin'], 2048),
        model: safeText(value['model'], 128),
      };
    }
    default:
      return undefined;
  }
}

type Needs = Parameters<HostSystem['captionDesk']>[0];

export class WindowsCaptionDesk implements CaptionDesk {
  private readonly file: string;
  /** The owner has saved nothing yet. What the host begins with is not written down for them. */
  private fresh = false;
  private closed = false;
  private check: Promise<boolean> | null = null;
  constructor(private readonly needs: Needs) {
    const { storage, state, trial } = needs;
    this.file = join(storage.operations, 'caption-destinations.json');
    try {
      const saved = storage.files.read(this.file);
      this.fresh = saved === null;
      state.automaticCaptions = saved === null ? defaultRouting(!trial) : routingSettings(saved);
    } catch {
      // Unreadable or invalid settings never restore a transfer grant.
      state.automaticCaptions = defaultRouting(false);
    }
    this.refresh();
  }
  refresh(): void {
    void this.look();
  }
  close(): void {
    this.closed = true;
  }
  async execute(command: CaptionCommand): Promise<CommandReply> {
    const { state, storage, changed } = this.needs;
    switch (command.type) {
      case 'caption-model':
        state.captionModelLookup = {
          id: command.id,
          origin: command.origin,
          model: command.model,
          digest: await lookupModel(this.needs.engine, command.origin, command.model),
        };
        changed();
        return {
          ok: true,
          message: 'Exact model found. Review the destination and approve transfer before saving.',
        };
      case 'caption-recheck':
        return {
          ok: await this.look(),
          message: state.captionPlanMessage ?? 'Enable automatic selection first',
        };
      case 'caption-routing': {
        // A look at the old list can take longer than a minute. The change waits for it.
        while (this.check) await this.check;
        const previous = this.settings;
        const fresh = this.fresh;
        this.fresh = false;
        state.automaticCaptions = command.settings;
        delete state.captionPlan;
        if (command.settings.enabled && !(await this.look())) {
          this.fresh = fresh;
          state.automaticCaptions = previous;
          changed();
          return {
            ok: false,
            message:
              state.captionPlanMessage ?? 'No eligible devices; saved destinations preserved',
          };
        }
        storage.files.write(this.file, command.settings);
        changed();
        return { ok: true, message: 'Automatic caption settings saved' };
      }
      default:
        throw new ClientFault('protocol');
    }
  }
  private get settings(): AutomaticCaptionSettings {
    return this.needs.state.automaticCaptions as AutomaticCaptionSettings;
  }
  /** Asks the approved computers. True when one of them can write. */
  private look(): Promise<boolean> {
    if (this.closed) return Promise.resolve(false);
    if (this.check) return this.check;
    const { state, storage, engine, changed } = this.needs;
    const settings = this.settings;
    if (!settings.enabled || !settings.targets.some((target) => target.approved))
      return Promise.resolve(false);
    state.captionPlanMessage = 'Checking approved Ollama devices…';
    changed();
    this.check = discoverRoutes(engine, storage.operations, settings)
      .then((plan) => {
        if (this.closed || this.settings !== settings) return false;
        for (const target of plan.targets) {
          const saved = settings.targets[target.id];
          if (saved && !saved.digest && target.digest) saved.digest = target.digest;
        }
        if (!this.fresh && plan.order.length) storage.files.write(this.file, settings);
        state.captionPlan = { order: plan.order, observations: plan.observations };
        state.captionPlanMessage = plan.order.length
          ? 'Eligible devices in order: ' + plan.order.map((id) => id + 1).join(' → ')
          : 'No eligible device. Check approvals, model digest, acceleration and connection.';
        return plan.order.length > 0;
      })
      .catch(() => {
        if (this.closed || this.settings !== settings) return false;
        state.captionPlan = { order: [], observations: [] };
        state.captionPlanMessage =
          'Cannot check caption devices. Recovery is preserved; recheck in Settings.';
        return false;
      })
      .finally(() => {
        this.check = null;
        changed();
      });
    return this.check;
  }
}
