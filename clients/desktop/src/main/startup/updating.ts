/** What the updates need to know of the app, and what they tell its owner. */
import { app, powerMonitor } from 'electron';
import { dirname } from 'node:path';
import { isActive } from '../../host/base/run-presentation';
import { CLIENT_BUILD } from '../../shared/release';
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
    leaves: (version) => notify(`${version} 버전으로 바꾸고 있습니다`, '앱이 잠시 닫혔다가 1분쯤 뒤에 스스로 다시 열립니다. 직접 켜지 않으셔도 됩니다.'),
    asks: (version) => notify(`새 버전 ${version}이 있습니다`, '이번 버전은 직접 누르셔야 바뀝니다. 설정의 업데이트를 열어 주세요.', 'settings'),
    gaveUp: (version, why) => notify(`새 버전 ${version}으로 바꾸지 못했습니다`, `${why} 지금 버전은 그대로 잘 동작합니다.`, 'settings'),
    log: (level, fields) => log.write(level, fields),
    quit: () => app.quit(),
    changed: () => running.engine?.changed(),
  });
}
