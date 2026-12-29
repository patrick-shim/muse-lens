// The pages of Instagram keep in two cookies how sharp and how large the screen they were shown
// on is, and may be sent photos to fit before they can look themselves. A page that was drawn
// otherwise before, as by an earlier version, leaves a wrong answer behind. Only these two are
// read, only where the pages wrote them, and only what is true here is put in their place.
import type { Session } from 'electron';
import { HOME } from './instagram';

export type Shown = { width: number; height: number; sharp: number };

/** Tells what was corrected, for the log. */
export async function tellScreen(session: Session, { width, height, sharp }: Shown): Promise<string[]> {
  const real = { dpr: String(sharp), wd: `${width}x${height}` };
  const corrected: string[] = [];
  for (const [name, value] of Object.entries(real))
    for (const cookie of await session.cookies.get({ url: HOME, name })) {
      const same = name === 'dpr' ? Math.abs(Number(cookie.value) - sharp) < 0.01 : cookie.value === value;
      if (same) continue;
      await session.cookies.set({
        url: HOME,
        name,
        value,
        ...(cookie.hostOnly || !cookie.domain ? {} : { domain: cookie.domain }),
        ...(cookie.path ? { path: cookie.path } : {}),
        ...(cookie.expirationDate ? { expirationDate: cookie.expirationDate } : {}),
        secure: cookie.secure ?? true,
        httpOnly: cookie.httpOnly ?? false,
        sameSite: cookie.sameSite,
      });
      // Whatever else it may hold is not for a log.
      const before = /^[\d.x]{1,24}$/.test(cookie.value) ? cookie.value : 'something else';
      corrected.push(`${name} was ${before} and is ${value}`);
    }
  return corrected;
}
