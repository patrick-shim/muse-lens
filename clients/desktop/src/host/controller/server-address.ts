/** The server that this computer is connected to, from the file the engine wrote then. */
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import type { DesktopState } from '../base/contracts';
import { ClientFault } from '../base/protocol';

export function serverAddress(bootstrap: string): URL {
  const [, address] = /^\s*api_url\s*=\s*"([^"\\\x00-\x1f]{1,2048})"\s*$/m.exec(
    existsSync(bootstrap) ? readFileSync(bootstrap, 'utf8') : '',
  ) ?? [];
  if (!address || !URL.canParse(address)) throw new ClientFault('configuration');
  const url = new URL(address);
  if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password)
    throw new ClientFault('configuration');
  return url;
}

const request = (bootstrap: string, end: 'json' | 'stopped') =>
  join(dirname(bootstrap), `connection-request.${end}`);
/** The app was closed while this computer waited to be accepted. The engine knows whether it still may be. */
export const waitsToConnect = (bootstrap: string): boolean => existsSync(request(bootstrap, 'json'));
/** The owner wants this no longer. The engine takes the request back, now or at the next start. */
export function giveUpConnecting(bootstrap: string): void {
  if (waitsToConnect(bootstrap)) writeFileSync(request(bootstrap, 'stopped'), '', { mode: 0o600 });
}

export function lookForServer(connection: DesktopState['connection'], bootstrap: string): void {
  connection.bootstrapSelected = existsSync(bootstrap);
  try {
    connection.server = serverAddress(bootstrap).origin;
  } catch {
    connection.server = '';
  }
}
