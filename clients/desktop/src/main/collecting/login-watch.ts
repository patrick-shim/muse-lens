// The login of Instagram lives in the cookies of its session. Chromium writes these to the disk only
// every half minute, so an app that is killed before, or loses its power, would ask the owner to sign in
// once more. They are written as soon as the login changes.
import type { Session } from 'electron';
import { HOME } from '../../host/instagram/instagram';

/** Instagram sets both, and the work needs both. */
const LOGIN = ['sessionid', 'ds_user_id'];

/**
 * Tells whether the owner is signed in, now and with every change. `turned` hears only when that is
 * another answer than before, and why Chromium changed the cookie: `expired-overwrite` is a page of
 * Instagram that ended the login, `start` what this start of the app found.
 */
export function watchLogin({ cookies }: Pick<Session, 'cookies'>, told: (signedIn: boolean) => void, turned: (signedIn: boolean, why: string) => void = () => undefined) {
  let before: boolean | undefined;
  const look = (why = 'start') =>
    void cookies
      .get({ url: HOME, name: 'sessionid' })
      .then((found) => {
        const signedIn = found.some((cookie) => cookie.value !== '');
        if (signedIn !== before) turned(signedIn, why);
        before = signedIn;
        told(signedIn);
      })
      .catch(console.error);
  cookies.on('changed', (_event, cookie, cause) => {
    if (!LOGIN.includes(cookie.name)) return;
    void cookies.flushStore().catch(console.error);
    if (cookie.name === 'sessionid') look(cause);
  });
  return () => look();
}
