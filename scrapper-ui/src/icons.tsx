import { ICONS } from './icon-paths';

export type IconName = keyof typeof ICONS;

/** A drawing next to words. It is silent for screen readers, the words say it. */
export function Icon({ name }: { name: IconName }) {
  return (
    <svg
      className="sui-icon"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      // Fixed drawings from this package, never outside text.
      dangerouslySetInnerHTML={{ __html: ICONS[name] }}
    />
  );
}
