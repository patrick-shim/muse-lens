import { ago } from './format';

export type EventLine = { at: number; tone: 'ok' | 'warn' | 'bad'; text: string };

/** What happened, newest first. A new line slides in, so work is seen without a photo. */
export function EventList({ label, events }: { label: string; events: readonly EventLine[] }) {
  return (
    <ol className="sui-events" aria-label={label}>
      {events.map((event) => (
        <li key={`${event.at} ${event.text}`} data-tone={event.tone}>
          <span>{event.text}</span>
          <time dateTime={new Date(event.at).toISOString()}>{ago(new Date(event.at))}</time>
        </li>
      ))}
    </ol>
  );
}

/** Photos side by side that fill their place. The first is the newest. */
export function PhotoTiles({ label, photos }: { label: string; photos: readonly string[] }) {
  return (
    <div className="sui-tiles" role="img" aria-label={label}>
      {photos.map((src) => (
        <img key={src} src={src} alt="" />
      ))}
    </div>
  );
}
