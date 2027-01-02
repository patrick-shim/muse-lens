// The time zone of the server of a run. The server collects by day only, by the clock of its own
// zone, so a run takes the zone in which it is about noon, whenever it is started.

/** A zone of a fixed offset in which the clock shows 12 o'clock and some minutes at `at`. The names of
 *  these zones count the other way round: `Etc/GMT-9` is nine hours ahead of UTC. */
export const noonZone = (at = Date.now()) => zoneAt(12, at);
/** The same for another hour. */
export function zoneAt(hour, at = Date.now()) {
  const ahead = hour - new Date(at).getUTCHours();
  return ahead ? `Etc/GMT${ahead > 0 ? '-' : '+'}${Math.abs(ahead)}` : 'Etc/UTC';
}

/** Minutes since midnight on the clock of `zone`. */
export function minuteIn(zone, at = Date.now()) {
  const [hour, minute] = new Intl.DateTimeFormat('en-GB', { timeZone: zone, hourCycle: 'h23', hour: '2-digit', minute: '2-digit' }).format(at).split(':');
  return Number(hour) * 60 + Number(minute);
}
