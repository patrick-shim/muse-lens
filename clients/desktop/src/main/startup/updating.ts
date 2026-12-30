/** What the updates need to know of the app, and what they tell its owner. */
import { app, powerMonitor } from 'electron';
import { dirname } from 'node:path';
import { isActive } from '../../host/base/run-presentation';
import { CLIENT_BUILD } from '../../shared/release';
import { say } from '../../shared/words/say';
import type { Log } from '../logs/log';
import { Updater } from '../upkeep/updater';
import { ENGINE } from './program';
import type { Running } from './running';

/** How long the owner has to be away from the computer to count as gone. */
const AWAY_SECONDS = 5 * 60;

/** Also in another program: the window closes and comes back. A trial of the line waits for
 * the owner, and would be lost. */
function inUse({ engine, window }: Running) {
  return powerMonitor.getSystemIdleTime() < AWAY_SECONDS || engine?.view().trial?.state === 'looking' || engine?.view().engine.byHand !== undefined || !!window?.serverInUse;
}

export function createUpdater(running: Running, data: string, log: Log) {
  const controller = () => running.engine?.host?.controller;
  const notify = running.notices.notify.bind(running.notices);
  return new Updater({
    engine: ENGINE,
    app: process.platform === 'win32' ? dirname(process.execPath) : dirname(dirname(process.resourcesPath)),
    data,
    build: CLIENT_BUILD,
    enrolled: running.enrolled,
    work: () => {
      const run = controller()?.state.run;
      return run && isActive(run) ? 'run' : 'none';
    },
    makeWay: () => controller()?.makeWay(),
    inUse: () => inUse(running),
    visible: () => !!running.window?.visible,
    startsAway: () => running.engine?.view().settings.startMinimized ?? true,
    leaves: (version) => notify(say('The app is changing to version {version}', { version }), say('The app closes and opens again by itself in about a minute. You do not need to open it.')),
    asks: (version) => notify(say('There is a new version, {version}', { version }), say('This version is installed only when you press for it. Open the updates in the settings.'), 'settings'),
    gaveUp: (version, why) => notify(say('The app could not change to version {version}', { version }), say('{why} The current version works as before.', { why }), 'settings'),
    log: (level, fields) => log.write(level, fields),
    quit: () => app.quit(),
    changed: () => running.engine?.changed(),
  });
}
