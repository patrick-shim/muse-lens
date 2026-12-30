// Shows the notifications of the server, also while no page is open. It reads nothing of the
// owner's and keeps nothing.
interface Notice {
  tag: string;
  title: string;
  body: string;
}
const HOME = '/app/progress';
const worker = self as unknown as ServiceWorkerGlobalScope;

// A new version of this program does not wait for the pages of the old one.
worker.addEventListener('install', () => void worker.skipWaiting());
worker.addEventListener('activate', (event) => event.waitUntil(worker.clients.claim()));

worker.addEventListener('push', (event) => {
  // A phone takes the permission away when something comes and nothing is shown.
  let notice: Notice = { tag: 'muselens', title: 'MuseLens', body: 'Look at the progress screen.' };
  try {
    notice = { ...notice, ...(event.data?.json() as Notice) };
  } catch {
    /* what is shown then is the line above */
  }
  const { title, body, tag } = notice;
  event.waitUntil(worker.registration.showNotification(title, { body, tag, icon: '/app/assets/__ICON__' }));
});

worker.addEventListener('notificationclick', (event) => {
  event.notification.close();
  const show = async () => {
    const [open] = await worker.clients.matchAll({ type: 'window', includeUncontrolled: true });
    return open ? open.focus() : worker.clients.openWindow(HOME);
  };
  event.waitUntil(show());
});
