/** What a page or a command may ask of the host. Anything else is refused here. */
import type { Command } from '../base/contracts';
import { ClientFault, exact, object, safeText, username, uuid } from '../base/protocol';
import type { HostSystem } from '../base/system';

/** The owner's word that they want it just now. */
function asked(c: Record<string, unknown>): string[] {
  if (!('asked' in c)) return [];
  if (c['asked'] !== true) throw new ClientFault('protocol');
  return ['asked'];
}
/** The work takes one share of its profile. Nothing else is said with it. */
function visit(c: Record<string, unknown>): string[] {
  if (!('visit' in c)) return [];
  if (c['visit'] !== true) throw new ClientFault('protocol');
  return ['visit'];
}

export function command(value: unknown, captions: HostSystem['captionCommand']): Command {
  const c = object(value),
    type = c['type'];
  if (typeof type !== 'string') throw new ClientFault('protocol');
  if (
    [
      'refresh-profiles',
      'check-connection',
      'stop',
      'stop-enroll',
      'save-current',
      'switch-instagram-account',
    ].includes(type)
  )
    exact(c, ['type']);
  else if (type === 'resume') {
    exact(c, ['type', ...asked(c), ...visit(c), ...('sameProfile' in c ? ['sameProfile'] : [])]);
    if ('sameProfile' in c && !username(c['sameProfile'])) throw new ClientFault('configuration');
  } else if (type === 'start') exact(c, ['type', ...asked(c), ...visit(c)]);
  else if (type === 'select-profile') {
    exact(c, ['type', 'username']);
    if (!username(c['username'])) throw new ClientFault('configuration');
  } else if (type === 'set-mode') {
    exact(c, ['type', 'mode']);
    if (c['mode'] !== 'one' && c['mode'] !== 'all') throw new ClientFault('protocol');
  } else if (type === 'retry') {
    exact(c, ['type', ...asked(c), ...visit(c), 'campaignId', 'jobId']);
    if (!uuid(c['campaignId']) || !uuid(c['jobId'])) throw new ClientFault('protocol');
  } else if (type === 'restore') {
    exact(c, ['type', 'campaignId']);
    if (!uuid(c['campaignId'])) throw new ClientFault('protocol');
  } else if (type === 'navigate') {
    exact(c, ['type', 'address']);
    safeText(c['address'], 4096);
  } else if (type === 'preferences') {
    exact(c, ['type', 'changes']);
    const p = object(c['changes']);
    if (
      !Object.keys(p).length ||
      Object.keys(p).some((k) => k !== 'extensiveTracing') ||
      typeof p['extensiveTracing'] !== 'boolean'
    )
      throw new ClientFault('protocol');
  } else if (type === 'enroll') {
    exact(c, ['type', 'code', 'name']);
    if (
      // Whether it is an address is for the engine to say, in words about addresses.
      typeof c['code'] !== 'string' ||
      !c['code'].trim() ||
      !safeText(c['code'], 1024) ||
      typeof c['name'] !== 'string' ||
      !c['name'].trim() ||
      !safeText(c['name'], 256)
    )
      throw new ClientFault('configuration');
  } else {
    const checked = captions(c);
    if (!checked) throw new ClientFault('protocol');
    return checked;
  }
  return c as unknown as Command;
}
