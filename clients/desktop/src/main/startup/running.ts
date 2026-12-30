/** What runs. Each part is missing until the start has come to it. */
import { app } from 'electron';
import type { MenuAction } from '../../shared/presentation';
import type { Screen } from '../../shared/view';
import type { Own } from '../base/own';
import type { EngineBackend } from '../collecting/engine-backend';
import type { Control } from '../requests/control';
import type { Requests } from '../requests/requests';
import type { Updater } from '../upkeep/updater';
import type { AppWindow } from '../window/app-window';
import { Notices } from '../window/notices';
import type { Follower } from './follower';
import type { Trouble } from './trouble';

export class Running {
  updater: Updater | undefined;
  own: Own | undefined;
  window: AppWindow | undefined;
  engine: EngineBackend | undefined;
  requests: Requests | undefined;
  follower: Follower | undefined;
  control: Control | undefined;
  quitting = false;
  readonly notices: Notices;

  constructor(trouble: Trouble) {
    this.notices = new Notices(() => trouble.log, this.open);
  }

  readonly open = (screen?: Screen) => this.window?.open(screen);
  /** The connection file, once this computer is connected. */
  readonly enrolled = () => this.engine?.host?.controller.enrolled ?? null;

  /** What the owner chose in the menu bar or beside the clock. */
  readonly act = (action: MenuAction) => {
    if (action === 'open') this.open();
    else if (action === 'settings') this.open('settings');
    else if (action === 'quit') app.quit();
    // Collecting from the menu means every active profile.
    else if (action === 'collect') void this.engine?.collectAll((command) => this.requests!.command(command, 'menu'));
    else void this.requests?.command(action === 'server-screen' ? { type: action, screen: 'gallery' } : { type: action }, 'menu');
  };
}
